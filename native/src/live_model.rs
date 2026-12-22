//! Codex and Claude Code as open programs, one for each conversation. A tool
//! request, delegation, private working note or JSON envelope is never a display delta.
use super::*;
use std::{os::windows::io::OwnedHandle,process::ChildStdin};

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

/// What may be shown of it. A script or a report can take a minute to write: its kind and its length, never its content.
fn progress(raw:&str)->Option<Value>{
    let step=partial(raw)?;
    let action=step["action"].as_str().filter(|a|ACTIONS.contains(a))?;
    // It is certain for which message the step is once a later key has begun.
    if ["files","say","value"].iter().all(|k|step[k].is_null()){return None}
    let public=|key:&str|step[key].as_str().map(str::trim).filter(|s|!s.is_empty()&&!s.starts_with(['{','['])&&!s.contains("<think")&&
        !s.contains("MEDIA:")&&!workspace::looks_private(s)).map(|s|s.chars().take(6000).collect::<String>());
    let mut news=json!({"action":action,"to":addressee(&step)});
    if let Some(s)=public("say"){news["say"]=json!(s)}
    if let Some(value)=step["value"].as_str(){
        news["lines"]=json!(value.lines().count());
        // The list of files is complete once the answer itself has begun.
        if action=="answer"{news["files"]=step["files"].clone();if let Some(s)=public("value"){news["text"]=json!(s)}}
    }
    Some(news)
}

/// One message, one line, one write.
fn send(w:&mut impl Write,v:impl std::fmt::Display)->Res<()>{
    w.write_all(format!("{v}\n").as_bytes()).and_then(|_|w.flush()).map_err(|_|INVALID.into())
}

/// The prompt, then every picture or recording after its name.
fn parts(codex:bool,input:&str,media:&[Value])->Vec<Value>{
    let text=|s:&str|if codex{json!({"type":"text","text":s,"text_elements":[]})}else{json!({"type":"text","text":s})};
    let mut all=vec![text(input)];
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

/// One program with one conversation. It stays open between two steps, so a step sends only what is new, and the model
/// service still has everything before it in its cache.
pub(super) struct Client{
    codex:bool,settings:Value,child:Child,tree:Option<OwnedHandle>,to:ChildStdin,from:mpsc::Receiver<Value>,
    errors:Option<thread::JoinHandle<Vec<u8>>>,thread:String,asked:u64,size:Size,
}
impl Client{
    pub(super) fn start(mut cmd:Command,codex:bool,settings:&Value)->Res<Self>{
        let mut child=cmd.current_dir(work()?).stdin(Stdio::piped()).stdout(Stdio::piped())
            .stderr(Stdio::piped()).spawn().map_err(|_|LAUNCH)?;
        let tree=match crate::jobs::contain(&child){
            Ok(h)=>Some(h),Err(_)=>{let _=child.kill();let _=child.wait();return Err(LAUNCH.into())}
        };
        let errors=Some(stream(child.stderr.take().ok_or(INVALID)?));
        let to=child.stdin.take().ok_or(INVALID)?;
        let output=child.stdout.take().ok_or(INVALID)?;
        let (tx,from)=mpsc::sync_channel(96);
        thread::spawn(move||{
            let mut reader=BufReader::new(output);
            while let Ok(Some(msg))=read_frame(&mut reader){
                if tx.send(msg).is_err(){break}
            }
        });
        Ok(Self{codex,settings:settings.clone(),child,tree,to,from,errors,thread:String::new(),asked:0,size:Size::default()})
    }

    /// How much the model had to read and write in the last step, if the client said it. It counts the whole conversation.
    pub(super) fn size(&self)->Option<Value>{self.size.told()}

    /// The raw text the program answers to this input. After a failure the program is gone, and with it the conversation.
    pub(super) fn step(&mut self,input:&str,media:&[Value],closed:&AtomicBool,seconds:u64,preview:&dyn Fn(Value))->Res<String>{
        let result=self.exchange(input,media,closed,seconds,preview);
        if result.is_err(){self.end()}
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

    /// The next turn of the thread, for Claude Code the next message of the conversation.
    fn ask(&mut self,input:&str,media:&[Value])->Res<()>{
        let content=json!(parts(self.codex,input,media));
        if self.codex{
            let params=format!(r#"{{"threadId":{},"input":{content},"outputSchema":{SHAPE}}}"#,json!(self.thread));
            return self.call("turn/start",params)
        }
        send(&mut self.to,json!({"type":"user","message":{"role":"user","content":content},"parent_tool_use_id":null,"session_id":"labtwin"}))
    }

    fn exchange(&mut self,input:&str,media:&[Value],closed:&AtomicBool,seconds:u64,preview:&dyn Fn(Value))->Res<String>{
        let start=Instant::now();
        // What it still had to say about the step before.
        while self.from.try_recv().is_ok(){}
        self.size=Size::default();
        if self.codex&&self.asked==0{
            self.call("initialize",json!({
                "clientInfo":{"name":"labrelay","title":"LabTwin","version":env!("CARGO_PKG_VERSION")},
                "capabilities":{"experimentalApi":true,"requestAttestation":false}}))?;
        }else{self.ask(input,media)?}
        let mut partial=String::new();
        let mut completed=None;
        let mut last=None::<Instant>;
        while !closed.load(Ordering::Acquire)&&start.elapsed().as_secs()<seconds{
            let msg=match self.from.recv_timeout(Duration::from_millis(100)){
                Ok(v)=>v,Err(mpsc::RecvTimeoutError::Timeout)=>continue,
                Err(_)=>break,
            };
            let chunk:Option<&str>=if self.codex{
                if msg.get("error").is_some(){return Err(cli::failure(&msg["error"].to_string()))}
                if msg.get("id").is_some()&&msg.get("method").is_some(){
                    // No local tools, approvals, permissions or external inputs.
                    send(&mut self.to,json!({"id":msg["id"],"error":{"code":-32601,"message":"No tools available"}}))?;
                    continue
                }
                match msg["id"].as_u64(){
                    Some(1)=>{
                        send(&mut self.to,json!({"method":"initialized","params":{}}))?;
                        let mut params=json!({"cwd":work()?,"ephemeral":true,"approvalPolicy":"never",
                            "sandbox":"read-only","environments":[],"dynamicTools":[],"isolatedDynamicTools":true,
                            "baseInstructions":"Provide a single structured model response for Hermes.",
                            "developerInstructions":"Do not perform external actions. Only return the requested JSON.",
                            "config":{"project_doc_max_bytes":0,"web_search":"disabled"}});
                        let mut prefs=self.settings.clone();
                        if prefs.is_object(){prefs["access"]=Value::Null}
                        crate::preferences::codex(&mut params,&prefs);
                        self.call("thread/start",params)?;
                        continue
                    }
                    Some(2)=>{
                        if exposed(&msg["result"],crate::materials::home("codex")){return Err(OLD_CODEX.into())}
                        self.thread=msg["result"]["thread"]["id"].as_str().ok_or(INVALID)?.to_owned();
                        self.ask(input,media)?;
                        continue
                    }
                    _=>()
                }
                let p=&msg["params"];
                if p["threadId"].as_str().is_some_and(|id|id!=self.thread){continue}
                self.size.note(&msg);
                match msg["method"].as_str(){
                    // A summary would take the place of the rows. What is left out of a long conversation is up to the gateway.
                    Some("item/started") if p["item"]["type"]=="contextCompaction"=>return Err(cli::failure("context window")),
                    Some("item/started") if p["item"]["type"]=="agentMessage"=>{partial.clear();None}
                    Some("item/agentMessage/delta")=>p["delta"].as_str(),
                    Some("item/completed") if p["item"]["type"]=="agentMessage"=>{
                        if p["item"]["phase"]!="commentary"{
                            completed=p["item"]["text"].as_str().map(str::to_owned);
                        }
                        None
                    }
                    Some("turn/completed")=>{
                        if p["turn"]["status"]!="completed"{return Err(cli::failure(&p["turn"]["error"].to_string()))}
                        return completed.ok_or_else(||INVALID.to_owned())
                    }
                    _=>None
                }
            }else{
                // A helper of the client has a conversation of its own.
                let own=msg["parent_tool_use_id"].is_null();
                if own{self.size.note(&msg)}
                match msg["type"].as_str(){
                    Some("stream_event") if own&&msg["event"]["delta"]["type"]=="text_delta"=>msg["event"]["delta"]["text"].as_str(),
                    Some("result")=>{
                        if msg["is_error"]==true{return Err(cli::failure(&msg.to_string()))}
                        return msg["result"].as_str().map(str::to_owned).ok_or_else(||INVALID.to_owned())
                    }
                    _=>None
                }
            };
            if let Some(delta)=chunk{
                if partial.len()+delta.len()>LIMIT{return Err(INVALID.into())}
                partial.push_str(delta);
                if last.is_none_or(|s|s.elapsed()>=Duration::from_millis(240))&&let Some(news)=progress(&partial){
                    preview(news);last=Some(Instant::now())
                }
            }
        }
        Err(if closed.load(Ordering::Acquire){STOPPED}else if start.elapsed().as_secs()>=seconds{SLOW}else{INVALID}.into())
    }

    /// Everything the program has started ends with it.
    fn end(&mut self){let _=self.child.kill();let _=self.child.wait();self.tree=None;}
}
impl Drop for Client{fn drop(&mut self){self.end()}}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn the_owners_instructions_need_an_isolated_thread(){
        let home=env::temp_dir().join(format!("labtwin-codex-home-{}",std::process::id()));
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
    #[test]fn a_step_is_shown_while_it_is_written(){
        let answer=r#"{"action":"answer","to":12,"files":["图 1.png"],"say":"","value":"第一\"项\n第二"#;
        assert_eq!(progress(answer),Some(json!({"action":"answer","to":12,"files":["图 1.png"],"lines":2,"text":"第一\"项\n第二"})));
        let script=r#" { "action" : "shell","to":0,"files":[],"say":"我先算能级","value":"import secret\nprint(1)"#;
        assert_eq!(progress(script),Some(json!({"action":"shell","to":0,"say":"我先算能级","lines":2})));
        assert_eq!(progress(r#"{"action":"answer","files":["a.p"#),Some(json!({"action":"answer","to":0})));
        // A step that is cut anywhere never shows more than its public parts.
        for text in [answer,script]{for end in (0..text.len()).filter(|n|text.is_char_boundary(*n)){
            if let Some(v)=progress(&text[..end]){
                assert!(ACTIONS.contains(&v["action"].as_str().unwrap())&&!v.to_string().contains("secret"));
                // Nor is a step ever shown under the message of a number that is not complete.
                assert_eq!(v["to"],if text==answer{12}else{0});
            }
        }}
        for raw in [r#"{"act"#,r#"{"action":"sh"#,r#"{"action":"run","value":"x"}"#,"import os",r#"["action"]"#]{assert_eq!(progress(raw),None)}
        for text in ["<think>a","{\\\"tool\\\":1}","MEDIA:/x"]{
            assert_eq!(progress(&format!(r#"{{"action":"answer","files":[],"value":"{text}"}}"#)).unwrap().get("text"),None,"{text}");
        }
    }
}
