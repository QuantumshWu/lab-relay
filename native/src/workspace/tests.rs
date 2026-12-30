use super::*;

// Never consult or override the operator's real profile, Docker engine or Feishu.
struct TestHome(PathBuf);
impl TestHome {
    fn new() -> Self {
        let path = crate::os::temp().join(format!("labrelay-test-{}-{}",std::process::id(),stamp()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn run(&self,op:&str,args:Value) -> Value { run(&self.0,op,&args).unwrap() }
    fn fail(&self,op:&str,args:Value) { assert!(run(&self.0,op,&args).is_err()); }
    fn create(&self,id:&str) -> Value {
        self.run("create",json!({"id":id,"name":"测试助手","domain":"实验","scope":"测试样品",
            "notes":"室温测试 50 Ω/□\r\n初版","avatar":"sea","password":"ignored-IPC-unknown"}))
    }
}
impl Drop for TestHome {
    fn drop(&mut self) {
        if self.0.parent()==Some(crate::os::temp().as_path()) && check_link(&self.0).is_ok() {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
}

#[test]
fn audience_urls_are_derived_from_the_bound_application_only(){
    assert_eq!(portal_url("cli_test01","feishu","audienceAdmin").unwrap(),"https://www.feishu.cn/admin/appCenter/manage/cli_test01");
    assert_eq!(portal_url("cli_test01","feishu","appOwner").unwrap(),"https://open.feishu.cn/app/cli_test01/baseinfo");
    assert_eq!(portal_url("cli_test01","feishu","audienceAuth").unwrap(),"https://open.feishu.cn/app/cli_test01/auth");
    assert_eq!(portal_url("cli_a","lark","audienceAuth").unwrap(),"https://open.larksuite.com/app/cli_a/auth");
    assert!(portal_url("cli_test01","other.example","appOwner").is_err());
    for bad in ["cli_", "cli_test/path","cli_test?url=evil","cli_user#fragment","test.example","cli_x&b","cli_y%20"]{
        assert!(portal_url(bad,"feishu","audienceAdmin").is_err());
    }
}
#[test]
fn invalid_ids_do_not_leave_directories() {
    let t = TestHome::new();
    for s in ["", "..","../x","A","foo\\bar","con","com1","aux","ab-","a:b","a.b","a\n","中","1a","-x"] {
        t.fail("create",json!({"id":s,"name":"test","domain":"theory","scope":"demo","notes":"n"}));
    }
    assert_eq!(fs::read_dir(&t.0).unwrap().count(),0);
}

#[test]
fn revision_chain_is_per_instance_and_has_no_silent_overwrites() {
    let t = TestHome::new();
    let a = t.create("a");
    let b = t.create("b");
    assert_eq!(a["version"],1);
    assert_eq!(a["canRollback"],false);
    assert_eq!(a["runtimeCurrent"],true);
    assert!(a.get("password").is_none());
    t.fail("create",a.clone());
    t.fail("rollback",json!({"id":"a"}));
    let v2 = t.run("publish",json!({"id":"a","name":"new","notes":"二版","version":1}));
    assert_eq!(v2["name"],"new");
    assert_eq!(v2["avatar"],"sea");
    t.fail("publish",a);
    t.run("publish",json!({"id":"a","notes":"三版","version":2}));
    let v4 = t.run("rollback",json!({"id":"a"}));
    assert_eq!(v4["version"],4);
    assert_eq!(v4["notes"],"二版");
    let v5 = t.run("rollback",json!({"id":"a"}));
    assert_eq!(v5["version"],5);
    assert_eq!(v5["name"],"测试助手");
    assert_eq!(v5["canRollback"],false);
    let list = t.run("list",json!({}));
    assert_eq!(list[1],b);
    assert_eq!(list[0],v5);
    let path = t.0.join("a");
    // Simulate a crash after archiving a revision, before the publication switch.
    fs::write(path.join(history(6)),"unfinished").unwrap();
    let v7 = t.run("publish",json!({"id":"a","notes":"恢复后"}));
    assert_eq!(v7["version"],7);
    assert_eq!(read(&path.join(history(6))).unwrap(),"unfinished");
    fs::write(path.join(SOUL),"edited").unwrap();
    assert!(verify(&path,"a").is_err());
    t.fail("publish",json!({"id":"a","notes":"x"}));
    assert_eq!(t.run("list",json!({})).as_array().unwrap().len(),1);
    assert_eq!(t.run("issues",json!({}))[0]["id"],"a");
}

#[test]
fn owner_pin_survives_reordering_and_never_follows_another_app(){
    let t=TestHome::new();
    t.create("owner-qa");
    let p=t.0.join("owner-qa");
    let set=|app:&str,ids:&str|fs::write(p.join(SECRET),format!("FEISHU_APP_ID={app}\nFEISHU_APP_SECRET=synthetic\nFEISHU_ALLOWED_USERS={ids}\n")).unwrap();
    set("cli_fixture","ou_primary");
    assert_eq!(owner_key(&p).unwrap(),None);
    initialize_owner(&p).unwrap();
    let key=principal_key("cli_fixture","ou_primary");
    assert_eq!(owner_key(&p).unwrap(),Some(key.clone()));
    set("cli_fixture","ou_guest,ou_primary");
    initialize_owner(&p).unwrap();
    assert_eq!(owner_key(&p).unwrap(),Some(key.clone()));
    assert!(access(&p,&json!({"users":["ou_guest"]})).is_err());
    set("cli_other","ou_primary");
    initialize_owner(&p).unwrap();
    assert_eq!(owner_key(&p).unwrap(),None);
    set("cli_fixture","ou_guest");
    initialize_owner(&p).unwrap();
    assert_eq!(owner_key(&p).unwrap(),None);
    set("cli_fixture","ou_primary");
    assert_eq!(owner_key(&p).unwrap(),Some(key));
}

#[test]
fn ambiguous_legacy_members_cannot_become_owner_by_reordering(){
    let t=TestHome::new();
    t.create("ambiguous");
    let p=t.0.join("ambiguous");
    for users in ["ou_guest,ou_owner","ou_guest"]{
        fs::write(p.join(SECRET),format!("FEISHU_APP_ID=cli_test\nFEISHU_APP_SECRET=mock\nFEISHU_ALLOWED_USERS={users}\n")).unwrap();
        initialize_owner(&p).unwrap();
        assert_eq!(owner_key(&p).unwrap(),None);
    }
}

#[test]
fn access_is_preserved_locally_and_never_exported() {
    let t = TestHome::new();
    t.create("test");
    let p = t.0.join("test");
    fs::write(p.join(SECRET),concat!(
        "# keep\nFEISHU_APP_ID=cli_example\nFEISHU_APP_SECRET='test-credential'\n",
        "FEISHU_ALLOW_ALL_USERS=true\nexport FEISHU_ALLOWED_USERS=*\n")).unwrap();
    // Nobody is on the list, whatever stands beside it.
    assert_eq!(t.run("list",json!({}))[0]["users"],json!([]));
    for id in ["*","@test","ou_a\nKEY=any","user:100","ou_","ou_user,ou_two"] {
        t.fail("access",json!({"id":"test","users":[id]}));
    }
    let changed = t.run("access",json!({"id":"test","users":["ou_demo","ou_demo"]}));
    assert_eq!(changed["users"],json!(["ou_demo"]));
    assert_eq!(changed["appReady"],true);
    assert!(!changed.to_string().contains("test-credential"));
    let file = read(&p.join(SECRET)).unwrap();
    t.fail("access",json!({"id":"test","users":["ou_second"],"previousUsers":[]}));
    assert_eq!(read(&p.join(SECRET)).unwrap(),file);
    assert_eq!(file.matches("FEISHU_ALLOWED_USERS=").count(),1);
    assert!(file.contains("FEISHU_ALLOWED_USERS=ou_demo\n"));
    assert!(file.contains("FEISHU_APP_SECRET='test-credential'"));
    let backup = t.run("backup",json!({"id":"test"}));
    let encoded = read(Path::new(backup["path"].as_str().unwrap())).unwrap();
    for value in ["test-credential","ou_demo","cli_example","ignored-IPC-unknown"] {
        assert!(!encoded.contains(value));
    }
    let empty = t.run("access",json!({"id":"test","users":[]}));
    assert_eq!(empty["users"],json!([]));
    fs::write(p.join(SECRET),"FEISHU_ALLOWED_USERS=ou_a\nFEISHU_ALLOWED_USERS=ou_b\n").unwrap();
    t.fail("access",json!({"id":"test","users":["ou_second"]}));
    assert_eq!(t.run("list",json!({}))[0]["configReadable"],false);
    let multiline="EXAMPLE=\"\nFEISHU_ALLOWED_USERS=ou_a\n\"\n";
    fs::write(p.join(SECRET),multiline).unwrap();
    t.fail("access",json!({"id":"test","users":["ou_second"]}));
    assert_eq!(read(&p.join(SECRET)).unwrap(),multiline);
}

#[test]
fn skills_and_restore_only_publish_reviewed_text() {
    let t = TestHome::new();
    t.create("test");
    let soul = t.0.join("test").join(SOUL);
    let mut item = json!({"id":"test","title":"拟合方法","body":"调用前检查测试范围","enabled":true});
    t.run("skill",item.clone());
    assert!(read(&soul).unwrap().contains("调用前检查测试范围"));
    item["enabled"] = Value::Bool(false);
    let skills = t.run("skill",item.clone());
    assert_eq!(skills.as_array().unwrap().len(),1);
    assert!(!read(&soul).unwrap().contains("调用前检查测试范围"));
    t.run("publish",json!({"id":"test","notes":"无误"}));
    assert_eq!(t.run("skills",json!({"id":"test"})),skills);
    let path = t.run("backup",json!({"id":"test"}));
    let mut backup:Value = serde_json::from_str(&read(Path::new(path["path"].as_str().unwrap())).unwrap()).unwrap();
    t.fail("restore",json!({"id":"test","backup":backup}));
    backup["revisions"][0]["users"] = json!(["ou_rogue"]);
    let restored = t.run("restore",json!({"id":"restored","backup":backup}));
    assert_eq!(restored["version"],4);
    assert_eq!(restored["notes"],"无误");
    assert_eq!(restored["users"],json!([]));
    assert_eq!(restored["appReady"],false);
    assert_eq!(t.run("skills",json!({"id":"restored"})),skills);
    t.run("rollback",json!({"id":"restored"}));
    t.run("rollback",json!({"id":"restored"}));
    assert!(read(&t.0.join("restored").join(SOUL)).unwrap().contains("调用前检查测试范围"));
    backup["revisions"][0]["previous"] = json!(0);
    t.fail("restore",json!({"id":"third","backup":backup}));
    assert!(!t.0.join("third").exists());
}

#[test]
fn a_text_is_published_as_the_owner_has_written_it() {
    let t = TestHome::new();
    t.create("a");
    let row = |body:&str| json!([{"key":"a".repeat(64),"hash":"b".repeat(64),"kind":"skill","source":"Codex","title":"服务器","body":body}]);
    assert_eq!(t.run("publish",json!({"id":"a","version":1,"notes":"登录服务器\npasswd: 见门上"}))["version"],2);
    assert_eq!(t.run("saveMaterials",json!({"id":"a","version":2,"materials":row("client_secret = os.environ[\"X\"]")}))["version"],3);
    assert_eq!(t.run("materials",json!({"id":"a"}))[0]["body"],"client_secret = os.environ[\"X\"]");
}

#[test]
fn upgrade_repairs_static_templates_only_and_recovers_failed_swap() {
    let t = TestHome::new();
    t.create("a");
    let p = t.0.join("a");
    let original = read(&p.join(SOUL)).unwrap();
    fs::write(p.join(SECRET),"# untouched").unwrap();
    fs::write(p.join("compose.yaml"),"previous").unwrap();
    assert_eq!(t.run("list",json!({}))[0]["runtimeCurrent"],false);
    // A switch that cannot be put away leaves everything as it was.
    let backups = p.join("runtime-backups");
    fs::write(&backups,"in the way").unwrap();
    t.fail("upgrade",json!({"id":"a"}));
    assert_eq!(read(&p.join("compose.yaml")).unwrap(),"previous");
    fs::remove_file(backups).unwrap();
    // What else lies in a folder of LabTwin is not mounted and changes nothing.
    fs::write(p.join("published/.DS_Store"),"seen").unwrap();
    let fresh = t.run("upgrade",json!({"id":"a"}));
    assert_eq!(fresh["runtimeCurrent"],true);
    let archive = fs::read_dir(p.join("runtime-backups")).unwrap().filter_map(Result::ok)
        .find(|f| f.file_name().to_string_lossy().starts_with("template-")).unwrap();
    assert_eq!(read(&archive.path().join("previous/compose.yaml")).unwrap(),"previous");
    assert_eq!(read(&p.join(SECRET)).unwrap(),"# untouched");
    assert_eq!(read(&p.join(SOUL)).unwrap(),original);
    fs::create_dir_all(p.join(".upgrade/previous")).unwrap();
    fs::rename(p.join("policy"),p.join(".upgrade/previous/policy")).unwrap();
    assert!(verify(&p,"a").is_err());
    t.run("upgrade",json!({"id":"a"}));
    verify(&p,"a").unwrap();
}

#[test]
fn a_robot_consists_of_what_labtwin_has_written() {
    let t = TestHome::new();
    t.create("a");
    let p = t.0.join("a");
    let own = |ok:bool| assert_eq!(crate::cleanup::only_ours(&p).is_ok(),ok);
    own(true);
    assert!(crate::docker::never_started(&p));
    fs::write(p.join("compose.yaml"),"previous").unwrap();
    t.run("upgrade",json!({"id":"a"}));
    set_mark(&p,"start",json!(true)).unwrap();
    fs::write(p.join(".DS_Store"),"seen in the Finder").unwrap();
    own(true);
    assert!(crate::docker::never_started(&p));
    fs::write(p.join("state/SOUL.md"),"mounted").unwrap();
    assert!(!crate::docker::never_started(&p));
    // The robot's own work may leave links. They go with the robot, and what they lead to stays.
    let far = t.0.join("far");
    let task = p.join("machine-work").join("task");
    fs::create_dir_all(&task).unwrap();
    fs::create_dir(&far).unwrap();
    fs::write(far.join("data.txt"),"mine").unwrap();
    for link in [p.join("instruments"),task.join("lib")] { crate::os::linked(&link,&far); }
    own(true);
    fs::write(p.join("notes.txt"),"mine").unwrap();
    own(false);
    fs::remove_dir_all(&p).unwrap();
    assert!(!p.exists() && far.join("data.txt").exists());
}

#[test]
fn an_update_brings_everything_and_forgets_no_robot_that_ran() {
    let t = TestHome::new();
    t.create("a");
    let p = t.0.join("a");
    let look = || t.run("list",json!({}))[0].clone();
    assert!(look()["behind"]==false && look()["newer"].is_null() && look()["busy"]==false);
    // From 1.7.7: other files, no note of where they come from, and a level for experiments that meant less.
    fs::remove_file(p.join(MARK)).unwrap();
    fs::write(p.join("compose.yaml"),"previous").unwrap();
    let list = json!({"users":[],"groups":[],"tenant":"","admins":["ou_admin"],"operators":["ou_one","ou_two"],"blocked":[],"sandbox":false});
    fs::write(p.join("access/members.json"),list.to_string()).unwrap();
    assert!(look()["behind"]==true && look()["newer"].is_null());
    let done = t.run("upgrade",json!({"id":"a"}));
    assert!(done["reach"]==2 && done["behind"]==false && done["runtimeCurrent"]==true,"{done}");
    let after:Value = serde_json::from_str(&read(&p.join("access/members.json")).unwrap()).unwrap();
    assert!(after["computer"]==true && after["operators"]==list["operators"] && after["sandbox"]==false);
    assert_eq!(t.run("upgrade",json!({"id":"a"}))["reach"],0);
    // A list alone is a reason as well, and nobody gets more while the sandbox is on.
    fs::write(p.join("access/members.json"),list.to_string()).unwrap();
    assert!(look()["behind"]==true && look()["runtimeCurrent"]==true);
    let mut closed = list.clone(); closed["sandbox"] = json!(true);
    fs::write(p.join("access/members.json"),closed.to_string()).unwrap();
    assert!(look()["behind"]==false && t.run("upgrade",json!({"id":"a"}))["reach"]==0);
    assert_eq!(read(&p.join("access/members.json")).unwrap(),closed.to_string());
    // Stopped by an update that did not get to its end: it is still to be started, also after the files are in place.
    set_mark(&p,"start",json!(true)).unwrap();
    assert!(look()["behind"]==true && t.run("upgrade",json!({"id":"a"}))["behind"]==true);
    set_mark(&p,"start",json!(false)).unwrap();
    assert_eq!(look()["behind"],false);
    // Files of a later program are named as such, but only while they are others.
    set_mark(&p,"from",json!("99.0.0")).unwrap();
    assert!(look()["newer"].is_null() && look()["behind"]==false);
    fs::write(p.join("compose.yaml"),"later").unwrap();
    assert!(look()["newer"]=="99.0.0" && look()["behind"]==true);
}

#[test]
fn a_robot_of_1_7_13_becomes_one_of_this_version() {
    let t = TestHome::new();
    t.create("a");
    let p = t.0.join("a");
    let look = || t.run("list",json!({}))[0].clone();
    let fresh = read(&p.join(SOUL)).unwrap();
    let words = fresh.replace("你是实验室的助手，","你是实验室的专业助手。说明依据。");
    assert_ne!(words,fresh);
    let old = || {
        fs::write(p.join(SOUL),&words).unwrap();
        fs::write(p.join("compose.yaml"),"previous").unwrap();
        fs::write(p.join("policy/guard.py"),"previous").unwrap();
        set_mark(&p,"from",json!("1.7.13")).unwrap();
    };
    old();
    assert!(look()["behind"]==true && look()["name"]=="测试助手");
    // Only the text has been written when the update breaks off. It goes on where it was.
    let backups = p.join("runtime-backups");
    fs::write(&backups,"in the way").unwrap();
    t.fail("upgrade",json!({"id":"a"}));
    assert!(read(&p.join(SOUL)).unwrap()==fresh && look()["behind"]==true);
    fs::remove_file(backups).unwrap();
    old();
    assert_eq!(t.run("upgrade",json!({"id":"a"}))["behind"],false);
    assert_eq!(read(&p.join(SOUL)).unwrap(),fresh);
    // Exactly the files of this version, also those in folders of their own.
    fn files(dir:&Path) -> usize {
        fs::read_dir(dir).unwrap().map(|e|e.unwrap().path()).map(|e|if e.is_dir(){files(&e)}else{1}).sum()
    }
    assert_eq!(files(&p.join("policy")),RUNTIME.len()-1);
    // From then on the text has to be the one that LabTwin has published.
    verify(&p,"a").unwrap();
    fs::write(p.join(SOUL),&words).unwrap();
    assert!(verify(&p,"a").is_err());
}

#[test]
fn large_history_exports_a_bounded_portable_chain() {
    let t = TestHome::new();
    t.create("source");
    let large = "例".repeat(64000);
    for n in 1..=20 {
        t.run("publish",json!({"id":"source","notes":format!("{n}-{large}")}));
    }
    let result = t.run("backup",json!({"id":"source"}));
    assert_eq!(result["truncated"],true);
    let file = Path::new(result["path"].as_str().unwrap());
    assert!(file.metadata().unwrap().len()<3_800_000);
    let backup:Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    let restored = t.run("restore",json!({"id":"destination","backup":backup}));
    assert_eq!(restored["version"],21);
    assert_eq!(restored["notes"],format!("20-{large}"));
    let prior = t.run("rollback",json!({"id":"destination"}));
    assert_eq!(prior["notes"],format!("19-{large}"));
}

#[test]
fn approved_texts_follow_revision_and_rollback() {
    let t=TestHome::new();
    let dir=t.0.join("demo");
    let item=json!({"key":"c".repeat(64),"hash":"a".repeat(64),"kind":"skill","title":"R81",
        "body":"Procedure\nStep one\nStep two\nPRIVATE_DETAIL","source":"Codex","location":"never/export"});
    let p=t.run("create",json!({"id":"demo","name":"demo","domain":"lab","scope":"demo","materials":[item]}));
    assert_eq!(p["skillCount"],1);
    assert!(!p.to_string().contains("PRIVATE_DETAIL"));
    stage_at(&dir,"demo").unwrap();
    let text=|n:u8|dir.join(format!("resources/library/v{n}-1.md"));
    assert!(read(&text(1)).unwrap().contains("PRIVATE_DETAIL"));
    assert!(!read(&dir.join(SOUL)).unwrap().contains("PRIVATE_DETAIL"));
    t.fail("saveMaterials",json!({"id":"demo","version":0,"materials":[]}));
    t.run("saveMaterials",json!({"id":"demo","version":1,"materials":[]}));
    stage_at(&dir,"demo").unwrap();
    assert!(!text(1).exists());
    let p=t.run("rollback",json!({"id":"demo","version":2}));
    assert_eq!(p["skillCount"],1);
    stage_at(&dir,"demo").unwrap();
    assert!(text(3).exists());
    let result=t.run("backup",json!({"id":"demo"}));
    let raw=read(Path::new(result["path"].as_str().unwrap())).unwrap();
    assert!(!raw.contains("never/export"));
    let backup:Value=serde_json::from_str(&raw).unwrap();
    let restored=t.run("restore",json!({"id":"restored","backup":backup}));
    assert_eq!(restored["skillCount"],1);
    assert_eq!(t.run("materials",json!({"id":"restored"}))[0]["body"],item["body"]);
}

#[test]
fn a_robot_knows_which_texts_the_owner_has_edited(){
    let t=TestHome::new();
    let hash=|s:&str|crate::evidence::digest(s.as_bytes());
    let row=|c:&str,body:&str,hash:String|json!({"source":"AI 蒸馏","title":"成像","domain":"冷原子","section":"MEMORY","kind":"memory","key":c.repeat(64),"hash":hash,"body":body});
    // As distilled, edited in the window of an older version, and edited in the notebook.
    let mut mine=row("c","本人的文本",hash("本人的文本"));mine["own"]=json!(true);
    t.run("create",json!({"id":"demo","name":"demo","materials":[row("a","原文",hash("原文")),row("b","已删去姓名",hash("含同学姓名")),mine]}));
    let own=||t.run("materials",json!({"id":"demo"})).as_array().unwrap().iter().map(|x|x["own"]==true).collect::<Vec<_>>();
    assert_eq!(own(),[false,true,true]);
    t.run("saveMaterials",json!({"id":"demo","version":1,"materials":t.run("materials",json!({"id":"demo"}))}));
    assert_eq!(own(),[false,true,true]);
}

#[test]
fn every_catalogue_number_opens_without_a_restart(){
    let t=TestHome::new();
    let dir=t.0.join("demo");
    let library=dir.join("resources/library");
    let row=|c:&str,section:&str,body:&str|json!({"source":"AI 蒸馏","title":"成像","domain":"冷原子","hash":"b".repeat(64),
        "section":section,"key":c.repeat(64),"kind":if section=="SKILL"{"skill"}else{"memory"},"body":body,"queries":["怎样标定？"]});
    // What the robot does with a number from its catalogue.
    let open=|soul:&str|soul.lines().filter_map(|l|l.strip_prefix("- v")).map(|l|{
        let number=l.split(' ').next().unwrap();
        read(&library.join(format!("v{number}.md"))).unwrap_or_else(|e|panic!("v{number}: {e}"))
    }).collect::<Vec<_>>();
    let soul=||read(&dir.join(SOUL)).unwrap();
    t.run("create",json!({"id":"demo","name":"demo","materials":[row("a","MEMORY","含同学姓名"),row("c","SKILL","先测背景")]}));
    assert!(!library.exists());
    let mut last=soul();
    for (op,args,text) in [
        ("saveMaterials",json!({"materials":[row("a","MEMORY","已删去姓名"),row("d","CASES","一次实测")]}),"一次实测"),
        ("publish",json!({"name":"新名字"}),"一次实测"),
        ("rollback",json!({}),"一次实测"),
        ("rollback",json!({}),"先测背景"),
        ("skill",json!({"title":"方法","body":"先核对","enabled":true}),"先测背景")]{
        // The robot is started for the first time after the first change. Until then nobody has the numbers of the first text.
        let before=op!="saveMaterials";
        if op=="publish"{stage_at(&dir,"demo").unwrap()}
        let version=t.run("list",json!({}))[0]["version"].clone();
        let mut args=args;args["id"]=json!("demo");args["version"]=version;
        t.run(op,args);
        assert_ne!(soul(),last,"{op}");
        assert!(open(&soul()).iter().any(|body|body.contains(text)),"{op}");
        assert!(!before||!open(&last).is_empty(),"{op}");
        last=soul();
    }
    // Only what is published now survives the next start.
    t.run("saveMaterials",json!({"id":"demo","version":6,"materials":[row("a","MEMORY","已删去姓名")]}));
    stage_at(&dir,"demo").unwrap();
    assert_eq!(open(&soul()),["已删去姓名"]);
    assert_eq!(fs::read_dir(&library).unwrap().count(),1);
}

#[test]
fn checked_topics_join_selected_chapters_and_forget_revoked_text(){
    let t=TestHome::new();
    let dir=t.0.join("demo");
    let mut method=json!({"source":"AI 蒸馏","title":"Measurement","domain":"Testing","hash":"b".repeat(64),
        "section":"SKILL","key":"a".repeat(64),"kind":"skill","body":"PUBLIC_APPROACH","queries":["How can I calibrate?"]});
    let case=json!({"source":"AI 蒸馏","title":"Measurement","domain":"Testing","hash":"c".repeat(64),
        "section":"CASES","key":"d".repeat(64),"kind":"memory","body":"ONLY_APPROVED_EXAMPLE"});
    t.run("create",json!({"id":"demo","name":"demo","domain":"lab","scope":"demo","materials":[method,case]}));
    // Where the texts were up to 1.7.13.
    fs::create_dir_all(dir.join("state/labrelay/memories/one")).unwrap();
    fs::write(dir.join("state/labrelay/memories/one/MEMORY.md"),"ONLY_APPROVED_EXAMPLE").unwrap();
    stage_at(&dir,"demo").unwrap();
    assert!(!dir.join("state/labrelay").exists());
    let library=dir.join("resources/library");
    let body=read(&library.join("v1-3.md")).unwrap();
    assert!(body.contains("PUBLIC_APPROACH")&&body.contains("ONLY_APPROVED_EXAMPLE"));
    let soul=read(&dir.join(SOUL)).unwrap();
    assert!(soul.contains("v1-3")&&soul.contains("How can I calibrate?"));
    assert!(!soul.contains("ONLY_APPROVED_EXAMPLE"));
    method["body"]=json!("CURRENT_APPROACH");
    t.run("saveMaterials",json!({"id":"demo","version":1,"materials":[method]}));
    stage_at(&dir,"demo").unwrap();
    let left=fs::read_dir(&library).unwrap().map(|e|e.unwrap().file_name()).collect::<Vec<_>>();
    assert_eq!(left,["v2-1.md"]);
    assert!(read(&dir.join(SOUL)).unwrap().contains("v2-1"));
}

#[test]
fn a_model_service_has_its_key_sealed_with_the_robot_and_for_its_address_only(){
    let t=TestHome::new();
    t.create("lab");
    let dir=t.0.join("lab");
    let (there,model)=("https://api.example.com/anthropic",json!({"model":"some-model[1m]"}));
    let key=|address:&str|sealed(&dir,address).map(|k|crate::api::unseal(&k).unwrap());
    // Without a key there is nothing to ask with.
    assert_eq!(choose(&dir,"api",there,&model,""),Err(crate::api::NO_KEY.into()));
    assert_eq!(choose(&dir,"api","http://api.example.com",&model,"sk-first-key").is_err(),true);
    assert!(chosen(&dir).unwrap().is_none());
    choose(&dir,"api","https://api.example.com/anthropic/v1/",&model," sk-first-key ").unwrap();
    assert!(!read(&dir.join("assistant.json")).unwrap().contains("sk-first-key"));
    // Nobody who asks for the choice gets the key with it.
    assert_eq!(chosen(&dir).unwrap().unwrap(),json!({"kind":"api","custom":there,"settings":{"model":"some-model","effort":"","access":"","speed":""}}));
    assert_eq!(key(there).as_deref(),Some("sk-first-key"));
    // Another model at the same address keeps the key, and a new key takes its place.
    choose(&dir,"api",there,&json!({"model":"other"}),"").unwrap();
    assert_eq!((key(there).as_deref(),chosen(&dir).unwrap().unwrap()["settings"]["model"].as_str()),(Some("sk-first-key"),Some("other")));
    // How much the model takes is kept with its name, and is gone when the owner names none.
    choose(&dir,"api",there,&json!({"model":"other","context":128000}),"").unwrap();
    assert_eq!(chosen(&dir).unwrap().unwrap()["settings"],json!({"model":"other","effort":"","access":"","speed":"","context":128000}));
    choose(&dir,"api",there,&json!({"model":"other"}),"").unwrap();
    assert!(chosen(&dir).unwrap().unwrap()["settings"].get("context").is_none());
    choose(&dir,"api",there,&json!({"model":"other"}),"sk-second").unwrap();
    assert_eq!(key(there).as_deref(),Some("sk-second"));
    // It is never sent to another address.
    assert_eq!(choose(&dir,"api","https://other.example.com",&model,""),Err(crate::api::NO_KEY.into()));
    assert_eq!((key("https://other.example.com"),key(there).as_deref()),(None,Some("sk-second")));
    // With a program of this PC in its place it is gone.
    choose(&dir,"claude","",&json!({}),"").unwrap();
    assert!(!read(&dir.join("assistant.json")).unwrap().contains("key"));
    assert_eq!(key(there),None);
}
#[test]
fn the_process_that_holds_a_choice_goes_on_with_it_and_with_its_key(){
    let t=TestHome::new();
    t.create("lab");
    let dir=t.0.join("lab");
    let (one,two)=("https://one.example.com","https://two.example.com");
    let key=|address:&str|sealed(&dir,address).map(|k|crate::api::unseal(&k).unwrap());
    let asked=||{let c=chosen(&dir).unwrap().unwrap();(c["custom"].as_str().unwrap().to_owned(),c["settings"]["model"].as_str().unwrap().to_owned())};
    choose(&dir,"api",one,&json!({"model":"first"}),"sk-first-key").unwrap();
    hold(&dir,written(&dir).unwrap());
    choose(&dir,"api",two,&json!({"model":"second"}),"sk-second-key").unwrap();
    // The file names another service. This process still asks the first one, and with the key of that one.
    assert_eq!(asked(),(one.to_owned(),"first".to_owned()));
    assert_eq!((key(one).as_deref(),key(two)),(Some("sk-first-key"),None));
    hold(&dir,written(&dir).unwrap());
    assert_eq!(asked(),(two.to_owned(),"second".to_owned()));
    assert_eq!((key(one),key(two).as_deref()),(None,Some("sk-second-key")));
}
