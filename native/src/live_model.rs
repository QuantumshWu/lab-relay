//! Codex and Claude Code as open programs, one for each conversation. The tools of Hermes are given to them as tools of their
//! own (model_tools.rs). One turn of the model goes over many steps of Hermes: a call goes out as a step, and the next request
//! brings its result. A call or a private working note is never a display delta.
use super::*;
use std::collections::VecDeque;

const OLD_CODEX:&str="Codex 版本过旧。请在运行 LabTwin 的电脑上更新到 0.179.0 或更新版本。";
/// Codex before 0.179.0 ignores the isolation and gives every thread the owner's own
/// global instructions and private tool servers. Only their presence matters here.
fn exposed(reply:&Value,home:Option<PathBuf>)->bool{
    reply["isolatedDynamicTools"]!=true&&home.is_none_or(|p|["AGENTS.md","AGENTS.override.md"].iter().any(|f|
        match fs::metadata(p.join(f)){Ok(m)=>m.len()>0,Err(e)=>e.kind()!=std::io::ErrorKind::NotFound})||
        fs::read(p.join("config.toml")).is_ok_and(|v|String::from_utf8_lossy(&v).lines()
            .any(|l|!l.trim_start().starts_with('#')&&l.contains("mcp_servers"))))
}

/// A step that is still being written, as far as it can be read.
fn partial(raw:&str)->Option<Value>{
    let raw=raw.trim_start();
    if !raw.starts_with('{'){return None}
    ["","}","\"}","]}","\"]}"].iter().find_map(|end|serde_json::from_str::<Value>(&format!("{raw}{end}")).ok())
}

/// What it says while it works, for the card. Nothing that looks like a form, a private note or a key.
fn public(text:&str)->Option<String>{
    let s=text.trim();
    (!s.is_empty()&&!s.starts_with(['{','['])&&!s.contains("<think")&&!s.contains("MEDIA:")&&!workspace::looks_private(s)).then(||s.chars().take(6000).collect())
}
/// What may be shown of an answer that is still being written: the last message of the round, or a call of lab_answer.
fn progress(raw:&str)->Option<Value>{
    let step=partial(raw)?;
    // It is certain for which message it is once a later key has begun.
    if step["to"].is_null()&&step["text"].is_string()||["files","value","text"].iter().all(|k|step[k].is_null()){return None}
    let mut news=json!({"action":"answer","to":addressee(&step)});
    if let Some(value)=step["value"].as_str().or(step["text"].as_str()){
        // The list of files is complete once the answer itself has begun.
        news["lines"]=json!(value.lines().count());news["files"]=step["files"].clone();
        // Like the finished answer: a path or a name in it is no reason to take it from the card again.
        if !value.trim().is_empty(){news["text"]=json!(value.trim().chars().take(6000).collect::<String>())}
    }
    Some(news)
}

/// One message, one line, one write.
fn send(w:&mut impl Write,v:impl std::fmt::Display)->Res<()>{
    w.write_all(format!("{v}\n").as_bytes()).and_then(|_|w.flush()).map_err(|_|INVALID.into())
}

/// The words, then every picture or recording after its name.
fn parts(codex:bool,input:&str,media:&[Value])->Vec<Value>{
    let text=|s:&str|if codex{json!({"type":"text","text":s,"text_elements":[]})}else{json!({"type":"text","text":s})};
    let mut all:Vec<_>=(!input.is_empty()).then(||text(input)).into_iter().collect();
    for m in media{
        let (name,mime,data)=(m["name"].as_str().unwrap_or(""),m["mime"].as_str().unwrap_or(""),m["data"].as_str().unwrap_or(""));
        let sound=mime.starts_with("audio/");
        if sound&&!codex{
            all.push(text(&format!("{name}（当前的 Claude 助手听不了语音，请如实告诉发言人，并请对方改发文字）")));
            continue
        }
        all.push(text(name));
        all.push(if codex{json!({"type":if sound{"audio"}else{"image"},"url":format!("data:{mime};base64,{data}")})}
            else{json!({"type":"image","source":{"type":"base64","media_type":mime,"data":data}})});
    }
    all
}

/// The size of the last request to the model, in the words of the client. What it did not say stays unknown.
#[derive(Default)]
struct Size(serde_json::Map<String,Value>);
impl Size{
    fn note(&mut self,msg:&Value){
        let event=&msg["event"];
        let (new,said)=match msg["method"].as_str().or(event["type"].as_str()){
            Some("thread/tokenUsage/updated")=>(true,&msg["params"]["tokenUsage"]["last"]),
            Some("message_start")=>(true,&event["message"]["usage"]),
            Some("message_delta")=>(false,&event["usage"]),
            _=>return
        };
        // A client can ask the model several times in one step. The last request has read everything before it.
        if new{self.0.clear()}
        // The counts of one request only grow. A service may name the input only at the end.
        for (k,v) in said.as_object().into_iter().flatten(){
            if v.as_u64()>self.0.get(k).and_then(Value::as_u64){self.0.insert(k.clone(),v.clone());}
        }
    }

    /// The whole input, how much of it came from the cache and how much went there, and the output.
    fn told(&self)->Option<Value>{
        let n=|k:&str|self.0.get(k).and_then(Value::as_u64);
        let cached=n("cachedInputTokens").or(n("cache_read_input_tokens"));
        let written=n("cacheWriteInputTokens").or(n("cache_creation_input_tokens"));
        // Claude does not count these two as input.
        let input=n("inputTokens").or_else(||Some(n("input_tokens")?+cached.unwrap_or(0)+written.unwrap_or(0))).filter(|n|*n>0)?;
        let mut all=json!({"input":input});
        for (k,v) in [("cached",cached),("written",written),("output",n("outputTokens").or(n("output_tokens")))]{
            if let Some(v)=v{all[k]=json!(v)}
        }
        Some(all)
    }
}

/// What the model has called and has no result for yet. `more`: the next one came with it as one call of the client.
struct Call{id:Value,name:String,input:Value,more:bool}
/// Claude Code takes any number of calls in one reply, Codex only one. So for Codex this one holds several.
const CALLS:&str="lab_calls";
fn calls()->Value{
    json!({"name":CALLS,"description":"Makes several calls of your other tools in one reply. Always available. They are carried out in this order, also if one fails, and all their results come back together. Every reply takes seconds, so put into one whatever does not have to wait for the result of another.",
        "inputSchema":{"type":"object","properties":{"calls":{"type":"array","items":{"type":"object","properties":{"tool":{"type":"string","description":"The name of the tool"},"arguments":{"type":"object","description":"What it takes"}},"required":["tool","arguments"]}}},"required":["calls"],"additionalProperties":false}})
}
/// What is meant as a list or an object comes as a text now and then.
fn meant(v:&Value)->Value{v.as_str().and_then(|s|serde_json::from_str(s).ok()).unwrap_or_else(||v.clone())}
/// What is new for the model: the result of the call it waits for, and everything else. `said`: somebody has said something, and
/// not only a fact has changed. `heard`: it was the person whose work this is.
pub(super) struct News<'a>{pub result:Option<&'a str>,pub words:&'a str,pub media:&'a [Value],pub said:bool,pub heard:bool}
/// What a message of the client means for the step under way.
enum Event{Nothing,Ready,Said,Writes,Calls,Done(String)}
const LATER:&str="Not carried out, because the person has written something meanwhile. Read that first, then decide again.";
const UNSEEN:&str="There is no result of this step, because the round ended before. Look at the present state before you do it again.";
/// So long Codex may take to accept words for the turn that is running.
const ACCEPT:Duration=Duration::from_secs(20);
/// Without a connection Claude Code gives up after about so long. Codex never does. Then whoever has asked decides how it goes on.
const RETRIES:Duration=Duration::from_secs(if cfg!(test){1}else{180});
/// As Claude Code calls our tools.
const PREFIX:&str="mcp__hermes__";

/// One program with one conversation. It stays open between two steps, so a step sends only what is new, and the model
/// service still has everything before it in its cache.
pub(super) struct Client{
    codex:bool,settings:Value,role:String,tools:Vec<Value>,held:Option<Held>,to:Box<dyn Write+Send>,from:mpsc::Receiver<Value>,early:VecDeque<Value>,
    errors:Option<thread::JoinHandle<Vec<u8>>>,thread:String,turn:String,asked:u64,size:Size,
    /// The calls of the model, the first one has gone out as a step. `late`: it made them before it could read the last words.
    calls:VecDeque<Call>,late:bool,
    /// The results so far of calls that came as one.
    results:Vec<Value>,
    /// What it writes at the moment, whether that is a call, and its last words beside a step.
    writing:String,tool:Option<&'static str>,say:String,
    /// What Claude Code itself has kept of the answer: the texts of its messages since the last call. After a break it lets the model go on behind them.
    kept:String,
    /// The message that the last step was for, and words that Claude Code has not taken in yet.
    at:u64,unread:u64,
    way:cli::Way,
}
impl Client{
    pub(super) fn start(mut cmd:Command,codex:bool,settings:&Value,role:String,tools:Vec<Value>)->Res<Self>{
        let mut held=Held::of(cmd.current_dir(work()?).stdin(Stdio::piped()).stdout(Stdio::piped())
            .stderr(Stdio::piped()).spawn().map_err(|_|LAUNCH)?).map_err(|_|LAUNCH)?;
        let errors=Some(stream(held.child.stderr.take().ok_or(INVALID)?));
        let to=held.child.stdin.take().ok_or(INVALID)?;
        let output=held.child.stdout.take().ok_or(INVALID)?;
        // Without a limit: a client that cannot go on writing would not read either.
        let (tx,from)=mpsc::channel();
        thread::spawn(move||{
            let mut reader=BufReader::new(output);
            while let Ok(Some(msg))=read_frame(&mut reader){
                if tx.send(msg).is_err(){break}
            }
        });
        Ok(Self{held:Some(held),errors,..Self::over(codex,settings,role,tools,Box::new(to),from)})
    }
    fn over(codex:bool,settings:&Value,role:String,tools:Vec<Value>,to:Box<dyn Write+Send>,from:mpsc::Receiver<Value>)->Self{
        Self{codex,settings:settings.clone(),role,tools,held:None,to,from,early:VecDeque::new(),errors:None,thread:String::new(),turn:String::new(),asked:0,
            size:Size::default(),calls:VecDeque::new(),late:false,results:vec![],writing:String::new(),tool:None,say:String::new(),kept:String::new(),at:0,unread:0,way:cli::Way::default()}
    }
    /// The model waits for the result of a call.
    pub(super) fn waits(&self)->bool{!self.calls.is_empty()}

    /// How much the model had to read and write in the last step, if the client said it. It counts the whole conversation.
    pub(super) fn size(&self)->Option<Value>{self.size.told()}

    /// The next step of the model: a call, or its answer. After a failure the program is gone, and with it the conversation.
    pub(super) fn step(&mut self,news:&News,request:&Value,closed:&AtomicBool,seconds:u64,preview:&dyn Fn(Value))->Res<Value>{
        let result=self.exchange(news,request,closed,seconds,preview);
        if result.is_err()&&let Some(held)=&mut self.held{held.end()}
        if result.as_ref().err().is_some_and(|s|s==INVALID)&&let Some(errors)=self.errors.take(){
            // The pipe ends shortly after the process tree.
            for _ in 0..50{if errors.is_finished(){break}thread::sleep(Duration::from_millis(20));}
            let diagnostic=if errors.is_finished(){errors.join().unwrap_or_default()}else{vec![]};
            if !diagnostic.is_empty(){return Err(cli::failure(&String::from_utf8_lossy(&diagnostic)))}
        }
        result
    }

    /// The next request to Codex. The answers to the first two open the thread.
    fn call(&mut self,method:&str,params:impl std::fmt::Display)->Res<()>{
        self.asked+=1;
        send(&mut self.to,format_args!(r#"{{"id":{},"method":"{method}","params":{params}}}"#,self.asked))
    }
    fn control(&mut self,id:&Value,kind:&str,key:&str,v:Value)->Res<()>{
        let mut response=json!({"subtype":kind,"request_id":id});
        response[key]=v;
        send(&mut self.to,json!({"type":"control_response","response":response}))
    }

    /// The next turn of the thread, for Claude Code the next message of the conversation.
    fn ask(&mut self,words:&str,media:&[Value])->Res<()>{
        let content=json!(parts(self.codex,words,media));
        if self.codex{
            let params=format!(r#"{{"threadId":{},"input":{content},"outputSchema":{}}}"#,json!(self.thread),tools::SHAPE);
            return self.call("turn/start",params)
        }
        self.unread+=1;
        send(&mut self.to,json!({"type":"user","message":{"role":"user","content":content},"parent_tool_use_id":null,"session_id":"labtwin"}))
    }

    /// Words for the turn that is running. Codex has taken them when this returns, so the model reads them with the result.
    fn add(&mut self,words:&str,media:&[Value])->Res<()>{
        if !self.codex{return self.ask(words,media)}
        let params=json!({"threadId":self.thread,"expectedTurnId":self.turn,"input":parts(true,words,media)});
        self.call("turn/steer",params)?;
        let until=Instant::now()+ACCEPT;
        loop{
            let msg=self.from.recv_timeout(until.saturating_duration_since(Instant::now())).map_err(|_|INVALID)?;
            if msg["id"].as_u64()==Some(self.asked)&&msg["method"].is_null(){return if msg["error"].is_null(){Ok(())}else{Err(INVALID.into())}}
            self.early.push_back(msg);
        }
    }

    /// The result of the first call that waits for one. Those of calls that came as one go back together.
    fn answer(&mut self,text:&str)->Res<()>{
        let Some(call)=self.calls.pop_front()else{return Ok(())};
        if !self.codex{return self.reply(&call.id,json!({"content":[{"type":"text","text":text}]}))}
        self.results.push(json!({"type":"inputText","text":text}));
        if call.more{return Ok(())}
        send(&mut self.to,json!({"id":call.id,"result":{"contentItems":std::mem::take(&mut self.results),"success":true}}))
    }
    /// To Claude Code, for which we are the server of the tools. `id` holds its request and the number of the message in it.
    fn reply(&mut self,id:&Value,result:Value)->Res<()>{
        self.control(&id[0],"success","response",json!({"mcp_response":{"jsonrpc":"2.0","id":id[1],"result":result}}))
    }

    fn give(&mut self,news:&News)->Res<()>{
        if self.calls.is_empty(){
            (self.at,self.late)=(0,false);
            self.say.clear();
            return self.ask(news.words,news.media)
        }
        let mut result=news.result.unwrap_or(if self.calls[0].name=="lab_answer"{"Delivered."}else{UNSEEN}).to_owned();
        // Facts come with the result, words beside it. What the model has called with it stays as good as it was, unless the
        // person has said something.
        if news.said||!news.media.is_empty(){self.add(news.words,news.media)?}else if !news.words.is_empty(){result+=&format!("\n\n{}",news.words)}
        self.answer(&result)?;
        self.late=news.heard;
        Ok(())
    }

    fn exchange(&mut self,news:&News,request:&Value,closed:&AtomicBool,seconds:u64,preview:&dyn Fn(Value))->Res<Value>{
        let start=Instant::now();
        if self.codex&&self.asked==0{
            self.call("initialize",json!({
                "clientInfo":{"name":"labrelay","title":"LabTwin","version":env!("CARGO_PKG_VERSION")},
                "capabilities":{"experimentalApi":true,"requestAttestation":false}}))?;
        }else{
            if !self.codex&&self.asked==0&&!self.tools.is_empty(){
                self.asked+=1;
                send(&mut self.to,json!({"type":"control_request","request_id":"labtwin","request":{"subtype":"initialize","sdkMcpServers":["hermes"]}}))?;
            }
            self.give(news)?
        }
        let (mut last,mut lost)=(None::<Instant>,None::<Instant>);
        loop{
            while let Some(call)=self.calls.front(){
                let step=if self.late{Err(LATER.into())}else{tools::step(&call.name,&call.input,request)};
                match step{
                    Ok(mut step)=>{
                        if !step["to"].is_null(){self.at=addressee(&step)}
                        (step["to"],step["say"])=(json!(self.at),json!(public(&std::mem::take(&mut self.say))));
                        return Ok(named(step))
                    }
                    Err(why)=>self.answer(&why)?
                }
            }
            if closed.load(Ordering::Acquire){return Err(STOPPED.into())}
            if lost.is_some_and(|t|t.elapsed()>=RETRIES){return Err(cli::sentence("network").into())}
            if start.elapsed().as_secs()>=seconds{return Err(SLOW.into())}
            let msg=match self.early.pop_front(){
                Some(v)=>v,
                None=>match self.from.recv_timeout(Duration::from_millis(100)){
                    Ok(v)=>v,Err(mpsc::RecvTimeoutError::Timeout)=>continue,
                    Err(_)=>return Err(INVALID.into())
                }
            };
            if let Some(kind)=self.way.heard(&msg){
                lost=(kind=="network").then(Instant::now);
                preview(json!({"away":kind}))
            }
            let event=if self.codex{self.from_codex(&msg)}else{self.from_claude(&msg)}?;
            let news=match event{
                Event::Nothing=>None,
                Event::Ready=>{self.give(news)?;None}
                Event::Done(text)=>return content(&text,request),
                Event::Said|Event::Calls=>{
                    last=None;
                    let mut news=json!({"to":self.at});
                    if let Some(s)=public(&self.say){news["say"]=json!(s)}
                    if let Some(a)=self.tool{news["action"]=json!(a)}
                    Some(news)
                }
                Event::Writes if last.is_some_and(|s|s.elapsed()<Duration::from_millis(240))=>None,
                // A script or a report can take a minute to write: its kind and its length, never its content.
                Event::Writes=>match self.tool{
                    Some("answer")|None=>progress(&self.writing),
                    Some(a)=>Some(json!({"action":a,"to":self.at,"lines":1+self.writing.matches("\\n").count()}))
                }
            };
            if let Some(news)=news{preview(news);last=Some(Instant::now())}
        }
    }

    fn write(&mut self,delta:&str)->Res<Event>{
        if self.writing.len()+delta.len()>LIMIT{return Err(INVALID.into())}
        self.writing.push_str(delta);
        Ok(Event::Writes)
    }

    fn from_codex(&mut self,msg:&Value)->Res<Event>{
        if msg.get("error").is_some(){return Err(cli::failure(&msg["error"].to_string()))}
        let p=&msg["params"];
        if msg.get("id").is_some()&&msg.get("method").is_some(){
            if msg["method"]=="item/tool/call"&&p["threadId"]==self.thread{
                // Without a phase the words before it look like an answer.
                if self.say.is_empty(){self.say=std::mem::take(&mut self.writing)}
                let all=if p["tool"]==CALLS{meant(&p["arguments"]["calls"]).as_array().cloned().unwrap_or_default()}else{vec![json!({"tool":p["tool"],"arguments":p["arguments"]})]};
                for (n,c) in all.iter().enumerate(){
                    self.calls.push_back(Call{id:msg["id"].clone(),name:c["tool"].as_str().unwrap_or("").into(),input:meant(&c["arguments"]),more:n+1<all.len()})
                }
                if all.is_empty(){send(&mut self.to,json!({"id":msg["id"],"result":{"contentItems":[{"type":"inputText","text":"calls has to be a list of {tool, arguments}, with at least one."}],"success":false}}))?}
                return Ok(Event::Nothing)
            }
            // No local tools, approvals, permissions or external inputs.
            send(&mut self.to,json!({"id":msg["id"],"error":{"code":-32601,"message":"No tools available"}}))?;
            return Ok(Event::Nothing)
        }
        match msg["id"].as_u64(){
            Some(1)=>{
                send(&mut self.to,json!({"method":"initialized","params":{}}))?;
                let mut params=json!({"cwd":work()?,"ephemeral":true,"approvalPolicy":"never",
                    "sandbox":"read-only","environments":[],"dynamicTools":self.tools.iter().cloned().chain((self.tools.len()>1).then(calls)).collect::<Vec<_>>(),"isolatedDynamicTools":true,"baseInstructions":self.role,
                    "developerInstructions":"The tools and instructions of Hermes are all there is. Nothing else on this computer is available.",
                    "config":{"project_doc_max_bytes":0,"web_search":"disabled"}});
                let mut prefs=self.settings.clone();
                if prefs.is_object(){prefs["access"]=Value::Null}
                crate::preferences::codex(&mut params,&prefs);
                self.call("thread/start",params)?;
                return Ok(Event::Nothing)
            }
            Some(2)=>{
                if exposed(&msg["result"],crate::materials::home("codex")){return Err(OLD_CODEX.into())}
                self.thread=msg["result"]["thread"]["id"].as_str().ok_or(INVALID)?.to_owned();
                return Ok(Event::Ready)
            }
            _=>()
        }
        if p["threadId"].as_str().is_some_and(|id|id!=self.thread){return Ok(Event::Nothing)}
        self.size.note(msg);
        let item=&p["item"];
        let words=item["type"]=="agentMessage";
        match msg["method"].as_str(){
            Some("turn/started")=>self.turn=p["turn"]["id"].as_str().unwrap_or("").into(),
            // One for each request to the model. The calls of the one before are all there.
            Some("thread/tokenUsage/updated")=>self.late=false,
            // Not every service says what a request took. The words themselves come as the next one takes them along.
            Some("item/started") if item["type"]=="userMessage"=>self.late=false,
            // A summary would take the place of the rows. What is left out of a long conversation is up to the gateway.
            Some("item/started") if item["type"]=="contextCompaction"=>return Err(cli::failure("context window")),
            Some("item/started") if words=>self.writing.clear(),
            Some("item/agentMessage/delta")=>return self.write(p["delta"].as_str().unwrap_or("")),
            Some("item/completed") if words=>{
                let text=item["text"].as_str().unwrap_or("").to_owned();
                if item["phase"]=="commentary"{(self.say,self.writing)=(text,String::new());return Ok(Event::Said)}
                self.writing=text;
            }
            Some("turn/completed")=>{
                if p["turn"]["status"]!="completed"{return Err(cli::failure(&p["turn"]["error"].to_string()))}
                return Ok(Event::Done(std::mem::take(&mut self.writing)))
            }
            _=>()
        }
        Ok(Event::Nothing)
    }

    fn from_claude(&mut self,msg:&Value)->Res<Event>{
        // A helper of the client has a conversation of its own.
        let own=msg["parent_tool_use_id"].is_null();
        if own{self.size.note(msg)}
        match msg["type"].as_str(){
            Some("control_request")=>{
                let (request,m)=(&msg["request"],&msg["request"]["message"]);
                if request["subtype"]!="mcp_message"{
                    self.control(&msg["request_id"],"error","error",json!("No tools available"))?;
                    return Ok(Event::Nothing)
                }
                let id=json!([msg["request_id"],m["id"].as_u64().unwrap_or(0)]);
                match m["method"].as_str(){
                    Some("tools/call")=>{
                        let name=m["params"]["name"].as_str().unwrap_or("").to_owned();
                        self.calls.push_back(Call{id,name,input:m["params"]["arguments"].clone(),more:false})
                    }
                    Some("initialize")=>self.reply(&id,json!({"protocolVersion":m["params"]["protocolVersion"],"capabilities":{"tools":{}},
                        "serverInfo":{"name":"hermes","version":env!("CARGO_PKG_VERSION")}}))?,
                    Some("tools/list")=>{
                        // Otherwise it puts a longer result into a file that the model cannot open.
                        let all:Vec<_>=self.tools.iter().cloned().map(|mut t|{t["_meta"]=json!({"anthropic/maxResultSizeChars":500_000});tools::written(&t)}).collect();
                        send(&mut self.to,format_args!(r#"{{"type":"control_response","response":{{"subtype":"success","request_id":{},"response":{{"mcp_response":{{"jsonrpc":"2.0","id":{},"result":{{"tools":[{}]}}}}}}}}}}"#,id[0],id[1],all.join(",")))?
                    }
                    _=>self.reply(&id,json!({}))?
                }
            }
            Some("user") if msg["isReplay"]==true=>self.unread=self.unread.saturating_sub(1),
            Some("stream_event") if own=>{
                let (event,delta)=(&msg["event"],&msg["event"]["delta"]);
                match (event["type"].as_str(),delta["type"].as_str(),event["content_block"]["type"].as_str()){
                    // The model has read everything that was there.
                    (Some("message_start"),..)=>(self.writing,self.tool,self.late)=(self.kept.clone(),None,false),
                    (Some("content_block_start"),_,Some("text"))=>(self.writing,self.tool)=(self.kept.clone(),None),
                    (Some("content_block_start"),_,Some("tool_use"))=>{
                        if self.tool.is_none()&&!self.writing.trim().is_empty(){self.say=std::mem::take(&mut self.writing)}
                        self.writing.clear();
                        self.tool=event["content_block"]["name"].as_str().and_then(|n|tools::action(n.strip_prefix(PREFIX).unwrap_or(n)));
                        return Ok(Event::Calls)
                    }
                    (Some("message_stop"),..)=>self.tool=None,
                    (_,Some("text_delta"),_)=>return self.write(delta["text"].as_str().unwrap_or("")),
                    (_,Some("input_json_delta"),_)=>return self.write(delta["partial_json"].as_str().unwrap_or("")),
                    _=>()
                }
            }
            Some("assistant") if own=>for part in msg["message"]["content"].as_array().into_iter().flatten(){
                match part["type"].as_str(){
                    Some("text")=>self.kept.push_str(part["text"].as_str().unwrap_or("")),
                    Some("tool_use")=>self.kept.clear(),
                    _=>()
                }
            }
            Some("result")=>{
                if msg["is_error"]==true{return Err(cli::failure(&msg.to_string()))}
                // It has ended without words that it still has to read, and would go on by itself.
                if self.unread>0{return Err(INVALID.into())}
                self.writing.clear();
                let kept=std::mem::take(&mut self.kept);
                return Ok(Event::Done(if kept.is_empty(){msg["result"].as_str().ok_or(INVALID)?.to_owned()}else{kept}))
            }
            _=>()
        }
        Ok(Event::Nothing)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn the_owners_instructions_need_an_isolated_thread(){
        let home=crate::os::temp().join(format!("labtwin-codex-home-{}",std::process::id()));
        fs::create_dir(&home).unwrap();
        let old=json!({"thread":{"id":"1"}});
        assert!(!exposed(&old,Some(home.clone())));
        fs::write(home.join("AGENTS.md"),"").unwrap();
        assert!(!exposed(&old,Some(home.clone())));
        for name in ["AGENTS.md","AGENTS.override.md"]{
            fs::write(home.join(name),"x").unwrap();
            assert!(exposed(&old,Some(home.clone()))&&exposed(&json!({"isolatedDynamicTools":false}),Some(home.clone())));
            assert!(!exposed(&json!({"isolatedDynamicTools":true}),Some(home.clone())));
            fs::remove_file(home.join(name)).unwrap();
        }
        assert!(exposed(&old,None));
        for (text,private) in [("model=\"gpt-5.4\"\n# [mcp_servers.notes]\n",false),("model=\"gpt-5.4\"\n[mcp_servers.notes]\n",true)]{
            fs::write(home.join("config.toml"),text).unwrap();
            assert_eq!(exposed(&old,Some(home.clone())),private);
        }
        assert!(!exposed(&json!({"isolatedDynamicTools":true}),Some(home.clone())));
        fs::remove_dir_all(home).unwrap();
    }
    #[test]fn pictures_follow_the_prompt_in_the_form_of_each_client(){
        let media=[json!({"name":"图片 1","mime":"image/png","data":"QUJD"}),json!({"name":"语音 1","mime":"audio/wav","data":"QUJD"})];
        let codex=parts(true,"问题",&media);
        assert_eq!((codex.len(),&codex[1]["text"],&codex[2]["type"],&codex[2]["url"],&codex[4]["type"]),
            (5,&json!("图片 1"),&json!("image"),&json!("data:image/png;base64,QUJD"),&json!("audio")));
        let claude=parts(false,"问题",&media);
        assert_eq!((claude.len(),&claude[2]["source"]["media_type"]),(4,&json!("image/png")));
        assert!(claude[3]["text"].as_str().unwrap().contains("听不了语音"));
        assert_eq!(parts(true,"问题",&[]).len(),1);
    }
    #[test]fn the_size_of_the_last_request_is_what_the_client_said(){
        let size=|all:&[Value]|{let mut s=Size::default();for m in all{s.note(m)}s.told()};
        let codex=|last:Value|json!({"method":"thread/tokenUsage/updated","params":{"threadId":"t","turnId":"1",
            "tokenUsage":{"last":last,"total":{"inputTokens":99999,"outputTokens":999},"modelContextWindow":272000}}});
        assert_eq!(size(&[codex(json!({"inputTokens":9000,"cachedInputTokens":8000,"cacheWriteInputTokens":600,"outputTokens":70,"reasoningOutputTokens":40,"totalTokens":9070}))]),
            Some(json!({"input":9000,"cached":8000,"written":600,"output":70})));
        let event=|e:Value|json!({"type":"stream_event","parent_tool_use_id":null,"event":e});
        let start=|u:Value|event(json!({"type":"message_start","message":{"role":"assistant","usage":u}}));
        let end=|u:Value|event(json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":u}));
        let first=start(json!({"input_tokens":4,"cache_read_input_tokens":8000,"cache_creation_input_tokens":600,"output_tokens":1,"service_tier":"standard"}));
        let whole=Some(json!({"input":8604,"cached":8000,"written":600,"output":70}));
        assert_eq!(size(&[first.clone(),end(json!({"output_tokens":70}))]),whole);
        assert_eq!(size(&[first.clone(),end(json!({"input_tokens":0,"cache_read_input_tokens":null,"output_tokens":70}))]),whole);
        // The last request counts, not the sum. Nothing of an earlier one is left in it.
        assert_eq!(size(&[first.clone(),end(json!({"output_tokens":70})),start(json!({"input_tokens":9100})),end(json!({"output_tokens":5}))]),
            Some(json!({"input":9100,"output":5})));
        assert_eq!(size(&[codex(json!({"inputTokens":50,"cachedInputTokens":20,"outputTokens":3})),codex(json!({"inputTokens":60}))]),Some(json!({"input":60})));
        // A number that was not said is not zero, and without the input there is nothing to tell.
        for all in [vec![],vec![end(json!({"output_tokens":70}))],vec![start(json!({"input_tokens":0,"output_tokens":0}))],vec![start(json!("x"))],
            vec![codex(Value::Null)],vec![codex(json!({"outputTokens":70}))],vec![json!({"method":"turn/completed"}),json!({"type":"result","usage":{"input_tokens":5}})]]{
            assert_eq!(size(&all),None,"{all:?}");
        }
    }
    #[test]fn an_answer_is_shown_while_it_is_written(){
        let answer=r#" { "to" : 12,"files":["图 1.png"],"value":"第一\"项\n第二"#;
        assert_eq!(progress(answer),Some(json!({"action":"answer","to":12,"files":["图 1.png"],"lines":2,"text":"第一\"项\n第二"})));
        assert_eq!(progress(r#"{"to":3,"files":["a.p"#),Some(json!({"action":"answer","to":3})));
        // Nor is it ever shown under the message of a number that is not complete.
        for end in (0..answer.len()).filter(|n|answer.is_char_boundary(*n)){if let Some(v)=progress(&answer[..end]){assert_eq!(v["to"],12)}}
        for raw in [r#"{"to"#,r#"{"to":1"#,"我先看一下",r#"["to"]"#,r#"{"text":"为谁"#]{assert_eq!(progress(raw),None,"{raw}")}
        // The answer to one of several messages goes out as a call.
        assert_eq!(progress(r#"{"to":3,"files":[],"text":"还差两"#),Some(json!({"action":"answer","to":3,"files":[],"lines":1,"text":"还差两"})));
        for text in ["[1] Smith, 2019","{a,b}","password=x","MEDIA:/x"]{
            assert_eq!(progress(&format!(r#"{{"to":0,"files":[],"value":"{text}"}}"#)).unwrap()["text"],text);
        }
        for (words,shown) in [("我先看一下",true),("<think>a",false),("{\"tool\":1}",false),("password=x",false)]{assert_eq!(public(words).is_some(),shown,"{words}")}
    }

    /// What we send, and a client that says what the test tells it.
    #[derive(Clone,Default)]
    struct Sink(std::sync::Arc<Mutex<Vec<u8>>>);
    impl Write for Sink{
        fn write(&mut self,b:&[u8])->std::io::Result<usize>{self.0.lock().unwrap().extend_from_slice(b);Ok(b.len())}
        fn flush(&mut self)->std::io::Result<()>{Ok(())}
    }
    impl Sink{fn sent(&self)->Vec<Value>{std::mem::take(&mut *self.0.lock().unwrap()).split(|b|*b==b'\n').filter_map(|l|serde_json::from_slice(l).ok()).collect()}}
    struct Desk{client:Client,says:mpsc::Sender<Value>,sink:Sink,request:Value}
    impl Desk{
        fn new(codex:bool)->Self{
            let (says,from)=mpsc::channel();
            let sink=Sink::default();
            let request=json!({"live":true,"shell":true,"feishu":"手册","host":true,"coders":[]});
            let client=Client::over(codex,&Value::Null,"role".into(),tools::offered(&request),Box::new(sink.clone()),from);
            Self{client,says,sink,request}
        }
        fn step(&mut self,result:Option<&str>,words:&str,says:&[Value],seen:&mut Vec<Value>)->Res<Value>{
            for v in says{self.says.send(v.clone()).unwrap()}
            let all=Mutex::new(Vec::new());
            // Words that are a mark stand for a picture that comes with the result of a tool.
            let media=if words=="[picture]"{vec![json!({"name":"a.png","mime":"image/png","data":"AAAA"})]}else{vec![]};
            let words=if media.is_empty(){words}else{""};
            // A mark in front of them: only a fact has changed, or somebody else has said it.
            let said=!words.is_empty()&&!words.starts_with('{');
            let step=self.client.step(&News{result,words,media:&media,said,heard:said&&!words.starts_with('<')},&self.request,&AtomicBool::new(false),2,&|v|all.lock().unwrap().push(v));
            *seen=all.into_inner().unwrap();
            step
        }
    }
    #[test]fn codex_works_with_the_tools_of_hermes_in_one_turn(){
        let mut desk=Desk::new(true);
        let mut seen=vec![];
        let on=|method:&str,p:Value|{let mut p=p;p["threadId"]=json!("T");json!({"method":method,"params":p})};
        let call=|id:u64,command:&str|json!({"id":id,"method":"item/tool/call","params":{"threadId":"T","turnId":"U","callId":"c","tool":"lab_shell","arguments":{"command":command}}});
        let step=desk.step(None,"问题",&[json!({"id":1,"result":{}}),json!({"id":2,"result":{"isolatedDynamicTools":true,"thread":{"id":"T"}}}),
            json!({"id":3,"result":{"turn":{"id":"U"}}}),on("turn/started",json!({"turn":{"id":"U"}})),
            on("item/completed",json!({"item":{"type":"agentMessage","phase":"commentary","text":"我先看一下。"}})),call(0,"one"),call(1,"two")],&mut seen).unwrap();
        assert_eq!(step,json!({"action":"shell","value":"one","say":"我先看一下。","files":[],"to":0}));
        assert_eq!(seen,[json!({"to":0,"say":"我先看一下。"})]);
        let sent=desk.sink.sent();
        assert_eq!((&sent[2]["params"]["dynamicTools"][0]["name"],&sent[2]["params"]["baseInstructions"],&sent[3]["params"]["input"][0]["text"]),
            (&json!("lab_shell"),&json!("role"),&json!("问题")));
        assert!(desk.client.waits());
        // The person writes. Their words are there before the result, and what was not begun yet is not done any more.
        let step=desk.step(Some("结果一"),"停一下",&[json!({"id":4,"result":{}}),call(2,"three"),
            on("thread/tokenUsage/updated",json!({"tokenUsage":{"last":{"inputTokens":70,"outputTokens":3}}})),call(3,"four")],&mut seen).unwrap();
        assert_eq!((&step["value"],desk.client.size()),(&json!("four"),Some(json!({"input":70,"output":3}))));
        let sent=desk.sink.sent();
        assert_eq!((&sent[0]["method"],&sent[0]["params"]["expectedTurnId"],&sent[0]["params"]["input"][0]["text"]),(&json!("turn/steer"),&json!("U"),&json!("停一下")));
        let results:Vec<_>=sent[1..].iter().map(|v|(v["id"].as_u64().unwrap(),v["result"]["contentItems"][0]["text"].as_str().unwrap().to_owned())).collect();
        assert_eq!(results,[(0,"结果一".to_owned()),(1,LATER.into()),(2,LATER.into())]);
        // A service that never says what a request took.
        let mut mute=Desk::new(true);
        mute.step(None,"问题",&[json!({"id":1,"result":{}}),json!({"id":2,"result":{"isolatedDynamicTools":true,"thread":{"id":"T"}}}),
            json!({"id":3,"result":{"turn":{"id":"U"}}}),on("turn/started",json!({"turn":{"id":"U"}})),call(0,"one")],&mut seen).unwrap();
        let step=mute.step(Some("结果一"),"慢一点",&[json!({"id":4,"result":{}}),call(1,"two"),
            on("item/started",json!({"item":{"type":"userMessage"}})),call(2,"slower")],&mut seen).unwrap();
        assert_eq!((&step["value"],mute.sink.sent().iter().filter(|v|v["result"]["contentItems"][0]["text"]==LATER).count()),(&json!("slower"),1));
        // A tool that is not there is told to the model and costs no step of Hermes. Then the answer ends the turn.
        let done=on("turn/completed",json!({"turn":{"id":"U","status":"completed"}}));
        let mut other=call(5,"x");
        other["params"]["tool"]=json!("lab_mcp");
        let text=r#"{"to":0,"files":["a.png"],"value":"好了"}"#;
        let step=desk.step(Some("结果四"),"",&[other,on("item/started",json!({"item":{"type":"agentMessage","phase":"final_answer"}})),
            on("item/agentMessage/delta",json!({"delta":text})),on("item/completed",json!({"item":{"type":"agentMessage","phase":"final_answer","text":text}})),done.clone()],&mut seen).unwrap();
        assert_eq!(step,json!({"action":"answer","value":"好了","say":"","files":["a.png"],"to":0}));
        assert_eq!(seen,[json!({"action":"answer","to":0,"lines":1,"files":["a.png"],"text":"好了"})]);
        let sent=desk.sink.sent();
        assert!(sent.len()==2&&sent[1]["result"]["contentItems"][0]["text"].as_str().unwrap().contains("cannot be used"));
        // The way to the model is closed for a while. The client goes on by itself, and if it is for too long, that is the reason.
        let lost=on("error",json!({"error":{"message":"Reconnecting... waiting for network","additionalDetails":"error sending request"},"willRetry":true}));
        let mut away=Desk::new(true);
        let first=[json!({"id":1,"result":{}}),json!({"id":2,"result":{"isolatedDynamicTools":true,"thread":{"id":"T"}}}),json!({"id":3,"result":{"turn":{"id":"U"}}}),lost.clone()];
        let back=[on("item/started",json!({"item":{"type":"reasoning"}})),call(0,"one")];
        assert_eq!(away.step(None,"问题",&[&first[..],&back].concat(),&mut seen).unwrap()["value"],"one");
        assert_eq!(seen,[json!({"away":"network"}),json!({"away":""})]);
        assert_eq!(cli::code(&away.step(Some("结果"),"",&[lost],&mut seen).unwrap_err()),"network");
        // Calls that come as one are steps like any other. Their results go back together, also of one that is not possible,
        // and when somebody has written in between, the rest waits for what the model says to that.
        let mut many=Desk::new(true);
        let together=|id:u64,of:Value|{let mut v=call(id,"");v["params"]["tool"]=json!(CALLS);v["params"]["arguments"]=json!({"calls":of});v};
        let shell=|s:&str|json!({"tool":"lab_shell","arguments":{"command":s}});
        assert_eq!(many.step(None,"问题",&[&first[..3],&[together(0,json!([])),together(1,json!(json!([shell("one"),{"tool":"lab_mcp","arguments":{}},{"tool":"lab_shell","arguments":r#"{"command":"two"}"#}]).to_string()))]].concat(),&mut seen).unwrap()["value"],"one");
        // What somebody else has said comes beside the result, and holds nothing up.
        assert_eq!(many.step(Some("结果一"),"<room>",&[json!({"id":4,"result":{}})],&mut seen).unwrap()["value"],"two");
        assert_eq!(many.step(Some("结果二"),"",&[together(2,json!([shell("three"),shell("four")]))],&mut seen).unwrap()["value"],"three");
        assert_eq!(many.step(Some("结果三"),"停一下",&[json!({"id":5,"result":{}}),on("item/started",json!({"item":{"type":"userMessage"}})),call(3,"five")],&mut seen).unwrap()["value"],"five");
        let sent=many.sink.sent();
        assert_eq!(sent[2]["params"]["dynamicTools"].as_array().unwrap().last().unwrap()["name"],CALLS);
        assert_eq!(sent.iter().filter(|v|v["method"]=="turn/steer").map(|v|v["params"]["input"][0]["text"].as_str().unwrap()).collect::<Vec<_>>(),["<room>","停一下"]);
        let results:Vec<_>=sent.iter().filter_map(|v|Some((v["id"].as_u64()?,v["result"]["contentItems"].as_array()?.iter().map(|r|r["text"].as_str().unwrap().chars().take(7).collect::<String>()).collect::<Vec<_>>()))).collect();
        let of=|id:u64,all:&[&str]|(id,all.iter().map(|s|s.chars().take(7).collect::<String>()).collect::<Vec<_>>());
        assert_eq!(results,[of(0,&["calls has"]),of(1,&["结果一","lab_mcp cannot","结果二"]),of(2,&["结果三",LATER])]);
        // The next question is the next turn of the same thread.
        assert!(!desk.client.waits());
        desk.step(None,"还有吗",&[json!({"id":5,"result":{"turn":{"id":"V"}}}),on("item/completed",json!({"item":{"type":"agentMessage","text":text}})),done],&mut seen).unwrap();
        assert_eq!(desk.sink.sent()[0]["method"],"turn/start");
    }
    #[test]fn an_answer_that_a_break_has_cut_in_two_is_whole(){
        // As Claude Code 2.1.358 prints it. It keeps the blocks that have come to their end, and says so with a message of its own.
        let event=|e:Value|json!({"type":"stream_event","parent_tool_use_id":null,"event":e});
        let writes=|kind:&str,text:&str|{
            let delta=if kind=="text"{json!({"type":"text_delta","text":text})}else{json!({"type":"input_json_delta","partial_json":text})};
            vec![event(json!({"type":"content_block_start","content_block":{"type":kind,"name":"mcp__hermes__lab_host"}})),event(json!({"type":"content_block_delta","delta":delta}))]};
        let keeps=|part:Value|vec![json!({"type":"assistant","parent_tool_use_id":null,"message":{"content":[part]}})];
        let text=|t:&str|keeps(json!({"type":"text","text":t}));
        let start=||vec![event(json!({"type":"message_start","message":{}}))];
        let again=||vec![event(json!({"type":"message_stop"})),json!({"type":"user","isSynthetic":true,"parent_tool_use_id":null,"message":{"content":[]}}),event(json!({"type":"message_start","message":{}}))];
        let end=|t:&str|vec![event(json!({"type":"message_stop"})),json!({"type":"result","result":t})];
        for (whole,value) in [("共振在 5 MHz，半高宽 2 kHz。","共振在 5 MHz，半高宽 2 kHz。"),(r#"{"to":0,"files":[],"value":"共振在 5 MHz。"}"#,"共振在 5 MHz。")]{
            let (first,rest)=whole.split_at(whole.char_indices().nth(6).unwrap().0);
            // The block was still being written: the model writes all of it again, once or twice.
            let lost=[start(),writes("text",first),again(),writes("text",first),again(),writes("text",whole),text(whole),end(whole)];
            // It had come to its end: the model goes on behind it, and `result` has only that.
            let left=[start(),writes("text",first),text(first),again(),writes("text",rest),text(rest),end(rest)];
            // A call that was cut is made again or not. The words before it belong to it, not to the answer.
            let call=[start(),writes("text","先看一下。"),text("先看一下。"),writes("tool_use",r#"{"command":"Get-"#),again(),writes("tool_use","{}"),
                keeps(json!({"type":"tool_use","name":"mcp__hermes__lab_host","input":{}})),again(),writes("text",whole),text(whole),end(whole)];
            for all in [lost.concat(),left.concat(),call.concat()]{
                let all=[vec![json!({"type":"user","isReplay":true})],all].concat();
                assert_eq!(Desk::new(false).step(None,"问题",&all,&mut vec![]).unwrap()["value"],value);
            }
        }
    }
    #[test]fn claude_code_works_with_the_tools_of_hermes_in_one_turn(){
        let mut desk=Desk::new(false);
        let mut seen=vec![];
        let mcp=|id:&str,n:u64,method:&str,params:Value|json!({"type":"control_request","request_id":id,"request":{"subtype":"mcp_message","server_name":"hermes",
            "message":{"jsonrpc":"2.0","id":n,"method":method,"params":params}}});
        let call=|id:&str,n:u64,command:&str|mcp(id,n,"tools/call",json!({"name":"lab_host","arguments":{"command":command,"to":2}}));
        let event=|e:Value|json!({"type":"stream_event","parent_tool_use_id":null,"event":e});
        let read=json!({"type":"user","isReplay":true});
        let begins=|kind:&str|event(json!({"type":"content_block_start","content_block":{"type":kind,"name":"mcp__hermes__lab_host"}}));
        let writes=|kind:&str,key:&str,text:&str|{let mut d=json!({"type":kind});d[key]=json!(text);event(json!({"type":"content_block_delta","delta":d}))};
        let step=desk.step(None,"问题",&[mcp("a",0,"initialize",json!({"protocolVersion":"2025-06-18"})),mcp("b",1,"tools/list",json!({})),read.clone(),
            event(json!({"type":"message_start","message":{"usage":{"input_tokens":9}}})),begins("text"),writes("text_delta","text","我先读一下状态。"),begins("tool_use"),
            writes("input_json_delta","partial_json",r#"{"command":"Get-Date\nGet-Item"#),call("c",2,"one")],&mut seen).unwrap();
        assert_eq!(step,json!({"action":"host","value":"one","say":"我先读一下状态。","files":[],"to":2}));
        assert_eq!(seen[0],json!({"action":"host","to":0,"say":"我先读一下状态。"}));
        let sent=desk.sink.sent();
        assert_eq!((&sent[0]["request"]["sdkMcpServers"][0],&sent[1]["message"]["content"][0]["text"]),(&json!("hermes"),&json!("问题")));
        let listed=&sent[3]["response"]["response"]["mcp_response"]["result"]["tools"];
        assert!(listed[0]["name"]=="lab_shell"&&listed[0]["_meta"]["anthropic/maxResultSizeChars"]==500_000&&listed[0]["inputSchema"]["properties"]["command"].is_object());
        // It runs a second call of the same reply before it reads what the person has written.
        let step=desk.step(Some("结果一"),"停一下",&[call("d",3,"two"),read.clone(),event(json!({"type":"message_start","message":{}})),call("e",4,"three")],&mut seen).unwrap();
        assert_eq!(step["value"],"three");
        let sent=desk.sink.sent();
        let text=|v:&Value|v["response"]["response"]["mcp_response"]["result"]["content"][0]["text"].as_str().unwrap().to_owned();
        assert_eq!((&sent[0]["message"]["content"][0]["text"],text(&sent[1]),text(&sent[2])),(&json!("停一下"),"结果一".into(),LATER.into()));
        // A fact that has changed comes with the result, and leaves the other calls alone.
        let step=desk.step(Some("结果三"),r#"{"sandbox":true}"#,&[call("f",5,"four")],&mut seen).unwrap();
        let sent=desk.sink.sent();
        assert_eq!((&step["value"],sent.len(),text(&sent[0])),(&json!("four"),1,"结果三\n\n{\"sandbox\":true}".into()));
        // So does what somebody else has said, but it is no part of the result.
        let step=desk.step(Some("结果"),"<room>",&[call("x",5,"next"),read.clone()],&mut seen).unwrap();
        let sent=desk.sink.sent();
        assert_eq!((&step["value"],sent.len(),&sent[0]["message"]["content"][0]["text"],text(&sent[1])),(&json!("next"),2,&json!("<room>"),"结果".into()));
        // And a picture that the result brings.
        let step=desk.step(Some("结果四"),"[picture]",&[call("g",6,"five"),read.clone()],&mut seen).unwrap();
        let sent=desk.sink.sent();
        assert_eq!((&step["value"],sent.len(),&sent[0]["message"]["content"][1]["type"],text(&sent[1])),(&json!("five"),2,&json!("image"),"结果四".into()));
        // Plain words are an answer as well.
        let end=|text:&str|json!({"type":"result","is_error":false,"result":text});
        let step=desk.step(None,"",&[end("已经停下，$\\frac{1}{2}$ 没有改。")],&mut seen).unwrap();
        assert_eq!((&step["value"],text(&desk.sink.sent()[0])),(&json!("已经停下，$\\frac{1}{2}$ 没有改。"),UNSEEN.into()));
        // Its end while words of the person are still unread is no answer to them.
        assert_eq!(desk.step(None,"还在吗",&[end("好")],&mut seen),Err(INVALID.into()));
    }
}
