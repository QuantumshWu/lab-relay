//! One process for each running robot, beside the window: it holds the connection to the robot's service and starts its desks (desks.rs).
//! It lives as long as the robot and needs no window.
use crate::{brains,clients,docker::{self,desks::Desks},os,workspace};
use serde_json::json;
use std::{collections::BTreeMap,env,fs,io::Write,path::{Path,PathBuf},process::{Command,Stdio},thread,time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
type Res<T>=Result<T,String>;

/// The names of these two files are those of 1.7.13, whose processes an update must find.
const LOCK:&str="model.lock";
const READY:&str="model.ready";

fn lease(id:&str)->Res<fs::File>{
    fs::OpenOptions::new().create(true).write(true).read(true).truncate(false)
        .open(workspace::broker_path(id,LOCK)?).map_err(|_|"无法打开机器人的连接锁。".to_owned())
}
/// The process of this robot is alive, connected or still trying.
fn held(id:&str)->bool{
    workspace::broker_path(id,LOCK).ok().and_then(|p|fs::File::open(p).ok()).is_some_and(|f|f.try_lock().is_err())
}
fn marked(id:&str)->bool{workspace::broker_path(id,READY).is_ok_and(|p|p.is_file())}
pub fn online(id:&str)->bool{held(id)&&marked(id)}
fn mark(id:&str,on:bool)->Res<()>{
    let p=workspace::broker_path(id,READY)?;
    if on{
        fs::File::create_new(p).and_then(|mut f|f.write_all(b"ready")).map_err(|_|"连接标记写入失败。")?;
    }else if p.is_file(){
        fs::remove_file(p).map_err(|_|"连接标记被占用。")?;
    }
    Ok(())
}
/// What one round found.
#[derive(Clone,Copy,PartialEq,Debug)]
pub enum Seen{Served,Refused,NoEngine,Stopped,Missing,Changed}
/// Seconds until the next round, None to end this process. `same` counts equal
/// rounds in a row. `outage` is the time since Docker last failed to answer,
/// unless the robot was connected in between.
fn next_round(seen:Seen,same:usize,outage:Option<u64>)->Option<u64>{
    match seen{
        Seen::Served=>Some(1),
        Seen::Refused|Seen::NoEngine=>Some((1<<same.min(6)>>1).min(20)),
        // Docker brings the containers back itself, but not at once.
        Seen::Stopped if outage.is_some_and(|s|s<180)=>Some(4),
        // Look twice. A file may be locked for a moment, and a container
        // restarted in Docker Desktop is down for a moment.
        Seen::Stopped|Seen::Changed=>(same<2).then_some(3),
        Seen::Missing=>None,
    }
}
fn ours(id:&str)->bool{workspace::verify_runtime(id).is_ok()&&brains::settings(id).is_ok()}
/// A long pause ends early for a robot that is being removed, because
/// cleanup.rs waits only 12 s for this process.
fn pause(id:&str,seconds:u64){
    let file=|name|workspace::broker_path(id,name).is_ok_and(|p|p.is_file());
    for n in 1..=seconds{
        thread::sleep(Duration::from_secs(1));
        if n%4==0&&(file(".docker-removal.json")||!file("assistant.json")){return}
    }
}
pub fn broker(id:&str)->Res<()>{
    workspace::verify_runtime(id)?;
    brains::settings(id)?;
    let guard=lease(id)?;
    // The previous process may still be leaving, and online() takes the lock
    // for an instant.
    let start=Instant::now();
    while guard.try_lock().is_err(){
        if online(id)||start.elapsed()>Duration::from_secs(30){return Ok(())}
        thread::sleep(Duration::from_millis(200));
    }
    if workspace::path_for(id).is_ok_and(|dir|workspace::machine_enabled(&dir)){os::ask_early()}
    let desks=Desks::new(id)?;
    let (mut last,mut same,mut down)=(Seen::Served,0,None::<Instant>);
    loop{
        let _=mark(id,false);
        let seen=if !ours(id){Seen::Changed}else{match docker::open_pipe(id){
            Ok(mut child)=>{
                let _=desks.serve(&mut child,||mark(id,true));
                let _=child.kill();
                let _=child.wait();
                // Only a completed handshake leaves the mark.
                let served=marked(id);
                let _=mark(id,false);
                if served{down=None;Seen::Served}else{Seen::Refused}
            }
            Err(seen)=>seen,
        }};
        if seen==Seen::NoEngine{down=Some(Instant::now())}
        same=if seen==last{same+1}else{1};
        last=seen;
        let Some(seconds)=next_round(seen,same,down.map(|t|t.elapsed().as_secs()))else{break};
        pause(id,seconds);
    }
    desks.end();
    Ok(())
}
/// Keep the visible program replaceable while a robot is serving. Only the
/// exact bytes of the current executable may be used as the helper.
fn engine_copy()->Res<PathBuf>{
    use sha2::{Digest,Sha256};
    let body=env::current_exe().and_then(fs::read).map_err(|_|"无法读取程序本体。")?;
    let hash=format!("{:x}",Sha256::digest(&body));
    let dir=crate::data()?.join("engine");
    fs::create_dir_all(&dir).map_err(|_|"无法创建机器人进程的目录。")?;
    let path=dir.join(format!("LabTwin-{}{}",&hash[..20],env::consts::EXE_SUFFIX));
    if path.ancestors().any(|p|workspace::check_link(p).is_err()){return Err("机器人进程的目录不允许链接。".into())}
    if !path.exists(){
        let stage=dir.join(format!("stage-{}-{}.tmp",std::process::id(),nonce()));
        let mut f=fs::File::create_new(&stage).map_err(|_|"无法准备机器人进程。")?;
        f.write_all(&body).and_then(|_|os::runnable(&f)).and_then(|_|f.sync_all()).map_err(|_|"机器人进程的文件写入失败。")?;
        drop(f);
        if fs::rename(&stage,&path).is_err(){let _=fs::remove_file(&stage);}
    }
    if fs::read(&path).ok().as_deref()!=Some(body.as_slice()){return Err("机器人进程的文件校验失败，请核对程序来源。".into())}
    tidy(&dir,&path);
    Ok(path)
}
/// Drop the copies other versions left here. One that still serves a robot goes with a later run.
fn tidy(dir:&Path,keep:&Path){
    let digits=|s:&str|!s.is_empty()&&s.bytes().all(|b|b.is_ascii_digit());
    for item in fs::read_dir(dir).into_iter().flatten().flatten(){
        let path=item.path();
        let Some(name)=path.file_name().and_then(|s|s.to_str())else{continue};
        let copy=name.strip_prefix("LabTwin-").and_then(|s|s.strip_suffix(env::consts::EXE_SUFFIX))
            .is_some_and(|h|h.len()==20&&h.bytes().all(|b|matches!(b,b'0'..=b'9'|b'a'..=b'f')));
        let stage=name.strip_prefix("stage-").and_then(|s|s.strip_suffix(".tmp")).and_then(|s|s.split_once('-'))
            .is_some_and(|(pid,time)|digits(pid)&&digits(time))&&
            item.metadata().and_then(|m|m.modified()).is_ok_and(|t|t.elapsed().is_ok_and(|age|age.as_secs()>3600));
        if path!=keep&&(copy||stage)&&item.file_type().is_ok_and(|t|t.is_file())&&!(copy&&os::in_use(&path)){let _=fs::remove_file(&path);}
    }
}
fn nonce()->u128{SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()}
pub fn attach(id:&str)->Res<()>{
    brains::settings(id)?;
    if online(id){return Ok(())}
    let mut cmd=Command::new(engine_copy()?);
    cmd.args(["--model-host",id]).current_dir(clients::work()?)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child=os::apart(&mut cmd).spawn().map_err(|_|"无法启动机器人的本机连接。")?;
    // One that is already alive may sit in its longest pause of 20 s.
    let start=Instant::now();let mut there=false;
    while start.elapsed()<Duration::from_secs(40){
        there=online(id);
        if there{break}
        if let Ok(Some(status))=child.try_wait() && !status.success(){break}
        thread::sleep(Duration::from_millis(130));
    }
    // Somebody takes note of its end, or what is left of it stays in the list of processes.
    thread::spawn(move||{let _=child.wait();});
    if there{Ok(())}else{Err("Docker 已启动，但没有连上机器人。请检查当前实例后续办。".into())}
}
/// Reattach only to a service already started by its owner. No installation,
/// login, network model request or container start is triggered here.
/// Repeats while the window is open. A look only reads small files. Docker is
/// asked about a robot without a live process of its own, which starts a
/// process, so at most once a minute.
pub fn restore(){
    thread::spawn(||{
        let mut asked=BTreeMap::<String,Instant>::new();
        loop{
            let items=workspace::handle("list",&json!({})).unwrap_or_default();
            for item in items.as_array().into_iter().flatten(){
                if item["runtimeCurrent"]!=true||item["appReady"]!=true||!item["selectedClient"].is_string(){continue}
                if let Some(id)=item["id"].as_str() && !held(id) && asked.get(id).is_none_or(|t|t.elapsed()>=Duration::from_secs(60)){
                    asked.insert(id.to_owned(),Instant::now());
                    if docker::serving(id){let _=attach(id);}
                }
            }
            thread::sleep(Duration::from_secs(15));
        }
    });
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn the_process_outlives_a_docker_outage_but_not_the_robot(){
        use Seen::*;
        // Docker away or a failing handshake: never give up, at most 20 s apart.
        for seen in [NoEngine,Refused]{
            let waits:Vec<_>=(1..500).map(|n|next_round(seen,n,Some(0)).unwrap()).collect();
            assert!(waits.is_sorted()&&waits[0]==1&&waits[498]==20);
        }
        // Docker is back and still shows the containers as stopped.
        for (t,n) in [(0,1),(60,15),(179,45)]{assert!(next_round(Stopped,n,Some(t)).is_some_and(|s|s<=5))}
        assert_eq!(next_round(Stopped,46,Some(180)),None);
        // A normal stop or a new template ends it within the 12 s cleanup.rs allows.
        for seen in [Stopped,Changed]{
            assert_eq!((next_round(seen,1,None),next_round(seen,2,None)),(Some(3),None));
        }
        assert_eq!(next_round(Changed,2,Some(5)),None);
        assert_eq!(next_round(Missing,1,None),None);
        assert_eq!(next_round(Missing,1,Some(5)),None);
        assert_eq!(next_round(Served,9,None),Some(1));
    }
    #[test] fn old_engine_copies_go_unless_they_run(){
        let dir=crate::os::temp().join(format!("labtwin-engine-test-{}-{}",std::process::id(),nonce()));
        fs::create_dir(&dir).unwrap();
        let name=|c:char|dir.join(format!("LabTwin-{}{}",c.to_string().repeat(20),env::consts::EXE_SUFFIX));
        for c in ['a','b','c']{os::odd(3,&name(c));}
        let kept=["LabTwin.exe","LabTwin-0123.exe","LabTwin-AAAAAAAAAAAAAAAAAAAA.exe","LabTwin-aaaaaaaaaaaaaaaaaaaa.exe.bak",
            "stage-1-x.tmp","stage-12-34.tmp","notes.txt"];
        for f in kept.iter().chain(&["stage-9-8.tmp"]){fs::write(dir.join(f),"x").unwrap();}
        fs::File::options().write(true).open(dir.join("stage-9-8.tmp")).unwrap()
            .set_modified(SystemTime::now()-Duration::from_secs(7200)).unwrap();
        fs::create_dir(name('d')).unwrap();
        let mut busy=os::quiet(Command::new(name('b')).args(["-n","60","127.0.0.1"])).stdout(Stdio::null()).spawn().unwrap();
        tidy(&dir,&name('a'));
        let left=(name('a').is_file(),name('b').is_file(),name('c').exists(),name('d').is_dir());
        let _=busy.kill();let _=busy.wait();
        assert_eq!(left,(true,true,false,true));
        assert!(kept.iter().all(|f|dir.join(f).is_file())&&!dir.join("stage-9-8.tmp").exists());
        // Windows can keep the image open for a moment after the process ended.
        for _ in 0..20{tidy(&dir,&name('a'));if !name('b').exists(){break}thread::sleep(Duration::from_millis(100));}
        assert!(!name('b').exists()&&name('a').is_file());
        fs::remove_dir_all(dir).unwrap();
    }
}
