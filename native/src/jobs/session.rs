//! Bidirectional local CLI sessions. The vendor, not LabTwin, supplies the
//! user's configured tools and permission policy. stdio carries JSON frames.
use super::*;
use std::{io::{BufRead,BufReader},process::ChildStdin,sync::mpsc};
use serde_json::Map;

const LIMIT:usize=12*1024*1024;

/// Only sealed, redacted lines advance the byte cursor. The last line is
/// always replaced so a credential spanning two deltas is checked as a whole.
#[derive(Default)]
pub(super) struct Preview{
    epoch:u64, lines:String, tail:String, closed:bool,
}
impl Preview{
    fn clear(&mut self){
        self.epoch+=1;self.lines.clear();self.tail.clear();self.closed=false;
    }
    fn append(&mut self,text:&str){
        if self.closed{self.clear()}
        for part in text.split_inclusive('\n'){
            if let Some(line)=part.strip_suffix('\n'){
                self.tail.push_str(line);
                self.lines.push_str(&crate::output::public_line(&self.tail));
                self.lines.push('\n');self.tail.clear();
            }else{self.tail.push_str(part)}
        }
    }
    pub(super) fn since(&self,request:&Value)->Value{
        let offset=request["offset"].as_u64().unwrap_or(0) as usize;
        let from=if request["epoch"]==self.epoch&&self.lines.is_char_boundary(offset){offset}else{0};
        json!({"epoch":self.epoch,"from":from,"next":self.lines.len(),"append":&self.lines[from..],
            "tail":crate::output::public_line(&self.tail)})
    }
}

enum Frame { Message(Value), End, Bad }
struct Wire{
    input:ChildStdin,
    queue:mpsc::Receiver<Frame>,
}
impl Wire{
    fn from_child(p:&mut Child,job:&Session)->Res<Self>{
        let session=Arc::downgrade(job);
        let input=p.stdin.take().ok_or("无法发送指令给本机助手。")?;
        let output=p.stdout.take().ok_or("无法接收助手的进度。")?;
        let (tx,queue)=mpsc::sync_channel(128);
        thread::spawn(move||{
            let mut reader=BufReader::new(output);
            let mut buf=Vec::new();
            loop{
                buf.clear();
                let n=reader.by_ref().take(LIMIT as u64+1).read_until(b'\n',&mut buf);
                if n.is_err()||matches!(n,Ok(0)){break}
                if buf.len()>LIMIT{let _=tx.send(Frame::Bad);break}
                if let Ok(v)=serde_json::from_slice::<Value>(&buf) {
                    if tx.send(Frame::Message(v)).is_err(){return}
                }
            }
            if let Some(job)=session.upgrade(){
                job.disconnected.store(true,std::sync::atomic::Ordering::Release);
                job.wake.notify_all();
            }
            let _=tx.send(Frame::End);
        });
        Ok(Self{input,queue})
    }
    fn send(&mut self,v:&Value)->Res<()>{
        let mut b=serde_json::to_vec(v).map_err(|_|"本机消息编码失败。")?;
        b.push(b'\n');
        self.input.write_all(&b).and_then(|_|self.input.flush()).map_err(|_|"助手会话已关闭。".into())
    }
    fn result(&mut self,id:&Value,v:Value)->Res<()>{self.send(&json!({"id":id,"result":v}))}
}
fn label(s:&str,n:usize)->String{crate::output::clean(s).chars().take(n).collect()}

fn text_input(text:&str)->Value{json!([{"type":"text","text":text,"text_elements":[]}])}
/// A study works on files with the client's own tools. Of the window it needs only the question to the owner.
fn dynamics(study:bool,planning:bool)->Vec<Value>{
    let tools=if planning{bridge::plan_tools()}else{bridge::tools()};
    tools.iter().filter(|t|!study||t["name"]=="ask_user").map(|t|json!({"type":"function","name":format!("labrelay_{}",field(t,"name")),
        "description":t["description"],"inputSchema":t["inputSchema"],"deferLoading":false})).collect()
}
fn initial_request()->Value{
    json!({"id":1,"method":"initialize","params":{
        "clientInfo":{"name":"labrelay","title":"LabTwin","version":env!("CARGO_PKG_VERSION")},
        "capabilities":{"experimentalApi":true,"requiredHumanApproval":true,"requestAttestation":false}}})
}
fn thread_request(cwd:&std::path::Path,p:&Value)->Value{
    let mut req=json!({"id":2,"method":"thread/start","params":{"cwd":cwd,"ephemeral":true ,"dynamicTools":dynamics(p["study"]==true,p["planning"]==true)}});
    crate::preferences::codex(&mut req["params"],p);
    if p["planning"]==true{
        req["params"]["approvalPolicy"]=json!("never");
        req["params"]["sandbox"]=json!("read-only");
        req["params"]["config"]["project_doc_max_bytes"]=json!(0);
        req["params"]["config"]["web_search"]=json!("disabled");
    }
    req
}
fn claude_input(prompt:&str)->Value{
    json!({"type":"user","message":{"role":"user","content":[{"type":"text","text":prompt}]},"parent_tool_use_id":null})
}

fn denied(reason:&str)->Value {json!({"behavior":"deny","message":reason})}

/// Both clients have questions of their own. They are put to the owner one after the other.
/// Once nobody answers, the rest is left out.
fn put<'a>(job:&Job,questions:&'a Value,title:&str)->Vec<(&'a Value,Res<Value>)>{
    let mut replies=vec![];
    for q in questions.as_array().into_iter().flatten().filter(|q|q["isSecret"]!=true).take(12){
        let (options,details):(Vec<_>,Vec<_>)=q["options"].as_array().into_iter().flatten()
            .filter_map(|o|Some((o.as_str().or(o["label"].as_str())?,o["description"].as_str().unwrap_or_default()))).unzip();
        let reply=job.dispatch("ask_user",json!({"question":q[title],"options":options,"details":details}));
        let away=reply.as_ref().map_or_else(|e|e==super::NOBODY,|r|r["away"]==true);
        replies.push((q,reply));
        if away{break}
    }
    replies
}

fn gui_result(job:&Session,params:&Value)->Value {
    let name=field(params,"tool");
    let op=name.strip_prefix("labrelay_").unwrap_or("");
    let args=&params["arguments"];
    let res=if bridge::valid(op,args){job.dispatch(op,args.clone())}
        else {Err("本次窗口没有该工具或参数无效。请使用会话中列出的工具定义。".into())};
    let ok=res.is_ok();
    let text=match res{Ok(v)=>v.to_string(),Err(e)=>e};
    json!({"success":ok,"contentItems":[{"type":"inputText","text":text}]})
}

fn approval(job:&Session,question:&str,preview:&str)->bool{
    if job.cfg["unattended"]==true{return false}
    // Approval is never inferred from a chat answer. Show the exact request
    // locally (not in the transcript) or refuse if it cannot be safely shown.
    if preview.trim().is_empty()||preview.len()>96*1024||workspace::looks_private(preview) {
        job.log("error","权限请求缺少可核对的内容、过长或包含凭据。已拒绝，请助手改用本机安全输入。");
        return false
    }
    job.ask(json!({"type":"native","question":question,"preview":preview}))
        .is_ok_and(|a|a["approved"]==true)
}

fn codex_request(job:&Session,method:&str,p:&Value,changes:&std::collections::HashMap<String,String>)->Option<Value>{
    match method{
        "item/tool/call"=>Some(gui_result(job,p)),
        "item/commandExecution/requestApproval"|"item/fileChange/requestApproval"=>{
            let file=method.contains("fileChange");
            let mut details=Vec::new();
            let mut question=if file{"Codex 申请修改文件"}else{"Codex 申请执行命令"};
            if file{
                if let Some(v)=changes.get(&field(p,"itemId")){details.push(v.clone())}
                if let Some(root)=p["grantRoot"].as_str(){details.push(format!("授权目录（本会话）\n{root}"))}
            }else if p["networkApprovalContext"].is_object(){
                question="Codex 申请访问网络";
                details.push(p["networkApprovalContext"].to_string());
                if let Some(c)=p["command"].as_str(){details.push(c.to_string())}
            }else{
                if p["kind"]=="writeStdin"{question="Codex 申请向进程发送输入"}
                if let Some(c)=p["command"].as_str(){details.push(c.to_string())}
                if !details.is_empty()&&let Some(d)=p["cwd"].as_str(){details.push(format!("目录\n{d}"))}
            }
            if !p["additionalPermissions"].is_null(){details.push(format!("附加权限\n{}",p["additionalPermissions"]))}
            let exact=!details.is_empty();
            if let Some(why)=p["reason"].as_str(){details.insert(0,why.to_owned())}
            let allowed=p["availableDecisions"].as_array().is_none_or(|a|a.iter().any(|v|v=="accept"));
            let approved=allowed && exact && approval(job,question,&details.join("\n\n"));
            Some(json!({"decision":if approved{"accept"}else{"decline"}}))
        }
        "item/permissions/requestApproval"=>{
            let rights=&p["permissions"];
            let hint=format!("{}\n{}",field(p,"reason"),serde_json::to_string_pretty(rights).unwrap_or_default());
            let allow=rights.is_object()&&approval(job,"Codex 申请本轮临时权限",&hint);
            let grants=if allow{rights.clone()}else{json!({})};
            Some(json!({"permissions":grants,"scope":"turn"}))
        }
        "item/tool/requestUserInput"=>{
            let map=put(job,&p["questions"],"question").into_iter()
                .filter_map(|(q,r)|Some((field(q,"id"),json!({"answers":[r.ok()?["answer"]]})))).collect::<Map<_,_>>();
            Some(json!({"answers":map}))
        }
        "mcpServer/elicitation/request"=>{
            // Never relay login links, passwords or arbitrary forms as an approval.
            let form=p["requestedSchema"]["properties"].as_object().is_some_and(|v|v.is_empty());
            let allow=form&&approval(job,"外部工具请求确认",&format!("{}\n{}",field(p,"serverName"),field(p,"message")));
            if !form{job.log("error","外部工具要求专用表单或登录，请在该工具中完成。")}
            Some(if allow{json!({"action":"accept","content":{}})}else{json!({"action":"decline","content":null})})
        }
        _=>None
    }
}
fn claude_request(job:&Session,v:&Value)->Value{
    let p=&v["request"];
    let name=field(p,"tool_name");
    let input=&p["input"];
    let mut result=denied("未被本人批准，停止相关操作。");
    if p["subtype"]=="can_use_tool"&&input.is_object(){
        if name=="AskUserQuestion"{
            let map=put(job,&input["questions"],"question").into_iter()
                .filter_map(|(q,r)|Some((field(q,"question"),r.ok()?["answer"].clone()))).collect::<Map<_,_>>();
            if !map.is_empty(){
                let mut updated=input.clone();updated["answers"]=Value::Object(map);
                result=json!({"behavior":"allow","updatedInput":updated})
            }
        }else if !name.is_empty() && approval(job,&format!("Claude Code 申请使用 {name}"),
            &serde_json::to_string_pretty(input).unwrap_or_default()){
            result=json!({"behavior":"allow","updatedInput":input})
        }
    }
    json!({"type":"control_response","response":{"subtype":"success","request_id":v["request_id"],"response":result}})
}

impl Job{
    fn client_mode(&self,hint:&str,actual:&str)->Res<()>{
        let mut state=self.lock();
        state.ui["mode"]=json!(hint);
        state.push("cli",hint);
        let requested=field(&self.cfg["settings"],"access");
        if self.cfg["task"]=="distill"&&!matches!(requested.as_str(),""|"inherit")&&requested!=actual{
            if matches!(actual,"full"|"bypassPermissions")||requested=="readonly"&&actual=="workspace"{
                return Err("客户端实际权限高于所选范围，已停止本轮。请核对配置助手权限。".into())
            }
            let warning=if actual.is_empty(){"客户端未报告实际权限，请核对客户端设置。"}
                else if actual=="readonly"{"客户端实际为只读，窗口会代为保存已完成的章节。"}
                else{"客户端实际权限与选择不同，请核对本机助手设置。"};
            state.ui["modeWarning"]=json!(warning);
            state.push("cli",warning);
        }
        state.ui["notice"]=json!(hint);
        Ok(())
    }
    fn log(&self,kind:&str,text:&str){
        let mut s=self.lock();
        if !s.running||s.cancel{return}
        let safe=label(text,2000);
        if safe.is_empty(){return}
        s.ui["notice"]=json!(safe);s.push(kind,&safe);
    }
    fn message(&self,text:&str){
        let msg=label(text,6000);
        if msg.is_empty()||msg=="OK"||msg=="[SILENT]"{return}
        let mut st=self.lock();
        if st.running&&!st.cancel&&st.ui["lastText"]!=msg{
            st.ui["lastText"]=json!(msg);st.push("assistant",&msg);
            if self.cfg["task"]=="distill"{st.ui["notice"]=Value::Null;}
        }
        st.ui["draft"]=Value::Null;
    }
    fn delta(&self,partial:&str){
        let mut st=self.lock();
        if !st.running||st.cancel{return}
        st.ui["draft"]=json!(label(partial,6000));st.touch()
    }
    fn native_plan(&self,p:&Value){
        if self.cfg["task"]=="distill"{return}
        let Some(items)=p["plan"].as_array()else{return};
        let plan:Vec<_>=items.iter().take(24).map(|item|json!({"title":label(&field(item,"step"),160),
            "state":match item["status"].as_str(){Some("completed")=>"done",Some("inProgress")=>"running",_=>"pending"},
            "detail":""})).collect();
        if !plan.is_empty(){
            let mut s=self.lock();
            s.ui["steps"]=json!(plan);
            s.push("plan","已同步 Codex 的执行计划");s.persist()
        }
    }
    fn activity(&self,kind:&str,ok:Option<bool>,name:&str,exit:Option<i64>){
        if self.cfg["task"]=="distill"{
            let text=super::study::activity(self,kind,name);
            let mut s=self.lock();
            if !s.running||s.cancel{return}
            match ok{
                None=>{
                    s.ui["activity"]=json!(format!("正在{text}"));
                    s.ui["notice"]=s.ui["activity"].clone();
                    s.touch()
                }
                Some(done)=>{
                    s.ui["activity"]=Value::Null;
                    let result=if done{text}else if exit==Some(1)&&text.starts_with("检索相关记录"){
                        format!("{text}（未匹配或命令未成功）")
                    }else{format!("{text}未完成{}",exit.map(|c|format!("（退出码 {c}）")).unwrap_or_default())};
                    s.ui["notice"]=json!(if done{format!("已完成 · {result}")}else{result.clone()});
                    s.push(if done{"native"}else{"error"},&result);
                }
            }
            return
        }
        let mut s=self.lock();
        if !s.running||s.cancel{return}
        let caption=match kind{"command"=>"命令","file"=>"文件","search"=>"查阅",_=>"工具"};
        let state=match ok{None=>"开始",Some(true)=>"完成",Some(false)=>"未通过"};
        let mut short=label(name,360);
        // A Windows user path often redacts the entire command line. Report
        // the specific public operation, with no raw output or argument values.
        if kind=="command" && short.contains("〔已隐藏"){
            if let Some((_,desc))=[
                ("--prepare-image","准备并复核运行镜像"),("--verify-image","校验离线镜像"),
                ("--instance-status","核对实例、名单和容器归属"),("--check-host","检查 WSL、Docker 和 Compose"),
                ("guard.py --check","运行 Hermes 启动前检查"),("compose version","核对 Compose 版本"),
                ("--force-recreate","重建所选服务"),("docker","执行本机 Docker 命令")
            ].iter().find(|(tag,_)|name.contains(tag)){
                short=desc.to_string();
            }
        }
        let line=format!("{caption} · {state}{}  {short}",exit.map(|n|format!(" ({n})")).unwrap_or_default());
        s.ui["notice"]=json!(line);
        s.push(if ok==Some(false){"error"}else{"native"},&line);
        if ok==Some(true){s.acts.insert(format!("native:{kind}"));s.persist()}
    }
}


struct Progress{
    commands:std::collections::HashMap<String,String>,
    changes:std::collections::HashMap<String,String>,
    last:String,
    draft:String,
    seen_text:bool,
}
impl Progress{
    fn new()->Self{Self{commands:Default::default(),changes:Default::default(),last:String::new(),draft:String::new(),seen_text:false}}
    fn delta(&mut self,job:&Job,chunk:&str){
        if job.cfg["task"]=="distill"{
            super::study::delta(job,chunk);
            let mut st=job.lock();
            st.preview.append(chunk);st.touch();
            return
        }
        if self.draft.len() < 24000{
            self.draft.extend(chunk.chars().take(6000));
            job.delta(&self.draft);
        }
    }
    fn text(&mut self,job:&Job,text:&str){
        self.draft.clear();
        if text.trim().is_empty(){return}
        if job.cfg["task"]=="distill"{
            let manuscript=super::study::answer(job,text);
            {
                let mut s=job.lock();
                if manuscript{
                    if s.preview.lines.is_empty()&&s.preview.tail.is_empty(){s.preview.append(text)}
                    s.preview.closed=true;
                }else{s.preview.clear()}
                s.touch();
            }
            if manuscript{
                self.last="已收到项目草稿，正在整理可供选择的章节。".to_owned();
                self.seen_text=true;job.message(&self.last);return
            }
        }
        self.last=label(text,6000);self.seen_text=true;job.message(&self.last)
    }
    fn codex_item(&mut self,job:&Job,item:&Value,end:bool){
        let id=field(item,"id");
        let ok=if end{Some(item["status"]=="completed"||item["success"]==true)}else{None};
        match item["type"].as_str(){
            // Codex can ask while it goes on working. The answers reach it as a message of the owner.
            Some("agentMessage") if item["questions"].as_array().is_some_and(|q|!q.is_empty())=>if end{
                // Its text only repeats the questions. Nothing of it may stay in front of the next message.
                self.draft.clear();super::study::answer(job,"");
                {let mut s=job.lock();s.preview.clear();s.ui["draft"]=Value::Null;}
                let answers=put(job,&item["questions"],"title").into_iter()
                    .map(|(q,r)|format!("{}\n答：{}",field(q,"title"),r.map_or_else(|e|e,|v|field(&v,"answer")))).collect::<Vec<_>>();
                job.lock().incoming.push_back(answers.join("\n\n"));
            },
            Some("agentMessage") if end=>self.text(job,&field(item,"text")),
            Some("commandExecution")=>{
                let cmd=field(item,"command");
                let text=if cmd.is_empty(){self.commands.get(&id).cloned().unwrap_or_default()}else{cmd};
                if !end{self.commands.insert(id,text.clone());}else{self.commands.remove(&id);}
                let code=item["exitCode"].as_i64();
                if end&&code!=Some(0){
                    let output=field(item,"aggregatedOutput");
                    if output.contains("runtime provisioning")||output.contains("windows sandbox:"){
                        job.log("error","Windows 客户端的沙箱未就绪。请在本机客户端核对运行环境并重新打开向导。");
                    }
                }
                let text=if job.cfg["task"]=="distill"&&item["commandActions"].is_array(){
                    let mut with_actions=text;
                    for a in item["commandActions"].as_array().into_iter().flatten(){
                        with_actions.push_str(&format!(" {} {} {}",field(a,"type"),field(a,"path"),field(a,"name")));
                    }
                    with_actions
                }else{text};
                job.activity("command",if end{Some(code.map(|v|v==0).unwrap_or(ok==Some(true)))}else{None},&text,code);
            }
            Some("fileChange")=>{
                let items=item["changes"].as_array().into_iter().flatten()
                    .map(|e|field(e,"path")).collect::<Vec<_>>().join("\n");
                let preview=item["changes"].as_array().into_iter().flatten().map(|e|
                    format!("{}\n{}",field(e,"path"),e["diff"].as_str().unwrap_or("")))
                    .collect::<Vec<_>>().join("\n\n");
                if !end{self.changes.insert(id,preview);}else{self.changes.remove(&id);}
                job.activity("file",ok,&items,None)
            }
            Some("mcpToolCall")=>job.activity("tool",ok,&format!("{}/{}",field(item,"server"),field(item,"tool")),None),
            Some("webSearch")=>job.activity("search",ok,&field(item,"query"),None),
            _=>()
        }
    }
    fn claude_message(&mut self,job:&Job,event:&Value){
        let role=field(event,"type");
        if role=="assistant"&&event["message"]["role"]=="assistant"{
            let content=&event["message"]["content"];
            if let Some(t)=content.as_str(){self.text(job,t)}
            for block in content.as_array().into_iter().flatten(){
                if block["type"]=="text"{self.text(job,&field(block,"text"))}
                if block["type"]=="tool_use"{
                    let name=field(block,"name");
                    if name.starts_with("mcp__labrelay__"){continue}
                    let detail=match name.as_str(){
                         "Bash"|"PowerShell"=>field(&block["input"],"command"),
                         "Edit"|"Write"|"Read"=>field(&block["input"],"file_path"),
                         _=>String::new(),
                    };
                    let label=format!("{name} {detail}");
                    self.commands.insert(field(block,"id"),label.clone());
                    job.activity("tool",None,&label,None)
                }
            }
        }else if role=="user"{
            for block in event["message"]["content"].as_array().into_iter().flatten(){
                if block["type"]=="tool_result"&&let Some(label)=self.commands.remove(&field(block,"tool_use_id")){
                    job.activity("tool",Some(block["is_error"]!=true),&label,None)
                }
            }
        }
    }
}

fn next_turn(job:&Session,progress:&mut Progress)->Res<Option<String>>{
    let summary=progress.last.trim().to_string();
    let mut s=job.lock();
    if s.cancel||s.completed.is_some(){return Ok(None)}
    if !s.incoming.is_empty(){
        let text=s.incoming.drain(..).collect::<Vec<_>>().join("\n");
        s.push("delivery","补充要求已转入下一轮。");
        progress.last.clear();progress.seen_text=false;progress.draft.clear();
        return Ok(Some(text))
    }
    if job.cfg["task"]=="distill"&&(!summary.ends_with(['?','？'])||job.cfg["unattended"]==true){
        s.ui["summary"]=json!(summary);
        return Ok(None)
    }
    if !progress.seen_text{
        return Err("助手没有返回可读的结果，请查看活动记录后重试。".into())
    }
    // A normal message ending with a question is still a human turn, even
    // when an assistant chose not to use the dedicated GUI tool.
    let question=summary.ends_with(['?','？']);
    let connection=job.cfg["task"]=="connect";
    if question&&!connection{
        drop(s);
        let ans=if job.cfg["task"]=="distill"{
            // The question stands at the end of a long message.
            let from=summary.char_indices().rev().nth(2047).map_or(0,|(i,_)|i);
            let ans=job.dispatch("ask_user",json!({"question":&summary[from..],"options":["我来补充","暂时不确定"]}))?;
            // It was told before that there are no more questions in this round.
            if ans["over"].as_u64()>Some(1){job.lock().ui["summary"]=json!(summary);return Ok(None)}
            ans
        }else{job.ask(json!({"type":"question","question":summary,"source":"conversation"}))?};
        progress.last.clear();progress.seen_text=false;
        return Ok(Some(field(&ans,"answer")))
    }
    s.ui["summary"]=json!(summary);
    // Text alone can be an error, partial result, or advice. A successful
    // status requires complete_task even on a health check or knowledge task.
    s.completed=Some(false);
    if connection&&!s.has_answer{s.ui["summary"]=json!("助手已回复，但没有完成双向工具联调。请核对客户端与工具版本。")}
    if job.cfg["task"]=="deploy"&&job.cfg["chat"]!=true{s.ui["summary"]=json!("助手本轮已结束。飞书端的收发结果仍需本人核对。")}
    Ok(None)
}

fn current_stage(job:&Job,label:&str){
    let mut s=job.lock();s.ui["status"]=json!("running");
    s.ui["notice"]=json!(label);s.push("cli",label)
}
fn failed(v:&Value)->String{
    let text=field(v,"message");
    let safe=cli::failure(&text);
    if !text.is_empty()&&text.len()<240&&!text.contains(['<','>','\n','\r'])&&crate::output::clean(&text)==text&&!text.contains('{')&&!text.contains("://"){
        format!("{safe} {text}")
    }else{safe}
}
fn error_in(stderr:&Arc<Mutex<Vec<u8>>>)->String{
    let out=stderr.lock().unwrap();
    if out.is_empty(){"本地助手意外断开。请核对客户端与授权状态。".to_owned()}
    else{cli::failure(&String::from_utf8_lossy(&out))}
}
fn protocol(job:&Session,child:&mut Child,work:&std::path::Path,initial:&str)->Res<()>{
    let mut io=Wire::from_child(child,job)?;
    let err=super::tail(child.stderr.take().ok_or("助手缺少诊断流。")?);
    let codex=job.cfg["kind"]=="codex";
    let mut progress=Progress::new();
    let mut thread_id=String::new();
    let mut turn_id=String::new();
    let mut pending_turn=None;
    let mut last=Instant::now();
    let mut ended=None;
    let mut next_id=10u64;
    let mut steer=std::collections::HashMap::new();
    let mut ended_waiting_for_steer:Option<Instant>=None;
    let mut last_study=Instant::now();
    let mut stage=0u32;
    let mut initialized=false;
    let mut active=false;
    let mut first=Instant::now();
    if codex{
        let mut init=initial_request();
        if job.cfg["settings"]["access"]=="full"{init["params"]["capabilities"]["requiredHumanApproval"]=json!(false);}
        io.send(&init)?
    }
    else{io.send(&claude_input(initial))?;active=true}
    current_stage(job,if codex{"已启动本机 Codex，正在读取当前配置。"}else{"已启动本机 Claude Code，等待会话就绪。"});
    let mut handled=false;
    loop{
        // Handling a message can take long, a question to the owner above all. The silence starts after it.
        if std::mem::take(&mut handled){last=Instant::now();stage=0}
        if job.cfg["task"]=="distill"&&last_study.elapsed()>Duration::from_millis(1200){
            super::study::tick(job)?;last_study=Instant::now();
        }
        let (cancel,completed,waiting)={let s=job.lock();(s.cancel,s.completed.is_some(),!s.ui["pending"].is_null()||s.acting)};
        if cancel{
            if codex&&!turn_id.is_empty(){let _=io.send(&json!({"id":999999,"method":"turn/interrupt","params":{"threadId":thread_id,"turnId":turn_id}}));}
            if !codex{let _=io.send(&json!({"type":"control_request","request_id":"stop","request":{"subtype":"interrupt"}}));}
            return Ok(())
        }
        if completed && job.lock().handoff{return Ok(())}
        if completed&&ended.is_none(){ended=Some(Instant::now());}
        if ended.is_some_and(|t|Instant::now().duration_since(t)>Duration::from_secs(15)){return Ok(())}
        if !waiting&&!completed{
            if ended_waiting_for_steer.is_some_and(|t|t.elapsed()>Duration::from_secs(15)){
                return Err("未能确认助手收到本轮最后的补充要求。请核对任务状态后续办。".into())
            }
            // Codex supports steering an active turn. Claude receives queued
            // notes as a new user turn at the result boundary, in order.
            if codex && active && !turn_id.is_empty() && steer.is_empty(){
                let queued={
                    let mut s=job.lock();
                    let v=s.incoming.pop_front();
                    s.steering=v.is_some();
                    v
                };
                if let Some(text)=queued{
                    next_id+=1;
                    io.send(&json!({"id":next_id,"method":"turn/steer","params":{"threadId":thread_id,"expectedTurnId":turn_id,"input":text_input(&text)}}))?;
                    steer.insert(next_id,text);
                }
            }
            if last.elapsed()>Duration::from_secs(45)&&stage==0{
                job.log("cli","仍在等待助手响应。可查看详情、补充说明或停止任务。");stage=1
            }
            if !initialized&&first.elapsed()>Duration::from_secs(160){return Err(error_in(&err))}
        }else{last=Instant::now();first=last}
        let msg=match io.queue.recv_timeout(Duration::from_millis(110)){
            Ok(Frame::Message(v))=>v,
            Err(mpsc::RecvTimeoutError::Timeout)=>continue,
            Ok(Frame::Bad)=>return Err("本机助手返回了过大的事件，已停止本轮。".into()),
            _ if completed=>return Ok(()),
            _=>return Err(error_in(&err))
        };
        handled=true;
        if !codex{
            match msg["type"].as_str(){
                Some("control_request")=>{
                    let answer=claude_request(job,&msg);
                    io.send(&answer)?
                }
                Some("system") if msg["subtype"]=="init"=>{
                    initialized=true;
                    let client=label(&field(&msg,"model"),100);
                    let mode=label(&field(&msg,"permissionMode"),68);
                    let display=if mode.is_empty(){"未报告"}else{&mode};
                    job.client_mode(&format!("Claude Code · {client} · 权限模式 {display}"),&mode)?;
                }
                Some("stream_event") if job.cfg["task"]=="distill"&&msg["parent_tool_use_id"].is_null()=>{
                    let event=&msg["event"];
                    if event["type"]=="content_block_delta"&&event["delta"]["type"]=="text_delta"{
                        progress.delta(job,event["delta"]["text"].as_str().unwrap_or(""));
                    }
                }
                Some("assistant"|"user")=>{initialized=true;progress.claude_message(job,&msg)}
                Some("result")=>{
                    if msg["is_error"]==true{return Err(cli::failure(&msg.to_string()))}
                    if let Some(t)=msg["result"].as_str(){progress.text(job,t)}
                    if let Some(answer)=next_turn(job,&mut progress)?{io.send(&claude_input(&answer))?}
                    else{return Ok(())}
                }
                _=>()
            }
            continue
        }
        let p=&msg["params"];
        if let Some(method)=msg["method"].as_str(){
            if let Some(id)=msg.get("id"){
                if let Some(reply)=codex_request(job,method,p,&progress.changes){
                    io.result(id,reply)?
                }else{
                    job.log("error","本机 Codex 请求了当前窗口不支持的交互，未授权该操作。");
                    io.send(&json!({"id":id,"error":{"code":-32601,"message":"Unsupported client request"}}))?
                }
                continue
            }
            if let Some(id)=p["threadId"].as_str() && !thread_id.is_empty()&&id!=thread_id{continue}
            match method{
                "turn/started"=>{turn_id=field(&p["turn"],"id");active=true;}
                "turn/plan/updated"=>job.native_plan(p),
                "item/started"|"item/completed"=>progress.codex_item(job,&p["item"],method=="item/completed"),
                "item/agentMessage/delta"=>progress.delta(job,p["delta"].as_str().unwrap_or_default()),
                "error" if p["willRetry"]==true=>job.log("cli","Codex 正在重新连接模型服务。"),
                "error"=>job.log("error",&failed(&p["error"])),
                "turn/completed"=>{
                    if p["turn"]["status"]=="failed"{return Err(failed(&p["turn"]["error"]))}
                    if p["turn"]["status"]=="interrupted"{return Err("Codex 已中止本轮。".into())}
                    active=false;
                    if !steer.is_empty(){
                        ended_waiting_for_steer=Some(Instant::now());
                        continue
                    }
                    if let Some(text)=next_turn(job,&mut progress)?{
                        next_id+=1;
                        pending_turn=Some(next_id);
                        io.send(&json!({"id":next_id,"method":"turn/start","params":{"threadId":thread_id,"input":text_input(&text)}}))?;
                    }else{return Ok(())}
                }
                _=>()
            }
        }else if let Some(id)=msg["id"].as_u64(){
            let response=&msg["result"];
            if let Some(text)=steer.remove(&id){
                job.lock().steering=false;
                if msg.get("error").is_some(){
                    job.log("error","当前轮次已变化，将在下一轮追加入队说明。");
                    job.lock().incoming.push_front(text);
                    active=false;
                }else{job.log("delivery","Codex 已接收补充说明。")}
                if ended_waiting_for_steer.take().is_some(){
                    if let Some(text)=next_turn(job,&mut progress)?{
                        next_id+=1;
                        pending_turn=Some(next_id);
                        io.send(&json!({"id":next_id,"method":"turn/start","params":{"threadId":thread_id,"input":text_input(&text)}}))?;
                    }else{return Ok(())}
                }
                continue
            }
            if let Some(e)=msg.get("error"){return Err(failed(e))}
            match id{
                1=>{
                    io.send(&json!({"method":"initialized","params":{}}))?;
                    io.send(&thread_request(work,&job.cfg["settings"]))?
                }
                2=>{
                    initialized=true;
                    thread_id=field(&response["thread"],"id");
                    if thread_id.is_empty(){return Err("Codex 未返回有效会话。".into())}
                    let mode=label(&field(&response["sandbox"],"type"),72);
                    let approval=label(response["approvalPolicy"].as_str().unwrap_or("custom"),72);
                    let (actual,access)=match mode.as_str(){
                        "readOnly"|"read-only"=>("readonly","只读"),
                        "workspaceWrite"|"workspace-write"=>("workspace","工作区可写"),
                        "dangerFullAccess"|"danger-full-access"=>("full","完全访问"),
                        ""=>("","未报告"),
                        _=>("other",mode.as_str())
                    };
                    let hint=format!("Codex · {} · 本机权限 {access} · 审批 {approval}",label(&field(response,"model"),90));
                    job.client_mode(&hint,actual)?;
                    let prompt=if job.cfg["task"]=="distill"&&actual=="readonly"{
                        format!("{initial}\n本轮客户端只读。直接查阅清单中的原件，按约定在答复中依次输出本轮新增或修订的完整章节，不加外层代码围栏。窗口边接收边保存。")
                    }else{initial.to_owned()};
                    io.send(&json!({"id":3,"method":"turn/start","params":{"threadId":thread_id,"input":text_input(&prompt)}}))?;
                }
                _ if id==3||pending_turn==Some(id)=>{
                    turn_id=field(&response["turn"],"id");pending_turn=None;active=true
                }
                _=>()
            }
        }
    }
}

pub(super) fn run(job:&Session,work:&std::path::Path,initial:&str)->Res<()>{
    let ui=if job.cfg["kind"]=="claude"&&job.cfg["task"]!="distill"{
        let j=job.clone();
        Some(bridge::listen(move|op,v|j.dispatch(op,v))?)
    }else{None};
    job.lock().ready()?;
    let mut child=cli::spawn(&field(&job.cfg,"kind"),&field(&job.cfg,"custom"),work,ui.as_ref().map(|b|b.session.as_str()),&job.cfg["settings"])?;
    let _group=match contain(&child){Ok(h)=>h,Err(e)=>{let _=child.kill();let _=child.wait();return Err(e)}};
    let res=protocol(job,&mut child,work,initial);
    if child.try_wait().ok().flatten().is_none(){let _=child.kill();}
    let _=child.wait();
    res
}



#[cfg(test)]
mod tests {
    use super::*;
    fn pending(j:&Session)->Value{
        for _ in 0..200{
            let s=j.snapshot();
            if s["pending"].is_object(){return s}
            thread::sleep(Duration::from_millis(10));
        }
        panic!("missing question")
    }
    fn reply(j:&Session,s:&Value,approved:bool){
        j.answer(&json!({"run":s["run"],"nonce":s["pending"]["nonce"],"approved":approved})).unwrap();
    }

    #[test] fn inherits_cli_policy_with_auxiliary_ui_only(){
        let req=thread_request(std::path::Path::new("instance"),&Value::Null);
        let p=&req["params"];
        assert_eq!(p.as_object().unwrap().len(),3);
        assert!(p["ephemeral"]==true&&p["cwd"]=="instance");
        assert!(p["dynamicTools"].as_array().unwrap().iter().all(|t|
            field(t,"name").starts_with("labrelay_") && field(t,"name")!="labrelay_run_action"));
    }
    #[test]fn study_activity_keeps_the_operation_without_echoing_credentials(){
        let job=Job::new(json!({"task":"distill","kind":"codex"}));
        let command=r#"Get-Content -LiteralPath 'C:\Users\Someone\notes.md' # api_key=private"#;
        job.activity("command",None,command,None);
        assert!(job.snapshot()["events"].as_array().unwrap().is_empty());
        job.activity("command",Some(true),command,Some(0));
        job.activity("command",Some(false),"Select-String -Path C:/Users/Someone/secret",Some(2));
        let state=job.snapshot();
        let rows=state["events"].as_array().unwrap();
        assert_eq!(rows.len(),2);
        assert_eq!(rows[0]["text"],"查阅资料");
        assert_eq!(rows[1]["kind"],"error");
        assert!(rows[1]["text"].as_str().unwrap().contains("退出码 2"));
        for word in ["Someone","api_key","private","已隐藏","secret"]{assert!(!state.to_string().contains(word))}
    }
    #[test] fn codex_approval_is_specific_and_does_not_grant_future_calls(){
        let j=Job::new(json!({"task":"deploy","kind":"codex"}));
        for granted in [true,false]{
            let other=j.clone();
            let t=thread::spawn(move||codex_request(&other,"item/commandExecution/requestApproval",
                &json!({"command":"docker info","cwd":"test","availableDecisions":["accept","decline"]}),
                &Default::default()).unwrap());
            let s=pending(&j);
            assert!(field(&s["pending"],"preview").contains("docker info"));
            reply(&j,&s,granted);
            assert_eq!(t.join().unwrap()["decision"],if granted{"accept"}else{"decline"});
        }
        for request in [json!({}),json!({"command":"api_key=private-value"}),
            json!({"command":"docker info","availableDecisions":["decline"]})]{
            assert_eq!(codex_request(&j,"item/commandExecution/requestApproval",&request,&Default::default()).unwrap()["decision"],"decline");
        }
        assert!(!j.lock().safe_snapshot().to_string().contains("docker info"))
    }
    #[test] fn claude_decline_reaches_native_control_response(){
        let j=Job::new(json!({"task":"deploy","kind":"claude"}));
        let other=j.clone();
        let t=thread::spawn(move||claude_request(&other,&json!({"request_id":"test","request":{
            "subtype":"can_use_tool","tool_name":"Read","input":{"file_path":"sample.txt"}}})));
        let s=pending(&j);
        assert!(field(&s["pending"],"preview").contains("sample.txt"));
        reply(&j,&s,false);
        let out=t.join().unwrap();
        assert_eq!(out["response"]["request_id"],"test");
        assert_eq!(out["response"]["response"]["behavior"],"deny")
    }
    #[test] fn dropped_client_cannot_leave_a_live_consent_prompt(){
        let j=Job::new(json!({"task":"deploy","kind":"codex"}));
        let other=j.clone();
        let t=thread::spawn(move||approval(&other,"允许？","docker info"));
        let _s=pending(&j);
        j.disconnected.store(true,std::sync::atomic::Ordering::Release);
        j.wake.notify_all();
        assert!(!t.join().unwrap());
        assert!(j.snapshot()["pending"].is_null());
    }
    #[test] fn a_study_can_ask_and_nothing_else(){
        let names=|study,planning|dynamics(study,planning).iter().map(|t|field(t,"name")).collect::<Vec<_>>();
        assert_eq!(names(true,false),["labrelay_ask_user"]);
        assert!(names(false,false).len()>5);
    }
    #[test] fn codex_gets_the_answers_to_the_questions_it_asks_on_the_way(){
        let j=Job::new(json!({"task":"repair","kind":"codex"}));
        let other=j.clone();
        let t=thread::spawn(move||{
            let mut progress=Progress::new();
            let item=json!({"type":"agentMessage","id":"q","delivery":"async","phase":"final_answer","text":"先关哪个？\n- 光\n- 磁场",
                "questions":[{"title":"先关哪个？","options":["光",{"label":"磁场","description":"线圈有余流"}]},{"title":"为什么？"}]});
            progress.codex_item(&other,&item,false);
            assert!(other.snapshot()["pending"].is_null());
            progress.codex_item(&other,&item,true);
            next_turn(&other,&mut progress).unwrap()
        });
        for (question,answer) in [("先关哪个？","光"),("为什么？","怕漏光")]{
            let s=loop{let s=pending(&j);if s["pending"]["question"]==question{break s}};
            assert_eq!(s["pending"]["details"],if answer=="光"{json!(["","线圈有余流"])}else{json!([])});
            j.answer(&json!({"run":s["run"],"nonce":s["pending"]["nonce"],"answer":answer})).unwrap();
        }
        assert_eq!(t.join().unwrap().unwrap(),"先关哪个？\n答：光\n\n为什么？\n答：怕漏光");
    }
    #[test] fn late_input_goes_to_a_new_turn_before_a_report(){
        let j=Job::new(json!({"task":"repair","kind":"claude"}));
        let mut progress=Progress::new();
        progress.delta(&j,"working ");
        progress.delta(&j,"in progress");
        assert_eq!(j.snapshot()["draft"],"working in progress");
        progress.text(&j,"This is a partial reply.");
        j.lock().incoming.push_back("保留旧资料".to_owned());
        assert!(j.dispatch("complete_task",json!({"summary":"done","success":true})).is_err());
        assert_eq!(next_turn(&j,&mut progress).unwrap(),Some("保留旧资料".to_owned()));
        progress.text(&j,"未能核实状态");
        assert!(next_turn(&j,&mut progress).unwrap().is_none());
        j.finish(None);
        assert_eq!(j.snapshot()["status"],"blocked");
    }
    #[test] fn file_review_shows_the_exact_diff_only_in_the_temporary_dialog(){
        let j=Job::new(json!({"task":"repair","kind":"codex"}));
        let mut progress=Progress::new();
        progress.codex_item(&j,&json!({"type":"fileChange","id":"42","changes":[
            {"path":"note.txt","diff":"-one\n+two"}]}),false);
        let other=j.clone();
        let t=thread::spawn(move||codex_request(&other,"item/fileChange/requestApproval",
            &json!({"itemId":"42"}),&progress.changes));
        let s=pending(&j);
        assert!(field(&s["pending"],"preview").contains("-one\n+two"));
        reply(&j,&s,false);
        assert_eq!(t.join().unwrap().unwrap()["decision"],"decline");
        assert!(!j.snapshot().to_string().contains("+two"));
    }
}
