//! What Windows does in its own way. macos/mod.rs offers the same names, and nothing else asks which system it is.
pub mod clients;
pub mod docker;
pub mod frame;
pub mod install;
pub mod prereqs;
use crate::evidence::Choice;
use std::{env,fs,os::windows::{fs::MetadataExt,io::{AsRawHandle,FromRawHandle,OwnedHandle},process::CommandExt},
    path::{Path,PathBuf},process::{Child,Command,Stdio},time::{Duration,SystemTime,UNIX_EPOCH}};
use windows_sys::{core::w,Win32::{Globalization::{GetOEMCP,MultiByteToWideChar},Security::Cryptography::*,System::{JobObjects::*,
    Registry::{RegGetValueW,HKEY_CURRENT_USER,RRF_RT_REG_DWORD,RRF_RT_REG_SZ}}}};

type Res<T>=Result<T,String>;
/// In a sentence for a model: work on this Windows PC, run a command in PowerShell, leave a program running with Start-Process.
pub const PC:&str="Windows PC";
pub const SHELL:&str="Windows PowerShell";
pub const DETACH:&str="Start-Process";
/// A folder as an example.
pub const FOLDER:&str="D:/lab/control";
/// Where the person puts files for LabTwin.
macro_rules! beside{()=>{"LabTwin.exe 旁边"}}
pub(crate) use beside;
/// The reference for the assistant that sets up a robot, and its way to print a word.
pub const GUIDE:&str="windows.md";
pub const ECHO:&str="Windows PowerShell 用 Write-Output 'LABRELAY_NATIVE_OK'";
/// Nothing at all, and a text as it is, for the commands in that reference.
pub const NOTHING:&str="$null";
pub fn quoted(text:&str)->String{format!("'{}'",text.replace('\'',"''"))}
/// Where the page of the window comes from, and why there may be none.
pub const PAGE:&str="http://labrelay.localhost/";
pub const NO_PAGE:&str="无法载入 WebView2。请安装 Microsoft Edge WebView2 运行时后重试。";
const NO_WINDOW:u32=0x08000000;
const NEW_CONSOLE:u32=0x00000010;

/// First of all, before any thread runs.
pub fn prepare(){}
/// Windows does not ask the person whether a program may look into a folder.
pub fn ask_early(){}
/// A window has no terminal. Handles left by whatever started it, such as the empty ones after an update,
/// would reach the sign-in consoles opened later and end them at once.
pub fn leave_terminal(){
    use windows_sys::Win32::System::Console::{SetStdHandle,STD_ERROR_HANDLE,STD_INPUT_HANDLE,STD_OUTPUT_HANDLE};
    // SAFETY: no thread runs yet, and the window neither reads nor writes these handles.
    for h in [STD_INPUT_HANDLE,STD_OUTPUT_HANDLE,STD_ERROR_HANDLE]{unsafe{SetStdHandle(h,std::ptr::null_mut());}}
}

pub fn home()->Option<PathBuf>{env::var_os("USERPROFILE").map(PathBuf::from)}
pub fn user()->Option<String>{env::var("USERNAME").ok()}
/// What LabTwin keeps for itself.
pub fn data()->Option<PathBuf>{Some(PathBuf::from(env::var_os("LOCALAPPDATA")?).join("LabTwin"))}
/// The folder with the person's own files, such as Knowledge: where the program lies.
pub fn own()->Option<PathBuf>{Some(env::current_exe().ok()?.parent()?.to_owned())}
pub fn temp()->PathBuf{env::temp_dir()}
/// A place on a disk of this PC: no share and no stream of a file.
pub fn plain(path:&Path)->bool{
    let raw=path.to_string_lossy();
    path.is_absolute()&&!raw.starts_with(r"\\")&&!raw.chars().skip(2).any(|c|c==':')
}
/// Links and every other kind of reparse point.
pub fn link(meta:&fs::Metadata)->bool{meta.is_symlink()||meta.file_attributes()&0x400!=0}
/// Folders of the system and of programs. Nobody keeps research material there.
pub fn reserved(path:&Path)->bool{
    path.components().any(|c|matches!(c.as_os_str().to_string_lossy().to_lowercase().as_str(),"appdata"|"windows"|"program files"|"programdata"))
}

/// A program of Windows itself, without a window.
pub fn system(exe:&str)->Command{
    let mut cmd=Command::new(PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(||"C:\\Windows".into())).join(exe));
    cmd.creation_flags(NO_WINDOW);
    cmd
}
/// A folder, a file or a page, with the program that belongs to it.
pub fn open(target:&str)->bool{system("explorer.exe").arg(target).spawn().is_ok()}
/// An address of any kind. Whoever answers for it is asked by Windows directly.
pub fn launch(url:&str)->bool{
    let wide:Vec<u16>=url.encode_utf16().chain([0]).collect();
    let r=unsafe{windows_sys::Win32::UI::Shell::ShellExecuteW(std::ptr::null_mut(),w!("open"),wide.as_ptr(),std::ptr::null(),std::ptr::null(),1)};
    r as usize>32
}
pub fn alert(text:&str){
    let message:Vec<u16>=text.encode_utf16().chain([0]).collect();
    unsafe{windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(std::ptr::null_mut(),message.as_ptr(),w!("LabTwin"),16);}
}

/// Windows itself keeps the file of a program that runs.
pub fn in_use(_:&Path)->bool{false}
/// A new file that is a program.
pub fn runnable(_:&fs::File)->std::io::Result<()>{Ok(())}
/// For every program that is not meant to be seen.
pub fn quiet(cmd:&mut Command)->&mut Command{cmd.creation_flags(NO_WINDOW)}
/// For the model process of a robot, which outlives the window.
pub fn apart(cmd:&mut Command)->&mut Command{quiet(cmd)}
/// A process with everything it has started. What it leaves behind lives on: closing this ends nothing.
pub struct Tree(OwnedHandle);
impl Tree{
    pub fn of(child:&Child)->Option<Self>{
        unsafe{
            let h=CreateJobObjectW(std::ptr::null(),std::ptr::null());
            if h.is_null(){return None}
            let tree=Self(OwnedHandle::from_raw_handle(h));
            (AssignProcessToJobObject(h,child.as_raw_handle())!=0).then_some(tree)
        }
    }
    pub fn end(&self){unsafe{TerminateJobObject(self.0.as_raw_handle(),1);}}
    /// What of it runs right now: the number and the name of each process.
    pub fn runs(&self)->Vec<(u32,String)>{
        // The counters, and after them the numbers.
        let mut list=[0usize;512];
        unsafe{QueryInformationJobObject(self.0.as_raw_handle(),JobObjectBasicProcessIdList,list.as_mut_ptr().cast(),std::mem::size_of_val(&list) as u32,std::ptr::null_mut());}
        let from=std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST,ProcessIdList)/std::mem::size_of::<usize>();
        let count=unsafe{(*list.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>()).NumberOfProcessIdsInList} as usize;
        // Every program without a window has a helper of Windows, which ends with it.
        list[from..].iter().take(count).map(|id|*id as u32).filter_map(|id|named(id).map(|name|(id,name))).filter(|(_,name)|name!="conhost.exe").collect()
    }
    /// Those that are still there, once what had started them has ended.
    pub fn still(&self,_:&[(u32,String)])->Vec<(u32,String)>{self.runs()}
}
/// The file name of a program that runs.
fn named(id:u32)->Option<String>{
    use windows_sys::Win32::System::Threading::{OpenProcess,QueryFullProcessImageNameW,PROCESS_QUERY_LIMITED_INFORMATION};
    let mut path=[0u16;1024];
    let mut size=path.len() as u32;
    let read=unsafe{
        let h=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,0,id);
        if h.is_null(){return None}
        let h=OwnedHandle::from_raw_handle(h);
        QueryFullProcessImageNameW(h.as_raw_handle(),0,path.as_mut_ptr(),&mut size)
    };
    (read!=0).then(||String::from_utf16_lossy(&path[..size as usize]).rsplit('\\').next().unwrap_or("").to_owned())
}
/// The same, but it ends with this value, and with this process whatever happens to it.
pub struct Group(#[allow(dead_code)] Tree);
impl Group{
    pub fn of(child:&Child)->Option<Self>{
        let tree=Tree::of(child)?;
        let mut limits=JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        (unsafe{SetInformationJobObject(tree.0.as_raw_handle(),JobObjectExtendedLimitInformation,
            &limits as *const _ as *const std::ffi::c_void,std::mem::size_of_val(&limits) as u32)}!=0).then_some(Self(tree))
    }
}
/// A window with a terminal, for what only a person can answer.
pub struct Terminal(Child);
impl Terminal{
    /// With `stay` the window waits after a failure, so that the reason can be read.
    pub fn open(cmd:Command,stay:bool)->Option<Self>{
        let mut cmd=if stay{held(&cmd)}else{cmd};
        cmd.creation_flags(NEW_CONSOLE).spawn().ok().map(Self)
    }
    pub fn running(&mut self)->bool{matches!(self.0.try_wait(),Ok(None))}
    pub fn succeeded(mut self)->bool{self.0.wait().is_ok_and(|s|s.success())}
}
fn held(client:&Command)->Command{
    let line=std::iter::once(client.get_program()).chain(client.get_args())
        .map(|s|format!("\"{}\"",s.to_string_lossy())).collect::<Vec<_>>().join(" ");
    // cmd.exe reads switches from its own path too: "System32/cmd.exe" would mean /c md.exe.
    let mut cmd=system(r"System32\cmd.exe");
    for (k,v) in client.get_envs(){if let Some(v)=v{cmd.env(k,v);}else{cmd.env_remove(k);}}
    if let Some(dir)=client.get_current_dir(){cmd.current_dir(dir);}
    cmd.raw_arg(format!("/d /s /c \"{line} || pause\""));
    cmd
}

fn powershell()->Command{
    let mut c=system(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    c.args(["-NoLogo","-NoProfile","-NonInteractive","-ExecutionPolicy","Bypass"]);c
}
/// It reads the whole script from its input before it begins, and ends with the exit code of the script. An error ends it only
/// if it would in a window: with "Stop", PowerShell 5 ends every program that writes a warning while its channels are joined.
pub fn shell()->Command{
    let mut cmd=powershell();
    cmd.args(["-Command",r#"[Console]::InputEncoding=[Console]::OutputEncoding=$OutputEncoding=[Text.UTF8Encoding]::new($false);$body=[Console]::In.ReadToEnd();& ([scriptblock]::Create($body));if ($null -ne $LASTEXITCODE) { exit $LASTEXITCODE }"#]);
    cmd
}
/// What a program wrote. One that does not write UTF-8 uses the code page of this PC, such as 936 in China.
pub fn words(bytes:&[u8])->String{words_in(bytes,unsafe{GetOEMCP()})}
fn words_in(bytes:&[u8],page:u32)->String{
    match std::str::from_utf8(bytes){
        Ok(text)=>return text.to_owned(),
        // It breaks off within a letter.
        Err(e) if e.error_len().is_none()=>return String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned(),
        Err(_)=>{}
    }
    let mut wide=vec![0;bytes.len()];
    let n=unsafe{MultiByteToWideChar(page,0,bytes.as_ptr(),bytes.len() as i32,wide.as_mut_ptr(),wide.len() as i32)};
    if n>0{String::from_utf16_lossy(&wide[..n as usize])}else{String::from_utf8_lossy(bytes).into_owned()}
}
/// What counts as a program in the robot's folder of prepared programs.
pub fn is_program(path:&Path)->bool{matches!(path.extension().and_then(|s|s.to_str()),Some("ps1"|"py"|"exe"))}
pub fn program(path:&Path)->Res<Command>{
    Ok(match path.extension().and_then(|s|s.to_str()){
        Some("py")=>{let mut c=python()?;c.args(["-B","-X","utf8"]).arg(path);c}
        Some("ps1")=>{let mut c=powershell();c.arg("-File").arg(path);c}
        _=>Command::new(path)
    })
}
fn python()->Res<Command>{
    let find=|name:&str|env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|dir|plain(dir)).map(|dir|dir.join(name))
        .find(|p|p.is_file()&&crate::workspace::check_link(p).is_ok());
    // The Python launcher is in the Windows folder even if Python itself is not in PATH.
    find("python.exe").or_else(||find("py.exe")).map(Command::new).ok_or_else(||"未找到本机 Python，请在 Windows 安装并加入 PATH。".into())
}

/// Windows keeps the first name that a place had in the time zone database, the robot's Linux knows only the present one.
const RENAMED:[(&str,&str);7]=[("America/Buenos_Aires","America/Argentina/Buenos_Aires"),("America/Godthab","America/Nuuk"),
    ("America/Indianapolis","America/Indiana/Indianapolis"),("Asia/Calcutta","Asia/Kolkata"),("Asia/Katmandu","Asia/Kathmandu"),
    ("Asia/Rangoon","Asia/Yangon"),("Europe/Kiev","Europe/Kyiv")];
/// The name of this PC's time zone now, such as Asia/Shanghai.
pub fn zone()->Option<String>{
    use windows_sys::Win32::{Globalization::ucal_getTimeZoneIDForWindowsID,System::Time::{GetDynamicTimeZoneInformation,DYNAMIC_TIME_ZONE_INFORMATION}};
    let mut now=unsafe{std::mem::zeroed::<DYNAMIC_TIME_ZONE_INFORMATION>()};
    if unsafe{GetDynamicTimeZoneInformation(&mut now)}==u32::MAX{return None}
    // Summer time is switched off on this PC: always the same distance from UTC.
    if now.DynamicDaylightTimeDisabled&&now.Bias!=0&&now.Bias%60==0{return Some(format!("Etc/GMT{:+}",now.Bias/60))}
    let (mut name,mut status)=([0u16;128],0);
    let n=unsafe{ucal_getTimeZoneIDForWindowsID(now.TimeZoneKeyName.as_ptr(),-1,std::ptr::null(),name.as_mut_ptr(),name.len() as i32,&mut status)};
    if status>0{return None}
    let name=String::from_utf16_lossy(&name[..(n.max(0) as usize).min(name.len())]);
    Some(RENAMED.iter().find(|(old,_)|*old==name).map_or(name,|(_,present)|(*present).to_owned()))
}
/// When this PC was started. Nothing that runs is older.
pub fn started()->SystemTime{
    let runs=Duration::from_millis(unsafe{windows_sys::Win32::System::SystemInformation::GetTickCount64()});
    SystemTime::now().checked_sub(runs).unwrap_or(UNIX_EPOCH)
}
pub fn local_time()->String{
    let t=unsafe{let mut t=std::mem::zeroed();windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);t};
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}",t.wYear,t.wMonth,t.wDay,t.wHour,t.wMinute,t.wSecond)
}

/// Files or a folder that the person picks in a dialog of Windows. Nothing: cancelled.
pub fn choose(what:Choice)->Res<Vec<PathBuf>>{
    let command=match what{
        Choice::Chats=>r#"$d=New-Object System.Windows.Forms.OpenFileDialog; $d.Multiselect=$true; $d.Filter='ChatGPT / Codex / Claude|*.zip;*.json;*.jsonl;*.jsonl.zst'; if($d.ShowDialog() -eq 'OK'){[Console]::Write((ConvertTo-Json -Compress -InputObject @($d.FileNames)))}"#,
        Choice::Folder=>r#"$d=New-Object System.Windows.Forms.FolderBrowserDialog; $d.ShowNewFolderButton=$false; if($d.ShowDialog() -eq 'OK'){[Console]::Write((ConvertTo-Json -Compress -InputObject @($d.SelectedPath)))}"#,
        Choice::Files=>r#"$d=New-Object System.Windows.Forms.OpenFileDialog; $d.Multiselect=$true; $d.Filter='Research files|*.md;*.txt;*.tex;*.bib;*.pdf;*.docx;*.pptx;*.xlsx;*.ipynb;*.py;*.jl;*.m;*.rs;*.ts;*.cpp;*.h;*.c;*.json;*.yaml;*.toml;*.csv;*.tsv|All files|*.*'; if($d.ShowDialog() -eq 'OK'){[Console]::Write((ConvertTo-Json -Compress -InputObject @($d.FileNames)))}"#
    };
    let script=format!("$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false);Add-Type -AssemblyName System.Windows.Forms;{command}");
    let res=system(r"System32\WindowsPowerShell\v1.0\powershell.exe").args(["-NoProfile","-STA","-NonInteractive","-Command",&script])
        .stdin(Stdio::null()).output().map_err(|_|"无法打开文件选择框。")?;
    if !res.status.success(){return Err("文件选择失败。".into())}
    if res.stdout.is_empty(){return Ok(Vec::new())}
    serde_json::from_slice(&res.stdout).map_err(|_|"未能取得选中的资料。".into())
}
/// A program that writes the conversations of a ChatGPT export, one JSON text after the other.
pub fn unpack_chats(path:&Path)->Option<Command>{
    let script=r#"$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$z=[IO.Compression.ZipFile]::OpenRead($env:LABTWIN_CHAT_EXPORT)
try {
  $out=[Console]::OpenStandardOutput()
  $size=0L
  $count=0
  foreach($entry in $z.Entries){
    if($entry.Name -notmatch '^conversations(?:[-_]?\d+)?\.json$'){continue}
    $size+=$entry.Length
    $count++
    if($size -gt 2147483648 -or $count -gt 4096){throw 'oversize'}
    $stream=$entry.Open()
    try {$stream.CopyTo($out);$out.WriteByte(10)}finally{$stream.Dispose()}
  }
  if($count -eq 0){throw 'no conversations'}
}finally{$z.Dispose()}"#;
    let mut cmd=system(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    cmd.args(["-NoProfile","-NonInteractive","-Command",script]).env("LABTWIN_CHAT_EXPORT",path);
    Some(cmd)
}

pub fn random()->Option<[u8;32]>{
    let mut out=[0u8;32];
    // SAFETY: the output points to 32 writable bytes for this synchronous call.
    (unsafe{BCryptGenRandom(std::ptr::null_mut(),out.as_mut_ptr(),32,BCRYPT_USE_SYSTEM_PREFERRED_RNG)}==0).then_some(out)
}
/// HMAC-SHA256.
pub fn hmac(key:&[u8;32],data:&[u8])->Option<[u8;32]>{
    let mut out=[0u8;32];
    // SAFETY: the key, bounded input and output remain live through BCryptHash.
    (unsafe{BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE,key.as_ptr(),32,data.as_ptr(),
        data.len() as u32,out.as_mut_ptr(),32)}==0).then_some(out)
}
/// RSA-3072 with the exponent 65537, PSS and SHA-256.
pub fn signed(modulus:&[u8],payload:&[u8],signature:&[u8])->bool{
    use sha2::{Digest,Sha256};
    if modulus.len()!=384 || signature.len()!=384 {return false}
    // BCRYPT_RSAKEY_BLOB header in native LE, then exponent and modulus in BE.
    let mut blob=Vec::with_capacity(411);
    for field in [BCRYPT_RSAPUBLIC_MAGIC,3072,3,384,0,0] {
        blob.extend_from_slice(&field.to_le_bytes());
    }
    blob.extend_from_slice(&[1,0,1]);
    blob.extend_from_slice(modulus);
    let hash=Sha256::digest(payload);
    let padding=BCRYPT_PSS_PADDING_INFO{pszAlgId:BCRYPT_SHA256_ALGORITHM,cbSalt:32};
    let mut key=std::ptr::null_mut();
    // SAFETY: BCrypt copies the public blob during import. The hash, signature and
    // padding remain alive for the synchronous verification call. The RSA algorithm
    // pseudo-handle must not be closed, only the freshly imported key is destroyed.
    unsafe {
        if BCryptImportKeyPair(BCRYPT_RSA_ALG_HANDLE,std::ptr::null_mut(),BCRYPT_RSAPUBLIC_BLOB,
            &mut key,blob.as_ptr(),blob.len() as u32,0)!=0 {return false}
        let status=BCryptVerifySignature(key, std::ptr::from_ref(&padding).cast(),hash.as_ptr(),
            hash.len() as u32,signature.as_ptr(),signature.len() as u32,BCRYPT_PAD_PSS);
        BCryptDestroyKey(key);
        status==0
    }
}
/// Only the current Windows user can read what `seal` has made of it.
pub fn protect(bytes:&[u8],seal:bool)->Option<Vec<u8>>{
    use windows_sys::Win32::Foundation::LocalFree;
    let input=CRYPT_INTEGER_BLOB{cbData:bytes.len().try_into().ok()?,pbData:bytes.as_ptr() as *mut u8};
    let mut output=CRYPT_INTEGER_BLOB{cbData:0,pbData:std::ptr::null_mut()};
    let null=std::ptr::null();
    unsafe{
        let ok=if seal{
            CryptProtectData(&input,std::ptr::null(),null,std::ptr::null(),std::ptr::null(),CRYPTPROTECT_UI_FORBIDDEN,&mut output)
        }else{
            CryptUnprotectData(&input,std::ptr::null_mut(),null,std::ptr::null(),std::ptr::null(),CRYPTPROTECT_UI_FORBIDDEN,&mut output)
        };
        if ok==0||output.pbData.is_null(){return None}
        let raw=std::slice::from_raw_parts_mut(output.pbData,output.cbData as usize);
        let result=raw.to_vec();
        raw.fill(0);
        LocalFree(output.pbData.cast());
        Some(result)
    }
}

/// The proxy that is set in Windows.
pub fn proxy()->Option<String>{
    let read=|name,kind,out:&mut [u16]|{
        let mut size=std::mem::size_of_val(out) as u32;
        let key=w!("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
        // SAFETY: the buffer and its size in bytes describe the same live slice.
        unsafe{RegGetValueW(HKEY_CURRENT_USER,key,name,kind,std::ptr::null_mut(),out.as_mut_ptr().cast(),&mut size)==0}
    };
    let (mut on,mut server)=([0;2],[0;256]);
    if !read(w!("ProxyEnable"),RRF_RT_REG_DWORD,&mut on) || on==[0;2] ||
        !read(w!("ProxyServer"),RRF_RT_REG_SZ,&mut server) {return None}
    proxy_url(String::from_utf16_lossy(&server).trim_end_matches('\0'))
}
fn proxy_url(server:&str)->Option<String>{
    // Either one server, or one for each scheme: "http=host:port;https=host:port".
    let server=if server.contains('='){server.split(';').find_map(|s|s.trim().strip_prefix("https="))?}else{server};
    crate::update::proxy_url(server)
}
/// The curl of Windows with nothing but what it needs to start.
pub fn curl()->Option<Command>{
    let system=PathBuf::from(env::var_os("SystemRoot")?);
    let mut command=Command::new(system.join("System32/curl.exe"));
    command.env_clear().env("SystemRoot",&system).env("WINDIR",&system).current_dir(system.join("System32"));
    quiet(&mut command);
    Some(command)
}

/// For tests: a program that cannot start, one that fails, one that says something else, one that runs as long as
/// ping is told to, and PowerShell with a script.
#[cfg(test)] pub fn odd(kind:usize,at:&Path){
    if kind==0{fs::write(at,b"MZ").unwrap();return}
    fs::copy(system([r"System32\where.exe",r"System32\whoami.exe",r"System32\ping.exe"][kind-1]).get_program(),at).unwrap();
}
/// A folder that is only a link to another one.
#[cfg(test)] pub fn linked(link:&Path,to:&Path){assert!(system(r"System32\cmd.exe").args(["/c","mklink","/J"]).arg(link).arg(to).output().unwrap().status.success());}
#[cfg(test)] pub fn scripted(file:&Path)->Command{let mut cmd=powershell();cmd.arg("-File").arg(file);cmd}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn words_of_a_program_are_read_in_utf_8_or_in_the_code_page_of_the_pc(){
        assert_eq!(words_in(b"\xce\xc2\xb6\xc8 5 MHz",936),"温度 5 MHz");
        assert_eq!((words_in("温度".as_bytes(),936),words_in(&"温度".as_bytes()[..4],936)),("温度".into(),"温".into()));
    }
    #[test] fn a_terminal_that_failed_waits_for_a_key(){
        // A client that cannot sign in: its own message, then the window waits.
        let dir=temp().join(format!("labtwin login & {}",std::process::id()));fs::create_dir_all(&dir).unwrap();
        let program=dir.join("no client.exe");fs::copy(system(r"System32\where.exe").get_program(),&program).unwrap();
        let mut client=Command::new(&program);client.args(["/q","auth","login"]).env("LABTWIN_SEEN","1").current_dir(&dir);
        let mut cmd=held(&client);
        assert!(cmd.get_envs().any(|(k,_)|k=="LABTWIN_SEEN")&&cmd.get_current_dir()==Some(&dir));
        let waited=cmd.stdin(Stdio::null()).stderr(Stdio::null()).output().unwrap().stdout.len();
        fs::remove_dir_all(&dir).unwrap();
        assert!(waited>10,"{waited}");
    }
    #[test] fn only_a_plain_proxy_is_used(){
        assert_eq!(proxy_url("127.0.0.1:7897").as_deref(),Some("http://127.0.0.1:7897"));
        assert_eq!(proxy_url("http=127.0.0.1:80;https=127.0.0.1:7897").as_deref(),Some("http://127.0.0.1:7897"));
        for server in ["","http=127.0.0.1:7897","https=a b:80","socks=127.0.0.1:7897"]{assert_eq!(proxy_url(server),None,"{server}");}
    }
    #[test] fn a_secret_comes_back_only_as_it_was(){
        let sealed=protect(b"private",true).unwrap();
        assert!(!sealed.windows(7).any(|w|w==b"private"));
        assert_eq!(protect(&sealed,false).unwrap(),b"private");
        let mut wrong=sealed.clone();*wrong.last_mut().unwrap()^=1;
        assert!(protect(&wrong,false).is_none());
    }
}
