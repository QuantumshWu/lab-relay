//! Instance-local choices. Never derive permissions or model parameters from a chat request.
use serde_json::{json,Value};
use std::{process::Command,fs,io::Read,sync::Mutex,time::{Duration,Instant}};

fn name(s:&str)->bool {
    s.len()<=96 && s.as_bytes().first().is_none_or(u8::is_ascii_alphanumeric)
        && s.bytes().all(|c|c.is_ascii_alphanumeric()||b"._-".contains(&c))
}

/// Claude Code also lists names such as sonnet[1m] and those of other providers.
fn model_name(s:&str)->bool{
    s.len()<=96 && s.as_bytes().first().is_none_or(u8::is_ascii_alphanumeric)
        && s.bytes().all(|c|c.is_ascii_alphanumeric()||b"._-[]:/@".contains(&c))
}

/// The name of a model as a service has it: of what such names are made, and nothing else.
pub fn service_model(s:&str)->bool{
    !s.is_empty()&&s.len()<=200&&s.starts_with(|c:char|c.is_ascii_alphanumeric()||c=='~')
        &&s.bytes().all(|c|c.is_ascii_alphanumeric()||b"._-:/@~+=".contains(&c))
}
pub fn validate(kind:&str,v:&Value)->Result<Value,String>{
    let get=|k:&str|v[k].as_str().unwrap_or("");
    if kind=="api"{
        // The name as the service has it. Claude Code leaves its own mark for a long window away before it asks, and so it is here.
        let model=get("model").trim();
        let model=model.strip_suffix("[1m]").or_else(||model.strip_suffix("[1M]")).unwrap_or(model).trim_end();
        if !service_model(model){return Err("请填写这家服务的模型名。".into())}
        // How much the model takes at once, in tokens, where its service has said so. Claude Code sums up in time for that (source.rs).
        let context=match &v["context"]{Value::Null=>0,n=>n.as_u64().filter(|n|*n<=9_999_000).ok_or("上下文长度不对：它应当是这家服务给出的 token 数。")?};
        let mut p=json!({"model":model,"effort":"","access":"","speed":""});
        if context>0{p["context"]=json!(context)}
        return Ok(p)
    }
    let (model,effort,access,speed)=(get("model"),get("effort"),get("access"),get("speed"));
    let valid=match kind{
        "codex"=>matches!(access,""|"full"|"workspace"|"readonly"|"inherit"),
        "claude"=>matches!(access,""|"auto"|"manual"|"acceptEdits"|"inherit") && matches!(speed,""|"standard"|"fast"),
        _=>false
    };
    // Which levels and speeds there are is up to the client. Its own list decides in selection().
    if !valid||!name(effort)||!name(speed)||!(if kind=="claude"{model_name(model)}else{name(model)}){return Err("请重新选择此客户端支持的模型、权限和速度。".into())}
    Ok(json!({"model":model,"effort":effort,"access":access,"speed":speed}))
}

/// The models of both clients, as the clients themselves list them.
pub fn models(custom:&str,fresh:bool)->Value{
    json!({"codex":codex_models(),"claude":claude_models(custom,fresh)})
}
fn claude_models(custom:&str,fresh:bool)->Vec<Value>{
    static SEEN:Mutex<Option<(String,Instant,Vec<Value>)>>=Mutex::new(None);
    let mut seen=SEEN.lock().unwrap_or_else(|e|e.into_inner());
    if !fresh && let Some((path,at,list))=seen.as_ref() && path==custom && at.elapsed()<Duration::from_secs(600){return list.clone()}
    let list=crate::clients::claude_catalog(custom).map(|v|claude_list(&v)).unwrap_or_default();
    if !list.is_empty(){*seen=Some((custom.to_owned(),Instant::now(),list.clone()));}
    list
}
/// The short name is stored, so a robot follows the newest version of it. The label names the version it stands for now.
fn claude_list(models:&Value)->Vec<Value>{
    models.as_array().into_iter().flatten().take(40).filter_map(|m|{
        let text=|k:&str|m[k].as_str().unwrap_or("");
        let (value,title,id)=(text("value"),text("displayName"),text("resolvedModel"));
        if value.is_empty()||!model_name(value){return None}
        let version=text("description").split(" · ").next().filter(|s|s.len()>title.len()&&s.len()<48&&s.starts_with(title));
        // The id is only added to a name that does not say the version: claude-opus-5-6 is 5.6.
        let number=id.split(|c:char|!c.is_ascii_alphanumeric()).filter(|s|matches!(s.len(),1..=2)&&s.bytes().all(|b|b.is_ascii_digit())).collect::<Vec<_>>().join(".");
        let id_too=number.is_empty()||!title.contains(&number);
        let label=version.map(str::to_owned).unwrap_or_else(||[title,if id_too{id}else{""}].iter().filter(|s|!s.is_empty()).copied().collect::<Vec<_>>().join(" · "));
        let efforts=m["supportedEffortLevels"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|s|name(s)).collect::<Vec<_>>();
        Some(json!({"model":if value=="default"{""}else{value},"id":id,"label":label.chars().take(80).collect::<String>(),
            "efforts":efforts,"speeds":if m["supportsFastMode"]==true{json!(["fast"])}else{json!([])}}))
    }).collect()
}
fn codex_models()->Vec<Value>{
    let data=crate::materials::home("codex").and_then(|home|fs::File::open(home.join("models_cache.json")).ok())
        .and_then(|file|serde_json::from_reader::<_,Value>(file.take(8*1024*1024)).ok())
        .filter(|v|v["models"].as_array().is_some_and(|a|a.iter().any(|m|m["visibility"]=="list")))
        .or_else(crate::clients::bundled_catalog).unwrap_or(Value::Null);
    codex_list(&data,crate::clients::own_model().as_deref())
}
/// `own` is the model in the settings of this PC. Without one Codex takes the model it puts first. That entry has no name here.
fn codex_list(data:&Value,own:Option<&str>)->Vec<Value>{
    let entries=data["models"].as_array().into_iter().flatten().filter(|m|m["visibility"]=="list").take(80)
        .filter(|m|m["slug"].as_str().is_some_and(|s|name(s)&&!s.is_empty())).collect::<Vec<_>>();
    let entry=|m:&Value,model:&Value|{
        let values=|key:&str,k:&str|m[key].as_array().into_iter().flatten().filter_map(|x|x[k].as_str())
            .filter(|s|name(s)).take(16).collect::<Vec<_>>();
        json!({"model":model,"id":m["slug"],"efforts":values("supported_reasoning_levels","effort"),"speeds":values("service_tiers","id")})
    };
    let first=match own{
        Some(own)=>entries.iter().find(|m|m["slug"]==own),
        None=>entries.iter().min_by_key(|m|m["priority"].as_i64().unwrap_or(i64::MAX)),
    };
    first.map(|m|entry(m,&json!(""))).into_iter().chain(entries.iter().map(|m|entry(m,&m["slug"]))).collect()
}

pub fn selection(kind:&str,custom:&str,v:&Value)->Result<Value,String>{
    let p=validate(kind,v)?;
    // Which models a service has, only the service knows.
    if kind=="api"||["model","effort","speed"].iter().all(|k|p[*k]==""){return Ok(p)}
    fits(kind,p,&if kind=="codex"{codex_models()}else{claude_models(custom,false)})
}
/// Only what the client itself lists for the model.
fn fits(kind:&str,mut p:Value,options:&[Value])->Result<Value,String>{
    let Some(item)=options.iter().find(|m|m["model"]==p["model"]||m["model"]!=""&&m["id"]==p["model"]) else{
        // Without a list, and for a model that only the settings of this PC name, the client judges itself.
        return if p["model"]==""||kind=="claude"&&options.is_empty(){Ok(p)}else{Err("此模型不在当前客户端的列表中，请重新选择。".into())}
    };
    p["model"]=item["model"].clone();
    let lists=|key:&str,v:&Value|item[key].as_array().is_some_and(|a|a.contains(v));
    if p["effort"]!=""&&!lists("efforts",&p["effort"])||p["speed"]!=""&&p["speed"]!="standard"&&!lists("speeds",&p["speed"]){
        return Err("该模型不支持所选强度或速度，请重新选择。".into())
    }
    Ok(p)
}

pub fn codex(params:&mut Value,p:&Value){
    match p["access"].as_str(){
        Some("full")=>{params["sandbox"]=json!("danger-full-access");params["approvalPolicy"]=json!("never");}
        Some("workspace")=>{params["sandbox"]=json!("workspace-write");params["approvalPolicy"]=json!("on-request");}
        Some("readonly")=>{params["sandbox"]=json!("read-only");params["approvalPolicy"]=json!("on-request");}
        _=>{}
    }
    for (key,k) in [("model","model"),("speed","serviceTier")]{
        if let Some(v)=p[key].as_str().filter(|s|!s.is_empty()){
            params[k]=if v=="standard"&&key=="speed"{Value::Null}else{json!(v)};
        }
    }
    if let Some(v)=p["effort"].as_str().filter(|s|!s.is_empty()){
        params["config"]["model_reasoning_effort"]=json!(v);
    }
}

/// The thinking level of a step in a chat, where nothing is handed to helpers. Codex's Ultra and Persistent are ways to work
/// with helpers of its own: alone, the newest models think less with them than with Max, or not at all.
/// `quick` is a question beside the conversation. It needs no long thinking, unless it says itself how deep (`named`), like the
/// one with which Claude Code asks at the end of a round whether the goal is reached. It never thinks deeper than the chat.
pub fn alone<'a>(effort:&'a str,quick:bool,named:Option<&'a str>)->&'a str{
    let chosen=match effort{"ultra"|"persistent"=>"max",e=>e};
    if chosen.is_empty()||!quick{return chosen}
    let rank=|e:&str|LEVELS.iter().position(|l|*l==e);
    match named.and_then(|n|Some((n,rank(n)?,rank(chosen)?))){Some((n,a,b)) if a<=b=>n,Some(_)=>chosen,None=>"low"}
}
const LEVELS:[&str;6]=["minimal","low","medium","high","xhigh","max"];
/// What a step in a chat is asked with. A model without a choice of levels keeps its own way.
pub fn chat(p:&Value,quick:bool,named:Option<&str>)->Value{
    let mut p=if p.is_object(){p.clone()}else{json!({})};
    p["effort"]=json!(alone(p["effort"].as_str().unwrap_or(""),quick,named));
    p["quick"]=json!(quick);
    p["named"]=json!(named);
    p
}
pub fn command(cmd:&mut Command,kind:&str,p:&Value,operator:bool){
    let get=|k:&str|p[k].as_str().filter(|s|!s.is_empty());
    if kind=="claude"{
        if let Some(model)=get("model"){cmd.args(["--model",model]);}
        if let Some(e)=get("effort"){cmd.args(["--effort",e]);}
        if let Some(speed)=get("speed"){cmd.arg("--settings").arg(json!({"fastMode":speed=="fast"}).to_string());}
        if operator && let Some(mode)=get("access").filter(|m|*m!="inherit"){cmd.args(["--permission-mode",mode]);}
    }else{
        for (key,config) in [("model","model"),("effort","model_reasoning_effort"),("speed","service_tier")]{
            if let Some(v)=get(key) && !(key=="speed"&&v=="standard"){
                cmd.arg("-c").arg(format!("{config}={}",json!(v)));
            }
        }
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn a_model_of_a_service_has_the_name_that_the_service_gives_it(){
        let named=|name:&str|validate("api",&json!({"model":name,"effort":"high","access":"full","speed":"fast"}));
        assert_eq!(named(" some-model-v2[1m] ").unwrap(),json!({"model":"some-model-v2","effort":"","access":"","speed":""}));
        for name in ["~vendor/model-latest","vendor/model-3.5:beta","model@20260101","Org/Model-72B","model[1M]"]{
            assert_eq!(named(name).unwrap()["model"],name.trim_end_matches("[1M]"),"{name}");
        }
        for odd in [""," ","[1m]","--model","-m","two words","模型","a\"b","a;b","a[2m]"]{assert!(named(odd).is_err(),"{odd}");}
        // How much it takes at once, if the owner has said so: a whole number of tokens. A program of this PC knows that itself.
        let sized=|n:Value|validate("api",&json!({"model":"m","context":n}));
        assert_eq!(sized(json!(128000)).unwrap(),json!({"model":"m","effort":"","access":"","speed":"","context":128000}));
        assert!(sized(json!(0)).unwrap().get("context").is_none()&&sized(Value::Null).unwrap().get("context").is_none());
        assert_eq!(sized(json!(9_999_000)).unwrap()["context"],9_999_000);
        // The window takes thousands, at most four digits of them: a number that was copied in tokens does not pass for a thousand times as much.
        for odd in [json!(-1),json!(1.5),json!("128000"),json!(9_999_001),json!(128_000_000),json!(true),json!([128000])]{assert!(sized(odd.clone()).is_err(),"{odd}");}
        assert!(validate("claude",&json!({"model":"opus","context":128000})).unwrap().get("context").is_none());
        // Which models there are, only the service knows.
        assert_eq!(selection("api","https://api.example.com",&json!({"model":"any-name"})).unwrap()["model"],"any-name");
        assert!(selection("api","",&json!({})).is_err());
    }
    #[test] fn scope(){
        let p=validate("codex",&json!({"model":"gpt-test","effort":"high","access":"full","speed":"priority"})).unwrap();
        let mut params=json!({});codex(&mut params,&p);
        assert_eq!(params["sandbox"],"danger-full-access");
        assert_eq!(params["approvalPolicy"],"never");
        assert_eq!(params["config"]["model_reasoning_effort"],"high");
        assert_eq!(params["serviceTier"],"priority");
        assert!(validate("claude",&p).is_err());
        assert!(validate("codex",&json!({"model":"--config"})).is_err());
        let mut cmd=Command::new("codex");command(&mut cmd,"codex",&p,false);
        assert!(!format!("{cmd:?}").contains("full"));
        for bad in [json!({"model":"--model"}),json!({"model":"a b"}),json!({"model":"opus","effort":"-x"}),json!({"model":"opus","speed":"priority"})]{
            assert!(validate("claude",&bad).is_err(),"{bad}");
        }
        assert_eq!(validate("claude",&json!({"model":"sonnet[1m]"})).unwrap()["model"],"sonnet[1m]");
        let p=validate("claude",&json!({"model":"opus","effort":"high","access":"auto","speed":"fast"})).unwrap();
        let mut cmd=Command::new("claude");command(&mut cmd,"claude",&p,true);
        assert!(format!("{cmd:?}").contains("--permission-mode"));
        let mut cmd=Command::new("claude");command(&mut cmd,"claude",&p,false);
        assert!(!format!("{cmd:?}").contains("--permission-mode"));
        assert!(format!("{cmd:?}").contains("fastMode"));
    }
    #[test] fn a_chat_thinks_as_deep_as_the_choice_says(){
        let level=|e:&str,quick:bool,named:Option<&str>|chat(&json!({"effort":e}),quick,named)["effort"].as_str().unwrap().to_owned();
        for (chosen,sent) in [("","") ,("low","low"),("xhigh","xhigh"),("max","max"),("ultra","max"),("persistent","max")]{
            assert_eq!(level(chosen,false,None),sent);
            assert_eq!(level(chosen,true,None),if chosen.is_empty(){""}else{"low"});
            assert_eq!(level(chosen,false,Some("low")),sent);
        }
        // A question beside the conversation that says how deep: so deep, but never deeper than the chat.
        for (chosen,named,sent) in [("high","medium","medium"),("max","medium","medium"),("ultra","xhigh","xhigh"),("low","medium","low"),("high","max","high"),("","medium",""),("high","deep","low")]{
            assert_eq!(level(chosen,true,Some(named)),sent,"{chosen} {named}");
        }
        assert_eq!(chat(&Value::Null,false,None)["effort"],"");
    }
    #[test] fn levels_and_speeds_come_from_the_client(){
        let model=|slug:&str,priority:u8,levels:&[&str],tiers:&[&str]|json!({"slug":slug,"visibility":"list","priority":priority,
            "supported_reasoning_levels":levels.iter().map(|l|json!({"effort":l})).collect::<Vec<_>>(),"service_tiers":tiers.iter().map(|t|json!({"id":t})).collect::<Vec<_>>()});
        // Names that this program has never heard of count as well.
        let data=json!({"models":[model("old",7,&["low","high"],&[]),model("new",1,&["low","max","beyond"],&["priority","warp"])]});
        let first=|own:Option<&str>|codex_list(&data,own).into_iter().find(|m|m["model"]=="").map(|m|m["id"].clone());
        assert_eq!((first(None),first(Some("old")),first(Some("elsewhere"))),(Some(json!("new")),Some(json!("old")),None));
        let try_=|own:Option<&str>,v:Value|fits("codex",validate("codex",&v).unwrap(),&codex_list(&data,own)).is_ok();
        assert!(try_(None,json!({"model":"new","effort":"beyond","speed":"warp"}))&&try_(None,json!({"effort":"beyond"})));
        assert!(!try_(Some("old"),json!({"effort":"beyond"}))&&!try_(None,json!({"model":"old","effort":"max"}))&&!try_(None,json!({"model":"gone"})));
        assert!(try_(Some("elsewhere"),json!({"effort":"beyond"})));
        assert!(validate("codex",&json!({"effort":"high\" x"})).is_err()&&validate("codex",&json!({"speed":"a b"})).is_err());
        assert_eq!(chat(&json!({"effort":"beyond"}),false,None)["effort"],"beyond");
        let list=claude_list(&json!([{"value":"opus","displayName":"Opus","supportedEffortLevels":["low","max"]}]));
        let try_=|v:Value|fits("claude",validate("claude",&v).unwrap(),&list).is_ok();
        assert!(try_(json!({"model":"opus","effort":"max"}))&&!try_(json!({"model":"opus","effort":"ultra"}))&&!try_(json!({"model":"opus","speed":"fast"})));
    }
    #[test] fn claude_names_come_from_the_client(){
        let list=claude_list(&json!([
            {"value":"default","resolvedModel":"claude-opus-5-6","displayName":"Default (recommended)","description":"Use the default model (currently Opus 5.6) · $4","supportedEffortLevels":["low","max"]},
            {"value":"opus","resolvedModel":"claude-opus-5-6","displayName":"Opus","description":"Opus 5.6 · For complex work","supportedEffortLevels":["low","max"]},
            {"value":"fable","resolvedModel":"claude-fable-5-2","displayName":"Fable","description":"Fable 5.2 · For","supportsFastMode":true},
            {"value":"sonnet[1m]","resolvedModel":"claude-sonnet-5-6[1m]","displayName":"Sonnet (1M context)","description":"For long sessions"},
            {"value":"haiku","resolvedModel":"claude-haiku-5-5-20261001","displayName":"Haiku 5.5","description":"Fastest for quick answers"},
            {"value":"--bad","displayName":"Bad"},{"displayName":"No value"}]));
        assert_eq!(list.iter().map(|m|(m["model"].as_str().unwrap(),m["label"].as_str().unwrap())).collect::<Vec<_>>(),
            [("","Default (recommended) · claude-opus-5-6"),("opus","Opus 5.6"),("fable","Fable 5.2"),("sonnet[1m]","Sonnet (1M context) · claude-sonnet-5-6[1m]"),("haiku","Haiku 5.5")]);
        assert!(list[1]["efforts"]==json!(["low","max"])&&list[1]["speeds"]==json!([])&&list[2]["speeds"]==json!(["fast"]));
        assert!(claude_list(&Value::Null).is_empty());
    }
}
