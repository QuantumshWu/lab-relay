//! One official batch request per app. A browser launch never counts as a grant.
use super::*;
use std::{path::Path,sync::atomic::Ordering};
use sha2::{Digest,Sha256};

const MANIFEST:&str=include_str!("../../../assets/runtime/policy/feishu-scopes.json");
fn wanted()->Res<BTreeSet<String>>{
    let doc:Value=serde_json::from_str(MANIFEST).map_err(|_|"应用权限清单损坏。")?;
    let entries=doc["scopes"]["tenant"].as_array().ok_or("缺少应用权限清单。")?;
    let items=names(&doc["scopes"]["tenant"])?;
    if doc["scopes"]["user"]!=json!([])||items.len()!=entries.len()||!items.contains("docx:document:create")
        ||items.iter().any(|s|matches!(s.split(':').next(),Some("mail"|"attendance"|"approval"|"okr"|"moments"))){
        return Err("标配权限清单异常。".into())
    }
    Ok(items)
}
fn names(a:&Value)->Res<BTreeSet<String>>{
    a.as_array().ok_or("权限状态缺失。")?.iter().map(|v|{
        let s=v.as_str().unwrap_or("");
        if !s.is_empty()&&s.bytes().all(|c|c.is_ascii_lowercase()||c.is_ascii_digit()||b":._".contains(&c)){
            Ok(s.to_owned())
        }else{Err("无效权限标识。".into())}
    }).collect()
}
struct Audit{
    granted:usize, missing:BTreeSet<String>, pending:BTreeSet<String>, app:String, origin:&'static str
}
impl Audit{
    fn parse(v:&Value,expected:&BTreeSet<String>)->Res<Self>{
        let app=field(v,"app");
        let origin=match v["domain"].as_str(){
            Some("feishu")=>"https://open.feishu.cn",Some("lark")=>"https://open.larksuite.com",
            _=>return Err("无法识别应用所在地区。".into())
        };
        if !app.starts_with("cli_")||!(5..=124).contains(&app.len())||
            !app.bytes().all(|b|b.is_ascii_alphanumeric()||b"_-".contains(&b)){
            return Err("应用 ID 无效。".into())
        }
        let (ok,missing,pending)=(names(&v["granted"])?,names(&v["missing"])?,names(&v["pending"])?);
        let all:BTreeSet<_>=ok.iter().chain(&missing).chain(&pending).cloned().collect();
        if &all!=expected||ok.len()+missing.len()+pending.len()!=expected.len(){
            return Err("镜像与 EXE 的权限清单不一致。请安装同一版本。".into())
        }
        Ok(Self{granted:ok.len(),missing,pending,app,origin})
    }
    fn url(&self)->String{
        if self.missing.is_empty(){return format!("{}/app/{}/version",self.origin,self.app)}
        let encoded=self.missing.iter().map(|s|s.replace(':',"%3A")).collect::<Vec<_>>().join("%2C");
        format!("{}/page/scope-apply?clientID={}&scopes={}",self.origin,self.app,encoded)
    }
    fn stamp(&self,all:&BTreeSet<String>)->String{
        format!("{:x}",Sha256::digest(format!("{}|{}|{all:?}",self.origin,self.app)))
    }
}

fn open_portal(url:&str)->bool{
    // Only constructed above, using the fixed official hosts and compiled scopes.
    let wide:Vec<u16>=url.encode_utf16().chain([0]).collect();
    let r=unsafe{windows_sys::Win32::UI::Shell::ShellExecuteW(std::ptr::null_mut(),windows_sys::core::w!("open"),wide.as_ptr(),std::ptr::null(),std::ptr::null(),1)};
    r as usize>32
}

pub(super) fn ensure(job:&Session,id:&str)->Res<()>{
    let all=wanted()?;
    let mut opened=false;
    let mut fingerprint=String::new();
    let mut sent=String::new();
    let mut notice=String::new();
    let mut action=0;
    loop{
        job.lock().ready()?;
        let mut state=json!({"total":all.len(),"state":"retry","message":"暂时无法核实飞书权限，正在自动重试。不会跳过检查。"});
        if let Ok(snapshot)=crate::docker::inspect_scopes(id,false){
            let check=Audit::parse(&snapshot,&all)?;
            let key=check.stamp(&all);
            if !fingerprint.is_empty()&&fingerprint!=key{return Err("绑定的应用发生变化，请重新部署。".into())}
            fingerprint=key.clone();
            job.lock().ready()?;
            if check.granted==all.len(){
                keep(id)?;
                let mut s=job.lock();s.ready()?;
                s.ui["scopeCheck"]=Value::Null;
                s.acts.insert("all-scopes-verified".into());
                s.push("ok",&format!("飞书已确认全部 {} 项标配权限生效。",all.len()));s.persist();
                return Ok(())
            }
            let mut phase="declare";
            let mut message="已打开飞书批量申请页。一次确认全部预选项，按提示发布，窗口会自动复查。".to_owned();
            if !check.missing.is_empty(){
                // The grant page declares the whole previously undeclared set, even for QR apps.
                if !opened||action==2{
                    opened=true;
                    notice=if open_portal(&check.url()){String::new()}else{"浏览器未能打开，请点击「打开整批申请」。".to_owned()};
                }
                if !notice.is_empty(){message=notice.clone()}
            }else{
                phase="pending";
                let outside=snapshot["approval"]=="outside";
                if outside||sent!=key{
                    notice=waiting(id,&snapshot,&key)?.into();
                    if !outside{sent=key.clone()}
                }
                if action==2{open_portal(&check.url());}
                message=notice.clone();
            }
            state=json!({"total":all.len(),"granted":check.granted,"missing":check.missing,"pending":check.pending,
                "state":phase,"message":message});
        }
        let mut s=job.lock();s.ready()?;
        if s.ui["scopeCheck"]!=state{
            s.ui["scopeCheck"]=state.clone();s.ui["notice"]=state["message"].clone();
            s.push("step",&field(&state,"message"));s.persist()
        }
        let (s,_)=job.wake.wait_timeout_while(s,Duration::from_secs(12),|s|
            s.ready().is_ok()&&job.scope_signal.load(Ordering::Acquire)==0).unwrap();
        s.ready()?;
        action=job.scope_signal.swap(0,Ordering::AcqRel);
    }
}

/// Everything on the list is declared, something waits for Feishu: what is going on, after the one request for it.
fn waiting(id:&str,snapshot:&Value,key:&str)->Res<&'static str>{
    if snapshot["approval"]=="outside"{return Ok("该应用还有清单外的申请，请在飞书后台单独核对。")}
    // The only place that can POST. Reserve before I/O, including across restarts.
    match fs::File::create_new(workspace::broker_path(id,&format!(".scope-request-{key}"))?){
        Ok(_)=>{}
        Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>return Ok("已发起过授权流程，正在核对是否生效。"),
        Err(_)=>return Err("无法保存授权申请状态。".into())
    }
    let result=crate::docker::inspect_scopes(id,true).unwrap_or(Value::Null);
    Ok(match result["approval"].as_str(){
        Some("submitted")=>"已向飞书提交整批授权申请，正在等待生效。",
        Some("pending")=>"飞书已收到申请，正在等待审核。",
        Some("admin")=>"剩余权限需管理员在飞书后台处理。",
        Some("limited")=>"飞书申请次数已达上限，请在后台核对。",
        Some("recheck")=>"正在等待飞书同步授权状态。",
        _=>"未确认申请状态，请在飞书中检查发布和审核进度。"
    })
}

const GRANTED:&str=".scope-granted";
fn list()->Res<String>{Ok(format!("{:x}",Sha256::digest(format!("{:?}",wanted()?))))}
/// The robot remembers for which list Feishu confirmed everything. A version that needs more has another list.
fn keep(id:&str)->Res<()>{
    let dir=workspace::path_for(id)?;
    workspace::replace(&dir,&workspace::child(&dir,GRANTED)?,list()?.as_bytes())
}
/// Whether the robot in this folder has everything this version needs. The window shows 「开通新权限」 until then.
pub fn complete(dir:&Path)->bool{
    workspace::child(dir,GRANTED).is_ok_and(|p|fs::read_to_string(p).is_ok_and(|s|list().is_ok_and(|l|l==s)))
}

/// After an update: a version may need more than an older robot ever asked for. Its page opens by itself,
/// then the window looks again now and then until everything is granted.
pub fn renewed(id:&str,open:bool)->Res<Value>{
    let all=wanted()?;
    let snapshot=crate::docker::inspect_scopes(id,false)?;
    let check=Audit::parse(&snapshot,&all)?;
    let left=all.len()-check.granted;
    if left==0{keep(id)?}
    let note=if check.missing.is_empty()&&left>0{waiting(id,&snapshot,&check.stamp(&all))?}else{""};
    Ok(json!({"left":left,"declared":check.missing.is_empty(),"note":note,"opened":open&&left>0&&open_portal(&check.url())}))
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn batch_all_and_never_infer_from_receipts(){
        let expected=wanted().unwrap();
        assert_eq!(expected.len(),78);
        let mut v=json!({"app":"cli_example","domain":"feishu","granted":[],"pending":[],"missing":expected});
        let q=Audit::parse(&v,&expected).unwrap();
        let url=q.url();
        assert!(url.starts_with("https://open.feishu.cn/page/scope-apply?clientID=cli_example&scopes="));
        assert_eq!(url.split("scopes=").last().unwrap().replace("%3A",":").split("%2C").collect::<BTreeSet<_>>(),expected.iter().map(String::as_str).collect());
        v["missing"]=json!([]);assert!(Audit::parse(&v,&expected).is_err());
        v["pending"]=json!(expected);assert_eq!(Audit::parse(&v,&expected).unwrap().granted,0);
        v["app"]=json!("cli_x&scope=bad");assert!(Audit::parse(&v,&expected).is_err());
    }
    #[test] fn a_robot_is_complete_only_for_the_list_it_was_granted(){
        let dir=std::env::temp_dir().join(format!("labtwin-scopes-{}",std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(!complete(&dir));
        fs::write(dir.join(GRANTED),"an older list").unwrap();
        assert!(!complete(&dir));
        fs::write(dir.join(GRANTED),list().unwrap()).unwrap();
        assert!(complete(&dir));
        fs::remove_dir_all(&dir).unwrap();
    }
}
