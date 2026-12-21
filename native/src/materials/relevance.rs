//! Use project records as evidence for automatically including other tools.
//! A skill install, command alias or agent default is not evidence of use.
//! This filter runs before any model or checkpoint sees the source catalog.
use serde_json::Value;
use std::collections::{HashSet,HashMap};
use super::clean_excerpt;

fn s<'a>(v:&'a Value,k:&str)->&'a str{v[k].as_str().unwrap_or("")}
fn has(t:&str,words:&[&str])->bool{words.iter().any(|x|t.contains(x))}
// A project record can stand on its own, even if no other note links it.
// Look for provenance and validation, not a list of familiar lab subjects.
fn firsthand(t:&str)->bool{
    let author=has(t,&["我们","本项目","本装置","课题组","本实验室","我用","我发现","我决定","我实测","we used","we found","we measured","our setup","our lab","this project"]);
    let evidence=has(t,&["实测","复测","校准","标定","测得","推导","仿真","实验","排障","误差","成功判据","修正","验证","代入","结果","判据","边界条件","calibrat","verified","measured","validated","criterion","convergence","tolerance","protocol","obtained","derived"]);
    let procedure=has(t,&["适用条件","停止条件","不适用","校准步骤","验收标准","适用范围","误差范围","stop when","repeatability","troubleshoot"]);
    evidence&&(author||procedure&&t.contains(|c:char|c.is_ascii_digit()))
}
fn helper(x:&Value)->bool{
    let loc=s(x,"location").to_ascii_lowercase();
    x["kind"]=="skill"||matches!(loc.as_str(),"agents.md"|"claude.md")||loc.starts_with("rules/")
}

// Match a distinctive skill identifier or several subject terms in the SAME
// record. Avoid unioning common words across a large, unrelated library.
fn words(t:&str)->HashSet<String>{
    let mut result=HashSet::new();
    let mut latin=String::new();
    let mut han=Vec::new();
    for c in t.chars().chain(std::iter::once(' ')){
        if c.is_ascii_alphanumeric(){
            if latin.len()<50{latin.push(c.to_ascii_lowercase())}
        }else if !latin.is_empty(){
            let word=std::mem::take(&mut latin);
            if (word.len()>=5||word.len()>=3&&word.contains(|ch:char|ch.is_ascii_digit()))&&
               word.len()<40&&!matches!(word.as_str(),"these"|"using"|"which"|"should"|"before"|"after"|"without"|"about"|"please"|"through"|"instructions"|"command"|"support"|"codex"|"claude"|"skill"|"skills"|"agent"|"project"|"check"|"units"|"steps"|"output"|"input"|"files"|"template"|"system"|"always"|"default"|"create"|"verify"|"first"|"document"|"memory"|"research"|"workflow"|"report"|"python"|"windows"|"based"|"local"|"version"|"result"|"results"|"table"|"guide"|"error"|"other"|"works"|"tools"|"where"|"value"|"model"|"notes"|"example"|"start"|"update"|"worksheets"|"write"|"tests"){
                result.insert(word);
            }
        }
        if ('\u{3400}'..='\u{9fff}').contains(&c){
            han.push(c);
            if han.len()>=3{
                let w=han[han.len()-3..].iter().collect::<String>();
                if !matches!(w.as_str(),"工作流"|"使用时"|"实验室"|"如何使"|"何使用"|"的时候"|"请使用"|"生成的"|"文件夹"|"自动化"|"的流程"|"工具的"|"的使用"|"工作区"|"的项目"|"的文件"){result.insert(w);}
            }
        }else{han.clear()}
    }
    result
}

fn classify(items:&[Value],terms:&[String])->Vec<bool>{
    let mut seen=HashSet::new();
    let mut keep=vec![false;items.len()];
    let mut helpers=vec![];
    for (i,x) in items.iter().enumerate(){
        if helper(x){helpers.push(i);continue}
        let raw=s(x,"body");
        if clean_excerpt(raw,1).is_empty(){continue}
        if seen.insert(s(x,"hash")){keep[i]=true}
    }
    if helpers.is_empty(){return keep}
    let anchored=keep.iter().any(|v|*v);
    let mut pending:HashMap<usize,(String,String,HashSet<String>,HashSet<String>)>=HashMap::new();
    let mut dictionary=HashSet::new();
    for i in helpers{
        let x=&items[i];
        let label=s(x,"title").to_lowercase();
        let loc=s(x,"location").to_lowercase();
        let name=loc.strip_suffix("/skill.md").and_then(|p|p.rsplit('/').next()).unwrap_or("");
        if loc.starts_with("plugins/")||loc.contains("/.system/")||label.starts_with("artifact-template-")||
           name.starts_with("artifact-template-"){continue}
        let body=clean_excerpt(s(x,"body"),7000).to_lowercase();
        if body.is_empty()||!seen.insert(s(x,"hash")){continue}
        if terms.iter().any(|w|label.contains(w)||body.contains(w)||name.contains(w)){
            keep[i]=true;continue
        }
        if loc.starts_with("projects/")||!anchored&&firsthand(&body){keep[i]=true;continue}
        let title=words(&format!("{label} {name}"));
        let mut hints=words(&body);
        hints.extend(title.iter().cloned());
        dictionary.extend(hints.iter().cloned());
        pending.insert(i,(name.to_owned(),label,title,hints));
    }
    if pending.is_empty(){return keep}
    for (i,m) in items.iter().enumerate(){
        if !keep[i]||helper(m){continue}
        let raw=clean_excerpt(s(m,"body"),8_000_000).to_lowercase();
        for block in raw.as_bytes().chunks(16384){
            let part=String::from_utf8_lossy(block);
            let shared:HashSet<_>=words(&part).into_iter().filter(|x|dictionary.contains(x)).collect();
            pending.retain(|&n,(name,label,title,hints)|{
                let named=[&*name,&*label].into_iter().any(|id|id.chars().count()>=4&&
                    (id.contains('-')||id.contains('_')||id.chars().any(|c|!c.is_ascii()))&&part.contains(id.as_str()));
                let headline=shared.intersection(title).count();
                let found=named||headline>0&&shared.intersection(hints).count()>=2;
                if found{keep[n]=true}
                !found
            });
            if pending.is_empty(){return keep}
        }
    }
    keep
}

pub(super) fn select(items:&mut Vec<Value>,terms:&[String])->usize{
    let before=items.len();
    let mut mask=classify(items,terms).into_iter();
    items.retain(|_|mask.next().unwrap_or(false));
    before-items.len()
}
pub(super) fn counts(items:&[Value])->(usize,usize,usize){
    let mut skills=0;let mut memory=0;
    for (x,used) in items.iter().zip(classify(items,&[])){
        if used{if x["kind"]=="skill"{skills+=1}else{memory+=1}}
    }
    (memory,skills,items.len()-memory-skills)
}
