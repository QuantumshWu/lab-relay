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

pub fn validate(kind:&str,v:&Value)->Result<Value,String>{
    let get=|k:&str|v[k].as_str().unwrap_or("");
    let (model,effort,access,speed)=(get("model"),get("effort"),get("access"),get("speed"));
    let valid=match kind{
        "codex"=>matches!(access,""|"full"|"workspace"|"readonly"|"inherit") && matches!(speed,""|"priority"|"ultrafast"|"standard")
            && matches!(effort,""|"none"|"minimal"|"low"|"medium"|"high"|"xhigh"|"max"|"ultra"|"persistent"),
        "claude"=>matches!(access,""|"auto"|"manual"|"acceptEdits"|"inherit") && matches!(speed,""|"standard"|"fast") && name(effort),
        _=>false
    };
    if !valid||!(if kind=="claude"{model_name(model)}else{name(model)})||crate::workspace::looks_private(model){return Err("请重新选择此客户端支持的模型、权限和速度。".into())}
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
    let list=crate::model::claude_catalog(custom).map(|v|claude_list(&v)).unwrap_or_default();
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
    let mut result=vec![];
    let data=crate::materials::home("codex").and_then(|home|fs::File::open(home.join("models_cache.json")).ok())
        .and_then(|file|serde_json::from_reader::<_,Value>(file.take(8*1024*1024)).ok())
        .filter(|v|v["models"].as_array().is_some_and(|a|a.iter().any(|m|m["visibility"]=="list")))
        .or_else(crate::model::bundled_catalog).unwrap_or(Value::Null);
    if let Some(entries)=data["models"].as_array(){
        for m in entries.iter().filter(|m|m["visibility"]=="list").take(80){
            let Some(id)=m["slug"].as_str().filter(|s|name(s)&&!s.is_empty()) else{continue};
            let values=|key:&str,k:&str|m[key].as_array().into_iter().flatten().filter_map(|x|x[k].as_str())
                .filter(|s|name(s)).take(16).collect::<Vec<_>>();
            result.push(json!({"model":id,"efforts":values("supported_reasoning_levels","effort"),
                "speeds":values("service_tiers","id")}));
        }
    }
    result
}

pub fn selection(kind:&str,custom:&str,v:&Value)->Result<Value,String>{
    let mut p=validate(kind,v)?;
    if p["model"]!=""{
        let options=if kind=="codex"{codex_models()}else{claude_models(custom,false)};
        // Without a list Claude Code judges the name itself.
        if kind=="claude"&&options.is_empty(){return Ok(p)}
        let item=options.iter().find(|m|m["model"]==p["model"]||m["model"]!=""&&m["id"]==p["model"])
            .ok_or("此模型不在当前客户端的列表中，请重新选择。")?;
        p["model"]=item["model"].clone();
        if kind=="claude"{return Ok(p)}
        if p["effort"]!="" && !item["efforts"].as_array().is_some_and(|a|a.contains(&p["effort"])) ||
           p["speed"]!="" && p["speed"]!="standard" && !item["speeds"].as_array().is_some_and(|a|a.contains(&p["speed"])){
            return Err("该模型不支持所选强度或速度，请重新选择。".into())
        }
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

/// For a question that needs no long thinking. A model without such a choice keeps its own way.
pub fn brief(p:&Value)->Value{
    let mut p=p.clone();
    if p["effort"].as_str().is_some_and(|s|!s.is_empty()){p["effort"]=json!("low")}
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
