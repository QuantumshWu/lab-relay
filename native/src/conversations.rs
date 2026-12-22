//! Conversation selection is local. The UI gets safe metadata and opaque
//! IDs. Only confirmed IDs may become sources of a study, never a glob.
use crate::{evidence::{self,Source},materials,workspace};
use serde_json::{json,Value};
use std::{collections::{BTreeMap,BTreeSet,HashMap},fs,io::{BufRead,BufReader,Read,Seek,SeekFrom,Write},
    path::{Path,PathBuf},process::Stdio,sync::{Mutex,OnceLock},time::UNIX_EPOCH};
pub(crate) mod imports;
pub(crate) mod desktop;
pub(crate) mod connection;
type Res<T>=Result<T,String>;
const CHANGED:&str="会话文件有更新或已移动，请重新选择。";
const EXPORT:&str="未能读取聊天导出。请选择含 conversations*.json 的 ZIP、JSON 或单个会话 JSONL。";
const MAX_FILE:u64=2_147_483_648;

#[derive(Clone)]
struct Entry{
    path:PathBuf,origin:String,title:String,project:String,modified:u64,
    version:String,archived:bool,part:Option<usize>,identity:Option<String>,
}
impl Entry{
    fn id(&self)->String{
        if self.origin=="ChatGPT"&&let Some(id)=&self.identity{
            return evidence::digest(format!("chatgpt\n{id}").as_bytes())
        }
        evidence::digest(format!("chat-v1\n{}\n{:?}\n{}",self.path.to_string_lossy().to_lowercase(),self.part,self.version).as_bytes())
    }
    fn summary(&self)->Value{
        json!({"id":self.id(),"title":self.title,"source":self.origin,"project":self.project,
            "modified":self.modified,"archived":self.archived,"desktop":self.origin=="ChatGPT"&&self.part.is_none(),"compressed":compressed(&self.path)})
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
// Use event time, not the time a transcript was moved or an archive downloaded.
fn millis(n:f64)->Option<u64>{
    (n.is_finite()&&n>0.).then(||if n<1e11{(1000.*n) as u64}else{n as u64})
}
fn when(v:&Value)->Option<u64>{
    if let Some(n)=v.as_f64(){return millis(n)}
    let s=v.as_str()?.trim();
    if let Ok(n)=s.parse::<f64>(){return millis(n)}
    if !s.is_ascii()||s.len()<19{return None}
    let part=|a,b|s.get(a..b)?.parse::<i64>().ok();
    let (year,month,day,h,m,sec)=(part(0,4)?,part(5,7)?,part(8,10)?,part(11,13)?,part(14,16)?,part(17,19)?);
    if !(1970..=9999).contains(&year)||!(1..=12).contains(&month)||!(1..=31).contains(&day)||
        !(0..24).contains(&h)||!(0..60).contains(&m)||!(0..=60).contains(&sec){return None}
    let leap=|y:i64|y/4-y/100+y/400;
    let days=(year-1970)*365+leap(year-1)-leap(1969)+
        [0,31,59,90,120,151,181,212,243,273,304,334][month as usize-1]+day-1+
        if month>2{leap(year)-leap(year-1)}else{0};
    let mut tail=&s[19..];
    let mut fraction=0;
    if let Some(t)=tail.strip_prefix('.'){
        let count=t.bytes().take_while(u8::is_ascii_digit).count();
        for (digit,scale) in t.bytes().take(count).zip([100,10,1]){fraction+=i64::from(digit-b'0')*scale}
        tail=&t[count..];
    }
    let offset=match tail{
        ""|"Z"|"z"=>0,
        _ if tail.starts_with(['+','-'])=>{
            let zone=tail[1..].replace(':',"");
            if zone.len()!=4{return None}
            let (a,b)=(zone[..2].parse::<i64>().ok()?,zone[2..].parse::<i64>().ok()?);
            (a*60+b)*if tail.starts_with('-'){-1}else{1}
        }
        _=>return None,
    };
    (((days*86400+(h*60+m-offset)*60+sec)*1000)+fraction).try_into().ok()
}
fn last_activity(v:&Value)->Option<u64>{
    let latest=["update_time","updated_at","updatedAt"].iter().filter_map(|k|when(&v[*k])).max();
    let messages=v["chat_messages"].as_array().into_iter().flatten().chain(
        v["mapping"].as_object().into_iter().flat_map(|m|m.values()).map(|n|&n["message"]));
    latest.or_else(||messages.filter_map(|m|when(&m["create_time"]).or_else(||when(&m["created_at"]))).max())
        .or_else(||when(&v["create_time"])).or_else(||when(&v["created_at"]))
}
fn project(raw:&str)->String{
    let name=raw.trim_end_matches(['\\','/']).rsplit(['\\','/']).next().unwrap_or("");
    if name.is_empty()||name.starts_with('.')||std::env::var("USERNAME").is_ok_and(|v|name.eq_ignore_ascii_case(&v)){return String::new()}
    title(name)
}

#[derive(Default)]
struct Thread{
    name:String,project:String,archived:bool,child:bool,modified:u64
}
type Threads=HashMap<String,Thread>;

fn codex_index(home:&Path)->Threads{
    let mut names=Threads::new();
    let index=home.join("session_index.jsonl");
    if version(&index).is_ok()&&let Ok(f)=fs::File::open(index){
        for line in BufReader::new(f).split(b'\n').map_while(Result::ok){
            if let Ok(v)=serde_json::from_slice::<Value>(&line)&&let Some(id)=v["id"].as_str(){
                let name=value(&v,"thread_name");
                if !name.is_empty(){names.entry(id.to_owned()).or_default().name=name}
            }
        }
    }
    // A desktop rollout may have been compressed since SQLite last saw
    // it. Match on thread id and use the real path found on disk.
    let mut dbs=fs::read_dir(home).into_iter().flatten().flatten().filter_map(|e|{
        let name=e.file_name().into_string().ok()?;
        let n=name.strip_prefix("state_")?.strip_suffix(".sqlite")?.parse::<u32>().ok()?;
        Some((n,e.path()))
    }).collect::<Vec<_>>();
    dbs.sort();
    for (_,db) in dbs{
        for sql in [
            c"SELECT id,source,thread_source,archived,cwd,title,name,COALESCE(recency_at_ms,updated_at_ms,updated_at*1000) FROM threads",
            c"SELECT id,source,thread_source,archived,cwd,title,name,updated_at FROM threads",
            c"SELECT id,source,'',archived,cwd,title,'',updated_at FROM threads",
        ]{
            if materials::sqlite_rows(&db,sql,|[id,source,kind,archived,cwd,heading,name,modified]|{
                if id.is_empty()||id.len()>128{return}
                let row=names.entry(id.to_owned()).or_default();
                row.child=kind.eq_ignore_ascii_case("subagent")||source.to_ascii_lowercase().contains("subagent");
                if row.child{return}
                let explicit=title(name);
                if !explicit.is_empty(){row.name=explicit}
                if row.name.is_empty(){row.name=title(heading)}
                row.project=project(cwd);
                row.archived=archived=="1";
                row.modified=modified.parse::<f64>().ok().and_then(millis).unwrap_or(0);
            }){break}
        }
    }
    names
}
fn first_text(v:&Value,kind:&str)->String{
    if let Some(text)=v.as_str(){return title(text)}
    v.as_array().into_iter().flatten().filter(|p|p["type"]==kind)
        .map(|p|value(p,"text")).find(|s|!s.is_empty()).unwrap_or_default()
}
fn compressed(path:&Path)->bool{
    path.extension().is_some_and(|e|e.eq_ignore_ascii_case("zst"))
}
fn transcript(path:&Path)->bool{
    let name=path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    name.ends_with(".jsonl")||name.ends_with(".jsonl.zst")
}
fn rollout_id(path:&Path)->Option<String>{
    let name=path.file_name()?.to_str()?.to_ascii_lowercase();
    let stem=name.strip_suffix(".zst").unwrap_or(&name).strip_suffix(".jsonl")?;
    let id=stem.get(stem.len().checked_sub(36)?..)?;
    (id.bytes().enumerate().all(|(i,b)|if [8,13,18,23].contains(&i){b==b'-'}else{b.is_ascii_hexdigit()})).then(||id.to_owned())
}

// StreamingDecoder is a single-frame decoder. A rollout can contain
// consecutive Zstandard frames, including a line spanning two frames.
type Frame=ruzstd::decoding::StreamingDecoder<BufReader<fs::File>,ruzstd::decoding::FrameDecoder>;
struct Zstd{frame:Option<Frame>}
impl Zstd{
    fn frame(mut r:BufReader<fs::File>)->std::io::Result<Option<Frame>>{
        use std::io::{Error,ErrorKind};
        loop{
            if r.fill_buf()?.is_empty(){return Ok(None)}
            let mut magic=[0u8;4];r.read_exact(&mut magic)?;
            if (0x184d2a50..=0x184d2a5f).contains(&u32::from_le_bytes(magic)){
                r.read_exact(&mut magic)?;
                r.seek(SeekFrom::Current(u32::from_le_bytes(magic) as i64))?;continue
            }
            r.seek_relative(-4)?;
            return ruzstd::decoding::StreamingDecoder::new(r).map(Some)
                .map_err(|_|Error::new(ErrorKind::InvalidData,"invalid Zstandard frame"))
        }
    }
}
impl Read for Zstd{
    fn read(&mut self,b:&mut [u8])->std::io::Result<usize>{
        if b.is_empty(){return Ok(0)}
        while let Some(frame)=self.frame.as_mut(){
            let n=frame.read(b)?;
            if n>0{return Ok(n)}
            let base=self.frame.take().unwrap().into_inner();
            self.frame=Self::frame(base)?;
        }
        Ok(0)
    }
}
fn open_session(path:&Path)->Res<Box<dyn Read>>{
    let file=fs::File::open(path).map_err(|_|CHANGED)?;
    if !compressed(path){return Ok(Box::new(file))}
    let frame=Zstd::frame(BufReader::new(file)).map_err(|_|"Codex 的压缩会话无法读取。")?;
    Ok(Box::new(Zstd{frame}))
}
fn local_entry(path:PathBuf,client:&str,archived:bool,names:&Threads)->Res<Option<Entry>>{
    let (version,modified)=version(&path)?;
    let length=path.metadata().map_err(|_|CHANGED)?.len();
    if length==0{return Ok(None)}
    let mut origin=client.to_string();
    let mut heading=String::new();let mut project_name=String::new();
    let mut first=String::new();
    let mut identity=rollout_id(&path);
    let mut activity=None;
    let mut archived=archived;
    if client=="Codex"&&let Some(row)=identity.as_ref().and_then(|id|names.get(id)){
        if row.child{return Ok(None)}
        if row.modified>0{activity=Some(row.modified)}
        // Some installations keep titles in session_index but omit cwd
        // from the database. Recover it from session_meta in that case.
        archived|=row.archived;
        heading=row.name.clone();
        project_name=row.project.clone();
        if !heading.is_empty()&&!project_name.is_empty(){
            return Ok(Some(Entry{path,version,origin,title:row.name.clone(),project:row.project.clone(),
                modified:if row.modified==0{modified}else{row.modified},archived:archived||row.archived,part:None,identity}))
        }
    }
    let mut bytes=Vec::new();
    open_session(&path)?.take(320*1024).read_to_end(&mut bytes).map_err(|_|CHANGED)?;
    if !compressed(&path)&&length>bytes.len() as u64{
        let mut f=fs::File::open(&path).map_err(|_|CHANGED)?;
        f.seek(SeekFrom::Start(length.saturating_sub(64*1024).max(bytes.len() as u64))).map_err(|_|CHANGED)?;
        bytes.push(b'\n');f.take(64*1024).read_to_end(&mut bytes).map_err(|_|CHANGED)?;
    }
    let mut side=false;let mut has_user=false;
    for line in bytes.split(|b|*b==b'\n'){
        let line=line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line);
        let Ok(v)=serde_json::from_slice::<Value>(line)else{continue};
        if v["isSidechain"]==true{side=true;continue}
        if v["isMeta"]==true{continue}
        let typ=v["type"].as_str().unwrap_or("");
        if matches!(typ,"user"|"assistant"|"event_msg"|"response_item"){
            activity=activity.max(when(&v["timestamp"]));
        }
        if project_name.is_empty(){project_name=project(v["cwd"].as_str().unwrap_or(""))}
        match typ{
            "session_meta"=>{
                let meta=&v["payload"];
                if meta["source"].get("subagent").is_some()||meta["source"]=="subagent"{return Ok(None)}
                origin="Codex".into();
                if let Some(id)=meta["id"].as_str(){
                    identity=Some(id.to_owned());
                    if let Some(row)=names.get(id){
                        if row.child{return Ok(None)}
                        heading=row.name.clone()
                    }
                }
                if let Some(cwd)=meta["cwd"].as_str().filter(|s|!s.is_empty()){
                    project_name=project(cwd);
                }
            }
            "response_item" if first.is_empty()&&v["payload"]["role"]=="user"=>{
                origin="Codex".into();first=first_text(&v["payload"]["content"],"input_text");has_user=true;
            }
            "event_msg" if first.is_empty()&&v["payload"]["type"]=="user_message"=>{
                origin="Codex".into();first=value(&v["payload"],"message");has_user=true;
            }
            "user" if first.is_empty()&&v["message"]["role"]=="user"=>{
                origin="Claude Code".into();first=first_text(&v["message"]["content"],"text");has_user=true;
                // A fork can begin with a verbatim copy of its parent's
                // turns. The first message's sessionId is not its identity.
                if identity.is_none()&&let Some(id)=v["sessionId"].as_str(){identity=Some(id.to_owned())}
            }
            "custom-title"=>{let t=value(&v,"customTitle");if !t.is_empty(){heading=t}}
            "ai-title" if heading.is_empty()=>heading=value(&v,"aiTitle"),
            "summary" if heading.is_empty()=>heading=value(&v,"summary"),
            _=>()
        }
    }
    if side&&!has_user{return Ok(None)}
    if heading.is_empty(){heading=first}
    if heading.is_empty(){heading="未命名会话".into()}
    Ok(Some(Entry{path,version,origin,title:heading,project:project_name,modified:activity.unwrap_or(modified),archived,part:None,identity}))
}

fn roots(client:&str)->Vec<PathBuf>{
    let mut out=Vec::new();
    if let Some(p)=materials::home(client){out.push(p)}
    if let Some(home)=std::env::var_os("USERPROFILE").or_else(||std::env::var_os("HOME")){
        let p=PathBuf::from(home).join(if client=="codex"{".codex"}else{".claude"});
        if !out.iter().any(|x|x.as_os_str().eq_ignore_ascii_case(p.as_os_str())){out.push(p)}
    }
    out
}

fn scan_directory(root:&Path,client:&str,archived:bool,names:&Threads,rows:&mut Vec<Entry>,skipped:&mut usize){
    if !root.exists()||!root.is_absolute()||root.ancestors().any(|p|workspace::check_link(p).is_err()){return}
    let mut stack=vec![root.to_owned()];
    while let Some(parent)=stack.pop(){
        let Ok(files)=fs::read_dir(&parent)else{*skipped+=1;continue};
        for item in files.flatten(){
            let p=item.path();
            let label=item.file_name().to_string_lossy().to_ascii_lowercase();
            if workspace::check_link(&p).is_err(){*skipped+=1;continue}
            if p.is_dir(){
                if !matches!(label.as_str(),"subagents"|"node_modules"|".git"|"tool-results"|"memory"|"file-history"){
                    stack.push(p)
                }
            }else if transcript(&p)&&!label.starts_with("agent-"){
                match local_entry(p,client,archived,names){
                    Ok(Some(e))=>rows.push(e),Ok(None)=>{},Err(_)=>*skipped+=1
                }
            }
        }
    }
}
fn local(skipped:&mut usize)->Vec<Entry>{
    let mut rows=vec![];
    for root in roots("codex"){
        let names=codex_index(&root);
        for d in ["sessions","archived_sessions"]{
            scan_directory(&root.join(d),"Codex",d=="archived_sessions",&names,&mut rows,skipped);
        }
    }
    for root in roots("claude"){
        scan_directory(&root.join("projects"),"Claude Code",false,&Threads::new(),&mut rows,skipped)
    }
    rows
}
// Only text visible in user/assistant turns is evidence. Never recursively
// collect arbitrary fields: hidden reasoning, tools and attachments can have text too.
fn plain_parts(v:&Value,emit:&mut impl FnMut(&str)){
    if let Some(s)=v.as_str(){if !s.trim().is_empty(){emit(s)}return}
    if let Some(parts)=v.as_array(){for part in parts{plain_parts(part,emit)}return}
    if !v.is_object(){return}
    let kind=v["content_type"].as_str().or_else(||v["type"].as_str()).unwrap_or("");
    if !matches!(kind,""|"text"|"multimodal_text"|"input_text"|"output_text"|"message"|"plain_text"){return}
    if v["hidden"]==true||v["isHidden"]==true{return}
    if let Some(parts)=v["parts"].as_array().filter(|a|!a.is_empty()){
        for part in parts{plain_parts(part,emit)}
    }else if let Some(s)=v["text"].as_str().or_else(||v["text"]["value"].as_str()).or_else(||v["value"].as_str()){
        if !s.trim().is_empty(){emit(s)}
    }else if v["content"].is_string()||v["content"].is_array(){plain_parts(&v["content"],emit)}
}
fn public_role(m:&Value)->Option<bool>{
    if m["metadata"]["is_visually_hidden_from_conversation"]==true||m["metadata"]["is_user_system_message"]==true||
        m["isMeta"]==true||m["isSidechain"]==true||m["hidden"]==true||m["isHidden"]==true||
        m["recipient"].as_str().is_some_and(|s|!matches!(s,""|"all"))||
        m["channel"].as_str().is_some_and(|s|!matches!(s,""|"final"))||
        m["phase"].as_str().is_some_and(|s|!matches!(s,""|"final"|"final_answer")){return None}
    match m["author"]["role"].as_str().or_else(||m["role"].as_str()).or_else(||m["sender"].as_str()){
        Some("human"|"user")=>Some(true),Some("assistant")=>Some(false),_=>None
    }
}
fn visible_text(m:&Value,human:bool,accept:&mut impl FnMut(bool,&str)){
    if m["sender"].is_string()&&let Some(s)=m["text"].as_str().filter(|s|!s.trim().is_empty()){accept(human,s);return}
    let mut found=false;
    plain_parts(&m["content"],&mut |s|{found=true;accept(human,s)});
    if !found{plain_parts(&m["text"],&mut |s|accept(human,s))}
}

fn visible_transcript(path:&Path,mut emit:impl FnMut(bool,&str)->Res<()>)->Res<usize>{
    let mut reader=BufReader::with_capacity(128*1024,open_session(path)?);
    let mut buf=Vec::new();
    let mut last=String::new();
    let mut count=0;let mut parsed=0;
    let mut put=|human:bool,s:&str|->Res<()>{
        let text=s.trim();
        if text.is_empty()||human&&(text.starts_with("# AGENTS.md")||text.starts_with("<environment_context>")||
            text.starts_with("<permissions instructions>")||text.starts_with("<system-reminder>")){return Ok(())}
        let tag=format!("{human}{}",evidence::digest(text.as_bytes()));
        if tag!=last{emit(human,text)?;last=tag;count+=1}
        Ok(())
    };
    loop{
        buf.clear();
        let read=reader.by_ref().take(32*1024*1024).read_until(b'\n',&mut buf).map_err(|_|"无法读取或解压会话文件。")?;
        if read==0{break}
        if !buf.ends_with(b"\n")&&read==32*1024*1024{
            reader.skip_until(b'\n').map_err(|_|CHANGED)?;continue
        }
        let Ok(v)=serde_json::from_slice::<Value>(buf.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&buf))else{continue};
        parsed+=1;
        if v["isSidechain"]==true||v["isMeta"]==true{continue}
        let m=&v["payload"];
        let mut result=Ok(());
        let mut accept=|human:bool,s:&str|{if result.is_ok(){result=put(human,s)}};
        match v["type"].as_str(){
            Some("session_meta") if m["source"].get("subagent").is_some()||m["source"]=="subagent"=>return Err(CHANGED.into()),
            Some("event_msg") if m["type"]=="user_message"||m["type"]=="agent_message"&&m["phase"]!="commentary"=>{
                let user=m["type"]=="user_message";
                if m["channel"].as_str().is_none_or(|s|s=="final"||s.is_empty()){
                    plain_parts(m.get("message").filter(|v|!v.is_null()).unwrap_or(&m["content"]),&mut |s|accept(user,s))
                }
            }
            Some("response_item") if m["type"]=="message"=>if let Some(user)=public_role(m){visible_text(m,user,&mut accept)},
            Some("user"|"assistant")=>{
                let msg=&v["message"];
                if let Some(user)=public_role(msg){visible_text(msg,user,&mut accept)}
                else if msg["role"].is_null()&&v["phase"]!="commentary"&&v["channel"].is_null(){
                    let user=v["type"]=="user";
                    if msg.is_string()||msg.is_array(){plain_parts(msg,&mut |s|accept(user,s))}
                    else{visible_text(if msg.is_object(){msg}else{&v},user,&mut accept)}
                }
            }
            Some("message")|None=>if let Some(user)=public_role(&v){visible_text(&v,user,&mut accept)},
            _=>()
        }
        result?;
    }
    if parsed==0{return Err("记录为空或不是可识别的 JSONL。".into())}
    if count==0{return Err("文件中未找到可读取的用户提问或助手答复，可能仅含附件、工具事件或未同步的记录。".into())}
    Ok(count)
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
                    if v["mapping"].is_object()||v["chat_messages"].is_array()||v["messages"].is_array()&&v["conversation_id"].is_string(){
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
    if !evidence::chat_file(path){return Err(EXPORT.into())}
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
    if let Some(nodes)=v["mapping"].as_object().filter(|m|!m.is_empty()){
        let mut path=vec![];
        // Keep the selected branch. If the cursor is missing or no longer
        // points at a node, rebuild the latest coherent chain, not all siblings.
        let cursor=v["current_node"].as_str().filter(|id|nodes.contains_key(*id));
        let linked=nodes.values().any(|n|n["parent"].is_string());
        let time=|n:&Value|when(&n["message"]["create_time"]).or_else(||when(&n["message"]["created_at"])).unwrap_or(0);
        let last=||nodes.iter().filter(|(_,n)|public_role(&n["message"]).is_some())
            .max_by_key(|(_,n)|time(n)).map(|(id,_)|id.as_str());
        if let Some(mut id)=cursor.or_else(||if linked{last()}else{None}){
            let mut seen=BTreeSet::new();
            while let Some(n)=nodes.get(id){
                if !seen.insert(id){break}
                if n["message"].is_object(){path.push(&n["message"])}
                let Some(parent)=n["parent"].as_str()else{break};id=parent
            }
            path.reverse()
        }else{
            path.extend(nodes.values().filter_map(|n|n.get("message")).filter(|m|m.is_object()));
            path.sort_by_key(|m|when(&m["create_time"]).unwrap_or(0));
        }
        for m in path{
            if let Some(human)=public_role(m){visible_text(m,human,&mut accept)}
        }
    }else if let Some(chat)=v["chat_messages"].as_array().or_else(||v["messages"].as_array()){
        for m in chat{if let Some(human)=public_role(m){visible_text(m,human,&mut accept)}}
    }
}

fn identity(v:&Value)->Option<String>{
    ["conversation_id","id"].into_iter().filter_map(|k|v[k].as_str())
        .find(|s|!s.is_empty()&&s.len()<=160&&s.bytes().all(|c|c.is_ascii_alphanumeric()||matches!(c,b'-'|b'_')))
        .map(str::to_owned)
}
fn project_label(v:&Value)->String{
    [&v["project_name"],&v["project"]["name"],&v["project"]["title"],&v["project"],&v["gizmo"]["name"],&v["metadata"]["project_name"]]
        .into_iter().filter_map(|q|q.as_str()).map(title).find(|s|!s.is_empty()).unwrap_or_default()
}
fn exported(p:&Path)->Res<Vec<Entry>>{
    if !evidence::chat_file(p){return Err(EXPORT.into())}
    let (version,_)=version(p)?;
    let mut entries=vec![];
    read_export(p,|i,v|{
        let mut name=value(v,"title");
        if name.is_empty(){name=value(v,"name")}
        if name.is_empty(){name=format!("未命名对话 {}",i+1)}
        let date=last_activity(v).unwrap_or(0);
        entries.push(Entry{path:p.to_owned(),origin:if v["mapping"].is_object()||v["messages"].is_array(){"ChatGPT"}else{"Claude"}.into(),
            title:name,modified:date,version:version.clone(),project:project_label(v),
            archived:v["is_archived"]==true,part:Some(i),identity:identity(v)});
        Ok(())
    })?;
    Ok(entries)
}

pub fn list(args:&Value)->Res<Value>{
    let mut skipped=0;
    let mut found=if args["local"]==true{local(&mut skipped)}else{vec![]};
    let mut errors=vec![];
    let (rows,remembered)=imports::list(args,&mut errors,&mut skipped)?;
    found.extend(rows);
    if found.is_empty()&&!errors.is_empty()&&args["local"]!=true{return Err(errors.join(" "))}
    found.sort_by(|a,b|b.modified.cmp(&a.modified).then_with(||compressed(&a.path).cmp(&compressed(&b.path))).then(a.title.cmp(&b.title)));
    let mut items=vec![];
    let mut ids=BTreeSet::new();
    let mut identities=BTreeSet::new();
    let mut index=cache().lock().map_err(|_|CHANGED)?;
    index.retain(|_,e|e.origin!="ChatGPT");
    for entry in found{
        let id=entry.id();
        if !ids.insert(id.clone()){continue}
        // Claude Code can move/fork a conversation between projects and keep
        // the same UUID. Preserve the separate transcripts in that case.
        if entry.origin!="Claude Code"&&let Some(key)=&entry.identity&& !key.is_empty()&&
            !identities.insert((entry.origin.clone(),key.clone())){continue}
        items.push(entry.summary());index.insert(id,entry);
    }
    Ok(json!({"items":items,"skipped":skipped,"errors":errors,"remembered":remembered,"reader":desktop::info()?}))
}

pub fn counts()->Res<Value>{
    let result=list(&json!({"local":true}))?;
    let mut totals=BTreeMap::new();
    for c in result["items"].as_array().into_iter().flatten(){
        let k=c["source"].as_str().unwrap_or("other");
        let v=totals.entry(k).or_insert(json!({"total":0,"archived":0,"compressed":0,"untitled":0}));
        for (key,include) in [("total",true),("archived",c["archived"]==true),("compressed",c["compressed"]==true),("untitled",c["title"]=="未命名会话")]{
            if include{v[key]=json!(v[key].as_u64().unwrap_or(0)+1)}
        }
    }
    Ok(json!({"sources":totals,"skipped":result["skipped"]}))
}

// A local JSONL file is already one conversation. Multi-conversation
// exports get a temporary, text-only view of the chosen conversations.
// Never pass an archive path or another conversation to the coding client.
#[derive(Default)]
pub struct Selected(Vec<PathBuf>,pub(crate) Vec<String>);
impl Drop for Selected{
    fn drop(&mut self){for p in &self.0{let _=fs::remove_file(p);}}
}
impl Selected{
    fn temporary(&mut self,id:&str)->Res<(PathBuf,fs::File)>{
        let base=std::env::temp_dir();
        if !base.is_absolute()||base.ancestors().any(|p|workspace::check_link(p).is_err()){return Err("无法核实临时目录。".into())}
        let t=std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let p=base.join(format!("LabTwin-chat-{}-{t}-{}.md",std::process::id(),&id[..12]));
        let file=fs::File::create_new(&p).map_err(|_|"无法暂存所选对话。")?;
        self.0.push(p.clone());
        Ok((p,file))
    }
    fn single(&mut self,id:&str,v:&Value)->Res<PathBuf>{
        let (p,mut file)=self.temporary(id)?;
        let mut result=Ok(());
        let mut count=0;
        messages(v,|user,text|{
            if text.trim().is_empty(){return}
            let role=if user{"本人"}else{"助手"};
            if result.is_ok(){result=writeln!(file,"## {role}\n{text}\n");count+=1;}
        });
        if count==0{return Err("没有可读取的问答正文，可能仅含图片或附件，或导出记录不完整。".into())}
        result.map_err(|_|"保存所选对话失败。")?;
        Ok(p)
    }
    fn skip(&mut self,e:&Entry,reason:&str){
        let title=if e.title.is_empty(){"未命名对话"}else{&e.title};
        self.1.push(format!("{} · {}　{}",e.origin,title,reason))
    }
    fn prepare_message(&mut self,entry:&Entry,id:&str,v:&Value)->Res<Source>{
        if entry.origin=="ChatGPT"&&entry.identity!=identity(v){return Err(CHANGED.into())}
        if let Some(error)=v["labtwin_unavailable"].as_str(){
            return Err(match error{
                "empty"=>"当前会话没有文本消息，可能只有图片或附件。",
                "partial"=>"桌面端只返回了部分内容，本次未采用截断记录。",
                _=>"桌面端未返回此对话，请核对账号和会话可用性。"
            }.into())
        }
        let tmp=self.single(id,v)?;
        let mut item=entry.source(id.to_owned(),tmp);
        if entry.origin=="ChatGPT"{item.hash=evidence::digest(&fs::read(&item.path).map_err(|_|CHANGED)?)}
        Ok(item)
    }
    pub fn include(&mut self,keys:&[Value],sources:&mut BTreeMap<String,Source>)->Res<()>{
        self.include_with(keys,sources,||false,None)?;
        if !self.1.is_empty(){return Err(self.1.join("\n"))}
        Ok(())
    }
    pub fn include_with(&mut self,keys:&[Value],sources:&mut BTreeMap<String,Source>,cancelled:impl Fn()->bool,progress:Option<&dyn Fn(&str)>)->Res<()>{
        if keys.is_empty(){return Ok(())}
        let mut archives:BTreeMap<PathBuf,BTreeMap<usize,(String,Entry)>>=BTreeMap::new();
        let mut unique=BTreeSet::new();
        let mut checks=HashMap::new();
        let mut convert=vec![];
        let mut remote=vec![];
        {
            let records=cache().lock().map_err(|_|CHANGED)?;
            for key in keys{
                let key=key.as_str().ok_or(CHANGED)?;
                if !unique.insert(key){continue}
                if cancelled(){return Err("已停止读取所选对话。".into())}
                let Some(entry)=records.get(key)else{
                    self.1.push("上次勾选的会话已移动或不在当前目录中，请重新选择。".into());continue
                };
                if entry.origin=="ChatGPT"&&entry.part.is_none(){
                    if let Some(chat)=desktop::cached(entry){
                        let id=format!("s{}",&key[..16]);
                        match self.prepare_message(entry,&id,&chat){
                            Ok(item)=>{sources.insert(id,item);}
                            Err(_)=>remote.push(entry.clone())
                        }
                    }else{remote.push(entry.clone())}
                    continue
                }
                if !checks.contains_key(&entry.path){
                    let Ok((stamp,_))=version(&entry.path)else{self.skip(entry,CHANGED);continue};
                    checks.insert(entry.path.clone(),stamp);
                }
                if checks.get(&entry.path)!=Some(&entry.version){self.skip(entry,CHANGED);continue}
                // The picker token is versioned for consent. A growing local
                // thread still has the same identity as a notebook source.
                let stable=if entry.part.is_none(){
                    evidence::digest(format!("local-chat\n{}",entry.path.to_string_lossy().to_lowercase()).as_bytes())
                }else{key.to_owned()};
                let id=format!("s{}",&stable[..16]);
                if let Some(part)=entry.part{
                    archives.entry(entry.path.clone()).or_default().insert(part,(id,entry.clone()));
                }else if compressed(&entry.path)||entry.origin=="本机对话"{
                    convert.push((id,entry.clone()));
                }else{
                    sources.insert(id.clone(),entry.source(id,entry.path.clone()));
                }
            }
        }
        if !remote.is_empty()&&!desktop::connected_here(){
            if let Some(report)=progress{
                report(&format!("正在获取 {} 条已勾选的 ChatGPT 对话…",remote.len()));
                connection::start();
            }
            let started=std::time::Instant::now();
            while connection::connecting()&&!desktop::connected_here()&&started.elapsed()<std::time::Duration::from_secs(10)&&!cancelled(){
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
            if connection::ready()&&!desktop::connected_here(){
                let total=remote.len();
                for (i,entry) in std::mem::take(&mut remote).into_iter().enumerate(){
                    if cancelled(){return Err("已停止读取所选对话。".into())}
                    if let Some(report)=progress{report(&format!("正在读取 ChatGPT 对话 {} / {total}",i+1))}
                    let id=format!("s{}",&entry.id()[..16]);
                    match connection::read(entry.identity.as_deref().ok_or(CHANGED)?,&cancelled){
                        Ok(v)=>match self.prepare_message(&entry,&id,&v){
                            Ok(item)=>{desktop::save(&entry,&v)?;sources.insert(id,item);}
                            Err(e)=>self.skip(&entry,&e)
                        },
                        Err(_) if progress.is_some()=>remote.push(entry),
                        Err(e)=>self.skip(&entry,&e),
                    }
                }
            }
        }
        if !remote.is_empty(){
            match desktop::fetch(&remote,&cancelled,progress){
                Err(e) if cancelled()=>return Err(e),
                Err(e)=>for entry in &remote{self.skip(entry,&e)},
                Ok(source)=>{
                    self.0.push(source.clone());
                    let mut wanted:BTreeMap<_,_>=remote.into_iter().map(|e|(e.identity.clone().unwrap_or_default(),e)).collect();
                    let read=read_export(&source,|_,v|{
                        if cancelled(){return Err("已停止读取所选对话。".into())}
                        let Some(entry)=identity(v).and_then(|key|wanted.remove(&key))else{return Ok(())};
                        let id=format!("s{}",&entry.id()[..16]);
                        match self.prepare_message(&entry,&id,v){
                            Ok(item)=>{desktop::save(&entry,v)?;sources.insert(id,item);}
                            Err(e)=>self.skip(&entry,&e)
                        }
                        Ok(())
                    });
                    let _=fs::remove_file(source);
                    if cancelled(){return Err("已停止读取所选对话。".into())}
                    let msg=read.err().unwrap_or_else(||"桌面端没有返回本条对话。".to_owned());
                    for entry in wanted.values(){self.skip(entry,&msg)}
                }
            }
        }
        for (id,entry) in convert{
            if cancelled(){return Err("已停止读取所选对话。".into())}
            let (path,file)=self.temporary(&id)?;
            let mut out=std::io::BufWriter::new(file);
            let result=visible_transcript(&entry.path,|user,text|{
                let role=if user{"本人"}else{"助手"};
                writeln!(&mut out,"## {role}\n{text}\n").map_err(|_|"无法保存所选会话。".into())
            });
            if let Err(e)=result{self.skip(&entry,&e);continue}
            if !version(&entry.path).is_ok_and(|v|v.0==entry.version){self.skip(&entry,CHANGED);continue}
            out.flush().map_err(|_|"无法保存所选会话。")?;
            sources.insert(id.clone(),entry.source(id,path));
        }
        for (path,mut parts) in archives{
            let mut prepared=vec![];
            let result=read_export(&path,|i,v|{
                if cancelled(){return Err("已停止读取所选对话。".into())}
                if let Some((id,entry))=parts.remove(&i){
                    match self.prepare_message(&entry,&id,v){
                        Ok(item)=>prepared.push((entry,id,item)),
                        Err(e)=>self.skip(&entry,&e)
                    }
                }
                Ok(())
            });
            if cancelled(){return Err("已停止读取所选对话。".into())}
            let same=version(&path).is_ok_and(|v|checks.get(&path)==Some(&v.0));
            for (entry,id,item) in prepared{
                if same{sources.insert(id,item);}else{self.skip(&entry,CHANGED)}
            }
            let reason=result.err().unwrap_or_else(||CHANGED.to_owned());
            for (_,entry) in parts.into_values(){self.skip(&entry,&reason)}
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

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn mixed_client_dates_use_the_same_clock(){
        let utc=when(&json!("2026-12-21T03:00:01.123Z")).unwrap();
        assert_eq!(when(&json!("2026-12-21T11:00:01.123456+08:00")),Some(utc));
        assert_eq!(when(&json!(1797822001.123)),Some(utc));
        assert_eq!(when(&json!(1797822001123_u64)),Some(utc));
        assert_eq!(last_activity(&json!({"create_time":1,"mapping":{"a":{"message":{"create_time":12}}}})),Some(12000));
    }
}
