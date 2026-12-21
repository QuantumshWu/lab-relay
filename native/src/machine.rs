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
pub(super) fn execute(root:&Path,scope:&str,target:&Value,program:&str,admin:bool,seconds:u64)->Res<Value>{
    if seconds!=180||program.chars().count()>32768{return Err(PROGRAM.into())}
    let tools=folder(root,"instruments")?;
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
            let (p,_)=entries.get(req["program"].as_str().ok_or(PROGRAM)?).ok_or(PROGRAM)?;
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
    cmd.env("LABTWIN_OUTPUT_DIR",&dest).env("LABTWIN_INSTRUMENTS",&tools);
    let mut child=cmd.current_dir(&work).creation_flags(0x08000000)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_|UNAVAILABLE)?;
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
    let status=loop{
        if let Some(status)=child.try_wait().map_err(|_|UNCERTAIN)?{break status}
        if start.elapsed()>Duration::from_secs(seconds){
            drop(group);
            let _=child.kill();let _=child.wait();
            return Err(UNCERTAIN.into())
        }
        thread::sleep(Duration::from_millis(40));
    };
    drop(group);
    let (out,a)=stdout.join().map_err(|_|UNCERTAIN)?.map_err(|_|UNCERTAIN)?;
    let (err,b)=stderr.join().map_err(|_|UNCERTAIN)?.map_err(|_|UNCERTAIN)?;
    let mut result=json!({"status":status.code(),"target":target,"output":crate::output::clean(&out),
        "stderr":crate::output::clean(&err),"truncated":a||b||out.chars().count()>6000||err.chars().count()>6000});
    if status.success(){
        match outputs(&dest){
            Ok(files)=>result["files"]=files,
            Err(_)=>result["attachment_error"]=json!("本机任务已完成，但附件格式异常或超出 8 件、合计 2 MiB 上限。请勿重做实验。")
        }
    }
    let _=fs::remove_dir(dest);
    Ok(result)
}
