//! Portable, reviewable expert notebooks. Only the owner can publish a draft.
use crate::{materials,workspace};
use serde_json::{Value,json};
use sha2::{Sha256,Digest};
use std::{fs,path::{Path,PathBuf}};
type Res<T>=Result<T,String>;
fn hash(text:&str)->String{format!("{:x}",Sha256::digest(text.as_bytes()))}
const IO:&str=concat!("请检查",crate::os::beside!(),"的 Knowledge 文件夹能否写入，以及可用空间。");
pub const LOCAL:&str="library";
pub fn folder(a:&Value)->Res<PathBuf>{
    let id=a["id"].as_str().ok_or("缺少机器人编号。")?;
    workspace::path_for(id)?;
    workspace::child(&crate::os::own().ok_or(IO)?,&format!("Knowledge/{id}"))
}
pub fn create(root:&Path)->Res<()>{
    fs::create_dir_all(root).map_err(|_|IO)?;
    workspace::check_link(root)
}
// Windows cannot rename a folder while a checkpoint file in it is open.
// Keep the common lease in its stable parent, including during archiving.
pub fn lock(root:&Path)->Res<fs::File>{
    let file=fs::OpenOptions::new().create(true).truncate(false).read(true).write(true)
        .open(workspace::child(root,".lock")?).map_err(|_|IO)?;
    file.try_lock().map_err(|_|"另一窗口正在整理这份知识。")?;
    Ok(file)
}
pub fn load(root:&Path)->Res<Value>{
    let file=workspace::child(root,"progress.json")?;
    if !file.exists(){return Ok(json!({"revision":0,"done":{},"topics":[],"guide":"","feedback":""}))}
    if fs::metadata(&file).map_err(|_|IO)?.len()>20_000_000{return Err("蒸馏断点过大。".into())}
    let mut value:Value=serde_json::from_slice(&fs::read(file).map_err(|_|IO)?).map_err(|_|"蒸馏断点损坏，请先保留原文件。")?;
    if !value["done"].is_object()||!value["revision"].is_u64(){return Err("蒸馏断点格式无效。".into())}
    value["topics"]=materials::validate(&value["topics"])?;
    // Before 2.0 the program itself picked the sources by these words. Now the assistant reads them with the rest of the request.
    if let Some(words)=value["query"].take().as_str(){
        if !words.is_empty(){value["guide"]=json!(format!("只整理：{words}\n{}",value["guide"].as_str().unwrap_or("")).trim_end())}
        value["older"]=json!(true); // See study.rs, take_over.
    }
    Ok(value)
}
fn category(title:&str)->String{
    let clean:String=title.chars().take(35).map(|c|if c.is_alphanumeric()||" -_（）".contains(c){c}else{'_'}).collect();
    format!("{}-{}",clean.trim(),&hash(title)[..8])
}
fn chapter_path(root:&Path,x:&Value)->Res<PathBuf>{
    let title=x["title"].as_str().ok_or("缺少标题。")?;
    let section=x["section"].as_str().unwrap_or(if x["kind"]=="skill"{"SKILL"}else{"MEMORY"});
    let dir=if matches!(section,"OVERVIEW"|"SOUL"){root.to_path_buf()}
        else if let Some(domain)=x["domain"].as_str().filter(|s|!s.is_empty()){
            workspace::child(root,&format!("{}/{}",category(domain),category(title)))?
        }else{workspace::child(root,&category(title))?};
    workspace::child(&dir,&format!("{section}.md"))
}

fn chapter_label(section:&str)->&str{
    match section{
        "OVERVIEW"=>"研究地图","SOUL"=>"工作习惯","MEMORY"=>"背景","SKILL"=>"方法","CASES"=>"案例",
        "CONVENTIONS"=>"约定","THEORY"=>"推导","TROUBLESHOOTING"=>"排障","REFERENCES"=>"依据",_=>"正文"
    }
}
fn index(root:&Path,rows:&Value,data:&Value)->Res<()>{
    use std::collections::BTreeMap;
    if !rows.as_array().is_some_and(|r|!r.is_empty()){return Ok(())}
    let clean=|s:&str|s.replace(['\n','\r','|','[',']','<','>']," ");
    let mut groups=BTreeMap::<String,BTreeMap<String,(Vec<String>,Vec<String>)>>::new();
    let mut top=vec![];
    let mut n=0;
    for row in rows.as_array().into_iter().flatten(){
        if row["kind"]=="asset"||row["stale"]==true{continue}
        let section=row["section"].as_str().unwrap_or("");
        let path=chapter_path(root,row)?;
        let rel=path.strip_prefix(root).map_err(|_|IO)?.to_string_lossy().replace('\\',"/").replace(' ',"%20");
        let link=format!("[{}]({rel})",chapter_label(section));
        if matches!(section,"OVERVIEW"|"SOUL"){top.push(link);continue}
        let domain=clean(row["domain"].as_str().unwrap_or("通用"));
        let title=clean(row["title"].as_str().unwrap_or("未命名"));
        let item=groups.entry(domain).or_default().entry(title).or_default();
        item.0.push(link);
        for q in row["queries"].as_array().into_iter().flatten().filter_map(Value::as_str){
            let q=clean(q);
            if !item.1.contains(&q){item.1.push(q)}
        }
        n+=1;
    }
    if data["reviewing"]==true{top.push("[问答核对](CHECKS.md)".into())}
    if data["sources"].is_object(){top.push("[证据目录](SOURCES.md)".into())}
    let status=if data["finished"]==true{"已整理，待本人选用"}else{"整理中，可从断点继续"};
    let chapters=n+rows.as_array().into_iter().flatten().filter(|x|x["stale"]!=true&&matches!(x["section"].as_str(),Some("OVERVIEW"|"SOUL"))).count();
    let checked=data["stats"]["review"]["checked"].as_u64().unwrap_or(0);
    let mut page=format!("# 个人研究资料索引\n\n{status}　·　{} 个方向　·　共 {chapters} 章　·　已核对 {checked} 个专题\n\n{}\n\n",groups.len(),top.join("　"));
    for (domain,topics) in groups{
        page.push_str(&format!("## {domain}\n\n| 专题 | 可以问 | 查阅 |\n| --- | --- | --- |\n"));
        for (title,(links,queries)) in topics{
            let question=queries.into_iter().take(2).collect::<Vec<_>>().join("　");
            page.push_str(&format!("| {title} | {question} | {} |\n",links.join(" · ")));
        }
        page.push('\n')
    }
    let path=workspace::child(root,"INDEX.md")?;
    if fs::read(&path).is_ok_and(|x|x==page.as_bytes()){return Ok(())}
    workspace::replace(root,&path,page.as_bytes())
}

fn export(root:&Path,topics:&Value)->Res<()>{
    for x in topics.as_array().ok_or("主题格式无效。")?{
        if x["kind"]=="asset"{continue}
        let title=x["title"].as_str().ok_or("缺少标题。")?;
        let section=x["section"].as_str().unwrap_or(if x["kind"]=="skill"{"SKILL"}else{"MEMORY"});
        let path=chapter_path(root,x)?;
        let dir=path.parent().ok_or(IO)?.to_owned();
        create(&dir)?;
        let refs=x["sources"].as_array().into_iter().flatten().filter_map(|s|s.as_str()).collect::<Vec<_>>();
        let mut body=format!("# {}\n\n{}\n",title,x["body"].as_str().unwrap_or(""));
        if !refs.is_empty(){body.push_str(&format!("\n依据编号  {}\n",refs.join("、")))}
        if path.exists()&&fs::read(&path).map_err(|_|IO)?==body.as_bytes(){continue}
        // Retain a manually edited file and each previous export.
        if path.exists(){
            let past=fs::read(&path).map_err(|_|IO)?;
            let name=format!(".{}.{}.md",section,&hash(&String::from_utf8_lossy(&past))[..16]);
            let versions=workspace::child(root,"Versions")?;
            create(&versions)?;
            let previous=workspace::child(&versions,&name)?;
            if !previous.exists(){workspace::replace(&dir,&previous,&past)?}
        }
        workspace::replace(&dir,&path,body.as_bytes())?;
    }
    Ok(())
}
// Render grounded answers at the review boundary. No raw excerpt, unselected
// chapter or hidden answer is sent to the runtime. The body that the owner can
// read and edit is exactly the one that the publication action will receive.
fn review_copy(value:&Value)->Value{
    let mut rows=value["topics"].clone();
    let Some(list)=rows.as_array_mut()else{return rows};
    for proof in value["checks"].as_object().into_iter().flatten().map(|(_,v)|v){
        let mut candidates=list.iter_mut().filter(|x|x["stale"]!=true&&x["title"]==proof["topic"]&&
            x["domain"]==proof["domain"]&&!matches!(x["section"].as_str(),None|Some("SOUL"|"OVERVIEW"|"REFERENCES")))
            .collect::<Vec<_>>();
        candidates.sort_by_key(|r|match r["section"].as_str(){Some("SKILL")=>0,Some("CASES")=>1,_=>2});
        for record in proof["items"].as_object().into_iter().flatten().map(|(_,v)|v){
            let Some(target)=candidates.iter_mut().find(|x|x["sources"].as_array().is_some_and(|v|
                v.iter().any(|id|id==&record["source"])))else{continue};
            let questions=record["queries"].as_array().into_iter().flatten().filter_map(Value::as_str).take(4).collect::<Vec<_>>();
            if questions.is_empty(){continue}
            let old=target["body"].as_str().unwrap_or("");
            let reply=record["answer"].as_str().unwrap_or("");
            let caveat=record["boundary"].as_str().unwrap_or("");
            let version=record["version_scope"].as_str().unwrap_or("");
            let scope=if version.is_empty()||old.contains(version){String::new()}else{format!("\n\n**版本归属**　{version}")};
            let updated=format!("{}\n\n### {}\n\n{}{}\n\n**适用边界**　{}",old,questions[0],reply,scope,caveat);
            if updated.len()<=256000{
                target["hash"]=json!(hash(&updated));
                target["body"]=json!(updated);
            }
            let mut aliases=target["queries"].as_array().cloned().unwrap_or_default();
            aliases.insert(0,json!(questions[0]));
            for q in &questions[1..]{if !aliases.iter().any(|x|x==q){aliases.push(json!(q))}}
            aliases.truncate(4);
            target["queries"]=json!(aliases);
        }
    }
    rows
}
pub fn checkpoint(dir:&Path,value:&Value)->Res<()>{
    let bytes=value.to_string();
    if bytes.len()>20_000_000{return Err("蒸馏记录过大，请缩小资料范围。".into())}
    workspace::replace(dir,&workspace::child(dir,"progress.json")?,bytes.as_bytes())?;
    // The native client already wrote the final Markdown. The JSON snapshot
    // is only for reopening the picker and continuing an interrupted session.
    if value["framework"]==5{return Ok(())}
    if let Some(sources)=value["sources"].as_object(){
        let mut text=String::from("# 证据目录\n\n只记录来源和阅读范围。未读、缺失和跳过的材料不作结论依据。\n\n");
        let mut used=std::collections::BTreeMap::<String,std::collections::BTreeSet<String>>::new();
        for item in value["topics"].as_array().into_iter().flatten().filter(|t|t["stale"]!=true&&!matches!(t["section"].as_str(),Some("OVERVIEW"|"REFERENCES"))){
            for id in item["sources"].as_array().into_iter().flatten().filter_map(Value::as_str){
                used.entry(id.to_owned()).or_default().insert(item["title"].as_str().unwrap_or("").to_owned());
            }
        }
        for (key,v) in sources{
            let title=v["title"].as_str().unwrap_or("").replace(['\r','\n']," ");
            let state=v["status"].as_str().unwrap_or("待查阅");
            let range=if let Some(m)=v["characters"].as_u64(){
                let spans=v["ranges"].as_array().into_iter().flatten().map(|r|format!("{}–{}",r[0].as_u64().unwrap_or(0)+1,r[1])).collect::<Vec<_>>();
                format!(" · 共 {m} 字，已读 {}",spans.join("、"))
            }else{String::new()};
            let reason=v["reason"].as_str().unwrap_or("");
            let route=&value["routes"][key];
            let destination=if v["approved"]!=true{"不在当前范围".to_owned()}
                else if let Some(titles)=used.get(key){format!("正文引用 · {}",titles.iter().cloned().collect::<Vec<_>>().join("、"))}
                else if v["index"]==true{"导航索引".into()}
                else if v["provenance"]=="插件说明"{"通用工具说明".into()}
                else if route["digest"]==v["hash"]&&route["why"].is_string(){
                    let label=match route["use"].as_str(){
                        Some("merged")=>"归并",Some("superseded")=>"已被修订",Some("duplicate")=>"重复",
                        Some("private")=>"不共享",Some("outside")=>"范围外",Some("tool")=>"通用工具",_=>"待补证据"};
                    let topic=route["topic"].as_str().and_then(|k|value["checks"][k]["topic"].as_str()).unwrap_or("");
                    format!("{label} {topic} · {}",route["why"].as_str().unwrap_or(""))
                }else{"待归类".into()};
            text.push_str(&format!("- {key} · {title} · {state}{range} {reason} · {destination}\n"));
        }
        for (i,q) in value["questions"].as_array().into_iter().flatten().enumerate(){
            let question=q["question"].as_str().unwrap_or("");
            let answer=q["answer"].as_str().unwrap_or("尚未回答");
            text.push_str(&format!("- Q{} · {question} · {answer}\n",i+1))
        }
        workspace::replace(dir,&workspace::child(dir,"SOURCES.md")?,text.as_bytes())?;
    }
    if value["reviewing"]==true{
        let mut report=String::from("# 专题校对记录\n\n以下是草稿核对结果。问题从已选资料生成，没有发给成员或以本人名义作答。\n");
        if let Some(checks)=value["checks"].as_object(){
            for group in checks.values(){
                for proof in group["items"].as_object().into_iter().flatten().map(|(_,value)|value){
                let line=|k:&str|proof[k].as_str().unwrap_or("");
                let questions=proof["queries"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(" · ");
                let id=line("source");
                let source=value["sources"][id]["title"].as_str().unwrap_or(id);
                report.push_str(&format!("\n## {} · {}\n\n{}\n\n{}\n\n**边界**　{}\n\n核对来源　{}，第 {}–{} 字\n",group["domain"].as_str().unwrap_or(""),group["topic"].as_str().unwrap_or(""),questions,line("answer"),line("boundary"),source,proof["span"][0].as_u64().unwrap_or(0)+1,proof["span"][1]));
                if !line("version_scope").is_empty(){report.push_str(&format!("\n**版本归属**　{}\n",line("version_scope")))}
                }
            }
        }
        workspace::replace(dir,&workspace::child(dir,"CHECKS.md")?,report.as_bytes())?;
    }
    let visible=review_copy(value);
    export(dir,&visible).and_then(|_|index(dir,&visible,value)).map_err(|_|"断点已保留，Markdown 写入失败，请检查权限后重开。".to_owned())
}

fn has_draft(id:&str)->bool{
    folder(&json!({"id":id})).and_then(|p|workspace::child(&p,"Drafts/progress.json")).is_ok_and(|p|p.is_file())
}

// Fork only the notebook. No .env, approvals, published profile, sessions,
// memberships or robot runtime are inherited from the source.
fn copy_draft(source:&str,target:&str)->Res<()>{
    if source==target||!has_draft(source){return Ok(())}
    let src=folder(&json!({"id":source}))?;
    let dst=folder(&json!({"id":target}))?;
    create(&dst)?;
    let _guard=lock(&dst)?;
    if has_draft(target){return Ok(())}
    let state=load(&workspace::child(&src,"Drafts")?)?;
    let dir=workspace::child(&dst,"Drafts")?;
    create(&dir)?;
    if state["framework"]==5{
        let from=workspace::child(&src,"Drafts")?;
        for e in fs::read_dir(&from).map_err(|_|IO)?.flatten(){
            let name=e.file_name().to_string_lossy().into_owned();
            let lower=name.to_lowercase();
            if lower=="twin.md"||lower.starts_with("twin-")&&lower.ends_with(".md"){
                let file=workspace::child(&from,&name)?;
                let info=file.metadata().map_err(|_|IO)?;
                if info.is_file()&&info.len()<=12_000_000{
                    let copy=workspace::child(&dir,&name)?;
                    workspace::replace(&dir,&copy,&fs::read(file).map_err(|_|IO)?)?;
                    // The order of the files decides which text of a chapter is current.
                    info.modified().and_then(|time|fs::File::options().write(true).open(&copy)?.set_modified(time)).map_err(|_|IO)?;
                }
            }
        }
    }
    let from=workspace::child(&crate::data()?,&format!("study/{source}/sources.json"))?;
    if from.is_file(){
        let cache=crate::evidence::cache(target)?;
        workspace::replace(&cache,&workspace::child(&cache,"sources.json")?,&fs::read(from).map_err(|_|IO)?)?;
    }
    checkpoint(&dir,&state)
}

// Publishing a later text of a chapter the owner had edited is his decision for that text.
fn settle(dir:&Path,published:&Value)->Res<bool>{
    let mut data=load(dir)?;
    let topics=data["topics"].clone();
    let hash=|rows:&Value,key:&str|rows.as_array().into_iter().flatten().find(|r|r["key"]==key).map(|r|r["hash"].clone());
    let Some(open)=data.get_mut("revised").and_then(Value::as_object_mut)else{return Ok(false)};
    let n=open.len();
    open.retain(|key,_|hash(published,key).is_none_or(|h|hash(&topics,key)!=Some(h)));
    let settled=open.len()<n;
    if settled{checkpoint(dir,&data)?}
    Ok(settled)
}

fn local_root()->Res<PathBuf>{
    workspace::child(&crate::os::own().ok_or(IO)?,"Knowledge")
}

// Before the first independent study, offer the most recent usable notebook.
// Looking at another robot must neither switch notebooks nor copy anything.
fn local_source()->Res<String>{
    let root=local_root()?;
    if !root.exists()||workspace::child(&root,"library/Drafts")?.exists(){return Ok(LOCAL.into())}
    let mut candidates=vec![];
    for entry in fs::read_dir(&root).map_err(|_|IO)?.flatten(){
        let name=entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("bot-")||!has_draft(&name){continue}
        let dir=workspace::child(&entry.path(),"Drafts")?;
        let time=dir.join("progress.json").metadata().ok().and_then(|m|m.modified().ok());
        candidates.push((time,name,dir));
    }
    candidates.sort();
    for (_,name,dir) in candidates.into_iter().rev(){
        if let Ok(data)=load(&dir)&&data["framework"]==5&&data["topics"].as_array().is_some_and(|t|!t.is_empty()){
            return Ok(name)
        }
    }
    Ok(LOCAL.into())
}

pub fn prepare_local()->Res<()>{
    copy_draft(&local_source()?,LOCAL)
}

fn read_transfer(path:&Path)->Res<Value>{
    // The discovery filter intentionally excludes dist/ and Knowledge/ as
    // model inputs. These specific local exports go only to the picker.
    use std::io::Read;
    workspace::check_link(path)?;
    let info=fs::symlink_metadata(path).map_err(|_|IO)?;
    if !info.is_file()||path.extension().is_none_or(|v|!v.eq_ignore_ascii_case("md"))||
        info.len()>12_000_000{return Err("请选择 12 MB 以内的成果 Markdown。".into())}
    let mut bytes=vec![];
    fs::File::open(path).and_then(|f|f.take(12_000_001).read_to_end(&mut bytes)).map_err(|_|IO)?;
    crate::jobs::study::read_portable(std::str::from_utf8(&bytes).map_err(|_|"请使用 UTF-8 成果文件。")?)
}

/// One ready-to-copy file per notebook, independent of an instance's publication.
pub fn export_local(data:&Value)->Res<()>{
    let text=crate::jobs::study::portable(data)?;
    let dest=folder(&json!({"id":LOCAL}))?;
    create(&dest)?;
    workspace::replace(&dest,&workspace::child(&dest,"Twin.md")?,text.as_bytes())
}

fn available(data:&mut Value)->Res<()>{
    let root=local_root()?;
    let mut files=vec![];
    let mut folders=vec![root.clone(),root.parent().ok_or(IO)?.to_owned(),workspace::child(&root,"Drafts")?];
    if !has_draft(LOCAL){folders.push(workspace::child(&root,"library/Drafts")?);}
    for folder in &folders{
        if !folder.exists(){continue}
        for e in fs::read_dir(folder).map_err(|_|IO)?.flatten(){
            let name=e.file_name().to_string_lossy().to_ascii_lowercase();
            if name.starts_with("twin")&&name.ends_with(".md"){
                files.push((e.metadata().ok().and_then(|m|m.modified().ok()),e.path()))
            }
        }
    }
    if files.is_empty(){return Ok(())}
    files.sort();
    let mut skipped=0;
    let mut slots=std::collections::BTreeMap::new();
    // Distillation on this machine owns its own chapters. A foreign file can
    // supply additional chapters, but it may never silently replace local work.
    for row in data["topics"].as_array().into_iter().flatten(){
        slots.insert(row["key"].as_str().unwrap_or("").to_owned(),row.clone());
    }
    let own:std::collections::BTreeSet<_>=slots.keys().cloned().collect();
    let mut conflicts=std::collections::BTreeSet::new();
    for (_,path) in files{
        let Ok(rows)=read_transfer(&path)else{skipped+=1;continue};
        for row in rows.as_array().into_iter().flatten(){
            let key=row["key"].as_str().unwrap_or("").to_owned();
            if own.contains(&key){
                if slots[&key]["hash"]!=row["hash"]{conflicts.insert(key);}
                continue
            }
            let mut row=row.clone();
            row["transfer"]=json!(true);
            slots.insert(key,row);
        }
    }
    data["transfer"]=json!({"imported":slots.len()-own.len(),"skipped":skipped,"conflicts":conflicts.len()});
    data["topics"]=json!(slots.into_values().collect::<Vec<_>>());
    Ok(())
}

pub fn handle(op:&str,a:&Value)->Res<Value>{
    if a["library"]==true{
        if op=="knowledgeOpen"{
            let mut data=handle(op,&json!({"id":local_source()?,"preview":true}))?;
            available(&mut data)?;
            return Ok(data)
        }
        if op=="knowledgeClear"||op=="knowledgePin"||op=="knowledgeEdit"{prepare_local()?}
        let base=folder(&json!({"id":LOCAL}))?;
        if op=="knowledgeEdit"{
            let dir=workspace::child(&base,"Drafts")?;
            let export={
                let _guard=lock(&base)?;
                crate::jobs::study::edit(&dir,a)?;
                load(&dir).and_then(|data|export_local(&data))
            };
            let mut data=handle("knowledgeOpen",&json!({"library":true}))?;
            if let Err(issue)=export{data["exportIssue"]=json!(issue)}
            return Ok(data)
        }
        if op=="knowledgePin"{
            let _guard=lock(&base)?;
            return crate::evidence::pin(a,&load(&workspace::child(&base,"Drafts")?)?)
        }
        if op=="knowledgeClear"{
            let mut data=handle(op,&json!({"id":LOCAL,"revision":a["revision"]}))?;
            create(&workspace::child(&base,"Drafts")?)?;
            available(&mut data)?;return Ok(data)
        }
        if op=="knowledgeFolder"{
            let source=local_source()?;
            if source==LOCAL&&!has_draft(LOCAL){
                let root=local_root()?;create(&root)?;
                return crate::open(&root.to_string_lossy())
            }
            if source==LOCAL{return handle(op,&json!({"id":LOCAL}))}
            let dir=workspace::child(&folder(&json!({"id":source}))?,"Drafts")?;
            return crate::open(&dir.to_string_lossy())
        }
    }
    let base=folder(a)?;
    let dir=workspace::child(&base,"Drafts")?;
    if op=="knowledgeFolder"{
        create(&base)?;
        return crate::open(&base.to_string_lossy())
    }
    if op=="knowledgePublished"{
        // Export only committed material from the actual instance.
        let selected=workspace::handle("materials",a)?;
        let ai=json!(selected.as_array().into_iter().flatten().filter(|x|x["source"]=="AI 蒸馏").collect::<Vec<_>>());
        if ai.as_array().is_some_and(|v|!v.is_empty()){
            let version=workspace::indicators(a["id"].as_str().unwrap())?["knowledgeVersion"].as_u64().ok_or(IO)?;
            let published=workspace::child(&base,&format!("Published/v{version}"))?;
            create(&published)?;
            export(&published,&ai)?;
            let files=workspace::child(&published,"references")?;
            create(&files)?;
            crate::evidence::copy_assets(&files,a["id"].as_str().unwrap(),&ai)?;
            let own=folder(&json!({"id":LOCAL}))?;
            let drafts=workspace::child(&own,"Drafts")?;
            if drafts.is_dir()&&let Ok(_guard)=lock(&own)&&settle(&drafts,&ai)?{export_local(&load(&drafts)?)?}
        }
        return Ok(json!({}))
    }
    if op=="knowledgeOpen"&&a["preview"]==true{
        let source=a["id"].as_str().ok_or(IO)?;
        let mut data=load(&dir)?;
        if data["revision"]!=0&&!data["sources"].is_object(){
            return Ok(json!({"revision":data["revision"],"unstructured":true,"topics":[],"guide":"","feedback":""}))
        }
        if data["revision"]!=0{data["paths"]=crate::evidence::saved_paths(source)?["paths"].clone()}
        data["topics"]=materials::validate(&review_copy(&data))?;
        return Ok(data)
    }
    if op=="knowledgeOpen"&&!dir.exists(){return load(&dir)}
    create(&dir)?;
    if op=="knowledgePin"{
        let _lock=lock(&base)?;
        return crate::evidence::pin(a,&load(&dir)?)
    }
    if op=="knowledgeOpen"{
        let _lock=lock(&base)?;
        let mut saved=load(&dir)?;
        // An unreferenced summary cannot act as an expert-study checkpoint.
        // Reading it to show the decision must never rewrite an old export.
        if saved["revision"]!=0&&!saved["sources"].is_object(){
            return Ok(json!({"revision":saved["revision"],"unstructured":true,"topics":[],
                "guide":"","feedback":""}))
        }
        if saved["revision"]!=0{saved["paths"]=crate::evidence::saved_paths(a["id"].as_str().unwrap())?["paths"].clone();}
        saved["topics"]=materials::validate(&review_copy(&saved))?;
        if saved["framework"]!=5{
            export(&dir,&saved["topics"])?;
            index(&dir,&saved["topics"],&saved)?;
        }
        return Ok(saved)
    }
    if op=="knowledgeClear"{
        let _lock=lock(&base)?;
        if let Some(expected)=a.get("revision")&&expected!=&load(&dir)?["revision"]{
            return Err("另一窗口更新了草稿，请重新打开再核对。".into())
        }
        let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let dest=workspace::child(&base,&format!("Archive-{stamp}"))?;
        fs::rename(&dir,&dest).map_err(|_|IO)?;
        if a["id"]==LOCAL{
            let export=workspace::child(&base,"Twin.md")?;
            if export.is_file(){fs::rename(export,workspace::child(&dest,"Portable.md")?).map_err(|_|IO)?}
        }
        return load(&dir)
    }
    Err("未知的知识操作。".into())
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn index_links_only_current_topics(){
        let dir=crate::os::temp().join(format!("study-index-{}",std::process::id()));
        create(&dir).unwrap();
        let rows=json!([{"title":"可用条目","domain":"Demo A","section":"SKILL","kind":"skill","body":"Note","queries":["怎么复测？"]},
            {"title":"过期条目","stale":true,"section":"MEMORY","body":"Old"}]);
        export(&dir,&rows).unwrap();index(&dir,&rows,&json!({"finished":true})).unwrap();
        let page=fs::read_to_string(dir.join("INDEX.md")).unwrap();
        assert!(page.contains("可用条目")&&page.contains("怎么复测？")&&!page.contains("过期条目"));
        let link=page.split("](").nth(1).unwrap().split(')').next().unwrap().replace("%20"," ");
        assert!(dir.join(link).is_file());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]fn review_examples_are_visible_and_scoped_to_their_sources(){
        let item=|name:&str,id:&str|json!({"title":name,"domain":"X","section":"MEMORY",
            "body":"summary","sources":[id],"hash":"original"});
        let state=json!({"topics":[item("Topic","sA"),item("Other","sB")],
            "checks":{"one":{"title":"unused","topic":"Topic","domain":"X","items":{
              "sA":{"source":"sA","queries":["How to compare?"],"answer":"Use equal inputs","boundary":"A missing baseline prevents the comparison."},
              "sB":{"source":"sB","queries":["Hidden"],"answer":"NOT_AUTHORIZED","boundary":"UNKNOWN"}
            }}}});
        let visible=review_copy(&state);
        assert!(visible[0]["body"].as_str().unwrap().contains("Use equal inputs"));
        assert!(visible[0]["body"].as_str().unwrap().contains("missing baseline"));
        assert_ne!(visible[0]["hash"],"original");
        assert_eq!(visible[1]["body"],"summary");
        assert!(!visible.to_string().contains("NOT_AUTHORIZED"));
        assert_eq!(state["topics"][0]["body"],"summary");
    }
    #[test]fn publishing_the_later_text_settles_an_edited_chapter(){
        let dir=crate::os::temp().join(format!("twin-settle-{}",std::process::id()));
        create(&dir).unwrap();
        let (key,old,new)=("a".repeat(64),"b".repeat(64),"c".repeat(64));
        let row=|hash:&str|json!([{"source":"AI 蒸馏","kind":"memory","title":"成像","body":"正文","key":key,"hash":hash}]);
        checkpoint(&dir,&json!({"revision":4,"done":{},"framework":5,"topics":row(&new),"revised":{&key:{"hash":old,"body":"本人的文本"}}})).unwrap();
        assert!(!settle(&dir,&row(&old)).unwrap()&&!settle(&dir,&json!([])).unwrap());
        assert_eq!(load(&dir).unwrap()["revised"][&key]["body"],"本人的文本");
        assert!(settle(&dir,&row(&new)).unwrap());
        let data=load(&dir).unwrap();
        assert_eq!((&data["revised"],&data["revision"]),(&json!({}),&json!(4)));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]fn committed_batch_survives_reopen_without_source_text(){
        let dir=crate::os::temp().join(format!("twin-data-{}",std::process::id()));
        create(&dir).unwrap();
        let mut saved=load(&dir).unwrap();
        saved["done"]["a-0"]=json!("b".repeat(64));
        saved["topics"]=json!([{"source":"AI 蒸馏","kind":"skill","title":"测量/校准","body":"核对量纲","key":"a".repeat(64),"hash":"b".repeat(64)}]);
        saved["revision"]=json!(1);checkpoint(&dir,&saved).unwrap();
        let reopened=load(&dir).unwrap();
        assert_eq!(reopened["done"],saved["done"]);
        assert_eq!(reopened["topics"][0]["body"],"核对量纲");
        let path=dir.join(format!("测量_校准-{}",&hash("测量/校准")[..8])).join("SKILL.md");
        assert!(fs::read_to_string(path).unwrap().contains("核对量纲"));
        fs::remove_dir_all(dir).unwrap();
    }
}
