//! Use the public app-server MCP client when this installation exposes the
//! desktop history tools. No turn/start, model request, or configuration changes.
use super::*;
use std::{process::{Child,ChildStdin},sync::{mpsc,atomic::{AtomicBool,Ordering}},time::{Duration,Instant},os::windows::io::OwnedHandle};
const UNAVAILABLE:&str="当前 Codex 客户端未提供 ChatGPT 历史接口。";
static CLIENT:Mutex<Option<Client>>=Mutex::new(None);
static BUSY:AtomicBool=AtomicBool::new(false);
static READY:AtomicBool=AtomicBool::new(false);
struct Client{
    child:Child, _group:OwnedHandle,
    input:ChildStdin, events:mpsc::Receiver<Value>, thread:String, seq:u64, can_list:bool, can_projects:bool
}
impl Drop for Client{
    fn drop(&mut self){let _=self.child.kill();let _=self.child.wait();}
}
impl Client{
    fn send(&mut self,v:Value)->Res<()>{
        writeln!(&mut self.input,"{v}").and_then(|_|self.input.flush()).map_err(|_|UNAVAILABLE.into())
    }
    fn rpc(&mut self,method:&str,params:Value,timeout:u64,cancelled:&dyn Fn()->bool)->Res<Value>{
        self.seq+=1;
        let id=self.seq;
        self.send(json!({"id":id,"method":method,"params":params}))?;
        let start=Instant::now();
        while start.elapsed()<Duration::from_secs(timeout)&&!cancelled(){
            match self.events.recv_timeout(Duration::from_millis(150)){
                Ok(mut v) if v["id"]==id&&v.get("method").is_none()=>{
                    if !v["result"].is_object(){return Err(UNAVAILABLE.into())}
                    return Ok(v["result"].take())
                }
                Ok(v) if v["method"].is_string()&&v.get("id").is_some()=>{
                    self.send(json!({"id":v["id"],"error":{"code":-32601,"message":"No interactive approvals in the history reader"}}))?
                }
                Ok(_)|Err(mpsc::RecvTimeoutError::Timeout)=>{}
                Err(_)=>break,
            }
        }
        Err(UNAVAILABLE.into())
    }
    fn open()->Res<Self>{
        let home=crate::data()?;
        let mut cmd=crate::cli::history_client()?;
        let mut child=cmd.current_dir(&home).args(["app-server","--stdio"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_|UNAVAILABLE)?;
        let group=match crate::jobs::contain(&child){Ok(g)=>g,Err(e)=>{let _=child.kill();let _=child.wait();return Err(e)}};
        let input=child.stdin.take().ok_or(UNAVAILABLE)?;
        let output=child.stdout.take().ok_or(UNAVAILABLE)?;
        let (tx,events)=mpsc::sync_channel(24);
        std::thread::spawn(move||{
            let mut reader=BufReader::new(output);
            let mut line=Vec::new();
            loop{
                line.clear();
                if reader.by_ref().take(16*1024*1024).read_until(b'\n',&mut line).unwrap_or_default()==0||!line.ends_with(b"\n"){break}
                if let Ok(v)=serde_json::from_slice::<Value>(&line)&&v.get("id").is_some()&&tx.send(v).is_err(){break}
            }
        });
        let mut client=Self{child,_group:group,input,events,thread:String::new(),seq:0,can_list:false,can_projects:false};
        client.rpc("initialize",json!({"clientInfo":{"name":"labtwin","title":"LabTwin","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}}),5,&||false)?;
        client.send(json!({"method":"initialized","params":{}}))?;
        let v=client.rpc("thread/start",json!({"cwd":home,"ephemeral":true,"sandbox":"read-only","approvalPolicy":"never","dynamicTools":[]}),8,&||false)?;
        client.thread=v["thread"]["id"].as_str().ok_or(UNAVAILABLE)?.to_owned();
        let s=client.rpc("mcpServerStatus/list",json!({"threadId":client.thread,"serverName":"codex_app","detail":"full"}),8,&||false)?;
        let server=s["data"].as_array().into_iter().flatten().find(|s|s["name"]=="codex_app"&&s["runtimeStatus"]!="disabled").ok_or(UNAVAILABLE)?;
        let tools=server["tools"].as_object().ok_or(UNAVAILABLE)?;
        if !tools.contains_key("read_thread"){return Err(UNAVAILABLE.into())}
        client.can_list=tools.contains_key("list_threads");
        client.can_projects=tools.contains_key("list_projects");
        Ok(client)
    }
    fn call(&mut self,name:&str,args:Value,cancelled:&dyn Fn()->bool)->Res<Value>{
        if !matches!(name,"list_threads"|"list_projects"|"read_thread"){return Err(UNAVAILABLE.into())}
        let mut r=self.rpc("mcpServer/tool/call",json!({"threadId":self.thread,"server":"codex_app","tool":name,"arguments":args}),75,cancelled)?;
        if r["isError"]==true{return Err("桌面端拒绝或未能读取这条记录。".into())}
        if r["structuredContent"].is_object(){return Ok(r["structuredContent"].take())}
        let text=r["content"].as_array().into_iter().flatten().find(|s|s["type"]=="text").and_then(|v|v["text"].as_str()).ok_or(UNAVAILABLE)?;
        serde_json::from_str(text).map_err(|_|UNAVAILABLE.into())
    }
    fn read(&mut self,id:&str,cancelled:&dyn Fn()->bool)->Res<Value>{
        let mut seen=BTreeSet::new();
        let mut turns=vec![];
        let mut cursor=String::new();
        loop{
            if !seen.insert(cursor.clone()){return Err("会话分页重复，未使用不完整正文。".into())}
            let mut args=json!({"threadId":id,"includeTurns":true,"includeOutputs":false,"turnLimit":10,"itemLimit":100,"maxOutputCharsPerItem":20000});
            if !cursor.is_empty(){args["cursor"]=json!(cursor)}
            let mut d=self.call("read_thread",args,cancelled)?;
            if d["thread"]["id"]!=id||d["thread"]["kind"]!="chatgpt"||d["page"]["nextItemCursor"].is_string(){return Err("桌面端没有返回完整的目标会话。".into())}
            let forward=d["page"]["order"]=="oldest_first";
            let page=d["turns"].as_array_mut().ok_or(UNAVAILABLE)?;
            if forward{page.reverse()}
            turns.append(page);
            cursor=d["page"]["nextCursor"].as_str().or_else(||d["nextCursor"].as_str()).unwrap_or("").to_owned();
            if cursor.is_empty(){
                if d["page"]["hasMore"]==true{return Err("桌面端未返回下一页。".into())}
                break
            }
        }
        let mut mapping=json!({});
        let mut parent=Value::Null;let mut seq=0;
        for t in turns.iter().rev(){
            for m in t["items"].as_array().into_iter().flatten(){
                if m["hidden"]==true||m["isHidden"]==true||m["phase"]=="commentary"{continue}
                let user=match m["type"].as_str(){Some("userMessage")=>true,Some("agentMessage")=>false,_=>continue};
                let mut text=String::new();
                plain_parts(if user{&m["content"]}else{&m["text"]},&mut |s|{if !text.is_empty(){text.push('\n')}text.push_str(s)});
                if m["truncated"]==true||m["textTruncated"]==true||m["contentTruncated"]==true||text.chars().count()==20000{
                    return Err("桌面端截断了原文，本条未纳入。".into())
                }
                if text.is_empty(){continue}
                seq+=1;
                let n=seq.to_string();
                mapping[&n]=json!({"parent":parent,"message":{"author":{"role":if user{"user"}else{"assistant"}},"content":{"parts":[text]}}});
                parent=json!(n);
            }
        }
        Ok(json!({"conversation_id":id,"current_node":parent,"mapping":mapping}))
    }
}

pub(crate) fn start(){
    if ready()||BUSY.swap(true,Ordering::AcqRel){return}
    std::thread::spawn(||{
        if let Ok(c)=Client::open()&&let Ok(mut guard)=CLIENT.lock(){
            *guard=Some(c);
            READY.store(true,Ordering::Release);
        }
        BUSY.store(false,Ordering::Release);
    });
}
pub(crate) fn ready()->bool{
    if !READY.load(Ordering::Acquire){return false}
    let Ok(mut g)=CLIENT.try_lock()else{return true};
    if g.as_mut().is_some_and(|c|matches!(c.child.try_wait(),Ok(None))){return true}
    READY.store(false,Ordering::Release);*g=None;false
}
pub(crate) fn connecting()->bool{BUSY.load(Ordering::Acquire)}
pub(super) fn read(id:&str,cancelled:&dyn Fn()->bool)->Res<Value>{
    let mut g=CLIENT.lock().map_err(|_|UNAVAILABLE)?;
    let client=g.as_mut().ok_or(UNAVAILABLE)?;
    client.read(id,cancelled)
}


pub(super) fn catalog()->Res<Value>{
    let mut g=CLIENT.lock().map_err(|_|UNAVAILABLE)?;
    let client=g.as_mut().ok_or(UNAVAILABLE)?;
    if !client.can_list{return Err(UNAVAILABLE.into())}
    let mut groups=BTreeMap::new();
    let mut entries:BTreeMap<String,Value>=BTreeMap::new();
    if client.can_projects&&let Ok(data)=client.call("list_projects",json!({}),&||false){
        for p in data["projects"].as_array().into_iter().flatten(){
            let kind=value(p,"projectKind").to_ascii_lowercase();
            if (kind.contains("chatgpt")||kind.contains("private"))&&let Some(id)=p["projectId"].as_str(){
                groups.insert(id.to_owned(),value(p,"label"));
            }
        }
    }
    for project in std::iter::once(None).chain(groups.keys().map(Some)){
        for archived in [false,true]{
            let mut cursor=String::new();
            let mut seen=BTreeSet::new();
            loop{
                if !seen.insert(cursor.clone()){return Err("标题分页重复，保留上次目录。".into())}
                let mut args=json!({"mode":"history","source":"chatgpt","limit":50,"archived":archived});
                if let Some(id)=project{args["projectId"]=json!(id)}
                if !cursor.is_empty(){args["cursor"]=json!(cursor)}
                let d=client.call("list_threads",args,&||false)?;
                for v in d["threads"].as_array().ok_or(UNAVAILABLE)?{
                    if v["kind"].as_str().is_some_and(|k|k!="chatgpt"){continue}
                    let Some(id)=identity(v)else{continue};
                    let group=v["projectId"].as_str().or(project.map(|k|k.as_str())).and_then(|id|groups.get(id)).cloned().unwrap_or_default();
                    let updated=when(&v["updatedAt"]).or_else(||when(&v["createdAt"])).unwrap_or(0);
                    let old=entries.entry(id.clone()).or_default();
                    if old.is_null()||old["updated"].as_u64().unwrap_or(0)<updated{
                        let name=if group.is_empty(){value(old,"project")}else{group};
                        *old=json!({"id":id,"title":value(v,"title"),"updated":updated,"project":name,"archived":archived,"work":v["isWork"]==true});
                    }else if !group.is_empty(){old["project"]=json!(group)}
                }
                cursor=d["nextCursor"].as_str().unwrap_or("").to_owned();
                if cursor.is_empty(){break}
            }
        }
    }
    Ok(json!({"entries":entries.into_values().collect::<Vec<_>>(),"partial":0}))
}
