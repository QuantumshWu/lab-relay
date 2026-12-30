//! What a conversation has under way on this PC: the answers of the model, and for those who may, scripts, prepared programs, files and
//! MCP servers. Only the grant on disk decides who may. It is looked at before each start, and every second while something runs
//! (desks.rs). There is no list of programs and no confirmation. No TCP listener, no direct chat command.
use crate::{docker::job_lease,jobs::{Held,tail},os,servers,source,workspace::{self,Reach}};
use base64::{Engine,engine::general_purpose::STANDARD};
use serde_json::{Value,json};
use std::{collections::BTreeMap,fs,io::{BufRead,BufReader,Read,Write},panic::{AssertUnwindSafe,catch_unwind},path::{Path,PathBuf},process::Command,
    sync::{Arc,Mutex,MutexGuard,OnceLock,atomic::{AtomicBool,Ordering},mpsc::{Receiver,SyncSender,sync_channel}},
    thread,time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
type Res<T>=Result<T,String>;
/// Takes a line for the desk.
pub(crate) type Down=Arc<dyn Fn(Value)+Send+Sync>;

const IO:&str="本机工作目录不可用。请检查磁盘空间和机器人目录的访问权限。";
const UNAVAILABLE:&str="本机程序未能启动，请检查本机安装与账号权限。";
const UNCERTAIN:&str="无法确认本机任务结果。请先核对实验状态，不要自动重复操作。";
const DENIED:&str="沙盒隔离已开启，或当前发言者没有使用这台电脑的权限。";
const REVOKED:&str="沙盒隔离已重新开启，或当前发言者的权限已取消，电脑上的这个任务已中止。已执行的部分不会撤销，请先核对当前状态，不要自动重复操作。";
const STOPPED:&str="已按要求停止。已经执行的部分不会撤销，请核对当前状态。";
const GONE:&str="这个会话的工作环境已经关闭，它在电脑上的任务随之结束。";
const DEAF:&str="这个 MCP 服务器一直没有读取发给它的内容，连接已断开。";
const UNLOGGED:&str="无法写入本机操作记录，任务没有执行。请检查磁盘空间和机器人目录的访问权限。";
const LOG_LIMIT:u64=2*1024*1024;
/// Files travel in parts of this size.
const PART:usize=1<<20;
/// One message of an MCP server.
const MESSAGE:u64=32<<20;
/// So many lines wait for something that is slow to take them.
const WAITING:usize=64;

/// Who speaks in the conversation of a desk. `scope` is the conversation.
#[derive(Clone)]
pub(crate) struct Person{pub root:PathBuf,pub scope:String,pub actor:String}
impl Person{
    fn may(&self,need:Reach)->bool{
        let now=||need==Reach::Nothing||workspace::execution(&self.root,&self.actor).is_ok_and(|(_,reach,_)|reach>=need);
        // The file of the rights may just be replaced by another change.
        now()||{thread::sleep(Duration::from_millis(300));now()}
    }
    /// Where the scripts of the conversation begin. What one of them leaves here the next one finds.
    fn place(&self)->Res<PathBuf>{workspace::child(&self.root,&format!("machine-work/{}",self.scope))}
    fn path(&self,given:&Value)->Res<PathBuf>{
        let text=given.as_str().map(str::trim).filter(|s|!s.is_empty()).ok_or("没有写明文件的路径。")?;
        let below=|s:&str|s.trim_start_matches(['/','\\']).to_owned();
        if let Some(rest)=text.strip_prefix('~')&&(rest.is_empty()||rest.starts_with(['/','\\']))&&let Some(home)=os::home(){return Ok(home.join(below(rest)))}
        Ok(self.place()?.join(text))
    }
    /// What prepared programs have made may be fetched by everybody who may start them.
    fn need(&self,line:&Value)->Reach{
        match line["pc"].as_str(){
            Some("model")=>Reach::Nothing,
            Some("program"|"programs")=>Reach::Programs,
            Some("get") if let (Ok(path),Ok(own))=(self.path(&line["path"]),self.place())
                && let Some(below)=path.strip_prefix(&own).ok().and_then(Path::to_str) && workspace::child(&own,below).is_ok()=>Reach::Programs,
            _=>Reach::All
        }
    }
}

/// `words`: what else the desk says to it.
struct Job{need:Reach,over:AtomicBool,why:OnceLock<&'static str>,words:Mutex<Option<SyncSender<Value>>>}
impl Job{
    /// It has to end, or has ended. Nothing more is passed on in either direction.
    fn end(&self,why:&'static str){
        let _=self.why.set(why);
        self.over.store(true,Ordering::Release);
        *lock(&self.words)=None;
    }
    fn over(&self)->bool{self.over.load(Ordering::Acquire)}
    fn why(&self)->String{self.why.get().copied().unwrap_or(UNCERTAIN).into()}
}
/// A prepared program runs on its own, not in a desk: an instrument could be left half-way. The desk that has begun it follows it. If that
/// desk goes, the next one of the conversation that wants the same program follows this run, and no second one begins.
struct Run{root:PathBuf,scope:String,name:String,input:String,began:Instant,job:Arc<Job>,state:Mutex<State>}
/// `said`: the last of the `count` bytes that it has printed.
#[derive(Default)]
struct State{followed:bool,said:String,count:usize,end:Option<Res<Value>>}
static RUNS:Mutex<Vec<Arc<Run>>>=Mutex::new(Vec::new());
impl Run{
    fn print(&self,text:&str){
        let mut state=lock(&self.state);
        state.said+=text;
        state.count+=text.len();
        let old=(state.said.len().saturating_sub(PART)..).find(|n|state.said.is_char_boundary(*n)).unwrap_or(0);
        state.said.drain(..old);
    }
    fn about(&self)->String{format!("{} 分钟前已经启动，输入是 {}",self.began.elapsed().as_secs()/60,self.input)}
}
/// Everything that a desk has under way here. It ends with the desk.
pub(crate) struct Hands{robot:String,desk:String,person:Person,down:Down,jobs:Mutex<BTreeMap<String,Option<Arc<Job>>>>}
impl Hands{
    pub fn new(robot:String,desk:String,person:Person,down:Down)->Arc<Self>{Arc::new(Self{robot,desk,person,down,jobs:Mutex::default()})}
    /// A line of the desk that is meant for this PC. It never waits here for something that runs, only for a disk.
    pub fn hear(self:&Arc<Self>,line:Value){
        let id=line["id"].to_string();
        let job=lock(&self.jobs).get(&id).cloned();
        match (job,line["pc"].as_str()){
            (_,Some("part"))=>self.stop(GONE,|need|need==Reach::Programs),
            (Some(Some(job)),Some("stop"))=>job.end(STOPPED),
            (Some(Some(job)),_)=>{
                let to=lock(&job.words).clone();
                let Some(to)=to else{return};
                if line["pc"]=="put"{let _=to.send(line);}else if to.try_send(line).is_err(){job.end(DEAF)}
            }
            (None,Some("model"|"run"|"program"|"programs"|"put"|"get"|"mcp"))=>self.begin(id,line),
            // A number counts once: these are the last lines for something that has ended.
            _=>{}
        }
    }
    fn begin(self:&Arc<Self>,id:String,line:Value){
        let (tx,words)=sync_channel(WAITING);
        let job=Arc::new(Job{need:self.person.need(&line),over:AtomicBool::new(false),why:OnceLock::new(),words:Mutex::new(Some(tx))});
        lock(&self.jobs).insert(id.clone(),Some(job.clone()));
        let own=self.clone();
        thread::spawn(move||{
            let number=line["id"].clone();
            let mut end=catch_unwind(AssertUnwindSafe(||own.work(&job,line,words))).unwrap_or_else(|_|Err(UNCERTAIN.into())).unwrap_or_else(|e|json!({"error":e}));
            job.end("");
            end["pc"]=json!("end");end["id"]=number;
            (own.down)(end);
            lock(&own.jobs).insert(id,None);
        });
    }
    /// The person has only this much left. A prepared program goes on: an instrument could be left half-way.
    pub fn limit(&self,reach:Reach){self.stop(REVOKED,|need|need==Reach::All&&reach<need)}
    /// The desk is gone. What it runs here ends within ten seconds, whether it wants to or not.
    pub fn end(&self){
        self.stop(GONE,|_|true);
        let start=Instant::now();
        while lock(&self.jobs).values().any(Option::is_some)&&start.elapsed().as_secs()<8{thread::sleep(Duration::from_millis(30));}
        source::gone(&self.desk);
    }
    /// Somebody has said stop. That goes for the prepared programs of the conversation, too, whichever desk has begun them.
    pub fn halt(&self){for run in self.runs(){run.job.end(STOPPED)}}
    fn runs(&self)->Vec<Arc<Run>>{lock(&RUNS).iter().filter(|r|r.root==self.person.root&&r.scope==self.person.scope).cloned().collect()}
    fn stop(&self,why:&'static str,which:impl Fn(Reach)->bool){
        for job in lock(&self.jobs).values().flatten().filter(|j|which(j.need)){job.end(why)}
    }

    fn work(&self,job:&Arc<Job>,line:Value,words:Receiver<Value>)->Res<Value>{
        if !self.person.may(job.need){return Err(DENIED.into())}
        let id=&line["id"];
        let text=|k:&str|line[k].as_str().unwrap_or("");
        match text("pc"){
            "model"=>{
                let up=|mut news:Value|{news["id"]=id.clone();(self.down)(news)};
                Ok(match source::answer(&self.robot,&self.desk,&line["request"],&line["headers"],&job.over,&up){
                    Ok(())=>json!({}),
                    Err(no)=>{
                        let mut end=json!({"error":no.sentence,"status":no.status,"why":source::why(no.status)});
                        if let Some((status,body))=no.said{end["said"]=json!({"status":status,"body":body});}
                        end
                    }
                })
            }
            "programs"=>{
                let mut all:String=programs(&folder(&self.person.root,"instruments")?)?.iter().map(|(name,(_,about))|format!("{name}  {about}\n")).collect();
                for run in self.runs(){
                    let state=lock(&run.state);
                    if state.followed{continue}
                    all+=&format!("\n{} {}，{}。这时用 pc program {} 会接着看那一次，不会重新启动。\n",run.name,run.about(),if state.end.is_some(){"已经结束"}else{"还在运行"},run.name);
                }
                self.say(id,all);
                Ok(json!({"code":0}))
            }
            "run"=>self.logged("script",text("script"),|_|{
                let mut cmd=os::shell();
                // A Python script of the robot does not end over a letter that the code page of this PC lacks. Which one is used
                // stays as it is: programs here that read each other rely on it. A prepared program runs as its owner runs it,
                // also with Python 2, which does not know this form.
                cmd.current_dir(self.person.place()?).env("PYTHONIOENCODING",":backslashreplace");
                self.supervise(id,job,cmd,text("script").into(),line["seconds"].as_u64().unwrap_or(0))
            }),
            "program"=>self.program(id,job,text("name"),text("input")),
            "get"=>self.logged("get",text("path"),|_|self.fetch(id,job,&self.person.path(&line["path"])?)),
            "put"=>self.logged("put",text("path"),|_|self.store(id,job,&self.person.path(&line["path"])?,&line,&words)),
            _=>self.logged(&format!("mcp {}",text("server")),"",|row|self.server(id,job,text("server"),words,row)),
        }
    }
    fn say(&self,id:&Value,text:String){(self.down)(json!({"pc":"out","id":id,"text":text}))}
    /// Written before the start, so that a crash leaves a trace as well.
    fn logged(&self,name:&str,input:&str,work:impl FnOnce(&Value)->Res<Value>)->Res<Value>{
        let base=folder(&self.person.root,"machine-work")?;
        folder(&base,&self.person.scope)?;
        let row=json!({"by":self.person.actor,"program":name,"run":stamp().to_string()});
        let mut first=row.clone();
        first["input"]=json!(input);
        record(&base,first)?;
        let start=Instant::now();
        let result=work(&row);
        let mut last=row;
        last["exit"]=match &result{Ok(v)=>v["code"].clone(),Err(e)=>json!(e)};
        last["seconds"]=json!(start.elapsed().as_secs());
        let _=record(&base,last);
        result
    }
    fn program(&self,id:&Value,job:&Job,name:&str,input:&str)->Res<Value>{
        let run=match self.runs().into_iter().find(|r|r.name==name&&!std::mem::replace(&mut lock(&r.state).followed,true)){
            Some(run)=>{
                self.say(id,format!("没有重新启动。{name} {}，下面是那一次的输出：\n",run.about()));
                run
            }
            None=>{
                let own=Arc::new(Job{need:job.need,over:AtomicBool::new(false),why:OnceLock::new(),words:Mutex::new(None)});
                let run=Arc::new(Run{root:self.person.root.clone(),scope:self.person.scope.clone(),name:name.into(),input:input.into(),began:Instant::now(),job:own,
                    state:Mutex::new(State{followed:true,..State::default()})});
                lock(&RUNS).push(run.clone());
                let (into,own)=(run.clone(),run.clone());
                let hands=Self::new(self.robot.clone(),self.desk.clone(),self.person.clone(),Arc::new(move|line|into.print(line["text"].as_str().unwrap_or(""))));
                thread::spawn(move||{
                    let end=catch_unwind(AssertUnwindSafe(||hands.execute(&own.job,&own.name,&own.input))).unwrap_or_else(|_|Err(UNCERTAIN.into()));
                    lock(&own.state).end=Some(end);
                });
                run
            }
        };
        let mut seen=0;
        loop{
            let (text,end)={
                let state=lock(&run.state);
                let new=state.count-std::mem::replace(&mut seen,state.count);
                (state.said[state.said.len().saturating_sub(new)..].to_owned(),state.end.clone())
            };
            if !text.is_empty(){self.say(id,text)}
            if let Some(end)=end{
                lock(&RUNS).retain(|r|!Arc::ptr_eq(r,&run));
                return end
            }
            if job.over(){
                if job.why()!=STOPPED{lock(&run.state).followed=false;return Err(job.why())}
                run.job.end(STOPPED);
            }
            thread::sleep(Duration::from_millis(40));
        }
    }
    fn execute(&self,job:&Arc<Job>,name:&str,input:&str)->Res<Value>{
        // Everybody else in LabTwin sees that this robot is at work.
        let _lease=job_lease(&self.person.root,false)?;
        let all=programs(&folder(&self.person.root,"instruments")?)?;
        // The file comes from the folder. What the brain wrote is only its input.
        let (path,_)=all.get(name).ok_or_else(||format!("没有名为 {name} 的实验程序。现有的：{}。",all.keys().map(String::as_str).collect::<Vec<_>>().join("、")))?;
        let input:Value=serde_json::from_str(if input.trim().is_empty(){"{}"}else{input}).ok().filter(Value::is_object).ok_or("程序的输入必须是一个 JSON 对象。")?;
        let input=ascii(&input.to_string());
        // Each run finds an empty folder. One that is still empty after the next start of this PC goes: until then the program, or
        // what it has left running, can still want to save something there.
        let all=folder(&self.person.root,&format!("machine-work/{}",self.person.scope))?;
        for old in fs::read_dir(&all).into_iter().flatten().flatten(){
            let made=old.file_name().to_str().and_then(|n|n.strip_prefix("task-")?.parse::<u128>().ok());
            if made.is_some_and(|at|at<os::started().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()){let _=fs::remove_dir(old.path());}
        }
        let own=folder(&all,&format!("task-{}",stamp()))?;
        self.logged(name,&input,|_|{
            let mut cmd=os::program(path)?;
            cmd.current_dir(&own).env("LABTWIN_OUTPUT_DIR",&own);
            let result=self.supervise(&Value::Null,job,cmd,input.clone(),0);
            let files=files(&own);
            if !files.is_empty(){self.say(&Value::Null,format!("\n程序保存的文件：\n{}\n",files.join("\n")))}
            result
        })
    }
    /// Until it ends, or has to.
    fn supervise(&self,id:&Value,job:&Arc<Job>,mut cmd:Command,input:String,seconds:u64)->Res<Value>{
        if job.over(){return Err(job.why())}
        let mut held=Held::start(cmd.env("PYTHONUNBUFFERED","1")).map_err(|e|format!("{UNAVAILABLE}{e}"))?;
        let (Some(mut to),Some(out),Some(err))=(held.child.stdin.take(),held.child.stdout.take(),held.child.stderr.take())else{return Err(UNAVAILABLE.into())};
        thread::spawn(move||{let _=to.write_all(input.as_bytes());});
        let pipes=[self.print(id,job,out),self.print(id,job,err)];
        let start=Instant::now();
        let late=||seconds>0&&start.elapsed().as_secs()>=seconds;
        while !held.wait(Duration::from_millis(40))&&!job.over()&&!late(){}
        let code=held.child.try_wait().map_err(|_|UNCERTAIN)?.map(|s|json!({"code":s.code().unwrap_or(-1)}));
        if code.is_some(){held.leave()}else{held.end()}
        settle(&pipes);
        code.ok_or_else(||if job.over(){job.why()}else{format!("运行了 {seconds} 秒还没有结束，已按给定的时限中止。已经执行的部分不会撤销。")})
    }
    /// What it prints goes to the desk as it comes. What it has left running goes on printing, and must find somebody who reads.
    fn print(&self,id:&Value,job:&Arc<Job>,mut pipe:impl Read+Send+'static)->thread::JoinHandle<()>{
        let (down,id,job)=(self.down.clone(),id.clone(),job.clone());
        thread::spawn(move||{
            let (mut open,mut buf)=(Vec::new(),[0;32<<10]);
            loop{
                let n=pipe.read(&mut buf).unwrap_or(0);
                open.extend_from_slice(&buf[..n]);
                let text=letters(&mut open,n==0);
                if !text.is_empty()&&!job.over(){down(json!({"pc":"out","id":id,"text":text}))}
                if n==0{break}
            }
        })
    }
    fn fetch(&self,id:&Value,job:&Job,path:&Path)->Res<Value>{
        let failed=|e:std::io::Error|format!("读不了 {}：{e}",path.display());
        if path.is_dir(){return Err(format!("{} 是文件夹。请先打包成一个文件。",path.display()))}
        let mut file=fs::File::open(path).map_err(failed)?;
        loop{
            let mut part=Vec::new();
            (&mut file).take(PART as u64).read_to_end(&mut part).map_err(failed)?;
            if job.over(){return Err(job.why())}
            if part.is_empty(){return Ok(json!({"code":0}))}
            (self.down)(json!({"pc":"data","id":id,"data":STANDARD.encode(part)}));
        }
    }
    /// The file appears at its place once it is complete.
    fn store(&self,id:&Value,job:&Job,path:&Path,first:&Value,words:&Receiver<Value>)->Res<Value>{
        let failed=|e:std::io::Error|format!("写不了 {}：{e}",path.display());
        if path.is_dir(){return Err(format!("{} 是文件夹。请写明文件名。",path.display()))}
        let part=path.with_file_name(format!(".labtwin-{}.part",stamp()));
        let mut file=fs::File::create_new(&part).map_err(failed)?;
        let mut all=||{
            let (mut line,mut size)=(first.clone(),0);
            loop{
                let data=STANDARD.decode(line["data"].as_str().unwrap_or("")).map_err(|_|UNCERTAIN)?;
                file.write_all(&data).map_err(failed)?;
                size+=data.len();
                if line["more"]!=true{break}
                line=words.recv().map_err(|_|job.why())?;
            }
            file.sync_all().map_err(failed)?;
            Ok(size)
        };
        let result:Res<usize>=all();
        drop(file);
        let size=result.and_then(|size|fs::rename(&part,path).map(|_|size).map_err(failed)).inspect_err(|_|{let _=fs::remove_file(&part);})?;
        self.say(id,format!("{} ({size} bytes)\n",path.display()));
        Ok(json!({"code":0}))
    }
    /// The program belongs to this desk. Its messages pass in both directions as they are.
    fn server(&self,id:&Value,job:&Arc<Job>,name:&str,words:Receiver<Value>,row:&Value)->Res<Value>{
        let mut held=Held::start(&mut servers::command(name)?).map_err(|e|format!("没能启动 MCP 服务器 {name}：{e}"))?;
        let (Some(mut to),Some(out),Some(err))=(held.child.stdin.take(),held.child.stdout.take(),held.child.stderr.take())else{return Err(UNAVAILABLE.into())};
        let said=tail(err);
        let (down,up)=(self.down.clone(),id.clone());
        let read=thread::spawn(move||{
            let mut from=BufReader::new(out);
            loop{
                let mut line=Vec::new();
                if !(&mut from).take(MESSAGE).read_until(b'\n',&mut line).is_ok_and(|n|n>0&&line.ends_with(b"\n")){break}
                let text=String::from_utf8_lossy(line.trim_ascii());
                if !text.is_empty(){down(json!({"pc":"line","id":up,"text":text}))}
            }
        });
        let (base,mut row,own)=(folder(&self.person.root,"machine-work")?,row.clone(),job.clone());
        thread::spawn(move||for line in words{
            let text=line["text"].as_str().unwrap_or("").trim();
            // Each use of a tool leaves a trace, too.
            if let Ok(call)=serde_json::from_str::<Value>(text)&&call["method"]=="tools/call"{
                row["input"]=json!(call["params"].to_string());
                if record(&base,row.clone()).is_err(){own.end(UNLOGGED);break}
            }
            if writeln!(to,"{text}").is_err(){break}
        });
        while !held.wait(Duration::from_millis(40))&&!job.over()&&!read.is_finished(){}
        let asked=job.over();
        // Nobody speaks to it any more. That is how it learns that it should end.
        job.end("");
        held.wait(Duration::from_secs(5));
        let code=held.child.try_wait().ok().flatten().and_then(|s|s.code());
        drop(held);
        settle(&[read]);
        if asked{return Err(job.why())}
        let why=servers::last(&lock(&said));
        Err(format!("MCP 服务器 {name} 已断开{}。{why}",code.map_or(String::new(),|n|format!("，退出代码 {n}"))))
    }
}

/// The last words of a program that has ended. What it has left running can keep its pipes open for longer.
fn settle(pipes:&[thread::JoinHandle<()>]){
    let ended=Instant::now();
    while !pipes.iter().all(|p|p.is_finished())&&ended.elapsed().as_secs()<2{thread::sleep(Duration::from_millis(15));}
}
fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{m.lock().unwrap_or_else(|e|e.into_inner())}
/// The time as a number that nobody else here gets.
fn stamp()->u128{
    static LAST:Mutex<u128>=Mutex::new(0);
    let mut last=lock(&LAST);
    *last=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos().max(*last+1);
    *last
}
fn folder(dir:&Path,key:&str)->Res<PathBuf>{
    let p=workspace::child(dir,key)?;
    fs::create_dir_all(&p).map_err(|_|IO)?;
    workspace::check_link(&p)?;
    Ok(p)
}
/// The files in a folder and below it, for somebody who may want to fetch them.
fn files(top:&Path)->Vec<String>{
    let (mut all,mut look)=(Vec::new(),vec![top.to_owned()]);
    while let Some(dir)=look.pop(){
        for p in fs::read_dir(dir).into_iter().flatten().flatten().map(|e|e.path()).filter(|p|workspace::check_link(p).is_ok()){
            if p.is_dir(){look.push(p)}else{all.push(p.display().to_string())}
        }
    }
    all.sort();
    if all.len()>200{all.truncate(200);all.push(format!("…（其余在 {} 里）",top.display()))}
    all
}
/// What the owner has put into the robot's folder of prepared programs.
pub(crate) fn prepared(root:&Path)->bool{
    workspace::child(root,"instruments").ok().filter(|p|p.is_dir()).and_then(|p|programs(&p).ok()).is_some_and(|all|!all.is_empty())
}
fn programs(path:&Path)->Res<BTreeMap<String,(PathBuf,String)>>{
    let mut result=BTreeMap::new();
    for file in fs::read_dir(path).map_err(|_|IO)?{
        let p=file.map_err(|_|IO)?.path();
        if !os::is_program(&p){continue}
        let Some(id)=p.file_name().and_then(|s|s.to_str())else{continue};
        if id.len()>160||id.starts_with('.')||id.chars().any(|c|c.is_control())||!p.is_file()||workspace::check_link(&p).is_err(){continue}
        let mut description=String::new();
        let mut buffer=[0;2048];
        if let Ok(mut f)=fs::File::open(&p)&&let Ok(n)=f.read(&mut buffer){
            for line in String::from_utf8_lossy(&buffer[..n]).trim_start_matches('\u{feff}').lines().take(5){
                if let Some(s)=line.trim().strip_prefix("# LabTwin:"){
                    description=crate::output::clean(s).chars().take(480).collect();
                    break
                }
            }
        }
        result.insert(id.to_owned(),(p,description));
        if result.len()>100{return Err("实验程序过多，请在本机整理程序目录。".into())}
    }
    Ok(result)
}
/// The name of this PC's time zone now, such as Asia/Shanghai. Empty: unknown.
pub fn zone()->String{
    os::zone().filter(|name|name.bytes().all(|c|c.is_ascii_alphanumeric()||b"/_+-".contains(&c))).unwrap_or_default()
}
/// The owner's record of what ran on this PC. One earlier file is kept.
fn record(base:&Path,mut row:Value)->Res<()>{
    static ONE:Mutex<()>=Mutex::new(());
    if let Some(text)=row["input"].as_str(){row["input"]=json!(text.chars().take(200_000).collect::<String>())}
    let _one=lock(&ONE);
    row["at"]=json!(os::local_time());
    let path=workspace::child(base,"history.log")?;
    if fs::metadata(&path).is_ok_and(|m|m.len()>=LOG_LIMIT){
        let _=fs::rename(&path,workspace::child(base,"history.old.log")?);
    }
    fs::OpenOptions::new().create(true).append(true).open(path)
        .and_then(|mut f|{f.write_all(format!("{row}\n").as_bytes())?;f.sync_all()}).map_err(|_|UNLOGGED.into())
}
/// What can be read of the bytes so far. A line in the code page of this PC can only be recognized as a whole, the beginning of one
/// in UTF-8 at once: a bar that grows, or a question. Lines end as they do in a desk.
fn letters(open:&mut Vec<u8>,over:bool)->String{
    let lines=if over{open.len()}else{open.iter().rposition(|b|*b==b'\n').map_or(0,|n|n+1)};
    let mut text:String=open.drain(..lines).collect::<Vec<_>>().split_inclusive(|b|*b==b'\n').map(os::words).collect();
    let ready=match std::str::from_utf8(open){
        Err(e) if e.error_len().is_some()=>if open.len()>PART{open.len()}else{0},
        Err(e)=>e.valid_up_to(),
        Ok(s)=>s.strip_suffix('\r').unwrap_or(s).len()
    };
    text+=&os::words(&open.drain(..ready).collect::<Vec<_>>());
    text.replace('\0',"").replace("\r\n","\n")
}
/// A JSON in letters that every code page has. A PowerShell program reads its input in the one of the PC.
fn ascii(json:&str)->String{
    json.chars().map(|c|if c.is_ascii(){c.into()}else{c.encode_utf16(&mut [0;2]).iter().map(|unit|format!("\\u{unit:04x}")).collect::<String>()}).collect()
}

#[cfg(test)]
#[path="pc_tests.rs"] pub(crate) mod tests;
