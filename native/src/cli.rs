//! Per-run adapters for locally installed CLIs. No shell, npm .cmd, config file
//! edits, global MCP registration or persisted project trust.
use serde_json::{Value, json};
use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

type Res<T> = Result<T, String>;
const SESSION: &str = "LABRELAY_SESSION";
const NO_WINDOW: u32 = 0x08000000;

const BAD_PATH: &str = "请选择本机对应的 CLI 可执行文件或官方 npm 包中的入口脚本。不能使用命令、参数、网络路径或 .cmd 文件。";
const BAD_VERSION: &str = "找到文件，但无法确认 CLI 版本。请在本机检查安装，或重新选择可运行的 CLI。";
const OLD_CLAUDE: &str = "请使用支持本机双向对话的 Claude Code 2.1.199 或更新版本。";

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

// Windows Claude Desktop downloads a distinct CLI under Claude-Data. The
// WindowsApps/app/claude.exe launcher is the GUI, never probe it as a CLI.
fn bundled_claude(local_data:&Path,roaming:Option<&Path>)->Vec<PathBuf>{
    fn normal(path:&Path)->bool{
        local(path) && path.ancestors().all(|p|crate::workspace::check_link(p).is_ok())
    }
    fn dirs(path:&Path)->Vec<PathBuf>{
        if !normal(path){return vec![]}
        fs::read_dir(path).into_iter().flatten().flatten().take(256).map(|e|e.path())
            .filter(|p|normal(p)&&p.is_dir()).collect()
    }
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
    let mut paths = if kind == Kind::Codex { store_codex() } else { Vec::new() };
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

    fn version(&self, kind: Kind) -> Option<String> {
        let mut child = self.command().arg("--version")
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let begin = Instant::now();
        let success = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if begin.elapsed() < Duration::from_secs(5) =>
                    thread::sleep(Duration::from_millis(35)),
                _ => { let _ = child.kill(); let _ = child.wait(); return None; }
            }
        };
        if !success { return None; }
        let mut text = String::new();
        child.stdout.take()?.take(2048).read_to_string(&mut text).ok()?;
        parse_version(kind, &text)
    }
}

fn semver(s: &str) -> Option<(u32, u32, u32)> {
    let mut numbers = s.split(['-','+']).next()?.split('.');
    let version = (numbers.next()?.parse().ok()?,numbers.next()?.parse().ok()?,
        numbers.next()?.parse().ok()?);
    numbers.next().is_none().then_some(version)
}

fn compatible(kind: Kind, version: &str) -> bool {
    kind != Kind::Claude || semver(version).is_some_and(|v| v >= (2,1,199))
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

fn resolve(kind: Kind, custom: &str) -> Res<(Entry, String)> {
    if !custom.is_empty() {
        let entry = Entry::validate(kind, PathBuf::from(custom))?;
        let version = entry.version(kind).ok_or(BAD_VERSION)?;
        return Ok((entry, version));
    }
    let mut old = None;
    let mut detail = "未找到本机 CLI。请安装后重新检测，或指定 CLI 的完整路径。".to_string();
    for path in candidates(kind).into_iter().filter(|p| local(p) && p.is_file()).take(8) {
        let entry = match Entry::validate(kind, path) {
            Ok(entry) => entry,
            Err(reason) => { detail = reason; continue; }
        };
        let Some(version) = entry.version(kind) else { detail = BAD_VERSION.into(); continue; };
        if compatible(kind, &version) { return Ok((entry,version)); }
        old.get_or_insert((entry,version));
    }
    old.ok_or(detail)
}

pub fn verify_entry(args:&Value)->Res<Value>{
    let kind=Kind::parse(args["kind"].as_str().unwrap_or_default())?;
    let custom=args["path"].as_str().filter(|s| !s.trim().is_empty()).ok_or(BAD_PATH)?;
    let (_,version)=resolve(kind,custom)?;
    if !compatible(kind,&version){return Err(OLD_CLAUDE.into())}
    Ok(json!({"version":version}))
}

pub fn discover() -> Value {
    Value::Array([Kind::Codex, Kind::Claude].into_iter().map(|kind| {
        match resolve(kind,"") {
            Ok((entry,version)) => {
                let ok = compatible(kind, &version);
                let detail = if ok { "已确认 CLI 版本。登录状态以实际调用为准。" } else { OLD_CLAUDE };
                json!({"kind":kind.name(),"path":entry.path,"version":version,"available":ok,"detail":detail})
            },
            Err(detail) => json!({"kind":kind.name(),"path":"","version":"","available":false,"detail":detail}),
        }
    }).collect())
}

/// Return a command for the already selected, validated local client. Callers
/// provide fixed argv. Bot questions are sent through stdin only.
pub(crate) fn selected(kind:&str,custom:&str)->Res<Command>{
    let k=Kind::parse(kind)?;
    let (entry,version)=resolve(k,custom)?;
    if !compatible(k,&version){return Err(OLD_CLAUDE.into())}
    let mut cmd=entry.command();
    if k==Kind::Codex{detach_desktop(&mut cmd)}
    Ok(cmd)
}
// A foreground console is needed for the owner's interactive vendor login.
// LabTwin never reads the browser code or the account credentials.
pub fn login_claude(custom:&str)->Res<Value>{
    let mut cmd=selected("claude",custom)?;
    cmd.current_dir(crate::data()?).creation_flags(0x00000010)
        .args(["auth","login"]).spawn().map_err(|_|"无法打开 Claude Code 登录窗口。")?;
    Ok(json!({}))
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
    if kind==Kind::Claude {crate::preferences::command(&mut cmd,"claude",settings,true);}
    cmd.spawn().map_err(|_|"本机助手未能启动，请核对客户端版本、位置和程序权限。".into())
}

/// Convert CLI failure output to a small, non-reflective category for the GUI.
/// Neither raw JSON nor command lines, tokens, user names or paths are emitted.
pub fn failure(output: &str) -> String {
    let text = output.to_ascii_lowercase();
    let has = |terms:&[&str]| terms.iter().any(|s| text.contains(s));
    if has(&["unknown option","unknown argument","unrecognized option","unexpected argument",
        "not a recognized subcommand","invalid value for","unrecognized subcommand"]) {
        "CLI 版本不支持所需交互协议。请更新所选 CLI 后重新检测。"
    } else if has(&["not logged in","not authenticated","login required","please log in","please run /login",
        "codex login","authentication failed","authentication_error","invalid api key","incorrect api key",
        "invalid_api_key","unauthorized","401 unauthorized","token has expired","expired token","refresh_token_reused"]) {
        "CLI 登录不可用或已过期。请在本机独立打开对应 CLI，完成登录后重试。"
    } else if has(&["rate_limit","rate limit","usage limit","too many requests","quota","credit balance",
        "insufficient credits","overloaded_error","429"]) {
        "服务限流或当前额度不足。请在对应 CLI 中确认可用额度或稍后重试。"
    } else if has(&["400 bad request","error code: 400","http 400","status 400"]) {
        "模型服务拒绝了本次请求（400）。请核对客户端的模型设置及服务地址。"
    } else if has(&["<html","<!doctype html"]) {
        "模型服务返回了网页。请核对 CLI 连接的服务地址和代理。"
    } else if has(&["untrusted","not a trusted","directory is not trusted","not in a trusted",
        "trust this","project trust","--trust","trusted workspace"]) {
        "本机 CLI 未信任该任务目录。请在 CLI 中核对项目与信任策略，向导不会自动更改信任。"
    } else if has(&["permission denied","access denied","access is denied","not permitted",
        "approval required","permission_denied","permission was denied","not allowed by","forbidden",
        "blocked by policy","enterprise policy","managed policy","os error 5"]) {
        "操作被本机权限或组织策略拒绝。请查看本机客户端的审批与工作区设置。"
    } else if has(&["context_length","context window","prompt is too long","prompt too long","input too long"]) {
        "任务超出模型可处理的长度。请缩短资料后重新开始。"
    } else if has(&["timed out","timeout","deadline exceeded"]) {
        "请求超时。请检查网络和待确认的操作，先核实已完成的动作再重试。"
    } else if has(&["mcp startup","mcp client","mcp server","mcp error","mcp transport",
        "failed to initialize","failed to connect to labrelay","handshake","transport closed"]) {
        "本机 MCP 连接未建立或已关闭。请保持向导运行并核对 CLI 的本机 MCP 策略。"
    } else if has(&["error sending request","network error","connection refused","connection reset",
        "failed to fetch","getaddrinfo","dns error","certificate","proxy error","econnrefused","disconnected"]) {
        "无法连接模型服务。请在同一电脑检查 CLI 的网络、代理和证书配置。"
    } else {
        "CLI 未完成本次任务。请在本机检查 CLI 版本、登录和 MCP 支持，再核实已完成的动作。"
    }.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(parse_version(Kind::Codex,"codex-cli 0.178.0-alpha.5\r\n").as_deref(),Some("0.178.0-alpha.5"));
        assert_eq!(parse_version(Kind::Claude,"2.1.232 (Claude Code)").as_deref(),Some("2.1.232"));
        assert!(parse_version(Kind::Claude,"codex-cli 0.178.0").is_none());
        assert!(parse_version(Kind::Codex,"codex-cli 1.2.3 token=other").is_none());
        assert!(!compatible(Kind::Claude,"2.1.198"));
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
    fn failures_are_sanitized() {
        for sample in ["401 Unauthorized","MCP client failed","project trust","unknown option",
            "access denied","quota","timed out","network error",""] {
            let shown = failure(&format!("{sample} C:\\private\\name test-token"));
            assert!(!shown.contains("private") && !shown.contains("test-token"));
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
            .is_ok_and(|entry| entry.version(Kind::Codex).is_some())));
    }
}
