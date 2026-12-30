//! The answers of the model. The Claude Code in a desk asks for them as from the Messages API. They come from the Codex or the Claude Code
//! that is installed and signed in on this PC. It stays open as a conversation of its own, with the instructions and the tools of the desk
//! and nothing else, and its next message answers the next request. So only what is new goes to it, and the model service still has
//! everything before it in its cache.
use crate::{brains,cli,clients::{self,INVALID,LAUNCH},jobs::Held,materials,preferences};
use serde_json::{json,Map,Value};
use std::{borrow::Cow,collections::{BTreeMap,VecDeque},env,fs,hash::{DefaultHasher,Hash,Hasher},io::{BufRead,BufReader,Read,Write},
    process::{Command,Stdio},sync::{Mutex,Once,atomic::{AtomicBool,AtomicU64,Ordering},mpsc},thread,time::{Duration,Instant}};
type Res<T>=Result<T,String>;
const OLD_CODEX:&str="Codex 版本过旧。请在运行 LabTwin 的电脑上更新到 0.179.0 或更新版本。";
const STOPPED:&str="本轮生成已停止。";
/// For the model, in the place of what its program does not take.
const DEAF:&str="（当前的 Claude 助手听不了语音）";
const BLIND:&str="(A PDF is here, which this model cannot open directly. Get its text, or its pages as pictures, with a command.)";
/// So long a program may take for what does not need the model.
const ACCEPT:Duration=Duration::from_secs(60);
/// Without a connection Claude Code gives up after about so long. Codex never does. Then whoever has asked decides how it goes on.
const RETRIES:Duration=Duration::from_secs(if cfg!(test){1}else{180});
/// When the connection breaks right behind a call, Codex first waits for the result and says nothing.
const QUIET:Duration=Duration::from_secs(if cfg!(test){1}else{5});
/// The program of a sub-agent ends when it was not needed for so long.
const IDLE:Duration=Duration::from_secs(300);

/// The parts of a message, of a result or of the instructions. A plain text is one part.
fn parts(content:&Value)->Vec<Cow<'_,Value>>{
    match content{
        Value::Array(all)=>all.iter().map(Cow::Borrowed).collect(),
        Value::String(text)=>vec![Cow::Owned(json!({"type":"text","text":text}))],
        _=>vec![]
    }
}
fn text(part:&Value)->&str{part["text"].as_str().unwrap_or("")}

/// One part of the conversation, who it is from, and by what it is recognized in the next request.
struct Said<'a>{who:&'a str,what:Cow<'a,Value>,mark:u64}
fn written(text:&str)->u64{mark("assistant",&json!({"type":"text","text":text}))}
/// The desk sends the same conversation every time. But the places for the cache move, and a text gets an end of line when another one follows.
fn mark(who:&str,what:&Value)->u64{
    let mut hash=DefaultHasher::new();
    match what["type"].as_str(){
        Some("text")=>(who,text(what).trim_end()).hash(&mut hash),
        Some("tool_use")=>what["id"].as_str().hash(&mut hash),
        _=>(who,what["tool_use_id"].as_str(),what["content"].to_string(),what["source"].to_string(),what["is_error"]==true).hash(&mut hash)
    }
    hash.finish()
}
/// The conversation of a request, without what the model has only thought.
fn conversation(request:&Value)->Vec<Said<'_>>{
    request["messages"].as_array().into_iter().flatten().flat_map(|m|{
        let who=m["role"].as_str().unwrap_or("user");
        parts(&m["content"]).into_iter()
            .filter(|p|!matches!(p["type"].as_str(),Some("thinking"|"redacted_thinking"))&&(p["type"]!="text"||!text(p).trim().is_empty()))
            .map(move|what|Said{who,mark:mark(who,&what),what})
    }).collect()
}

/// For Claude Code. What the desk itself has to say is a note among the words of the person, as Claude Code writes it too.
fn to_claude(said:&Said)->Value{
    let mut part=said.what.clone().into_owned();
    if let Some(p)=part.as_object_mut(){p.remove("cache_control");}
    if said.who=="system"{part["text"]=json!(format!("<system-reminder>\n{}\n</system-reminder>",text(&said.what)))}
    if part["type"]=="audio"{json!({"type":"text","text":DEAF})}else{part}
}
/// The same as part of a result. It takes a PDF only beside it.
fn to_claude_tool(part:&Value)->Option<Value>{
    match part["type"].as_str(){
        Some("text")=>Some(json!({"type":"text","text":text(part)})),
        Some("image")=>Some(json!({"type":"image","data":part["source"]["data"],"mimeType":part["source"]["media_type"]})),
        _=>None
    }
}
/// For Codex, which spells the parts in two ways: in its history, and in the answer to a call (`live`).
fn to_codex(part:&Value,live:bool)->Value{
    let [words,picture,at,sound,from]=if live{["inputText","inputImage","imageUrl","inputAudio","audioUrl"]}else{["input_text","input_image","image_url","input_audio","audio_url"]};
    let source=&part["source"];
    let data=format!("data:{};base64,{}",source["media_type"].as_str().unwrap_or(""),source["data"].as_str().unwrap_or(""));
    match part["type"].as_str(){
        Some("image")=>json!({"type":picture,at:data}),
        Some("audio")=>json!({"type":sound,from:data}),
        Some("text")=>json!({"type":words,"text":text(part)}),
        Some("document")=>json!({"type":words,"text":BLIND}),
        _=>json!({"type":words,"text":part.to_string()})
    }
}
/// Codex keeps the names that begin with mcp__ for servers of its own. No tool of a desk begins like the other form.
fn for_codex(name:&Value)->String{let name=name.as_str().unwrap_or("");name.strip_prefix("mcp__").map_or(name.into(),|rest|format!("mcp-{rest}"))}
fn for_desk(name:&Value)->String{let name=name.as_str().unwrap_or("");name.strip_prefix("mcp-").map_or(name.into(),|rest|format!("mcp__{rest}"))}
/// What was said, as Codex keeps it itself.
fn items(said:&[&Said])->Vec<Value>{
    let mut all:Vec<Value>=vec![];
    for s in said{
        let v=&s.what;
        match v["type"].as_str(){
            Some("tool_use")=>all.push(json!({"type":"function_call","name":for_codex(&v["name"]),"arguments":v["input"].to_string(),"call_id":v["id"]})),
            Some("tool_result")=>{
                let mut output:Vec<_>=parts(&v["content"]).iter().map(|p|to_codex(p,false)).collect();
                let plain=output.len()==1&&output[0]["type"]=="input_text";
                all.push(json!({"type":"function_call_output","call_id":v["tool_use_id"],"output":if plain{output[0]["text"].take()}else{json!(output)}}))
            }
            _=>{
                let role=match s.who{"assistant"=>"assistant","system"=>"developer",_=>"user"};
                let part=if role=="assistant"{json!({"type":"output_text","text":text(v)})}else{to_codex(v,false)};
                match all.last_mut().filter(|m|m["role"]==role).and_then(|m|m["content"].as_array_mut()){
                    Some(before)=>before.push(part),
                    None=>all.push(json!({"type":"message","role":role,"content":[part]}))
                }
            }
        }
    }
    all
}

/// The newest models of Codex make one call in a reply, so this one holds several. The desk gets them as calls of one message, like those of
/// Claude, and carries them out together.
/// Its fields are named as in every call: with `tool` for the name, the model mostly wrote `name` all the same.
const SEVERAL:&str="several_calls";
fn several()->Value{
    json!({"type":"function","name":SEVERAL,"description":"Makes several calls of your other tools in one reply, also of the same tool. All their results come back together. Every reply takes seconds, so put into one whatever does not have to wait for the result of another.",
        "inputSchema":{"type":"object","properties":{"calls":{"type":"array","items":{"type":"object","properties":{"name":{"type":"string","description":"The name of the tool"},"arguments":{"type":"object","description":"What it takes"}},"required":["name","arguments"]}}},"required":["calls"],"additionalProperties":false}})
}
/// The calls that one call of Codex stands for: id, number among several, name, arguments.
fn calls(id:&Value,name:&Value,input:&Value)->Vec<(String,usize,String,Value)>{
    let id=id.as_str().unwrap_or("");
    if name!=SEVERAL{return vec![(id.into(),0,for_desk(name),input.clone())]}
    // What is meant as a list or an object comes as a text now and then.
    let meant=|v:&Value|v.as_str().and_then(|s|serde_json::from_str(s).ok()).unwrap_or_else(||v.clone());
    meant(&input["calls"]).as_array().into_iter().flatten().enumerate()
        .map(|(n,c)|(format!("{id}-{}",n+1),n+1,for_desk(&c["name"]),meant(&c["arguments"]))).collect()
}

/// The message for the desk, in the events of the Messages API. After a break the program can need several of its own for it.
struct Message<'a>{
    emit:&'a(dyn Fn(Value)+Sync),model:&'a Value,id:Value,begun:bool,block:usize,
    /// The kind of the block that is open, and the last text. `loose`: the program has not said yet that this text is complete.
    open:String,text:String,loose:bool,
    /// What the desk will send back of it.
    marks:Vec<u64>,
    calls:Vec<String>,stop:Value,usage:Map<String,Value>,
}
impl<'a> Message<'a>{
    fn new(emit:&'a(dyn Fn(Value)+Sync),model:&'a Value)->Self{
        let time=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let mut new=Self{emit,model,id:json!(format!("msg_{time:x}")),begun:false,block:0,open:String::new(),text:String::new(),loose:false,marks:vec![],calls:vec![],stop:Value::Null,usage:Map::new()};
        new.asked(&Value::Null);
        new
    }
    fn event(&mut self,event:Value){
        // Not before there is something: an error can still be the whole answer.
        if !std::mem::replace(&mut self.begun,true){
            self.event(json!({"type":"message_start","message":{"id":self.id,"type":"message","role":"assistant","model":self.model,"content":[],
                "stop_reason":null,"stop_sequence":null,"usage":self.usage}}))
        }
        (self.emit)(json!({"pc":"event","event":event}))
    }
    /// The program has asked its service. The counts are for this request alone: it has read everything before it.
    fn asked(&mut self,usage:&Value){
        (self.stop,self.usage)=(Value::Null,Map::from_iter(["input_tokens","output_tokens"].map(|k|(k.to_owned(),json!(0)))));
        self.count(usage)
    }
    /// The counts of one request only grow. A service may name the input only at the end.
    fn count(&mut self,usage:&Value){
        for (k,v) in usage.as_object().into_iter().flatten(){
            if v.as_u64()>self.usage.get(k).and_then(Value::as_u64){self.usage.insert(k.clone(),v.clone());}
        }
    }
    /// Thoughts stay on this PC, where the program keeps them. A call goes out when it is complete.
    fn shown(&self)->bool{!matches!(self.open.as_str(),""|"thinking"|"redacted_thinking"|"tool_use")}
    fn open(&mut self,block:&Value){
        self.open=block["type"].as_str().unwrap_or("").into();
        if self.open=="text"{self.text.clear()}
        if self.shown(){self.event(json!({"type":"content_block_start","index":self.block,"content_block":block}))}
    }
    fn delta(&mut self,delta:&Value){
        if !self.shown(){return}
        if delta["type"]=="text_delta"{self.text.push_str(text(delta));self.loose=!self.text.is_empty()}
        self.event(json!({"type":"content_block_delta","index":self.block,"delta":delta}))
    }
    fn close(&mut self){
        if self.shown(){self.event(json!({"type":"content_block_stop","index":self.block}));self.block+=1}
        self.open.clear()
    }
    fn write(&mut self,words:&str){
        if words.is_empty(){return}
        if self.open!="text"{self.open(&json!({"type":"text","text":""}))}
        self.delta(&json!({"type":"text_delta","text":words}))
    }
    /// The program has the whole text. One that did not come in pieces comes now.
    fn complete(&mut self,whole:&str){
        if !self.loose{self.write(whole)}
        if std::mem::replace(&mut self.loose,false)&&!self.text.trim().is_empty(){self.marks.push(written(&self.text))}
    }
    fn call(&mut self,id:&str,name:&str,input:&Value){
        for event in [json!({"type":"content_block_start","index":self.block,"content_block":{"type":"tool_use","id":id,"name":name,"input":{}}}),
            json!({"type":"content_block_delta","index":self.block,"delta":{"type":"input_json_delta","partial_json":input.to_string()}}),
            json!({"type":"content_block_stop","index":self.block})]{self.event(event)}
        self.block+=1;
        self.calls.push(id.into());
        self.marks.push(mark("assistant",&json!({"type":"tool_use","id":id})))
    }
    fn end(&mut self){
        self.close();
        let why=if !self.calls.is_empty(){json!("tool_use")}else if self.stop.is_null(){json!("end_turn")}else{self.stop.clone()};
        self.event(json!({"type":"message_delta","delta":{"stop_reason":why,"stop_sequence":null},"usage":self.usage}));
        self.event(json!({"type":"message_stop"}))
    }
}

/// When Codex has found no way for WebSocket. The next programs do not try for an hour: a network that was only away looks the same.
static BLOCKED:Mutex<Option<Instant>>=Mutex::new(None);
/// What a program is opened with, and the conversation. `settings` also says which program it is (`source`, `custom`).
struct Ask<'a>{codex:bool,settings:Value,system:String,tools:Vec<Value>,search:Option<Value>,said:Vec<Said<'a>>}
impl<'a> Ask<'a>{
    fn new(settings:&Value,request:&'a Value,quick:bool)->Res<Self>{
        // Claude Code first says what it is itself, in parts of their own. The one of this PC does that too, and for Codex it is not true.
        let mut system=parts(&request["system"]);
        system.retain(|p|!text(p).starts_with("x-anthropic-billing-header"));
        if system.len()>1{system.remove(0);}
        let system=system.iter().map(|p|text(p)).collect::<Vec<_>>().join("\n\n");
        let (tools,search):(Vec<_>,Vec<_>)=request["tools"].as_array().into_iter().flatten().cloned().partition(|t|t["input_schema"].is_object());
        let said=conversation(request);
        if said.last().is_none_or(|s|s.who=="assistant"){return Err(cli::sentence("request").into())}
        let named=request["output_config"]["effort"].as_str().filter(|_|quick);  // Claude Code says how deep a question of its own is to be thought about.
        Ok(Self{codex:settings["source"]=="codex",settings:preferences::chat(settings,quick,named),system,tools,search:search.into_iter().next(),said})
    }
    /// A program with other instructions, tools or settings is another one.
    fn with(&self)->u64{
        let mut hash=DefaultHasher::new();
        (self.settings.to_string(),&self.system,json!(self.tools).to_string()).hash(&mut hash);
        hash.finish()
    }
    fn command(&self)->Res<Command>{
        // The window names the exact problem of a program. This goes to the chat.
        let mut cmd=cli::selected(if self.codex{"codex"}else{"claude"},self.settings["custom"].as_str().unwrap_or(""))
            .map_err(|e|if e==cli::OLD_CLAUDE{e}else{LAUNCH.into()})?;
        cmd.current_dir(clients::work()?);
        if self.codex{self.codex(&mut cmd)}else{self.claude(&mut cmd)}
        Ok(cmd)
    }
    fn claude(&self,cmd:&mut Command){
        cmd.args(["-p","--input-format","stream-json","--output-format","stream-json","--include-partial-messages","--verbose","--replay-user-messages",
            "--no-session-persistence","--restricted","--strict-mcp-config","--tools","","--disable-slash-commands",
            "--mcp-config",r#"{"mcpServers":{"desk":{"type":"sdk","name":"desk"}}}"#,"--allowedTools","mcp__desk"])
            // The tools are those of the desk, with their names and descriptions. It has cut what is too long, and a step there can take hours.
            .envs([("CLAUDE_AGENT_SDK_MCP_NO_PREFIX","1"),("CLAUDE_CODE_MAX_MCP_DESCRIPTION_LENGTH","1000000"),("ENABLE_TOOL_SEARCH","false"),("MAX_MCP_OUTPUT_TOKENS","400000"),
                ("MCP_TOOL_TIMEOUT","100000000"),("CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT","0"),("CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS","0")])
            // Nothing of this PC, and nothing that the desk says itself.
            .envs(["CLAUDE_CODE_DISABLE_CLAUDE_MDS","CLAUDE_CODE_DISABLE_ENVIRONMENT_INFO","CLAUDE_CODE_DISABLE_CURRENT_DATE","CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS","CLAUDE_CODE_DISABLE_TERMINAL_TITLE"].map(|k|(k,"1")))
            // The desk makes the summary when it is time. A reply that comes in one piece has no end that could be seen.
            .envs(["DISABLE_AUTO_COMPACT","CLAUDE_CODE_DISABLE_NONSTREAMING_FALLBACK"].map(|k|(k,"1")));
        // The search is a tool of the service itself.
        if let Some(search)=&self.search{cmd.env("CLAUDE_CODE_EXTRA_BODY",json!({"tools":[search]}).to_string());}
        let mut prefs=self.settings.clone();
        let mut own=json!({"attribution":{"commit":"","pr":""}});
        if let Some(speed)=prefs["speed"].take().as_str().filter(|s|!s.is_empty()){own["fastMode"]=json!(speed=="fast")}
        cmd.arg("--settings").arg(own.to_string());
        preferences::command(cmd,"claude",&prefs,false);
    }
    fn codex(&self,cmd:&mut Command){
        if self.search.is_some(){
            // A thread that is kept apart has no search of its own. So this is a run without the owner's settings and servers, for one question.
            cmd.args(["exec","--json","--ignore-user-config","--ephemeral","--skip-git-repo-check","-c",r#"web_search="live""#,
                // The model still has a tool that opens files, and what that refuses tells about them. Here it reaches none.
                "-c",r#"default_permissions="search""#,"-c",r#"permissions.search.filesystem={":root"="none"}"#]);
            let mut prefs=self.settings.clone();
            prefs["model"]=json!(chosen(&prefs));
            preferences::command(cmd,"codex",&prefs,false)
        }else{cmd.args(["app-server","--stdio"]);}
        for feature in ["shell_tool","view_image","image_generation","plugins","apps","hooks","memories","multi_agent","multi_agent_v2"]{cmd.args(["--disable",feature]);}
        // Otherwise it leaves out the middle of a long result and tells nobody. And it makes no summary while there is room: the desk does that.
        for config in ["project_doc_max_bytes=0","skills.include_instructions=false","skills.bundled.enabled=false","tool_output_token_limit=1000000",
            "model_auto_compact_token_limit=100000000",r#"model_auto_compact_token_limit_scope="body_after_prefix""#]{cmd.args(["-c",config]);}
        // An address of the owner's own stays in the program, and the key off the command line.
        if let Ok(url)=env::var("OPENAI_BASE_URL")&&env::var_os("CODEX_API_KEY").is_some()&&
            ["https://","http://127.0.0.1:","http://localhost:"].iter().any(|s|url.starts_with(s))&&!url.contains(['@','?','#','\r','\n','"','\\']){
            cmd.args(["-c",r#"model_provider="labrelay""#,"-c"]).arg(format!(
                "model_providers.labrelay={{name=\"Local Codex\",base_url={},wire_api=\"responses\",env_key=\"CODEX_API_KEY\"}}",json!(url)));
            if let Ok(m)=env::var("OPENAI_MODEL")&&!m.is_empty(){cmd.arg("-c").arg(format!("model={}",json!(m)));}
        }else{
            // The account and the address of Codex itself. Over WebSocket a step is a second faster, because only what is new goes out.
            // Where a network holds it back, Codex takes the other way after seven attempts. With its own limit that took more than 100 seconds.
            let socket=BLOCKED.lock().unwrap().is_none_or(|at|at.elapsed()>=Duration::from_secs(3600));
            cmd.args(["-c",r#"model_provider="labrelay-openai""#,"-c"]).arg(format!(r#"model_providers.labrelay-openai={{name="OpenAI",
                requires_openai_auth=true,wire_api="responses",supports_websockets={socket},websocket_connect_timeout_ms=3000}}"#));
        }
    }
}

/// Claude Code has taken in the words with this number. It also repeats them, but not when there is a result among them.
fn taken(msg:&Value,number:&str)->bool{msg["uuid"]==number||msg["command_uuid"]==number&&msg["state"]=="started"}
/// How the next message of the model has ended. `Broken`: the connection broke within a text that the desk has seen already. The program begins it again.
enum End{Done,Stopped,Broken}
/// A program with its conversation.
struct Program{
    codex:bool,tools:Vec<Value>,held:Option<Held>,to:Box<dyn Write+Send>,from:mpsc::Receiver<Value>,errors:Option<thread::JoinHandle<Vec<u8>>>,
    /// What has come while something else was waited for.
    early:VecDeque<Value>,
    /// The number of the last line to it, its thread and turn, and whether a turn is running.
    sent:u64,thread:String,turn:String,running:bool,
    /// How much it thinks, where the settings of this PC and not those of the robot say it.
    effort:String,
    /// The calls of the model and where their results go. None: it has the result. `open`: those of its last message.
    calls:BTreeMap<String,Option<Value>>,open:Vec<String>,
    /// The words that Claude Code has not taken in yet. What it prints before that belongs to the turn before.
    unread:Option<String>,
    /// It is at the next message already.
    at_work:bool,
    /// The text that it was writing when it was stopped, if it has kept it, and the remark of Claude Code behind it.
    cut:Option<(String,u64)>,
    way:cli::Way,
}
impl Program{
    fn start(ask:&Ask)->Res<Self>{
        let mut held=Held::of(ask.command()?.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_|LAUNCH)?)?;
        let to=held.child.stdin.take().ok_or(INVALID)?;
        let output=held.child.stdout.take().ok_or(INVALID)?;
        let mut trouble=held.child.stderr.take().ok_or(INVALID)?;
        // Without a limit: a program that cannot go on writing would not read either.
        let (tx,from)=mpsc::channel();
        thread::spawn(move||for line in BufReader::new(output).split(b'\n').map_while(Result::ok){
            if let Ok(msg)=serde_json::from_slice(&line)&&tx.send(msg).is_err(){break}
        });
        let errors=thread::spawn(move||{
            let mut first=vec![];
            let _=trouble.by_ref().take(100_000).read_to_end(&mut first);
            let _=std::io::copy(&mut trouble,&mut std::io::sink());
            first
        });
        let mut new=Self{held:Some(held),errors:Some(errors),..Self::over(ask.codex,Box::new(to),from)};
        if let Err(e)=new.open(ask){return Err(new.why(e))}
        Ok(new)
    }
    fn over(codex:bool,to:Box<dyn Write+Send>,from:mpsc::Receiver<Value>)->Self{
        Self{codex,tools:vec![],held:None,to,from,errors:None,early:VecDeque::new(),sent:0,thread:String::new(),turn:String::new(),running:false,effort:String::new(),
            calls:BTreeMap::new(),open:vec![],unread:None,at_work:false,cut:None,way:cli::Way::default()}
    }
    fn open(&mut self,ask:&Ask)->Res<()>{
        let describe=|t:&Value|json!({"name":t["name"],"description":t["description"],"inputSchema":t["input_schema"]});
        self.tools=ask.tools.iter().map(describe).collect();
        if !self.codex{
            for t in &mut self.tools{
                // It would put a longer result into a file that the model cannot open, and carry out one call after the other.
                t["_meta"]=json!({"anthropic/maxResultSizeChars":500_000});
                t["annotations"]=json!({"readOnlyHint":true});
            }
            return self.send(&json!({"type":"control_request","request_id":"open","request":{"subtype":"initialize","systemPrompt":ask.system,"sdkMcpServers":["desk"]}}))
        }
        if ask.search.is_some(){
            // The question is all that it reads.
            let words=std::iter::once(ask.system.as_str()).chain(ask.said.iter().map(|s|text(&s.what))).collect::<Vec<_>>().join("\n\n");
            self.to.write_all(words.as_bytes()).map_err(|_|INVALID)?;
            (self.to,self.at_work)=(Box::new(std::io::sink()),true);
            return Ok(())
        }
        for t in &mut self.tools{(t["type"],t["name"])=(json!("function"),json!(for_codex(&t["name"])))}
        if self.tools.len()>1{self.tools.push(several())}
        self.ask("initialize",json!({"clientInfo":{"name":"labrelay","title":"LabTwin","version":env!("CARGO_PKG_VERSION")},
            "capabilities":{"experimentalApi":true,"requestAttestation":false}}))?;
        self.send(&json!({"method":"initialized","params":{}}))?;
        let mut params=json!({"cwd":clients::work()?,"ephemeral":true,"approvalPolicy":"never","sandbox":"read-only","environments":[],
            "dynamicTools":self.tools,"isolatedDynamicTools":true,"experimentalRawEvents":true,"baseInstructions":ask.system,"developerInstructions":"",
            "config":{"web_search":"disabled"}});
        if let Some(most)=codex_model(&ask.settings).and_then(|m|m["max_context_window"].as_u64()){params["config"]["model_context_window"]=json!(most)}
        let mut prefs=ask.settings.clone();
        prefs["access"]=Value::Null;
        preferences::codex(&mut params,&prefs);
        let opened=self.ask("thread/start",params)?;
        // Before 0.179.0 every thread had the owner's own instructions and private tools.
        if opened["isolatedDynamicTools"]!=true{return Err(OLD_CODEX.into())}
        self.thread=opened["thread"]["id"].as_str().ok_or(INVALID)?.into();
        self.effort=preferences::alone(opened["reasoningEffort"].as_str().unwrap_or(""),ask.settings["quick"]==true,ask.settings["named"].as_str()).into();
        Ok(())
    }
    /// One message, one line, one write.
    fn send(&mut self,line:&Value)->Res<()>{
        self.to.write_all(format!("{line}\n").as_bytes()).and_then(|_|self.to.flush()).map_err(|_|INVALID.into())
    }
    /// A request to Codex, and its answer.
    fn ask(&mut self,method:&str,params:Value)->Res<Value>{
        self.sent+=1;
        let id=self.sent;
        self.send(&json!({"id":id,"method":method,"params":params}))?;
        let mut answer=self.until(|_,m|m["id"]==id&&m["method"].is_null())?;
        let error=&answer["error"];
        if error.is_null(){return Ok(answer["result"].take())}
        // What it does not take as it is, it does not take the next time either.
        Err(if matches!(error["code"].as_i64(),Some(-32600|-32602)){cli::sentence("request").into()}else{cli::failure(&error.to_string())})
    }
    /// Words for Claude Code. It names their number as soon as it has taken them in.
    fn say(&mut self,content:Vec<Value>,how:Value)->Res<()>{
        self.sent+=1;
        let number=format!("00000000-0000-4000-8000-{:012x}",self.sent);
        let mut line=json!({"type":"user","uuid":number,"message":{"role":"user","content":content},"parent_tool_use_id":null,"session_id":"labtwin"});
        for (k,v) in how.as_object().into_iter().flatten(){line[k]=v.clone()}
        self.unread=Some(number);
        self.send(&line)
    }
    /// A result for Claude Code, for which we are the server of the tools. `to` holds its request and the number of the message in it.
    fn reply(&mut self,to:&Value,result:Value)->Res<()>{
        self.send(&json!({"type":"control_response","response":{"subtype":"success","request_id":to[0],"response":{"mcp_response":{"jsonrpc":"2.0","id":to[1],"result":result}}}}))
    }

    /// The next line of the program, after it has got what it asks us for. None: nothing for the moment.
    fn hear(&mut self)->Res<Option<Value>>{
        if let Some(msg)=self.early.pop_front(){return Ok(Some(msg))}
        let msg=match self.from.recv_timeout(Duration::from_millis(20)){
            Ok(v)=>v,Err(mpsc::RecvTimeoutError::Timeout)=>return Ok(None),Err(_)=>return Err(INVALID.into())
        };
        let ours=if self.codex{self.serve_codex(&msg)?}else{self.serve_claude(&msg)?};
        Ok((!ours).then_some(msg))
    }
    /// Goes on until it is so, and keeps what comes before that.
    fn until(&mut self,so:impl Fn(&Self,&Value)->bool)->Res<Value>{
        let (start,mut before)=(Instant::now(),VecDeque::new());
        let last=loop{
            if so(self,&Value::Null){break Value::Null}
            match self.hear()?{
                Some(msg) if so(self,&msg)=>break msg,
                Some(msg)=>before.push_back(msg),
                None if start.elapsed()>ACCEPT=>return Err(cli::sentence("timeout").into()),
                None=>()
            }
        };
        before.append(&mut self.early);
        self.early=before;
        Ok(last)
    }
    fn serve_claude(&mut self,msg:&Value)->Res<bool>{
        match msg["type"].as_str(){
            Some("control_request")=>(),
            Some("result")=>{self.running=false;return Ok(false)}
            Some("command_lifecycle")=>{self.running|=msg["state"]=="started";return Ok(false)}
            Some("user")=>{
                self.running|=msg["isReplay"]==true;
                // Also what it answers by itself, for example to a tool that is not there.
                for p in parts(&msg["message"]["content"]){if let Some(id)=p["tool_use_id"].as_str(){self.calls.insert(id.into(),None);}}
                return Ok(false)
            }
            _=>return Ok(false)
        }
        let (request,m)=(&msg["request"],&msg["request"]["message"]);
        let to=json!([msg["request_id"],m["id"]]);
        if request["subtype"]!="mcp_message"{
            self.send(&json!({"type":"control_response","response":{"subtype":"error","request_id":to[0],"error":"Not available"}}))?;
            return Ok(true)
        }
        match m["method"].as_str(){
            Some("tools/call")=>{self.calls.insert(m["params"]["_meta"]["claudecode/toolUseId"].as_str().unwrap_or("").into(),Some(to));}
            Some("tools/list")=>self.reply(&to,json!({"tools":self.tools}))?,
            Some("initialize")=>self.reply(&to,json!({"protocolVersion":m["params"]["protocolVersion"],"capabilities":{"tools":{}},
                "serverInfo":{"name":"desk","version":env!("CARGO_PKG_VERSION")}}))?,
            _=>self.reply(&to,json!({}))?
        }
        Ok(true)
    }
    fn serve_codex(&mut self,msg:&Value)->Res<bool>{
        let p=&msg["params"];
        match msg["method"].as_str(){
            Some("item/tool/call")=>{
                let all=calls(&p["callId"],&p["tool"],&p["arguments"]);
                if all.is_empty(){self.send(&json!({"id":msg["id"],"result":{"contentItems":[{"type":"inputText","text":"calls has to be a list of {name, arguments}, with at least one."}],"success":false}}))?}
                for (id,n,..) in all{self.calls.insert(id,Some(json!([msg["id"],n])));}
                return Ok(true)
            }
            // No local tools, approvals, permissions or external inputs.
            Some(_) if !msg["id"].is_null()=>{self.send(&json!({"id":msg["id"],"error":{"code":-32601,"message":"Not available"}}))?;return Ok(true)}
            Some("turn/completed")=>self.running=false,
            Some("warning") if p["message"].as_str().is_some_and(|m|m.starts_with("Falling back from WebSockets"))=>*BLOCKED.lock().unwrap()=Some(Instant::now()),
            Some("rawResponseItem/completed") if p["item"]["type"]=="function_call_output"=>{self.calls.insert(p["item"]["call_id"].as_str().unwrap_or("").into(),None);}
            _=>()
        }
        Ok(false)
    }

    fn lives(&mut self)->bool{self.held.as_mut().is_none_or(|h|matches!(h.child.try_wait(),Ok(None)))}
    /// How much of the conversation it has already, if this one goes on where its own ends. What asks for a summary leaves out the last
    /// messages, which the desk keeps as they are. That the program has them does no harm, and it need not read everything again.
    fn knows(&self,known:&[u64],said:&[Said],summary:bool)->Option<usize>{
        let mut n=known.iter().zip(said).take_while(|(k,s)|**k==s.mark).count();
        if n<known.len(){return (summary&&n>0&&!self.at_work&&n+1==said.len()).then_some(n)}
        if self.at_work{return (n==said.len()).then_some(n)}
        if let Some((written,remark))=&self.cut{
            if said.get(n).is_some_and(|s|s.who=="assistant"&&written.starts_with(text(&s.what).trim_end())){n+=1}
            if said.get(n).is_some_and(|s|s.mark==*remark){n+=1}
        }
        (n<said.len()).then_some(n)
    }
    /// Tells the model what is new. Its next message answers that.
    fn give(&mut self,news:&[Said])->Res<()>{
        if std::mem::replace(&mut self.at_work,true){return Ok(())}
        self.cut=None;
        let later:Vec<_>=std::mem::take(&mut self.open).into_iter().filter(|id|self.running&&!news.iter().any(|s|s.what["tool_use_id"]==**id))
            .map(|id|Said{who:"user",what:Cow::Owned(json!({"type":"tool_result","tool_use_id":id,"content":"(The result comes after the summary.)"})),mark:0}).collect();
        let (results,words):(Vec<_>,Vec<_>)=later.iter().chain(news).partition(|s|self.running&&s.what["type"]=="tool_result");
        if self.codex{self.give_codex(&results,&words)}else if self.running{self.give_results(&results,&words)}else{self.give_words(&words)}
    }
    /// The request that waits for the result of this call. The program makes it a moment after the model has called, or has answered by itself.
    fn place(&mut self,id:&str)->Res<Option<Value>>{
        self.until(|p,_|p.calls.contains_key(id))?;
        Ok(self.calls.remove(id).flatten())
    }
    /// The conversation so far and the last words. Claude Code takes everything before those as said and asks no model.
    fn give_words(&mut self,said:&[&Said])->Res<()>{
        let mut runs=said.chunk_by(|a,b|(a.who=="assistant")==(b.who=="assistant")).peekable();
        while let Some(run)=runs.next(){
            let content:Vec<_>=run.iter().map(|s|to_claude(s)).collect();
            if run[0].who=="assistant"{
                self.sent+=1;
                self.send(&json!({"type":"assistant","message":{"id":format!("msg_{}",self.sent),"type":"message","role":"assistant","model":"","content":content,
                    "stop_reason":"end_turn","stop_sequence":null,"usage":{"input_tokens":1,"output_tokens":1}},"parent_tool_use_id":null,"session_id":"labtwin"}))?
            }else if runs.peek().is_some(){
                self.say(content,json!({"shouldQuery":false}))?;
                self.until(|_,m|m["type"]=="result")?;
            }else{self.say(content,Value::Null)?}
        }
        Ok(())
    }
    fn give_results(&mut self,results:&[&Said],words:&[&Said])->Res<()>{
        let mut beside=vec![];
        for r in results{
            let id=r.what["tool_use_id"].as_str().unwrap_or("");
            let Some(to)=self.place(id)?else{self.calls.insert(id.into(),None);continue};
            let mut content=vec![];
            for p in parts(&r.what["content"]){match to_claude_tool(&p){Some(v)=>content.push(v),None=>beside.push(p.into_owned())}}
            self.reply(&to,json!({"content":content,"isError":r.what["is_error"]==true}))?
        }
        beside.extend(words.iter().map(|s|to_claude(s)));
        if beside.is_empty(){return Ok(())}
        // Before the results they would cancel the calls. Behind them they go to the model together, as the desk has sent them.
        self.until(|p,_|results.iter().all(|r|p.calls.contains_key(r.what["tool_use_id"].as_str().unwrap_or(""))))?;
        self.say(beside,json!({"priority":"now"}))
    }
    fn give_codex(&mut self,results:&[&Said],words:&[&Said])->Res<()>{
        // While calls are open, the words stand behind their results. The last result lets the model go on.
        let (running,items)=(self.running,items(words));
        if !items.is_empty(){self.ask("thread/inject_items",json!({"threadId":self.thread,"items":items}))?;}
        let mut answers:Vec<(Value,Vec<Value>)>=vec![];
        for r in results{
            let Some(to)=self.place(r.what["tool_use_id"].as_str().unwrap_or(""))?else{continue};
            let mut content:Vec<_>=parts(&r.what["content"]).iter().map(|p|to_codex(p,true)).collect();
            if to[1]!=0{content.insert(0,json!({"type":"inputText","text":format!("Result of call {}:",to[1])}))}
            match answers.iter_mut().find(|a|a.0==to[0]){Some(a)=>a.1.extend(content),None=>answers.push((to[0].clone(),content))}
        }
        for (id,content) in answers{self.send(&json!({"id":id,"result":{"contentItems":content,"success":true}}))?}
        if running{return Ok(())}
        let mut turn=json!({"threadId":self.thread,"input":[]});
        if !self.effort.is_empty(){turn["effort"]=json!(self.effort)}
        self.running=true;
        self.turn=self.ask("turn/start",turn)?["turn"]["id"].as_str().unwrap_or("").into();
        Ok(())
    }

    /// Passes on the next message of the model.
    fn next(&mut self,out:&mut Message,closed:&dyn Fn()->bool)->Res<End>{
        let (mut last,mut lost)=(Instant::now(),None::<Instant>);
        loop{
            if closed(){self.stop(out)?;return Ok(End::Stopped)}
            if lost.is_some_and(|t|t.elapsed()>=RETRIES){return Err(cli::sentence("network").into())}
            if self.codex&&!out.calls.is_empty()&&last.elapsed()>=QUIET{self.at_work=false;return Ok(End::Done)}
            if self.unread.is_some()&&last.elapsed()>ACCEPT{return Err(cli::sentence("timeout").into())}
            let Some(msg)=self.hear()?else{continue};
            last=Instant::now();
            if let Some(number)=&self.unread{
                if taken(&msg,number){self.unread=None}
                continue
            }
            if let Some(kind)=self.way.heard(&msg){
                lost=(kind=="network").then(Instant::now);
                (out.emit)(json!({"pc":"away","why":match kind{""=>Value::Null,"network"=>json!("network"),_=>json!("busy")}}));
                if !kind.is_empty()&&out.loose{return Ok(End::Broken)}
            }
            if let Some(end)=if self.codex{self.from_codex(&msg,out)}else{self.from_claude(&msg,out)}?{
                self.at_work=!matches!(end,End::Done);
                return Ok(end)
            }
        }
    }
    fn from_claude(&mut self,msg:&Value,out:&mut Message)->Res<Option<End>>{
        let event=&msg["event"];
        match msg["type"].as_str().filter(|t|*t!="stream_event").or(event["type"].as_str()){
            Some("message_start")=>out.asked(&event["message"]["usage"]),
            Some("content_block_start")=>out.open(&event["content_block"]),
            Some("content_block_delta")=>out.delta(&event["delta"]),
            // When the connection breaks, the end comes as well, but without the whole text. The desk keeps what has an end.
            Some("content_block_stop") if !out.loose=>out.close(),
            Some("message_delta")=>{out.stop=event["delta"]["stop_reason"].clone();out.count(&event["usage"])}
            // It waits for the results now, also when the connection broke behind a call.
            Some("message_stop") if !out.calls.is_empty()=>return Ok(Some(End::Done)),
            Some("message_stop") if out.loose=>return Ok(Some(End::Broken)),
            // The parts that are complete. An error has the form of an answer too, but `result` has the reason.
            Some("assistant") if msg["message"]["model"]!="<synthetic>"=>for p in parts(&msg["message"]["content"]){
                match p["type"].as_str(){
                    Some("text")=>out.complete(text(&p)),
                    Some("tool_use")=>out.call(p["id"].as_str().unwrap_or(""),p["name"].as_str().unwrap_or(""),&p["input"]),
                    _=>()
                }
            }
            Some("result")=>return if msg["is_error"]==true{Err(cli::failure(&msg.to_string()))}else{Ok(Some(End::Done))},
            _=>()
        }
        Ok(None)
    }
    fn from_codex(&mut self,msg:&Value,out:&mut Message)->Res<Option<End>>{
        let (p,item)=(&msg["params"],&msg["params"]["item"]);
        let words=item["type"]=="agentMessage";
        match msg["method"].as_str().or(msg["type"].as_str()){
            // A summary would take the place of the conversation. The desk makes it when it hears that there is no room.
            Some("item/started") if item["type"]=="contextCompaction"=>return Err(cli::failure("context window")),
            Some("item/started") if words&&out.loose=>return Ok(Some(End::Broken)),
            Some("item/agentMessage/delta")=>out.write(p["delta"].as_str().unwrap_or("")),
            Some("item/completed") if words=>{out.complete(text(item));out.close()}
            // What was put into the history comes as well, as if from another turn.
            Some("rawResponseItem/completed") if item["type"]=="function_call"&&p["turnId"]==self.turn=>{
                let input=item["arguments"].as_str().and_then(|s|serde_json::from_str(s).ok()).unwrap_or(json!({}));
                for (id,_,name,input) in calls(&item["call_id"],&item["name"],&input){out.call(&id,&name,&input)}
            }
            Some("rawResponse/completed")=>{
                let n=|k:&str|p["usage"][k].as_u64().unwrap_or(0);
                let (cached,written)=(n("cachedInputTokens"),n("cacheWriteInputTokens"));
                out.asked(&json!({"input_tokens":n("inputTokens").saturating_sub(cached+written),"cache_read_input_tokens":cached,
                    "cache_creation_input_tokens":written,"output_tokens":n("outputTokens")}));
                if !out.calls.is_empty(){return Ok(Some(End::Done))}
            }
            Some("turn/completed") if p["turn"]["status"]!="completed"=>return Err(cli::failure(&p["turn"]["error"].to_string())),
            // `codex exec` has its own names for them.
            Some("item.completed") if msg["item"]["type"]=="agent_message"=>{out.complete(text(&msg["item"]));out.close()}
            Some("turn.failed")=>return Err(cli::failure(&msg["error"].to_string())),
            Some("turn/completed"|"turn.completed")=>return Ok(Some(End::Done)),
            _=>()
        }
        Ok(None)
    }

    /// Ends what the model is doing. The program stays open for the next words.
    fn stop(&mut self,out:&mut Message)->Res<()>{
        if let Some(number)=self.unread.take(){self.until(|_,m|taken(m,&number))?;}
        let mut remark=0;
        if self.codex{
            // It may just have come to its end by itself.
            if self.running{let _=self.ask("turn/interrupt",json!({"threadId":self.thread,"turnId":self.turn}));}
            self.until(|p,_|!p.running)?;
        }else{
            self.send(&json!({"type":"control_request","request_id":"stop","request":{"subtype":"interrupt"}}))?;
            self.until(|_,m|m["type"]=="result")?;
            if let Some(m)=self.early.iter().rfind(|m|m["type"]=="user"){remark=parts(&m["message"]["content"]).last().map_or(0,|p|mark("user",p))}
        }
        // Claude Code keeps the text it was writing, Codex only a complete one. The desk may have got a little less of it.
        if !self.codex||!out.loose{
            if out.marks.last()==Some(&written(&out.text)){out.marks.pop();}
            self.cut=Some((std::mem::take(&mut out.text),remark));
        }
        self.early.clear();
        self.at_work=false;
        Ok(())
    }
    /// The reason of an error, if the program has written one before it ended.
    fn why(&mut self,error:String)->String{
        if let Some(held)=&mut self.held{held.end()}
        let Some(errors)=self.errors.take().filter(|_|error==INVALID)else{return error};
        // The pipe ends shortly after the process tree.
        for _ in 0..50{if errors.is_finished(){break}thread::sleep(Duration::from_millis(20))}
        let said=if errors.is_finished(){errors.join().unwrap_or_default()}else{vec![]};
        if said.is_empty(){error}else{cli::failure(&String::from_utf8_lossy(&said))}
    }
}

/// A conversation of a desk. Its program is not in here while it answers.
struct Talk{number:u64,desk:String,agent:String,with:u64,known:Vec<u64>,since:Instant,program:Option<Program>}
static TALKS:Mutex<Vec<Talk>>=Mutex::new(vec![]);
fn follows(known:&[u64],said:&[Said])->bool{said.len()>=known.len()&&known.iter().zip(said).all(|(k,s)|*k==s.mark)}
/// What this returns ends when it is dropped. That takes a moment, so nobody drops it under the lock.
fn remove(which:impl Fn(&Talk)->bool)->Vec<Talk>{TALKS.lock().unwrap().extract_if(..,|t|which(t)).collect()}
/// The place of a program in the list. If it is not back there at the end, it is gone.
struct Place(u64);
impl Drop for Place{fn drop(&mut self){drop(remove(|t|t.number==self.0&&t.program.is_none()))}}
impl Place{
    /// For a new program. The one before has a conversation that does not go on.
    fn new(desk:&str,agent:&str,ask:&Ask)->Self{
        static NUMBER:AtomicU64=AtomicU64::new(1);
        static CLOCK:Once=Once::new();
        CLOCK.call_once(||{thread::spawn(||loop{
            thread::sleep(Duration::from_secs(20));
            drop(remove(|t|!t.agent.is_empty()&&t.program.is_some()&&t.since.elapsed()>=IDLE))
        });});
        drop(remove(|t|t.desk==desk&&t.agent==agent&&t.program.is_some()));
        let number=NUMBER.fetch_add(1,Ordering::Relaxed);
        TALKS.lock().unwrap().push(Talk{number,desk:desk.into(),agent:agent.into(),with:ask.with(),known:marks(&ask.said),since:Instant::now(),program:None});
        Self(number)
    }
    /// The open program that this conversation goes on in, and how much of it that has already.
    fn find(desk:&str,agent:&str,ask:&Ask,summary:bool)->Option<(Self,Program,usize)>{
        let (start,with)=(Instant::now(),ask.with());
        loop{
            let mut all=TALKS.lock().unwrap();
            let mut soon=false;
            for t in all.iter_mut().filter(|t|t.desk==desk&&t.agent==agent&&t.with==with){
                // One that is being stopped is back in a moment.
                let Some(program)=&mut t.program else{soon|=follows(&t.known,&ask.said);continue};
                if let Some(n)=program.knows(&t.known,&ask.said,summary).filter(|_|program.lives()){
                    t.known=marks(&ask.said);
                    return Some((Self(t.number),t.program.take()?,n))
                }
            }
            if !soon||start.elapsed()>ACCEPT{return None}
            drop(all);
            thread::sleep(Duration::from_millis(5));
        }
    }
    /// Puts it back for the next request, if the desk is still there.
    fn keep(&self,program:Program,known:Vec<u64>){
        let mut program=Some(program);
        if let Some(t)=TALKS.lock().unwrap().iter_mut().find(|t|t.number==self.0){(t.known,t.since,t.program)=(known,Instant::now(),program.take())}
    }
}
fn marks(said:&[Said])->Vec<u64>{said.iter().map(|s|s.mark).collect()}

/// One request of a desk.
fn converse(settings:&Value,desk:&str,request:&Value,headers:&Value,closed:&AtomicBool,emit:&(dyn Fn(Value)+Sync))->Res<()>{
    let header=|k:&str|headers[k].as_str().unwrap_or("");
    let (class,agent)=(header("x-claude-code-request-class"),header("x-claude-code-agent-id"));
    let ask=Ask::new(settings,request,class=="auxiliary")?;
    let (aside,summary)=(class=="auxiliary"||ask.search.is_some(),class=="compaction");
    let found=if aside{None}else{Place::find(desk,agent,&ask,summary)};
    let (place,mut program,known)=match found{
        Some((place,program,n))=>(Some(place),program,n),
        None=>{
            // What sums up a conversation that is not open any more needs no program afterwards.
            let place=(!aside&&!summary).then(||Place::new(desk,agent,&ask));
            (place,Program::start(&ask)?,0)
        }
    };
    let mut out=Message::new(emit,&request["model"]);
    let end=program.give(&ask.said[known..]).and_then(|_|program.next(&mut out,&||closed.load(Ordering::Acquire))).map_err(|e|program.why(e))?;
    let mut known=marks(&ask.said);
    match end{
        End::Done=>{out.end();program.open=std::mem::take(&mut out.calls)}
        // Nobody knows what the desk has done with a call that it got in the last moment.
        End::Stopped if !out.calls.is_empty()=>return Ok(()),
        End::Stopped=>(),
        // The desk asks again, and gets the text from its beginning. What was complete before that it does not have any more.
        End::Broken if !out.marks.is_empty()=>return Err(cli::sentence("network").into()),
        End::Broken=>()
    }
    known.append(&mut out.marks);
    if let Some(place)=place{place.keep(program,known)}
    if matches!(end,End::Broken){Err(cli::sentence("network").into())}else{Ok(())}
}
/// One answer as text, from a program of its own.
fn once(settings:&Value,request:&Value,quick:bool,closed:&dyn Fn()->bool)->Res<String>{
    let ask=Ask::new(settings,request,quick)?;
    let mut program=Program::start(&ask)?;
    program.give(&ask.said).map_err(|e|program.why(e))?;
    let said=Mutex::new(String::new());
    let hear=|line:Value|said.lock().unwrap().push_str(text(&line["event"]["delta"]));
    loop{
        said.lock().unwrap().clear();
        match program.next(&mut Message::new(&hear,&Value::Null),closed).map_err(|e|program.why(e))?{
            End::Done=>return Ok(std::mem::take(&mut said.lock().unwrap())),
            End::Stopped=>return Err(STOPPED.into()),
            End::Broken=>()
        }
    }
}
/// The status that the Messages API has for a reason. The desk asks again by itself after 500 and more, and makes room after a 400 about the length.
fn refused(sentence:String)->(u16,String){
    match cli::code(&sentence){
        "login"=>(401,sentence),
        "quota"=>(429,sentence),
        "busy"=>(529,sentence),
        "length"=>(400,format!("prompt is too long: {sentence}")),
        "policy"|"model"|"request"|"version"|"trust"|"permission"=>(400,sentence),
        "network"|"timeout"=>(503,sentence),
        _ if [OLD_CODEX,cli::OLD_CLAUDE,brains::UNSET].contains(&sentence.as_str())=>(400,sentence),
        _=>(500,sentence)
    }
}

/// What that is for the people in the chat. For "client" and "other" the sentence itself says it.
pub fn why(status:u16)->&'static str{
    match status{401|403=>"login",429=>"quota",503=>"network",529=>"busy",500..=599=>"client",_=>"other"}
}
/// No answer for the Claude Code in a desk. `status`: what kind of no it is for the desk. `said`: the no of a model service itself
/// with its status, where Claude Code is to read it as it is.
pub struct Refused{pub status:u16,pub sentence:String,pub said:Option<(u16,String)>}
/// Answers a request of the Claude Code in a desk. `emit` gets {"pc":"event","event":{…}} and {"pc":"away","why":"network"|"busy"|null}.
pub fn answer(robot:&str,desk:&str,request:&Value,headers:&Value,closed:&AtomicBool,emit:&(dyn Fn(Value)+Sync))->Result<(),Refused>{
    let own=|sentence|{let (status,sentence)=refused(sentence);Refused{status,sentence,said:None}};
    let settings=brains::settings(robot).map_err(own)?;
    if settings["source"]=="api"{return crate::api::answer(robot,&settings,request,headers,&||closed.load(Ordering::Acquire),emit)}
    converse(&settings,desk,request,headers,closed,emit).map_err(own)
}
/// One answer without tools and without a desk, of which nothing is kept. `ask` holds system, text, media and quick.
pub fn think(robot:&str,ask:&Value,closed:&AtomicBool)->Result<String,(u16,String)>{
    let settings=brains::settings(robot).map_err(refused)?;
    if settings["source"]=="api"{return crate::api::think(robot,&settings,ask,&||closed.load(Ordering::Acquire))}
    let mut content=vec![json!({"type":"text","text":ask["text"]})];
    for m in ask["media"].as_array().into_iter().flatten(){
        let kind=if m["mime"].as_str().is_some_and(|s|s.starts_with("audio/")){"audio"}else{"image"};
        content.push(json!({"type":kind,"source":{"type":"base64","media_type":m["mime"],"data":m["data"]}}))
    }
    let request=json!({"system":ask["system"],"messages":[{"role":"user","content":content}]});
    once(&settings,&request,ask["quick"]==true,&||closed.load(Ordering::Acquire)).map_err(refused)
}
/// The desk has ended, and with it its programs. One that is answering ends as soon as it is not wanted back.
pub fn gone(desk:&str){drop(remove(|t|t.desk==desk))}

/// The model of the robot, or the one in the settings of this PC. None: Codex takes its first.
fn chosen(settings:&Value)->Option<String>{settings["model"].as_str().filter(|s|!s.is_empty()).map(str::to_owned).or_else(clients::own_model)}
/// What Codex itself knows about the chosen model.
fn codex_model(settings:&Value)->Option<Value>{
    let chosen=chosen(settings);
    let of=|all:Value|all["models"].as_array()?.iter().filter(|m|chosen.as_ref().map_or(m["visibility"]=="list",|c|m["slug"]==**c))
        .min_by_key(|m|m["priority"].as_i64().unwrap_or(i64::MAX)).cloned();
    materials::home("codex").and_then(|home|fs::File::open(home.join("models_cache.json")).ok())
        .and_then(|file|serde_json::from_reader(file.take(8*1024*1024)).ok()).and_then(of).or_else(||clients::bundled_catalog().and_then(of))
}
/// How much the chosen model takes at most. The Claude Code in the desk makes its summary in time for that.
pub fn window(robot:&str)->u64{
    static SEEN:Mutex<Option<(Value,Instant,u64)>>=Mutex::new(None);
    let Ok(settings)=brains::settings(robot)else{return 200_000};
    if let Some((of,at,size))=SEEN.lock().unwrap().as_ref()&&*of==settings&&at.elapsed()<Duration::from_secs(600){return *size}
    // A service is asked like a program: what it says now counts. Where it says nothing, what was saved with the robot stands in.
    // One that cannot be asked is taken like one that says nothing, for the same ten minutes: no conversation waits for it again.
    let said=if settings["source"]=="api"{crate::api::takes(robot,&settings)}else{None};
    let Ok(size)=said.map_or_else(||size(&settings),Ok)else{return 200_000};
    *SEEN.lock().unwrap()=Some((settings,Instant::now(),size));
    size
}
fn size(settings:&Value)->Res<u64>{
    // What was saved with the robot for the model of a service, where the service does not say it now (window). Without that,
    // Claude Code takes it for one with a million: then it sums up only after the service has refused a request for its length (api.rs).
    if settings["source"]=="api"{return Ok(settings["context"].as_u64().filter(|n|*n>0).unwrap_or(1_000_000))}
    if settings["source"]=="codex"{
        // Codex keeps a part of the whole for itself, and would sum up by itself there.
        let model=codex_model(settings).ok_or(INVALID)?;
        let part=model["effective_context_window_percent"].as_u64().unwrap_or(95);
        return Ok(model["max_context_window"].as_u64().ok_or(INVALID)?*part/100)
    }
    let request=json!({"messages":[{"role":"user","content":"-"}]});
    let mut program=Program::start(&Ask::new(settings,&request,false)?)?;
    program.send(&json!({"type":"control_request","request_id":"size","request":{"subtype":"get_context_usage"}}))?;
    let answer=program.until(|_,m|m["response"]["request_id"]=="size").map_err(|e|program.why(e))?;
    Ok(answer["response"]["response"]["rawMaxTokens"].as_u64().ok_or(INVALID)?)
}
/// One short question with the chosen program and settings, for the window. What it says names the exact problem.
pub fn check(kind:&str,custom:&str,settings:&Value)->Res<Value>{
    const PATIENCE:u64=120;
    let found=cli::locate(kind,custom)?;
    if found["available"]!=true{return Err(found["detail"].as_str().unwrap_or(LAUNCH).into())}
    let start=Instant::now();
    let mut settings=if settings.is_object(){settings.clone()}else{json!({})};
    (settings["source"],settings["custom"])=(json!(kind),json!(custom));
    let request=json!({"messages":[{"role":"user","content":"Say hello."}]});
    let said=once(&settings,&request,false,&||start.elapsed().as_secs()>=PATIENCE)
        .map_err(|e|if e==STOPPED{format!("{PATIENCE} 秒内没有收到模型的回答。请检查网络和代理设置，然后再测一次。")}else{e})?;
    if said.trim().is_empty(){return Err(INVALID.into())}
    Ok(json!({"ready":true,"provider":kind,"seconds":start.elapsed().as_secs().max(1),"version":found["version"]}))
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::sync::Arc;
    /// What we send to a program that says what the test tells it.
    #[derive(Clone,Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl Write for Sink{
        fn write(&mut self,b:&[u8])->std::io::Result<usize>{self.0.lock().unwrap().extend_from_slice(b);Ok(b.len())}
        fn flush(&mut self)->std::io::Result<()>{Ok(())}
    }
    impl Sink{fn sent(&self)->Vec<Value>{std::mem::take(&mut *self.0.lock().unwrap()).split(|b|*b==b'\n').filter_map(|l|serde_json::from_slice(l).ok()).collect()}}
    struct Rig{desk:String,codex:bool,says:mpsc::Sender<Value>,sink:Sink}
    impl Drop for Rig{fn drop(&mut self){gone(&self.desk)}}
    impl Rig{
        fn settings(codex:bool)->Value{json!({"source":if codex{"codex"}else{"claude"},"model":"m"})}
        fn request(messages:Value)->Value{
            let tool=|name:&str|json!({"name":name,"description":"d","input_schema":{"type":"object"},"cache_control":{"type":"ephemeral"}});
            json!({"model":"m","system":[{"type":"text","text":"x-anthropic-billing-header: 1"},{"type":"text","text":"You are"},{"type":"text","text":"role"}],
                "tools":[tool("Bash"),tool("mcp__labtwin__reply")],"messages":messages})
        }
        /// An open program that has heard nothing of the conversation yet.
        fn new(desk:&str,codex:bool)->Self{
            let (says,from)=mpsc::channel();
            let me=Self{desk:desk.into(),codex,says,sink:Sink::default()};
            let request=Self::request(json!([{"role":"user","content":"-"}]));
            let ask=Ask::new(&Self::settings(codex),&request,false).unwrap();
            let mut program=Program::over(codex,Box::new(me.sink.clone()),from);
            if codex{for v in [json!({"id":1,"result":{}}),json!({"id":2,"result":{"isolatedDynamicTools":true,"thread":{"id":"T"},"reasoningEffort":"high"}})]{me.says.send(v).unwrap()}}
            program.open(&ask).unwrap();
            Place::new(desk,"",&ask).keep(program,vec![]);
            me
        }
        /// What the desk gets for this conversation while the program says that: the texts, the calls and the end in short.
        fn ask(&self,messages:&Value,says:&[Vec<Value>])->(Res<()>,Vec<String>){self.until(messages,says,usize::MAX)}
        /// The same, but the desk stops when it has got so many events.
        fn until(&self,messages:&Value,says:&[Vec<Value>],most:usize)->(Res<()>,Vec<String>){
            for v in says.concat(){self.says.send(v).unwrap()}
            let (all,closed)=(Mutex::new(vec![]),AtomicBool::new(false));
            let class=if messages.to_string().contains("SUMMARY"){"compaction"}else{"main"};
            let end=converse(&Self::settings(self.codex),&self.desk,&Self::request(messages.clone()),&json!({"x-claude-code-request-class":class}),&closed,&|v|{
                let mut all=all.lock().unwrap();
                all.push(v);
                if all.len()==most{closed.store(true,Ordering::Release)}
            });
            let mut told:Vec<String>=vec![];
            for v in all.into_inner().unwrap(){
                let e=&v["event"];
                match e["type"].as_str(){
                    Some("content_block_start") if e["content_block"]["type"]=="tool_use"=>told.push(format!("{} {} ",e["content_block"]["name"].as_str().unwrap(),e["content_block"]["id"].as_str().unwrap())),
                    Some("content_block_start")=>told.push(String::new()),
                    Some("content_block_delta")=>told.last_mut().unwrap().push_str(e["delta"]["text"].as_str().or(e["delta"]["partial_json"].as_str()).unwrap()),
                    Some("message_delta")=>told.push(format!("{} {}",e["delta"]["stop_reason"].as_str().unwrap(),e["usage"])),
                    None=>told.push(format!("away {}",v["why"])),
                    _=>()
                }
            }
            (end,told)
        }
    }
    fn event(e:Value)->Value{json!({"type":"stream_event","event":e})}
    fn begin(input:u64)->Vec<Value>{vec![event(json!({"type":"message_start","message":{"usage":{"input_tokens":input,"cache_read_input_tokens":5,"output_tokens":1}}}))]}
    fn end(why:&str)->Vec<Value>{vec![event(json!({"type":"message_delta","delta":{"stop_reason":why},"usage":{"output_tokens":7}})),event(json!({"type":"message_stop"}))]}
    /// A block as Claude Code prints it: the pieces, the whole, the end.
    fn block(part:Value)->Vec<Value>{
        let words=part["type"]=="text";
        let mut empty=part.clone();
        if words{empty["text"]=json!("")}else{empty["input"]=json!({})}
        let delta=if words{json!({"type":"text_delta","text":part["text"]})}else{json!({"type":"input_json_delta","partial_json":part["input"].to_string()})};
        vec![event(json!({"type":"content_block_start","content_block":empty})),event(json!({"type":"content_block_delta","delta":delta})),
            json!({"type":"assistant","message":{"model":"m","content":[part]}}),event(json!({"type":"content_block_stop"}))]
    }
    fn words(s:&str)->Value{json!({"type":"text","text":s})}
    fn tool(id:&str,command:&str)->Value{json!({"type":"tool_use","id":id,"name":"Bash","input":{"command":command}})}
    fn result(id:&str,content:&str)->Value{json!({"type":"tool_result","tool_use_id":id,"content":content})}
    fn turn(role:&str,content:Value)->Value{json!({"role":role,"content":content})}
    fn with(messages:&mut Value,more:&[Value])->Value{messages.as_array_mut().unwrap().extend_from_slice(more);messages.clone()}

    #[test]
    fn the_chat_learns_what_stands_in_the_way(){
        let told=|sentence:&str|why(refused(sentence.into()).0);
        assert_eq!(["login","quota","busy","network","timeout","length","other"].map(|kind|told(cli::sentence(kind))),["login","quota","busy","network","network","other","client"]);
        assert_eq!(told(LAUNCH),"client");
    }

    #[test]fn the_model_of_a_service_that_names_no_size_takes_what_was_saved(){
        let of=|context:Value|size(&json!({"source":"api","custom":"https://api.example.com","model":"m","context":context})).unwrap();
        assert_eq!((of(json!(128000)),of(Value::Null),of(json!(0))),(128_000,1_000_000,1_000_000));
    }
    #[test]fn the_same_conversation_is_recognized(){
        let marks_of=|v:Value|marks(&conversation(&json!({"messages":v})));
        let one=marks_of(json!([turn("user",json!("a")),turn("assistant",json!([words("b"),tool("1","x")])),turn("user",json!([result("1","r")]))]));
        let mut last=result("1","r");
        last["cache_control"]=json!({"type":"ephemeral"});
        assert_eq!(one,marks_of(json!([turn("user",json!([words("a\n")])),turn("assistant",json!([{"type":"thinking","thinking":"?","signature":"s"},words("b"),tool("1","x")])),turn("user",json!([last]))])));
        for other in [json!([words("a"),result("1","other")]),json!([words("a"),result("2","r")]),json!([words("a"),{"type":"tool_result","tool_use_id":"1","content":"r","is_error":true}])]{
            assert!(!marks_of(json!([turn("user",other)])).contains(&one[3]));
        }
    }
    #[test]fn claude_code_answers_request_after_request(){
        let rig=Rig::new("claude",false);
        // It repeats words with their number, but not when there is a result among them.
        let begun=|n:u64|vec![json!({"type":"command_lifecycle","state":"started","command_uuid":format!("00000000-0000-4000-8000-{n:012x}")})];
        let read=|n:u64|[begun(n),vec![json!({"type":"user","isReplay":true,"uuid":format!("00000000-0000-4000-8000-{n:012x}")})]].concat();
        let calls=|id:&str,n:u64|vec![json!({"type":"control_request","request_id":format!("r{n}"),"request":{"subtype":"mcp_message",
            "message":{"id":n,"method":"tools/call","params":{"name":"Bash","_meta":{"claudecode/toolUseId":id}}}}})];
        let took=|id:&str|vec![json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id}]}})];
        let done=||vec![json!({"type":"result","is_error":false})];
        let opened=rig.sink.sent();
        assert_eq!((&opened[0]["request"]["systemPrompt"],&opened[0]["request"]["sdkMcpServers"][0]),(&json!("role"),&json!("desk")));
        // A conversation from before that ends in a result. Two calls in the reply.
        let mut said=json!([turn("user",json!("old")),turn("assistant",json!([words("so"),tool("0","z")])),turn("user",json!([result("0","r0"),words("question")]))]);
        let (end_of,told)=rig.ask(&said,&[read(1),done(),begun(3),begin(3),block(words("I look.")),block(tool("a","x")),block(tool("b","y")),end("tool_use"),calls("a",1),calls("b",2)]);
        assert_eq!((end_of,told),(Ok(()),vec!["I look.".into(),r#"Bash a {"command":"x"}"#.into(),r#"Bash b {"command":"y"}"#.into(),
            r#"tool_use {"cache_read_input_tokens":5,"input_tokens":3,"output_tokens":7}"#.into()]));
        let sent=rig.sink.sent();
        assert_eq!(sent.iter().map(|v|(v["type"].as_str().unwrap(),v["shouldQuery"]==false)).collect::<Vec<_>>(),[("user",true),("assistant",false),("user",false)]);
        assert_eq!((&sent[1]["message"]["content"][1],&sent[2]["message"]["content"][0]),(&tool("0","z"),&result("0","r0")));
        // The results in another order, and words beside them: after both results, and what the turn before still says is not the answer.
        let more=[turn("assistant",json!([words("I look."),tool("a","x"),tool("b","y")])),turn("user",json!([result("b","r2"),result("a","r1"),words("wait")]))];
        let (_,told)=rig.ask(&with(&mut said,&more),&[took("a"),took("b"),begin(4),done(),read(4),begin(9),block(words("Good.")),end("end_turn"),done()]);
        assert_eq!(told,["Good.",r#"end_turn {"cache_read_input_tokens":5,"input_tokens":9,"output_tokens":7}"#]);
        let sent=rig.sink.sent();
        assert_eq!(sent.iter().map(|v|v["response"]["request_id"].as_str().or(v["priority"].as_str()).unwrap()).collect::<Vec<_>>(),["r2","r1","now"]);
        // The next question goes to the same program. The desk stops it in the middle of a text.
        let half=event(json!({"type":"content_block_delta","delta":{"type":"text_delta","text":"half a"}}));
        let start=event(json!({"type":"content_block_start","content_block":{"type":"text","text":""}}));
        let remark=words("[Request interrupted by user]");
        let (_,told)=rig.until(&with(&mut said,&[turn("assistant",json!("Good.")),turn("user",json!("more"))]),
            &[read(5),begin(9),vec![start.clone(),half.clone(),json!({"type":"user","message":{"content":[remark]}})],done()],3);
        assert_eq!(told,["half a"]);
        assert_eq!(rig.sink.sent()[1]["request"]["subtype"],"interrupt");
        // It has kept its half and the remark. Then the connection breaks in the middle of a text: the desk asks again and gets the next one.
        with(&mut said,&[turn("assistant",json!("half")),turn("user",json!([words("[Request interrupted by user]\n"),words("go on")]))]);
        let cut=[json!({"type":"content_block_stop"}),json!({"type":"message_stop"})].map(event);
        let lost=json!({"type":"system","subtype":"api_retry","error_status":null});
        let (end_of,told)=rig.ask(&said,&[read(6),begin(9),vec![start,half],cut.to_vec()]);
        assert_eq!((cli::code(&end_of.unwrap_err()),told),("network",vec!["half a".into()]));
        let (_,told)=rig.ask(&said,&[vec![lost],begin(9),block(words("half a loaf")),end("end_turn"),done()]);
        assert_eq!(told[..3],["away \"network\"","away null","half a loaf"]);
        let sent=rig.sink.sent();
        assert_eq!((sent.len(),&sent[0]["message"]["content"]),(1,&json!([words("go on")])));
        // A summary of what was before the last call: the same program makes it, although it still waits for the result.
        with(&mut said,&[turn("assistant",json!("half a loaf")),turn("user",json!("and"))]);
        rig.ask(&said,&[read(7),begin(9),block(tool("c","z")),end("tool_use"),calls("c",3)]).0.unwrap();
        with(&mut said,&[turn("user",json!("SUMMARY"))]);
        let (_,told)=rig.ask(&said,&[took("c"),done(),read(8),begin(9),block(words("all")),end("end_turn"),done()]);
        let sent=rig.sink.sent();
        assert_eq!((told[0].as_str(),&sent[1]["response"]["response"]["mcp_response"]["result"]["content"][0]["text"],&sent[2]["message"]["content"]),
            ("all",&json!("(The result comes after the summary.)"),&json!([words("SUMMARY")])));
        // An error is not an answer, and its program is not used again.
        with(&mut said,&[turn("assistant",json!("all")),turn("user",json!("and"))]);
        let error=json!({"type":"assistant","message":{"model":"<synthetic>","content":[words("API Error")]}});
        let (end_of,told)=rig.ask(&said,&[read(9),vec![error,json!({"type":"result","is_error":true,"result":"You've hit your session limit"})]]);
        assert_eq!((refused(end_of.unwrap_err()).0,told.len(),TALKS.lock().unwrap().iter().any(|t|t.desk=="claude")),(429,0,false));
    }
    #[test]fn codex_answers_request_after_request(){
        let rig=Rig::new("codex",true);
        let on=|method:&str,item:Value|json!({"method":method,"params":{"turnId":"U","item":item}});
        let ok=|id:u64,result:Value|vec![json!({"id":id,"result":result})];
        let says=|text:&str|vec![on("item/started",json!({"type":"agentMessage"})),json!({"method":"item/agentMessage/delta","params":{"delta":text}}),on("item/completed",json!({"type":"agentMessage","text":text}))];
        let calls=|n:u64,id:&str,name:&str,input:Value|vec![on("rawResponseItem/completed",json!({"type":"function_call","call_id":id,"name":name,"arguments":input.to_string()})),
            json!({"id":n,"method":"item/tool/call","params":{"callId":id,"tool":name,"arguments":input}})];
        let used=||vec![json!({"method":"rawResponse/completed","params":{"usage":{"inputTokens":20,"cachedInputTokens":15,"outputTokens":7}}})];
        let done=|status:&str|vec![json!({"method":"turn/completed","params":{"turn":{"id":"U","status":status}}})];
        let opened=rig.sink.sent();
        let start=&opened[2]["params"];
        assert_eq!((&start["baseInstructions"],&start["model"]),(&json!("role"),&json!("m")));
        assert_eq!(start["dynamicTools"].as_array().unwrap().iter().map(|t|t["name"].as_str().unwrap()).collect::<Vec<_>>(),["Bash","mcp-labtwin__reply",SEVERAL]);
        let reply=json!({"type":"tool_use","id":"0","name":"mcp__labtwin__reply","input":{}});
        let mut said=json!([turn("user",json!("old")),turn("assistant",json!([words("so"),reply])),turn("user",json!([result("0","r0")])),turn("assistant",json!("yes")),turn("user",json!("question"))]);
        let many=json!({"calls":[{"name":"Bash","arguments":{"command":"x"}},{"name":"mcp-labtwin__reply","arguments":"{\"command\":\"y\"}"}]});
        let (end_of,told)=rig.ask(&said,&[ok(3,json!({})),ok(4,json!({"turn":{"id":"U"}})),says("I look."),calls(0,"c",SEVERAL,many),used()]);
        assert_eq!((end_of,told),(Ok(()),vec!["I look.".into(),r#"Bash c-1 {"command":"x"}"#.into(),r#"mcp__labtwin__reply c-2 {"command":"y"}"#.into(),
            r#"tool_use {"cache_creation_input_tokens":0,"cache_read_input_tokens":15,"input_tokens":5,"output_tokens":7}"#.into()]));
        let sent=rig.sink.sent();
        let items=sent[0]["params"]["items"].as_array().unwrap();
        assert_eq!(items.iter().map(|i|i["role"].as_str().or(i["type"].as_str()).unwrap()).collect::<Vec<_>>(),["user","assistant","function_call","function_call_output","assistant","user"]);
        assert_eq!((&items[2]["name"],&items[3]["output"],&sent[1]["method"],&sent[1]["params"]["input"],&sent[1]["params"]["effort"]),(&json!("mcp-labtwin__reply"),&json!("r0"),&json!("turn/start"),&json!([]),&json!("high")));
        // The results in another order go back in one answer, and the words before it.
        let picture=json!({"type":"tool_result","tool_use_id":"c-2","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"AA"}}]});
        let more=[turn("assistant",json!([words("I look."),tool("c-1","x"),tool("c-2","y")])),turn("user",json!([picture,result("c-1","r1"),words("wait")]))];
        let (_,told)=rig.ask(&with(&mut said,&more),&[ok(5,json!({})),says("Good."),used(),done("completed")]);
        assert_eq!(told[0],"Good.");
        let sent=rig.sink.sent();
        assert_eq!((sent.len(),&sent[0]["params"]["items"][0]["content"][0]["text"],&sent[1]["id"]),(2,&json!("wait"),&json!(0)));
        assert_eq!(sent[1]["result"]["contentItems"],json!([{"type":"inputText","text":"Result of call 2:"},{"type":"inputImage","imageUrl":"data:image/png;base64,AA"},
            {"type":"inputText","text":"Result of call 1:"},{"type":"inputText","text":"r1"}]));
        // Stopped in the middle of a text: Codex does not keep the half, so it is told again.
        let half=vec![on("item/started",json!({"type":"agentMessage"})),json!({"method":"item/agentMessage/delta","params":{"delta":"half a"}})];
        let (_,told)=rig.until(&with(&mut said,&[turn("assistant",json!("Good.")),turn("user",json!("more"))]),
            &[ok(6,json!({})),ok(7,json!({"turn":{"id":"U"}})),half.clone(),ok(8,json!({})),done("interrupted")],3);
        assert_eq!((told,&rig.sink.sent()[2]["method"]),(vec!["half a".to_owned()],&json!("turn/interrupt")));
        with(&mut said,&[turn("assistant",json!("half")),turn("user",json!([words("[Request interrupted by user]\n"),words("go on")]))]);
        // And a break: it begins the text again.
        let lost=json!({"method":"error","params":{"willRetry":true,"error":{"message":"Reconnecting... 1/5","additionalDetails":"error sending request"}}});
        let (end_of,_)=rig.ask(&said,&[ok(9,json!({})),ok(10,json!({"turn":{"id":"U"}})),half,vec![lost]]);
        assert_eq!(refused(end_of.unwrap_err()).0,503);
        let (_,told)=rig.ask(&said,&[says("half a loaf"),used(),done("completed")]);
        assert_eq!(told[..2],["away null","half a loaf"]);
        let sent=rig.sink.sent();
        assert_eq!((sent.len(),sent[0]["params"]["items"].as_array().unwrap().len(),&sent[0]["params"]["items"][1]["content"][1]["text"]),(2,2,&json!("go on")));
        // No room any more: the desk has to make some.
        with(&mut said,&[turn("assistant",json!("half a loaf")),turn("user",json!("and"))]);
        let (end_of,_)=rig.ask(&said,&[ok(11,json!({})),ok(12,json!({"turn":{"id":"U"}})),vec![on("item/started",json!({"type":"contextCompaction"}))]]);
        let (status,sentence)=refused(end_of.unwrap_err());
        assert!(status==400&&sentence.starts_with("prompt is too long"));
        // What Codex does not accept, the desk does not ask again.
        let rig=Rig::new("codex refuses",true);
        let (end_of,_)=rig.ask(&json!([turn("user",json!("x"))]),&[vec![json!({"id":3,"error":{"code":-32600,"message":"dynamic tool name is reserved"}})]]);
        assert_eq!(refused(end_of.unwrap_err()).0,400);
        // Its search is the one thing that is not kept apart from the owner's Codex. His settings and servers stay out of it.
        let search=json!({"system":"role","tools":[{"type":"web_search_20250305","name":"web_search"}],"messages":[turn("user",json!("find x"))]});
        let settings=Rig::settings(true);
        let ask=Ask::new(&settings,&search,true).unwrap();
        let mut cmd=Command::new("codex");
        ask.codex(&mut cmd);
        let args:Vec<_>=cmd.get_args().map(|a|a.to_str().unwrap()).collect();
        assert!(args[0]=="exec"&&args.contains(&"--ignore-user-config")&&args.contains(&r#"default_permissions="search""#)&&args.contains(&"shell_tool"));
    }

    /// The lines of a desk over stdin and stdout, answered by the real program of this PC. For trials by hand, with LABTWIN_SOURCE = the settings.
    #[test]#[ignore]fn answer_a_real_desk_over_stdio(){
        let mut settings:Value=serde_json::from_str(&env::var("LABTWIN_SOURCE").unwrap()).unwrap();
        let mut open:BTreeMap<String,Arc<AtomicBool>>=BTreeMap::new();
        let say=|line:Value|{let mut out=std::io::stdout().lock();let _=out.write_all(format!("{line}\n").as_bytes()).and_then(|_|out.flush());};
        thread::scope(|scope|for line in std::io::stdin().lines().map_while(Result::ok){
            let Ok(line)=serde_json::from_str::<Value>(&line)else{continue};
            let id=line["id"].as_str().unwrap_or("").to_owned();
            match line["pc"].as_str(){
                Some("model")=>{
                    let closed=open.entry(id.clone()).or_default().clone();
                    let settings=settings.clone();
                    scope.spawn(move||{
                        let end=converse(&settings,"trial",&line["request"],&line["headers"],&closed,&|mut v|{v["id"]=json!(id);say(v)}).map_err(refused);
                        let talks:Vec<_>=TALKS.lock().unwrap().iter().map(|t|json!([t.number,t.agent,t.known.len()])).collect();
                        say(match end{Ok(())=>json!({"pc":"end","id":id,"code":0,"talks":talks}),Err((status,error))=>json!({"pc":"end","id":id,"error":error,"status":status,"talks":talks})})
                    });
                }
                Some("stop")=>if let Some(c)=open.get(&id){c.store(true,Ordering::Release)},
                Some("settings")=>settings=line["settings"].clone(),
                Some("gone")=>gone("trial"),
                Some("think")=>say(json!({"pc":"thought","text":format!("{:?}",once(&settings,&line["request"],line["quick"]==true,&||false))})),
                Some("check")=>say(json!({"pc":"checked","text":format!("{:?}",check(settings["source"].as_str().unwrap(),"",&settings))})),
                Some("size")=>{let start=Instant::now();say(json!({"pc":"size","size":format!("{:?}",size(&settings)),"seconds":start.elapsed().as_secs_f64()}))}
                _=>()
            }
        });
        gone("trial");
    }
}
