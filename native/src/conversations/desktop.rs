//! Desktop catalogue entries are addresses, never evidence. Only a confirmed
//! study may issue a request. Raw chat messages never enter the GUI or a draft.
use super::*;
use std::time::{Instant,Duration};
fn root()->Res<PathBuf>{workspace::child(&crate::data()?,"DesktopChats")}
pub(super) fn merge(rows:&mut BTreeMap<String,Entry>)->Res<()>{
    let path=workspace::child(&root()?,"index.json")?;
    if !path.is_file(){return Ok(())}
    let bytes=fs::read(&path).map_err(|_|CHANGED)?;
    let data:Value=serde_json::from_slice(&bytes).map_err(|_|CHANGED)?;
    for v in data["entries"].as_array().ok_or(CHANGED)?{
        let Some(id)=identity(v)else{continue};
        let e=Entry{path:path.clone(),origin:"ChatGPT".into(),identity:Some(id),part:None,
            title:value(v,"title"),project:value(v,"project"),archived:v["archived"]==true,
            version:String::new(),modified:v["updated"].as_u64().unwrap_or(0)};
        let key=e.id();
        if let Some(old)=rows.get_mut(&key)&&old.project.is_empty()&&!e.project.is_empty(){
            old.project=e.project.clone();
        }
        if rows.get(&key).is_none_or(|old|old.part.is_none()&&old.modified<e.modified){
            rows.insert(key,e);
        }
    }
    Ok(())
}
pub(crate) fn connected_here()->bool{connected().is_some()}
fn signal()->Res<PathBuf>{workspace::child(&root()?,"reader.json")}
fn connected()->Option<String>{
    let file=signal().ok()?;
    if file.metadata().ok()?.modified().ok()?.elapsed().ok()?>Duration::from_secs(90){return None}
    let data:Value=serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    if data["pid"].as_u64().is_some_and(|v|v!=std::process::id() as u64){return None}
    let id=data["id"].as_str()?;
    (id.len()==32&&id.bytes().all(|c|c.is_ascii_hexdigit())).then(||id.to_string())
}
struct Order(PathBuf);
impl Drop for Order{
    fn drop(&mut self){let _=fs::remove_file(&self.0);}
}
// A submitted selection owns the connection attempt. Only interactive study
// jobs can open the registered desktop handler. Indexing and CLI jobs cannot.
pub(super) fn fetch(rows:&[Entry],cancelled:impl Fn()->bool,progress:Option<&dyn Fn(&str)>)->Res<PathBuf>{
    let mut restart=false;
    loop{
        if cancelled(){return Err("已停止读取所选对话。".into())}
        let reader=if let Some(reader)=connected(){reader}else{
            let report=progress.ok_or("本机没有可用的桌面读取会话。")?;
            report("正在唤起桌面 Codex，勾选和本轮任务已保留…");
            launch_reader()?;
            report("等待桌面 Codex 接入。若桌面端只显示未发送的请求，请在该窗口发送一次，接通后会自动继续。");
            let start=Instant::now();
            loop{
                if cancelled(){return Err("已停止读取所选对话。".into())}
                if let Some(reader)=connected(){break reader}
                if start.elapsed()>=Duration::from_secs(120){
                    return Err("桌面 Codex 未接收请求。勾选仍在，可直接重试本轮。".into())
                }
                std::thread::sleep(Duration::from_millis(300))
            }
        };
        if let Some(report)=progress{report(&format!("桌面 Codex 已接入，正在读取 {} 条勾选对话…",rows.len()))}
        match transfer(rows,&reader,&cancelled,progress){
            Err(_) if progress.is_some()&&!cancelled()&&!restart&&connected().as_deref()!=Some(&reader)=>{
                restart=true;
            }
            result=>return result,
        }
    }
}

fn transfer(rows:&[Entry],reader:&str,cancelled:&dyn Fn()->bool,progress:Option<&dyn Fn(&str)>)->Res<PathBuf>{
    let root=root()?;
    let key=format!("{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos());
    let request=workspace::child(&root,&format!("request-{key}.json"))?;
    let order=Order(request);
    let list=rows.iter().map(|r|json!({"id":r.identity})).collect::<Vec<_>>();
    workspace::replace(&root,&order.0,json!({"reader":reader,"key":key,"items":list}).to_string().as_bytes())?;
    let result=workspace::child(&root,&format!("selected-{key}.json"))?;
    let fail=workspace::child(&root,&format!("failed-{key}.json"))?;
    let progress_file=Order(workspace::child(&root,&format!("progress-{key}.json"))?);
    let mut last=0;
    let start=Instant::now();
    loop{
        if cancelled(){return Err("已停止读取所选对话。".into())}
        if fail.is_file(){
            let _=fs::remove_file(fail);
            return Err("桌面端未能完成本次读取。".into())
        }
        if result.is_file(){return Ok(result)}
        if let Some(report)=progress&&progress_file.0.is_file()
            &&let Ok(bytes)=fs::read(&progress_file.0)&&let Ok(data)=serde_json::from_slice::<Value>(&bytes)
            &&let Some(n)=data["done"].as_u64()&&n>last&&n<=rows.len() as u64{
            last=n;
            report(&format!("已处理 ChatGPT 对话 {n} / {}",rows.len()))
        }
        if start.elapsed()>Duration::from_secs(1800)||connected().as_deref()!=Some(reader){
            return Err("桌面 Codex 连接已中断，勾选已保留。".into())
        }
        std::thread::sleep(Duration::from_millis(250))
    }
}

// Only the current Windows user can decrypt a confirmed selection. Never put
// chat sources beside the EXE, in synced knowledge or in a bot volume.
fn storage()->Res<PathBuf>{workspace::child(&crate::data()?,"DesktopChats/selected")}
fn cache_path(entry:&Entry)->Res<PathBuf>{
    workspace::child(&storage()?,&format!("{}.bin",entry.id()))
}
const STORAGE_ERR:&str="本机无法保存所选 ChatGPT 对话，请检查当前 Windows 账户的应用数据目录。";
fn protect(bytes:&[u8],seal:bool)->Res<Vec<u8>>{
    use windows_sys::Win32::{Foundation::LocalFree,Security::Cryptography::{
        CryptProtectData,CryptUnprotectData,CRYPT_INTEGER_BLOB,CRYPTPROTECT_UI_FORBIDDEN}};
    let input=CRYPT_INTEGER_BLOB{cbData:bytes.len().try_into().map_err(|_|STORAGE_ERR)?,pbData:bytes.as_ptr() as *mut u8};
    let mut output=CRYPT_INTEGER_BLOB{cbData:0,pbData:std::ptr::null_mut()};
    let null=std::ptr::null();
    unsafe{
        let ok=if seal{
            CryptProtectData(&input,std::ptr::null(),null,std::ptr::null(),std::ptr::null(),CRYPTPROTECT_UI_FORBIDDEN,&mut output)
        }else{
            CryptUnprotectData(&input,std::ptr::null_mut(),null,std::ptr::null(),std::ptr::null(),CRYPTPROTECT_UI_FORBIDDEN,&mut output)
        };
        if ok==0||output.pbData.is_null(){return Err(STORAGE_ERR.into())}
        let raw=std::slice::from_raw_parts_mut(output.pbData,output.cbData as usize);
        let result=raw.to_vec();
        raw.fill(0);
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}
pub(super) fn cached(entry:&Entry)->Option<Value>{
    let path=cache_path(entry).ok()?;
    if !path.is_file()||path.metadata().ok()?.len()>72*1024*1024{return None}
    let raw=protect(&fs::read(path).ok()?,false).ok()?;
    let mut obj:Value=serde_json::from_slice(&raw).ok()?;
    if obj["v"]!=1||obj["key"]!=entry.id()||obj["updated"]!=entry.modified||identity(&obj["chat"])!=entry.identity{return None}
    Some(obj["chat"].take())
}
pub(super) fn save(entry:&Entry,chat:&Value)->Res<()>{
    if identity(chat)!=entry.identity||!chat["mapping"].is_object(){return Err(CHANGED.into())}
    let dir=storage()?;
    crate::knowledge::create(&dir)?;
    let encoded=serde_json::to_vec(&json!({"v":1,"updated":entry.modified,"key":entry.id(),"chat":chat})).map_err(|_|STORAGE_ERR)?;
    workspace::replace(&dir,&cache_path(entry)?,&protect(&encoded,true)?)
}
pub(super) fn clear_cache()->Res<()>{
    let dir=storage()?;
    if !dir.exists(){return Ok(())}
    for file in fs::read_dir(&dir).map_err(|_|STORAGE_ERR)?{
        let file=file.map_err(|_|STORAGE_ERR)?;
        let name=file.file_name().to_string_lossy().to_string();
        if name.strip_suffix(".bin").is_some_and(|s|s.len()==64&&s.bytes().all(|b|b.is_ascii_hexdigit())){
            let p=workspace::child(&dir,&name)?;
            if p.is_file(){fs::remove_file(p).map_err(|_|STORAGE_ERR)?}
        }
    }
    Ok(())
}
pub(crate) fn info()->Res<Value>{
    let dir=storage()?;
    let count=if dir.is_dir(){fs::read_dir(dir).map_err(|_|STORAGE_ERR)?.flatten().filter(|e|e.path().extension().is_some_and(|s|s=="bin")).count()}else{0};
    let connected=connected_here()||connection::ready();
    Ok(json!({"connected":connected,"connecting":!connected&&connection::connecting(),"cached":count,
        "catalog":workspace::child(&root()?,"index.json")?.metadata().ok().and_then(|m|m.modified().ok())
            .and_then(|v|v.duration_since(UNIX_EPOCH).ok()).map(|d|d.as_millis())}))
}

// Use this only for an explicitly submitted selection, without invoking a model
// or publishing anything. The GUI uses the same Selected::include_with path.
pub(crate) fn resume_selection()->Res<usize>{
    let settings=super::imports::handle("chatImports")?;
    let ids=settings["selected"].as_array().ok_or(CHANGED)?;
    if ids.is_empty(){return Ok(0)}
    super::imports::prepare(ids)?;
    let mut chosen=Selected::default();
    let mut sources=BTreeMap::new();
    chosen.include(ids,&mut sources)?;
    Ok(sources.len())
}


// The bundled reader is run only by the desktop agent, with its normal
// first-party permissions. A protocol launch is never a successful connection.
pub(crate) fn attach()->Res<Value>{
    if connected_here()||connection::ready(){return info()}
    launch_reader()
}
fn launch_reader()->Res<Value>{
    let dir=root()?;
    crate::knowledge::create(&dir)?;
    let script=format!("{}\ntext(await serveLabTwin(tools,{}))\n",include_str!("../../../tools/desktop-codex.js"),std::process::id());
    let hash=evidence::digest(script.as_bytes());
    let src=workspace::child(&dir,&format!("reader-{}.js",&hash[..16]))?;
    workspace::replace(&dir,&src,script.as_bytes())?;
    let prompt=format!("请连接我已打开的 LabTwin 窗口。用桌面端已授权的会话工具，在本机完成标题同步和按勾选取回正文。请审阅 {}（SHA256 {}），用 functions.exec 执行该 JavaScript。只读取我点击蒸馏后请求的对话，勿展示原文或读取凭证，窗口关闭即结束。",src.display(),hash);
    let mut url=String::from("codex://new?prompt=");
    for b in prompt.bytes(){
        if b.is_ascii_alphanumeric()||b"-_.~".contains(&b){url.push(b as char)}
        else{url.push_str(&format!("%{b:02X}"))}
    }
    let wide=url.encode_utf16().chain([0]).collect::<Vec<_>>();
    let opened=unsafe{windows_sys::Win32::UI::Shell::ShellExecuteW(std::ptr::null_mut(),std::ptr::null(),
        wide.as_ptr(),std::ptr::null(),std::ptr::null(),1) as isize>32};
    if !opened{return Err("未能打开本机 Codex 桌面应用，当前选择保留。".into())}
    Ok(json!({"connected":false,"launched":true}))
}

pub(crate) fn sync()->Res<Value>{
    if !connected_here()&&connection::ready(){
        let data=connection::catalog()?;
        let dir=root()?;
        crate::knowledge::create(&dir)?;
        let bytes=data.to_string();
        if bytes.len()>48*1024*1024{return Err("对话目录过大。".into())}
        workspace::replace(&dir,&workspace::child(&dir,"index.json")?,bytes.as_bytes())?;
    }else if let Some(reader)=connected(){
        let dir=root()?;
        workspace::replace(&dir,&workspace::child(&dir,"sync-request.json")?,json!({"reader":reader}).to_string().as_bytes())?;
    }else{return attach()}
    info()
}
