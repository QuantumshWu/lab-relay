//! Docker Desktop on Windows.
use std::{env,path::{Path,PathBuf},process::Command};

pub const MISSING:&str="未在默认位置找到 Docker Desktop。请安装或检查 Windows 安装位置。";
pub const NO_ENGINE:&str="本机 Docker Desktop 的 Linux 引擎不可用。请启动 Docker Desktop 并切换到 Linux 容器。";
pub const DENIED:&str="此进程无法访问 Docker 管道。请对照窗口检测结果，按客户端策略授权本次 Docker 命令。无需重装。";
pub const PAGE:&str="https://docs.docker.com/desktop/setup/install/windows-install/";

/// What the engine is called, whether it has to be the one of Docker Desktop, and what a container needs to find this computer.
macro_rules! engine{()=>{"Docker Desktop"}}
pub(crate) use engine;
pub const DESKTOP:bool=true;
pub const HOST:&[&str]=&[];

pub fn host()->String{"npipe:////./pipe/docker_engine".into()}
pub fn program() -> Option<PathBuf> {
    // Never resolve an executable from the instance directory or the inherited PATH.
    ["ProgramFiles", "LOCALAPPDATA"].iter().filter_map(|&key| {
        let base = PathBuf::from(env::var_os(key)?);
        if !super::plain(&base) { return None; }
        let product = if key == "ProgramFiles" { "Docker/Docker" } else { "Programs/DockerDesktop" };
        Some(base.join(product).join("resources/bin/docker.exe"))
    }).find(|exe| exe.is_file())
}
/// Keep normal Windows profile and Docker Desktop registry login support. No API
/// keys, arbitrary PATH entries, DOCKER_HOST/CONTEXT, or COMPOSE_FILE overrides.
pub fn environment(command: &mut Command, bin: &Path) {
    command.env_clear();
    for name in ["SystemRoot", "SystemDrive", "WINDIR", "ProgramFiles", "ProgramFiles(x86)",
        "ProgramData", "LOCALAPPDATA", "APPDATA", "USERPROFILE", "HOMEDRIVE", "HOMEPATH",
        "TEMP", "TMP", "PATHEXT", "OS", "PROCESSOR_ARCHITECTURE"] {
        if let Some(value) = env::var_os(name) { command.env(name, value); }
    }
    let system = PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()));
    if let Ok(path) = env::join_paths([bin, &system.join("System32"), &system]) {
        command.env("PATH", path);
    }
}
/// Compose on Windows writes absolute paths, sometimes with slash normalization.
pub fn same_dir(label: &str, path: &Path) -> bool {
    !label.is_empty() && label.replace('/', "\\").eq_ignore_ascii_case(
        &path.to_string_lossy().replace('/', "\\"))
}
