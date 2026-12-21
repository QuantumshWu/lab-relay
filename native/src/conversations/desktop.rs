//! Optional, user-initiated ChatGPT desktop handoff. The desktop owns
//! authentication. LabTwin never reads a browser profile, token or cookie.
use super::*;
use serde::Deserialize;
use std::time::{Duration,Instant,SystemTime};

const NAME:&str="ChatGPT 桌面";
const BRIDGE:&str=include_str!("desktop.js");
const FAILED:&str="桌面端未能完成读取。请核对账号、客户端和会话，或从聊天导出包选取。";
const DISK:&str="无法读写桌面对话目录，请检查当前账户的本机应用目录。";
const INDEX_LIMIT:u64=48*1024*1024;

#[derive(Deserialize)]
struct Row{id:String,title:String,updated:u64,project:String,archived:bool,work:bool}
#[derive(Deserialize)]
struct Index{entries:Vec<Row>,partial:usize}
#[derive(Deserialize)]
struct Reply{id:String,messages:Vec<(String,String)>,partial:bool}

struct Transfer{
    dir:PathBuf,started:Instant,catalog:bool,imported:bool,
    expected:Vec<(String,String)>,received:usize,partial:usize,buffer:BTreeMap<String,String>,
}
#[derive(Default)]
struct State{
    active:Option<Transfer>,
    // Only selected answers are kept here, scoped to this window. The
    // persistent title index never contains messages or conversation summaries.
    selected:BTreeMap<String,String>,
}
static STATE:OnceLock<Mutex<State>>=OnceLock::new();
fn state()->Res<std::sync::MutexGuard<'static,State>>{
    STATE.get_or_init(Default::default).lock().map_err(|_|FAILED.into())
}
fn root()->Res<PathBuf>{workspace::child(&crate::data()?,"DesktopChats")}
fn index_file()->Res<PathBuf>{workspace::child(&root()?,"index.json")}

fn read_limited(file:&Path,limit:u64)->Res<Vec<u8>>{
    workspace::check_link(file)?;
    let mut b=vec![];
    fs::File::open(file).and_then(|f|f.take(limit+1).read_to_end(&mut b)).map_err(|_|DISK)?;
    if b.len() as u64>limit{return Err("桌面端返回的内容过大，请按专题分开选择或使用聊天导出包。".into())}
    Ok(b)
}
fn catalog(bytes:&[u8])->Res<Index>{
    let index:Index=serde_json::from_slice(bytes).map_err(|_|FAILED)?;
    if index.entries.iter().any(|e|e.id.is_empty()||e.id.len()>160||
        !e.id.bytes().all(|c|c.is_ascii_alphanumeric()||matches!(c,b'-'|b'_'))){return Err(FAILED.into())}
    Ok(index)
}
fn persist_index(file:&Path)->Res<Value>{
    let data=catalog(&read_limited(file,INDEX_LIMIT)?)?;
    let mut seen=BTreeSet::new();
    let rows=data.entries.into_iter().filter(|r|seen.insert(r.id.clone())).map(|r|{
        let text=title(&r.title);
        json!({"title":if text.is_empty(){"未命名对话"}else{&text},"id":r.id,"updated":r.updated,
            "project":title(&r.project),"work":r.work,"archived":r.archived})
    }).collect::<Vec<_>>();
    let output=json!({"entries":rows,"partial":data.partial}).to_string();
    if output.len() as u64>INDEX_LIMIT{return Err(FAILED.into())}
    workspace::replace(&root()?,&index_file()?,output.as_bytes())?;
    Ok(json!({"state":"listed","count":rows.len(),"partial":data.partial}))
}
pub(super) fn extend(entries:&mut Vec<Entry>)->Res<()>{
    let path=index_file()?;
    if !path.exists(){return Ok(())}
    let names=catalog(&read_limited(&path,INDEX_LIMIT)?)?;
    for row in names.entries{
        let mut project=row.project;
        if row.work{project=if project.is_empty(){"Work".into()}else{format!("Work · {project}")}}
        entries.push(Entry{
            path:path.clone(),origin:NAME.into(),version:evidence::digest(format!("{}\n{}",row.id,row.updated).as_bytes()),
            identity:Some(row.id),title:row.title,project,modified:row.updated,archived:row.archived,part:None
        })
    }
    Ok(())
}
pub(super) fn copy_selected(e:&Entry,out:&mut impl Write)->Res<()>{
    let s=state()?;
    let text=s.selected.get(&e.id()).ok_or("请重新确认要整理的 ChatGPT 对话。")?;
    out.write_all(text.as_bytes()).map_err(|_|DISK.into())
}

fn escape(text:&str)->String{
    let mut url=String::new();
    for b in text.bytes(){
        if b.is_ascii_alphanumeric()||b"-_.~".contains(&b){url.push(b as char)}
        else{url.push_str(&format!("%{b:02X}"))}
    }
    url
}

fn begin(s:&mut State,catalog:bool)->Res<Value>{
    cancel(s);
    let base=root()?;
    fs::create_dir_all(&base).map_err(|_|DISK)?;
    let nonce=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let dir=workspace::child(&base,&format!("sync-{:x}{nonce:x}",std::process::id()))?;
    fs::create_dir(&dir).map_err(|_|DISK)?;
    let name=dir.to_str().ok_or(DISK)?;
    if name.chars().any(char::is_control){return Err(DISK.into())}
    let script=format!("{BRIDGE}\ntext(await syncChatGPT(tools,{}))\n",json!(name));
    let hash=evidence::digest(script.as_bytes());
    workspace::replace(&dir,&workspace::child(&dir,"sync.js")?,script.as_bytes())?;
    let intent=if catalog{"请先列出 ChatGPT 桌面端的普通、Work 和归档对话标题，等我回 LabTwin 勾选。"}else{"我已在 LabTwin 勾选对话。"};
    let prompt=format!("帮我同步到本机 LabTwin。{intent}只取已选对话的可见问答，不读其他正文或登录材料，不上传。请审阅 {name}\\sync.js（SHA256 {hash}），确认范围后用 functions.exec 运行该 JavaScript，使用 codex_app 的 list_threads 和 read_thread。等待勾选时保持运行，只报告数量或失败原因。");
    let url=format!("codex://new?path={}&prompt={}",escape(name),escape(&prompt));
    s.active=Some(Transfer{dir,started:Instant::now(),catalog,imported:false,expected:vec![],received:0,partial:0,buffer:Default::default()});
    Ok(json!({"state":"waiting","prompt":prompt,"url":url}))
}

fn cancel(s:&mut State){
    if let Some(t)=s.active.take(){
        let _=fs::File::create_new(t.dir.join("cancel"));
        // Only the fixed files created for this request are removed. Do not
        // follow untrusted filenames supplied by the helper.
        for i in 0..t.expected.len(){let _=fs::remove_file(t.dir.join(format!("response-{i}.json")));}
        let _=fs::remove_file(t.dir.join("catalog.json"));
        for name in ["choice.json","progress.json","done.json","failed.json","closed.json","sync.js"]{
            let _=fs::remove_file(t.dir.join(name));
        }
    }
}
fn launch(mut response:Value)->Res<Value>{
    let url=response["url"].take();
    if let Some(url)=url.as_str(){response["opened"]=json!(crate::open(url).is_ok());}
    Ok(response)
}

fn request(a:&Value)->Res<Value>{
    let mut keys=BTreeSet::new();
    let mut items=vec![];
    let mut ids=vec![];
    // Drop the catalog lock before opening the app, reading or waiting.
    {
        let table=cache().lock().map_err(|_|CHANGED)?;
        for id in a["ids"].as_array().ok_or(CHANGED)?{
            let key=id.as_str().ok_or(CHANGED)?;
            if !keys.insert(key.to_owned()){continue}
            let entry=table.get(key).filter(|x|x.origin==NAME).ok_or(CHANGED)?;
            let raw=entry.identity.as_deref().ok_or(CHANGED)?;
            items.push(json!({"id":raw,"updated":entry.modified}));
            ids.push((key.to_owned(),raw.to_owned()));
        }
    }
    if ids.is_empty(){return Err(CHANGED.into())}
    let mut s=state()?;
    if ids.iter().all(|(key,_)|s.selected.contains_key(key)){
        cancel(&mut s);
        s.selected.retain(|k,_|keys.contains(k));
        return Ok(json!({"state":"ready","count":keys.len()}))
    }
    let waiting=s.active.as_ref().is_some_and(|t|t.catalog&&t.imported&&t.expected.is_empty()&&
        t.started.elapsed()<Duration::from_secs(560)&&!t.dir.join("closed.json").exists()&&!t.dir.join("failed.json").exists());
    let mut reply=if waiting{json!({"state":"reading"})}else{begin(&mut s,false)?};
    let t=s.active.as_mut().ok_or(FAILED)?;
    t.expected=ids;t.started=Instant::now();
    workspace::replace(&t.dir,&workspace::child(&t.dir,"choice.json")?,json!({"items":items}).to_string().as_bytes())?;
    reply["total"]=json!(t.expected.len());
    drop(s);launch(reply)
}

fn poll()->Res<Value>{
    let mut s=state()?;
    let t=s.active.as_mut().ok_or("桌面同步已结束。")?;
    if t.started.elapsed()>Duration::from_secs(900){cancel(&mut s);return Err("桌面同步已超时，请重新连接。".into())}
    if t.dir.join("failed.json").exists(){cancel(&mut s);return Err(FAILED.into())}
    if t.dir.join("closed.json").exists()&&!t.expected.is_empty(){
        cancel(&mut s);return Err("桌面同步已结束。请重新确认所选对话。".into())
    }
    if t.catalog&&!t.imported{
        let file=workspace::child(&t.dir,"catalog.json")?;
        if !file.is_file(){
            let count=workspace::child(&t.dir,"progress.json").ok().and_then(|p|read_limited(&p,128).ok())
                .and_then(|b|serde_json::from_slice::<Value>(&b).ok()).and_then(|v|v["count"].as_u64());
            return Ok(json!({"state":"waiting","count":count}))
        }
        let result=persist_index(&file)?;
        t.imported=true;
        let _=fs::remove_file(file);
        return Ok(result)
    }
    let count=t.expected.len();
    while let Some((key,raw))=t.expected.get(t.received){
        let p=workspace::child(&t.dir,&format!("response-{}.json",t.received))?;
        if !p.is_file(){break}
        let row:Reply=serde_json::from_slice(&read_limited(&p,64*1024*1024)?).map_err(|_|FAILED)?;
        if row.id!=*raw{return Err(CHANGED.into())}
        let mut body=String::new();
        for (kind,text) in row.messages{
            let role=match kind.as_str(){"user"=>"本人","assistant"=>"助手",_=>continue};
            if !text.trim().is_empty(){body.push_str(&format!("## {role}\n{text}\n\n"))}
        }
        if body.is_empty(){return Err("所选对话没有可见文字。".into())}
        t.buffer.insert(key.clone(),body);
        if row.partial{t.partial+=1}
        t.received+=1;
        let _=fs::remove_file(p);
    }
    if count>0&&t.received==count&&t.dir.join("done.json").is_file(){
        let partial=t.partial;
        let ready=std::mem::take(&mut t.buffer);
        cancel(&mut s);s.selected=ready;
        return Ok(json!({"state":"ready","count":count,"partial":partial}))
    }
    Ok(json!({"state":"reading","received":t.received,"total":count}))
}
pub(crate) fn handle(op:&str,a:&Value)->Res<Value>{
    match op{
        "desktopCatalog"=>{let mut s=state()?;launch(begin(&mut s,true)?)},
        "desktopRead"=>request(a),
        "desktopPoll"=>poll(),
        "desktopCancel"=>{let mut s=state()?;cancel(&mut s);if a["forget"]==true{s.selected.clear()}Ok(json!({}))},
        "desktopForget"=>{
            let mut s=state()?;cancel(&mut s);s.selected.clear();
            let p=index_file()?;
            if p.is_file(){fs::remove_file(p).map_err(|_|DISK)?;}
            Ok(json!({}))
        }
        _=>Err(FAILED.into())
    }
}
