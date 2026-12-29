//! Docker Desktop is all that a Mac needs. The person installs it, LabTwin can open it.
use serde_json::{Value,json};
use std::{sync::atomic::{AtomicBool,Ordering},thread,time::Duration};

type Res<T>=Result<T,String>;
const BUSY:&str="环境准备正在进行。请处理 Docker Desktop 的窗口后再检测。";
static AT_WORK:AtomicBool=AtomicBool::new(false);

#[derive(Default)]
struct Facts{app:bool,installed:bool,compose:bool,engine:bool,late:bool,denied:bool,old:bool,launched:bool}
impl Facts{
    fn collect()->Self{
        let docker=crate::docker::handle("probe",&json!({})).unwrap_or(Value::Null);
        let mut f=Self{app:super::docker::app().is_some(),installed:docker["installed"]==true,compose:docker["compose"]==true,
            engine:docker["engine"]==true,late:docker["late"]==true,denied:docker["permissionDenied"]==true,
            old:docker["old"]==true,launched:false};
        f.launched=f.app&&!f.engine&&super::system("/usr/bin/pgrep").args(["-f","/Docker.app/Contents/MacOS/"]).output().is_ok_and(|o|o.status.success());
        f
    }
    fn next(&self)->(&'static str,&'static str){
        if self.engine&&self.compose{return ("ready","本机 Docker Desktop 引擎和 Compose 已通过检测。")}
        if self.denied{return ("manual",super::docker::DENIED)}
        if self.old{return ("manual",crate::docker::OLD)}
        if !self.app{return ("manual",super::docker::MISSING)}
        if self.launched{return ("manual","Docker Desktop 已打开。请本人查看首次使用协议或启动提示，等引擎就绪后点「续办」。")}
        if self.installed&&!self.engine&&(self.compose||self.late){return ("docker_start","可打开现有 Docker Desktop。首次使用协议需本人阅读决定，启动后点「续办」。")}
        if self.late{return ("manual",crate::docker::SLOW)}
        ("manual","Docker Desktop 的命令行或 Compose 不完整。请从 Docker 官网重新下载安装。")
    }
    fn value(&self)->Value{
        let (next,detail)=self.next();
        json!({"installed":self.installed,"compose":self.compose,"engine":self.engine,"permissionDenied":self.denied,
            "next":next,"detail":detail,"rebootRequired":false,"busy":false,"starting":self.launched&&!(self.denied||self.old)})
    }
}
pub fn inspect()->Value{
    let mut v=Facts::collect().value();
    if AT_WORK.load(Ordering::Acquire){v["detail"]=json!(BUSY);v["busy"]=json!(true);v["starting"]=json!(false);v["next"]=json!("manual")}
    v
}
pub fn perform(action:&str)->Res<Value>{
    if AT_WORK.swap(true,Ordering::AcqRel){return Err(BUSY.into())}
    let result=start(action);
    AT_WORK.store(false,Ordering::Release);
    result
}
fn start(action:&str)->Res<Value>{
    let before=Facts::collect().next();
    if action!="docker_start"||before.0!=action{return Err(format!("当前不应执行该操作。{}",before.1))}
    let app=super::docker::app().ok_or(super::docker::MISSING)?;
    if !super::open(&app.to_string_lossy()){return Err("无法打开 Docker Desktop。请自行打开它。".into())}
    thread::sleep(Duration::from_secs(4));
    let after=Facts::collect();
    let mut v=after.value();
    if !after.engine{
        v["next"]=json!("manual");v["starting"]=json!(true);
        v["detail"]=json!("已请求启动 Docker Desktop。请阅读并决定首次使用协议，等引擎就绪后点「续办」。");
    }
    Ok(v)
}

#[cfg(test)]
#[test]
fn every_state_of_docker_has_its_next_step(){
    let next=|f:Facts|f.next().0;
    let there=||Facts{app:true,installed:true,compose:true,..Default::default()};
    assert_eq!(next(Facts::default()),"manual");
    assert_eq!(next(there()),"docker_start");
    assert_eq!(next(Facts{launched:true,..there()}),"manual");
    assert_eq!(next(Facts{engine:true,..there()}),"ready");
    assert_eq!(next(Facts{denied:true,..there()}),"manual");
    assert_eq!(Facts{old:true,launched:true,..there()}.next().1,crate::docker::OLD);
    assert_eq!(next(Facts{compose:false,..there()}),"manual");
    assert_eq!(next(Facts{compose:false,late:true,..there()}),"docker_start");
    assert_eq!(Facts{compose:false,late:true,engine:true,..there()}.next().1,crate::docker::SLOW);
    assert_eq!(Facts{launched:true,..there()}.value()["starting"],true);
}
