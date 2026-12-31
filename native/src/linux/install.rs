//! A new version takes the place of this program, and systemd starts it (labtwin.service).
use crate::update::{stamp,write_new,DISK};
use std::{env,fs,path::{Path,PathBuf},thread,time::Duration};

type Res<T>=Result<T,String>;
/// What a release holds for Linux, and the signed description of it.
pub const PACKAGE:&str="LabTwin-linux-x64.tar.gz";
pub const FEED:&str="labrelay-linux.json";
pub fn genuine(bytes:&[u8])->bool{bytes.starts_with(&[0x1f,0x8b])}

/// The program keeps its name.
pub fn renamed(_:&str)->Option<String>{None}
/// Puts the new program in the place of this one, which goes on running until `restart`. Whoever has asked for this version has also
/// asked for it in all robots, which the page does when it opens again.
pub fn replace(bytes:&[u8],version:&str)->Res<PathBuf>{
    let program=env::current_exe().map_err(|_|DISK)?;
    swap(&program,bytes)?;
    let _=crate::data().map(|dir|fs::write(dir.join("updating"),version));
    Ok(program)
}
fn swap(program:&Path,bytes:&[u8])->Res<()>{
    // Beside the program, so that a rename is all it takes.
    let dir=program.with_file_name(format!(".LabTwin-{}",stamp()));
    fs::create_dir(&dir).map_err(|_|DISK)?;
    let done=(||{
        let file=dir.join("new.tar.gz");
        write_new(&file,bytes)?;
        let unpacked=super::system("/usr/bin/tar").args(["--extract","--gzip","--no-same-owner","--file"]).arg(&file).arg("--directory").arg(&dir).arg("LabTwin")
            .status().is_ok_and(|s|s.success());
        let next=dir.join("LabTwin");
        if !unpacked||!super::executable(&next)||fs::symlink_metadata(&next).is_ok_and(|m|m.is_symlink()){return Err(DISK.to_owned())}
        fs::rename(&next,program).map_err(|_|DISK.to_owned())
    })();
    let _=fs::remove_dir_all(dir);
    done
}
/// Without the right to do so, the person gets it in a folder of its own.
pub fn keep(dir:&Path,version:&str,bytes:&[u8])->Res<PathBuf>{
    let path=dir.join(format!("LabTwin-{version}.tar.gz"));
    write_new(&path,bytes)?;
    Ok(path)
}
/// `swap` leaves nothing behind.
pub fn clean(_:bool){}
/// The service ends as soon as the page has its answer. systemd starts it anew, and the processes of the robots go on meanwhile.
pub fn restart(_:&Path)->bool{
    thread::spawn(||{thread::sleep(Duration::from_millis(1500));std::process::exit(0)});
    true
}

#[cfg(test)]
#[test]
fn the_program_is_replaced_whole_or_not_at_all(){
    let dir=super::temp().join(format!("lr-swap-{}-{}",std::process::id(),stamp()));
    fs::create_dir_all(dir.join("next")).unwrap();
    let program=dir.join("LabTwin");
    super::odd(1,&program);super::odd(2,&dir.join("next/LabTwin"));
    let (old,new)=(fs::read(&program).unwrap(),fs::read(dir.join("next/LabTwin")).unwrap());
    let file=dir.join("next.tar.gz");
    assert!(super::system("/usr/bin/tar").arg("-czf").arg(&file).arg("-C").arg(dir.join("next")).arg("LabTwin").status().unwrap().success());
    assert!(swap(&program,b"\x1f\x8b no archive").is_err());
    assert_eq!(fs::read(&program).unwrap(),old);
    let bytes=fs::read(&file).unwrap();
    assert!(genuine(&bytes));
    swap(&program,&bytes).unwrap();
    assert_eq!(fs::read(&program).unwrap(),new);
    assert_eq!(fs::read_dir(&dir).unwrap().count(),3);
    fs::remove_dir_all(dir).unwrap();
}
