use super::*;
/// The same script for PowerShell and for zsh.
fn either(windows:&str,mac:&str)->String{(if cfg!(windows){windows}else{mac}).into()}
/// A minute in which nothing happens.
const MINUTE:&str=if cfg!(windows){"ping -n 60 127.0.0.1"}else{"sleep 60"};
/// `_one`: a new task closes the clients that rest for others, so these tests come one after the other.
pub(in crate::docker) struct Robot{pub dir:PathBuf,pub actor:String,_one:std::sync::MutexGuard<'static,()>}
impl Robot{
    pub fn new()->Self{
        static ONE:Mutex<()>=Mutex::new(());
        let _one=ONE.lock().unwrap_or_else(|e|e.into_inner());
        let dir=crate::os::temp().join(format!("labtwin-machine-test-{}-{}",std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(dir.join("state")).unwrap();
        fs::write(dir.join("state/.env"),"FEISHU_APP_ID=cli_fixture\nFEISHU_APP_SECRET=synthetic\nFEISHU_ALLOWED_USERS=ou_primary\n").unwrap();
        workspace::initialize_owner(&dir).unwrap();
        let actor=workspace::owner_key(&dir).unwrap().unwrap();
        let robot=Self{dir,actor,_one};
        robot.sandbox(false);
        robot
    }
    pub fn sandbox(&self,on:bool){
        // As the window does it: never half a file.
        let new=self.dir.join("access/new.json");
        fs::write(&new,json!({"issuer":self.actor,"sandbox":on}).to_string()).unwrap();
        fs::rename(new,self.dir.join("access/members.json")).unwrap();
    }
    pub fn order(&self,target:&str,text:&str)->Order{
        static COUNT:std::sync::atomic::AtomicUsize=std::sync::atomic::AtomicUsize::new(0);
        Order{root:self.dir.clone(),scope:"scope".into(),actor:self.actor.clone(),target:target.into(),task:format!("{:032}",COUNT.fetch_add(1,Ordering::Relaxed)),text:text.into(),
            folder:String::new(),files:Value::Null,seconds:0,client:("claude".into(),String::new(),Value::Null)}
    }
    pub fn lease(&self)->fs::File{fs::File::create(self.dir.join("lease")).unwrap()}
    fn run(&self,target:&str,text:&str)->Res<Value>{run(&self.order(target,text))}
    fn rows(&self)->Vec<Value>{
        fs::read_to_string(self.dir.join("machine-work/history.log")).unwrap().lines().map(|l|serde_json::from_str(l).unwrap()).collect()
    }
}
fn run(order:&Order)->Res<Value>{
    let mut v=execute(order,&Work::default())?;
    parcel(order.budget(),&mut v);
    Ok(v)
}
impl Drop for Robot{fn drop(&mut self){let _=fs::remove_dir_all(&self.dir);}}

#[test] fn the_pc_knows_the_name_of_its_time_zone(){
    let name=zone();
    assert!(name=="UTC"||name.contains('/'),"{name}");
}
#[test] fn others_see_who_is_at_work_here_also_between_two_steps(){
    let robot=Robot::new();
    let ago=|s:u64|Instant::now().checked_sub(Duration::from_secs(s)).unwrap();
    let begun=|scope:&str,target:&str,about:&str,since:u64,ended:Option<u64>|{
        let work=Arc::new(Work::default());
        if let Some(s)=ended{
            work.finish(Ok(Value::Null));
            work.state.lock().unwrap().ended=Some(ago(s));
        }
        TASKS.lock().unwrap().push(Entry{scope:scope.into(),task:format!("{scope}-{about}"),target:target.into(),about:about.into(),since:(ago(since),format!("{since} s")),work});
    };
    let seen=|own:&str,all:bool|elsewhere(own,all).as_array().into_iter().flatten().filter(|x|x["runs"].as_str().unwrap().starts_with("seen ")).cloned().collect::<Vec<_>>();
    begun("seen-a","mcp","seen CH3 1001",40,Some(20));
    begun("seen-a","mcp","seen CH3 1000",40,Some(3));  // Between two steps.
    begun("seen-b","windows","seen a look",60,Some(59));  // Over at once.
    begun("seen-c","windows","seen an hour",900,Some(300));  // Over for long.
    begun("seen-d","instrument","seen a program",30,None);
    let (a,d)=(json!({"since":"40 s","runs":"seen CH3 1000"}),json!({"since":"30 s","runs":"seen a program"}));
    assert_eq!(seen("other",true),[d.clone(),a.clone()]);
    assert_eq!((seen("seen-d",true),seen("other",false)),(vec![a],vec![d]));
    // The next step belongs to the same work, and after a long break something new begins.
    for (scope,since) in [("seen-a",Some("40 s")),("seen-c",None)]{
        let mut order=robot.order("windows","echo 1");
        order.scope=scope.into();
        handle(order,"stop",robot.lease(),&AtomicBool::new(false),&|_|{}).unwrap();
        let tasks=TASKS.lock().unwrap();
        let new=&tasks.iter().rev().find(|e|e.scope==scope).unwrap().since.1;
        assert!(since.map_or(new!="900 s",|s|new==s),"{new}");
    }
    TASKS.lock().unwrap().retain(|e|!e.scope.starts_with("seen-"));
}
#[test] fn history_is_bounded_and_readable(){
    let robot=Robot::new();
    let dir=robot.dir.join("access");
    let row=json!({"by":"a".repeat(64),"program":"windows","run":"1","input":"温度 ".repeat(30_000)});
    for _ in 0..45{record(&dir,row.clone()).unwrap()}
    let sizes=["history.log","history.old.log"].map(|f|fs::metadata(dir.join(f)).unwrap().len());
    assert!(sizes.iter().all(|n|*n<=LOG_LIMIT+row.to_string().len() as u64+40));
    let last=fs::read_to_string(dir.join("history.log")).unwrap().lines().last().unwrap().to_owned();
    assert!(last.starts_with(r#"{"at":"20"#)&&serde_json::from_str::<Value>(&last).unwrap()["run"]=="1");
}
#[test] fn a_script_works_like_in_front_of_the_pc(){
    let robot=Robot::new();
    // Its own environment and every path, but no password.
    let v=robot.run("windows",&either("$env:USERPROFILE; 'pass'+'word: abcdefghijklmnopq'; Write-Error 'x' -ErrorAction Continue; exit 4",
        "echo $HOME; printf pass; echo 'word: abcdefghijklmnopq'; echo x >&2; exit 4")).unwrap();
    let home=os::home().unwrap().to_string_lossy().into_owned();
    assert!(v["status"]==4&&v["target"]=="windows"&&v["output"].as_str().unwrap().starts_with(&home),"{v}");
    assert!(!v["output"].as_str().unwrap().contains("abcdefghijklmnop")&&v["stderr"].as_str().unwrap().contains('x'),"{v}");
    let log=robot.rows();
    assert!(log.len()==2&&log[0]["input"].as_str().unwrap().contains(&either("USERPROFILE","$HOME"))&&log[0]["by"]==robot.actor);
    assert!(log[0]["exit"].is_null()&&log[1]["exit"]==4&&log[1]["run"]==log[0]["run"]&&log[1]["input"].is_null());
    // A program that is left running neither holds up the answer nor ends with it.
    let start=Instant::now();
    let v=robot.run("windows",&either("$p=Start-Process ping -ArgumentList '-n 15 127.0.0.1' -PassThru -NoNewWindow; $p.Id","sleep 15 & echo $!")).unwrap();
    let id=v["output"].as_str().unwrap().lines().find_map(|l|l.trim().parse::<u32>().ok()).unwrap();
    assert!(start.elapsed().as_secs()<9);
    let v=robot.run("windows",&either(&format!("(Get-Process -Id {id}).ProcessName; Stop-Process -Id {id}"),&format!("basename $(ps -o comm= -p {id}); kill {id}"))).unwrap();
    assert_eq!(v["output"].as_str().unwrap().to_lowercase(),either("ping","sleep"));
}
#[test] fn files_come_from_the_chat_and_go_there(){
    let robot=Robot::new();
    let mut order=robot.order("windows",&either("Copy-Item $env:LABTWIN_INPUT_DIR\\数据.txt $env:LABTWIN_OUTPUT_DIR\\回来.txt; [IO.File]::WriteAllBytes(\"$env:LABTWIN_OUTPUT_DIR\\big.bin\",[byte[]]::new(3MB)); $d=mkdir $env:LABTWIN_OUTPUT_DIR\\run1; Set-Content \"$d\\a.csv\" 1",
        "cd $LABTWIN_OUTPUT_DIR; cp $LABTWIN_INPUT_DIR/数据.txt 回来.txt; head -c 3145728 /dev/zero > big.bin; mkdir run1; echo 1 > run1/a.csv"));
    order.files=json!({"数据.txt":STANDARD.encode("1,2\n")});
    let v=run(&order).unwrap();
    assert_eq!(v["files"]["回来.txt"],STANDARD.encode("1,2\n"));
    assert!(v["files"]["run1/a.csv"].is_string()&&v["folder"].as_str().unwrap().ends_with("out")&&v["left_on_this_pc"].is_null(),"{v}");
    assert_eq!(STANDARD.decode(v["files"]["big.bin"].as_str().unwrap()).unwrap().len(),3*1024*1024);
    // An earlier robot takes less. The rest stays here and is named.
    order.seconds=EARLIER;
    let v=run(&order).unwrap();
    assert!(v["files"]["big.bin"].is_null()&&v["left_on_this_pc"]==json!({"files":1,"bytes":3<<20,"names":["big.bin"]}),"{v}");
    // So does everything else that cannot go, however much it is.
    order.text=either("1..300|%{Set-Content $env:LABTWIN_OUTPUT_DIR\\$_.txt $_}; Set-Content $env:LABTWIN_OUTPUT_DIR\\.x 1","cd $LABTWIN_OUTPUT_DIR; for i in {1..300}; do echo $i > $i.txt; done; echo 1 > .x");
    let v=run(&order).unwrap();
    assert!(v["files"].as_object().unwrap().len()==MOST&&v["left_on_this_pc"]["files"]==101&&v["left_on_this_pc"]["names"].as_array().unwrap().len()==20,"{v}");
    for name in ["../x","a\\b","c:d",".x",""]{
        order.files=json!({name:""});
        assert!(execute(&order,&Work::default()).is_err(),"{name}");
    }
    // Without files nothing is left behind.
    let before=fs::read_dir(robot.dir.join("machine-work/scope")).unwrap().count();
    robot.run("windows","echo 1").unwrap();
    assert_eq!(fs::read_dir(robot.dir.join("machine-work/scope")).unwrap().count(),before);
}
#[test] fn a_password_stays_here_wherever_it_stands_in_a_line(){
    for (said,shown) in [
        (r#"{"port":3,"password":"x y","on":true}"#,r#"{"port":3,"password":"〔已隐去〕","on":true}"#),
        (r#"{"port":3,"password":"","api_key":null}"#,r#"{"port":3,"password":"","api_key":null}"#),
        ("connect -Port 3 -Password abc -Fast","connect -Port 3 -Password 〔已隐去〕 -Fast"),
        ("$port=3; $env:API_KEY='abc'; go","$port=3; $env:API_KEY='〔已隐去〕'; go"),
        ("the password is not needed: go on","the password is not needed: go on"),
        (r#"{"name":"open","takes":{"password":{"type":"string"}}}"#,r#"{"name":"open","takes":{"password":{"type":"string"}}}"#),
        ("password=abc","〔这一行含有密码或密钥，没有传出〕")]{assert_eq!(visible(said),shown)}
    let robot=Robot::new();
    let about=robot.order("windows","$port=\"COM3\"\n$password=\"geheim\"\nconnect $port").about();
    assert!(about.contains("COM3")&&!about.contains("geheim"),"{about}");
}
#[test] fn a_command_ends_with_the_right_with_a_stop_and_never_without_a_record(){
    let robot=Robot::new();
    let start=Instant::now();
    thread::scope(|s|{
        s.spawn(||{thread::sleep(Duration::from_millis(1500));robot.sandbox(true)});
        assert_eq!(robot.run("windows",MINUTE).unwrap_err(),REVOKED);
    });
    assert_eq!(robot.rows().last().unwrap()["exit"],"revoked");
    robot.sandbox(false);
    let (order,work)=(robot.order("windows",&format!("echo begun; {MINUTE}")),Work::default());
    let v=thread::scope(|s|{
        s.spawn(||{thread::sleep(Duration::from_millis(2500));work.stop.store(true,Ordering::Release)});
        execute(&order,&work).unwrap()
    });
    assert!(v["stopped"]==true&&v["output"].as_str().unwrap().starts_with("begun")&&robot.rows().last().unwrap()["exit"]=="stopped","{v}");
    assert!(start.elapsed().as_secs()<18);
    let base=robot.dir.join("machine-work");
    fs::remove_file(base.join("history.log")).unwrap();
    fs::create_dir(base.join("history.log")).unwrap();
    let mark=robot.dir.join("ran");
    assert_eq!(robot.run("windows",&format!("echo x > '{}'",mark.display())).unwrap_err(),UNLOGGED);
    assert!(!mark.exists());
}
#[test] fn a_prepared_program_goes_on_without_the_right_and_an_earlier_robot_keeps_its_limit(){
    let robot=Robot::new();
    fs::create_dir(robot.dir.join("instruments")).unwrap();
    assert!(!prepared(&robot.dir));
    let stage=either("stage.ps1","stage.sh");
    fs::write(robot.dir.join("instruments").join(&stage),format!("# LabTwin: moves the stage\n{}",either("$x=[Console]::In.ReadToEnd()|ConvertFrom-Json; Start-Sleep 3; \"moved $($x.mm)\"",
        "x=$(cat); sleep 3; echo moved ${${x##*:}%%\\}*}"))).unwrap();
    assert!(prepared(&robot.dir));
    let closed=AtomicBool::new(false);
    let v=handle(robot.order("instrument",r#"{"op":"list"}"#),"run",robot.lease(),&closed,&|_|()).unwrap();
    assert_eq!(v,json!({"programs":[{"program":stage,"description":"moves the stage"}]}));
    let call=&json!({"op":"run","program":stage,"input":{"mm":2}}).to_string();
    let v=thread::scope(|s|{
        s.spawn(||{thread::sleep(Duration::from_millis(1200));robot.sandbox(true)});
        handle(robot.order("instrument",call),"run",robot.lease(),&closed,&|_|()).unwrap()
    });
    assert_eq!((&v["status"],&v["output"]),(&json!(0),&json!("moved 2")));
    assert_eq!(handle(robot.order("instrument",call),"run",robot.lease(),&closed,&|_|()).unwrap_err(),DENIED);
    robot.sandbox(false);
    let mut order=robot.order("windows",MINUTE);
    order.seconds=1;
    assert_eq!(execute(&order,&Work::default()).unwrap_err(),UNCERTAIN);
    assert_eq!(robot.rows().last().unwrap()["exit"],"timeout");
}
#[test] fn a_lost_connection_neither_cuts_the_work_off_nor_loses_its_result(){
    let robot=Robot::new();
    let mark=robot.dir.join("done");
    let (closed,open)=(AtomicBool::new(false),AtomicBool::new(false));
    let order=|name:&str|{
        let mut o=robot.order("windows",&format!("sleep 2; {}; echo 'read 7'",either(&format!("Add-Content '{}' x; Set-Content $env:LABTWIN_OUTPUT_DIR\\a.csv 7",mark.display()),
            &format!("echo x >> '{}'; echo 7 > $LABTWIN_OUTPUT_DIR/a.csv",mark.display()))));
        (o.scope,o.task)=("lost".into(),name.repeat(32));
        o
    };
    thread::scope(|s|{
        s.spawn(||{thread::sleep(Duration::from_millis(800));closed.store(true,Ordering::Release)});
        assert_eq!(handle(order("l"),"run",robot.lease(),&closed,&|_|()).unwrap_err(),GONE);
    });
    assert!(!mark.exists());
    // The robot asks again, as often as it needs to. A request that is sent twice does not begin twice.
    for op in ["wait","run","wait"]{
        let v=handle(order("l"),op,robot.lease(),&open,&|_|()).unwrap();
        assert!(v["output"]=="read 7"&&v["files"]["a.csv"].is_string(),"{v}");
    }
    assert_eq!(fs::read_to_string(&mark).unwrap().lines().count(),1);
    assert_eq!(handle(order("n"),"wait",robot.lease(),&open,&|_|()).unwrap_err(),NO_TRACE);
    // A stop that arrives before its task.
    assert_eq!(handle(order("s"),"stop",robot.lease(),&open,&|_|()).unwrap(),json!({"stopping":true}));
    assert_eq!(handle(order("s"),"run",robot.lease(),&open,&|_|()).unwrap()["stopped"],true);
    assert_eq!(fs::read_to_string(&mark).unwrap().lines().count(),1);
}
