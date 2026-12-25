//! What a person of the chat does on this PC. Only the grant on disk decides who may. It is looked at for every request, and
//! again and again while something runs. There is no list of programs and no confirmation: PowerShell, a prepared program,
//! or a Codex or Claude Code of the owner that works here itself (computer.rs). No TCP listener, no direct chat command.
use super::{computer,workspace,Res};
use base64::{Engine,engine::general_purpose::STANDARD};
use serde_json::{Value,json};
use std::{collections::{BTreeMap,VecDeque},env,fs,io::{Read,Write},path::{Path,PathBuf},process::{Child,Command,Stdio},
    os::windows::{io::{AsRawHandle,FromRawHandle,OwnedHandle},process::CommandExt},
    sync::{Arc,Condvar,Mutex,atomic::{AtomicBool,Ordering}},thread,time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
use workspace::Reach;

pub(super) const IO:&str="本机工作目录不可用。";
const PROGRAM:&str="请先列出已接入的实验程序，按返回的程序名和输入格式调用。";
const UNAVAILABLE:&str="本机程序未能启动，请检查本机安装与账号权限。";
pub(super) const UNCERTAIN:&str="无法确认本机任务结果。请先核对实验状态，不要自动重复操作。";
const DENIED:&str="沙盒隔离已开启，或当前发言者没有使用这台电脑的权限。";
pub(super) const REVOKED:&str="沙盒隔离已重新开启，或当前发言者的权限已取消，电脑上的这个任务已中止。已执行的部分不会撤销，请先核对当前状态，不要自动重复操作。";
const UNLOGGED:&str="无法写入本机操作记录，任务没有执行。请检查磁盘空间和机器人目录的访问权限。";
/// Only for a connection that is broken. The robot asks for the result again.
const GONE:&str="和机器人的连接断开过。";
const NO_TRACE:&str="这台电脑上查不到这个任务。它可能没有开始，或因为电脑上的 LabTwin 重新启动而中断。请先核对现在的状态，不要直接重做。";
const OVER:&str="这个任务已经结束，没有收到补充。";
const DEAF:&str="只有交给电脑上的 Codex 或 Claude Code 的任务能收到补充。";
const LOG_LIMIT:u64=2*1024*1024;
const OUTPUT:usize=64_000;
/// All files of one task together, on their way to the chat.
const PARCEL:usize=28*1024*1024;
/// Feishu and the workspace take no larger file.
const LARGEST:u64=16*1024*1024;
const MOST:usize=200;
/// So many finished tasks can be asked for once more.
const KEPT:usize=64;
/// A robot that has not been renewed yet asks for this time limit and takes less at once.
const EARLIER:u64=180;

/// One request of the chat, after the checks of runner.rs.
pub(super) struct Order{
    pub root:PathBuf,pub scope:String,pub actor:String,pub target:String,pub task:String,pub text:String,
    pub folder:String,pub files:Value,pub seconds:u64,pub client:(String,String,Value),
}
impl Order{
    pub fn allowed(&self)->bool{
        let least=if self.target=="instrument"{Reach::Programs}else{Reach::All};
        workspace::execution(&self.root,&self.actor).is_ok_and(|(_,reach,_)|reach>=least)
    }
    fn budget(&self)->usize{if self.seconds==EARLIER{2*1024*1024}else{PARCEL}}
}

/// Work on this PC. It belongs to this process and not to the connection that asked for it. So an interruption of the chat
/// never cuts it off, and its result waits here until the robot asks for it again.
#[derive(Default)]
pub(super) struct Work{pub stop:AtomicBool,tree:Mutex<Option<Arc<Tree>>>,state:Mutex<State>,changed:Condvar}
#[derive(Default)]
struct State{words:VecDeque<String>,shown:Value,over:bool,result:Option<Res<Value>>}
impl Work{
    /// What has to end if it does not stop by itself.
    pub fn runs(&self,tree:Arc<Tree>){*self.tree.lock().unwrap()=Some(tree)}
    fn done(&self)->bool{self.state.lock().unwrap().result.is_some()}
    pub fn stopped(&self)->bool{self.stop.load(Ordering::Acquire)}
    /// For the card in the chat.
    pub fn show(&self,news:Value){self.state.lock().unwrap().shown=news;self.changed.notify_all()}
    /// What the person has said meanwhile.
    pub fn word(&self)->Option<String>{self.state.lock().unwrap().words.pop_front()}
    /// Nothing more to read. From here on nothing can be passed on to it.
    pub fn close(&self)->bool{
        let mut s=self.state.lock().unwrap();
        if s.words.is_empty()||self.stopped(){s.over=true}
        s.over
    }
    fn tell(&self,text:String)->bool{
        let mut s=self.state.lock().unwrap();
        if !s.over{s.words.push_back(text)}
        !s.over
    }
    fn finish(&self,result:Res<Value>){
        let mut s=self.state.lock().unwrap();
        s.over=true;s.result=Some(result);
        drop(s);self.changed.notify_all()
    }
    /// Until it is finished, or until the connection ends. Then it goes on without anybody who waits for it.
    fn attend(&self,closed:&AtomicBool,preview:&dyn Fn(Value))->Res<Value>{
        let mut shown=Value::Null;
        let mut s=self.state.lock().unwrap();
        loop{
            if let Some(result)=&s.result{return result.clone()}
            if closed.load(Ordering::Acquire){return Err(GONE.into())}
            if s.shown!=shown{
                shown=s.shown.clone();
                drop(s);preview(json!({"shown":shown}));
                s=self.state.lock().unwrap();
                continue
            }
            s=self.changed.wait_timeout(s,Duration::from_millis(250)).unwrap().0;
        }
    }
}
struct Entry{scope:String,task:String,target:String,work:Arc<Work>}
/// Under way, and the last ones that have ended.
static TASKS:Mutex<Vec<Entry>>=Mutex::new(Vec::new());

/// `lease` tells everybody else in LabTwin that this robot is at work.
pub(super) fn handle(order:Order,op:&str,lease:fs::File,closed:&AtomicBool,preview:&dyn Fn(Value))->Res<Value>{
    let budget=order.budget();
    let mut all=TASKS.lock().unwrap();
    let known=all.iter().find(|e|e.scope==order.scope&&e.task==order.task).map(|e|(e.target.clone(),e.work.clone()));
    let add=|all:&mut Vec<Entry>,work:&Arc<Work>|{
        let mut old=all.iter().filter(|e|e.work.done()).count().saturating_sub(KEPT);
        all.retain(|e|!(old>0&&e.work.done()&&{old-=1;true}));
        all.push(Entry{scope:order.scope.clone(),task:order.task.clone(),target:order.target.clone(),work:work.clone()});
    };
    let work=match (op,known){
        ("tell",known)=>{
            let (target,work)=known.ok_or(OVER)?;
            if target!="computer"{return Err(DEAF.into())}
            return if work.tell(order.text){Ok(json!({"told":true}))}else{Err(OVER.into())}
        }
        ("stop",Some((_,work)))=>{work.stop.store(true,Ordering::Release);return Ok(json!({"stopping":true}))}
        ("stop",None)=>{
            // It has overtaken its task, for example one with large files. That one does not begin any more.
            let work=Arc::new(Work::default());
            work.finish(Ok(stopped("已按要求停止，没有执行。")));
            add(&mut all,&work);
            return Ok(json!({"stopping":true}))
        }
        // The robot asks again after an interruption.
        ("run"|"wait",Some((_,work)))=>work,
        ("wait",None)=>return Err(NO_TRACE.into()),
        ("run",None)=>{
            if !order.allowed(){return Err(DENIED.into())}
            if order.target=="instrument"&&serde_json::from_str::<Value>(&order.text).is_ok_and(|v|v==json!({"op":"list"})){
                let names=programs(&folder(&order.root,"instruments")?)?;
                return Ok(json!({"programs":names.iter().map(|(n,(_,about))|json!({"program":n,"description":about})).collect::<Vec<_>>()}))
            }
            let work=Arc::new(Work::default());
            add(&mut all,&work);
            let mine=work.clone();
            thread::spawn(move||{
                let _lease=lease;
                let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||execute(&order,&mine))).unwrap_or_else(|_|Err(UNCERTAIN.into()));
                mine.finish(result);
            });
            work
        }
        _=>return Err(PROGRAM.into())
    };
    drop(all);
    let mut result=work.attend(closed,preview)?;
    parcel(budget,&mut result);
    Ok(result)
}
pub(super) fn stopped(note:&str)->Value{json!({"stopped":true,"note":note})}
/// The robot is stopped or removed: what it does here ends with it, within ten seconds and whether it wants to or not.
pub(crate) fn end_all(){
    let all:Vec<_>=TASKS.lock().unwrap().iter().filter(|e|!e.work.done()).map(|e|e.work.clone()).collect();
    for work in &all{work.stop.store(true,Ordering::Release)}
    let closing=thread::spawn(||computer::rest(|_,_|false));
    let start=Instant::now();
    while all.iter().any(|w|!w.done())&&start.elapsed().as_secs()<8{thread::sleep(Duration::from_millis(100));}
    for work in all.iter().filter(|w|!w.done()){if let Some(tree)=work.tree.lock().unwrap().as_ref(){tree.end()}}
    let _=closing.join();
}

/// A process with everything it has started. What it leaves behind lives on: closing this ends nothing.
pub(super) struct Tree(OwnedHandle);
impl Tree{
    pub fn of(child:&Child)->Res<Self>{
        use windows_sys::Win32::System::JobObjects::{CreateJobObjectW,AssignProcessToJobObject};
        unsafe{
            let h=CreateJobObjectW(std::ptr::null(),std::ptr::null());
            if h.is_null(){return Err(UNAVAILABLE.into())}
            let tree=Self(OwnedHandle::from_raw_handle(h));
            if AssignProcessToJobObject(h,child.as_raw_handle())==0{return Err(UNAVAILABLE.into())}
            Ok(tree)
        }
    }
    pub fn end(&self){unsafe{windows_sys::Win32::System::JobObjects::TerminateJobObject(self.0.as_raw_handle(),1);}}
}

pub(super) fn folder(dir:&Path,key:&str)->Res<PathBuf>{
    let p=workspace::child(dir,key)?;
    fs::create_dir_all(&p).map_err(|_|IO)?;
    workspace::check_link(&p)?;
    Ok(p)
}
/// What the owner has put into the robot's folder of prepared programs.
pub(crate) fn prepared(root:&Path)->bool{
    workspace::child(root,"instruments").ok().filter(|p|p.is_dir()).and_then(|p|programs(&p).ok()).is_some_and(|all|!all.is_empty())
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
fn python()->Res<Command>{
    let find=|name:&str|env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|dir|dir.is_absolute()&&!dir.to_string_lossy().starts_with(r"\\")).map(|dir|dir.join(name))
        .find(|p|p.is_file()&&workspace::check_link(p).is_ok());
    // The Python launcher is in the Windows folder even if Python itself is not in PATH.
    find("python.exe").or_else(||find("py.exe")).map(Command::new).ok_or_else(||"未找到本机 Python，请在 Windows 安装并加入 PATH。".into())
}
fn powershell()->Command{
    let mut c=crate::system(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    c.args(["-NoLogo","-NoProfile","-NonInteractive","-ExecutionPolicy","Bypass"]);c
}
fn adapter(p:&Path)->Res<Command>{
    match p.extension().and_then(|s|s.to_str()){
        Some("py")=>{let mut c=python()?;c.args(["-B","-X","utf8"]).arg(p);Ok(c)}
        Some("ps1")=>{let mut c=powershell();c.arg("-File").arg(p);Ok(c)}
        Some("exe")=>Ok(Command::new(p)),
        _=>Err(PROGRAM.into())
    }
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
pub(super) fn record(base:&Path,mut row:Value)->Res<()>{
    static ONE:Mutex<()>=Mutex::new(());
    let _one=ONE.lock().unwrap();
    row["at"]=json!(local_time());
    if let Some(text)=row["input"].as_str().map(visible){row["input"]=json!(text)}
    let path=workspace::child(base,"history.log")?;
    if fs::metadata(&path).is_ok_and(|m|m.len()>=LOG_LIMIT){
        let _=fs::rename(&path,workspace::child(base,"history.old.log")?);
    }
    fs::OpenOptions::new().create(true).append(true).open(path)
        .and_then(|mut f|{f.write_all(format!("{row}\n").as_bytes())?;f.sync_all()}).map_err(|_|UNLOGGED.into())
}
/// What a program wrote, without the lines that carry a password or a key. Paths and addresses stay, the next step needs them.
pub(super) fn visible(text:&str)->String{
    text.lines().map(|line|if workspace::looks_private(line){"〔这一行含有密码或密钥，没有传出〕".into()}
        else{line.chars().filter(|c|!c.is_control()||*c=='\t').collect::<String>()}).collect::<Vec<_>>().join("\n").trim().to_owned()
}
/// A folder of its own for every task: what came from the chat, and what goes there.
pub(super) struct Place{pub base:PathBuf,pub run:String,pub came:PathBuf,pub goes:PathBuf,pub names:Vec<String>}
impl Place{
    fn make(order:&Order)->Res<Self>{
        let base=folder(&order.root,"machine-work")?;
        let run=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos().to_string();
        let own=folder(&folder(&base,&order.scope)?,&format!("task-{run}"))?;
        let (came,goes)=(folder(&own,"in")?,folder(&own,"out")?);
        let mut names=Vec::new();
        for (name,data) in order.files.as_object().into_iter().flatten(){
            if name.is_empty()||name.len()>160||name.starts_with('.')||name.chars().any(|c|c.is_control()||r#"\/:*?"<>|"#.contains(c)){return Err(IO.into())}
            let data=data.as_str().and_then(|s|STANDARD.decode(s).ok()).ok_or(IO)?;
            fs::write(workspace::child(&came,name)?,data).map_err(|_|IO)?;
            names.push(name.clone());
        }
        Ok(Self{base,run,came,goes,names})
    }
    /// Without files it is gone.
    fn clear(&self){
        for dir in [&self.came,&self.goes]{let _=fs::remove_dir(dir);}
        if let Some(own)=self.goes.parent(){let _=fs::remove_dir(own);}
    }
}
/// The files for the chat, under their names below the folder. What does not fit stays here, and the result says where.
fn parcel(mut left:usize,result:&mut Value){
    let Some(top)=result["folder"].as_str().map(PathBuf::from)else{return};
    let (mut files,mut stay,mut size,mut names)=(serde_json::Map::new(),0,0,Vec::new());
    let mut look=VecDeque::from([top.clone()]);
    while let Some(dir)=look.pop_front(){
        let mut all:Vec<_>=fs::read_dir(&dir).into_iter().flatten().flatten().map(|e|e.path()).filter(|p|workspace::check_link(p).is_ok()).collect();
        all.sort();
        for p in all{
            if p.is_dir(){look.push_back(p);continue}
            let bytes=fs::metadata(&p).map_or(0,|m|m.len());
            let name=p.strip_prefix(&top).unwrap_or(&p).to_string_lossy().replace('\\',"/");
            let fits=files.len()<MOST&&bytes<=LARGEST.min(left as u64)&&name.len()<=300&&name.split('/').all(|s|!s.starts_with('.')&&s.len()<=160);
            match if fits{fs::read(&p).ok().filter(|d|d.len()<=left)}else{None}{
                Some(data)=>{left-=data.len();files.insert(name,json!(STANDARD.encode(data)));}
                None=>{stay+=1;size+=bytes;if names.len()<20{names.push(name)}}
            }
        }
    }
    if files.is_empty()&&stay==0{if let Some(v)=result.as_object_mut(){v.remove("folder");}}
    if stay>0{result["left_on_this_pc"]=json!({"files":stay,"bytes":size,"names":names})}
    result["files"]=Value::Object(files);
}
fn execute(order:&Order,work:&Work)->Res<Value>{
    // An MCP server in a client that only rests can hold the very device that is needed now.
    computer::rest(|scope,since|scope==order.scope&&since.elapsed()<computer::REST);
    let place=Place::make(order)?;
    let mut name=order.client.0.clone();
    let prepared=if order.target=="computer"{None}else{
        let (cmd,input,program)=command(order)?;
        name=program;
        Some((cmd,input))
    };
    // Written before the start, so that a crash leaves a trace as well.
    let row=json!({"by":order.actor,"program":name,"run":place.run});
    let mut first=row.clone();
    first["input"]=json!(prepared.as_ref().map_or(&order.text,|p|&p.1));
    record(&place.base,first).inspect_err(|_|place.clear())?;
    let start=Instant::now();
    let mut exit=json!("unknown");
    let mut result=match prepared{
        Some((mut cmd,input))=>{
            cmd.env("LABTWIN_OUTPUT_DIR",&place.goes).env("LABTWIN_INPUT_DIR",&place.came)
                .env("LABTWIN_INSTRUMENTS",folder(&order.root,"instruments")?).current_dir(place.goes.parent().ok_or(IO)?);
            supervise(cmd,input,order,work,&mut exit)
        }
        None=>computer::task(order,&place,work,&mut exit),
    };
    if let Ok(v)=&mut result{v["folder"]=json!(place.goes);v["target"]=json!(order.target)}
    let mut last=row;
    last["exit"]=exit;last["seconds"]=json!(start.elapsed().as_secs());
    let _=record(&place.base,last);
    place.clear();
    result
}
fn command(order:&Order)->Res<(Command,String,String)>{
    if order.target=="windows"{
        let mut cmd=powershell();
        cmd.args(["-Command",r#"[Console]::InputEncoding=[Text.UTF8Encoding]::new($false);[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false);$ErrorActionPreference='Stop';$body=[Console]::In.ReadToEnd();& ([scriptblock]::Create($body));if ($null -ne $LASTEXITCODE) { exit $LASTEXITCODE }"#]);
        return Ok((cmd,order.text.clone(),"windows".into()))
    }
    let req:Value=serde_json::from_str(&order.text).map_err(|_|PROGRAM)?;
    if req["op"]!="run"||!req["input"].is_object()&&!req["input"].is_null(){return Err(PROGRAM.into())}
    // The file comes from the folder. What the model wrote is only its input.
    let name=req["program"].as_str().ok_or(PROGRAM)?.to_owned();
    let entries=programs(&folder(&order.root,"instruments")?)?;
    let (path,_)=entries.get(&name).ok_or(PROGRAM)?;
    Ok((adapter(path)?,if req["input"].is_null(){"{}".into()}else{req["input"].to_string()},name))
}
/// The beginning of what a pipe brings, readable at any time. A program that was left running can hold it open.
fn listen(mut pipe:impl Read+Send+'static,cap:usize)->(Arc<Mutex<(Vec<u8>,bool)>>,thread::JoinHandle<()>){
    let kept=Arc::new(Mutex::new((Vec::new(),false)));
    let into=kept.clone();
    (kept,thread::spawn(move||{
        let mut buf=[0;8192];
        while let Ok(n)=pipe.read(&mut buf){
            if n==0{break}
            let mut to=into.lock().unwrap();
            let fits=n.min(cap-to.0.len());
            to.0.extend_from_slice(&buf[..fits]);to.1|=fits<n;
        }
    }))
}
fn supervise(mut cmd:Command,input:String,order:&Order,work:&Work,exit:&mut Value)->Res<Value>{
    let mut child=cmd.creation_flags(0x08000000).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|_|{*exit=json!("not started");UNAVAILABLE})?;
    let tree=Arc::new(Tree::of(&child).inspect_err(|_|{let _=child.kill();let _=child.wait();})?);
    work.runs(tree.clone());
    let mut stdin=child.stdin.take().ok_or(UNCERTAIN)?;
    let (out,a)=listen(child.stdout.take().ok_or(UNCERTAIN)?,OUTPUT);
    let (err,b)=listen(child.stderr.take().ok_or(UNCERTAIN)?,OUTPUT/8);
    thread::spawn(move||{let _=stdin.write_all(input.as_bytes());});
    let start=Instant::now();
    let (mut looked,mut refused)=(Instant::now(),0);
    let status=loop{
        if let Some(status)=child.try_wait().map_err(|_|UNCERTAIN)?{break Some(status)}
        // A prepared program goes on without the right: an instrument could be left half-way.
        if order.target!="instrument"&&looked.elapsed().as_secs()>=1{
            looked=Instant::now();
            // Twice in a row. The file may just be replaced by another change.
            refused=if order.allowed(){0}else{refused+1};
        }
        let late=order.seconds>0&&start.elapsed().as_secs()>=order.seconds;
        if refused>1||late||work.stopped(){
            tree.end();
            let _=child.kill();let _=child.wait();
            *exit=json!(if refused>1{"revoked"}else if late{"timeout"}else{"stopped"});
            if refused>1{return Err(REVOKED.into())}
            if late{return Err(UNCERTAIN.into())}
            break None
        }
        thread::sleep(Duration::from_millis(40));
    };
    // What it has left running keeps the pipes open. The rest of its own words is there by then.
    let ended=Instant::now();
    while !(a.is_finished()&&b.is_finished())&&ended.elapsed()<Duration::from_secs(2){thread::sleep(Duration::from_millis(20));}
    let said=|from:&Mutex<(Vec<u8>,bool)>|{let kept=from.lock().unwrap();(visible(&String::from_utf8_lossy(&kept.0)),kept.1)};
    let ((out,a),(err,b))=(said(&out),said(&err));
    let mut result=json!({"output":out,"stderr":err,"truncated":a||b});
    match status{
        Some(s)=>{*exit=json!(s.code());result["status"]=json!(s.code())}
        None=>{result["stopped"]=json!(true);result["note"]=json!("已按要求停止。已经执行的部分不会撤销，请核对当前状态。")}
    }
    Ok(result)
}

#[cfg(test)]
#[path="machine_tests.rs"] pub(super) mod tests;
