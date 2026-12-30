#![windows_subsystem="windows"]
use std::{borrow::Cow,env,fs,path::PathBuf,sync::mpsc,time::{Instant,Duration}};
use serde_json::{json,Value};
use tao::{dpi::LogicalSize,event::{Event,WindowEvent},event_loop::{ControlFlow,EventLoopBuilder},window::WindowBuilder};
use wry::{WebContext,WebViewBuilder,http::{Request,Response}};
mod assets { include!(concat!(env!("OUT_DIR"),"/assets.rs")); }
/// What each system does in its own way.
#[cfg(windows)] #[path="windows/mod.rs"] mod os;
#[cfg(target_os="macos")] #[path="macos/mod.rs"] mod os;
use os::{frame,prereqs};
mod caption;
mod workspace;
mod preferences;
mod materials;
mod knowledge;
mod evidence;
mod conversations;
mod docker;
use docker::tex;
mod cleanup;
mod update;
mod bridge;
mod brains;
mod cli;
mod clients;
mod jobs;
mod output;
mod image;
mod broker;
mod pc;
mod servers;
mod source;
mod api;
mod guidance;

fn data()->Result<PathBuf,String>{
    // Tests have one of their own.
    let p=if cfg!(test){os::temp().join("labtwin-test-data")}else{os::data().ok_or("缺少本机应用目录")?};
    fs::create_dir_all(&p).map_err(|_|"无法建立本机应用目录。")?;
    Ok(p)
}
fn open(path:&str)->Result<Value,String>{
    if os::open(path){Ok(json!({}))}else{Err("没有打开。请自行打开对应的文件夹或网页。".into())}
}
fn draft()->Value{
    let n=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u32;
    json!({"id":format!("bot-{n:08x}"),"name":"","notes":""})
}
fn run(op:&str,a:&Value)->Result<Value,String>{
    let id=a["id"].as_str().unwrap_or("");
    match op {
      "claudeStatus"=>{
          let open=cli::login_open();
          Ok(json!({"ready":clients::ready("claude",a["custom"].as_str().unwrap_or("")).is_ok(),"open":open}))
      }
      "claudeLogin"=>cli::login_claude(a["custom"].as_str().unwrap_or("")),
      "draft"=>workspace::allocate_draft(a),
      "localRobots"|"robotRemovalPreview"|"removeLocalRobot"|"localImages"|"removeLocalImage"=>cleanup::handle(op,a),
      "audienceGet"|"audienceSave"|"audienceDirectory"=>workspace::audience(op,a),
      "standing"=>docker::standing(id),
      "instrumentFolder"=>{
          workspace::verify_runtime(id)?;
          let dir=workspace::child(&workspace::path_for(id)?,"instruments")?;
          fs::create_dir_all(&dir).map_err(|_|"无法创建实验程序目录。")?;
          open(dir.to_str().ok_or("实验程序路径无效。")?)
      }
      "feishuScopes"=>Ok(json!({"manifest":include_str!("../../assets/runtime/policy/feishu-scopes.json")})),
      "models"=>Ok(preferences::models(a["custom"].as_str().unwrap_or(""),a["fresh"]==true)),
      "discoverMaterials"=>materials::discover(),
      "knowledgeOpen"|"knowledgeEdit"|"knowledgeClear"|"knowledgePublished"|"knowledgeFolder"|"knowledgePin"=>knowledge::handle(op,a),
      "studyPick"=>evidence::pick(a),
      "chatCatalog"=>conversations::list(a),
      "chatConnect"=>conversations::desktop::attach(),
      "chatConnection"=>conversations::desktop::info(),
      "chatSync"=>conversations::desktop::sync(),
      "chatImports"|"forgetChatImports"|"openChatImports"=>conversations::imports::handle(op),
      "assistant"=>Ok(workspace::assistant(id)?.unwrap_or(Value::Null)),
      "saveAssistant"=>{
          let kind=a["kind"].as_str().unwrap_or("");
          let path=a["custom"].as_str().unwrap_or("");
          let bot=jobs::robot_choice(a)?;
          if kind!="api"&&!path.is_empty(){cli::verify_entry(&json!({"kind":kind,"path":path}))?;}
          workspace::remember_assistant(id,kind,path,&bot["settings"],a["key"].as_str().unwrap_or(""))?;
          Ok(json!({}))
      },
      "environment"=>Ok(prereqs::inspect()),
      "prepareEnvironment"=>prereqs::perform(a["action"].as_str().unwrap_or("")),
      "brains.status"=>brains::status(),
      "brains.install"=>{brains::prepare(|_|Ok(()))?;brains::status()}
      "servers.list"|"servers.set"|"servers.remove"|"servers.check"=>servers::handle(op,a),
      "list"|"issues"|"create"|"publish"|"rollback"|"backup"|"skills"|"skill"|"materials"|"saveMaterials"|"restore"=> workspace::handle(op,a),
      "access"|"upgrade"=>{
        let probe=docker::handle("probe",&json!({}))?;
        // Updating a user's allowlist must never silently leave an old one active.
        if probe["installed"]==true && (probe["engine"]!=true || docker::handle("status",a)?["stopped"]!=true) {
          return Err("请启动本机 Docker 并停止所选实例，确认已停机后再修改权限或运行模板。".into())
        }
        workspace::handle(op,a)
      },
      "probe"|"status"|"setup"|"feishu"|"check"|"start"|"stop"|"logs"|"pull"=>docker::handle(op,a),
      "channel"|"subscribe"|"checkUpdate"|"installUpdate"|"forget"=>update::handle(op,a),
      "updateRobot"=>renew(id,false),
      "permissions"=>jobs::permissions::renewed(id,a["open"]==true),
      "updateSkills"=>update::skills_update(),
      "skillsRevision"=>Ok(json!({"revision":update::active_skill("deploy")?.map(|s|s.0)})),
      "manual"=>{
        let (_,bytes)=assets::HELP.iter().find(|(n,_)|Some(*n)==a["file"].as_str()).ok_or("未找到帮助主题。")?;
        Ok(json!({"text":String::from_utf8_lossy(bytes)}))
      },
      "folder"=>{let p=workspace::path_for(id)?;if !p.is_dir(){return Err("实例目录不存在。".into())}open(&p.to_string_lossy())},
      "author"=>{
        let root=data()?.join("author");fs::create_dir_all(&root).map_err(|_|"无法创建资料目录。")?;
        let dir=root.join(format!("lab-publish-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis()));
        fs::create_dir(&dir).map_err(|_|"无法新建提炼包。")?;
        for (name,bytes) in assets::AUTHOR {
          let f=dir.join(name);
          fs::create_dir_all(f.parent().unwrap()).and_then(|_| fs::write(f,bytes)).map_err(|_|"无法导出提炼包。")?;
        }
        open(&dir.to_string_lossy())?; Ok(json!({"path":dir}))
      },
      "link" if matches!(a["target"].as_str(),Some("audienceAdmin"|"audienceAuth"|"appOwner"))=>
          open(&workspace::audience_portal(id,a["target"].as_str().unwrap())?),
      "link"=>open(match a["target"].as_str().unwrap_or(""){
        "docker"=>os::docker::PAGE,
        "feishu"=>"https://open.feishu.cn/app",
        "adminApps"=>"https://www.feishu.cn/admin/appCenter/manage",
        "review"=>"https://open.feishu.cn/document/best-practices/intro-to-custom-app-review",
        _=>return Err("未知的文档链接。".into())}),
      _=>Err("不支持该操作。".into())
    }
}
fn reply(req:&Value)->String {
    let op=req["op"].as_str().unwrap_or_default();
    let result=if op.starts_with("agent"){jobs::handle(op,&req["args"])}
      else if jobs::active()&&!matches!(op,"studyPick"|"knowledgeFolder"|"feishuScopes"|"manual"|"link"|"list"|"issues"|"skills"|"channel"|"checkUpdate"){
        Err("助手正在接管，请先结束当前任务。".into())
      }else{run(op,&req["args"])};
    let mut data=match result {Ok(v)=>json!({"value":v}), Err(e)=>json!({"error":e})};
    data["seq"]=json!(req["seq"].as_u64());data.to_string()
}
/// Everything reaches the window through its event loop. Without the loop the window
/// would stay on the screen and answer nothing, so the program ends.
fn tell(to:&tao::event_loop::EventLoopProxy<Signal>,signal:Signal){
    if to.send_event(signal).is_err(){std::process::exit(1)}
}
static WINDOW:std::sync::OnceLock<tao::event_loop::EventLoopProxy<Signal>>=std::sync::OnceLock::new();
/// A task needs its owner, who may be looking at something else. The taskbar button shows it.
fn call_owner(){
    if let Some(to)=WINDOW.get(){tell(to,Signal::Attention)}
}
/// The page waits for every request. One that crashes is answered as well, with its place.
fn answer(req:&Value)->String {
    std::thread_local!{static PLACE:std::cell::RefCell<String>=const{std::cell::RefCell::new(String::new())}}
    static HOOK:std::sync::Once=std::sync::Once::new();
    HOOK.call_once(||{
        let before=std::panic::take_hook();
        std::panic::set_hook(Box::new(move|info|{
            if let Some(at)=info.location(){
                let file=at.file().rsplit(['/','\\']).next().unwrap_or_default();
                PLACE.with(|p|*p.borrow_mut()=format!("{file}:{}",at.line()));
            }
            before(info)
        }));
    });
    std::panic::catch_unwind(||reply(req)).unwrap_or_else(|_|{
        let place=PLACE.with(|p|p.borrow().clone());
        json!({"seq":req["seq"],"error":format!("LabTwin 内部出错（{place}），这次操作没有完成，可以重试。")}).to_string()
    })
}
fn resource(_:wry::WebViewId, req:Request<Vec<u8>>)->Response<Cow<'static,[u8]>>{
    let name=match req.uri().path(){"/"=>"index.html",s=>s.trim_start_matches('/')};
    let content=assets::WEB.iter().find(|(key,_)|*key==name);
    let mime=if name.ends_with(".js"){"text/javascript"}else if name.ends_with(".css"){"text/css"}else{"text/html"};
    Response::builder().status(if content.is_some(){200}else{404})
      .header("Content-Type",format!("{mime}; charset=utf-8")).header("Cache-Control","no-store")
      .header("X-Content-Type-Options","nosniff")
      .header("Content-Security-Policy","default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
      .body(Cow::Borrowed(content.map(|e|e.1).unwrap_or_default())).unwrap()
}
/// The yes to an update of all robots holds until every one of them has it, also when this PC goes off in between.
/// It is one for this version: a program that is older than the robots has to ask.
fn agreed(now:bool)->bool{
    let Ok(note)=data().map(|d|d.join("updating"))else{return false};
    if now{let _=fs::write(&note,update::VERSION);}
    if !fs::read_to_string(&note).is_ok_and(|v|v==update::VERSION){return false}
    let late=workspace::handle("list",&json!({})).is_ok_and(|all|all.as_array().is_some_and(|all|all.iter().any(|b|b["appReady"]==true&&b["behind"]==true)));
    if !late{let _=fs::remove_file(note);}
    late
}
enum Signal { Reply(String), Exit(i32), Caption(Value), PageReady, Attention }
fn boot()->Result<(),String>{
    let smoke=env::args().nth(1).as_deref()==Some("--self-test");
    let page=match env::args().nth(1).as_deref(){Some("--self-test")=>"#self-test",Some("--updated")=>"#updated",
        Some("--updated-all")=>{agreed(true);"#updated-all"}
        _ if agreed(false)=>"#updated-all",_=>""};
    if !smoke{os::leave_terminal();os::install::clean(page.starts_with("#updated"));broker::restore();conversations::connection::start()}
    let app_dir=if smoke {
      let p=os::temp().join(format!("labrelay-smoke-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
      fs::create_dir(&p).map_err(|_|"无法创建隔离测试目录。")?;
      // Set once, before any threads or the event loop start.
      unsafe{env::set_var("LABRELAY_HOME",p.join("robots"))}
      p
    }else{data()?};
    let events=EventLoopBuilder::<Signal>::with_user_event().build();
    let window=frame::shape(WindowBuilder::new()).with_title(concat!("LabTwin v",env!("CARGO_PKG_VERSION"))).with_visible(false)
      .with_inner_size(LogicalSize::new(750.,555.)).with_min_inner_size(LogicalSize::new(460.,340.))
      .build(&events).map_err(|_|"无法创建桌面窗口。")?;
    let caption_proxy=events.create_proxy();
    frame::install(&window,move |v|{tell(&caption_proxy,Signal::Caption(v));})?;
    let mut context=WebContext::new(Some(app_dir.join("ChatUI")));
    let (tx,rx)=mpsc::channel::<String>();
    let proxy=events.create_proxy();
    std::thread::spawn(move||{
      let reading=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
      for raw in rx {
        let Ok(req)=serde_json::from_str::<Value>(&raw) else {continue};
        if req["op"]=="exit" {
          tell(&proxy,Signal::Exit(if req["args"]["ok"]==true{0}else{2}));
          break;
        }
        if smoke && !matches!(req["op"].as_str(),Some("manual"|"create"|"list"|"skills"|"publish"|"rollback"|"skill"|"backup"|"restore"|"access")){continue}
        if matches!(req["op"].as_str(),Some("chatCatalog"|"chatSync"|"standing"|"status"|"probe"|"start"|"stop"|"setup"|"checkUpdate"|"installUpdate"|"updateRobot"|"permissions"|"models"|"claudeStatus"
          |"brains.status"|"brains.install"|"servers.list"|"servers.set"|"servers.remove"|"servers.check"
          |"agentDiscover"|"agentLocate"|"agentVerifyEntry"|"agentTest"|"agentModels")){
          // ZIP indexing, Docker, GitHub, the clients and an MCP server that starts can take time. Keep window messages responsive.
          let dest=proxy.clone();
          std::thread::spawn(move||{tell(&dest,Signal::Reply(answer(&req)));});
          continue
        }
        if matches!(req["op"].as_str(),Some("agentDirectory"|"audienceDirectory")){
          // Keep Cancel, poll and the owner-only path available even if the
          // Feishu directory is slow. At most one lookup per window.
          use std::sync::atomic::Ordering;
          if reading.swap(true,Ordering::AcqRel){
            tell(&proxy,Signal::Reply(json!({"seq":req["seq"],"error":"正在读取通讯录，请稍后刷新。"}).to_string()));
          }else{
            let busy=reading.clone();
            let dest=proxy.clone();
            std::thread::spawn(move||{
              let response=answer(&req);
              busy.store(false,Ordering::Release);
              tell(&dest,Signal::Reply(response));
            });
          }
          continue
        }
        tell(&proxy,Signal::Reply(answer(&req)));
      }
    });
    let url=format!("{}{page}",os::PAGE);
    let ready_proxy=events.create_proxy();
    let _=WINDOW.set(events.create_proxy());
    let view=WebViewBuilder::new_with_web_context(&mut context)
      .with_custom_protocol("labrelay".into(),resource)
      .with_on_page_load_handler(move |phase,_|{
          if matches!(phase,wry::PageLoadEvent::Finished){tell(&ready_proxy,Signal::PageReady);}
      })
      .with_navigation_handler(|s|s.split('#').next()==Some(os::PAGE))
      .with_download_started_handler(|_,_|false)
      .with_new_window_req_handler(|_,_|wry::NewWindowResponse::Deny)
      .with_ipc_handler(move|msg|{
          if msg.body().len()<=16*1024*1024 && matches!(msg.uri().host(),Some("labrelay.localhost"|"localhost")){
             let _=tx.send(msg.into_body());
          }
      })
      .with_devtools(false).with_url(&url).build(&window)
      .map_err(|_|os::NO_PAGE)?;
    frame::raise(&window);
    let timeout=Instant::now()+Duration::from_secs(35);
    events.run(move |event,_,flow|{
        let _keep_alive=(&window,&context);
        *flow=if smoke {ControlFlow::WaitUntil(timeout)} else {ControlFlow::Wait};
        if smoke && Instant::now()>timeout {std::process::exit(3);}
        match event {
            Event::UserEvent(Signal::PageReady)=>{
                frame::raise(&window);
                if let Some(s)=frame::caption(&window){
                    let _=view.evaluate_script(&format!("window.receiveCaption?.({s})"));
                }
                if !smoke{window.set_visible(true);}
            }
            Event::UserEvent(Signal::Caption(s))=>{
                let _=view.evaluate_script(&format!("window.receiveCaption?.({s})"));
            }
            Event::WindowEvent{event:WindowEvent::ScaleFactorChanged{..},..}=>{
                frame::raise(&window);
            }
            Event::WindowEvent{event:WindowEvent::CloseRequested,..}=>{
                let _=view.evaluate_script("if(window.tryClose)window.tryClose();else window.ipc.postMessage(JSON.stringify({op:'exit',args:{ok:true}}))");
            }
            // Only the Dock sends this.
            Event::Reopen{..}=>{window.set_minimized(false);window.set_visible(true);window.set_focus();}
            Event::UserEvent(Signal::Reply(s))=>{let _=view.evaluate_script(&format!("window.deliver({s})"));},
            Event::UserEvent(Signal::Attention)=>window.request_user_attention(Some(frame::CALL)),
            Event::UserEvent(Signal::Exit(n))=>{if smoke{std::process::exit(n)}*flow=ControlFlow::Exit},
            _=>{}
        }
    })
}
fn inspect_instance(id:&str)->Result<Value,String>{
    let mut state=workspace::indicators(id)?;
    let args=json!({"id":id});
    state["modelOnline"]=json!(broker::online(id));
    state["sandbox"]=json!(!workspace::machine_enabled(&workspace::path_for(id)?));
    let host=docker::handle("probe",&args)?;
    state["engine"]=host["engine"].clone();
    state["permissionDenied"]=json!(host["permissionDenied"]==true);
    state["host"]=host;
    if state["engine"]==true{
        match brains::installed(){
            Ok(ok)=>state["imageReady"]=json!(ok),
            Err(e)=>state["imageProblem"]=json!(e),
        }
        let _=docker::standing(id);
        let c=docker::handle("status",&args)?;
        if c["running"]==true {state["diagnostics"]=docker::handle("logs",&args).unwrap_or(Value::Null);}
        state["container"]=c;
    }
    Ok(state)
}
// Local maintenance only. The same guards and template transaction are used
// by the window. A runtime refresh never submits Feishu scope requests or
// claims a message was delivered.
/// Bring one robot to this version. One that is in use is stopped for it and started again, one that was stopped stays so.
/// `idle` refuses while a task runs. Otherwise the task ends.
fn renew(id:&str,idle:bool)->Result<Value,String>{
    let _lock=jobs::operation_lock()?;
    let state=workspace::indicators(id)?;
    let args=json!({"id":id,"version":state["knowledgeVersion"],"idle":idle,"remove":true});
    let mut runs=false;
    if state["runtimeCurrent"]!=true||workspace::starts_after(id)?{
        // Nothing is interrupted before everything that the start needs is at hand.
        let before=docker::handle("status",&json!({"id":id,"idle":true}))?;
        runs=before["stopped"]!=true||workspace::starts_after(id)?;
        if idle&&before["busy"]==true{return Err(docker::BUSY.into())}
        if runs{
            workspace::assistant(id)?.ok_or("此实例尚未选择模型。")?;
            brains::prepare(|_|Ok(()))?;
            workspace::start_after(id,true)?;
        }
        docker::handle("stop",&args)?;
        let since=Instant::now();
        while broker::online(id)&&since.elapsed()<Duration::from_secs(30){std::thread::sleep(Duration::from_millis(250))}
        if broker::online(id){return Err("旧模型通道尚未关闭，请稍后再试。".into())}
    }
    let reach=workspace::handle("upgrade",&args)?["reach"].clone();
    workspace::verify_runtime(id)?;
    if runs{docker::handle("launch",&args).map_err(|e|format!("新版已就位，还没有启动。{e}"))?;}
    agreed(false);
    let freed=docker::image_cleanup::tidy();
    Ok(json!({"changed":state["behind"],"id":id,"image":image::TAG,"version":state["knowledgeVersion"],"running":runs,"reach":reach,"freed":freed}))
}

fn main(){
    os::prepare();
    if env::args().nth(1).as_deref()==Some("--receive-selected-chats"){
        match conversations::desktop::resume_selection(){
            Ok(n)=>{println!("已接收 {n} 条已勾选对话");return},
            Err(e)=>{eprintln!("{e}");std::process::exit(1)}
        }
    }
    if matches!(env::args().nth(1).as_deref(),Some("--update-running"|"--update-draft")){
        let args:Vec<_>=env::args().collect();
        if args.len()!=4||args[3]!="--confirmed"{eprintln!("LabTwin --update-running <id> --confirmed");std::process::exit(2)}
        match renew(&args[2],true){
            Ok(result)=>{println!("{result}");return},
            Err(e)=>{eprintln!("{}",output::clean(&e));std::process::exit(1)}
        }
    }
    if env::args().nth(1).as_deref()==Some("--typeset"){
        use std::io::{Read,Write};
        use base64::{engine::general_purpose::STANDARD,Engine};
        let mut input=String::new();
        if std::io::stdin().take(150001).read_to_string(&mut input).is_err(){std::process::exit(2)}
        match tex::compile(input.trim_start_matches('\u{feff}')){
            Ok(encoded)=>if let Ok(bytes)=STANDARD.decode(encoded){
                if std::io::stdout().write_all(&bytes).is_ok(){return}
            },
            Err(e)=>eprintln!("{e}"),
        }
        std::process::exit(1)
    }
    if env::args().nth(1).as_deref()==Some("--model-host"){
        std::process::exit(if broker::broker(&env::args().nth(2).unwrap_or_default()).is_ok(){0}else{1})
    }
    if env::args().nth(1).as_deref()==Some("--distill-all"){
        let args=env::args().collect::<Vec<_>>();
        if !matches!(args.len(),5|6)||args[4]!="--draft-only"||!matches!(args[3].as_str(),"codex"|"claude"){
            eprintln!("LabTwin --distill-all <id> codex|claude --draft-only [focus]");std::process::exit(2)
        }
        let guide=args.get(5).map(String::as_str).unwrap_or("");
        match jobs::whole_library_draft(&args[2],&args[3],guide){
            Ok(ok)=>std::process::exit(if ok{0}else{3}),
            Err(e)=>{eprintln!("{}",output::clean(&e));std::process::exit(2)}
        }
    }
    if env::args().nth(1).as_deref()==Some("--render-study"){
        let Some(id)=env::args().nth(2)else{std::process::exit(2)};
        match knowledge::handle("knowledgeOpen",&json!({"id":id})){
            Ok(data) if data["framework"].as_u64().is_some_and(|n|n>=3)=>{
                println!("{}",json!({"revision":data["revision"],"finished":data["finished"],
                    "stats":data["stats"],"visibleChapters":data["topics"].as_array().map_or(0,Vec::len)}));return
            }
            Ok(_)=>std::process::exit(3),
            Err(e)=>{eprintln!("{}",output::clean(&e));std::process::exit(2)}
        }
    }
    if env::args().nth(1).as_deref()==Some("--conversation-counts"){
        match conversations::counts(){
            Ok(v)=>{println!("{v}");return},
            Err(e)=>{eprintln!("{}",output::clean(&e));std::process::exit(2)}
        }
    }
    if env::args().nth(1).as_deref()==Some("--study-counts"){
        // Local dry run of the same source discovery. No agent, network, file
        // picker, checkpoint or raw source content in the result.
        match evidence::Library::discover(&json!({"scope":"all"})){
            Ok(library)=>{
                let mut counts=json!({"total":library.sources.len(),"limited":library.limited,
                    "attachments":library.paths.len(),"characters":library.sources.values().map(|s|s.characters).sum::<usize>(),
                    "indexBytes":library.manifest().len(),"unnamed":library.sources.values().filter(|s|s.title.contains("未命名资料")).count()});
                for x in library.sources.values(){
                    counts[&x.origin][&x.kind]=json!(counts[&x.origin][&x.kind].as_u64().unwrap_or(0)+1)
                }
                println!("{counts}");return
            }
            Err(_)=>std::process::exit(1)
        }
    }
    if env::args().nth(1).as_deref()==Some("--material-counts"){
        match materials::discover(){
            Ok(v)=>{
                let mut counts=json!({"skipped":v["skipped"]});
                for item in v["items"].as_array().unwrap(){
                    let source=item["source"].as_str().unwrap();
                    let kind=item["kind"].as_str().unwrap();
                    counts[source][kind]=json!(counts[source][kind].as_u64().unwrap_or(0)+1);
                }
                println!("{counts}");return
            },
            Err(_)=>std::process::exit(1)
        }
    }
    if env::args().nth(1).as_deref()==Some("--list-agents"){
        println!("{}",cli::discover());return
    }
    if env::args().nth(1).as_deref()==Some("--check-model"){
        let result=source::check(&env::args().nth(2).unwrap_or_default(),&env::args().nth(3).unwrap_or_default(),&Value::Null);
        match result{
            Ok(v)=>{println!("{v}");std::process::exit(0)}
            Err(e)=>{println!("{}",json!({"error":e}));std::process::exit(1)}
        }
    }
    // This is a local diagnostic. Operator prompts never need to print .env or
    // full inspect output to find an unbound, outdated or offline instance.
    if env::args().nth(1).as_deref()==Some("--instance-status"){
        let id=env::args().nth(2).unwrap_or_default();
        let result=inspect_instance(&id);
        match result {
            Ok(v)=>{println!("{v}");std::process::exit(0)}
            Err(e)=>{println!("{}",json!({"error":e}));std::process::exit(1)}
        }
    }
    // Explicit local administrator/automation entry point. Never expose a
    // generic shell. The OS still requests elevation and any required consent.
    if let Some(op)=env::args().nth(1)
        && matches!(op.as_str(),"--check-host"|"--prepare-host"|"--image-info"|"--verify-image"|"--prepare-image"){
        let result=if op=="--image-info"{image::describe(&docker::processor())}
            else if op=="--verify-image"{(||{
                let a=docker::processor();
                image::verify_file(&image::archive(&a).ok_or("没有找到对应的本机离线镜像。")?,&a)?;
                Ok(json!({"verified":true,"tag":image::TAG}))
            })()}
            else if op=="--prepare-image"{
                if env::args().nth(2).as_deref()==Some("--confirmed"){brains::prepare(|_|Ok(())).and_then(|_|brains::status())}
                else{Err("请先确认准备运行环境。".into())}
            }
            else if op=="--check-host"{Ok(prereqs::inspect())}
            else if env::args().nth(3).as_deref()==Some("--confirmed"){
                prereqs::perform(&env::args().nth(2).unwrap_or_default())
            }else{Err("请在向导中确认要执行的系统操作。".into())};
        match result{
            Ok(v)=>{println!("{v}");std::process::exit(0)}
            Err(e)=>{println!("{}",json!({"error":e}));std::process::exit(1)}
        }
    }
    if env::args().nth(1).as_deref()==Some("--stdio-bridge"){std::process::exit(bridge::stdio())}
    if env::args().nth(1).as_deref()==Some("--check-agent"){std::process::exit(jobs::diagnostic(&env::args().nth(2).unwrap_or_default()))}
    if let Err(e)=boot(){
        if env::args().nth(1).as_deref()!=Some("--self-test"){os::alert(&e)}
        std::process::exit(1);
    }
}
