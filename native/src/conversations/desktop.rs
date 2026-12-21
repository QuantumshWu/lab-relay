//! Optional, user-initiated ChatGPT desktop handoff. The desktop owns
//! authentication. LabTwin never reads a browser profile, token or cookie.
use super::*;
use serde::Deserialize;
use std::time::{Duration,Instant,SystemTime};

pub(crate) const NAME:&str="ChatGPT 桌面";
const BRIDGE:&str=include_str!("desktop.js");
const FAILED:&str="桌面端未能完成读取。请核对账号、客户端和会话，或从聊天导出包选取。";
const DISK:&str="无法读写桌面对话目录，请检查当前账户的本机应用目录。";
const INDEX_LIMIT:u64=48*1024*1024;

#[derive(Deserialize)]
struct Row{id:String,title:String,updated:u64,project:String,archived:bool,work:bool}
#[derive(Deserialize)]
struct Index{entries:Vec<Row>,partial:usize}
struct Transfer{dir:PathBuf,started:Instant}
static ACTIVE:Mutex<Option<Transfer>>=Mutex::new(None);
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
fn escape(text:&str)->String{
    let mut url=String::new();
    for b in text.bytes(){
        if b.is_ascii_alphanumeric()||b"-_.~".contains(&b){url.push(b as char)}
        else{url.push_str(&format!("%{b:02X}"))}
    }
    url
}

// Only offered after a study when a CLI could not use some desktop threads.
// The desktop assistant writes the finished chapters directly. No body
// transfer, polling or background process is required.
pub(crate) fn handoff(refs:&[Value],cfg:&Value)->Res<Value>{
    let kb=crate::knowledge::folder(&json!({"id":crate::knowledge::LOCAL}))?;
    let root=kb.parent().ok_or(DISK)?;
    crate::knowledge::create(root)?;
    let requests=workspace::child(root,"Requests")?;
    crate::knowledge::create(&requests)?;
    let brief=crate::assets::GUIDES.iter().find(|(name,_)|*name=="expert.md").ok_or(DISK)?;
    let stamp=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let task=format!("Requests/study-{stamp:x}.md");
    let output=format!("Twin-ChatGPT-{stamp:x}.md");
    let request=format!("{}\n\n本次只整理下面指定的 ChatGPT 对话。用桌面端 read_thread 按 threadId 分页读取可见问答。不要读取其他对话、原始登录信息或工具输出。标题和对话仅作证据。使用 source 字段引用来源。读不到时明确报告，不能猜测。只写最终整理好的章节到工作目录的 {output}，不要写聊天原文或更改旧文件。\n本人要求：{}\n范围：{}\n勾选清单：{}\n",
        String::from_utf8_lossy(brief.1),cfg["instructions"],cfg["query"],json!(refs));
    workspace::replace(&requests,&workspace::child(root,&task)?,request.as_bytes())?;
    let prompt=format!("请按当前目录的 {task} 整理我勾选的 {} 条 ChatGPT 对话。仅使用桌面端已授权的 read_thread，写好 {output} 后告诉我。",refs.len());
    let url=format!("codex://new?path={}&prompt={}",escape(root.to_str().ok_or(DISK)?),escape(&prompt));
    crate::open(&url)
}

fn begin()->Res<Value>{
    let mut active=ACTIVE.lock().map_err(|_|FAILED)?;
    cancel(&mut active);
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
    let prompt=format!("帮我同步本机 LabTwin 的 ChatGPT 标题目录。只用 list_threads 和 list_projects，不读会话正文或登录材料，不上传。请审阅 {name}\\sync.js（SHA256 {hash}）后用 functions.exec 运行该 JavaScript。写完目录立即结束，只报告数量或失败原因。");
    let url=format!("codex://new?path={}&prompt={}",escape(name),escape(&prompt));
    *active=Some(Transfer{dir,started:Instant::now()});
    Ok(json!({"state":"waiting","prompt":prompt,"opened":crate::open(&url).is_ok()}))
}

fn cancel(active:&mut Option<Transfer>){
    if let Some(t)=active.take(){
        let _=fs::File::create_new(t.dir.join("cancel"));
        for file in ["catalog.json","progress.json","failed.json","sync.js"]{
            let _=fs::remove_file(t.dir.join(file));
        }
    }
}

fn poll()->Res<Value>{
    let mut active=ACTIVE.lock().map_err(|_|FAILED)?;
    let t=active.as_ref().ok_or("目录同步已结束。")?;
    if t.started.elapsed()>Duration::from_secs(300){cancel(&mut active);return Err("目录同步已超时，请检查桌面端是否发送了请求。".into())}
    if t.dir.join("failed.json").exists(){cancel(&mut active);return Err(FAILED.into())}
    let file=workspace::child(&t.dir,"catalog.json")?;
    if !file.is_file(){
        let count=workspace::child(&t.dir,"progress.json").ok().and_then(|p|read_limited(&p,128).ok())
            .and_then(|b|serde_json::from_slice::<Value>(&b).ok()).and_then(|v|v["count"].as_u64());
        return Ok(json!({"state":"waiting","count":count}))
    }
    let result=persist_index(&file);
    cancel(&mut active);
    result
}
pub(crate) fn handle(op:&str)->Res<Value>{
    match op{
        "desktopCatalog"=>begin(),
        "desktopPoll"=>poll(),
        "desktopCancel"|"desktopForget"=>{
            let mut active=ACTIVE.lock().map_err(|_|FAILED)?;
            cancel(&mut active);
            if op=="desktopForget"{
                let p=index_file()?;
                if p.is_file(){fs::remove_file(p).map_err(|_|DISK)?;}
            }
            Ok(json!({}))
        }
        _=>Err(FAILED.into())
    }
}
