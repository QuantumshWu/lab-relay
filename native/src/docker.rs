//! The local Docker Desktop only, on Linux the local Docker Engine. No free-form commands, shell, or raw diagnostic text over IPC.
#[path="image_cleanup.rs"]
pub(crate) mod image_cleanup;
use crate::{brains,broker::{self,Seen},clients,image,pc,workspace};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use crate::os::{self,docker::{engine,program as executable,same_dir,DESKTOP,DENIED as PIPE_DENIED,MISSING as NOT_INSTALLED,NO_ENGINE}};

type Res<T> = Result<T, String>;
#[path="tex.rs"] pub(crate) mod tex;
#[path="desks.rs"] pub(crate) mod desks;
const LIMIT: usize = 512 * 1024;
/// Our programs in the containers of a robot, and who runs them there.
const PYTHON:&str="/usr/local/bin/python3";
const POLICY:&str="/opt/lab/policy";
const USER:&str="10000";
const FOREIGN: &str = "发现同名 Docker 项目或无法核验容器归属。为保护已有实例，已停止操作。请检查项目名和原目录。";
const NO_IMAGE:&str="这台电脑上还没有这一版的镜像。请先部署或启动机器人，镜像会自动下载。";
const SETUP_FIRST: &str = "无法打开设置向导。请先下载固定版本镜像，并检查本机目录访问权限。";
const LIST_FORMAT: &str = concat!(
    "{{.ID}}|{{.State}}|{{.Label \"com.docker.compose.service\"}}|",
    "{{.Label \"com.docker.compose.oneoff\"}}|",
    "{{.Label \"com.docker.compose.project.working_dir\"}}|",
    "{{.Label \"com.docker.compose.project.config_files\"}}"
);

const UNSTARTED:&str=concat!("Docker 没有启动机器人。请检查 ",engine!()," 和磁盘空间，然后重试。");
const LATE:&str="Docker 操作超时，最终状态未知。请检查引擎和实例状态后再试。";
/// A PC under load answers late. That says nothing about what is installed.
pub const SLOW:&str="Docker 很久没有回答，电脑可能正忙。请稍等一会儿再试。";
/// A desk gets parts of the volumes, which engine 26 can do first. The health checks of our services need 25.
pub const OLD:&str=concat!("这台电脑上的 ",engine!()," 太旧。请先把它更新到最新版，再继续。");

/// Docker's command line, when its engine answers.
pub(crate) fn program()->Res<PathBuf>{
    let exe=executable().ok_or(NOT_INSTALLED)?;
    engine(&exe)?;
    Ok(exe)
}
pub(crate) fn cli(exe: &Path) -> Command {
    let mut command = Command::new(exe);
    let bin = exe.parent().expect("Docker executable has a parent");
    os::docker::environment(&mut command,bin);
    command.current_dir(bin).args(["--host",&os::docker::host()]);
    command
}

/// A folder or file of this PC in a container. One field of `--mount` is a value of a CSV line, and a folder may have a comma in its name.
pub(crate) fn bind(source:&Path,target:&str)->String{
    let source=format!("source={}",source.display());
    let source=if source.contains([',','"']){format!("\"{}\"",source.replace('"',"\"\""))}else{source};
    format!("type=bind,{source},target={target},readonly")
}

#[derive(Default)]
pub(crate) struct Capture {
    pub(crate) code: Option<i32>,
    pub(crate) out: String,
    err: String,
    truncated: bool,
}

impl Capture {
    pub(crate) fn success(&self) -> bool { self.code == Some(0) }
}

fn drain(pipe:impl Read)->std::io::Result<(String,bool)>{drain_capped(pipe,LIMIT)}
fn drain_capped(mut pipe: impl Read,cap:usize) -> std::io::Result<(String, bool)> {
    let mut kept = Vec::new();
    let mut truncated = false;
    let mut buf = [0u8; 8192];
    loop {
        let size = pipe.read(&mut buf)?;
        if size == 0 { break; }
        let n = size.min(cap - kept.len());
        kept.extend_from_slice(&buf[..n]);
        truncated |= n < size;
    }
    Ok((String::from_utf8_lossy(&kept).into_owned(), truncated))
}

pub(crate) fn hidden(cmd:&mut Command,seconds:u64)->Res<Capture>{captured(cmd,seconds,Stdio::null(),LIMIT)}
fn captured(cmd:&mut Command,seconds:u64,stdin:Stdio,cap:usize)->Res<Capture>{watched(cmd,seconds,stdin,cap,&mut||{})}
/// `look` is called again and again until the program has ended.
fn watched(cmd:&mut Command,seconds:u64,stdin:Stdio,cap:usize,look:&mut dyn FnMut())->Res<Capture>{
    let mut child = os::quiet(cmd).stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|_| concat!("无法启动 ",engine!()," 命令行。"))?;
    let stdout = child.stdout.take().ok_or("未能建立 Docker 输出通道。")?;
    let stderr = child.stderr.take().ok_or("未能建立 Docker 诊断通道。")?;
    let out = thread::spawn(move || drain_capped(stdout,cap));
    let err = thread::spawn(move || drain(stderr));
    let began = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|_| "无法读取 Docker 退出状态。")? { break status; }
        if began.elapsed() > Duration::from_secs(seconds) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(LATE.into());
        }
        look();
        thread::sleep(Duration::from_millis(70));
    };
    // A detached helper might still hold a pipe even after docker.exe exited.
    // Never leave the GUI's single request worker stuck in join() in that case.
    let waited = Instant::now();
    while !out.is_finished() || !err.is_finished() {
        if waited.elapsed() > Duration::from_secs(5) {
            return Err("Docker 输出通道未能关闭。请刷新实例状态后再试。".into());
        }
        thread::sleep(Duration::from_millis(30));
    }
    let read = |handle: thread::JoinHandle<std::io::Result<(String,bool)>>|
        handle.join().ok().and_then(Result::ok).ok_or("未能读取 Docker 响应。");
    let (out,a) = read(out)?;
    let (err,b) = read(err)?;
    Ok(Capture { code:status.code(), out,err,truncated:a||b })
}

fn permission_denied(output:&Capture)->bool{
    let diagnostic=format!("{}\n{}",output.err,output.out).to_ascii_lowercase();
    !output.success()&&["permission denied","operation not permitted","access is denied","access denied","拒绝访问","权限不足"]
        .iter().any(|word|diagnostic.contains(word))
}
fn engine(exe:&Path)->Res<()>{
    let out=hidden(cli(exe).args(["info","--format","{{.OSType}}|{{.OperatingSystem}}|{{.ServerVersion}}"]),30)?;
    if out.success(){usable(out.out.trim(),DESKTOP)}else{Err(if permission_denied(&out){PIPE_DENIED}else{NO_ENGINE}.into())}
}
/// `desktop`: it has to be Docker Desktop. On Linux it is the engine of the system itself, and never Docker Desktop.
fn usable(info:&str,desktop:bool)->Res<()>{
    let (system,version)=info.strip_prefix("linux|").and_then(|s|s.rsplit_once('|')).ok_or(NO_ENGINE)?;
    if (system=="Docker Desktop")!=desktop{return Err(NO_ENGINE.into())}
    if version.split('.').next().and_then(|n|n.parse::<u32>().ok()).is_some_and(|n|n<26){return Err(OLD.into())}
    Ok(())
}

fn probe() -> Value {
    let Some(exe) = executable() else {
        return json!({"docker":engine!(),"installed":false,"compose":false,"engine":false,"detail":NOT_INSTALLED});
    };
    let (compose,result)=thread::scope(|both|{
        let compose=both.spawn(||hidden(cli(&exe).args(["compose","version","--short"]),30));
        let engine=engine(&exe);
        (compose.join().unwrap_or_else(|_|Err(LATE.into())),engine)
    });
    let late=[compose.as_ref().err(),result.as_ref().err()].into_iter().flatten().any(|e|e==LATE);
    let compose=compose.is_ok_and(|r| r.success() && !r.out.trim().is_empty());
    let available=result.is_ok();
    let is=|word|result.as_ref().is_err_and(|e|e==word);
    let (denied,old)=(is(PIPE_DENIED),is(OLD));
    let detail = if denied{PIPE_DENIED}else if old{OLD}else if late{SLOW}else if !compose {concat!("未检测到 Docker Compose 插件。请检查 ",engine!()," 的安装。")}
        else if !available {NO_ENGINE} else {concat!(engine!(),"、Compose 和本机 Linux 引擎就绪。")};
    json!({"docker":engine!(),"installed":true, "compose":compose,"engine":available,"late":late,"permissionDenied":denied,"old":old,"detail":detail})
}

#[derive(Clone,Debug)]
struct Container { id: String, state: String }

/// `old` is the robot as versions up to 1.7.13 have started it, as service hermes. An update takes it away.
#[derive(Default)]
struct Project{robot:Option<Container>,old:Option<Container>,work:Option<Container>,extra:bool}
impl Project{
    /// No setup, self-check or permission check beside the two services.
    fn alone(self)->Res<Self>{
        if self.extra{return Err("此实例还有设置或自检容器。请等待该操作结束。".into())}
        Ok(self)
    }
    /// The one that talks to Feishu.
    fn front(&self)->Option<&Container>{self.robot.as_ref().or(self.old.as_ref())}
}
fn parse_project(list:&str,root:&Path)->Res<Project>{
    let mut found=Project::default();
    for line in list.lines().filter(|s| !s.is_empty()) {
        // A pipe is invalid in a Windows pathname and is left intact by Docker's formatter.
        let fields:Vec<_> = line.split('|').collect();
        let [id,state,service,oneoff,dir,config] = fields.as_slice() else { return Err(FOREIGN.into()); };
        if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) ||
            !matches!(*service,"robot"|"hermes"|"work") || !same_dir(dir,root) || !same_dir(config,&root.join("compose.yaml")) {
            return Err(FOREIGN.into());
        }
        if oneoff.eq_ignore_ascii_case("true") { found.extra=true; continue; }
        let slot=match *service{"robot"=>&mut found.robot,"hermes"=>&mut found.old,_=>&mut found.work};
        if !oneoff.eq_ignore_ascii_case("false") || slot.is_some() { return Err(FOREIGN.into()); }
        *slot = Some(Container { id:id.to_string(), state:state.to_string() });
    }
    Ok(found)
}

#[cfg(test)]
fn owned(list:&str,root:&Path)->Res<Option<Container>>{Ok(parse_project(list,root)?.alone()?.front().cloned())}

fn inspect_runtime(exe:&Path,tag:&str)->Res<Option<String>>{
    let out=hidden(cli(exe).args(["image","inspect",tag,"--format","{{.Id}}|{{.Architecture}}"]),35)?;
    if !out.success(){
        let error=out.err.to_ascii_lowercase();
        if error.contains("no such image")||error.contains("no such object")||error.contains("not found"){return Ok(None)}
        return Err(concat!("无法核对 Docker 镜像，请检查 ",engine!(),"。").into())
    }
    let (id,arch)=out.out.trim().split_once('|').ok_or(concat!("无法核对 Docker 镜像，请检查 ",engine!(),"。"))?;
    if image::ours(id,arch)?{return Ok(Some(id.to_owned()))}
    Err("本机同名镜像与这版 LabTwin 的摘要不符，已保留原有内容。请先在「管理」核对。".into())
}
/// The kind of processor of Docker's engine. It decides which part of an image is taken, not the system of this PC.
pub(crate) fn arch()->Res<String>{
    let out=hidden(cli(&program()?).args(["version","--format","{{.Server.Arch}}"]),30)?;
    if out.success(){Ok(out.out.trim().to_owned())}else{Err(NO_ENGINE.into())}
}
/// For which processor the image has to be. As long as no engine can say it, that is the one of this computer.
pub(crate) fn processor()->String{arch().unwrap_or_else(|_|if cfg!(target_arch="aarch64"){"arm64"}else{"amd64"}.into())}
fn image_state(exe:&Path,tag:&str)->Res<bool>{Ok(inspect_runtime(exe,tag)?.is_some())}

#[derive(Default)]
struct Layers{
    listed:std::collections::BTreeSet<String>,finished:std::collections::BTreeSet<String>
}
impl Layers{
    fn observe(&mut self,line:&str){
        let Some((key,status))=line.trim().split_once(": ")else{return};
        if key.len()!=12||!key.bytes().all(|b|b.is_ascii_hexdigit()){return}
        match status{
            "Pulling fs layer"=>{self.listed.insert(key.into());}
            "Already exists"|"Download complete"|"Pull complete"=>{
                self.listed.insert(key.into());self.finished.insert(key.into());
            }
            _=>{}
        }
    }
    /// `size`: bytes of the whole download, for a PC that has nothing of it yet.
    fn status(&self,size:u64,seconds:u64,attempt:u64)->String{
        let retry=if attempt>1{format!("第 {attempt} 次连接 · ")}else{String::new()};
        let detail=if self.listed.is_empty(){"正在连接镜像仓库".to_owned()}
            else if self.listed.len()==self.finished.len(){"正在解压并核对镜像".to_owned()}
            else{format!("正在下载镜像（约 {:.1} GB），已完成 {}/{} 层",size as f64/1e9,self.finished.len(),self.listed.len())};
        format!("{retry}{detail} · 已用 {seconds} 秒")
    }
}

// Pull the versioned public tag once. The pinned digest is checked before use. Pulling repo@digest and then tagging it
// produces a second <none> entry on Docker Desktop's containerd store.
fn fetch_public<F:FnMut(&str)->Res<()>>(exe:&Path,reference:&str,size:u64,mut tick:F)->Res<()>{
    use std::io::{BufRead,BufReader};
    let dir=workspace::child(&crate::data()?,&format!(".pull-{}-{}",std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()))?;
    std::fs::create_dir(&dir).map_err(|_|"无法准备匿名镜像下载。")?;
    let result=(||->Res<()>{
        let start=Instant::now();
        let mut layers=Layers::default();
        for attempt in 1..=3{
            tick(&layers.status(size,start.elapsed().as_secs(),attempt))?;
            let mut child=os::quiet(cli(exe).env("DOCKER_CONFIG",&dir).args(["pull",reference]))
                .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
                .spawn().map_err(|_|"无法启动 Docker 下载。")?;
            let (tx,rx)=std::sync::mpsc::channel::<String>();
            for pipe in [Box::new(child.stdout.take().unwrap()) as Box<dyn Read+Send>,
                         Box::new(child.stderr.take().unwrap()) as Box<dyn Read+Send>]{
                let tx=tx.clone();
                thread::spawn(move||{
                    for line in BufReader::new(pipe).lines().map_while(Result::ok){
                        if line.len()<100 && line.as_bytes().get(12)==Some(&b':'){let _=tx.send(line);}
                    }
                });
            }
            drop(tx);
            let mut ping=Instant::now();
            let status=loop{
                for msg in rx.try_iter(){layers.observe(&msg)}
                if let Some(status)=child.try_wait().map_err(|_|"镜像下载进程状态异常。")?{break status}
                if ping.elapsed().as_secs()>=1{
                    let update=if start.elapsed().as_secs()>6*3600{Err("镜像下载已用 6 小时，先停在这里。已下载的部分会保留，下次接着下载。如果一直很慢，请检查 Docker 到 ghcr.io 的连接。".to_owned())}
                        else{tick(&layers.status(size,start.elapsed().as_secs(),attempt))};
                    if let Err(e)=update{let _=child.kill();let _=child.wait();return Err(e)}
                    ping=Instant::now();
                }
                thread::sleep(Duration::from_millis(140))
            };
            if status.success(){return Ok(())}
            if attempt!=3{thread::sleep(Duration::from_millis(800*attempt));}
        }
        Err(format!("镜像没有下载完。请检查 Docker 到 ghcr.io 的连接后再试，已下载的部分会接着用。也可以把同版离线包解压到{}。无需登录 GitHub。",os::beside!()))
    })();
    let _=std::fs::remove_dir(&dir);
    result
}
pub fn image_ready()->Res<bool>{image_state(&executable().ok_or(NOT_INSTALLED)?,image::TAG)}
/// Our image, from the file beside the program or from the registry. brains::prepare brings the rest.
pub(crate) fn prepare_image(mut tick:impl FnMut(&str)->Res<()>)->Res<()>{
    let exe=program()?;
    let lock=std::fs::OpenOptions::new().create(true).read(true).write(true).truncate(false)
        .open(crate::data()?.join("prepare-image.lock")).map_err(|_|"无法取得镜像准备锁。")?;
    lock.try_lock().map_err(|_|"本机已有镜像准备任务，请等待其完成。")?;
    if image_state(&exe,image::TAG)?{return Ok(())}
    let remote=image::registry()?;
    let arch=arch()?;
    if let Some(file)=image::archive(&arch){
        tick("正在核对并导入离线镜像…")?;
        image::verify_file(&file,&arch)?;
        if !hidden(cli(&exe).args(["load","--input"]).arg(file),3600)?.success(){
            return Err("Docker 未能导入离线镜像。请检查 Linux 引擎及可用空间。".into())
        }
    }else{
        if image_state(&exe,&remote)?{
            if !hidden(cli(&exe).args(["tag",&remote,image::TAG]),60)?.success(){
                return Err("Docker 无法标记已校验的镜像。".into())
            }
        }else{
            fetch_public(&exe,image::TAG,image::bytes(&arch)?,&mut tick)?;
        }
        tick("正在核对镜像…")?;
    }
    if !image_state(&exe,image::TAG)? {return Err("镜像没有出现在当前 Docker 引擎中。".into())}
    Ok(())
}
struct Target {
    exe: PathBuf,
    root: PathBuf,
    project: String,
}

pub(crate) const BUSY:&str="机器人仍在计算或保存环境，任务结束后可续办更新。";
// Jobs may run concurrently, but template replacement must not overlap the
// final commit of a package or source snapshot. The OS releases on exit.
pub(crate) fn job_lease(root:&Path,maintenance:bool)->Res<std::fs::File>{
    let lease=std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(workspace::child(root,".workers.lock")?).map_err(|_|"无法核对计算任务状态。")?;
    // busy() takes the same lock for an instant.
    for _ in 0..10{
        if (if maintenance{lease.try_lock()}else{lease.try_lock_shared()}).is_ok(){return Ok(lease)}
        thread::sleep(Duration::from_millis(50));
    }
    Err(if maintenance{BUSY}else{"正在更新机器人，稍后再试。"}.into())
}
/// A job, or a program it started on this PC, is running. Never waits.
pub(crate) fn busy(root:&Path)->bool{
    workspace::child(root,".workers.lock").ok().and_then(|p|std::fs::File::open(p).ok()).is_some_and(|f|f.try_lock().is_err())
}
fn full_id(id:&str)->bool{id.len()==64&&id.bytes().all(|c|c.is_ascii_hexdigit())}

impl Target {
    fn of(id:&str)->Res<Self>{
        Ok(Self{exe:executable().ok_or(NOT_INSTALLED)?,root:workspace::path_for(id)?,project:format!("labrelay-{id}")})
    }
    fn compose(&self) -> Command {
        let mut cmd = cli(&self.exe);
        if let Ok(Some(key))=workspace::owner_key(&self.root){cmd.env("LABTWIN_OWNER_KEY",key);}
        // "Tomorrow at ten" means the same to the robot as to the people around this PC.
        cmd.env("LABTWIN_ZONE",pc::zone());
        cmd.current_dir(&self.root).args(["compose","--project-name",&self.project,
            "--env-file",".env","-f","compose.yaml"]);
        cmd
    }

    /// Starts both services from the files of this version.
    fn up(&self,limit:u64)->Res<bool>{
        Ok(hidden(self.compose().args(["up","-d","--no-build","--pull","never","--force-recreate","robot"]),limit)?.success())
    }
    /// One of our programs in a container like that of the robot, which goes when it is done.
    fn beside(&self,options:&[&str],script:&str)->Command{
        let mut cmd=self.compose();
        cmd.args(["run","--rm","--no-deps","--pull","never"]).args(options)
            .args(["--entrypoint",PYTHON,"robot","-I","-B","-u"]).arg(format!("{POLICY}/{script}"));
        cmd
    }

    fn current(&self)->Res<Option<Container>>{Ok(self.containers()?.alone()?.front().cloned())}
    fn containers(&self) -> Res<Project> {
        let filter = format!("label=com.docker.compose.project={}",self.project);
        let list = hidden(cli(&self.exe).args(["ps","--all","--no-trunc","--filter",&filter,
            "--format",LIST_FORMAT]),20)?;
        if !list.success() || list.truncated { return Err(concat!("无法核验本机容器归属。请检查 ",engine!(),"。").into()); }
        parse_project(&list.out,&self.root)
    }

    fn stop(&self,ids:&[String],grace:&str,limit:u64)->bool{
        hidden(cli(&self.exe).args(["stop","--time",grace]).args(ids),limit).is_ok_and(|r|r.success())
    }
    /// The containers in which this robot works for its people, named only by their label.
    fn jobs(&self)->Vec<String>{
        let filter=format!("label=io.labtwin.job={}",self.project);
        hidden(cli(&self.exe).args(["ps","--no-trunc","-q","--filter",&filter]),20)
            .map(|r|r.out.lines().filter(|s|full_id(s)).map(str::to_owned).collect()).unwrap_or_default()
    }
    fn end_jobs(&self)->bool{
        let ids=self.jobs();
        // Time to save. One that has nothing to save is gone at once.
        if !ids.is_empty(){self.stop(&ids,"20",60);}
        !ids.is_empty()
    }
    /// Works while jobs run, unless the caller asks for an idle robot. The one
    /// that talks to Feishu goes first, so that no new job arrives. Up to 1.7.13
    /// its open turns wait for their jobs, so these are ended meanwhile.
    fn halt(&self,project:Project,idle:bool,patience:u64)->Res<&'static str>{
        let lease=if idle{Some(job_lease(&self.root,true)?)}else{None};
        let down=thread::scope(|s|{
            let front=project.robot.into_iter().chain(project.old).map(|c|c.id).collect::<Vec<_>>();
            let front=(!front.is_empty()).then(||s.spawn(move||self.stop(&front,"60",120)));
            while front.as_ref().is_some_and(|t|!t.is_finished()){
                self.end_jobs();
                thread::sleep(Duration::from_millis(500));
            }
            front.is_none_or(|t|t.join().unwrap_or(false))
        });
        if !down{return Err("停止失败，请刷新实例状态。".into())}
        // The last job may still be saving. What it does on this PC itself is
        // ended by its own process (machine.rs).
        let start=Instant::now();
        let (left,held)=loop{
            let state=(self.end_jobs(),lease.is_none()&&busy(&self.root));
            if state==(false,false)||start.elapsed().as_secs()>=patience{break state}
            thread::sleep(Duration::from_millis(500));
        };
        if project.work.is_some_and(|c|!self.stop(&[c.id],"60",120))||left{return Err("停止失败，请刷新实例状态。".into())}
        Ok(if held{"已停止该实例，知识与配置已保留。它在这台电脑上的任务仍在运行，还没有停下。请核对实验状态。"}
            else{"已停止该实例，知识与配置已保留。"})
    }

    fn interactive(&self) -> Res<Value> {
        if !image_state(&self.exe,image::TAG)?{return Err(NO_IMAGE.into())}
        // Prompts never enter the webview.
        if !os::Terminal::open(self.beside(&[],"bind_feishu.py"),false).ok_or(SETUP_FIRST)?.succeeded() {
            return Err("设置未完成。请检查是否已下载镜像、终端是否被关闭，再重新打开设置。".into());
        }
        Ok(json!({"detail":"设置向导已退出。请完成其他配置并运行自检，真实收发需在飞书中验证。"}))
    }

    /// Until the robot has written its first word about Feishu (feishu.py, `note`), or why it does not come so far.
    fn begun(&self,id:&str)->Res<()>{
        let began=Instant::now();
        loop{
            let robot=self.containers()?.robot.ok_or("没有找到机器人的容器。请刷新状态后重试。")?;
            if robot.state=="running"&&link_status(self,id,&robot)["feishu"]!="unknown"{return Ok(())}
            if !matches!(robot.state.as_str(),"running"|"created")||began.elapsed()>Duration::from_secs(160){
                let log=hidden(cli(&self.exe).args(["logs","--tail","100",&robot.id]),10)?;
                return Err(complaint(&log.out).unwrap_or_else(||"机器人没有正常启动。请用「检查与维护」查看原因。".into()))
            }
            thread::sleep(Duration::from_millis(600));
        }
    }

    fn check(&self) -> Res<()> {
        if !image_state(&self.exe,image::TAG)?{return Err(NO_IMAGE.into())}
        guard(&hidden(self.beside(&["-T"],"robot.py").arg("--check"),180)?)
    }
}

/// What one of our programs says when it cannot go on: a line of JSON with a sentence for the person (programs.py has the same).
/// Nothing else of what they print is passed on, it may hold words of people.
fn complaint(out:&str)->Option<String>{
    let said=out.lines().rev().filter_map(|l|serde_json::from_str::<Value>(l).ok()).find(|v|v["on"]=="failed")?;
    Some(said["text"].as_str()?.to_owned())
}
fn guard(output:&Capture) -> Res<()> {
    if output.success(){return Ok(())}
    Err(complaint(&output.out).unwrap_or_else(||concat!("自检没有完成。请检查 ",engine!()," 和目录访问权限，然后重试。").into()))
}

fn validated_link(row:&Value,container:&str,started:&str)->Value{
    let unknown=json!({"feishu":"unknown"});
    let source=row["container"].as_str().unwrap_or("");
    let observed=row["observed"].as_str().unwrap_or("");
    if source.len()!=12 || !container.starts_with(source) || started.len()<19 ||
        observed.len()!=19 || !observed.is_ascii() || !started.is_ascii() ||
        observed < &started[..19] {return unknown}
    let name=row["name"].as_str().filter(|n|!n.trim().is_empty() && n.len()<=300 && !n.chars().any(char::is_control));
    match row["state"].as_str(){
        Some("connected"|"connecting"|"disconnected")=>json!({"feishu":row["state"],"feishuName":name}),
        _=>unknown,
    }
}
fn link_status(target:&Target,instance:&str,container:&Container)->Value{
    if container.state!="running"{return json!({"feishu":"disconnected"})}
    let unknown=json!({"feishu":"unknown"});
    let Ok(info)=workspace::broker_path(instance,"state/.labrelay-link.json")else{return unknown};
    if !std::fs::metadata(&info).is_ok_and(|m|m.is_file()&&m.len()<4096){return unknown}
    let Some(row)=std::fs::read(&info).ok().and_then(|bytes|serde_json::from_slice::<Value>(&bytes).ok())else{return unknown};
    let Ok(out)=hidden(cli(&target.exe).args(["inspect","--format","{{.State.StartedAt}}",&container.id]),10)else{return unknown};
    if !out.success(){return unknown}
    validated_link(&row,&container.id,out.out.trim())
}

fn state(container:Option<&Container>) -> Value {
    let label = container.map(|item| item.state.as_str());
    let detail = match label {
        Some("running") => "机器人正在运行。",
        Some("restarting") => "机器人启动后又退出了，Docker 正在重试。请查看诊断。",
        Some("paused") => concat!("容器已暂停。请在 ",engine!()," 核对状态。"),
        Some("exited"|"dead") => "容器已停止。",
        None => "尚未创建服务容器。",
        _ => "容器尚未运行，请稍后刷新。"
    };
    json!({"running":label==Some("running"),
        "stopped":matches!(label,None|Some("created"|"exited")),"detail":detail})
}

/// Counts what the log shows. None of its lines leaves it.
fn classify(output:&Capture)->String{
    let lines=||output.out.lines().chain(output.err.lines());
    let count=|what:&str|lines().filter(|l|l.contains(what)).count();
    format!("最近 {} 行日志里，连上飞书 {} 次，断开 {} 次，出错 {} 次。",lines().count(),
        count("Feishu: connected"),count("Feishu: disconnected"),count(" ERROR "))
}

/// App secrets never travel on command lines or in Codex prompts.
pub fn inspect_scopes(id:&str,submit:bool)->Res<Value>{
    workspace::verify_runtime(id)?;
    let out=hidden(Target::of(id)?.beside(&["-T"],"permission_batch.py").arg(if submit{"apply"}else{"check"}),55)?;
    if !out.success()||out.truncated{return Err("未能读取飞书正式授权状态。".into())}
    let line=out.out.lines().find_map(|s|s.strip_prefix("LABTWIN_SCOPE ")).ok_or("未取得应用权限清单。")?;
    serde_json::from_str(line).map_err(|_|"飞书权限查询格式异常。".to_owned())
}

pub fn directory(id:&str,tenant_only:bool)->Res<Value>{
    directory_read(id,tenant_only,"")
}

pub fn directory_request(id:&str,request:&Value)->Res<Value>{
    let term=request["query"].as_str().unwrap_or("").trim();
    if term.chars().count()>80 || term.chars().any(char::is_control){
        return Err("飞书姓名最多 80 个字。".into())
    }
    directory_read(id,false,term)
}

/// What Feishu says about the robot's application now: its name, or in `refused` why it does not take it any more.
/// The long connection stands even for a deleted application, so the robot looks fine and only this answer tells.
/// It stays with the robot until the next one.
pub fn standing(id:&str)->Res<Value>{
    let dir=workspace::path_for(id)?;
    workspace::audience_portal(id,"appOwner")?;
    let mut cmd=lookup_command(id)?;
    let r=hidden(cmd.arg("--name"),15)?;
    if !r.success()||r.truncated{return Err("飞书名称暂时无法刷新，保留上次名称。".into())}
    let data:Value=serde_json::from_str(&r.out).map_err(|_|"飞书名称无效。")?;
    let why=refusal(&data);
    let name=workspace::display_name(&data["name"]).or_else(||why.as_ref().and_then(|_|workspace::bot_name(&dir)));
    if name.is_none()&&why.is_none(){return Err("未获得飞书名称。".into())}
    let result=json!({"name":name,"refused":why});
    workspace::replace(&dir,&workspace::child(&dir,workspace::STANDING)?,result.to_string().as_bytes())?;
    Ok(result)
}
/// Feishu's own reason, in one sentence.
fn refusal(data:&Value)->Option<String>{
    let why:String=data["refused"].as_str()?.chars().filter(|c|!c.is_control()).take(200).collect();
    Some(format!("飞书不接受这个应用：{}。",why.trim().trim_end_matches(['.','。'])))
}
/// For whoever has just failed with Feishu: whether it is the application itself.
pub fn refused(id:&str)->Option<String>{
    standing(id).ok()?["refused"].as_str().map(str::to_owned)
}
fn lookup_command(id:&str)->Res<Command>{
    let target=Target::of(id)?;
    let mut cmd=cli(&target.exe);
    if let Some(c)=target.containers()?.alone()?.robot.filter(|c|c.state=="running"){
        cmd.args(["exec","-i","--user",USER,&c.id,PYTHON]);
    }else{
        // During first setup no robot is allowed to accept traffic yet.
        // The roster process receives just the app's existing read-only .env.
        if !image_state(&target.exe,image::TAG)?{return Err(NO_IMAGE.into())}
        let file=workspace::child(&target.root,"state/.env")?;
        if !file.is_file(){return Err("请检查应用配置路径。".into())}
        cmd.args(["run","--rm","-i","--pull","never","--user",USER,"--read-only","--cap-drop=ALL",
            "--security-opt=no-new-privileges","--memory=384m","--pids-limit=32","--tmpfs","/tmp:rw,noexec,nosuid,size=12m",
            "--mount",&bind(&file,"/opt/data/.env"),
            "--entrypoint",PYTHON,image::TAG]);
    }
    cmd.args(["-I","-B","-c",include_str!("roster.py")]);
    Ok(cmd)
}
fn directory_read(id:&str,tenant_only:bool,term:&str)->Res<Value>{
    workspace::verify_runtime(id)?;
    let mut cmd=lookup_command(id)?;
    if tenant_only{cmd.arg("--tenant");}
    // A person's name belongs in a short-lived pipe, not in the process
    // command line, Docker configuration, logs or a deployment checkpoint.
    let r=if term.is_empty(){hidden(&mut cmd,70)?}else{
        use std::io::Write;
        let (r,mut w)=std::io::pipe().map_err(|_|"无法启动姓名查询。")?;
        w.write_all(term.as_bytes()).map_err(|_|"无法传递查询条件。")?;
        drop(w);
        captured(cmd.arg("--search"),70,Stdio::from(r),LIMIT)?
    };
    if !r.success()||r.truncated{return Err("读取飞书成员和群组失败，请检查网络及应用通讯录权限。".into())}
    let data:Value=serde_json::from_str(&r.out).map_err(|_|"目录响应无效。")?;
    if let Some(why)=refusal(&data){return Err(why)}
    if !data["users"].is_array()||!data["groups"].is_array()||!data["tenant"].is_string(){return Err("未能核对飞书机构。".into())}
    Ok(data)
}
pub fn binding(id:&str)->Res<std::process::Child>{
    workspace::verify_runtime(id)?;
    let target=Target::of(id)?;
    if target.current()?.is_some_and(|c|!matches!(c.state.as_str(),"created"|"exited")){
        return Err("请先停止该实例的服务，再修改飞书应用。".into())
    }
    let marker=format!("io.labrelay.binding={id}-{}",std::process::id());
    os::quiet(target.beside(&["-T","--label",&marker],"bind_feishu.py").arg("--desktop"))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_|"无法打开本机飞书绑定。".into())
}

pub fn cancel_binding(id:&str){
    let Some(exe)=executable()else{return};
    let marker=format!("label=io.labrelay.binding={id}-{}",std::process::id());
    let project=format!("label=com.docker.compose.project=labrelay-{id}");
    if let Ok(r)=hidden(cli(&exe).args(["ps","--no-trunc","-q","--filter",&marker,"--filter",&project]),10){
        let cid=r.out.trim();
        if r.success()&&cid.len()==64&&cid.bytes().all(|c|c.is_ascii_hexdigit()){
            let _=hidden(cli(&exe).args(["stop","--time","2",cid]),14);
        }
    }
}

pub fn open_pipe(id:&str)->Result<std::process::Child,Seen>{
    let exe=executable().ok_or(Seen::NoEngine)?;
    let target=Target{exe,root:workspace::path_for(id).map_err(|_|Seen::Changed)?,project:format!("labrelay-{id}")};
    let container=target.containers().map_err(|_|Seen::NoEngine)?.robot.ok_or(Seen::Missing)?;
    if !matches!(container.state.as_str(),"running"|"restarting"|"created"){return Err(Seen::Stopped)}
    os::quiet(cli(&target.exe).args(["exec","-i","--user",USER,&container.id,PYTHON,"-I","-B","-u"]).arg(format!("{POLICY}/pipe.py")))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_|Seen::Refused)
}
/// Both containers run. A single docker call for the periodic check in broker.rs.
pub fn serving(id:&str)->bool{
    Target::of(id).and_then(|t|t.containers()).is_ok_and(|p|[p.robot,p.work].iter().all(|c|c.as_ref().is_some_and(|c|c.state=="running")))
}

// Removal never runs Compose or reads a command from the instance. Its current
// runtime files may belong to a previous release or be damaged.
mod removal {
    use super::*;
    use sha2::{Digest,Sha256};
    use std::{collections::BTreeMap,fs};

    const CHANGED:&str="机器人或 Docker 资源已变更，请重新查看并确认删除范围。";
    const SHARED:&str="这个机器人的工作卷或网络仍被其他容器使用，已停止删除。";
    const UNPROVEN:&str="存在同名残留卷或网络，但没有能确认其原目录的容器或记录。为保护数据，未执行删除。";
    const RECEIPT:&str=".docker-removal.json";

    #[derive(Default, PartialEq)]
    struct Plan {
        // In this order they are stopped: first the one that talks to Feishu.
        containers:Vec<(String,String)>,
        anonymous:BTreeMap<String,String>,
        networks:BTreeMap<String,String>,
        volumes:BTreeMap<String,String>,
    }
    fn fingerprint(v:&Value)->String{format!("{:x}",Sha256::digest(v.to_string().as_bytes()))}
    fn inspection(target:&Target,args:&[&str])->Res<String>{
        let r=hidden(cli(&target.exe).args(args),20)?;
        if permission_denied(&r){return Err(PIPE_DENIED.into())}
        if !r.success()||r.truncated{return Err("Docker 资源归属核对失败，请检查引擎并刷新。".into())}
        Ok(r.out)
    }
    fn metadata(target:&Target,kind:&str,key:&str,format:&str)->Res<Value>{
        let data=inspection(target,&[kind,"inspect","--format",format,key])?;
        serde_json::from_str(&data).map_err(|_|FOREIGN.into())
    }
    fn verified_path(labels:&Value,root:&Path)->Res<bool>{
        let wd=&labels["com.docker.compose.project.working_dir"];
        let cfg=&labels["com.docker.compose.project.config_files"];
        if wd.is_null()&&cfg.is_null(){return Ok(false)}
        if !same_dir(wd.as_str().unwrap_or(""),root)||
            !same_dir(cfg.as_str().unwrap_or(""),&root.join("compose.yaml")){return Err(FOREIGN.into())}
        Ok(true)
    }
    fn resource_tag(project:&str,kind:&str,name:&str,labels:&Value)->Res<String>{
        let role=labels[format!("com.docker.compose.{kind}")].as_str().unwrap_or("");
        if labels["com.docker.compose.project"]!=project||
            !matches!((kind,role),("volume","work-link"|"workspace")|("network","default"))||
            format!("{project}_{role}")!=name{return Err(FOREIGN.into())}
        Ok(role.to_owned())
    }
    /// `desks` are the robot's own too. They end with it.
    fn validate_users(plan:&Plan,desks:&[String],users:&str)->Res<()>{
        for id in users.lines().filter(|s|!s.is_empty()){
            if !full_id(id)||!plan.containers.iter().map(|(own,_)|own).chain(desks).any(|own|own==id){return Err(SHARED.into())}
        }
        Ok(())
    }
    fn volume_stamp(t:&Target,name:&str)->Res<(String,bool)>{
        // Docker volumes have no immutable ID. Include creation time, exact
        // labels and driver in the confirmation and check them again at rm.
        let v=metadata(t,"volume",name,"[{{json .Name}},{{json .CreatedAt}},{{json .Driver}},{{json .Labels}},{{json .Options}}]")?;
        resource_tag(&t.project,"volume",name,&v[3])?;
        if v[0]!=name||v[1].as_str().is_none_or(str::is_empty)||v[2]!="local"||
            !(v[4].is_null()||v[4].as_object().is_some_and(|o|o.is_empty())){
            return Err(FOREIGN.into())
        }
        Ok((fingerprint(&json!([t.root,v])),verified_path(&v[3],&t.root)?))
    }
    fn network_stamp(t:&Target,id:&str,plan:&Plan)->Res<(String,bool)>{
        let v=metadata(t,"network",id,"[{{json .Name}},{{json .Driver}},{{json .Scope}},{{json .Labels}},{{json .Containers}}]")?;
        resource_tag(&t.project,"network",v[0].as_str().unwrap_or(""),&v[3])?;
        if v[1]!="bridge"||v[2]!="local"{return Err(FOREIGN.into())}
        if !v[4].is_null(){
            for cid in v[4].as_object().ok_or(FOREIGN)?.keys(){validate_users(plan,&[],cid)?}
        }
        Ok((fingerprint(&json!([t.root,id,v[0],v[1],v[2],v[3]])),verified_path(&v[3],&t.root)?))
    }
    fn anonymous_stamp(t:&Target,name:&str)->Res<String>{
        if !full_id(name){return Err(FOREIGN.into())}
        let meta=metadata(t,"volume",name,"[{{json .Name}},{{json .CreatedAt}},{{json .Driver}},{{json .Labels}},{{json .Options}}]")?;
        if meta[0]!=name||meta[1].as_str().is_none_or(str::is_empty)||meta[2]!="local"||
            meta[3]["com.docker.volume.anonymous"]!=""||!meta[4].is_null(){return Err(FOREIGN.into())}
        Ok(fingerprint(&json!([t.root,meta])))
    }
    fn anonymous_exists(t:&Target,name:&str)->Res<bool>{
        if !full_id(name){return Err(FOREIGN.into())}
        Ok(inspection(t,&["volume","ls","--quiet","--filter",&format!("name={name}")])?.lines().any(|v|v==name))
    }
    fn detached(t:&Target,name:&str,stamp:&str)->Res<()>{
        if anonymous_stamp(t,name)?!=stamp{return Err(CHANGED.into())}
        let users=inspection(t,&["ps","--all","--quiet","--no-trunc","--filter",&format!("volume={name}")])?;
        if !users.trim().is_empty(){return Err(SHARED.into())}
        Ok(())
    }
    fn previous(root:&Path)->Res<Value>{
        let file=workspace::child(root,RECEIPT)?;
        if !file.try_exists().map_err(|_|FOREIGN)?{return Ok(json!({}))}
        if !fs::metadata(&file).is_ok_and(|m|m.is_file()&&m.len()<=4096){return Err(FOREIGN.into())}
        serde_json::from_slice(&fs::read(file).map_err(|_|FOREIGN)?).map_err(|_|FOREIGN.into())
    }
    fn collect(t:&Target)->Res<Plan>{
        let mut plan=Plan::default();
        let mut mounts=BTreeMap::new();
        let mut network_modes=Vec::new();
        let project=t.containers()?.alone()?;
        let desks=t.jobs();
        for (role,item) in [("robot",project.robot),("hermes",project.old),("work",project.work)]{
            let Some(c)=item else{continue};
            if !matches!(c.state.as_str(),"running"|"exited"|"created"){
                return Err("容器正在切换状态或暂停中，请先恢复或停止该实例。".into())
            }
            let v=metadata(t,"container",&c.id,"[{{json .Config.Labels}},{{json .Mounts}},{{json .HostConfig.NetworkMode}}]")?;
            if v[0]["com.docker.compose.project"]!=t.project||
                v[0]["com.docker.compose.service"]!=role||!verified_path(&v[0],&t.root)?{
                return Err(FOREIGN.into())
            }
            for m in v[1].as_array().ok_or(FOREIGN)?{
                let key=match m["Destination"].as_str(){
                    Some("/workspace") if role=="work"=>"workspace",
                    Some("/run/lab-work")=>"work-link",
                    Some("/opt/data") if role=="work"&&m["Type"]=="volume"=>{
                        let name=m["Name"].as_str().filter(|s|full_id(s)).ok_or(FOREIGN)?;
                        let stamp=anonymous_stamp(t,name)?;
                        let users=inspection(t,&["ps","--all","--quiet","--no-trunc","--filter",&format!("volume={name}")])?;
                        if users.trim()!=c.id{return Err(SHARED.into())}
                        plan.anonymous.insert(name.to_owned(),stamp);
                        continue
                    }
                    _ if m["Type"]=="volume"=>return Err(FOREIGN.into()),
                    _=>continue,
                };
                let name=format!("{}_{key}",t.project);
                if m["Type"]!="volume"||m["Name"]!=name{return Err(FOREIGN.into())}
                mounts.insert(name,());
            }
            if let Some(mode)=v[2].as_str(){network_modes.push(mode.to_owned())}
            plan.containers.push((c.id,c.state));
        }
        let receipt=previous(&t.root)?;
        // A removed worker no longer has mounts to inspect. Only recover exact
        // anonymous volumes verified and recorded before the worker was removed.
        if let Some(old)=receipt["anonymous"].as_object(){
            for (name,stamp) in old{
                if plan.anonymous.contains_key(name)||!anonymous_exists(t,name)?{continue}
                let stamp=stamp.as_str().ok_or(FOREIGN)?;
                detached(t,name,stamp)?;
                plan.anonymous.insert(name.clone(),stamp.to_owned());
            }
        }
        let filter=format!("label=com.docker.compose.project={}",t.project);
        let vols=inspection(t,&["volume","ls","--filter",&filter,"--format","{{.Name}}"])?;
        for name in vols.lines().filter(|v|!v.is_empty()){
            if name!=format!("{}_workspace",t.project)&&name!=format!("{}_work-link",t.project){
                return Err(FOREIGN.into())
            }
            let (stamp,has_path)=volume_stamp(t,name)?;
            if !has_path&&!mounts.contains_key(name)&&receipt["volumes"][name]!=stamp{
                return Err(UNPROVEN.into())
            }
            let users=inspection(t,&["ps","--all","--quiet","--no-trunc","--filter",&format!("volume={name}")])?;
            validate_users(&plan,&desks,&users)?;
            if plan.volumes.insert(name.to_owned(),stamp).is_some(){return Err(FOREIGN.into())}
        }
        if mounts.keys().any(|name|!plan.volumes.contains_key(name)){return Err(FOREIGN.into())}
        let networks=inspection(t,&["network","ls","--no-trunc","--filter",&filter,"--format","{{.ID}}"])?;
        for id in networks.lines().filter(|v|!v.is_empty()){
            if !full_id(id)||!plan.networks.is_empty(){return Err(FOREIGN.into())}
            let (stamp,has_path)=network_stamp(t,id,&plan)?;
            let users=inspection(t,&["ps","--all","--quiet","--no-trunc","--filter",&format!("network={id}")])?;
            validate_users(&plan,&[],&users)?;
            // A stopped container can have no live endpoint. Its persisted
            // network mode still identifies the network used by Compose.
            let default=format!("{}_default",t.project);
            let linked=network_modes.iter().any(|m|m==id||m==&default)||!users.trim().is_empty();
            if !has_path&&!linked&&receipt["networks"][id]!=stamp{
                return Err(UNPROVEN.into())
            }
            plan.networks.insert(id.to_owned(),stamp);
        }
        Ok(plan)
    }
    pub(super) fn never_started(root:&Path)->bool{
        let Ok(entries)=fs::read_dir(root)else{return false};
        for e in entries{
            let Ok(e)=e else{return false};
            let key=e.file_name().to_string_lossy().to_lowercase();
            if matches!(key.as_str(),"model.lock"|"model.ready"|".resources.json"|RECEIPT)||
                key.starts_with(".scope-"){return false}
        }
        let Ok(state)=workspace::child(root,"state")else{return false};
        if state.try_exists().ok()==Some(false){return true}
        let Ok(entries)=fs::read_dir(state)else{return false};
        for e in entries{
            let Ok(e)=e else{return false};
            if !workspace::FIRST.iter().any(|name|e.file_name()==*name){return false}
            if workspace::check_link(&e.path()).is_err()||!e.metadata().is_ok_and(|m|m.is_file()&&m.len()<=256){return false}
            // Up to 1.7.13 they began with two switches that were off.
            if !fs::read_to_string(e.path()).is_ok_and(|text|text.lines().all(|l|l.trim().is_empty()||l.trim_end().ends_with("=false"))){return false}
        }
        true
    }
    pub(super) fn inspect(id:&str,expected:Option<&Value>)->Res<Value>{
        let root=workspace::path_for(id)?;
        if !root.is_dir(){return Err("待删除的机器人目录不存在。".into())}
        let exe=executable().ok_or_else(||NOT_INSTALLED.to_owned())
            .and_then(|p|engine(&p).map(|_|p));
        let target=match exe{
            Ok(exe)=>Some(Target{exe,root:root.clone(),project:format!("labrelay-{id}")}),
            Err(_) if never_started(&root)=>None,
            Err(e)=>return Err(format!("发现本机运行痕迹，需要核对容器和工作卷后才能删除。{e}")),
        };
        let plan=match &target{Some(t)=>collect(t)?,None=>Plan::default()};
        let tag=fingerprint(&json!([root,plan.containers,plan.volumes,plan.anonymous,plan.networks,target.is_none()]));
        let info=json!({"id":id,"containers":plan.containers.len(),"volumes":plan.volumes.len()+plan.anonymous.len(),
            "networks":plan.networks.len(),"running":plan.containers.iter().any(|(_,s)|s=="running"),
            "offline":target.is_none(),"fingerprint":tag});
        if let Some(old)=expected{
            if old!=&info{return Err(CHANGED.into())}
            if let Some(t)=&target{remove(t,plan)?}
        }
        Ok(info)
    }
    fn remove(t:&Target,mut plan:Plan)->Res<()>{
        if plan==Plan::default(){return Ok(())}
        // Leave a scoped receipt with the profile until local deletion succeeds.
        // A failed retry can identify orphaned resources without trusting names.
        if !plan.volumes.is_empty()||!plan.networks.is_empty()||!plan.anonymous.is_empty(){
            let file=workspace::child(&t.root,RECEIPT)?;
            let receipt=json!({"volumes":plan.volumes,"networks":plan.networks,"anonymous":plan.anonymous});
            workspace::replace(&t.root,&file,receipt.to_string().as_bytes())?;
        }
        for (id,state) in &plan.containers{
            if state=="running"&&!hidden(cli(&t.exe).args(["stop","--timeout","-1",id]),125)?.success(){
                return Err("停止所选容器失败。未强制结束进程，请刷新状态。".into())
            }
        }
        for (_,state) in &mut plan.containers{if state=="running"{*state="exited".into()}}
        let start=Instant::now();
        while t.end_jobs()&&start.elapsed().as_secs()<90{thread::sleep(Duration::from_millis(500))}
        if collect(t)?!=plan{return Err(CHANGED.into())}
        for (id,_) in &plan.containers{
            if !hidden(cli(&t.exe).args(["rm","--volumes",id]),45)?.success(){
                return Err("移除所选容器失败，请检查实例状态后重试。".into())
            }
        }
        plan.containers.clear();
        for (name,stamp) in std::mem::take(&mut plan.anonymous){
            if !anonymous_exists(t,&name)?{continue}
            // Docker may retain the image-declared /opt/data volume after
            // rm -v. Existence is not evidence of an active mount.
            if let Err(e)=detached(t,&name,&stamp){
                if !anonymous_exists(t,&name)?{continue}
                return Err(e)
            }
            let _=hidden(cli(&t.exe).args(["volume","rm",&name]),45)?;
            if anonymous_exists(t,&name)?{
                detached(t,&name,&stamp)?;
                return Err("Docker 未能移除已卸载的工作卷。已保存清理进度，可重新点击删除。".into())
            }
        }
        if collect(t)?!=plan{return Err(CHANGED.into())}
        for id in plan.networks.keys(){
            if !hidden(cli(&t.exe).args(["network","rm",id]),45)?.success(){
                return Err("移除项目网络失败，请检查是否仍有连接。".into())
            }
        }
        for (name,stamp) in &plan.volumes{
            if &volume_stamp(t,name)?.0!=stamp{return Err(CHANGED.into())}
            if !hidden(cli(&t.exe).args(["volume","rm",name]),45)?.success(){
                return Err("移除工作卷失败，请检查是否仍被使用。".into())
            }
        }
        if collect(t)?!=Plan::default(){return Err(CHANGED.into())}
        Ok(())
    }

    #[cfg(test)]
    mod tests{
        use super::*;
        #[test]fn project_names_are_not_proof_of_resource_ownership(){
            let labels=json!({"com.docker.compose.project":"labrelay-a",
                "com.docker.compose.volume":"workspace","com.docker.compose.network":"default"});
            assert!(resource_tag("labrelay-a","volume","labrelay-a_workspace",&labels).is_ok());
            assert!(resource_tag("labrelay-a","network","labrelay-a_default",&labels).is_ok());
            assert!(resource_tag("labrelay-b","volume","labrelay-b_workspace",&labels).is_err());
            assert!(resource_tag("labrelay-a","volume","labrelay-a_unknown",&labels).is_err());
            assert!(resource_tag("labrelay-a","volume","labrelay-a_workspace",&json!({})).is_err());
            let path=&os::temp();
            assert!(!verified_path(&labels,path).unwrap());
            let of=|dir:PathBuf|json!({"com.docker.compose.project.working_dir":dir,"com.docker.compose.project.config_files":path.join("compose.yaml")});
            assert!(verified_path(&of(path.clone()),path).unwrap());
            assert!(verified_path(&of(path.join("b")),path).is_err())
        }
        #[test]fn block_shared_volume_or_network_before_any_stop(){
            let own="a".repeat(64);
            let plan=Plan{containers:vec![(own.clone(),"running".into())],..Plan::default()};
            let desk=["b".repeat(64)];
            assert!(validate_users(&plan,&[],&format!("{own}\r\n")).is_ok());
            assert!(validate_users(&plan,&[],&format!("{own}\n{}",desk[0])).is_err());
            assert!(validate_users(&plan,&desk,&format!("{own}\n{}",desk[0])).is_ok());
            assert!(validate_users(&plan,&desk,&own[..12]).is_err())
        }
    }
}

#[cfg(test)]
pub(crate) fn never_started(root:&Path)->bool{removal::never_started(root)}
pub fn removal_info(id:&str)->Res<Value>{removal::inspect(id,None)}
pub fn remove_instance(id:&str,expected:&Value)->Res<()>{removal::inspect(id,Some(expected)).map(|_|())}

/// The Codex or Claude Code that answers for this robot is there and signed in, or the model service has its key.
fn answers(id:&str)->Res<()>{
    let a=brains::settings(id)?;
    clients::answers(id,a["source"].as_str().unwrap_or(""),a["custom"].as_str().unwrap_or(""))
}
pub fn handle(op:&str, args:&Value) -> Res<Value> {
    if op=="probe" { return Ok(probe()); }
    if !matches!(op,"status"|"logs"|"setup"|"feishu"|"pull"|"check"|"start"|"launch"|"stop") {
        return Err("不支持该 Docker 操作。".into());
    }
    let id = args["id"].as_str().ok_or("请先选择本机实例。")?;
    let root = workspace::path_for(id)?;
    if !root.is_dir() { return Err("请先创建本机实例。".into()); }
    // Status, logs and stop target only a verified full container ID. They must
    // remain available during upgrades or when an old Compose file is damaged.
    if !matches!(op,"status"|"logs"|"stop") { workspace::verify_runtime(id)?; }
    let exe=executable().ok_or(NOT_INSTALLED)?;
    engine(&exe)?;
    let target=Target{exe,root,project:format!("labrelay-{id}")};
    let _jobs=if matches!(op,"start"|"launch"){Some(job_lease(&target.root,true)?)}else{None};
    let mut project=target.containers()?;
    // The permission check may repeat for days beside a robot in use. Looking at
    // the robot or stopping it need not wait for that, an update does.
    if args["idle"]==true||!matches!(op,"status"|"logs"|"stop")||
        project.front().is_none_or(|c|c.state!="running"){project=project.alone()?}
    if op=="stop"{
        let all:Vec<_>=[&project.robot,&project.old,&project.work].into_iter().flatten().map(|c|c.id.clone()).collect();
        let detail=target.halt(project,args["idle"]==true,30)?;
        // Before the robot gets new files. A container that is only stopped keeps its image on the disk, and up to 1.7.13 it has a volume
        // without a name beside those of the robot, which goes only together with it.
        if args["remove"]==true&&!all.is_empty()&&!hidden(cli(&target.exe).args(["rm","--volumes"]).args(&all),60)?.success(){
            return Err(concat!("旧版的容器没有删除成功，还没有更换文件。请检查 ",engine!(),"，然后重试。").into())
        }
        return Ok(json!({"detail":detail}))
    }
    let current=project.front().cloned();
    if matches!(op,"start"|"launch"){
        workspace::stage_materials(id)?;
        workspace::initialize_owner(&target.root)?;
    }
    let detail=match op {
        "status" => {
            let mut v=state(current.as_ref());
            v["workRunning"]=json!(project.work.as_ref().is_some_and(|v|v.state=="running"));
            v["modelOnline"]=json!(broker::online(id));
            v["busy"]=json!(busy(&target.root));
            v["refused"]=json!(workspace::refused(&target.root));
            if let Some(c)=current.as_ref(){
                let link=link_status(&target,id,c);
                v["feishu"]=link["feishu"].clone();
                v["feishuName"]=link["feishuName"].clone();
            }else{v["feishu"]=json!("disconnected");}
            return Ok(v)
        },
        "logs" => {
            let item = current.as_ref().ok_or("尚无可诊断的服务容器。")?;
            let log = hidden(cli(&target.exe).args(["logs","--tail","500",&item.id]),25)?;
            if !log.success() { return Err("无法取得容器诊断。请检查服务状态。".into()); }
            // While it runs, the reason why it once did not is old.
            let why=if item.state=="running"{None}else{complaint(&log.out)};
            return Ok(json!({"detail":why.unwrap_or_else(||classify(&log))}));
        }
        "setup"=>{
            answers(id)?;
            if current.as_ref().is_some_and(|c|c.state=="running"){broker::attach(id)?}
            "已核对本机助手，不需要另选模型。"
        }
        "feishu" => {
            if current.as_ref().is_some_and(|c| !matches!(c.state.as_str(),"exited"|"created")) {
                return Err("请先停止此实例，再进行设置。".into());
            }
            return target.interactive();
        }
        "pull" => {brains::prepare(|_|Ok(()))?;"运行环境已就绪。"}
        "check" => {
            target.check()?;
            "自检通过。"
        }
        "launch"=>{
            if current.as_ref().is_some_and(|c|!matches!(c.state.as_str(),"exited"|"created")){return Err("该实例状态已经改变，请重新核对。".into())}
            if workspace::assistant(id)?.is_none(){return Err(brains::UNSET.into())}
            if !image_state(&target.exe,image::TAG)?{return Err(NO_IMAGE.into())}
            if !target.up(240)?{return Err(UNSTARTED.into())}
            broker::attach(id)?;
            target.begun(id)?;
            "本机已启动。"
        }
        "start" => {
            answers(id)?;
            brains::prepare(|_|Ok(()))?;
            target.check()?;
            workspace::verify_runtime(id)?;
            let fresh = target.current()?;
            if fresh.as_ref().map(|c|&c.id)!=current.as_ref().map(|c|&c.id) {
                return Err("实例在自检期间发生变化，请刷新状态后再试。".into());
            }
            if !target.up(240)?{return Err(UNSTARTED.into())}
            broker::attach(id)?;
            target.begun(id)?;
            "已启动机器人和它的工作容器。"
        }
        _ => unreachable!()
    };
    if matches!(op,"start"|"launch"){let _=workspace::start_after(id,false);}
    Ok(json!({"detail":detail}))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT:&str = if cfg!(windows){r"C:\实验室\工作站 A\lin"}else{"/实验室/工作站 A/lin"};
    #[test] fn feishu_says_in_its_own_words_why_an_application_is_refused(){
        assert_eq!(refusal(&json!({"refused":"app has been deleted"})).unwrap(),"飞书不接受这个应用：app has been deleted。");
        assert_eq!(refusal(&json!({"refused":"已停用。\u{7}"})).unwrap(),"飞书不接受这个应用：已停用。");
        assert!(refusal(&json!({"name":"甲"})).is_none());
    }
    #[test]
    fn download_handles_cached_layers_and_retries() {
        let mut layers = Layers::default();
        for line in ["0abc1234abcd: Pulling fs layer","00cd1234abcd: Already exists",
                     "0abc1234abcd: Pulling fs layer","private-path: not logged"] {
            layers.observe(line)
        }
        assert!(layers.status(1_004_000_000,3,1).contains("（约 1.0 GB），已完成 1/2 层"));
        layers.observe("0abc1234abcd: Download complete");
        layers.observe("0abc1234abcd: Pull complete");
        assert!(layers.status(0,9,2).contains("正在解压"));
        assert_eq!(layers.finished.len(),2);
    }
    fn listing(service:&str) -> String {
        format!("{}|running|{service}|False|{ROOT}|{}\r\n","a".repeat(64),Path::new(ROOT).join("compose.yaml").display())
    }

    #[test] fn handshake_must_belong_to_this_boot_and_container(){
        let mut row=json!({"container":"a1234f678901","observed":"2026-12-17T20:56:51","state":"connected","name":"Demo"});
        assert_eq!(validated_link(&row,"a1234f678901bc","2026-12-17T20:44:01.590Z")["feishu"],"connected");
        assert_eq!(validated_link(&row,"a1234f678901bc","2026-12-17T21:04:32Z")["feishu"],"unknown");
        assert_eq!(validated_link(&row,"b1234f678901bc","2026-12-17T20:44:01Z")["feishu"],"unknown");
        row["state"]=json!("disconnected");
        assert_eq!(validated_link(&row,"a1234f678901bc","2026-12-17T20:44:01Z")["feishu"],"disconnected");
    }

    #[test] fn a_folder_with_a_comma_is_still_one_folder(){
        assert_eq!(bind(Path::new("C:/lab/a"),"/x"),"type=bind,source=C:/lab/a,target=/x,readonly");
        assert_eq!(bind(Path::new("C:/lab/a, b"),"/x"),"type=bind,\"source=C:/lab/a, b\",target=/x,readonly");
    }

    #[test] fn an_engine_that_is_too_old_is_no_missing_one(){
        for (info,is) in [("linux|Docker Desktop|29.10.2",Ok(())),("linux|Docker Desktop|25.0.5",Err(OLD.into())),
            ("linux|Ubuntu 24.04|29.1.0",Err(NO_ENGINE.into())),("windows|Docker Desktop|29.1.0",Err(NO_ENGINE.into()))]{assert_eq!(usable(info,true),is,"{info}")}
        // The engine of a Linux server, from Docker or from Ubuntu.
        for (info,is) in [("linux|Ubuntu 24.04.3 LTS|29.1.0",Ok(())),("linux|Ubuntu 22.04.5 LTS|28.2.2",Ok(())),("linux|Ubuntu 22.04.5 LTS|25.0.5",Err(OLD.into())),
            ("linux|Docker Desktop|29.10.2",Err(NO_ENGINE.into())),("linux",Err(NO_ENGINE.into())),("",Err(NO_ENGINE.into()))]{assert_eq!(usable(info,false),is,"{info}")}
    }
    #[test] fn sandbox_denial_is_not_a_missing_daemon(){
        for msg in ["permission denied while trying to connect to the docker API at npipe","Access is denied.","拒绝访问。"]{
            assert!(permission_denied(&Capture{err:msg.into(),code:Some(1),..Default::default()}));
        }
        assert!(!permission_denied(&Capture{err:"pipe was not found".into(),code:Some(1),..Default::default()}));
    }

    #[test]
    fn labels_must_belong_to_the_local_project_and_service() {
        let root=Path::new(ROOT);
        let line=listing("robot");
        let item=owned(&line,root).unwrap().unwrap();
        assert_eq!(item.id,"a".repeat(64));
        assert_eq!(state(Some(&item))["running"],true);
        assert!(owned(&line.replace('\\',"/"),root).is_ok());
        assert!(owned("",root).unwrap().is_none());
        for other in [line.replace("工作站 A","工作站 B"),line.replace("robot","unrelated"),
            line.replace("compose.yaml","other.yaml"),line.replace("False","True"),
            line.replace(&"a".repeat(64),"bad-id"),line.repeat(2),String::from("unexpected")] {
            assert!(owned(&other,root).is_err());
        }
        // A permission check runs in its own container beside a robot in use.
        let check=line.replace(&"a".repeat(64),&"b".repeat(64)).replace("False","True");
        assert!(owned(&format!("{line}{check}"),root).is_err());
        let both=parse_project(&format!("{line}{check}"),root).unwrap();
        assert!(both.extra&&both.robot.is_some_and(|c|c.id==item.id));
        assert!(parse_project(&check.replace("工作站 A","工作站 B"),root).is_err());
    }
    #[test]
    fn a_robot_of_1_7_is_known_until_an_update_has_replaced_it() {
        let root=Path::new(ROOT);
        // It can be looked at, stopped and removed, but nothing of this version talks to it.
        let before=parse_project(&listing("hermes"),root).unwrap();
        assert!(before.robot.is_none()&&before.front().is_some_and(|c|c.state=="running"));
        // Docker has made the new one and not yet taken the old one away.
        let new=listing("robot").replace(&"a".repeat(64),&"b".repeat(64));
        let between=parse_project(&format!("{}{new}",listing("hermes")),root).unwrap();
        assert!(between.old.is_some()&&between.front().is_some_and(|c|c.id=="b".repeat(64)));
    }

    #[test]
    fn paused_or_restarting_is_not_safe_for_upgrades() {
        assert_eq!(state(None)["stopped"],true);
        for s in ["paused","restarting","running","removing","unknown"] {
            let container=Container{id:"a".repeat(64),state:s.to_owned()};
            assert_eq!(state(Some(&container))["stopped"],false);
        }
    }

    #[test]
    fn diagnose_without_echoing_logs_or_private_values() {
        let log=Capture{err:"2026-12-28 10:00:00,1 INFO feishu: Feishu: connected\n2026-12-28 10:00:02,1 ERROR talk: private42\nTraceback\nKeyError: private42\n".into(),..Default::default()};
        assert_eq!(classify(&log),"最近 4 行日志里，连上飞书 1 次，断开 0 次，出错 1 次。");
        assert!(guard(&Capture{code:Some(0),..Default::default()}).is_ok());
        let mut refused=Capture{code:Some(1),out:"private42\n{\"on\":\"progress\",\"text\":\"private42\"}\n".into(),..Default::default()};
        assert!(!guard(&refused).unwrap_err().contains("private42"));
        refused.out.push_str("{\"on\":\"failed\",\"text\":\"知识正文为空。\"}\nprivate42\n");
        assert_eq!(guard(&refused).unwrap_err(),"知识正文为空。");
    }

    fn scratch()->PathBuf{
        let dir=os::temp().join(format!("labtwin-docker-test-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();
        dir
    }
    #[test]
    fn a_running_job_blocks_updates_but_not_members_or_status(){
        let dir=scratch();
        assert!(!busy(&dir));
        let first=job_lease(&dir,false).unwrap();
        let second=job_lease(&dir,false).unwrap();
        assert!(busy(&dir));
        assert_eq!(job_lease(&dir,true).unwrap_err(),BUSY);
        drop(first);
        assert!(busy(&dir));
        drop(second);
        assert!(!busy(&dir));
        let update=job_lease(&dir,true).unwrap();
        assert!(busy(&dir)&&job_lease(&dir,false).is_err());
        drop(update);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn stop_ends_jobs_while_the_robot_waits_for_them(){
        // The robot of this stand-in stays up until the job that arrived
        // during its shutdown is gone, like one of 1.7.
        let dir=scratch();
        let [robot,work,job]=["a","b","c"].map(|c|c.repeat(64));
        std::fs::write(dir.join("docker.cmd"),format!("@echo off\r\ncd /d \"%~dp0\"\r\n\
            if %3==ps (if exist job type job)& exit /b 0\r\nif %5==20 (del job& echo %6>>order)& exit /b 0\r\n\
            if %6=={work} goto done\r\necho {job}>job\r\n:drain\r\nif exist job (ping -n 2 127.0.0.1 >nul& goto drain)\r\n\
            :done\r\necho %6>>order\r\n")).unwrap();
        let target=Target{exe:dir.join("docker.cmd"),root:dir.clone(),project:"labrelay-lin".into()};
        let project=||{
            let item=|id:&str|Some(Container{id:id.into(),state:"running".into()});
            Project{old:item(&robot),work:item(&work),..Default::default()}
        };
        let order=||{
            let text=std::fs::read_to_string(dir.join("order")).unwrap_or_default();
            let _=std::fs::remove_file(dir.join("order"));
            text.split_whitespace().map(str::to_owned).collect::<Vec<_>>()
        };
        let all=[job.clone(),robot.clone(),work.clone()];
        let program=job_lease(&dir,false).unwrap();
        // An update asks for an idle robot and touches nothing.
        assert_eq!(target.halt(project(),true,1).unwrap_err(),BUSY);
        assert!(order().is_empty());
        assert!(target.halt(project(),false,1).unwrap().contains("仍在运行"));
        assert_eq!(order(),all);
        drop(program);
        assert_eq!(target.halt(project(),false,1).unwrap(),"已停止该实例，知识与配置已保留。");
        assert_eq!(order(),all);
        // A conversation that is open but has nothing to do holds no update up.
        std::fs::write(dir.join("job"),format!("{job}\r\n")).unwrap();
        assert!(target.halt(project(),true,1).is_ok());
        assert_eq!(order().last(),Some(&work));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn drain_is_bounded_and_does_not_block_a_large_writer() {
        let data=vec![b'x';LIMIT+7];
        let mut input=data.as_slice();
        let (text,clipped)=drain(&mut input).unwrap();
        assert_eq!(text.len(),LIMIT);
        assert!(clipped && input.is_empty());
    }

    #[test]
    fn compose_is_bound_to_a_local_pipe_and_explicit_template() {
        let target=Target{exe:PathBuf::from("Docker/bin/docker.exe"), root:PathBuf::from(ROOT),
            project:"labrelay-lin".into()};
        let cmd=target.compose();
        let argv:Vec<_>=cmd.get_args().map(|s|s.to_string_lossy()).collect();
        assert_eq!(argv,["--host",&os::docker::host(),"compose","--project-name","labrelay-lin",
            "--env-file",".env","-f","compose.yaml"]);
        assert_eq!(cmd.get_current_dir(), Some(Path::new(ROOT)));
        assert!(!cmd.get_envs().any(|(s,_)| {
            let key=s.to_string_lossy();
            key.starts_with("DOCKER_") || key.starts_with("COMPOSE_")
        }));
        assert!(handle("exec",&json!({"id":"lin"})).is_err());
        assert!(handle("status",&json!({"id":"../other"})).is_err());
    }
}
