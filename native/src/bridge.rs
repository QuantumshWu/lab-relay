//! MCP/stdio is exposed only to the CLI subprocess. The GUI listens on ephemeral
//! IPv4 loopback. Each short-lived connection proves possession of the session
//! secret in both directions; the secret itself is never sent on the socket.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{self,BufRead,Read,Write},
    net::{Ipv4Addr,Shutdown,SocketAddr,TcpListener,TcpStream},
    sync::{Arc,Mutex,OnceLock,atomic::{AtomicBool,Ordering}},
    thread,
    time::{Duration,Instant},
};
use windows_sys::Win32::Security::Cryptography::{
    BCryptGenRandom,BCryptHash,BCRYPT_HMAC_SHA256_ALG_HANDLE,BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};

type Res<T> = Result<T,String>;
type Handler = dyn Fn(&str,Value)->Res<Value> + Send + Sync;
type Digest = [u8;32];
const LIMIT:usize = 512 * 1024;
const PARALLEL:usize = 8;
const SHORT:Duration = Duration::from_secs(5);
const WAIT:Duration = Duration::from_secs(60*60);
const UNAVAILABLE:&str = "桌面会话已结束、响应超时或正忙。请在向导核对操作状态，不要自动重复执行。";
const INVALID:&str = "工具名称或参数不符合 tools/list 声明。不可传入密码、凭据、命令或本机路径。";
const GUIDANCE:&str="LabTwin 是当前任务的桌面交互工具。请用自己的终端、文件编辑、搜索和已配置工具执行用户任务，用这里的工具报告进度、接收答复、核对需要本人参与的操作。不要在对话中索取或发送凭据。";

pub(crate) fn tools() -> &'static Vec<Value> {
    static TOOLS:OnceLock<Vec<Value>>=OnceLock::new();
    TOOLS.get_or_init(||{
        let text=|n:u32|json!({"type":"string","minLength":1,"maxLength":n});
        let strings=|n:u32,len:u32|json!({"type":"array","minItems":1,"maxItems":n,"items":text(len)});
        let tool=|name:&str,desc:&str,props:Value,required:&[&str]|json!({
            "name":name,"description":desc,
            "inputSchema":{"type":"object","properties":props,"required":required,"additionalProperties":false}
        });
        vec![
            tool("set_plan","向本人展示有序步骤。用简短动词短语，后续从 1 开始引用步骤编号。",json!({"steps":strings(24,160)}),&["steps"]),
            tool("update_step","更新已列出的一步。detail 写经过核实的结果、当前动作或真实阻塞原因。",json!({
                "index":{"type":"integer","minimum":1,"maximum":24},
                "state":{"type":"string","enum":["running","done","blocked","skipped"]},"detail":text(2048)
            }),&["index","state","detail"]),
            tool("show_message","向桌面窗口发一条中文说明，不会等待回复。不要粘贴日志、令牌或登录链接。",json!({"text":text(8192)}),&["text"]),
            tool("show_progress","显示 0 到 100 的整数百分比和当前动作。仅按可核实进度填写。",json!({
                "percent":{"type":"integer","minimum":0,"maximum":100},"text":text(2048)
            }),&["percent","text"]),
            tool("ask_user","等待本人回答普通问题，可附 1–12 个选项。返回 answer 字符串。不要索要密码、验证码、密钥、授权链接或令牌。",json!({
                "question":text(2048),"options":strings(12,256)
            }),&["question"]),
            tool("request_approval","说明单项操作、影响及对象，等待本人决定。仅 approved=true 表示同意该项，拒绝或超时须停止依赖它的操作。",json!({"question":text(2048)}),&["question"]),
            tool("show_qrcode","只展示本次飞书官方 HTTPS 登录地址，text 只写用途。等待本人确认后返回 approved，仍需核实登录状态。不要在其他消息转述网址。",json!({
                "text":text(512),"url":{"type":"string","minLength":1,"maxLength":1600,"pattern":"^https://((accounts|open)\\.feishu\\.cn/open-apis/authen/|accounts\\.feishu\\.cn/(accounts|oauth)/)"}
            }),&["text","url"]),
            tool("instance_dialog","可选的窗口服务，仅当操作需要本人的本机界面或版本存档时使用。wsl_install/docker_install/docker_start 经本人确认打开系统窗口，setup 核对机器人模型，feishu 打开绑定终端，access 由本人填写名单，publish 提交完整 notes 草稿，skill 提交 title 和 body，rollback/backup/upgrade 由本人核对后修改 LabTwin 档案。不能代替助手的原生执行工具。",json!({
                "action":{"type":"string","enum":["wsl_install","docker_install","docker_start","setup","feishu","access","backup","upgrade","publish","skill","rollback"]},
                "notes":text(65536),"title":text(60),"body":text(8192)
            }),&["action"]),
            tool("configure_robot","按本人明确要求设置当前机器人档案或机器人推理模型。只传需要改的字段。model、effort、speed 传 default 可重置。不会更改桌面助手。",json!({
                "name":text(80),"domain":text(80),"scope":text(300),"client":{"type":"string","enum":["codex","claude"]},
                "model":text(96),"effort":text(24),"speed":text(24)
            }),&[]),
            tool("continue_deployment","自定义部署的最后一项调用。完成用户明确要求的特殊操作后，将常规检查、镜像准备、绑定飞书与启动交还桌面。无需再调用其他工具。只适用于用户同意完成部署时。",json!({}),&[]),
            tool("inspect_instance","在 LabTwin 窗口端只读核对当前实例、Docker、镜像和模板。只返回状态和计数，无凭据。对照本机终端结果，避免把客户端权限不足误判成 Docker 未启动。",json!({}),&[]),
            tool("confirm_delivery","只在飞书长连接建立后请本人确认私聊回执。群聊验证仅在本人明确要求且有授权测试群时进行。没有证据时报告待验。",json!({}),&[]),
            tool("show_report","展示中文验收报告。分开写已经核实的结果、失败原因与仍需本人实测的环节，不能包含敏感信息。",json!({"text":text(32768)}),&["text"]),
            tool("complete_task","最后调用。summary 概述结果；仅在目标已完成且通过核验时令 success 为 true。未完成或中止也需如实总结。",json!({
                "summary":text(4096),"success":{"type":"boolean"}
            }),&["summary","success"]),
        ]
    })
}

pub(crate) fn plan_tools()->&'static Vec<Value>{
    static PLAN:OnceLock<Vec<Value>>=OnceLock::new();
    PLAN.get_or_init(||tools().iter().filter(|t|matches!(t["name"].as_str(),
        Some("ask_user"|"show_message"|"show_report"|"configure_robot"|"complete_task"))).cloned().map(|mut t|{
        if t["name"]=="configure_robot"{
            t["description"]=json!("只暂存本人明确提供的草稿名称、方向和范围，不建档或部署。");
            t["inputSchema"]["properties"].as_object_mut().unwrap().retain(|k,_|matches!(k.as_str(),"name"|"domain"|"scope"));
        }
        t
    }).collect())
}
pub(crate) fn catalogue(study:bool)->&'static Vec<Value>{
    if !study{return tools()}
    static STUDY:OnceLock<Vec<Value>>=OnceLock::new();
    STUDY.get_or_init(||{
        let text=|n:u32|json!({"type":"string","minLength":1,"maxLength":n});
        let ids=|n:u32|json!({"type":"array","minItems":1,"maxItems":n,"items":text(60)});
        let tool=|name:&str,desc:&str,props:Value,required:&[&str]|json!({"name":name,"description":desc,
            "inputSchema":{"type":"object","properties":props,"required":required,"additionalProperties":false}});
        let mut out=tools().iter().filter(|t|matches!(t["name"].as_str(),Some(
            "show_message"|"show_progress"|"show_report"|"complete_task"))).cloned().collect::<Vec<_>>();
        out.extend([
            tool("study_catalog","分页查证据目录、关联文件和断点。摘要只作索引。offset 从 0 开始。",json!({
                "offset":{"type":"integer","minimum":0,"maximum":10000},"filter":text(140)}),&[]),
            tool("study_search","在已授权并打开的正文中搜索关键词，返回来源 ID 和上下文位置。",json!({
                "query":text(200),"source":text(60)}),&["query"]),
            tool("study_pending","整理阶段独立校对。查看未归类的重要材料、可核对线索和专题 key。归类后从 0 重取。",json!({
                "offset":{"type":"integer","minimum":0,"maximum":99999}}),&[]),
            tool("study_account","给已读但未直接引用的同类来源说明去向。merged 和 superseded 必传已有专题 key 到 topic，缺少的重要方法应先用 study_write 补全。",json!({
                "groups":{"type":"array","minItems":1,"maxItems":20,"items":{"type":"object","properties":{
                    "sources":ids(24),"use":{"type":"string","enum":["merged","superseded","duplicate","tool","private","outside","gap"]},
                    "topic":text(80),"why":text(440)},"required":["sources","use","why"],"additionalProperties":false}}}),&["groups"]),
            tool("study_topic","使用 study_pending 返回的专题 key 回读正文、引用与已核对状态。required_sources 列出待分开核对的各个来源。",json!({"key":text(80)}),&["key"]),
            tool("study_check","按 required_sources 中的每项分别核对，若为空则任选代表性正文来源一项。用 study_topic 看完整专题、study_read 重读原文。问答呈现给本人核对。queries 是常见问法，answer 是正文能支持的具体判断，boundary 是不适用的情况。source 填正文实际引用的一个来源，anchor 原样复制该来源中能支撑结论的连续原文 5 到 140 字，仅作本机定位。若 study_topic 的 version_labels 非空，必须填 version_scope，包括当前来源的 required_versions，分清每个版本号对应的对象。",json!({
                "key":text(80),"queries":{"type":"array","minItems":1,"maxItems":4,"items":text(110)},"answer":text(660),
                "boundary":text(380),"version_scope":text(460),"source":text(60),"anchor":text(140)}),&["key","queries","answer","boundary","source","anchor"]),
            tool("study_coverage","按匿名项目分组核对已读数量、专题引用和遗漏示例。可用分组 ID 筛选 study_catalog。",json!({}),&[]),
            tool("study_next","继续读下一批本机记忆与技能，无需文件或编号。自动从断点续读，remaining 为 0 表示本机范围已读完。",json!({}),&[]),
            tool("study_read","按编号读取获准原文，每次约 12000 字，可读多个短条目。长文使用 next 续读。",json!({
                "sources":ids(16),"offset":{"type":"integer","minimum":0,"maximum":8000000}}),&["sources"]),
            tool("study_propose","仅用户已选项目目录时，才可建议查阅目录中的候选 ID。全量蒸馏无需文件，不调用本工具。",json!({
                "reason":text(900),"files":{"type":"array","minItems":1,"maxItems":12,"items":text(160)}}),&["reason","files"]),
            tool("ask_user","向本人提一个具体的问题。给出2–5个有依据的选项，另可自行填写或跳过。累计上限10次。",json!({
                "question":text(720),"options":{"type":"array","minItems":2,"maxItems":5,"items":text(200)}}),&["question","options"]),
            tool("study_write","保存或替换一个专题的完整章节。sources 填已阅读的来源 ID 或已回答的问题编号。OVERVIEW 及 SOUL 为全局章节。",json!({
                "domain":text(64),"topic":text(70),"section":{"type":"string","enum":["OVERVIEW","SOUL","CONVENTIONS","MEMORY","SKILL","THEORY","CASES","TROUBLESHOOTING","REFERENCES"]},
                "body":text(60000),"sources":ids(80)}),&["domain","topic","section","body","sources"]),
            tool("study_drafts","回读草稿、历史答复和进度。传 key 可取完整章节。",json!({"key":text(64)}),&[]),
            tool("study_skip","明确记录范围外、重复或不能使用的材料及理由。不可冒充已读。",json!({
                "sources":ids(100),"reason":text(500)}),&["sources","reason"])
        ]);
        out
    })
}

// Validate the same restricted schema that we advertise at both trust boundaries.
fn conforms(spec:&Value,v:&Value)->bool {
    let range=|n:u64,lo:&str,hi:&str|spec[lo].as_u64().unwrap_or(0)<=n && n<=spec[hi].as_u64().unwrap_or(u64::MAX);
    match spec["type"].as_str() {
        Some("string")=>v.as_str().is_some_and(|s|
            !s.trim().is_empty() && range(s.chars().count() as u64,"minLength","maxLength") &&
            !s.chars().any(|c|c.is_control()&&!matches!(c,'\n'|'\r'|'\t')) &&
            spec["enum"].as_array().is_none_or(|vs|vs.contains(v))),
        Some("integer")=>v.as_u64().is_some_and(|n|range(n,"minimum","maximum")),
        Some("boolean")=>v.is_boolean(),
        Some("array")=>v.as_array().is_some_and(|a|range(a.len() as u64,"minItems","maxItems") &&
            a.iter().all(|x|conforms(&spec["items"],x))),
        Some("object")=>v.as_object().is_some_and(|o|
            spec["required"].as_array().is_some_and(|r|r.iter().all(|k|o.contains_key(k.as_str().unwrap_or("")))) &&
            o.iter().all(|(k,item)|conforms(&spec["properties"][k],item))),
        _=>false,
    }
}

fn sensitive(s:&str)->bool {
    let text=s.to_ascii_lowercase();
    ["labrelay_session","feishu_app_secret=","authorization: bearer ","-----begin private key",
     "access_token=","refresh_token=","api_key=","app_secret=","sk-proj-"].iter().any(|p|text.contains(p))
}

pub(crate) fn valid(name:&str,args:&Value)->bool {
    let Some(tool)=tools().iter().chain(catalogue(true)).find(|t|t["name"]==name) else {return false};
    if !conforms(&tool["inputSchema"],args) || sensitive(&args.to_string()) {return false}
    match name {
        "instance_dialog"=>match args["action"].as_str() {
            Some("skill")=>args["title"].is_string() && args["body"].is_string() && args.get("notes").is_none(),
            Some("publish")=>args["notes"].is_string() && args.get("body").is_none() && args.get("title").is_none(),
            _=>args.as_object().is_some_and(|m|m.len()==1),
        }
        "show_qrcode"=>{
            // The desktop also checks the exact login flow and allowed paths.
            let url=args["url"].as_str().unwrap_or("");
            ["https://accounts.feishu.cn/open-apis/authen/","https://open.feishu.cn/open-apis/authen/",
             "https://accounts.feishu.cn/accounts/","https://accounts.feishu.cn/oauth/"]
                .iter().any(|prefix|url.starts_with(prefix)) &&
                url.is_ascii() && !url.contains(['\\','#']) && !url.chars().any(char::is_whitespace)
        }
        _=>true,
    }
}

fn random()->Res<Digest>{
    let mut out=[0u8;32];
    // SAFETY: the output points to 32 writable bytes for this synchronous call.
    if unsafe{BCryptGenRandom(std::ptr::null_mut(),out.as_mut_ptr(),32,BCRYPT_USE_SYSTEM_PREFERRED_RNG)}!=0 {
        return Err("无法建立安全会话。".into());
    }
    Ok(out)
}

fn mac(key:&Digest,kind:u8,nonces:&[u8;64],data:&[u8])->Res<Digest>{
    let mut input=Vec::with_capacity(65+data.len());
    input.push(kind);
    input.extend_from_slice(nonces);
    input.extend_from_slice(data);
    let mut out=[0u8;32];
    // SAFETY: the key, bounded input and output remain live through BCryptHash.
    if unsafe{BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE,key.as_ptr(),32,input.as_ptr(),
            input.len() as u32,out.as_mut_ptr(),32)}!=0 {return Err(UNAVAILABLE.into())}
    Ok(out)
}

fn same(a:&Digest,b:&Digest)->bool {
    a.iter().zip(b).fold(0u8,|diff,(x,y)|diff|(x^y))==0
}
fn private(_:io::Error)->String {UNAVAILABLE.into()}

// Per-call socket timeouts alone can be extended indefinitely by a slow sender.
fn receive(socket:&mut TcpStream,mut buf:&mut [u8],until:Instant)->Res<()>{
    while !buf.is_empty(){
        let left=until.checked_duration_since(Instant::now()).ok_or(UNAVAILABLE)?;
        socket.set_read_timeout(Some(left)).map_err(private)?;
        let n=socket.read(buf).map_err(private)?;
        if n==0{return Err(UNAVAILABLE.into())}
        buf=&mut buf[n..];
    }
    Ok(())
}

fn frame(socket:&mut TcpStream,key:&Digest,kind:u8,nonce:&[u8;64],msg:&Value)->Res<()> {
    let bytes=serde_json::to_vec(msg).map_err(|_|UNAVAILABLE)?;
    if bytes.len()>LIMIT{return Err("工具消息过长。".into())}
    let tag=mac(key,kind,nonce,&bytes)?;
    socket.write_all(&(bytes.len() as u32).to_be_bytes()).map_err(private)?;
    socket.write_all(&tag).map_err(private)?;
    socket.write_all(&bytes).map_err(private)
}

fn read_frame(socket:&mut TcpStream,key:&Digest,kind:u8,nonce:&[u8;64])->Res<Value>{
    let mut size=[0u8;4];
    receive(socket,&mut size,Instant::now()+if kind==3{WAIT}else{SHORT})?;
    let size=u32::from_be_bytes(size) as usize;
    if size>LIMIT {return Err(UNAVAILABLE.into())}
    let until=Instant::now()+SHORT;
    let mut tag=[0u8;32];
    receive(socket,&mut tag,until)?;
    let mut bytes=vec![0u8;size];
    receive(socket,&mut bytes,until)?;
    if !same(&tag,&mac(key,kind,nonce,&bytes)?) {return Err(UNAVAILABLE.into())}
    serde_json::from_slice(&bytes).map_err(|_|UNAVAILABLE.into())
}

fn socket_options(s:&TcpStream)->Res<()> {
    s.set_nodelay(true).map_err(private)?;
    s.set_write_timeout(Some(SHORT)).map_err(private)?;
    s.set_read_timeout(Some(SHORT)).map_err(private)
}

fn serve(mut s:TcpStream,key:Digest,f:&Handler,stop:&AtomicBool)->Res<()>{
    socket_options(&s)?;
    let mut nonce=[0u8;64];
    receive(&mut s,&mut nonce[..32],Instant::now()+SHORT)?;
    nonce[32..].copy_from_slice(&random()?);
    s.write_all(&nonce[32..]).map_err(private)?;
    s.write_all(&mac(&key,1,&nonce,&[])?).map_err(private)?;
    let message=read_frame(&mut s,&key,2,&nonce)?;
    let name=message["name"].as_str().ok_or(INVALID)?;
    let args=&message["arguments"];
    if !valid(name,args) || args.to_string().contains(&B64.encode(key)) ||
        stop.load(Ordering::Acquire) {return Err(INVALID.into())}
    let result=match f(name,args.clone()) {
        Ok(v) if name=="ask_user"=>match v["answer"].as_str(){
            Some(text)=>json!({"result":{"answer":text}}),
            None=>json!({"error":"未收到有效的用户答复。"}),
        },
        Ok(v) if matches!(name,"request_approval"|"show_qrcode"|"confirm_delivery")=>
            json!({"result":{"approved":v["approved"].as_bool().unwrap_or(false)}}),
        Ok(v)=>json!({"result":v}),
        Err(e)=>json!({"error":e}),
    };
    let text=result.to_string();
    let out=if sensitive(&text)||text.contains(&B64.encode(key))||text.len()>LIMIT {
        json!({"error":"结果含敏感字段或体积过大，已停止回传。请在本机核对。"})
    } else {result};
    frame(&mut s,&key,3,&nonce,&out)
}

type Sockets=Arc<Mutex<HashMap<u64,TcpStream>>>;
pub struct Bridge {
    pub session:String,
    stopped:Arc<AtomicBool>,
    sockets:Sockets,
    thread:Option<thread::JoinHandle<()>>,
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.stopped.store(true,Ordering::Release);
        if let Some(t)=self.thread.take(){
            t.thread().unpark();
            let _=t.join();
        }
        if let Ok(mut sockets)=self.sockets.lock(){
            for (_,s) in sockets.drain(){let _=s.shutdown(Shutdown::Both);}
        }
        // The owner is responsible for cancelling a callback already waiting on
        // the user's decision. Never join such a worker on the UI thread.
    }
}

pub fn listen(f:impl Fn(&str,Value)->Res<Value>+Send+Sync+'static)->Res<Bridge> {
    let key=random()?;
    let server=TcpListener::bind((Ipv4Addr::LOCALHOST,0)).map_err(private)?;
    server.set_nonblocking(true).map_err(private)?;
    let session=format!("{}:{}",server.local_addr().map_err(private)?.port(),B64.encode(key));
    let sockets:Sockets=Arc::new(Mutex::new(HashMap::new()));
    let stopped=Arc::new(AtomicBool::new(false));
    let (pool,stop)=(sockets.clone(),stopped.clone());
    let handler:Arc<Handler>=Arc::new(f);
    let thread=thread::Builder::new().name("labrelay-desktop-bridge".into()).spawn(move||{
        let mut count=0u64;
        while !stop.load(Ordering::Acquire){
            match server.accept(){
                Ok((s,peer))=>{
                    if !peer.ip().is_loopback() || s.set_nonblocking(false).is_err(){continue}
                    count=count.wrapping_add(1);
                    let Ok(copy)=s.try_clone() else {continue};
                    let Ok(mut open)=pool.lock() else {break};
                    if open.len()>=PARALLEL {continue}
                    open.insert(count,copy);
                    drop(open);
                    let (workers,closing,handle)=(pool.clone(),stop.clone(),handler.clone());
                    if thread::Builder::new().spawn(move||{
                        let _=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
                            serve(s,key,handle.as_ref(),&closing)));
                        if let Ok(mut map)=workers.lock(){map.remove(&count);}
                    }).is_err() && let Ok(mut map)=pool.lock() { map.remove(&count); }
                }
                Err(e) if e.kind()==io::ErrorKind::Interrupted=>continue,
                Err(_)=>thread::park_timeout(Duration::from_millis(20)),
            }
        }
    }).map_err(private)?;
    Ok(Bridge{session,stopped,sockets,thread:Some(thread)})
}

#[derive(Clone)]
struct Session {addr:SocketAddr,key:Digest}
impl Session {
    fn parse(text:&str)->Option<Self>{
        let (port,secret)=text.split_once(':')?;
        let port=port.parse::<u16>().ok()?;
        if port==0 || secret.len()!=43 {return None}
        let key=B64.decode(secret).ok()?.try_into().ok()?;
        Some(Self{addr:SocketAddr::from((Ipv4Addr::LOCALHOST,port)),key})
    }
    fn call(&self,name:&str,args:&Value,pending:&Pending)->Res<Value>{
        let mut socket=TcpStream::connect_timeout(&self.addr,SHORT).map_err(private)?;
        socket_options(&socket)?;
        *pending.socket.lock().map_err(|_|UNAVAILABLE)?=Some(socket.try_clone().map_err(private)?);
        let mut nonce=[0u8;64];
        nonce[..32].copy_from_slice(&random()?);
        socket.write_all(&nonce[..32]).map_err(private)?;
        let until=Instant::now()+SHORT;
        receive(&mut socket,&mut nonce[32..],until)?;
        let mut proof=[0u8;32];
        receive(&mut socket,&mut proof,until)?;
        if !same(&proof,&mac(&self.key,1,&nonce,&[])?) || pending.cancelled.load(Ordering::Acquire){
            return Err(UNAVAILABLE.into());
        }
        frame(&mut socket,&self.key,2,&nonce,&json!({"name":name,"arguments":args}))?;
        let mut reply=read_frame(&mut socket,&self.key,3,&nonce)?;
        if let Some(e)=reply["error"].as_str(){return Err(e.to_owned())}
        if reply.get("result").is_none(){return Err(UNAVAILABLE.into())}
        Ok(reply["result"].take())
    }
}

#[derive(Default)]
struct Pending {socket:Mutex<Option<TcpStream>>,cancelled:AtomicBool}
impl Pending {
    fn cancel(&self){
        self.cancelled.store(true,Ordering::Release);
        if let Ok(mut slot)=self.socket.lock()
            && let Some(s)=slot.take(){let _=s.shutdown(Shutdown::Both);}
    }
}
type Requests=Arc<Mutex<HashMap<String,Arc<Pending>>>>;
type Output=Arc<Mutex<Box<dyn Write+Send>>>;

fn send(out:&Output,msg:Value)->io::Result<()> {
    let mut w=out.lock().map_err(|_|io::Error::other("output closed"))?;
    serde_json::to_writer(&mut *w,&msg)?;
    w.write_all(b"\n")?;
    w.flush()
}
fn error(id:&Value,code:i32,message:&str)->Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
fn ok(id:&Value,mut result:Value,modern:bool)->Value {
    if modern {result["resultType"]=json!("complete");}
    json!({"jsonrpc":"2.0","id":id,"result":result})
}
fn tool_result(id:&Value,result:Res<Value>,modern:bool)->Value{
    let value=match result{
        Ok(v)=>{
            let mut result=json!({"content":[{"type":"text","text":v.to_string()}],"isError":false});
            if v.is_object(){result["structuredContent"]=v;}
            result
        },
        Err(e)=>json!({"content":[{"type":"text","text":e}],"isError":true}),
    };
    ok(id,value,modern)
}

const MODERN:&str="2026-07-28";
const LEGACY:[&str;4]=["2025-11-25","2025-06-18","2025-03-26","2024-11-05"];
fn dispatch(req:Value,session:&Session,out:&Output,pending:&Requests)->io::Result<()> {
    if req["jsonrpc"]!="2.0" || !req["method"].is_string(){
        return send(out,error(&Value::Null,-32600,"Invalid Request"));
    }
    let method=req["method"].as_str().unwrap_or_default();
    let params=&req["params"];
    let Some(id)=req.get("id") else {
        // Notifications never invoke tools or emit a response.
        if method=="notifications/cancelled" && let Some(target)=params.get("requestId")
            && let Ok(active)=pending.lock() && let Some(call)=active.get(&target.to_string()){
            call.cancel();
        }
        return Ok(());
    };
    if !(id.is_i64()||id.is_u64()||id.as_str().is_some_and(|s|s.len()<=512)) {
        return send(out,error(&Value::Null,-32600,"Invalid request ID"));
    }
    if req.get("params").is_some() && !params.is_object() {
        return send(out,error(id,-32602,"Invalid params"));
    }
    let version=&params["_meta"]["io.modelcontextprotocol/protocolVersion"];
    let modern=method=="server/discover" || version==MODERN;
    if !version.is_null() && version!=MODERN {
        let mut msg=error(id,-32022,"Unsupported protocol version");
        msg["error"]["data"]=json!({"supported":[MODERN],"requested":version});
        return send(out,msg);
    }
    let info=json!({"name":"labrelay","version":env!("CARGO_PKG_VERSION")});
    let result=match method {
        "initialize"=>{
            let requested=params["protocolVersion"].as_str().unwrap_or("");
            let chosen=if LEGACY.contains(&requested){requested}else{LEGACY[0]};
            json!({"protocolVersion":chosen,"capabilities":{"tools":{"listChanged":false}},
                   "serverInfo":info,"instructions":GUIDANCE})
        }
        // Let clients negotiate the compatible initialize/initialized handshake.
        "server/discover"=>return send(out,error(id,-32601,"Method not found")),
        "ping"=>json!({}),
        "tools/list"=>json!({"tools":if std::env::args().any(|s|s=="--plan-tools"){plan_tools()}else{catalogue(std::env::args().any(|s|s=="--study-tools"))}}),
        "tools/call"=>{
            let name=params["name"].as_str().unwrap_or("");
            let args=&params["arguments"];
            if !valid(name,args){return send(out,error(id,-32602,INVALID))}
            let slot=Arc::new(Pending::default());
            let tag=id.to_string();
            {
                let mut calls=pending.lock().map_err(|_|io::Error::other("session closed"))?;
                if calls.len()>=PARALLEL || calls.contains_key(&tag) {
                    return send(out,error(id,-32000,"Too many in-flight requests or duplicate ID"));
                }
                calls.insert(tag.clone(),slot.clone());
            }
            let (client,writer,map,key)=(session.clone(),out.clone(),pending.clone(),tag.clone());
            let (request_id,tool,arguments)=(id.clone(),name.to_owned(),args.clone());
            let spawn=thread::Builder::new().spawn(move||{
                let answer=client.call(&tool,&arguments,&slot);
                if !slot.cancelled.load(Ordering::Acquire) {
                    let _=send(&writer,tool_result(&request_id,answer,modern));
                }
                if let Ok(mut calls)=map.lock(){calls.remove(&key);}
            });
            if spawn.is_err() {
                if let Ok(mut calls)=pending.lock(){calls.remove(&tag);}
                return send(out,error(id,-32603,"Unable to start request"));
            }
            return Ok(());
        }
        _=>return send(out,error(id,-32601,"Method not found")),
    };
    send(out,ok(id,result,modern))
}

// Avoid unbounded read_line allocations. Drain a malformed frame through LF so
// the following ping/request remains usable even after an oversize input.
enum Line { End, Oversize, Data(Vec<u8>) }
fn line(input:&mut impl BufRead)->io::Result<Line>{
    let mut data=Vec::new();
    let mut over=false;
    loop {
        let buf=input.fill_buf()?;
        if buf.is_empty(){
            if data.is_empty()&&!over{return Ok(Line::End)}
            break;
        }
        let end=buf.iter().position(|b|*b==b'\n');
        let n=end.unwrap_or(buf.len());
        over |= data.len()+n>LIMIT;
        if !over {data.extend_from_slice(&buf[..n]);}
        input.consume(n+usize::from(end.is_some()));
        if end.is_some(){break}
    }
    Ok(if over {Line::Oversize} else {Line::Data(data)})
}
fn rpc(mut input:impl BufRead,output:impl Write+Send+'static,session:Session)->io::Result<()> {
    let pending=Requests::default();
    let out:Output=Arc::new(Mutex::new(Box::new(output)));
    loop {
        match line(&mut input)? {
            Line::End=>break,
            Line::Oversize=>send(&out,error(&Value::Null,-32600,"Message exceeds size limit"))?,
            Line::Data(bytes)=>match serde_json::from_slice(&bytes) {
                Ok(req)=>dispatch(req,&session,&out,&pending)?,
                Err(_)=>send(&out,error(&Value::Null,-32700,"Parse error"))?,
            }
        }
    }
    // On EOF give completed local calls time to flush. Never strand the child
    // for an hour just because a desktop prompt is still unanswered.
    let until=Instant::now()+Duration::from_millis(800);
    while let Ok(calls)=pending.lock(){
        if calls.is_empty(){break}
        if Instant::now()>=until {
            for item in calls.values(){item.cancel();}
            break;
        }
        drop(calls);
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

pub fn stdio()->i32 {
    let Some(session)=std::env::var("LABRELAY_SESSION").ok().and_then(|s|Session::parse(&s)) else {return 2};
    if rpc(io::stdin().lock(),io::stdout(),session).is_ok(){0}else{1}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::sync::atomic::AtomicUsize;

    #[derive(Default,Clone)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);
    impl Write for Buffer {
        fn write(&mut self,b:&[u8])->io::Result<usize>{
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self)->io::Result<()>{Ok(())}
    }
    impl Buffer {
        fn rows(&self)->Vec<Value>{
            let bytes=self.0.lock().unwrap();
            bytes.split(|c|*c==b'\n').filter(|b|!b.is_empty())
                .map(|line|serde_json::from_slice(line).unwrap()).collect()
        }
    }
    fn request(id:u32,name:&str,args:Value)->Value {
        json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}})
    }
    fn fake()->Session { Session{addr:SocketAddr::from((Ipv4Addr::LOCALHOST,1)),key:[0;32]} }

    #[test]
    fn bounded_framing_handshake_and_notification_rules(){
        let buf=Buffer::default();
        let mut raw=vec![b'a';LIMIT+10];
        raw.extend_from_slice(b"\n{bad json}\n");
        for msg in [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":"a","method":"ping"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":4,"method":"server/discover"}),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"future"}}}),
            json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"complete_task"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"unexpected"}),
            request(7,"instance_dialog",json!({"action":"terminal"})),
        ] {raw.extend_from_slice(format!("{msg}\r\n").as_bytes())}
        rpc(&raw[..],buf.clone(),fake()).unwrap();
        let rows=buf.rows();
        assert_eq!(rows.len(),9);
        assert_eq!(rows[0]["error"]["code"],-32600);
        assert_eq!(rows[1]["error"]["code"],-32700);
        assert_eq!(rows[2]["result"]["protocolVersion"],"2025-06-18");
        assert_eq!(rows[3]["id"],"a");
        assert_eq!(rows[4]["result"]["tools"].as_array().unwrap().len(),14);
        assert_eq!(rows[5]["error"]["code"],-32601);
        assert_eq!(rows[6]["error"]["code"],-32022);
        assert_eq!(rows[7]["error"]["code"],-32601);
        assert_eq!(rows[8]["error"]["code"],-32602);
    }

    #[test]
    fn contracts_reject_unknown_actions_extra_fields_and_nonofficial_urls(){
        assert!(!valid("run_action",&json!({"action":"inspect"})));
        assert!(!valid("instance_dialog",&json!({"action":"exec"})));
        for (name,args) in [
            ("instance_dialog",json!({"action":"publish","notes":"B17 新记录"})),
            ("instance_dialog",json!({"action":"skill","title":"单位核对","body":"确认单位"})),
            ("show_qrcode",json!({"text":"飞书登录","url":"https://accounts.feishu.cn/accounts/test"})),
            ("set_plan",json!({"steps":["核对环境","等待授权"]})),
            ("update_step",json!({"index":1,"state":"running","detail":"核对中"})),
            ("ask_user",json!({"question":"请选择","options":["一","二"]})),
            ("complete_task",json!({"summary":"待验收","success":false}))
        ] {assert!(valid(name,&args),"{name}")}
        for (name,args) in [
            ("instance_dialog",json!({"action":"status","command":"example"})),
            ("instance_dialog",json!({"action":"publish"})),
            ("instance_dialog",json!({"action":"skill","notes":"不可"})),
            ("instance_dialog",json!({"action":"access","users":["ou_demo"]})),
            ("show_message",json!({"text":"FEISHU_APP_SECRET=do-not-send"})),
            ("show_qrcode",json!({"text":"a","url":"http://open.feishu.cn/login"})),
            ("show_qrcode",json!({"text":"a","url":"https://open.feishu.cn@example.org/"})),
            ("show_qrcode",json!({"text":"a","url":"https://open.feishu.cn/unrelated"})),
            ("show_qrcode",json!({"text":"a","url":"https://accounts.feishu.cn.invalid/"})),
            ("set_plan",json!({"steps":[]})),
            ("ask_user",json!({"question":"?","options":[2]})),
            ("update_step",json!({"index":0,"state":"done","detail":"x"})),
            ("show_progress",json!({"percent":101,"text":"x"})),
            ("show_progress",json!({"percent":2.1,"text":"x"})),
            ("complete_task",json!({"summary":"待验收","success":"false"}))
        ] {assert!(!valid(name,&args),"{name}")}
    }

    #[test]
    fn authenticated_short_calls_do_not_return_private_connection_data(){
        let count=Arc::new(AtomicUsize::new(0));
        let invoked=count.clone();
        let server=listen(move|name,args|{
            invoked.fetch_add(1,Ordering::SeqCst);
            match name {
                "request_approval"=>Ok(json!({"approved":true,"unrelated":"private"})),
                "ask_user"=>Ok(json!({"answer":"确定","unrelated":"private"})),
                "show_report"=>Err("LABRELAY_SESSION=hidden".into()),
                _=>Ok(args),
            }
        }).unwrap();
        let session=Session::parse(&server.session).unwrap();
        let mut forged=session.clone();
        forged.key[3]^=1;
        let params=json!({"question":"同意吗？"});
        assert!(forged.call("request_approval",&params,&Pending::default()).is_err());
        assert!(session.call("invalid",&params,&Pending::default()).is_err());
        assert_eq!(count.load(Ordering::SeqCst),0);
        assert_eq!(session.call("request_approval",&params,&Pending::default()).unwrap(),json!({"approved":true}));
        assert_eq!(session.call("ask_user",&params,&Pending::default()).unwrap(),json!({"answer":"确定"}));
        let err=session.call("show_report",&json!({"text":"test"}),&Pending::default()).unwrap_err();
        assert!(!err.contains("hidden"));
        assert_eq!(count.load(Ordering::SeqCst),3);
    }

    #[test]
    fn waiting_for_a_person_does_not_block_ping_or_other_calls(){
        let (tx,rx)=mpsc::sync_channel(1);
        let (release,wait)=mpsc::sync_channel(1);
        let wait=Mutex::new(wait);
        let listener=listen(move|name,_|{
            if name=="ask_user"{
                tx.send(()).unwrap();
                let _=wait.lock().unwrap().recv_timeout(Duration::from_secs(4));
                Ok(json!({"answer":"继续"}))
            }else{Ok(json!({"ok":true}))}
        }).unwrap();
        let session=Session::parse(&listener.session).unwrap();
        let buf=Buffer::default();
        let writer:Output=Arc::new(Mutex::new(Box::new(buf.clone())));
        let pending=Requests::default();
        dispatch(request(1,"ask_user",json!({"question":"是否继续？"})),&session,&writer,&pending).unwrap();
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        dispatch(json!({"jsonrpc":"2.0","id":2,"method":"ping"}),&session,&writer,&pending).unwrap();
        dispatch(request(3,"show_message",json!({"text":"并行"})),&session,&writer,&pending).unwrap();
        let until=Instant::now()+Duration::from_secs(2);
        while pending.lock().unwrap().len()>1 && Instant::now()<until {thread::sleep(Duration::from_millis(5))}
        let rows=buf.rows();
        assert_eq!(rows[0]["id"],2);
        assert_eq!(rows[1]["id"],3);
        assert_eq!(rows[1]["result"]["structuredContent"]["ok"],true);
        dispatch(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}),
            &session,&writer,&pending).unwrap();
        drop(listener);
        release.send(()).unwrap();
        let until=Instant::now()+Duration::from_secs(1);
        while !pending.lock().unwrap().is_empty() && Instant::now()<until {thread::sleep(Duration::from_millis(5))}
        assert!(pending.lock().unwrap().is_empty());
        assert_eq!(buf.rows().len(),2);
        assert!(TcpStream::connect_timeout(&session.addr,Duration::from_millis(100)).is_err());
    }
}
