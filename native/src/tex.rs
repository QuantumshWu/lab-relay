//! Use the shared image for a fresh networkless, read-only compiler container.
//! No robot state, workspace, token or host path is mounted.
use super::{cli,executable,captured,Capture,Res,inspect_runtime,prepare_image};
use base64::{engine::general_purpose::STANDARD,Engine};
use std::{io::Write,process::{Command,Stdio},thread};
const IO:&str=concat!("没有能用上本机的镜像。请检查 ",crate::os::docker::engine!(),"。");
fn call(cmd:&mut Command,input:Vec<u8>,max:usize,limit:u64)->Res<Capture>{
    let (r,mut w)=std::io::pipe().map_err(|_|IO)?;
    thread::spawn(move||{let _=w.write_all(&input);});
    captured(cmd,limit,Stdio::from(r),max)
}
pub fn compile(source:&str)->Res<String>{
    if source.len()>150_000||source.trim().is_empty()||source.contains('\0'){return Err("LaTeX 源文件无效或超过 150 KB。".into())}
    let exe=executable().ok_or(IO)?;
    let image=match inspect_runtime(&exe,crate::image::TAG)?{
        Some(id)=>id,
        None=>{
            prepare_image(|_|Ok(()))?;
            inspect_runtime(&exe,crate::image::TAG)?.ok_or(IO)?
        }
    };
    let result=call(cli(&exe).args(["run","--rm","-i","--pull","never","--network=none",
        "--read-only","--cap-drop=ALL","--security-opt=no-new-privileges","--user=65534:65534",
        "--tmpfs","/tmp:rw,nosuid,nodev,noexec,size=192m,mode=1777","--workdir=/tmp",
        "--memory=1g","--cpus=2","--pids-limit=96","--ulimit","fsize=16000000:16000000",
        "--entrypoint=/usr/bin/timeout",&image,"-k","2","135","/bin/sh","/opt/labrelay/tex/compile.sh"]),
        source.as_bytes().to_vec(),4_000_000,155)?;
    if !result.success()||result.truncated{
        let cause=result.err.lines().filter(|s|s.starts_with("./main.tex:")||s.starts_with("main.tex:")||s.starts_with("!")
            ||s.starts_with("PDF exceeds")||s.starts_with("Undefined references")).take(2).collect::<Vec<_>>().join(" ");
        return Err(format!("XeLaTeX 编译失败。请核实命令、引用和字体或精简篇幅。{}",cause.chars().take(310).collect::<String>()))
    }
    let bytes=STANDARD.decode(result.out.trim()).map_err(|_|IO)?;
    if !bytes.starts_with(b"%PDF-")||!bytes.ends_with(b"%%EOF\n")&&!bytes.ends_with(b"%%EOF"){return Err("编译器没有生成完整 PDF。".into())}
    Ok(result.out.trim().to_owned())
}
