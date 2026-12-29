//! Local discovery. Only the reviewed subset is committed.
use crate::workspace::check_link;
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{env,fs,io::Read,path::{Path,PathBuf},collections::HashSet};

fn digest(raw:&str)->String{format!("{:x}",Sha256::digest(raw.as_bytes()))}
fn local(p:&Path)->bool{
    crate::os::plain(p)&&p.ancestors().all(|x|check_link(x).is_ok())
}
pub fn home(kind:&str)->Option<PathBuf>{
    let (key,dir)=if kind=="codex"{("CODEX_HOME",".codex")}else{("CLAUDE_CONFIG_DIR",".claude")};
    env::var_os(key).filter(|v|!v.is_empty()).map(PathBuf::from)
        .or_else(||crate::os::home().map(|p|p.join(dir))).filter(|p|local(p))
}
fn clean(s:&str,n:usize)->String{s.trim().trim_matches(['"','\'','#',' ']).chars().filter(|c|!c.is_control()).take(n).collect()}
fn extract(raw:&str,fallback:&str)->(String,String){
    let header=raw.strip_prefix("---\n").and_then(|s|s.split_once("\n---"));
    let front=header.map(|h|h.0).unwrap_or("");
    let body=header.map(|h|h.1).unwrap_or(raw);
    let prop=|key:&str|front.lines().filter_map(|l|l.strip_prefix(key)).map(|l|l.trim()).find(|l|!matches!(*l,""|"|"|">"|">-"|"|-"));
    let title=clean(prop("name:").or_else(||body.lines().find_map(|l|l.strip_prefix("# "))).unwrap_or(fallback),72);
    let description=prop("description:").map(str::to_owned).unwrap_or_else(||body.lines().map(str::trim)
        .filter(|l|!l.is_empty()&&!l.starts_with(['#','<','~','\x60'])&&l.len()>3)
        .take(3).collect::<Vec<_>>().join(" "));
    (if title.is_empty()&&!fallback.is_empty(){clean(fallback,72)}else if title.is_empty(){"未命名资料".into()}else{title},clean(&description,160))
}
// Publishing and the WebView IPC have their own small limits. Distillation
// can stream much longer notes through the local reader without making any
// of those notes raw publication candidates.
const RESEARCH_ITEM_BYTES:usize=8_000_000;
const RESEARCH_TOTAL_BYTES:usize=96_000_000;
const RESEARCH_ITEMS:usize=10000;
#[derive(Default)]
struct Scan{items:Vec<Value>, skipped:usize,limited:usize, bytes:usize, visited:usize, seen:HashSet<String>}
// Read only the columns requested by fixed, parameter-free queries.
pub(crate) fn sqlite_rows<const N:usize>(file:&Path,sql:&'static std::ffi::CStr,mut visit:impl FnMut([&str;N]))->bool{
    use std::ffi::{CString,CStr,c_char,c_void};
    use std::ptr::{null,null_mut};
    type Ptr=*mut c_void;
    #[cfg_attr(windows,link(name="winsqlite3",kind="raw-dylib"))]
    #[cfg_attr(target_os="macos",link(name="sqlite3"))]
    unsafe extern "C"{
        fn sqlite3_open_v2(filename:*const c_char,db:*mut Ptr,flags:i32,vfs:*const c_char)->i32;
        fn sqlite3_prepare_v2(db:Ptr,sql:*const c_char,n:i32,statement:*mut Ptr,tail:*mut *const c_char)->i32;
        fn sqlite3_step(s:Ptr)->i32;
        fn sqlite3_column_text(s:Ptr,i:i32)->*const c_char;
        fn sqlite3_finalize(s:Ptr)->i32;
        fn sqlite3_close(db:Ptr)->i32;
    }
    if !file.is_file()||!local(file){return false}
    let Ok(path)=CString::new(file.to_string_lossy().as_bytes())else{return false};
    let mut db=null_mut();
    let mut stmt=null_mut();
    let mut success=false;
    // SQLITE_OPEN_READONLY. Borrow column text only until the next step.
    unsafe{
        if sqlite3_open_v2(path.as_ptr(),&mut db,1,null())==0{
            if sqlite3_prepare_v2(db,sql.as_ptr(),-1,&mut stmt,null_mut())==0 && !stmt.is_null(){
                loop{
                    let code=sqlite3_step(stmt);
                    if code!=100{success=code==101;break}
                    visit(std::array::from_fn(|i|{
                        let p=sqlite3_column_text(stmt,i as i32);
                        if p.is_null(){""}else{CStr::from_ptr(p).to_str().unwrap_or_default()}
                    }));
                }
                sqlite3_finalize(stmt);
            }
        }
        if !db.is_null(){sqlite3_close(db);}
    }
    success
}

fn summaries(file:&Path,limited:&mut usize)->Vec<(String,String)>{
    let mut values=vec![];let mut used=0;
    let sql=c"SELECT thread_id,rollout_summary FROM stage1_outputs WHERE length(rollout_summary)>0 ORDER BY generated_at DESC";
    sqlite_rows(file,sql,|[id,text]|{
        if id.is_empty()||text.is_empty()||id.len()>128{return}
        if text.len()>RESEARCH_ITEM_BYTES||used+text.len()>RESEARCH_TOTAL_BYTES||values.len()>=RESEARCH_ITEMS{*limited+=1;return}
        used+=text.len();values.push((id.to_owned(),text.to_owned()));
    });
    values
}

impl Scan{
    fn file(&mut self,root:&Path,path:&Path,src:&str,kind:&str){
        if !path.exists(){return}
        if !local(path){self.skipped+=1;return}
        if self.items.len()>=RESEARCH_ITEMS||self.bytes>=RESEARCH_TOTAL_BYTES||fs::metadata(path).is_ok_and(|v|v.len()>RESEARCH_ITEM_BYTES as u64){
            self.limited+=1;return
        }
        let relative=path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\',"/");
        let key=digest(&format!("{src}:{}",relative.to_lowercase()));
        if !self.seen.insert(key.clone()){return}
        let mut raw=String::new();
        if fs::File::open(path).and_then(|f|f.take((RESEARCH_ITEM_BYTES+1) as u64).read_to_string(&mut raw)).is_err()
            || raw.contains('\0'){
            self.skipped+=1;return
        }
        if raw.len()>RESEARCH_ITEM_BYTES||self.bytes+raw.len()>RESEARCH_TOTAL_BYTES{self.limited+=1;return}
        let body=raw.trim_start_matches('\u{feff}').trim().replace("\r\n","\n");
        if body.is_empty(){return}
        let fallback=if path.file_name().is_some_and(|v|v.eq_ignore_ascii_case("skill.md")){path.parent().and_then(Path::file_name)}else{path.file_stem()};
        let (title,summary)=extract(&body,&fallback.unwrap_or_default().to_string_lossy());
        self.bytes+=body.len();
        let modified=fs::metadata(path).ok().and_then(|m|m.modified().ok())
            .and_then(|t|t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d|d.as_secs()*1000);
        self.items.push(json!({"key":key,"hash":digest(&body),"title":title,"summary":summary,
            "kind":kind,"source":src,
            "location":relative,"modified":modified,"body":body}));
    }
    fn tree(&mut self,root:&Path,dir:&Path,src:&str,mode:&str){
        // Depth is not a useful indication of whether a note is relevant.
        // Traverse iteratively; only directories inside known stores, never
        // links. A projects root only leads into each project's memory store.
        let mut todo=vec![(dir.to_owned(),mode)];
        while let Some((path,kind))=todo.pop(){
            if !path.is_dir(){continue}
            if !local(&path){self.skipped+=1;continue}
            let Ok(entries)=fs::read_dir(&path)else{self.skipped+=1;continue};
            for entry in entries.flatten(){
                self.visited+=1;
                if self.visited>100000{self.limited+=1;return}
                let p=entry.path();
                let name=entry.file_name().to_string_lossy().to_lowercase();
                // Conversations are read only where the person has chosen them. The clients keep skills of their own in `.system`.
                if matches!(name.as_str(),"node_modules"|"sessions"|"transcripts"|"history")||name.starts_with('.'){continue}
                if check_link(&p).is_err(){self.skipped+=1;continue}
                if p.is_dir(){
                    if kind=="projects"{todo.push((p.join("memory"),"memory"))}
                    else{todo.push((p,kind))}
                }else if name=="skill.md" && matches!(kind,"skill"|"memory"){
                    self.file(root,&p,src,"skill")
                }else if matches!(kind,"memory"|"command")&&name.ends_with(".md"){
                    self.file(root,&p,src,if kind=="command"{"skill"}else{"memory"})
                }
            }
        }
    }
    fn personal(&mut self,root:&Path,src:&str){
        if src=="Codex"{
            self.tree(root,&root.join("memories"),src,"memory");
            for (id,body) in summaries(&root.join("memories_1.sqlite"),&mut self.limited){
                if body.trim().is_empty(){continue}
                if self.bytes+body.len()>RESEARCH_TOTAL_BYTES||self.items.len()>=RESEARCH_ITEMS{self.limited+=1;continue}
                let (title,summary)=extract(&body,&clean(body.lines().next().unwrap_or("Codex 记忆"),52));
                self.bytes+=body.len();
                self.items.push(json!({"key":digest(&format!("codex-db:{id}")),"hash":digest(&body),
                    "title":title,"summary":summary,"body":body,"source":src,
                    "location":"Codex 记忆库","thread":id,"kind":"memory"}))
            }
        }else{
            self.tree(root,&root.join("projects"),src,"projects");
        }
    }
    fn supporting(&mut self,root:&Path,src:&str){
        // Plugin caches are installations, not a record of work.
        self.tree(root,&root.join("skills"),src,"skill");
        if src=="Codex"{
            self.file(root,&root.join("AGENTS.md"),src,"memory");
        }else{
            self.tree(root,&root.join("commands"),src,"command");
            self.tree(root,&root.join("rules"),src,"memory");
            self.file(root,&root.join("CLAUDE.md"),src,"memory");
        }
    }
    #[cfg(test)]
    fn client(&mut self,root:&Path,src:&str){self.personal(root,src);self.supporting(root,src)}
}
fn scan_local()->Scan{
    let mut scan=Scan::default();
    let roots=[(home("codex"),"Codex"),(home("claude"),"Claude Code")];
    for (path,name) in &roots{if let Some(root)=path{scan.personal(root,name)}}
    for (path,name) in &roots{if let Some(root)=path{scan.supporting(root,name)}}
    if let Some(root)=crate::os::home(){
        if local(&root){scan.tree(&root,&root.join(".agents/skills"),"Codex","skill")}
    }
    scan.items.sort_by(|a,b|a["title"].as_str().cmp(&b["title"].as_str()));
    scan
}

/// Every note and skill of this person, the same text once. What of it belongs into the notebook is for the model to judge.
pub(crate) fn for_study()->(Vec<Value>,usize){
    let mut scan=scan_local();
    let mut seen=HashSet::new();
    scan.items.retain(|x|seen.insert(x["hash"].as_str().unwrap_or("").to_owned()));
    (scan.items,scan.limited)
}

fn raw_projection(mut scan:Scan)->Value{
    let mut bytes=0;
    let mut count=0;
    let of=|kind:&str|scan.items.iter().filter(|x|x["kind"]==kind).count();
    let (memory,skill)=(of("memory"),of("skill"));
    let all=scan.items.len();
    scan.items.retain(|x|{
        let body=x["body"].as_str().unwrap_or("");
        if body.len()>256000||count>=1500||bytes+body.len()>16_000_000{return false}
        count+=1;
        bytes+=body.len();true
    });
    let mut result=json!({"skipped":scan.skipped+scan.limited+all-count,
        "available":{"memory":memory,"skill":skill,"limited":scan.limited},"beside":crate::os::beside!()});
    for x in &mut scan.items{if let Some(o)=x.as_object_mut(){o.remove("thread");}}
    result["items"]=Value::Array(scan.items);
    result
}
pub fn discover()->Result<Value,String>{
    Ok(raw_projection(scan_local()))
}

/// Without blanks at the ends of the lines and without more than one empty line at a time, cut to a length.
pub(crate) fn tidy(raw:&str,limit:usize)->String{
    let mut out:Vec<&str>=vec![];
    for line in raw.lines().map(str::trim_end){
        if !line.is_empty()||out.last().is_some_and(|s|!s.is_empty()){out.push(line)}
    }
    out.join("\n").trim_end().chars().take(limit).collect()
}

/// Some tool adapters return the two printable characters "\n" in a prose
/// paragraph. Restore unambiguous Markdown boundaries without touching TeX
/// control words, escaped backslashes, or code samples.
pub(crate) fn chapter_body(raw:&str)->String{
    let mut out=String::with_capacity(raw.len());
    let mut it=raw.chars().peekable();
    let mut quoted=false;
    let mut prev='\0';
    while let Some(c)=it.next(){
        if c=='\x60'{quoted=!quoted}
        if !quoted&&c=='\\'&&prev!='\\'&&it.peek()==Some(&'n'){
            let mut rest=it.clone();rest.next();
            let next=rest.peek().copied().unwrap_or('\0');
            if !next.is_ascii_alphabetic()&&(!next.is_ascii()||next.is_ascii_whitespace()||
                matches!(next,'#'|'-'|'*'|'|'|'\\'|'>'|'0'..='9'|'\x60')||
                matches!(prev,'。'|'？'|'！'|'：')){
                it.next();out.push('\n');prev='\n';continue
            }
        }
        prev=c;out.push(c)
    }
    out
}

// Strip local locations, timestamps, and arbitrary fields at the IPC boundary.
pub fn validate(input:&Value)->Result<Value,String>{
    if input.is_null(){return Ok(json!([]))}
    let items=input.as_array().ok_or("无效的导入清单。")?;
    let mut saved=vec![];
    let mut seen=HashSet::new();
    for x in items{
        let get=|k:&str|x[k].as_str().unwrap_or("").trim();
        let (key,hash,kind,source,title,body)=(get("key"),get("hash"),get("kind"),get("source"),get("title"),get("body"));
        if ![key,hash].iter().all(|s|s.len()==64&&s.bytes().all(|b|b.is_ascii_hexdigit()))
            || !seen.insert(key)||!matches!(kind,"memory"|"skill"|"asset")||!matches!(source,"Codex"|"Claude Code"|"AI 蒸馏")
            ||title.is_empty()||title.chars().count()>80||title.chars().any(char::is_control)
            ||body.is_empty()||body.len()>256000||body.contains('\0'){
            return Err("请检查选中资料的标题、正文和重复项。单条上限 256 KB。".into())
        }
        let summary=extract(body,title).1;
        let mut entry=json!({"key":key,"hash":hash,"kind":kind,"source":source,"title":title,"body":body,
            "summary":summary});
        if source=="AI 蒸馏" && !get("section").is_empty(){
            let section=get("section");
            if !matches!(section,"OVERVIEW"|"SOUL"|"CONVENTIONS"|"MEMORY"|"SKILL"|"THEORY"|"CASES"|"TROUBLESHOOTING"|"REFERENCES"|"FILE"){
                return Err("专题章节类型无效。".into())
            }
            entry["section"]=json!(section);
            if x["stale"]==true{entry["stale"]=json!(true)}
            if x["own"]==true{entry["own"]=json!(true)}
            entry["domain"]=json!(clean(get("domain"),64));
            let refs:Vec<_>=x["sources"].as_array().into_iter().flatten().filter_map(|v|v.as_str())
                .filter(|s|s.len()<70&&s.bytes().all(|c|c.is_ascii_alphanumeric())).take(80).collect();
            entry["sources"]=json!(refs);
            if let Some(questions)=x["queries"].as_array(){
                let list=questions.iter().filter_map(|q|q.as_str()).filter(|q|q.chars().count()<=110&&!q.contains(['\n','\r'])).take(4).collect::<Vec<_>>();
                if !list.is_empty(){entry["queries"]=json!(list)}
            }
        }
        if kind=="asset"{
            if entry["section"]!="FILE"||!crate::evidence::valid_filename(get("file")){return Err("授权附件名称无效。".into())}
            entry["file"]=json!(get("file"));
        }
        saved.push(entry);
    }
    let result=json!(saved);
    if items.len()>1500 || result.to_string().len()>12_000_000{return Err("单个机器人最多导入 1500 条、合计 12 MB，请精简正文。".into())}
    Ok(result)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn a_text_stays_as_it_was_written(){
        let text="def det():\n    return 0.123456789123 * (A @ B)\n\n## 观察\npassword=abc123，联系 zhang@example.org\nC:\\data\\a.csv";
        assert_eq!(tidy(text,4000),text);
        assert_eq!(tidy("\n一  \n\n\n二\n\n",400),"一\n\n二");
        assert_eq!(tidy("一二三",2),"一二");
    }
    #[test]fn chapter_boundaries_keep_equations_and_code(){
        assert_eq!(chapter_body(r"一个结论。\n下一段。\n## 复算\n- 下限"),"一个结论。\n下一段。\n## 复算\n- 下限");
        assert_eq!(chapter_body(r"\nu \neq \nabla"),r"\nu \neq \nabla");
        assert_eq!(chapter_body("\x60a\\n中文\x60"),"\x60a\\n中文\x60");
    }
    #[test]fn deeply_nested_skills_keep_their_source(){
        let dir=crate::os::temp().join(format!("nested-skills-{}",std::process::id()));
        let mut folder=dir.join("skills");
        for _ in 0..14{folder.push("sub")}
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("SKILL.md"),"A complete method record").unwrap();
        let mut scan=Scan::default();scan.client(&dir,"Claude Code");
        assert_eq!(scan.limited,0);assert_eq!(scan.items.len(),1);
        fs::remove_file(folder.join("SKILL.md")).unwrap();
        for p in folder.ancestors().take_while(|p|p.starts_with(&dir)){fs::remove_dir(p).unwrap()}
    }
    #[test]fn research_can_read_a_large_note_that_raw_import_cannot_publish(){
        let dir=crate::os::temp().join(format!("long-note-{}",std::process::id()));
        fs::create_dir_all(dir.join("memories")).unwrap();
        let path=dir.join("memories/long.md");
        fs::write(&path,format!("{}\nEnd of reviewed note","long note\n".repeat(40000))).unwrap();
        let mut scan=Scan::default();scan.client(&dir,"Codex");
        assert_eq!(scan.items.len(),1);
        assert!(scan.items[0]["body"].as_str().unwrap().ends_with("End of reviewed note"));
        let ui=raw_projection(scan);
        assert_eq!(ui["available"]["memory"],1);
        assert_eq!(ui["items"],json!([]));
        fs::remove_file(path).unwrap();fs::remove_dir(dir.join("memories")).unwrap();
        fs::remove_dir(dir).unwrap()
    }
    #[test] fn discover_and_review(){
        let dir=crate::os::temp().join(format!("lr-scan-{}",std::process::id()));
        let skill=dir.join("skills/x");let memory=dir.join("projects/p/memory");
        fs::create_dir_all(&skill).unwrap();fs::create_dir_all(&memory).unwrap();
        fs::write(skill.join("SKILL.md"),"---\nname: optics\ndescription: 测量校准\n---\nbody").unwrap();
        fs::write(memory.join("safe.md"),"# 模拟\n先确定边界条件").unwrap();
        fs::write(memory.join("login.md"),"# 控制台\n登录后先选通道，password: 见门上").unwrap();
        fs::write(dir.join("projects/p/chat.jsonl"),"private").unwrap();
        let mut scan=Scan::default();scan.client(&dir,"Claude Code");
        assert_eq!(scan.skipped,0);assert_eq!(scan.items.len(),3);
        let item=scan.items.iter().find(|v|v["kind"]=="skill").unwrap();
        let published=validate(&json!([item])).unwrap();
        assert!(!published.to_string().contains("location"));
        assert!(!published.to_string().contains("边界"));
        assert!(validate(&json!([item,item])).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
