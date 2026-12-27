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
            chat:String::new(),folder:String::new(),files:Value::Null,seconds:0,client:("claude".into(),String::new(),Value::Null),servers:Vec::new()}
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
#[test] fn others_see_all_that_is_at_work_here_also_between_two_steps(){
    let robot=Robot::new();
    let begun=|scope:&str,target:&str,about:&str,since:&str,ended:Option<u64>|{
        let work=Arc::new(Work::default());
        if let Some(s)=ended{
            work.finish(Ok(Value::Null));
            work.state.lock().unwrap().ended=Some(Instant::now().checked_sub(Duration::from_secs(s)).unwrap());
        }
        TASKS.lock().unwrap().push(Entry{scope:scope.into(),task:format!("{scope}-{about}"),target:target.into(),about:about.into(),since:since.into(),work});
    };
    let seen=|own:&str,all:bool|elsewhere(own,all).as_array().into_iter().flatten().filter(|x|x["since"].as_str().unwrap().starts_with("seen ")).cloned().collect::<Vec<_>>();
    begun("seen-a","mcp","MCP lab set","seen 1",Some(20));
    begun("seen-a","mcp","MCP lab look","seen 1",Some(3));  // Between two steps.
    begun("seen-b","mcp","MCP lab scan","seen 2",None);  // Two things side by side, and one that is over.
    begun("seen-b","windows","a script","seen 2",Some(0));
    begun("seen-b","computer","Codex","seen 2",None);
    begun("seen-c","windows","a script","seen 3",Some(BREAK.as_secs()+1));  // Over for long.
    begun("seen-d","instrument","read_laser","seen 4",None);
    let (a,b,d)=(json!({"since":"seen 1","last":"MCP lab look"}),json!({"since":"seen 2","runs":["MCP lab scan","Codex"]}),json!({"since":"seen 4","runs":["read_laser"]}));
    assert_eq!(seen("other",true),[a.clone(),b.clone(),d.clone()]);
    assert_eq!((seen("seen-d",true),seen("other",false)),(vec![a,b],vec![d]));
    // The next step belongs to the same work, and after a long break something new begins.
    for (scope,same) in [("seen-a",true),("seen-c",false)]{
        let mut order=robot.order("windows","echo 1");
        order.scope=scope.into();
        handle(order,"stop",robot.lease(),&AtomicBool::new(false),&|_|{}).unwrap();
        let tasks=TASKS.lock().unwrap();
        assert_eq!(tasks.iter().rev().find(|e|e.scope==scope).unwrap().since.starts_with("seen "),same);
    }
    TASKS.lock().unwrap().retain(|e|!e.scope.starts_with("seen-"));
}
#[test] fn what_others_see_names_the_device_and_nothing_that_was_said_to_it(){
    let robot=Robot::new();
    let about=|target:&str,text:&str|{let mut o=robot.order(target,text);o.folder=if target=="computer"{"D:/lab".into()}else{String::new()};o.about()};
    for (target,text,shown) in [("windows","$key='abcdefgh1234'; login $key","a script"),("computer","change the plan of Dana","Claude Code D:/lab"),
        ("mcp",r#"{"op":"call","server":"laser","tool":"set","arguments":{"token":"x1"}}"#,"MCP laser set"),("mcp",r#"{"op":"list","server":"laser"}"#,"MCP laser list"),
        ("instrument",r#"{"op":"run","program":"read_laser","input":{"ch":4}}"#,"read_laser")]{assert_eq!(about(target,text),shown)}
}
#[test] fn a_conversation_is_at_work_as_long_as_its_round_goes_on(){
    assert!(!at_work("round-a"));
    rounds(&[],&["round-a".into()]);
    assert!(at_work("round-a")&&!at_work("round-b"));
    rounds(&["round-a".into()],&[]);
    assert!(!at_work("round-a"));
    // What goes on after the answer counts, what has ended does not.
    let work=Arc::new(Work::default());
    TASKS.lock().unwrap().push(Entry{scope:"round-a".into(),task:"round-a-1".into(),target:"mcp".into(),about:"MCP lab scan".into(),since:"now".into(),work:work.clone()});
    assert!(at_work("round-a"));
    work.finish(Ok(Value::Null));
    assert!(!at_work("round-a"));
    TASKS.lock().unwrap().retain(|e|e.scope!="round-a");
}
#[test] fn what_a_script_has_printed_so_far_can_be_seen_while_it_runs(){
    let robot=Robot::new();
    let order=robot.order("windows",&either("'point 1'; Start-Sleep 3; 'point 2'","echo 'point 1'; sleep 3; echo 'point 2'"));
    let seen=Mutex::new(Vec::new());
    let v=handle(order,"run",robot.lease(),&AtomicBool::new(false),&|v|seen.lock().unwrap().push(v)).unwrap();
    let seen=seen.into_inner().unwrap();
    assert!(seen.iter().any(|s|s["shown"]["output"]=="point 1"),"{seen:?}");
    assert!(v["output"].as_str().unwrap().contains("point 2"),"{v}");
}
#[test] fn of_much_that_is_printed_the_beginning_and_the_end_stay(){
    let mut said=Said::default();
    // It comes in pieces of any length.
    let mut put=|text:&str|{for part in text.as_bytes().chunks(7){said.add(part,2000)}said.text()};
    put("温度 5\r\n");
    for i in 0..400{put(&format!("point {i}\n"));}
    put("-----BEGIN PRIVATE KEY-----\n");
    for _ in 0..200{put("b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW\n");}
    let text=put("-----END PRIVATE KEY-----\nValueError: no answer on COM4");
    assert!(text.starts_with("温度 5\npoint 0\n")&&text.ends_with("ValueError: no answer on COM4"),"{text}");
    assert!(text.contains("\npoint 399\n")&&text.contains("省略了约")&&!text.contains("b3Blb")&&text.len()<2300,"{text}");
    // Nothing is written over, however a line ends: a device with only a carriage return, a bar that grows, Windows, UTF-16.
    let wide:Vec<u8>="Name\r\n\r\nUbuntu\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
    for (said,shown) in [(&b"VOLT 1.25\rCURR 0.3\r"[..],"VOLT 1.25\nCURR 0.3"),(b"\r 10%\r 20%\r\nready\r\r\n\n5","10%\n 20%\nready\n\n5"),(b"a\r\n\r\nb\n\nc\r\n","a\n\nb\n\nc"),(&wide,"Name\n\nUbuntu")]{
        for size in [1,2,3,64]{
            let mut all=Said::default();
            for part in said.chunks(size){all.add(part,2000)}
            assert_eq!(all.text(),shown,"{size}");
        }
    }
    // A bar takes no more than a quarter and pushes nothing out. Its last state is there, and what a device has said.
    let mut said=Said::default();
    let mut put=|text:&str|{for part in text.as_bytes().chunks(7){said.add(part,2000)}said.text()};
    put("start\r\nIDN 7\rVOLT 1.25\r");
    for i in 0..300{put(&format!("\r {i}/300 |####|"));if i==120{put("the lock is lost\n");}}
    let text=put("\nsaved\n");
    assert!(text.starts_with("start\n〔这里省略了约")&&text.contains("只以回车结尾")&&text.contains("120/300 |####|the lock is lost\n")&&text.ends_with("298/300 |####|\n 299/300 |####|\nsaved")&&text.len()<900,"{text}");
    for i in 0..400{put(&format!("point {i}\n"));}
    let text=put("\r 1%\r 2%");
    let [before,after]=text.split("〔这里省略了约").collect::<Vec<_>>()[..] else{panic!("{text}")};
    assert!(before.starts_with("start\n 120/300 |####|the lock is lost\n 299/300 |####|\nsaved\npoint 0\n")&&after.ends_with("point 399\n\n 1%\n 2%")&&!after.contains("回车")&&text.len()<2200,"{text}");
    // One endless line has only a beginning.
    let mut said=Said::default();
    for _ in 0..500{said.add("[1.5, 2.5], 温".as_bytes(),2000)}
    assert!(said.cut&&said.text().starts_with("[1.5, 2.5], 温[1.5")&&(1990..=2000).contains(&said.text().len()));
    // How much is missing counts all of it, also once the next line has pushed out what was left.
    for _ in 0..200{said.add(&[b'x';1024],2000)}
    said.add(b"\nsaved\n",2000);
    assert_eq!(said.text(),"〔这里省略了约 208 KB。需要全部时让脚本写进文件〕\nsaved");
}
#[test] fn a_script_goes_on_like_in_a_window_and_the_next_one_finds_its_files(){
    let robot=Robot::new();
    let v=robot.run("windows",&either("$said=cmd /c 'echo slow>&2&echo RESULT 42' 2>&1; $said|Out-String; Get-Item C:\\no\\such; '温度 5'|sort.exe; Set-Content data.csv 7",
        "ls /no/such; echo RESULT 42; echo '温度 5' | sort; echo 7 > data.csv")).unwrap();
    let said=v["output"].as_str().unwrap();
    assert!(v["status"]==0&&said.contains("RESULT 42")&&said.ends_with("温度 5")&&v["stderr"].as_str().unwrap().contains("such"),"{v}");
    assert_eq!(robot.run("windows",&either("Get-Content data.csv","cat data.csv")).unwrap()["output"],"7");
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
}
#[test] fn what_a_script_leaves_running_can_still_save_its_results(){
    let robot=Robot::new();
    let all=robot.dir.join("machine-work/scope");
    // An empty folder from before the last start of this PC goes: nothing that runs is older. No other one does.
    let started=os::started().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let [old,full,since]=[1000,2000,started+1_000_000_000].map(|at|all.join(format!("task-{at}")));
    for own in [&old,&full,&since]{for dir in ["in","out"]{fs::create_dir_all(own.join(dir)).unwrap();}}
    fs::write(full.join("out/data.csv"),"7").unwrap();
    let v=robot.run("windows",&either("$p=\"Start-Sleep 3; Set-Content '$env:LABTWIN_OUTPUT_DIR\\late.txt' 7\"; Start-Process powershell -ArgumentList '-NoProfile','-Command',$p -NoNewWindow",
        "(sleep 3; echo 7 > \"$LABTWIN_OUTPUT_DIR/late.txt\") & echo")).unwrap();
    assert!(v["folder"].is_null()&&v["status"]==0,"{v}");
    assert!(!old.exists()&&full.join("out/data.csv").exists()&&since.join("out").exists());
    let late=fs::read_dir(&all).unwrap().map(|e|e.unwrap().path()).find(|p|![&full,&since].contains(&p)).unwrap().join("out/late.txt");
    let start=Instant::now();
    while !late.exists()&&start.elapsed().as_secs()<30{thread::sleep(Duration::from_millis(100));}
    assert!(late.exists());
}
#[test] fn a_password_stays_here_wherever_it_stands_in_a_line(){
    for (said,shown) in [
        (r#"{"port":3,"password":"x y","on":true}"#,r#"{"port":3,"password":"〔已隐去〕","on":true}"#),
        (r#"{"port":3,"password":"","api_key":null}"#,r#"{"port":3,"password":"","api_key":null}"#),
        ("connect -Port 3 -Password abc -Fast","connect -Port 3 -Password 〔已隐去〕 -Fast"),
        ("$port=3; $env:API_KEY='abc'; go","$port=3; $env:API_KEY='〔已隐去〕'; go"),
        ("the password is not needed: go on","the password is not needed: go on"),
        (r#"{"name":"open","takes":{"password":{"type":"string"}}}"#,r#"{"name":"open","takes":{"password":{"type":"string"}}}"#),
        ("password=abc","〔这一行含有密码或密钥，没有传出〕"),
        // One complete value, however it is written, and nothing else.
        (r#"{"port":3,"password":"ab\"cd","on":true}"#,r#"{"port":3,"password":"〔已隐去〕","on":true}"#),
        (r#"{"text":"{\"port\":3,\"password\":\"a\\\"b\",\"on\":1}"}"#,r#"{"text":"{\"port\":3,\"password\":\"〔已隐去〕\",\"on\":1}"}"#),
        (r#"{"port":3,"password":["x","y"],"on":1}"#,r#"{"port":3,"password":[〔已隐去〕],"on":1}"#),
        (r#"{"port":3,"password":{"value":"x"},"on":1}"#,r#"{"port":3,"password":{〔已隐去〕},"on":1}"#),
        (r#"connect -Port 3 -Password (ConvertTo-SecureString "x)" -AsPlainText) -Fast"#,"connect -Port 3 -Password (〔已隐去〕) -Fast"),
        ("connect -Port 3 -Password 'it''s' -Fast","connect -Port 3 -Password '〔已隐去〕' -Fast"),
        ("open -NoPassword -Description lab","open -NoPassword -Description lab"),
        (r#"{"password":null,"port":3}"#,r#"{"password":null,"port":3}"#),
        // A key goes as a whole, and what follows it stays.
        ("a\n-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXk=\nAAAAB3Nz+/==\n-----END OPENSSH PRIVATE KEY-----\nThe next line.","a\n〔这一行含有密码或密钥，没有传出〕\n〔这一行含有密码或密钥，没有传出〕\nThe next line."),
        ("git clone https://lab:s3cret@example.org/x.git","git clone https://lab:〔已隐去〕@example.org/x.git"),
        // A name of that kind before an address, and in it.
        (r#"{"port":3,"password":"https://user:pw@host/","on":1}"#,r#"{"port":3,"password":"〔已隐去〕","on":1}"#),
        (r#"git push "https://x-access-token:$env:GITHUB_TOKEN@example.org/x.git" main"#,r#"git push "https://x-access-token:〔已隐去〕@example.org/x.git" main"#)]{assert_eq!(visible(said),shown)}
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
    // Each run has a folder of its own to begin with.
    fs::write(robot.dir.join("instruments").join(&stage),format!("# LabTwin: moves the stage\n{}",either("$x=[Console]::In.ReadToEnd(); if(Test-Path scan.csv){exit 9}; Set-Content scan.csv 1; Start-Sleep 3; \"moved $x\"",
        "x=$(cat); [ -e scan.csv ] && exit 9; echo 1 > scan.csv; sleep 3; printf 'moved %s' \"$x\""))).unwrap();
    assert!(prepared(&robot.dir));
    let closed=AtomicBool::new(false);
    let v=handle(robot.order("instrument",r#"{"op":"list"}"#),"run",robot.lease(),&closed,&|_|()).unwrap();
    assert_eq!(v,json!({"programs":[{"program":stage,"description":"moves the stage"}]}));
    let call=&json!({"op":"run","program":stage,"input":{"to":"样品","mm":2}}).to_string();
    let v=thread::scope(|s|{
        s.spawn(||{thread::sleep(Duration::from_millis(1200));robot.sandbox(true)});
        handle(robot.order("instrument",call),"run",robot.lease(),&closed,&|_|()).unwrap()
    });
    assert_eq!((&v["status"],&v["output"]),(&json!(0),&json!(r#"moved {"mm":2,"to":"\u6837\u54c1"}"#)));
    robot.sandbox(false);
    assert_eq!(handle(Order{task:"again".into(),..robot.order("instrument",call)},"run",robot.lease(),&closed,&|_|()).unwrap()["status"],0);
    robot.sandbox(true);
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
