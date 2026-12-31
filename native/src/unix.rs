//! What macOS and Linux do in the same way. macos/mod.rs and linux/mod.rs hand it on with what each of them does in its own.
pub mod clients;
pub mod docker;
use crate::os::{binary,real,SCRIPTS,SHELL};
use std::{env,fs,io::{self,Read,Write},os::unix::{fs::PermissionsExt,process::CommandExt},path::{Path,PathBuf},process::{Child,Command,Stdio}};

type Res<T>=Result<T,String>;
/// Nothing at all, and a text as it is, for the commands in the reference of the assistant.
pub const NOTHING:&str="''";
pub fn quoted(text:&str)->String{format!("'{}'",text.replace('\'',r"'\''"))}

/// What a program expects of a terminal, where nobody has set it. Without `LANG` pbcopy and others take Chinese for Latin letters.
pub fn settle(lang:&str){
    // SAFETY: no thread runs yet.
    let set=|k:&str,v:&std::ffi::OsStr|unsafe{env::set_var(k,v)};
    if ["LC_ALL","LC_CTYPE","LANG"].iter().all(|name|env::var_os(name).is_none()){set("LANG",lang.as_ref())}
    // Here the names of variables know capitals, and proxies are often set without.
    for name in ["HTTPS_PROXY","HTTP_PROXY","ALL_PROXY","NO_PROXY"]{
        if env::var_os(name).is_none()&&let Some(v)=env::var_os(name.to_lowercase()){set(name,&v)}
    }
}

pub fn home()->Option<PathBuf>{env::var_os("HOME").map(PathBuf::from).filter(|p|p.is_absolute())}
/// The folder with the person's own files, such as Knowledge. A program must not have files beside it here.
/// Every account of this computer may look into the home folder itself, and this one holds what the person knows.
pub fn own()->Option<PathBuf>{
    let dir=home()?.join("LabTwin");
    if fs::metadata(&dir).is_ok_and(|m|m.permissions().mode()&0o077!=0){let _=fs::set_permissions(&dir,fs::Permissions::from_mode(0o700));}
    Some(dir)
}
/// Without the link that leads there.
pub fn temp()->PathBuf{let p=env::temp_dir();p.canonicalize().unwrap_or(p)}
/// A place on this computer.
pub fn plain(path:&Path)->bool{path.is_absolute()}
pub fn link(meta:&fs::Metadata)->bool{meta.is_symlink()}

/// A program of the system itself.
pub fn system(exe:&str)->Command{
    let mut cmd=Command::new(exe);
    quiet(&mut cmd);
    cmd
}

/// The system lets go of the file, but then macOS cannot tell any more whose program it is that asks for a folder.
pub fn in_use(exe:&Path)->bool{system("/usr/bin/pgrep").arg("-f").arg(exe).output().is_ok_and(|o|o.status.success())}
/// A new file that is a program.
pub fn runnable(file:&fs::File)->io::Result<()>{file.set_permissions(fs::Permissions::from_mode(0o755))}
/// For every program that is started from here. In a group of its own it can be ended with what belongs to it,
/// and it is not ended with the window.
pub fn quiet(cmd:&mut Command)->&mut Command{cmd.process_group(0)}
/// For the model process of a robot, which outlives the window.
pub fn apart(cmd:&mut Command)->&mut Command{quiet(cmd)}
/// Defines `tree`: a process ($1), everything below it, and the groups that these have made.
macro_rules! tree{()=>{r#"tree() { /bin/ps -axo pid=,ppid=,pgid=,stat= | /usr/bin/awk -v root="$1" '$4!~/^Z/{p[NR]=$1;q[NR]=$2;g[NR]=$3} END{f[root]=1;do{n=0;for(i in p)if(!(p[i] in f)&&((q[i] in f)||(g[i] in f))){f[p[i]]=1;n=1}}while(n);for(i in p)if(p[i] in f)print p[i]}'; }
"#}}
/// Ends all of it. A second look finds what was just starting.
const END:&str=concat!(tree!(),r#"[ "$1" -gt 1 ] && for n in 1 2 3; do
pids=$(tree "$1")
[ -n "$pids" ] || break
kill -9 $pids 2>/dev/null
done"#);
/// A process with everything it has started. What it leaves behind lives on: closing this ends nothing.
pub struct Tree(u32);
impl Tree{
    /// `quiet` has given it a group of its own.
    pub fn of(child:&Child)->Option<Self>{Some(Self(child.id()))}
    pub fn end(&self){
        let _=system("/bin/sh").args(["-c",END,"sh",&self.0.to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}
/// The same, but it ends with this value, and with this process whatever happens to it: a shell waits for a word, and
/// if the pipe closes without one, it ends the tree.
pub struct Group{tree:Tree,guard:Child}
impl Group{
    pub fn of(child:&Child)->Option<Self>{
        let tree=Tree::of(child)?;
        let guard=system("/bin/sh").args(["-c",&format!("read word && exit 0\n{END}"),"sh",&tree.0.to_string()])
            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()?;
        Some(Self{tree,guard})
    }
    /// What still runs of it goes on alone.
    pub fn leave(self){std::mem::ManuallyDrop::new(self).release();}
    fn release(&mut self){
        if let Some(mut word)=self.guard.stdin.take(){let _=word.write_all(b"done\n");}
        let _=self.guard.wait();
    }
}
impl Drop for Group{
    fn drop(&mut self){
        self.tree.end();
        self.release();
    }
}

/// It reads the whole script from its input before it begins, and ends with the exit code of the script.
pub fn shell()->Command{
    let mut cmd=system(SHELL);
    cmd.args(["-c",r#"eval "$(cat)""#]);
    cmd
}
/// What a program wrote.
pub fn words(bytes:&[u8])->String{String::from_utf8_lossy(bytes).into_owned()}
pub fn executable(path:&Path)->bool{fs::metadata(path).is_ok_and(|m|m.is_file()&&m.permissions().mode()&0o111!=0)}
/// It runs by itself: a program of this system, or a script that names what runs it. The mode alone says little, a disk that was
/// written on Windows gives it to every file.
fn by_itself(path:&Path)->bool{
    let mut head=[0;4];
    executable(path)&&fs::File::open(path).and_then(|mut f|f.read_exact(&mut head)).is_ok()&&(head.starts_with(b"#!")||
        binary(&head))
}
/// Which program runs a file that cannot run by itself.
fn interpreter(path:&Path)->Option<&'static str>{
    match path.extension()?.to_str()?{"py"=>Some("python"),end if SCRIPTS.contains(&end)=>Some(SHELL),_=>None}
}
/// A program by its name or its place, as a terminal finds it.
pub fn command(name:&str)->Command{Command::new(name)}
/// What counts as a program in the robot's folder of prepared programs.
pub fn is_program(path:&Path)->bool{by_itself(path)||interpreter(path).is_some()}
pub fn program(path:&Path)->Res<Command>{
    Ok(match interpreter(path).filter(|_|!by_itself(path)){
        Some("python")=>{let mut c=python()?;c.args(["-B","-X","utf8"]).arg(path);c}
        Some(shell)=>{let mut c=system(shell);c.arg(path);c}
        None=>Command::new(path)
    })
}
/// The first one in PATH.
fn python()->Res<Command>{
    let all:Vec<_>=env::split_paths(&env::var_os("PATH").unwrap_or_default()).filter(|dir|dir.is_absolute()).collect();
    ["python3","python"].iter().flat_map(|name|all.iter().map(move|dir|dir.join(name)))
        .find(|p|executable(p)&&real(p)).map(Command::new)
        .ok_or_else(||"未找到本机 Python，请安装后重试。".into())
}

/// The name of this computer's time zone now, such as Asia/Shanghai.
pub fn zone()->Option<String>{
    let place=fs::read_link("/etc/localtime").ok()?;
    Some(place.to_str()?.split_once("zoneinfo/")?.1.to_owned())
}
pub fn local_time()->String{
    // SAFETY: both values live through the call.
    let t=unsafe{let now=libc::time(std::ptr::null_mut());let mut t=std::mem::zeroed();libc::localtime_r(&now,&mut t);t};
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}",t.tm_year+1900,t.tm_mon+1,t.tm_mday,t.tm_hour,t.tm_min,t.tm_sec)
}

/// A program that writes the conversations of a ChatGPT export, one JSON text after the other.
pub fn unpack_chats(path:&Path)->Option<Command>{
    let list=system("/usr/bin/unzip").arg("-Z1").arg(path).stdin(Stdio::null()).output().ok()?;
    let names:Vec<_>=String::from_utf8_lossy(&list.stdout).lines().filter(|n|chats(n)).map(|n|{
        // unzip reads a name as a pattern.
        n.chars().flat_map(|c|"\\[]*?".contains(c).then_some('\\').into_iter().chain([c])).collect::<String>()
    }).collect();
    if names.is_empty()||names.len()>4096{return None}
    let mut cmd=system("/usr/bin/unzip");
    cmd.arg("-p").arg(path).args(names);
    Some(cmd)
}
/// conversations.json, or one of its numbered parts, in any folder of the archive.
fn chats(name:&str)->bool{
    let name=name.rsplit('/').next().unwrap_or("").to_lowercase();
    name.strip_prefix("conversations").and_then(|n|n.strip_suffix(".json")).is_some_and(|n|{
        let digits=n.strip_prefix(['-','_']).unwrap_or(n);
        digits.bytes().all(|b|b.is_ascii_digit())&&(n.is_empty()||!digits.is_empty())
    })
}

pub fn random()->Option<[u8;32]>{
    let mut out=[0u8;32];
    fs::File::open("/dev/urandom").and_then(|mut f|f.read_exact(&mut out)).ok().map(|_|out)
}
/// HMAC-SHA256.
pub fn hmac(key:&[u8;32],data:&[u8])->Option<[u8;32]>{
    use sha2::{Digest,Sha256};
    let block=|fill:u8|{let mut b=[fill;64];for (b,k) in b.iter_mut().zip(key){*b^=k}b};
    let inner=Sha256::new().chain_update(block(0x36)).chain_update(data).finalize();
    Some(Sha256::new().chain_update(block(0x5c)).chain_update(inner).finalize().into())
}
/// Kept as it is: nobody but this user can look into the folder of LabTwin (os::data).
pub fn protect(bytes:&[u8],_seal:bool)->Option<Vec<u8>>{Some(bytes.to_vec())}
/// The curl of the system with nothing but what it needs to start.
pub fn curl()->Option<Command>{
    let mut command=system("/usr/bin/curl");
    command.env_clear().current_dir("/");
    Some(command)
}

/// For tests: a program that cannot start, one that fails, one that says something else, one that runs until it is ended,
/// and PowerShell with a script.
/// macOS does not run copies of its own programs.
#[cfg(test)] pub fn odd(kind:usize,at:&Path){
    fs::write(at,["#!/no/such/shell\n","#!/bin/sh\nexit 2\n","#!/bin/sh\necho other\n","#!/bin/sh\nwhile :; do sleep 1; done\n"][kind]).unwrap();
    fs::set_permissions(at,fs::Permissions::from_mode(0o755)).unwrap();
}
/// A folder that is only a link to another one.
#[cfg(test)] pub fn linked(link:&Path,to:&Path){std::os::unix::fs::symlink(to,link).unwrap();}
#[cfg(test)] pub fn scripted(file:&Path)->Command{let mut cmd=Command::new("pwsh");cmd.args(["-NoLogo","-NoProfile","-File"]).arg(file);cmd}

#[cfg(test)]
mod tests{
    use super::*;
    use std::{thread,time::Duration};
    #[test] fn a_group_ends_with_what_its_programs_have_started(){
        // The inner one makes a group of its own, as Codex and Claude Code do for a command.
        let dir=temp().join(format!("labtwin-tree-{}",std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mark=dir.join("steps");
        let steps=||fs::read_to_string(&mark).map_or(0,|s|s.lines().count());
        let inner=format!("while :; do echo x >> {}; sleep 0.1; done",quoted(mark.to_str().unwrap()));
        let begin=||quiet(Command::new(SHELL).args(["-c",&format!("set -m; ( {inner} ) & wait")])).spawn().unwrap();
        for (n,by_guard) in [(0,false),(1,true)]{
            let wait=||while steps()<=n*5+3{thread::sleep(Duration::from_millis(50));};
            if by_guard{
                // What happens if this process is gone: the pipe closes without a word.
                let mut child=begin();
                let mut group=Group::of(&child).unwrap();
                wait();
                drop(group.guard.stdin.take());let _=group.guard.wait();
                let _=child.wait();
            }else{
                let held=crate::jobs::Held::of(begin()).unwrap();
                wait();
                drop(held);
            }
            let now=steps();
            thread::sleep(Duration::from_millis(500));
            assert_eq!(steps(),now,"{by_guard}");
        }
        // One that is left alone lives on.
        let mut child=quiet(Command::new(SHELL).args(["-c","nohup sleep 20 >/dev/null 2>&1 & echo $!"]).stdout(Stdio::piped())).spawn().unwrap();
        let group=Group::of(&child).unwrap();
        let mut said=String::new();child.stdout.take().unwrap().read_to_string(&mut said).unwrap();child.wait().unwrap();
        group.leave();
        let id:i32=said.trim().parse().unwrap();
        assert_eq!(unsafe{libc::kill(id,0)},0);
        unsafe{libc::kill(id,libc::SIGKILL);}
        fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn prepared_programs_run_with_what_they_need(){
        let dir=temp().join(format!("labtwin-programs-{}",std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let place=|name:&str,text:&str,run:bool|{
            let p=dir.join(name);fs::write(&p,text).unwrap();
            fs::set_permissions(&p,fs::Permissions::from_mode(if run{0o755}else{0o644})).unwrap();p
        };
        let first=|p:&Path|program(p).unwrap().get_program().to_string_lossy().into_owned();
        let own=place("own.sh","#!/bin/bash\n",true);
        assert_eq!(first(&own),own.to_str().unwrap());
        assert_eq!(first(&place("bare.sh","#!/bin/bash\n",false)),SHELL);
        assert_eq!(first(&place("plain.sh","echo 1\n",true)),SHELL);
        assert!(is_program(&place("tool","#!/bin/sh\n",true))&&is_program(&place("a.py","",false))&&is_program(Path::new(SHELL)));
        assert!(!is_program(&place("notes.txt","read me\n",true))&&!is_program(&place("tool2","#!/bin/sh\n",false)));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn a_chat_export_is_known_by_its_name(){
        for (name,yes) in [("conversations.json",true),("a/conversations-001.json",true),("conversations_2.json",true),("conversations-.json",false),("shared_conversations.json",false),("conversations.json.bak",false)]{
            assert_eq!(chats(name),yes,"{name}");
        }
    }
    #[test] fn a_message_code_is_the_standard_one(){
        // RFC 4231, test case 1, with its key filled up to 32 bytes as HMAC does it.
        let mut key=[0;32];key[..20].fill(0x0b);
        let code:String=hmac(&key,b"Hi There").unwrap().iter().map(|b|format!("{b:02x}")).collect();
        assert_eq!(code,"b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
        assert_ne!(random(),random());
    }
}
