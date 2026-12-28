//! One explicit deployment request. Deterministic local steps never depend on
//! model round trips. Requests that really need human input return to the GUI.
use super::*;
use crate::{docker,model,prereqs};
use std::io::{BufRead,BufReader};
use std::sync::mpsc;

fn progress(job:&Session,i:u64,state:&str,detail:&str)->Res<()>{
    job.dispatch("update_step",json!({"index":i,"state":state,"detail":detail}))?;
    Ok(())
}

fn image_progress(job:&Session,stage:&str,size:f64)->Res<()>{
    if stage.contains("秒"){tick(job,format!("{stage} · 首次下载约 {size:.2} GB"))}else{tick(job,stage.to_owned())}
}
// Update the current line without generating hundreds of history entries or
// rewriting the same recovery checkpoint every second during a long wait.
fn tick(job:&Session,detail:String)->Res<()>{
    let mut s=job.lock();
    s.ready()?;
    if s.ui["steps"][0]["detail"]!=detail{
        s.ui["steps"][0]["detail"]=json!(detail);
        s.ui["notice"]=json!(detail);
        s.touch()
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn long_pull_updates_one_line_and_still_cancels(){
    let job=Job::new(json!({"task":"deploy","quick":true}));
    job.lock().ui["steps"]=json!([{"title":"检查本机环境","state":"running"}]);
    for n in 1..=400{
        image_progress(&job,&format!("正在下载 · 已用 {n} 秒"),1.805).unwrap();
    }
    let state=job.snapshot();
    assert_eq!(state["steps"][0]["detail"],state["notice"]);
    assert!(state["notice"].as_str().unwrap().contains("400 秒"));
    assert_eq!(state["events"].as_array().unwrap().len(),0);
    job.lock().cancel=true;
    assert!(image_progress(&job,"正在下载",1.805).is_err());
}

/// Docker Desktop is open. Its engine may need minutes, and the first time also
/// an answer in Docker's own window.
fn engine_start(job:&Session,check:fn()->Value)->Res<Value>{
    let start=Instant::now();
    loop{
        let round=thread::spawn(move||{thread::sleep(Duration::from_secs(2));check()});
        while !round.is_finished(){
            tick(job,format!("正在等待 Docker Desktop 启动，已等待 {} 秒。首次使用请在它的窗口阅读并决定协议。",start.elapsed().as_secs()))?;
            thread::sleep(Duration::from_millis(150));
        }
        let facts=round.join().map_err(|_|"无法检查本机 Docker。")?;
        // It may restart itself, and is then not seen for a moment.
        if start.elapsed().as_secs()>=180||(facts["starting"]!=true&&facts["next"]!="docker_start"){return Ok(facts)}
    }
}

#[cfg(test)]
#[test]
fn docker_gets_time_to_start_but_a_refusal_or_the_person_ends_it(){
    use std::sync::atomic::{AtomicU8,Ordering};
    static ROUNDS:AtomicU8=AtomicU8::new(0);
    let job=Job::new(json!({"task":"deploy","quick":true}));
    job.lock().ui["steps"]=json!([{"title":"检查本机环境","state":"running"}]);
    let facts=engine_start(&job,||match ROUNDS.fetch_add(1,Ordering::SeqCst){
        0=>json!({"starting":true,"next":"manual"}),_=>json!({"next":"ready"})
    }).unwrap();
    assert_eq!((facts["next"].as_str(),ROUNDS.load(Ordering::SeqCst)),(Some("ready"),2));
    let state=job.snapshot();
    let seconds:String=state["notice"].as_str().unwrap().chars().filter(char::is_ascii_digit).collect();
    assert!(seconds.parse::<u64>().unwrap()>=3&&state["events"]==json!([]));
    assert_eq!(engine_start(&job,||json!({"next":"manual","permissionDenied":true})).unwrap()["permissionDenied"],true);
    let start=Instant::now();
    thread::scope(|s|{
        s.spawn(||{thread::sleep(Duration::from_millis(300));job.lock().cancel=true});
        assert!(engine_start(&job,||Value::Null).is_err());
    });
    assert!(start.elapsed()<Duration::from_millis(1800));
}

fn host(job:&Session)->Res<()>{
    let mut facts=prereqs::inspect();
    // Existing engines skip all installers and never enter the operator sandbox.
    for _ in 0..4{
        job.lock().ready()?;
        let name=field(&facts,"next");
        if name=="ready"{return Ok(())}
        if name=="manual"{
            if facts["starting"]==true{
                facts=engine_start(job,prereqs::inspect)?;
                if facts["next"]=="ready"{return Ok(())}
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

fn binding_request()->Res<Value>{
    let request=json!({"type":"binding","question":"连接飞书"});
    #[cfg(labtwin_team)]
    let request={
        let invite:Value=serde_json::from_str(include_str!(env!("LABTWIN_TEAM_FILE")))
            .map_err(|_|"邀请配置不完整，请联系分发人员。")?;
        let mut value=request;
        value["organization"]=invite;
        value
    };
    Ok(request)
}

#[cfg(test)]
#[test]
fn invite_is_for_the_window_only(){
    let mut req=binding_request().unwrap();
    assert_eq!(req["organization"].is_object(),cfg!(labtwin_team));
    req["organization"]=json!({"name":"Fixture","url":"private-invite-only"});
    let job=Job::new(json!({"task":"deploy","quick":true}));
    let mut state=job.lock();
    state.ui["pending"]=req;
    let snapshot=state.safe_snapshot().to_string();
    assert!(!snapshot.contains("invite")&&!snapshot.contains("Fixture")&&!snapshot.contains("organization"));
}

fn application(job:&Session,id:&str)->Res<()>{
    // No application registration or expiry countdown until the member
    // explicitly continues. Only the mode/credentials reply enters Docker.
    let request=binding_request()?;
    let organization=request["organization"]["name"].clone();
    let reply=job.ask(request)?;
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
                        s.ui["pending"]=json!({"type":"bindingQr","nonce":s.counter,"question":"创建飞书机器人","url":url,"organizationName":organization});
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

/// A robot that is already in use answers again before its permissions are
/// checked. That check may wait for an administrator for days.
fn plan(title:&str,back:bool)->Value{
    let mut steps=vec!["检查本机环境",title,"绑定飞书","开通全部应用权限","选择使用成员","启动机器人","试用机器人"];
    if back{steps[3..6].rotate_left(1)}
    json!({"steps":steps})
}

#[cfg(test)]
#[test]
fn a_robot_in_use_is_back_before_its_permissions_are_checked(){
    let job=Job::new(json!({"task":"deploy","quick":true}));
    job.dispatch("set_plan",plan("连接",false)).unwrap();
    for i in 1..=3{progress(&job,i,"done","").unwrap()}
    job.dispatch("set_plan",plan("连接",true)).unwrap();
    let steps=job.snapshot()["steps"].clone();
    let titles:Vec<_>=steps.as_array().unwrap().iter().map(|s|field(s,"title")).collect();
    assert_eq!(titles[2..],["绑定飞书","选择使用成员","启动机器人","开通全部应用权限","试用机器人"]);
    assert!((0..7).all(|i|(steps[i]["state"]=="done")==(i<3)));
}

pub(super) fn run(job:&Session)->Res<()>{
    let c=&job.cfg;
    let id=field(c,"id");
    let robot=workspace::assistant(&id)?.ok_or("请先选择机器人模型。")?;
    let kind=field(&robot,"kind");
    let custom=field(&robot,"custom");
    let name=if kind=="claude"{"Claude Code"}else{"Codex"};
    let title=format!("连接机器人模型 · {name}");
    job.dispatch("set_plan",plan(&title,false))?;
    progress(job,1,"running","正在本机检查 Docker、运行镜像和实例。")?;
    let check=thread::spawn({
        let k=kind.clone();let path=custom.clone();
        move||model::ready(&k,&path)
    });
    host(job)?;
    let info=workspace::indicators(&id)?;
    let replace=info["runtimeCurrent"]!=true;
    if info["legacyPlugin"]==true{return Err("检测到独立旧插件，本版仅支持全新环境。请选择新建机器人。".into())}
    if replace&&c["replaceRuntime"]!=true{return Err("这台机器人还在用旧版。请先点「全部更新」。".into())}
    if info["configReadable"]!=true{return Err("此实例的配置无法解析，请核对重复字段。".into())}
    let cached=docker::image_ready()?;
    if !cached{
        if c["prepare"]!=true{return Err("当前镜像缺失。请勾选自动准备运行环境后继续。".into())}
        let size=crate::image::channel()?.bytes as f64/1_000_000_000.;
        progress(job,1,"running",&format!("正在准备统一镜像，含中文排版环境。首次下载约 {size:.2} GB。"))?;
        docker::prepare_with_progress(|stage|image_progress(job,stage,size))?;
    }
    progress(job,1,"done",if cached{"已复用本机统一镜像。"}else{"Hermes、飞书及中文排版环境已就绪。"})?;
    progress(job,2,"running",&format!("正在核对 {name} 的登录状态。"))?;
    check.join().map_err(|_|"无法检查本机助手。")??;
    job.lock().ready()?;
    if replace{
        // Prepare and check the new image and client before interrupting the
        // selected service. Stop uses container IDs, never the old Compose.
        let target=json!({"id":id,"version":job.lock().knowledge_version,"idle":true});
        let status=docker::handle("status",&target)?;
        if status["busy"]==true{return Err(docker::BUSY.into())}
        progress(job,2,"running","正在备份并替换当前机器人的运行文件，保留个人知识和飞书配置。")?;
        if status["stopped"]!=true||status["workRunning"]==true{
            docker::handle("stop",&target)?;
            let status=docker::handle("status",&target)?;
            if status["stopped"]!=true||status["workRunning"]==true{return Err("未能确认当前机器人已停止，未更改运行文件。".into())}
        }
        workspace::handle("upgrade",&target)?;
        workspace::verify_runtime(&id)?;
        job.lock().acts.insert("upgrade".into());
    }
    progress(job,2,"done",&format!("机器人已接入 {name}。"))?;
    progress(job,3,"running","正在检查现有的飞书应用。")?;
    let mut info=workspace::indicators(&id)?;
    if info["configReadable"]!=true{return Err("此实例的配置无法解析，请核对重复字段。".into())}
    let first_binding=info["appReady"]!=true;
    if first_binding{
        application(job,&id)?;
        info=workspace::indicators(&id)?;
        if info["appReady"]!=true{return Err("尚未完成飞书应用绑定，已保留本机进度。".into())}
    }else if let Some(why)=docker::refused(&id){return Err(why)}
    progress(job,3,"done","已绑定飞书应用。")?;
    let members=||workspace::deployment_audience("audienceGet",&json!({"id":id}));
    let empty=info["userCount"].as_u64().unwrap_or(0)==0;
    let fresh=members()?["configured"]!=true&&!replace&&(c["new"]==true||
        docker::handle("status",&json!({"id":id}))?["running"]!=true);
    let back=!first_binding&&!empty&&!fresh;
    let (scopes,people,start)=if back{(6,4,5)}else{(4,5,6)};
    let permit=||->Res<()>{
        progress(job,scopes,"running",if back{"机器人已经在运行。正在核对飞书权限…"}else{"正在核对飞书权限…"})?;
        permissions::ensure(job,&id,first_binding)?;
        progress(job,scopes,"done","全部标配应用权限已生效。")
    };
    if back{job.dispatch("set_plan",plan(&title,true))?;}else{permit()?}
    // The QR flow owns the name. Resolve it before the first gateway
    // starts so its profile, welcome prompt and picker all agree.
    if field(c,"name").starts_with("待绑定飞书 · ")&&let Ok(bot)=docker::standing(&id){
        let ver=job.lock().knowledge_version;
        if bot["name"].as_str().is_some_and(|s|s.encode_utf16().count()<=80){
            let row=workspace::handle("profile",&json!({"id":id,"version":ver,"name":bot["name"]}))?;
            job.lock().knowledge_version=row["version"].as_u64();
        }
        job.lock().ui["feishuName"]=bot["name"].clone();
    }
    if empty||fresh{
        let mut access=members()?;
        access["suggestAll"]=json!(!replace&&access["configured"]!=true&&(c["new"]==true||first_binding||empty));
        progress(job,people,"running","确认哪些成员可以使用机器人。")?;
        job.ask(json!({"type":"audience","question":"谁可以使用这台机器人？","access":access}))?;
        progress(job,people,"done","已保存成员范围。")?;
    }else{
        progress(job,people,"done","沿用已确认的成员范围，可在「管理」中修改。")?;
    }
    progress(job,start,"running","正在启动 Hermes 网关和独立 Linux 工作容器。")?;
    let v=docker::handle("status",&json!({"id":id}))?;
    if v["running"]!=true{
        docker::handle("launch",&json!({"id":id}))?;
    }else if job.lock().ui["materialsApplied"]==true{
        docker::handle("start",&json!({"id":id}))?;
    }else if v["workRunning"]==true{
        model::attach(&id)?;
    }else{return Err("工作容器没有启动。请在「管理」中重新启动这台机器人，再点「续办」。".into())}
    let clock=Instant::now();
    let mut previous=None;
    loop{
        job.lock().ready()?;
        let checked=docker::handle("status",&json!({"id":id}))?;
        if checked["running"]!=true || checked["workRunning"]!=true{
            return Err("机器人启动后又退出了。请用「检查与维护」查看原因，处理后点「续办」。".into())
        }
        if checked["feishu"]=="connected" && checked["modelOnline"]==true{
            if checked["feishuName"].is_string(){job.lock().ui["feishuName"]=checked["feishuName"].clone();}
            break
        }
        let elapsed=clock.elapsed().as_secs();
        if elapsed>=180{
            return Err("容器已启动，飞书连接仍在重试。网络恢复后点「续办」即可，不用重扫。".into())
        }
        let key=(checked["feishu"]=="disconnected",elapsed/5);
        if previous!=Some(key){
            let reason=if key.0{"暂未连上飞书，正在自动重试。"}else{"正在等待飞书长连接握手。"};
            progress(job,start,"running",&format!("{reason}请等连接成功后再发消息。已等待 {elapsed} 秒。"))?;
            previous=Some(key)
        }
        for _ in 0..7{thread::sleep(Duration::from_millis(200));job.lock().ready()?;}
    }
    progress(job,start,"done","飞书长连接、工作容器和本机模型通道均已就绪。")?;
    if back{
        // Shown when the person stops here or the check fails.
        job.lock().ui["report"]=json!("机器人已经在运行。只有飞书权限还没有核对完，缺少的权限开通后点「续办」即可。");
        permit()?;
        job.lock().ui["report"]=json!("");
    }
    progress(job,7,"running","在飞书私聊试用一个示例，核对实际回复。")?;
    let answer=job.dispatch("confirm_delivery",json!({}))?;
    let verified=answer["approved"]==true;
    progress(job,7,if verified{"done"}else{"blocked"},if verified{
        "本人已核对实际回复。"
    }else{"服务已启动，真实飞书收发仍待验证。"})?;
    let summary=if verified{"部署完成，已核对飞书私聊回复。"}else{"机器人已在本机运行。核对飞书应用发布和实际回复后可续办。"};
    job.dispatch("complete_task",json!({"success":verified,"summary":summary}))?;
    Ok(())
}
