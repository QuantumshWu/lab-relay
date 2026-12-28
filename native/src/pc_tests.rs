use super::*;
use std::sync::Condvar;
/// The same script for PowerShell and for zsh.
fn either(windows:&str,mac:&str)->String{(if cfg!(windows){windows}else{mac}).into()}
/// A word, and a minute in which nothing happens.
pub(crate) const MINUTE:&str=if cfg!(windows){"echo begun; ping -n 60 127.0.0.1"}else{"echo begun; sleep 60"};
/// A file grows as long as the script runs, whoever has started what.
fn ticks(file:&Path)->String{
    let file=file.display();
    either(&format!("Start-Process powershell -NoNewWindow -Wait -ArgumentList '-NoProfile','-Command',\"while(1){{Add-Content '{file}' x; Start-Sleep -Milliseconds 100}}\""),
        &format!("( while :; do echo x >> '{file}'; sleep 0.1; done ) & wait"))
}
fn size(file:&Path)->u64{fs::metadata(file).map_or(0,|m|m.len())}
pub(crate) fn wait(what:&str,mut done:impl FnMut()->bool){
    let start=Instant::now();
    while !done(){assert!(start.elapsed().as_secs()<40,"{what}");thread::sleep(Duration::from_millis(30));}
}
/// A robot with an owner, and one more person.
pub(crate) struct Robot{pub dir:PathBuf,pub actor:String,pub guest:String}
impl Robot{
    pub fn new()->Self{
        let dir=os::temp().join(format!("labtwin-pc-test-{}-{}",std::process::id(),stamp()));
        fs::create_dir_all(dir.join("state")).unwrap();
        Self::of(dir)
    }
    pub fn of(dir:PathBuf)->Self{
        use sha2::{Digest,Sha256};
        fs::write(dir.join("state/.env"),"FEISHU_APP_ID=cli_fixture\nFEISHU_APP_SECRET=synthetic\nFEISHU_ALLOWED_USERS=ou_primary\n").unwrap();
        workspace::initialize_owner(&dir).unwrap();
        let actor=workspace::owner_key(&dir).unwrap().unwrap();
        let robot=Self{dir,actor,guest:format!("{:x}",Sha256::digest("LabTwin-owner-v1\0cli_fixture\0ou_guest"))};
        robot.rights(json!({}));
        robot
    }
    /// The sandbox is off, unless it says something else.
    pub fn rights(&self,members:Value){
        // As the window does it: never half a file.
        let mut all=json!({"issuer":self.actor,"sandbox":false});
        for (k,v) in members.as_object().unwrap(){all[k]=v.clone();}
        let new=self.dir.join("access/new.json");
        fs::write(&new,all.to_string()).unwrap();
        fs::rename(new,self.dir.join("access/members.json")).unwrap();
    }
    pub fn person(&self,actor:&str)->Person{Person{root:self.dir.clone(),scope:"scope".into(),actor:actor.into()}}
    fn rows(&self)->Vec<Value>{
        fs::read_to_string(self.dir.join("machine-work/history.log")).unwrap().lines().map(|l|serde_json::from_str(l).unwrap()).collect()
    }
    fn at(&self,name:&str)->PathBuf{self.dir.join("machine-work/scope").join(name)}
}
impl Drop for Robot{fn drop(&mut self){let _=fs::remove_dir_all(&self.dir);}}
/// What a desk hears from this PC.
struct Desk{hands:Arc<Hands>,came:Arc<(Mutex<Vec<Value>>,Condvar)>,next:std::cell::Cell<u64>}
impl Desk{
    fn of(robot:&Robot,actor:&str)->Self{
        let came=Arc::new((Mutex::new(Vec::new()),Condvar::new()));
        let into=came.clone();
        let hands=Hands::new("no-such-robot".into(),"d".repeat(32),robot.person(actor),Arc::new(move|v|{into.0.lock().unwrap().push(v);into.1.notify_all()}));
        Self{hands,came,next:std::cell::Cell::new(1)}
    }
    fn begin(&self,mut line:Value)->u64{
        let id=self.next.replace(self.next.get()+1);
        line["id"]=json!(id);
        self.hands.hear(line);
        id
    }
    /// All that came for this number, as soon as there is enough of it.
    fn until(&self,id:u64,enough:impl Fn(&[Value])->bool)->Vec<Value>{
        let start=Instant::now();
        let mut came=self.came.0.lock().unwrap();
        loop{
            let own:Vec<_>=came.iter().filter(|v|v["id"]==id).cloned().collect();
            if enough(&own){return own}
            assert!(start.elapsed().as_secs()<40,"{own:?}");
            came=self.came.1.wait_timeout(came,Duration::from_secs(1)).unwrap().0;
        }
    }
    /// What it has printed, and how it has ended.
    fn end(&self,id:u64)->(String,Value){
        let all=self.until(id,|all|all.iter().any(|v|v["pc"]=="end"));
        assert_eq!(all.iter().filter(|v|v["pc"]=="end").count(),1);
        (all.iter().filter_map(|v|v["text"].as_str()).collect(),all.last().unwrap().clone())
    }
    fn run(&self,script:&str)->(String,Value){self.end(self.begin(json!({"pc":"run","script":script})))}
}

#[test] fn the_pc_knows_the_name_of_its_time_zone(){
    let name=zone();
    assert!(name=="UTC"||name.contains('/'),"{name}");
}
#[test] fn history_is_bounded_and_readable(){
    let robot=Robot::new();
    let dir=robot.dir.join("access");
    let row=json!({"by":"a".repeat(64),"program":"script","run":"1","input":"温度 ".repeat(30_000)});
    for _ in 0..45{record(&dir,row.clone()).unwrap()}
    let sizes=["history.log","history.old.log"].map(|f|size(&dir.join(f)));
    assert!(sizes.iter().all(|n|*n<=LOG_LIMIT+row.to_string().len() as u64+40));
    let last=fs::read_to_string(dir.join("history.log")).unwrap().lines().last().unwrap().to_owned();
    assert!(last.starts_with(r#"{"at":"20"#)&&serde_json::from_str::<Value>(&last).unwrap()["run"]=="1");
}
#[test] fn a_password_stays_out_of_the_record_wherever_it_stands_in_a_line(){
    for (said,shown) in [
        (r#"{"port":3,"password":"x y","on":true}"#,r#"{"port":3,"password":"〔已隐去〕","on":true}"#),
        (r#"{"port":3,"password":"","api_key":null}"#,r#"{"port":3,"password":"","api_key":null}"#),
        ("connect -Port 3 -Password abc -Fast","connect -Port 3 -Password 〔已隐去〕 -Fast"),
        ("$port=3; $env:API_KEY='abc'; go","$port=3; $env:API_KEY='〔已隐去〕'; go"),
        ("the password is not needed: go on","the password is not needed: go on"),
        (r#"{"name":"open","takes":{"password":{"type":"string"}}}"#,r#"{"name":"open","takes":{"password":{"type":"string"}}}"#),
        ("password=abc","〔这一行含有密码或密钥，没有记录〕"),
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
        ("a\n-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXk=\nAAAAB3Nz+/==\n-----END OPENSSH PRIVATE KEY-----\nThe next line.","a\n〔这一行含有密码或密钥，没有记录〕\n〔这一行含有密码或密钥，没有记录〕\nThe next line."),
        ("git clone https://lab:s3cret@example.org/x.git","git clone https://lab:〔已隐去〕@example.org/x.git"),
        // A name of that kind before an address, and in it.
        (r#"{"port":3,"password":"https://user:pw@host/","on":1}"#,r#"{"port":3,"password":"〔已隐去〕","on":1}"#),
        (r#"git push "https://x-access-token:$env:GITHUB_TOKEN@example.org/x.git" main"#,r#"git push "https://x-access-token:〔已隐去〕@example.org/x.git" main"#)]{assert_eq!(visible(said),shown)}
}
#[test] fn output_is_readable_as_soon_as_it_can_be(){
    let said=|parts:&[&[u8]]|{
        let mut open=Vec::new();
        let mut all:Vec<_>=parts.iter().map(|p|{open.extend_from_slice(p);letters(&mut open,false)}).collect();
        all.push(letters(&mut open,true));
        all
    };
    // A bar and a question have no end of a line. A letter can come in two parts.
    assert_eq!(said(&[b"\r 10%",b"\r 20%",b"\n"]),["\r 10%","\r 20%","\n",""]);
    let bytes="温度 5\n".as_bytes();
    assert_eq!(said(&[&bytes[..4],&bytes[4..]]),["温","度 5\n",""]);
    let wide:Vec<u8>="Ubuntu\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(said(&[&wide]).concat(),"Ubuntu\n");
    assert_eq!(said(&[b"a\r\nb\r",b"\n50%\r",b"60%"]),["a\nb","\n50%","\r60%",""]);
    // What is not in UTF-8 waits for the end of its line, and the lines around it do not suffer.
    let all=said(&["度\n".as_bytes(),b"\xce\xc2",b"\xb6\xc8 5\n","度".as_bytes()]);
    assert_eq!((&*all[0],&*all[1],&*all[3]),("度\n","","度"));
    assert!(all[2].ends_with(" 5\n"));
}
#[test] fn a_script_works_like_in_front_of_the_pc(){
    let robot=Robot::new();
    let desk=Desk::of(&robot,&robot.actor);
    // Its own environment, every path and both channels. After an error it goes on like in a window.
    let (said,end)=desk.run(&either("$env:USERPROFILE; $said=cmd /c 'echo slow>&2&echo RESULT 42' 2>&1; $said|Out-String; Get-Item C:\\no\\such; '温度 5'|sort.exe; Set-Content data.csv 7; exit 4",
        "echo $HOME; ls /no/such; echo RESULT 42; echo '温度 5' | sort; echo 7 > data.csv; exit 4"));
    let home=os::home().unwrap().to_string_lossy().into_owned();
    assert!(end==json!({"pc":"end","id":1,"code":4})&&[&*home,"RESULT 42","温度 5","such"].iter().all(|s|said.contains(s)),"{end} {said}");
    let log=robot.rows();
    assert!(log.len()==2&&log[0]["input"].as_str().unwrap().contains("RESULT 42")&&log[0]["by"]==robot.actor&&log[0]["program"]=="script");
    assert!(log[0]["exit"].is_null()&&log[1]["exit"]==4&&log[1]["run"]==log[0]["run"]&&log[1]["input"].is_null());
    // The next one finds its files.
    assert_eq!(desk.run(&either("Get-Content data.csv","cat data.csv")).0.trim(),"7");
    // A program that is left running neither holds up the end nor ends with it, and what it prints later goes nowhere.
    let start=Instant::now();
    let (said,_)=desk.run(&either("$p=Start-Process ping -ArgumentList '-n 15 127.0.0.1' -PassThru -NoNewWindow; $p.Id","sleep 15 & echo $!"));
    let id=said.lines().find_map(|l|l.trim().parse::<u32>().ok()).unwrap();
    assert!(start.elapsed().as_secs()<9);
    let (said,_)=desk.run(&either(&format!("(Get-Process -Id {id}).ProcessName; Stop-Process -Id {id}"),&format!("basename $(ps -o comm= -p {id}); kill {id}")));
    assert_eq!(said.trim().to_lowercase(),either("ping","sleep"));
    assert_eq!(desk.came.0.lock().unwrap().iter().rfind(|v|v["id"]==3).unwrap()["pc"],"end");
}
#[test] fn what_a_script_prints_comes_while_it_runs_and_several_run_beside_each_other(){
    let robot=Robot::new();
    let desk=Desk::of(&robot,&robot.actor);
    let first=desk.begin(json!({"pc":"run","script":either("[Console]::Write('point 1? '); while(!(Test-Path go)){sleep -m 50}; 'point 2'","printf 'point 1? '; while [ ! -e go ]; do sleep 0.05; done; echo 'point 2'")}));
    let seen=desk.until(first,|all|!all.is_empty());
    assert_eq!(seen[0],json!({"pc":"out","id":first,"text":"point 1? "}));
    assert_eq!(desk.run(&either("Set-Content go 1","echo 1 > go")).1["code"],0);
    let (said,end)=desk.end(first);
    assert_eq!((said.trim(),&end["code"]),("point 1? point 2",&json!(0)));
}
#[test] fn a_script_ends_with_a_stop_with_the_right_and_with_its_desk(){
    let robot=Robot::new();
    let desk=Desk::of(&robot,&robot.actor);
    let file=robot.dir.join("ticks");
    let ways:[(&str,&dyn Fn(u64));3]=[
        (STOPPED,&|id|desk.hands.hear(json!({"pc":"stop","id":id}))),
        // Once somebody may start prepared programs only, nothing else goes on.
        (REVOKED,&|_|desk.hands.limit(Reach::Programs)),
        (GONE,&|_|desk.hands.end())];
    for (why,end) in ways{
        let id=desk.begin(json!({"pc":"run","script":ticks(&file)}));
        let before=size(&file);
        wait("it runs",||size(&file)>before+6);
        end(id);
        assert_eq!(desk.end(id).1["error"],why);
        // With everything that it has started.
        let left=size(&file);
        thread::sleep(Duration::from_millis(600));
        assert_eq!(size(&file),left,"{why}");
        assert_eq!(robot.rows().last().unwrap()["exit"],why);
    }
    // Later lines for something that is over begin nothing.
    let count=desk.came.0.lock().unwrap().len();
    desk.hands.hear(json!({"pc":"run","id":1,"script":"1"}));
    desk.hands.hear(json!({"pc":"stop","id":77}));
    thread::sleep(Duration::from_millis(300));
    assert_eq!(desk.came.0.lock().unwrap().len(),count);
}
#[test] fn a_script_ends_after_the_given_time_and_never_runs_without_a_right_or_a_record(){
    let robot=Robot::new();
    let desk=Desk::of(&robot,&robot.actor);
    let start=Instant::now();
    let (said,end)=desk.end(desk.begin(json!({"pc":"run","seconds":2,"script":MINUTE})));
    assert!(said.starts_with("begun")&&end["error"].as_str().unwrap().contains("2 秒")&&start.elapsed().as_secs()<9,"{end} {said}");
    let mark=robot.dir.join("ran");
    let script=format!("echo x > '{}'",mark.display());
    robot.rights(json!({"sandbox":true}));
    assert_eq!(desk.run(&script).1["error"],DENIED);
    robot.rights(json!({}));
    let log=robot.dir.join("machine-work/history.log");
    fs::remove_file(&log).unwrap();fs::create_dir(&log).unwrap();
    assert_eq!(desk.run(&script).1["error"],UNLOGGED);
    assert!(!mark.exists());
}
#[test] fn a_prepared_program_goes_on_without_the_right_and_its_files_can_be_fetched(){
    let robot=Robot::new();
    fs::create_dir(robot.dir.join("instruments")).unwrap();
    assert!(!prepared(&robot.dir));
    let stage=either("stage.ps1","stage.sh");
    // Each run has a folder of its own to begin with.
    fs::write(robot.dir.join("instruments").join(&stage),format!("# LabTwin: moves the stage\n{}",either(
        "$x=[Console]::In.ReadToEnd(); if(Test-Path scan.csv){exit 9}; Set-Content \"$env:LABTWIN_OUTPUT_DIR\\scan.csv\" 1; Start-Sleep 2; \"moved $x\"",
        "x=$(cat); [ -e scan.csv ] && exit 9; echo 1 > $LABTWIN_OUTPUT_DIR/scan.csv; sleep 2; printf 'moved %s' \"$x\""))).unwrap();
    assert!(prepared(&robot.dir));
    let guest=json!({"operators":["ou_guest"],"computer":false});
    robot.rights(guest.clone());
    let desk=Desk::of(&robot,&robot.guest);
    assert_eq!(desk.end(desk.begin(json!({"pc":"programs"}))).0,format!("{stage}  moves the stage\n"));
    assert_eq!(desk.run("echo 1").1["error"],DENIED);
    let id=desk.begin(json!({"pc":"program","name":stage,"input":r#"{"to":"样品","mm":2}"#}));
    thread::sleep(Duration::from_millis(900));
    robot.rights(json!({"sandbox":true}));
    desk.hands.limit(Reach::Nothing);
    desk.hands.end();  // Nor does it end with its desk.
    let (said,end)=desk.end(id);
    assert!(end["code"]==0&&said.contains(r#"moved {"mm":2,"to":"\u6837\u54c1"}"#),"{end} {said}");
    robot.rights(guest);
    let (said,end)=desk.end(desk.begin(json!({"pc":"program","name":stage,"input":""})));
    assert!(end["code"]==0&&said.contains("moved {}"),"{end} {said}");
    // What it has saved is theirs, and nothing else on this PC.
    let file=said.lines().find(|l|l.ends_with("scan.csv")).unwrap();
    let id=desk.begin(json!({"pc":"get","path":file}));
    assert_eq!(desk.end(id).1["code"],0);
    assert_eq!(STANDARD.decode(desk.until(id,|_|true)[0]["data"].as_str().unwrap()).unwrap()[0],b'1');
    for path in [robot.dir.join("access/members.json").display().to_string(),"../../access/members.json".into(),"~/x".into()]{
        assert_eq!(desk.end(desk.begin(json!({"pc":"get","path":path}))).1["error"],DENIED,"{path}");
    }
    for (name,input) in [("no.py","{}"),(&*stage,"[1]"),(&*stage,"{")]{assert!(desk.end(desk.begin(json!({"pc":"program","name":name,"input":input}))).1["error"].is_string())}
}
#[test] fn files_of_any_size_go_there_and_back(){
    let robot=Robot::new();
    let desk=Desk::of(&robot,&robot.actor);
    let data:Vec<u8>=(0..PART*2+5).map(|n|(n*7%251) as u8).collect();
    let put=|path:&str,parts:&[&[u8]],whole:bool|{
        let id=desk.next.get();
        desk.next.set(id+1);
        for (n,part) in parts.iter().enumerate(){
            let mut line=json!({"pc":"put","id":id,"path":path,"data":STANDARD.encode(part)});
            if n+1<parts.len()||!whole{line["more"]=json!(true)}
            desk.hands.hear(line);
        }
        id
    };
    // A path that is not complete begins in the folder of the conversation, as in a script.
    let parts:Vec<_>=data.chunks(PART).collect();
    let (said,end)=desk.end(put("数据, 1.bin",&parts,true));
    assert!(end["code"]==0&&said.ends_with(&format!("数据, 1.bin ({} bytes)\n",data.len())),"{end} {said}");
    assert!(fs::read(robot.at("数据, 1.bin")).unwrap()==data);
    let id=desk.begin(json!({"pc":"get","path":robot.at("数据, 1.bin")}));
    let all=desk.until(id,|all|all.iter().any(|v|v["pc"]=="end"));
    let back:Vec<u8>=all.iter().filter_map(|v|v["data"].as_str()).flat_map(|s|STANDARD.decode(s).unwrap()).collect();
    assert!(all.len()==4&&back==data&&all[3]["code"]==0);
    // An empty file is a file. A new one takes the place of the old one.
    assert_eq!(desk.end(put("数据, 1.bin",&[b""],true)).1["code"],0);
    assert_eq!(size(&robot.at("数据, 1.bin")),0);
    // One that is not complete does not appear, and nothing of it stays.
    let id=put("half.bin",&parts[..2],false);
    wait("it has begun",||fs::read_dir(robot.at("")).unwrap().count()>1);
    desk.hands.hear(json!({"pc":"stop","id":id}));
    assert_eq!(desk.end(id).1["error"],STOPPED);
    assert_eq!(fs::read_dir(robot.at("")).unwrap().count(),1);
    for path in ["","no/such/folder/x.bin","."]{assert!(desk.end(put(path,&[b"x"],true)).1["error"].is_string(),"{path}")}
    for path in ["no.bin","."]{assert!(desk.end(desk.begin(json!({"pc":"get","path":path}))).1["error"].as_str().unwrap().contains("scope"),"{path}")}
}
#[test] fn an_mcp_server_is_spoken_to_as_it_is_and_ends_with_its_desk(){
    let robot=Robot::new();
    let desk=Desk::of(&robot,&robot.actor);
    let (file,mark)=(robot.dir.join("server.ps1"),robot.dir.join("ended"));
    fs::write(&file,"\u{feff}param($mark)\n$e=[Text.UTF8Encoding]::new($false);[Console]::InputEncoding=$e;[Console]::OutputEncoding=$e;[Console]::Error.WriteLine('lab server')
while($null -ne ($l=[Console]::In.ReadLine())){
  if($l -match 'big'){[Console]::Out.WriteLine('{\"big\":\"'+('度'*1000000)+'\"}')}
  elseif($l -match 'die'){[Console]::Error.WriteLine('no answer on COM4');exit 3}
  else{[Console]::Out.WriteLine($l)}
}
Set-Content $mark 1").unwrap();
    let cmd=os::scripted(&file);
    let mut args:Vec<_>=cmd.get_args().map(|a|a.to_str().unwrap().to_owned()).collect();
    args.push(mark.to_str().unwrap().into());
    let name=format!("lab-{}",std::process::id());
    servers::handle("servers.set",&json!({"name":name,"command":cmd.get_program().to_str().unwrap(),"args":args})).unwrap();
    let begin=||desk.begin(json!({"pc":"mcp","server":name}));
    let say=|id:u64,text:&str|desk.hands.hear(json!({"pc":"line","id":id,"text":text}));
    let id=begin();
    let call=r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"set","arguments":{"样品":"度","password":"x"}}}"#;
    say(id,call);
    assert_eq!(desk.until(id,|all|!all.is_empty())[0],json!({"pc":"line","id":id,"text":call}));
    say(id,r#"{"method":"big"}"#);
    assert_eq!(desk.until(id,|all|all.len()>1)[1]["text"].as_str().unwrap().len(),3_000_010);
    // Each use of a tool is on record, without its passwords.
    let rows=robot.rows();
    assert!(rows.len()==2&&rows[1]["program"]==format!("mcp {name}")&&rows[1]["input"]==r#"{"arguments":{"password":"〔已隐去〕","样品":"度"},"name":"set"}"#,"{rows:?}");
    // It is given the time to end in its own way.
    desk.hands.end();
    assert!(mark.exists()&&desk.end(id).1["error"]==GONE);
    let id=begin();
    say(id,"die");
    let why=desk.end(id).1["error"].as_str().unwrap().to_owned();
    assert!(why.contains("退出代码 3")&&why.ends_with("no answer on COM4"),"{why}");
    servers::handle("servers.remove",&json!({"name":name})).unwrap();
    assert!(desk.end(begin()).1["error"].is_string());
}
#[test] fn the_model_needs_no_right_and_says_why_it_does_not_answer(){
    let robot=Robot::new();
    robot.rights(json!({"sandbox":true}));
    let desk=Desk::of(&robot,&robot.guest);
    let end=desk.end(desk.begin(json!({"pc":"model","headers":{},"request":{"messages":[]}}))).1;
    assert!(end["status"].as_u64().is_some_and(|n|n>=400)&&end["error"].is_string(),"{end}");
}
