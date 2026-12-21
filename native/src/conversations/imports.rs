//! User-provided exports. Indexes contain titles and file positions only.
//! An export never becomes part of a profile, a portable document or a public build.
use super::*;
use serde::{Deserialize,Serialize};
const BAD:&str="无法读取本机的 ChatGPT 来源设置。请在对话列表中清除已记住的文件。";
const MISSING:&str="上次勾选的 ChatGPT 对话缺少本地正文。请放回对应的导出包或改选，不会跳过缺失的对话。";
static LOCK:Mutex<()>=Mutex::new(());
#[derive(Default,Serialize,Deserialize)]
struct Saved{
    #[serde(default)] files:BTreeSet<PathBuf>,
    #[serde(default)] selected:BTreeSet<String>,
}
fn folder()->Res<PathBuf>{
    let exe=std::env::current_exe().map_err(|_|BAD)?;
    workspace::child(exe.parent().ok_or(BAD)?,"ChatGPT")
}
fn settings()->Res<PathBuf>{workspace::child(&crate::data()?,"chat-imports.json")}
fn load()->Res<Saved>{
    let p=settings()?;
    if !p.exists(){return Ok(Saved::default())}
    if p.metadata().map_err(|_|BAD)?.len()>8*1024*1024{return Err(BAD.into())}
    serde_json::from_slice(&fs::read(p).map_err(|_|BAD)?).map_err(|_|BAD.into())
}
fn save(data:&Saved)->Res<()>{
    let b=serde_json::to_vec(data).map_err(|_|BAD)?;
    if b.len()>8*1024*1024{return Err(BAD.into())}
    workspace::replace(&crate::data()?,&settings()?,&b)
}

pub(crate) fn handle(op:&str)->Res<Value>{
    let _lock=LOCK.lock().map_err(|_|BAD)?;
    match op{
        "openChatImports"=>{
            let path=folder()?;
            crate::knowledge::create(&path)?;
            crate::open(path.to_str().ok_or(BAD)?)
        }
        "forgetChatImports"=>{
            let path=settings()?;
            if path.is_file(){fs::remove_file(path).map_err(|_|BAD)?;}
            let old=workspace::child(&crate::data()?,"DesktopChats/index.json")?;
            if old.is_file(){fs::remove_file(old).map_err(|_|BAD)?;}
            cache().lock().map_err(|_|CHANGED)?.retain(|_,e|e.origin!="ChatGPT");
            INDEX.lock().map_err(|_|BAD)?.clear();
            Ok(json!({}))
        }
        _=>{let s=load()?;Ok(json!({"selected":s.selected,"files":s.files.len()}))}
    }
}

fn official(path:&Path)->bool{
    let name=path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    name.ends_with(".zip")||(name.starts_with("conversations")&&name.ends_with(".json"))
}
// No scans of Downloads, arbitrary siblings of a picked file, browser or app profiles.
fn files(s:&Saved)->Res<BTreeSet<PathBuf>>{
    let mut paths=s.files.clone();
    let dir=folder()?;
    if dir.exists(){
        for e in fs::read_dir(&dir).map_err(|_|"无法读取 EXE 旁的 ChatGPT 文件夹。")?{
            let p=e.map_err(|_|BAD)?.path();
            if official(&p)&&p.is_file(){paths.insert(p);}
        }
    }
    if paths.len()>4096{return Err("导出文件超过 4096 份，请移出不再使用的旧版本。".into())}
    Ok(paths)
}

static INDEX:Mutex<BTreeMap<PathBuf,(String,Vec<Entry>)>>=Mutex::new(BTreeMap::new());
fn read_index(p:&Path,force:bool)->Res<Vec<Entry>>{
    let stamp=version(p)?.0;
    if !force&&let Some((old,rows))=INDEX.lock().map_err(|_|BAD)?.get(p)&&old==&stamp{return Ok(rows.clone())}
    let rows=exported(p)?;
    if version(p)?.0!=stamp{return Err(CHANGED.into())}
    if rows.iter().any(|e|e.origin=="ChatGPT"){
        INDEX.lock().map_err(|_|BAD)?.insert(p.to_owned(),(stamp,rows.clone()));
    }
    Ok(rows)
}
fn order(e:&Entry)->(u64,u128,&Path){
    (e.modified,e.version.split_once('-').and_then(|(_,s)|s.parse().ok()).unwrap_or(0),&e.path)
}

// Pick one current revision per conversation. Duplicate titles are unrelated.
fn resolve(s:&mut Saved,explicit:&BTreeSet<PathBuf>,force:bool,errors:&mut Vec<String>,skipped:&mut usize)->Res<BTreeMap<String,Entry>>{
    let mut best:BTreeMap<String,Entry>=BTreeMap::new();
    let mut paths=files(s)?;
    paths.extend(explicit.iter().cloned());
    if paths.len()>4096{return Err("一次最多选择 4096 个文件。".into())}
    INDEX.lock().map_err(|_|BAD)?.retain(|p,_|paths.contains(p));
    for path in paths{
        let rows=if transcript(&path){
            if !compressed(&path)&&let Ok(rows)=read_index(&path,force){Ok(rows)}
            else{local_entry(path.clone(),"本机对话",false,&Threads::new()).map(|x|x.into_iter().collect())}
        }else{read_index(&path,force)};
        let rows=match rows{
            Ok(v)=>v,
            Err(e)=>{*skipped+=1;if !errors.contains(&e){errors.push(e)}continue}
        };
        if explicit.contains(&path)&&rows.iter().any(|e|e.origin=="ChatGPT"){
            s.files.insert(path.clone());
        }
        for e in rows{
            if e.origin!="ChatGPT"&&!explicit.contains(&path){continue}
            let key=e.id();
            if best.get(&key).is_none_or(|old|order(old)<order(&e)){best.insert(key,e);}
        }
    }
    Ok(best)
}

pub(super) fn list(args:&Value,errors:&mut Vec<String>,skipped:&mut usize)->Res<(Vec<Entry>,usize)>{
    let _lock=LOCK.lock().map_err(|_|BAD)?;
    let mut s=load()?;
    let before=s.files.clone();
    let added=args["exports"].as_array().into_iter().flatten().map(|v|v.as_str().map(PathBuf::from).ok_or(EXPORT))
        .collect::<Result<BTreeSet<_>,_>>().map_err(|_|EXPORT)?;
    let rows=resolve(&mut s,&added,args["refresh"]==true,errors,skipped)?;
    if before!=s.files&&args["remember"]==true{save(&s)?}
    Ok((rows.into_values().collect(),s.files.len()))
}

// Re-resolve the *same* stable IDs at study time, including after a restart or
// replacement ZIP. Do not substitute a different conversation by title.
pub(crate) fn prepare(ids:&[Value])->Res<()>{
    let _lock=LOCK.lock().map_err(|_|BAD)?;
    let mut s=load()?;
    let mut selected=BTreeSet::new();
    {
        let current=cache().lock().map_err(|_|CHANGED)?;
        for id in ids.iter().filter_map(Value::as_str){
            if s.selected.contains(id)||current.get(id).is_some_and(|e|e.origin=="ChatGPT"&&e.identity.is_some()){
                selected.insert(id.to_owned());
            }
        }
    }
    if !selected.is_empty(){
        let mut errors=vec![];let mut skipped=0;
        let rows=resolve(&mut s,&BTreeSet::new(),false,&mut errors,&mut skipped)?;
        if !selected.iter().all(|id|rows.contains_key(id)){return Err(MISSING.into())}
        let mut current=cache().lock().map_err(|_|CHANGED)?;
        for id in &selected{current.insert(id.clone(),rows[id].clone());}
    }
    if s.selected!=selected{s.selected=selected;save(&s)?}
    Ok(())
}
