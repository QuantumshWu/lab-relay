#![windows_subsystem="windows"]
use std::{borrow::Cow,env,fs,path::PathBuf,process::Command,os::windows::process::CommandExt,sync::mpsc,time::{Instant,Duration}};
use serde_json::{json,Value};
use tao::{dpi::LogicalSize,event::{Event,WindowEvent},event_loop::{ControlFlow,EventLoopBuilder},window::WindowBuilder};
use wry::{WebContext,WebViewBuilder,http::{Request,Response}};
mod assets { include!(concat!(env!("OUT_DIR"),"/assets.rs")); }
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
mod cli;
mod jobs;
mod prereqs;
mod output;
mod image;
mod model;
mod guidance;
mod frame;

fn data()->Result<PathBuf,String>{
    let p=PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("缺少本机应用目录")?).join("LabTwin");
    fs::create_dir_all(&p).map_err(|_|"无法建立本机应用目录。")?;
    Ok(p)
}
fn system(exe:&str)->Command{
    let mut cmd=Command::new(PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(||"C:\\Windows".into())).join(exe));
    cmd.creation_flags(0x08000000);
    cmd
}
fn open(path:&str)->Result<Value,String>{
    system("explorer.exe").arg(path).spawn().map_err(|_|"无法打开，请使用系统资源管理器。")?;
    Ok(json!({}))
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
          Ok(json!({"ready":model::ready("claude",a["custom"].as_str().unwrap_or("")).is_ok(),"open":open}))
      }
      "claudeLogin"=>cli::login_claude(a["custom"].as_str().unwrap_or("")),
      "draft"=>workspace::allocate_draft(a),
      "localRobots"|"robotRemovalPreview"|"removeLocalRobot"|"localImages"|"removeLocalImage"=>cleanup::handle(op,a),
      "audienceGet"|"audienceSave"|"audienceDirectory"=>workspace::audience(op,a),
      "refreshBotName"=>docker::refresh_bot_name(id),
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
          if !path.is_empty(){cli::verify_entry(&json!({"kind":kind,"path":path}))?;}
          workspace::remember_assistant(id,kind,path,&bot["settings"])?;
          Ok(json!({}))
      },
      "environment"=>Ok(prereqs::inspect()),
      "prepareEnvironment"=>prereqs::perform(a["action"].as_str().unwrap_or("")),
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
      "updateRobot"=>update_robot(id),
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
        "docker"=>"https://docs.docker.com/desktop/setup/install/windows-install/",
        "feishu"=>"https://open.feishu.cn/app",
        "adminApps"=>"https://www.feishu.cn/admin/appCenter/manage",
        "review"=>"https://open.feishu.cn/document/best-practices/intro-to-custom-app-review",
        "hermes"=>"https://hermesagent.com/docs/user-guide/messaging/feishu",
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
      .header("Content-Security-Policy","default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
      .body(Cow::Borrowed(content.map(|e|e.1).unwrap_or_default())).unwrap()
}
enum Signal { Reply(String), Exit(i32), Caption(Value), PageReady, Attention }
/// A window has no terminal. Handles left by whatever started it, such as the empty ones after an update,
/// would reach the sign-in consoles opened later and end them at once.
fn drop_terminal(){
    use windows_sys::Win32::System::Console::{SetStdHandle,STD_ERROR_HANDLE,STD_INPUT_HANDLE,STD_OUTPUT_HANDLE};
    // SAFETY: no thread runs yet, and the window neither reads nor writes these handles.
    for h in [STD_INPUT_HANDLE,STD_OUTPUT_HANDLE,STD_ERROR_HANDLE]{unsafe{SetStdHandle(h,std::ptr::null_mut());}}
}
fn boot()->Result<(),String>{
    let smoke=env::args().nth(1).as_deref()==Some("--self-test");
    let updated=env::args().nth(1).as_deref()==Some("--updated");
    if !smoke{drop_terminal();update::clean(updated);model::restore();conversations::connection::start()}
    let app_dir=if smoke {
      let p=env::temp_dir().join(format!("labrelay-smoke-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
      fs::create_dir(&p).map_err(|_|"无法创建隔离测试目录。")?;
      // Set once, before any threads or the Windows event loop start.
      unsafe{env::set_var("LABRELAY_HOME",p.join("robots"))}
      p
    }else{data()?};
    let events=EventLoopBuilder::<Signal>::with_user_event().build();
    let window=WindowBuilder::new().with_title(concat!("LabTwin v",env!("CARGO_PKG_VERSION"))).with_visible(false)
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
        if matches!(req["op"].as_str(),Some("chatCatalog"|"chatSync"|"refreshBotName"|"status"|"probe"|"start"|"stop"|"setup"|"checkUpdate"|"installUpdate"|"updateRobot"|"permissions"|"models"|"claudeStatus"
          |"agentDiscover"|"agentLocate"|"agentVerifyEntry"|"agentTest")){
          // ZIP indexing, Docker, GitHub and the clients can take time. Keep window messages responsive.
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
    let url=if smoke{"http://labrelay.localhost/#self-test"}else if updated{"http://labrelay.localhost/#updated"}else{"http://labrelay.localhost/"};
    let ready_proxy=events.create_proxy();
    let _=WINDOW.set(events.create_proxy());
    let view=WebViewBuilder::new_with_web_context(&mut context)
      .with_custom_protocol("labrelay".into(),resource)
      .with_on_page_load_handler(move |phase,_|{
          if matches!(phase,wry::PageLoadEvent::Finished){tell(&ready_proxy,Signal::PageReady);}
      })
      .with_navigation_handler(|s|matches!(s.as_str(),"http://labrelay.localhost/"|"http://labrelay.localhost/#self-test"|"http://labrelay.localhost/#updated"|"labrelay://localhost/"|"labrelay://localhost/#self-test"|"labrelay://localhost/#updated"))
      .with_download_started_handler(|_,_|false)
      .with_new_window_req_handler(|_,_|wry::NewWindowResponse::Deny)
      .with_ipc_handler(move|msg|{
          if msg.body().len()<=16*1024*1024 && matches!(msg.uri().host(),Some("labrelay.localhost"|"localhost")){
             let _=tx.send(msg.into_body());
          }
      })
      .with_devtools(false).with_url(url).build(&window)
      .map_err(|_|"无法载入 WebView2。请安装 Microsoft Edge WebView2 运行时后重试。")?;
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
            Event::UserEvent(Signal::Reply(s))=>{let _=view.evaluate_script(&format!("window.deliver({s})"));},
            Event::UserEvent(Signal::Attention)=>window.request_user_attention(Some(tao::window::UserAttentionType::Informational)),
            Event::UserEvent(Signal::Exit(n))=>{if smoke{std::process::exit(n)}*flow=ControlFlow::Exit},
            _=>{}
        }
    })
}
fn inspect_instance(id:&str)->Result<Value,String>{
    let mut state=workspace::indicators(id)?;
    let args=json!({"id":id});
    state["modelOnline"]=json!(model::online(id));
    state["sandbox"]=json!(!workspace::machine_enabled(&workspace::path_for(id)?));
    let host=docker::handle("probe",&args)?;
    state["engine"]=host["engine"].clone();
    state["permissionDenied"]=json!(host["permissionDenied"]==true);
    state["host"]=host;
    if state["engine"]==true{
        match docker::image_ready(){
            Ok(ok)=>state["imageReady"]=json!(ok),
            Err(e)=>state["imageProblem"]=json!(e),
        }
        let c=docker::handle("status",&args)?;
        if c["running"]==true {state["diagnostics"]=docker::handle("logs",&args).unwrap_or(Value::Null);}
        state["container"]=c;
    }
    Ok(state)
}
// Local maintenance only. The same guards and template transaction are used
// by the window. A runtime refresh never submits Feishu scope requests or
// claims a message was delivered.
fn update_running_instance(id:&str)->Result<Value,String>{
    let _lock=jobs::operation_lock()?;
    let state=workspace::indicators(id)?;
    if state["appReady"]!=true || state["userCount"].as_u64().unwrap_or(0)==0{
        return Err("请先在窗口中完成飞书绑定与名单设置。".into())
    }
    let args=json!({"id":id,"version":state["knowledgeVersion"],"idle":true});
    let client=workspace::assistant(id)?.ok_or("此实例尚未选择模型。")?;
    model::ready(client["kind"].as_str().unwrap_or(""),client["custom"].as_str().unwrap_or(""))?;
    if !docker::image_ready()? {return Err("请先准备新版公共镜像。".into())}
    let before=docker::handle("status",&args)?;
    if before["running"]!=true || before["workRunning"]!=true{return Err("只更新正在运行的机器人，其他实例请从窗口续办。".into())}
    if state["runtimeCurrent"]==true{return Ok(json!({"changed":false,"id":id}))}
    docker::handle("stop",&args)?;
    let stopped=docker::handle("status",&args)?;
    if stopped["stopped"]!=true || stopped["workRunning"]==true{return Err("未能核对停机状态，未替换运行模板。".into())}
    let since=Instant::now();
    while model::online(id) && since.elapsed()<Duration::from_secs(30){std::thread::sleep(Duration::from_millis(250))}
    if model::online(id){return Err("旧模型通道尚未关闭，请稍后从窗口续办。".into())}
    workspace::handle("upgrade",&args)?;
    workspace::verify_runtime(id)?;
    docker::handle("launch",&args)?;
    Ok(json!({"changed":true,"id":id,"image":image::TAG,"version":state["knowledgeVersion"]}))
}

/// The second half of an update. A robot in use gets the files of this version, one that is stopped waits for 「应用新版」.
fn update_robot(id:&str)->Result<Value,String>{
    let args=json!({"id":id});
    if docker::handle("probe",&args)?["engine"]!=true || docker::handle("status",&args)?["running"]!=true{
        return Ok(json!({"changed":false}))
    }
    if !docker::image_ready()?{docker::prepare_public_image()?;}
    update_running_instance(id)
}

fn update_draft(id:&str)->Result<Value,String>{
    let _lock=jobs::operation_lock()?;
    let state=workspace::indicators(id)?;
    let args=json!({"id":id,"version":state["knowledgeVersion"]});
    let status=docker::handle("status",&args)?;
    if state["appReady"]==true||state["userCount"]!=0||status["running"]==true||
        status["workRunning"]==true||model::online(id){
        return Err("仅更新未绑定且未启动的部署草稿。".into())
    }
    workspace::handle("upgrade",&args)?;
    workspace::verify_runtime(id)?;
    Ok(json!({"changed":state["runtimeCurrent"]!=true,"id":id,"image":image::TAG,"version":state["knowledgeVersion"]}))
}
fn main(){
    if env::args().nth(1).as_deref()==Some("--receive-selected-chats"){
        match conversations::desktop::resume_selection(){
            Ok(n)=>{println!("已接收 {n} 条已勾选对话");return},
            Err(e)=>{eprintln!("{e}");std::process::exit(1)}
        }
    }
    if matches!(env::args().nth(1).as_deref(),Some("--update-running"|"--update-draft")){
        let args:Vec<_>=env::args().collect();
        if args.len()!=4||args[3]!="--confirmed"{eprintln!("LabTwin.exe --update-running <id> --confirmed");std::process::exit(2)}
        let updated=if args[1]=="--update-draft"{update_draft(&args[2])}else{update_running_instance(&args[2])};
        match updated{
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
        std::process::exit(if model::broker(&env::args().nth(2).unwrap_or_default()).is_ok(){0}else{1})
    }
    if env::args().nth(1).as_deref()==Some("--distill-all"){
        let args=env::args().collect::<Vec<_>>();
        if !matches!(args.len(),5|6)||args[4]!="--draft-only"||!matches!(args[3].as_str(),"codex"|"claude"){
            eprintln!("LabTwin.exe --distill-all <id> codex|claude --draft-only [focus]");std::process::exit(2)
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
                let mut counts=json!({"total":library.sources.len(),"limited":library.limited,"excluded":library.excluded,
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
        let result=model::check(&env::args().nth(2).unwrap_or_default(),&env::args().nth(3).unwrap_or_default(),&Value::Null);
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
        let result=if op=="--image-info"{image::describe()}
            else if op=="--verify-image"{
                image::archive().ok_or_else(||"没有找到对应的本机离线镜像。".to_owned())
                    .and_then(|p|image::verify_file(&p))
                    .and_then(|_|Ok(json!({"verified":true,"sha256":image::channel()?.archive_hash,"tag":image::TAG})))
            }
            else if op=="--prepare-image"{
                if env::args().nth(2).as_deref()==Some("--confirmed"){docker::prepare_public_image()}
                else{Err("请先确认准备公共镜像。".into())}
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
        if env::args().nth(1).as_deref()!=Some("--self-test"){
          let message:Vec<u16>=e.encode_utf16().chain([0]).collect();
          unsafe {windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(std::ptr::null_mut(),message.as_ptr(),windows_sys::core::w!("LabTwin"),16);}
        }
        std::process::exit(1);
    }
}
