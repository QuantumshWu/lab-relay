//! What Linux does in its own way, and what it shares with macOS (unix.rs). LabTwin runs here on a server without a desktop, as a
//! service with an account of its own (docs/linux.md), and its page is opened in a browser elsewhere (page.rs).
pub mod clients;
pub mod docker;
pub mod install;
pub mod prereqs;
pub use crate::unix::*;
use crate::evidence::Choice;
use std::{fs,io::Write,os::unix::fs::{DirBuilderExt,PermissionsExt},path::{Path,PathBuf},process::{Command,Stdio},time::{Duration,SystemTime,UNIX_EPOCH}};

type Res<T>=Result<T,String>;
/// Where the person puts files for LabTwin.
macro_rules! beside{()=>{"服务账户主目录的 LabTwin 里"}}
pub(crate) use beside;
/// The reference for the assistant that sets up a robot, and its way to print a word.
pub const GUIDE:&str="linux.md";
pub const ECHO:&str="bash 用 echo LABRELAY_NATIVE_OK";
/// The shell, the endings of its scripts, and where programs usually are.
pub const SHELL:&str="/bin/bash";
pub const SCRIPTS:&[&str]=&["sh","bash"];
pub const PLACES:&[&str]=&["/usr/local/bin","/usr/bin"];
/// The first bytes of a program of Linux.
pub fn binary(head:&[u8;4])->bool{head==b"\x7fELF"}
pub fn real(_python:&Path)->bool{true}

/// The robot's service runs under this number in its container (compose.yaml), and both read and write the same files.
const ACCOUNT:u32=10000;
/// First of all, before any thread runs.
pub fn prepare(){
    // SAFETY: it only says a number.
    if unsafe{libc::geteuid()}!=ACCOUNT{
        eprintln!("请用编号为 {ACCOUNT} 的服务账户 labtwin 运行 LabTwin，机器人的容器用的也是这个编号。安装方法见 docs/linux.md。");
        std::process::exit(1)
    }
    settle("C.UTF-8");
    if let Some(dir)=data(){
        let _=fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
        let _=fs::set_permissions(&dir,fs::Permissions::from_mode(0o700));
    }
}
/// What LabTwin keeps for itself. `prepare` lets nobody else look into it.
pub fn data()->Option<PathBuf>{Some(home()?.join(".local/share/LabTwin"))}

/// No system here asks a person whether a program may look into a folder.
pub fn ask_early(){}
/// A page opens in the browser of whoever looks at LabTwin. For a folder there is nothing.
pub fn open(target:&str)->bool{crate::page::visit(target)}
pub fn launch(url:&str)->bool{open(url)}
/// What is said about a folder or a page that did not open.
pub fn unopened(path:&str)->String{format!("服务器上没有文件窗口。它在这台服务器的 {path}")}
pub fn alert(text:&str){eprintln!("{text}");}

/// There is no window with a terminal on a server.
pub struct Terminal;
impl Terminal{
    pub fn open(_:Command,_:bool)->Option<Self>{None}
    pub fn running(&mut self)->bool{false}
    pub fn succeeded(self)->bool{false}
}
/// When this computer was started. Nothing that runs is older.
pub fn started()->SystemTime{
    let at=fs::read_to_string("/proc/stat").ok().and_then(|s|s.lines().find_map(|l|l.strip_prefix("btime ")?.trim().parse().ok()));
    UNIX_EPOCH+Duration::from_secs(at.unwrap_or(0))
}
/// A server has no dialog for files.
pub fn choose(what:Choice)->Res<Vec<PathBuf>>{
    Err(match what{
        Choice::Chats=>concat!("服务器上没有文件选择框。请把对话文件放进",beside!(),"的 ChatGPT 文件夹。"),
        Choice::Program=>"服务器上没有文件选择框。请直接填写程序在服务器上的完整路径。",
        Choice::Folder|Choice::Files=>"服务器上没有文件选择框，这里不能添加文件。",
    }.into())
}
/// RSA-3072 with the exponent 65537, PSS and SHA-256, checked by the OpenSSL of the system.
pub fn signed(modulus:&[u8],payload:&[u8],signature:&[u8])->bool{
    if modulus.len()!=384||signature.len()!=384{return false}
    let Ok(dir)=crate::data().map(|d|d.join(format!("signature-{}-{}",std::process::id(),crate::update::stamp())))else{return false};
    let fits=(||{
        fs::create_dir(&dir).ok()?;
        fs::write(dir.join("key.pem"),public_key(modulus)).ok()?;
        fs::write(dir.join("signature"),signature).ok()?;
        let mut child=system("/usr/bin/openssl").env_clear().current_dir(&dir)
            .args(["dgst","-sha256","-sigopt","rsa_padding_mode:pss","-sigopt","rsa_pss_saltlen:32","-verify","key.pem","-signature","signature"])
            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()?;
        let told=child.stdin.take().is_some_and(|mut to|to.write_all(payload).is_ok());
        Some(child.wait().ok()?.success()&&told)
    })();
    let _=fs::remove_dir_all(dir);
    fits==Some(true)
}
/// SubjectPublicKeyInfo of this key: the kind of key, then a sequence of the modulus, which has its first bit set, and the exponent.
fn public_key(modulus:&[u8])->String{
    use base64::{engine::general_purpose::STANDARD,Engine};
    let mut key=vec![0x30,0x82,0x01,0xa2,0x30,0x0d,0x06,0x09,0x2a,0x86,0x48,0x86,0xf7,0x0d,0x01,0x01,0x01,0x05,0x00,0x03,0x82,0x01,0x8f,0x00,
        0x30,0x82,0x01,0x8a,0x02,0x82,0x01,0x81,0x00];
    key.extend_from_slice(modulus);
    key.extend_from_slice(&[0x02,0x03,0x01,0x00,0x01]);
    let text=STANDARD.encode(key);
    let lines=text.as_bytes().chunks(64).map(|l|String::from_utf8_lossy(l)).collect::<Vec<_>>().join("\n");
    format!("-----BEGIN PUBLIC KEY-----\n{lines}\n-----END PUBLIC KEY-----\n")
}
/// A server has no proxy set beside the environment of the service.
pub fn proxy()->Option<String>{None}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn this_computer_was_started_before_now(){
        assert!(started()>UNIX_EPOCH&&started()<SystemTime::now());
    }
}
