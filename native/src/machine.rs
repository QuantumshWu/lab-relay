//! Only called under an instance job lease after verifying the sending
//! person's grant on disk. No TCP listener and no direct chat command.
use super::{drain_capped,workspace,Res};
use base64::{Engine,engine::general_purpose::STANDARD};
use serde_json::{Value,json};
use std::{collections::BTreeMap,env,fs,io::{Read,Write},path::{Path,PathBuf},process::{Command,Stdio},
    os::windows::process::CommandExt,thread,time::{Duration,Instant,SystemTime,UNIX_EPOCH}};

const IO:&str="本机工作目录不可用。";
const PROGRAM:&str="请先列出已接入的实验程序，按返回的程序名和输入格式调用。";
const UNAVAILABLE:&str="本机程序未能启动，请检查本机安装与账号权限。";
const UNCERTAIN:&str="无法确认本机任务结果。请先核对实验状态，不要自动重复操作。";
const DENIED:&str="当前成员可调用已接入的实验程序，不能执行任意 Windows 命令。";
const REVOKED:&str="沙盒隔离已重新开启，或当前发言者的权限已取消，这条 Windows 命令已中止。已执行的部分不会撤销，请先核对当前状态，不要自动重复操作。";
const UNLOGGED:&str="无法写入本机操作记录，任务没有执行。请检查磁盘空间和机器人目录的访问权限。";
const LOG_LIMIT:u64=2*1024*1024;

fn folder(dir:&Path,key:&str)->Res<PathBuf>{
    let p=workspace::child(dir,key)?;
    fs::create_dir_all(&p).map_err(|_|IO)?;
    workspace::check_link(&p)?;
    Ok(p)
}
fn programs(path:&Path)->Res<BTreeMap<String,(PathBuf,String)>>{
    let mut result=BTreeMap::new();
    for file in fs::read_dir(path).map_err(|_|IO)?{
        let p=file.map_err(|_|IO)?.path();
        if !matches!(p.extension().and_then(|s|s.to_str()),Some("ps1"|"py"|"exe")){continue}
        let Some(id)=p.file_name().and_then(|s|s.to_str())else{continue};
        if id.len()>160||id.starts_with('.')||id.chars().any(|c|c.is_control())||!p.is_file()||workspace::check_link(&p).is_err(){continue}
        let mut description=String::new();
        if !id.ends_with(".exe"){
            let mut buffer=[0;2048];
            if let Ok(mut f)=fs::File::open(&p)&&let Ok(n)=f.read(&mut buffer){
                for line in String::from_utf8_lossy(&buffer[..n]).trim_start_matches('\u{feff}').lines().take(5){
                    if let Some(s)=line.trim().strip_prefix("# LabTwin:"){
                        description=crate::output::clean(s).chars().take(480).collect();
                        break
                    }
                }
            }
        }
        result.insert(id.to_owned(),(p,description));
        if result.len()>100{return Err("实验程序过多，请在本机整理程序目录。".into())}
    }
    Ok(result)
}
fn python()->Res<PathBuf>{
    for dir in env::split_paths(&env::var_os("PATH").unwrap_or_default()){
        if !dir.is_absolute()||dir.to_string_lossy().starts_with(r"\\"){continue}
        let p=dir.join("python.exe");
        if p.is_file()&&workspace::check_link(&p).is_ok(){return Ok(p)}
    }
    Err("未找到本机 Python，请在 Windows 安装并加入 PATH。".into())
}
fn powershell()->Command{
    let mut c=crate::system(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    c.args(["-NoLogo","-NoProfile","-NonInteractive"]);c
}
fn adapter(p:&Path)->Res<Command>{
    match p.extension().and_then(|s|s.to_str()){
        Some("py")=>{let mut c=Command::new(python()?);c.args(["-I","-B","-X","utf8"]).arg(p);Ok(c)}
        Some("ps1")=>{let mut c=powershell();c.arg("-File").arg(p);Ok(c)}
        Some("exe")=>Ok(Command::new(p)),
        _=>Err(PROGRAM.into())
    }
}
fn outputs(folder:&Path)->Res<Value>{
    workspace::check_link(folder)?;
    let mut files=json!({});
    let mut left=2*1024*1024usize;
    for file in fs::read_dir(folder).map_err(|_|IO)?{
        let p=file.map_err(|_|IO)?.path();
        workspace::check_link(&p)?;
        let name=p.file_name().and_then(|s|s.to_str()).ok_or(IO)?;
        if name.starts_with('.')||!p.is_file(){continue}
        if files.as_object().unwrap().len()>=8||name.len()>160{return Err(IO.into())}
        let mut data=Vec::new();
        fs::File::open(&p).and_then(|f|f.take((left+1) as u64).read_to_end(&mut data)).map_err(|_|IO)?;
        if data.len()>left{return Err(IO.into())}
        left-=data.len();
        files[name]=json!(STANDARD.encode(data));
    }
    Ok(files)
}
/// Windows keeps the first name that a place had in the time zone database, the robot's Linux knows only the present one.
const RENAMED:[(&str,&str);7]=[("America/Buenos_Aires","America/Argentina/Buenos_Aires"),("America/Godthab","America/Nuuk"),
    ("America/Indianapolis","America/Indiana/Indianapolis"),("Asia/Calcutta","Asia/Kolkata"),("Asia/Katmandu","Asia/Kathmandu"),
    ("Asia/Rangoon","Asia/Yangon"),("Europe/Kiev","Europe/Kyiv")];
/// The name of this PC's time zone now, such as Asia/Shanghai. Empty: unknown.
pub fn zone()->String{
    use windows_sys::Win32::{Globalization::ucal_getTimeZoneIDForWindowsID,System::Time::{GetDynamicTimeZoneInformation,DYNAMIC_TIME_ZONE_INFORMATION}};
    let mut now=unsafe{std::mem::zeroed::<DYNAMIC_TIME_ZONE_INFORMATION>()};
    if unsafe{GetDynamicTimeZoneInformation(&mut now)}==u32::MAX{return String::new()}
    // Summer time is switched off on this PC: always the same distance from UTC.
    if now.DynamicDaylightTimeDisabled&&now.Bias!=0&&now.Bias%60==0{return format!("Etc/GMT{:+}",now.Bias/60)}
    let (mut name,mut status)=([0u16;128],0);
    let n=unsafe{ucal_getTimeZoneIDForWindowsID(now.TimeZoneKeyName.as_ptr(),-1,std::ptr::null(),name.as_mut_ptr(),name.len() as i32,&mut status)};
    if status>0{return String::new()}
    let name=String::from_utf16_lossy(&name[..(n.max(0) as usize).min(name.len())]);
    let name=RENAMED.iter().find(|(old,_)|*old==name).map_or(name,|(_,present)|(*present).to_owned());
    if name.bytes().all(|c|c.is_ascii_alphanumeric()||b"/_+-".contains(&c)){name}else{String::new()}
}
fn local_time()->String{
    let t=unsafe{let mut t=std::mem::zeroed();windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);t};
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}",t.wYear,t.wMonth,t.wDay,t.wHour,t.wMinute,t.wSecond)
}
/// The owner's record of what ran on this PC. One earlier file is kept.
fn record(base:&Path,row:&Value)->Res<()>{
    let path=workspace::child(base,"history.log")?;
    if fs::metadata(&path).is_ok_and(|m|m.len()>=LOG_LIMIT){
        let _=fs::rename(&path,workspace::child(base,"history.old.log")?);
    }
    fs::OpenOptions::new().create(true).append(true).open(path)
        .and_then(|mut f|{f.write_all(format!("{row}\n").as_bytes())?;f.sync_all()}).map_err(|_|UNLOGGED.into())
}
pub(super) fn execute(root:&Path,scope:&str,actor:&str,target:&Value,program:&str,admin:bool,seconds:u64)->Res<Value>{
    if seconds!=180||program.chars().count()>32768{return Err(PROGRAM.into())}
    let tools=folder(root,"instruments")?;
    let mut name="windows".to_owned();
    let (mut cmd,input)=match target.as_str(){
        Some("instrument")=>{
            let req:Value=serde_json::from_str(program).map_err(|_|PROGRAM)?;
            let entries=programs(&tools)?;
            let length=req.as_object().ok_or(PROGRAM)?.len();
            if req["op"]=="list"&&length==1{
                let names:Vec<Value>=entries.iter().map(|(n,(_,desc))|json!({"program":n,"description":desc})).collect();
                return Ok(json!({"programs":names}))
            }
            if req["op"]!="run"||length!=3||!req["input"].is_object(){return Err(PROGRAM.into())}
            // Select a file from the enumerated directory. No path or
            // argument supplied by the model participates in command parsing.
            name=req["program"].as_str().ok_or(PROGRAM)?.to_owned();
            let (p,_)=entries.get(&name).ok_or(PROGRAM)?;
            (adapter(p)?,req["input"].to_string())
        }
        Some("windows") if admin=>{
            let mut cmd=powershell();
            cmd.args(["-Command",r#"[Console]::InputEncoding=[Text.UTF8Encoding]::new($false);[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false);$ErrorActionPreference='Stop';$body=[Console]::In.ReadToEnd();& ([scriptblock]::Create($body));if ($null -ne $LASTEXITCODE) { exit $LASTEXITCODE }"#]);
            (cmd,program.to_owned())
        }
        _=>return Err(DENIED.into())
    };
    let base=folder(root,"machine-work")?;
    let lease=fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(workspace::child(&base,"active.lock")?).map_err(|_|IO)?;
    lease.try_lock().map_err(|_|"本机有实验或操作正在执行，请等当前任务结束。")?;
    let work=folder(&base,scope)?;
    let stamp=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let dest=workspace::child(&work,&format!("output-{stamp}"))?;
    fs::create_dir(&dest).map_err(|_|IO)?;
    cmd.env_clear();
    for k in ["SystemRoot","WINDIR","PATH","PATHEXT","COMSPEC","USERPROFILE","USERNAME","APPDATA","LOCALAPPDATA",
              "ProgramFiles","ProgramFiles(x86)","ProgramData","TEMP","TMP","PROCESSOR_ARCHITECTURE","SystemDrive"]{
        if let Some(v)=env::var_os(k){cmd.env(k,v);}
    }
    cmd.env("LABTWIN_OUTPUT_DIR",&dest).env("LABTWIN_INSTRUMENTS",&tools).current_dir(&work);
    // Written before the start, so that a crash leaves a trace as well. Short
    // names in alphabetical order, the order in which serde_json prints them.
    let mut row=json!({"at":local_time(),"by":actor,"program":name,"run":stamp.to_string(),"input":input});
    record(&base,&row).map_err(|_|{let _=fs::remove_dir(&dest);UNLOGGED})?;
    let start=Instant::now();
    let mut exit=json!("unknown");
    // A registered program runs to its end. Cutting it off could leave an
    // instrument half-way.
    let allowed=||workspace::execution(root,actor).is_ok_and(|(role,machine,_)|machine&&role==workspace::Role::Admin);
    let result=supervise(cmd,input,&dest,seconds,(target=="windows").then_some(&allowed),&mut exit);
    if let Some(r)=row.as_object_mut(){r.remove("input");}
    row["at"]=json!(local_time());row["exit"]=exit;row["seconds"]=json!(start.elapsed().as_secs());
    let _=record(&base,&row);
    let _=fs::remove_dir(dest);
    result.map(|mut v|{v["target"]=target.clone();v})
}
fn supervise(mut cmd:Command,input:String,dest:&Path,seconds:u64,allowed:Option<&dyn Fn()->bool>,exit:&mut Value)->Res<Value>{
    let mut child=cmd.creation_flags(0x08000000).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|_|{*exit=json!("not started");UNAVAILABLE})?;
    let group=match crate::jobs::contain(&child){
        Ok(g)=>g,
        Err(_)=>{let _=child.kill();let _=child.wait();return Err(UNCERTAIN.into())}
    };
    let mut stdin=child.stdin.take().ok_or(UNCERTAIN)?;
    let out=child.stdout.take().ok_or(UNCERTAIN)?;
    let err=child.stderr.take().ok_or(UNCERTAIN)?;
    thread::spawn(move||{let _=stdin.write_all(input.as_bytes());});
    let stdout=thread::spawn(move||drain_capped(out,64000));
    let stderr=thread::spawn(move||drain_capped(err,8192));
    let start=Instant::now();
    let (mut looked,mut refused)=(Instant::now(),0);
    let status=loop{
        if let Some(status)=child.try_wait().map_err(|_|UNCERTAIN)?{break status}
        if let Some(allowed)=allowed && looked.elapsed().as_secs()>=1{
            looked=Instant::now();
            // Twice in a row. The file may just be replaced by another change.
            refused=if allowed(){0}else{refused+1};
        }
        if refused>1||start.elapsed()>Duration::from_secs(seconds){
            drop(group);
            let _=child.kill();let _=child.wait();
            *exit=json!(if refused>1{"revoked"}else{"timeout"});
            return Err(if refused>1{REVOKED}else{UNCERTAIN}.into())
        }
        thread::sleep(Duration::from_millis(40));
    };
    drop(group);
    *exit=json!(status.code());
    let (out,a)=stdout.join().map_err(|_|UNCERTAIN)?.map_err(|_|UNCERTAIN)?;
    let (err,b)=stderr.join().map_err(|_|UNCERTAIN)?.map_err(|_|UNCERTAIN)?;
    let mut result=json!({"status":status.code(),"output":crate::output::clean(&out),
        "stderr":crate::output::clean(&err),"truncated":a||b||out.chars().count()>6000||err.chars().count()>6000});
    if status.success(){
        match outputs(dest){
            Ok(files)=>result["files"]=files,
            Err(_)=>result["attachment_error"]=json!("本机任务已完成，但附件格式异常或超出 8 件、合计 2 MiB 上限。请勿重做实验。")
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests{
    use super::*;
    fn scratch()->PathBuf{
        let dir=env::temp_dir().join(format!("labtwin-machine-test-{}-{}",std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        dir
    }
    fn rows(base:&Path)->Vec<Value>{
        fs::read_to_string(base.join("history.log")).unwrap().lines().map(|l|serde_json::from_str(l).unwrap()).collect()
    }
    #[test] fn windows_knows_the_name_of_its_time_zone(){
        let name=zone();
        assert!(name=="UTC"||name.contains('/'),"{name}");
    }
    #[test] fn history_is_bounded_and_readable(){
        let dir=scratch();
        let row=json!({"at":local_time(),"by":"a".repeat(64),"program":"windows","run":"1","input":"温度 ".repeat(30_000)});
        for _ in 0..45{record(&dir,&row).unwrap()}
        let sizes=["history.log","history.old.log"].map(|f|fs::metadata(dir.join(f)).unwrap().len());
        assert!(sizes.iter().all(|n|*n<=LOG_LIMIT+row.to_string().len() as u64+1));
        assert_eq!(fs::read_dir(&dir).unwrap().count(),2);
        assert_eq!(rows(&dir).last(),Some(&row));
        assert!(row.to_string().starts_with(r#"{"at":"20"#)&&row["at"].as_str().unwrap().len()==19);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn windows_commands_leave_a_trace_and_end_with_the_permission(){
        let dir=scratch();
        fs::create_dir(dir.join("state")).unwrap();
        fs::write(dir.join("state/.env"),"FEISHU_APP_ID=cli_fixture\nFEISHU_APP_SECRET=synthetic\nFEISHU_ALLOWED_USERS=ou_primary\n").unwrap();
        workspace::initialize_owner(&dir).unwrap();
        let actor=workspace::owner_key(&dir).unwrap().unwrap();
        let sandbox=|on:bool|fs::write(dir.join("access/members.json"),json!({"issuer":actor,"sandbox":on}).to_string()).unwrap();
        let run=|script:&str|execute(&dir,"scope",&actor,&json!("windows"),script,true,180);
        let base=dir.join("machine-work");
        sandbox(false);
        let v=run("Start-Sleep 3; '完成'; exit 4").unwrap();
        assert_eq!((&v["status"],&v["output"],&v["target"]),(&json!(4),&json!("完成"),&json!("windows")));
        let log=rows(&base);
        assert_eq!((log.len(),&log[0]["input"],&log[0]["by"]),(2,&json!("Start-Sleep 3; '完成'; exit 4"),&json!(actor)));
        assert!(log[0]["exit"].is_null()&&log[1]["exit"]==4&&log[1]["run"]==log[0]["run"]&&log[1]["input"].is_null());
        // Taken away while it runs.
        let start=Instant::now();
        thread::scope(|s|{
            s.spawn(||{thread::sleep(Duration::from_millis(1500));sandbox(true)});
            assert_eq!(run("ping -n 60 127.0.0.1").unwrap_err(),REVOKED);
        });
        assert!(start.elapsed().as_secs()<9);
        assert_eq!(rows(&base).last().unwrap()["exit"],"revoked");
        // A registered program goes on without the permission.
        fs::write(dir.join("instruments/stage.ps1"),"Start-Sleep 4; 'moved'").unwrap();
        let call=r#"{"op":"run","program":"stage.ps1","input":{}}"#;
        let v=execute(&dir,"scope",&actor,&json!("instrument"),call,false,180).unwrap();
        assert_eq!((&v["status"],&v["output"]),(&json!(0),&json!("moved")));
        // Nothing runs without a record.
        fs::remove_file(base.join("history.log")).unwrap();
        fs::create_dir(base.join("history.log")).unwrap();
        let mark=dir.join("ran");
        assert_eq!(run(&format!("Set-Content '{}' x",mark.display())).unwrap_err(),UNLOGGED);
        assert!(!mark.exists());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn a_registered_program_is_only_limited_in_time(){
        let dir=scratch();
        let ping=||{let mut c=crate::system(r"System32\PING.EXE");c.args(["-n","4","127.0.0.1"]);c};
        let mut exit=Value::Null;
        assert!(supervise(ping(),String::new(),&dir,30,None,&mut exit).is_ok());
        assert_eq!(exit,0);
        assert_eq!(supervise(ping(),String::new(),&dir,1,None,&mut exit).unwrap_err(),UNCERTAIN);
        assert_eq!(exit,"timeout");
        fs::remove_dir_all(dir).unwrap();
    }
}
