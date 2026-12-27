//! The MCP servers that are set up on this PC, as a hand of the main agent itself. The Codex or Claude Code of the owner holds
//! the connection to them. Its model takes no part, so a call costs no quota and only the time of the tool.
use super::*;
use base64::{Engine,engine::general_purpose::STANDARD};

/// So long the servers may take to start. What is not up by then is listed as it is.
const UP:Duration=Duration::from_secs(60);
/// So much of a list or of a result is shown at once.
const SHOWN:usize=48_000;
const FORM:&str="Write {\"op\":\"list\"}, {\"op\":\"call\",\"server\":\"...\",\"tool\":\"...\",\"arguments\":{}}, {\"op\":\"read\",\"server\":\"...\",\"uri\":\"...\"} or {\"op\":\"close\"}.";
const NO_READ:&str="Claude Code does not hand out resources here. Use a tool of the server that returns the data or saves it to a file, the agent codex if it is ready, or lab_computer.";
const SILENT:&str="This client does not say what its tools take. A call with arguments that do not fit returns the words of the server about it, and lab_computer knows them.";
const EARLIER:&str="Codex lists the tools that a server had when it connected. Those that a server shows later, for example after something was chosen there, can be called by the names it gives, and they are listed in a new connection after close if the server shows them at once.";
/// The end of a call says nothing about what it has set going in another program.
pub(super) const LEFT:&str="已不再等它的结果。它在别的程序或仪器上已经开始的事可能还在继续，请核对当前状态，需要时用这个服务自己的停止功能。";
pub(super) const KEPT:&str="Another call still runs through a connection. That one stays open.";

const UNSURE:&str="What the tool had begun may go on, so look at the present state before you repeat it. If the server has ended, or was set up only now, close first: a new connection starts it.";
/// So long a call that is stopped waits for the others that go through the same connection. Most of them take a moment.
const OTHERS:Duration=Duration::from_secs(4);

/// The conversations for which a connection is being opened right now.
static OPENING:Mutex<BTreeSet<String>>=Mutex::new(BTreeSet::new());
struct Opening<'a>(&'a str);
impl Drop for Opening<'_>{fn drop(&mut self){OPENING.lock().unwrap().remove(self.0);}}

/// One call through a client that rests. So long the client stays, and other calls go through it as well. `fresh`: it was
/// opened for this one. `id`: once it is out. `left`: it does not count any more.
struct Line{desk:Arc<Mutex<Desk>>,fresh:bool,id:String,left:bool}
impl Line{
    /// The connection that this conversation has already, or a new one. A client in which the server that is wanted has not
    /// come up is of no use: the device may have been taken then.
    fn find(order:&Order,server:&str,work:&Work)->Res<Self>{
        let folder=if order.folder.is_empty(){os::home().unwrap_or_default()}else{PathBuf::from(&order.folder)};
        let used=|desk:Arc<Mutex<Desk>>,fresh:bool|{work.runs(hold(&desk).tree.clone());Ok(Self{desk,fresh,id:String::new(),left:false})};
        let ready=||{
            let mut all=RESTING.lock().unwrap();
            let fits=|r:&Resting|r.serves(order)&&r.alive()&&{
                let d=hold(&r.desk);
                d.with[0]==order.client.0&&d.with[1]==order.client.1&&!d.down.contains_key(server)&&(order.folder.is_empty()||same(&d.folder,&folder))
            };
            let i=(0..all.len()).filter(|i|fits(&all[*i])).max_by_key(|i|all[*i].since)?;
            all[i].calls+=1;
            all[i].people.insert(order.person());
            Some(all[i].desk.clone())
        };
        if let Some(desk)=ready(){return used(desk,false)}
        // Two calls of a conversation that come at the same time get the same one.
        while !OPENING.lock().unwrap().insert(order.scope.clone()){
            if work.stopped(){return Err(STOPPED.into())}
            thread::sleep(Duration::from_millis(50));
        }
        let _opening=Opening(&order.scope);
        if let Some(desk)=ready(){return used(desk,false)}
        make_room(&order.scope);
        close(|r|!r.serves(order)||r.calls>0||r.alive()&&!hold(&r.desk).down.contains_key(server));
        let desk=Arc::new(Mutex::new(Desk::new(order,work)?));
        let mut r=Resting::new(order,desk.clone());
        r.calls=1;
        RESTING.lock().unwrap().push(r);
        watch();
        used(desk,true)
    }
    /// Ends the call that nobody waits for any more. That only goes together with the connection, which lets the servers close
    /// their devices. If other calls still go through it, it stays open until they are over. `force`: whatever calls. Returns
    /// what runs all the same.
    fn end(&mut self,force:bool)->Vec<String>{
        let start=Instant::now();
        loop{
            if !hold(&self.desk).wanted.contains_key(&self.id){return Vec::new()}
            let late=start.elapsed()>=OTHERS;
            let mut all=RESTING.lock().unwrap();
            let Some(i)=all.iter().position(|r|Arc::ptr_eq(&r.desk,&self.desk))else{return Vec::new()};
            // Of two that are stopped at the same time none waits for the other.
            if !std::mem::replace(&mut self.left,true){all[i].calls-=1}
            if all[i].calls==0||force&&late{
                all.remove(i);
                drop(all);
                let mut desk=hold(&self.desk);
                if force{desk.tree.end()}
                return desk.leave()
            }
            drop(all);
            if late{return Vec::new()}
            thread::sleep(Duration::from_millis(50));
        }
    }
    /// What the client answers. Whoever waits reads for all of them. None: not in time, or nobody wants to know any more.
    fn answer(&self,id:&str,limit:Option<Duration>,over:&mut dyn FnMut()->bool)->Asked{
        let start=Instant::now();
        loop{
            let enough=over()||limit.is_some_and(|l|start.elapsed()>=l);
            let mut desk=hold(&self.desk);
            if let Some(v)=desk.got.remove(id){return Ok(Some(v))}
            if enough{desk.forget(id);return Ok(None)}
            desk.next(Duration::from_millis(50))?;
            drop(desk);
            thread::sleep(Duration::from_millis(2));  // Somebody else may want to ask.
        }
    }
    /// Every server with its tools, as the client says it, once the one that is wanted has had its time to start, or all of
    /// them if none is named. `whole`: what Codex knows of their resources as well.
    fn servers(&self,server:&str,whole:bool,over:&mut dyn FnMut()->bool)->Res<Option<Vec<Value>>>{
        let start=Instant::now();
        let codex=hold(&self.desk).codex;
        loop{
            let mut all=Vec::new();
            let mut next=Value::Null;
            loop{
                let id={
                    let mut d=hold(&self.desk);
                    let input=if codex{json!({"threadId":d.thread,"detail":if whole{"full"}else{"toolsAndAuthOnly"},"cursor":next})}else{json!({})};
                    d.ask(if codex{"mcpServerStatus/list"}else{"mcp_status"},input)?
                };
                let Some(v)=self.answer(&id,Some(UP),over)?else{return if over(){Ok(None)}else{Err("电脑上的 MCP 没有及时回应。请稍后重试。".into())}};
                let v=v.map_err(|e|visible(&e))?;
                all.extend(v[if codex{"data"}else{"mcpServers"}].as_array().into_iter().flatten().cloned());
                next=v["nextCursor"].clone();
                if next.is_null(){break}
            }
            let state=|s:&Value|s[if codex{"runtimeStatus"}else{"status"}].as_str().unwrap_or("").to_owned();
            let late=start.elapsed()>=UP;
            let starts=|s:&Value|!late&&matches!(state(s).as_str(),"starting"|"pending");
            if !all.iter().any(|s|starts(s)&&(server.is_empty()||s["name"]==server)){
                let name=|s:&Value|s["name"].as_str().unwrap_or("").to_owned();
                let mut d=hold(&self.desk);
                d.known=all.iter().filter(|s|!starts(s)).map(name).collect();
                d.down=all.iter().filter(|s|state(s)=="failed").map(|s|(name(s),reason(s).unwrap_or("").to_owned())).collect();
                return Ok(Some(all))
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
    /// One tool with its arguments, or one resource. `go`: whether it may still begin.
    fn call(&mut self,ask:&Value,go:&dyn Fn()->bool,over:&mut dyn FnMut()->bool)->Asked{
        let own=|k:&str|ask[k].as_str().unwrap_or("").trim();
        let known=hold(&self.desk).known.contains(own("server"));
        if !known&&self.servers(own("server"),false,over)?.is_none()||!go(){return Ok(None)}
        let input=if ask["arguments"].is_object(){ask["arguments"].clone()}else{json!({})};
        let name=|k:&str|own(k).chars().map(|c|if c.is_ascii_alphanumeric()||"_-".contains(c){c}else{'_'}).collect::<String>();
        self.id={
            let mut d=hold(&self.desk);
            let (method,params)=match (own("op")=="read",d.codex){
                (true,true)=>("mcpServer/resource/read",json!({"threadId":d.thread,"server":own("server"),"uri":own("uri")})),
                (true,false)=>return Ok(Some(Err(NO_READ.into()))),
                (false,true)=>("mcpServer/tool/call",json!({"threadId":d.thread,"server":own("server"),"tool":own("tool"),"arguments":input})),
                (false,false)=>("mcp_call",json!({"tool":format!("mcp__{}__{}",name("server"),name("tool")),"arguments":input}))
            };
            d.ask(method,params)?
        };
        // A measurement can take hours.
        let id=self.id.clone();
        self.answer(&id,None,over)
    }
}
impl Drop for Line{
    fn drop(&mut self){
        let (alive,waits)={
            let mut d=hold(&self.desk);
            let start=Instant::now();
            // The answer to one that was left behind can be on its way.
            while d.wanted.values().any(|w|!w)&&start.elapsed()<Duration::from_millis(500)&&d.next(Duration::from_millis(50)).is_ok(){}
            (matches!(d.child.try_wait(),Ok(None)),d.wanted.values().all(|w|*w))
        };
        let mut all=RESTING.lock().unwrap();
        let Some(i)=all.iter().position(|r|Arc::ptr_eq(&r.desk,&self.desk))else{return};
        if !self.left{all[i].calls-=1}
        all[i].since=Instant::now();
        // A call that nobody waits for any more ends as soon as no other one needs the connection.
        let gone=(!alive||all[i].calls==0&&!waits).then(||all.remove(i));
        drop(all);
        drop(gone);
    }
}

/// Why a server has not come up, as Codex or as Claude Code says it.
fn reason(s:&Value)->Option<&str>{s["toolsError"].as_str().or(s["error"].as_str())}
/// The answer of the client to one request. None: the person has stopped it, or the right is gone.
type Asked=Res<Option<Res<Value>>>;
pub(super) fn serve(order:&Order,place:&Place,work:&Work,exit:&mut Value)->Res<Value>{
    let ask:Value=serde_json::from_str(&order.text).unwrap_or(Value::Null);
    let own=|k:&str|ask[k].as_str().unwrap_or("").trim();
    let (server,tool,uri)=(own("server"),own("tool"),own("uri"));
    *exit=json!("done");
    let what=match own("op"){
        "close"=>{
            let mut kept=false;
            let gone=out(|r|{
                let own=r.scope==order.scope;
                kept|=own&&r.calls>0;
                !own||r.calls>0
            });
            let mut v=json!({"closed":gone.len()});
            if kept{v["note"]=json!(KEPT)}
            left(&mut v,gone.iter().flat_map(|r|hold(&r.desk).leave()).collect());
            return Ok(v)
        }
        op@("list"|"call"|"read") if op=="list"||!server.is_empty()&&!(if op=="call"{tool}else{uri}).is_empty()=>op,
        _=>{*exit=json!("failed");return Ok(json!({"error":FORM}))}
    };
    let mut line=match found(Line::find(order,server,work),work,exit)?{Ok(l)=>l,Err(v)=>return Ok(v)};
    // The client can take long to start.
    if let Some(v)=order.off(work,exit)?{return Ok(v)}
    let mut right=Right::of(order);
    *exit=json!("failed");
    let mut over=||right.gone()||work.stopped();
    let answer=if what=="list"{line.servers(server,!server.is_empty(),&mut over)?.map(|all|Ok(listed(&all,server,own("find"),!hold(&line.desk).codex)))}else{
        // What is read is called like the end of its uri.
        let name=if what=="call"{tool}else{uri.split(['?','#']).next().unwrap_or("").trim_end_matches('/').rsplit('/').next().unwrap_or("")};
        work.show(json!({"words":[],"doing":shown(&activity(&format!("{server} · {name}"),&ask["arguments"]))}));
        line.call(&ask,&||!work.stopped()&&order.still(),&mut over)?.map(|r|r.map(|r|outcome(&r,name,place)))
    };
    let mut v=match answer{
        None if line.id.is_empty()=>return Ok(order.off(work,exit)?.unwrap_or_else(||stopped(NOT_YET))),
        None=>{
            // Without the right nothing of it goes on, whatever else calls.
            let gone=right.gone();
            let still=line.end(gone);
            if gone{*exit=json!("revoked");return Err(REVOKED.into())}
            *exit=json!("stopped");
            let mut v=stopped(LEFT);
            left(&mut v,still);
            v
        }
        Some(Ok(v))=>{if v["error"].is_null(){*exit=json!("done")}v}
        Some(Err(why)) if what=="read"=>json!({"error":visible(&why)}),
        Some(Err(why))=>{
            let d=hold(&line.desk);
            let from=if d.codex{"This comes from the client, not from the tool."}else{"This comes from the tool or from the client that calls it."};
            let mut v=json!({"error":visible(&why),"note":format!("{from} {UNSURE}")});
            if let Some(why)=d.down.get(server){v["server"]=json!({"state":"failed","error":visible(why)})}
            v
        }
    };
    if line.fresh{v["connection"]=json!("new")}else if what=="list"{
        let since=hold(&line.desk).born.elapsed().as_secs();
        v["note"]=json!(format!("The servers are those that this connection found when it was opened, {since} s ago. One that was set up, switched on or changed since then is there after close. {}",v["note"].as_str().unwrap_or("")));
    }
    Ok(v)
}
/// The servers and tools that fit, with everything about them if that is not too much, or else in short.
fn listed(all:&[Value],server:&str,find:&str,silent:bool)->Value{
    let words:Vec<_>=find.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let list=|detail:u8|all.iter().filter(|s|server.is_empty()||s["name"]==server).filter_map(|s|{
        let named=|key:String,t:&Value|(t["name"].as_str().map_or(key,str::to_owned),t.clone());
        let tools:Vec<_>=match &s["tools"]{
            Value::Object(m)=>m.iter().map(|(k,t)|named(k.clone(),t)).collect(),
            Value::Array(a)=>a.iter().map(|t|named(String::new(),t)).collect(),
            _=>Vec::new()
        };
        let tools:Vec<_>=tools.into_iter().filter(|(name,t)|{
            let text=format!("{name} {}",t["description"].as_str().unwrap_or("")).to_lowercase();
            words.iter().all(|w|text.contains(w))
        }).map(|(name,t)|{
            let about=t["description"].as_str().unwrap_or("").trim();
            match detail{
                0=>{let mut v=json!({"tool":name});if !about.is_empty(){v["about"]=json!(about)}if !t["inputSchema"].is_null(){v["takes"]=t["inputSchema"].clone()}v}
                1=>json!(if about.is_empty(){name}else{format!("{name}: {}",about.lines().next().unwrap_or("").chars().take(140).collect::<String>())}),
                _=>json!(name)
            }
        }).collect();
        let state=s["runtimeStatus"].as_str().or(s["status"].as_str()).unwrap_or("unknown");
        if tools.is_empty()&&!words.is_empty(){return None}
        let mut v=json!({"server":s["name"],"state":state,"tools":tools});
        // What can be read there, asked for by the name of the server.
        for (key,uri) in [("resources","uri"),("resourceTemplates","uriTemplate")]{
            let all:Vec<_>=s[key].as_array().into_iter().flatten().map(|r|json!({"uri":r[uri],"about":r["description"].as_str().or(r["name"].as_str()).unwrap_or("").chars().take(140).collect::<String>()})).collect();
            if !all.is_empty()&&detail<2{v[key]=json!(all)}
        }
        if let Some(why)=reason(s){v["error"]=json!(visible(why))}
        Some(v)
    }).collect::<Vec<_>>();
    let mut detail=0;
    let mut found=list(0);
    while detail<2&&json!(found).to_string().len()>SHOWN{detail+=1;found=list(detail)}
    let mut v=json!({"servers":found});
    let client=if silent{SILENT}else{EARLIER};
    v["note"]=json!(if detail>0{format!("Shortened. Name a server, or narrow it with find, to see what the tools take. {client}")}else{client.into()});
    if v["servers"].as_array().is_some_and(Vec::is_empty){v["note"]=json!(if all.is_empty(){"No MCP server is set up in this client on the computer.".into()}
        else{format!("Nothing fits. Leave out server and find to see everything. {client}")})}
    v
}
/// How the name of a file of this kind ends. Most kinds are called like that themselves: png, pdf, csv, zip, x-npz.
fn ending(kind:&str)->&str{
    let kind=kind.split(';').next().unwrap_or("").trim();
    match kind{
        "image/jpeg"=>"jpg","image/svg+xml"=>"svg","text/plain"=>"txt","text/markdown"=>"md","application/x-hdf5"|"application/x-hdf"=>"h5",
        _=>kind.rsplit('/').next().map(|s|s.strip_prefix("x-").unwrap_or(s)).filter(|s|(2..=5).contains(&s.len())&&s.bytes().all(|b|b.is_ascii_alphanumeric())).unwrap_or("bin")
    }
}
/// What the tool has returned: its words, and everything else as a file.
fn outcome(r:&Value,tool:&str,place:&Place)->Value{
    let mut said=Vec::new();
    let mut count=0;
    let mut file=|data:&[u8],kind:&str|{
        count+=1;
        let name=format!("{}-{count}.{}",tool.chars().filter(|c|c.is_alphanumeric()||"_-".contains(*c)).take(60).collect::<String>(),ending(kind));
        if fs::create_dir_all(&place.goes).and_then(|_|fs::write(place.goes.join(&name),data)).is_ok(){format!("[file {name}]")}else{"[a file that could not be stored]".into()}
    };
    // Of a tool, or of a resource. Claude Code gives it as its own model would get it: a picture has a source, and what is only
    // one text has no parts.
    if let Some(text)=r["content"].as_str(){said.push(text.to_owned())}
    for part in ["content","contents"].iter().flat_map(|k|r[*k].as_array().into_iter().flatten()){
        let (inside,source)=(&part["resource"],&part["source"]);
        let first=|all:[&Value;4]|all.into_iter().find_map(|v|v.as_str().map(str::to_owned));
        said.push(match (part["text"].as_str().or(inside["text"].as_str()),first([&part["data"],&part["blob"],&inside["blob"],&source["data"]])){
            (Some(text),_)=>text.to_owned(),
            (None,Some(data))=>file(&STANDARD.decode(data).unwrap_or_default(),&first([&part["mimeType"],&inside["mimeType"],&source["media_type"],&Value::Null]).unwrap_or_default()),
            _=>part.to_string()
        });
    }
    // Most servers put it into the words as well.
    let extra=&r["structuredContent"];
    let same=|text:&String|serde_json::from_str::<Value>(text).is_ok_and(|v|v==*extra||v==extra["result"])||extra["result"].as_str()==Some(text);
    if !extra.is_null()&&!said.iter().any(same){said.push(extra.to_string())}
    let text=visible(&said.join("\n"));
    let mut v=json!({});
    let head=text.char_indices().map(|(i,_)|i).take_while(|i|*i<=SHOWN).last().unwrap_or(0);
    if text.len()>SHOWN{
        v["truncated"]=json!(true);
        v["note"]=json!(format!("All of it: {}",file(text.as_bytes(),"text/plain")));
    }
    v[if r["isError"]==true{"error"}else{"result"}]=json!(if text.len()>SHOWN{&text[..head]}else{&text});
    v
}

#[cfg(test)]
mod tests{
    use super::*;
    fn place()->Place{
        let base=std::env::temp_dir().join(format!("labtwin-mcp-{}-{:?}",std::process::id(),thread::current().id()));
        fs::create_dir_all(&base).unwrap();
        Place{came:base.join("in"),goes:base.join("out"),base,run:"1".into(),names:Vec::new()}
    }
    #[test]fn a_long_list_becomes_shorter_until_it_is_narrowed(){
        let tools=|n:usize|(0..n).map(|i|(format!("tool_{i}"),json!({"name":format!("tool_{i}"),"description":format!("Sets value {i}\n{}","x".repeat(700)),"inputSchema":{"type":"object","properties":{"channel":{"type":"string"}}}}))).collect::<serde_json::Map<_,_>>();
        let all=[json!({"name":"lab","runtimeStatus":"connected","tools":tools(150)}),json!({"name":"off","runtimeStatus":"failed","toolsError":"no such file","tools":{}})];
        let v=listed(&all,"","",false);
        assert!(v.to_string().len()<SHOWN+400&&v["note"].is_string()&&v["servers"][0]["tools"].as_array().unwrap().len()==150&&v["servers"][1]["error"]=="no such file");
        assert_eq!(v["servers"][0]["tools"][0],"tool_0: Sets value 0");
        let v=listed(&all,"lab","value 12\ntool_12",false);
        assert!(v["note"]==EARLIER&&v["servers"][0]["tools"][0]["takes"]["properties"]["channel"].is_object());
        assert!(listed(&all,"","nothing like it",false)["note"].as_str().unwrap().starts_with("Nothing fits"));
        // Claude Code only tells the names.
        let v=listed(&[json!({"name":"lab","status":"connected","tools":[{"name":"read","annotations":{}}]})],"","",true);
        assert_eq!((v["servers"][0]["tools"][0]["tool"].as_str(),v["note"].as_str()),(Some("read"),Some(SILENT)));
    }
    #[test]fn a_result_is_words_and_files(){
        let place=place();
        let r=json!({"content":[{"type":"text","text":"{\"hz\":5}"},{"type":"image","mimeType":"image/png","data":STANDARD.encode("picture")}],"structuredContent":{"hz":5}});
        let v=outcome(&r,"read all",&place);
        assert_eq!(v,json!({"result":"{\"hz\":5}\n[file readall-1.png]"}));
        assert_eq!(fs::read(place.goes.join("readall-1.png")).unwrap(),b"picture");
        let v=outcome(&json!({"content":[{"type":"text","text":"done"}],"structuredContent":{"hz":5}}),"t",&place);
        assert_eq!(v["result"],"done\n{\"hz\":5}");
        let v=outcome(&json!({"isError":true,"content":[{"type":"text","text":"channel is missing"}]}),"t",&place);
        assert_eq!(v,json!({"error":"channel is missing"}));
        let v=outcome(&json!({"content":[{"type":"text","text":"测".repeat(40_000)}]}),"long",&place);
        assert!(v["result"].as_str().unwrap().len()<=SHOWN&&v["truncated"]==true&&v["note"]=="All of it: [file long-1.txt]");
        assert_eq!(fs::read_to_string(place.goes.join("long-1.txt")).unwrap().chars().count(),40_000);
        // As Claude Code gives it.
        let v=outcome(&json!({"content":[{"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":STANDARD.encode("frame")}},{"type":"text","text":"original 4000x300"}]}),"photo",&place);
        assert_eq!((v,fs::read(place.goes.join("photo-1.jpg")).unwrap()),(json!({"result":"[file photo-1.jpg]\noriginal 4000x300"}),b"frame".to_vec()));
        assert_eq!(outcome(&json!({"content":"{\"hz\":[5,6]}","structuredContent":{"hz":[5,6]}}),"t",&place),json!({"result":"{\"hz\":[5,6]}"}));
        // A resource comes with its kind.
        let v=outcome(&json!({"contents":[{"uri":"lab://trace","mimeType":"application/x-npz","blob":STANDARD.encode("PK")},{"uri":"lab://notes","mimeType":"text/plain","text":"at 7 MHz"}]}),"trace",&place);
        assert_eq!((v,fs::read(place.goes.join("trace-1.npz")).unwrap()),(json!({"result":"[file trace-1.npz]\nat 7 MHz"}),b"PK".to_vec()));
        for (kind,end) in [("image/jpeg","jpg"),("text/csv; charset=utf-8","csv"),("application/octet-stream","bin"),("application/vnd.ms-excel","bin"),("","bin")]{assert_eq!(ending(kind),end)}
        fs::remove_dir_all(&place.base).unwrap();
    }
}
