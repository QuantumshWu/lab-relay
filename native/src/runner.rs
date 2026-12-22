//! Fresh Docker boundary per shell job. Only this host module selects the
//! image, UID, mounts, network and command. User programs travel on stdin.
use super::{cli,executable,captured,hidden,inspect_runtime,image,workspace,Target,Res,NOT_INSTALLED,FOREIGN};
use serde_json::{Value,json};
use std::{io::Write,process::Stdio,thread};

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

pub(crate) fn run_job(id:&str,req:&Value)->Res<Value>{
    let scope=key(&req["scope"]).ok_or("工作目录编号无效。")?;
    let seconds=req["timeout"].as_u64().filter(|n|(1..=3600).contains(n)).ok_or("超时参数错误。")?;
    let program=req["command"].as_str().filter(|s|!s.trim().is_empty()&&s.len()<=262144&&!s.contains('\0'))
        .ok_or("请输入不超过 256 KB 的命令。")?;
    workspace::verify_runtime(id).map_err(|_|"机器人的运行文件正在更新或已变化，这次没有执行。请在 LabTwin 中核对这台机器人。")?;
    let target=Target{root:workspace::path_for(id)?,exe:executable().ok_or(NOT_INSTALLED)?,project:format!("labrelay-{id}")};
    let _lease=super::job_lease(&target.root,false)?;
    let actor=key(&req["actor"]).ok_or("缺少飞书发言人身份。")?;
    let (role,machine,pin)=workspace::execution(&target.root,actor)?;
    if role==workspace::Role::Blocked{return Err("此账号已停用。".into())}
    let privileged=role==workspace::Role::Admin;
    if !req["target"].is_null(){
        if !machine{return Err("沙盒隔离已开启，或当前发言者没有实验操作权限。".into())}
        return super::machine::execute(&target.root,scope,actor,&req["target"],program,privileged,seconds)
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
    let library=workspace::child(&target.root,"policy")?.join("pypdfium2.whl");
    let mut cmd=cli(&target.exe);
    cmd.args(["run","--rm","-i","--init","--pull","never","--user","0:0",
        "--network",if offline{"none"}else{"bridge"},"--security-opt=no-new-privileges",
        "--cap-drop=NET_RAW","--memory=2g","--cpus=2","--pids-limit=1024",
        "--tmpfs","/opt/data:rw,nosuid,nodev,size=16m","--workdir","/workspace",
        "--label",&format!("io.labtwin.job={project}"),
        "--env",&format!("LABTWIN_JOB_UID={}",if privileged{0}else{uid}),
        "--mount",&volume(project,"workspace",&format!(".labtwin-spaces/{scope}/work"),"/workspace",false),
        "--mount",&volume(project,"workspace",".labtwin-system/state","/.labtwin",!privileged),
        "--mount",&volume(project,"work-link",".labtwin-python","/.labtwin-python",!privileged),
        "--mount",&bind]);
    if library.is_file(){ // A robot that has not been updated yet does not have it.
        cmd.args(["--mount",&format!(r#"type=bind,"source={}",destination=/opt/labtwin/pypdfium2.whl,readonly"#,library.display())]);
    }
    if privileged{
        cmd.args(["--env",&format!("LABTWIN_OWNER_KEY={}",pin.as_deref().ok_or(FOREIGN)?),
          "--mount",&volume(project,"workspace",".labtwin-system/home","/root",false),
          "--mount",&volume(project,"work-link",".labtwin-hermes","/.labtwin-source",false)]);
    }
    cmd.args(["--entrypoint","/usr/bin/timeout",&image_id,"-k","5",&(seconds+180).to_string(),
              "/usr/bin/python3","-IBS","/opt/labrelay/root/runner.py"]);
    let data=json!({"timeout":seconds,"command":program}).to_string();
    let (r,mut w)=std::io::pipe().map_err(|_|"无法准备任务输入。")?;
    thread::spawn(move||{let _=w.write_all(data.as_bytes());});
    let result=captured(&mut cmd,seconds+210,Stdio::from(r),900_000)?;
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
