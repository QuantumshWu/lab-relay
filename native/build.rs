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
        assert!(matches!(ext,"js"|"html"|"css"|"md"|"yaml"|"py"|"env"),"unexpected file {rel}");
        src.push_str(&format!("({rel:?}, include_bytes!({:?})),\n",p.canonicalize().unwrap()));
    }
}
fn main() {
    let out=PathBuf::from(env::var("OUT_DIR").unwrap());
    icon::emit(&out.join("icon.res"));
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
    println!("cargo:rustc-link-arg=/ignore:4099");
    println!("cargo:rustc-link-arg=/debug:none");
}
