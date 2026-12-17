//! One explicit deployment request. Deterministic local steps never depend on
//! model round trips. Requests that really need human input return to the GUI.
use super::*;
use crate::{docker,model,prereqs};
use std::io::{BufRead,BufReader};
use std::sync::mpsc;

fn progress(job:&Session,i:u64,state:&str,detail:&str)->Res<()>{
    job.dispatch("update_step",json!({"index":i,"state":state,"detail":detail}))?;
    job.lock().persist();
    Ok(())
}

fn host(job:&Session)->Res<()>{
    let mut facts=prereqs::inspect();
    // Existing engines skip all installers and never enter the operator sandbox.
    for _ in 0..4{
        job.lock().ready()?;
        let name=field(&facts,"next");
        if name=="ready"{return Ok(())}
        if name=="manual"{
            if facts["installed"]==true && facts["compose"]==true && facts["permissionDenied"]!=true &&
                facts["rebootRequired"]!=true && !prereqs::busy(){
                for _ in 0..8{
                    job.lock().ready()?;
                    thread::sleep(Duration::from_secs(2));
                    let probe=docker::handle("probe",&json!({}))?;
                    if probe["engine"]==true && probe["compose"]==true{return Ok(())}
                }
            }
            break
        }
        if !matches!(name.as_str(),"wsl_install"|"docker_install"|"docker_start"){break}
        if name!="docker_start" && job.cfg["prepare"]!=true{
            break
        }
        progress(job,1,"running",match name.as_str(){
            "wsl_install"=>"正在安装 WSL。请本人核对 Windows 管理员提示。",
            "docker_install"=>"仅为当前账户安装 Docker Desktop。请查看官方安装窗口。",
            _=>"正在打开 Docker Desktop。首次使用请在官方窗口阅读协议。"
        })?;
        facts=prereqs::perform(&name)?;
        if facts["next"]==name{break}
    }
    job.lock().ui["environment"]=facts.clone();
    Err(field(&facts,"detail"))
}

fn application(job:&Session,id:&str)->Res<()>{
    let reply=job.ask(json!({"type":"binding","question":"连接飞书"}))?;
    if reply["mode"]=="later"{return Err("本机助手和镜像已准备好。以后可直接续办飞书绑定。".into())}
    job.lock().ready()?;
    let manual=reply["mode"]=="manual";
    progress(job,3,"running",if manual{"正在通过飞书官方接口核对应用。"}else{"正在获取飞书授权二维码。请勿重复建应用。"})?;
    let mut child=docker::binding(id)?;
    let result=(||{
        let mut pipe=child.stdin.take().ok_or("无法打开绑定通道。")?;
        writeln!(pipe,"{reply}").map_err(|_|"绑定窗口已关闭。")?;
        drop(pipe);
        let out=child.stdout.take().ok_or("无法读取飞书绑定结果。")?;
        let (tx,rx)=mpsc::sync_channel(4);
        thread::spawn(move||{
            for line in BufReader::new(out).lines().map_while(Result::ok){
                if line.len()<=12_000 && let Some(s)=line.strip_prefix("LABRELAY_BIND ")
                  && let Ok(v)=serde_json::from_str::<Value>(s){
                    if tx.send(v).is_err(){break}
                }
            }
        });
        let mut outcome=None;
        let t=Instant::now();
        loop{
            job.lock().ready()?;
            if t.elapsed()>Duration::from_secs(if manual{125}else{710}){return Err("飞书绑定超时，请先核对应用是否已创建。".into())}
            match rx.recv_timeout(Duration::from_millis(180)){
                Ok(v)=>{
                    if let Some(url)=v["qr"].as_str(){
                        if manual||url.len()>2300||!url.is_ascii()||url.contains(['\\','\r','\n',' '])||
                            !(url.starts_with("https://accounts.feishu.cn/")||url.starts_with("https://open.feishu.cn/")){
                            return Err("飞书扫码地址无效，已停止绑定。".into())
                        }
                        let mut s=job.lock();
                        s.counter+=1;
                        s.ui["pending"]=json!({"type":"bindingQr","nonce":s.counter,"question":"请用飞书扫码","url":url});
                        s.ui["status"]=json!("waiting");
                        s.push("wait","等待飞书返回授权结果。");
                    }
                    if v["ok"]==true{outcome=Some(Ok(()))}
                    if v["error"].is_string(){outcome=Some(Err(crate::output::clean(&field(&v,"error"))))}
                }
                Err(mpsc::RecvTimeoutError::Timeout)=>(),
                Err(mpsc::RecvTimeoutError::Disconnected)=>{
                    if child.try_wait().map_err(|_|"绑定进程异常。")?.is_some(){break}
                    thread::sleep(Duration::from_millis(100))
                }
            }
        }
        outcome.unwrap_or_else(||Err("未收到绑定结果，请检查应用后台和网络后续办。".into()))
    })();
    if child.try_wait().ok().flatten().is_none(){
        let _=child.kill();
        docker::cancel_binding(id);
    }
    let _=child.wait();
    {
        let mut s=job.lock();
        s.ui["pending"]=Value::Null;
        if !s.cancel{s.ui["status"]=json!("running")}
        s.touch();
    }
    result?;
    Ok(())
}

pub(super) fn run(job:&Session)->Res<()>{
    let c=&job.cfg;
    let id=field(c,"id");
    let kind=field(c,"kind");
    let custom=field(c,"custom");
    let name=if kind=="claude"{"Claude Code"}else{"Codex"};
    let title=format!("连接本机 {name}");
    let steps=json!(["检查本机环境",title,"绑定飞书","启动机器人","验证实际回复"]);
    job.dispatch("set_plan",json!({"steps":steps}))?;
    progress(job,1,"running","正在本机检查 Docker、运行镜像和实例。")?;
    let check=thread::spawn({
        let k=kind.clone();let path=custom.clone();
        move||model::ready(&k,&path)
    });
    host(job)?;
    let info=workspace::indicators(&id)?;
    if info["legacyPlugin"]==true{return Err("该实例保留了旧飞书插件。请先备份，再将其移出 state/plugins。".into())}
    if info["runtimeCurrent"]!=true{
        let status=docker::handle("status",&json!({"id":id}))?;
        if status["stopped"]!=true || status["workRunning"]==true{
            return Err("该机器人正在运行，更新模板会中断服务。请先停止此实例，再续办。".into())
        }
        job.lock().ready()?;
        workspace::handle("upgrade",&json!({"id":id,"version":info["knowledgeVersion"]}))?;
        job.lock().push("ok","已备份旧模板并升级，个人资料与凭据保持不变。");
    }
    let cached=docker::image_ready()?;
    if !cached{
        if c["prepare"]!=true{return Err("当前镜像缺失。请勾选自动准备运行环境后继续。".into())}
        progress(job,1,"running","正在校验并准备公共镜像。首次导入约 1.2 GB。")?;
        docker::prepare_public_image()?;
    }
    progress(job,1,"done",if cached{"本机镜像已就绪，直接复用。"}else{"运行镜像已准备好。"})?;
    progress(job,2,"running",&format!("正在核对 {name} 的登录状态。"))?;
    check.join().map_err(|_|"无法检查本机助手。")??;
    job.lock().ready()?;
    let old=workspace::assistant(&id)?;
    let changed=old.as_ref().is_some_and(|o|o["kind"]!=kind||o["custom"]!=custom);
    if changed && docker::handle("status",&json!({"id":id}))?["stopped"]!=true{
        return Err("切换模型会影响运行中的任务，请先停止这个机器人。".into())
    }
    workspace::remember_assistant(&id,&kind,&custom)?;
    progress(job,2,"done",&format!("已选用本机 {name}。无需另选模型。"))?;
    progress(job,3,"running","正在检查现有的飞书应用。")?;
    let mut info=workspace::indicators(&id)?;
    if info["configReadable"]!=true{return Err("此实例的配置无法解析，请核对重复字段。".into())}
    if info["appReady"]!=true{
        application(job,&id)?;
        info=workspace::indicators(&id)?;
        if info["appReady"]!=true{return Err("尚未完成飞书应用绑定，已保留本机进度。".into())}
    }
    if info["userCount"].as_u64().unwrap_or(0)==0{
        if job.dialog(json!({"action":"access"}))?["approved"]!=true{
            return Err("应用已保存。确认允许使用的成员后即可启动。".into())
        }
    }
    progress(job,3,"done","飞书绑定成功，已保存本应用的成员名单。")?;
    progress(job,4,"running","正在启动 Hermes 网关和独立 Linux 工作容器。")?;
    let v=docker::handle("status",&json!({"id":id}))?;
    if v["running"]!=true{
        docker::handle("launch",&json!({"id":id}))?;
    }else if v["workRunning"]==true{
        model::attach(&id)?;
    }else{return Err("工作容器未启动，请在运行维护中核对服务。".into())}
    let start=Instant::now();
    let mut previous=None;
    loop{
        job.lock().ready()?;
        let checked=docker::handle("status",&json!({"id":id}))?;
        if checked["running"]!=true || checked["workRunning"]!=true{
            return Err("网关或工作容器已退出，请检查运行维护中的诊断。".into())
        }
        if checked["feishu"]=="connected" && checked["modelOnline"]==true{
            job.lock().ui["feishuName"]=checked["feishuName"].clone();
            break
        }
        let elapsed=start.elapsed().as_secs();
        if elapsed>=180{
            return Err("容器已启动，飞书连接仍在重试。网络恢复后点「续办」即可，不用重扫。".into())
        }
        let key=(checked["feishu"]=="disconnected",elapsed/5);
        if previous!=Some(key){
            let reason=if key.0{"暂未连上飞书，正在自动重试。"}else{"正在等待飞书长连接握手。"};
            progress(job,4,"running",&format!("{reason}请等连接成功后再发消息。已等待 {elapsed} 秒。"))?;
            previous=Some(key)
        }
        for _ in 0..7{thread::sleep(Duration::from_millis(200));job.lock().ready()?;}
    }
    progress(job,4,"done","飞书长连接、工作容器和本机模型通道均已就绪。")?;
    progress(job,5,"running","请用飞书私聊验证实际收发。")?;
    let answer=job.dispatch("confirm_delivery",json!({}))?;
    let verified=answer["approved"]==true;
    progress(job,5,if verified{"done"}else{"blocked"},if verified{
        "本人已核对实际回复。"
    }else{"服务已启动，真实飞书收发仍待验证。"})?;
    let summary=if verified{"部署完成，已核对飞书私聊回复。"}else{"机器人已在本机运行。核对飞书应用发布和实际回复后可续办。"};
    job.dispatch("complete_task",json!({"success":verified,"summary":summary}))?;
    Ok(())
}
