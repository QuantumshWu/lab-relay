use super::*;
use crate::{os,pc::tests::{MINUTE,Robot,wait}};
use std::{fs,io::{PipeWriter,pipe},sync::mpsc};

/// In place of a container: it repeats every line, and does what some of them say.
const DESK:&str="\u{feff}$e=[Text.UTF8Encoding]::new($false);[Console]::InputEncoding=$e;[Console]::OutputEncoding=$e
while($null -ne ($l=[Console]::In.ReadLine())){
  if($l -match '\"leave\"'){exit 0}
  if($l -match '\"die\"'){[Console]::Error.WriteLine('no space left');exit 7}
  if($l -match '\"up\":'){[Console]::Out.WriteLine($l.Substring($l.IndexOf('\"up\":')+5).TrimEnd('}')+'}')}
  else{[Console]::Out.WriteLine('{\"on\":\"echo\",\"line\":'+$l+'}')}
}";
fn id(n:u8)->String{format!("{n:032x}")}
fn begin(desks:&Arc<Desks>,robot:&Robot,n:u8,actor:&str,made:Value)->Arc<Desk>{
    let file=robot.dir.join("desk.ps1");
    fs::write(&file,DESK).unwrap();
    let mut person=robot.person(actor);
    person.scope=id(n);
    let (desk,words)=desks.place(id(n),person);
    let _=desk.made.set((made,vec![]));
    desks.start(&desk,words,os::scripted(&file),json!({"pc":"begin","n":n})).unwrap();
    desk
}
/// The robot's service, as far as lines go.
struct Service{to:Option<PipeWriter>,lines:mpsc::Receiver<Value>}
impl Service{
    fn link(desks:&Arc<Desks>,named:&[u8])->Self{
        let ((from,mut to),(own,back),desks)=(pipe().unwrap(),pipe().unwrap(),desks.clone());
        writeln!(to,"{}",json!({"type":"ready","version":3,"desks":named.iter().map(|n|id(*n)).collect::<Vec<_>>()})).unwrap();
        thread::spawn(move||desks.talk(BufReader::new(from),back,||Ok(()),||{}));
        let (tx,lines)=mpsc::channel();
        thread::spawn(move||{let mut own=BufReader::new(own);while let Some(v)=next(&mut own){if tx.send(v).is_err(){break}}});
        let service=Self{to:Some(to),lines};
        let first=service.hear();
        assert!(first["type"]=="started"&&first["version"]==3&&first["os"].is_string(),"{first}");
        // It closes the desks that are not named, and only then it reads. A test puts its desks in by hand, so it waits for that.
        if named.is_empty(){service.tell(0,json!({}));assert_eq!(service.hear(),json!({"desk":id(0),"gone":""}))}
        service
    }
    fn say(&self,line:Value){writeln!(self.to.as_ref().unwrap(),"{line}").unwrap()}
    fn tell(&self,n:u8,line:Value){self.say(json!({"desk":id(n),"line":line}))}
    fn hear(&self)->Value{self.lines.recv_timeout(Duration::from_secs(30)).expect("a line")}
    /// The next line of this desk that it has made of this word.
    fn echo(&self,n:u8,line:Value){let v=self.hear();assert_eq!(v,json!({"desk":id(n),"line":{"on":"echo","line":line}}))}
    fn begins(&self,n:u8){let v=self.hear();assert!(v["desk"]==id(n)&&v["line"]["line"]["n"]==n&&v["line"]["line"]["context"].as_u64()>Some(0),"{v}")}
}

#[test] fn lines_find_their_desk_and_wait_while_the_service_is_away(){
    let robot=Robot::new();
    let desks=Desks::at("no-such-robot",robot.dir.clone());
    let service=Service::link(&desks,&[]);
    let one=begin(&desks,&robot,1,&robot.actor,json!({}));
    service.begins(1);
    let two=begin(&desks,&robot,2,&robot.actor,json!({}));
    service.begins(2);
    for n in 0..20{service.tell(1,json!({"text":"温度 度".repeat(n*400),"n":n}))}
    for n in 0..20{service.echo(1,json!({"text":"温度 度".repeat(n*400),"n":n}))}
    // Nobody waits for ever for one that is not there.
    service.tell(9,json!({"do":"say"}));
    assert_eq!(service.hear(),json!({"desk":id(9),"gone":""}));
    // Requests are answered in whatever order they are done.
    service.say(json!({"id":5,"do":"dance"}));
    let v=service.hear();
    assert!(v["id"]==5&&v["error"].is_string()&&v["why"]=="other","{v}");
    for bad in [json!({"id":6,"do":"open","desk":"../x"}),json!({"id":6,"do":"open","desk":id(1),"scope":"a".repeat(64),"actor":"b".repeat(64)}),json!({"id":6,"do":"open","desk":id(3),"scope":"a,b","actor":"b".repeat(64)})]{
        service.say(bad);
        assert_eq!(service.hear()["error"].as_str().map(|s|s.starts_with("会话编号")),Some(true));
    }
    assert_eq!(desks.list().len(),2);
    // The connection breaks. What a desk says now is there after the next one, and an answer to the old one is not.
    drop(service);
    wait("it is cut",||!lock(&desks.post.mail).up);
    one.say(json!({"n":21}));one.say(json!({"n":22}));
    desks.post.put(Some(1),&json!({"id":7,"ok":{}}));
    thread::sleep(Duration::from_millis(400));
    let service=Service::link(&desks,&[1,8]);
    service.echo(1,json!({"n":21}));service.echo(1,json!({"n":22}));
    // It names a desk that is not there, and one that is there it does not name.
    let gone=[service.hear(),service.hear()];
    assert!(gone.contains(&json!({"desk":id(8),"gone":""}))&&gone.contains(&json!({"desk":id(2),"gone":""})),"{gone:?}");
    assert!(two.ended()&&desks.list().len()==1);
    service.say(json!({"id":10,"do":"close","desk":id(1)}));
    let last=[service.hear(),service.hear()];
    assert!(last.contains(&json!({"id":10,"ok":{}}))&&last.contains(&json!({"desk":id(1),"gone":""})),"{last:?}");
}
#[test] fn a_desk_ends_when_nobody_asks_for_it_any_more(){
    let robot=Robot::new();
    let desks=Desks::at("no-such-robot",robot.dir.clone());
    let service=Service::link(&desks,&[]);
    let desk=begin(&desks,&robot,1,&robot.actor,json!({}));
    service.begins(1);
    drop(service);
    thread::sleep(PATIENCE/2);
    assert!(!desk.ended());
    let start=Instant::now();
    // In its own way: it is told to leave.
    wait("it ends",||desks.list().is_empty());
    assert!(start.elapsed()<PATIENCE+Duration::from_secs(8));
    let service=Service::link(&desks,&[1]);
    assert_eq!(service.hear(),json!({"desk":id(1),"gone":""}));
}
#[test] fn a_desk_ends_with_the_right_of_its_person_and_with_it_what_it_runs_on_this_pc(){
    let robot=Robot::new();
    robot.rights(json!({"admins":["ou_guest"]}));
    let desks=Desks::at("no-such-robot",robot.dir.clone());
    let service=Service::link(&desks,&[]);
    let run=json!({"pc":"run","id":1,"script":MINUTE});
    let end=|n:u8|loop{let v=service.hear();if v["desk"]==id(n)&&(!v["gone"].is_null()||v["line"]["line"]["pc"]=="end"){break v}};
    for (n,made,rights,why) in [(1,json!({"admin":true}),json!({"operators":["ou_guest"],"computer":true}),CHANGED),(2,json!({"admin":false}),json!({"blocked":["ou_guest"]}),BLOCKED)]{
        robot.rights(json!({"admins":["ou_guest"]}));
        let desk=begin(&desks,&robot,n,&robot.guest,made);
        service.begins(n);
        service.tell(n,json!({"up":run}));
        wait("it runs",||service.hear()["line"]["line"]["pc"]=="out");
        // The sandbox is closed: the script ends, the desk goes on.
        robot.rights(json!({"sandbox":true,"admins":["ou_guest"]}));
        let v=end(n);
        assert!(v["line"]["line"]["error"].as_str().unwrap().contains("权限已取消")&&!desk.ended(),"{v}");
        robot.rights(rights);
        assert_eq!(end(n),json!({"desk":id(n),"gone":why}));
        assert!(desk.ended());
    }
    assert!(desks.list().is_empty());
}
#[test] fn a_robot_is_at_work_as_long_as_a_desk_says_so_and_a_dead_one_says_nothing(){
    let robot=Robot::new();
    let busy=||super::super::busy(&robot.dir);
    // On a Mac a program that another test starts at this moment holds the open file for an instant.
    let free=||wait("nothing holds it",||!busy());
    let desks=Desks::at("no-such-robot",robot.dir.clone());
    let service=Service::link(&desks,&[]);
    let desk=begin(&desks,&robot,1,&robot.actor,json!({}));
    service.begins(1);
    let up=|line:Value|{service.tell(1,json!({"up":line}));assert_eq!(service.hear()["line"],line);};
    free();
    // A fact for the next turn is no turn.
    service.tell(1,json!({"do":"say","n":[],"text":"x"}));service.hear();
    free();
    service.tell(1,json!({"do":"say","n":[1],"text":"x"}));service.hear();
    assert!(busy()&&!desk.rests());
    // What it has left running still counts.
    up(json!({"on":"begun","n":[1]}));up(json!({"on":"done","open":["b1","b2"]}));
    assert!(busy());
    up(json!({"on":"begun","n":[]}));up(json!({"on":"done","open":[]}));
    free();
    assert!(desk.rests());
    service.tell(1,json!({"do":"say","n":[2],"text":"x"}));service.hear();
    assert!(busy());
    // It dies. Its last words say why, and nothing of it stays.
    service.tell(1,json!({"up":{"pc":"run","id":1,"script":MINUTE}}));
    wait("it runs",||service.hear()["line"]["line"]["pc"]=="out");
    service.tell(1,json!({"do":"die"}));
    let start=Instant::now();
    let v=loop{let v=service.hear();if !v["gone"].is_null(){break v}};
    assert!(v["gone"].as_str().unwrap().ends_with("no space left")&&start.elapsed().as_secs()<9,"{v}");
    assert!(!busy()&&desks.list().is_empty());
}
#[test] fn a_desk_that_is_closed_before_it_is_there_never_begins(){
    let robot=Robot::new();
    let desks=Desks::at("no-such-robot",robot.dir.clone());
    let (desk,words)=desks.place(id(1),robot.person(&robot.actor));
    thread::scope(|s|{
        let closing=s.spawn(||desks.close(&[desk.clone()],""));
        wait("it is closed",||desk.over.get().is_some());
        assert_eq!(desks.start(&desk,words,os::command("no-such-program"),json!({})).unwrap_err(),CLOSED);
        // Whoever has closed it learns when it is really over.
        assert!(!closing.is_finished());
        desks.forget(&desk);
    });
}

#[test] fn another_model_answers_when_the_robot_has_settled_for_it(){
    let robot=Robot::new();
    let choice=|model:&str,effort:&str|fs::write(robot.dir.join("assistant.json"),json!({"kind":"claude","custom":"","settings":{"model":model,"effort":effort}}).to_string()).unwrap();
    let held=|desks:&Arc<Desks>|lock(&desks.choice).text.as_deref().map(|text|model(text)[2].clone());
    choice("one","high");
    let desks=Desks::at("no-such-robot",robot.dir.clone());
    assert_eq!(held(&desks),Some(json!("one")));
    // There is no robot that could be asked.
    choice("two","high");
    wait("it goes on with the other model",||held(&desks)==Some(json!("two")));
    let service=Service::link(&desks,&[]);
    // The same model with other settings.
    choice("two","low");
    wait("it has the other settings",||lock(&desks.choice).text==workspace::written(&robot.dir));
    // Another model: the robot is asked first, and the one so far answers until it is done.
    choice("three","low");
    assert_eq!(service.hear(),json!({"settle":1,"within":SETTLE.as_secs()}));
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(held(&desks),Some(json!("two")));
    service.say(json!({"id":7,"do":"settled","n":1}));
    assert_eq!(service.hear(),json!({"id":7,"ok":{}}));
    assert_eq!(held(&desks),Some(json!("three")));
    // A robot that does not say so is not waited for any longer than that.
    choice("four","low");
    assert_eq!(service.hear(),json!({"settle":2,"within":SETTLE.as_secs()}));
    let start=Instant::now();
    wait("it goes on without the robot",||held(&desks)==Some(json!("four")));
    assert!(start.elapsed()>=SETTLE-Duration::from_secs(2),"{:?}",start.elapsed());
}

/// A robot in the real Docker, with volumes of its own that go with it.
struct Trial{desks:Arc<Desks>,robot:Robot}
impl Trial{
    fn docker(&self,args:&[&str])->String{
        let out=hidden(cli(&executable().unwrap()).args(args),120).unwrap();
        assert!(out.success(),"{args:?}: {}",out.err);
        out.out.trim().to_owned()
    }
    /// Its containers.
    fn there(&self)->Vec<String>{
        self.docker(&["ps","--all","--format","{{.Names}}","--filter",&format!("label={}",self.desks.label())]).lines().map(str::to_owned).collect()
    }
}
impl Drop for Trial{
    fn drop(&mut self){
        self.desks.end();
        let volumes=["workspace","work-link"].map(|v|format!("{}_{v}",self.desks.project()));
        let _=hidden(cli(&executable().unwrap()).args(["volume","rm"]).args(volumes),60);
    }
}
/// In a process of its own: LABRELAY_HOME is an empty folder below the temporary one, LABTWIN_TRIAL the image,
/// LABTWIN_VOLUMES the beginning of the name of the volume with Claude Code.
impl Trial{
    fn new(name:&str)->Self{
        assert!(workspace::root().unwrap().starts_with(os::temp()));
        let name=format!("{name}-{}",std::process::id());
        workspace::handle("create",&json!({"id":name,"name":"测试","domain":"实验","scope":"测试","notes":"室温"})).unwrap();
        workspace::remember_assistant(&name,"claude","",&json!({}),"").unwrap();
        let trial=Self{desks:Desks::new(&name).unwrap(),robot:Robot::of(workspace::path_for(&name).unwrap())};
        let image=trial.docker(&["image","inspect","--format","{{.Id}}",&std::env::var("LABTWIN_TRIAL").unwrap()]);
        trial.desks.image.set((image.clone(),arch().unwrap())).unwrap();
        // What the robot's own container does before it asks for a desk.
        let (all,robot)=(trial.desks.project(),&trial.robot);
        trial.docker(&["run","--rm","--network","none","--mount",&format!("type=volume,source={all}_workspace,target=/workspace"),"--mount",&format!("type=volume,source={all}_work-link,target=/run/lab-work"),
            "--mount",&bind(&robot.dir.join("policy"),"/opt/lab/policy"),"--entrypoint","/usr/local/bin/python3",&image,"-B","-c",
            &format!("import sys;sys.path.insert(0,'/opt/lab/policy');import worker;worker.initialize();[worker.space(s) for s in ('{}','{}')];[worker.person(p) for p in ('{}','{}')]","1".repeat(64),"2".repeat(64),robot.actor,robot.guest)]);
        trial
    }
    fn image(&self)->&str{&self.desks.image.get().unwrap().0}
    /// As Claude Code runs one: its code and what it has printed.
    fn command(&self,desk:&str,command:&str)->(i32,String){
        // Made by the desk itself, a moment after its container is there.
        let run=|more:&[&str]|hidden(cli(&executable().unwrap()).args(["exec","--user","20000:20000","--workdir","/workspace",desk]).args(more),120).unwrap();
        wait("the desk is ready",||run(&["/bin/test","-S","/run/labtwin/desk.sock"]).success());
        let out=run(&["/opt/labtwin/bin/command",&format!("exec 2>&1; {command}")]);
        (out.code.unwrap_or(-1),out.out.trim().to_owned())
    }
}
#[test] #[ignore="Needs Docker and an image. Its containers and volumes are named lt-… and go at the end."]
fn a_desk_works_in_a_real_container(){
    let trial=Trial::new("desk");
    let (desks,robot)=(&trial.desks,&trial.robot);
    let (one,two)=("1".repeat(64),"2".repeat(64));
    // An earlier run of this program has ended without a word.
    trial.docker(&["run","--detach","--rm","--name",&format!("lt-left-{}",std::process::id()),"--label",&desks.label(),"--entrypoint","/bin/sleep",trial.image(),"600"]);

    let service=Service::link(desks,&[]);
    let next=std::cell::Cell::new(100);
    let number=||next.replace(next.get()+1);
    // Until the line that is meant. What a desk says by itself comes in between.
    let until=|what:&dyn Fn(&Value)->bool|loop{let v=service.hear();eprintln!("{}",v.to_string().chars().take(800).collect::<String>());if what(&v){break v}};
    let open=|desk:u8,scope:&str,actor:&str|{
        let (i,start)=(number(),Instant::now());
        service.say(json!({"id":i,"do":"open","desk":id(desk),"scope":scope,"actor":actor,"about":"测试"}));
        let v=until(&|v|v["id"]==i);
        eprintln!("open: {:?}",start.elapsed());
        v
    };
    let run=|desk:u8,command:&str|{
        let start=Instant::now();
        let v=trial.command(&format!("{}-desk-{}",desks.project(),id(desk)),command);
        eprintln!("{command}: {:?}",start.elapsed());
        v
    };
    assert_eq!(open(1,&one,&robot.actor)["ok"],json!({}));
    let (code,said)=run(1,"id -u; pwd; date +%Z; touch /workspace/a /person/notes.md; touch /references/x /knowledge/x /opt/labtwin/policy/x /opt/brains/x /brain/x; ls /brain; sudo id -u");
    assert!(code==0&&said.lines().filter(|l|l.contains("Read-only")).count()==3&&said.lines().filter(|l|l.contains("Permission denied")).count()==2&&said.ends_with("\n0"),"{said}");
    // The one that was left there has gone.
    assert_eq!(trial.there(),[format!("{}-desk-{}",desks.project(),id(1))]);
    // The PC and back.
    let (code,said)=run(1,&format!("head -c 3000000 /dev/urandom > big; pc put big big.bin; pc get big.bin back; cmp big back && echo same; pc run '{}'; echo $?",if cfg!(windows){"Write-Output 温度; exit 4"}else{"echo 温度; exit 4"}));
    assert!(code==0&&said.contains("same")&&said.ends_with("温度\n4"),"{said}");
    // An MCP server of this PC, if there is one to try.
    if let Ok(program)=std::env::var("LABTWIN_MCP"){
        servers::handle("servers.set",&json!({"name":"trial","type":"stdio","command":program,"args":[]})).unwrap();
        let known=servers::handle("servers.check",&json!({"name":"trial"})).unwrap();
        eprintln!("{known}");
        let asked=[json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"trial","version":"1"}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})].map(|v|format!("echo '{v}'; sleep 1; ")).concat();
        let (code,said)=run(1,&format!("({asked}) | mcp trial | python3 -c 'import json,sys\nfor line in sys.stdin:\n v=json.loads(line)\n if v.get(\"id\")==1:print(len(line),len(v[\"result\"][\"tools\"]))'"));
        servers::handle("servers.remove",&json!({"name":"trial"})).unwrap();
        assert!(code==0&&said.lines().next().unwrap().ends_with(&format!(" {}",known["tools"])),"{known} {said}");
    }
    // Another person has no right to the PC and none to the system.
    assert_eq!(open(2,&two,&robot.guest)["ok"],json!({}));
    let (_,said)=run(2,"ls /workspace /person; pc run 1; sudo id -u");
    assert!(said.contains("没有使用这台电脑的权限")&&!said.contains("notes.md")&&!said.ends_with("\n0"),"{said}");
    // The same conversation is opened again. The old container is gone before the new one begins, and the files are there.
    assert_eq!(open(3,&one,&robot.actor)["ok"],json!({}));
    assert_eq!(run(3,"ls").1,"a\nback\nbig");
    assert!(desks.list().len()==2&&trial.there().len()==2);
    // One leaves in its own way, one is killed.
    service.tell(3,json!({"do":"leave"}));
    assert_eq!(until(&|v|!v["gone"].is_null()),json!({"desk":id(3),"gone":""}));
    trial.docker(&["kill",&format!("{}-desk-{}",desks.project(),id(2))]);
    assert!(until(&|v|v["desk"]==id(2)&&!v["gone"].is_null())["gone"].as_str().unwrap().starts_with("这个会话的工作环境意外结束"));
    assert!(trial.there().is_empty());
}
/// The same with the robot's own side of the connection: pipe.py and desks.py, in a container like that of the robot.
#[test] #[ignore="Needs Docker and an image. Its containers and volumes are named lt-… and go at the end."]
fn a_desk_outlives_a_break_of_the_real_connection_but_not_the_service(){
    let trial=Trial::new("link");
    let (desks,robot)=(&trial.desks,&trial.robot);
    let service=r#"
import asyncio,os,sys
sys.path.insert(0,"/opt/lab/policy")
from desks import Desk,Program,Refusal
async def main():
    program,gone=Program(),asyncio.Event()
    server=await program.listen()
    def left(why):
        print("left",repr(why))
        gone.set()
    desk=Desk(program,lambda line:print("heard",line),lambda:print("again"),left)
    await desk.open(scope="1"*64,actor=sys.argv[1],about="")
    print("opened",program.source)
    while sys.argv[2]=="1" and not os.path.exists("/run/labtwin/go"):await asyncio.sleep(.2)
    # An empty question is refused on the PC, so this asks nobody's subscription.
    try:print("thought",await program.think("x",""))
    except Refusal as no:print("refused",no.why,no)
    if sys.argv[2]=="1":
        await desk.leave()
        await gone.wait()
        print("over")
    await asyncio.sleep(600)
asyncio.run(main())
"#;
    let own=format!("{}-robot",desks.project());
    let begin=|way:&str|trial.docker(&["run","--detach","--name",&own,"--user","10000:10000","--network","none","--tmpfs","/run/labtwin:uid=10000,gid=10000,mode=0700",
        "--mount",&bind(&robot.dir.join("policy"),"/opt/lab/policy"),"--entrypoint","/usr/local/bin/python3",trial.image(),"-I","-B","-u","-c",service,&robot.actor,way]);
    let logs=||{let out=hidden(cli(&executable().unwrap()).args(["logs",&own]),20).unwrap();out.out+&out.err};
    // As the process of the robot does it: again and again.
    let (over,link)=(AtomicBool::new(false),Mutex::new(None::<u32>));
    thread::scope(|s|{
        s.spawn(||while !over.load(Ordering::Acquire){
            let mut child=os::quiet(cli(&executable().unwrap()).args(["exec","-i","--user","10000",&own,"/usr/local/bin/python3","-I","-B","-u","/opt/lab/policy/pipe.py"]))
                .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
            *lock(&link)=Some(child.id());
            let _=desks.serve(&mut child,||Ok(()));
            let _=child.kill();let _=child.wait();
            thread::sleep(Duration::from_millis(300));
        });
        let done=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
            begin("1");
            wait("the desk is open",||logs().contains("opened"));
            let (desk,trial)=(trial.there().remove(0),&trial);
            // The connection breaks in the middle of a command.
            let command=s.spawn(move||trial.command(&desk,"echo hi > a; pc run 'echo there'; sleep 6; cat a"));
            thread::sleep(Duration::from_secs(3));
            let was=lock(&desks.post.mail).link;
            // Only this one: it is ours.
            let id=lock(&link).unwrap().to_string();
            let _=os::quiet(Command::new(if cfg!(windows){"taskkill"}else{"kill"}).args(if cfg!(windows){vec!["/F","/PID",&id]}else{vec!["-9",&id]})).output();
            wait("it is connected again",||{let mail=lock(&desks.post.mail);mail.up&&mail.link>was});
            assert_eq!(command.join().unwrap(),(0,"there\nhi".into()));
            trial.docker(&["exec",&own,"/bin/touch","/run/labtwin/go"]);
            wait("the desk has left",||logs().contains("over"));
            let said=logs();
            assert!(said.contains("again")&&said.contains("refused")&&said.contains("left ''"),"{said}");
            wait("nothing is left",||trial.there().is_empty());
            // The service itself ends, and a new one knows no desk.
            trial.docker(&["rm","--force",&own]);
            begin("2");
            wait("another desk",||logs().contains("opened"));
            assert_eq!(trial.there().len(),1);
            let first=trial.there();
            trial.docker(&["rm","--force",&own]);
            begin("2");
            wait("a desk of the new service",||logs().contains("opened"));
            wait("the old one has gone",||{let now=trial.there();now.len()==1&&now!=first});
        }));
        over.store(true,Ordering::Release);
        let said=logs();
        let _=hidden(cli(&executable().unwrap()).args(["rm","--force",&own]),30);
        if let Err(e)=done{eprintln!("{said}");std::panic::resume_unwind(e)}
    });
}
