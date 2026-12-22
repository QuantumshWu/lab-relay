//! Local, user-initiated cleanup. No agent tool or command-line delete entry point.
use crate::{docker, jobs, workspace};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{fs,io::Read,path::Path,sync::Mutex,time::{Duration,Instant,SystemTime,UNIX_EPOCH}};

type Res<T> = Result<T,String>;
const CHANGED:&str="机器人或资源已变化，请重新打开删除确认。";
const FOREIGN:&str="无法确认目录属于这台机器人，未删除。";
const IO:&str="本机目录无法访问，请检查文件占用和权限。";
struct Removal {id:String, ticket:String, identity:String, docker:Value}
static PENDING: Mutex<Option<Removal>>=Mutex::new(None);

fn read_small(path:&Path,limit:u64)->Res<Vec<u8>>{
    workspace::check_link(path)?;
    let mut buf=Vec::new();
    fs::File::open(path).and_then(|f|f.take(limit+1).read_to_end(&mut buf)).map_err(|_|IO)?;
    if buf.len() as u64>limit{return Err(FOREIGN.into())}
    Ok(buf)
}

// Old rendering formats may not be deployable. Match the local ownership
// markers instead of requiring a byte match to the newest Markdown template.
fn identity(dir:&Path,id:&str)->Res<(Value,String)>{
    workspace::check_link(dir)?;
    let meta=fs::symlink_metadata(dir).map_err(|_|IO)?;
    if !meta.is_dir(){return Err(FOREIGN.into())}
    let project=read_small(&workspace::child(dir,".env")?,512)?;
    if project!=format!("COMPOSE_PROJECT_NAME=labrelay-{id}\n").as_bytes(){return Err(FOREIGN.into())}
    let soul=read_small(&workspace::child(dir,"published/SOUL.md")?,16*1024*1024)?;
    let ver=std::str::from_utf8(&soul).ok().and_then(|s|s.lines().next())
        .and_then(|s|s.strip_prefix("<!-- LabTwin v"))
        .and_then(|s|s.strip_suffix(" -->")).and_then(|s|s.parse::<u64>().ok())
        .filter(|v|*v>0).ok_or(FOREIGN)?;
    let history=read_small(&workspace::child(dir,&format!("history/v{ver:08}.json"))?,16*1024*1024)?;
    let doc:Value=serde_json::from_slice(&history).map_err(|_|FOREIGN)?;
    if doc["id"]!=id||doc["version"]!=ver{return Err(FOREIGN.into())}
    let name=doc["name"].as_str().filter(|n|!n.trim().is_empty()&&n.chars().count()<=80&&
        !n.chars().any(char::is_control)&&!workspace::looks_private(n)).ok_or(FOREIGN)?;
    let mut digest=Sha256::new();
    digest.update(format!("{:?}",meta.created().ok()).as_bytes());
    digest.update(&soul);
    digest.update(&history);
    for file in ["compose.yaml","state/.env","assistant.json","access/members.json"]{
        let p=workspace::child(dir,file)?;
        if p.try_exists().map_err(|_|IO)?{digest.update(Sha256::digest(read_small(&p,1024*1024)?));}
    }
    Ok((json!({"name":name,"id":id,"version":ver,"feishuName":workspace::bot_name(dir),
        "hasBackups":workspace::child(dir,"backups")?.is_dir()}),format!("{:x}",digest.finalize())))
}

// Docker Desktop represents Linux AF_UNIX sockets as non-traversable
// Windows reparse points. Verify the tag, not just the file extension.
#[cfg(windows)]
fn local_socket(path:&Path)->bool{
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{FindFirstFileW,FindClose,WIN32_FIND_DATAW,FILE_ATTRIBUTE_DIRECTORY}};
    let wide=path.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
    unsafe {
        let mut info:WIN32_FIND_DATAW=std::mem::zeroed();
        let handle=FindFirstFileW(wide.as_ptr(),&mut info);
        if handle==INVALID_HANDLE_VALUE{return false}
        FindClose(handle);
        info.dwReserved0==0x80000023 && info.dwFileAttributes&FILE_ATTRIBUTE_DIRECTORY==0
    }
}
fn safe_tree(dir:&Path)->Res<()>{
    // Only allow deletion of a verified, self-contained LabTwin instance.
    let mut todo=vec![dir.to_owned()];
    while let Some(parent)=todo.pop(){
        workspace::check_link(&parent)?;
        for file in fs::read_dir(&parent).map_err(|_|IO)?{
            let file=file.map_err(|_|IO)?;
            let p=file.path();
            if let Err(e)=workspace::check_link(&p){
                #[cfg(windows)]
                if p.starts_with(dir.join("state"))&&p.extension().is_some_and(|ext|ext=="sock")&&local_socket(&p){continue}
                return Err(e)
            }
            if parent==dir{
                let key=file.file_name().to_string_lossy().into_owned();
                if !matches!(key.as_str(),".env"|".publish.lock"|"compose.yaml"|"assistant.json"|"model.lock"|
                    "model.ready"|"resources"|".resources.json"|"state"|"history"|"policy"|"published"|
                    ".labtwin-owner"|".workers.lock"|"access"|"instruments"|"machine-work"|
                    "runtime-backups"|"backups"|".upgrade"|".docker-removal.json")&&!key.starts_with(".scope-request-"){
                    return Err("实例根目录有额外文件，请先移出自存文件后再删除。".into())
                }
            }
            if file.file_type().map_err(|_|IO)?.is_dir(){todo.push(p)}
        }
    }
    Ok(())
}

fn local_robots()->Res<Value>{
    let root=workspace::root()?;
    let mut rows=vec![];
    if !root.try_exists().map_err(|_|IO)?{return Ok(json!(rows))}
    let broken=workspace::handle("issues",&json!({}))?;
    for item in fs::read_dir(&root).map_err(|_|IO)?{
        let entry=item.map_err(|_|IO)?;
        let Some(id)=entry.file_name().to_str().map(str::to_owned)else{continue};
        let dir=workspace::path_for(&id);
        let known=dir.clone().and_then(|dir|identity(&dir,&id));
        let mut issue=broken.as_array().into_iter().flatten().find(|x|x["id"]==id).map(|x|x["message"].clone());
        // `issues` checks the text only. A changed .env stops a robot as well.
        if issue.is_none()&&known.is_err()&&dir.as_ref().is_ok_and(|dir|dir.is_dir()){
            issue=workspace::verify_runtime(&id).err().map(Value::from)
        }
        // A robot that fails verification stays visible, with the reason.
        let mut row=match known{
            Ok((row,_))=>row,
            Err(_) if issue.is_some()=>json!({"id":id,"name":id,"feishuName":dir.ok().and_then(|dir|workspace::bot_name(&dir))}),
            Err(_)=>continue
        };
        row["bound"]=json!(workspace::audience_portal(&id,"appOwner").is_ok());
        match issue{
            Some(message)=>row["issue"]=message,
            None=>row["runtimeCurrent"]=json!(workspace::verify_runtime(&id).is_ok())
        }
        rows.push(row)
    }
    rows.sort_by_key(|r|r["name"].as_str().unwrap_or("").to_owned());
    Ok(Value::Array(rows))
}
fn preview(id:&str)->Res<Value>{
    let path=workspace::path_for(id)?;
    let (mut item,signature)=identity(&path,id)?;
    safe_tree(&path)?;
    let expected=docker::removal_info(id)?;
    let ticket=format!("{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos());
    item["ticket"]=json!(ticket);
    for key in ["containers","volumes","networks","running","offline"]{item[key]=expected[key].clone()}
    *PENDING.lock().map_err(|_|CHANGED)?=Some(Removal{id:id.into(),ticket,identity:signature,docker:expected});
    Ok(item)
}

fn exclusive_file(dir:&Path,leaf:&str,timeout:Duration)->Res<Option<fs::File>>{
    let file=workspace::child(dir,leaf)?;
    if !file.try_exists().map_err(|_|IO)?{return Ok(None)}
    let f=fs::OpenOptions::new().read(true).write(true).open(file).map_err(|_|IO)?;
    let start=Instant::now();
    while f.try_lock().is_err(){
        if start.elapsed()>=timeout{return Err("此机器人的本机任务仍在收尾，请稍后重试。".into())}
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(Some(f))
}
fn remove_local(a:&Value)->Res<Value>{
    let plan=PENDING.lock().map_err(|_|CHANGED)?.take().ok_or(CHANGED)?;
    if a["ticket"]!=plan.ticket||a["id"]!=plan.id||a["confirmed"]!=true{return Err(CHANGED.into())}
    let id=&plan.id;
    let root=workspace::root()?;
    let dir=workspace::path_for(id)?;
    if dir.parent()!=Some(root.as_path())||dir.file_name()!=Some(std::ffi::OsStr::new(id)){return Err(FOREIGN.into())}
    let publish=exclusive_file(&dir,".publish.lock",Duration::ZERO)?;
    if identity(&dir,id)?.1!=plan.identity{return Err(CHANGED.into())}
    safe_tree(&dir)?;
    docker::remove_instance(id,&plan.docker)?;
    // Let the broker observe the closed Docker pipe. Never kill a system-wide CLI.
    let model=exclusive_file(&dir,"model.lock",Duration::from_secs(12))?;
    if identity(&dir,id)?.1!=plan.identity{return Err(CHANGED.into())}
    drop(model);drop(publish);
    let stage=workspace::child(&root,&format!(".removing-{}",plan.ticket))?;
    if stage.try_exists().map_err(|_|IO)?||stage.parent()!=Some(root.as_path()){return Err(CHANGED.into())}
    fs::rename(&dir,&stage).map_err(|_|"Docker 资源已处理，本机目录仍被占用。请关闭占用文件的程序后重试。")?;
    let outcome=(||->Res<()>{
        if identity(&stage,id)?.1!=plan.identity{return Err(CHANGED.into())}
        safe_tree(&stage)?;
        fs::remove_dir_all(&stage).map_err(|_|"部分本机文件仍被占用。请检查实例目录后再试。".to_owned())
    })();
    if let Err(error)=outcome{
        if !dir.exists()&&stage.exists()&&fs::rename(&stage,&dir).is_err(){
            return Err(format!("清理未完成，残余文件保留在本机机器人目录的 .removing-{}。",plan.ticket))
        }
        return Err(error)
    }
    let record=workspace::child(&crate::data()?,"dialog/last.json")?;
    if let Ok(bytes)=read_small(&record,65536)&&serde_json::from_slice::<Value>(&bytes).is_ok_and(|s|s["id"]==*id){
        let _=fs::remove_file(record);
    }
    Ok(json!({"removed":true,"id":id}))
}

pub fn handle(op:&str,a:&Value)->Res<Value>{
    match op{
        "localRobots"=>local_robots(),
        "robotRemovalPreview"=>preview(a["id"].as_str().ok_or(FOREIGN)?),
        "localImages"=>docker::image_cleanup::list(),
        "removeLocalRobot"|"removeLocalImage"=>{
            if a["confirmed"]!=true{return Err("请先在窗口确认删除。".into())}
            let _lease=jobs::operation_lock()?;
            if op=="removeLocalRobot"{remove_local(a)}else{docker::image_cleanup::remove(a)}
        }
        _=>Err("未知本机管理操作。".into())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn cleanup_requires_confirmation_before_opening_any_resources(){
        for op in ["removeLocalRobot","removeLocalImage"]{
            assert_eq!(handle(op,&json!({})).unwrap_err(),"请先在窗口确认删除。");
        }
    }
    #[test]
    fn robots_that_fail_verification_stay_listed_with_the_reason(){
        // The robots folder comes from the environment, so this runs in a process of its own.
        if std::env::var_os("LABTWIN_LIST_TEST").is_none(){
            let dir=std::env::temp_dir().join(format!("labtwin-list-test-{}",std::process::id()));
            fs::create_dir(&dir).unwrap();
            let run=std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact","cleanup::tests::robots_that_fail_verification_stay_listed_with_the_reason"])
                .env("LABRELAY_HOME",&dir).env("LABTWIN_LIST_TEST","1").output().unwrap();
            fs::remove_dir_all(dir).unwrap();
            let report=String::from_utf8_lossy(&run.stdout);
            assert!(run.status.success()&&report.contains("1 passed"),"{report}");
            return
        }
        let root=workspace::root().unwrap();
        assert!(root.starts_with(std::env::temp_dir()));
        for id in ["fine","edited","headless","env"]{
            workspace::handle("create",&json!({"id":id,"name":"测试","domain":"实验","scope":"测试","notes":"室温"})).unwrap();
        }
        let soul=root.join("edited/published/SOUL.md");
        fs::write(&soul,fs::read_to_string(&soul).unwrap()+"改动").unwrap();
        fs::write(root.join("headless/published/SOUL.md"),"改动").unwrap();
        fs::write(root.join("env/.env"),"HTTPS_PROXY=127.0.0.1:1").unwrap();
        fs::write(root.join("file"),"").unwrap();
        std::process::Command::new("cmd").args(["/c","mklink","/J"]).arg(root.join("linked")).arg(root.join("fine")).output().unwrap();
        let rows=local_robots().unwrap();
        let row=|id:&str|rows.as_array().unwrap().iter().find(|r|r["id"]==id).unwrap_or_else(||panic!("{id}: {rows}"));
        assert!(row("fine")["runtimeCurrent"]==true&&row("fine")["issue"].is_null());
        assert!(row("edited")["version"]==1&&row("edited")["issue"].is_string());
        assert_eq!(rows.as_array().unwrap().len(),5);
        for id in ["headless","linked","env"]{assert!(row(id)["version"].is_null()&&row(id)["issue"].is_string());}
    }
    #[test]
    fn cleanup_snapshot_requires_matching_profile_and_rejects_unmanaged_files(){
        let id="bot-11111111";
        let base=std::env::temp_dir();
        let dir=base.join(format!("labtwin-delete-test-{}-{}",std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        assert_eq!(dir.parent(),Some(base.as_path()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("published")).unwrap();
        fs::create_dir(dir.join("history")).unwrap();
        fs::write(dir.join(".env"),format!("COMPOSE_PROJECT_NAME=labrelay-{id}\n")).unwrap();
        fs::write(dir.join("published/SOUL.md"),"<!-- LabTwin v1 -->\n").unwrap();
        fs::write(dir.join("history/v00000001.json"),json!({"id":id,"name":"测试","version":1}).to_string()).unwrap();
        assert!(safe_tree(&dir).is_ok());
        let (_,first)=identity(&dir,id).unwrap();
        assert!(identity(&dir,"bot-22222222").is_err());
        fs::write(dir.join("compose.yaml"),"services: {}").unwrap();
        assert_ne!(identity(&dir,id).unwrap().1,first);
        fs::write(dir.join("notes.txt"),"unmanaged").unwrap();
        assert!(safe_tree(&dir).is_err());
        assert!(dir.join("notes.txt").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
