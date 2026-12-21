//! Instance-local choices. Never derive permissions or model parameters from a chat request.
use serde_json::{json,Value};
use std::{process::Command,fs,io::Read};

fn name(s:&str)->bool {
    s.len()<=96 && s.as_bytes().first().is_none_or(u8::is_ascii_alphanumeric)
        && s.bytes().all(|c|c.is_ascii_alphanumeric()||b"._-".contains(&c))
}

pub fn validate(kind:&str,v:&Value)->Result<Value,String>{
    let get=|k:&str|v[k].as_str().unwrap_or("");
    let (model,effort,access,speed)=(get("model"),get("effort"),get("access"),get("speed"));
    let valid=match kind{
        "codex"=>matches!(access,""|"full"|"workspace"|"readonly"|"inherit") && matches!(speed,""|"priority"|"ultrafast"|"standard")
            && matches!(effort,""|"none"|"minimal"|"low"|"medium"|"high"|"xhigh"|"max"|"ultra"|"persistent"),
        "claude"=>matches!(access,""|"auto"|"manual"|"acceptEdits"|"inherit") && matches!(model,""|"opus"|"sonnet"|"haiku"|"fable")
            && (matches!(speed,""|"standard")||speed=="fast"&&matches!(model,"opus"|"fable"))
            && matches!(effort,""|"low"|"medium"|"high"|"xhigh"|"max"),
        _=>false
    };
    if !valid||!name(model)||crate::workspace::looks_private(model){return Err("请重新选择此客户端支持的模型、权限和速度。".into())}
    Ok(json!({"model":model,"effort":effort,"access":access,"speed":speed}))
}

pub fn models()->Value{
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
    json!(result)
}

pub fn selection(kind:&str,v:&Value)->Result<Value,String>{
    let p=validate(kind,v)?;
    if kind=="codex" && p["model"]!=""{
        let options=models();
        let item=options.as_array().into_iter().flatten().find(|m|m["model"]==p["model"])
            .ok_or("此模型不在当前客户端的列表中，请重新选择。")?;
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
        assert!(validate("claude",&json!({"model":"sonnet","speed":"fast"})).is_err());
        assert!(validate("claude",&json!({"model":"arbitrary"})).is_err());
        let p=validate("claude",&json!({"model":"opus","effort":"high","access":"auto","speed":"fast"})).unwrap();
        let mut cmd=Command::new("claude");command(&mut cmd,"claude",&p,true);
        assert!(format!("{cmd:?}").contains("--permission-mode"));
        let mut cmd=Command::new("claude");command(&mut cmd,"claude",&p,false);
        assert!(!format!("{cmd:?}").contains("--permission-mode"));
        assert!(format!("{cmd:?}").contains("fastMode"));
    }
}
