//! Local Docker Desktop only. No free-form commands, shell, or raw diagnostic text over IPC.
use crate::{workspace,image};
use serde_json::{json, Value};
use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
#[cfg(windows)]
use std::os::windows::process::CommandExt;

type Res<T> = Result<T, String>;
const HOST: &str = "npipe:////./pipe/docker_engine";
const LIMIT: usize = 512 * 1024;
const NOT_INSTALLED: &str = "未在默认位置找到 Docker Desktop。请安装或检查 Windows 安装位置。";
const NO_ENGINE: &str = "本机 Docker Desktop 的 Linux 引擎不可用。请启动 Docker Desktop 并切换到 Linux 容器。";
pub const PIPE_DENIED:&str="此进程无法访问 Docker 管道。请对照窗口检测结果，按客户端策略授权本次 Docker 命令。无需重装。";
const FOREIGN: &str = "发现同名 Docker 项目或无法核验容器归属。为保护已有实例，已停止操作。请检查项目名和原目录。";
const SETUP_FIRST: &str = "无法打开设置向导。请先下载固定版本镜像，并检查本机目录访问权限。";
const LIST_FORMAT: &str = concat!(
    "{{.ID}}|{{.State}}|{{.Label \"com.docker.compose.service\"}}|",
    "{{.Label \"com.docker.compose.oneoff\"}}|",
    "{{.Label \"com.docker.compose.project.working_dir\"}}|",
    "{{.Label \"com.docker.compose.project.config_files\"}}"
);

fn executable() -> Option<PathBuf> {
    // Never resolve an executable from the instance directory or the inherited PATH.
    ["ProgramFiles", "LOCALAPPDATA"].iter().filter_map(|&key| {
        let base = PathBuf::from(env::var_os(key)?);
        if !base.is_absolute() || base.to_string_lossy().starts_with(r"\\") { return None; }
        let product = if key == "ProgramFiles" { "Docker/Docker" } else { "Programs/DockerDesktop" };
        Some(base.join(product).join("resources/bin/docker.exe"))
    }).find(|exe| exe.is_file())
}

fn cli(exe: &Path) -> Command {
    let mut command = Command::new(exe);
    command.env_clear();
    // Keep normal Windows profile and Docker Desktop registry login support. No API
    // keys, arbitrary PATH entries, DOCKER_HOST/CONTEXT, or COMPOSE_FILE overrides.
    for name in ["SystemRoot", "SystemDrive", "WINDIR", "ProgramFiles", "ProgramFiles(x86)",
        "ProgramData", "LOCALAPPDATA", "APPDATA", "USERPROFILE", "HOMEDRIVE", "HOMEPATH",
        "TEMP", "TMP", "PATHEXT", "OS", "PROCESSOR_ARCHITECTURE"] {
        if let Some(value) = env::var_os(name) { command.env(name, value); }
    }
    let bin = exe.parent().expect("Docker executable has a parent");
    let system = PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()));
    if let Ok(path) = env::join_paths([bin, &system.join("System32"), &system]) {
        command.env("PATH", path);
    }
    command.current_dir(bin).args(["--host",HOST]);
    command
}

#[derive(Default)]
struct Capture {
    code: Option<i32>,
    out: String,
    err: String,
    truncated: bool,
}

impl Capture {
    fn success(&self) -> bool { self.code == Some(0) }
}

fn drain(mut pipe: impl Read) -> std::io::Result<(String, bool)> {
    let mut kept = Vec::new();
    let mut truncated = false;
    let mut buf = [0u8; 8192];
    loop {
        let size = pipe.read(&mut buf)?;
        if size == 0 { break; }
        let n = size.min(LIMIT - kept.len());
        kept.extend_from_slice(&buf[..n]);
        truncated |= n < size;
    }
    Ok((String::from_utf8_lossy(&kept).into_owned(), truncated))
}

fn hidden(cmd: &mut Command, seconds: u64) -> Res<Capture> {
    #[cfg(windows)]
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|_| "无法启动 Docker Desktop 命令行。")?;
    let stdout = child.stdout.take().ok_or("未能建立 Docker 输出通道。")?;
    let stderr = child.stderr.take().ok_or("未能建立 Docker 诊断通道。")?;
    let out = thread::spawn(move || drain(stdout));
    let err = thread::spawn(move || drain(stderr));
    let began = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|_| "无法读取 Docker 退出状态。")? { break status; }
        if began.elapsed() > Duration::from_secs(seconds) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Docker 操作超时，最终状态未知。请检查引擎和实例状态后再试。".into());
        }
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
    !output.success()&&["permission denied","access is denied","access denied","拒绝访问","权限不足"]
        .iter().any(|word|diagnostic.contains(word))
}
fn engine(exe:&Path)->Res<()>{
    let out=hidden(cli(exe).args(["info","--format","{{.OSType}}|{{.OperatingSystem}}"]),15)?;
    if out.success() && out.out.trim()=="linux|Docker Desktop"{return Ok(())}
    Err(if permission_denied(&out){PIPE_DENIED}else{NO_ENGINE}.into())
}

fn probe() -> Value {
    let Some(exe) = executable() else {
        return json!({"installed":false,"compose":false,"engine":false,"detail":NOT_INSTALLED});
    };
    let compose = hidden(cli(&exe).args(["compose","version","--short"]),12)
        .is_ok_and(|r| r.success() && !r.out.trim().is_empty());
    let result=engine(&exe);
    let available=result.is_ok();
    let denied=result.as_ref().err().map(String::as_str)==Some(PIPE_DENIED);
    let detail = if denied{PIPE_DENIED}else if !compose {"未检测到 Docker Compose 插件。请检查 Docker Desktop 的安装。"}
        else if !available {NO_ENGINE} else {"Docker Desktop、Compose 和本机 Linux 引擎就绪。"};
    json!({"installed":true, "compose":compose,"engine":available,"permissionDenied":denied,"detail":detail})
}

#[derive(Debug)]
struct Container { id: String, state: String }

fn same_dir(label: &str, path: &Path) -> bool {
    // Compose on Windows writes absolute paths, sometimes with slash normalization.
    !label.is_empty() && label.replace('/', "\\").eq_ignore_ascii_case(
        &path.to_string_lossy().replace('/', "\\"))
}

#[derive(Default)]
struct Project{gateway:Option<Container>,work:Option<Container>}
fn parse_project(list:&str,root:&Path)->Res<Project>{
    let mut found=Project::default();
    for line in list.lines().filter(|s| !s.is_empty()) {
        // A pipe is invalid in a Windows pathname and is left intact by Docker's formatter.
        let fields:Vec<_> = line.split('|').collect();
        let [id,state,service,oneoff,dir,config] = fields.as_slice() else { return Err(FOREIGN.into()); };
        if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) ||
            !matches!(*service,"hermes"|"work") || !same_dir(dir,root) || !same_dir(config,&root.join("compose.yaml")) {
            return Err(FOREIGN.into());
        }
        if oneoff.eq_ignore_ascii_case("true") {
            return Err("此实例还有设置或自检容器。请等待该操作结束。".into());
        }
        let slot=if *service=="hermes"{&mut found.gateway}else{&mut found.work};
        if !oneoff.eq_ignore_ascii_case("false") || slot.is_some() { return Err(FOREIGN.into()); }
        *slot = Some(Container { id:id.to_string(), state:state.to_string() });
    }
    Ok(found)
}

#[cfg(test)]
fn owned(list:&str,root:&Path)->Res<Option<Container>>{Ok(parse_project(list,root)?.gateway)}

fn image_state(exe:&Path,tag:&str)->Res<bool>{
    let out=hidden(cli(exe).args(["image","inspect",tag,"--format",r#"{{.Os}}|{{.Architecture}}|{{index .Config.Labels "io.labrelay.runtime"}}|{{.Config.Entrypoint}}|{{len .RootFS.Layers}}"#]),35)?;
    if !out.success(){
        let error=out.err.to_ascii_lowercase();
        if error.contains("no such image")||error.contains("no such object")||error.contains("not found"){return Ok(false)}
        return Err("无法核对 Docker 镜像。请检查引擎与注册表设置。".into())
    }
    if out.out.trim()!=format!("linux|amd64|{}|[/opt/hermes/docker/entrypoint-dispatch.sh]|40",image::LABEL){
        return Err("本机同名镜像不符合本版运行层标记，未覆盖原有内容。".into())
    }
    Ok(true)
}
fn prepare_image(exe:&Path)->Res<&'static str>{
    let lock=std::fs::OpenOptions::new().create(true).read(true).write(true).truncate(false)
        .open(crate::data()?.join("prepare-image.lock")).map_err(|_|"无法取得镜像准备锁。")?;
    lock.try_lock().map_err(|_|"本机已有镜像准备任务，请等待其完成。")?;
    if image_state(exe,image::TAG)?{return Ok("已复用本机的公共镜像。")}
    let detail=if let Some(file)=image::archive(){
        image::verify_file(&file)?;
        if !hidden(cli(exe).args(["load","--platform","linux/amd64","--input"]).arg(file),3600)?.success(){
            return Err("Docker 未能导入离线镜像。请检查 Linux 引擎及可用空间。".into())
        }
        "已校验并导入离线镜像。"
    }else if let Some(remote)=image::registry()?{
        if !hidden(cli(exe).args(["pull","--platform","linux/amd64",&remote]),3600)?.success(){
            return Err("无法下载指定摘要的团队镜像，请核对 GHCR 登录和网络。".into())
        }
        if !image_state(exe,&remote)?||!hidden(cli(exe).args(["tag",&remote,image::TAG]),60)?.success(){
            return Err("无法核对或标记团队镜像。".into())
        }
        "已准备指定摘要的 GHCR 公共镜像。"
    }else{
        let ctx=image::stage()?;
        if !hidden(cli(exe).args(["build","--network","none","--platform","linux/amd64","--tag",image::TAG]).arg(ctx),3600)?.success(){
            return Err("无法构建公共镜像。请检查 Docker Hub 连接及磁盘空间，或使用离线镜像。".into())
        }
        "已从固定基础镜像和内嵌飞书依赖构建运行环境。"
    };
    if !image_state(exe,image::TAG)? {return Err("镜像没有出现在当前 Docker 引擎中。".into())}
    Ok(detail)
}

pub fn image_ready()->Res<bool>{
    image_state(&executable().ok_or(NOT_INSTALLED)?,image::TAG)
}
pub fn prepare_public_image()->Res<Value>{
    let exe=executable().ok_or(NOT_INSTALLED)?;
    engine(&exe)?;
    let result=prepare_image(&exe)?;
    Ok(json!({"tag":image::TAG,"detail":result,"ready":true}))
}

struct Target {
    exe: PathBuf,
    root: PathBuf,
    project: String,
}

impl Target {
    fn compose(&self) -> Command {
        let mut cmd = cli(&self.exe);
        cmd.current_dir(&self.root).args(["compose","--project-name",&self.project,
            "--env-file",".env","-f","compose.yaml"]);
        cmd
    }

    fn current(&self)->Res<Option<Container>>{Ok(self.containers()?.gateway)}
    fn containers(&self) -> Res<Project> {
        let filter = format!("label=com.docker.compose.project={}",self.project);
        let list = hidden(cli(&self.exe).args(["ps","--all","--no-trunc","--filter",&filter,
            "--format",LIST_FORMAT]),20)?;
        if !list.success() || list.truncated { return Err("无法核验本机容器归属。请检查 Docker Desktop。".into()); }
        parse_project(&list.out,&self.root)
    }

    fn interactive(&self) -> Res<Value> {
        if !image_state(&self.exe,image::TAG)?{return Err("请先准备公共镜像。".into())}
        let mut cmd = self.compose();
        cmd.args(["run","--rm","--no-deps","--pull","never","hermes"]);
        cmd.args(["/opt/hermes/.venv/bin/python","/opt/lab/policy/bind_feishu.py"]);
        #[cfg(windows)]
        cmd.creation_flags(0x00000010); // CREATE_NEW_CONSOLE; prompts never enter the webview
        if !cmd.status().map_err(|_| SETUP_FIRST)?.success() {
            return Err("设置未完成。请检查是否已下载镜像、终端是否被关闭，再重新打开设置。".into());
        }
        Ok(json!({"detail":"设置向导已退出。请完成其他配置并运行自检，真实收发需在飞书中验证。"}))
    }

    fn check(&self) -> Res<()> {
        if !image_state(&self.exe,image::TAG)?{return Err("请先准备公共镜像。".into())}
        let output = hidden(self.compose().args(["run","--rm","--no-deps","--pull","never","-T",
            "hermes","/opt/hermes/.venv/bin/python","/opt/lab/policy/guard.py","--check"]),180)?;
        guard(&output)
    }
}

fn wait_guard(exe:&Path,id:&str)->Res<()>{
    let started=Instant::now();
    while started.elapsed()<Duration::from_secs(160){
        let out=hidden(cli(exe).args(["logs","--tail","100",id]),10)?;
        for line in out.out.lines().chain(out.err.lines()).rev(){
            let marker=line.trim();
            if marker=="LABRELAY_OK"{return Ok(())}
            if let Some(pos)=["LABRELAY_ENV","LABRELAY_CONFIG","LABRELAY_PLUGIN","LABRELAY_KNOWLEDGE","LABRELAY_POLICY","LABRELAY_RUNTIME"].iter().position(|v|*v==marker){
                return guard(&Capture{code:Some(20+pos as i32),..Default::default()})
            }
        }
        thread::sleep(Duration::from_millis(600))
    }
    Err("网关尚未通过启动检查。请查看本机诊断。".into())
}

fn guard(output:&Capture) -> Res<()> {
    if output.success() && output.out.lines().any(|line| line.trim()=="LABRELAY_OK") {
        return Ok(());
    }
    Err(match output.code {
        Some(20) => "飞书凭据、准入名单或全员开关不符合要求。请在本机核对飞书配置。",
        Some(21) => "本机 Hermes 配置不兼容，请检查设置与受管策略是否冲突。",
        Some(22) => "飞书插件或 SDK 不匹配。请核对统一镜像和 state/plugins/feishu 遗留目录，先备份，再处理冲突。",
        Some(23) => "知识正文为空或不完整，请重新发布知识。",
        Some(24) => "受管限制未完整生效或权限不符，已阻止启动。",
        Some(25) => "Hermes 运行环境异常，未通过启动检查。",
        _ => "自检未成功。请确认已下载固定版本镜像，检查 Docker Desktop 和目录访问权限。"
    }.into())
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
        Some("running") => "网关容器正在运行。飞书连接和私聊回执单独核对。",
        Some("restarting") => "容器正在重启。请查看诊断并重新自检。",
        Some("paused") => "容器已暂停。请在 Docker Desktop 核对状态。",
        Some("exited"|"dead") => "容器已停止。",
        None => "尚未创建服务容器。",
        _ => "容器尚未运行，请稍后刷新。"
    };
    json!({"running":label==Some("running"),
        "stopped":matches!(label,None|Some("created"|"exited")),"detail":detail})
}

// Prefer actual gateway records for this container boot. A Python traceback
// may have dozens of lines and the Docker stdout stream omits most messages.
fn activity_summary(lines:&str, since:&str)->Option<String>{
    let from=since.get(..19)?.replace('T'," ");
    let mut seen=0;
    let (mut handshakes,mut received,mut attempted,mut failed,mut retried,mut metadata)=(0,0,0,0,0,0);
    for row in lines.lines().rev(){
        let Some(ts)=row.get(..19) else{continue};
        if !ts.starts_with("20") || ts.as_bytes()[10]!=b' ' || ts<from.as_str(){continue}
        if !row.get(19..24).is_some_and(|p|p.starts_with(',')&&p.ends_with(' ')){continue}
        seen+=1;
        let line=row.to_ascii_lowercase();
        if line.contains("lark: connected to "){handshakes+=1}
        if line.contains("[feishu] received raw message type="){received+=1}
        if line.contains("[feishu] sending response ("){attempted+=1}
        if line.contains("[feishu] send attempt ")||line.contains("[feishu] send failed (attempt"){retried+=1}
        if line.contains("[feishu] failed to get chat info")||line.contains("[feishu] failed to hydrate"){metadata+=1}
        if line.contains("error lark: connect failed"){failed+=1}
        if seen>=200{break}
    }
    if seen==0{return None}
    Some(format!("本次启动最近 {seen} 条日志 · 握手成功 {handshakes} · 收到消息 {received} · 发起回复 {attempted} · 连接失败 {failed} · 发送重试 {retried} · 资料查询失败 {metadata}。收件含过滤前事件，送达以飞书为准。"))
}
fn instance_activity(id:&str,exe:&Path,cid:&str)->Option<String>{
    use std::io::{Seek,SeekFrom};
    let p=workspace::broker_path(id,"state/logs/agent.log").ok()?;
    let mut file=std::fs::File::open(&p).ok()?;
    let m=file.metadata().ok()?;
    if !m.is_file(){return None}
    let info=hidden(cli(exe).args(["inspect","--format","{{.State.StartedAt}}",cid]),10).ok()?;
    if !info.success(){return None}
    file.seek(SeekFrom::Start(m.len().saturating_sub(LIMIT as u64))).ok()?;
    let mut data=Vec::new();
    file.take(LIMIT as u64).read_to_end(&mut data).ok()?;
    activity_summary(&String::from_utf8_lossy(&data),info.out.trim())
}

fn classify(output:&Capture) -> String {
    let (mut ok,mut connected,mut received,mut sent,mut errors) = (0,0,0,0,0);
    for line in output.out.lines().chain(output.err.lines()) {
        let line=line.to_ascii_lowercase();
        if line.trim()=="labrelay_ok" { ok+=1; }
        if line.trim()=="labrelay_feishu_connected" || line.contains("lark: connected to wss://") { connected+=1; }
        if line.contains("inbound message: platform=feishu ") ||
            line.contains("[feishu] received message") || line.contains("[feishu] inbound message") {
            received+=1;
        }
        if line.contains("[feishu] message sent") || line.contains("[feishu] sent message") ||
            (line.contains("final delivery already confirmed") && line.contains(":feishu:")) {
            sent+=1;
        }
        if [" error", "error:", "failed to connect", "traceback (most recent call last)",
            "[feishu] disconnected", "connect failed", "labrelay_feishu_disconnected", "lark-oapi not installed", "labrelay_env", "labrelay_config",
            "labrelay_plugin", "labrelay_knowledge","labrelay_policy","labrelay_runtime"]
            .iter().any(|part|line.contains(part)) { errors+=1; }
    }
    let clipped = if output.truncated {"（已截短）"} else {""};
    format!("近 200 行日志线索{clipped} · 自检通过 {ok} · 连接 {connected} · 收件 {received} · 发送 {sent} · 异常 {errors}。仅按日志关键词统计，零次可能是未记录，送达以飞书为准。")
}

/// App secrets never travel on command lines or in Codex prompts.
pub fn binding(id:&str)->Res<std::process::Child>{
    workspace::verify_runtime(id)?;
    let root=workspace::path_for(id)?;
    let exe=executable().ok_or(NOT_INSTALLED)?;
    let target=Target{exe,root,project:format!("labrelay-{id}")};
    if target.current()?.is_some_and(|c|!matches!(c.state.as_str(),"created"|"exited")){
        return Err("请先停止该实例的服务，再修改飞书应用。".into())
    }
    let marker=format!("io.labrelay.binding={id}-{}",std::process::id());
    target.compose().args(["run","--rm","--label",&marker,"--no-deps","--pull","never","-T","hermes",
        "/opt/hermes/.venv/bin/python","-B","-u","/opt/lab/policy/bind_feishu.py","--desktop"])
        .creation_flags(0x08000000).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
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

pub fn open_pipe(id:&str)->Res<Option<std::process::Child>>{
    let root=workspace::path_for(id)?;
    let exe=executable().ok_or(NOT_INSTALLED)?;
    let target=Target{exe,root,project:format!("labrelay-{id}")};
    let Some(container)=target.current()? else{return Ok(None)};
    if !matches!(container.state.as_str(),"running"|"restarting"|"created"){return Ok(None)}
    let child=cli(&target.exe).args(["exec","-i","--user","hermes",&container.id,
        "/opt/hermes/.venv/bin/python","-I","-B","-u","/opt/lab/policy/provider.py"])
        .creation_flags(0x08000000).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_|"无法附加到指定实例的模型通道。")?;
    Ok(Some(child))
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
    let project=target.containers()?;
    let current=project.gateway;
    let detail=match op {
        "status" => {
            let mut v=state(current.as_ref());
            v["workRunning"]=json!(project.work.as_ref().is_some_and(|v|v.state=="running"));
            v["modelOnline"]=json!(crate::model::online(id));
            if let Some(c)=current.as_ref(){
                let link=link_status(&target,id,c);
                v["feishu"]=link["feishu"].clone();
                v["feishuName"]=link["feishuName"].clone();
            }else{v["feishu"]=json!("disconnected");}
            return Ok(v)
        },
        "logs" => {
            let item = current.as_ref().ok_or("尚无可诊断的服务容器。")?;
            if let Some(detail)=instance_activity(id,&target.exe,&item.id){return Ok(json!({"detail":detail}))}
            let log = hidden(cli(&target.exe).args(["logs","--tail","200",&item.id]),25)?;
            if !log.success() { return Err("无法取得容器诊断。请检查服务状态。".into()); }
            return Ok(json!({"detail":classify(&log)}));
        }
        "setup"=>{
            let a=workspace::assistant(id)?.ok_or("请在部署向导选择 Codex 或 Claude Code 并开始部署。")?;
            crate::model::ready(a["kind"].as_str().unwrap_or(""),a["custom"].as_str().unwrap_or(""))?;
            if current.as_ref().is_some_and(|c|c.state=="running"){crate::model::attach(id)?}
            "已核对本机助手，不需要另选模型。"
        }
        "feishu" => {
            if current.as_ref().is_some_and(|c| !matches!(c.state.as_str(),"exited"|"created")) {
                return Err("请先停止此实例，再进行设置。".into());
            }
            return target.interactive();
        }
        "pull" =>prepare_image(&target.exe)?,
        "check" => {
            target.check()?;
            "本地自检通过。长连接建立后请用私聊核实收发。"
        }
        "launch"=>{
            if current.as_ref().is_some_and(|c|!matches!(c.state.as_str(),"exited"|"created")){return Err("该实例状态已经改变，请重新核对。".into())}
            if workspace::assistant(id)?.is_none()||!image_state(&target.exe,image::TAG)?{return Err("缺少本机助手或镜像。".into())}
            if !hidden(target.compose().args(["up","-d","--no-build","--pull","never","hermes"]),180)?.success(){
                return Err("Docker 未能启动此实例，请检查工作容器和磁盘空间。".into())
            }
            let item=target.current()?.ok_or("未找到本机服务。")?;
            crate::model::attach(id)?;
            wait_guard(&target.exe,&item.id)?;
            "本机已启动。"
        }
        "start" => {
            let a=workspace::assistant(id)?.ok_or("请在部署向导中选择本机助手并继续。")?;
            crate::model::ready(a["kind"].as_str().unwrap_or(""),a["custom"].as_str().unwrap_or(""))?;
            target.check()?;
            workspace::verify_runtime(id)?;
            let fresh = target.current()?;
            if fresh.as_ref().map(|c|&c.id)!=current.as_ref().map(|c|&c.id) {
                return Err("实例在自检期间发生变化，请刷新状态后再试。".into());
            }
            if !hidden(target.compose().args(["up","-d","--no-build","--pull","never",
                "--force-recreate","hermes"]),240)?.success() {
                return Err("服务启动失败。请检查 Docker Desktop，刷新状态后查看诊断。".into());
            }
            let item = target.current()?;
            if !item.is_some_and(|c| c.state=="running") {
                return Err("容器未持续运行。请查看脱敏诊断。".into());
            }
            crate::model::attach(id)?;
            "已启动网关和独立工作容器。请在飞书确认消息及计算结果。"
        }
        "stop" => {
            for item in [current.as_ref(),project.work.as_ref()].into_iter().flatten(){
                if !hidden(cli(&target.exe).args(["stop","--time","60",&item.id]),120)?.success() {
                    return Err("停止失败，请刷新实例状态。".into());
                }
            }
            "已停止该实例，知识与配置已保留。"
        }
        _ => unreachable!()
    };
    Ok(json!({"detail":detail}))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT:&str = r"C:\实验室\工作站 A\lin";
    fn listing() -> String {
        format!("{}|running|hermes|False|{ROOT}|{ROOT}\\compose.yaml\r\n","a".repeat(64))
    }

    #[test] fn count_gateway_events_only_once_for_the_current_boot(){
        let rows="2026-10-16 05:30:06,524 ERROR Lark: connect failed\n2026-10-17 06:20:00,123 INFO Lark: connected to [Feishu WebSocket]\n2026-10-17 06:20:12,999 INFO worker: [Feishu] Received raw message type=text message_id=private42\n2026-10-17 06:20:13,046 INFO gateway.platforms.base: [Feishu] Sending response (10 chars) to private42\n2026-10-17 06:20:14,005 WARNING sender: [Feishu] Send attempt 1/3 failed\nrequests.exceptions.SSLError: private42";
        let text=activity_summary(rows,"2026-10-17T06:20:00.000Z").unwrap();
        assert!(text.contains("握手成功 1")&&text.contains("收到消息 1")&&text.contains("发起回复 1"));
        assert!(text.contains("连接失败 0")&&text.contains("发送重试 1")&&!text.contains("private42"));
    }
    #[test] fn handshake_must_belong_to_this_boot_and_container(){
        let mut row=json!({"container":"a1234f678901","observed":"2026-12-17T20:56:51","state":"connected","name":"Demo"});
        assert_eq!(validated_link(&row,"a1234f678901bc","2026-12-17T20:44:01.590Z")["feishu"],"connected");
        assert_eq!(validated_link(&row,"a1234f678901bc","2026-12-17T21:04:32Z")["feishu"],"unknown");
        assert_eq!(validated_link(&row,"b1234f678901bc","2026-12-17T20:44:01Z")["feishu"],"unknown");
        row["state"]=json!("disconnected");
        assert_eq!(validated_link(&row,"a1234f678901bc","2026-12-17T20:44:01Z")["feishu"],"disconnected");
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
        let line=listing();
        let item=owned(&line,root).unwrap().unwrap();
        assert_eq!(item.id,"a".repeat(64));
        assert_eq!(state(Some(&item))["running"],true);
        assert!(owned(&line.replace('\\',"/"),root).is_ok());
        assert!(owned("",root).unwrap().is_none());
        for other in [line.replace("工作站 A","工作站 B"),line.replace("hermes","unrelated"),
            line.replace("compose.yaml","other.yaml"),line.replace("False","True"),
            line.replace(&"a".repeat(64),"bad-id"),line.repeat(2),String::from("unexpected")] {
            assert!(owned(&other,root).is_err());
        }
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
        let fake=Capture{code:Some(0),out:"LABRELAY_OK\n[Feishu] Connected in websocket mode\ninbound message: platform=feishu user=private42 chat=private42\ninbound message: platform=slack user=other\n".into(),
            err:"[Feishu] Send error: private42".into(),truncated:false};
        assert!(guard(&fake).is_ok());
        let text=classify(&fake);
        assert!(text.contains("连接 0") && text.contains("收件 1") && text.contains("异常 1"));
        assert!(!text.contains("private42"));
        assert!(guard(&Capture{code:Some(0),..Default::default()}).is_err());
        for code in [1,20,21,22,23,24,25] {
            let mut refused=Capture{code:Some(code),..Default::default()};
            refused.out="LABRELAY_OK\nprivate42".into();
            assert!(!guard(&refused).unwrap_err().contains("private42"));
        }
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
        assert_eq!(argv,["--host",HOST,"compose","--project-name","labrelay-lin",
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
