//! What macOS does in its own way. windows/mod.rs offers the same names, and nothing else asks which system it is.
pub mod clients;
pub mod docker;
pub mod frame;
pub mod install;
pub mod prereqs;
use crate::evidence::Choice;
use std::{env,ffi::{OsStr,OsString},fs,io::{self,Read,Write},os::unix::{ffi::{OsStrExt,OsStringExt},fs::PermissionsExt,process::CommandExt},
    net::{Ipv6Addr,SocketAddrV6,UdpSocket},path::{Path,PathBuf},process::{Child,Command,Stdio},thread,time::{Duration,Instant,SystemTime,UNIX_EPOCH}};

type Res<T>=Result<T,String>;
/// In a sentence for a model: work on this Mac, run a script in zsh, leave a program running with nohup.
pub const PC:&str="Mac";
pub const SHELL:&str="zsh";
pub const DETACH:&str="nohup … &";
/// A folder as an example.
pub const FOLDER:&str="/Users/lab/control";
/// Where the person puts files for LabTwin.
macro_rules! beside{()=>{"个人文件夹的 LabTwin 里"}}
pub(crate) use beside;
/// The reference for the assistant that sets up a robot, and its way to print a word.
pub const GUIDE:&str="macos.md";
pub const ECHO:&str="zsh 用 echo LABRELAY_NATIVE_OK";
/// Nothing at all, and a text as it is, for the commands in that reference.
pub const NOTHING:&str="''";
pub fn quoted(text:&str)->String{format!("'{}'",text.replace('\'',r"'\''"))}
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
    // Terminal sets this, a login shell does not. Without it pbcopy and others take Chinese for Latin letters.
    if ["LC_ALL","LC_CTYPE","LANG"].iter().all(|name|env::var_os(name).is_none()){set("LANG".as_ref(),"en_US.UTF-8".as_ref())}
    // Here the names of variables know capitals, and proxies are often set without.
    for name in ["HTTPS_PROXY","HTTP_PROXY","ALL_PROXY","NO_PROXY"]{
        if env::var_os(name).is_none()&&let Some(v)=env::var_os(name.to_lowercase()){set(name.as_ref(),&v)}
    }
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

pub fn home()->Option<PathBuf>{env::var_os("HOME").map(PathBuf::from).filter(|p|p.is_absolute())}
pub fn user()->Option<String>{env::var("USER").ok()}
/// What LabTwin keeps for itself. Nobody else on this Mac can look into Library.
pub fn data()->Option<PathBuf>{Some(home()?.join("Library/Application Support/LabTwin"))}
/// The folder with the person's own files, such as Knowledge. A program on a Mac must not have files beside it.
/// Every account of this Mac may look into the home folder itself, and this one holds what the person knows.
pub fn own()->Option<PathBuf>{
    let dir=home()?.join("LabTwin");
    if fs::metadata(&dir).is_ok_and(|m|m.permissions().mode()&0o077!=0){let _=fs::set_permissions(&dir,fs::Permissions::from_mode(0o700));}
    Some(dir)
}
/// Without the link that leads there.
pub fn temp()->PathBuf{let p=env::temp_dir();p.canonicalize().unwrap_or(p)}
/// A place on this Mac.
pub fn plain(path:&Path)->bool{path.is_absolute()}
pub fn link(meta:&fs::Metadata)->bool{meta.is_symlink()}
/// Folders of the system and of programs. Nobody keeps research material there, except in the clouds that live in Library.
pub fn reserved(path:&Path)->bool{
    let names:Vec<_>=path.components().filter_map(|c|match c{std::path::Component::Normal(n)=>Some(n.to_string_lossy().to_lowercase()),_=>None}).collect();
    matches!(names.first().map(String::as_str),Some("applications"|"system"))||
        names.iter().position(|n|n=="library").is_some_and(|n|!matches!(names.get(n+1).map(String::as_str),Some("mobile documents"|"cloudstorage")))
}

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

/// A program of macOS itself.
pub fn system(exe:&str)->Command{
    let mut cmd=Command::new(exe);
    quiet(&mut cmd);
    cmd
}
/// A folder, a file or a page, with the program that belongs to it.
pub fn open(target:&str)->bool{system("/usr/bin/open").arg(target).status().is_ok_and(|s|s.success())}
pub fn launch(url:&str)->bool{open(url)}
pub fn alert(text:&str){
    let _=system("/usr/bin/osascript").args(["-e","on run a","-e","display alert \"LabTwin\" message (item 1 of a) as critical","-e","end run",text]).status();
}

/// macOS lets go of the file, but then it cannot tell any more whose program it is that asks for a folder.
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
    /// What of it runs right now: the number and the name of each process.
    pub fn runs(&self)->Vec<(u32,String)>{
        listed(concat!(tree!(),r#"pids=$(tree "$1"); [ -n "$pids" ] && /bin/ps -o pid=,stat=,comm= -p "$(echo $pids | tr ' ' ',')""#),&self.0.to_string())
    }
    /// Those that are still there, once what had started them has ended. What had a group of its own is not found from there any more.
    pub fn still(&self,before:&[(u32,String)])->Vec<(u32,String)>{
        if before.is_empty(){return Vec::new()}
        let ids=before.iter().map(|(id,_)|id.to_string()).collect::<Vec<_>>().join(",");
        listed(r#"/bin/ps -o pid=,stat=,comm= -p "$1""#,&ids).into_iter().filter(|p|before.contains(p)).collect()
    }
}
/// Processes as ps tells them.
fn listed(script:&str,which:&str)->Vec<(u32,String)>{
    let Ok(out)=system("/bin/sh").args(["-c",script,"sh",which]).stdin(Stdio::null()).stderr(Stdio::null()).output()else{return Vec::new()};
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|line|{
        let mut parts=line.trim().splitn(2,char::is_whitespace);
        let id=parts.next()?.parse().ok()?;
        let (stat,name)=parts.next()?.trim_start().split_once(char::is_whitespace)?;
        // One that has ended and that nobody has asked about yet.
        (!stat.starts_with('Z')).then(||(id,name.trim().rsplit('/').next().unwrap_or("").to_owned()))
    }).collect()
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
}
impl Drop for Group{
    fn drop(&mut self){
        self.tree.end();
        if let Some(mut word)=self.guard.stdin.take(){let _=word.write_all(b"done\n");}
        let _=self.guard.wait();
    }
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

/// It reads the whole script from its input before it begins, and ends with the exit code of the script.
pub fn shell()->Command{
    let mut cmd=system("/bin/zsh");
    cmd.args(["-c",r#"eval "$(cat)""#]);
    cmd
}
/// What a program wrote.
pub fn words(bytes:&[u8])->String{String::from_utf8_lossy(bytes).into_owned()}
fn executable(path:&Path)->bool{fs::metadata(path).is_ok_and(|m|m.is_file()&&m.permissions().mode()&0o111!=0)}
/// It runs by itself: a program of macOS, or a script that names what runs it. The mode alone says little, a disk that was
/// written on Windows gives it to every file.
fn by_itself(path:&Path)->bool{
    let mut head=[0;4];
    executable(path)&&fs::File::open(path).and_then(|mut f|f.read_exact(&mut head)).is_ok()&&(head.starts_with(b"#!")||
        matches!(head,[0xcf|0xce,0xfa,0xed,0xfe]|[0xca,0xfe,0xba,0xbe|0xbf]))
}
/// Which program runs a file that cannot run by itself.
fn interpreter(path:&Path)->Option<&'static str>{
    match path.extension()?.to_str()?{"py"=>Some("python"),"sh"|"zsh"|"command"=>Some("/bin/zsh"),_=>None}
}
/// What counts as a program in the robot's folder of prepared programs.
pub fn is_program(path:&Path)->bool{by_itself(path)||interpreter(path).is_some()}
pub fn program(path:&Path)->Res<Command>{
    Ok(match interpreter(path).filter(|_|!by_itself(path)){
        Some("python")=>{let mut c=python()?;c.args(["-B","-X","utf8"]).arg(path);c}
        Some(shell)=>{let mut c=system(shell);c.arg(path);c}
        None=>Command::new(path)
    })
}
/// The first one in PATH. /usr/bin/python3 is only a door to the developer tools of Apple and asks to install them if they are missing.
fn python()->Res<Command>{
    let tools=||["/Library/Developer/CommandLineTools","/Applications/Xcode.app"].iter().any(|p|Path::new(p).exists());
    let all:Vec<_>=env::split_paths(&env::var_os("PATH").unwrap_or_default()).filter(|dir|dir.is_absolute()).collect();
    ["python3","python"].iter().flat_map(|name|all.iter().map(move|dir|dir.join(name)))
        .find(|p|executable(p)&&(!p.starts_with("/usr/bin")||tools())).map(Command::new)
        .ok_or_else(||"未找到本机 Python，请安装后重试。".into())
}

/// The name of this Mac's time zone now, such as Asia/Shanghai.
pub fn zone()->Option<String>{
    let place=fs::read_link("/etc/localtime").ok()?;
    Some(place.to_str()?.split_once("zoneinfo/")?.1.to_owned())
}
/// When this Mac was started. Nothing that runs is older.
pub fn started()->SystemTime{
    let mut at=libc::timeval{tv_sec:0,tv_usec:0};
    let mut size=std::mem::size_of_val(&at);
    // SAFETY: the value is as large as the size says. Without an answer it stays zero.
    unsafe{libc::sysctlbyname(c"kern.boottime".as_ptr(),(&raw mut at).cast(),&mut size,std::ptr::null_mut(),0);}
    UNIX_EPOCH+Duration::from_secs(at.tv_sec.max(0) as u64)
}
pub fn local_time()->String{
    // SAFETY: both values live through the call.
    let t=unsafe{let now=libc::time(std::ptr::null_mut());let mut t=std::mem::zeroed();libc::localtime_r(&now,&mut t);t};
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}",t.tm_year+1900,t.tm_mon+1,t.tm_mday,t.tm_hour,t.tm_min,t.tm_sec)
}

/// Files or a folder that the person picks in a dialog of macOS. Nothing: cancelled.
pub fn choose(what:Choice)->Res<Vec<PathBuf>>{
    let call=match what{
        Choice::Chats=>"chooseFile({withPrompt:'选择 ChatGPT、Codex 或 Claude 的对话文件',multipleSelectionsAllowed:true})",
        Choice::Folder=>"chooseFolder({withPrompt:'选择一个文件夹'})",
        Choice::Files=>"chooseFile({withPrompt:'选择资料',multipleSelectionsAllowed:true})",
    };
    let script=format!("const app=Application.currentApplication();app.includeStandardAdditions=true;app.activate();let r=[];\
        try{{r=app.{call}}}catch(e){{if(e.errorNumber!==-128)throw e}}JSON.stringify([].concat(r).map(p=>p.toString()))");
    let res=system("/usr/bin/osascript").args(["-l","JavaScript","-e",&script]).stdin(Stdio::null()).output().map_err(|_|"无法打开文件选择框。")?;
    if !res.status.success(){return Err("文件选择失败。".into())}
    serde_json::from_slice(&res.stdout).map_err(|_|"未能取得选中的资料。".into())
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
/// Kept as it is: nobody but this user can look into Library, and FileVault covers a Mac that is switched off.
pub fn protect(bytes:&[u8],_seal:bool)->Option<Vec<u8>>{Some(bytes.to_vec())}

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
/// The curl of macOS with nothing but what it needs to start.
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
    #[test] fn the_environment_of_a_terminal_is_read_whatever_the_shell_says(){
        let text=format!("Welcome!\n{KNOWN}PATH=/opt/homebrew/bin:/usr/bin\0A=b=c\nd\0=x\0{KNOWN}");
        let all=variables(text.as_bytes()).unwrap();
        assert_eq!(all,[("PATH","/opt/homebrew/bin:/usr/bin"),("A","b=c\nd")].map(|(k,v)|(k.into(),v.into())));
        assert!(variables(b"no mark").is_none()&&variables(KNOWN.as_bytes()).is_none());
    }
    #[test] fn a_group_ends_with_what_its_programs_have_started(){
        // The inner one makes a group of its own, as Codex and Claude Code do for a command.
        let dir=temp().join(format!("labtwin-tree-{}",std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mark=dir.join("steps");
        let steps=||fs::read_to_string(&mark).map_or(0,|s|s.lines().count());
        let inner=format!("while :; do echo x >> {}; sleep 0.1; done",quoted(mark.to_str().unwrap()));
        let begin=||quiet(Command::new("/bin/zsh").args(["-c",&format!("setopt monitor; ( {inner} ) & wait")])).spawn().unwrap();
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
        let mut child=quiet(Command::new("/bin/zsh").args(["-c","nohup sleep 20 >/dev/null 2>&1 & echo $!"]).stdout(Stdio::piped())).spawn().unwrap();
        let tree=Tree::of(&child).unwrap();
        let mut said=String::new();child.stdout.take().unwrap().read_to_string(&mut said).unwrap();child.wait().unwrap();
        drop(tree);
        let id:i32=said.trim().parse().unwrap();
        assert_eq!(unsafe{libc::kill(id,0)},0);
        unsafe{libc::kill(id,libc::SIGKILL);}
        fs::remove_dir_all(dir).unwrap();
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
        assert_eq!(first(&place("bare.sh","#!/bin/bash\n",false)),"/bin/zsh");
        assert_eq!(first(&place("plain.sh","echo 1\n",true)),"/bin/zsh");
        assert!(is_program(&place("tool","#!/bin/sh\n",true))&&is_program(&place("a.py","",false))&&is_program(Path::new("/bin/zsh")));
        assert!(!is_program(&place("notes.txt","read me\n",true))&&!is_program(&place("tool2","#!/bin/sh\n",false)));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn settings_of_the_system_are_read(){
        assert_eq!(secure_proxy("<dictionary> {\n  HTTPSEnable : 1\n  HTTPSPort : 7897\n  HTTPSProxy : 127.0.0.1\n}").as_deref(),Some("http://127.0.0.1:7897"));
        assert_eq!(secure_proxy("<dictionary> {\n  HTTPSEnable : 0\n  HTTPSPort : 7897\n  HTTPSProxy : 127.0.0.1\n}"),None);
        assert_eq!(secure_proxy("<dictionary> {\n}"),None);
        for (path,no) in [("/Users/a/Library/Caches/x.pdf",true),("/Users/a/Library/Mobile Documents/com~apple~CloudDocs/x.pdf",false),
            ("/Users/a/Library/CloudStorage/Dropbox/x.pdf",false),("/Applications/x.pdf",true),("/Users/a/Documents/x.pdf",false)]{
            assert_eq!(reserved(Path::new(path)),no,"{path}");
        }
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
