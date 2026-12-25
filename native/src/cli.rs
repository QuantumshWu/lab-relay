//! Per-run adapters for locally installed CLIs. No shell, npm .cmd, config file
//! edits, global MCP registration or persisted project trust.
use serde_json::{Value, json};
use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

type Res<T> = Result<T, String>;
const SESSION: &str = "LABRELAY_SESSION";
const NO_WINDOW: u32 = 0x08000000;

const BAD_PATH: &str = "请选择本机对应的 CLI 可执行文件或官方 npm 包中的入口脚本。不能使用命令、参数、网络路径或 .cmd 文件。";
const NOWHERE: &str = "没有找到。请先安装，或者填写它的完整路径。";
/// The first start of a large program can take long, a virus scanner reads all of it.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 20 });
pub(crate) const OLD_CLAUDE: &str = "Claude Code 版本过旧。请在运行 LabTwin 的电脑上更新到 2.1.248 或更新版本。";

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
enum Kind { Codex, Claude }

impl Kind {
    fn parse(name: &str) -> Res<Self> {
        match name {
            "codex" => Ok(Self::Codex),
            "claude" => Ok(Self::Claude),
            _ => Err("仅支持本机 Codex CLI 和 Claude Code。".into()),
        }
    }

    fn name(self) -> &'static str {
        match self { Self::Codex => "codex", Self::Claude => "claude" }
    }
}

// Resolve the MSIX package through Windows instead of listing the protected
// WindowsApps directory or hard-coding the version in a Windows Store path.
fn store_codex() -> Vec<PathBuf> {
    use std::ptr::null_mut;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetPackagesByPackageFamily(
            family: *const u16, count: *mut u32, names: *mut *mut u16,
            length: *mut u32, buffer: *mut u16
        ) -> i32;
        fn GetPackagePathByFullName(name: *const u16, length: *mut u32, buffer: *mut u16) -> i32;
    }
    let family = windows_sys::core::w!("OpenAI.Codex_2p2nqsd0c76g0");
    let (mut count, mut length) = (0, 0);
    // SAFETY: a sizing query with a static UTF-16 family and null output buffers.
    let code = unsafe { GetPackagesByPackageFamily(family, &mut count, null_mut(), &mut length, null_mut()) };
    if code != 122 || !(1..=64).contains(&count) || !(1..=65536).contains(&length) {
        return Vec::new();
    }
    let mut names = vec![null_mut(); count as usize];
    let mut buffer = vec![0u16; length as usize];
    // SAFETY: each buffer has the capacity passed to the API and remains live
    // through the last use of the returned pointers. Skip concurrent changes.
    let code = unsafe { GetPackagesByPackageFamily(family, &mut count, names.as_mut_ptr(),
        &mut length, buffer.as_mut_ptr()) };
    if code != 0 { return Vec::new(); }
    let mut paths = Vec::new();
    for name in names.into_iter().take(count as usize).filter(|p| !p.is_null()) {
        let mut len = 32768u32;
        let mut root = vec![0u16; len as usize];
        // SAFETY: Windows returned a NUL-terminated name into buffer above.
        if unsafe { GetPackagePathByFullName(name, &mut len, root.as_mut_ptr()) } == 0 {
            let end = root.iter().position(|n| *n == 0).unwrap_or(0);
            if let Ok(path) = String::from_utf16(&root[..end]) {
                paths.push(PathBuf::from(path).join(r"app\resources\codex.exe"));
            }
        }
    }
    paths
}

fn local(path: &Path) -> bool {
    let Some(text) = path.to_str() else { return false; };
    let Some(Component::Prefix(prefix)) = path.components().next() else { return false; };
    matches!(prefix.kind(), Prefix::Disk(_)) && path.is_absolute()
        && !text[2..].contains(':') && !text.chars().any(|c| c.is_control() || c == '"')
        && !text.split(['/', '\\']).any(|s| s.ends_with(['.', ' ']))
}

fn named(path: &Path, name: &str) -> bool {
    path.file_name().and_then(|x| x.to_str()).is_some_and(|s| s.eq_ignore_ascii_case(name))
}

fn native(kind: Kind, path: &Path) -> bool {
    match kind {
        Kind::Codex => ["codex.exe", "codex-x86_64-pc-windows-msvc.exe",
            "codex-aarch64-pc-windows-msvc.exe"].iter().any(|name| named(path, name)),
        Kind::Claude => named(path, "claude.exe"),
    }
}

fn is_pe(path: &Path) -> bool {
    let mut magic = [0u8; 2];
    path.is_file() && File::open(path).and_then(|mut file| file.read_exact(&mut magic))
        .is_ok() && magic == *b"MZ"
}

fn package(kind: Kind, path: &Path) -> Option<&Path> {
    let (suffix, levels) = match kind {
        Kind::Codex => ("@openai/codex/bin/codex.js", 2),
        Kind::Claude => ("@anthropic-ai/claude-code/cli.js", 1),
    };
    if !path.ends_with(suffix) { return None; }
    path.ancestors().nth(levels)
}

fn npm_entry(kind: Kind, path: &Path) -> bool {
    let Some(dir) = package(kind, path) else { return false; };
    let manifest = dir.join("package.json");
    if !fs::metadata(&manifest).is_ok_and(|m| m.is_file() && m.len() < 1024 * 1024) { return false; }
    let Some(data) = fs::read(manifest).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        else { return false; };
    let expected = if kind == Kind::Codex { "@openai/codex" } else { "@anthropic-ai/claude-code" };
    let Some(bin) = data["bin"][kind.name()].as_str().or_else(|| data["bin"].as_str()) else { return false; };
    data["name"] == expected && !Path::new(bin).is_absolute()
        && dir.join(bin.trim_start_matches("./")) == path
}

fn roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for (var, suffix) in [
        ("USERPROFILE", ".local/bin"), ("APPDATA", "npm"),
        ("LOCALAPPDATA", "Microsoft/WinGet/Links"), ("LOCALAPPDATA","Microsoft/WindowsApps"),
        ("ProgramFiles", "nodejs"), ("LOCALAPPDATA","Programs/nodejs"),
        ("USERPROFILE", ".volta/bin"), ("USERPROFILE", ".bun/bin"),
    ] {
        if let Some(base) = env::var_os(var) { roots.push(PathBuf::from(base).join(suffix)); }
    }
    roots.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    let mut seen = std::collections::HashSet::new();
    roots.retain(|p| local(p) && seen.insert(p.to_string_lossy().replace('/', "\\").to_ascii_lowercase()));
    roots
}

fn normal(path:&Path)->bool{
    local(path) && path.ancestors().all(|p|crate::workspace::check_link(p).is_ok())
}
fn dirs(path:&Path)->Vec<PathBuf>{
    if !normal(path){return vec![]}
    fs::read_dir(path).into_iter().flatten().flatten().take(256).map(|e|e.path())
        .filter(|p|normal(p)&&p.is_dir()).collect()
}

// The Codex desktop app works with a CLI of its own, in a folder that gets another name with every version.
fn bundled_codex(local_data:&Path)->Vec<PathBuf>{
    let bin=local_data.join("OpenAI").join("Codex").join("bin");
    let mut found:Vec<_>=dirs(&bin).into_iter().chain([bin]).map(|dir|dir.join("codex.exe"))
        .filter(|p|normal(p)&&p.is_file()).map(|p|(fs::metadata(&p).and_then(|m|m.modified()).ok(),p)).collect();
    found.sort_by(|a,b|b.0.cmp(&a.0));
    found.into_iter().map(|x|x.1).collect()
}

// Windows Claude Desktop downloads a distinct CLI under Claude-Data. The
// WindowsApps/app/claude.exe launcher is the GUI, never probe it as a CLI.
fn bundled_claude(local_data:&Path,roaming:Option<&Path>)->Vec<PathBuf>{
    let mut roots=vec![local_data.join("Claude/claude-code")];
    if let Some(appdata)=roaming{roots.push(appdata.join("Claude/claude-code"));}
    for package in dirs(&local_data.join("Claude-Data")){
        if package.file_name().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("claude_pzs8sxrjxfjjc")){
            roots.push(package.join("claude-code"));
        }
    }
    let mut found=vec![];
    for base in roots{
        for version in dirs(&base){
            let Some(v)=version.file_name().and_then(|s|s.to_str()).and_then(semver)else{continue};
            let mut paths=vec![version.join("claude.exe")];
            for hash in dirs(&version){
                if hash.file_name().and_then(|s|s.to_str()).is_some_and(|s|(8..=64).contains(&s.len())&&s.bytes().all(|x|x.is_ascii_hexdigit())){
                    paths.push(hash.join("claude.exe"));
                }
            }
            for p in paths{
                if normal(&p)&&p.is_file(){found.push((v,p))}
            }
        }
    }
    found.sort_by(|a,b|b.0.cmp(&a.0));
    found.into_iter().map(|x|x.1).collect()
}

fn candidates(kind: Kind) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if kind == Kind::Codex {
        if let Some(local) = env::var_os("LOCALAPPDATA") { paths.extend(bundled_codex(Path::new(&local))); }
        paths.extend(store_codex());
    }
    let archs = if cfg!(target_arch = "aarch64") { [("arm64","aarch64"),("x64","x86_64")] }
        else { [("x64","x86_64"),("arm64","aarch64")] };
    for root in roots() {
        paths.push(root.join(format!("{}.exe", kind.name())));
        let npm = root.join("node_modules");
        if !npm.is_dir() { continue; }
        match kind {
            Kind::Codex => {
                for (arch, triple) in archs {
                    for prefix in [format!("@openai/codex-win32-{arch}"),
                        format!("@openai/codex/node_modules/@openai/codex-win32-{arch}"),
                        "@openai/codex".to_string()] {
                        for bin in ["bin", "codex"] {
                            paths.push(npm.join(&prefix).join(format!("vendor/{triple}-pc-windows-msvc/{bin}/codex.exe")));
                        }
                    }
                }
                paths.push(npm.join("@openai/codex/bin/codex.js"));
            }
            Kind::Claude => {
                let pkg = npm.join("@anthropic-ai/claude-code");
                paths.push(pkg.join("bin/claude.exe"));
                for (arch,_) in archs {
                    let platform = format!("@anthropic-ai/claude-code-win32-{arch}/claude.exe");
                    paths.push(npm.join(&platform));
                    paths.push(pkg.join("node_modules").join(&platform));
                }
                paths.push(pkg.join("cli.js"));
            }
        }
    }
    if kind==Kind::Claude && let Some(local)=env::var_os("LOCALAPPDATA"){
        paths.extend(bundled_claude(Path::new(&local),env::var_os("APPDATA").as_deref().map(Path::new)));
    }
    paths
}

#[derive(Debug)]
struct Entry {
    path: PathBuf,
    node: Option<PathBuf>,
}

impl Entry {
    fn validate(kind: Kind, path: PathBuf) -> Res<Self> {
        if !local(&path) || !path.is_file() { return Err(BAD_PATH.into()); }
        let node = if native(kind, &path) && is_pe(&path) {
            None
        } else if npm_entry(kind, &path) {
            Some(roots().into_iter().map(|root| root.join("node.exe")).find(|p|is_pe(p))
                .ok_or("找到了 npm 入口，但无法找到本机 node.exe。请检查 Node.js 安装。")?)
        } else { return Err(BAD_PATH.into()); };
        Ok(Entry { path, node })
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(self.node.as_ref().unwrap_or(&self.path));
        if self.node.is_some() { cmd.arg(&self.path); }
        cmd.creation_flags(NO_WINDOW)
            .env_remove(SESSION);
        cmd
    }

    /// The version, or in plain words why the program did not say one.
    fn version(&self, kind: Kind) -> Res<String> {
        let mut child = self.command().arg("--version")
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
            .map_err(|e| format!("启动不了：{e}"))?;
        let (out, err) = (Heard::from(child.stdout.take()), Heard::from(child.stderr.take()));
        let begin = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if begin.elapsed() < PATIENCE => thread::sleep(Duration::from_millis(35)),
                _ => {
                    let _ = child.kill(); let _ = child.wait();
                    return Err(format!("启动后 {} 秒没有反应", PATIENCE.as_secs()));
                }
            }
        };
        let (text, errors) = (out.text(), err.text());
        let first = |s: &str| s.lines().map(str::trim).find(|l| !l.is_empty()).map(|l| crate::output::clean(l).chars().take(160).collect::<String>());
        if !status.success() {
            let code = status.code().map(|c| format!("（{c}）")).unwrap_or_default();
            return Err(format!("启动后报错退出{code}{}", first(&errors).or(first(&text)).map(|s| format!("：{s}")).unwrap_or_default()));
        }
        parse_version(kind, &text).ok_or_else(|| format!("没有返回认得出的版本号{}", first(&text).map(|s| format!("：{s}")).unwrap_or_default()))
    }
}

/// The beginning of what a program writes. Something it has started can hold the pipe open, so nobody waits for its end.
struct Heard(Arc<Mutex<Vec<u8>>>, thread::JoinHandle<()>);
impl Heard {
    fn from(pipe: Option<impl Read + Send + 'static>) -> Self {
        let kept = Arc::new(Mutex::new(Vec::new()));
        let into = kept.clone();
        Self(kept, thread::spawn(move || {
            let (Some(mut pipe), mut buf) = (pipe, [0; 2048]) else { return; };
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 { break; }
                let mut to = into.lock().unwrap();
                if to.len() < 2048 { to.extend_from_slice(&buf[..n]); }
            }
        }))
    }
    fn text(&self) -> String {
        let begin = Instant::now();
        while !self.1.is_finished() && begin.elapsed() < Duration::from_secs(1) { thread::sleep(Duration::from_millis(10)); }
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

fn semver(s: &str) -> Option<(u32, u32, u32)> {
    let mut numbers = s.split(['-','+']).next()?.split('.');
    let version = (numbers.next()?.parse().ok()?,numbers.next()?.parse().ok()?,
        numbers.next()?.parse().ok()?);
    numbers.next().is_none().then_some(version)
}

fn compatible(kind: Kind, version: &str) -> bool {
    kind != Kind::Claude || semver(version).is_some_and(|v| v >= (2,1,248))
}

fn parse_version(kind: Kind, text: &str) -> Option<String> {
    for line in text.lines() {
        let Some(s) = (match kind {
            Kind::Codex => line.trim().strip_prefix("codex-cli "),
            Kind::Claude => line.trim().strip_suffix(" (Claude Code)"),
        }) else { continue; };
        if s.len() <= 64 && semver(s).is_some()
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)) {
            return Some(s.to_owned());
        }
    }
    None
}

/// The first program that works: the one set by hand, then the usual places. A path set by hand ends with an update
/// that moves the program, so it is a wish and not a condition. If nothing works, every file is named with its reason.
fn resolve(kind: Kind, custom: &str) -> Res<(Entry, String)> {
    let custom = (!custom.is_empty()).then(|| PathBuf::from(custom));
    pick(kind, custom.iter().cloned().chain(candidates(kind).into_iter()
        .filter(|p| custom.as_ref() != Some(p) && local(p) && p.is_file()).take(8)))
}
fn pick(kind: Kind, mut paths: impl Iterator<Item = PathBuf>) -> Res<(Entry, String)> {
    let (mut old, mut tried) = (None, Vec::new());
    // The first one nearly always works. Each of the others may take its time, so they are asked side by side.
    let mut group: Vec<_> = paths.next().into_iter().collect();
    while !group.is_empty() {
        let asked: Vec<_> = group.into_iter().map(|path| thread::spawn(move || (path.display().to_string(),
            Entry::validate(kind, path).and_then(|entry| { let version = entry.version(kind)?; Ok((entry, version)) })))).collect();
        for (name, found) in asked.into_iter().filter_map(|t| t.join().ok()) {
            match found {
                Ok((entry, version)) if compatible(kind, &version) => return Ok((entry, version)),
                Ok(found) => { old.get_or_insert(found); }
                Err(reason) => tried.push(format!("{name}\n{reason}")),
            }
        }
        group = paths.by_ref().collect();
    }
    old.ok_or_else(|| if tried.is_empty() { NOWHERE.into() } else { format!("找到了文件，但都用不了。\n{}", tried.join("\n")) })
}

/// A path somebody has just typed. Only this file counts.
pub fn verify_entry(args:&Value)->Res<Value>{
    let kind=Kind::parse(args["kind"].as_str().unwrap_or_default())?;
    let custom=args["path"].as_str().filter(|s| !s.trim().is_empty()).ok_or(BAD_PATH)?;
    let version=Entry::validate(kind,PathBuf::from(custom))?.version(kind)?;
    if !compatible(kind,&version){return Err(OLD_CLAUDE.into())}
    Ok(json!({"version":version}))
}

/// What the window shows about a client: the program in use, or why there is none.
pub fn locate(kind:&str,custom:&str)->Res<Value>{
    let kind=Kind::parse(kind)?;
    Ok(match resolve(kind,custom){
        Ok((entry,version))=>{
            let ok=compatible(kind,&version);
            let moved=!custom.is_empty()&&entry.path!=Path::new(custom);
            json!({"kind":kind.name(),"path":entry.path,"version":version,"available":ok,"moved":moved,"detail":if ok{""}else{OLD_CLAUDE}})
        }
        Err(detail)=>json!({"kind":kind.name(),"path":"","version":"","available":false,"moved":false,"detail":detail}),
    })
}
pub fn discover() -> Value {
    let found=thread::scope(|s|["codex","claude"].map(|kind|s.spawn(move||locate(kind,""))).map(|t|t.join()));
    Value::Array(found.into_iter().filter_map(|v|v.ok()?.ok()).collect())
}

/// Return a command for the already selected, validated local client. Callers
/// provide fixed argv. Bot questions are sent through stdin only.
// History is a foreground operation. Keep only the desktop context inherited
// normally by this process; never borrow a token or another process's handles.
pub(crate) fn history_client()->Res<Command>{
    let (entry,version)=resolve(Kind::Codex,"")?;
    if !compatible(Kind::Codex,&version){return Err("请更新本机 Codex。".into())}
    Ok(entry.command())
}
pub(crate) fn selected(kind:&str,custom:&str)->Res<Command>{
    let k=Kind::parse(kind)?;
    let (entry,version)=resolve(k,custom)?;
    if !compatible(k,&version){return Err(OLD_CLAUDE.into())}
    let mut cmd=entry.command();
    if k==Kind::Codex{detach_desktop(&mut cmd)}else{follow_windows_proxy(&mut cmd)}
    Ok(cmd)
}
/// Claude Code takes a proxy from these variables only. Codex also reads the one set in Windows by itself.
fn follow_windows_proxy(cmd:&mut Command){
    let set=|k:&str|env::var_os(k).is_some_and(|v|!v.is_empty());
    if ["HTTPS_PROXY","HTTP_PROXY","ALL_PROXY"].into_iter().any(set){return}
    if let Some(proxy)=crate::update::system_proxy(){cmd.envs(proxy_env(&proxy,set("NO_PROXY")));}
}
fn proxy_env(proxy:&str,exceptions:bool)->Vec<(&'static str,String)>{
    let mut vars=vec![("HTTPS_PROXY",proxy.to_owned()),("HTTP_PROXY",proxy.to_owned())];
    if !exceptions{vars.push(("NO_PROXY","localhost,127.0.0.1,::1".into()));}
    vars
}
static LOGIN:Mutex<Option<Child>>=Mutex::new(None);
pub fn login_open()->bool{
    LOGIN.lock().unwrap_or_else(|e|e.into_inner()).as_mut().is_some_and(|c|matches!(c.try_wait(),Ok(None)))
}
// A foreground console is needed for the owner's interactive vendor login. It stays open after a failure, so that
// the reason can be read. LabTwin never reads the browser code or the account credentials.
pub fn login_claude(custom:&str)->Res<Value>{
    if login_open(){return Ok(json!({}))}
    let child=login_command(&selected("claude",custom)?).current_dir(crate::data()?).creation_flags(0x00000010)
        .spawn().map_err(|_|"无法打开 Claude Code 登录窗口。")?;
    *LOGIN.lock().unwrap_or_else(|e|e.into_inner())=Some(child);
    Ok(json!({}))
}
fn login_command(client:&Command)->Command{
    let program=std::iter::once(client.get_program()).chain(client.get_args())
        .map(|s|format!("\"{}\"",s.to_string_lossy())).collect::<Vec<_>>().join(" ");
    // cmd.exe reads switches from its own path too: "System32/cmd.exe" would mean /c md.exe.
    let mut cmd=crate::system(r"System32\cmd.exe");
    for (k,v) in client.get_envs(){if let Some(v)=v{cmd.env(k,v);}else{cmd.env_remove(k);}}
    cmd.raw_arg(format!("/d /s /c \"{program} auth login || pause\""));
    cmd
}
fn detach_desktop(cmd:&mut Command){
    if env::var_os("CODEX_APP_TOOLS_PIPE_PATH").is_some(){
        for key in ["CODEX_APP_TOOLS_PIPE_PATH","CODEX_APP_RUNTIME_CLI_PATH",
            "CODEX_WINDOWS_REGISTERED_CORE","CODEX_WINDOWS_SANDBOX_PACKAGE_FAMILY"]{
            cmd.env_remove(key);
        }
    }
}
fn configure(cmd:&mut Command,kind:Kind,exe:&str,bridge:Option<&str>,work:&Path){
    cmd.current_dir(work).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    match kind {
        Kind::Codex=>{
            // When the launcher itself was started by Codex Desktop the parent
            // process may have private handles to *its* MSIX runtime. An independent
            // stdio client has no provisioning pipe. Preserve CODEX_HOME, provider,
            // PATH and the permission profile and let the CLI select its normal runtime.
            detach_desktop(cmd);
            // app-server uses the same installation, home, model, tools, sandbox
            // and approval policy as this user's Codex. Its UI tools are scoped
            // to thread/start (dynamicTools), with no global MCP registration.
            cmd.args(["app-server","--stdio"]);
        }
        Kind::Claude=>{
            // Keep Claude's native tool set, configured MCP servers and hooks.
            // Authorize only the extra UI channel itself; every native permission
            // request is answered by the human at the window, never by the model.
            let mcp=json!({"mcpServers":{"labrelay":{"type":"stdio","command":exe,"args":["--stdio-bridge"]}}});
            let ui=crate::bridge::tools().iter().map(|t|format!("mcp__labrelay__{}",t["name"].as_str().unwrap())).collect::<Vec<_>>().join(",");
            cmd.args(["-p","--input-format","stream-json","--output-format","stream-json","--verbose",
                       "--no-session-persistence","--permission-prompt-tool","stdio",
                       "--allowedTools",&ui,"--mcp-config"]).arg(mcp.to_string())
                .env(SESSION,bridge.expect("Claude UI connection"))
                .env("MCP_TOOL_TIMEOUT","3600000");
        }
    }
}

// Only the built-in Codex transport is eligible. A configured profile,
// alternative endpoint or provider must be kept exactly as configured.
fn default_transport_config(raw:&str)->bool{
    raw.lines().all(|line|{
        let line=line.trim().to_ascii_lowercase();
        if line.starts_with('#')||line.is_empty(){return true}
        let key=line.split('=').next().unwrap_or("").trim_matches([' ', '\t','[',']','\'','"']);
        !["model_provider","model_providers","profile","profiles","openai_base_url","chatgpt_base_url",
            "chatgpt_backend_url","base_url","supports_websockets","forced_login_method"].iter().any(|k|
            key==*k||key.starts_with(&format!("{k}.")))
    })
}
fn study_http()->bool{
    if ["CODEX_PROFILE","OPENAI_BASE_URL","CODEX_API_KEY","OPENAI_API_KEY","CODEX_BASE_URL","CHATGPT_BASE_URL"].iter().any(|k|
        env::var_os(k).is_some_and(|v|!v.is_empty())){return false}
    let Some(home)=crate::materials::home("codex")else{return false};
    let path=home.join("config.toml");
    match fs::metadata(&path){
        Ok(meta) if meta.len()<1024*1024=>fs::read_to_string(path).is_ok_and(|v|default_transport_config(&v)),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>true,
        _=>false
    }
}
pub fn spawn(kind:&str,custom:&str,work:&Path,bridge:Option<&str>,settings:&serde_json::Value)->Res<Child>{
    let kind=Kind::parse(kind)?;
    if !local(work)||!work.is_dir(){return Err("助手的工作目录不可用，请核对本机实例。".into())}
    if kind==Kind::Claude&&bridge.is_none()&&settings["study"]!=true{return Err("助手窗口连接尚未就绪。".into())}
    let (entry,version)=resolve(kind,custom)?;
    if !compatible(kind,&version){return Err(OLD_CLAUDE.into())}
    let exe=env::current_exe().map_err(|_|"找不到 LabTwin 程序。")?;
    let mut cmd=entry.command();
    if settings["study"]==true{
        // The local agent reads originals with its own tools. No custom
        // evidence API, source copies or LabTwin deployment bridge.
        cmd.current_dir(work).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if kind==Kind::Codex{
            detach_desktop(&mut cmd);
            if study_http(){
                cmd.args(["-c",r#"model_provider="labtwin-study""#,"-c",
                    r#"model_providers.labtwin-study={name="OpenAI",requires_openai_auth=true,wire_api="responses",supports_websockets=false}"#]);
            }
            cmd.args(["-c","skills.include_instructions=false","app-server","--stdio"]);
        }else{
            cmd.args(["-p","--input-format","stream-json","--output-format","stream-json","--verbose",
                      "--no-session-persistence","--permission-prompt-tool","stdio","--include-partial-messages","--disable-slash-commands"]);
        }
    }else if settings["planning"]==true{
        cmd.current_dir(work).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if kind==Kind::Codex{
            detach_desktop(&mut cmd);
            for feature in ["shell_tool","view_image","image_generation","plugins","apps","hooks","memories","multi_agent","multi_agent_v2"]{
                cmd.args(["--disable",feature]);
            }
            if study_http(){
                cmd.args(["-c",r#"model_provider="labtwin-study""#,"-c",
                    r#"model_providers.labtwin-study={name="OpenAI",requires_openai_auth=true,wire_api="responses",supports_websockets=false}"#]);
            }
            cmd.args(["-c","skills.include_instructions=false","-c","skills.bundled.enabled=false","-c","mcp_servers={}","app-server","--stdio"]);
        }else{
            let (flag,tools)=("--plan-tools",crate::bridge::plan_tools());
            let mcp=json!({"mcpServers":{"labrelay":{"type":"stdio","command":exe,"args":["--stdio-bridge",flag]}}});
            let ui=tools.iter().map(|t|format!("mcp__labrelay__{}",t["name"].as_str().unwrap())).collect::<Vec<_>>().join(",");
            cmd.args(["-p","--input-format","stream-json","--output-format","stream-json","--verbose",
                "--no-session-persistence","--permission-prompt-tool","stdio","--strict-mcp-config","--tools","","--disable-slash-commands",
                "--allowedTools",&ui,"--mcp-config"]).arg(mcp.to_string())
                .env(SESSION,bridge.ok_or("无法连接草稿窗口。")?).env("MCP_TOOL_TIMEOUT","3600000");
        }
    }else{
        configure(&mut cmd,kind,exe.to_str().ok_or("无法取得本机程序路径。")?,bridge,work);
    }
    if kind==Kind::Claude {follow_windows_proxy(&mut cmd);crate::preferences::command(&mut cmd,"claude",settings,true);}
    cmd.spawn().map_err(|_|"本机助手未能启动，请核对客户端版本、位置和程序权限。".into())
}

/// The kinds of failure of a client and what people read about each.
const FAILURES:[(&str,&str);15]=[
    ("version","Codex 或 Claude Code 的版本不支持所需功能。请在运行 LabTwin 的电脑上更新，然后重试。"),
    ("quota","模型账号的可用额度已用完。请等额度恢复后再试，或在 LabTwin 中改选模型。"),
    ("login","Codex 或 Claude Code 的登录不可用或已过期。请在运行 LabTwin 的电脑上重新登录，然后重试。"),
    ("length","内容超出模型可处理的长度。请缩短问题或资料后重新开始。"),
    ("policy","模型服务按自己的安全规则拒绝了本次内容。请换一种说法后再试。"),
    ("model","所选模型不可用，或当前账号没有使用权限。请核对订阅，或在 LabTwin 中改选模型。"),
    ("busy","模型服务繁忙或请求过于频繁。请过几分钟再试。"),
    ("request","模型服务拒绝了本次请求（400）。请在运行 LabTwin 的电脑上核对模型设置和服务地址。"),
    ("page","模型服务返回了网页，没有回答。请在运行 LabTwin 的电脑上核对服务地址和代理。"),
    ("trust","Codex 或 Claude Code 没有信任该任务目录。请在运行 LabTwin 的电脑上核对它的信任设置，LabTwin 不会自动更改。"),
    ("network","无法连接模型服务。请检查运行 LabTwin 的电脑的网络和代理，恢复后重试。"),
    ("permission","操作被本机权限或组织策略拒绝。请在运行 LabTwin 的电脑上查看 Codex 或 Claude Code 的权限设置。"),
    ("timeout","请求超时。请检查网络和待确认的操作，先核实已完成的部分再重试。"),
    ("window","Codex 或 Claude Code 与 LabTwin 窗口的连接没有建立或已关闭。请保持 LabTwin 打开，然后重试。"),
    ("other","Codex 或 Claude Code 没有完成本次请求。请稍后重试。如果反复出现，请在运行 LabTwin 的电脑上检查它的登录和版本。"),
];
fn sentence(kind:&str)->&'static str{FAILURES.iter().find(|f|f.0==kind).map_or("",|f|f.1)}
/// The kind of a sentence from this table.
pub fn code(text:&str)->&'static str{FAILURES.iter().find(|f|f.1==text).map_or("other",|f|f.0)}

/// Convert CLI failure output to one fixed sentence. Members read it in the
/// chat, the owner in the window. Neither raw JSON nor command lines, tokens,
/// user names or paths are emitted.
pub fn failure(output: &str) -> String { sentence(kind(output)).into() }
fn kind(output: &str) -> &'static str {
    // Claude Code describes an overload as "not your usage limit".
    let text = output.to_ascii_lowercase().replace('\\',"").replace("not your usage limit","");
    let has = |terms:&[&str]| terms.iter().any(|s| text.contains(s));
    // A bare number may just as well be a duration or part of an id.
    let http = |codes:&[u16]| codes.iter().any(|n| ["error: ","code: ","status: ","status ","http ","(","status\":","statuscode\":"]
        .iter().any(|s| text.contains(&format!("{s}{n}"))));
    if has(&["unknown option","unknown argument","unrecognized option","unexpected argument",
        "not a recognized subcommand","invalid value for","unrecognized subcommand","needs an update","requires a newer version"]) {
        "version"
    } else if http(&[402]) || has(&["usage limit","usage_limit","usagelimit","hit your ","hour limit","weekly limit","session limit",
        "spend limit","spendlimit","spend cap","extra usage","usage credits","quota","credit balance",
        "insufficient credits","out of credits","billing"]) {
        "quota"
    } else if http(&[401]) || has(&["not logged in","not authenticated","login required","login is required","please log in","log in again",
        "sign in again","run /login","codex login","failed to authenticate","authentication failed","authentication_error","invalid api key",
        "incorrect api key","invalid_api_key","unauthorized","token has expired","expired token","refresh_token","could not be refreshed"]) {
        "login"
    } else if http(&[413]) || has(&["contextwindowexceeded","context_length","context window","prompt is too long","prompt too long",
        "input too long","request_too_large"]) {
        "length"
    } else if has(&["flagged for possible","safeguards flagged","usage policy","cyberpolicy","biopolicy","policyviolation","content_filter"]) {
        "policy"
    } else if has(&["model_not_found","modelnotfound","model not found","model is not supported","model is not available",
        "issue with the selected model","have access to","unknown model","unsupported model","invalid model","is not available with the claude",
        "not_found_error","permission_error","use your claude subscription","upgrade to plus","organization has been disabled"]) {
        "model"
    } else if http(&[429,500,502,503,504,529]) || has(&["rate limit","rate_limit","ratelimit","too many requests","limiting requests",
        "overloaded","at capacity","capacity unavailable","capacity is unavailable","capacityunavailable","flexunavailable","high demand",
        "high load","temporarily unavailable","service unavailable","internal server error","internalservererror"]) {
        "busy"
    } else if http(&[400]) || has(&["400 bad request","badrequest","invalid_request_error"]) {
        "request"
    } else if has(&["<html","<!doctype html"]) {
        "page"
    } else if has(&["untrusted","not a trusted","directory is not trusted","not in a trusted",
        "trust this","project trust","--trust","trusted workspace"]) {
        "trust"
    } else if http(&[403,407]) || has(&["error sending request","network error","connection refused","connection reset","connection error",
        "connection timed out","connection closed before","mid-response","unable to connect","failed to fetch","fetch failed","getaddrinfo",
        "enotfound","etimedout","econnreset","econnrefused","dns error","certificate","tls handshake","proxy","disconnected",
        "connectionfailed","unsupported_country","country, region","request not allowed"]) {
        "network"
    } else if has(&["permission denied","access denied","access is denied","not permitted",
        "approval required","permission_denied","permission was denied","not allowed by","forbidden",
        "blocked by policy","enterprise policy","managed policy","os error 5"]) {
        "permission"
    } else if has(&["timed out","timeout","deadline exceeded"]) {
        "timeout"
    } else if has(&["mcp startup","mcp client","mcp server","mcp error","mcp transport",
        "failed to initialize","failed to connect to labrelay","handshake","transport closed"]) {
        "window"
    } else {
        "other"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]fn sign_in_line_and_proxy_for_claude(){
        // A client that cannot sign in: its own message, then the window waits for a key.
        let dir=env::temp_dir().join(format!("labtwin login & {}",std::process::id()));fs::create_dir_all(&dir).unwrap();
        let program=dir.join("no client.exe");fs::copy(crate::system(r"System32\where.exe").get_program(),&program).unwrap();
        let mut client=Command::new(&program);client.args(["/q"]).env("LABTWIN_SEEN","1");
        let cmd=login_command(&client);assert!(cmd.get_envs().any(|(k,_)|k=="LABTWIN_SEEN"));
        let shown=|mut cmd:Command|cmd.stdin(Stdio::null()).stderr(Stdio::null()).output().unwrap().stdout.len();
        let waited=shown(cmd);fs::remove_dir_all(&dir).unwrap();
        assert!(waited>10,"{waited}");
        assert_eq!(proxy_env("http://127.0.0.1:7897",true).len(),2);
        assert!(failure("API Error: Request blocked before it reached Anthropic's API (HTTP 403) · the network this request came from isn't allowed · signing in again won't change this").contains("网络和代理"));
        let vars=proxy_env("http://127.0.0.1:7897",false);
        assert!(vars[0]==("HTTPS_PROXY","http://127.0.0.1:7897".into())&&vars[2].1.contains("127.0.0.1"));
    }
    #[test]fn preserve_explicit_study_endpoints(){
        assert!(default_transport_config("service_tier = 'default'\n[windows]\nsandbox='unelevated'"));
        for text in ["model_provider = 'myservice'","[model_providers.fixture]","profile='pilot'","[profiles.research]","openai_base_url='example'","base_url='here'"]{
            assert!(!default_transport_config(text),"{text}")
        }
    }

    #[test]
    fn claude_desktop_tracks_the_latest_version_without_opening_the_gui(){
        let base=env::temp_dir().join(format!("labrelay-desktop-{}",std::process::id()));
        let root=base.join("Claude-Data/claude_pzs8sxrjxfjjc/claude-code");
        for version in ["2.1.99","2.1.352","not-a-version"]{
            let folder=root.join(version).join("012345abcdef");
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("claude.exe"),b"MZ").unwrap();
        }
        fs::write(root.parent().unwrap().join("claude.exe"),b"GUI").unwrap();
        let paths=bundled_claude(&base,None);
        assert_eq!(paths.len(),2);
        assert!(paths[0].ends_with("2.1.352/012345abcdef/claude.exe"));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn codex_desktop_moves_its_program_with_every_version(){
        let base=env::temp_dir().join(format!("labtwin-codex-{}",std::process::id()));
        let bin=base.join("OpenAI").join("Codex").join("bin");
        for (n,folder) in ["1111aaaa","2222bbbb","3333cccc"].iter().enumerate(){
            fs::create_dir_all(bin.join(folder)).unwrap();
            if n==2{fs::write(bin.join(folder).join("rg.exe"),b"MZ").unwrap();continue}
            let file=bin.join(folder).join("codex.exe");
            fs::write(&file,b"MZ").unwrap();
            fs::File::options().write(true).open(&file).unwrap()
                .set_modified(std::time::SystemTime::now()-Duration::from_secs(if n==0{60}else{7200})).unwrap();
        }
        let paths=bundled_codex(&base);
        assert!(paths.len()==2&&paths[0].ends_with("1111aaaa/codex.exe")&&paths[1].ends_with("2222bbbb/codex.exe"));
        fs::remove_dir_all(base).unwrap();
        assert!(bundled_codex(Path::new(r"C:\no such folder")).is_empty());
    }

    #[test]
    fn a_program_that_does_not_work_is_named_and_the_next_one_is_used(){
        let dir=env::temp_dir().join(format!("labtwin-pick-{}",std::process::id()));
        let place=|name:&str,program:&str|{
            let file=dir.join(name).join("codex.exe");
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            if program.is_empty(){fs::write(&file,b"MZ").unwrap()}else{fs::copy(crate::system(program).get_program(),&file).unwrap();}
            file
        };
        // No program at all, one that fails, one that answers something else. A path that has gone comes first.
        let gone=dir.join("gone").join("codex.exe");
        let paths=vec![gone.clone(),place("broken",""),place("fails",r"System32\where.exe"),place("other",r"System32\whoami.exe")];
        let shown=pick(Kind::Codex,paths.clone().into_iter()).err().unwrap();
        for p in &paths{assert!(shown.contains(&p.display().to_string()),"{shown}")}
        assert!(shown.contains("启动不了")&&shown.contains("启动后报错退出（"),"{shown}");
        assert_eq!(pick(Kind::Codex,std::iter::empty()).err().unwrap(),NOWHERE);
        // With one that works at the end nothing of this matters. This one is only there with Codex installed.
        if let Ok((entry,version))=resolve(Kind::Codex,""){
            let found=pick(Kind::Codex,paths.into_iter().chain([entry.path.clone()])).unwrap();
            assert!(found.0.path==entry.path&&found.1==version);
            let found=locate("codex",gone.to_str().unwrap()).unwrap();
            assert!(found["available"]==true&&found["moved"]==true&&found["path"]==json!(entry.path));
            assert!(verify_entry(&json!({"kind":"codex","path":gone})).is_err());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cli_names_and_absolute_paths_only() {
        for bad in [r"codex.exe",r"\\fileserver\folder\codex.exe",r"C:codex.exe",
            r"C:\bin\..\codex.exe",r"C:\bin\codex.exe:stream",r#"C:\tool\"codex.exe""#] {
            assert!(!local(Path::new(bad)), "{bad}");
        }
        assert!(local(Path::new(r"C:\工具 2\codex.exe")));
        for bad in ["claude.exe","codex.cmd","codex.exe /exec","codex.bat","node.exe","cmd.exe"] {
            assert!(!native(Kind::Codex, Path::new(bad)));
        }
        assert!(Kind::parse("powershell").is_err());
        assert!(package(Kind::Claude,Path::new(r"C:\projects\cli.js")).is_none());
        assert_eq!(package(Kind::Codex,Path::new(r"C:\npm\@openai\codex\bin\codex.js")),
            Some(Path::new(r"C:\npm\@openai\codex")));
    }

    #[test]
    fn version_contains_only_a_cli_version() {
        for version in ["0.178.0-alpha.5","0.180.0-alpha.5.1","0.181.0"]{
            assert_eq!(parse_version(Kind::Codex,&format!("codex-cli {version}\r\n")).as_deref(),Some(version));
        }
        assert_eq!(parse_version(Kind::Claude,"2.1.232 (Claude Code)").as_deref(),Some("2.1.232"));
        assert!(parse_version(Kind::Claude,"codex-cli 0.178.0").is_none());
        assert!(parse_version(Kind::Codex,"codex-cli 1.2.3 token=other").is_none());
        assert!(!compatible(Kind::Claude,"2.1.247"));
        assert!(compatible(Kind::Claude,"2.1.248"));
        assert!(compatible(Kind::Claude,"2.2.0"));
    }

    #[test]
    fn adapters_add_ui_without_changing_native_authority(){
        let work=Path::new(r"C:\chosen folder\实例");
        let exe=r"C:\开发工具\LabTwin.exe";
        for kind in [Kind::Codex,Kind::Claude]{
            let mut cmd=Command::new("stub.exe");
            configure(&mut cmd,kind,exe,Some("321:private-token"),work);
            let a:Vec<_>=cmd.get_args().map(|x|x.to_str().unwrap()).collect();
            assert_eq!(cmd.get_current_dir(),Some(work));
            for flag in ["--ignore-user-config","--sandbox","--trust","--permission-mode","--restricted","--strict-mcp-config","--tools"]{
                assert!(!a.contains(&flag));
            }
            assert!(a.iter().all(|s|!s.contains("private-token")&&!s.contains("dangerously")&&!s.contains("features.")));
            if kind==Kind::Codex{
                assert_eq!(a,["app-server","--stdio"]);
            }else{
                assert!(a.contains(&"--permission-prompt-tool"));
                assert_eq!(serde_json::from_str::<Value>(a.last().unwrap()).unwrap()["mcpServers"]["labrelay"]["command"],exe);
                assert!(a.iter().any(|v|v.contains("mcp__labrelay__ask_user")));
            }
        }
    }

    #[test]
    fn failures_name_the_reason_in_a_sentence_fit_for_the_chat() {
        // Mostly sentences found in Codex 0.179.0 and Claude Code 2.1.354.
        for (reason, samples) in [
            ("额度已用完", &["You've hit your usage limit. Upgrade to Plus to continue using Codex (https://example.org/plus), or try again at 3:05 PM.",
                r#"{"message":"x","codexErrorInfo":"usageLimitExceeded"}"#,"exceeded retry limit, last status: 429 Too Many Requests: usage_limit_reached",
                "Your workspace is out of credits. Add credits to continue.","You hit your spend cap set in your workspace.",
                "Quota exceeded. Check your plan and billing details.","You've hit your session limit \u{b7} resets 3am",
                "You're out of usage credits","API Error: 400 Credit balance is too low"][..]),
            ("登录不可用", &["Not logged in \u{b7} Please run /login","Failed to authenticate: OAuth token revoked.",
                "Your access token could not be refreshed. Please log out and sign in again.","unexpected status 401 Unauthorized",
                r#"{"api_error_status":401,"result":"x"}"#]),
            ("所选模型不可用", &["The 'gpt-x' model is not supported when using Codex with a ChatGPT account.",r#"{"codexErrorInfo":"modelNotFound"}"#,
                "There's an issue with the selected model (x). It may not exist or you may not have access to it.",
                "Claude Opus is not available with the Claude Pro plan.","This organization has been disabled.",
                "Claude Code can't use your Claude subscription, usually because your plan has ended or a payment is past due"]),
            ("繁忙", &["Selected model is at capacity. Please try a different model.","Flex capacity unavailable.",r#"{"codexErrorInfo":"rateLimitExceeded"}"#,
                "Server is temporarily limiting requests (not your usage limit)","Repeated 529 Overloaded errors","Request rejected (429)",
                "Opus is experiencing high load, please use /model to switch to Sonnet","last status: 503 Service Unavailable"]),
            ("无法连接", &["stream disconnected before completion: error sending request for url (https://example.org/x): operation timed out",
                "Unable to connect to API: SSL certificate has expired","Connection lost mid-response. The response above may be incomplete.",
                r#"{"codexErrorInfo":{"httpConnectionFailed":{"httpStatusCode":403}}}"#,"API Error: 403 Request not allowed",
                "proxy authentication required (HTTP 407)"]),
            ("长度", &["Prompt is too long","Codex ran out of room in the model's context window."]),
            ("安全规则", &["This content was flagged for possible biological risk.",r#"{"codexErrorInfo":"cyberPolicy"}"#]),
            ("400", &["API Error: 400 due to tool use concurrency issues.","<html>Error code: 400</html>",r#"{"codexErrorInfo":"badRequest"}"#,
                r#"{"message":"{\"type\":\"error\",\"status\":400}","codexErrorInfo":"other"}"#]),
            ("返回了网页", &["<!DOCTYPE html><title>Just a moment...</title>"]),
            ("超时", &["Request timed out."]),
            ("没有完成本次请求", &["",r#"{"is_error":true,"duration_ms":429,"session_id":"a401-4503"}"#]),
            ("版本不支持", &["error: unknown option '--restricted'","It looks like your version of Claude Code (2.1.1) needs an update."]),
            ("信任", &["project trust"]), ("权限", &["access denied"]), ("窗口的连接", &["MCP client failed"]),
        ] {
            for sample in samples {
                let shown = failure(&format!("{sample} C:\\private\\name test-token"));
                assert!(shown.contains(reason), "{sample}: {shown}");
                assert!(shown.chars().count() < 120 && !shown.contains(['\\','/','\n','"']) && !shown.contains("test-token"));
            }
        }
    }

    #[test]
    fn package_api_returns_only_local_cli_paths() {
        for path in store_codex() {
            assert!(local(&path) && native(Kind::Codex,&path));
        }
    }

    #[test]
    #[ignore = "Optional check on a Windows computer with the Codex MSIX installed. Only runs --version."]
    fn installed_msix_version_only() {
        let paths = store_codex();
        assert!(paths.into_iter().any(|path| Entry::validate(Kind::Codex,path)
            .is_ok_and(|entry| entry.version(Kind::Codex).is_ok())));
    }
}
