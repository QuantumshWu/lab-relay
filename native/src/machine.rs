//! What a person of the chat does on this PC. Only the grant on disk decides who may. It is looked at for every request, and
//! again and again while something runs. There is no list of programs and no confirmation: a script, a prepared program,
//! an MCP server (mcp.rs), or a Codex or Claude Code of the owner that works here itself (computer.rs). No TCP listener, no direct chat command.
use super::{computer,workspace,Res};
use base64::{Engine,engine::general_purpose::STANDARD};
use serde_json::{Value,json};
use std::{collections::{BTreeMap,BTreeSet,VecDeque},fs,io::{Read,Write},path::{Path,PathBuf},process::{Command,Stdio},
    sync::{Arc,Condvar,Mutex,atomic::{AtomicBool,Ordering}},thread,time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
use crate::os::{self,Tree};
use workspace::Reach;

pub(super) const IO:&str="本机工作目录不可用。";
const PROGRAM:&str="请先列出已接入的实验程序，按返回的程序名和输入格式调用。";
const UNAVAILABLE:&str="本机程序未能启动，请检查本机安装与账号权限。";
pub(super) const UNCERTAIN:&str="无法确认本机任务结果。请先核对实验状态，不要自动重复操作。";
const DENIED:&str="沙盒隔离已开启，或当前发言者没有使用这台电脑的权限。";
pub(super) const REVOKED:&str="沙盒隔离已重新开启，或当前发言者的权限已取消，电脑上的这个任务已中止。已执行的部分不会撤销，请先核对当前状态，不要自动重复操作。";
const UNLOGGED:&str="无法写入本机操作记录，任务没有执行。请检查磁盘空间和机器人目录的访问权限。";
pub(super) const NOT_YET:&str="已按要求停止，还没有开始做。";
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
/// A conversation goes on step by step. A shorter break belongs to its work.
const BREAK:Duration=Duration::from_secs(120);
/// So long after its last step a round counts as under way, if nobody has said that it is over.
const ROUND:Duration=Duration::from_secs(1200);
/// So much of what a script has printed is shown while it runs.
const SO_FAR:usize=4000;
/// A robot that has not been renewed yet asks for this time limit and takes less at once.
const EARLIER:u64=180;

/// One request of the chat, after the checks of runner.rs. `client` is the Codex or Claude Code that is asked for, `chat` the
/// conversation so far for a sub-agent.
pub(super) struct Order{
    pub root:PathBuf,pub scope:String,pub actor:String,pub target:String,pub task:String,pub text:String,pub chat:String,
    pub folder:String,pub files:Value,pub seconds:u64,pub client:(String,String,Value),
}
impl Order{
    pub fn allowed(&self)->bool{
        let least=if self.target=="instrument"{Reach::Programs}else{Reach::All};
        workspace::execution(&self.root,&self.actor).is_ok_and(|(_,reach,_)|reach>=least)
    }
    /// The file of the rights may just be replaced by another change.
    pub fn still(&self)->bool{self.allowed()||{thread::sleep(Duration::from_millis(300));self.allowed()}}
    pub fn person(&self)->Person{(self.root.clone(),self.actor.clone())}
    /// For the moment before something begins, which can come long after the order: what to say if it must not any more.
    pub fn off(&self,work:&Work,exit:&mut Value)->Res<Option<Value>>{
        if work.stopped(){*exit=json!("stopped");return Ok(Some(stopped(NOT_YET)))}
        if !self.still(){*exit=json!("revoked");return Err(REVOKED.into())}
        Ok(None)
    }
    /// What it occupies, for other conversations. What is said to it and what it sets are for this one only.
    fn about(&self)->String{
        let ask=serde_json::from_str::<Value>(&self.text).unwrap_or(Value::Null);
        let own=|k:&str|ask[k].as_str().unwrap_or("");
        let text=match self.target.as_str(){
            "computer"=>format!("{} {}",if self.client.0=="codex"{"Codex"}else{"Claude Code"},self.folder),
            "mcp"=>format!("MCP {} {}",own("server"),if own("op")=="call"{own("tool")}else{own("op")}),
            "instrument"=>own("program").into(),
            _=>"a script".into()
        };
        visible(&text).chars().take(200).collect()
    }
    fn budget(&self)->usize{if self.seconds==EARLIER{2*1024*1024}else{PARCEL}}
}
/// The robot and who has asked it.
pub(super) type Person=(PathBuf,String);
/// Whether somebody may use everything on this PC. A connection that waits for its next use belongs to such people only.
pub(super) fn entitled((root,actor):&Person)->bool{
    let now=||workspace::execution(root,actor).is_ok_and(|(_,reach,_)|reach>=Reach::All);
    now()||{thread::sleep(Duration::from_millis(300));now()}
}
/// Whether the person still has the right, looked at every second. It is gone once it was missing twice in a row: the file may
/// just be replaced by another change.
pub(super) struct Right<'a>{order:&'a Order,looked:Instant,missing:u8}
impl<'a> Right<'a>{
    pub fn of(order:&'a Order)->Self{Self{order,looked:Instant::now(),missing:0}}
    pub fn gone(&mut self)->bool{
        if self.missing<2&&self.looked.elapsed().as_secs()>=1{
            self.looked=Instant::now();
            self.missing=if self.order.allowed(){0}else{self.missing+1};
        }
        self.missing>1
    }
}

/// Work on this PC. It belongs to this process and not to the connection that asked for it. So an interruption of the chat
/// never cuts it off, and its result waits here until the robot asks for it again.
#[derive(Default)]
pub(super) struct Work{pub stop:AtomicBool,tree:Mutex<Option<Arc<Tree>>>,state:Mutex<State>,changed:Condvar}
#[derive(Default)]
struct State{words:VecDeque<String>,shown:Value,over:bool,result:Option<Res<Value>>,ended:Option<Instant>}
impl Work{
    /// What has to end if it does not stop by itself.
    pub fn runs(&self,tree:Arc<Tree>){*self.tree.lock().unwrap()=Some(tree)}
    fn done(&self)->bool{self.state.lock().unwrap().result.is_some()}
    /// Until when it has worked.
    fn last(&self)->Instant{self.state.lock().unwrap().ended.unwrap_or_else(Instant::now)}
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
        s.over=true;s.result=Some(result);s.ended=Some(Instant::now());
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
/// `since`: when the conversation has begun to work here without a longer break.
struct Entry{scope:String,task:String,target:String,about:String,since:String,work:Arc<Work>}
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
        let since=all.iter().rev().find(|e|e.scope==order.scope&&e.work.last().elapsed()<BREAK).map(|e|e.since.clone()).unwrap_or_else(os::local_time);
        all.push(Entry{scope:order.scope.clone(),task:order.task.clone(),target:order.target.clone(),about:order.about(),since,work:work.clone()});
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
            if order.target=="instrument"&&serde_json::from_str::<Value>(&order.text).is_ok_and(|v|v["op"]=="list"){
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
/// The conversations whose round is under way: their model thinks, or waits for what it has begun. The model's answer and the
/// robot itself say when one is over.
static ROUNDS:Mutex<BTreeMap<String,Instant>>=Mutex::new(BTreeMap::new());
/// At every step of the model, and at the end however that came (model.rs).
pub(crate) fn round(scope:&str,open:bool){
    let mut all=ROUNDS.lock().unwrap();
    all.retain(|_,at|at.elapsed()<ROUND);
    if open{all.insert(scope.into(),Instant::now());}else{all.remove(scope);}
}
/// Whether this conversation is in the middle of a round, or something of it still runs here.
pub(crate) fn at_work(scope:&str)->bool{
    ROUNDS.lock().unwrap().get(scope).is_some_and(|at|at.elapsed()<ROUND)||
        TASKS.lock().unwrap().iter().any(|e|e.scope==scope&&!e.work.done())
}
/// The other conversations of this robot on this PC, for somebody who may want the same device. Those at work: since when, and all
/// that runs there now, or the last thing if they are between two steps. And the MCP servers that a connection of theirs has open,
/// also if it only rests. None: null. `all`: not only the prepared programs.
pub(crate) fn elsewhere(scope:&str,all:bool)->Value{
    let open=if all{computer::open(scope)}else{BTreeMap::new()};
    let tasks=TASKS.lock().unwrap();
    let mut list=BTreeMap::<&str,Value>::new();
    for e in tasks.iter().filter(|e|e.scope!=scope&&(all||e.target=="instrument")&&e.work.last().elapsed()<BREAK){
        let v=list.entry(&e.scope).or_insert_with(||json!({"runs":[]}));
        v["since"]=json!(e.since);
        if e.work.done(){v["last"]=json!(e.about)}else if let Some(runs)=v["runs"].as_array_mut(){runs.push(json!(e.about))}
    }
    for (of,(servers,since)) in &open{
        let v=list.entry(of).or_insert_with(||json!({}));
        if let Some(t)=since{v["rests_since"]=json!(t)}else if v["since"].is_null(){v["at_work"]=json!(true)}
        v["mcp_open"]=json!(servers);
    }
    for v in list.values_mut(){
        let none=v["runs"].as_array().is_none_or(Vec::is_empty);
        if let Some(v)=v.as_object_mut(){v.remove(if none{"runs"}else{"last"});}
    }
    if list.is_empty(){Value::Null}else{list.into_values().collect()}
}
pub(super) fn stopped(note:&str)->Value{json!({"stopped":true,"note":note})}
/// The robot is stopped or removed: what it does here ends with it, within ten seconds and whether it wants to or not.
pub(crate) fn end_all(){
    let all:Vec<_>=TASKS.lock().unwrap().iter().filter(|e|!e.work.done()).map(|e|e.work.clone()).collect();
    for work in &all{work.stop.store(true,Ordering::Release)}
    let closing=thread::spawn(computer::end_all);
    let start=Instant::now();
    while all.iter().any(|w|!w.done())&&start.elapsed().as_secs()<8{thread::sleep(Duration::from_millis(100));}
    for work in all.iter().filter(|w|!w.done()){if let Some(tree)=work.tree.lock().unwrap().as_ref(){tree.end()}}
    let _=closing.join();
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
pub(super) fn record(base:&Path,mut row:Value)->Res<()>{
    static ONE:Mutex<()>=Mutex::new(());
    if let Some(text)=row["input"].as_str().map(visible){row["input"]=json!(text)}
    let _one=ONE.lock().unwrap_or_else(|e|e.into_inner());
    row["at"]=json!(os::local_time());
    let path=workspace::child(base,"history.log")?;
    if fs::metadata(&path).is_ok_and(|m|m.len()>=LOG_LIMIT){
        let _=fs::rename(&path,workspace::child(base,"history.old.log")?);
    }
    fs::OpenOptions::new().create(true).append(true).open(path)
        .and_then(|mut f|{f.write_all(format!("{row}\n").as_bytes())?;f.sync_all()}).map_err(|_|UNLOGGED.into())
}
/// What a program wrote, without the lines that carry a password or a key, and without the values that are named like one further
/// on in a line. Paths and addresses stay, the next step needs them.
pub(super) fn visible(text:&str)->String{
    let mut filter=Filter::default();
    text.lines().filter_map(|line|filter.line(line)).collect::<Vec<_>>().join("\n").trim().to_owned()
}
/// `key`: below the first line of a private key.
#[derive(Default,Clone)]
struct Filter{key:bool}
impl Filter{
    fn line(&mut self,line:&str)->Option<String>{
        let (own,low)=(line.trim(),line.to_ascii_lowercase());
        self.key&=own.bytes().all(|b|b.is_ascii_alphanumeric()||b"+/=".contains(&b))||own.starts_with("Proc-Type:")||own.starts_with("DEK-Info:");
        if self.key{return None}
        self.key=low.contains("private key-----")&&low.contains("-----begin");
        if workspace::looks_private(line){return Some("〔这一行含有密码或密钥，没有传出〕".into())}
        let mut line:String=line.chars().filter(|c|!c.is_control()||*c=='\t').collect();
        for value in workspace::secrets(&line).into_iter().rev(){line.replace_range(value,"〔已隐去〕")}
        Some(line)
    }
}
/// Lines with their numbers.
#[derive(Default)]
struct Lines{all:VecDeque<(usize,String)>,size:usize}
impl Lines{
    fn put(&mut self,line:(usize,String)){self.size+=line.1.len()+1;self.all.push_back(line)}
    fn took(&mut self,line:Option<(usize,String)>)->Option<(usize,String)>{self.size-=line.as_ref().map_or(0,|l|l.1.len()+1);line}
    /// The first one, if it is older than this number.
    fn old(&mut self,n:usize)->usize{
        let line=self.all.pop_front_if(|l|l.0<n);
        self.took(line).map_or(0,|l|l.1.len()+1)
    }
}
/// What a program has printed. A carriage return ends a line as well, because devices end their answers with it. In a window
/// the next line is written over such a one, as in the bar of a download: of these (`over`) at most a quarter of the room is
/// kept, and they go first when it gets short. Of the others the beginning and the end stay, because the end says how it went.
#[derive(Default)]
struct Said{open:Vec<u8>,back:bool,filter:Filter,count:usize,first:Lines,over:Lines,last:Lines,gone:usize,bars:usize,cut:bool}
impl Said{
    fn add(&mut self,data:&[u8],room:usize){
        for part in data.split_inclusive(|b|b"\r\n".contains(b)){
            self.open.extend_from_slice(part);
            let most=room-self.first.size;
            if self.open.len()>most{self.open.truncate(most);self.cut=true}
            if !part.ends_with(b"\r")&&!part.ends_with(b"\n"){continue}
            // The end of a line can consist of several signs, in UTF-16 with a zero between them.
            let more=self.back&&self.open.iter().all(|b|b"\r\n\0".contains(b));
            self.back=part.ends_with(b"\r");
            let line=if more{
                self.open.clear();
                if self.back{continue}
                // Nothing is written over that one, its end had only not come completely.
                let line=self.over.all.pop_back_if(|l|l.0==self.count);
                self.over.took(line)
            }else{
                let line=self.filter.line(&os::words(self.open.trim_ascii_end()));
                self.open.clear();
                self.count+=usize::from(line.is_some());
                line.map(|l|(self.count,l))
            };
            let Some(line)=line else{continue};
            let begins=self.last.all.is_empty()&&self.first.size+line.1.len()<room/4;
            (if self.back{&mut self.over}else if begins{&mut self.first}else{&mut self.last}).put(line);
            // The newest one stays in any case.
            loop{
                let full=self.first.size+self.over.size+self.last.size>room;
                let bar=if full||self.over.size>room/4{self.over.old(self.count)}else{0};
                let n=if bar==0&&full{self.last.old(self.count)}else{0};
                if bar+n==0{break}
                self.bars+=bar;self.gone+=n;self.cut=true;
            }
        }
    }
    fn text(&self)->String{
        let mut all:Vec<_>=[&self.first,&self.over,&self.last].into_iter().flat_map(|l|&l.all).collect();
        all.sort_by_key(|l|l.0);
        let size=(self.gone+self.bars).div_ceil(1024);
        let mut note=match (self.gone,self.bars){
            (0,0)=>None,
            (0,_)=>Some(format!("〔这里省略了约 {size} KB 只以回车结尾的行，例如进度条。需要全部时让脚本写进文件〕\n")),
            _=>Some(format!("〔这里省略了约 {size} KB。需要全部时让脚本写进文件〕\n"))
        };
        let after=self.last.all.front().filter(|_|self.gone>0).map(|l|l.0);
        let (mut text,mut next)=(String::new(),1);
        for (n,line) in all{
            if after.map_or(*n>next,|at|*n==at)&&let Some(note)=note.take(){text+=&note}
            next=n+1;
            text+=line;text.push('\n');
        }
        // The line that has no end yet.
        text+=&self.filter.clone().line(&os::words(self.open.trim_ascii_end())).unwrap_or_default();
        text.trim().to_owned()
    }
}
/// A folder of its own for every task: what came from the chat, and what goes there.
pub(super) struct Place{pub base:PathBuf,pub run:String,pub came:PathBuf,pub goes:PathBuf,pub names:Vec<String>}
impl Place{
    fn make(order:&Order)->Res<Self>{
        static SWEPT:Mutex<BTreeSet<PathBuf>>=Mutex::new(BTreeSet::new());
        let base=folder(&order.root,"machine-work")?;
        let run=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let all=folder(&base,&order.scope)?;
        if SWEPT.lock().unwrap().insert(all.clone()){Self::sweep(&all)}
        let own=workspace::child(&all,&format!("task-{run}"))?;
        let (came,goes)=(own.join("in"),own.join("out"));
        // The one of a call to an MCP server comes with the first file. No program is told about it.
        if order.target!="mcp"{folder(&own,"in")?;folder(&own,"out")?;}
        let mut names=Vec::new();
        for (name,data) in order.files.as_object().into_iter().flatten(){
            if name.is_empty()||name.len()>160||name.starts_with('.')||name.chars().any(|c|c.is_control()||r#"\/:*?"<>|"#.contains(c)){return Err(IO.into())}
            let data=data.as_str().and_then(|s|STANDARD.decode(s).ok()).ok_or(IO)?;
            fs::write(workspace::child(&came,name)?,data).map_err(|_|IO)?;
            names.push(name.clone());
        }
        Ok(Self{base,run:run.to_string(),came,goes,names})
    }
    /// An empty one goes once this PC has been started anew. Until then a task, or what one has left running, can still want to
    /// save something there, however long it takes.
    fn sweep(all:&Path){
        let started=os::started().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        for own in fs::read_dir(all).into_iter().flatten().flatten(){
            let made=own.file_name().to_str().and_then(|n|n.strip_prefix("task-")?.parse::<u128>().ok());
            if made.is_some_and(|at|at<started){for dir in [own.path().join("in"),own.path().join("out"),own.path()]{let _=fs::remove_dir(dir);}}
        }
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
    let place=Place::make(order)?;
    // Every script of a conversation begins in the same folder. What one leaves there the next one finds. A prepared program
    // finds an empty one.
    let begins=if order.target=="windows"{folder(&place.base,&order.scope)?}else{place.goes.parent().ok_or(IO)?.into()};
    let mut name=order.client.0.clone();
    if order.target=="mcp"{name="mcp".into()}
    let prepared=if matches!(order.target.as_str(),"computer"|"mcp"){None}else{
        let (cmd,input,program)=command(order)?;
        name=program;
        Some((cmd,input))
    };
    // Written before the start, so that a crash leaves a trace as well.
    let row=json!({"by":order.actor,"program":name,"run":place.run});
    let mut first=row.clone();
    first["input"]=json!(prepared.as_ref().map_or(&order.text,|p|&p.1));
    record(&place.base,first)?;
    let start=Instant::now();
    let mut exit=json!("unknown");
    let mut result=match prepared{
        Some((mut cmd,input))=>{
            cmd.env("LABTWIN_OUTPUT_DIR",&place.goes).env("LABTWIN_INPUT_DIR",&place.came)
                .env("LABTWIN_INSTRUMENTS",folder(&order.root,"instruments")?).current_dir(begins)
                .env("PYTHONUNBUFFERED","1");
            // A Python script of the robot does not end over a letter that the code page of this PC lacks. Which one is used stays
            // as it is: programs here that read each other rely on it. A prepared program runs as its owner runs it, also with
            // Python 2, which does not know this form.
            if order.target=="windows"{cmd.env("PYTHONIOENCODING",":backslashreplace");}
            supervise(cmd,if order.target=="windows"{input}else{ascii(&input)},order,work,&mut exit)
        }
        None=>computer::task(order,&place,work,&mut exit),
    };
    if let Ok(v)=&mut result{v["folder"]=json!(place.goes);v["target"]=json!(order.target)}
    let mut last=row;
    last["exit"]=exit;last["seconds"]=json!(start.elapsed().as_secs());
    let _=record(&place.base,last);
    result
}
/// A JSON in letters that every code page has. A PowerShell program reads its input in the one of the PC.
fn ascii(json:&str)->String{
    json.chars().map(|c|if c.is_ascii(){c.into()}else{c.encode_utf16(&mut [0;2]).iter().map(|unit|format!("\\u{unit:04x}")).collect::<String>()}).collect()
}
fn command(order:&Order)->Res<(Command,String,String)>{
    // The name of this way in the robot's files, on every system.
    if order.target=="windows"{
        return Ok((os::shell(),order.text.clone(),"windows".into()))
    }
    let req:Value=serde_json::from_str(&order.text).map_err(|_|PROGRAM)?;
    if req["op"]!="run"||!req["input"].is_object()&&!req["input"].is_null(){return Err(PROGRAM.into())}
    // The file comes from the folder. What the model wrote is only its input.
    let name=req["program"].as_str().ok_or(PROGRAM)?.to_owned();
    let entries=programs(&folder(&order.root,"instruments")?)?;
    let (path,_)=entries.get(&name).ok_or(PROGRAM)?;
    Ok((os::program(path)?,if req["input"].is_null(){"{}".into()}else{req["input"].to_string()},name))
}
/// What a pipe brings, readable at any time. A program that was left running can hold it open.
fn listen(mut pipe:impl Read+Send+'static,room:usize)->(Arc<Mutex<Said>>,thread::JoinHandle<()>){
    let said=Arc::new(Mutex::new(Said::default()));
    let into=said.clone();
    (said,thread::spawn(move||{
        let mut buf=[0;8192];
        while let Ok(n)=pipe.read(&mut buf){
            if n==0{break}
            into.lock().unwrap().add(&buf[..n],room);
        }
    }))
}
fn supervise(mut cmd:Command,input:String,order:&Order,work:&Work,exit:&mut Value)->Res<Value>{
    if let Some(v)=order.off(work,exit)?{return Ok(v)}
    let mut child=os::quiet(&mut cmd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|_|{*exit=json!("not started");UNAVAILABLE})?;
    let Some(tree)=Tree::of(&child).map(Arc::new)else{let _=child.kill();let _=child.wait();return Err(UNAVAILABLE.into())};
    work.runs(tree.clone());
    let mut stdin=child.stdin.take().ok_or(UNCERTAIN)?;
    let (out,a)=listen(child.stdout.take().ok_or(UNCERTAIN)?,OUTPUT);
    let (err,b)=listen(child.stderr.take().ok_or(UNCERTAIN)?,OUTPUT/8);
    thread::spawn(move||{let _=stdin.write_all(input.as_bytes());});
    let start=Instant::now();
    let mut right=Right::of(order);
    let mut looked=start;
    let status=loop{
        if let Some(status)=child.try_wait().map_err(|_|UNCERTAIN)?{break Some(status)}
        // A prepared program goes on without the right: an instrument could be left half-way.
        let gone=order.target!="instrument"&&right.gone();
        let late=order.seconds>0&&start.elapsed().as_secs()>=order.seconds;
        if gone||late||work.stopped(){
            tree.end();
            let _=child.kill();let _=child.wait();
            *exit=json!(if gone{"revoked"}else if late{"timeout"}else{"stopped"});
            if gone{return Err(REVOKED.into())}
            if late{return Err(UNCERTAIN.into())}
            break None
        }
        // What it has printed so far, for the model that waits for it.
        if looked.elapsed().as_secs()>=1{
            looked=Instant::now();
            // Warnings and the bars of a program come on the second channel.
            let said=[(&out,SO_FAR),(&err,SO_FAR/4)].map(|(from,most)|computer::tail(&from.lock().unwrap().text(),most)).join("\n");
            if !said.trim().is_empty(){work.show(json!({"output":said.trim()}))}
        }
        thread::sleep(Duration::from_millis(40));
    };
    // What it has left running keeps the pipes open. The rest of its own words is there by then.
    let ended=Instant::now();
    while !(a.is_finished()&&b.is_finished())&&ended.elapsed()<Duration::from_secs(2){thread::sleep(Duration::from_millis(20));}
    let said=|from:&Mutex<Said>|{let said=from.lock().unwrap();(said.text(),said.cut)};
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
