//! A new version takes the place of this EXE.
use crate::update::{parts,stamp,write_new,DISK,VERSION};
use std::{env,fs,path::{Path,PathBuf},process::{Command,Stdio},time::Duration};

type Res<T>=Result<T,String>;
/// What a release holds for Windows, and the signed description of it.
pub const PACKAGE:&str="LabTwin.exe";
pub const FEED:&str="labrelay.json";
pub fn genuine(bytes:&[u8])->bool{bytes.starts_with(b"MZ")}

fn moved(from:&Path,to:&Path)->bool{
    // A virus scanner may hold a new file for a moment.
    (0..20).any(|n|{if n>0{std::thread::sleep(Duration::from_millis(150))} fs::rename(from,to).is_ok()})
}
fn retired(exe:&Path)->PathBuf{exe.with_extension("replaced")}
/// A file name that carries the version, as LabTwin-1.7.0.exe does, follows the program in it.
fn successor(exe:&Path,version:&str)->PathBuf{
    let numbered=exe.file_name().is_some_and(|n|n.eq_ignore_ascii_case(format!("LabTwin-{VERSION}.exe")));
    if numbered{exe.with_file_name(format!("LabTwin-{version}.exe"))}else{exe.to_path_buf()}
}
/// The name of the file after the update, if it changes.
pub fn renamed(version:&str)->Option<String>{
    let exe=env::current_exe().ok()?;
    let next=successor(&exe,version);
    if next==exe{None}else{Some(next.file_name()?.to_str()?.to_owned())}
}
/// A running EXE cannot be overwritten, but it can be renamed. The next start removes the retired file.
fn swap(exe:&Path,next:&Path,bytes:&[u8])->Res<()>{
    let (fresh,old)=(exe.with_extension(format!("{}.part",stamp())),retired(exe));
    if write_new(&fresh,bytes).is_ok() && moved(exe,&old){
        if moved(&fresh,next){return Ok(())}
        moved(&old,exe);
    }
    let _=fs::remove_file(fresh);
    Err(DISK.into())
}
/// Puts the new program in the place of this one. The result is what `restart` starts.
pub fn replace(bytes:&[u8],version:&str)->Res<PathBuf>{
    let exe=env::current_exe().map_err(|_|DISK)?;
    let next=successor(&exe,version);
    swap(&exe,&next,bytes).map(|_|next)
}
/// Without the right to do so, the person gets it in a folder of its own.
pub fn keep(dir:&Path,version:&str,bytes:&[u8])->Res<PathBuf>{
    let tmp=dir.join("LabTwin.part");
    let path=dir.join(format!("LabTwin-{version}.exe"));
    write_new(&tmp,bytes)?;
    fs::rename(tmp,&path).map_err(|_|DISK)?;
    Ok(path)
}
fn leftovers(exe:&Path)->Vec<PathBuf>{
    let own=retired(exe);
    let numbered=|n:&str|n.strip_prefix("LabTwin-").and_then(|n|n.strip_suffix(".replaced")).is_some_and(|v|parts(v).is_ok());
    exe.parent().and_then(|dir|fs::read_dir(dir).ok()).into_iter().flatten().flatten().map(|e|e.path())
        .filter(|p|*p==own || p.file_name().and_then(|n|n.to_str()).is_some_and(numbered)).collect()
}
/// Remove the retired file. Right after an update this also waits until the old window is closed.
pub fn clean(updated:bool){
    let Ok(exe)=env::current_exe() else{return};
    for n in 0..if updated{60}else{1}{
        if n>0{std::thread::sleep(Duration::from_millis(200))}
        if leftovers(&exe).iter().filter(|old|fs::remove_file(old).is_err()).count()==0{break}
    }
}
pub fn restart(exe:&Path)->bool{
    let mut next=Command::new(exe);
    if let Some(dir)=exe.parent(){next.current_dir(dir);}
    // Up to 1.7.7 it was "--updated", after a question that named neither the stopped robots nor what is running.
    next.arg("--updated-all").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn program_is_replaced_whole_or_not_at_all(){
        let dir=env::temp_dir().join(format!("lr-swap-{}-{}",std::process::id(),stamp()));
        fs::create_dir(&dir).unwrap();
        let exe=dir.join("LabTwin.exe");
        let files=||fs::read_dir(&dir).unwrap().map(|e|e.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();
        assert!(swap(&exe,&exe,b"new").is_err());
        assert!(files().is_empty());
        // Windows runs this copy while it is replaced, twice.
        fs::copy(PathBuf::from(env::var_os("SystemRoot").unwrap()).join("System32/ping.exe"),&exe).unwrap();
        let mut running=crate::os::quiet(Command::new(&exe).args(["-n","30","127.0.0.1"]).stdout(Stdio::null())).spawn().unwrap();
        swap(&exe,&exe,b"second").unwrap();
        assert_eq!(fs::read(&exe).unwrap(),b"second");
        assert!(running.try_wait().unwrap().is_none());
        // The retired file is still in use, so the next replacement must leave the program as it is.
        assert!(swap(&exe,&exe,b"third").is_err());
        assert_eq!(fs::read(&exe).unwrap(),b"second");
        running.kill().unwrap();running.wait().unwrap();
        assert!(moved(&retired(&exe),&dir.join("gone")));
        swap(&exe,&exe,b"third").unwrap();
        assert_eq!(fs::read(&exe).unwrap(),b"third");
        assert_eq!(fs::read(retired(&exe)).unwrap(),b"second");
        assert_eq!(files().len(),3);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_version_in_the_file_name_follows_the_program(){
        let dir=env::temp_dir().join(format!("lr-name-{}-{}",std::process::id(),stamp()));
        fs::create_dir(&dir).unwrap();
        for name in ["LabTwin.exe","LabTwin-9.9.9.exe","My LabTwin.exe"]{assert_eq!(successor(&dir.join(name),"9.9.10"),dir.join(name));}
        let exe=dir.join(format!("LabTwin-{VERSION}.exe"));
        let next=successor(&exe,"9.9.10");
        assert_eq!(next,dir.join("LabTwin-9.9.10.exe"));
        fs::write(&exe,b"first").unwrap();
        swap(&exe,&next,b"second").unwrap();
        assert!(!exe.exists());
        assert_eq!(fs::read(&next).unwrap(),b"second");
        // The new program finds the file of the old one, and nothing else.
        for name in ["LabTwin-notes.replaced","other.replaced","LabTwin-1.0.0.exe"]{fs::write(dir.join(name),b"keep").unwrap();}
        assert_eq!(leftovers(&next),[retired(&exe)]);
        fs::remove_dir_all(dir).unwrap();
    }
}
