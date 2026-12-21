//! One release, one immutable GHCR manifest. No build context, mutable
//! channel sidecar or compiler archive is accepted from the user's profile.
use std::{fs,path::{Path,PathBuf}};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
pub const REPOSITORY:&str="ghcr.io/quantumshwu/labrelay-hermes-feishu";
pub const TAG:&str="ghcr.io/quantumshwu/labrelay-hermes-feishu:1.0.4-2.0.1-r12";
pub const LABEL:&str="a5fc9d94c278810f17e7614490911c6af5d57af1f9254c3573f97750216d8bc8";
pub const TAR:&str="labtwin-linux-amd64-r12.tar";
const CHANNEL:&[u8]=include_bytes!("../../assets/image/channel.json");
type Res<T> = Result<T,String>;
const BAD:&str="本版统一镜像清单无效，请使用完整发布版。";
#[derive(Debug,serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Channel{
    pub repository:String,
    pub digest:String,
    pub config:String,
    pub archive_hash:String,
    pub bytes:u64,
}
fn sha(value:&str)->bool{
    value.len()==64 && value.bytes().all(|v|v.is_ascii_digit()||(b'a'..=b'f').contains(&v))
}
fn parse(raw:&[u8])->Res<Channel>{
    let item:Channel=serde_json::from_slice(raw).map_err(|_|BAD)?;
    if item.repository!=REPOSITORY||!item.digest.strip_prefix("sha256:").is_some_and(sha)
        ||!item.config.strip_prefix("sha256:").is_some_and(sha)||!sha(&item.archive_hash)
        ||item.bytes==0 || item.bytes>10_000_000_000{return Err(BAD.into())}
    Ok(item)
}
pub fn channel()->Res<Channel>{parse(CHANNEL)}
pub fn registry()->Res<String>{Ok(format!("{REPOSITORY}@{}",channel()?.digest))}
fn clean(p:&Path)->bool{
    use std::os::windows::fs::MetadataExt;
    p.is_absolute()&&!p.to_string_lossy().starts_with(r"\\")&&p.ancestors().all(|q|
      fs::symlink_metadata(q).map(|m|m.file_attributes()&0x400==0).unwrap_or_else(|e|e.kind()==std::io::ErrorKind::NotFound))
}
pub fn archive()->Option<PathBuf>{
    let exe=std::env::current_exe().ok()?;
    [exe.with_file_name(TAR),crate::data().ok()?.join("images").join(TAR)]
        .into_iter().find(|p|clean(p)&&p.is_file())
}
pub fn verify_file(path:&Path)->Res<()>{
    let mut file=fs::File::open(path).map_err(|_|"无法读取本机离线镜像。")?;
    let mut hash=Sha256::new();
    std::io::copy(&mut file,&mut hash).map_err(|_|"无法校验本机离线镜像。")?;
    if format!("{:x}",hash.finalize())!=channel()?.archive_hash{return Err("离线镜像摘要不匹配。请更换对应版本的文件或移走后联网部署。".into())}
    Ok(())
}
pub fn describe()->Res<Value>{
    let c=channel()?;
    Ok(json!({"tag":TAG,"label":LABEL,"archive":archive(),"archiveName":TAR,"archiveHash":c.archive_hash,
          "registry":registry()?,"digest":c.digest,"config":c.config,"downloadBytes":c.bytes,"compiler":"xelatex","unified":true,
          "teamInvite":cfg!(labtwin_team)}))
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn release_pins_are_closed(){
        let c=channel().unwrap();
        assert_eq!(registry().unwrap(),format!("{}@{}",REPOSITORY,c.digest));
        for field in ["repository","digest","config","archive_hash","unexpected"]{
            let mut raw:Value=serde_json::from_slice(CHANNEL).unwrap();
            raw[field]=json!("ghcr.io/untrusted/image:latest");
            assert!(parse(raw.to_string().as_bytes()).is_err());
        }
        assert!(parse(br#"{}"#).is_err());
    }
    #[test] fn single_image_runs_all_services(){
        let dockerfile=include_str!("../../assets/image/Dockerfile");
        assert!(dockerfile.contains(LABEL)&&dockerfile.contains("io.labtwin.xelatex=\"bundled-v1\""));
        let compose=include_str!("../../assets/runtime/compose.yaml");
        let tags=compose.lines().filter_map(|l|l.trim().strip_prefix("image: ")).collect::<Vec<_>>();
        assert_eq!(tags,vec![TAG,TAG]);
        assert_eq!(TAG.split(':').next().unwrap(),REPOSITORY);
    }
}
