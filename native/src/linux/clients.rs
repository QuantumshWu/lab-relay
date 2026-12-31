//! Where Codex and Claude Code can be on a Linux server. A robot needs neither, its model can come from an API.
pub use crate::unix::clients::*;
use crate::cli::Kind;
use std::path::{Path,PathBuf};

/// The client itself. Whether it is one shows in its answer to --version.
pub fn native(kind:Kind,path:&Path)->bool{
    let name=path.file_name().and_then(|n|n.to_str()).unwrap_or("");
    (name==kind.name()||name.starts_with(&format!("{}-",kind.name()))&&name.contains("-linux-"))&&super::executable(path)
}
/// What is said when there is no client.
pub fn nowhere(kind:Kind)->String{format!("服务器上没有找到 {}。请先为服务账户安装，或者填写它的完整路径。机器人的模型也可以用 API。",kind.title())}
/// Every place where the client can be, the likeliest first.
pub fn candidates(kind:Kind)->Vec<PathBuf>{roots().into_iter().map(|root|root.join(kind.name())).collect()}
