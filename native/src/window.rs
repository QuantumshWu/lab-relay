//! The window: the page in the web view of the system, and what goes between the two.
use crate::{agreed,asset,begin,data,os::{self,frame},take,RULES};
use std::{borrow::Cow,env,fs,sync::mpsc,time::{Instant,Duration}};
use serde_json::Value;
use tao::{dpi::LogicalSize,event::{Event,WindowEvent},event_loop::{ControlFlow,EventLoopBuilder},window::WindowBuilder};
use wry::{WebContext,WebViewBuilder,http::{Request,Response}};

/// Everything reaches the window through its event loop. Without the loop the window
/// would stay on the screen and answer nothing, so the program ends.
fn tell(to:&tao::event_loop::EventLoopProxy<Signal>,signal:Signal){
    if to.send_event(signal).is_err(){std::process::exit(1)}
}
static WINDOW:std::sync::OnceLock<tao::event_loop::EventLoopProxy<Signal>>=std::sync::OnceLock::new();
/// A task needs its owner, who may be looking at something else. The taskbar button shows it.
pub fn call_owner(){
    if let Some(to)=WINDOW.get(){tell(to,Signal::Attention)}
}
fn resource(_:wry::WebViewId, req:Request<Vec<u8>>)->Response<Cow<'static,[u8]>>{
    let (content,mime)=asset(req.uri().path());
    Response::builder().status(if content.is_some(){200}else{404})
      .header("Content-Type",format!("{mime}; charset=utf-8")).header("Cache-Control","no-store")
      .header("X-Content-Type-Options","nosniff")
      .header("Content-Security-Policy",RULES)
      .body(Cow::Borrowed(content.unwrap_or_default())).unwrap()
}
enum Signal { Reply(String), Exit(i32), Caption(Value), PageReady, Attention }
pub fn boot()->Result<(),String>{
    let smoke=env::args().nth(1).as_deref()==Some("--self-test");
    let page=match env::args().nth(1).as_deref(){Some("--self-test")=>"#self-test",Some("--updated")=>"#updated",
        Some("--updated-all")=>{agreed(true);"#updated-all"}
        _ if agreed(false)=>"#updated-all",_=>""};
    if !smoke{os::leave_terminal();begin(page.starts_with("#updated"))}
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
      for raw in rx {
        let Ok(req)=serde_json::from_str::<Value>(&raw) else {continue};
        if req["op"]=="exit" {
          tell(&proxy,Signal::Exit(if req["args"]["ok"]==true{0}else{2}));
          break;
        }
        if smoke && !matches!(req["op"].as_str(),Some("manual"|"create"|"list"|"skills"|"publish"|"rollback"|"skill"|"backup"|"restore"|"access")){continue}
        let dest=proxy.clone();
        take(req,move|text|tell(&dest,Signal::Reply(text)));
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
