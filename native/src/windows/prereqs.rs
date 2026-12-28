//! Native Windows prerequisites. Call perform only after the owner has agreed
//! to that specific operation. No installer arguments originate in the UI.
use serde_json::{json, Value};
use std::{env, fs, io::Read, os::windows::{ffi::OsStrExt,process::CommandExt},
    path::{Path,PathBuf}, process::{Command,Stdio}, sync::mpsc, thread,
    time::{Duration,Instant}};
use windows_sys::{core::w, Win32::{
    Foundation::{CloseHandle,GetLastError,HANDLE,ERROR_ALREADY_EXISTS,ERROR_CANCELLED,
        ERROR_FILE_NOT_FOUND,WAIT_OBJECT_0,WAIT_TIMEOUT},
    System::{
        Com::{CoInitializeEx,CoUninitialize,COINIT_APARTMENTTHREADED,COINIT_DISABLE_OLE1DDE},
        Registry::{RegOpenKeyExW,RegCloseKey,HKEY_LOCAL_MACHINE,KEY_READ},
        SystemInformation::GetSystemDirectoryW,
        Threading::{CreateProcessW,CREATE_UNICODE_ENVIRONMENT,CREATE_NEW_CONSOLE,STARTUPINFOW,PROCESS_INFORMATION,CreateMutexW,OpenMutexW,SYNCHRONIZATION_SYNCHRONIZE,GetExitCodeProcess,WaitForSingleObject},
    },
    UI::{Shell::{ShellExecuteExW,SHELLEXECUTEINFOW,SEE_MASK_NOASYNC,SEE_MASK_NOCLOSEPROCESS},
         WindowsAndMessaging::SW_SHOWNORMAL},
}};

type Res<T> = Result<T,String>;
const BUSY:&str="已有环境准备任务，请在原窗口继续。请勿重复启动安装程序。";
#[cfg(not(test))]
const MUTEX:*const u16=w!("Global\\LabTwin.DesktopPrerequisites.v1");
#[cfg(test)]
const MUTEX:*const u16=w!("Local\\LabTwin.TestPrerequisites.v1");
const WSL_ARGS:&str="--install --no-distribution";
// WinGet's Docker.DockerDesktop manifest can include --accept-license even
// for an interactive install. Override the COMPLETE installer argument list.
const DOCKER_ARGS:[&str;10]=["install","--id","Docker.DockerDesktop","--exact",
    "--source","winget","--interactive","--no-upgrade","--override",
    "install --user --backend=wsl-2"];

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {unsafe { CloseHandle(self.0); }}
}
fn guard()->Res<Handle>{
    // We use the named object's lifetime, not mutex ownership. Every process
    // keeps a handle through its installer wait, including after UI timeout.
    let raw=unsafe{CreateMutexW(std::ptr::null(),0,MUTEX)};
    let status=unsafe{GetLastError()};
    if raw.is_null(){return Err("无法取得本机安装锁，请核对其它窗口和账号是否正在安装。".into())}
    let lock=Handle(raw);
    if status==ERROR_ALREADY_EXISTS{return Err(BUSY.into())}
    Ok(lock)
}
pub fn busy()->bool{
    let raw=unsafe{OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE,0,MUTEX)};
    if raw.is_null(){return unsafe{GetLastError()}!=ERROR_FILE_NOT_FOUND}
    drop(Handle(raw));
    true
}

fn system_dir()->Option<PathBuf>{
    let mut buf=[0u16;1024];
    // Only the OS directory API determines the elevated target. No PATH or
    // environment variables are used to locate the administrative executable.
    let len=unsafe{GetSystemDirectoryW(buf.as_mut_ptr(),buf.len() as u32)} as usize;
    if len==0||len>=buf.len(){return None}
    Some(PathBuf::from(String::from_utf16(&buf[..len]).ok()?))
}
fn fixed(base:&str,relative:&str)->Option<PathBuf>{
    let root=PathBuf::from(env::var_os(base)?);
    if !root.is_absolute() || root.to_string_lossy().starts_with(r"\\"){return None}
    let p=root.join(relative);
    fs::symlink_metadata(&p).ok().filter(|m|!m.is_dir()).map(|_|p)
}
fn winget()->Option<PathBuf>{fixed("LOCALAPPDATA","Microsoft/WindowsApps/winget.exe")}
fn desktop()->Option<PathBuf>{
    fixed("ProgramFiles","Docker/Docker/Docker Desktop.exe")
        .or_else(||fixed("LOCALAPPDATA","Programs/DockerDesktop/Docker Desktop.exe"))
}
fn command(exe:&Path)->Res<Command>{
    let sys=system_dir().ok_or("无法定位 Windows 系统目录。")?;
    let mut cmd=Command::new(exe);
    cmd.env_clear().current_dir(&sys);
    for name in ["SystemRoot","WINDIR","SystemDrive","ProgramFiles","ProgramFiles(x86)",
        "ProgramData","LOCALAPPDATA","APPDATA","TEMP","TMP","OS","USERPROFILE",
        "HOMEDRIVE","HOMEPATH","USERDOMAIN","USERNAME","COMPUTERNAME","PROCESSOR_ARCHITECTURE","PATHEXT"] {
        if let Some(v)=env::var_os(name){cmd.env(name,v);}
    }
    let path=env::join_paths([sys.as_path(),sys.parent().unwrap_or(&sys),
        exe.parent().unwrap_or(&sys)]).map_err(|_|"系统路径异常。")?;
    cmd.env("PATH",path);
    Ok(cmd)
}
fn decode(bytes:&[u8])->String {
    if bytes.starts_with(&[0xff,0xfe])||bytes.contains(&0) {
        let units:Vec<_>=bytes.chunks_exact(2).map(|b|u16::from_le_bytes([b[0],b[1]])).collect();
        String::from_utf16_lossy(&units).trim_start_matches('\u{feff}').to_owned()
    }else{String::from_utf8_lossy(bytes).into_owned()}
}
fn bounded(mut pipe:impl Read+Send+'static)->thread::JoinHandle<String>{
    thread::spawn(move||{
        let mut bytes=Vec::new();
        let _=(&mut pipe).take(32768).read_to_end(&mut bytes);
        decode(&bytes)
    })
}
fn query(name:&str,args:&[&str])->Option<(bool,String)>{
    let mut cmd=command(&system_dir()?.join(name)).ok()?;
    let mut process=cmd.args(args).creation_flags(0x08000000)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    let out=bounded(process.stdout.take()?);
    let err=bounded(process.stderr.take()?);
    let until=Instant::now()+Duration::from_secs(6);
    loop {
        if let Some(code)=process.try_wait().ok()? && out.is_finished()&&err.is_finished(){
            return Some((code.success(),format!("{}\n{}",out.join().ok()?,err.join().ok()?)));
        }
        if Instant::now()>=until {
            // Only terminate this stalled read-only probe, never an installer.
            let _=process.kill();let _=process.wait();return None;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn version(text:&str)->Option<[u32;3]>{
    let line=text.lines().find(|l|l.to_ascii_lowercase().contains("wsl"))?;
    let number=line.split(|c:char|!(c.is_ascii_digit()||c=='.')).find(|s|s.matches('.').count()>=2)?;
    let mut n=number.split('.').map(|s|s.parse::<u32>().ok());
    Some([n.next()??,n.next()??,n.next()??])
}
fn absent(text:&str)->bool{
    let text=text.to_ascii_lowercase();
    if text.contains("no installed distributions")||text.contains("没有已安装的分发")||
        text.contains("没有已安装的发行")||text.contains("未安装任何分发"){return false}
    // An installed WSL can also print 'wsl.exe --install --no-distribution'
    // as remediation for unavailable virtualization.
    text.contains("subsystem for linux is not installed")||
        text.contains("wsl is not installed")||
        ((text.contains("未安装")||text.contains("尚未安装")) &&
         (text.contains("子系统")||text.contains("wsl"))&&!text.contains("发行版"))
}
fn pending_reboot()->bool{
    let mut handle=std::ptr::null_mut();
    let ok=unsafe{RegOpenKeyExW(HKEY_LOCAL_MACHINE,
        w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Component Based Servicing\\RebootPending"),
        0,KEY_READ,&mut handle)}==0;
    if ok{unsafe{RegCloseKey(handle);}}
    ok
}
#[derive(Default)]
struct Facts {
    wsl:bool, missing:bool, version:Option<[u32;3]>, reboot:bool,
    installed:bool, engine:bool, late:bool, denied:bool, old:bool, compose:bool, gui:bool, launched:bool, winget:bool, vm_unavailable:bool,
}
impl Facts {
    fn collect()->Self{
        let mut f=Self::default();
        let docker=crate::docker::handle("probe",&json!({})).unwrap_or(Value::Null);
        f.installed=docker["installed"]==true;
        f.compose=docker["compose"]==true;
        f.engine=docker["engine"]==true;
        f.late=docker["late"]==true;
        f.denied=docker["permissionDenied"]==true;
        f.old=docker["old"]==true;
        f.gui=desktop().is_some();
        f.winget=winget().is_some();
        if f.gui&&!f.engine{
            f.launched=query("tasklist.exe",&["/FI","IMAGENAME eq Docker Desktop.exe","/FO","CSV","/NH"])
                .is_some_and(|(ok,s)|ok&&s.to_ascii_lowercase().contains("docker desktop.exe"));
        }
        if let Some((ok,text))=query("wsl.exe",&["--status"]){
            let version=query("wsl.exe",&["--version"]).and_then(|(ok,v)|if ok{version(&v)}else{None});
            f.evaluate_wsl(ok,&text,version,pending_reboot());
        }
        f
    }
    fn evaluate_wsl(&mut self,ok:bool,text:&str,version:Option<[u32;3]>,pending:bool){
        self.version=version;
        self.missing=version.is_none()&&absent(text);
        let lower=text.to_ascii_lowercase();
        self.vm_unavailable=lower.contains("aka.ms/enablevirtualization") ||
            lower.contains("wsl2 is unable to start") || lower.contains("wsl 2 is unable to start") ||
            lower.contains("wsl2 is not supported") || lower.contains("virtualization is not enabled") ||
            lower.contains("wsl2 无法启动") || lower.contains("wsl 2 无法启动");
        self.reboot=!self.missing&&((pending&&self.vm_unavailable)||
            (!ok&&(lower.contains("restart")||lower.contains("reboot")||text.contains("重启")||text.contains("重新启动"))));
        self.wsl=ok&&!self.reboot&&!self.vm_unavailable&&version.is_some_and(|v|v>=[2,1,5]);
    }
    fn next(&self)->(&'static str,&'static str){
        if self.engine&&self.compose{return ("ready","本机 Docker Desktop Linux 引擎和 Compose 已通过检测。")}
        if self.denied{return ("manual",super::docker::DENIED)}
        if self.old{return ("manual",crate::docker::OLD)}
        if self.reboot{return ("manual","Windows 有待重启的组件。请保存工作并自行重启，再打开 LabTwin 点「续办」。程序不会重启电脑。")}
        if self.vm_unavailable{return ("manual","已检测到 WSL，但 WSL 2 不能启动。请核对虚拟机平台和硬件虚拟化；虚拟机内还需要嵌套虚拟化。无需重复安装 WSL。")}
        if self.launched{return ("manual","Docker Desktop 已打开。请本人查看首次使用协议或启动提示，等待 Linux 引擎就绪后点「续办」。")}
        if self.installed&&self.gui&&!self.engine&&(self.compose||self.late){return ("docker_start","可打开现有 Docker Desktop。首次使用协议需本人阅读决定，启动后点「续办」。")}
        if self.late{return ("manual",crate::docker::SLOW)}
        if self.installed||self.gui{return ("manual","Docker Desktop 的启动程序、命令行或 Compose 不完整。请核对安装目录和组件，暂不重复安装。")}
        if self.missing{return ("wsl_install","未安装 WSL。可发起 Windows 官方安装，不安装额外 Linux 发行版。可能需要 UAC 和本人重启。")}
        if self.version.is_some_and(|v|v<[2,1,5]){return ("manual","当前 WSL 版本低于 2.1.5。请在本机完成 WSL 更新后点「续办」。")}
        if !self.wsl{return ("manual","未确认 WSL 2 可用。请检查 Windows 功能、硬件虚拟化和 WSL 状态，避免重复安装。")}
        if !self.winget{return ("manual","未找到 WinGet。请核对 Windows 应用安装程序，或从 Docker 官网手动安装 Docker Desktop。")}
        ("docker_install","WSL 已就绪。可以仅为当前 Windows 账户安装 Docker Desktop。")
    }
    fn value(&self)->Value{
        let (next,detail)=self.next();
        json!({"wsl":self.wsl,"installed":self.installed,"compose":self.compose,"engine":self.engine,"permissionDenied":self.denied,
            "next":next,"detail":detail,"winget":self.winget,"rebootRequired":self.reboot,"busy":false,
            "starting":self.launched&&!(self.denied||self.old||self.reboot||self.vm_unavailable),
            "wslVersion":self.version.map(|[a,b,c]|format!("{a}.{b}.{c}"))})
    }
}

pub fn inspect()->Value{
    let mut v=Facts::collect().value();
    if busy(){v["detail"]=json!(BUSY);v["busy"]=json!(true);v["starting"]=json!(false);v["next"]=json!("manual")}
    v
}
fn wsl_install()->Res<u32>{
    let sys=system_dir().ok_or("系统目录不可用。")?;
    let wsl=sys.join("wsl.exe");
    if !wsl.is_file(){return Err("Windows 未提供系统 WSL 启动器。请先核对系统版本。".into())}
    let exe:Vec<u16>=wsl.as_os_str().encode_wide().chain([0]).collect();
    let cwd:Vec<u16>=sys.as_os_str().encode_wide().chain([0]).collect();
    let args:Vec<u16>=WSL_ARGS.encode_utf16().chain([0]).collect();
    let mut request=SHELLEXECUTEINFOW{
        cbSize:std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask:SEE_MASK_NOCLOSEPROCESS|SEE_MASK_NOASYNC,
        lpVerb:w!("runas"),lpFile:exe.as_ptr(),lpDirectory:cwd.as_ptr(),
        lpParameters:args.as_ptr(),nShow:SW_SHOWNORMAL,..Default::default()
    };
    // SAFETY: all strings are NUL-terminated and live through the synchronous
    // shell request on this dedicated thread. Only Windows handles elevation.
    let (started,error)=unsafe{
        if CoInitializeEx(std::ptr::null(),(COINIT_APARTMENTTHREADED|COINIT_DISABLE_OLE1DDE) as u32)<0 {
            return Err("无法打开 Windows 授权窗口。".into());
        }
        let ok=ShellExecuteExW(&mut request);
        let error=GetLastError();
        CoUninitialize();
        (ok,error)
    };
    if started==0 {
        return Err(if error==ERROR_CANCELLED{"已取消 Windows 管理员授权，未继续安装。"}
            else{"无法启动 WSL 安装。请核对 Windows 管理员权限与系统策略。"}.into())
    }
    if request.hProcess.is_null(){return Err("已提交安装，无法核验退出状态。请查看系统窗口，切勿重复启动。".into())}
    let handle=Handle(request.hProcess);
    let mut code=0u32;
    if unsafe{WaitForSingleObject(handle.0,u32::MAX)}!=WAIT_OBJECT_0 ||
        unsafe{GetExitCodeProcess(handle.0,&mut code)}==0 {
        return Err("无法核验 WSL 安装结果，请检查官方安装窗口。".into());
    }
    Ok(code)
}

// Desktop can run for days. Rust's Command on Windows can propagate unrelated
// inheritable handles (including the calling agent's reply pipes) even when its
// three standard streams are redirected. Explicitly detach the child handles.
// The program and arguments come only from the fixed operations below.
fn launch_gui(exe:&Path,args:&[&str],flags:u32,wait:u32)->Res<u32>{
    let cmd=command(exe)?;
    let cwd:Vec<u16>=cmd.get_current_dir().ok_or("无法确定系统目录。")?.as_os_str().encode_wide().chain([0]).collect();
    let app:Vec<u16>=exe.as_os_str().encode_wide().chain([0]).collect();
    let mut line:Vec<u16>=std::iter::once(34).chain(exe.as_os_str().encode_wide()).chain([34]).collect();
    for arg in args{
        if arg.contains(['"','\0'])||arg.ends_with('\\'){return Err("安装参数无效。".into())}
        line.extend([32,34]);line.extend(arg.encode_utf16());line.push(34);
    }
    line.push(0);
    let mut vars:Vec<_>=cmd.get_envs().filter_map(|(k,v)|v.map(|v|(k,v))).collect();
    vars.sort_by_key(|(k,_)|k.to_string_lossy().to_ascii_lowercase());
    let mut block:Vec<u16>=vec![];
    for (k,v) in vars{
        block.extend(k.encode_wide());block.push(61);
        block.extend(v.encode_wide());block.push(0);
    }
    block.push(0);
    let info=STARTUPINFOW{cb:std::mem::size_of::<STARTUPINFOW>() as u32,..Default::default()};
    let mut proc=PROCESS_INFORMATION::default();
    // SAFETY: all strings are UTF-16 and NUL terminated. The environment is
    // double-NUL terminated, and the command buffer is writable until return.
    let ok=unsafe{CreateProcessW(app.as_ptr(),line.as_mut_ptr(),std::ptr::null(),std::ptr::null(),
        0,flags|CREATE_UNICODE_ENVIRONMENT,block.as_ptr().cast(),cwd.as_ptr(),&info,&mut proc)};
    if ok==0{return Err("无法启动官方程序。请检查安装位置、应用执行别名和系统提示。".into())}
    drop(Handle(proc.hThread));
    let child=Handle(proc.hProcess);
    let status=unsafe{WaitForSingleObject(child.0,wait)};
    if status==WAIT_TIMEOUT && wait!=u32::MAX{return Ok(0)}
    let mut code=0;
    if status!=WAIT_OBJECT_0||unsafe{GetExitCodeProcess(child.0,&mut code)}==0{
        return Err("未能确认程序退出状态，请核对官方窗口。".into())
    }
    Ok(code)
}
fn docker_install()->Res<u32>{
    let exe=winget().ok_or("未找到 Windows 的 WinGet 应用执行别名。")?;
    launch_gui(&exe,&DOCKER_ARGS,CREATE_NEW_CONSOLE,u32::MAX)
}
fn docker_start()->Res<u32>{
    let exe=desktop().ok_or("找不到 Docker Desktop 启动程序。")?;
    launch_gui(&exe,&[],0,4000)
}

fn execute(action:&str)->Res<Value>{
    let _one=guard()?;
    let before=Facts::collect();
    let reboot_before=pending_reboot();
    if before.next().0!=action{return Err(format!("当前不应执行该操作。{}",before.next().1))}
    let code=match action {
        "wsl_install"=>wsl_install()?,
        "docker_install"=>docker_install()?,
        "docker_start"=>docker_start()?,
        _=>return Err("未知的环境准备动作。".into()),
    };
    let mut after=Facts::collect();
    if matches!(code,3010|1641) || (action!="docker_start"&&!reboot_before&&pending_reboot()&&!after.engine) {
        after.reboot=true;
    }
    let mut v=after.value();

    if !matches!(code,0|3010|1641){
        return Err(format!("官方程序退出码 0x{code:08X}。请检查安装窗口、授权和网络后点「续办」。{}",after.next().1))
    }
    let note=match action {
        "wsl_install" if !after.wsl&&!after.reboot=>{
            v["next"]=json!("manual");
            "WSL 安装器已退出，尚未确认生效。请检查系统提示，若需重启请本人保存工作后操作。"
        },
        "docker_install" if !after.installed&&!after.reboot=>{
            v["next"]=json!("manual");
            "WinGet 已退出，尚未确认安装完成。请查看安装器及安装位置，完成后点「续办」。"
        },
        "docker_start" if !after.engine&&!after.reboot=>{
            v["next"]=json!("manual");v["starting"]=json!(true);
            "已请求启动 Docker Desktop。请阅读并决定首次使用协议，等待 Linux 引擎就绪后点「续办」。"
        },
        _=>after.next().1,
    };
    v["detail"]=json!(note);
    Ok(v)
}

pub fn perform(action:&str)->Res<Value>{
    let action=["wsl_install","docker_install","docker_start"].into_iter()
        .find(|&name|name==action).ok_or("未知的环境准备动作。")?;
    if busy(){return Err(BUSY.into())}
    // Run shell elevation on a dedicated STA, not the GUI apartment. Wait
    // synchronously for the actual result, without killing a servicing process.
    let (tx,rx)=mpsc::sync_channel(1);
    thread::Builder::new().name("labrelay-prerequisites".into()).spawn(move||{
        let _=tx.send(execute(action));
    }).map_err(|_|"无法启动环境准备任务。")?;
    rx.recv_timeout(Duration::from_secs(1800))
        .map_err(|_|"未能确认操作结束。系统安装器可能仍在运行，请核对官方窗口并避免重复安装。")?
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn launched_program_uses_a_private_environment_and_reads_quoted_args(){
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        let sys=system_dir().unwrap();
        assert_eq!(launch_gui(&sys.join("where.exe"),&["where.exe"],CREATE_NO_WINDOW,u32::MAX),Ok(0));
        assert!(launch_gui(&sys.join("where.exe"),&["bad\"arg"],CREATE_NO_WINDOW,200).is_err());
    }
    #[test]
    fn installed_wsl_which_prints_install_help_must_not_be_reinstalled(){
        let msg="Default Version: 2\nWSL1 is not supported with your current machine configuration.\nWSL2 is unable to start since virtualization is not enabled on this machine.\nEnable Virtual Machine Platform by running: wsl.exe --install --no-distribution\nhttps://aka.ms/enablevirtualization";
        let mut f=Facts{winget:true,..Default::default()};
        f.evaluate_wsl(true,msg,Some([3,0,5]),true);
        assert!(f.reboot && !f.wsl && !f.missing);
        assert_eq!(f.next().0,"manual");
        f.evaluate_wsl(true,msg,Some([3,0,5]),false);
        assert!(!f.reboot && !f.missing && !f.wsl);
        assert_eq!(f.next().0,"manual");
        f.evaluate_wsl(true,"Default Version: 2\nWSL1 is not supported",Some([3,0,5]),false);
        assert_eq!(f.next().0,"docker_install");
    }
    #[test]
    fn localized_output_does_not_confuse_distro_with_subsystem(){
        let status="尚未安装适用于 Linux 的 Windows 子系统。请运行 wsl.exe --install。\r\n";
        let bytes:Vec<u8>=status.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(absent(&decode(&bytes)));
        assert!(absent(&decode(&[&[0xff,0xfe][..],&bytes].concat())));
        assert!(absent("Windows Subsystem for Linux is not installed."));
        assert!(!absent("Windows Subsystem for Linux has no installed distributions. wsl.exe --install"));
        assert!(!absent("适用于 Linux 的 Windows 子系统没有已安装的分发版。wsl --install"));
        assert_eq!(version("WSL 版本: 2.6.3.0\r\n内核版本: 6.6.0.1"),Some([2,6,3]));
        assert_eq!(version("WSL version: 2.1.5.0\nKernel version: 5.10.0"),Some([2,1,5]));
        assert_eq!(version("Windows version: 10.0.26200"),None);
    }
    #[test]
    fn fixed_installers_do_not_inherit_default_license_switches(){
        assert_eq!(WSL_ARGS,"--install --no-distribution");
        let args=DOCKER_ARGS.join(" ");
        assert!(args.contains("--id Docker.DockerDesktop --exact --source winget"));
        assert!(args.contains("--interactive --no-upgrade --override install --user --backend=wsl-2"));
        for flag in ["--accept","--quiet","--silent","--allow-reboot","--force","--ignore-security-hash"] {
            assert!(!args.contains(flag));
        }
        assert!(perform("docker_install --silent").is_err());
    }
    #[test]
    fn decisions_use_live_engine_first_and_never_reinstall_an_existing_app(){
        let mut f=Facts::default();
        assert_eq!(f.next().0,"manual");
        f.missing=true;
        assert_eq!(f.next().0,"wsl_install");
        f.missing=false;f.version=Some([1,9,9]);
        assert_eq!(f.next().0,"manual");
        f.version=Some([2,1,5]);f.wsl=true;
        assert_eq!(f.next().0,"manual");
        f.winget=true;
        assert_eq!(f.next().0,"docker_install");
        f.reboot=true;
        assert_eq!(f.next().0,"manual");
        f.reboot=false;f.installed=true;
        assert_eq!(f.next().0,"manual");
        f.gui=true;f.late=true;
        assert_eq!(f.next().0,"docker_start");
        f.engine=true;
        assert_eq!(f.next().1,crate::docker::SLOW);
        f.engine=false;f.late=false;f.compose=true;
        assert_eq!(f.next().0,"docker_start");
        f.launched=true;
        assert_eq!(f.next().0,"manual");
        assert_eq!(f.value()["starting"],true);
        f.denied=true;
        assert_eq!(f.value()["starting"],false);
        f.denied=false;
        f.engine=true;f.wsl=false;f.reboot=true;
        assert_eq!(f.next().0,"ready");
    }
    #[test]
    fn duplicate_preparation_is_blocked_without_invoking_installers(){
        let lock=guard().unwrap();
        assert!(busy());
        assert!(guard().is_err());
        drop(lock);
        assert!(!busy());
    }
}
