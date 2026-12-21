//! Conversation selection is local. The UI gets safe metadata and opaque
//! IDs. Only confirmed IDs may become sources of a study, never a glob.
use crate::{evidence::{self,Source},materials,workspace};
use serde_json::{json,Value};
use std::{collections::{BTreeMap,BTreeSet,HashMap},fs,io::{BufRead,BufReader,Read,Seek,SeekFrom,Write},
    path::{Path,PathBuf},process::Stdio,sync::{Mutex,OnceLock},time::UNIX_EPOCH};
type Res<T>=Result<T,String>;
const CHANGED:&str="会话文件有更新或已移动，请重新选择。";
const EXPORT:&str="未能读取聊天导出。请选择含 conversations*.json 的 ZIP、JSON 或单个会话 JSONL。";
const MAX_FILE:u64=2_147_483_648;

#[derive(Clone)]
struct Entry{
    path:PathBuf,origin:String,title:String,project:String,modified:u64,
    version:String,archived:bool,part:Option<usize>,
}
impl Entry{
    fn id(&self)->String{
        evidence::digest(format!("chat-v1\n{}\n{:?}\n{}",self.path.to_string_lossy().to_lowercase(),self.part,self.version).as_bytes())
    }
    fn summary(&self)->Value{
        json!({"id":self.id(),"title":self.title,"source":self.origin,"project":self.project,
            "modified":self.modified,"archived":self.archived})
    }
}
static CATALOG:OnceLock<Mutex<BTreeMap<String,Entry>>>=OnceLock::new();
fn cache()->&'static Mutex<BTreeMap<String,Entry>>{CATALOG.get_or_init(Default::default)}

fn version(p:&Path)->Res<(String,u64)>{
    if !p.is_absolute()||p.ancestors().any(|a|workspace::check_link(a).is_err()){return Err(CHANGED.into())}
    let m=p.metadata().map_err(|_|CHANGED)?;
    if !m.is_file(){return Err(CHANGED.into())}
    let t=m.modified().ok().and_then(|m|m.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
    Ok((format!("{}-{}",m.len(),t.as_nanos()),t.as_millis() as u64))
}
fn title(raw:&str)->String{
    let raw=raw.split_once("## My request:").map_or(raw,|(_,s)|s).trim();
    if raw.starts_with(['<','!','/','{','['])||raw.starts_with("# AGENTS.md")||
        raw.starts_with("This session is being continued")||raw.contains("<environment_context>"){return String::new()}
    let clean=materials::clean_excerpt(raw,120);
    clean.lines().next().unwrap_or("").trim().trim_start_matches('#').trim().chars().take(88).collect()
}
fn value(v:&Value,k:&str)->String{title(v[k].as_str().unwrap_or(""))}
fn project(raw:&str)->String{
    let name=raw.trim_end_matches(['\\','/']).rsplit(['\\','/']).next().unwrap_or("");
    if name.is_empty()||name.starts_with('.')||std::env::var("USERNAME").is_ok_and(|v|name.eq_ignore_ascii_case(&v)){return String::new()}
    title(name)
}
fn codex_index(home:&Path)->HashMap<String,String>{
    let mut names=HashMap::new();
    let index=home.join("session_index.jsonl");
    if version(&index).is_err(){return names}
    if let Ok(f)=fs::File::open(index){
        for line in BufReader::new(f.take(32*1024*1024)).lines().map_while(Result::ok){
            if let Ok(v)=serde_json::from_str::<Value>(&line)&&let Some(id)=v["id"].as_str(){
                let name=value(&v,"thread_name");
                if !name.is_empty(){names.insert(id.to_owned(),name);}
            }
        }
    }
    names
}
fn first_text(v:&Value,kind:&str)->String{
    if let Some(text)=v.as_str(){return title(text)}
    v.as_array().into_iter().flatten().filter(|p|p["type"]==kind)
        .map(|p|value(p,"text")).find(|s|!s.is_empty()).unwrap_or_default()
}
fn local_entry(path:PathBuf,client:&str,archived:bool,names:&HashMap<String,String>)->Option<Entry>{
    let (version,modified)=version(&path).ok()?;
    let mut f=fs::File::open(&path).ok()?;
    let length=f.metadata().ok()?.len();
    if length==0{return None}
    let mut origin=client.to_string();
    let mut heading=String::new();let mut project_name=String::new();
    let mut first=String::new();
    // Bounded metadata scan. Do not decode tool transcripts, binaries or
    // the complete multi-gigabyte session history just to show this picker.
    let mut bytes=Vec::new();
    (&mut f).take(320*1024).read_to_end(&mut bytes).ok()?;
    if length>bytes.len() as u64 && client!="Codex"{
        f.seek(SeekFrom::Start(length.saturating_sub(64*1024).max(bytes.len() as u64))).ok()?;
        bytes.push(b'\n');
        f.take(64*1024).read_to_end(&mut bytes).ok()?;
    }
    for line in bytes.split(|b|*b==b'\n'){
        if line.is_empty(){continue}
        let Ok(v)=serde_json::from_slice::<Value>(line)else{continue};
        if v["isSidechain"]==true||v["isMeta"]==true{continue}
        let typ=v["type"].as_str().unwrap_or("");
        if project_name.is_empty(){project_name=project(v["cwd"].as_str().unwrap_or(""))}
        match typ{
            "session_meta"=>{
                let meta=&v["payload"];
                if meta["source"].get("subagent").is_some(){return None}
                origin="Codex".into();
                if let Some(id)=meta["id"].as_str()&&let Some(name)=names.get(id){heading=name.clone()}
                project_name=project(meta["cwd"].as_str().unwrap_or(""));
            }
            "response_item" if first.is_empty()&&v["payload"]["role"]=="user"=>{
                origin="Codex".into();first=first_text(&v["payload"]["content"],"input_text");
            }
            "event_msg" if first.is_empty()&&v["payload"]["type"]=="user_message"=>{
                origin="Codex".into();first=value(&v["payload"],"message")
            }
            "user" if first.is_empty()&&v["message"]["role"]=="user"=>{
                origin="Claude Code".into();first=first_text(&v["message"]["content"],"text")
            }
            "custom-title"=>{let t=value(&v,"customTitle");if !t.is_empty(){heading=t}}
            "ai-title" if heading.is_empty()=>heading=value(&v,"aiTitle"),
            _=>()
        }
        if client=="Codex"&&!heading.is_empty()&&!project_name.is_empty(){break}
    }
    if heading.is_empty(){heading=first}
    if heading.is_empty(){heading="未命名会话".into()}
    Some(Entry{path,version,origin,title:heading,project:project_name,modified,archived,part:None})
}
fn local()->Vec<Entry>{
    let mut rows=vec![];
    for (client,origin) in [("codex","Codex"),("claude","Claude Code")]{
        let Some(root)=materials::home(client)else{continue};
        let names=if client=="codex"{codex_index(&root)}else{HashMap::new()};
        let dirs:&[&str]=if client=="codex"{&["sessions","archived_sessions"]}else{&["projects"]};
        for prefix in dirs{
            let mut stack=vec![(root.join(prefix),0)];
            while let Some((parent,depth))=stack.pop(){
                if workspace::check_link(&parent).is_err(){continue}
                let Ok(files)=fs::read_dir(&parent)else{continue};
                for item in files.flatten(){
                    let p=item.path();
                    if workspace::check_link(&p).is_err(){continue}
                    if p.is_dir()&&depth<if client=="codex"{6}else{1}{stack.push((p,depth+1))}
                    else if p.is_file()&&p.extension().is_some_and(|e|e.eq_ignore_ascii_case("jsonl"))
                        &&let Some(entry)=local_entry(p,origin,*prefix=="archived_sessions",&names){rows.push(entry)}
                }
            }
        }
    }
    rows
}

// Accept an array, numbered arrays or one conversation object. Process one
// conversation at a time, skip unknown archive members, never extract paths.
fn objects(input:impl Read,mut consume:impl FnMut(usize,&Value)->Res<()>)->Res<()>{
    let mut reader=BufReader::with_capacity(128*1024,input.take(MAX_FILE+8192));
    let mut buf=Vec::new();let mut depth=0usize;let mut quoted=false;let mut escaped=false;
    let mut index=0usize;
    loop{
        let chunk=reader.fill_buf().map_err(|_|EXPORT)?;
        if chunk.is_empty(){break}
        let len=chunk.len();
        for &ch in chunk{
            if depth==0{
                if matches!(ch,b'['|b']'|b','|0xef|0xbb|0xbf)||ch.is_ascii_whitespace(){continue}
                if ch!=b'{'{return Err(EXPORT.into())}
                buf.clear();
            }
            if buf.len()>=64*1024*1024{return Err("导出包中有单条对话超过 64 MiB，请单独导出需要的对话。".into())}
            buf.push(ch);
            if quoted{
                if escaped{escaped=false}else if ch==b'\\'{escaped=true}else if ch==b'"'{quoted=false}
            }else if ch==b'"'{quoted=true}
            else if ch==b'{'{depth+=1}
            else if ch==b'}'{
                depth-=1;
                if depth==0{
                    let v=serde_json::from_slice::<Value>(&buf).map_err(|_|EXPORT)?;
                    if v["mapping"].is_object()||v["chat_messages"].is_array(){
                        consume(index,&v)?;index+=1;
                    }
                }
            }
        }
        reader.consume(len)
    }
    if depth!=0||index==0{return Err(EXPORT.into())}
    Ok(())
}
fn read_export(path:&Path,visit:impl FnMut(usize,&Value)->Res<()>)->Res<()>{
    if !evidence::allowed_path(path){return Err(EXPORT.into())}
    if path.extension().is_some_and(|s|s.eq_ignore_ascii_case("json")||s.eq_ignore_ascii_case("jsonl")){
        if path.metadata().map_err(|_|EXPORT)?.len()>MAX_FILE{return Err("请分卷选择不超过 2 GiB 的对话 JSON。".into())}
        return objects(fs::File::open(path).map_err(|_|EXPORT)?,visit)
    }
    if !path.extension().is_some_and(|s|s.eq_ignore_ascii_case("zip")){return Err(EXPORT.into())}
    let script=r#"$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$z=[IO.Compression.ZipFile]::OpenRead($env:LABTWIN_CHAT_EXPORT)
try {
  $out=[Console]::OpenStandardOutput()
  $size=0L
  $count=0
  foreach($entry in $z.Entries){
    if($entry.Name -notmatch '^conversations(?:[-_]?\d+)?\.json$'){continue}
    $size+=$entry.Length
    $count++
    if($size -gt 2147483648 -or $count -gt 4096){throw 'oversize'}
    $stream=$entry.Open()
    try {$stream.CopyTo($out);$out.WriteByte(10)}finally{$stream.Dispose()}
  }
  if($count -eq 0){throw 'no conversations'}
}finally{$z.Dispose()}"#;
    let mut child=crate::system(r"System32\WindowsPowerShell\v1.0\powershell.exe")
        .args(["-NoProfile","-NonInteractive","-Command",script])
        .env("LABTWIN_CHAT_EXPORT",path).stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped())
        .spawn().map_err(|_|EXPORT)?;
    let outcome=objects(child.stdout.take().ok_or(EXPORT)?,visit);
    if outcome.is_err(){let _=child.kill();}
    let status=child.wait().map_err(|_|EXPORT)?;
    outcome?;
    if !status.success(){return Err(EXPORT.into())}
    Ok(())
}

fn messages(v:&Value,mut accept:impl FnMut(bool,&str)){
    if let Some(nodes)=v["mapping"].as_object(){
        let mut path=vec![];
        if let Some(mut id)=v["current_node"].as_str(){
            let mut seen=BTreeSet::new();
            while let Some(n)=nodes.get(id){
                if !seen.insert(id){break}
                if n["message"].is_object(){path.push(&n["message"])}
                let Some(parent)=n["parent"].as_str()else{break};id=parent
            }
            path.reverse()
        }else{
            path.extend(nodes.values().filter_map(|n|n.get("message")).filter(|m|m.is_object()));
            path.sort_by_key(|m|(m["create_time"].as_f64().unwrap_or_default()*1000.)as u64);
        }
        for m in path{
            let human=match m["author"]["role"].as_str(){Some("user")=>true,Some("assistant")=>false,_=>continue};
            if m["metadata"]["is_visually_hidden_from_conversation"]==true||m["metadata"]["is_user_system_message"]==true||
                m["recipient"].as_str().is_some_and(|s|s!="all")||
                m["channel"].as_str().is_some_and(|s|s!="final")||
                !matches!(m["content"]["content_type"].as_str(),Some("text"|"multimodal_text")|None){continue}
            for s in m["content"]["parts"].as_array().into_iter().flatten().filter_map(Value::as_str){accept(human,s)}
        }
    }else if let Some(chat)=v["chat_messages"].as_array(){
        for m in chat{
            let human=match m["sender"].as_str(){Some("human"|"user")=>true,Some("assistant")=>false,_=>continue};
            if let Some(s)=m["text"].as_str().filter(|s|!s.trim().is_empty()){accept(human,s);continue}
            for s in m["content"].as_array().into_iter().flatten().filter(|p|p["type"]=="text").filter_map(|p|p["text"].as_str()){accept(human,s)}
        }
    }
}

fn exported(p:&Path)->Res<Vec<Entry>>{
    if !evidence::allowed_path(p){return Err(EXPORT.into())}
    let (version,modified)=version(p)?;
    let mut entries=vec![];
    read_export(p,|i,v|{
        let mut name=value(v,"title");
        if name.is_empty(){name=value(v,"name")}
        if name.is_empty(){messages(v,|user,s|if name.is_empty()&&user{name=title(s)})}
        if name.is_empty(){name=format!("未命名对话 {}",i+1)}
        let date=v["update_time"].as_f64().or_else(||v["create_time"].as_f64())
            .filter(|n|*n>0.).map(|n|if n<1e11{(n*1000.)as u64}else{n as u64}).unwrap_or(modified);
        entries.push(Entry{path:p.to_owned(),origin:if v["mapping"].is_object(){"ChatGPT"}else{"Claude"}.into(),
            title:name,modified:date,version:version.clone(),project:value(v,"project_name"),
            archived:v["is_archived"]==true,part:Some(i)});
        Ok(())
    })?;
    Ok(entries)
}

pub fn list(args:&Value)->Res<Value>{
    let mut found=Vec::new();
    if args["local"]==true{found.extend(local());}
    if let Some(paths)=args["exports"].as_array(){
        if paths.len()>160{return Err("请分批选择对话导出。".into())}
        for file in paths{found.extend(exported(Path::new(file.as_str().ok_or(EXPORT)?))?)}
    }
    found.sort_by(|a,b|b.modified.cmp(&a.modified).then(a.title.cmp(&b.title)));
    let mut items=vec![];
    let mut ids=BTreeSet::new();
    let mut index=cache().lock().map_err(|_|CHANGED)?;
    for entry in found{
        let id=entry.id();
        if !ids.insert(id.clone()){continue}
        items.push(entry.summary());index.insert(id,entry);
    }
    Ok(json!({"items":items}))
}

// A local JSONL file is already one conversation. Multi-conversation
// exports get a temporary, text-only view of the chosen conversations.
// Never pass an archive path or another conversation to the coding client.
#[derive(Default)]
pub struct Selected(Vec<PathBuf>);
impl Drop for Selected{
    fn drop(&mut self){for p in &self.0{let _=fs::remove_file(p);}}
}
impl Selected{
    fn single(&mut self,id:&str,v:&Value)->Res<PathBuf>{
        let base=std::env::temp_dir();
        if !base.is_absolute()||base.ancestors().any(|p|workspace::check_link(p).is_err()){return Err("无法核实临时目录。".into())}
        let t=std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let p=base.join(format!("LabTwin-chat-{}-{t}-{}.md",std::process::id(),&id[..12]));
        let mut file=fs::File::create_new(&p).map_err(|_|"无法暂存所选对话。")?;
        self.0.push(p.clone());
        let mut result=Ok(());
        let mut count=0;
        messages(v,|user,text|{
            if text.trim().is_empty(){return}
            let role=if user{"本人"}else{"助手"};
            if result.is_ok(){result=writeln!(file,"## {role}\n{text}\n");count+=1;}
        });
        if count==0{return Err("选中的对话没有可见文字，请更换选择。".into())}
        result.map_err(|_|"保存所选对话失败。")?;
        Ok(p)
    }
    pub fn include(&mut self,keys:&[Value],sources:&mut BTreeMap<String,Source>)->Res<()>{
        if keys.is_empty(){return Ok(())}
        let mut archives:BTreeMap<PathBuf,BTreeMap<usize,(String,Entry)>>=BTreeMap::new();
        let mut unique=BTreeSet::new();
        let mut checks=HashMap::new();
        {
            let records=cache().lock().map_err(|_|CHANGED)?;
            for key in keys{
                let key=key.as_str().ok_or(CHANGED)?;
                if !unique.insert(key){continue}
                let entry=records.get(key).ok_or(CHANGED)?;
                if !checks.contains_key(&entry.path){checks.insert(entry.path.clone(),version(&entry.path)?.0);}
                if checks.get(&entry.path)!=Some(&entry.version){return Err(CHANGED.into())}
                // The picker token is versioned for consent. A growing local
                // thread still has the same identity as a notebook source.
                let stable=if entry.part.is_none(){
                    evidence::digest(format!("local-chat\n{}",entry.path.to_string_lossy().to_lowercase()).as_bytes())
                }else{key.to_owned()};
                let id=format!("s{}",&stable[..16]);
                if let Some(part)=entry.part{
                    archives.entry(entry.path.clone()).or_default().insert(part,(id,entry.clone()));
                }else{
                    sources.insert(id.clone(),entry.source(id,entry.path.clone()));
                }
            }
        }
        for (path,mut parts) in archives{
            read_export(&path,|i,v|{
                if let Some((id,entry))=parts.remove(&i){
                    let tmp=self.single(&id,v)?;
                    sources.insert(id.clone(),entry.source(id,tmp));
                }
                Ok(())
            })?;
            if !parts.is_empty()||checks.get(&path)!=Some(&version(&path)?.0){return Err(CHANGED.into())}
        }
        Ok(())
    }
}
impl Entry{
    fn source(&self,id:String,path:PathBuf)->Source{
        Source{id,origin:self.origin.clone(),title:self.title.clone(),kind:"chat".into(),path,
            hash:self.version.clone(),characters:0,note:format!("已选对话 · {}",self.title)}
    }
}
