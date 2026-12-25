mod icon;
use std::{fs,path::{Path,PathBuf},env};
fn embed(path:&Path,root:&Path,src:&mut String){
    let mut entries:Vec<_> = fs::read_dir(path).unwrap().map(|e|e.unwrap().path()).collect();
    entries.sort();
    for p in entries {
        assert!(!p.is_symlink());
        if p.is_dir(){embed(&p,root,src);continue}
        let rel = p.strip_prefix(root).unwrap().to_str().unwrap().replace('\\',"/");
        if rel.contains("__pycache__") || rel.starts_with('.') {continue}
        let ext=p.extension().unwrap_or_default().to_str().unwrap();
        assert!(matches!(ext,"js"|"html"|"css"|"md"|"yaml"|"py"|"sh"|"env"|"whl"|"json"),"unexpected file {rel}");
        let mut file=p.canonicalize().unwrap();
        let more=match rel.as_str(){
            // Every version differs here, so an update always renews the robots and their model process.
            "compose.yaml"=>format!("# LabTwin {}\n",env!("CARGO_PKG_VERSION")),
            // The robot reaches its folder through the file sharing of Docker Desktop. The usual write-ahead log of a database
            // loses rows there. Hermes knows the file sharing of Windows by itself, but not the one of a Mac (fakeowner).
            "policy/config.yaml" if env::var("CARGO_CFG_TARGET_OS").as_deref()==Ok("macos")=>"database:\n  journal_mode: delete\n".into(),
            _=>String::new()
        };
        if !more.is_empty(){
            let text=fs::read_to_string(&file).unwrap();
            file=PathBuf::from(env::var("OUT_DIR").unwrap()).join(p.file_name().unwrap());
            fs::write(&file,format!("{}\n{more}",text.trim_end())).unwrap();
        }
        src.push_str(&format!("({rel:?}, include_bytes!({file:?})),\n"));
    }
}
fn main() {
    let out=PathBuf::from(env::var("OUT_DIR").unwrap());
    // Distribution-only input. Never put it in the web bundle, help, runtime,
    // source package, repository or command line arguments.
    println!("cargo:rustc-check-cfg=cfg(labtwin_team)");
    println!("cargo:rerun-if-env-changed=LABTWIN_TEAM_FILE");
    if let Some(file)=env::var_os("LABTWIN_TEAM_FILE"){
        let file=PathBuf::from(file).canonicalize().expect("Missing team invitation");
        assert!(!file.starts_with(Path::new("..").canonicalize().unwrap()));
        let meta=fs::read_to_string(&file).expect("Cannot load team invitation");
        assert!(meta.len()<=2048 && meta.starts_with(r#"{"format":"LT.TeamInvite.v1","#),
            "Use the team packager to generate a valid invitation");
        println!("cargo:rerun-if-changed={}",file.display());
        println!("cargo:rustc-cfg=labtwin_team");
    }
    // The system that the program is made for, which need not be the one that makes it.
    let windows=env::var("CARGO_CFG_TARGET_OS").as_deref()==Ok("windows");
    if windows{icon::emit(&out.join("icon.res"));}else{
        // The model process of a robot is this program without its app. macOS finds the same words in it.
        println!("cargo:rerun-if-changed=Info.plist");
        let info=out.join("Info.plist");
        fs::write(&info,fs::read_to_string("Info.plist").unwrap().replace("{{VERSION}}",env!("CARGO_PKG_VERSION"))).unwrap();
        println!("cargo:rustc-link-arg=-Wl,-sectcreate,__TEXT,__info_plist,{}",info.display());
        // tools/mac.mjs makes the icon of the app from this drawing.
        println!("cargo:rerun-if-env-changed=LABTWIN_ICON");
        if let Some(file)=env::var_os("LABTWIN_ICON"){icon::png(Path::new(&file));}
    }
    println!("cargo:rerun-if-changed=icon.rs");
    println!("cargo:rerun-if-changed=../assets/image");
    let mut src=String::new();
    for (name,dir) in [("RUNTIME","../assets/runtime"),("WEB","../build/web"),("AUTHOR","../assets/author"),("HELP","../docs"),("SKILLS","../assets/skills"),("GUIDES","../assets/guides")]{
        println!("cargo:rerun-if-changed={dir}");
        src.push_str(&format!("pub static {name}: &[(&str, &[u8])] = &[\n"));
        embed(Path::new(dir),Path::new(dir),&mut src);
        src.push_str("];\n");
    }
    fs::write(out.join("assets.rs"),src).unwrap();
    if windows{
        println!("cargo:rustc-link-arg=/ignore:4099");
        println!("cargo:rustc-link-arg=/debug:none");
    }
}
