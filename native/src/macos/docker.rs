//! Docker Desktop on a Mac.
pub use crate::unix::docker::environment;
use std::path::{Path,PathBuf};

pub const MISSING:&str="没有找到 Docker Desktop。请从 Docker 官网下载，拖进「应用程序」并打开一次。";
pub const NO_ENGINE:&str="本机 Docker Desktop 的引擎不可用。请打开 Docker Desktop，等它就绪。";
pub const DENIED:&str="此进程无法访问 Docker。请对照窗口检测结果，按客户端策略授权本次 Docker 命令。无需重装。";
pub const PAGE:&str="https://docs.docker.com/desktop/setup/install/mac-install/";

/// What the engine is called, whether it has to be the one of Docker Desktop, and what a container needs to find this computer.
macro_rules! engine{()=>{"Docker Desktop"}}
pub(crate) use engine;
pub const DESKTOP:bool=true;
pub const HOST:&[&str]=&[];

/// Docker Desktop itself.
pub fn app()->Option<PathBuf>{
    [Some(PathBuf::from("/Applications/Docker.app")),super::home().map(|h|h.join("Applications/Docker.app"))].into_iter().flatten().find(|p|p.is_dir())
}
/// Never resolve an executable from the instance directory or the inherited PATH.
pub fn program()->Option<PathBuf>{app().map(|a|a.join("Contents/Resources/bin/docker")).filter(|p|p.is_file())}
/// The socket of this user. The one in /var/run is only there with a setting of Docker Desktop.
pub fn host()->String{
    let own=super::home().map(|h|h.join(".docker/run/docker.sock")).filter(|p|p.exists());
    format!("unix://{}",own.unwrap_or_else(||"/var/run/docker.sock".into()).display())
}
/// The disk of a Mac does not know capitals either.
pub fn same_dir(label:&str,path:&Path)->bool{!label.is_empty()&&label.eq_ignore_ascii_case(&path.to_string_lossy())}
