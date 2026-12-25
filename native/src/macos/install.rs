//! A new version takes the place of this app.
use crate::update::{stamp,write_new,DISK};
use std::{env,fs,path::{Path,PathBuf}};

type Res<T>=Result<T,String>;
/// What a release holds for a Mac, and the signed description of it.
pub const PACKAGE:&str="LabTwin-macos.zip";
pub const FEED:&str="labrelay-macos.json";
pub fn genuine(bytes:&[u8])->bool{bytes.starts_with(b"PK")}

/// LabTwin.app, whatever its name and place are.
fn app()->Option<PathBuf>{
    let here=bundle(&env::current_exe().ok()?.canonicalize().ok()?)?;
    // macOS runs a downloaded app that was not moved yet from a copy that nobody can write to. The person's own is meant.
    let said=super::system("/usr/bin/security").arg("translocate-original-path").arg(&here).output().ok()
        .filter(|o|o.status.success()).map(|o|String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    Some(said.lines().map(|line|PathBuf::from(line.trim())).find(|p|p.is_absolute()&&p.join("Contents/MacOS").is_dir()).unwrap_or(here))
}
fn bundle(exe:&Path)->Option<PathBuf>{
    exe.ancestors().nth(3).filter(|p|p.extension().is_some_and(|e|e=="app")).map(Path::to_owned)
}
/// The app keeps its name.
pub fn renamed(_:&str)->Option<String>{None}
/// Puts the new app in the place of this one, which goes on running until its window closes. The result is what `restart` starts.
pub fn replace(bytes:&[u8],_:&str)->Res<PathBuf>{
    let app=app().ok_or(DISK)?;
    swap(&app,bytes).map(|_|app)
}
fn swap(app:&Path,bytes:&[u8])->Res<()>{
    // Beside the app, so that a rename is all it takes.
    let dir=app.with_file_name(format!(".LabTwin-{}",stamp()));
    fs::create_dir(&dir).map_err(|_|DISK)?;
    let done=(||{
        let (zip,old)=(dir.join("new.zip"),dir.join("old.app"));
        write_new(&zip,bytes)?;
        let unpacked=super::system("/usr/bin/ditto").args(["-x","-k"]).arg(&zip).arg(dir.join("new")).status().is_ok_and(|s|s.success());
        let next=dir.join("new/LabTwin.app");
        if !unpacked||!next.join("Contents/MacOS/LabTwin").is_file(){return Err(DISK.to_owned())}
        fs::rename(app,&old).map_err(|_|DISK)?;
        fs::rename(&next,app).map_err(|_|{let _=fs::rename(&old,app);DISK.to_owned()})
    })();
    let _=fs::remove_dir_all(dir);
    done
}
/// Without the right to do so, the person gets it in a folder of its own.
pub fn keep(dir:&Path,version:&str,bytes:&[u8])->Res<PathBuf>{
    let tmp=dir.join("LabTwin.part");
    let path=dir.join(format!("LabTwin-{version}.zip"));
    write_new(&tmp,bytes)?;
    fs::rename(tmp,&path).map_err(|_|DISK)?;
    Ok(path)
}
/// `swap` leaves nothing behind.
pub fn clean(_:bool){}
pub fn restart(app:&Path)->bool{
    super::system("/usr/bin/open").arg("-n").arg(app).args(["--args","--updated-all"]).status().is_ok_and(|s|s.success())
}

#[cfg(test)]
#[test]
fn the_app_is_replaced_whole_or_not_at_all(){
    let dir=super::temp().join(format!("lr-swap-{}-{}",std::process::id(),stamp()));
    let make=|at:&Path,text:&str|{
        fs::create_dir_all(at.join("Contents/MacOS")).unwrap();
        fs::write(at.join("Contents/MacOS/LabTwin"),text).unwrap();
    };
    let app=dir.join("Lab Twin 实验室.app");
    make(&app,"first");
    make(&dir.join("next/LabTwin.app"),"second");
    let zip=dir.join("next.zip");
    assert!(super::system("/usr/bin/ditto").args(["-c","-k","--keepParent"]).arg(dir.join("next/LabTwin.app")).arg(&zip).status().unwrap().success());
    let exe=app.join("Contents/MacOS/LabTwin");
    assert_eq!(bundle(&exe),Some(app.clone()));
    assert!(bundle(Path::new("/usr/local/bin/LabTwin")).is_none());
    assert!(swap(&app,b"PK no archive").is_err());
    assert_eq!(fs::read_to_string(&exe).unwrap(),"first");
    let bytes=fs::read(&zip).unwrap();
    assert!(genuine(&bytes));
    swap(&app,&bytes).unwrap();
    assert_eq!(fs::read_to_string(&exe).unwrap(),"second");
    assert_eq!(fs::read_dir(&dir).unwrap().count(),3);
    fs::remove_dir_all(dir).unwrap();
}
