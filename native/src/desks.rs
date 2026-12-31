//! The desks of a robot: for each conversation one container, in which its brain works. The robot's service says which ones there are and
//! talks with them through this program. Only this program chooses image, mounts, limits and command, and ends them.
use super::{arch,bind,cli,executable,hidden,image,inspect_runtime,job_lease,tex,NO_ENGINE,NOT_INSTALLED};
use crate::{brains,jobs::{Held,tail},pc::{self,Hands,Person},servers,source,workspace::{self,Reach,Role}};
use serde_json::{json,Value};
use std::{collections::{BTreeMap,BTreeSet,VecDeque},fs::File,io::{BufRead,BufReader,Read,Write},path::{Path,PathBuf},process::{Child,ChildStdin,ChildStdout,Command},
    sync::{Arc,Condvar,Mutex,MutexGuard,OnceLock,atomic::{AtomicBool,Ordering},mpsc::{Receiver,Sender,channel}},thread,time::{Duration,Instant}};
type Res<T>=Result<T,String>;

const VERSION:u64=3;
/// The longest line. A question to the model carries the whole conversation with its pictures.
const LINE:u64=64<<20;
/// So long the desks go on without the service, and so much of what they say waits for it.
const PATIENCE:Duration=Duration::from_secs(if cfg!(test){4}else{60});
/// So long the robot has for tidying up its long conversations before another model answers.
const SETTLE:Duration=Duration::from_secs(if cfg!(test){4}else{300});
const ROOM:usize=32<<20;
const BROKEN:&str="和机器人的连接没有建立。";
const CLOSED:&str="这个会话的工作环境已经关闭。";
const BLOCKED:&str="此账号已停用。";
const CHANGED:&str="你在这台机器人上的权限刚刚改变，这次没有做完。请再说一次。";

fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{m.lock().unwrap_or_else(|e|e.into_inner())}
/// The next line. One that is no JSON is skipped. None: the other side has gone, or does not keep to the length.
fn next(from:&mut impl BufRead)->Option<Value>{
    loop{
        let mut line=Vec::new();
        from.by_ref().take(LINE).read_until(b'\n',&mut line).ok()?;
        if !line.ends_with(b"\n"){return None}
        if let Ok(v)=serde_json::from_slice(&line){return Some(v)}
    }
}
fn key(v:&Value,length:usize)->Res<String>{
    v.as_str().filter(|s|s.len()==length&&s.bytes().all(|b|matches!(b,b'0'..=b'9'|b'a'..=b'f'))).map(str::to_owned).ok_or_else(||"会话编号无效。".into())
}

/// The lines for the service. What desks say waits while it is away. An answer is only for the connection that has asked (`of`).
struct Post{mail:Mutex<Mail>,news:Condvar}
struct Mail{lines:VecDeque<(Option<u64>,String)>,size:usize,link:u64,up:bool,since:Instant}
impl Post{
    fn new()->Self{Self{mail:Mutex::new(Mail{lines:VecDeque::new(),size:0,link:0,up:false,since:Instant::now()}),news:Condvar::new()}}
    fn put(&self,of:Option<u64>,line:&Value){
        let text=line.to_string()+"\n";
        let mut mail=lock(&self.mail);
        let wanted=|m:&Mail|of.map_or(m.up||m.since.elapsed()<PATIENCE,|n|m.up&&m.link==n);
        // Whoever says more than the service can take has to wait for it.
        while mail.size>ROOM&&wanted(&mail){mail=self.news.wait_timeout(mail,Duration::from_secs(1)).unwrap_or_else(|e|e.into_inner()).0}
        if !wanted(&mail){return}
        mail.size+=text.len();
        mail.lines.push_back((of,text));
        self.news.notify_all();
    }
    /// None: this connection is over.
    fn take(&self,link:u64)->Option<(Option<u64>,String)>{
        let mut mail=lock(&self.mail);
        loop{
            if !mail.up||mail.link!=link{return None}
            if let Some(line)=mail.lines.pop_front(){
                mail.size-=line.1.len();
                self.news.notify_all();
                return Some(line)
            }
            mail=self.news.wait(mail).unwrap_or_else(|e|e.into_inner());
        }
    }
    fn back(&self,line:(Option<u64>,String)){
        let mut mail=lock(&self.mail);
        mail.size+=line.1.len();mail.lines.push_front(line);
    }
    fn open(&self)->u64{
        let mut mail=lock(&self.mail);
        mail.link+=1;mail.up=true;
        mail.lines.retain(|(of,_)|of.is_none());
        mail.size=mail.lines.iter().map(|l|l.1.len()).sum();
        mail.link
    }
    fn cut(&self){
        let mut mail=lock(&self.mail);
        mail.up=false;mail.since=Instant::now();
        self.news.notify_all();
    }
    fn up(&self)->bool{lock(&self.mail).up}
    /// Nobody has asked for a long time. What still waits is of no use any more.
    fn given_up(&self)->bool{
        let mut mail=lock(&self.mail);
        let over=!mail.up&&mail.since.elapsed()>=PATIENCE;
        if over{mail.lines.clear();mail.size=0;self.news.notify_all()}
        over
    }
}

/// `words` go to its brain, `hands` are what it does on this PC. `client` is Docker's command that holds the container.
struct Desk{id:String,person:Person,words:Sender<Value>,to:Arc<Mutex<Option<ChildStdin>>>,hands:Arc<Hands>,client:Mutex<Option<Held>>,container:OnceLock<String>,
    /// What it was opened with and the MCP servers of this PC at that time, and the right of its person at the last look.
    made:OnceLock<(Value,Vec<Value>)>,seen:Mutex<(Role,Reach)>,
    /// What goes on in it, and the sign for everybody else in LabTwin that this robot is at work.
    work:Mutex<(bool,Option<File>)>,
    /// It has been told to end, it is taken away for this reason, it has ended.
    leaving:AtomicBool,over:OnceLock<String>,ended:AtomicBool}
impl Desk{
    fn ended(&self)->bool{self.ended.load(Ordering::Acquire)}
    fn rests(&self)->bool{!lock(&self.work).0}
    fn say(&self,line:Value){
        self.note(&line);
        if line["do"]=="stop"{self.hands.halt()}
        let _=self.words.send(line);
    }
    /// A turn goes on in it, or what one has left running.
    fn note(&self,line:&Value){
        let on=match (line["do"].as_str(),line["on"].as_str()){
            (Some("say"),_) if line["n"]!=json!([])=>true,
            (_,Some("begun"))=>true,
            (_,Some("done"))=>line["open"].as_array().map_or(line["open"].as_u64()>Some(0),|open|!open.is_empty()),
            _=>return
        };
        let mut work=lock(&self.work);
        work.0=on;
        if !on{work.1=None}else if work.1.is_none(){work.1=job_lease(&self.person.root,false).ok()}
    }
}
fn send(to:&Mutex<Option<ChildStdin>>,line:&Value)->bool{
    let text=line.to_string()+"\n";
    lock(to).as_mut().is_some_and(|to|to.write_all(text.as_bytes()).is_ok())
}

/// `source` is what the service knows about whose model answers. `image`: ours, and the processor of the engine.
pub(crate) struct Desks{robot:String,root:PathBuf,all:Mutex<BTreeMap<String,Arc<Desk>>>,post:Post,source:Mutex<Value>,image:OnceLock<(String,String)>,choice:Mutex<Choice>}
/// The choice of the model that this process goes on with, how often the robot was asked to settle for another one, and since when
/// it is asked now.
#[derive(Default)]struct Choice{text:Option<String>,n:u64,asked:Option<Instant>}
/// Which model a choice names. Everything else of it can change without a conversation being too long for anybody.
fn model(choice:&str)->Value{
    let v:Value=serde_json::from_str(choice).unwrap_or_default();
    json!([v["kind"],v["custom"],v["settings"]["model"]])
}
impl Desks{
    pub fn new(robot:&str)->Res<Arc<Self>>{Ok(Self::at(robot,workspace::path_for(robot)?))}
    fn at(robot:&str,root:PathBuf)->Arc<Self>{
        let text=workspace::written(&root);
        if let Some(text)=&text{workspace::hold(&root,text.clone())}
        let desks=Arc::new(Self{robot:robot.into(),root,all:Mutex::default(),post:Post::new(),source:Mutex::default(),image:OnceLock::new(),choice:Mutex::new(Choice{text,..Choice::default()})});
        let own=Arc::downgrade(&desks);
        thread::spawn(move||for n in 0u64..{
            let Some(desks)=own.upgrade()else{break};
            desks.look(n%5==0);
            drop(desks);
            thread::sleep(Duration::from_secs(1));
        });
        desks
    }
    /// One connection to the robot's service, until it ends. The desks go on without it for a while.
    pub fn serve(self:&Arc<Self>,child:&mut Child,linked:impl FnOnce()->Res<()>)->Res<()>{
        let (to,from)=(child.stdin.take().ok_or(BROKEN)?,BufReader::new(child.stdout.take().ok_or(BROKEN)?));
        self.talk(from,to,linked,||{let _=child.kill();})
    }
    fn talk(self:&Arc<Self>,mut from:impl BufRead,mut to:impl Write+Send,linked:impl FnOnce()->Res<()>,end:impl FnOnce())->Res<()>{
        let ready=next(&mut from).filter(|v|v["type"]=="ready"&&v["version"]==VERSION).ok_or(BROKEN)?;
        let source=self.source();
        writeln!(to,"{}",json!({"type":"started","version":VERSION,"source":source,"os":std::env::consts::OS})).map_err(|_|BROKEN)?;
        *lock(&self.source)=source;
        linked()?;
        let link=self.post.open();
        let closed=Arc::new(AtomicBool::new(false));
        thread::scope(|s|{
            s.spawn(move||while let Some(line)=self.post.take(link){
                if to.write_all(line.1.as_bytes()).is_err(){self.post.back(line);break}
            });
            self.compare(&ready["desks"]);
            while let Some(line)=next(&mut from){self.hear(line,link,&closed)}
            closed.store(true,Ordering::Release);
            self.post.cut();
            end();
        });
        Ok(())
    }
    fn source(&self)->Value{brains::settings(&self.robot).map_or(Value::Null,|mut v|v["source"].take())}
    /// The service names the desks it still knows. The others go, and it is told which ones do not exist any more.
    fn compare(self:&Arc<Self>,named:&Value){
        let named:BTreeSet<&str>=named.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let all=self.list();
        for id in named.iter().filter(|id|!all.iter().any(|d|d.id==**id)){self.post.put(None,&json!({"desk":id,"gone":""}))}
        let (own,other)=(self.clone(),all.into_iter().filter(|d|!named.contains(d.id.as_str())).collect::<Vec<_>>());
        thread::spawn(move||{own.close(&other,"");let _=own.sweep();});
    }
    fn list(&self)->Vec<Arc<Desk>>{lock(&self.all).values().cloned().collect()}
    fn find(&self,line:&Value)->Option<Arc<Desk>>{lock(&self.all).get(line["desk"].as_str()?).cloned()}
    /// Lines for a desk keep their order. Everything else is done beside each other.
    fn hear(self:&Arc<Self>,mut line:Value,link:u64,closed:&Arc<AtomicBool>){
        let Some(what)=line["do"].as_str().map(str::to_owned)else{
            match self.find(&line){Some(desk)=>desk.say(line["line"].take()),None=>self.post.put(None,&json!({"desk":line["desk"],"gone":""}))}
            return
        };
        // It has its place at once: a "close" can follow while it is still being opened.
        let opening=(what=="open").then(||self.enter(&line));
        let (own,closed)=(self.clone(),closed.clone());
        thread::spawn(move||{
            let result=match (what.as_str(),opening){
                (_,Some(place))=>place.and_then(|(desk,words,before)|own.open(&desk,words,&before,&line["about"])).map_err(|e|(0,e)),
                ("close",_)=>{if let Some(desk)=own.find(&line){own.close(&[desk],"")}Ok(json!({}))}
                ("compile",_)=>compile(&line["source"]).map_err(|e|(0,e)),
                ("think",_)=>source::think(&own.robot,&line,&closed).map(|text|json!({"text":text})),
                ("settled",_)=>{own.choose(line["n"].as_u64());Ok(json!({}))}
                _=>Err((0,"这台电脑上的 LabTwin 不认识这个请求。".into()))
            };
            own.post.put(Some(link),&match result{
                Ok(v)=>json!({"id":line["id"],"ok":v}),
                Err((status,e))=>json!({"id":line["id"],"error":e,"why":source::why(status)})
            });
        });
    }

    /// Also those that the same conversation still has. They have to go first.
    fn enter(&self,line:&Value)->Res<(Arc<Desk>,Receiver<Value>,Vec<Arc<Desk>>)>{
        let person=Person{root:self.root.clone(),scope:key(&line["scope"],64)?,actor:key(&line["actor"],64)?};
        if self.find(line).is_some(){return Err("会话编号重复。".into())}
        let before=self.list().into_iter().filter(|d|d.person.scope==person.scope).collect();
        let (desk,words)=self.place(key(&line["desk"],32)?,person);
        Ok((desk,words,before))
    }
    fn place(&self,id:String,person:Person)->(Arc<Desk>,Receiver<Value>){
        let (words,heard)=channel();
        let to=Arc::new(Mutex::new(None));
        let down=to.clone();
        let hands=Hands::new(self.robot.clone(),id.clone(),person.clone(),Arc::new(move|line|{send(&down,&line);}));
        let desk=Arc::new(Desk{id:id.clone(),person,words,to,hands,client:Mutex::default(),container:OnceLock::new(),made:OnceLock::new(),
            seen:Mutex::new((Role::Member,Reach::Nothing)),work:Mutex::default(),leaving:AtomicBool::new(false),over:OnceLock::new(),ended:AtomicBool::new(false)});
        lock(&self.all).insert(id,desk.clone());
        (desk,heard)
    }
    fn open(self:&Arc<Self>,desk:&Arc<Desk>,words:Receiver<Value>,before:&[Arc<Desk>],about:&Value)->Res<Value>{
        let result=(||{
            workspace::verify_runtime(&self.robot).map_err(|_|"机器人的运行文件正在更新或已变化，这次没有执行。请在 LabTwin 中核对这台机器人。")?;
            // An update waits until the container is there, and none is opened during one.
            let _lease=job_lease(&self.root,false)?;
            let (role,reach,made)=self.setup(&desk.person)?;
            if role==Role::Blocked{return Err(BLOCKED.into())}
            // Two containers of one conversation would write into the same folders.
            self.close(before,"");
            self.sweep()?;
            let container=self.container(desk,role==Role::Admin)?;
            *lock(&desk.seen)=(role,reach);
            let mut begin=made.0.clone();
            let _=desk.made.set(made);
            begin["about"]=about.clone();
            self.start(desk,words,container,begin)
        })();
        if result.is_err(){self.forget(desk)}
        result.map(|_|json!({}))
    }
    /// What a desk is opened with. Once it would be something else, the desk is opened anew.
    fn setup(&self,person:&Person)->Res<(Role,Reach,(Value,Vec<Value>))>{
        let (role,reach,_)=workspace::execution(&person.root,&person.actor)?;
        let (own,all)=(brains::settings(&self.robot)?,reach>=Reach::All);
        let servers=if all{servers::usable()}else{vec![]};
        let chosen=|k:&str|own[k].as_str().filter(|s|!s.is_empty());
        Ok((role,reach,(json!({"pc":"begin","source":own["source"],"model":chosen("model"),"effort":chosen("effort"),"admin":role==Role::Admin,"os":std::env::consts::OS,
            "servers":servers.iter().map(|s|&s["name"]).collect::<Vec<_>>(),"scripts":all,"programs":reach>=Reach::Programs&&pc::prepared(&person.root),
            // What the owner says the model takes. start() puts the number that is in force in its place.
            "brains":brains::lock_hash(),"context":own["context"]}),servers)))
    }
    fn image(&self,exe:&Path)->Res<&(String,String)>{
        if self.image.get().is_none(){
            let id=inspect_runtime(exe,image::TAG)?.ok_or("缺少运行镜像，这次没有执行。请在 LabTwin 中重新部署这台机器人。")?;
            let _=self.image.set((id,arch()?));
        }
        self.image.get().ok_or_else(||BROKEN.into())
    }
    fn container(&self,desk:&Desk,admin:bool)->Res<Command>{
        let exe=executable().ok_or(NOT_INSTALLED)?;
        let (image,chip)=self.image(&exe)?;
        let (project,Person{scope,actor,..})=(self.project(),&desk.person);
        // What people have installed belongs to one kind of processor.
        let of=|name:&str|if chip=="amd64"{name.to_owned()}else{format!("{name}-{chip}")};
        let volume=|role:&str,sub:&str,to:&str,write:bool|
            format!("type=volume,source={project}_{role},target={to},volume-subpath={sub},volume-nocopy{}",if write{""}else{",readonly"});
        let mut mounts=vec![
            volume("workspace",&format!(".labtwin-spaces/{scope}/work"),"/workspace",true),
            volume("workspace",&format!(".labtwin-spaces/{scope}/brain"),"/brain",true),
            volume("workspace",&format!(".labtwin-people/{actor}"),"/person",true),
            volume("workspace",".labtwin-knowledge","/knowledge",true),
            volume("workspace",&of(".labtwin-system/state"),"/.labtwin",admin),
            volume("work-link",&of(".labtwin-python"),"/.labtwin-python",admin),
            bind(&workspace::child(&self.root,"resources")?,"/references"),
            bind(&workspace::child(&self.root,"policy")?,"/opt/labtwin/policy")];
        if admin{mounts.push(volume("workspace",&of(".labtwin-system/home"),"/root",true))}
        let name=desk.container.get_or_init(||format!("{}-desk-{}",if cfg!(test){&*project}else{"labtwin"},desk.id));
        let mut cmd=cli(&exe);
        cmd.args(["run","--rm","-i","--init","--pull","never","--user","0:0","--workdir","/workspace","--network","bridge","--security-opt=no-new-privileges",
            "--cap-drop=NET_RAW","--memory=3g","--cpus=2","--pids-limit=1024","--name",name,"--label",&self.label(),"--env",&format!("TZ={}",pc::zone())])
            .args(brains::run_args()?).args(mounts.iter().flat_map(|m|["--mount",m]))
            .args(["--entrypoint","/usr/local/bin/python3",image,"-I","-B","-u","/opt/labtwin/policy/desk.py"]);
        Ok(cmd)
    }
    fn project(&self)->String{format!("{}-{}",if cfg!(test){"lt"}else{"labrelay"},self.robot)}
    fn label(&self)->String{format!("io.labtwin.job={}",self.project())}
    /// Its container ends with its input. So nothing stays if this program ends in any way.
    fn start(self:&Arc<Self>,desk:&Arc<Desk>,words:Receiver<Value>,mut container:Command,begin:Value)->Res<()>{
        let mut client=lock(&desk.client);
        if desk.over.get().is_some(){return Err(CLOSED.into())}
        let mut held=Held::start(&mut container).map_err(|e|format!("Docker 没有启动这个会话的工作环境：{e}"))?;
        let (Some(to),Some(out),Some(err))=(held.child.stdin.take(),held.child.stdout.take(),held.child.stderr.take())else{return Err(BROKEN.into())};
        *lock(&desk.to)=Some(to);
        *client=Some(held);
        let (to,said,robot)=(desk.to.clone(),tail(err),self.robot.clone());
        // The model can have to be asked for its size, and the container needs a moment, too. A desk that does not read holds up only itself.
        let first=std::iter::once_with(move||{let mut begin=begin;begin["context"]=json!(source::window(&robot));begin});
        thread::spawn(move||for line in first.chain(words){if !send(&to,&line){break}});
        let (own,desk)=(self.clone(),desk.clone());
        thread::spawn(move||own.attend(&desk,out,&said));
        Ok(())
    }
    /// Until its container has ended, for whatever reason. Everything that belongs to it is cleared away here, before anybody is told.
    fn attend(&self,desk:&Desk,out:ChildStdout,said:&Mutex<Vec<u8>>){
        let mut from=BufReader::new(out);
        while let Some(line)=next(&mut from){
            if !line["pc"].is_null(){desk.hands.hear(line)}else{
                desk.note(&line);
                self.post.put(None,&json!({"desk":desk.id,"line":line}));
            }
        }
        let code=lock(&desk.client).take().and_then(|mut held|{held.wait(Duration::from_secs(10));held.child.try_wait().ok()?});
        desk.ended.store(true,Ordering::Release);
        lock(&desk.to).take();
        desk.hands.end();
        // Docker's command can end without its container.
        self.remove(&[desk]);
        self.forget(desk);
        let why=desk.over.get().cloned().unwrap_or_else(||match code.and_then(|s|s.code()){
            Some(0)=>String::new(),
            _=>format!("这个会话的工作环境意外结束。{}",servers::last(&lock(said)))
        });
        self.post.put(None,&json!({"desk":desk.id,"gone":why}));
    }
    fn forget(&self,desk:&Desk){
        lock(&self.all).remove(&desk.id);
        *lock(&desk.work)=Default::default();
    }
    fn remove(&self,desks:&[&Desk])->bool{
        let names:Vec<_>=desks.iter().filter_map(|d|d.container.get()).collect();
        !names.is_empty()&&executable().is_some_and(|exe|hidden(cli(&exe).args(["rm","--force"]).args(names),20).is_ok())
    }
    /// The containers go at once, also one that is just being made. This lasts until everything of them is cleared away.
    fn close(&self,desks:&[Arc<Desk>],why:&str){
        for desk in desks{let _=desk.over.set(why.into());}
        let left=||self.list().into_iter().filter(|d|desks.iter().any(|o|Arc::ptr_eq(o,d))).collect::<Vec<_>>();
        for round in 0..{
            let left_now=left();
            let on:Vec<_>=left_now.iter().filter(|d|!d.ended()).map(|d|&**d).collect();
            // If Docker does not do it, its command goes: without an input the container ends by itself.
            if !on.is_empty()&&(!self.remove(&on)||round>=15){for desk in on{if let Some(held)=lock(&desk.client).as_mut(){held.end()}}}
            for _ in 0..30{if left().is_empty(){return}thread::sleep(Duration::from_millis(30))}
        }
    }
    /// They may finish what they are writing.
    fn dismiss(&self,desks:&[Arc<Desk>]){
        for desk in desks{desk.leaving.store(true,Ordering::Release);let _=desk.words.send(json!({"do":"leave"}));}
        let start=Instant::now();
        while !desks.iter().all(|d|d.ended())&&start.elapsed().as_secs()<30{thread::sleep(Duration::from_millis(100))}
        self.close(desks,"");
    }
    /// Containers of this robot that belong to none of these desks go. An earlier run of this program has left them, or Docker has
    /// not done what it was asked for.
    fn sweep(&self)->Res<()>{
        let (exe,start)=(executable().ok_or(NOT_INSTALLED)?,Instant::now());
        loop{
            let found=hidden(cli(&exe).args(["ps","--all","--format","{{.Names}}","--filter",&format!("label={}",self.label())]),20)?;
            if !found.success(){return Err(NO_ENGINE.into())}
            let own=self.list();
            let old:Vec<_>=found.out.lines().filter(|name|!own.iter().any(|d|d.container.get().is_some_and(|c|c==name))).collect();
            if old.is_empty(){return Ok(())}
            if start.elapsed().as_secs()>=30{return Err("这台机器人以前的工作环境还没有关闭，请稍后再试。".into())}
            let _=hidden(cli(&exe).args(["rm","--force"]).args(old),30);
        }
    }
    /// The owner has chosen another model. A conversation may be longer than the new one takes, and then only the one so far can
    /// still tidy it up. So this process goes on with the one so far until the robot has had its long conversations tidied up, as
    /// far as that is done in time. `settled`: the robot says that it is done with what it was asked under this number.
    fn choose(&self,settled:Option<u64>){
        let Some(now)=workspace::written(&self.root)else{return};
        let ask={
            let mut held=lock(&self.choice);
            if held.text.as_ref()==Some(&now){held.asked=None;return}
            let over=match held.asked{
                // It is the same model with other settings, or there is no robot that could be asked.
                None=>held.text.as_deref().is_none_or(|text|model(text)==model(&now))||!self.post.up(),
                Some(since)=>settled==Some(held.n)||since.elapsed()>=SETTLE
            };
            if over{
                (held.text,held.asked)=(Some(now.clone()),None);
                workspace::hold(&self.root,now);
                None
            }else if held.asked.is_none(){
                held.n+=1;
                held.asked=Some(Instant::now());
                Some(held.n)
            }else{None}
        };
        if let Some(n)=ask{self.post.put(None,&json!({"settle":n,"within":SETTLE.as_secs()}))}
    }
    /// Every second. `also`: what does not hurry.
    fn look(self:&Arc<Self>,also:bool){
        self.choose(None);
        let (mut off,mut old)=(Vec::new(),Vec::new());
        let away=self.post.given_up();
        for desk in self.list(){
            // The file of the rights may just be replaced by another change: the higher one of the last two looks counts.
            let now=workspace::execution(&self.root,&desk.person.actor).map_or((Role::Member,Reach::Nothing),|(role,reach,_)|(role,reach));
            let before=std::mem::replace(&mut *lock(&desk.seen),now);
            let (role,reach)=(now.0.max(before.0),now.1.max(before.1));
            desk.hands.limit(reach);
            let Some(made)=desk.made.get().filter(|_|desk.over.get().is_none())else{continue};
            if role==Role::Blocked{off.push((desk,BLOCKED))}
            else if made.0["admin"]==true&&role!=Role::Admin{off.push((desk,CHANGED))}
            // At rest it can be opened anew, with other settings of the robot, other rights or other servers.
            else if !desk.leaving.load(Ordering::Acquire)&&(away||also&&desk.rests()&&self.setup(&desk.person).is_ok_and(|(_,_,now)|now!=*made)){old.push(desk)}
        }
        for (desk,why) in off{let own=self.clone();thread::spawn(move||own.close(&[desk],why));}
        if !old.is_empty(){let own=self.clone();thread::spawn(move||own.dismiss(&old));}
        if also{
            let (now,mut told)=(self.source(),lock(&self.source));
            if now.is_string()&&told.is_string()&&*told!=now{self.post.put(None,&json!({"source":now}));*told=now;}
        }
    }
    /// Nobody serves this robot any more. cleanup.rs waits only 12 s for it.
    pub fn end(self:&Arc<Self>){
        let own=self.clone();
        thread::spawn(move||own.close(&own.list(),""));
        let start=Instant::now();
        while !self.list().is_empty()&&start.elapsed().as_secs()<10{thread::sleep(Duration::from_millis(30))}
    }
}
/// A report as PDF. One after the other: each of them takes a gigabyte.
fn compile(source:&Value)->Res<Value>{
    static ONE:Mutex<()>=Mutex::new(());
    let _one=ONE.lock().unwrap_or_else(|e|e.into_inner());
    Ok(json!({"pdf":tex::compile(source.as_str().unwrap_or(""))?}))
}

#[cfg(test)]
#[path="desks_tests.rs"] mod tests;
