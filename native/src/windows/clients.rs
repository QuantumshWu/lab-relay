//! Where Codex and Claude Code can be on a Windows PC.
use crate::cli::{semver,Kind};
use std::{env,fs::{self,File},io::Read,path::{Component,Path,PathBuf,Prefix}};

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

/// A complete path on a disk of this PC, without a stream, a quote or a name that Windows changes.
pub fn local(path: &Path) -> bool {
    let Some(text) = path.to_str() else { return false; };
    let Some(Component::Prefix(prefix)) = path.components().next() else { return false; };
    matches!(prefix.kind(), Prefix::Disk(_)) && path.is_absolute()
        && !text[2..].contains(':') && !text.chars().any(|c| c.is_control() || c == '"')
        && !text.split(['/', '\\']).any(|s| s.ends_with(['.', ' ']))
}
/// The file that a path stands for.
pub fn target(path: &Path) -> PathBuf { path.to_owned() }

fn named(path: &Path, name: &str) -> bool {
    path.file_name().and_then(|x| x.to_str()).is_some_and(|s| s.eq_ignore_ascii_case(name))
}
/// The client itself, not a script around it.
pub fn native(kind: Kind, path: &Path) -> bool {
    is_pe(path) && match kind {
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
/// The one that has installed this client lies beside it, where there are several.
pub fn node(client: &Path) -> Option<PathBuf> {
    client.parent().map(Path::to_owned).into_iter().chain(roots()).map(|dir| dir.join("node.exe")).find(|p| is_pe(p))
}
/// What is said when there is no client.
pub fn nowhere(kind: Kind) -> String { format!("没有找到 {}。请先安装，或者填写它的完整路径。", kind.title()) }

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

/// Every place where the client can be, the likeliest first.
pub fn candidates(kind: Kind) -> Vec<PathBuf> {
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

#[cfg(test)]
mod tests{
    use super::*;
    use crate::cli::Entry;
    use std::time::Duration;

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
    fn cli_names_and_absolute_paths_only() {
        for bad in [r"codex.exe",r"\\fileserver\folder\codex.exe",r"C:codex.exe",
            r"C:\bin\..\codex.exe",r"C:\bin\codex.exe:stream",r#"C:\tool\"codex.exe""#] {
            assert!(!local(Path::new(bad)), "{bad}");
        }
        assert!(local(Path::new(r"C:\工具 2\codex.exe")));
        // A program with the name of another one is not the client.
        let dir=env::temp_dir().join(format!("labtwin-names-{}",std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (name,ok) in [("codex.exe",true),("claude.exe",false),("codex.cmd",false),("node.exe",false)] {
            fs::write(dir.join(name),b"MZ").unwrap();
            assert_eq!(native(Kind::Codex,&dir.join(name)),ok,"{name}");
        }
        fs::write(dir.join("codex.exe"),b"#!").unwrap();
        assert!(!native(Kind::Codex,&dir.join("codex.exe")));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn package_api_returns_only_local_cli_paths() {
        for path in store_codex() {
            assert!(local(&path) && path.ends_with("codex.exe"));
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
