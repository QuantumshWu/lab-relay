//! One policy snapshot, atomically replaced on Windows and mounted read-only
//! in the Feishu gateway. No task container receives the policy directory.
use super::*;
pub(super) const FILE:&str="access/members.json";
const BAD:&str="成员权限配置无效，请重新核对。";

#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub(crate) enum Role {Blocked,Member,Operator,Admin}

pub(super) fn prepare(dir:&Path)->Res<()>{
    fs::create_dir_all(child(dir,"access")?).map_err(io_error)?;
    let dst=child(dir,FILE)?;
    let old=child(dir,"state/labtwin-audience.json")?;
    if !dst.try_exists().map_err(io_error)? && old.try_exists().map_err(io_error)? {
        // A pre-upgrade audience could grant ordinary access only.
        let v:Value=serde_json::from_str(&read(&old)?).map_err(|_|BAD)?;
        if !(v["users"].is_array()&&v["groups"].is_array()&&v["tenant"].is_string()){return Err(BAD.into())}
        let data=json!({"users":v["users"],"groups":v["groups"],"tenant":v["tenant"],
            "blocked":[],"operators":[],"admins":[],"sandbox":true});
        replace(dir,&dst,data.to_string().as_bytes())?;
    }
    Ok(())
}

pub(super) fn editor(data:&Value,base:&[String],owner:Option<String>,revision:String,configured:bool)->Res<Value>{
    let mut v=json!({"base":base,"owner":owner,"revision":revision,"tenant":data["tenant"],
        "sandbox":data["sandbox"]!=false,"configured":configured});
    for k in ["users","groups","operators","admins","blocked"]{
        v[k]=if data[k].is_null(){json!([])}else if data[k].is_array(){data[k].clone()}else{return Err(BAD.into())};
    }
    Ok(v)
}

pub(super) fn validate(out:&mut Value,args:&Value,owner:Option<&str>,app:&str)->Res<()>{
    let mut seen=std::collections::BTreeSet::new();
    for k in ["users","operators","admins","blocked"]{
        for id in out[k].as_array().ok_or(BAD)?{
            let s=id.as_str().ok_or(BAD)?;
            if !user_id(s)||Some(s)==owner||!seen.insert(s){
                return Err("同一成员只能选择一个权限级别，初始 Owner 不能更换或禁用。".into())
            }
        }
    }
    let sandbox=args["sandbox"].as_bool().ok_or(BAD)?;
    let elevated=["admins","operators"].iter().any(|k|out[*k].as_array().is_some_and(|ids|!ids.is_empty()));
    if out["tenant"]!=""&&!seen.is_empty(){return Err("全机构访问会统一设为普通，请先核对个人名单。".into())}
    if owner.is_none() && (!sandbox||elevated){return Err("请先确认机器人所有者。".into())}
    out["sandbox"]=json!(sandbox);
    if let Some(uid)=owner{out["issuer"]=json!(principal_key(app,uid));}
    Ok(())
}

// The desktop reads the authoritative file on *each* command. Neither
// private chats, group IDs nor strings an LLM puts in a tool call confer
// privileges. The application and original local owner must still match.
fn classify(v:&Value,app:&str,pin:&str,actor:&str)->(Role,bool){
    let original=actor==pin;
    let base=if original{Role::Admin}else{Role::Member};
    if pin.is_empty()||v["issuer"]!=pin{return (base,false)}
    let matches=|k:&str| v[k].as_array().is_some_and(|list|list.iter()
        .filter_map(Value::as_str).any(|u|user_id(u)&&principal_key(app,u)==actor));
    if !original&&matches("blocked"){return (Role::Blocked,false)}
    let role=if original||matches("admins"){Role::Admin}
        else if matches("operators"){Role::Operator}else{Role::Member};
    (role,v["sandbox"]==false&&matches!(role,Role::Operator|Role::Admin))
}

pub(crate) fn execution(dir:&Path,actor:&str)->Res<(Role,bool,Option<String>)>{
    let Some(pin)=owner_key(dir)?else{return Ok((Role::Member,false,None))};
    let path=child(dir,FILE)?;
    let v:Value=if path.try_exists().map_err(io_error)?{
        serde_json::from_str(&read(&path)?).map_err(|_|BAD)?
    }else{Value::Null};
    let env=read(&child(dir,SECRET)?)?;
    let app=env.lines().filter_map(assignment).find(|(k,_)|*k=="FEISHU_APP_ID").map(|(_,v)|v).ok_or(BAD)?;
    let (role,machine)=classify(&v,app,&pin,actor);
    Ok((role,machine,Some(pin)))
}

pub(crate) fn machine_enabled(dir:&Path)->bool{
    owner_key(dir).ok().flatten().is_some_and(|key|execution(dir,&key).is_ok_and(|(_,allow,_)|allow))
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn access_follows_person_and_pin_not_room(){
        let key=|name|principal_key("cli_lab",name);
        let root=key("ou_root");
        let mut v=json!({"admins":["ou_admin"],"operators":["ou_exp"],"users":["ou_student"],
            "blocked":["ou_disabled"],"groups":["oc_room"],"tenant":""});
        validate(&mut v,&json!({"sandbox":false}),Some("ou_root"),"cli_lab").unwrap();
        for (who,role,machine) in [("ou_root",Role::Admin,true),("ou_admin",Role::Admin,true),
            ("ou_exp",Role::Operator,true),("ou_student",Role::Member,false),
            ("ou_disabled",Role::Blocked,false),("ou_other",Role::Member,false)]{
            assert_eq!(classify(&v,"cli_lab",&root,&key(who)),(role,machine));
            let mut locked=v.clone();locked["sandbox"]=json!(true);
            assert_eq!(classify(&locked,"cli_lab",&root,&key(who)),(role,false));
        }
        assert_eq!(classify(&v,"cli_lab",&key("ou_next"),&key("ou_admin")),(Role::Member,false));
        assert_eq!(classify(&Value::Null,"cli_lab",&root,&root),(Role::Admin,false));
        v["blocked"]=json!(["ou_root"]);
        assert!(validate(&mut v,&json!({"sandbox":true}),Some("ou_root"),"cli_lab").is_err());
        v["blocked"]=json!(["ou_exp"]);
        assert!(validate(&mut v,&json!({"sandbox":true}),Some("ou_root"),"cli_lab").is_err());
    }
}
