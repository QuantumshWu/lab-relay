//! The MCP servers of this PC for those who may use it: one list for all robots, in the form that other programs know. Some of them
//! write it as well, such as the device manager of ZLC. So it is read afresh each time, and only the entry that is meant changes.
use crate::{jobs::{Held,tail},os,workspace};
use serde_json::{json,Value};
use std::{fs,io::{BufRead,BufReader,ErrorKind,Write},path::Path,process::Command,sync::{Mutex,mpsc},thread,time::{Duration,Instant}};
type Res<T>=Result<T,String>;

const FILE:&str="mcp.json";
const ALL:&str="mcpServers";
/// Some fetch themselves from the network when they start.
const PATIENCE:Duration=Duration::from_secs(90);

/// For the window. A check can take as long as PATIENCE.
pub fn handle(op:&str,args:&Value)->Res<Value>{
    static ONE:Mutex<()>=Mutex::new(());
    let name=args["name"].as_str().unwrap_or("").trim();
    match op{
        "servers.list"=>list(),
        "servers.set"|"servers.remove"=>{
            let _one=ONE.lock().unwrap_or_else(|e|e.into_inner());
            let dir=crate::data()?;
            if op=="servers.set"{set(&dir,name,args)?}else{remove(&dir,name)?}
            Ok(json!({}))
        }
        "servers.check"=>check(name),
        _=>Err("未知操作。".into())
    }
}
/// The entries as they stand in the file, each with its name.
fn list()->Res<Value>{
    Ok(read(&crate::data()?)?[ALL].as_object().into_iter().flatten().filter(|(_,v)|v.is_object()).map(|(name,v)|{
        let mut entry=v.clone();
        entry["name"]=json!(name);
        entry
    }).collect())
}
/// Starts one and asks what it can do.
fn check(name:&str)->Res<Value>{greet(command(name)?)}
/// Those that can be started here.
pub(crate) fn usable()->Vec<Value>{
    list().ok().and_then(|v|v.as_array().cloned()).unwrap_or_default().into_iter().filter(|v|v["command"].is_string()).collect()
}
pub(crate) fn command(name:&str)->Res<Command>{start(&read(&crate::data()?)?[ALL][name])}

fn read(dir:&Path)->Res<Value>{
    let path=dir.join(FILE);
    let bad=|why:&dyn std::fmt::Display|format!("MCP 服务器的列表 {} 不能用，没有改动它：{why}",path.display());
    let look=||{
        let text=match fs::read_to_string(&path){Err(e) if e.kind()==ErrorKind::NotFound=>String::new(),other=>other.map_err(|e|bad(&e))?};
        let text=text.trim_start_matches('\u{feff}').trim();
        let mut all:Value=serde_json::from_str(if text.is_empty(){"{}"}else{text}).map_err(|e|bad(&e))?;
        if all.is_object()&&all[ALL].is_null(){all[ALL]=json!({})}
        if all[ALL].is_object(){Ok(all)}else{Err(bad(&"没有 mcpServers 这一项"))}
    };
    // Another program may be writing it right now.
    look().or_else(|_|{thread::sleep(Duration::from_millis(300));look()})
}
fn write(dir:&Path,all:&Value)->Res<()>{
    let text=serde_json::to_string_pretty(all).map_err(|e|e.to_string())?+"\n";
    workspace::replace(dir,&workspace::child(dir,FILE)?,text.as_bytes())
}
fn remove(dir:&Path,name:&str)->Res<()>{
    let mut all=read(dir)?;
    if all[ALL].as_object_mut().is_some_and(|list|list.remove(name).is_some()){write(dir,&all)}else{Ok(())}
}
fn set(dir:&Path,name:&str,entry:&Value)->Res<()>{
    if name.is_empty()||name.len()>64||!name.bytes().all(|b|b.is_ascii_alphanumeric()||b"-_".contains(&b)){
        return Err("名称只能用英文字母、数字、短横线和下划线，最多 64 个字符。".into())
    }
    let mut all=read(dir)?;
    let own=&mut all[ALL][name];
    if !own.is_object(){*own=json!({})}
    // What the entry does not name stays, and null takes a key away.
    for (key,value) in entry.as_object().into_iter().flatten().filter(|(key,_)|*key!="name"){
        if value.is_null(){own.as_object_mut().map(|own|own.remove(key));}else{own[key]=value.clone()}
    }
    start(own)?;
    write(dir,&all)
}
/// As the person at this PC would start it.
fn start(entry:&Value)->Res<Command>{
    let text=|v:&Value|v.as_str().map(str::to_owned).ok_or("MCP 服务器的参数和环境变量必须是文字。");
    let program=entry["command"].as_str().filter(|s|!s.trim().is_empty()).ok_or("没有这个 MCP 服务器，或没有写明它的启动程序。")?;
    let mut cmd=os::command(program.trim());
    for arg in entry["args"].as_array().into_iter().flatten(){cmd.arg(text(arg)?);}
    for (key,value) in entry["env"].as_object().into_iter().flatten(){cmd.env(key,text(value)?);}
    if let Some(home)=os::home(){cmd.current_dir(home);}
    Ok(cmd)
}
/// The first words of every client, and the end.
fn greet(mut cmd:Command)->Res<Value>{
    let mut held=Held::start(&mut cmd).map_err(|e|format!("没能启动：{e}"))?;
    let (Some(mut to),Some(from),Some(err))=(held.child.stdin.take(),held.child.stdout.take(),held.child.stderr.take())else{return Err("没能启动。".into())};
    let said=tail(err);
    let (tx,rx)=mpsc::channel();
    thread::spawn(move||{
        for v in BufReader::new(from).lines().map_while(Result::ok).filter_map(|l|serde_json::from_str::<Value>(&l).ok()){if tx.send(v).is_err(){break}}
    });
    let until=Instant::now()+PATIENCE;
    let mut ask=|line:Value|->Res<Value>{
        let sent=writeln!(to,"{line}").is_ok();
        // Notices and questions of the server come in between.
        while sent&&!line["id"].is_null()&&let Ok(mut v)=rx.recv_timeout(until.saturating_duration_since(Instant::now())){
            if v["id"]!=line["id"]||!v["method"].is_null(){continue}
            return if v["error"].is_null(){Ok(v["result"].take())}else{Err(format!("它回答了错误：{}",v["error"]["message"].as_str().unwrap_or("没有说明原因")))}
        }
        if sent&&line["id"].is_null(){return Ok(Value::Null)}
        thread::sleep(Duration::from_millis(100));
        Err(match last(&said.lock().unwrap_or_else(|e|e.into_inner())){
            why if !why.is_empty()=>format!("它没有回答。最后的提示：{why}"),
            _=>"它没有回答。请核对启动程序和参数。".into()
        })
    };
    let hello=ask(json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"LabTwin","version":env!("CARGO_PKG_VERSION")}}}))?;
    ask(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
    let (mut count,mut page)=(0,json!({}));
    while hello["capabilities"]["tools"].is_object(){
        let v=ask(json!({"jsonrpc":"2.0","id":count+1,"method":"tools/list","params":page}))?;
        let more=v["tools"].as_array().map_or(0,Vec::len);
        count+=more;
        if more==0||!v["nextCursor"].is_string(){break}
        page=json!({"cursor":v["nextCursor"]});
    }
    // It ends in an orderly way when nobody speaks to it any more.
    drop(to);
    held.wait(Duration::from_secs(3));
    let own=&hello["serverInfo"];
    Ok(json!({"title":own["title"].as_str().or(own["name"].as_str()).unwrap_or(""),"tools":count}))
}
/// The last line of what a program has said, for a sentence.
pub(crate) fn last(said:&[u8])->String{
    os::words(said).lines().rev().map(str::trim).find(|l|!l.is_empty()).unwrap_or("").chars().filter(|c|!c.is_control()).take(300).collect()
}

#[cfg(test)]
mod tests{
    use super::*;
    fn folder()->std::path::PathBuf{
        let dir=os::temp().join(format!("labtwin-servers-{}-{}",std::process::id(),Instant::now().elapsed().as_nanos()+std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        dir
    }
    #[test] fn only_the_entry_that_is_meant_changes(){
        let dir=folder();
        let at=dir.join(FILE);
        // Another program has written it, with a mark at the beginning and with things that are unknown here.
        fs::write(&at,"\u{feff}{\"mcpServers\":{\"zlc\":{\"command\":\"C:/zlc-mcp.exe\",\"args\":[\"--lab\"],\"timeout\":60},\"web\":{\"url\":\"http://127.0.0.1\"}},\"written\":\"设备管理器\"}").unwrap();
        set(&dir,"zlc",&json!({"name":"zlc","command":"C:/new/zlc-mcp.exe","args":["a b"],"env":null})).unwrap();
        set(&dir,"scope",&json!({"command":"scope-mcp"})).unwrap();
        remove(&dir,"no-such").unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&fs::read(&at).unwrap()).unwrap(),json!({"written":"设备管理器","mcpServers":{
            "zlc":{"command":"C:/new/zlc-mcp.exe","args":["a b"],"timeout":60},"web":{"url":"http://127.0.0.1"},"scope":{"command":"scope-mcp"}}}));
        remove(&dir,"scope").unwrap();
        assert!(read(&dir).unwrap()[ALL]["scope"].is_null()&&fs::read_dir(&dir).unwrap().count()==1);
        for (name,entry) in [("设备",json!({"command":"x"})),("",json!({"command":"x"})),("x",json!({"args":[]})),("x",json!({"command":"x","args":[1]}))]{
            assert!(set(&dir,name,&entry).is_err(),"{name} {entry}");
        }
        // A list that cannot be read is not replaced by an empty one.
        for bad in ["{\"mcpServers\":{","[]","{\"mcpServers\":[]}"]{
            fs::write(&at,bad).unwrap();
            assert!(set(&dir,"zlc",&json!({"command":"x"})).unwrap_err().contains("mcp.json")&&fs::read_to_string(&at).unwrap()==bad);
        }
        fs::remove_file(&at).unwrap();
        assert_eq!(read(&dir).unwrap(),json!({"mcpServers":{}}));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn a_check_tells_what_a_server_can_do_or_why_it_does_not_start(){
        let dir=folder();
        let run=|name:&str,text:&str|{let file=dir.join(name);fs::write(&file,format!("\u{feff}$e=[Text.UTF8Encoding]::new($false);[Console]::InputEncoding=$e;[Console]::OutputEncoding=$e\n{text}")).unwrap();greet(os::scripted(&file))};
        // Notices and questions come in between, and the tools on two pages.
        let v=run("good.ps1",r#"function say($s){[Console]::Out.WriteLine($s)}
while($null -ne ($l=[Console]::In.ReadLine())){
  $m=$l|ConvertFrom-Json
  if($m.method -eq 'initialize'){
    say 'starting'; say '{"jsonrpc":"2.0","method":"notifications/message","params":{}}'; say '{"jsonrpc":"2.0","id":0,"method":"ping"}'
    say '{"jsonrpc":"2.0","id":0,"result":{"capabilities":{"tools":{}},"serverInfo":{"name":"lab","title":"实验台"}}}'
  }
  if($m.method -eq 'tools/list' -and !$m.params.cursor){say ('{"jsonrpc":"2.0","id":'+$m.id+',"result":{"tools":[{},{}],"nextCursor":"2"}}')}
  if($m.params.cursor -eq '2'){say ('{"jsonrpc":"2.0","id":'+$m.id+',"result":{"tools":[{}]}}')}
}"#);
        assert_eq!(v,Ok(json!({"title":"实验台","tools":3})));
        let why=run("bad.ps1","[Console]::Error.WriteLine('找不到 COM4');exit 1").unwrap_err();
        assert!(why.ends_with("找不到 COM4"),"{why}");
        assert!(greet(os::command("no-such-program")).unwrap_err().starts_with("没能启动"));
        fs::remove_dir_all(dir).unwrap();
    }
}
