//! One policy snapshot, atomically replaced on Windows and mounted read-only
//! in the Feishu gateway. No task container receives the policy directory.
use super::*;
pub(super) const FILE:&str="access/members.json";
const BAD:&str="成员权限配置无效，请重新核对。";

#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub(crate) enum Role {Blocked,Member,Operator,Admin}
/// What somebody may use on this PC: nothing, the prepared programs, or everything as if sitting in front of it.
#[derive(Clone,Copy,PartialEq,Eq,PartialOrd,Ord,Debug)]
pub(crate) enum Reach {Nothing,Programs,All}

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

fn load(dir:&Path)->Res<Option<Value>>{
    let path=child(dir,FILE)?;
    if !path.try_exists().map_err(io_error)?{return Ok(None)}
    serde_json::from_str::<Value>(&read(&path)?).ok().filter(Value::is_object).map(Some).ok_or_else(||BAD.into())
}
/// Members for experiments whose level still means the prepared programs only: their list was saved before 1.7.8.
fn held(v:&Value)->usize{
    if v["computer"]!=true&&v["sandbox"]==false{v["operators"].as_array().map_or(0,Vec::len)}else{0}
}
pub(super) fn limited(dir:&Path)->usize{load(dir).ok().flatten().map_or(0,|v|held(&v))}
/// The yes to an update covers what the levels mean in the new version. Says how many members can do more from now on.
pub(super) fn widen(dir:&Path)->Res<usize>{
    let Some(mut v)=load(dir)? else{return Ok(0)};
    let n=held(&v);
    if n>0{v["computer"]=json!(true);replace(dir,&child(dir,FILE)?,v.to_string().as_bytes())?;}
    Ok(n)
}

pub(super) fn editor(data:&Value,base:&[String],owner:Option<String>,revision:String,configured:bool)->Res<Value>{
    let mut v=json!({"base":base,"owner":owner,"revision":revision,"tenant":data["tenant"],
        "sandbox":data["sandbox"]!=false,"computer":data["computer"]==true,"configured":configured});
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
    // The owner has seen what the level for experiments means since 1.7.8. Before, it was the prepared programs only.
    out["computer"]=json!(true);
    if let Some(uid)=owner{out["issuer"]=json!(principal_key(app,uid));}
    Ok(())
}

// The desktop reads the authoritative file on *each* command. Neither
// private chats, group IDs nor strings an LLM puts in a tool call confer
// privileges. The application and original local owner must still match.
fn classify(v:&Value,app:&str,pin:&str,actor:&str)->(Role,Reach){
    let original=actor==pin;
    let base=if original{Role::Admin}else{Role::Member};
    if pin.is_empty()||v["issuer"]!=pin{return (base,Reach::Nothing)}
    let matches=|k:&str| v[k].as_array().is_some_and(|list|list.iter()
        .filter_map(Value::as_str).any(|u|user_id(u)&&principal_key(app,u)==actor));
    if !original&&matches("blocked"){return (Role::Blocked,Reach::Nothing)}
    let role=if original||matches("admins"){Role::Admin}
        else if matches("operators"){Role::Operator}else{Role::Member};
    let reach=if v["sandbox"]!=false{Reach::Nothing}else{match role{
        Role::Admin=>Reach::All,
        Role::Operator=>if v["computer"]==true{Reach::All}else{Reach::Programs},
        _=>Reach::Nothing
    }};
    (role,reach)
}

pub(crate) fn execution(dir:&Path,actor:&str)->Res<(Role,Reach,Option<String>)>{
    let Some(pin)=owner_key(dir)?else{return Ok((Role::Member,Reach::Nothing,None))};
    let v=load(dir)?.unwrap_or(Value::Null);
    let env=read(&child(dir,SECRET)?)?;
    let app=env.lines().filter_map(assignment).find(|(k,_)|*k=="FEISHU_APP_ID").map(|(_,v)|v).ok_or(BAD)?;
    let (role,reach)=classify(&v,app,&pin,actor);
    Ok((role,reach,Some(pin)))
}

pub(crate) fn machine_enabled(dir:&Path)->bool{
    owner_key(dir).ok().flatten().is_some_and(|key|execution(dir,&key).is_ok_and(|(_,reach,_)|reach>Reach::Nothing))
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
        for (who,role,reach) in [("ou_root",Role::Admin,Reach::All),("ou_admin",Role::Admin,Reach::All),
            ("ou_exp",Role::Operator,Reach::All),("ou_student",Role::Member,Reach::Nothing),
            ("ou_disabled",Role::Blocked,Reach::Nothing),("ou_other",Role::Member,Reach::Nothing)]{
            assert_eq!(classify(&v,"cli_lab",&root,&key(who)),(role,reach));
            let mut locked=v.clone();locked["sandbox"]=json!(true);
            assert_eq!(classify(&locked,"cli_lab",&root,&key(who)),(role,Reach::Nothing));
        }
        // A list that was saved before 1.7.8 gives no more than it did then, until the robot is updated.
        let mut earlier=v.clone();earlier.as_object_mut().unwrap().remove("computer");
        assert_eq!(classify(&earlier,"cli_lab",&root,&key("ou_exp")),(Role::Operator,Reach::Programs));
        assert_eq!(classify(&earlier,"cli_lab",&root,&root),(Role::Admin,Reach::All));
        assert_eq!((held(&earlier),held(&v)),(1,0));
        earlier["sandbox"]=json!(true);assert_eq!(held(&earlier),0);
        assert_eq!(classify(&v,"cli_lab",&key("ou_next"),&key("ou_admin")),(Role::Member,Reach::Nothing));
        assert_eq!(classify(&Value::Null,"cli_lab",&root,&root),(Role::Admin,Reach::Nothing));
        v["blocked"]=json!(["ou_root"]);
        assert!(validate(&mut v,&json!({"sandbox":true}),Some("ou_root"),"cli_lab").is_err());
        v["blocked"]=json!(["ou_exp"]);
        assert!(validate(&mut v,&json!({"sandbox":true}),Some("ou_root"),"cli_lab").is_err());
    }
}
