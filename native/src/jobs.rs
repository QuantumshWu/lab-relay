//! The selected native agent owns the task. LabRelay provides the desktop, optional
//! local data dialogs, and a restart-safe summary. No shell command dispatcher.
mod session;
mod quick;
use crate::{bridge,cli,workspace};
use serde_json::{Value,json};
use std::{collections::BTreeSet, fs, io::{Read,Write},path::PathBuf,process::Child,
    os::windows::io::{AsRawHandle,FromRawHandle,OwnedHandle},
    sync::{Arc,Condvar,Mutex,MutexGuard,OnceLock},
    thread,time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
use windows_sys::Win32::System::JobObjects::*;

type Res<T>=Result<T,String>;
type Session=Arc<Job>;
static CURRENT:OnceLock<Mutex<Option<Session>>>=OnceLock::new();
fn jobs()->MutexGuard<'static,Option<Session>>{CURRENT.get_or_init(||Mutex::new(None)).lock().unwrap_or_else(|e|e.into_inner())}
fn stamp()->u64{SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64}
const STOPPED:&str="任务已结束，请重新核对本机状态。";
const TASKS:[&str;7]=["deploy","knowledge","repair","upgrade","migrate","health","connect"];
fn job_root()->Res<PathBuf>{
    let dir=crate::data()?.join("tasks");
    fs::create_dir_all(&dir).map_err(|_|"无法创建任务目录。")?;
    Ok(dir)
}
fn checkpoint()->Res<Value>{
    let path=job_root()?.join("last.json");
    if !path.is_file(){return Ok(Value::Null)}
    let b=fs::read(path).map_err(|_|"上次任务记录无法读取。")?;
    if b.len()>64*1024{return Err("上次任务记录异常。".into())}
    let mut item:Value=serde_json::from_slice(&b).map_err(|_|"上次任务记录损坏。")?;
    if item["active"]==true{item["status"]=json!("interrupted");item["active"]=json!(false)}
    Ok(item)
}
fn field(v:&Value,key:&str)->String{v[key].as_str().unwrap_or("").trim().to_owned()}
fn target(id:&str)->Res<Option<Value>>{
    let list=workspace::handle("list",&json!({}))?;
    let found=list.as_array().and_then(|l|l.iter().find(|i|i["id"]==id)).cloned();
    if found.is_none()&&workspace::path_for(id)?.exists(){return Err("目标目录已存在但无法正常读取。为避免覆盖，请核查本机实例。".into())}
    Ok(found)
}
fn dialog_label(name:&str)->&'static str{
    match name{
        "wsl_install"=>"安装 Windows 的 WSL 组件","docker_install"=>"仅为当前账户安装 Docker Desktop",
        "docker_start"=>"在当前账户打开 Docker Desktop","setup"=>"使用已选本机助手","feishu"=>"打开飞书绑定终端","access"=>"核对人员名单",
        "backup"=>"备份知识与技能","upgrade"=>"换用本版公共模板","publish"=>"审阅整版知识",
        "skill"=>"审阅方法说明","rollback"=>"恢复上一版知识",_=>"本机操作"
    }
}

struct State {
    incoming:std::collections::VecDeque<String>, steering:bool, ui:Value, reply:Option<Value>, counter:u64, cancel:bool, running:bool,
    handoff:bool, knowledge_version:Option<u64>, completed:Option<bool>, acts:BTreeSet<String>, calls:u32, has_answer:bool, acting:bool
}
impl State {
    fn push(&mut self,kind:&str,text:&str){
        let items=self.ui["events"].as_array_mut().unwrap();
        if items.len()>=60 {items.remove(0);}
        items.push(json!({"time":stamp(),"kind":kind,"text":text.chars().take(if kind=="assistant"{6000}else{2000}).collect::<String>()}));
        self.touch()
    }
    fn touch(&mut self){
        self.ui["rev"]=json!(self.ui["rev"].as_u64().unwrap_or(0)+1);
        self.ui["updated"]=json!(stamp());
    }
    fn safe_snapshot(&self)->Value{
        // No CLI output, answers, source texts, paths, QR payloads or tool results.
        let mut data=json!({});
        for k in ["run","task","kind","id","status","active","updated","currentAction"]{data[k]=self.ui[k].clone();}
        data["steps"]=json!(self.ui["steps"].as_array().unwrap().iter()
            .map(|s|json!({"title":s["title"],"state":s["state"]})).collect::<Vec<_>>());
        data["actions"]=json!(self.acts);
        data
    }
    fn save_to(&self,dir:&std::path::Path)->std::io::Result<()>{
        let path=dir.join("last.json");
        // Only numbers in this name. Displaying a JSON string adds quotes, which
        // Windows rejects with ERROR_INVALID_NAME even for a valid run id.
        let nonce=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let temp=dir.join(format!("last-{}-{nonce}.tmp",std::process::id()));
        let mut f=fs::File::create_new(&temp)?;
        let staged=(||{
            f.write_all(self.safe_snapshot().to_string().as_bytes())?;
            f.sync_all()?;drop(f);
            for n in 0..=3{
                match fs::rename(&temp,&path) {
                    Err(e) if n<3&&matches!(e.raw_os_error(),Some(5|32|33))=>thread::sleep(Duration::from_millis(30)),
                    result=>return result
                }
            }
            unreachable!()
        })();
        if staged.is_err(){let _=fs::remove_file(temp);}
        staged
    }
    fn persist(&mut self){
        if self.ui["task"]=="connect"||cfg!(test){return}
        self.ui["warning"]=match job_root().and_then(|p|self.save_to(&p).map_err(|e|
            format!("无法保存进度（系统错误 {}）。已建档的实例仍可重新检查。",e.raw_os_error().unwrap_or(0)))){
            Ok(())=>Value::Null,Err(e)=>json!(e)
        };
    }
    fn ready(&self)->Res<()>{
        if !self.running||self.cancel||self.completed.is_some(){Err(STOPPED.into())}else{Ok(())}
    }
}

struct Job{
    cfg:Value,
    state:Mutex<State>,
    wake:Condvar,
    disconnected:std::sync::atomic::AtomicBool,
    tool:Mutex<()>
}
impl Job{
    fn new(cfg:Value)->Session{
        let uid=format!("{}-{}",stamp(),std::process::id());
        let ui=json!({"run":uid,"kind":cfg["kind"],"task":cfg["task"],"id":cfg["id"],
            "active":true,"status":"starting","started":stamp(),"updated":stamp(),"rev":1,"steps":[],"events":[],
            "notice":"正在启动本机助手，等待第一次工具调用。","pending":null,"report":"","summary":""});
        let knowledge_version=cfg["version"].as_u64();
        Arc::new(Job{cfg,state:Mutex::new(State{ui,handoff:false,knowledge_version,incoming:Default::default(),steering:false,reply:None,counter:0,cancel:false,running:true,
            completed:None,acts:BTreeSet::new(),calls:0,has_answer:false,acting:false}),wake:Condvar::new(),disconnected:std::sync::atomic::AtomicBool::new(false),tool:Mutex::new(())})
    }
    fn lock(&self)->MutexGuard<'_,State>{self.state.lock().unwrap_or_else(|e|e.into_inner())}
    fn snapshot(&self)->Value{self.lock().ui.clone()}
    fn ask(&self,mut pending:Value)->Res<Value>{
        let mut s=self.lock();s.ready()?;
        if !s.ui["pending"].is_null(){return Err("上一个问题仍在等待确认，请稍后再提问。".into())}
        s.counter+=1;
        pending["nonce"]=json!(s.counter);
        s.ui["pending"]=pending;s.ui["status"]=json!("waiting");s.reply=None;
        s.push("wait","等待本人在窗口确认");s.persist();
        let start=Instant::now();
        let result=loop{
            if s.ready().is_err(){break Err(STOPPED.into())}
            if s.ui["quick"]!=true&&self.disconnected.load(std::sync::atomic::Ordering::Acquire){
                break Err("助手已断开，未提交答复。请核对本机状态后续办。".into())
            }
            if let Some(v)=s.reply.take(){
                s.ui["notice"]=json!("已收到，正在继续处理。");
                s.push("delivery","已提交答复");
                break Ok(v)
            }
            // The service is already live at this point. Never time out an
            // owner who stepped away during the private delivery check.
            let receipt=s.ui["quick"]==true&&s.ui["pending"]["type"]=="delivery";
            if !receipt && start.elapsed()>Duration::from_secs(1700){break Err("本人未及时答复，操作未执行。请停止本轮并说明续办入口。".into())}
            s=self.wake.wait_timeout(s,Duration::from_secs(1)).unwrap().0;
        };
        s.ui["pending"]=Value::Null;
        if !s.cancel&&s.running{s.ui["status"]=json!("running");}
        s.touch();result
    }
    fn answer(&self,a:&Value)->Res<Value>{
        let mut s=self.lock();s.ready()?;
        if s.ui["quick"]!=true&&self.disconnected.load(std::sync::atomic::Ordering::Acquire){return Err("本轮助手已断开。".into())}
        if s.ui["run"]!=a["run"]||s.ui["pending"].is_null()||s.ui["pending"]["nonce"]!=a["nonce"]||s.reply.is_some(){
            return Err("这条请求已过期或已经回复。".into())
        }
        let approved=a["approved"]==true;
        let reply=match field(&s.ui["pending"],"type").as_str(){
            "question"=>{
                let val=field(a,"answer");
                if val.is_empty()||val.chars().count()>2048||workspace::looks_private(&val){
                    return Err("请填写简短答复，不要在这里输入密钥、密码或令牌。".into())
                }
                s.has_answer=true;json!({"answer":val})
            }
            "binding"=>{
                match a["mode"].as_str(){
                    Some("qr")=>json!({"mode":"qr"}),
                    Some("later")=>json!({"mode":"later"}),
                    Some("manual")=>{
                        let app=field(a,"appId");
                        let secret=field(a,"secret");
                        if !app.starts_with("cli_")||app.len()>124||secret.is_empty()||secret.len()>512||
                           !app.bytes().all(|c|c.is_ascii_alphanumeric()||b"_-".contains(&c))||
                           !secret.bytes().all(|c|c.is_ascii_alphanumeric()||b"_./+=~-".contains(&c)){
                            return Err("请核对飞书应用的 App ID 和 App Secret。".into())
                        }
                        json!({"mode":"manual","appId":app,"secret":secret})
                    }
                    _=>return Err("请先选择如何绑定飞书。".into())
                }
            }
            "bindingQr"=>return Err("正在等待飞书授权回调。".into()),
            "access" if approved=>{
                let users=a["users"].as_array().filter(|v|!v.is_empty()).ok_or("请至少核对一位成员。")?;
                if users.len()>500||users.iter().any(|x| !x.as_str().is_some_and(|v|
                    v.starts_with("ou_")&&(4..=128).contains(&v.len())&&v.bytes().all(|b|b.is_ascii_alphanumeric()||b"_-".contains(&b)))) {
                    return Err("请使用当前应用有效的 ou_ 开头的 Open ID。".into())
                }
                json!({"approved":true,"users":users})
            }
            _=>json!({"approved":approved})
        };
        if reply["mode"].is_string(){s.push("answer","已选择飞书绑定方式。")}
        else{s.push("answer",&crate::output::clean(reply["answer"].as_str().unwrap_or(if reply["approved"]==false{"已拒绝"}else{"已确认"})));}
        s.reply=Some(reply);self.wake.notify_all();Ok(json!({}))
    }
    fn stop(&self)->Res<Value>{
        let mut s=self.lock();
        if s.running{
            s.cancel=true;s.ui["status"]=json!("stopping");s.ui["pending"]=Value::Null;
            s.push("stop","已停止接收新指令。正在结束助手；已启动的本机操作需要核对最终状态。");
            s.persist();self.wake.notify_all();
        }
        Ok(s.ui.clone())
    }
    fn finish(&self,err:Option<String>){
        let mut s=self.lock();
        s.running=false;s.ui["active"]=json!(false);s.ui["pending"]=Value::Null;
        let (key,detail)=if s.cancel{
            ("cancelled","任务已停止。已发生的变更不会自动撤销。".to_owned())
        }else if let Some(e)=err{("failed",e)}
        else if let Some(done)=s.completed{
            (if done{"completed"}else{"blocked"},field(&s.ui,"summary"))
        }else{("interrupted","助手退出前未回传结束报告。请检查 CLI 登录、工具授权或网络后续办。".into())};
        s.ui["status"]=json!(key);s.ui["notice"]=json!(detail);s.ui["draft"]=Value::Null;
        s.push("finish",&detail);s.persist();self.wake.notify_all()
    }


    fn dispatch(&self,op:&str,a:Value)->Res<Value>{
        let _exclusive=self.tool.try_lock().map_err(|_|"上一项操作还在进行，请按顺序调用工具。")?;
        let mut s=self.lock();s.ready()?;
        s.calls+=1;
        
        if s.calls==1{s.ui["status"]=json!("running");s.ui["notice"]=json!("助手已接入。");s.push("connected","本机助手已连接")}
        if op!="show_qrcode" && workspace::looks_private(&a.to_string()){
            return Err("内容可能含敏感凭据，请脱敏后再试。".into())
        }
        match op{
            "set_plan"=>{
                let items=a["steps"].as_array().filter(|l|!l.is_empty()&&l.len()<=24).ok_or("需要一份有序步骤。")?;
                let old=s.ui["steps"].as_array().unwrap();
                let next:Vec<_>=items.iter().map(|label|{
                    let title=crate::output::clean(label.as_str().unwrap_or(""));
                    old.iter().find(|v|v["title"]==title).cloned()
                    .unwrap_or_else(||json!({"title":title,"state":"pending","detail":""}))
                }).collect();
                s.ui["steps"]=json!(next);
                s.ui["notice"]=json!("助手已提交任务计划。");s.push("plan","已更新计划");s.persist()
            }
            "update_step"=>{
                let i=a["index"].as_u64().and_then(|n|n.checked_sub(1)).ok_or("步骤编号从 1 开始。")? as usize;
                let item=s.ui["steps"].get_mut(i).ok_or("找不到该步骤，请先 set_plan。")?;
                item["detail"]=a["detail"].clone();item["state"]=a["state"].clone();
                s.ui["notice"]=json!(crate::output::clean(&field(&a,"detail")));s.ui["percent"]=Value::Null;
                s.push("step",&crate::output::clean(&field(&a,"detail")));s.persist()
            }
            "show_message"|"show_progress"=>{
                let public=crate::output::clean(&field(&a,"text"));
                s.ui["notice"]=json!(public);
                if op=="show_progress"{s.ui["percent"]=a["percent"].clone()}
                s.push("message",&public);
            }
            "ask_user"|"request_approval"=>{
                let question=field(&a,"question");
                if ["密码","验证码","密钥","api key","token","secret","授权码"].iter().any(|w|question.to_ascii_lowercase().contains(w)){
                    return Err("请勿向用户索要秘密，在官方终端完成授权。".into())
                }
                drop(s);
                return self.ask(json!({"type":if op=="ask_user"{"question"}else{"approval"},"question":question,"options":a["options"]}))
            }
            "show_qrcode"=>{
                let url=field(&a,"url");
                if !valid_login(&url){return Err("仅允许飞书官方登录地址，请转到官方设置终端。".into())}
                drop(s);return self.ask(json!({"type":"qr","question":a["text"],"url":url}))
            }
            "show_report"=>{s.ui["report"]=json!(crate::output::clean(&field(&a,"text")));s.push("report","已回传核验报告")}
            "continue_deployment"=>{
                if self.cfg["task"]!="deploy"||s.ui["quick"]==true||s.steering||!s.incoming.is_empty(){
                    return Err("只可在自定义部署且没有待处理答复时转入自动部署。".into())
                }
                s.handoff=true;
                s.completed=Some(false);
                s.ui["notice"]=json!("正在接续本机自动部署。");
                s.push("delivery","已接收助手交接。");
                return Ok(json!({"accepted":true}))
            }
            "inspect_instance"=>{
                if !matches!(self.cfg["task"].as_str(),Some("deploy"|"health"|"repair"|"upgrade"|"migrate")){
                    return Err("此任务不需要检查 Docker 实例。".into())
                }
                let id=field(&self.cfg,"id");
                s.push("action","正在从窗口核对本机 Docker、镜像和机器人状态。");
                drop(s);
                let result=crate::inspect_instance(&id)?;
                let mut s=self.lock();s.ready()?;
                let hint=if result["engine"]==true&&result["imageReady"]==true{"窗口已确认 Docker 和本机镜像就绪。"}
                    else if result["engine"]==true{"窗口已确认 Docker 就绪，运行镜像仍需核对。"}
                    else{"窗口未能确认 Docker 就绪，请核对主机条件。"};
                s.push("ok",hint);
                return Ok(result)
            }
            "confirm_delivery"=>{
                if !matches!(self.cfg["task"].as_str(),Some("deploy"|"repair"|"migrate")){
                    return Err("此项仅供用户核对飞书收发。".into())
                }
                let display=s.ui["feishuName"].clone();
                drop(s);
                let reply=self.ask(json!({"type":"delivery","question":"飞书客户端已收到测试回复吗？","feishuName":display}))?;
                let mut s=self.lock();
                if reply["approved"]==true{s.acts.insert("delivery".into());s.persist()}
                return Ok(reply)
            }
            "complete_task"=>{
                if !s.incoming.is_empty() || s.steering{
                    return Err("用户刚有补充要求。请先接收并处理，再提交结束报告。".into())
                }
                let mut success=a["success"]==true;
                let task=field(&self.cfg,"task");
                if success && task=="connect" && !s.has_answer{return Err("联调需要通过窗口的 ask_user 收到用户回复。".into())}
                let mut msg=crate::output::clean(&field(&a,"summary"));
                if task=="connect"&&success&&!s.acts.iter().any(|k|k.starts_with("native:")){
                    success=false;msg="窗口问答可用，但本轮没有成功执行原生工具。请查看助手审批与客户端环境。".to_string();
                }
                if task=="deploy"&&success&&!s.acts.contains("delivery"){
                    success=false;msg="尚未在飞书客户端核实消息往返。请用 confirm_delivery 向本人核实，或在绑定应用后续办。".to_owned();
                }
                if success {
                    for step in s.ui["steps"].as_array_mut().unwrap(){
                        if step["state"]=="running"{step["state"]=json!("done")}
                    }
                }
                s.completed=Some(success);s.ui["summary"]=json!(msg);s.ui["notice"]=json!("正在接收助手最后的报告…");s.touch()
            }
            "instance_dialog"=>{
                drop(s);return self.dialog(a)
            }
            _=>return Err("未知工具。".into())
        }
        Ok(json!({"ok":true}))
    }

    fn dialog(&self,a:Value)->Res<Value>{
        let id=field(&self.cfg,"id");
        let name=field(&a,"action");
        if id.is_empty()||matches!(self.cfg["task"].as_str(),Some("health"|"connect")){return Err("此任务不修改实例记录。".into())}
        let host=matches!(name.as_str(),"wsl_install"|"docker_install"|"docker_start");
        if host && !matches!(self.cfg["task"].as_str(),Some("deploy"|"repair"|"upgrade"|"migrate")){
            return Err("本次任务不修改系统运行环境。".into())
        }
        if !host&&!matches!(name.as_str(),"publish"|"skill"|"access"|"upgrade"|"rollback"|"backup"|"setup"|"feishu"){
            return Err("没有这个窗口。系统命令请用助手自己的执行工具。".into())
        }
        let current=target(&id)?.ok_or("实例已不存在。请重新核对。")?;
        if name=="setup"{
            let k=field(&self.cfg,"kind");let path=field(&self.cfg,"custom");
            crate::model::ready(&k,&path)?;
            workspace::remember_assistant(&id,&k,&path)?;
            return Ok(json!({"approved":true,"performed":true,"detail":"已接入所选本机助手。无需另选模型。"}))
        }
        if matches!(name.as_str(),"publish"|"skill"|"rollback")&&self.lock().knowledge_version.is_some_and(|v|current["version"]!=v){
            return Err("知识版本已经变化。请先核对当前版本再开启新的修订。".into())
        }
        let mut req=json!({"id":id,"version":current["version"]});
        let mut prompt=json!({"type":if name=="access"{"access"}else{"action"},"action":name,"question":dialog_label(&name),"target":id});
        if name=="access"{req["previousUsers"]=current["users"].clone();prompt["users"]=current["users"].clone()}
        if name=="publish" {req["notes"]=a["notes"].clone();prompt["notes"]=a["notes"].clone();prompt["old"]=current["notes"].clone()}
        if name=="skill" {for key in ["title","body"]{req[key]=a[key].clone();prompt[key]=a[key].clone()}req["enabled"]=json!(true)}
        let reply=self.ask(prompt)?;
        if reply["approved"]!=true{return Ok(json!({"approved":false,"performed":false,"detail":"本人未同意，不得绕过或重试。"}))}
        if name=="access"{req["users"]=reply["users"].clone()}
        {
            let mut s=self.lock();s.ready()?;
            s.acting=true;s.ui["currentAction"]=json!(name);s.push("action",dialog_label(&name));s.persist()
        }
        let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||if host{
            crate::prereqs::perform(&name)
        }else if name=="skill"{
            workspace::handle("skillRevision",&req)
        }else{crate::run(&name,&req)}))
            .unwrap_or_else(|_|Err("本机操作中断，请确认状态。".into()));
        let mut s=self.lock();
        s.acting=false;s.ui["currentAction"]=Value::Null;
        self.wake.notify_all();
        let value=match result{
            Err(e)=>{s.push("error",&e);s.persist();return Err(e)}
            Ok(v)=>v
        };
        s.acts.insert(name.clone());
        if matches!(name.as_str(),"publish"|"skill"|"rollback"){s.knowledge_version=value["version"].as_u64();}
        if host{s.ui["environment"]=value.clone();}
        let summary=format!("{} · {}",dialog_label(&name),value["detail"].as_str().unwrap_or("完成"));
        s.push("ok",&summary);s.persist();
        Ok(json!({"approved":true,"detail":summary,"next":value["next"],"rebootRequired":value["rebootRequired"],"version":value["version"],"revisionCount":value["revisionCount"],
            "truncated":value["truncated"],"userCount":value["users"].as_array().map(Vec::len)}))
    }
}
fn valid_login(url:&str)->bool{
    url.is_ascii()&&url.len()<=1600&&!url.contains(['\\','#'])&&!url.bytes().any(|b|b<=32||b==127)&&
    ["https://accounts.feishu.cn/open-apis/authen/","https://accounts.feishu.cn/accounts/","https://open.feishu.cn/open-apis/authen/","https://accounts.feishu.cn/oauth/"]
        .iter().any(|prefix|url.starts_with(prefix))
}


fn task_config(a:&Value)->Res<Value>{
    let kind=field(a,"kind");let task=field(a,"task");
    if !matches!(kind.as_str(),"codex"|"claude")||!TASKS.contains(&task.as_str()){return Err("请选择本地助手及任务。".into())}
    let mut cfg=json!({"kind":kind,"task":task,"id":"","custom":field(a,"custom"),
        "quick":task=="deploy" && a["operator"]!=true});
    if task=="connect"{return Ok(cfg)}
    let id=field(a,"id");
    workspace::path_for(&id)?;
    let existing=target(&id)?;
    let new=a["new"]==true;
    if new&&(task!="deploy"||existing.is_some()){return Err("实例 ID 已存在或任务不支持建档。请改为续办，或更换 ID。".into())}
    if !new && existing.is_none(){return Err("请先选择已有实例。".into())}
    cfg["id"]=json!(id);cfg["new"]=json!(new);cfg["prepare"]=json!(a["prepare"]==true);
    for (k,max) in [("name",80),("domain",80),("scope",300),("instructions",4096),("notes",65536),("source",65536)]{
        let t=field(a,k);
        if (new&&matches!(k,"name"|"domain"|"scope")&&t.is_empty())||t.encode_utf16().count()>max{
            return Err("请核对姓名、方向、回答范围与材料长度。".into())
        }
        if workspace::looks_private(&t){return Err("字段可能含凭据。请先移除密钥或令牌。".into())}
        cfg[k]=json!(t)
    }
    if let Some(p)=existing{
        cfg["version"]=p["version"].clone();
        for k in ["name","scope","domain","runtimeCurrent","appReady"]{cfg[k]=p[k].clone()}
        cfg["userCount"]=json!(p["users"].as_array().map(Vec::len));
        if task=="knowledge"{cfg["existing"]=p["notes"].clone()}
    }
    if a["resume"]==true{
        let memory=jobs().as_ref().and_then(|j|{
            let s=j.lock();
            (!s.running&&s.ui["task"]==task&&s.ui["id"]==id).then(||s.safe_snapshot())
        });
        let last=memory.unwrap_or_else(||checkpoint().unwrap_or(Value::Null));
        if last["task"]==task&&last["id"]==id{cfg["previous"]=last}
        else if !new{cfg["previous"]=json!({"id":id,"task":task,"status":"reinspect"})}
        else{return Err("未找到原任务，请从本机档案重新开始。".into())}
    }
    cfg["avatar"]=json!(field(&cfg,"name").chars().take(1).collect::<String>());
    Ok(cfg)
}

fn prompt(c:&Value)->Res<String>{crate::guidance::render(c)}
// Keep the CLI and its MCP helper in one Windows job. Do not put the separately
// approved Docker commands here: they must reach a known end even if the agent exits.
pub(crate) fn contain(child:&Child)->Res<OwnedHandle>{
    unsafe{
        let h=CreateJobObjectW(std::ptr::null(),std::ptr::null());
        if h.is_null(){return Err("无法建立本机任务组。".into())}
        let handle=OwnedHandle::from_raw_handle(h);
        let mut limits=JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(h,JobObjectExtendedLimitInformation,&limits as *const _ as *const std::ffi::c_void,std::mem::size_of_val(&limits) as u32)==0 ||
            AssignProcessToJobObject(h,child.as_raw_handle())==0{return Err("无法为该助手建立可取消的进程组。".into())}
        Ok(handle)
    }
}
fn tail(mut pipe:impl Read+Send+'static)->Arc<Mutex<Vec<u8>>>{
    let data=Arc::new(Mutex::new(Vec::new()));let dest=data.clone();
    thread::spawn(move||{
        let mut b=[0;8192];
        while let Ok(n)=pipe.read(&mut b){
            if n==0{break}
            let mut buf=dest.lock().unwrap();
            buf.extend_from_slice(&b[..n]);
            let excess=buf.len().saturating_sub(32768);
            if excess>0 {buf.drain(..excess);}
        }
    });
    data
}
fn execute(job:&Session)->Res<()>{
    let c=&job.cfg;
    let message=if c["quick"]==true{String::new()}else{prompt(c)?};
    let work=if c["task"]=="connect"{
        let p=job_root()?.join("connection-test");
        fs::create_dir_all(&p).map_err(|_|"无法创建助手联调目录。")?;p
    }else{
        let path=workspace::path_for(&field(c,"id"))?;
        if c["new"]==true{
            job.lock().ready()?;
            let created=workspace::handle("create",c)?;
            let mut s=job.lock();s.knowledge_version=created["version"].as_u64();s.acts.insert("create".to_owned());
            s.push("ok","已准备独立实例和初始资料。");s.persist();
        }
        path
    };
    job.lock().ready()?;
    if c["quick"]==true{return quick::run(job)}
    if c["task"]=="deploy" && workspace::assistant(&field(c,"id"))?.is_none(){
        workspace::remember_assistant(&field(c,"id"),&field(c,"kind"),&field(c,"custom"))?;
    }
    let result=session::run(job,&work,&message);
    {
        let mut s=job.lock();
        if !s.handoff||s.cancel{return result}
        s.handoff=false;s.completed=None;
        s.ui["quick"]=json!(true);s.ui["status"]=json!("running");
        s.ui["steps"]=json!([]);s.ui["draft"]=Value::Null;
        s.ui["notice"]=json!("正在接续自动部署。");s.touch()
    }
    quick::run(job)
}
fn start(config:Value)->Res<Value>{
    let mut current=jobs();
    if current.as_ref().is_some_and(|j|j.lock().running){return Err("已有助手正在接管本机任务。".into())}
    let lock=fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(job_root()?.join("active.lock"))
        .map_err(|_|"无法取得本机任务锁。")?;
    lock.try_lock().map_err(|_|"另一个 LabRelay 窗口正在执行任务。请先在原窗口处理。")?;
    let job=Job::new(config);
    if job.cfg["quick"]==true{
        let mut s=job.lock();
        s.ui["quick"]=json!(true);
        s.ui["notice"]=json!("正在核对本机环境，无需等待助手规划。");
    }
    if job.cfg["task"]!="connect"{job.lock().persist();}
    *current=Some(job.clone());
    let snapshot=job.snapshot();
    thread::spawn(move||{
        let outcome=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||execute(&job))).unwrap_or_else(|_|Err("本机助手异常退出。".into()));
        let mut state=job.lock();
        // An already-authorized action may still be closing its console.
        while state.acting{state=job.wake.wait(state).unwrap();}
        drop(state);
        job.finish(outcome.err());
        drop(lock);
    });
    Ok(snapshot)
}

pub fn active()->bool{jobs().as_ref().is_some_and(|j|j.lock().running)}
pub fn handle(op:&str,a:&Value)->Res<Value>{
    match op{
        "agentDiscover"=>Ok(cli::discover()),
        "agentVerifyEntry"=>cli::verify_entry(a),
        "agentLast"=>checkpoint(),
        "agentStart"=>start(task_config(a)?),
        "agentPreview"=>Ok(json!({"text":prompt(&task_config(a)?)?})),
        "agentPoll"|"agentReply"|"agentSteer"|"agentCancel"=>{
            let job=jobs().clone().ok_or("本次窗口没有运行中的助手。")?;
            if job.lock().ui["run"]!=a["run"]{return Err("任务已经变化。".into())}
            match op{
                "agentSteer"=>{
                    if job.cfg["quick"]==true{return Err("自动部署按选定范围运行。请在「自定义部署」中交给助手。".into())}
                    let text=field(a,"text");
                    if text.is_empty()||text.chars().count()>4096||workspace::looks_private(&text){
                        return Err("请仅填写本轮要补充的要求，不要输入密码或凭据。".into())
                    }
                    let mut s=job.lock();s.ready()?;
                    if s.ui["pending"].is_object(){return Err("请先回答当前问题。".into())}
                    if s.incoming.len()>=8{return Err("待发送的补充说明较多，请等待助手接收。".into())}
                    s.incoming.push_back(text.clone());
                    s.push("answer",&crate::output::clean(&text));Ok(json!({}))
                }
                "agentReply"=>job.answer(a),
                "agentCancel"=>job.stop(),
                _=>{
                    let s=job.lock();
                    if s.ui["rev"]==a["rev"]{Ok(Value::Null)}else{Ok(s.ui.clone())}
                }
            }
        }
        _=>Err("未知的任务操作。".into())
    }
}

// Exercise a real CLI using only the built-in connection question. This opt-in
// diagnostic never opens an instance, grants an approval, or performs an action.
pub fn diagnostic(kind:&str)->i32{
    let cfg=match task_config(&json!({"kind":kind,"task":"connect"})){Ok(v)=>v,Err(_)=>return 2};
    let mut snap=match start(cfg){Ok(v)=>v,Err(_)=>return 3};
    let job=jobs().clone().unwrap();
    let t=Instant::now();
    let mut sent=false;
    while snap["active"]==true{
        if !sent&&snap["pending"]["type"]=="question"{
            sent=job.answer(&json!({"run":snap["run"],"nonce":snap["pending"]["nonce"],"answer":"已收到"})).is_ok();
        }
        if matches!(snap["pending"]["type"].as_str(),Some("native"|"approval")){
            let _=job.answer(&json!({"run":snap["run"],"nonce":snap["pending"]["nonce"],"approved":false}));
        }
        if t.elapsed()>Duration::from_secs(195){let _=job.stop();}
        thread::sleep(Duration::from_millis(150));
        snap=job.snapshot();
    }
    let native_actions=job.lock().acts.clone();
    let ok=sent&&snap["status"]=="completed"&&native_actions.iter().any(|k|k.starts_with("native:"));
    let safe=if snap["status"]=="failed"{field(&snap,"notice")}else{String::new()};
    println!("{}",json!({"status":snap["status"],"received":sent,"calls":job.lock().calls,"failure":safe,"native":native_actions,"actions":snap["events"].as_array().map(|rows|rows.iter().map(|e|field(e,"kind")).collect::<Vec<_>>())}));
    if ok{0}else{1}
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checkpoint_roundtrip_on_disk_replaces_without_leaking_turn_text(){
        let dir=std::env::temp_dir().join(format!("labrelay-checkpoint-{}-{}",std::process::id(),stamp()));
        fs::create_dir(&dir).unwrap();
        let j=Job::new(json!({"task":"deploy","kind":"codex","id":"example","source":"hidden source"}));
        let mut s=j.lock();
        s.ui["run"]=json!("17123456-100");
        s.ui["steps"]=json!([{"title":"环境检查","state":"running","detail":"private output"}]);
        s.save_to(&dir).unwrap();
        s.push("answer","private answer");
        s.ui["steps"][0]["state"]=json!("blocked");
        s.ui["currentAction"]=json!("wsl_install");
        s.save_to(&dir).unwrap();
        let file=dir.join("last.json");
        let data=fs::read_to_string(&file).unwrap();
        let cp:Value=serde_json::from_str(&data).unwrap();
        assert_eq!(cp["steps"][0]["state"],"blocked");
        assert_eq!(cp["currentAction"],"wsl_install");
        assert!(!data.contains("private")&&!data.contains("hidden source"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(),1);
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    fn wait(j:&Session)->Value{
        for _ in 0..200{
            let p=j.snapshot()["pending"].clone();
            if p.is_object(){return p}
            thread::sleep(Duration::from_millis(5));
        }
        panic!("no pending request")
    }
    #[test]
    fn cancel_releases_wait_and_invalidates_approval(){
        let j=Job::new(json!({"task":"connect"}));
        let other=j.clone();
        let t=thread::spawn(move||other.dispatch("request_approval",json!({"question":"请确认"})));
        let p=wait(&j);j.stop().unwrap();
        assert!(t.join().unwrap().is_err());
        assert!(j.answer(&json!({"run":j.snapshot()["run"],"nonce":p["nonce"],"approved":true})).is_err());
        assert!(j.dispatch("show_message",json!({"text":"late"})).is_err());
    }
    #[test]
    fn only_current_answer_passes_and_nothing_private_is_saved(){
        let j=Job::new(json!({"task":"connect","instructions":"private-input","source":"private-source"}));
        j.dispatch("set_plan",json!({"steps":["检查"]})).unwrap();
        let other=j.clone();
        let t=thread::spawn(move||other.dispatch("ask_user",json!({"question":"选择","options":["a","b"]})));
        let p=wait(&j);let run=j.snapshot()["run"].clone();
        assert!(j.answer(&json!({"run":"stale","nonce":p["nonce"],"answer":"old"})).is_err());
        assert!(j.answer(&json!({"run":run,"nonce":0,"answer":"another"})).is_err());
        assert!(j.answer(&json!({"run":run,"nonce":p["nonce"],"answer":"api_key=private-key"})).is_err());
        let a=json!({"run":run,"nonce":p["nonce"],"answer":"private-answer"});
        j.answer(&a).unwrap();
        assert_eq!(t.join().unwrap().unwrap()["answer"],"private-answer");
        assert!(j.answer(&a).is_err());
        j.dispatch("update_step",json!({"index":1,"state":"done","detail":"private-detail"})).unwrap();
        j.lock().acts.insert("native:command".into());
        j.dispatch("complete_task",json!({"summary":"ok","success":true})).unwrap();
        j.finish(None);
        assert_eq!(j.snapshot()["status"],"completed");
        assert!(!j.lock().safe_snapshot().to_string().contains("private-"));
    }
    #[test]
    fn gui_is_not_a_shell_dispatcher(){
        let j=Job::new(json!({"task":"deploy"}));
        assert!(j.dispatch("run_action",json!({"action":"exec"})).is_err());
        assert!(j.dispatch("instance_dialog",json!({"action":"exec"})).is_err());
        assert!(!valid_login("https://open.feishu.cn.fake.invalid/accounts/app"));
        assert!(valid_login("https://accounts.feishu.cn/accounts/test"));
    }
    #[test]
    fn job_never_takes_step_completion_as_deployment_evidence(){
        let j=Job::new(json!({"task":"deploy"}));
        j.dispatch("set_plan",json!({"steps":["启动"]})).unwrap();
        j.dispatch("update_step",json!({"index":1,"state":"done","detail":"请复核"})).unwrap();
        j.lock().acts.insert("inspect".into());
        j.dispatch("complete_task",json!({"summary":"已上线","success":true})).unwrap();
        j.finish(None);
        assert_eq!(j.snapshot()["status"],"blocked");
    }
    #[test]
    fn pending_approval_does_not_imply_yes(){
        let j=Job::new(json!({"task":"deploy","id":"test-a"}));
        let o=j.clone();
        let t=thread::spawn(move||o.dispatch("request_approval",json!({"question":"是否同意修改？"})));
        let p=wait(&j);
        j.answer(&json!({"run":j.snapshot()["run"],"nonce":p["nonce"],"approved":false})).unwrap();
        assert_eq!(t.join().unwrap().unwrap()["approved"],false);
    }
}
