//! Public runtime depot. Only the Dockerfile and checksum-verified public layer
//! ever enter the build context. Never build from the user's instance directory.
use std::{path::{Path,PathBuf},fs,io::Write};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};

pub const TAG:&str="labrelay/hermes-feishu:1.0.4-2.0.1-r1";
pub const LABEL:&str="ae64bff6de31e195696d187514f34f16859ce27915f4bc54637dfc1d7749d968";
pub const TAR_HASH:&str="833faad8c1e3741933664477a43878eccc2e341f00ff328a553b6626a677216d";
pub const TAR:&str="labrelay-hermes-amd64.tar";
pub const MANIFEST:&str="sha256:dbe67e017550e7d927cc581e4d178729ad66185c7400d7a87f298ca024d8ba48";
const CHANNEL:&[u8]=include_bytes!("../../assets/image/channel.json");
const LAYER:&[u8]=include_bytes!("../../assets/image/overlay.tar.gz");
const DOCKERFILE:&[u8]=include_bytes!("../../assets/image/Dockerfile");
const FILTER:&[u8]=b"**\n!Dockerfile\n!overlay.tar.gz\n";
const FILES:[(&str,&[u8]);3]=[("Dockerfile",DOCKERFILE),("overlay.tar.gz",LAYER),(".dockerignore",FILTER)];
type Res<T> = Result<T,String>;
fn root()->Res<PathBuf>{Ok(crate::data()?.join("images"))}
fn here()->PathBuf{std::env::current_exe().ok().and_then(|f|f.parent().map(Path::to_owned)).unwrap_or_default()}
fn clean(p:&Path)->bool{
    use std::os::windows::fs::MetadataExt;
    p.is_absolute()&&!p.to_string_lossy().starts_with(r"\\")&&p.ancestors().all(|q|
      fs::symlink_metadata(q).map(|m|m.file_attributes()&0x400==0).unwrap_or_else(|e|e.kind()==std::io::ErrorKind::NotFound))
}
pub fn context()->Res<PathBuf>{
    let mut h=Sha256::new();
    for (_,b) in FILES{h.update(b)}
    Ok(root()?.join(format!("{:x}",h.finalize())))
}
pub fn stage()->Res<PathBuf>{
    let ctx=context()?;
    if !clean(&ctx){return Err("镜像构建目录不能包含链接。".into())}
    fs::create_dir_all(&ctx).map_err(|_|"无法准备镜像构建目录。")?;
    for (name,content) in FILES{
        let path=ctx.join(name);
        if !clean(&path){return Err("构建文件包含链接。".into())}
        if !path.exists(){
            let mut file=fs::File::create_new(&path).map_err(|_|"无法写入公共镜像材料。")?;
            file.write_all(content).and_then(|_|file.sync_all()).map_err(|_|"镜像材料写入失败。")?
        }
        if fs::metadata(&path).map(|m|m.len()).ok()!=Some(content.len() as u64)||fs::read(&path).ok().as_deref()!=Some(content){
            return Err(format!("公共镜像材料 {name} 已变化。请移走改动后重试。"))
        }
    }
    if fs::read_dir(&ctx).map_err(|_|"无法核对镜像构建目录。")?.count()!=FILES.len(){
        return Err("公共镜像目录含多余文件。为避免将私人资料发送给 Docker，请先核对目录。".into())
    }
    Ok(ctx)
}
pub fn archive()->Option<PathBuf>{
    [here().join(TAR),root().ok()?.join(TAR)].into_iter().find(|p|clean(p)&&p.is_file())
}
pub fn verify_file(path:&Path)->Res<()>{
    let mut file=fs::File::open(path).map_err(|_|"无法读取本机离线镜像。")?;
    let mut hash=Sha256::new();
    std::io::copy(&mut file,&mut hash).map_err(|_|"无法校验本机镜像。")?;
    if format!("{:x}",hash.finalize())!=TAR_HASH{return Err("离线镜像摘要不匹配。请更换为对应版本的完整文件。".into())}
    Ok(())
}
fn valid_repo(v:&str)->bool{
    let Some(body)=v.strip_prefix("ghcr.io/")else{return false};
    (2..=5).contains(&body.split('/').count())&&v.len()<=195&&body.split('/').all(|part|
        part.bytes().next().is_some_and(|c|c.is_ascii_lowercase()||c.is_ascii_digit())&&
        part.bytes().all(|c|c.is_ascii_lowercase()||c.is_ascii_digit()||b"-_.".contains(&c)))
}
fn parse_registry(raw:&[u8],external:bool)->Res<Option<String>>{
    let cfg:Value=serde_json::from_slice(raw.strip_prefix(&[239,187,191]).unwrap_or(&raw)).map_err(|_|"镜像渠道不是有效 JSON。")?;
    if !external && cfg==json!({}) {return Ok(None)}
    if cfg.as_object().map(|o|o.len())!=Some(2){return Err("镜像渠道只接受仓库和固定摘要。".into())}
    let repo=cfg["repository"].as_str().unwrap_or_default();
    let digest=cfg["digest"].as_str().unwrap_or_default();
    if !valid_repo(repo)||digest.len()!=71||!digest.starts_with("sha256:")||!digest.as_bytes()[7..].iter().all(|c|c.is_ascii_hexdigit()){
        return Err("镜像渠道须为 GHCR 仓库及指定 SHA-256 摘要。".into())
    }
    if external&&digest!=MANIFEST{return Err("外部渠道的镜像摘要与本版 EXE 未匹配，未下载。".into())}
    Ok(Some(format!("{repo}@{digest}")))
}
pub fn registry()->Res<Option<String>>{
    // A published build pins its channel at compile time. A sibling file for
    // an unconfigured build can only mirror the exact release manifest.
    if let Some(v)=parse_registry(CHANNEL,false)? {return Ok(Some(v))}
    let path=here().join("LabRelay.image.json");
    if !path.exists(){return Ok(None)}
    if !clean(&path)||fs::metadata(&path).map(|m|m.len()).unwrap_or(u64::MAX)>2048{return Err("镜像渠道文件无效。".into())}
    let raw=fs::read(path).map_err(|_|"镜像渠道无法读取。")?;
    parse_registry(&raw,true)
}
pub fn describe()->Res<Value>{
    Ok(json!({"tag":TAG,"label":LABEL,"archive":archive(),"archiveHash":TAR_HASH,
        "registry":registry()?,"context":context()?}))
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn untrusted_channels_cannot_change_the_image(){
        let doc=|digest:&str|json!({"repository":"ghcr.io/lab/shared","digest":digest}).to_string();
        assert!(parse_registry(doc(MANIFEST).as_bytes(),true).unwrap().unwrap().ends_with(MANIFEST));
        assert!(parse_registry(doc(&format!("sha256:{}","0".repeat(64))).as_bytes(),true).is_err());
        assert!(parse_registry(b"{}",true).is_err());
        assert!(parse_registry(CHANNEL,false).is_ok());
        assert!(parse_registry(doc("latest").as_bytes(),false).is_err());
    }
    #[test]
    fn no_commands_tags_or_arbitrary_registry(){
        assert!(valid_repo("ghcr.io/lab/team-image"));
        for bad in ["lab/image","localhost:8000/a/b","ghcr.io/me/../image","ghcr.io/lab/x:latest","ghcr.io/lab/x;exit","ghcr.io/lab/x'"]{
            assert!(!valid_repo(bad));
        }
        assert!(std::str::from_utf8(DOCKERFILE).unwrap().contains(LABEL));
        assert!(include_str!("../../assets/runtime/compose.yaml").contains(TAG));
    }
}
