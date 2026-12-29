//! Where Codex and Claude Code can be on a Mac.
use crate::cli::{semver,Kind};
use std::{env,fs,path::{Path,PathBuf}};

/// A complete path without a control character.
pub fn local(path:&Path)->bool{path.is_absolute()&&path.to_str().is_some_and(|s|!s.chars().any(char::is_control)&&!s.split('/').any(|p|p==".."))}
/// The file that a path stands for: npm, Homebrew and the installers of both clients put links into the folders of PATH.
pub fn target(path:&Path)->PathBuf{path.canonicalize().unwrap_or_else(|_|path.to_owned())}
/// The client itself. Whether it is one shows in its answer to --version.
pub fn native(kind:Kind,path:&Path)->bool{
    let name=path.file_name().and_then(|n|n.to_str()).unwrap_or("");
    (name==kind.name()||name.starts_with(&format!("{}-",kind.name()))&&name.ends_with("-apple-darwin"))&&super::executable(path)
}
/// The one that has installed this client lies beside it, where there are several.
pub fn node(client:&Path)->Option<PathBuf>{
    client.parent().map(Path::to_owned).into_iter().chain(roots()).map(|dir|dir.join("node")).find(|p|super::executable(p))
}
/// What is said when there is no client.
pub fn nowhere(kind:Kind)->String{
    let name=kind.title();
    if super::alone(){format!("没有找到 {name}，也没能读到终端里的设置。请重新打开 LabTwin；还是没有，就先安装，或者填写它的完整路径。")}
    else{format!("没有找到 {name}。请先安装，或者填写它的完整路径。")}
}

/// First what a terminal would take, then where programs usually are.
fn roots()->Vec<PathBuf>{
    let own=super::home();
    let mut roots:Vec<_>=env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
    roots.extend([".local/bin",".volta/bin",".bun/bin",".npm-global/bin"].iter().filter_map(|p|Some(own.as_ref()?.join(p))));
    roots.extend(["/opt/homebrew/bin","/usr/local/bin"].map(PathBuf::from));
    let mut seen=std::collections::HashSet::new();
    roots.retain(|p|local(p)&&seen.insert(p.clone()));
    roots
}
/// The desktop apps bring a CLI of their own. Codex keeps it inside the app, Claude in a folder for each version.
fn bundled(kind:Kind,home:&Path)->Vec<PathBuf>{
    match kind{
        Kind::Codex=>[Path::new("/Applications"),&home.join("Applications")].iter()
            .flat_map(|dir|["Codex.app","ChatGPT.app"].map(|app|dir.join(app).join("Contents/Resources/codex"))).collect(),
        Kind::Claude=>{
            let base=home.join("Library/Application Support/Claude/claude-code");
            let mut found:Vec<_>=fs::read_dir(base).into_iter().flatten().flatten()
                .filter_map(|e|Some((semver(e.file_name().to_str()?)?,e.path()))).collect();
            found.sort_by(|a,b|b.0.cmp(&a.0));
            found.into_iter().flat_map(|(_,dir)|["claude.app/Contents/MacOS/claude","claude"].map(|p|dir.join(p))).collect()
        }
    }
}
/// Every place where the client can be, the likeliest first.
pub fn candidates(kind:Kind)->Vec<PathBuf>{
    let own=super::home().map(|h|bundled(kind,&h)).unwrap_or_default();
    let usual=roots().into_iter().map(|root|root.join(kind.name()));
    if kind==Kind::Codex{own.into_iter().chain(usual).collect()}else{usual.chain(own).collect()}
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::os::unix::fs::{symlink,PermissionsExt};
    #[test] fn a_client_is_found_behind_its_link(){
        let dir=crate::os::temp().join(format!("labtwin-link-{}",std::process::id()));
        let version=dir.join(".local/share/claude/versions/2.1.354");
        fs::create_dir_all(version.parent().unwrap()).unwrap();
        fs::write(&version,"#!/bin/sh\necho '2.1.354 (Claude Code)'\n").unwrap();
        fs::set_permissions(&version,fs::Permissions::from_mode(0o755)).unwrap();
        fs::create_dir_all(dir.join("bin")).unwrap();
        let link=dir.join("bin/claude");
        symlink(&version,&link).unwrap();
        assert!(native(Kind::Claude,&link)&&!native(Kind::Codex,&link)&&target(&link)==version);
        let entry=crate::cli::Entry::validate(Kind::Claude,link.clone()).unwrap();
        assert_eq!(entry.version(Kind::Claude).unwrap(),"2.1.354");
        // The desktop app keeps one folder for each version.
        let base=dir.join("Library/Application Support/Claude/claude-code");
        for v in ["2.1.99","2.1.352","other"]{fs::create_dir_all(base.join(v)).unwrap();}
        let found=bundled(Kind::Claude,&dir);
        assert!(found.len()==4&&found[0]==base.join("2.1.352/claude.app/Contents/MacOS/claude")&&found[3]==base.join("2.1.99/claude"));
        fs::remove_dir_all(dir).unwrap();
    }
}
