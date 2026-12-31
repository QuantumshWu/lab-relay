//! Claude Code for the desks: the program as its maker publishes it, in one volume of this PC for all its robots. It only ever runs
//! in containers of our image. What it asks of a model is answered by the Codex or Claude Code that is signed in on this PC.
use crate::{assets,cli,docker,image,os,workspace};
use serde_json::{json,Value};
use std::{env,fs,io::{BufRead,BufReader},path::PathBuf,process::Stdio,sync::{Mutex,mpsc},thread,time::{Duration,Instant}};

type Res<T>=Result<T,String>;
const PLACE:&str="/opt/brains";
const POLICY:&str="/opt/labtwin/policy";
/// This computer, as a container calls it.
const HOST:&str="host.docker.internal";
pub(crate) const UNSET:&str="这台机器人没有可用的模型设置。请在 LabTwin 的「机器人模型」中选择 Codex、Claude Code 或 API。";
const BROKEN:&str=concat!("Docker 没有装好 Claude Code。请检查 ",os::docker::engine!()," 和网络，然后再试。已下载的部分不会重复下载。");
/// What is being fetched right now, for a window that wants to show it.
static FETCHING:Mutex<String>=Mutex::new(String::new());

/// The volume belongs to this PC and not to one robot. A trial names another one and leaves the real one alone.
fn volume()->String{
    let place=env::var("LABTWIN_VOLUMES").ok().filter(|s|!s.is_empty()).unwrap_or(if cfg!(test){"lt"}else{"labtwin"}.into());
    format!("{place}-programs")
}
/// The files that say which versions belong to this one. npm installs exactly these.
fn lock()->&'static [u8]{
    assets::RUNTIME.iter().find(|(name,_)|*name=="policy/brains/package-lock.json").map_or(&[],|f|f.1)
}
/// The folder of these versions in the volume, named like programs.py names it.
pub fn lock_hash()->String{
    use sha2::{Digest,Sha256};
    format!("{:x}",Sha256::digest(lock()))
}
fn version()->Value{
    serde_json::from_slice::<Value>(lock()).map(|mut v|v["packages"]["node_modules/@anthropic-ai/claude-code"]["version"].take()).unwrap_or(Value::Null)
}
/// What `docker run` needs so that Claude Code can work in the container: the program and the way to the network.
pub fn run_args()->Res<Vec<String>>{Ok(shared(false))}
fn shared(install:bool)->Vec<String>{
    let mut args=vec!["--mount".into(),format!("type=volume,source={},target={PLACE}{}",volume(),if install{""}else{",readonly"})];
    // The password of a proxy is not for everybody who has a desk.
    let way=network(cli::proxy().filter(|p|install||!p.contains('@')),env::var("NO_PROXY").ok());
    if way.first().is_some_and(|(_,proxy)|proxy.contains(HOST)){args.extend(os::docker::HOST.iter().map(|s|(*s).to_owned()))}
    args.extend(way.into_iter().flat_map(|(k,v)|["--env".into(),format!("{k}={v}")]));
    args
}
/// The proxy of this PC as a container sees it. Feishu is reached without it, as by the robot itself.
fn network(proxy:Option<String>,except:Option<String>)->Vec<(&'static str,String)>{
    let Some(proxy)=proxy else{return vec![]};
    let (scheme,rest)=proxy.split_once("://").unwrap_or(("http",&proxy));
    let (user,host)=rest.rsplit_once('@').map_or(("",rest),|(u,h)|(&rest[..=u.len()],h));
    let port=["127.0.0.1","localhost","[::1]"].iter().find_map(|own|host.strip_prefix(own)).filter(|p|p.is_empty()||p.starts_with([':','/']));
    let proxy=format!("{scheme}://{user}{}",port.map_or(host.to_owned(),|port|format!("{HOST}{port}")));
    let except=except.into_iter().filter(|s|!s.is_empty())
        .chain([format!("localhost,127.0.0.1,::1,{HOST},.feishu.cn,.larksuite.com")]).collect::<Vec<_>>().join(",");
    vec![("HTTPS_PROXY",proxy.clone()),("HTTP_PROXY",proxy),("NO_PROXY",except)]
}

/// Whether the versions that belong to this one are complete in the volume.
pub fn installed()->Res<bool>{
    let exe=docker::program()?;
    if !docker::image_ready()?{return Ok(false)}
    let found=docker::hidden(docker::cli(&exe).args(["run","--rm","--pull","never","--network","none"]).args(shared(false))
        .args(["--entrypoint","/usr/bin/test",image::TAG,"-d"]).arg(format!("{PLACE}/{}",lock_hash())),90)?;
    match found.code{Some(0)=>Ok(true),Some(1)=>Ok(false),_=>Err(BROKEN.into())}
}
/// The files of programs.py for a container that belongs to no robot.
fn policy()->Res<PathBuf>{
    let dir=crate::data()?.join("programs");
    for (name,bytes) in assets::RUNTIME.iter().filter_map(|(n,b)|Some((n.strip_prefix("policy/")?,b))).filter(|(n,_)|*n=="programs.py"||n.starts_with("brains/")){
        let file=workspace::child(&dir,name)?;
        if fs::read(&file).is_ok_and(|b|b==*bytes){continue}
        let folder=file.parent().unwrap_or(&dir);
        fs::create_dir_all(folder).map_err(|_|"无法写入本机应用目录。请检查磁盘空间和访问权限。")?;
        workspace::replace(folder,&file,bytes)?;
    }
    Ok(dir)
}
/// programs.py tells in lines of JSON how far it is. The last of them also says why it has failed.
fn install(tick:&mut dyn FnMut(&str)->Res<()>)->Res<()>{
    static ONE:Mutex<()>=Mutex::new(());
    let _one=ONE.lock().unwrap_or_else(|e|e.into_inner());
    let (exe,name)=(docker::program()?,format!("{}-{}",volume(),std::process::id()));
    let mut child=os::quiet(docker::cli(&exe).args(["run","--rm","--init","--pull","never","--name",&name]).args(shared(true))
        .args(["--mount",&docker::bind(&policy()?,POLICY),"--user","0:0","--entrypoint","/usr/local/bin/python3",image::TAG,"-I","-B","-u"]).arg(format!("{POLICY}/programs.py")))
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_|BROKEN)?;
    let (tx,lines)=mpsc::channel();
    let from=child.stdout.take().ok_or(BROKEN)?;
    thread::spawn(move||for line in BufReader::new(from).lines().map_while(Result::ok){
        if let Some(text)=serde_json::from_str::<Value>(&line).ok().as_ref().and_then(|v|v["text"].as_str()) && tx.send(text.to_owned()).is_err(){break}
    });
    let (begin,mut said,mut heard)=(Instant::now(),"正在安装 Claude Code…".to_owned(),false);
    let stopped=loop{
        match lines.recv_timeout(Duration::from_secs(1)){
            Ok(text)=>{said=text;heard=true}
            Err(mpsc::RecvTimeoutError::Timeout)=>{}
            Err(_)=>return if child.wait().is_ok_and(|s|s.success()){Ok(())}else{Err(if heard{said}else{BROKEN.into()})},
        }
        if let Err(e)=tick(&said){break e}
        if begin.elapsed()>Duration::from_secs(2*3600){break BROKEN.into()}
    };
    // The container does not end with the command that has started it.
    let _=docker::hidden(docker::cli(&exe).args(["rm","--force",&name]),30);
    let _=child.kill();
    let _=child.wait();
    Err(stopped)
}
/// Everything that all robots of this PC need before one can start: our image and Claude Code. Only what is missing is fetched.
pub fn prepare(mut tick:impl FnMut(&str)->Res<()>)->Res<()>{
    struct Over;
    impl Drop for Over{fn drop(&mut self){fetching(String::new())}}
    let _over=Over;
    let mut tell=|text:&str|{fetching(text.to_owned());tick(text)};
    docker::prepare_image(&mut tell)?;
    if !installed()?{install(&mut tell)?}
    Ok(())
}
fn fetching(text:String){*FETCHING.lock().unwrap_or_else(|e|e.into_inner())=text}
/// For the window. While something is being fetched it says what, without asking Docker as well.
pub fn status()->Res<Value>{
    let now=FETCHING.lock().unwrap_or_else(|e|e.into_inner()).clone();
    Ok(if now.is_empty(){json!({"installed":installed()?,"version":version()})}else{json!({"installed":false,"version":version(),"progress":now})})
}
/// Whose model answers for a robot: the program of this PC and what the owner has chosen in it. An empty choice is up to that program.
pub fn settings(id:&str)->Res<Value>{
    let a=workspace::assistant(id)?.ok_or(UNSET)?;
    let chosen=|k:&str|a["settings"][k].as_str().unwrap_or("");
    Ok(json!({"source":a["kind"],"custom":a["custom"],"model":chosen("model"),"effort":chosen("effort"),"speed":chosen("speed"),"context":a["settings"]["context"]}))
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn a_container_reaches_the_proxy_of_this_pc_and_feishu_without_it(){
        let seen=|proxy:&str,except:Option<&str>|{
            let v=network(Some(proxy.into()),except.map(Into::into));
            assert_eq!((v[0].0,v[1].0,v[2].0,&v[0].1),("HTTPS_PROXY","HTTP_PROXY","NO_PROXY",&v[1].1));
            (v[0].1.clone(),v[2].1.clone())
        };
        for (own,there) in [("http://127.0.0.1:7897","http://host.docker.internal:7897"),("localhost:7897","http://host.docker.internal:7897"),
            ("http://[::1]:7897/","http://host.docker.internal:7897/"),("http://me:word@127.0.0.1:8080","http://me:word@host.docker.internal:8080"),
            // Another computer has the same name everywhere.
            ("http://proxy.lab.example:3128","http://proxy.lab.example:3128"),("http://127.0.0.11:3128","http://127.0.0.11:3128")]{
            assert_eq!(seen(own,None).0,there,"{own}");
        }
        assert!(seen("http://127.0.0.1:1",None).1.split(',').any(|h|h==".feishu.cn"));
        assert!(seen("http://127.0.0.1:1",Some("lab.example")).1.starts_with("lab.example,localhost,"));
        assert!(network(None,Some("x".into())).is_empty());
    }
    #[test]fn desks_can_only_read_the_programs_and_a_test_has_its_own_volume(){
        let args=run_args().unwrap();
        assert_eq!(args[..2],["--mount","type=volume,source=lt-programs,target=/opt/brains,readonly"]);
        assert!(!shared(true)[1].contains("readonly"));
        assert!(lock_hash().len()==64);
    }
}
