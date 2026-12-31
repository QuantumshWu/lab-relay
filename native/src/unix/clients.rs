//! How a client is found in the folders of PATH, on macOS and Linux.
use crate::os::{executable,home,PLACES};
use std::{env,path::{Path,PathBuf}};

/// A complete path without a control character.
pub fn local(path:&Path)->bool{path.is_absolute()&&path.to_str().is_some_and(|s|!s.chars().any(char::is_control)&&!s.split('/').any(|p|p==".."))}
/// The file that a path stands for: npm, Homebrew and the installers of both clients put links into the folders of PATH.
pub fn target(path:&Path)->PathBuf{path.canonicalize().unwrap_or_else(|_|path.to_owned())}
/// The one that has installed this client lies beside it, where there are several.
pub fn node(client:&Path)->Option<PathBuf>{
    client.parent().map(Path::to_owned).into_iter().chain(roots()).map(|dir|dir.join("node")).find(|p|executable(p))
}

/// First what a terminal would take, then where programs usually are.
pub fn roots()->Vec<PathBuf>{
    let own=home();
    let mut roots:Vec<_>=env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
    roots.extend([".local/bin",".volta/bin",".bun/bin",".npm-global/bin"].iter().filter_map(|p|Some(own.as_ref()?.join(p))));
    roots.extend(PLACES.iter().map(PathBuf::from));
    let mut seen=std::collections::HashSet::new();
    roots.retain(|p|local(p)&&seen.insert(p.clone()));
    roots
}
