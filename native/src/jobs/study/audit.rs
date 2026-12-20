//! Evidence accounting and independent editorial checks. No user-, discipline-
//! or project-specific test cases are built into the production pipeline.
use super::*;
use std::collections::{BTreeMap,BTreeSet};

fn subject(row:&Value)->bool{
    row["stale"]!=true && !matches!(row["section"].as_str(),Some("OVERVIEW"|"SOUL"|"REFERENCES"))
}
fn family(row:&Value)->String{
    evidence::digest(format!("{}\n{}",field(row,"domain"),field(row,"title")).as_bytes())[..16].to_owned()
}
// A version label belongs to an object. A newer protocol, a newer data
// format and a newer application need not have the same release sequence.
fn versions(body:&str)->BTreeSet<String>{
    let low=body.to_lowercase();
    let mut result=BTreeSet::new();
    for prefix in ["v","version ","rev ","rev. ","版本","版本 ","修订版"]{
        for (pos,_) in low.match_indices(prefix){
            if pos>0&&low.as_bytes()[pos-1].is_ascii_alphanumeric(){continue}
            let rest=&low[pos+prefix.len()..];
            let mut chunks=vec![];
            for field in rest.split('.').take(5){
                let digits=field.bytes().take(5).take_while(u8::is_ascii_digit).count();
                if digits==0{break}
                chunks.push(&field[..digits]);
                if digits!=field.len(){break}
            }
            if !chunks.is_empty(){result.insert(format!("v{}",chunks.join(".")));}
        }
    }
    result
}
fn scope_labels(parts:&[&Value])->BTreeSet<String>{
    let mut labels=BTreeSet::new();
    for p in parts{
        labels.extend(versions(p["title"].as_str().unwrap_or("")));
        labels.extend(versions(p["body"].as_str().unwrap_or("")));
    }
    if labels.len()<2{labels.clear()}
    labels
}
fn version_context(src:&Source)->Vec<String>{
    let Some(body)=&src.body else{return vec![]};
    let mut seen=BTreeSet::new();
    let mut snippets=vec![];
    for raw in body.lines(){
        let labels=versions(raw);
        if labels.iter().all(|l|seen.contains(l)){continue}
        seen.extend(labels);
        let lower=raw.to_ascii_lowercase();
        let offset=lower.match_indices('v').find(|(i,_)|lower.as_bytes().get(i+1).is_some_and(u8::is_ascii_digit)).map_or(0,|(i,_)|raw[..i].chars().count().saturating_sub(110));
        snippets.push(raw.chars().skip(offset).take(240).collect());
        if snippets.len()==6{break}
    }
    snippets
}
fn signature(parts:&[&Value])->String{
    let mut inputs=parts.iter().map(|x|format!("{}:{}:{}",x["key"],x["hash"],x["sources"])).collect::<Vec<_>>();
    if !scope_labels(parts).is_empty(){inputs.push("review-version-subjects".to_owned())}
    inputs.sort();
    evidence::digest(inputs.join("\n").as_bytes())
}

fn literal(body:&str,anchor:&str)->Option<(usize,usize)>{
    let needle=anchor.trim();
    if needle.chars().count()<5 || needle.chars().count()>140{return None}
    let byte=body.find(needle)?;
    let offset=body[..byte].chars().count();
    Some((offset,offset+needle.chars().count()))
}

// Present several locations, including corrections near the end. These are
// leads for the model, never factual assertions or grounds to auto-publish.
fn cues(s:&Source)->Vec<String>{
    let Some(body)=s.body.as_deref() else{return vec![]};
    let mut first=None;
    let mut last=None;
    let mut first_decision=None;
    let mut decision=None;
    let mut limit=None;
    let mut chronology=None;
    let mut quantity=None;
    for line in body.lines().map(str::trim).filter(|l|l.chars().count()>=8){
        let lower=line.to_ascii_lowercase();
        if ["name:","type:","origin","modified:","node_type:","metadata:"].iter().any(|p|lower.starts_with(p)){continue}
        first.get_or_insert(line);
        if chronology.is_none()&&line.contains("20")&&(line.starts_with('#')||line.contains("**")){chronology=Some(line)}
        if quantity.is_none()&&line.chars().filter(char::is_ascii_digit).count()>1&&line.contains(['=','±','≤','≥','%','µ','μ']){quantity=Some(line)}
        last=Some(line);
        if ["纠正","修正","决定","撤回","最终","取代","采用","弃用","更正","supersed","instead","replaced","decision","correction","rejected","confirmed","final ","chose"].iter().any(|w|lower.contains(w)){first_decision.get_or_insert(line);decision=Some(line)}
        if ["失败","异常","不适用","误差","尚未","不能","当且仅当","反例","failed","threshold","unless ","only if","not yet","unknown","unverified","not tested"].iter().any(|w|lower.contains(w)){limit=Some(line)}
    }
    let mut result=vec![];
    for line in [first,first_decision,chronology,decision,limit,quantity,last].into_iter().flatten(){
        let t=line.chars().take(120).collect::<String>();
        if !result.contains(&t){result.push(t)}
    }
    result
}

// Long notebooks can be cited while their actionable conditions disappear.
// Sample different sources, independently of the draft, using the density of
// reported decisions and data rather than frequency in the corpus. Only cues
// for re-reading are computed locally, never an assessment of correctness.
fn case_pressure(body:&str)->u32{
    let mut facts=BTreeSet::new();
    let mut decisions=0;
    let mut reported=0;
    let mut changes=0;
    let mut lines=0u32;
    for line in body.lines().map(str::trim).filter(|l|l.len()>8){
        let s=line.to_lowercase();
        lines+=1;
        if ["用户","我决定","我们","要求","确认","本人","选择","偏好","user ","user:","user,","decided","confirmed","chose","preference","requested","agreed"].iter().any(|p|s.contains(p)){decisions+=1}
        if ["观察","测得","实测","复测","实际","现场","回放","未验证","真机","实机","observed","measured","reported","stated","test result","in practice","empirical","found","outcome","verified"].iter().any(|p|s.contains(p)){reported+=1}
        if ["取代","撤回","更正","修正","改为","改成","不再","废弃","supersed","replaced","correction","rejected","removed","no longer","instead"].iter().any(|p|s.contains(p)){changes+=1}
        for token in s.split(|c:char|!c.is_alphanumeric()&&!"._%°±".contains(c)){
            if token.len()<2||token.len()>32{continue}
            if token.chars().any(|c|c.is_ascii_digit()) && token.chars().any(|c|c.is_alphabetic()||"%°±.".contains(c))
                ||token.contains('_')&&!token.starts_with('_'){facts.insert(token.to_owned());}
        }
        // Include a number followed by a separate unit without a domain dictionary.
        for pair in s.split_whitespace().collect::<Vec<_>>().windows(2){
            let unit=pair[1].trim_matches(|c:char|!c.is_alphabetic());
            if !unit.is_empty()&&unit.chars().count()<=5&&pair[0].trim_matches(['(',')','±','+','−']).parse::<f64>().is_ok(){
                facts.insert(format!("{}{unit}",pair[0]));
            }
        }
    }
    if decisions+reported+changes==0||facts.len()<2{return 0}
    let signals=decisions.min(4)+reported.min(4)+changes.min(3);
    ((signals+1) as f64*(facts.len() as f64+1.).ln()*100.0/(lines as f64+12.).sqrt()) as u32
}

impl Study{
    pub(super) fn build_priorities(&mut self){
        self.priorities=self.library.sources.values().filter(|s|s.approved&&!s.index_only&&s.provenance!="插件说明")
            .filter_map(|s|s.body.as_deref().map(|body|(s.id.clone(),case_pressure(body))))
            .filter(|(_,score)|*score>0).collect();
    }
    // A summary can omit the enclosing product or document version. Reconcile
    // each sample with that source's own declaration, independently of its
    // neighbours; unrelated chapters do not lend their version numbers.
    fn required_versions(&self,parts:&[&Value],id:&str)->BTreeSet<String>{
        let mut labels=scope_labels(parts);
        if !labels.is_empty()&&let Some(src)=self.library.sources.get(id){
            labels.extend(versions(&src.desc));
            labels.extend(versions(&src.title));
        }
        labels
    }
    fn missing_examples(&self,key:&str,parts:&[&Value])->Vec<String>{
        let ids:BTreeSet<_>=parts.iter().flat_map(|r|strings(r,"sources")).collect();
        let breadth=ids.len();
        let mut rank:Vec<_>=ids.iter().filter_map(|id|self.priorities.get(id).map(|n|(*n,id.clone()))).collect();
        rank.sort_by(|a,b|b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let checks=&self.data["checks"][key];
        let valid=checks["signature"]==signature(parts);
        let mut pending=rank.into_iter().take(if breadth>=3{2}else{0}).map(|(_,id)|id)
            .filter(|id|!valid||checks["items"][id].is_null()).collect::<BTreeSet<_>>();
        if valid&&!scope_labels(parts).is_empty(){
            for (id,v) in checks["items"].as_object().into_iter().flatten(){
                if !self.required_versions(parts,id).is_subset(&versions(&field(v,"version_scope"))){
                    pending.insert(id.clone());
                }
            }
        }
        pending.into_iter().collect()
    }
    fn families(&self)->BTreeMap<String,Vec<&Value>>{
        let mut map=BTreeMap::new();
        for row in self.data["topics"].as_array().into_iter().flatten().filter(|x|subject(x)){
            map.entry(family(row)).or_insert_with(Vec::new).push(row);
        }
        map
    }
    fn used_sources(&self)->BTreeSet<String>{
        self.data["topics"].as_array().into_iter().flatten()
            .filter(|x|x["stale"]!=true&&!matches!(x["section"].as_str(),Some("OVERVIEW"|"REFERENCES")))
            .flat_map(|x|strings(x,"sources")).collect()
    }
    fn unassigned(&self)->Vec<&Source>{
        let used=self.used_sources();
        let mut candidates=self.library.sources.values().filter(|x|{
            if !x.approved||x.index_only||x.provenance=="插件说明"||used.contains(&x.id){return false}
            let m=&self.data["sources"][&x.id];
            let status=field(m,"status");
            if status=="已说明范围"&&(self.data["scope"]!="all"||x.path.is_some()){return false}
            let r=&self.data["routes"][&x.id];
            if r["digest"]!=m["hash"]||!r["why"].is_string(){return true}
            r["topic"].as_str().filter(|k|!k.is_empty()).is_some_and(|k|
                !self.data["topics"].as_array().into_iter().flatten().any(|x|subject(x)&&family(x)==k))
        }).collect::<Vec<_>>();
        candidates.sort_by_key(|x|(&x.group,&x.title));
        candidates
    }
    fn checklist(&self)->Vec<Value>{
        self.families().into_iter().map(|(key,parts)|{
            let proof=&self.data["checks"][&key];
            let remaining=self.missing_examples(&key,&parts);
            let ok=proof["signature"]==signature(&parts)&&proof["items"].as_object().is_some_and(|v|!v.is_empty())&&remaining.is_empty();
            json!({"key":key,"required_sources":remaining,"domain":parts[0]["domain"],"topic":parts[0]["title"],
                "chapters":parts.iter().map(|x|&x["section"]).collect::<Vec<_>>(),"checked":ok})
        }).collect()
    }
    pub(super) fn audit_counts(&self)->Value{
        let list=self.checklist();
        json!({"unassigned":self.unassigned().len(),"checked":list.iter().filter(|x|x["checked"]==true).count(),"topics":list.len()})
    }
    pub(super) fn queue(&self,a:&Value)->Value{
        let pending=self.unassigned();
        let offset=number(a,"offset");
        let page=pending.iter().skip(offset).take(24).map(|s|json!({
            "id":s.id,"group":s.group,"title":s.title,"kind":s.kind,"origin":s.provenance,
            "clues":cues(s),"length":self.data["sources"][&s.id]["characters"]
        })).collect::<Vec<_>>();
        json!({"unassigned":pending.len(),"offset":offset,"items":page,"topics":self.checklist(),
            "how":"继续补写遗漏专题，或按有共同理由的一组资料记录归并和排除。处理一批后重新从偏移 0 取。最后逐专题核对可用性。"})
    }
    fn resolve_topic(&self,id:&str)->Res<String>{
        let matches=self.families().into_iter().filter(|(k,rows)|k==id||
            rows.iter().any(|r|r["key"]==id||r["title"]==id)).map(|(k,_)|k).collect::<Vec<_>>();
        if matches.len()!=1{return Err("请用 study_pending 中唯一的专题 key。".into())}
        Ok(matches[0].clone())
    }
    pub(super) fn account(&mut self,a:&Value,job:&Job)->Res<Value>{
        let mut records=vec![];
        let mut seen=BTreeSet::new();
        for item in array(a,"groups"){
            let why=text(&field(&item,"why"),440);
            let disposition=field(&item,"use");
            let topic=field(&item,"topic");
            if why.chars().count()<6{return Err("请具体说明这批来源的共同结论、替代关系或排除原因。".into())}
            let target=if matches!(disposition.as_str(),"merged"|"superseded"){
                self.resolve_topic(&topic)?
            }else{String::new()};
            if !matches!(disposition.as_str(),"merged"|"superseded"|"duplicate"|"tool"|"private"|"outside"|"gap"){
                return Err("来源去向无效。".into())
            }
            for id in strings(&item,"sources"){
                let src=self.library.sources.get(&id).ok_or_else(||format!("来源 {id} 不在本次范围。"))?;
                if !src.approved||!matches!(self.data["sources"][&id]["status"].as_str(),Some("已读"|"部分已读")){
                    return Err("只能为已读的来源记录去向。".into())
                }
                if !seen.insert(id.clone()){return Err("同一来源在一轮归类中出现两次，请合并判断。".into())}
                let record=json!({"use":disposition,"why":why,"topic":target,"digest":self.data["sources"][&id]["hash"]});
                records.push((id,record))
            }
        }
        if records.is_empty(){return Err("请列出本次归类的来源编号。".into())}
        for (id,record) in records{self.data["routes"][&id]=record}
        self.sync(job)?;
        Ok(self.audit_counts())
    }
    pub(super) fn topic(&mut self,a:&Value)->Res<Value>{
        let key=self.resolve_topic(&field(a,"key"))?;
        let map=self.families();
        let parts=&map[&key];
        let sig=signature(parts);
        let ids: BTreeSet<_>=parts.iter().flat_map(|p|strings(p,"sources")).collect();
        let labels=scope_labels(parts);
        let mut evidence_room=18_000usize;
        let evidence=ids.iter().filter_map(|id|self.library.sources.get(id)).map(|s|{
            let hints=cues(s).into_iter().take_while(|v|{
                if v.len()>evidence_room{return false}
                evidence_room-=v.len();true
            }).collect::<Vec<_>>();
            let contexts=if labels.is_empty(){vec![]}else{version_context(s)};
            let required=self.required_versions(parts,&s.id);
            json!({"id":s.id,"title":s.title,"origin":s.provenance,"kind":s.kind,
                "length":self.data["sources"][&s.id]["characters"],"clues":hints,"version_context":contexts,"required_versions":required,"description":s.desc})
        }).collect::<Vec<_>>();
        let mut budget=47000;
        let mut entries=Vec::new();
        for p in parts{
            let body=field(p,"body");
            let excerpt=body.chars().take(budget).collect::<String>();
            budget=budget.saturating_sub(excerpt.chars().count());
            entries.push(json!({"section":p["section"],"key":p["key"],"sources":p["sources"],
                "body":excerpt,"truncated":excerpt.len()!=body.len()}));
        }
        let remaining=self.missing_examples(&key,parts);
        let result=json!({"key":key,"version_labels":labels,"required_sources":remaining,"domain":parts[0]["domain"],"topic":parts[0]["title"],"chapters":entries,
            "evidence":evidence,"checked":self.data["checks"][&key]["signature"]==sig&&self.data["checks"][&key]["items"].is_object()&&remaining.is_empty()});
        self.opened.insert(key,sig);
        Ok(result)
    }
    pub(super) fn check(&mut self,a:&Value,job:&Job)->Res<Value>{
        let key=self.resolve_topic(&field(a,"key"))?;
        let map=self.families();
        let parts=&map[&key];
        let sig=signature(parts);
        if self.opened.get(&key)!=Some(&sig){
            return Err("请先用 study_topic 回读当前稿，修改章节后也要重新打开。".into())
        }
        let id=field(a,"source");
        if !parts.iter().any(|p|strings(p,"sources").contains(&id)){return Err("请用本专题正文实际引用的来源核验。".into())}
        let decision=text(&materials::chapter_body(&field(a,"answer")),660);
        let boundary=text(&field(a,"boundary"),380);
        let mut unique=BTreeSet::new();
        let queries=strings(a,"queries").into_iter().map(|q|public_name(&q,110))
            .filter(|q|q.chars().count()>=4&&unique.insert(q.clone())).take(4).collect::<Vec<_>>();
        if queries.is_empty()||decision.chars().count()<8||boundary.chars().count()<5{
            return Err("请给出日常问法、依正文可回答的判断和不能据此断言的边界。".into())
        }
        let labels=self.required_versions(parts,&id);
        let context=public_name(&field(a,"version_scope"),460);
        if !labels.is_empty()&&(!labels.is_subset(&versions(&context))||context.chars().count()<10){
            return Err(format!("请核对每个版本标签对应什么对象。填 version_scope，原样保留标签，并注明各自是产品、文件、协议、硬件还是文档等。若未知直接写明。需包含 {}",labels.into_iter().collect::<Vec<_>>().join("、")))
        }
        let anchor=field(a,"anchor");
        let (offset,end)=if let Some(q)=id.strip_prefix('Q').and_then(|n|n.parse::<usize>().ok()).and_then(|i|i.checked_sub(1)){
            let raw=&self.data["questions"][q];
            if raw["type"]!="question"{return Err("授权记录不能用于判断。".into())}
            literal(&field(raw,"answer"),&anchor).ok_or("原文定位失败，请核对访谈原话。")?
        }else{
            let src=self.library.sources.get(&id).ok_or("来源未在目录中。")?;
            if !src.approved||src.index_only{return Err("目录不能充当原文依据。".into())}
            let spans=self.reread.get(&id).ok_or("请用 study_read 重读包含依据的片段。")?;
            let body=src.body.as_deref().unwrap_or("");
            spans.iter().find_map(|(a,b)|{
                let part=body.chars().skip(*a).take(b-a).collect::<String>();
                literal(&part,&anchor).map(|(l,r)|(l+a,r+a))
            }).ok_or("原文定位失败，请用 study_read 查询该来源中的连续原文，勿改写。")?
        };
        // Save the span and a digest. Never export the original excerpt.
        let mut samples=if self.data["checks"][&key]["signature"]==sig{
            self.data["checks"][&key]["items"].clone()
        }else{json!({})};
        let required=self.missing_examples(&key,parts);
        if !required.is_empty()&&!required.contains(&id)&&samples[&id].is_null(){
            return Err(format!("请优先核对此专题的不同关键来源。待核对 {}",required.join("、")))
        }
        samples[&id]=json!({"source":id,"span":[offset,end],"digest":evidence::digest(anchor.as_bytes()),
            "queries":queries,"answer":decision,"boundary":boundary,"version_scope":context});
        let record=json!({"domain":parts[0]["domain"],"topic":parts[0]["title"],"signature":sig,"items":samples});
        self.data["checks"][&key]=record;
        self.sync(job)?;
        let remaining=self.missing_examples(&key,&self.families()[&key]);
        Ok(json!({"saved":true,"required_sources":remaining,"review":self.audit_counts()}))
    }
    pub(super) fn validate_audit(&self)->Res<()>{
        let waiting=self.unassigned().len();
        let unchecked=self.checklist().into_iter().filter(|x|x["checked"]!=true)
            .map(|x|field(&x,"topic")).collect::<Vec<_>>();
        if waiting>0||!unchecked.is_empty(){
            return Err(format!("还有 {waiting} 份来源未说明去向，{} 个专题需要核对。请调用 study_pending。待核对专题包括 {}。",
                unchecked.len(),unchecked.into_iter().take(6).collect::<Vec<_>>().join("、")))
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn versions_keep_their_subjects_and_do_not_match_substrings(){
        let v=versions("client V4；version 12.0，格式v6.3.x；snapshot rev 7. filename env9");
        assert_eq!(v.into_iter().collect::<Vec<_>>(),vec!["v12.0","v4","v6.3","v7"]);
        let old=json!({"title":"format","body":"v5 是文件格式"});
        let new=json!({"title":"client","body":"v7 客户端读取 v5 格式"});
        assert!(scope_labels(&[&old]).is_empty());
        assert_eq!(scope_labels(&[&new]).len(),2)
    }
    #[test]fn technical_cues_are_not_domain_names(){
        assert_eq!(case_pressure("Release calendar: the old meetings were removed."),0);
        assert!(case_pressure("The user confirmed version B. Measured 11 units instead of 7 units.")>0);
        assert!(case_pressure("本人确认复测为 20 秒，撤回 15 秒。")>0);
    }
    #[test]fn source_spans_count_unicode_and_reject_invention(){
        assert_eq!(literal("测量记录\nΔt=2 μs","Δt=2 μs"),Some((5,12)));
        assert_eq!(literal("初步设想，未确认","已在现场确认"),None);
    }
    #[test]fn proof_invalidated_by_edits_and_not_navigation(){
        let row=json!({"key":"a","section":"SKILL","hash":"old","sources":["sample"]});
        let mut new=row.clone();
        new["hash"]=json!("updated");
        assert_ne!(signature(&[&row]),signature(&[&new]));
        assert!(subject(&row));
        assert!(!subject(&json!({"section":"OVERVIEW"})))
    }
}
