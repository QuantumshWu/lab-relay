//! The selected native agent owns the task. LabTwin provides the desktop, optional
//! local data dialogs, and a restart-safe summary. No shell command dispatcher.
mod session;
pub(crate) mod study;
mod quick;
pub(crate) mod permissions;
use crate::{bridge,cli,workspace};
use serde_json::{Value,json};
use std::{collections::BTreeSet, fs, io::{Read,Write},path::PathBuf,process::{Child,Command,Stdio},
    sync::{Arc,Condvar,Mutex,MutexGuard,OnceLock},
    thread,time::{Duration,Instant,SystemTime,UNIX_EPOCH}};

type Res<T>=Result<T,String>;
type Session=Arc<Job>;
static CURRENT:OnceLock<Mutex<Option<Session>>>=OnceLock::new();
fn jobs()->MutexGuard<'static,Option<Session>>{CURRENT.get_or_init(||Mutex::new(None)).lock().unwrap_or_else(|e|e.into_inner())}
fn stamp()->u64{SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64}
const STOPPED:&str="任务已结束，请重新核对本机状态。";
const NOBODY:&str="本人未及时答复，操作未执行。请停止本轮并说明续办入口。";
/// The longest answer in characters. A detailed one is worth the most.
const ANSWER:usize=8000;
/// How long a request waits for somebody to come to the window.
const PATIENCE:Duration=Duration::from_secs(if cfg!(test){3}else{1700});
const TASKS:[&str;9]=["plan","distill","deploy","knowledge","repair","upgrade","migrate","health","connect"];
fn job_root()->Res<PathBuf>{
    let dir=crate::data()?.join("dialog");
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
    preview:session::Preview,
    handoff:bool, knowledge_version:Option<u64>, completed:Option<bool>, acts:BTreeSet<String>, calls:u32, has_answer:bool, acting:bool
}
impl State {
    fn push(&mut self,kind:&str,text:&str){
        let seq=self.ui["rev"].as_u64().unwrap_or(0)+1;
        let items=self.ui["events"].as_array_mut().unwrap();
        if items.len()>=1000 {items.remove(0);}
        items.push(json!({"seq":seq,"time":stamp(),"kind":kind,"text":text.chars().take(if kind=="assistant"{6000}else{2000}).collect::<String>()}));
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
        if self.ui["creating"]==true&&self.ui["created"]!=true{data["id"]=Value::Null;}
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
        if matches!(self.ui["task"].as_str(),Some("connect"|"distill"|"plan"))||cfg!(test){return}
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
    study:Mutex<Option<study::Study>>,
    scope_signal:std::sync::atomic::AtomicU8,
    audience_tenant:Mutex<Option<String>>,
    tool:Mutex<()>
}
impl Job{
    fn new(cfg:Value)->Session{
        let uid=format!("{}-{}",stamp(),std::process::id());
        let ui=json!({"creating":cfg["new"]==true,"run":uid,"kind":cfg["kind"],"task":cfg["task"],"id":cfg["id"],
            "active":true,"status":"starting","started":stamp(),"updated":stamp(),"rev":1,"steps":[],"events":[],
            "notice":"正在启动本机助手，等待第一次工具调用。","pending":null,"report":"","summary":""});
        let knowledge_version=cfg["version"].as_u64();
        Arc::new(Job{cfg,study:Mutex::new(None),state:Mutex::new(State{ui,preview:Default::default(),handoff:false,knowledge_version,incoming:Default::default(),steering:false,reply:None,counter:0,cancel:false,running:true,
            completed:None,acts:BTreeSet::new(),calls:0,has_answer:false,acting:false}),wake:Condvar::new(),disconnected:std::sync::atomic::AtomicBool::new(false),scope_signal:std::sync::atomic::AtomicU8::new(0),audience_tenant:Mutex::new(None),tool:Mutex::new(())})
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
        crate::call_owner();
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
            // Joining an organization may require waiting for a person. No
            // short-lived application registration has been requested yet.
            let interactive=s.ui["quick"]==true&&matches!(s.ui["pending"]["type"].as_str(),Some("binding"|"delivery"|"audience"));
            if !interactive && start.elapsed()>PATIENCE{break Err(NOBODY.into())}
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
                if val.is_empty()||val.chars().count()>ANSWER{
                    return Err("答复不能为空，最多 8000 字。".into())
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
            "audience"=>{
                if s.ui["quick"]!=true || !s.acts.contains("all-scopes-verified") || !approved {
                    return Err("请先完成飞书授权，再确认可使用机器人的成员。".into())
                }
                let current=&s.ui["pending"]["access"];
                let selected=a["tenant"].as_str().ok_or("请选择成员范围。")?;
                if !selected.is_empty() && current["tenant"]!=selected &&
                    self.audience_tenant.lock().unwrap().as_deref()!=Some(selected){
                    return Err("未能核实机构，请刷新通讯录。".into())
                }
                if a["revision"]!=current["revision"]{return Err("请刷新后再核对名单。".into())}
                let mut selection=a.clone();
                selection["id"]=self.cfg["id"].clone();
                workspace::deployment_audience("audienceSave",&selection)?;
                s.acts.insert("audience".into());
                json!({"approved":true})
            }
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
        if reply.get("selected").is_some(){s.push("answer","已记录本次项目资料的学习范围。")}
        else if reply["mode"].is_string(){s.push("answer","已选择飞书绑定方式。")}
        else{s.push("answer",&crate::output::clean(reply["answer"].as_str().unwrap_or(if reply["approved"]==false{"已拒绝"}else{"已确认"})));}
        s.reply=Some(reply);self.wake.notify_all();Ok(json!({}))
    }
    fn stop(&self)->Res<Value>{
        let mut s=self.lock();
        if s.running{
            s.cancel=true;s.ui["status"]=json!("stopping");s.ui["pending"]=Value::Null;
            s.push("stop",if self.cfg["task"]=="distill"{"正在保存已有草稿和访谈。"}else{"已停止接收新指令。正在结束助手，已启动的本机操作需要核对最终状态。"});
            s.persist();self.wake.notify_all();
        }
        Ok(s.ui.clone())
    }
    fn finish(&self,err:Option<String>){
        let mut s=self.lock();
        s.running=false;s.ui["active"]=json!(false);s.ui["pending"]=Value::Null;
        let (key,detail)=if s.cancel{
            ("cancelled",if self.cfg["task"]=="distill"{"蒸馏已暂停。目录、已写章节和访谈记录保存在草稿中。"}else{"任务已停止。已发生的变更不会自动撤销。"}.to_owned())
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
        if self.cfg["task"]=="plan"{
            if !bridge::plan_tools().iter().any(|t|t["name"]==op){return Err("本轮仅讨论新建草稿。请由本人点击部署。".into())}
            if op=="configure_robot"{
                let name=field(&a,"name");
                if name.is_empty()||name.encode_utf16().count()>80||name.chars().any(char::is_control){return Err("请核对机器人名称。".into())}
                let profile=json!({"name":name});
                s.ui["profileDraft"]=profile.clone();s.touch();
                return Ok(json!({"draft":profile,"deployed":false}))
            }
        }
        if self.cfg["task"]=="distill"{
            if op!="ask_user"{return Err("蒸馏不使用部署工具。".into())}
            drop(s);return study::interview(self,&a)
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
                drop(s);
                return self.ask(json!({"type":if op=="ask_user"{"question"}else{"approval"},"question":question,"options":a["options"],"details":a["details"]}))
            }
            "show_qrcode"=>{
                let url=field(&a,"url");
                if !valid_login(&url){return Err("仅允许飞书官方登录地址，请转到官方设置终端。".into())}
                drop(s);return self.ask(json!({"type":"qr","question":a["text"],"url":url}))
            }
            "show_report"=>{s.ui["report"]=json!(crate::output::clean(&field(&a,"text")));s.push("report","已回传核验报告")}
            "continue_deployment"=>{
                if self.cfg["pendingSelection"]==true{return Err("有尚未生效的勾选，请本人点击部署或应用更新。".into())}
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
                let reply=self.ask(json!({"type":"delivery","question":"请在飞书私聊试用一个示例，核对回复。","feishuName":display}))?;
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
                if task=="deploy"&&success&&!s.acts.contains("delivery")&&(self.cfg["chat"]!=true||s.ui["quick"]==true){
                    success=false;msg="尚未在飞书客户端核实消息往返。请用 confirm_delivery 向本人核实，或在绑定应用后续办。".to_owned();
                }
                if success {
                    for step in s.ui["steps"].as_array_mut().unwrap(){
                        if step["state"]=="running"{step["state"]=json!("done")}
                    }
                }
                s.completed=Some(success);s.ui["summary"]=json!(msg);s.ui["notice"]=json!("正在接收助手最后的报告…");s.touch()
            }
            "configure_robot"=>{
                if matches!(self.cfg["task"].as_str(),Some("connect"|"health")){return Err("本次操作不修改机器人。".into())}
                let id=field(&self.cfg,"id");
                let version=s.knowledge_version;
                drop(s);
                let mut current=target(&id)?.ok_or("机器人不存在。")?;
                let old=workspace::assistant(&id)?.ok_or("请先为机器人选择模型。")?;
                let mut selected=old.clone();
                if a.get("client").is_some() && a["client"]!=old["kind"]{
                    selected=json!({"kind":a["client"],"custom":"","settings":{}});
                }
                for k in ["model","effort","speed"]{
                    if let Some(v)=a.get(k){
                        if k=="model"&&*v!=old["settings"][k]{selected["settings"]=json!({})}
                        selected["settings"][k]=if v=="default"{json!("")}else{v.clone()};
                    }
                }
                let bot=robot_choice(&selected)?;
                if let Some(name)=a.get("name"){
                    let update=json!({"id":id,"version":version,"name":name});
                    current=workspace::handle("profile",&update)?;
                    self.lock().knowledge_version=current["version"].as_u64();
                }
                if bot!=old{store_robot(&id,&bot)?;}
                self.lock().push("ok","已保存机器人的配置。");
                return Ok(json!({"name":current["name"],"kind":bot["kind"],"settings":bot["settings"],"version":current["version"]}))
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
            let bot=workspace::assistant(&id)?.ok_or("尚未配置机器人模型。")?;
            crate::clients::answers(&id,&field(&bot,"kind"),&field(&bot,"custom"))?;
            return Ok(json!({"approved":true,"performed":true,"detail":"已核对机器人独立的模型配置。"}))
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


pub(crate) fn robot_choice(raw:&Value)->Res<Value>{
    let kind=field(raw,"kind");
    let mut v=raw["settings"].clone();
    if !v.is_object(){v=json!({})}
    v["access"]=json!("");
    let settings=crate::preferences::selection(&kind,&field(raw,"custom"),&v)?;
    if kind!="api"{return Ok(json!({"kind":kind,"custom":field(raw,"custom"),"settings":settings}))}
    let mut bot=json!({"kind":kind,"custom":crate::api::address(&field(raw,"custom"))?,"settings":settings});
    // A key that was typed just now. It is kept with the robot, sealed, and nowhere on the way to there.
    if let Some(key)=raw["key"].as_str().filter(|k|!k.trim().is_empty()){bot["key"]=json!(key)}
    Ok(bot)
}
fn store_robot(id:&str,bot:&Value)->Res<()>{
    workspace::remember_assistant(id,&field(bot,"kind"),&field(bot,"custom"),&bot["settings"],bot["key"].as_str().unwrap_or(""))
}
fn task_config(a:&Value)->Res<Value>{
    let kind=field(a,"kind");let task=field(a,"task");
    if !matches!(kind.as_str(),"codex"|"claude")||!TASKS.contains(&task.as_str()){return Err("请选择本地助手及任务。".into())}
    let mut cfg=json!({"kind":kind,"task":task,"id":"","custom":field(a,"custom"),
        "quick":task=="deploy" && a["operator"]!=true});
    cfg["settings"]=crate::preferences::selection(&kind,&field(a,"custom"),&a["settings"])?;
    if task=="connect"{return Ok(cfg)}
    if task=="plan"||(task=="deploy"&&a["new"]==true&&a["operator"]==true){
        cfg["task"]=json!("plan");cfg["quick"]=json!(false);cfg["settings"]["planning"]=json!(true);
        cfg["settings"]["access"]=json!("");
        for k in ["name","instructions"]{cfg[k]=json!(field(a,k))}
        return Ok(cfg)
    }
    if task=="distill"&&a["library"]==true{
        return study::config(cfg,a,crate::knowledge::LOCAL)
    }
    let requested=field(a,"id");
    let new=a["new"]==true;
    let id=if new{workspace::available_id(&requested)?}else{requested.clone()};
    workspace::path_for(&id)?;
    if task=="distill"{return study::config(cfg,a,&id)}
    cfg["pendingSelection"]=json!(a["pendingSelection"]==true);
    let existing=target(&id)?;
    cfg["chat"]=json!(a["chat"]==true);
    cfg["replaceRuntime"]=json!(cfg["quick"]==true&&!new&&a["replaceRuntime"]==true);
    cfg["robot"]=if !new && let Some(bot)=workspace::assistant(&id)?{bot}else{
        let bot=robot_choice(&a["robot"])?;
        if bot["kind"]=="api"&&bot["key"].is_null(){return Err(crate::api::NO_KEY.into())}
        bot
    };
    if cfg["quick"]==true&&a["materials"].is_array(){
        if !new&&existing.as_ref().is_some_and(|p|p["version"]!=a["selectionVersion"]){
            return Err("知识版本已变，请重新核对勾选。".into())
        }
        cfg["materials"]=crate::materials::validate(&a["materials"])?;
        cfg["attachmentIds"]=a["attachmentIds"].clone();
        cfg["applySelection"]=json!(true);
    }
    if new&&(task!="deploy"||existing.is_some()){return Err("实例 ID 已存在或任务不支持建档。请改为续办，或更换 ID。".into())}
    if !new && existing.is_none(){return Err("请先选择已有实例。".into())}
    cfg["id"]=json!(id);cfg["new"]=json!(new);cfg["prepare"]=json!(a["prepare"]==true);
    for (k,max) in [("name",80),("instructions",4096),("notes",65536),("source",65536)]{
        let mut t=field(a,k);
        if new&&k=="name"&&t.is_empty(){t=format!("待绑定飞书 · {id}")}
        if t.encode_utf16().count()>max{
            return Err("请核对机器人名称和材料长度。".into())
        }
        cfg[k]=json!(t);
    }
    if let Some(p)=existing{
        cfg["version"]=p["version"].clone();
        for k in ["name","runtimeCurrent","appReady"]{cfg[k]=p[k].clone()}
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
/// A program that ends with this value, and with it everything it has started. The separately approved Docker commands do not
/// belong here: they must reach a known end even if the agent exits.
pub(crate) struct Held{pub child:Child,group:Option<crate::os::Group>}
impl Held{
    pub fn of(child:Child)->Res<Self>{
        let held=Self{group:crate::os::Group::of(&child),child};
        if held.group.is_none(){return Err("无法为该助手建立可取消的进程组。".into())}
        Ok(held)
    }
    /// Without a window, and with a pipe in each direction.
    pub fn start(cmd:&mut Command)->Res<Self>{
        Self::of(crate::os::quiet(cmd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e|e.to_string())?)
    }
    /// Whether it has ended by itself within this time.
    pub fn wait(&mut self,limit:Duration)->bool{
        let start=Instant::now();
        loop{
            if !matches!(self.child.try_wait(),Ok(None)){return true}
            if start.elapsed()>=limit{return false}
            thread::sleep(Duration::from_millis(20));
        }
    }
    /// It has ended by itself. What it has left running goes on.
    pub fn leave(mut self){if let Some(group)=self.group.take(){group.leave()}}
    /// The group goes first: what the program has started is found by way of the program.
    pub fn end(&mut self){
        self.group=None;
        let _=self.child.kill();let _=self.child.wait();
    }
}
impl Drop for Held{fn drop(&mut self){self.end()}}
/// The last words of a program.
pub(crate) fn tail(mut pipe:impl Read+Send+'static)->Arc<Mutex<Vec<u8>>>{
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
    if c["task"]=="plan"{
        let work=job_root()?.join("draft-chat");
        fs::create_dir_all(&work).map_err(|_|"无法准备配置对话。")?;
        return session::run(job,&work,&prompt(c)?)
    }
    if c["task"]=="distill"{
        if c["id"]==crate::knowledge::LOCAL{crate::knowledge::prepare_local()?}
        return study::run(job)
    }
    if c["task"]=="health"{
        let id=field(c,"id");
        let status=crate::inspect_instance(&id)?;
        let mut state=job.lock();
        state.completed=Some(true);
        state.ui["summary"]=json!(format!("Docker {}，机器人 {}，飞书 {}。{}{}",
            if status["engine"]==true{"已启动"}else{"未就绪"},
            if status["container"]["running"]==true{"运行中"}else{"未运行"},
            if status["container"]["refused"].is_string(){"不可用"}else if status["container"]["feishu"]=="connected"{"已连接"}else{"未连接"},
            field(&status["container"],"refused"),
            field(&status["diagnostics"],"detail")));
        return Ok(())
    }
    let message=if c["quick"]==true{String::new()}else{prompt(c)?};
    let work=if c["task"]=="connect"{
        let p=job_root()?.join("connection-test");
        fs::create_dir_all(&p).map_err(|_|"无法创建助手联调目录。")?;p
    }else{
        let id=field(c,"id");
        let path=workspace::path_for(&id)?;
        let mut args=c.clone();
        let apply=c["quick"]==true&&c["applySelection"]==true;
        if apply{
            job.lock().ready()?;
            if c["attachmentIds"].as_array().is_some_and(|v|!v.is_empty()){
                let files=crate::knowledge::handle("knowledgePin",&json!({"id":id,"library":true,"files":c["attachmentIds"]}))?;
                args["materials"].as_array_mut().unwrap().extend(files.as_array().into_iter().flatten().cloned());
                args["materials"]=crate::materials::validate(&args["materials"])?;
            }
        }
        if c["new"]==true||apply{
            job.lock().ready()?;
            let created=workspace::handle(if c["new"]==true{"create"}else{"saveMaterials"},&args)?;
            {
                let mut s=job.lock();
                s.knowledge_version=created["version"].as_u64();
                if c["new"]==true{s.acts.insert("create".to_owned());s.ui["created"]=json!(true)}
                if apply{s.ui["materialsApplied"]=json!(true)}
                s.push("ok",if apply{"已在部署时应用选中的资料。"}else{"已创建独立实例。"});s.persist();
            }
            if apply&&let Err(e)=crate::knowledge::handle("knowledgePublished",&json!({"id":id})){
                job.lock().push("error",&format!("知识已保存，导出副本失败。{e}"))
            }
        }
        path
    };
    job.lock().ready()?;
    if c["task"]!="connect" && workspace::assistant(&field(c,"id"))?.is_none(){
        store_robot(&field(c,"id"),&c["robot"])?;
    }
    if c["quick"]==true{return quick::run(job)}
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
pub(crate) fn operation_lock()->Res<fs::File>{
    let lock=fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(job_root()?.join("active.lock"))
        .map_err(|_|"无法取得本机任务锁。")?;
    lock.try_lock().map_err(|_|"另一个 LabTwin 窗口正在执行任务。请先在原窗口处理。")?;
    Ok(lock)
}
fn start(config:Value)->Res<Value>{
    let mut current=jobs();
    if current.as_ref().is_some_and(|j|j.lock().running){return Err("已有助手正在接管本机任务。".into())}
    let lock=operation_lock()?;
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
        "agentLocate"=>cli::locate(&field(a,"kind"),&field(a,"custom")),
        "agentVerifyEntry"=>cli::verify_entry(a),
        // One short question. It changes nothing, and nothing is saved.
        "agentTest"=>{
            let kind=field(a,"kind");
            let settings=crate::preferences::selection(&kind,&field(a,"custom"),&a["settings"])?;
            if kind=="api"{return crate::api::check(&field(a,"id"),&field(a,"custom"),&field(a,"key"),&settings)}
            crate::source::check(&kind,&field(a,"custom"),&settings)
        },
        // What the service at this address offers for this key. It changes nothing, and nothing is saved.
        "agentModels"=>crate::api::models(&field(a,"id"),&field(a,"custom"),&field(a,"key")),
        "agentLast"=>checkpoint(),
        "agentStart"=>start(task_config(a)?),
        "agentPreview"=>Ok(json!({"text":prompt(&task_config(a)?)?})),
        "agentDirectory"|"agentScopes"|"agentPoll"|"agentReply"|"agentSteer"|"agentCancel"=>{
            let job=jobs().clone().ok_or("本次窗口没有运行中的助手。")?;
            if job.lock().ui["run"]!=a["run"]{return Err("任务已经变化。".into())}
            match op{
                "agentDirectory"=>{
                    let check=||->Res<()>{
                        let s=job.lock();s.ready()?;
                        if s.ui["quick"]!=true||!s.acts.contains("all-scopes-verified")||
                            s.ui["pending"]["type"]!="audience"||s.ui["pending"]["nonce"]!=a["nonce"]||s.reply.is_some(){
                            return Err("当前未在设置成员，目录请求已结束。".into())
                        }
                        Ok(())
                    };
                    check()?;
                    let id=field(&job.cfg,"id");
                    let data=if a["tenantOnly"]==true&&field(a,"query").is_empty(){
                        crate::docker::directory(&id,true)?
                    }else{crate::docker::directory_request(&id,a)?};
                    check()?;
                    if field(a,"query").is_empty(){
                        *job.audience_tenant.lock().unwrap()=data["tenant"].as_str().filter(|t|!t.is_empty()).map(String::from);
                    }
                    Ok(data)
                }
                "agentScopes"=>{
                    let s=job.lock();s.ready()?;
                    if !s.ui["scopeCheck"].is_object(){return Err("当前没有待处理的权限申请。".into())}
                    job.scope_signal.store(if a["open"]==true{2}else{1},std::sync::atomic::Ordering::Release);
                    job.wake.notify_all();
                    Ok(json!({}))
                }
                "agentSteer"=>{
                    if job.cfg["quick"]==true{return Err("自动部署按选定范围运行。请在「自定义部署」中交给助手。".into())}
                    let text=field(a,"text");
                    if text.is_empty()||text.chars().count()>4096{
                        return Err("补充要求不能为空，最多 4096 字。".into())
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
                    if s.ui["rev"]==a["rev"]{return Ok(Value::Null)}
                    let mut snapshot=s.ui.clone();
                    if job.cfg["task"]=="distill"{snapshot["preview"]=s.preview.since(a)}
                    Ok(snapshot)
                }
            }
        }
        _=>Err("未知的任务操作。".into())
    }
}

/// Run the same study engine as the WebView for unattended, draft-only review.
/// This entry point cannot publish, claim owner preferences, grant approvals,
/// select project files, or change a running service.
pub fn whole_library_draft(id:&str,kind:&str,guide:&str)->Res<bool>{
    workspace::path_for(id)?;
    let mut cfg=task_config(&json!({"task":"distill","kind":kind,"id":id,"scope":"all",
        "settings":{"effort":"medium"},"instructions":guide}))?;
    cfg["unattended"]=json!(true);
    let mut draft=crate::knowledge::handle("knowledgeOpen",&json!({"id":id}))?;
    if draft["unstructured"]==true||draft["revision"]!=0&&draft["framework"]!=5{
        draft=crate::knowledge::handle("knowledgeClear",&json!({"id":id,"revision":draft["revision"]}))?;
    }
    cfg["revision"]=draft["revision"].clone();
    start(cfg)?;
    let job=jobs().clone().ok_or("蒸馏任务未能启动。")?;
    let mut last=Value::Null;
    loop{
        let (active,state,pending,run)={
            let s=job.lock();
            let mut summary=json!({"status":s.ui["status"],"stats":s.ui["study"],"calls":s.calls});
            if let Some(last)=s.ui["events"].as_array().and_then(|list|list.last()){
                summary["event"]=last["kind"].clone();
            }
            if !s.running&&s.ui["status"]=="failed"{summary["failure"]=json!(crate::output::clean(&field(&s.ui,"notice")))}
            (s.running,summary,s.ui["pending"].clone(),s.ui["run"].clone())
        };
        if state!=last{println!("{state}");last=state}
        if !active{return Ok(last["status"]=="completed")}
        // Even if a client creates a native dialog, do not answer as the owner.
        if pending.is_object(){
            let _=job.answer(&json!({"run":run,"nonce":pending["nonce"],"approved":false,
                "answer":"跳过本题","selected":[],"paths":[]}));
        }
        thread::sleep(Duration::from_millis(300));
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
        let dir=crate::os::temp().join(format!("labrelay-checkpoint-{}-{}",std::process::id(),stamp()));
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
    fn deployment_picker_rejects_unverified_tenant_stale_replies_and_other_jobs(){
        let job=Job::new(json!({"task":"deploy","id":"qa-audience","quick":true}));
        job.lock().ui["quick"]=json!(true);
        let waiter=job.clone();
        let t=thread::spawn(move||waiter.ask(json!({"type":"audience","question":"成员",
            "access":{"tenant":"","revision":"test-only","base":["ou_fixture"]}})));
        let p=wait(&job);
        let reply=json!({"run":job.snapshot()["run"],"nonce":p["nonce"],"approved":true,
            "revision":"test-only","tenant":"unverified_tenant","groups":[],"users":[]});
        assert!(job.answer(&reply).unwrap_err().contains("飞书授权"));
        job.lock().acts.insert("all-scopes-verified".into());
        assert!(job.answer(&reply).unwrap_err().contains("核实机构"));
        let mut stale=reply.clone();stale["run"]=json!("other-run");
        assert!(job.answer(&stale).is_err());
        stale=reply.clone();stale["nonce"]=json!(0);
        assert!(job.answer(&stale).is_err());
        let saved=job.lock().safe_snapshot().to_string();
        assert!(!saved.contains("ou_fixture")&&!saved.contains("unverified_tenant"));
        job.stop().unwrap();
        assert!(t.join().unwrap().is_err());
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
