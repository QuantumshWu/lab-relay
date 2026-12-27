//! The MCP servers that are set up on this PC, as a hand of the main agent itself. The Codex or Claude Code of the owner holds
//! the connection to them. Its model takes no part, so a call costs no quota and only the time of the tool.
use super::*;
use base64::{Engine,engine::general_purpose::STANDARD};

/// So long a server may take to start for somebody who has named it.
pub(super) const UP:Duration=Duration::from_secs(60);
/// So long all of them have, if none is named. A device that is switched off must not hold up everything else.
pub(super) const SOON:Duration=Duration::from_secs(10);
/// By then Codex has named the servers that it starts.
const NAMED:Duration=Duration::from_secs(1);
const LATE:&str="电脑上的 MCP 没有及时回应。请稍后重试。";
/// So much of a list or of a result is shown at once.
const SHOWN:usize=48_000;
const FORM:&str="Write {\"op\":\"list\"}, {\"op\":\"call\",\"server\":\"...\",\"tool\":\"...\",\"arguments\":{}}, {\"op\":\"read\",\"server\":\"...\",\"uri\":\"...\"}, {\"op\":\"start\",\"server\":\"...\"}, {\"op\":\"close\"} or {\"op\":\"close\",\"connection\":\"...\"}.";
const NO_READ:&str="Claude Code does not hand out resources here. Use a tool of the server that returns the data or saves it to a file, the agent codex if it is ready, or lab_computer.";
const SILENT:&str="This client does not say what its tools take. A call with arguments that do not fit returns the words of the server about it, and lab_computer knows them.";
const EARLIER:&str="Codex lists the tools that a server had when it connected. Those that a server shows later, for example after something was chosen there, can be called by the names it gives, and they are listed in a new connection after close if the server shows them at once.";
/// The end of a call says nothing about what it has set going in another program.
pub(super) const LEFT:&str="已不再等它的结果。它在别的程序或仪器上已经开始的事可能还在继续，请核对当前状态，需要时用这个服务自己的停止功能。";
/// The other servers have ended with it.
pub(super) const CLOSED:&str="这个对话的 MCP 连接也随之关闭，各个服务自己记着的状态没有了，下次调用会重新打开。";
pub(super) const KEPT:&str="A connection that is at work stays open: a call runs through it, or its conversation is not finished.";
pub(super) const GONE:&str="There is no connection of this name any more.";
const WHICH:&str="Nothing has been closed. close ends a connection with all its servers: name one as also_open or mcp_open does, or none for those of this conversation.";
const LATER:&str="One that is still starting shows its tools once it is up. Name it to wait for it.";
const ABSENT:&str="The server is not there, so nothing has been called.";
const STARTS:&str="已不再等它。它可能还在启动，过一会儿用 list 可以看到。";

const UNSURE:&str="What the tool had begun may go on, so look at the present state before you repeat it. A server that has ended is there again after start.";
const BRIEF:&str="Codex gives up a call to this server after five minutes, because it was set up after this connection was opened. After close there is no limit.";
const WAS_UP:&str="It was up already, and Codex does not start such a one again. If its program has been changed, or it does not answer any more, close: the next call opens all servers anew.";
/// So long a call that is stopped waits for the others that go through the same connection. Most of them take a moment.
const OTHERS:Duration=Duration::from_secs(4);

/// The conversations for which a connection is being opened right now, or a server started in it.
static OPENING:Mutex<BTreeSet<String>>=Mutex::new(BTreeSet::new());
struct Opening<'a>(&'a str);
impl<'a> Opening<'a>{
    /// Whoever comes at the same time waits, and then finds it done.
    fn of(scope:&'a str,over:&mut dyn FnMut()->bool)->Option<Self>{
        while !OPENING.lock().unwrap().insert(scope.into()){
            if over(){return None}
            thread::sleep(Duration::from_millis(50));
        }
        Some(Self(scope))
    }
}
impl Drop for Opening<'_>{fn drop(&mut self){OPENING.lock().unwrap().remove(self.0);}}

/// One call through a client that rests. So long the client stays, and other calls go through it as well. `fresh`: it was
/// opened for this one. `id`: once it is out. `left`: it does not count any more.
struct Line{desk:Arc<Mutex<Desk>>,fresh:bool,id:String,left:bool}
impl Line{
    /// The connection that this conversation has already, or a new one.
    fn find(order:&Order,work:&Work)->Res<Self>{
        let folder=if order.folder.is_empty(){os::home().unwrap_or_default()}else{PathBuf::from(&order.folder)};
        let used=|desk:Arc<Mutex<Desk>>,fresh:bool|{work.runs(hold(&desk).tree.clone());Ok(Self{desk,fresh,id:String::new(),left:false})};
        let ready=||{
            let mut all=RESTING.lock().unwrap();
            let fits=|r:&Resting|r.serves(order)&&r.alive()&&{
                let mut d=hold(&r.desk);
                d.hear().is_ok()&&d.with[0]==order.client.0&&d.with[1]==order.client.1&&(order.folder.is_empty()||same(&d.folder,&folder))
            };
            let i=(0..all.len()).filter(|i|fits(&all[*i])).max_by_key(|i|all[*i].since)?;
            all[i].calls+=1;
            all[i].people.insert(order.person());
            Some(all[i].desk.clone())
        };
        if let Some(desk)=ready(){return used(desk,false)}
        let _opening=Opening::of(&order.scope,&mut||work.stopped()).ok_or(STOPPED)?;
        if let Some(desk)=ready(){return used(desk,false)}
        close(|r|!r.serves(order)||r.calls>0||r.alive());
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
    /// A question to the client itself. Nothing goes on there if nobody waits for the answer any more, so the connection stays.
    fn asks(&self,method:&str,input:Value,limit:Option<Duration>,over:&mut dyn FnMut()->bool)->Asked{
        let id=hold(&self.desk).ask(method,input)?;
        let v=self.answer(&id,limit,over)?;
        if v.is_none(){hold(&self.desk).wanted.remove(&id);}
        if v.is_none()&&!over(){Err(LATE.into())}else{Ok(v)}
    }
    /// Every server with its tools, as the client says it, once the one that is wanted has had its time to start, or all of
    /// them if none is named.
    fn servers(&self,server:&str,over:&mut dyn FnMut()->bool)->Res<Option<Vec<Value>>>{
        if hold(&self.desk).codex{return self.told(server,over)}
        let start=Instant::now();
        loop{
            let Some(v)=self.asks("mcp_status",json!({}),Some(UP),over)?else{return Ok(None)};
            let all=v.map_err(|e|visible(&e))?["mcpServers"].as_array().cloned().unwrap_or_default();
            // Claude Code itself ends the start of a server that takes too long. Only what is named waits for that.
            let starts=|s:&Value|s["status"]=="pending"&&if server.is_empty(){start.elapsed()<SOON}else{s["name"]==server};
            if !all.iter().any(starts){return Ok(Some(all))}
            thread::sleep(Duration::from_millis(200));
        }
    }
    /// Codex says by itself how each server of its conversation does, and gives the tools of one that is up by its name. Asked
    /// about all of them at once it starts every one a second time, and of a device there is only one.
    fn told(&self,server:&str,over:&mut dyn FnMut()->bool)->Res<Option<Vec<Value>>>{
        let mut rows:BTreeMap<String,Value>=BTreeMap::new();
        let all=loop{
            let wanted=|name:&str|server.is_empty()||name==server;
            let (all,age,starts)={
                let mut d=hold(&self.desk);
                d.hear()?;
                (d.servers.clone(),d.born.elapsed(),d.servers.keys().any(|n|wanted(n)&&d.starts(n,!server.is_empty())))
            };
            if let Some((name,_))=all.iter().find(|(n,s)|wanted(n)&&*s=="ready"&&!rows.contains_key(*n)){
                let (mut row,mut next)=(json!({"name":name,"runtimeStatus":"ready"}),Value::Null);
                loop{
                    let id={
                        let mut d=hold(&self.desk);
                        let input=json!({"threadId":d.thread,"serverName":name,"detail":if server.is_empty(){"toolsAndAuthOnly"}else{"full"},"cursor":next});
                        d.ask("mcpServerStatus/list",input)?
                    };
                    match self.answer(&id,Some(UP),over)?{
                        // One from before October 2026 takes no name. It answers for all of them.
                        Some(Ok(v))=>{
                            rows.extend(v["data"].as_array().into_iter().flatten().filter_map(|s|Some((s["name"].as_str()?.to_owned(),s.clone()))));
                            next=v["nextCursor"].clone();
                        }
                        Some(Err(why))=>{row["toolsError"]=json!(why);next=Value::Null}
                        None if over()=>return Ok(None),
                        None=>{row["toolsError"]=json!(LATE);next=Value::Null}
                    }
                    if next.is_null(){break}
                }
                // One that Codex does not know any more has been taken out of the settings.
                if row["toolsError"].is_null()&&!rows.contains_key(name){hold(&self.desk).servers.remove(name);}else{rows.entry(name.clone()).or_insert(row);}
                continue
            }
            if !starts&&(!all.is_empty()||age>=NAMED){break all}
            if over(){return Ok(None)}
            hold(&self.desk).next(Duration::from_millis(50))?;
            thread::sleep(Duration::from_millis(2));
        };
        let d=hold(&self.desk);
        let mut list:Vec<_>=all.into_iter().map(|(name,state)|rows.remove(&name).unwrap_or_else(||
            json!({"name":name,"runtimeStatus":if state.is_empty(){"starting"}else{&state},"toolsError":d.down.get(&name)}))).collect();
        list.extend(rows.into_values());
        Ok(Some(list))
    }
    /// Starts one server that has not come up or was set up only now, and any other one only if that is asked for (`again`):
    /// Claude Code does not say that one has ended. Everything else goes on, since another server of this connection may hold a
    /// device, and its output would end with it.
    fn start(&self,scope:&str,server:&str,again:bool,over:&mut dyn FnMut()->bool)->Res<Option<()>>{
        let codex=hold(&self.desk).codex;
        // Codex says by itself how its servers do, and lets a call wait for one that starts.
        let known=codex||hold(&self.desk).servers.get(server).is_some_and(|s|s!="pending");
        if !known&&self.servers(server,over)?.is_none(){return Ok(None)}
        let fine=||self.fresh||!again&&hold(&self.desk).up(server);
        if fine(){return Ok(Some(()))}
        let Some(_one)=Opening::of(scope,over)else{return Ok(None)};
        if fine(){return Ok(Some(()))}
        if !codex{
            // Why it has not come up is told with its state.
            if self.asks("mcp_reconnect",json!({"serverName":server}),None,over)?.is_none(){return Ok(None)}
            return Ok(self.servers(server,over)?.map(|_|()))
        }
        // Codex reads its settings again and starts what is not up. What is well stays as it is.
        let folder={let mut d=hold(&self.desk);d.started.clear();d.folder.clone()};
        let Some(read)=self.asks("config/mcpServer/reload",Value::Null,Some(UP),over)?else{return Ok(None)};
        read.map_err(|why|visible(&why))?;
        let Some(set)=self.asks("config/read",json!({"cwd":folder,"includeLayers":false}),Some(UP),over)?else{return Ok(None)};
        let since=Instant::now();
        {
            let mut d=hold(&self.desk);
            d.expects(&set.unwrap_or_default());
            d.born=since;
        }
        loop{
            let mut d=hold(&self.desk);
            if d.up(server)||since.elapsed()>=NAMED{return Ok(Some(()))}
            d.next(Duration::from_millis(50))?;
            drop(d);
            thread::sleep(Duration::from_millis(2));
        }
    }
    /// One tool with its arguments, or one resource. `go`: whether it may still begin.
    fn call(&mut self,ask:&Value,go:&dyn Fn()->bool,over:&mut dyn FnMut()->bool)->Asked{
        if !go(){return Ok(None)}
        let own=|k:&str|ask[k].as_str().unwrap_or("").trim();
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
        (all[i].since,all[i].at)=(Instant::now(),os::local_time());
        // A call that nobody waits for any more ends as soon as no other one needs the connection.
        let gone=(!alive||all[i].calls==0&&!waits).then(||all.remove(i));
        drop(all);
        drop(gone);
    }
}

/// Before a sub-agent gets its words. The main agent knows which servers the task needs: they have their time to start, and one that
/// had not come up is tried once more, since whoever had the device may have let go of it. Claude Code waits by itself for
/// the others. Codex gives its model the tools of those that are up at each step, so a new one gets a moment for them.
pub(super) fn ready(desk:&Arc<Mutex<Desk>>,order:&Order,work:&Work)->Res<()>{
    let line=Line{desk:desk.clone(),fresh:false,id:String::new(),left:true};
    let mut over=||work.stopped();
    for server in &order.servers{if line.start(&order.scope,server,false,&mut over)?.is_none(){return Ok(())}}
    loop{
        {
            let mut d=hold(desk);
            d.hear()?;
            let waits=|(name,state):(&String,&String)|d.starts(name,order.servers.contains(name))&&(!state.is_empty()||d.born.elapsed()<NAMED);
            if over()||!d.servers.iter().any(waits){return Ok(())}
        }
        work.show(json!({"words":[],"doing":"等 MCP 服务启动"}));
        thread::sleep(Duration::from_millis(50));
    }
}
/// Why a server has not come up, as Codex or as Claude Code says it.
pub(super) fn reason(s:&Value)->Option<&str>{s["toolsError"].as_str().or(s["error"].as_str())}
/// The answer of the client to one request. None: the person has stopped it, or the right is gone.
type Asked=Res<Option<Res<Value>>>;
pub(super) fn serve(order:&Order,place:&Place,work:&Work,exit:&mut Value)->Res<Value>{
    let ask:Value=serde_json::from_str(&order.text).unwrap_or(Value::Null);
    let own=|k:&str|ask[k].as_str().unwrap_or("").trim();
    let (server,tool,uri)=(own("server"),own("tool"),own("uri"));
    *exit=json!("done");
    let what=match own("op"){
        "close"=>{
            // The one that is named, whoever has left it open, or all of this conversation.
            let which=own("connection");
            if which.is_empty()&&!server.is_empty(){*exit=json!("failed");return Ok(json!({"error":WHICH}))}
            let mut kept=false;
            let gone=out(|r|{
                let meant=if which.is_empty(){r.scope==order.scope}else{hold(&r.desk).name==which};
                let stays=meant&&r.needed(&order.scope);
                kept|=stays;
                !meant||stays
            });
            let mut v=json!({"closed":gone.iter().map(|r|r.row(&order.scope)).collect::<Vec<_>>()});
            if kept{v["note"]=json!(KEPT)}else if gone.is_empty()&&!which.is_empty(){v["note"]=json!(GONE)}
            left(&mut v,gone.iter().flat_map(|r|hold(&r.desk).leave()).collect());
            return Ok(v)
        }
        op@("list"|"start"|"call"|"read") if op=="list"||!server.is_empty()&&(op=="start"||!(if op=="call"{tool}else{uri}).is_empty())=>op,
        _=>{*exit=json!("failed");return Ok(json!({"error":FORM}))}
    };
    let mut line=match found(Line::find(order,work),work,exit)?{Ok(l)=>l,Err(v)=>return Ok(v)};
    // The client can take long to start.
    if let Some(v)=order.off(work,exit)?{return Ok(v)}
    let mut right=Right::of(order);
    *exit=json!("failed");
    let mut over=||right.gone()||work.stopped();
    // What is read is called like the end of its uri.
    let name=if what=="read"{uri.split(['?','#']).next().unwrap_or("").trim_end_matches('/').rsplit('/').next().unwrap_or("")}else{tool};
    let lists=matches!(what,"list"|"start");
    if !lists{work.show(json!({"words":[],"doing":shown(&activity(&format!("{server} · {name}"),&ask["arguments"]))}))}
    let ready=if server.is_empty(){Some(())}else{line.start(&order.scope,server,what=="start",&mut over)?};
    let there=hold(&line.desk).up(server);
    let answer=if ready.is_none(){None}else if lists{line.servers(server,&mut over)?.map(|all|Ok(listed(&all,server,own("find"),!hold(&line.desk).codex)))}else{
        line.call(&ask,&||!work.stopped()&&order.still(),&mut over)?.map(|r|r.map(|r|outcome(&r,name,place)))
    };
    let mut v=match answer{
        None if line.id.is_empty()=>{
            let v=order.off(work,exit)?.unwrap_or_else(||stopped(NOT_YET));
            return Ok(if what=="start"{stopped(STARTS)}else{v})
        }
        None=>{
            // Without the right nothing of it goes on, whatever else calls.
            let gone=right.gone();
            let still=line.end(gone);
            let closed=!RESTING.lock().unwrap().iter().any(|r|Arc::ptr_eq(&r.desk,&line.desk));
            if gone{*exit=json!("revoked");return Err(REVOKED.into())}
            *exit=json!("stopped");
            let mut v=stopped(&format!("{LEFT}{}",if closed{CLOSED}else{""}));
            left(&mut v,still);
            v
        }
        Some(Ok(v))=>{if v["error"].is_null(){*exit=json!("done")}v}
        Some(Err(why)) if what=="read"=>json!({"error":visible(&why)}),
        Some(Err(why))=>{
            let d=hold(&line.desk);
            let from=if d.codex{"This comes from the server or from the client, not from the tool."}else{"This comes from the tool or from the client that calls it."};
            let mut v=json!({"error":visible(&why),"note":if there||lists{format!("{from} {UNSURE}")}else{ABSENT.into()}});
            if let Some(state)=d.servers.get(server).filter(|_|!d.up(server)){v["server"]=json!({"state":state,"error":d.down.get(server).map(|why|visible(why))})}
            v
        }
    };
    if !server.is_empty()&&(!v["error"].is_null()||!hold(&line.desk).up(server)){held(&mut v,&order.scope,&[server],Some(&line.desk))}
    let mut asked=Vec::new();
    hold(&line.desk).questions.retain(|(of,q)|{let own=of==server;if own{asked.push(q.clone())}!own});
    if !asked.is_empty(){v["server_asked"]=json!(asked)}
    let mut more=if v["result"].is_null()&&hold(&line.desk).brief.get(server)==Some(&true){BRIEF.to_owned()}else{String::new()};
    if line.fresh{v["new_connection"]=json!(true)}else if what=="list"{
        let since=hold(&line.desk).born.elapsed().as_secs();
        more+=&format!(" The servers are those that this connection found {since} s ago. One that was set up since then, or has other settings now, is there after start.");
    }
    // Codex says nothing of a server that has ended, and starts it once it is asked about it.
    let was_up=what=="start"&&!line.fresh&&{let d=hold(&line.desk);d.codex&&d.up(server)&&!d.started.contains(server)};
    if was_up{more=if more.is_empty(){WAS_UP.into()}else{format!("{WAS_UP} {}",more.trim_start())}}
    if !more.is_empty(){v["note"]=json!(format!("{more} {}",v["note"].as_str().unwrap_or("")).trim())}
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
    let starts=|s:&Value|matches!(s["runtimeStatus"].as_str().or(s["status"].as_str()),Some("starting"|"pending"));
    let client=format!("{}{}",if silent{SILENT}else{EARLIER},if server.is_empty()&&all.iter().any(starts){format!(" {LATER}")}else{String::new()});
    v["note"]=json!(if detail>0{format!("Shortened. Name a server, or narrow it with find, to see what the tools take. {client}")}else{client.clone()});
    // One that has not come up says why. There is nothing else to say about it.
    if !server.is_empty()&&v["servers"].as_array().is_some_and(|s|s.iter().any(|s|s["error"].is_string()&&s["tools"]==json!([]))){v["note"]=Value::Null}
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
/// The same value, with the name of the file in the place of data that lies in one.
fn placed(v:&Value,kept:&[(String,String)])->Value{
    match v{
        Value::String(s)=>json!(kept.iter().find(|(data,_)|data==s).map_or(s,|(_,name)|name)),
        Value::Array(a)=>a.iter().map(|v|placed(v,kept)).collect(),
        Value::Object(o)=>o.iter().map(|(k,v)|(k.clone(),placed(v,kept))).collect::<serde_json::Map<_,_>>().into(),
        _=>v.clone()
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
    let mut kept=Vec::new();
    for part in ["content","contents"].iter().flat_map(|k|r[*k].as_array().into_iter().flatten()){
        let (inside,source)=(&part["resource"],&part["source"]);
        let first=|all:[&Value;4]|all.into_iter().find_map(|v|v.as_str().map(str::to_owned));
        said.push(match (part["text"].as_str().or(inside["text"].as_str()),first([&part["data"],&part["blob"],&inside["blob"],&source["data"]])){
            (Some(text),_)=>text.to_owned(),
            (None,Some(data))=>{
                let name=file(&STANDARD.decode(&data).unwrap_or_default(),&first([&part["mimeType"],&inside["mimeType"],&source["media_type"],&Value::Null]).unwrap_or_default());
                kept.push((data,name.clone()));
                name
            }
            _=>part.to_string()
        });
    }
    // Most servers put it into the words as well.
    let extra=placed(&r["structuredContent"],&kept);
    let same=|text:&String|serde_json::from_str::<Value>(text).is_ok_and(|v|v==extra||v==extra["result"])||extra["result"].as_str()==Some(text);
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
        // The picture is not written out a second time.
        let data=STANDARD.encode("frame");
        let v=outcome(&json!({"content":[{"type":"image","mimeType":"image/png","data":data}],"structuredContent":{"result":{"data":data,"mimeType":"image/png"},"hz":5}}),"both",&place);
        assert_eq!(v["result"],"[file both-1.png]\n{\"hz\":5,\"result\":{\"data\":\"[file both-1.png]\",\"mimeType\":\"image/png\"}}");
        // A resource comes with its kind.
        let v=outcome(&json!({"contents":[{"uri":"lab://trace","mimeType":"application/x-npz","blob":STANDARD.encode("PK")},{"uri":"lab://notes","mimeType":"text/plain","text":"at 7 MHz"}]}),"trace",&place);
        assert_eq!((v,fs::read(place.goes.join("trace-1.npz")).unwrap()),(json!({"result":"[file trace-1.npz]\nat 7 MHz"}),b"PK".to_vec()));
        for (kind,end) in [("image/jpeg","jpg"),("text/csv; charset=utf-8","csv"),("application/octet-stream","bin"),("application/vnd.ms-excel","bin"),("","bin")]{assert_eq!(ending(kind),end)}
        fs::remove_dir_all(&place.base).unwrap();
    }
}
