//! Docker Engine on a Linux server, from the packages of Docker or of Ubuntu.
pub use crate::unix::docker::environment;
use std::{io,path::{Path,PathBuf}};

pub const MISSING:&str="没有找到 Docker Engine。请在服务器上按 Docker 官网的说明安装 docker-ce 和 docker-compose-plugin。";
pub const NO_ENGINE:&str="这台服务器的 Docker Engine 不可用。请在服务器上运行 sudo systemctl status docker 查看原因。";
pub const DENIED:&str="服务账户 labtwin 没有权限使用 Docker。请在服务器上运行 sudo usermod -aG docker labtwin，再重启 labtwin 服务。";
pub const PAGE:&str="https://docs.docker.com/engine/install/ubuntu/";
const SOCKET:&std::ffi::CStr=c"/var/run/docker.sock";
/// What the engine is called, whether it has to be the one of Docker Desktop, and what a container needs to find this computer.
macro_rules! engine{()=>{"Docker Engine"}}
pub(crate) use engine;
pub const DESKTOP:bool=false;
pub const HOST:&[&str]=&["--add-host","host.docker.internal:host-gateway"];

/// Never resolve an executable from the instance directory or the inherited PATH.
pub fn program()->Option<PathBuf>{Some(PathBuf::from("/usr/bin/docker")).filter(|p|p.is_file())}
pub fn host()->String{format!("unix://{}",SOCKET.to_string_lossy())}
/// Whether this account may speak to the engine. One that does not run yet is no reason to say no.
pub fn allowed()->Result<(),String>{
    // SAFETY: a text that ends with zero, and the call only looks.
    let no=unsafe{libc::access(SOCKET.as_ptr(),libc::R_OK|libc::W_OK)}!=0;
    if no&&io::Error::last_os_error().kind()==io::ErrorKind::PermissionDenied{return Err(DENIED.into())}
    Ok(())
}
pub fn same_dir(label:&str,path:&Path)->bool{!label.is_empty()&&Path::new(label)==path}
