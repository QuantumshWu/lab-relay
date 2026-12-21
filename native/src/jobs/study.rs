//! Supply local pointers and an output contract. The configured CLI owns
//! file discovery within that scope, tool choice, context and synthesis.
use super::*;
use crate::{evidence::{self,Library},knowledge,materials};
use std::{collections::{BTreeMap,BTreeSet},path::{Path,PathBuf},time::SystemTime};

const LIMIT:usize=10;
const EMPTY:&str="没有找到个人研究资料。可选本机对话、ChatGPT 导出包或项目原件。不会用系统技能代替。";
pub(super) struct Study{
    dir:PathBuf,data:Value,stamp:Vec<(PathBuf,u64,Option<SystemTime>)>,last_event:usize,
    delivery:Manuscript,
    hints:Vec<(String,String)>,
}

// Name only sources the user actually included. Never show a command,
// arbitrary argument, log output, absolute path or credential in the GUI.
fn hints(library:&Library)->Vec<(String,String)>{
    let mut rows=Vec::new();
    let mut files=BTreeMap::new();
    for x in library.sources.values(){
        if x.path.as_os_str().is_empty(){continue}
        let path=x.path.to_string_lossy().replace('\\',"/").to_lowercase();
        let leaf=path.rsplit('/').next().unwrap_or_default().to_string();
        let title=crate::output::clean(&safe(&x.title,42));
        if title.is_empty()||title.contains("已隐藏")||title.contains(['\\','/','\n','\r']){continue}
        rows.push((path,title.clone()));
        if leaf.len()>4{
            files.entry(leaf).and_modify(|t:&mut String|t.clear()).or_insert(title);
        }
    }
    rows.extend(files.into_iter().filter(|(_,name)|!name.is_empty()));
    rows
}
pub(super) fn activity(job:&Job,kind:&str,raw:&str)->String{
    let command=raw.to_lowercase().replace("\\\\","/").replace('\\',"/");
    let has=|words:&[&str]|words.iter().any(|w|command.contains(w));
    let action=if kind=="file"||has(&["write ","edit ","set-content","add-content","write_text(","writealltext","out-file ","apply_patch"]){
        if has(&["twin.md","twin-"]){"写入项目草稿"}else{"更新文件"}
    }else if has(&["select-string","findstr","grep ","rg ","rg.exe","search "])||kind=="search"{"检索相关记录"}
    else if has(&["get-childitem","glob ","ls ","os.listdir","glob(","enumeratefiles"]){"查看资料目录"}
    else if has(&[".sqlite","sqlite3"]){"查询本机记忆摘要"}
    else if has(&[".jsonl","labtwin-chat-","conversations.json"]){"查阅所选对话"}
    else if has(&["get-content","cat ","head ","tail ","read_text(","readalltext","read ","open("]){"查阅资料"}
    else if has(&["python","node ","pwsh","powershell"]){"运行本机脚本"}
    else{"执行本机操作"};
    if action=="写入项目草稿"{return action.into()}
    let mut labels=vec![];
    if let Ok(guard)=job.study.try_lock()&&let Some(study)=guard.as_ref(){
        for (path,title) in &study.hints{
            if command.contains(path.as_str())&&!labels.contains(title){
                labels.push(title.clone());
                if labels.len()>=3{break}
            }
        }
    }
    match labels.len(){
        0=>action.to_owned(),
        1=>format!("{action} · {}",labels[0]),
        2=>format!("{action} · {}、{}",labels[0],labels[1]),
        _=>format!("{action} · {}、{} 等",labels[0],labels[1])
    }
}
fn number(v:&Value,k:&str)->usize{v[k].as_u64().unwrap_or(0) as usize}
fn safe(s:&str,n:usize)->String{materials::clean_excerpt(s,n)}

pub(super) fn config(mut cfg:Value,a:&Value,id:&str)->Res<Value>{
    cfg["id"]=json!(id);
    cfg["study"]=json!(true);
    cfg["settings"]["study"]=json!(true);
    let whole=a["scope"]=="all";
    cfg["scope"]=json!(if whole{"all"}else{"custom"});
    cfg["query"]=json!(if whole{String::new()}else{safe(&field(a,"query"),240)});
    cfg["instructions"]=json!(safe(&field(a,"instructions"),3800));
    if field(&cfg["settings"],"access").is_empty(){
        cfg["settings"]["access"]=json!(if cfg["kind"]=="codex"{"workspace"}else{"auto"});
    }
    let ids=a["conversationIds"].as_array().cloned().unwrap_or_default();
    if ids.len()>50_000||ids.iter().any(|v|v.as_str().is_none_or(|s|s.len()!=64||!s.bytes().all(|c|c.is_ascii_hexdigit()))){
        return Err("对话选择无效，请重新选择。".into())
    }
    if a["chats"]==true||a["exports"].as_array().is_some_and(|v|!v.is_empty()){
        return Err("请先在对话列表中选择具体会话。".into())
    }
    cfg["chats"]=json!(!ids.is_empty());
    cfg["conversationIds"]=json!(ids);
    cfg["revision"]=json!(number(a,"revision"));
    {
        let list=a["paths"].as_array().cloned().unwrap_or_default();
        if list.len()>160||list.iter().any(|v|!v.is_string()){return Err("请核对本轮选中的资料。".into())}
        cfg["paths"]=json!(list);
    }
    Ok(cfg)
}

pub(super) fn interview(job:&Job,a:&Value)->Res<Value>{
    if job.cfg["unattended"]==true{return Ok(json!({"answer":"跳过，依据现有资料继续。"}))}
    let q=safe(&field(a,"question"),1200);
    if q.is_empty(){return Err("问题为空或含敏感内容。".into())}
    let opts:Vec<_>=a["options"].as_array().into_iter().flatten().filter_map(Value::as_str)
        .map(|s|safe(s,120)).filter(|s|!s.is_empty()).take(5).collect();
    let opts=if opts.len()>=2{opts}else{vec!["我来补充".into(),"跳过本题".into()]};
    let n={
        let mut guard=job.study.lock().map_err(|_|"无法保存访谈。")?;
        let study=guard.as_mut().ok_or("蒸馏尚未开始。")?;
        let list=study.data["questions"].as_array_mut().unwrap();
        if let Some(earlier)=list.iter().find(|x|x["question"]==q&&x["answer"].is_string()){
            return Ok(json!({"answer":earlier["answer"]}))
        }
        let i=if let Some(i)=list.iter().position(|x|x["question"]==q){i}else{
            if list.len()>=LIMIT{return Ok(json!({"answer":"访谈已达上限，请依据现有资料完成，不再提问。"}))}
            list.push(json!({"type":"question","question":q,"options":opts}));list.len()-1
        };
        study.save(job)?;
        i
    };
    let answer=job.ask(json!({"type":"question","question":q,"options":opts,"number":n+1,"limit":LIMIT,"interview":true}))?;
    let text=safe(&field(&answer,"answer"),1800);
    if let Some(study)=job.study.lock().unwrap().as_mut(){
        study.data["questions"][n]["answer"]=json!(text);
        study.save(job)?;
    }
    Ok(json!({"answer":text}))
}

fn heading(s:&str)->Option<&'static str>{
    match s.trim().trim_matches('*').to_uppercase().split([' ','：',':','·','（','(']).next()?{
        "MEMORY"|"记忆"|"背景"=>Some("MEMORY"),
        "SKILL"|"技能"|"方法"=>Some("SKILL"),
        "THEORY"|"理论"|"推导"=>Some("THEORY"),
        "CASES"|"案例"=>Some("CASES"),
        "TROUBLESHOOTING"|"排障"=>Some("TROUBLESHOOTING"),
        "CONVENTIONS"|"约定"=>Some("CONVENTIONS"),
        "OVERVIEW"|"研究地图"=>Some("OVERVIEW"),
        "SOUL"|"工作习惯"=>Some("SOUL"),
        "REFERENCES"|"参考"=>Some("REFERENCES"),
        _=>None
    }
}
fn parse(text:&str,found:&mut BTreeMap<String,Value>,complete:bool){
    let (mut domain,mut title,mut section)=("研究经验","","");
    let (mut body,mut sources,mut queries)=(String::new(),Vec::<String>::new(),Vec::<String>::new());
    let mut fence=false;
    for line in text.trim_start_matches('\u{feff}').lines().chain(complete.then_some("# ")){
        if line.starts_with("\x60\x60\x60")||line.starts_with("~~~"){fence=!fence}
        let chapter=line.strip_prefix("## ").and_then(heading);
        let top=line.strip_prefix("# ");
        if !fence&&(top.is_some()||chapter.is_some()){
            let d=safe(domain,64);let t=safe(title,70);
            let clean=safe(&materials::chapter_body(&body),256000);
            if !section.is_empty()&&!t.is_empty()&&!d.is_empty()&&!clean.is_empty(){
                let key=evidence::digest(format!("{d}\n{t}\n{section}").as_bytes());
                found.insert(key.clone(),json!({"key":key,"hash":evidence::digest(clean.as_bytes()),
                    "kind":if section=="SKILL"{"skill"}else{"memory"},"section":section,
                    "domain":d,"title":t,"body":clean,"source":"AI 蒸馏","sources":sources,"queries":queries}));
            }
            body.clear();
            if let Some(h)=top{
                (domain,title)=h.split_once(['|','｜']).unwrap_or(("研究经验",h));
                section=if matches!(h.trim(),"研究地图"|"OVERVIEW"){"OVERVIEW"}
                    else if matches!(h.trim(),"工作习惯"|"SOUL"){"SOUL"}else{""};
                sources.clear();queries.clear()
            }else{section=chapter.unwrap_or("")}
            continue
        }
        if !fence&&let Some((label,tail))=line.split_once([':','：']){
            match label.trim().trim_matches('*'){
                "依据"|"来源"|"sources"=>{
                    for w in tail.split(|c:char|!c.is_ascii_alphanumeric()){
                        if w.starts_with('s')&&w.len()==17&&w[1..].bytes().all(|b|b.is_ascii_hexdigit())&&!sources.iter().any(|x|x==w){sources.push(w.into())}
                    }
                    continue
                },
                "可问"|"问法"|"queries"=>{queries=tail.split(['|','｜']).map(|v|safe(v.trim(),110)).filter(|v|!v.is_empty()).take(4).collect();continue},
                _=>()
            }
        }
        if !section.is_empty(){body.push_str(line);body.push('\n')}
    }
}

fn files(dir:&Path)->Res<Vec<(PathBuf,u64,Option<SystemTime>)>>{
    let mut list=vec![];
    for entry in fs::read_dir(dir).map_err(|_|"无法读取蒸馏成果。")?.flatten(){
        let name=entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !(name=="twin.md"||name.starts_with("twin-")&&name.ends_with(".md")){continue}
        let path=entry.path();
        workspace::check_link(&path)?;
        let meta=entry.metadata().map_err(|_|"草稿暂时无法读取。")?;
        if meta.is_file(){list.push((path,meta.len(),meta.modified().ok()))}
    }
    if list.len()>1500||list.iter().map(|f|f.1).sum::<u64>()>12_000_000{return Err("草稿超过 12 MB，请精简成果。".into())}
    list.sort_by(|a,b|a.2.cmp(&b.2).then_with(||a.0.cmp(&b.0)));
    Ok(list)
}
impl Study{
    fn collect(&mut self,force:bool)->Res<bool>{
        let current=files(&self.dir)?;
        if !force&&self.stamp==current{return Ok(false)}
        let mut found=BTreeMap::new();
        for (path,_,_) in &current{
            let text=fs::read_to_string(path).map_err(|_|"请用 UTF-8 保存 Twin.md。")?;
            parse(&text,&mut found,true);
        }
        if found.is_empty()&&!self.data["topics"].as_array().is_none_or(Vec::is_empty){return Ok(false)}
        let mut rows:Vec<_>=found.into_values().collect();
        rows.sort_by_key(|r|(field(r,"domain"),field(r,"title"),match r["section"].as_str(){
            Some("MEMORY")=>0,Some("SKILL")=>1,_=>2
        }));
        let rows=materials::validate(&json!(rows))?;
        let mut rows=rows;
        for row in rows.as_array_mut().into_iter().flatten(){
            let ids=row["sources"].as_array().into_iter().flatten().filter_map(Value::as_str);
            if ids.clone().next().is_some()&&ids.clone().all(|id|self.data["sources"].get(id).is_none_or(|s|s["missing"]==true)){
                row["stale"]=json!(true)
            }
        }
        let used:BTreeSet<_>=rows.as_array().into_iter().flatten().filter(|r|r["stale"]!=true)
            .flat_map(|v|v["sources"].as_array().into_iter().flatten().filter_map(Value::as_str)).collect();
        if let Some(map)=self.data["sources"].as_object_mut(){
            for (k,meta) in map{
                meta["status"]=json!(if meta["missing"]==true{"本次未找到"}else if used.contains(k.as_str()){"已引用"}else{"已列出"})
            }
        }
        self.data["topics"]=rows;
        self.stamp=current;
        Ok(true)
    }
    fn save(&mut self,job:&Job)->Res<()>{
        let selected=self.data["sources"].as_object().into_iter().flat_map(|m|m.values()).filter(|m|m["approved"]==true);
        let total=selected.clone().count();
        let cited=selected.clone().filter(|m|m["status"]=="已引用").count();
        let chats=selected.clone().filter(|m|m["kind"]=="chat");
        let uncited=chats.clone().filter(|m|m["status"]!="已引用").count();
        let count=chats.count();
        let chapters=self.data["topics"].as_array().map_or(0,Vec::len);
        let n=self.data["questions"].as_array().map_or(0,Vec::len);
        self.data["stats"]=json!({"total":total,"cited":cited,"chapters":chapters,"questions":n,"chats":count,"uncited":uncited});
        let st=job.lock();
        let events=st.ui["events"].as_array().into_iter().flatten().filter(|e|number(e,"seq")>self.last_event)
            .map(|e|json!({"seq":e["seq"],"time":e["time"],"kind":e["kind"],"text":safe(&field(e,"text"),1200)})).collect::<Vec<_>>();
        drop(st);
        if let Some(e)=events.last(){self.last_event=number(e,"seq")}
        if !self.data["log"].is_array(){self.data["log"]=json!([])}
        let log=self.data["log"].as_array_mut().unwrap();
        log.extend(events);
        if log.len()>600{log.drain(..log.len()-600);}
        self.data["revision"]=json!(number(&self.data,"revision")+1);
        knowledge::checkpoint(&self.dir,&self.data)?;
        let mut st=job.lock();
        if st.ui["study"]!=self.data["stats"]{st.ui["study"]=self.data["stats"].clone();st.touch();}
        Ok(())
    }
}
/// CLI writes and read-only streamed answers share the same on-disk format.
/// Only complete, validated sections become selectable. A separate unfinished
/// fragment in progress.json helps resume without publishing a cut-off paragraph.
#[derive(Default)]
struct Manuscript{
    path:PathBuf,
    stream:String,
    ready:BTreeMap<String,Value>,
    dirty:bool,
    written:String,
    direct:bool,
}

fn markdown(text:&str)->bool{
    text.lines().any(|line|line.starts_with("# ")&&line.contains(['|','｜']))&&text.contains("## ")
}
pub(super) fn delta(job:&Job,chunk:&str){
    if chunk.is_empty(){return}
    if let Some(study)=job.study.lock().unwrap().as_mut(){
        study.delivery.stream.push_str(chunk);
        study.delivery.dirty=true;
    }
}

pub(super) fn answer(job:&Job,text:&str)->bool{
    let doc=markdown(text);
    if let Some(study)=job.study.lock().unwrap().as_mut(){
        let m=&mut study.delivery;
        if doc&&!job.lock().cancel{
            parse(text,&mut m.ready,true);
            m.dirty=true;
        }
        if !job.lock().cancel{m.stream.clear()}
    }
    doc
}

fn serialize(rows:&BTreeMap<String,Value>)->String{
    let mut grouped:BTreeMap<(String,String),Vec<&Value>>=BTreeMap::new();
    for row in rows.values(){
        grouped.entry((field(row,"domain"),field(row,"title"))).or_default().push(row);
    }
    let mut safe=String::new();
    for ((domain,title),mut items) in grouped{
        items.sort_by_key(|r|match r["section"].as_str(){Some("MEMORY")=>0,Some("SKILL")=>1,_=>2});
        safe.push_str(&format!("# {domain} | {title}\n"));
        for (key,label,join) in [("sources","依据"," "),("queries","可问"," | ")]{
            let parts=items.iter().flat_map(|r|r[key].as_array().into_iter().flatten().filter_map(Value::as_str)).collect::<BTreeSet<_>>();
            if !parts.is_empty(){safe.push_str(&format!("{label}：{}\n",parts.into_iter().collect::<Vec<_>>().join(join)))}
        }
        for row in items{safe.push_str(&format!("\n## {}\n{}\n",field(row,"section"),field(row,"body")))}
        safe.push('\n')
    }
    safe
}

/// A transport file contains complete chapters only. Never include the
/// discovery manifest, chat identifiers, file paths, attachments or answers.
pub(crate) fn portable(rows:&Value)->Res<String>{
    let mut selected=BTreeMap::new();
    let clean=materials::validate(rows)?;
    for mut row in clean.as_array().unwrap().iter().filter(|v|v["source"]=="AI 蒸馏"&&
        v["kind"]!="asset"&&v["stale"]!=true&&v["section"].is_string()).cloned(){
        row["sources"]=json!([]);
        selected.insert(field(&row,"key"),row);
    }
    if selected.is_empty(){return Err("没有可导出的已整理章节。".into())}
    let plain=serialize(&selected);
    let reread=read_portable(&plain)?;
    if reread.as_array().unwrap().len()!=selected.len(){return Err("部分专题标题重复或格式异常，未导出。".into())}
    Ok(plain)
}

pub(crate) fn read_portable(text:&str)->Res<Value>{
    if text.len()>12_000_000||text.contains('\0')||!markdown(text.trim_start_matches('\u{feff}')){
        return Err("请使用 LabTwin 导出的 UTF-8 成果 Markdown，最大 12 MB。".into())
    }
    let mut rows=BTreeMap::new();
    parse(text,&mut rows,true);
    if rows.is_empty(){return Err("没有识别到可用的研究章节。".into())}
    for row in rows.values_mut(){row["sources"]=json!([])}
    materials::validate(&json!(rows.into_values().collect::<Vec<_>>()))
}
impl Study{
    fn flush(&mut self,force:bool)->Res<bool>{
        let m=&mut self.delivery;
        // Never race a native editor or overwrite its files.
        if files(&self.dir)?!=self.stamp{m.direct=true}
        let mut fragment=false;
        if !m.direct&&m.dirty{
            let mut rows=m.ready.clone();
            let text=&m.stream;
            if markdown(text){
                // An incomplete last line may only be the start of a heading.
                let end=text.rfind('\n').map_or(0,|i|i+1);
                parse(&text[..end],&mut rows,false);
                let last=text.rfind("\n# ").map_or(0,|i|i+1);
                let section=&text[last..];
                let header=section.split_once("\n## ").map_or(section,|(h,_)|h);
                let tail=section.rsplit_once("\n## ").map_or("",|(_,t)|t);
                let partial=safe(&format!("{header}\n## {tail}"),256000);
                if self.data["unfinished"]!=partial{
                    self.data["unfinished"]=json!(partial);fragment=true;
                }
            }else if !rows.is_empty()&&self.data["unfinished"].is_string(){
                self.data["unfinished"]=Value::Null;fragment=true;
            }
            if !rows.is_empty(){
                let output=serialize(&rows);
                let hash=evidence::digest(output.as_bytes());
                if m.written!=hash{
                    // Validate before replacing the most recent good checkpoint.
                    materials::validate(&json!(rows.values().collect::<Vec<_>>()))?;
                    if output.len()>12_000_000{return Err("本轮草稿超过 12 MB，请精简成果。".into())}
                    workspace::replace(&self.dir,&m.path,output.as_bytes())?;
                    m.written=hash;
                }
            }
            m.dirty=false;
        }
        Ok(self.collect(force)?||fragment)
    }
}
pub(super) fn tick(job:&Job)->Res<()>{
    if let Ok(mut lock)=job.study.try_lock()&&let Some(study)=lock.as_mut()&&study.flush(false)?{
        study.save(job)?
    }
    Ok(())
}

#[derive(Default)]
struct Changes{
    work:BTreeSet<String>,
    added:usize,modified:usize,missing:usize,
}
impl Changes{
    fn scan(cfg:&Value,data:&mut Value,lib:&Library)->Self{
        let mut change=Changes::default();
        let new_request=data["revision"]==0||field(data,"guide")!=field(cfg,"instructions")||
            field(data,"query")!=field(cfg,"query");
        let resume=data["finished"]!=true&&data["revision"]!=0;
        if !data["sources"].is_object(){data["sources"]=json!({})}
        // Only a full local inventory can establish that automatic sources
        // disappeared. Omitting a chat, attachment or filter is not deletion.
        let full=field(cfg,"query").is_empty()&&lib.limited==0;
        for (id,meta) in data["sources"].as_object_mut().unwrap(){
            meta["approved"]=json!(false);
            if full&&matches!(meta["kind"].as_str(),Some("memory"|"skill"))&&
                !lib.sources.contains_key(id)&&meta["missing"]!=true{
                meta["missing"]=json!(true);change.missing+=1;
            }
        }
        for s in lib.sources.values(){
            let old=&data["sources"][&s.id];
            let added=old.is_null();
            // Reselecting a directory explicitly asks the assistant to inspect it.
            // A directory timestamp can't certify unchanged nested file contents.
            let modified=!added&&(old["missing"]==true||old["hash"]!=s.hash||s.kind=="folder");
            if added{change.added+=1}
            if modified{change.modified+=1}
            let pending=resume&&old["pending"].as_bool().unwrap_or(old["status"]!="已引用");
            // Unresolved ChatGPT references must remain eligible for an
            // explicit retry, even if other sources finished successfully.
            let needed=added||modified||new_request||pending||
                (s.origin==crate::conversations::desktop::NAME&&old["status"]!="已引用");
            if needed{change.work.insert(s.id.clone());}
            let status=if !added&&old["status"]=="已引用"{"已引用"}else{"已列出"};
            data["sources"][&s.id]=json!({"title":s.title,"hash":s.hash,"origin":s.origin,
                "kind":s.kind,"approved":true,"status":status,"pending":needed});
        }
        change
    }
    fn description(&self)->String{
        format!("新增 {} 份，变化 {} 份，本次未找到 {} 份",self.added,self.modified,self.missing)
    }
}

fn topic_hashes(data:&Value)->Value{
    let mut hashes=json!({});
    for row in data["topics"].as_array().into_iter().flatten(){
        hashes[field(row,"key")]=row["hash"].clone();
    }
    hashes
}
fn usable(data:&Value)->bool{
    data["topics"].as_array().is_some_and(|rows|
        rows.iter().any(|x|x["stale"]!=true&&matches!(x["section"].as_str(),Some("MEMORY"|"SKILL"))))
}

fn study_prompt(cfg:&Value,data:&Value,changes:&Changes,list:&str,output:&str)->Res<String>{
    let brief=crate::assets::GUIDES.iter().find(|(k,_)|*k=="expert.md").ok_or("缺少蒸馏说明。")?;
    let mut prompt=format!("{}\n本轮成果文件为 {output}。\n",String::from_utf8_lossy(brief.1));
    if data["revision"]!=0{
        prompt.push_str(&format!("已有草稿。本轮{}。先查看已有的 Twin*.md，按同一项目、模块和章节名称补齐未完成的内容，或给出受影响章节更新后的完整版本。新文件中的同名章节覆盖旧章，其余章节原样保留。不要改写旧文件或重复输出无关章节，不用重读未列出的原件。已核对的问答仅作证据：{}\n",changes.description(),data["questions"]));
        if let Some(text)=data["unfinished"].as_str().filter(|s|!s.trim().is_empty()){
            prompt.push_str(&format!("上次中断的半章，以下仅作未核实的草稿。重新写全该章。\n<unfinished>\n{text}\n</unfinished>\n"));
        }
    }
    for (key,label) in [("instructions","本人要求"),("query","本轮只整理的关键词")]{
        let text=field(cfg,key);
        if !text.is_empty(){prompt.push_str(&format!("{label}：{text}\n"))}
    }
    if cfg["unattended"]==true{prompt.push_str("本次无人值守，不要提问。资料不足时明确标明缺失，不要推断。\n")}
    if cfg["chats"]==true{
        prompt.push_str("只查阅本次勾选且列在本轮清单里的会话。逐个判断其独立研究价值，不能因数量少而遗漏。禁止查找其他对话、打开整个聊天导出或照抄记录。JSONL 只参考本人发言和助手公开答复，注意最初的输入、否定与修订，跳过系统提示、工具事件、内部推理、子代理和私人事项。临时 Markdown 也只作为证据。没有实际采用的对话不必引用。\n")
    }else{prompt.push_str("本次没有授权聊天记录，不读取历史会话。\n")}
    prompt.push_str(list);
    Ok(prompt)
}

pub(super) fn run(job:&Session)->Res<()>{
    let cfg=&job.cfg;
    let base=knowledge::folder(cfg)?;
    let dir=workspace::child(&base,"Drafts")?;
    knowledge::create(&dir)?;
    let _lease=knowledge::lock(&base)?;
    let mut data=knowledge::load(&dir)?;
    if cfg["revision"]!=data["revision"]{return Err("草稿已变化，请重新打开。".into())}
    if data["revision"]!=0&&data["framework"]!=5{return Err("请先归档旧版草稿，再用本机助手整理。".into())}
    job.lock().push("step","正在核对本机个人资料位置。");
    let mut library=Library::discover(cfg)?;
    let fresh=data["revision"]==0;
    if library.sources.is_empty()&&(fresh||!field(cfg,"query").is_empty()){return Err(EMPTY.into())}
    for s in library.sources.values_mut(){
        if s.kind=="file"{s.hash=evidence::digest(&evidence::read_file(&s.path)?)}
    }
    let before=files(&dir)?;
    if !fresh&&before.is_empty()&&usable(&data){
        return Err("原有 Twin 草稿文件未找到，请恢复文件或在资料窗口归档并重新整理。".into())
    }
    let resume=!fresh&&data["finished"]!=true;
    if !resume||!data["before"].is_object(){data["before"]=topic_hashes(&data)}
    let changes=Changes::scan(cfg,&mut data,&library);
    if !data["questions"].is_array(){data["questions"]=json!([])}
    data["framework"]=json!(5);
    data["scope"]=cfg["scope"].clone();data["query"]=cfg["query"].clone();
    data["guide"]=cfg["instructions"].clone();data["chats"]=cfg["chats"].clone();
    data["changes"]=json!({"added":changes.added,"modified":changes.modified,"missing":changes.missing});
    data["finished"]=json!(false);data["reviewing"]=json!(false);
    evidence::keep_paths(&field(cfg,"id"),&library)?;
    let manifest=library.manifest_for(Some(&changes.work));
    let list=if manifest.len()>48_000||dir.join("SOURCES.md").exists(){
        let p=workspace::child(&dir,"SOURCES.md")?;
        workspace::replace(&dir,&p,manifest.as_bytes())?;
        "本轮资料位置清单在当前目录 SOURCES.md，可直接搜索，内含分组目录和文件名。"
    }else{&manifest};
    let output=if before.is_empty(){"Twin.md".to_owned()}else{format!("Twin-{}.md",stamp())};
    let delivery=Manuscript{path:workspace::child(&dir,&output)?,..Default::default()};
    let mut study=Study{dir:dir.clone(),data,stamp:before.clone(),last_event:0,delivery,hints:hints(&library)};
    let note=if fresh{format!("已列出 {} 份个人资料，交给本机助手直接查阅。",library.sources.len())}
        else{format!("{}。本轮需查阅 {} 份。",changes.description(),changes.work.len())};
    job.lock().push("step",&note);
    let desktop=library.sources.values().filter(|s|changes.work.contains(&s.id)).filter_map(|s|s.desktop_ref()).collect::<Vec<_>>();
    if !desktop.is_empty(){
        job.lock().push("step",&format!("已将 {} 条 ChatGPT 对话的标题与编号列入清单，正文由助手按需查阅。",desktop.len()));
        // The default standalone CLI does not inherit the desktop's history
        // tools. A desktop-only update belongs directly in that client.
        if desktop.len()==changes.work.len()&&cfg["kind"]=="codex"&&field(cfg,"custom").is_empty()
            &&cfg["unattended"]!=true&&field(&study.data,"unfinished").is_empty(){
            job.lock().ready()?;
            crate::conversations::desktop::handoff(&desktop,cfg)?;
            let mut s=job.lock();
            s.completed=Some(false);
            s.ui["desktopSent"]=json!(true);
            s.ui["summary"]=json!(format!("本轮只需整理 {} 条 ChatGPT 对话。请在桌面 Codex 里发送预填请求，完成后点「查看本机成果」。",desktop.len()));
            return Ok(())
        }
    }
    if changes.work.is_empty()&&!fresh&&!resume{
        study.collect(true)?;
        let summary=if changes.missing>0{format!("{}。已保留原稿并标记缺失来源，请核对后再选。",changes.description())}
            else{"本轮资料没有变化，直接使用已保存的草稿。".into()};
        study.data["finished"]=json!(true);
        study.data["feedback"]=json!(summary);study.data["updatedKeys"]=json!([]);
        study.save(job)?;
        if cfg["id"]==knowledge::LOCAL&&usable(&study.data){knowledge::export_local(&study.data)?;}
        let mut st=job.lock();st.ui["summary"]=json!(summary);st.completed=Some(true);
        return Ok(())
    }
    if changes.work.is_empty()&&field(&study.data,"unfinished").is_empty()&&!usable(&study.data){
        return Err("没有可续办的原件。若上次使用了对话或补充文件，请重新勾选。".into())
    }
    let initial=study_prompt(cfg,&study.data,&changes,list,&output)?;
    study.save(job)?;
    *job.study.lock().unwrap()=Some(study);
    job.lock().ready()?;
    let result=session::run(job,&dir,&initial);
    let mut study=job.study.lock().unwrap().take().ok_or("没有蒸馏记录。")?;
    let parsed=study.flush(true);
    let mut st=job.lock();
    let cancelled=st.cancel;
    let substantive=desktop.is_empty()||topic_hashes(&study.data)!=study.data["before"];
    if !cancelled{
        let remaining=desktop.into_iter().filter(|v|study.data["sources"][field(v,"source")]["status"]!="已引用").collect::<Vec<_>>();
        if !remaining.is_empty(){
            st.ui["desktopPending"]=json!(remaining.len());
            st.desktop_pending=remaining;
        }
    }
    let ok=parsed.is_ok()&&result.is_ok()&&!cancelled&&usable(&study.data)&&substantive&&
        (before!=study.stamp||resume&&changes.work.is_empty()&&field(&study.data,"unfinished").is_empty());
    st.completed=Some(ok);
    let updated=study.data["topics"].as_array().into_iter().flatten().filter(|x|
        x["stale"]!=true&&study.data["before"][field(x,"key")]!=x["hash"]).map(|x|x["key"].clone()).collect::<Vec<_>>();
    let chapters=study.data["topics"].as_array().map_or(0,Vec::len);
    if ok{
        let mut summary=if fresh{format!("已整理 {chapters} 章")}else{format!("本轮新增或修订 {} 章，共 {chapters} 章",updated.len())};
        let missing=study.data["sources"].as_object().unwrap().values().filter(|x|x["approved"]==true&&x["kind"]=="chat"&&x["status"]!="已引用").count();
        if missing>0{summary.push_str(&format!("，有 {missing} 条所选对话未被引用"))}
        summary.push_str("。选择后才会发布。");
        st.ui["summary"]=json!(summary);
        st.ui["notice"]=st.ui["summary"].clone();
        study.data["unfinished"]=Value::Null;
    }
    study.data["updatedKeys"]=json!(updated);
    study.data["finished"]=json!(ok);
    study.data["report"]=json!(safe(&field(&st.ui,"lastText"),12000));
    study.data["feedback"]=json!(safe(&field(&st.ui,"summary"),1200));
    drop(st);
    let unfinished=field(&study.data,"unfinished");
    for (id,meta) in study.data["sources"].as_object_mut().unwrap(){
        if meta["approved"]==true&&meta["pending"]==true&&(ok||meta["status"]=="已引用"&&!unfinished.contains(id.as_str())&&fresh){
            meta["pending"]=json!(false)
        }
    }
    study.save(job)?;
    parsed?;
    if cancelled{return Ok(())}
    result?;
    if ok&&cfg["id"]==knowledge::LOCAL{
        knowledge::export_local(&study.data)?;
    }
    if !ok&&!job.lock().desktop_pending.is_empty(){return Err("所选 ChatGPT 对话没有生成可用章节。可直接交给桌面 Codex 整理。".into())}
    if !ok{return Err("助手没有交回可用的新专题。已保留草稿，详情可查看助手答复。".into())}
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn direct_notes_group_without_mcp(){
        let mut rows=BTreeMap::new();
        parse("# 低温 | 标定\n依据：s1234567890abcdef\n可问：校准顺序？\n## MEMORY\n先减偏置，不能先除增益。\n## SKILL\n重复采样 32 次，检查残差。",&mut rows,true);
        assert_eq!(rows.len(),2);
        for r in rows.values(){assert_eq!(r["domain"],"低温");assert_eq!(r["sources"][0],"s1234567890abcdef");assert_eq!(r["queries"][0],"校准顺序？")}
    }
}
