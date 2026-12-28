//! Fresh Docker boundary per shell job. Only this host module selects the
//! image, UID, mounts, network and command. User programs travel on stdin.
use super::{cli,executable,watched,hidden,inspect_runtime,image,workspace,Target,Res,NOT_INSTALLED,FOREIGN};
use serde_json::{Value,json};
use std::{io::Write,path::PathBuf,process::Stdio,sync::atomic::{AtomicBool,Ordering},thread,time::{Duration,Instant}};

fn key(input:&Value)->Option<&str>{
    input.as_str().filter(|s|s.len()==64 && s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)))
}
fn member(input:&Value)->Res<u64>{
    input["uid"].as_u64().filter(|v|(20000..=59999).contains(v))
        .ok_or_else(||"无效的工作目录身份。".into())
}
fn volume(project:&str,role:&str,sub:&str,dest:&str,read_only:bool)->String{
    let flag=if read_only{",readonly"}else{""};
    format!("type=volume,source={project}_{role},destination={dest},volume-subpath={sub},volume-nocopy{flag}")
}

/// A job that does not go into a container. `client` is the Codex or Claude Code of this robot. A request can ask for the other one.
pub(crate) fn on_this_pc(root:PathBuf,client:(String,String,Value),lease:std::fs::File,req:&Value,given_up:&AtomicBool,preview:&dyn Fn(Value))->Res<Value>{
    let own=|k:&str|req[k].as_str().unwrap_or("").to_owned();
    let text=|k:&str|key(&req[k]).map(str::to_owned).ok_or("工作请求无效。");
    let target=own("target");
    if !matches!(target.as_str(),"computer"|"windows"|"mcp"|"instrument"){return Err(FOREIGN.into())}
    let client=match req["agent"].as_str().filter(|a|!a.is_empty()&&*a!=client.0){
        None=>client,
        Some(other @ ("codex"|"claude"))=>(other.into(),String::new(),Value::Null),
        _=>return Err("工作请求无效。".into())
    };
    // A robot that has not been renewed yet has no names for its tasks.
    let task=if req["task"].is_null(){own("request_id")}else{own("task")};
    let order=super::machine::Order{root,scope:text("scope")?,actor:text("actor")?,target,task,text:own("command"),chat:own("chat"),folder:own("folder").trim().into(),
        files:req["files"].clone(),seconds:req["timeout"].as_u64().unwrap_or(180),client,
        servers:req["servers"].as_array().into_iter().flatten().filter_map(|s|s.as_str().map(str::to_owned)).collect()};
    super::machine::handle(order,req["op"].as_str().unwrap_or("run"),lease,given_up,preview)
}
/// `given_up`: nobody waits for the result any more. The container is removed. What runs on this PC itself goes on (machine.rs).
pub(crate) fn run_job(id:&str,req:&Value,given_up:&AtomicBool,preview:&dyn Fn(Value))->Res<Value>{
    let scope=key(&req["scope"]).ok_or("工作目录编号无效。")?;
    // What runs on this PC itself can be without a limit.
    let seconds=req["timeout"].as_u64().filter(|n|(1..=3600).contains(n)||*n==0&&!req["target"].is_null()).ok_or("超时参数错误。")?;
    let program=req["command"].as_str().filter(|s|!s.trim().is_empty()&&s.len()<=262144&&!s.contains('\0'))
        .ok_or("请输入不超过 256 KB 的命令。")?;
    workspace::verify_runtime(id).map_err(|_|"机器人的运行文件正在更新或已变化，这次没有执行。请在 LabTwin 中核对这台机器人。")?;
    let target=Target{root:workspace::path_for(id)?,exe:executable().ok_or(NOT_INSTALLED)?,project:format!("labrelay-{id}")};
    let lease=super::job_lease(&target.root,false)?;
    let actor=key(&req["actor"]).ok_or("缺少飞书发言人身份。")?;
    let (role,_,pin)=workspace::execution(&target.root,actor)?;
    if role==workspace::Role::Blocked{return Err("此账号已停用。".into())}
    let privileged=role==workspace::Role::Admin;
    if !req["target"].is_null(){
        return on_this_pc(target.root,crate::model::link(id)?,lease,req,given_up,preview)
    }
    let uid=member(req)?;
    let image_id=inspect_runtime(&target.exe,image::TAG)?.ok_or("缺少运行镜像，这次没有执行。请在 LabTwin 中重新部署这台机器人。")?;
    let project=target.containers()?;
    let work=project.work.filter(|c|c.state=="running").ok_or("工作容器没有运行，这次没有执行。请在 LabTwin 的「管理」中重新启动这台机器人。")?;
    let gateway=project.gateway.filter(|c|c.state=="running").ok_or("机器人正在启动或停止，这次没有执行。请稍后再试。")?;
    let fmt=r#"[{{json .Image}},{{json .HostConfig.NetworkMode}},{{json .Mounts}}]"#;
    let check=hidden(cli(&target.exe).args(["container","inspect","--format",fmt,&work.id,&gateway.id]),20)?;
    if !check.success()||check.truncated{return Err(FOREIGN.into())}
    // Only a deliberately offline project (e.g. a sealed QA fixture) loses
    // internet. Host execution is gated independently of Docker networking.
    let mut offline=false;
    let mut lines=check.out.lines();
    for work_service in [true,false]{
        let details:Value=serde_json::from_str(lines.next().ok_or(FOREIGN)?).map_err(|_|FOREIGN)?;
        let cfg=image::channel()?;
        if details[0]!=cfg.digest&&details[0]!=cfg.config{return Err(FOREIGN.into())}
        offline|=details[1]=="none";
        for (role,dest) in [("workspace","/workspace"),("work-link","/run/lab-work")]{
            if !work_service&&role=="workspace"{continue}
            if !details[2].as_array().is_some_and(|mounts|mounts.iter().any(|m|
                m["Destination"]==dest&&m["Type"]=="volume"&&m["Name"]==format!("{}_{role}",target.project))){
                return Err(FOREIGN.into())
            }
        }
    }
    let refs=workspace::child(&target.root,"resources")?;
    let source=refs.to_str().filter(|s|!s.contains(['"','\r','\n'])).ok_or(FOREIGN)?;
    if !refs.is_dir(){return Err(FOREIGN.into())}
    // --mount uses CSV fields. Quote the whole source field to prevent a
    // comma in a local folder name from being interpreted as another option.
    let bind=format!(r#"type=bind,"source={source}",destination=/references,readonly"#);
    let project=&target.project;
    let policy=workspace::child(&target.root,"policy")?;
    let name=format!("labtwin-job-{}",req["request_id"].as_str().filter(|s|s.len()==32&&s.bytes().all(|b|b.is_ascii_hexdigit())).ok_or(FOREIGN)?);
    let mut cmd=cli(&target.exe);
    cmd.args(["run","--rm","-i","--init","--pull","never","--name",&name,"--user","0:0",
        "--network",if offline{"none"}else{"bridge"},"--security-opt=no-new-privileges",
        "--cap-drop=NET_RAW","--memory=2g","--cpus=2","--pids-limit=1024",
        "--tmpfs","/opt/data:rw,nosuid,nodev,size=16m","--workdir","/workspace",
        "--label",&format!("io.labtwin.job={project}"),
        "--env",&format!("LABTWIN_JOB_UID={}",if privileged{0}else{uid}),"--env",&format!("TZ={}",super::machine::zone()),
        "--mount",&volume(project,"workspace",&format!(".labtwin-spaces/{scope}/work"),"/workspace",false),
        "--mount",&volume(project,"workspace",".labtwin-system/state","/.labtwin",!privileged),
        "--mount",&volume(project,"work-link",".labtwin-python","/.labtwin-python",!privileged),
        "--mount",&bind]);
    // What is newer than the image comes from the robot's folder. One that has not been updated yet does not have it.
    for (file,place) in [("pypdfium2.whl","/opt/labtwin"),("runner.py","/opt/labrelay/root"),("layer.py","/opt/labrelay/root")]{
        let own=policy.join(file);
        if own.is_file(){
            cmd.args(["--mount",&format!(r#"type=bind,"source={}",destination={place}/{file},readonly"#,own.display())]);
        }
    }
    if privileged{
        cmd.args(["--env",&format!("LABTWIN_OWNER_KEY={}",pin.as_deref().ok_or(FOREIGN)?),
          "--mount",&volume(project,"workspace",".labtwin-system/home","/root",false),
          "--mount",&volume(project,"work-link",".labtwin-hermes","/.labtwin-source",false)]);
    }
    cmd.args(["--entrypoint","/usr/bin/timeout",&image_id,"-k","5",&(seconds+180).to_string(),
              "/usr/bin/python3","-IBS","/opt/labrelay/root/runner.py"]);
    let data=json!({"timeout":seconds,"command":program,"shows":true}).to_string();
    let (r,mut w)=std::io::pipe().map_err(|_|"无法准备任务输入。")?;
    thread::spawn(move||{let _=w.write_all(data.as_bytes());});
    // docker run ends by itself once its container is gone. As long as there is none yet, it is tried again.
    let mut tried:Option<Instant>=None;
    let result=watched(&mut cmd,seconds+210,Stdio::from(r),900_000,&mut|news|{
        if let Some(news)=news{preview(json!({"shown":news["shown"]}))}
        if !given_up.load(Ordering::Acquire)||tried.is_some_and(|t|t.elapsed()<Duration::from_secs(1)){return}
        let _=hidden(cli(&target.exe).args(["rm","-f",&name]),20);
        tried=Some(Instant::now());
    })?;
    if given_up.load(Ordering::Acquire){return Err("已按要求结束，没有做完。".into())}
    if !result.success()||result.truncated{
        return Err("计算没有正常结束，结果未知。可能是任务被停止，或内存、磁盘不足。请先核对已有文件，不要直接重复有副作用的任务。".into())
    }
    let mut response:Value=serde_json::from_str(result.out.trim()).map_err(|_|"计算没有返回有效结果。请先核对已有文件，不要直接重复有副作用的任务。")?;
    if !response.is_object(){return Err("执行结果格式错误。".into())}
    response["owner"]=json!(privileged);
    response["environment"]=json!("docker");
    Ok(response)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn actor_and_scope_must_be_fixed_length_hashes(){
        let id="a".repeat(64);
        let mut request=json!({"uid":20007,"actor":id,"private":true,"root":true,"admin":true});
        assert_eq!(member(&request).unwrap(),20007);
        assert_eq!(key(&request["actor"]),Some(id.as_str()));
        request["uid"]=json!(0);assert!(member(&request).is_err());
        for bad in ["../path","z",",dst=/etc","/var/run/docker.sock"]{assert!(key(&json!(bad)).is_none())}
    }
}
