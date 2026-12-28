//! Model transport for the running robot. This is separate from the interactive
//! deployment session. Only the trusted desktop chooses the local CLI. Feishu
//! text is data on stdin. Linux commands are executed by the Hermes tool in work.
use crate::{cli,docker,jobs::Held,os,workspace};
use serde_json::{json,Value};
use std::{collections::BTreeMap,env,fs,io::{BufRead,BufReader,Read,Write},path::{Path,PathBuf},
    process::{Child,Command,Stdio},thread,time::{Duration,Instant}};
use std::sync::{Mutex,atomic::{AtomicBool,Ordering},mpsc};
type Res<T>=Result<T,String>;
const LIMIT:usize=2_000_000;
/// One line with pictures. Codex repeats its whole input in an event.
const FRAME:usize=64_000_000;
/// The robot takes no longer line (provider.py). It would end the connection of everybody.
const REPLY:usize=40_000_000;
/// For one step of the model, whatever it writes.
const SECONDS:u64=760;
const MAX_PDF:usize=4_000_000;
const MAX_TEX:usize=150_000;
/// One call of a tool, or one answer.
const LARGEST:usize=512*1024;
const INVALID:&str="Codex 或 Claude Code 没有返回有效回答。请再试一次。如果反复出现，请在运行 LabTwin 的电脑上检查它的登录和版本。";
const SLOW:&str="Codex 或 Claude Code 没有及时完成，本次请求超时。请先核对已有结果，然后重试。";
const LAUNCH:&str="无法启动 Codex 或 Claude Code，可能正在更新或已被移除。请稍后重试，或在 LabTwin 的「机器人模型」中重新选择。";
pub(crate) const UNSET:&str="这台机器人没有可用的模型设置。请在 LabTwin 的「机器人模型」中选择 Codex 或 Claude Code。";
const STOPPED:&str="本轮生成已停止。";
const TOO_LONG:&str="结果太大，没有传回来。请把它留在电脑上，只取需要的部分。";
/// For the gateway. It sends the whole conversation again.
const GONE:&str="模型程序里的这段对话已经结束，需要重新发送全部内容。";
/// What kind of failure a sentence stands for.
fn code(sentence:&str)->&'static str{
    match sentence{INVALID=>"invalid",SLOW=>"slow",STOPPED=>"stopped",GONE=>"gone",LAUNCH=>"launch",UNSET=>"unset",other=>cli::code(other)}
}
fn work()->Res<PathBuf>{
    let p=crate::data()?.join("inference");
    fs::create_dir_all(&p).map_err(|_|"无法写入本机工作目录。请检查运行 LabTwin 的电脑的磁盘空间和访问权限。")?;
    Ok(p)
}
fn stream(mut pipe:impl Read+Send+'static)->thread::JoinHandle<Vec<u8>>{
    thread::spawn(move||{
        let mut v=Vec::new();
        let mut b=[0;8192];
        while let Ok(n)=pipe.read(&mut b){
            if n==0{break}
            if v.len()+n<=LIMIT{v.extend_from_slice(&b[..n])}
        }
        v
    })
}
fn capture(mut cmd:Command,input:Vec<u8>,seconds:u64)->Res<(bool,Vec<u8>,Vec<u8>)>{
    let mut held=Held::of(cmd.current_dir(work()?).stdin(Stdio::piped()).stdout(Stdio::piped())
        .stderr(Stdio::piped()).spawn().map_err(|_|LAUNCH)?).map_err(|_|LAUNCH)?;
    let mut to=held.child.stdin.take().ok_or(INVALID)?;
    let out=stream(held.child.stdout.take().ok_or(INVALID)?);
    let err=stream(held.child.stderr.take().ok_or(INVALID)?);
    thread::spawn(move||{let _=to.write_all(&input);});
    let now=Instant::now();
    let code=loop{
        if let Some(s)=held.child.try_wait().map_err(|_|INVALID)?{break s}
        if now.elapsed()>Duration::from_secs(seconds){return Err(SLOW.into())}
        thread::sleep(Duration::from_millis(30));
    };
    drop(held);
    let exit=Instant::now();
    while !out.is_finished()||!err.is_finished(){
        if exit.elapsed()>Duration::from_secs(3){return Err(INVALID.into())}
        thread::sleep(Duration::from_millis(15))
    }
    Ok((code.success(),out.join().unwrap_or_default(),err.join().unwrap_or_default()))
}
pub fn bundled_catalog()->Option<Value>{
    let mut cmd=cli::selected("codex","").ok()?;
    cmd.args(["debug","models","--bundled"]);
    let (ok,out,_)=capture(cmd,vec![],5).ok()?;
    if !ok{return None}
    serde_json::from_slice(&out).ok()
}
/// The first message of Claude Code's own protocol returns its models. Nothing goes to a model and no login is needed.
pub fn claude_catalog(custom:&str)->Option<Value>{
    let mut cmd=cli::selected("claude",custom).ok()?;
    cmd.args(["-p","--input-format","stream-json","--output-format","stream-json","--verbose","--no-session-persistence",
        "--strict-mcp-config","--tools","","--disable-slash-commands","--settings",r#"{"disableAllHooks":true}"#]);
    let ask=json!({"type":"control_request","request_id":"models","request":{"subtype":"initialize"}}).to_string()+"\n";
    let (_,out,_)=capture(cmd,ask.into_bytes(),15).ok()?;
    out.split(|b|*b==b'\n').filter_map(|l|serde_json::from_slice::<Value>(l).ok())
        .find(|v|v["type"]=="control_response").map(|mut v|v["response"]["response"]["models"].take())
}
pub fn ready(kind:&str,custom:&str)->Res<()>{
    let mut cmd=cli::selected(kind,custom)?;
    if kind=="codex"{
        if env::var("CODEX_API_KEY").is_ok_and(|v|!v.trim().is_empty()){return Ok(())}
        cmd.args(["login","status"]);
    }else{
        if ["ANTHROPIC_API_KEY","ANTHROPIC_AUTH_TOKEN","CLAUDE_CODE_USE_BEDROCK","CLAUDE_CODE_USE_VERTEX","CLAUDE_CODE_USE_FOUNDRY"]
            .iter().any(|k|env::var(k).is_ok_and(|v|!v.trim().is_empty())){return Ok(())}
        cmd.args(["auth","status","--json"]);
    }
    let (ok,out,_)=capture(cmd,vec![],12)?;
    let logged_in=if kind=="claude"{serde_json::from_slice::<Value>(&out).is_ok_and(|v|v["loggedIn"]==true)}else{ok};
    if ok&&logged_in{return Ok(())}
    Err(if kind=="codex"{"请在这台电脑上登录 Codex，然后点「续办」。无需在 Hermes 里再选模型。"}
        else{"命令行的 Claude Code 还没有登录，它和 Claude 桌面应用的登录是分开的。请在「机器人模型」里点「登录 Claude Code」，然后点「续办」。"}.into())
}
/// Carry over nonsecret CLI model preferences without loading the user's
/// plugins, tool integrations, shell hooks or additional model endpoints.
fn preferences(reader:impl BufRead)->Vec<(String,String)>{
    let mut prefs=vec![];
    for line in reader.lines().map_while(Result::ok).take(400){
        let line=line.trim();
        if line.starts_with('['){break}
        let Some((k,v))=line.split_once('=')else{continue};
        let name=k.trim();
        if !matches!(name,"model"|"model_reasoning_effort"|"service_tier"|"cli_auth_credentials_store"){continue}
        let raw=v.split('#').next().unwrap_or("").trim();
        let Some(value)=raw.strip_prefix('"').and_then(|s|s.strip_suffix('"')).or_else(||raw.strip_prefix('\'').and_then(|s|s.strip_suffix('\''))) else{continue};
        if !value.is_empty()&&value.len()<=96 && value.bytes().all(|c|c.is_ascii_alphanumeric()||b".-_".contains(&c)){
            prefs.push((name.to_owned(),value.to_owned()))
        }
    }
    prefs
}

fn codex_config()->Option<impl BufRead>{
    let home=env::var_os("CODEX_HOME").map(PathBuf::from)
        .or_else(||os::home().map(|p|p.join(".codex"))).filter(|p|p.is_absolute())?;
    Some(BufReader::new(fs::File::open(home.join("config.toml")).ok()?.take(128*1024)))
}
/// The model that the user has set for Codex on this PC.
pub fn own_model()->Option<String>{preferences(codex_config()?).into_iter().find(|(k,_)|k=="model").map(|(_,v)|v)}
fn configured_model(cmd:&mut Command,settings:&Value){
    if let Some(config)=codex_config(){carry_over(cmd,config,settings)}
}
fn carry_over(cmd:&mut Command,config:impl BufRead,settings:&Value){
    for (k,v) in preferences(config){
        if k=="service_tier"&&settings["speed"]=="standard"{continue}
        let v=if k=="model_reasoning_effort"{crate::preferences::alone(&v,settings["quick"]==true)}else{&v};
        cmd.args(["-c",&format!("{k}={}",json!(v))]);
    }
}

#[path="live_model.rs"] mod live_model;
#[path="model_tools.rs"] mod tools;
fn provider(kind:&str,custom:&str,settings:&Value,role:&str,hands:bool)->Res<Command>{
    // The window names the exact problem of a client. This goes to the chat.
    let mut cmd=cli::selected(kind,custom).map_err(|e|if e==cli::OLD_CLAUDE{e}else{LAUNCH.into()})?;
    if kind=="codex"{
        cmd.args(["app-server","--stdio"]);
        for feature in ["shell_tool","view_image","image_generation","plugins","apps","hooks","memories","multi_agent","multi_agent_v2"]{
            cmd.args(["--disable",feature]);
        }
        for config in ["project_doc_max_bytes=0",r#"web_search="disabled""#,"skills.include_instructions=false",
            "skills.bundled.enabled=false",
            // Otherwise it leaves out the middle of a long result and tells nobody. One can hold the results of several calls.
            "tool_output_token_limit=1000000"]{
            cmd.args(["-c",config]);
        }
        // A locally configured API endpoint stays in the client. Do not pass
        // the key on argv. The subscription path uses the normal Codex login.
        if let Ok(url)=env::var("OPENAI_BASE_URL") && env::var_os("CODEX_API_KEY").is_some() &&
            (url.starts_with("https://")||url.starts_with("http://127.0.0.1:")||url.starts_with("http://localhost:"))
            && !url.contains(['@','?','#','\r','\n','"','\\']){
            cmd.args(["-c","model_provider=\"labrelay\"","-c"]).arg(format!(
                "model_providers.labrelay={{name=\"Local Codex\",base_url={},wire_api=\"responses\",env_key=\"CODEX_API_KEY\"}}",json!(url)));
            if let Ok(m)=env::var("OPENAI_MODEL") && !m.is_empty() && settings["model"].as_str().unwrap_or("").is_empty(){cmd.arg("-c").arg(format!("model={}",json!(m)));}
        } else {
            configured_model(&mut cmd,settings);
            // Use the CLI's own account and default OpenAI origin. On machines
            // where WebSocket upgrade is filtered, native WS retries consumed
            // more than 100 seconds before the first HTTP response.
            cmd.args(["-c",r#"model_provider="labrelay-openai""#, "-c",
                r#"model_providers.labrelay-openai={name="OpenAI",requires_openai_auth=true,wire_api="responses",supports_websockets=false}"#]);
        }
        crate::preferences::command(&mut cmd,kind,settings,false);
    }else if kind=="claude"{
        cmd.args(["-p","--input-format","stream-json","--output-format","stream-json","--include-partial-messages","--verbose",
            "--no-session-persistence","--restricted","--strict-mcp-config","--tools","","--disable-slash-commands","--replay-user-messages","--system-prompt",role])
            // Its own limits for a result of our tools. What is too long has been cut before.
            .env("MAX_MCP_OUTPUT_TOKENS","400000").env("ENABLE_TOOL_SEARCH","false")
            // And for their time. A step of the robot can wait for hours, and it always comes back by itself.
            .env("MCP_TOOL_TIMEOUT","100000000").env("CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT","0").env("CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS","0")
            .env("CLAUDE_CODE_DISABLE_CLAUDE_MDS","1")
            // Otherwise every step also asks a model for a window title.
            .env("CLAUDE_CODE_DISABLE_TERMINAL_TITLE","1")
            // A summary would take the place of the rows. What is left out of a long conversation is up to the gateway.
            .env("DISABLE_AUTO_COMPACT","1");
        if hands{cmd.args(["--mcp-config",r#"{"mcpServers":{"hermes":{"type":"sdk","name":"hermes"}}}"#,"--allowedTools","mcp__hermes"]);}
        crate::preferences::command(&mut cmd,kind,settings,false);
    }else{return Err("请选择本机助手。".into())}
    Ok(cmd)
}
/// The number of the message a step is for. Claude Code gets the form as text: it may leave the key out or write "3".
fn addressee(step:&Value)->u64{
    step["to"].as_u64().or_else(||step["to"].as_str()?.trim().parse().ok()).unwrap_or(0)
}
/// A step in the form that the gateway reads.
fn named(step:Value)->Value{
    let files:Vec<_>=step["files"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::trim)
        .filter(|s|!s.is_empty()).take(64).collect();
    let mut out=json!({"action":step["action"],"value":step["value"],"say":step["say"].as_str().unwrap_or("").trim(),"files":files,"to":addressee(&step)});
    for key in ["seconds","limit"]{if step[key].is_u64(){out[key]=step[key].clone()}}
    out
}
/// Whether nobody waits for this answer, so that it may be empty: the message was only overheard in a group, or its author has taken it back.
fn needless(request:&Value,step:&Value)->bool{["silent","gone"].iter().any(|k|request[*k].as_array().is_some_and(|q|q.contains(&json!(addressee(step)))))}
/// The answer in the last words of the model. Codex is held to the form. Claude Code gets it as text and can put words around it.
fn content(text:&str,request:&Value)->Res<Value>{
    let quiet=request["silent"].as_array().filter(|q|!q.is_empty());
    let form=text.match_indices('{').take(64).find_map(|(at,_)|serde_json::Deserializer::from_str(&text[at..]).into_iter::<Value>().next()?.ok()
        .filter(|v|v.get("value").is_some()&&["to","files","action"].iter().any(|k|v.get(k).is_some())));
    // Words without the form are for the person. What the robot says of its own accord needs the form, and so does a review.
    let plain=||!text.trim().is_empty()&&!text.contains("\"value\"")&&quiet.is_none()&&request["learn"]!=true;
    let mut obj=match form{Some(v)=>v,None if plain()=>json!({"value":text}),None=>return Err(INVALID.into())};
    // Most values of a review are JSON as text. An object says the same.
    let value=match &obj["value"]{Value::String(s)=>s.clone(),v @ (Value::Object(_)|Value::Array(_))=>v.to_string(),_=>String::new()};
    if value.trim().is_empty()&&!needless(request,&obj)||value.len()>=LARGEST{return Err(INVALID.into())}
    (obj["action"],obj["value"],obj["say"])=(json!("answer"),json!(value),Value::Null);
    Ok(named(obj))
}
/// A client reduces a larger picture itself. The gateway cuts one that would become unreadable.
fn side(kind:&str)->u32{if kind=="codex"{6000}else{2000}}
fn sendable(m:&Value)->bool{
    matches!(m["mime"].as_str(),Some("image/png"|"image/jpeg"|"image/gif"|"image/webp"|"audio/wav"))&&m["name"].is_string()&&
        m["data"].as_str().is_some_and(|s|!s.is_empty()&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b"+/=".contains(&b)))
}
/// A program that is open for one conversation: what it was started with, and what the model was last told besides the rows.
struct Session{client:live_model::Client,with:Value,told:Value}
/// The programs that wait for the next step of their conversation. One at work is not in here, so nobody can end it.
struct Waiting<T>(BTreeMap<String,(Instant,Duration,T)>);
static WAITING:Mutex<Waiting<Session>>=Mutex::new(Waiting(BTreeMap::new()));
const IDLE:Duration=Duration::from_secs(300);
/// In the middle of a turn, while a command or a measurement runs. It costs nothing but its place in the memory.
const BUSY:Duration=Duration::from_secs(3600);
const SPARE:usize=4;
/// What these return ends when it is dropped. That takes a moment, so nobody drops it under the lock.
impl<T> Waiting<T>{
    fn take(&mut self,id:&str)->Option<T>{self.0.remove(id).map(|v|v.2)}
    fn put(&mut self,id:&str,item:T,now:Instant,stays:Duration)->Vec<T>{
        let old=self.0.insert(id.into(),(now,stays,item)).map(|v|v.2);
        old.into_iter().chain(self.surplus(now)).collect()
    }
    /// Everything idle for too long, and the longest idle ones of too many.
    fn surplus(&mut self,now:Instant)->Vec<T>{
        let mut all:Vec<_>=self.0.iter().map(|(id,v)|(v.0,v.1,id.clone())).collect();
        all.sort();
        let extra=all.len().saturating_sub(SPARE);
        all.iter().enumerate().filter(|(n,(since,stays,_))|*n<extra||now.duration_since(*since)>=*stays)
            .filter_map(|(_,(_,_,id))|self.take(id)).collect()
    }
}
fn is_id(v:&Value)->Option<&str>{v.as_str().filter(|k|k.len()==32&&k.bytes().all(|c|c.is_ascii_hexdigit()))}

/// One step. A request with a session id leaves the program open, and one that continues it brings only what is new.
/// If that cannot go on for whatever reason, the gateway starts again with the whole conversation.
fn complete(kind:&str,custom:&str,settings:&Value,request:&Value,closed:&AtomicBool,preview:&dyn Fn(Value))->Res<Value>{
    let result=step(kind,custom,settings,request,closed,preview);
    if request["continues"]==true{return result.map_err(|e|if e==SLOW||e==STOPPED{e}else{GONE.into()})}
    result
}
/// What other conversations run on this PC, for a person who may use it too.
fn elsewhere(request:&Value)->Value{
    let all=request["computer"]==true;
    match request["scope"].as_str().filter(|_|all||request["instrument"]==true){Some(own)=>docker::machine::elsewhere(own,all),None=>Value::Null}
}
fn step(kind:&str,custom:&str,settings:&Value,request:&Value,closed:&AtomicBool,preview:&dyn Fn(Value))->Res<Value>{
    let messages=request["messages"].as_array().filter(|m|!m.is_empty()).ok_or(INVALID)?;
    let settings=&crate::preferences::chat(settings,request["quick"]==true);
    let learn=request["learn"]==true;
    if !messages.iter().all(|m|m["content"].is_string()&&matches!(m["role"].as_str(),Some("system"|"developer"|"assistant"|"user"|"tool")))||
        learn&&(!tools::available(request).is_empty()||!request["coder"].is_null()){return Err(INVALID.into())}
    let media=request["media"].as_array().map(Vec::as_slice).unwrap_or_default();
    if !media.iter().all(sendable){return Err(INVALID.into())}
    // What it hears besides the rows, once and then whenever it changes.
    let told=if learn{json!({})}else{json!({"available":tools::available(request),"agents":request["coders"],"feishu":request["feishu"],"sandbox":request["sandbox"],"running_elsewhere":elsewhere(request)})};
    let with=json!([kind,custom,settings]);
    let id=is_id(&request["session"]);
    let found=id.and_then(|id|WAITING.lock().unwrap().take(id));
    // A conversation that starts again has no use for its earlier program.
    let open=if request["continues"]==true{Some(found.filter(|s|s.with==with).ok_or(GONE)?)}else{drop(found);None};
    let mut session=match open{
        Some(s)=>s,
        None=>{
            let (role,hands)=(tools::role(request),tools::offered(request));
            let cmd=provider(kind,custom,settings,&role,!hands.is_empty())?;
            Session{client:live_model::Client::start(cmd,kind=="codex",settings,role,hands)?,with,told:Value::Null}
        }
    };
    // The call that the model waits for gets its result: the last row of a tool. A row with a name is knowledge. Everything
    // else are words.
    let mut rows=messages.clone();
    let result=if session.client.waits(){rows.iter().rposition(|m|m["role"]=="tool"&&m["name"].is_null()).map(|n|rows.remove(n))}else{None};
    let from=|who:&str|rows.iter().any(|m|m["role"]==who);
    let (said,heard)=(from("user")||from("developer"),from("user"));
    let mut news=json!({});
    if !rows.is_empty(){news["messages"]=json!(rows)}
    for (key,v) in told.as_object().unwrap(){
        if session.told[key]!=*v{news[key]=v.clone()}
    }
    let words=if news==json!({}){String::new()}else{news.to_string()};
    let result=result.as_ref().and_then(|m|m["content"].as_str());
    if words.len()+result.map_or(0,str::len)>LIMIT{return Err("本轮材料太长，请分批处理。".into())}
    // Of a sub-agent nothing is shown but that it waits for the way to the model.
    let shown=|news:Value|if request["live"]==true&&(!learn&&request["coder"].is_null()||!news["away"].is_null()){preview(news)};
    let seconds=request["seconds"].as_u64().unwrap_or(SECONDS).min(SECONDS);
    let news=live_model::News{result,words:&words,media,said,heard};
    let mut answer=session.client.step(&news,request,closed,seconds,&shown)?;
    // The gateway plans the summary of a long conversation with it.
    if let Some(size)=session.client.size(){answer["usage"]=size}
    if let Some(id)=id{
        session.told=told;
        let stays=if answer["action"]=="answer"{IDLE}else{BUSY};
        let surplus=WAITING.lock().unwrap().put(id,session,Instant::now(),stays);
        drop(surplus);
    }
    Ok(answer)
}
/// One short question with the chosen program and settings, for the window. What it says names the exact problem.
pub fn check(kind:&str,custom:&str,settings:&Value)->Res<Value>{
    const PATIENCE:u64=120;
    let found=cli::locate(kind,custom)?;
    if found["available"]!=true{return Err(found["detail"].as_str().unwrap_or(LAUNCH).into())}
    let start=Instant::now();
    let ask=json!({"messages":[{"role":"user","content":"Do not call a tool. Answer only with the exact text LABRELAY_MODEL_OK."}],
        "shell":false,"live":true,"seconds":PATIENCE});
    let r=complete(kind,custom,settings,&ask,&AtomicBool::new(false),&|_|{})
        .map_err(|e|if e==SLOW{format!("{PATIENCE} 秒内没有收到模型的回答。请检查网络和代理设置，然后再测一次。")}else{e})?;
    if r["action"]!="answer"||r["value"].as_str().unwrap_or("").trim()!="LABRELAY_MODEL_OK"{return Err(INVALID.into())}
    Ok(json!({"ready":true,"provider":kind,"seconds":start.elapsed().as_secs().max(1),"version":found["version"]}))
}


pub(crate) fn link(id:&str)->Res<(String,String,Value)>{
    let a=workspace::assistant(id).ok().flatten().ok_or(UNSET)?;
    Ok((a["kind"].as_str().unwrap_or("").to_string(),a["custom"].as_str().unwrap_or("").to_string(),a["settings"].clone()))
}

// This process belongs to one robot. Validate the secondary CLI with the
// same installation and login checks as the main model. No credentials or
// caller-selected paths ever cross the model boundary.
fn secondary_ready(kind:&str)->bool{
    static STATUS:Mutex<Option<(String,Instant,bool)>>=Mutex::new(None);
    let Ok(mut state)=STATUS.lock()else{return false};
    if let Some((k,last,ok))=&*state
        &&k==kind&&last.elapsed()<Duration::from_secs(if *ok{90}else{20}){return *ok}
    let ok=ready(kind,"").is_ok();
    *state=Some((kind.to_owned(),Instant::now(),ok));
    ok
}

fn coding_route(main:&str,request:&Value)->Res<Option<String>>{
    if request["coder"].is_null(){return Ok(None)}
    let name=request["coder"].as_str().ok_or(INVALID)?;
    if !matches!(name,"codex"|"claude")||request["shell"]!=true||
        ["delegate","computer","host","mcp","instrument","reference"].iter().any(|k|request[*k]==true)||
        request["report"]==true||request["feishu"].as_str().is_some_and(|s|!s.is_empty()){
        return Err(INVALID.into())
    }
    if name!=main&&!secondary_ready(name){return Err("所选的子 agent 现在不可用。请改用另一个，或在运行 LabTwin 的电脑上核对它的安装和登录。".into())}
    Ok(Some(name.to_owned()))
}
fn lease(id:&str)->Res<fs::File>{
    fs::OpenOptions::new().create(true).write(true).read(true).truncate(false)
        .open(workspace::broker_path(id,"model.lock")?).map_err(|_|"无法打开模型连接锁。".to_owned())
}
/// A model host of this robot is alive, connected or still trying.
fn held(id:&str)->bool{
    workspace::broker_path(id,"model.lock").ok().and_then(|p|fs::File::open(p).ok()).is_some_and(|f|f.try_lock().is_err())
}
fn marked(id:&str)->bool{workspace::broker_path(id,"model.ready").is_ok_and(|p|p.is_file())}
pub fn online(id:&str)->bool{held(id)&&marked(id)}
fn concurrency(raw:Option<&str>)->usize{
    raw.and_then(|s|s.trim().parse().ok()).filter(|n|(1..=16).contains(n)).unwrap_or(4)
}
fn read_frame(input:&mut impl BufRead)->Res<Option<Value>>{
    let mut line=Vec::new();
    if input.take(FRAME as u64+1).read_until(b'\n',&mut line).map_err(|_|INVALID)?==0{return Ok(None)}
    if line.len()>FRAME||!line.ends_with(b"\n"){return Err(INVALID.into())}
    serde_json::from_slice(&line).map(Some).map_err(|_|INVALID.into())
}
fn handle_frame(id:&str,request:&Value,closed:&AtomicBool,preview:&dyn Fn(Value))->Res<Value>{
    if request["type"]=="job"{return docker::run_job(id,request,closed,preview)}
    if request["type"]=="compile"{
        let source=request["source"].as_str()
            .filter(|s|!s.trim().is_empty()&&s.len()<=MAX_TEX).ok_or("报告源码为空或过长。")?;
        let pdf=crate::tex::compile(source)?;
        if pdf.len()>MAX_PDF||pdf.is_empty(){return Err("PDF 为空或超过传输上限，请精简报告。".into())}
        return Ok(json!({"ok":true,"pdf":pdf}))
    }
    let (kind,custom,settings)=link(id)?;
    let chosen=coding_route(&kind,request)?;
    let mut turn=request.clone();
    turn["coders"]=json!([]);
    if let Some(agent)=chosen{
        // Dispatch only the selected tool's isolated transcript. Use that
        // CLI's own model preferences, never another vendor's model ID.
        if agent!=kind{return complete(&agent,"",&Value::Null,&turn,closed,preview)}
    }else{
        if request["delegate"]==true||request["computer"]==true{
            let alt=if kind=="codex"{"claude"}else{"codex"};
            turn["coders"]=if secondary_ready(alt){json!(["codex","claude"])}else{json!([kind])};
        }
        let root=workspace::path_for(id)?;
        let open=workspace::machine_enabled(&root);
        turn["sandbox"]=json!(!open);
        if ["computer","host","mcp","instrument"].iter().any(|k|request[*k]==true){
            for k in ["computer","host","mcp"]{if !request[k].is_null(){turn[k]=json!(open&&request[k]==true)}}
            turn["instrument"]=json!(open&&request["instrument"]==true&&docker::machine::prepared(&root));
        }
    }
    // The owner can change the assistant while the robot runs.
    complete(&kind,&custom,&settings,&turn,closed,preview).map(|mut v|{v["side"]=json!(side(&kind));v})
}

// Independent queues for model turns, compilation and Docker calculations.
// The queue lock protects receipt only. No lock is held while a CLI runs.
// The scoped workers die with this connection, before a new one can attach.
fn multiplex(input:&mut impl BufRead,upstream:impl Write+Send,width:usize,
    handle:impl Fn(&Value,&AtomicBool,&dyn Fn(Value))->Res<Value>+Sync)->Res<()>{
    let (tx,rx)=mpsc::sync_channel::<Value>(width);
    let queue=Mutex::new(rx);
    let (compile_tx,compile_rx)=mpsc::sync_channel::<Value>(1);
    let compile_queue=Mutex::new(compile_rx);
    let (job_tx,job_rx)=mpsc::sync_channel::<Value>(4);
    let job_queue=Mutex::new(job_rx);
    let output=Mutex::new(Some(upstream));
    let closed=AtomicBool::new(false);
    let stops=Mutex::new(std::collections::HashMap::<String,std::sync::Arc<AtomicBool>>::new());
    // False: nobody hears the answer any more.
    let answer=|request:Value|->bool{
        let key=request["request_id"].as_str().unwrap_or("");
        let flag=stops.lock().unwrap().get(key).cloned();
        let preview=|mut frame:Value|{
            if request["live"]!=true||closed.load(Ordering::Acquire){return}
            frame["request_id"]=json!(key);
            frame["event"]=json!("preview");
            if let Some(w)=output.lock().unwrap().as_mut(){
                let _=writeln!(w,"{frame}").and_then(|_|w.flush());
            }
        };
        let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||handle(&request,flag.as_deref().unwrap_or(&closed),&preview)))
            .unwrap_or_else(|_|Err(INVALID.into()));
        if flag.is_some(){stops.lock().unwrap().remove(key);}
        let mut reply=match result{
            Ok(v)=>v,
            Err(e) if request["type"]=="job"=>json!({"error":e}),
            Err(e) if request["type"]=="compile"=>json!({"ok":false,"error":e}),
            Err(e)=>json!({"action":"error","code":code(&e),"message":e}),
        };
        reply["request_id"]=request["request_id"].clone();
        let mut line=reply.to_string();
        if line.len()>=REPLY{
            line=json!({"request_id":key,"action":"error","code":"other","ok":false,"error":TOO_LONG,"message":TOO_LONG}).to_string();
        }
        line.push('\n');
        let mut out=output.lock().unwrap();
        let Some(w)=out.as_mut()else{return false};
        let ok=w.write_all(line.as_bytes()).and_then(|_|w.flush()).is_ok();
        if !ok{closed.store(true,Ordering::Release);*out=None}
        ok
    };
    let result=thread::scope(|scope|{
        scope.spawn(||while !closed.load(Ordering::Acquire){
            thread::sleep(Duration::from_millis(250));
            let surplus=WAITING.lock().unwrap().surplus(Instant::now());
            drop(surplus);
        });
        let (closed,answer)=(&closed,&answer);
        for slot in 0..width+5{
            let worker_queue=if slot==width{&compile_queue}else if slot>width{&job_queue}else{&queue};
            scope.spawn(move||loop{
                let next=worker_queue.lock().unwrap().recv();
                let Ok(request)=next else{break};
                if closed.load(Ordering::Acquire)||!answer(request){break}
            });
        }
        let mut told=Vec::<String>::new();
        let result=(||{
            while let Some(request)=read_frame(input)?{
                if request["type"]=="rounds"{
                    let now=request["places"].as_array().into_iter().flatten().filter_map(Value::as_str).map(Into::into).collect::<Vec<String>>();
                    docker::machine::rounds(&told,&now);
                    told=now;
                    continue
                }
                let valid=is_id(&request["request_id"]).is_some();
                if valid&&request["type"]=="cancel"{
                    if let Some(flag)=stops.lock().unwrap().get(request["request_id"].as_str().unwrap()){flag.store(true,Ordering::Release)}
                    continue
                }
                if !valid||!matches!(request["type"].as_str(),Some("completion"|"compile"|"job")){
                    return Err(INVALID.into())
                }
                if request["type"]!="compile"{
                    stops.lock().unwrap().insert(request["request_id"].as_str().unwrap().into(),std::sync::Arc::new(AtomicBool::new(false)));
                }
                // What runs on this PC can take hours and must not hold up the calculations.
                if request["type"]=="job"&&!request["target"].is_null(){scope.spawn(move||answer(request));continue}
                let sender=if request["type"]=="compile"{&compile_tx}else if request["type"]=="job"{&job_tx}else{&tx};
                sender.send(request).map_err(|_|INVALID)?;
            }
            if closed.load(Ordering::Acquire){return Err(INVALID.into())}
            Ok(())
        })();
        closed.store(true,Ordering::Release);
        docker::machine::rounds(&told,&[]);
        for flag in stops.lock().unwrap().values(){flag.store(true,Ordering::Release)}
        drop(tx);
        drop(compile_tx);
        drop(job_tx);
        result
    });
    // The next connection knows none of these conversations.
    let left=std::mem::take(&mut WAITING.lock().unwrap().0);
    drop(left);
    result
}
fn serve(id:&str,child:&mut Child)->Res<()>{
    let mut upstream=child.stdin.take().ok_or(INVALID)?;
    let mut input=BufReader::new(child.stdout.take().ok_or(INVALID)?);
    let greeting=read_frame(&mut input)?.ok_or(INVALID)?;
    if greeting["type"]!="ready"||greeting["version"]!=2{return Err(INVALID.into())}
    let width=concurrency(env::var("LABTWIN_MODEL_CONCURRENCY").ok().as_deref());
    let config=json!({"type":"configure","version":2,"parallelism":width,"side":link(id).map_or(2000,|l|side(&l.0))});
    writeln!(upstream,"{config}").and_then(|_|upstream.flush()).map_err(|_|INVALID)?;
    if read_frame(&mut input)?.ok_or(INVALID)?["type"]!="started"{return Err(INVALID.into())}
    mark(id,true)?;
    multiplex(&mut input,upstream,width,|req,closed,preview|handle_frame(id,req,closed,preview))
}
fn mark(id:&str,on:bool)->Res<()>{
    let p=workspace::broker_path(id,"model.ready")?;
    if on{
        let mut f=fs::File::create_new(p).map_err(|_|"模型标记写入失败。")?;
        f.write_all(b"ready").map_err(|_|INVALID)?;
    }else if p.is_file(){
        fs::remove_file(p).map_err(|_|"模型状态文件被占用。")?;
    }
    Ok(())
}
/// What one round of the model host found.
#[derive(Clone,Copy,PartialEq,Debug)]
pub enum Seen{Served,Refused,NoEngine,Stopped,Missing,Changed}
/// Seconds until the next round, None to end this process. `same` counts equal
/// rounds in a row. `outage` is the time since Docker last failed to answer,
/// unless the robot was connected in between.
fn next_round(seen:Seen,same:usize,outage:Option<u64>)->Option<u64>{
    match seen{
        Seen::Served=>Some(1),
        Seen::Refused|Seen::NoEngine=>Some((1<<same.min(6)>>1).min(20)),
        // Docker brings the containers back itself, but not at once.
        Seen::Stopped if outage.is_some_and(|s|s<180)=>Some(4),
        // Look twice. A file may be locked for a moment, and a container
        // restarted in Docker Desktop is down for a moment.
        Seen::Stopped|Seen::Changed=>(same<2).then_some(3),
        Seen::Missing=>None,
    }
}
fn ours(id:&str)->bool{workspace::verify_runtime(id).is_ok()&&workspace::assistant(id).is_ok_and(|a|a.is_some())}
/// A long pause ends early for a robot that is being removed, because
/// cleanup.rs waits only 12 s for this process.
fn pause(id:&str,seconds:u64){
    let file=|name|workspace::broker_path(id,name).is_ok_and(|p|p.is_file());
    for n in 1..=seconds{
        thread::sleep(Duration::from_secs(1));
        if n%4==0&&(file(".docker-removal.json")||!file("assistant.json")){return}
    }
}
pub fn broker(id:&str)->Res<()>{
    workspace::verify_runtime(id)?;
    link(id)?;
    let guard=lease(id)?;
    // The previous process may still be leaving, and online() takes the lock
    // for an instant.
    let start=Instant::now();
    while guard.try_lock().is_err(){
        if online(id)||start.elapsed()>Duration::from_secs(30){return Ok(())}
        thread::sleep(Duration::from_millis(200));
    }
    if workspace::path_for(id).is_ok_and(|dir|workspace::machine_enabled(&dir)){os::ask_early()}
    let (mut last,mut same,mut down)=(Seen::Served,0,None::<Instant>);
    loop{
        let _=mark(id,false);
        let seen=if !ours(id){Seen::Changed}else{match docker::open_pipe(id){
            Ok(mut child)=>{
                let _=serve(id,&mut child);
                let _=child.kill();
                let _=child.wait();
                // Only a completed handshake leaves the mark.
                let served=marked(id);
                let _=mark(id,false);
                if served{down=None;Seen::Served}else{Seen::Refused}
            }
            Err(seen)=>seen,
        }};
        if seen==Seen::NoEngine{down=Some(Instant::now())}
        same=if seen==last{same+1}else{1};
        last=seen;
        let Some(seconds)=next_round(seen,same,down.map(|t|t.elapsed().as_secs()))else{break};
        pause(id,seconds);
    }
    docker::machine::end_all();
    Ok(())
}
/// Keep the visible program replaceable while a robot is serving. Only the
/// exact bytes of the current executable may be used as the helper.
fn engine_copy()->Res<PathBuf>{
    use sha2::{Digest,Sha256};
    let exe=env::current_exe().map_err(|_|INVALID)?;
    let body=fs::read(exe).map_err(|_|"无法读取程序本体。")?;
    let hash=format!("{:x}",Sha256::digest(&body));
    let dir=crate::data()?.join("engine");
    fs::create_dir_all(&dir).map_err(|_|"无法创建模型进程目录。")?;
    let path=dir.join(format!("LabTwin-{}{}",&hash[..20],env::consts::EXE_SUFFIX));
    if path.ancestors().any(|p|workspace::check_link(p).is_err()){return Err("模型进程目录不允许链接。".into())}
    if !path.exists(){
        let stage=dir.join(format!("stage-{}-{}.tmp",std::process::id(),thread_id_nonce()));
        let mut f=fs::File::create_new(&stage).map_err(|_|"无法准备模型进程。")?;
        f.write_all(&body).and_then(|_|os::runnable(&f)).and_then(|_|f.sync_all()).map_err(|_|"模型进程文件写入失败。")?;
        drop(f);
        if fs::rename(&stage,&path).is_err(){let _=fs::remove_file(&stage);}
    }
    if fs::read(&path).ok().as_deref()!=Some(body.as_slice()){return Err("本机模型进程校验失败，请核对程序来源。".into())}
    tidy(&dir,&path);
    Ok(path)
}
/// Drop the copies other versions left here. One that still serves a robot goes with a later run.
fn tidy(dir:&Path,keep:&Path){
    let digits=|s:&str|!s.is_empty()&&s.bytes().all(|b|b.is_ascii_digit());
    for item in fs::read_dir(dir).into_iter().flatten().flatten(){
        let path=item.path();
        let Some(name)=path.file_name().and_then(|s|s.to_str())else{continue};
        let copy=name.strip_prefix("LabTwin-").and_then(|s|s.strip_suffix(env::consts::EXE_SUFFIX))
            .is_some_and(|h|h.len()==20&&h.bytes().all(|b|matches!(b,b'0'..=b'9'|b'a'..=b'f')));
        let stage=name.strip_prefix("stage-").and_then(|s|s.strip_suffix(".tmp")).and_then(|s|s.split_once('-'))
            .is_some_and(|(pid,time)|digits(pid)&&digits(time))&&
            item.metadata().and_then(|m|m.modified()).is_ok_and(|t|t.elapsed().is_ok_and(|age|age.as_secs()>3600));
        if path!=keep&&(copy||stage)&&item.file_type().is_ok_and(|t|t.is_file())&&!(copy&&os::in_use(&path)){let _=fs::remove_file(&path);}
    }
}
fn thread_id_nonce()->u128{
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
}
pub fn attach(id:&str)->Res<()>{
    link(id)?;
    if online(id){return Ok(())}
    let mut cmd=Command::new(engine_copy()?);
    cmd.args(["--model-host",id]).current_dir(work()?)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child=os::apart(&mut cmd).spawn().map_err(|_|"无法启动本机模型连接。")?;
    // A host that is already alive may sit in its longest pause of 20 s.
    let start=Instant::now();
    while start.elapsed()<Duration::from_secs(40){
        if online(id){return Ok(())}
        if let Ok(Some(status))=child.try_wait() && !status.success(){break}
        thread::sleep(Duration::from_millis(130));
    }
    Err("Docker 已启动，未能连接本机助手。请检查当前实例后续办。".into())
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn an_answer_names_its_files_and_the_message_it_is_for(){
        let full=r#"{"to":4,"files":["plot.png"," ",7],"value":"完成"}"#;
        let done=json!({"action":"answer","value":"完成","say":"","files":["plot.png"],"to":4});
        // Codex keeps to the form. Claude Code can put words around it.
        for text in [full.to_owned(),format!("好了：{{x}} {full} 以上"),full.replacen('{',r#"{"action":"answer","say":"","#,1)]{assert_eq!(content(&text,&json!({})).unwrap(),done,"{text}")}
        // Plain words are for the person, unless nobody has asked the robot. A review has a form of its own.
        let words="是 $\\frac{1}{2}$ 吗？例如 {\"name\":\"x\"}。请告诉我是哪一台激光器。";
        assert_eq!(content(words,&json!({"silent":[]})).unwrap(),json!({"action":"answer","value":words,"say":"","files":[],"to":0}));
        assert!(content(words,&json!({"silent":[2]})).is_err()&&content(words,&json!({"learn":true})).is_err());
        assert_eq!(content(r#"{"to":0,"files":[],"value":{"b":1}}"#,&json!({"learn":true})).unwrap()["value"],r#"{"b":1}"#);
        for bad in ["",r#"{"to":0,"files":[],"value":"断"#]{assert!(content(bad,&json!({})).is_err(),"{bad}")}
        let nothing=r#"{"to":0,"files":[],"value":""}"#;
        assert!(content(nothing,&json!({})).is_err()&&content(nothing,&json!({"silent":[1]})).is_err());
        assert_eq!(content(nothing,&json!({"silent":[0]})).unwrap()["value"],"");
        // Taken back by its author. Words without the form are still for them.
        assert!(content(nothing,&json!({"gone":[0]})).unwrap()["value"]==""&&content(words,&json!({"gone":[0]})).is_ok());
        for (to,n) in [(r#""to":" 12","#,12),(r#""to":-1,"#,0),(r#""to":null,"#,0),("",0)]{
            assert_eq!(content(&format!(r#"{{{to}"files":[],"value":"完成"}}"#),&json!({})).unwrap()["to"],n,"{to}");
        }
        assert_eq!((code(INVALID),code(SLOW),code(GONE),code("别的")),("invalid","slow","gone","other"));
        assert_eq!(code(&cli::failure("You've hit your usage limit")),"quota");
    }
    #[test] fn an_open_program_waits_for_its_own_conversation_only(){
        let start=Instant::now();
        let at=|s:u64|start+Duration::from_secs(s);
        let mut w=Waiting(BTreeMap::new());
        for n in 0..SPARE as u64{assert!(w.put(&format!("talk {n}"),n,at(n),IDLE).is_empty())}
        // Taken out for a step, so neither a second step nor the clean-up can reach it.
        assert_eq!((w.take("talk 0"),w.take("talk 0"),w.take("other")),(Some(0),None,None));
        assert!(w.put("talk 0",0,at(10),IDLE).is_empty());
        // One too many: the one that has waited longest. The same conversation is never open twice.
        assert_eq!(w.put("talk 9",9,at(11),IDLE),[1]);
        assert_eq!(w.put("talk 9",10,at(12),IDLE),[9]);
        assert!(w.surplus(at(2)+IDLE-Duration::from_secs(1)).is_empty());
        assert_eq!(w.surplus(at(3)+IDLE),[2,3]);
        assert_eq!(w.surplus(at(12)+IDLE),[0,10]);
        // One in the middle of its turn stays longer.
        assert!(w.put("talk 1",1,at(20),BUSY).is_empty()&&w.surplus(at(21)+IDLE).is_empty());
        assert_eq!(w.surplus(at(20)+BUSY),[1]);
        assert!(w.0.is_empty());
        // Whatever is wrong with a continuing step, the gateway sends the whole conversation again.
        let id="0123456789abcdef0123456789abcdef";
        for more in [json!({"session":id}),json!({"session":id,"messages":[]}),json!({"session":"x"}),json!({})]{
            let mut request=json!({"continues":true,"messages":[{"role":"user","content":"x"}]});
            for (k,v) in more.as_object().unwrap(){request[k]=v.clone()}
            assert_eq!(complete("codex","",&Value::Null,&request,&AtomicBool::new(false),&|_|{}),Err(GONE.into()));
        }
    }
    /// The PC side with a real client over stdin and stdout, for tests/live_talk.py. It uses the account of that client.
    #[test] #[ignore] fn serve_a_real_client_over_stdio(){
        let kind=env::var("LABTWIN_LIVE_CLIENT").unwrap();
        multiplex(&mut BufReader::new(std::io::stdin()),std::io::stdout(),4,|request,closed,preview|{
            let mut turn=request.clone();
            turn["coders"]=json!([&kind]);
            let settings=env::var("LABTWIN_LIVE_SETTINGS").ok().and_then(|s|serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
            complete(&kind,"",&settings,&turn,closed,preview)
        }).unwrap()
    }
    #[test] fn preferences_exclude_tools_keys_and_commands(){
        let text=r#"model="gpt-test"
service_tier="fast"
env_key="secret"
cli_auth_credentials_store="keyring"
model="--malformed echo"
[projects.example]
model="private""#;
        let list=preferences(text.as_bytes());
        assert_eq!(list.len(),3);
        assert!(!format!("{list:?}").contains("secret"));
        assert_eq!(list[0].1,"gpt-test");
        // The level of the client on this PC, where the window chose none.
        for (quick,level) in [(false,"max"),(true,"low")]{
            let mut cmd=Command::new("codex");
            carry_over(&mut cmd,&b"model='gpt-test'\nmodel_reasoning_effort = \"ultra\""[..],&crate::preferences::chat(&Value::Null,quick));
            assert!(cmd.get_args().any(|a|a.to_string_lossy()==format!("model_reasoning_effort=\"{level}\"")),"{cmd:?}");
        }
    }
    #[test] fn hermes_selects_only_present_coding_tools(){
        for agent in ["claude","codex"]{
            let mut child=json!({"coder":agent,"shell":true});
            assert_eq!(coding_route(agent,&child).unwrap().as_deref(),Some(agent));
            for key in ["computer","host","mcp","instrument","delegate","report","reference"]{
                child[key]=json!(true);
                assert!(coding_route(agent,&child).is_err());
                child[key]=json!(false);
            }
        }
        assert!(coding_route("codex",&json!({"coder":"C:/tool.exe","shell":true})).is_err());
    }

    #[test] fn model_host_outlives_a_docker_outage_but_not_the_robot(){
        use Seen::*;
        // Docker away or a failing handshake: never give up, at most 20 s apart.
        for seen in [NoEngine,Refused]{
            let waits:Vec<_>=(1..500).map(|n|next_round(seen,n,Some(0)).unwrap()).collect();
            assert!(waits.is_sorted()&&waits[0]==1&&waits[498]==20);
        }
        // Docker is back and still shows the containers as stopped.
        for (t,n) in [(0,1),(60,15),(179,45)]{assert!(next_round(Stopped,n,Some(t)).is_some_and(|s|s<=5))}
        assert_eq!(next_round(Stopped,46,Some(180)),None);
        // A normal stop or a new template ends it within the 12 s cleanup.rs allows.
        for seen in [Stopped,Changed]{
            assert_eq!((next_round(seen,1,None),next_round(seen,2,None)),(Some(3),None));
        }
        assert_eq!(next_round(Changed,2,Some(5)),None);
        assert_eq!(next_round(Missing,1,None),None);
        assert_eq!(next_round(Missing,1,Some(5)),None);
        assert_eq!(next_round(Served,9,None),Some(1));
    }
    #[test] fn old_engine_copies_go_unless_they_run(){
        let dir=crate::os::temp().join(format!("labtwin-engine-test-{}-{}",std::process::id(),thread_id_nonce()));
        fs::create_dir(&dir).unwrap();
        let name=|c:char|dir.join(format!("LabTwin-{}{}",c.to_string().repeat(20),env::consts::EXE_SUFFIX));
        for c in ['a','b','c']{os::odd(3,&name(c));}
        let kept=["LabTwin.exe","LabTwin-0123.exe","LabTwin-AAAAAAAAAAAAAAAAAAAA.exe","LabTwin-aaaaaaaaaaaaaaaaaaaa.exe.bak",
            "stage-1-x.tmp","stage-12-34.tmp","notes.txt"];
        for f in kept.iter().chain(&["stage-9-8.tmp"]){fs::write(dir.join(f),"x").unwrap();}
        fs::File::options().write(true).open(dir.join("stage-9-8.tmp")).unwrap()
            .set_modified(std::time::SystemTime::now()-Duration::from_secs(7200)).unwrap();
        fs::create_dir(name('d')).unwrap();
        let mut busy=Command::new(name('b')).args(["-n","60","127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
        tidy(&dir,&name('a'));
        let left=(name('a').is_file(),name('b').is_file(),name('c').exists(),name('d').is_dir());
        let _=busy.kill();let _=busy.wait();
        assert_eq!(left,(true,true,false,true));
        assert!(kept.iter().all(|f|dir.join(f).is_file())&&!dir.join("stage-9-8.tmp").exists());
        // Windows can keep the image open for a moment after the process ended.
        for _ in 0..20{tidy(&dir,&name('a'));if !name('b').exists(){break}thread::sleep(Duration::from_millis(100));}
        assert!(!name('b').exists()&&name('a').is_file());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test] fn worker_count_is_bounded(){
        assert_eq!(concurrency(None),4);
        assert_eq!(concurrency(Some("16")),16);
        for bad in ["0","-1","17","NaN"]{assert_eq!(concurrency(Some(bad)),4)}
    }

    #[test] fn four_workers_reply_out_of_order_with_correlated_errors(){
        // Bidirectional in-memory pipe. Every worker must accept one frame
        // before any is released, then complete in exactly the opposite order.
        struct Input(mpsc::Receiver<Vec<u8>>);
        impl Read for Input{
            fn read(&mut self,dst:&mut [u8])->std::io::Result<usize>{
                let Ok(frame)=self.0.recv_timeout(Duration::from_secs(6))else{return Ok(0)};
                dst[..frame.len()].copy_from_slice(&frame);
                Ok(frame.len())
            }
        }
        struct Output(mpsc::Sender<Value>);
        impl Write for Output{
            fn write(&mut self,buf:&[u8])->std::io::Result<usize>{
                self.0.send(serde_json::from_slice(buf).unwrap()).unwrap();
                Ok(buf.len())
            }
            fn flush(&mut self)->std::io::Result<()>{Ok(())}
        }
        let (requests,read)=mpsc::channel();
        let (written,results)=mpsc::channel();
        let (started,in_flight)=mpsc::channel();
        let (release,wait):(Vec<_>,Vec<_>)=(0..5).map(|_|{
            let (s,r)=mpsc::channel::<()>();
            (s,Mutex::new(r))
        }).unzip();
        let deadline=Duration::from_secs(3);
        let owner=thread::spawn(move||{
            multiplex(&mut BufReader::new(Input(read)),Output(written),4,move|v,_,_|{
                let n=v["n"].as_u64().unwrap() as usize;
                started.send(n).unwrap();
                wait[n].lock().unwrap().recv_timeout(deadline).unwrap();
                if n==1{return Err("only one failed".into())}
                Ok(json!({"action":"answer","value":n.to_string()}))
            })
        });
        // Which conversations are in a round is said without a question, and needs no answer.
        for places in [json!(["round-1","round-2"]),json!(["round-2"])]{
            requests.send(format!("{}\n",json!({"type":"rounds","places":places})).into_bytes()).unwrap();
        }
        for n in 0..5{
            let kind=if n==4{"compile"}else{"completion"};
            let req=json!({"type":kind,"n":n,"request_id":format!("{n:032x}")});
            requests.send(format!("{req}\n").into_bytes()).unwrap();
        }
        let mut ids=(0..5).map(|_|in_flight.recv_timeout(deadline).unwrap()).collect::<Vec<_>>();
        ids.sort();
        assert_eq!(ids,[0,1,2,3,4]);
        let at_work=docker::machine::at_work;
        assert!(!at_work("round-1")&&at_work("round-2"));
        for n in (0..5).rev(){
            release[n].send(()).unwrap();
            let row=results.recv_timeout(deadline).unwrap();
            assert_eq!(row["request_id"],format!("{n:032x}"));
            if n==1{assert_eq!(row["action"],"error")}else{assert_eq!(row["value"],n.to_string())}
        }
        drop(requests);
        owner.join().unwrap().unwrap();
        assert!(!at_work("round-2"));  // The robot is gone.
    }
}

/// Reattach only to a service already started by its owner. No installation,
/// login, network model request or container start is triggered here.
/// Repeats while the window is open. A look only reads small files. Docker is
/// asked about a robot without a live model host, which starts a process, so
/// at most once a minute.
pub fn restore(){
    thread::spawn(||{
        let mut asked=BTreeMap::<String,Instant>::new();
        loop{
            let items=workspace::handle("list",&json!({})).unwrap_or_default();
            for item in items.as_array().into_iter().flatten(){
                if item["runtimeCurrent"]!=true||item["appReady"]!=true||!item["selectedClient"].is_string(){continue}
                if let Some(id)=item["id"].as_str() && !held(id) && asked.get(id).is_none_or(|t|t.elapsed()>=Duration::from_secs(60)){
                    asked.insert(id.to_owned(),Instant::now());
                    if docker::serving(id){let _=attach(id);}
                }
            }
            thread::sleep(Duration::from_secs(15));
        }
    });
}
