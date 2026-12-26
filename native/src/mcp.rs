//! The MCP servers that are set up on this PC, as a hand of the main agent itself. The Codex or Claude Code of the owner holds
//! the connection to them. Its model takes no part, so a call costs no quota and only the time of the tool.
use super::*;
use base64::{Engine,engine::general_purpose::STANDARD};

/// So long the servers may take to start. What is not up by then is listed as it is.
const UP:Duration=Duration::from_secs(60);
/// So much of a list or of a result is shown at once.
const SHOWN:usize=48_000;
const FORM:&str="Write {\"op\":\"list\"}, {\"op\":\"call\",\"server\":\"...\",\"tool\":\"...\",\"arguments\":{}} or {\"op\":\"close\"}.";
const SILENT:&str="This client does not say what its tools take. A call with arguments that do not fit returns the words of the server about it, and lab_computer knows them.";
pub(super) const LEFT:&str="已不再等它的结果。同一条连接上还有别的调用，所以连接没有断开，这一步可能还在继续。请核对当前状态，需要时用这个服务自己的停止功能。";
pub(super) const KEPT:&str="Another call, or another conversation that is at work, still uses a connection. That one stays open.";

const UNSURE:&str="This comes from the client, not from the tool. What the tool had begun may go on, so look at the present state before you repeat it.";
/// So long a call that is stopped waits for the others that go through the same connection. Most of them take a moment.
const OTHERS:Duration=Duration::from_secs(4);

/// One call through a client that rests. So long the client stays, and others call through it as well. `id`: once it is out.
/// `left`: it does not count any more.
struct Line{desk:Arc<Mutex<Desk>>,id:String,left:bool}
impl Line{
    /// The connection that is there already, whoever has opened it, or a new one. A client in which the server that is wanted
    /// has not come up is of no use: the device may have been taken then.
    fn find(order:&Order,server:&str,work:&Work)->Res<Self>{
        static ONE:Mutex<()>=Mutex::new(());
        let folder=if order.folder.is_empty(){os::home().unwrap_or_default()}else{PathBuf::from(&order.folder)};
        let used=|desk:Arc<Mutex<Desk>>|{work.runs(hold(&desk).tree.clone());Ok(Self{desk,id:String::new(),left:false})};
        let ready=||{
            let mut all=RESTING.lock().unwrap();
            let own=|r:&Resting|r.users.contains(&order.scope);
            let fits=|r:&Resting|r.alive()&&{
                let d=hold(&r.desk);
                d.with[0]==order.client.0&&d.with[1]==order.client.1&&!d.down.contains(server)&&(order.folder.is_empty()&&own(r)||same(&d.folder,&folder))
            };
            let i=(0..all.len()).filter(|i|fits(&all[*i])).max_by_key(|i|(own(&all[*i]),all[*i].since))?;
            all[i].calls+=1;
            all[i].users.insert(order.scope.clone());
            Some(all[i].desk.clone())
        };
        if let Some(desk)=ready(){return used(desk)}
        // Two that ask at the same time get the same one. Nobody waits here who has a connection.
        let _one=loop{
            match ONE.try_lock(){
                Ok(one)=>break one,
                Err(std::sync::TryLockError::Poisoned(e))=>break e.into_inner(),
                _ if work.stopped()=>return Err(STOPPED.into()),
                _=>thread::sleep(Duration::from_millis(50))
            }
        };
        if let Some(desk)=ready(){return used(desk)}
        make_room(&order.scope);
        close(|r|r.alive()&&(r.needed(&order.scope)||!hold(&r.desk).down.contains(server)));
        let desk=Arc::new(Mutex::new(Desk::new(order,work)?));
        let mut r=Resting::new(&order.scope,desk.clone());
        r.calls=1;
        RESTING.lock().unwrap().push(r);
        watch();
        used(desk)
    }
    /// Ends the call that nobody waits for any more. That only goes together with the connection, which lets the servers close
    /// their devices. False: others still call through it, so it stays open, and the call may go on. `force`: whoever calls.
    fn end(&mut self,force:bool)->bool{
        let start=Instant::now();
        loop{
            if !hold(&self.desk).wanted.contains_key(&self.id){return true}
            let late=start.elapsed()>=OTHERS;
            let mut all=RESTING.lock().unwrap();
            let Some(i)=all.iter().position(|r|Arc::ptr_eq(&r.desk,&self.desk))else{return true};
            // Of two that are stopped at the same time none waits for the other.
            if !std::mem::replace(&mut self.left,true){all[i].calls-=1}
            if all[i].calls==0||force&&late{
                let r=all.remove(i);
                drop(all);
                let mut desk=hold(&self.desk);
                if r.calls>0{desk.tree.end()}
                desk.close();
                return true
            }
            drop(all);
            if late{return false}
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
    /// Every server with its tools, as the client says it, once all of them have had their time to start.
    fn servers(&self,over:&mut dyn FnMut()->bool)->Res<Option<Vec<Value>>>{
        let start=Instant::now();
        let codex=hold(&self.desk).codex;
        loop{
            let mut all=Vec::new();
            let mut next=Value::Null;
            loop{
                let id={
                    let mut d=hold(&self.desk);
                    let input=if codex{json!({"threadId":d.thread,"detail":"toolsAndAuthOnly","cursor":next})}else{json!({})};
                    d.ask(if codex{"mcpServerStatus/list"}else{"mcp_status"},input)?
                };
                let Some(v)=self.answer(&id,Some(UP),over)?else{return if over(){Ok(None)}else{Err("电脑上的 MCP 没有及时回应。请稍后重试。".into())}};
                let v=v.map_err(|e|visible(&e))?;
                all.extend(v[if codex{"data"}else{"mcpServers"}].as_array().into_iter().flatten().cloned());
                next=v["nextCursor"].clone();
                if next.is_null(){break}
            }
            let state=|s:&Value|s[if codex{"runtimeStatus"}else{"status"}].as_str().unwrap_or("").to_owned();
            if !all.iter().any(|s|matches!(state(s).as_str(),"starting"|"pending"))||start.elapsed()>=UP{
                let mut d=hold(&self.desk);
                d.up=true;
                d.down=all.iter().filter(|s|state(s)=="failed").filter_map(|s|s["name"].as_str().map(str::to_owned)).collect();
                return Ok(Some(all))
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
    /// `go`: whether it may still begin.
    fn call(&mut self,server:&str,tool:&str,input:Value,go:&dyn Fn()->bool,over:&mut dyn FnMut()->bool)->Asked{
        let up=hold(&self.desk).up;
        if !up&&self.servers(over)?.is_none()||!go(){return Ok(None)}
        self.id={
            let mut d=hold(&self.desk);
            if d.codex{let thread=d.thread.clone();d.ask("mcpServer/tool/call",json!({"threadId":thread,"server":server,"tool":tool,"arguments":input}))}else{
                let name=|s:&str|s.chars().map(|c|if c.is_ascii_alphanumeric()||"_-".contains(c){c}else{'_'}).collect::<String>();
                d.ask("mcp_call",json!({"tool":format!("mcp__{}__{}",name(server),name(tool)),"arguments":input}))
            }?
        };
        // A measurement can take hours.
        let id=self.id.clone();
        self.answer(&id,None,over)
    }
}
impl Drop for Line{
    fn drop(&mut self){
        let alive=matches!(hold(&self.desk).child.try_wait(),Ok(None));
        let mut all=RESTING.lock().unwrap();
        let Some(i)=all.iter().position(|r|Arc::ptr_eq(&r.desk,&self.desk))else{return};
        if !self.left{all[i].calls-=1}
        all[i].since=Instant::now();
        let gone=(!alive).then(||all.remove(i));
        drop(all);
        drop(gone);
    }
}

/// The answer of the client to one request. None: the person has stopped it, or the right is gone.
type Asked=Res<Option<Res<Value>>>;
pub(super) fn serve(order:&Order,place:&Place,work:&Work,exit:&mut Value)->Res<Value>{
    let ask:Value=serde_json::from_str(&order.text).unwrap_or(Value::Null);
    let own=|k:&str|ask[k].as_str().unwrap_or("").trim();
    let (server,tool)=(own("server"),own("tool"));
    *exit=json!("done");
    let what=match own("op"){
        "close"=>{
            let (mut closed,mut kept)=(0,false);
            close(|r|{
                let stays=!r.users.contains(&order.scope)||r.needed(&order.scope);
                kept|=stays&&r.users.contains(&order.scope);
                closed+=usize::from(!stays);
                stays
            });
            return Ok(if kept{json!({"closed":closed,"note":KEPT})}else{json!({"closed":closed})})
        }
        op@("list"|"call") if op=="list"||!server.is_empty()&&!tool.is_empty()=>op,
        _=>{*exit=json!("failed");return Ok(json!({"error":FORM}))}
    };
    let mut line=match found(Line::find(order,server,work),work,exit)?{Ok(l)=>l,Err(v)=>return Ok(v)};
    // The client can take long to start.
    if let Some(v)=order.off(work,exit)?{return Ok(v)}
    let mut right=Right::of(order);
    *exit=json!("failed");
    let mut over=||right.gone()||work.stopped();
    let answer=if what=="list"{line.servers(&mut over)?.map(|all|Ok(listed(&all,server,own("find"),!hold(&line.desk).codex)))}else{
        let input=if ask["arguments"].is_object(){ask["arguments"].clone()}else{json!({})};
        work.show(json!({"words":[],"doing":shown(&activity(&format!("{server} · {tool}"),&input))}));
        line.call(server,tool,input,&||!work.stopped()&&order.still(),&mut over)?.map(|r|r.map(|r|outcome(&r,tool,place)))
    };
    Ok(match answer{
        None if line.id.is_empty()=>return Ok(order.off(work,exit)?.unwrap_or_else(||stopped(NOT_YET))),
        None=>{
            // Without the right nothing of it goes on, whoever else calls.
            let gone=right.gone();
            let ended=line.end(gone);
            if gone{*exit=json!("revoked");return Err(REVOKED.into())}
            *exit=json!("stopped");
            if ended{stopped(STOPPED)}else{json!({"stopped":true,"left":true,"note":LEFT})}
        }
        Some(Ok(v))=>{if v["error"].is_null(){*exit=json!("done")}v}
        Some(Err(why))=>json!({"error":visible(&why),"note":UNSURE})
    })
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
        let why=s["toolsError"].as_str().or(s["error"].as_str());
        if tools.is_empty()&&!words.is_empty(){return None}
        let mut v=json!({"server":s["name"],"state":state,"tools":tools});
        if let Some(why)=why{v["error"]=json!(visible(why))}
        Some(v)
    }).collect::<Vec<_>>();
    let mut detail=0;
    let mut found=list(0);
    while detail<2&&json!(found).to_string().len()>SHOWN{detail+=1;found=list(detail)}
    let mut v=json!({"servers":found});
    if detail>0{v["note"]=json!("Shortened. Name a server, or narrow it with find, to see what the tools take.")}else if silent{v["note"]=json!(SILENT)}
    if v["servers"].as_array().is_some_and(Vec::is_empty){v["note"]=json!(if all.is_empty(){"No MCP server is set up in this client on the computer."}
        else{"Nothing fits. Leave out server and find to see everything."})}
    v
}
/// What the tool has returned: its words, and everything else as a file.
fn outcome(r:&Value,tool:&str,place:&Place)->Value{
    let mut said=Vec::new();
    let mut count=0;
    let mut file=|data:&[u8],kind:&str|{
        count+=1;
        let end=match kind{"image/png"=>"png","image/jpeg"=>"jpg","image/svg+xml"=>"svg","application/pdf"=>"pdf","audio/wav"=>"wav","text/csv"=>"csv","text/plain"=>"txt",_=>"bin"};
        let name=format!("{}-{count}.{end}",tool.chars().filter(|c|c.is_alphanumeric()||"_-".contains(*c)).take(60).collect::<String>());
        if fs::write(place.goes.join(&name),data).is_ok(){format!("[file {name}]")}else{"[a file that could not be stored]".into()}
    };
    for part in r["content"].as_array().into_iter().flatten(){
        let inside=&part["resource"];
        said.push(match (part["text"].as_str().or(inside["text"].as_str()),part["data"].as_str().or(inside["blob"].as_str())){
            (Some(text),_)=>text.to_owned(),
            (None,Some(data))=>file(&STANDARD.decode(data).unwrap_or_default(),part["mimeType"].as_str().or(inside["mimeType"].as_str()).unwrap_or("")),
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
        Place{came:base.join("in"),goes:base.clone(),base,run:"1".into(),names:Vec::new()}
    }
    #[test]fn a_long_list_becomes_shorter_until_it_is_narrowed(){
        let tools=|n:usize|(0..n).map(|i|(format!("tool_{i}"),json!({"name":format!("tool_{i}"),"description":format!("Sets value {i}\n{}","x".repeat(700)),"inputSchema":{"type":"object","properties":{"channel":{"type":"string"}}}}))).collect::<serde_json::Map<_,_>>();
        let all=[json!({"name":"lab","runtimeStatus":"connected","tools":tools(150)}),json!({"name":"off","runtimeStatus":"failed","toolsError":"no such file","tools":{}})];
        let v=listed(&all,"","",false);
        assert!(v.to_string().len()<SHOWN+400&&v["note"].is_string()&&v["servers"][0]["tools"].as_array().unwrap().len()==150&&v["servers"][1]["error"]=="no such file");
        assert_eq!(v["servers"][0]["tools"][0],"tool_0: Sets value 0");
        let v=listed(&all,"lab","value 12\ntool_12",false);
        assert!(v["note"].is_null()&&v["servers"][0]["tools"][0]["takes"]["properties"]["channel"].is_object());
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
        fs::remove_dir_all(&place.base).unwrap();
    }
}
