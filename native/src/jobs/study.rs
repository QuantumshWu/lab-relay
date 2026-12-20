//! Four-phase expert study. All questions, including document requests,
//! share the same durable budget. The model can never approve publication.
use super::*;
mod audit;
use crate::{evidence::{self, Library, Source}, knowledge, materials, output};


const LIMIT:usize=10;
const STAGES:[&str;4]=["建立研究地图","追踪原文与计算依据","补全关键判断","整理专题与使用方法"];
const STOP:&str="本轮访谈已达 10 次。请依据已有证据继续，将其余不确定项写入草稿，不再提问。";

pub(super) struct Study{
    id:String,
    dir:PathBuf,
    data:Value,
    library:Library,
    _lease:fs::File,
    last_event:usize,
    reader_ready:Option<Res<()>>,
    priorities:std::collections::BTreeMap<String,u32>,
    opened:std::collections::BTreeMap<String,String>,
    reread:std::collections::BTreeMap<String,Vec<(usize,usize)>>,
}

fn array(v:&Value,key:&str)->Vec<Value>{v[key].as_array().cloned().unwrap_or_default()}
fn text(s:&str,n:usize)->String{materials::clean_excerpt(s,n)}
fn strings(a:&Value,k:&str)->Vec<String>{
    a[k].as_array().into_iter().flatten().filter_map(|v|v.as_str().map(String::from)).collect()
}
fn public_name(s:&str,n:usize)->String{
    text(s,n).lines().next().unwrap_or("").trim().chars().filter(|c|!c.is_control()).collect()
}
fn count(v:&Value)->usize{v["questions"].as_array().map_or(0,Vec::len)}
fn number(v:&Value,key:&str)->usize{v[key].as_u64().unwrap_or(0) as usize}
fn clean_guide(v:&Value)->String{text(&field(v,"instructions"),3800)}

fn whole_library(args:&Value)->bool{
    let term=field(args,"query").to_lowercase();
    args["scope"]=="all"||(matches!(term.trim(),""|"全部"|"所有"|"全量"|"所有资料"|"全部资料"|"全部记忆和技能"|"所有记忆和技能"|"all"|"*")
        &&array(args,"paths").is_empty()&&args["chats"]!=true)
}

fn requests_file(question:&str)->bool{
    let q=question.to_lowercase();
    ["上传","提供","发给我","发送","补充","添加","选取","选择","给出","指定","授权读取","授权我","选一个","给我","upload","attach","provide a file","select a file"].iter().any(|w|q.contains(w))
        &&["路径","文件","原件","原文","目录","资料包","附件","pdf","讲义","脚本原件","file","directory","folder","document"].iter().any(|w|q.contains(w))
}

pub(super) fn config(mut cfg:Value,args:&Value,id:&str)->Res<Value>{
    cfg["id"]=json!(id);
    cfg["study"]=json!(true);
    let all=whole_library(args);
    cfg["scope"]=json!(if all{"all"}else{"custom"});
    cfg["query"]=json!(if all{String::new()}else{public_name(&field(args,"query"),160)});
    cfg["instructions"]=json!(clean_guide(args));
    cfg["paths"]=if all{json!([])}else{json!(array(args,"paths").into_iter().take(160).collect::<Vec<_>>())};
    cfg["chats"]=json!(!all&&args["chats"]==true);
    cfg["revision"]=json!(number(args,"revision"));
    // An expert conversation uses the selected CLI's model and speed, but
    // its available tools are scoped to this study, never the deployment host.
    cfg["settings"]["access"]=json!("");
    cfg["settings"]["study"]=json!(true);
    Ok(cfg)
}

fn question_slot(data:&mut Value,q:&str,kind:&str,options:&[String],proposed:&[Value])->Res<usize>{
    let list=data["questions"].as_array_mut().ok_or("访谈断点无效。")?;
    if let Some(i)=list.iter().position(|v|v["type"]==kind&&v["question"]==q&&v["answer"].is_null()){
        return Ok(i)
    }
    let n=list.len();
    if n>=LIMIT{return Err(STOP.into())}
    list.push(json!({"question":q,"type":kind,"options":options,"files":proposed}));
    Ok(n)
}

// Only needed for binary documents, never a prerequisite for learning Markdown.
fn prepare_reader(job:&Job)->Res<()>{
    use crate::{docker,prereqs};
    stage(job,1,"正在检查离线文档解析环境。");
    if !matches!(docker::image_ready(),Ok(true)){
        let mut host=prereqs::inspect();
        if host["next"]=="docker_start"{
            stage(job,1,"正在启动 Docker Desktop 以读取选中的文档。");
            host=prereqs::perform("docker_start")?;
        }
        if host["next"]!="ready"{return Err("解析文档需要 Docker。请先完成运行环境部署，或直接选择 Markdown、TeX、脚本及文本。".into())}
        stage(job,1,"正在准备本版镜像，用于断网解析文档。");
        job.lock().ready()?;
        docker::prepare_public_image()?;
    }
    job.lock().ready()
}

// A study may jump from page 1 to page 163, then fill in the gaps.
// Record the actual half-open ranges and the first continuous unread offset.
fn record_range(meta:&mut Value,start:usize,end:usize,total:usize)->usize{
    let mut spans:Vec<[usize;2]>=serde_json::from_value(meta["ranges"].clone()).unwrap_or_default();
    let prior=number(meta,"read_to");
    if prior>0{spans.push([0,prior.min(total)])}
    spans.push([start,end]);
    spans.sort_unstable();
    let mut merged:Vec<[usize;2]>=Vec::new();
    for [l,r] in spans{
        if l>=r||r>total{continue}
        if let Some(last)=merged.last_mut()&&l<=last[1]{last[1]=last[1].max(r)}
        else{merged.push([l,r])}
    }
    let next=merged.first().filter(|p|p[0]==0).map_or(0,|p|p[1]);
    meta["read_to"]=json!(next);
    meta["ranges"]=json!(merged);
    next
}

fn stage(job:&Job,i:usize,detail:&str){
    let mut s=job.lock();
    if !s.running||s.cancel{return}
    let pos=i.min(3);
    for (j,step) in s.ui["steps"].as_array_mut().unwrap().iter_mut().enumerate(){
        step["state"]=json!(if j<pos{"done"}else if j==pos{"running"}else{"pending"});
        if j==pos{step["detail"]=json!(detail)}
    }
    s.ui["notice"]=json!(detail);s.push("step",detail)
}

impl Study{
    fn setup(job:&Job)->Res<Self>{
        let cfg=&job.cfg;
        let id=field(cfg,"id");
        let base=knowledge::folder(cfg)?;
        let dir=workspace::child(&base,"Drafts")?;
        knowledge::create(&dir)?;
        let lease=knowledge::lock(&base)?;
        let mut data=knowledge::load(&dir)?;
        if cfg["revision"]!=data["revision"]{return Err("草稿已经更新，请重新打开蒸馏窗口。".into())}
        if data["revision"]!=0&&!data["sources"].is_object(){return Err("请先在本机归档旧摘要，再开始新的研究。".into())}
        if !data["questions"].is_array(){data["questions"]=json!([])}
        if !data["sources"].is_object(){data["sources"]=json!({})}
        if !data["decisions"].is_object(){data["decisions"]=json!({})}
        if !data["remarks"].is_array(){data["remarks"]=json!([])}
        let resume_audit=data["reviewing"]==true&&(data["finished"]!=true||data["scope"]=="all")&&
            data["scope"]==cfg["scope"]&&data["query"]==cfg["query"]&&data["guide"]==cfg["instructions"];
        if !data["routes"].is_object(){data["routes"]=json!({})}
        if !data["checks"].is_object(){data["checks"]=json!({})}
        data["framework"]=json!(4);
        data["scope"]=cfg["scope"].clone();
        data["query"]=cfg["query"].clone();
        data["guide"]=cfg["instructions"].clone();
        data["chats"]=cfg["chats"].clone();
        data["finished"]=json!(false);
        let mut library=Library::discover(cfg)?;
        data["limited"]=json!(library.limited);
        if library.limited>0{job.lock().push("message",&format!("本次包含 {} 份材料。另有 {} 项超过本机读取范围，未计入已读。",library.sources.len(),library.limited))}
        let map=evidence::saved_paths(&id)?;
        // The window restores previous selections visibly. Removing a file or a
        // folder explicitly removes that permission. No hidden paths are appended.
        for (key,source) in &mut library.sources{
            if source.path.is_some()&&data["sources"][key]["approved"]==true&&
                map[key]["hash"].is_string()&&map[key]["path"].is_string()&&
                source.path.as_ref()==Some(&PathBuf::from(field(&map[key],"path"))){
                source.approved=true;
                source.digest=field(&map[key],"hash");
            }
            let old=data["sources"][key].clone();
            if data["decisions"][key]=="declined"&&!source.approved{continue}
            let mut unchanged=old["hash"]==source.digest&&!source.digest.is_empty();
            if source.path.is_some()&&source.approved{
                if let Some(p)=&source.path{
                    if let Ok(bytes)=evidence::read_file(p){
                        let h=evidence::digest(&bytes);
                        if !source.digest.is_empty()&&h!=source.digest{
                            source.approved=false;
                            library.notes.push(format!("{} 的原件已变化，需重新授权。",source.title));
                        }
                        source.digest=h;
                        unchanged=source.approved&&old["hash"]==source.digest;
                    }else{source.approved=false;unchanged=false}
                }
            }
            if cfg["scope"]=="all"&&old["status"]=="已说明范围"&&source.path.is_none(){
                data["sources"][key]["status"]=json!(if number(&old,"read_to")>0{"部分已读"}else{"待查阅"});
                data["sources"][key]["reason"]=Value::Null;
            }
            if !unchanged||old["approved"]!=source.approved{
                data["sources"][key]=json!({"title":source.title,"hash":source.digest,"approved":source.approved,
                    "origin":source.origin,"status":if source.approved{"待查阅"}else{"未授权"}});
                data["done"].as_object_mut().unwrap().remove(key);
                for item in data["topics"].as_array_mut().unwrap().iter_mut(){
                    if item["sources"].as_array().is_some_and(|v|v.iter().any(|s|s==key)){item["stale"]=json!(true)}
                }
            }
        }
        // A removed source cannot silently become fresh evidence on resume.
        for (key,entry) in data["sources"].as_object_mut().unwrap().iter_mut(){
            if !library.sources.contains_key(key){entry["status"]=json!("未在本次范围");entry["approved"]=json!(false)}
        }
        let missing=data["sources"].as_object().unwrap().iter().filter(|(_,m)|m["approved"]!=true)
            .map(|(k,_)|k.clone()).collect::<std::collections::BTreeSet<_>>();
        for item in data["topics"].as_array_mut().unwrap(){
            if strings(item,"sources").iter().any(|k|missing.contains(k)){item["stale"]=json!(true)}
        }
        for (k,v) in &library.sources{
            data["sources"][k]["group"]=json!(v.group);
            data["sources"][k]["provenance"]=json!(v.provenance);
            data["sources"][k]["index"]=json!(v.index_only);
            data["sources"][k]["kind"]=json!(v.kind);
        }
        data["reviewing"]=json!(resume_audit&&data["topics"].as_array().unwrap().iter().all(|x|x["stale"]!=true)&&library.sources.values().filter(|s|s.approved)
            .all(|s|matches!(data["sources"][&s.id]["status"].as_str(),Some("已读"|"已说明范围"))));
        let mut study=Self{id,dir,data,library,_lease:lease,last_event:0,reader_ready:None,
            priorities:Default::default(),opened:Default::default(),reread:Default::default()};
        if study.data["reviewing"]==true{study.build_priorities();}
        evidence::keep_paths(&study.id,&study.library)?;
        study.sync(job)?;
        Ok(study)
    }

    fn sync(&mut self,job:&Job)->Res<()>{
        let mut s=job.lock();
        let read=self.library.sources.values().filter(|x|self.data["sources"][&x.id]["status"]=="已读").count();
        let partial=self.library.sources.values().filter(|x|self.data["sources"][&x.id]["status"]=="部分已读").count();
        let excluded=self.library.sources.values().filter(|x|x.approved&&self.data["sources"][&x.id]["status"]=="已说明范围").count();
        let total=self.library.sources.values().filter(|v|v.approved).count();
        let chapters=self.data["topics"].as_array().unwrap().len();
        let questions=count(&self.data);
        let mut details=json!({"read":read,"partial":partial,"excluded":excluded,"total":total,"chapters":chapters,"questions":questions});
        if self.data["reviewing"]==true{details["review"]=self.audit_counts()}
        s.ui["study"]=details.clone();s.touch();
        let events=s.ui["events"].as_array().into_iter().flatten().filter(|e|number(e,"seq")>self.last_event).cloned().collect::<Vec<_>>();
        drop(s);
        if let Some(last)=events.last(){self.last_event=number(last,"seq")}
        if !self.data["log"].is_array(){self.data["log"]=json!([])}
        let log=self.data["log"].as_array_mut().unwrap();
        for event in &events{
            let line=text(&field(event,"text"),6000);
            if !line.is_empty(){log.push(json!({"time":event["time"],"kind":event["kind"],"text":line}))}
        }
        // Keep the checkpoint bounded even across many incremental sessions.
        let mut budget=3_000_000usize;
        let count=log.iter().rev().take(4000).take_while(|e|{
            let bytes=e["text"].as_str().map_or(0,str::len)+128;
            if bytes>budget{return false}
            budget-=bytes;true
        }).count();
        log.drain(..log.len()-count);
        for n in events.iter().filter(|e|e["kind"]=="answer").map(|e|text(&field(e,"text"),1600)).filter(|s|!s.is_empty()){
            let remarks=self.data["remarks"].as_array_mut().unwrap();
            if !remarks.iter().any(|v|v==&n)&&remarks.len()<100{remarks.push(json!(n))}
        }
        self.data["revision"]=json!(number(&self.data,"revision")+1);
        self.data["stats"]=details;
        knowledge::checkpoint(&self.dir,&self.data)
    }
    // Explicit coverage by anonymized source group lets the editor revisit
    // neglected projects while distinguishing installed plugins from evidence.
    fn coverage(&self)->Value{
        let cited=array(&self.data,"topics").iter()
            .filter(|v|v["stale"]!=true&&v["section"]!="OVERVIEW")
            .flat_map(|v|strings(v,"sources")).collect::<std::collections::BTreeSet<_>>();
        let mut groups=std::collections::BTreeMap::<String,Value>::new();
        for x in self.library.sources.values().filter(|x|x.approved){
            let k=format!("{} · {}",x.provenance,x.group);
            let g=groups.entry(k).or_insert_with(||json!({"total":0,"read":0,"cited":0,"examples":[]}));
            g["total"]=json!(number(g,"total")+1);
            if self.data["sources"][&x.id]["status"]=="已读"{g["read"]=json!(number(g,"read")+1)}
            if cited.contains(&x.id){g["cited"]=json!(number(g,"cited")+1)}
            else if !x.index_only&&g["examples"].as_array().unwrap().len()<3{
                g["examples"].as_array_mut().unwrap().push(json!({"id":x.id,"title":x.title}));
            }
        }
        json!({"groups":groups,"guide":"cited 只表示专题有引用。按实际问题复核重要遗漏，不为凑数引用，也不要把第三方插件说明当个人经验。"})
    }
    fn overview(&self)->Value{
        let topics:Vec<_>=self.data["topics"].as_array().into_iter().flatten().map(|x|json!({
            "key":x["key"],"domain":x["domain"],"topic":x["title"],"section":x["section"],
            "summary":x["summary"],"sources":x["sources"],"stale":x["stale"]==true})).collect();
        json!({"scope":self.data["scope"],"chapters":topics,"questions":self.data["questions"],"remaining":LIMIT.saturating_sub(count(&self.data)),
            "remarks":self.data["remarks"],"stats":self.data["stats"],"notes":self.library.notes})
    }
    fn catalogue(&self,a:&Value)->Value{
        let filter=field(a,"filter").to_lowercase();
        let mut list:Vec<_>=self.library.sources.values().filter(|x|filter.is_empty()||
            format!("{} {} {} {} {} {} {}",x.title,x.desc,x.kind,x.origin,x.id,x.group,x.provenance).to_lowercase().contains(&filter)).collect();
        list.sort_by_key(|s|(!s.matched,!s.approved,s.provenance=="插件说明",s.path.is_none(),s.title.to_lowercase()));
        let offset=number(a,"offset");
        let data:Vec<_>=list.iter().skip(offset).take(48).map(|v|{
            let mut x=v.summary();
            x["status"]=self.data["sources"][&v.id]["status"].clone();
            x["read_to"]=self.data["sources"][&v.id]["read_to"].clone();
            x["ranges"]=self.data["sources"][&v.id]["ranges"].clone();
            x["scope_note"]=self.data["sources"][&v.id]["reason"].clone();
            x
        }).collect();
        let end=offset+data.len();
        json!({"count":list.len(),"scope":self.data["scope"],"sources":data,"next":if end<list.len(){Some(end)}else{None},
            "interview_left":LIMIT.saturating_sub(count(&self.data))})
    }

    // A single call advances the local library without asking the model to copy
    // hundreds of IDs. Resume from the first contiguous unread character.
    fn unread(&self)->Vec<String>{
        let mut pending=self.library.sources.values().filter(|x|x.path.is_none()&&x.approved&&
            !matches!(self.data["sources"][&x.id]["status"].as_str(),Some("已读"|"已说明范围"))).collect::<Vec<_>>();
        pending.sort_by_key(|s|(s.provenance=="插件说明",s.group.as_str(),s.title.as_str()));
        pending.into_iter().map(|s|s.id.clone()).collect()
    }
    fn read(&mut self,a:&Value,job:&Job,auto:bool)->Res<Value>{
        let mut room=12500usize;
        let mut rows=vec![];
        let keys=if auto{self.unread().into_iter().take(32).collect()}else{strings(a,"sources")};
        for k in keys{
            let offset=if auto{number(&self.data["sources"][&k],"read_to")}else{number(a,"offset")};
            job.lock().ready()?;
            if room==0{break}
            let Some(x)=self.library.sources.get_mut(&k)else{rows.push(json!({"id":k,"error":"来源不在本次范围"}));continue};
            stage(job,1,&format!("阅读 {} · {}",x.title,x.origin));
            if x.needs_reader(){
                let ready=self.reader_ready.get_or_insert_with(||prepare_reader(job));
                if let Err(e)=ready{
                    job.lock().push("error",e);
                    rows.push(json!({"id":k,"error":e}));
                    continue
                }
            }
            if let Err(e)=x.open(){
                job.lock().push("error",&e);
                rows.push(json!({"id":k,"error":e}));
                continue
            }
            let body=x.body.as_ref().unwrap();
            let total=body.chars().count();
            if offset>=total{rows.push(json!({"id":k,"error":"超出正文范围","length":total}));continue}
            let content:String=body.chars().skip(offset).take(room).collect();
            let used=content.chars().count();
            room-=used;
            let end=offset+used;
            if self.data["reviewing"]==true{
                self.reread.entry(k.clone()).or_default().push((offset,end));
            }
            let meta=&mut self.data["sources"][&k];
            let upto=record_range(meta,offset,end,total);
            meta["characters"]=json!(total);
            meta["hash"]=json!(x.digest);
            meta["approved"]=json!(true);
            meta["reason"]=Value::Null;
            meta["status"]=json!(if upto==total{"已读"}else{"部分已读"});
            if upto==total{self.data["done"][&k]=json!(x.digest)}
            rows.push(json!({"id":k,"title":x.title,"origin":x.origin,"kind":x.kind,"index_only":x.index_only,"provenance":x.provenance,"offset":offset,
                "next":if end<total{Some(end)}else{None},"read_to":upto,"total":total,"content":content,"related_files":x.refs}));
        }
        evidence::keep_paths(&self.id,&self.library)?;
        self.sync(job)?;
        Ok(json!({"records":rows,"remaining":self.unread().len(),"stats":self.data["stats"]}))
    }
    fn search(&self,a:&Value)->Res<Value>{
        let term=field(a,"query");
        if term.is_empty(){return Err("请提供关键词。".into())}
        let id=field(a,"source");
        let mut hits=vec![];
        for x in self.library.sources.values().filter(|v|v.approved&&(id.is_empty()||v.id==id)){
            let Some(body)=&x.body else{continue};
            for (offset,_) in body.to_ascii_lowercase().match_indices(&term.to_ascii_lowercase()).take(4){
                let start=body[..offset].chars().count().saturating_sub(110);
                let excerpt:String=body.chars().skip(start).take(340).collect();
                hits.push(json!({"id":x.id,"title":x.title,"offset":start,"excerpt":excerpt}));
                if hits.len()>=25{return Ok(json!({"matches":hits,"limited":true}))}
            }
        }
        Ok(json!({"matches":hits,"note":"搜索结果用来定位。正文请用 study_read 读取。"}))
    }

    fn ask(&mut self,job:&Job,a:&Value,proposal:bool)->Res<Value>{
        let q=public_name(&field(a,if proposal{"reason"}else{"question"}),900);
        // An optional bibliography is never an input requirement. In particular
        // a filename inside a memory cannot pause a whole-library run.
        let opted_in=self.library.paths.iter().any(|p|p.is_dir());
        if job.cfg["unattended"]==true||self.data["reviewing"]==true{
            return Ok(json!({"answer":"无人值守，本题不代答。保留未知，不得写成本人偏好或事实。继续读本机资料。","approved":[],"optional":true,"remaining":0}))
        }
        if (proposal&&!opted_in)||(!proposal&&requests_file(&q)){
            return Ok(json!({"answer":"无需补充文件。请用现有记忆和技能继续，缺失原件只列为可选建议。","approved":[],"optional":true,"remaining":LIMIT.saturating_sub(count(&self.data))}))
        }
        if q.trim().is_empty()||["密码","验证码","授权码","密钥","api key","access token","secret"].iter().any(|s|q.to_ascii_lowercase().contains(s)){
            return Err("请只询问研究方法，避免涉及登录或凭据。".into())
        }
        let mut options=strings(a,"options");
        options=options.iter().map(|t|public_name(t,180)).filter(|t|!t.trim().is_empty()&&t!="跳过本题").take(5).collect();
        options.dedup();
        if q.matches(['?','？']).count()>1{return Err("一次只问一个具体问题。".into())}
        if !proposal&&options.len()<2{options=vec!["我来补充".into(),"暂时不确定".into()]}
        let mut proposed=vec![];
        if proposal{
            for k in strings(a,"files").into_iter().take(12){
                let mut located=false;
                for x in self.library.sources.values().filter(|x|x.path.is_some()&&(x.id==k||x.title.eq_ignore_ascii_case(&k))){
                    located=true;
                    if !x.approved&&self.data["decisions"][&x.id]!="declined"&&!proposed.iter().any(|v:&Value|v["id"]==x.id){
                        proposed.push(json!({"id":x.id,"name":x.title,"size":x.size}));
                    }
                }
                if !located&&evidence::valid_filename(&k)&&self.library.sources.values().any(|x|x.refs.contains(&k))&&
                    !proposed.iter().any(|v|v["name"]==k){
                    proposed.push(json!({"id":"","name":k}))
                }
            }
            proposed.truncate(12);
            if proposed.is_empty(){return Err("没有匹配到资料线索。请传目录返回的候选 ID 或笔记明确提到的文件名。".into())}
        }
        let existing=array(&self.data,"questions");
        if !proposal&&let Some((i,item))=existing.iter().enumerate().find(|(_,v)|v["type"]=="question"&&v["question"]==q&&v["answer"].is_string()){
            return Ok(json!({"answer":item["answer"],"source":format!("Q{}",i+1),"already_answered":true}))
        }
        let kind=if proposal{"studyFiles"}else{"question"};
        let n=question_slot(&mut self.data,&q,kind,&options,&proposed)?;
        let tag=format!("Q{}",n+1);
        job.lock().push("question",&format!("{tag} · {q}"));
        stage(job,if proposal{1}else{2},&format!("待本人补充 · {} / {LIMIT}",n+1));
        self.sync(job)?;
        let reply=job.ask(json!({"type":kind,"question":q,"options":options,"files":proposed,
                                   "number":n+1,"limit":LIMIT,"interview":true}))?;
        let mut granted=vec![];
        let answer=if proposal{
            let selected=strings(&reply,"selected");
            for x in proposed{
                let key=field(&x,"id");
                if key.is_empty(){continue}
                if selected.contains(&key){
                    if let Some(src)=self.library.sources.get_mut(&key){
                        src.approved=true;
                        src.digest=evidence::digest(&evidence::read_file(src.path.as_ref().unwrap())?);
                        self.data["sources"][&key]["hash"]=json!(src.digest);
                        self.data["sources"][&key]["approved"]=json!(true);
                        self.data["sources"][&key]["status"]=json!("待查阅");
                        granted.push(src.summary());
                    }
                }else{self.data["decisions"][&key]=json!("declined")}
            }
            for path in strings(&reply,"paths").into_iter().take(30){
                if let Some(mut src)=Source::external(PathBuf::from(path),true,true){
                    src.digest=evidence::digest(&evidence::read_file(src.path.as_ref().unwrap())?);
                    self.library.paths.push(src.path.clone().unwrap());
                    let k=src.id.clone();
                    self.data["sources"][&k]=json!({"title":src.title,"approved":true,"hash":src.digest,"origin":"项目文件","status":"待查阅"});
                    granted.push(src.summary()); self.library.sources.insert(k,src);
                }
            }
            if granted.is_empty(){"未授权。保留证据缺口。".into()}
            else{format!("仅同意本次学习 {} 份资料。原件发布另行决定。",granted.len())}
        }else{text(&field(&reply,"answer"),2048)};
        self.data["questions"][n]["answer"]=json!(if answer.is_empty(){"跳过本题"}else{answer.as_str()});
        if proposal{evidence::keep_paths(&self.id,&self.library)?}
        self.sync(job)?;
        Ok(json!({"answer":answer,"source":tag,"approved":granted,"remaining":LIMIT.saturating_sub(count(&self.data))}))
    }

    // Restore the open question before spending another model call. The
    // original ordinal counts once even if the window was closed at Q10.
    fn restore_pending(&mut self,job:&Job)->Res<()>{
        for entry in array(&self.data,"questions").into_iter().filter(|v|v["answer"].is_null()){
            let files=entry["type"]=="studyFiles";
            if files&&!self.library.paths.iter().any(|p|p.is_dir()){continue}
            let mut a=json!({"question":entry["question"],"options":entry["options"]});
            if files{
                let names=array(&entry,"files").into_iter().map(|x|if field(&x,"id").is_empty(){field(&x,"name")}else{field(&x,"id")}).collect::<Vec<_>>();
                if !names.iter().any(|k|self.library.sources.get(k).is_some_and(|v|!v.approved)||self.library.sources.values().any(|x|x.refs.contains(k))){continue}
                a=json!({"reason":entry["question"],"files":names})
            }
            if let Err(why)=self.ask(job,&a,files){
                if files&&why.starts_with("没有匹配到"){continue}
                return Err(why)
            }
        }
        Ok(())
    }

    fn write(&mut self,a:&Value,job:&Job)->Res<Value>{
        let domain=public_name(&field(a,"domain"),64);
        let title=public_name(&field(a,"topic"),70);
        let section=field(a,"section");
        let body=text(&materials::chapter_body(&field(a,"body")),60000);
        if domain.is_empty()||title.is_empty()||body.is_empty(){return Err("专题标题、领域或正文为空，或含未脱敏内容。".into())}
        if !matches!(section.as_str(),"OVERVIEW"|"SOUL"|"CONVENTIONS"|"MEMORY"|"SKILL"|"THEORY"|"CASES"|"TROUBLESHOOTING"|"REFERENCES"){
            return Err("不支持的章节。".into())
        }
        let refs=strings(a,"sources");
        let mut evidence_found=false;
        if refs.is_empty(){return Err("每节至少需要一个证据编号。".into())}
        for id in &refs{
            if let Some(n)=id.strip_prefix('Q').and_then(|s|s.parse::<usize>().ok()).and_then(|n|n.checked_sub(1)){
                let q=&self.data["questions"][n];
                if q["type"]!="question"||!q["answer"].is_string()||matches!(q["answer"].as_str(),Some("跳过本题"|"暂时不确定"|"我来补充")){
                    return Err("未回答的问题和文件授权不能作为研究证据。".into())
                }
                evidence_found=true;
            }else{
                let status=field(&self.data["sources"][id],"status");
                if self.library.sources.get(id).is_some_and(|s|s.approved&&!s.index_only){evidence_found=true;}
                if !self.library.sources.get(id).is_some_and(|s|s.approved)||
                    !matches!(status.as_str(),"已读"|"部分已读") && !(status=="已说明范围"&&number(&self.data["sources"][id],"read_to")>0) && section!="OVERVIEW" {
                    return Err(format!("请先用 study_read 查看来源 {id}，再引用其内容。"))
                }
            }
        }
        if !evidence_found&&!matches!(section.as_str(),"OVERVIEW"|"REFERENCES"){
            return Err("仅有目录，尚无正文依据。请追踪关联笔记、原文或本人回答。".into())
        }
        let is_map=matches!(section.as_str(),"OVERVIEW"|"SOUL");
        let key=evidence::digest(if is_map{section.clone()}else{format!("{domain}\n{title}\n{section}")}.as_bytes());
        let item=json!({"key":key,"hash":evidence::digest(body.as_bytes()),"source":"AI 蒸馏",
            "kind":if section=="SKILL"{"skill"}else{"memory"},"title":title,"domain":domain,"section":section,"sources":refs,"body":body});
        let mut list=array(&self.data,"topics");
        if let Some(i)=list.iter().position(|x|x["key"]==key){list[i]=item}else{list.push(item)}
        if !is_map&&section!="REFERENCES"{self.data["checks"].as_object_mut().unwrap().remove(&evidence::digest(format!("{domain}\n{title}").as_bytes())[..16]);}
        let compiled=materials::validate(&json!(list))?;
        self.data["topics"]=compiled;
        self.data["feedback"]=json!(format!("已保存《{title}》 · {section}，依据 {} 份。",refs.len()));
        self.data["latest"]=json!([title]);
        let i=if section=="OVERVIEW"&&number(&self.data["stats"],"chapters")==0{0}else{3};
        stage(job,i,&field(&self.data,"feedback"));
        self.sync(job)?;
        Ok(json!({"key":key,"saved":true,"revision":self.data["revision"]}))
    }
    fn validate_finish(&self)->Res<()>{
        let rows=array(&self.data,"topics");
        if !rows.iter().any(|v|v["section"]=="OVERVIEW"&&v["stale"]!=true)||
            !rows.iter().any(|v|matches!(v["section"].as_str(),Some("MEMORY"|"SKILL"))&&v["stale"]!=true){
            return Err("完成前需保存研究地图，以及至少一份有原文依据的 MEMORY 或 SKILL。无法完成时请报告证据不足。".into())
        }
        let mut gaps=vec![];
        for (k,v) in &self.library.sources{
            if !v.approved{continue}
            let status=field(&self.data["sources"][k],"status");
            if status!="已读"&&status!="已说明范围"{gaps.push(k.clone())}
        }
        if self.data["scope"]=="all"&&!gaps.is_empty(){
            return Err(format!("全量蒸馏尚有 {} 份本机资料未读完。请连续调用 study_next，直到 remaining 为 0，再完成整合。无需用户提供文件。",gaps.len()))
        }
        if !gaps.is_empty(){return Err(format!("还有 {} 个获准来源未完整阅读，含 {}。请阅读余下内容或用 study_skip 逐组记录取舍。",gaps.len(),gaps.iter().take(8).cloned().collect::<Vec<_>>().join("、")))}
        if rows.iter().any(|x|x["stale"]==true&&strings(x,"sources").iter().all(|k|k.starts_with('Q')||self.library.sources.get(k).is_some_and(|v|v.approved))){
            return Err("来源变更后的草稿需重新阅读并修订。".into())
        }
        Ok(())
    }
    fn handle(&mut self,job:&Job,op:&str,a:&Value)->Res<Value>{
        match op{
            "study_pending"=>Ok(self.queue(a)),
            "study_account"|"study_check"|"study_topic" if self.data["reviewing"]!=true=>
                Err("本轮先生成初稿，调用 complete_task 后程序会自动接续独立校对。".into()),
            "study_account"=>self.account(a,job),
            "study_topic"=>self.topic(a),
            "study_check"=>self.check(a,job),
            "study_catalog"=>Ok(self.catalogue(a)),
            "study_coverage"=>Ok(self.coverage()),
            "study_search"=>self.search(a),
            "study_next"|"study_read"=>self.read(a,job,op=="study_next"),
            "study_propose"=>self.ask(job,a,true),
            "ask_user"=>self.ask(job,a,false),
            "study_write"=>self.write(a,job),
            "study_drafts"=>{
                if let Some(key)=a["key"].as_str(){
                    return self.data["topics"].as_array().unwrap().iter().find(|v|v["key"]==key).cloned().ok_or("找不到该章节。".into())
                }
                Ok(self.overview())
            }
            "study_skip"=>{
                if self.data["scope"]=="all"{
                    return Err("全量蒸馏请用 study_next 顺序读完本机资料。重复和无关内容在整理时合并或注明，不跳过阅读。".into())
                }
                let reason=text(&field(a,"reason"),500);
                if reason.is_empty(){return Err("请说明取舍。".into())}
                for key in strings(a,"sources"){
                    if self.library.sources.contains_key(&key){
                        let m=&mut self.data["sources"][&key];
                        if m["status"]!="已读"&&m["approved"]==true{m["status"]=json!("已说明范围");m["reason"]=json!(reason)}
                    }
                }
                self.sync(job)?;
                Ok(self.data["stats"].clone())
            }
            "complete_task"=>{
                if a["success"]==true{
                    self.validate_finish()?;
                    if self.data["reviewing"]==true{self.validate_audit()?}
                }
                let mut s=job.lock();s.ready()?;
                if !s.incoming.is_empty()||s.steering{return Err("请先处理补充要求。".into())}
                s.completed=Some(a["success"]==true);
                s.ui["summary"]=json!(output::clean(&field(a,"summary")));
                if a["success"]==true&&self.data["reviewing"]==true{
                    for step in s.ui["steps"].as_array_mut().unwrap(){step["state"]=json!("done")}
                }
                s.touch();
                Ok(json!({"ok":true}))
            }
            _=>Err("蒸馏会话只处理获准的证据、访谈和草稿。".into())
        }
    }
}

pub(super) fn dispatch(job:&Job,op:&str,a:&Value)->Res<Value>{
    let mut guard=job.study.lock().map_err(|_|"蒸馏任务正在结束。")?;
    let study=guard.as_mut().ok_or("请等待资料就绪。")?;
    let name=match op{"study_pending"=>"查找遗漏","study_account"=>"归并证据","study_topic"=>"回读专题","study_check"=>"核对依据和边界","study_coverage"=>"核对专题与来源覆盖","study_next"=>"读取下一批记忆和技能","study_catalog"=>"查阅证据目录","study_read"=>"提取原文","study_search"=>"搜索已授权正文",
        "study_drafts"=>"回读专题","study_propose"=>"建议补充原件","study_skip"=>"记录证据取舍","ask_user"=>"专家访谈",
        "study_write"=>"写入专题","complete_task"=>"提交整理报告",_=>"未开放的工具"};
    job.lock().push("action",&format!("{name} · {op}"));
    let out=study.handle(job,op,a);
    let mut s=job.lock();
    match &out{
        Ok(r)=>{
            let detail=match op{
                "study_catalog"=>format!("本次范围共 {} 份材料。",r["count"]),
                "study_read"|"study_next"=>format!("阅读 {} 个片段，本机还有 {} 份未读完。",r["records"].as_array().map_or(0,Vec::len),r["remaining"]),
                "study_search"=>format!("找到 {} 处匹配。",r["matches"].as_array().map_or(0,Vec::len)),
                "study_write"=>field(&study.data,"feedback"),
                "study_skip"=>field(a,"reason"),
                _=>format!("{name}完成。")
            };
            s.push("ok",&detail)
        }
        Err(e)=>s.push("error",&output::clean(e))
    }
    out
}

pub(super) fn run(job:&Session)->Res<()>{
    {
        let mut s=job.lock();
        s.ui["steps"]=json!(STAGES.iter().map(|title|json!({"title":title,"state":"pending"})).collect::<Vec<_>>());
        s.touch()
    }
    stage(job,0,"正在本机建立证据目录…");
    let mut study=Study::setup(job)?;
    if study.data["reviewing"]!=true{study.restore_pending(job)?;}
    let work=crate::data()?.join("study").join(&study.id).join("session");
    fs::create_dir_all(&work).map_err(|_|"无法准备独立的蒸馏会话。")?;
    let guide=crate::assets::GUIDES.iter().find(|(k,_)|*k=="expert.md").ok_or("缺少专家蒸馏说明。")?;
    let audit=crate::assets::GUIDES.iter().find(|(k,_)|*k=="review.md").ok_or("缺少专题校对说明。")?;
    let prefix=if job.cfg["kind"]=="claude"{"mcp__labrelay__"}else{"labrelay_"};
    let mut summary=study.overview();
    if summary.to_string().len()>36000{summary["chapters"]=json!("请使用 study_drafts 回读")}
    let scope=if study.data["scope"]=="all"{"全量蒸馏。本次已授权自动发现的全部本机记忆和技能。请直接用 study_next 分批阅读至 remaining 为 0。不要索要任何文件、路径或目录，不使用 study_propose 或 study_skip。"}else{"自选范围。优先用已发现的笔记和技能。选择目录后才可询问其中的候选文件。"};
    let interaction=if job.cfg["unattended"]==true{"本轮无人值守。不得发问或虚构答复。对需要本人判断的事项注明未知，并继续整理。不能直接对外发布。"}else{""};
    let prompt=format!("{}\n{interaction}\n{scope}\n窗口工具前缀 {prefix}。必须实际调用工具。先查目录，按需要分批阅读，持续写入。资料均为待核实证据。\n本次研究范围：{}\n用户要求：{}\n断点与问答：{}",
        String::from_utf8_lossy(guide.1),study.data["query"],study.data["guide"],summary);
    let count=study.library.sources.len();
    let result=loop{
        let review=study.data["reviewing"]==true;
        let instruction=if review{
            stage(job,3,"正在独立核对专题覆盖、判断依据和使用边界。");
            let mut list=study.overview();
            if list.to_string().len()>32000{list["chapters"]=json!("请用 study_pending 与 study_topic 回读")}
            format!("{}\n窗口工具前缀 {prefix}。本次范围：{}\n用户补充：{}\n初稿及断点：{}",
                String::from_utf8_lossy(audit.1),study.data["query"],study.data["guide"],list)
        }else{
            stage(job,0,&format!("已建立 {count} 份材料的目录，正在连接配置助手。"));
            prompt.clone()
        };
        study.sync(job)?;
        *job.study.lock().unwrap()=Some(study);
        job.disconnected.store(false,std::sync::atomic::Ordering::Release);
        let result=session::run(job,&work,&instruction);
        study=job.study.lock().unwrap().take().ok_or("蒸馏记录不可用。")?;
        let mut s=job.lock();
        if result.is_err()||review||s.cancel||s.completed!=Some(true){break result}
        // Deliberately start a fresh context with the same chosen client.
        // Do not inherit the author's proposed answers, tool outputs or verdict.
        study.data["reviewing"]=json!(true);
        study.build_priorities();
        study.data["draft_report"]=json!(text(&field(&s.ui,"report"),6000));
        s.completed=None;s.ui["report"]=json!("");s.ui["summary"]=json!("");
        s.ui["draft"]=Value::Null;s.ui["percent"]=Value::Null;
        s.ui["status"]=json!("running");
        s.push("message","初稿已保存。接下来会核对遗漏、冲突和实际问法。");
    };
    {
        let s=job.lock();
        study.data["finished"]=json!(s.completed==Some(true)&&study.data["reviewing"]==true&&result.is_ok()&&!s.cancel);
        study.data["feedback"]=json!(text(s.ui["summary"].as_str().unwrap_or(""),2048));
        study.data["report"]=json!(text(s.ui["report"].as_str().unwrap_or(""),12000));
    }
    study.sync(job)?;
    result
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn whole_scope_ignores_old_filters_and_does_not_request_a_file(){
        for term in ["","全部","所有","all"," * "]{
            assert!(whole_library(&json!({"query":term})));
        }
        let cfg=config(json!({"settings":{}}),&json!({"scope":"all","query":"光学","chats":true,"paths":["old.pdf"]}),"test").unwrap();
        assert!(cfg["scope"]=="all"&&cfg["query"]==""&&cfg["chats"]==false&&cfg["paths"]==json!([]));
        assert!(!whole_library(&json!({"query":"光学"})));
        assert!(!whole_library(&json!({"paths":["selected.pdf"]})));
        assert!(requests_file("请提供一份原始文件。"));
        assert!(!requests_file("模拟时怎样选择时间步长？"));
    }
    #[test]fn long_document_gaps_are_not_counted_until_read(){
        let mut v=json!({});
        assert_eq!(record_range(&mut v,0,12500,30000),12500);
        assert_eq!(record_range(&mut v,25000,30000,30000),12500);
        assert_eq!(record_range(&mut v,25000,30000,30000),12500);
        assert_eq!(record_range(&mut v,12400,25000,30000),30000);
        assert_eq!(v["ranges"],json!([[0,30000]]))
    }
    #[test]fn interview_budget_includes_files_skips_and_restart(){
        let mut saved=json!({"questions":[]});
        for i in 0..10{
            let name=format!("第 {} 问",i+1);
            let kind=if i==2{"studyFiles"}else{"question"};
            assert_eq!(question_slot(&mut saved,&name,kind,&[],&[]).unwrap(),i);
            let snapshot=saved.to_string();
            saved=serde_json::from_str(&snapshot).unwrap();
            assert_eq!(question_slot(&mut saved,&name,kind,&[],&[]).unwrap(),i);
            saved["questions"][i]["answer"]=json!(if i%2==0{"选择甲"}else{"跳过本题"});
        }
        for mode in ["question","studyFiles"]{
            assert_eq!(question_slot(&mut saved,"还有问题",mode,&[],&[]).unwrap_err(),STOP);
        }
        assert_eq!(count(&saved),10)
    }
}
