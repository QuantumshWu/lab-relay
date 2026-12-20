//! Local discovery. Only the reviewed subset is committed.
use crate::workspace::{looks_private,check_link};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{env,fs,io::Read,path::{Path,PathBuf},collections::HashSet};

fn digest(raw:&str)->String{format!("{:x}",Sha256::digest(raw.as_bytes()))}
fn local(p:&Path)->bool{
    p.is_absolute()&&!p.to_string_lossy().starts_with(r"\\")&&p.ancestors().all(|x|check_link(x).is_ok())
}
pub fn home(kind:&str)->Option<PathBuf>{
    let (key,dir)=if kind=="codex"{("CODEX_HOME",".codex")}else{("CLAUDE_CONFIG_DIR",".claude")};
    env::var_os(key).filter(|v|!v.is_empty()).map(PathBuf::from)
        .or_else(||env::var_os("USERPROFILE").map(|p|PathBuf::from(p).join(dir))).filter(|p|local(p))
}
fn clean(s:&str,n:usize)->String{s.trim().trim_matches(['"','\'','#',' ']).chars().filter(|c|!c.is_control()).take(n).collect()}
fn topic(text:&str)->&'static str{
    let text=text.to_lowercase();
    for (label,keys) in [
        ("排障经验", &["排障","排查","故障","报错","troubleshoot","workaround"][..]),
        ("偏好与规范",&["偏好","约定","规范","preference","style guide","feedback"]),
        ("实验与工艺",&["测量","制备","工艺","加工","实验","fab","measurement","calibration"]),
        ("理论与模拟",&["推导","模拟","仿真","理论","simulation","theory","modeling"]),
        ("工具与流程",&["工具","配置","工作流","workflow","deploy","script","tool"])]{
        if keys.iter().any(|s|text.contains(s)){return label}
    }
    "项目知识"
}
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
// Windows ships SQLite. Read only the consolidated summaries from the local
// Codex memory store, never the general thread database or raw_memory.
#[cfg(windows)]
fn summaries(file:&Path,limited:&mut usize)->Vec<(String,String)>{
    use std::ffi::{CString,CStr,c_char,c_void};
    use std::ptr::{null,null_mut};
    type Ptr=*mut c_void;
    #[link(name="winsqlite3",kind="raw-dylib")]
    unsafe extern "C"{
        fn sqlite3_open_v2(filename:*const c_char,db:*mut Ptr,flags:i32,vfs:*const c_char)->i32;
        fn sqlite3_prepare_v2(db:Ptr,sql:*const c_char,n:i32,statement:*mut Ptr,tail:*mut *const c_char)->i32;
        fn sqlite3_step(s:Ptr)->i32;
        fn sqlite3_column_text(s:Ptr,i:i32)->*const c_char;
        fn sqlite3_finalize(s:Ptr)->i32;
        fn sqlite3_close(db:Ptr)->i32;
    }
    if !file.is_file()||!local(file){return vec![]}
    let Ok(path)=CString::new(file.to_string_lossy().as_bytes())else{return vec![]};
    let mut db=null_mut();
    let mut stmt=null_mut();
    let mut values=Vec::new();
    // SQLITE_OPEN_READONLY. Copy the column bytes before advancing. All
    // constant SQL and C strings outlive each call, handles are closed here.
    unsafe{
        if sqlite3_open_v2(path.as_ptr(),&mut db,1,null())==0{
            let sql=c"SELECT thread_id,rollout_summary FROM stage1_outputs WHERE length(rollout_summary)>0 ORDER BY generated_at DESC";
            if sqlite3_prepare_v2(db,sql.as_ptr(),-1,&mut stmt,null_mut())==0 && !stmt.is_null(){
                let mut used=0;
                while sqlite3_step(stmt)==100{
                    let k=sqlite3_column_text(stmt,0);
                    let v=sqlite3_column_text(stmt,1);
                    if k.is_null()||v.is_null(){continue}
                    let (Ok(id),Ok(text))=(CStr::from_ptr(k).to_str(),CStr::from_ptr(v).to_str())else{continue};
                    if id.len()>128{continue}
                    if text.len()>RESEARCH_ITEM_BYTES||used+text.len()>RESEARCH_TOTAL_BYTES||values.len()>=RESEARCH_ITEMS{*limited+=1;continue}
                    used+=text.len();
                    values.push((id.to_owned(),text.to_owned()));
                }
                sqlite3_finalize(stmt);
            }
        }
        if !db.is_null(){sqlite3_close(db);}
    }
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
            || raw.contains('\0') || looks_private(&raw) || looks_private(&relative){
            self.skipped+=1;return
        }
        if raw.len()>RESEARCH_ITEM_BYTES||self.bytes+raw.len()>RESEARCH_TOTAL_BYTES{self.limited+=1;return}
        let body=raw.trim_start_matches('\u{feff}').trim().replace("\r\n","\n");
        if body.is_empty(){return}
        let fallback=if kind=="skill"{path.parent().and_then(Path::file_name)}else{path.file_stem()};
        let (title,summary)=extract(&body,&fallback.unwrap_or_default().to_string_lossy());
        self.bytes+=body.len();
        let modified=fs::metadata(path).ok().and_then(|m|m.modified().ok())
            .and_then(|t|t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d|d.as_secs()*1000);
        self.items.push(json!({"key":key,"hash":digest(&body),"title":title,"summary":summary,
            "category":topic(&format!("{title} {summary}")),"kind":kind,"source":src,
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
                if matches!(name.as_str(),".git"|"node_modules"|"sessions"|"transcripts"|"history"|"credentials"){continue}
                if check_link(&p).is_err(){self.skipped+=1;continue}
                if p.is_dir(){
                    if kind=="projects"{todo.push((p.join("memory"),"memory"))}
                    else{todo.push((p,kind))}
                }else if name=="skill.md" && matches!(kind,"skill"|"plugin"|"memory"){
                    self.file(root,&p,src,"skill")
                }else if matches!(kind,"memory"|"command")&&name.ends_with(".md"){
                    self.file(root,&p,src,if kind=="command"{"skill"}else{"memory"})
                }
            }
        }
    }
    fn client(&mut self,root:&Path,src:&str){
        self.tree(root,&root.join("skills"),src,"skill");
        self.tree(root,&root.join("plugins/cache"),src,"plugin");
        if src=="Codex"{
            self.tree(root,&root.join("memories"),src,"memory");
            self.file(root,&root.join("AGENTS.md"),src,"memory");
            #[cfg(windows)]
            for (id,body) in summaries(&root.join("memories_1.sqlite"),&mut self.limited){
                if looks_private(&body)||body.trim().is_empty(){self.skipped+=1;continue}
                if self.bytes+body.len()>RESEARCH_TOTAL_BYTES||self.items.len()>=RESEARCH_ITEMS{self.limited+=1;continue}
                let (title,summary)=extract(&body,&clean(body.lines().next().unwrap_or("Codex 记忆"),52));
                self.bytes+=body.len();
                self.items.push(json!({"key":digest(&format!("codex-db:{id}")),"hash":digest(&body),
                    "title":title,"summary":summary,"body":body,"source":src,"category":topic(&format!("{title} {summary}")),
                    "location":"Codex 记忆库","kind":"memory"}))
            }
        }else{
            self.tree(root,&root.join("commands"),src,"command");
            self.tree(root,&root.join("projects"),src,"projects");
            self.tree(root,&root.join("rules"),src,"memory");
            self.file(root,&root.join("CLAUDE.md"),src,"memory");
        }
    }
}
fn scan_local()->Scan{
    let mut scan=Scan::default();
    if let Some(root)=home("codex"){scan.client(&root,"Codex")}
    if let Some(root)=home("claude"){scan.client(&root,"Claude Code")}
    if let Some(home)=env::var_os("USERPROFILE"){
        let root=PathBuf::from(home);
        if local(&root){scan.tree(&root,&root.join(".agents/skills"),"Codex","skill")}
    }
    scan.items.sort_by(|a,b|a["title"].as_str().cmp(&b["title"].as_str()));
    scan
}

pub(crate) fn for_study()->(Vec<Value>,usize){
    let scan=scan_local();
    (scan.items,scan.limited)
}

fn raw_projection(mut scan:Scan)->Value{
    let mut bytes=0;
    let mut count=0;
    let mut memory=0;
    let mut skill=0;
    let all=scan.items.len();
    scan.items.retain(|x|{
        let body=x["body"].as_str().unwrap_or("");
        if !clean_excerpt(body,1).is_empty(){
            if x["kind"]=="skill"{skill+=1}else{memory+=1}
        }
        if body.len()>256000||count>=1500||bytes+body.len()>16_000_000{return false}
        count+=1;
        bytes+=body.len();true
    });
    let mut result=json!({"skipped":scan.skipped+scan.limited+all-count,
        "available":{"memory":memory,"skill":skill,"limited":scan.limited}});
    result["items"]=Value::Array(scan.items);
    result
}
pub fn discover()->Result<Value,String>{
    Ok(raw_projection(scan_local()))
}

// Explicit opt-in. Only public assistant answers, never user turns, tools or reasoning.
fn answer(v:&Value)->Option<String>{
    let (item,block)=if v["type"]=="response_item" && v["payload"]["type"]=="message" {
        let a=&v["payload"];
        if a["phase"].as_str().is_some_and(|s|s!="final_answer"){return None}
        (a,"output_text")
    }else if v["type"]=="assistant" && v["isSidechain"]!=true{
        (&v["message"],"text")
    }else{return None};
    if item["role"]!="assistant"{return None}
    let parts=item["content"].as_array()?;
    if parts.iter().any(|b|b["type"]=="tool_use"){return None}
    let text=parts.iter().filter(|b|b["type"]==block).filter_map(|b|b["text"].as_str()).collect::<Vec<_>>().join("\n");
    if text.len()<48 || looks_private(&text) || text.contains('\0'){return None}
    Some(text.trim().chars().take(4500).collect())
}

pub fn conversations()->Result<Value,String>{
    use std::io::{BufRead,BufReader,Seek,SeekFrom};
    let mut files=vec![];
    for (key,src,dir) in [("codex","Codex","sessions"),("codex","Codex","archived_sessions"),("claude","Claude Code","projects")]{
        let Some(root)=home(key)else{continue};
        let mut stack=vec![(root.join(dir),0)];
        let mut visits=0;
        while let Some((p,depth))=stack.pop(){
            if !local(&p)||depth>4||visits>20000{continue}
            for entry in fs::read_dir(&p).into_iter().flatten().flatten(){
                visits+=1;
                if visits>20000{break}
                let f=entry.path();
                if check_link(&f).is_err(){continue}
                if f.is_dir() && (key=="codex"||depth==0){stack.push((f,depth+1));continue}
                if f.extension().is_none_or(|s|s!="jsonl"){continue}
                if let Ok(m)=entry.metadata()&&m.is_file()&&let Ok(date)=m.modified(){
                    files.push((date,src,f,root.clone()));
                }
            }
        }
    }
    files.sort_by_key(|f|std::cmp::Reverse(f.0));
    let mut items=vec![];
    for (date,src,path,root) in files.iter().take(80){
        let Ok(mut f)=fs::File::open(path)else{continue};
        let len=f.metadata().map(|m|m.len()).unwrap_or_default();
        let start=len.saturating_sub(1_000_000);
        if f.seek(SeekFrom::Start(start)).is_err(){continue}
        let mut lines=BufReader::new(f.take(1_000_000)).split(b'\n');
        if start>0{lines.next();}
        let mut replies=lines.flatten().filter(|b|b.len()<128000).filter_map(|b|serde_json::from_slice::<Value>(&b).ok())
            .filter_map(|v|answer(&v)).collect::<Vec<_>>();
        if replies.is_empty(){continue}
        replies.dedup();
        let body=replies[replies.len().saturating_sub(3)..].join("\n\n---\n\n");
        let relative=path.strip_prefix(root).unwrap_or(path).to_string_lossy();
        let title=clean(replies.last().unwrap().lines().next().unwrap_or("对话摘录"),52);
        let modified=date.duration_since(std::time::UNIX_EPOCH).ok().map(|d|d.as_secs()*1000);
        items.push(json!({"key":digest(&format!("chat:{src}:{relative}")),"hash":digest(&body),
            "title":if title.is_empty(){"对话摘录"}else{&title},"summary":extract(&body,"").1,
            "source":src,"location":"对话摘录","category":"对话摘录","kind":"memory","body":body,"modified":modified}));
    }
    Ok(json!({"items":items}))
}

// Match identifier prefixes at token boundaries. Substring checks lost normal
// words like "task-", "mask-" and the "ou_" in "Zou_lab_control".
pub(crate) fn private_identifier(low:&str)->bool{
    ["ou_","oc_","cli_","sk-","ghp_"].iter().any(|prefix|low.match_indices(prefix).any(|(pos,_)|
        pos==0||!low.as_bytes()[pos-1].is_ascii_alphanumeric()))
}
fn has_session_identifier(low:&str)->bool{
    low.contains("originsessionid")||low.contains("origin_session_id")||
    low.split(|c:char|!c.is_ascii_hexdigit()&&c!='-').any(|s|
        s.len()==36&&s.split('-').map(str::len).eq([8,4,4,4,12]))
}

pub(crate) fn clean_excerpt(raw:&str,limit:usize)->String{
    let mut out=vec![];
    for line in raw.lines(){
        let l=line.trim();
        let low=l.to_lowercase();
        if l.is_empty(){if out.last().is_some_and(|s|*s!=""){out.push("")}continue}
        let email=l.split_whitespace().any(|w|w.split_once('@').is_some_and(|(a,b)|!a.is_empty()&&!b.is_empty()));
        if looks_private(l)||email||private_identifier(&low)||has_session_identifier(&low)||
           ["http:","https:",":\\","/home/","/users/","/mnt/","/root/","~/",".env","token=","token:","_token","secret","密码","联系方式","手机号","工号","姓名","密钥","身份证","用户名","收件人","authorization"].iter().any(|s|low.contains(s)) ||
           low.split(|c:char|!c.is_ascii_digit()&&c!='.').any(|w|w.split('.').next().is_some_and(|d|d.len()>=9))||
           low.split(|c:char|!c.is_ascii_alphanumeric()).any(|w|w.len()>=32){continue}
        out.push(line.trim_end());
        if limit==1{break}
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
            ||body.is_empty()||body.len()>256000||body.contains('\0')||looks_private(title)||looks_private(body){
            return Err("请检查选中资料的标题、正文、重复项及疑似凭据。单条上限 256 KB。".into())
        }
        let summary=extract(body,title).1;
        let mut entry=json!({"key":key,"hash":hash,"kind":kind,"source":source,"title":title,"body":body,
            "summary":summary,"category":topic(&format!("{title} {summary}"))});
        if source=="AI 蒸馏" && !get("section").is_empty(){
            let section=get("section");
            if !matches!(section,"OVERVIEW"|"SOUL"|"CONVENTIONS"|"MEMORY"|"SKILL"|"THEORY"|"CASES"|"TROUBLESHOOTING"|"REFERENCES"|"FILE"){
                return Err("专题章节类型无效。".into())
            }
            entry["section"]=json!(section);
            if x["stale"]==true{entry["stale"]=json!(true)}
            entry["domain"]=json!(clean(get("domain"),64));
            let refs:Vec<_>=x["sources"].as_array().into_iter().flatten().filter_map(|v|v.as_str())
                .filter(|s|s.len()<70&&s.bytes().all(|c|c.is_ascii_alphanumeric())).take(80).collect();
            entry["sources"]=json!(refs);
            if let Some(questions)=x["queries"].as_array(){
                let list=questions.iter().filter_map(|q|q.as_str()).filter(|q|q.chars().count()<=110&&
                    !q.contains(['\n','\r'])&&clean_excerpt(q,110)==*q).take(4).collect::<Vec<_>>();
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
    #[test] fn abstracts_exclude_private_lines(){
        let input="Rb87\nuser@example.org\nou_demo\nC:\\Users\\private\n手机号 13811110000\napi_key=private\nhttps://example.org\nunit Hz";
        assert_eq!(clean_excerpt(input,2048),"Rb87\nunit Hz");
    }
    #[test]fn chapter_boundaries_keep_equations_and_code(){
        assert_eq!(chapter_body(r"一个结论。\n下一段。\n## 复算\n- 下限"),"一个结论。\n下一段。\n## 复算\n- 下限");
        assert_eq!(chapter_body(r"\nu \neq \nabla"),r"\nu \neq \nabla");
        assert_eq!(chapter_body("\x60a\\n中文\x60"),"\x60a\\n中文\x60");
    }
    #[test]fn identifier_filters_keep_skill_names_and_remove_metadata(){
        let t="task-scan\nmask-threshold\nZou_lab_control\nuser ou_demo\noc_private\ncli_example\nsk-disabled\noriginSessionId: demo\n12345678-1234-1234-1234-1234567890ab\n结果";
        assert_eq!(clean_excerpt(t,400),"task-scan\nmask-threshold\nZou_lab_control\n结果")
    }
    #[test]fn extracts_preserve_code_and_scientific_precision(){
        let sample="def det():\n    return 0.123456789123 * (A @ B)\n\n## 观察";
        assert_eq!(clean_excerpt(sample,200),sample);
    }
    #[test] fn only_public_answers(){
        let body="工艺确认。".repeat(18);
        let mut v=json!({"type":"response_item","payload":{"type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":body}]}});
        assert_eq!(answer(&v).unwrap(),body);
        v["payload"]["phase"]=json!("commentary");assert!(answer(&v).is_none());
        v["payload"]["role"]=json!("user");assert!(answer(&v).is_none());
        let claude=json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"hidden"},{"type":"text","text":body}]}});
        assert_eq!(answer(&claude).unwrap(),body);
    }
    #[test]fn deeply_nested_skills_keep_their_source(){
        let dir=env::temp_dir().join(format!("nested-skills-{}",std::process::id()));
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
        let dir=env::temp_dir().join(format!("long-note-{}",std::process::id()));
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
        let dir=env::temp_dir().join(format!("lr-scan-{}",std::process::id()));
        let skill=dir.join("skills/x");let memory=dir.join("projects/p/memory");
        fs::create_dir_all(&skill).unwrap();fs::create_dir_all(&memory).unwrap();
        fs::write(skill.join("SKILL.md"),"---\nname: optics\ndescription: 测量校准\n---\nbody").unwrap();
        fs::write(memory.join("safe.md"),"# 模拟\n先确定边界条件").unwrap();
        fs::write(memory.join("private.md"),"api_key=do-not-publish").unwrap();
        fs::write(dir.join("projects/p/chat.jsonl"),"private").unwrap();
        let mut scan=Scan::default();scan.client(&dir,"Claude Code");
        assert_eq!(scan.skipped,1);assert_eq!(scan.items.len(),2);
        assert_eq!(scan.items[0]["category"],"实验与工艺");
        let published=validate(&json!([scan.items[0]])).unwrap();
        assert!(!published.to_string().contains("location"));
        assert!(!published.to_string().contains("边界"));
        assert!(validate(&json!([scan.items[0],scan.items[0]])).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
