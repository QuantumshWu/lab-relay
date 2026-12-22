//! Model transport for visible Hermes responses and for every Codex turn. A tool
//! request, delegation, private working note or JSON envelope is never a display delta.
use super::*;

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
    let public=|key:&str|step[key].as_str().map(str::trim).filter(|s|!s.is_empty()&&!s.starts_with(['{','['])&&!s.contains("<think")&&
        !s.contains("MEDIA:")&&!workspace::looks_private(s)).map(|s|s.chars().take(6000).collect::<String>());
    let mut news=json!({"action":action});
    if let Some(s)=public("say"){news["say"]=json!(s)}
    if let Some(value)=step["value"].as_str(){
        news["lines"]=json!(value.lines().count());
        // The list of files is complete once the answer itself has begun.
        if action=="answer"{news["files"]=step["files"].clone();if let Some(s)=public("value"){news["text"]=json!(s)}}
    }
    Some(news)
}

fn send(w:&mut impl Write,v:Value)->Res<()>{
    writeln!(w,"{v}").and_then(|_|w.flush()).map_err(|_|INVALID.into())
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

pub(super) fn generate(mut cmd:Command,codex:bool,input:&str,media:&[Value],settings:&Value,
        closed:&AtomicBool,seconds:u64,preview:&dyn Fn(Value))->Res<String>{
    let cwd=work()?;
    let mut child=cmd.current_dir(&cwd).stdin(Stdio::piped()).stdout(Stdio::piped())
        .stderr(Stdio::piped()).spawn().map_err(|_|LAUNCH)?;
    let owner=match crate::jobs::contain(&child){
        Ok(h)=>h,Err(_)=>{let _=child.kill();let _=child.wait();return Err(LAUNCH.into())}
    };
    let err=stream(child.stderr.take().ok_or(INVALID)?);
    let mut writer=child.stdin.take().ok_or(INVALID)?;
    let output=child.stdout.take().ok_or(INVALID)?;
    let (tx,rx)=mpsc::sync_channel(96);
    thread::spawn(move||{
        let mut reader=BufReader::new(output);
        while let Ok(Some(msg))=read_frame(&mut reader){
            if tx.send(msg).is_err(){break}
        }
    });
    let start=Instant::now();
    let result=(||->Res<String>{
        let mut stdin=if codex{
            send(&mut writer,json!({"id":1,"method":"initialize","params":{
                "clientInfo":{"name":"labrelay","title":"LabTwin","version":env!("CARGO_PKG_VERSION")},
                "capabilities":{"experimentalApi":true,"requestAttestation":false}}}))?;
            Some(writer)
        }else{
            if media.is_empty(){writer.write_all(input.as_bytes()).map_err(|_|INVALID)?;}
            else{send(&mut writer,json!({"type":"user","message":{"role":"user","content":parts(false,input,media)},
                "parent_tool_use_id":null,"session_id":"labtwin"}))?;}
            drop(writer);None
        };
        let mut partial=String::new();
        let mut completed=None;
        let mut last=None::<Instant>;
        let mut primary=String::new();
        while !closed.load(Ordering::Acquire)&&start.elapsed().as_secs()<seconds{
            let msg=match rx.recv_timeout(Duration::from_millis(100)){
                Ok(v)=>v,Err(mpsc::RecvTimeoutError::Timeout)=>continue,
                Err(_)=>break,
            };
            let chunk:Option<&str>=if let Some(w)=stdin.as_mut(){
                if msg.get("error").is_some(){return Err(cli::failure(&msg["error"].to_string()))}
                if msg.get("id").is_some()&&msg.get("method").is_some(){
                    // No local tools, approvals, permissions or external inputs.
                    send(w,json!({"id":msg["id"],"error":{"code":-32601,"message":"No tools available"}}))?;
                    continue
                }
                match msg["id"].as_u64(){
                    Some(1)=>{
                        send(w,json!({"method":"initialized","params":{}}))?;
                        let mut params=json!({"cwd":cwd,"ephemeral":true,"approvalPolicy":"never",
                            "sandbox":"read-only","environments":[],"dynamicTools":[],"isolatedDynamicTools":true,
                            "baseInstructions":"Provide a single structured model response for Hermes.",
                            "developerInstructions":"Do not perform external actions. Only return the requested JSON.",
                            "config":{"project_doc_max_bytes":0,"web_search":"disabled"}});
                        let mut prefs=settings.clone();
                        if prefs.is_object(){prefs["access"]=Value::Null}
                        crate::preferences::codex(&mut params,&prefs);
                        send(w,json!({"id":2,"method":"thread/start","params":params}))?;
                        continue
                    }
                    Some(2)=>{
                        if exposed(&msg["result"],crate::materials::home("codex")){return Err(OLD_CODEX.into())}
                        primary=msg["result"]["thread"]["id"].as_str().ok_or(INVALID)?.to_owned();
                        send(w,json!({"id":3,"method":"turn/start","params":{"threadId":primary,
                            "input":parts(true,input,media),"outputSchema":shape()}}))?;
                        continue
                    }
                    _=>()
                }
                let p=&msg["params"];
                if p["threadId"].as_str().is_some_and(|id|id!=primary){continue}
                match msg["method"].as_str(){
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
                match msg["type"].as_str(){
                    Some("stream_event") if msg["parent_tool_use_id"].is_null()&&
                        msg["event"]["delta"]["type"]=="text_delta"=>msg["event"]["delta"]["text"].as_str(),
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
    })();
    let _=child.kill();let _=child.wait();drop(owner);
    if result.as_ref().err().is_some_and(|s|s==INVALID){
        // The pipe ends shortly after the process tree.
        for _ in 0..50{if err.is_finished(){break}thread::sleep(Duration::from_millis(20));}
        let diagnostic=if err.is_finished(){err.join().unwrap_or_default()}else{vec![]};
        if !diagnostic.is_empty(){return Err(cli::failure(&String::from_utf8_lossy(&diagnostic)))}
    }
    result
}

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
    #[test]fn a_step_is_shown_while_it_is_written(){
        let answer=r#"{"action":"answer","covers":[2],"files":["图 1.png"],"say":"","value":"第一\"项\n第二"#;
        assert_eq!(progress(answer),Some(json!({"action":"answer","files":["图 1.png"],"lines":2,"text":"第一\"项\n第二"})));
        let script=r#" { "action" : "shell","covers":[],"files":[],"say":"我先算能级","value":"import secret\nprint(1)"#;
        assert_eq!(progress(script),Some(json!({"action":"shell","say":"我先算能级","lines":2})));
        assert_eq!(progress(r#"{"action":"answer","covers":[],"files":["a.p"#),Some(json!({"action":"answer"})));
        // A step that is cut anywhere never shows more than its public parts.
        for text in [answer,script]{for end in (0..text.len()).filter(|n|text.is_char_boundary(*n)){
            if let Some(v)=progress(&text[..end]){assert!(ACTIONS.contains(&v["action"].as_str().unwrap())&&!v.to_string().contains("secret"))}
        }}
        for raw in [r#"{"act"#,r#"{"action":"sh"#,r#"{"action":"run","value":"x"}"#,"import os",r#"["action"]"#]{assert_eq!(progress(raw),None)}
        for text in ["<think>a","{\\\"tool\\\":1}","MEDIA:/x"]{
            assert_eq!(progress(&format!(r#"{{"action":"answer","files":[],"value":"{text}"}}"#)).unwrap().get("text"),None,"{text}");
        }
    }
}
