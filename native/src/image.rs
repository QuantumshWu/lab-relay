//! One release, one immutable GHCR image for both kinds of processors. No build context, mutable
//! channel sidecar or compiler archive is accepted from the user's profile.
use std::{fs,path::{Path,PathBuf}};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
const REPOSITORY:&str="ghcr.io/quantumshwu/labrelay-hermes-feishu";
/// A trial can run on an image that was built on this PC. Its name is given while the program is built, and a release takes none.
const TRIAL:Option<&str>=option_env!("LABTWIN_TRIAL_IMAGE");
const _:()=assert!(TRIAL.is_none()||cfg!(debug_assertions),"A release runs on the published image");
pub const TAG:&str=match TRIAL{Some(tag)=>tag,None=>"ghcr.io/quantumshwu/labrelay-hermes-feishu:2.0.0-r1"};
const CHANNEL:&[u8]=include_bytes!("../../assets/image/channel.json");
type Res<T> = Result<T,String>;
const BAD:&str="这个程序里的镜像清单无效，请从发布页重新下载 LabTwin。";
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Channel{repository:String,digest:String,amd64:Build,arm64:Build}
/// The part for one kind of processor.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Build{manifest:String,config:String,bytes:u64,archive_hash:String}
impl Channel{
    fn build(&self,arch:&str)->Res<&Build>{
        match arch{"amd64"=>Ok(&self.amd64),"arm64"=>Ok(&self.arm64),_=>Err("LabTwin 没有适合这台电脑处理器的运行镜像。".into())}
    }
}
fn sha(value:&str)->bool{
    value.len()==64 && value.bytes().all(|v|v.is_ascii_digit()||(b'a'..=b'f').contains(&v))
}
fn parse(raw:&[u8])->Res<Channel>{
    let item:Channel=serde_json::from_slice(raw).map_err(|_|BAD)?;
    let pinned=|v:&str|v.strip_prefix("sha256:").is_some_and(sha);
    if item.repository!=REPOSITORY||!pinned(&item.digest)||[&item.amd64,&item.arm64].iter().any(|b|!pinned(&b.manifest)||!pinned(&b.config)
        ||!sha(&b.archive_hash)||b.bytes==0||b.bytes>10_000_000_000){return Err(BAD.into())}
    Ok(item)
}
fn channel()->Res<Channel>{parse(CHANNEL)}
/// Whether an image that Docker has is the one of this version. Docker calls it by its index, its manifest or its
/// configuration, depending on its store and on the way the image came here.
pub fn ours(id:&str,arch:&str)->Res<bool>{
    let c=channel()?;
    let b=c.build(arch)?;
    Ok(TRIAL.is_some()||[&c.digest,&b.manifest,&b.config].iter().any(|own|*own==id))
}
pub fn bytes(arch:&str)->Res<u64>{Ok(channel()?.build(arch)?.bytes)}
pub fn registry()->Res<String>{Ok(format!("{REPOSITORY}@{}",channel()?.digest))}
fn clean(p:&Path)->bool{crate::os::plain(p)&&p.ancestors().all(|q|crate::workspace::check_link(q).is_ok())}
fn file(arch:&str)->String{format!("labtwin-linux-{arch}-{}.tar",TAG.rsplit(':').next().unwrap_or_default())}
pub fn archive(arch:&str)->Option<PathBuf>{
    [crate::os::own()?.join(file(arch)),crate::data().ok()?.join("images").join(file(arch))]
        .into_iter().find(|p|clean(p)&&p.is_file())
}
pub fn verify_file(path:&Path,arch:&str)->Res<()>{
    let mut file=fs::File::open(path).map_err(|_|"无法读取本机离线镜像。")?;
    let mut hash=Sha256::new();
    std::io::copy(&mut file,&mut hash).map_err(|_|"无法校验本机离线镜像。")?;
    if format!("{:x}",hash.finalize())!=channel()?.build(arch)?.archive_hash{return Err("离线镜像摘要不匹配。请更换对应版本的文件或移走后联网部署。".into())}
    Ok(())
}
pub fn describe(arch:&str)->Res<Value>{
    let c=channel()?;
    let b=c.build(arch)?;
    Ok(json!({"tag":TAG,"archive":archive(arch),"archiveName":file(arch),"archiveHash":b.archive_hash,
          "registry":registry()?,"digest":c.digest,"config":b.config,"downloadBytes":b.bytes,"teamInvite":cfg!(labtwin_team)}))
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn release_pins_are_closed(){
        let c=channel().unwrap();
        assert_eq!(registry().unwrap(),format!("{}@{}",REPOSITORY,c.digest));
        for field in ["repository","digest","unexpected"]{
            let mut raw:Value=serde_json::from_slice(CHANNEL).unwrap();
            raw[field]=json!("ghcr.io/untrusted/image:latest");
            assert!(parse(raw.to_string().as_bytes()).is_err());
        }
        for field in ["manifest","config","archive_hash","unexpected"]{
            let mut raw:Value=serde_json::from_slice(CHANNEL).unwrap();
            raw["arm64"][field]=json!("ghcr.io/untrusted/image:latest");
            assert!(parse(raw.to_string().as_bytes()).is_err());
        }
        assert!(parse(br#"{}"#).is_err());
    }
    #[test] fn an_image_is_known_by_its_content_for_this_processor(){
        let raw=json!({"repository":REPOSITORY,"digest":format!("sha256:{}","1".repeat(64)),
            "amd64":{"manifest":format!("sha256:{}","2".repeat(64)),"config":format!("sha256:{}","3".repeat(64)),"bytes":1,"archive_hash":"4".repeat(64)},
            "arm64":{"manifest":format!("sha256:{}","5".repeat(64)),"config":format!("sha256:{}","6".repeat(64)),"bytes":1,"archive_hash":"7".repeat(64)}});
        let c=parse(raw.to_string().as_bytes()).unwrap();
        assert!(c.build("arm64").unwrap().config.ends_with('6')&&c.build("riscv64").is_err());
        let own=channel().unwrap();
        for id in [&own.digest,&own.amd64.manifest,&own.amd64.config]{assert!(ours(id,"amd64").unwrap())}
        assert!(!ours(&format!("sha256:{}","a".repeat(64)),"amd64").unwrap());
        assert!(archive("amd64").is_none()&&file("arm64")=="labtwin-linux-arm64-2.0.0-r1.tar");
    }
    #[test] fn single_image_runs_all_services(){
        let compose=include_str!("../../assets/runtime/compose.yaml");
        let tags=compose.lines().filter_map(|l|l.trim().strip_prefix("image: ")).collect::<Vec<_>>();
        assert_eq!(tags,vec![TAG,TAG]);
        assert_eq!(TAG.split(':').next().unwrap(),REPOSITORY);
    }
}
