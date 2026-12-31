//! What macOS does in its own way, and what it shares with Linux (unix.rs). windows/mod.rs offers the same names, and nothing else asks which system it is.
pub mod clients;
pub mod docker;
pub mod frame;
pub mod install;
pub mod prereqs;
pub use crate::unix::*;
use crate::evidence::Choice;
use std::{env,ffi::{OsStr,OsString},fs,io::{self,Read,Write},os::unix::ffi::{OsStrExt,OsStringExt},
    net::{Ipv6Addr,SocketAddrV6,UdpSocket},path::{Path,PathBuf},process::{Command,Stdio},thread,time::{Duration,Instant,SystemTime,UNIX_EPOCH}};

type Res<T>=Result<T,String>;
/// Where the person puts files for LabTwin.
macro_rules! beside{()=>{"个人文件夹的 LabTwin 里"}}
pub(crate) use beside;
/// The reference for the assistant that sets up a robot, and its way to print a word.
pub const GUIDE:&str="macos.md";
pub const ECHO:&str="zsh 用 echo LABRELAY_NATIVE_OK";
/// The shell, the endings of its scripts, and where programs usually are.
pub const SHELL:&str="/bin/zsh";
pub const SCRIPTS:&[&str]=&["sh","zsh","command"];
pub const PLACES:&[&str]=&["/opt/homebrew/bin","/usr/local/bin"];
/// The first bytes of a program of macOS.
pub fn binary(head:&[u8;4])->bool{matches!(head,[0xcf|0xce,0xfa,0xed,0xfe]|[0xca,0xfe,0xba,0xbe|0xbf])}
/// /usr/bin/python3 is only a door to the developer tools of Apple and asks to install them if they are missing.
pub fn real(python:&Path)->bool{
    !python.starts_with("/usr/bin")||["/Library/Developer/CommandLineTools","/Applications/Xcode.app"].iter().any(|p|Path::new(p).exists())
}
/// Where the page of the window comes from, and why there may be none.
pub const PAGE:&str="labrelay://localhost/";
pub const NO_PAGE:&str="无法载入窗口内容。请更新 macOS 后重试。";

/// Set for every program that is started from here on.
const KNOWN:&str="LABTWIN_ENVIRONMENT";
/// First of all, before any thread runs. The Finder starts a program with next to nothing. What a terminal would have,
/// such as PATH, a proxy or the settings of Codex and Claude Code, comes from the login shell of the person.
pub fn prepare(){
    if env::args().nth(1).as_deref()==Some("--environment"){
        let mut out=KNOWN.as_bytes().to_vec();
        for (k,v) in env::vars_os(){out.extend([k.as_bytes(),b"=",v.as_bytes(),b"\0"].concat())}
        let _=io::stdout().write_all(&[&out,KNOWN.as_bytes()].concat());
        std::process::exit(0)
    }
    // SAFETY: no thread runs yet.
    let set=|k:&OsStr,v:&OsStr|unsafe{env::set_var(k,v)};
    if alone()&&let Some(all)=login_environment(){
        for (k,v) in all{
            if !["_","PWD","OLDPWD","SHLVL","TERM"].iter().any(|own|k==*own)&&!k.as_bytes().starts_with(b"XPC_"){set(&k,&v)}
        }
        set(KNOWN.as_ref(),"1".as_ref());
    }
    settle("en_US.UTF-8");
}
/// Neither a terminal nor a login shell has told anything.
fn alone()->bool{env::var_os("TERM").is_none()&&env::var_os(KNOWN).is_none()}
fn login_environment()->Option<Vec<(OsString,OsString)>>{
    let shell=env::var_os("SHELL").map(PathBuf::from).filter(|p|p.is_absolute()).unwrap_or_else(||"/bin/zsh".into());
    let own=quoted(env::current_exe().ok()?.to_str()?);
    // csh takes -l only alone.
    let flags=if shell.ends_with("tcsh")||shell.ends_with("csh"){"-ic"}else{"-ilc"};
    let mut child=quiet(Command::new(shell).args([flags,&format!("{own} --environment")]))
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let tree=Tree::of(&child)?;
    let mut out=child.stdout.take()?;
    let said=thread::spawn(move||{
        let (mut all,mut buf)=(Vec::new(),[0;8192]);
        let mark=KNOWN.as_bytes();
        // What the shell itself says stands before the first mark, and something it has started can keep the pipe open.
        while let Ok(n)=out.read(&mut buf)&&n>0{
            all.extend_from_slice(&buf[..n]);
            if all.len()>8<<20||all.windows(mark.len()).filter(|w|*w==mark).count()>1&&all.ends_with(mark){break}
        }
        all
    });
    let begin=Instant::now();
    while !said.is_finished()&&begin.elapsed()<Duration::from_secs(8){thread::sleep(Duration::from_millis(15));}
    if !said.is_finished(){tree.end();}
    let _=child.kill();let _=child.wait();
    variables(&if said.is_finished(){said.join().ok()?}else{return None})
}
/// "MARKa=1\0b=2\0MARK", with anything before it.
fn variables(all:&[u8])->Option<Vec<(OsString,OsString)>>{
    let mark=KNOWN.as_bytes();
    let from=all.windows(mark.len()).position(|w|w==mark)?+mark.len();
    let list=all[from..].strip_suffix(mark)?;
    Some(list.split(|b|*b==0).filter_map(|row|{
        let at=row.iter().position(|b|*b==b'=').filter(|n|*n>0)?;
        Some((OsString::from_vec(row[..at].to_vec()),OsString::from_vec(row[at+1..].to_vec())))
    }).collect())
}

/// Only a program of Windows has a terminal to leave.
pub fn leave_terminal(){}
/// What LabTwin keeps for itself. Nobody else on this Mac can look into Library.
pub fn data()->Option<PathBuf>{Some(home()?.join("Library/Application Support/LabTwin"))}

/// macOS asks the person at this Mac once whether LabTwin may look into these folders and speak to the local network. That is
/// to happen while somebody sits here: later a script would wait for the answer, or be refused at once.
pub fn ask_early(){
    thread::spawn(||{
        for name in ["Desktop","Documents","Downloads"]{let _=home().map(|dir|fs::read_dir(dir.join(name)).map(|mut all|all.next().is_some()));}
        // The way Apple recommends (TN3179), on every network of this Mac. Nobody has the address, and to connect sends nothing.
        for net in 1..64{
            let _=UdpSocket::bind("[::]:0").and_then(|s|s.connect(SocketAddrV6::new(Ipv6Addr::new(0xfe80,0,0,0,0x4c61,0x6254,0x7769,0x6e),9,0,net)));
        }
    });
}

/// A folder, a file or a page, with the program that belongs to it.
pub fn open(target:&str)->bool{system("/usr/bin/open").arg(target).status().is_ok_and(|s|s.success())}
pub fn launch(url:&str)->bool{open(url)}
/// What is said about a folder or a page that did not open.
pub fn unopened(_:&str)->String{"没有打开。请自行打开对应的文件夹或网页。".into()}
pub fn alert(text:&str){
    let _=system("/usr/bin/osascript").args(["-e","on run a","-e","display alert \"LabTwin\" message (item 1 of a) as critical","-e","end run",text]).status();
}

/// A window with a terminal, for what only a person can answer. The program Terminal runs a small file and tells through
/// others whether it still does.
pub struct Terminal{file:PathBuf,since:Instant}
impl Terminal{
    /// With `stay` the window waits after a failure, so that the reason can be read.
    pub fn open(cmd:Command,stay:bool)->Option<Self>{
        let dir=data()?.join("terminal");
        fs::create_dir_all(&dir).ok()?;
        for old in fs::read_dir(&dir).ok()?.flatten(){
            if old.metadata().and_then(|m|m.modified()).is_ok_and(|t|t.elapsed().is_ok_and(|age|age.as_secs()>86400)){let _=fs::remove_file(old.path());}
        }
        let file=dir.join(format!("LabTwin-{}.command",SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()));
        let mut out=fs::File::create_new(&file).ok()?;
        out.write_all(script(&cmd,&file,stay).as_bytes()).and_then(|_|runnable(&out)).ok()?;
        drop(out);
        system("/usr/bin/open").args(["-a","Terminal"]).arg(&file).status().ok().filter(|s|s.success())?;
        Some(Self{file,since:Instant::now()})
    }
    fn told(&self,what:&str)->Option<i32>{fs::read_to_string(self.file.with_extension(what)).ok()?.trim().parse().ok()}
    pub fn running(&mut self)->bool{
        if self.told("done").is_some(){return false}
        match self.told("pid"){
            // SAFETY: signal 0 only asks whether the process is there.
            Some(pid)=>unsafe{libc::kill(pid,0)==0},
            None=>self.since.elapsed().as_secs()<30,
        }
    }
    pub fn succeeded(mut self)->bool{
        while self.running(){thread::sleep(Duration::from_millis(300));}
        self.told("done")==Some(0)
    }
}
impl Drop for Terminal{fn drop(&mut self){if self.told("done").is_some(){for e in ["command","pid","done"]{let _=fs::remove_file(self.file.with_extension(e));}}}}
fn script(cmd:&Command,file:&Path,stay:bool)->String{
    let word=|s:&OsStr|quoted(&s.to_string_lossy());
    let mut text=format!("#!/bin/sh\n# LabTwin\necho $$ > {}\nclear\n",word(file.with_extension("pid").as_os_str()));
    if let Some(dir)=cmd.get_current_dir(){text+=&format!("cd {} || exit 1\n",word(dir.as_os_str()));}
    for (k,v) in cmd.get_envs(){
        text+=&match v{Some(v)=>format!("export {}={}\n",k.to_string_lossy(),word(v)),None=>format!("unset {}\n",k.to_string_lossy())}
    }
    text+=&std::iter::once(cmd.get_program()).chain(cmd.get_args()).map(word).collect::<Vec<_>>().join(" ");
    text+="\ncode=$?\n";
    if stay{text+="[ $code -eq 0 ] || { printf '\\n按回车键关闭。'; read key; }\n"}
    text+&format!("echo $code > {}\n",word(file.with_extension("done").as_os_str()))
}


/// When this Mac was started. Nothing that runs is older.
pub fn started()->SystemTime{
    let mut at=libc::timeval{tv_sec:0,tv_usec:0};
    let mut size=std::mem::size_of_val(&at);
    // SAFETY: the value is as large as the size says. Without an answer it stays zero.
    unsafe{libc::sysctlbyname(c"kern.boottime".as_ptr(),(&raw mut at).cast(),&mut size,std::ptr::null_mut(),0);}
    UNIX_EPOCH+Duration::from_secs(at.tv_sec.max(0) as u64)
}

/// Files or a folder that the person picks in a dialog of macOS. Nothing: cancelled.
pub fn choose(what:Choice)->Res<Vec<PathBuf>>{
    let call=match what{
        Choice::Chats=>"chooseFile({withPrompt:'选择 ChatGPT、Codex 或 Claude 的对话文件',multipleSelectionsAllowed:true})",
        Choice::Folder=>"chooseFolder({withPrompt:'选择一个文件夹'})",
        Choice::Files=>"chooseFile({withPrompt:'选择资料',multipleSelectionsAllowed:true})",
        // Many lie in a hidden folder or inside an app.
        Choice::Program=>"chooseFile({withPrompt:'选择程序',invisibles:true,showingPackageContents:true})",
    };
    let script=format!("const app=Application.currentApplication();app.includeStandardAdditions=true;app.activate();let r=[];\
        try{{r=app.{call}}}catch(e){{if(e.errorNumber!==-128)throw e}}JSON.stringify([].concat(r).map(p=>p.toString()))");
    let res=system("/usr/bin/osascript").args(["-l","JavaScript","-e",&script]).stdin(Stdio::null()).output().map_err(|_|"无法打开文件选择框。")?;
    if !res.status.success(){return Err("文件选择失败。".into())}
    serde_json::from_slice(&res.stdout).map_err(|_|"未能取得选中的资料。".into())
}
/// RSA-3072 with the exponent 65537, PSS and SHA-256, checked by macOS.
pub fn signed(modulus:&[u8],payload:&[u8],signature:&[u8])->bool{
    use std::ffi::c_void;
    type Ref=*const c_void;
    #[link(name="CoreFoundation",kind="framework")]
    unsafe extern "C"{
        fn CFDataCreate(allocator:Ref,bytes:*const u8,length:isize)->Ref;
        fn CFDictionaryCreate(allocator:Ref,keys:*const Ref,values:*const Ref,count:isize,key_calls:*const c_void,value_calls:*const c_void)->Ref;
        fn CFRelease(value:Ref);
        static kCFTypeDictionaryKeyCallBacks:c_void;
        static kCFTypeDictionaryValueCallBacks:c_void;
    }
    #[link(name="Security",kind="framework")]
    unsafe extern "C"{
        fn SecKeyCreateWithData(data:Ref,attributes:Ref,error:*mut Ref)->Ref;
        fn SecKeyVerifySignature(key:Ref,algorithm:Ref,data:Ref,signature:Ref,error:*mut Ref)->u8;
        static kSecAttrKeyType:Ref;
        static kSecAttrKeyTypeRSA:Ref;
        static kSecAttrKeyClass:Ref;
        static kSecAttrKeyClassPublic:Ref;
        static kSecKeyAlgorithmRSASignatureMessagePSSSHA256:Ref;
    }
    /// Released at the end, whatever happened.
    struct Own(Ref);
    impl Drop for Own{fn drop(&mut self){if !self.0.is_null(){unsafe{CFRelease(self.0)}}}}
    if modulus.len()!=384||signature.len()!=384{return false}
    // RSAPublicKey of PKCS#1: a sequence of the modulus, which has its first bit set, and the exponent.
    let mut key=vec![0x30,0x82,0x01,0x8a,0x02,0x82,0x01,0x81,0x00];
    key.extend_from_slice(modulus);
    key.extend_from_slice(&[0x02,0x03,0x01,0x00,0x01]);
    let null=std::ptr::null();
    // SAFETY: the byte slices are copied by CFDataCreate, every created value is checked and released once.
    unsafe{
        let data=|bytes:&[u8]|Own(CFDataCreate(null,bytes.as_ptr(),bytes.len() as isize));
        let (key,payload,signature)=(data(&key),data(payload),data(signature));
        let (names,values)=([kSecAttrKeyType,kSecAttrKeyClass],[kSecAttrKeyTypeRSA,kSecAttrKeyClassPublic]);
        let about=Own(CFDictionaryCreate(null,names.as_ptr(),values.as_ptr(),2,&raw const kCFTypeDictionaryKeyCallBacks,&raw const kCFTypeDictionaryValueCallBacks));
        if [&key,&payload,&signature,&about].iter().any(|v|v.0.is_null()){return false}
        let mut error=Own(null);
        let key=Own(SecKeyCreateWithData(key.0,about.0,&mut error.0));
        if key.0.is_null(){return false}
        let mut error=Own(null);
        SecKeyVerifySignature(key.0,kSecKeyAlgorithmRSASignatureMessagePSSSHA256,payload.0,signature.0,&mut error.0)!=0
    }
}
/// The proxy that is set in the network settings.
pub fn proxy()->Option<String>{
    let said=system("/usr/sbin/scutil").arg("--proxy").stdin(Stdio::null()).output().ok()?;
    secure_proxy(&String::from_utf8_lossy(&said.stdout))
}
fn secure_proxy(text:&str)->Option<String>{
    let value=|name:&str|text.lines().find_map(|l|l.trim().strip_prefix(name)?.strip_prefix(" : ").map(str::to_owned));
    if value("HTTPSEnable")?!="1"{return None}
    crate::update::proxy_url(&format!("{}:{}",value("HTTPSProxy")?,value("HTTPSPort")?))
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn the_environment_of_a_terminal_is_read_whatever_the_shell_says(){
        let text=format!("Welcome!\n{KNOWN}PATH=/opt/homebrew/bin:/usr/bin\0A=b=c\nd\0=x\0{KNOWN}");
        let all=variables(text.as_bytes()).unwrap();
        assert_eq!(all,[("PATH","/opt/homebrew/bin:/usr/bin"),("A","b=c\nd")].map(|(k,v)|(k.into(),v.into())));
        assert!(variables(b"no mark").is_none()&&variables(KNOWN.as_bytes()).is_none());
    }
    #[test] fn a_terminal_gets_the_command_as_it_is(){
        let dir=temp().join(format!("labtwin it's {}",std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut cmd=Command::new("/bin/sh");
        cmd.args(["-c","printf '%s|%s|%s' \"$1\" \"$NAME\" \"$PWD\" > out; exit 3","sh","a 'b' $c"]).env("NAME","值").env_remove("LABTWIN_NONE").current_dir(&dir);
        let file=dir.join("LabTwin-1.command");
        fs::write(&file,script(&cmd,&file,true)).unwrap();
        let mut run=Command::new("/bin/sh").arg(&file).env("TERM","dumb").stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap();
        run.wait().unwrap();
        assert_eq!(fs::read_to_string(dir.join("out")).unwrap(),format!("a 'b' $c|值|{}",dir.display()));
        let mut window=Terminal{file:file.clone(),since:Instant::now()};
        assert!(!window.running()&&!window.succeeded()&&!file.exists());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn settings_of_the_system_are_read(){
        assert_eq!(secure_proxy("<dictionary> {\n  HTTPSEnable : 1\n  HTTPSPort : 7897\n  HTTPSProxy : 127.0.0.1\n}").as_deref(),Some("http://127.0.0.1:7897"));
        assert_eq!(secure_proxy("<dictionary> {\n  HTTPSEnable : 0\n  HTTPSPort : 7897\n  HTTPSProxy : 127.0.0.1\n}"),None);
        assert_eq!(secure_proxy("<dictionary> {\n}"),None);
    }
}
