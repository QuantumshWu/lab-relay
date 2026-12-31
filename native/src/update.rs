//! Updates from the owner's public GitHub releases. Only a program that carries the
//! owner's signature replaces this one. Never accept an arbitrary URL, command,
//! destination or image name from the feed.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};
use crate::os::{self,install,signed};

type Res<T> = Result<T,String>;
pub(crate) const VERSION:&str = env!("CARGO_PKG_VERSION");
/// Where releases come from, and the RSA-3072 key that signs every one of them.
const REPO:&str = "QuantumshWu/lab-relay";
const KEY:&str = "2wIpJqRKjfzgZKFha5jU0msqHwiL-i2cRfU7WhYSKQxH9cwUc8alhTSSCe4ARJNufjqmWbTNFoPRpEIFF5k2GtmE9xO0sWBj3GotbeoOhVLjhBhs79mAto2v-r7_5yvI9sKkYV8jwyQQ4r_u4nMYbSWXLbHrXp41iX2ddkNDsOwVW-94bipll7H4DjkS8ga9kvTlGq3hJFnvzq4jL8rNCJNEwPA7W5lkqMotkocnOxU72WHqiDgU1rNLmEVpYIv3V1prvBRgrSIwnmR-n4b8CNCrg8kaOsrePgzU_zh82ItmEt1JbIp-HZObltfY1qfyLViUBvhPdLi14C0JVViilYP6EGOlja3LOqd3NTy9QPe7uCzSHv08A66bN1gSk0rGpZKhFL8Xh6Aeq73ojkk1bCBCDutuU9HITpwg7BNkIGCL1RaMayoEQ6U4V5T-NBCR2XywH6kM2fJm7g76kcclkFxtDPMBpDTkqqeFfwHj7x_erD3ySAtK16Bs8uC6HJL1";
const MAX_EXE:u64 = 128 * 1024 * 1024;
const MAX_META:u64 = 16 * 1024;
const INVALID:&str = "发布清单格式或来源不正确。";
pub(crate) const DISK:&str = "更新文件读写失败。请检查本机权限和可用空间。";
const NETWORK:&str = "连不上 GitHub 的发布页。请检查网络或代理，稍后重试。";
const ABSENT:&str = "GitHub 上最新的发布里还没有这台电脑用的文件，请过些时候再检查。";

struct Channel { repo:String, modulus:Vec<u8>, auto:bool }
impl Channel {
    fn parse(input:&Value)->Res<Self>{
        let repo=input["repo"].as_str().ok_or("请使用 owner/repo 格式。")?;
        let (owner,name)=repo.split_once('/').ok_or("请使用 owner/repo 格式。")?;
        if !(1..=39).contains(&owner.len()) || owner.starts_with('-') || owner.ends_with('-') ||
            !owner.bytes().all(|b| b.is_ascii_alphanumeric() || b==b'-') ||
            !(1..=100).contains(&name.len()) || matches!(name,"."|"..") ||
            !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
            return Err("仅支持 GitHub 公开仓库的 owner/repo 名称，不能使用网址。".into())
        }
        let modulus=B64.decode(input["publicKey"].as_str().unwrap_or_default())
            .map_err(|_|"渠道公钥编码无效。")?;
        if modulus.len()!=384 || modulus[0]<128 || modulus[383] & 1 != 1 {
            return Err("请输入发布者提供的 RSA-3072 公钥模数。".into())
        }
        let auto=input["auto"].as_bool().unwrap_or(false);
        Ok(Self{repo:repo.to_owned(),modulus,auto})
    }
    fn info(&self)->Value{
        json!({"repo":self.repo,"auto":self.auto,
            "fingerprint":format!("{:X}",Sha256::digest(&self.modulus))})
    }
    fn save(&self,path:&Path)->Res<()>{
        let config = json!({"repo":self.repo,"publicKey":B64.encode(&self.modulus),"auto":self.auto});
        let tmp=path.with_extension(format!("{}-{}.part",std::process::id(),stamp()));
        write_new(&tmp,config.to_string().as_bytes())?;
        if fs::rename(&tmp,path).is_err(){
            let _=fs::remove_file(tmp);
            return Err(DISK.into())
        }
        Ok(())
    }
    fn load(path:&Path)->Res<Self>{
        let mut file=File::open(path).map_err(|_|"请先导入实验室发布渠道。")?.take(MAX_META);
        let mut buf=Vec::new();
        file.read_to_end(&mut buf).map_err(|_|DISK)?;
        Self::parse(&serde_json::from_slice(&buf).map_err(|_|"本机渠道配置已损坏，请重新导入。")?)
    }
}

fn official()->Res<Channel>{Channel::parse(&json!({"repo":REPO,"publicKey":KEY}))}
pub(crate) fn stamp()->u128 {SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()}
pub(crate) fn write_new(path:&Path,bytes:&[u8])->Res<()>{
    let mut out=File::create_new(path).map_err(|_|DISK)?;
    out.write_all(bytes).and_then(|_|out.sync_all()).map_err(|_|DISK.into())
}

pub(crate) fn parts(version:&str)->Res<[u32;3]>{
    let mut out=[0;3];
    let mut pieces=version.split('.');
    for n in &mut out {
        let text=pieces.next().ok_or(INVALID)?;
        if text.len()>6 || text.is_empty() || (text.len()>1 && text.starts_with('0')) ||
            !text.bytes().all(|b|b.is_ascii_digit()) {return Err(INVALID.into())}
        *n=text.parse().map_err(|_|INVALID)?;
    }
    if pieces.next().is_some(){return Err(INVALID.into())}
    Ok(out)
}

/// Whether this version is a later one than the program that asks.
pub(crate) fn later(version:&str)->bool{parts(version).ok().zip(parts(VERSION).ok()).is_some_and(|(v,own)|v>own)}

struct Release { version:String, size:u64, hash:String, newer:bool }
impl Release {
    fn verify(channel:&Channel,m:&Value)->Res<Self>{
        let version=m["version"].as_str().ok_or(INVALID)?;
        let size=m["size"].as_u64().ok_or(INVALID)?;
        let hash=m["sha256"].as_str().ok_or(INVALID)?;
        if m["format"]!="LabTwin-release-v1" || m["repo"]!=channel.repo ||
            !(2..=MAX_EXE).contains(&size) || hash.len()!=64 ||
            !hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err(INVALID.into())
        }
        let candidate=parts(version)?;
        let signature=B64.decode(m["signature"].as_str().ok_or(INVALID)?).map_err(|_|INVALID)?;
        let payload=format!("LabTwin-release-v1\n{}\n{version}\n{}\n{size}\n{hash}\n",channel.repo,install::PACKAGE);
        if !signed(&channel.modulus,payload.as_bytes(),&signature){
            return Err("发布者签名校验失败。已拒绝此版本。".into())
        }
        let installed=parts(VERSION)?;
        if candidate<installed {return Err(format!("GitHub 上的最新版是 v{version}，低于当前的 v{VERSION}，不会降级。"))}
        Ok(Self{version:version.to_owned(),size,hash:hash.to_owned(),newer:candidate>installed})
    }
    fn check_image(&self,bytes:&[u8])->Res<()>{
        if !self.newer || !install::genuine(bytes) || self.size!=bytes.len() as u64 ||
            self.hash!=format!("{:x}",Sha256::digest(bytes)) {
            return Err("版本、文件长度或 SHA-256 未匹配。已拒绝下载文件。".into())
        }
        Ok(())
    }
}

/// "host:port" as an address. Nothing else is accepted.
#[cfg(any(test,not(target_os="linux")))]
pub(crate) fn proxy_url(server:&str)->Option<String>{
    let (host,port)=server.split_once(':')?;
    let port=port.parse::<u16>().ok().filter(|n|*n>0)?;
    (!host.is_empty() && host.bytes().all(|b|b.is_ascii_alphanumeric() || b"-.".contains(&b)))
        .then(||format!("http://{host}:{port}"))
}

// Use the curl of the system only, skipping the user's curlrc. The proxy of this account applies. Never pass flags from IPC or
// publish personal data. A hard read cap applies even if Content-Length is absent.
fn fetch(url:&str,limit:u64)->Res<Vec<u8>>{
    let mut command=os::curl().ok_or(NETWORK)?;
    command.args(["-q","--silent","--show-error","--fail","--location","--max-redirs","4","--proto","=https",
            "--proto-redir","=https","--connect-timeout","10","--speed-limit","1000","--speed-time","30","--max-time",
            if limit<=MAX_SKILLS {"25"} else {"600"},"--max-filesize"])
        .arg(limit.to_string()).arg("--url").arg(url)
        .stdin(Stdio::null()).stderr(Stdio::piped()).stdout(Stdio::piped());
    let proxies:Vec<_>=["HTTPS_PROXY","ALL_PROXY"].into_iter()
        .filter_map(|key|Some((key,std::env::var(key).ok().filter(|v|!v.is_empty())?))).collect();
    if proxies.is_empty(){command.envs(os::proxy().map(|p|("HTTPS_PROXY",p)));}else{command.envs(proxies);}
    let mut process=command.spawn().map_err(|_|"无法调用系统自带的 curl，请检查系统组件。")?;
    let mut data=Vec::new();
    let result=process.stdout.take().ok_or(NETWORK)?.take(limit+1).read_to_end(&mut data);
    if result.is_err() || data.len() as u64>limit {
        let _=process.kill(); let _=process.wait();
        return Err(NETWORK.into());
    }
    let mut said=String::new();
    if let Some(text)=process.stderr.take(){let _=text.take(4096).read_to_string(&mut said);}
    // The exit code of a missing file is another one with HTTP/2, the words are the same everywhere.
    if !process.wait().map_err(|_|NETWORK)?.success(){return Err(if said.contains("returned error: 404"){ABSENT}else{NETWORK}.into())}
    Ok(data)
}

fn check(channel:&Channel,save:bool,args:&Value,base:&Path)->Res<Value>{
    let repo = &channel.repo;
    let meta=fetch(&format!("https://github.com/{repo}/releases/latest/download/{}",install::FEED),MAX_META)?;
    let release=Release::verify(channel,&serde_json::from_slice(&meta).map_err(|_|INVALID)?)?;
    let v=&release.version;
    if !release.newer {
        return Ok(json!({"version":v,"available":false,"detail":format!("当前 v{VERSION} 已是最新版本。")}));
    }
    if !save {
        return Ok(json!({"version":v,"available":true,"detail":format!("发现新版本 v{v}，已验证发布者签名。"),
            "team":cfg!(labtwin_team),"file":install::renamed(v)}));
    }
    let _lock=super::jobs::operation_lock()?;
    if let Some(expected) = args.get("version").and_then(Value::as_str)
        && expected!=v {return Err("渠道最新版本发生变化，请重新检查。".into())}
    let bytes=fetch(&format!("https://github.com/{repo}/releases/download/v{v}/{}",install::PACKAGE),release.size)?;
    release.check_image(&bytes)?;
    if let Ok(next)=install::replace(&bytes,v){
        if !install::restart(&next){return Err("新版已就位。请关闭窗口，再重新打开 LabTwin。".into())}
        return Ok(json!({"version":v,"installed":true}))
    }
    let updates=base.join("updates");
    fs::create_dir_all(&updates).map_err(|_|DISK)?;
    let dir=updates.join(format!("v{}-{}",v,stamp()));
    fs::create_dir(&dir).map_err(|_|DISK)?;
    let path=install::keep(&dir,v,&bytes)?;
    let mut detail="没有权限替换当前程序。新版已核对签名，请用打开的文件夹里的程序替换它。";
    if super::open(&dir.to_string_lossy()).is_err(){
        detail="文件已验证，文件夹没有打开。请按保存路径自行打开。";
    }
    Ok(json!({"version":v,"available":true,"detail":detail,"path":path}))
}

const MAX_SKILLS:u64=262144;
const TASKS:[&str;6]=["deploy","health","knowledge","migrate","repair","upgrade"];

fn skill_path(base:&Path,ch:&Channel)->PathBuf {
    let id=Sha256::new().chain_update(ch.repo.as_bytes()).chain_update(&ch.modulus).finalize();
    base.join(format!("skills-{id:x}.json"))
}
fn verify_skills(ch:&Channel,bytes:&[u8])->Res<(u64,Value)>{
    if bytes.len()>MAX_SKILLS as usize{return Err(INVALID.into())}
    let pack:Value=serde_json::from_slice(bytes).map_err(|_|INVALID)?;
    let n=pack["revision"].as_u64().ok_or(INVALID)?;
    if pack["format"]!="LabTwin-skills-v1" || pack["repo"]!=ch.repo ||
        !(1..=9_007_199_254_740_991).contains(&n) ||
        pack["skills"].as_object().is_none_or(|m|m.len()!=TASKS.len()) {return Err(INVALID.into())}
    let mut message=format!("LabTwin-skills-v1\n{}\n{n}\n",ch.repo);
    for name in TASKS {
        let text=pack["skills"][name].as_str().ok_or(INVALID)?;
        if text.trim().is_empty() || text.len()>32768 || text.contains('\0'){return Err(INVALID.into())}
        message.push_str(&format!("{name}\n{:x}\n",Sha256::digest(text.as_bytes())));
    }
    let sig=B64.decode(pack["signature"].as_str().ok_or(INVALID)?).map_err(|_|INVALID)?;
    if !signed(&ch.modulus,message.as_bytes(),&sig){return Err("任务技能签名校验失败。".into())}
    Ok((n,pack))
}
fn cached(base:&Path,ch:&Channel)->Res<Option<(u64,Value)>>{
    let path=skill_path(base,ch);
    if !path.try_exists().map_err(|_|DISK)?{return Ok(None)}
    let mut bytes=Vec::new();
    File::open(path).and_then(|file|file.take(MAX_SKILLS+1).read_to_end(&mut bytes)).map_err(|_|DISK)?;
    verify_skills(ch,&bytes).map(Some)
}
fn install_skills(base:&Path,ch:&Channel,bytes:&[u8])->Res<Value>{
    let (revision,pack)=verify_skills(ch,bytes)?;
    let path=skill_path(base,ch);
    let lock=fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(path.with_extension("lock")).map_err(|_|DISK)?;
    lock.try_lock().map_err(|_|"另一个窗口正在更新任务技能，请稍后重试。")?;
    if let Some((previous,prior))=cached(base,ch)? {
        if revision<previous || (revision==previous && pack["skills"]!=prior["skills"]){
            return Err("任务技能修订号必须递增，已保留当前版本。".into())
        }
        if revision==previous{return Ok(json!({"revision":revision,"detail":"当前任务技能已经是此修订。"}))}
    }
    let tmp=path.with_extension(format!("{}-{}.part",std::process::id(),stamp()));
    write_new(&tmp,bytes)?;
    if fs::rename(&tmp,path).is_err(){let _=fs::remove_file(tmp);return Err(DISK.into())}
    Ok(json!({"revision":revision,"detail":format!("六份任务技能已通过签名验证，修订 {revision} 从下一次任务开始生效。")}))
}
pub fn skills_update()->Res<Value>{
    let base=super::data()?;
    let path=base.join("update-channel.json");
    let ch=Channel::load(&path)?;
    let bytes=fetch(&format!("https://github.com/{}/releases/latest/download/labrelay-skills.json",ch.repo),MAX_SKILLS)?;
    if skill_path(&base,&ch)!=skill_path(&base,&Channel::load(&path)?) {return Err("渠道已变化，请重新检查。".into())}
    install_skills(&base,&ch,&bytes)
}
pub fn active_skill(task:&str)->Res<Option<(u64,String)>>{
    if !TASKS.contains(&task){return Ok(None)}
    let base=super::data()?;
    let path=base.join("update-channel.json");
    if !path.try_exists().map_err(|_|DISK)?{return Ok(None)}
    let ch=Channel::load(&path)?;
    Ok(cached(&base,&ch)?.map(|(n,pack)|(n,pack["skills"][task].as_str().unwrap_or_default().to_owned())))
}

pub fn handle(op:&str,args:&Value)->Res<Value>{
    let base=super::data()?;
    let path=base.join("update-channel.json");
    match op {
        "channel" if !path.try_exists().map_err(|_|DISK)?=>Ok(json!({})),
        "channel"=>Ok(Channel::load(&path)?.info()),
        "subscribe"=>{
            let channel=Channel::parse(args)?;
            channel.save(&path)?;
            Ok(channel.info())
        }
        "forget"=>{
            if path.try_exists().map_err(|_|DISK)? { fs::remove_file(path).map_err(|_|DISK)?; }
            Ok(json!({}))
        }
        "checkUpdate"|"installUpdate"=>check(&official()?,op=="installUpdate",args,&base),
        _=>Err("未知的更新操作。".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_skills_are_monotonic_and_channel_scoped(){
        let node=std::process::Command::new("node").arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/release.mjs"))
            .arg("test-vector").output().unwrap();
        assert!(node.status.success());
        let sample:Value=serde_json::from_slice(&node.stdout).unwrap();
        let ch=Channel::parse(&sample["source"]).unwrap();
        let dir=crate::os::temp().join(format!("lr-skills-{}-{}",std::process::id(),stamp()));
        fs::create_dir(&dir).unwrap();
        let one=sample["packs"][0].to_string();
        let two=sample["packs"][1].to_string();
        assert!(cached(&dir,&ch).unwrap().is_none());
        install_skills(&dir,&ch,one.as_bytes()).unwrap();
        install_skills(&dir,&ch,two.as_bytes()).unwrap();
        assert!(install_skills(&dir,&ch,one.as_bytes()).is_err());
        let mut forged=sample["packs"][1].clone();
        forged["skills"]["deploy"]=json!("forged");
        assert!(install_skills(&dir,&ch,forged.to_string().as_bytes()).is_err());
        let mut other=Channel::parse(&sample["source"]).unwrap();
        other.modulus[12]^=2;
        assert!(cached(&dir,&other).unwrap().is_none());
        assert!(verify_skills(&other,two.as_bytes()).is_err());
        assert_eq!(cached(&dir,&ch).unwrap().unwrap().0,2);
        let file=skill_path(&dir,&ch);
        fs::write(&file,forged.to_string()).unwrap();
        assert!(cached(&dir,&ch).is_err());
        fs::remove_file(file.with_extension("lock")).unwrap();
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn built_in_key_is_the_published_one(){
        assert_eq!(official().unwrap().info()["fingerprint"],"13BE065461CCD67E0A38AD5E8F7B857E3C264F9067552FA453E68C82E3987AD0");
    }
    #[test]
    fn only_a_plain_proxy_is_used(){
        assert_eq!(proxy_url("127.0.0.1:7897").as_deref(),Some("http://127.0.0.1:7897"));
        assert_eq!(proxy_url("proxy.example.cn:8080").as_deref(),Some("http://proxy.example.cn:8080"));
        for server in ["","127.0.0.1","127.0.0.1:",":7897","127.0.0.1:0","127.0.0.1:99999","http://127.0.0.1:7897",
            "name@127.0.0.1:7897","[::1]:7897","a b:80"] {
            assert_eq!(proxy_url(server),None,"{server}");
        }
    }
    #[test]
    fn version_and_source_are_strict() {
        assert!(parts("1.10.0").unwrap()>parts("1.2.1").unwrap());
        for v in ["1.0","v1.0.0","01.0.0","1.2.3/other","1.1.0\n","1.2.-3","1.0.0.0"] {assert!(parts(v).is_err())}
        for repo in ["owner/..","host.example/someone/repo","x/y?z","x/y#z","../x","@name/y","a/b\n"] {
            assert!(Channel::parse(&json!({"repo":repo,"publicKey":B64.encode([255;384])})).is_err());
        }
    }
    #[test]
    fn node_signs_labtwin_verifies_tampering_is_rejected(){
        let script=Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/release.mjs");
        let node=std::process::Command::new("node").arg(script).arg("test-vector").output().unwrap();
        assert!(node.status.success());
        let sample:Value=serde_json::from_slice(&node.stdout).unwrap();
        let channel=Channel::parse(&sample["source"]).unwrap();
        let original=&sample["manifest"];
        let valid=Release::verify(&channel,original).unwrap();
        let mut bytes=B64.decode(sample["body"].as_str().unwrap()).unwrap();
        valid.check_image(&bytes).unwrap();
        bytes[4]^=1;
        assert!(valid.check_image(&bytes).is_err());
        for (k,v) in [("size",json!(400)), ("sha256",json!("a".repeat(64))),("version",json!("100.0.0")),
            ("repo",json!("x/y")),("signature",json!(B64.encode([0;384])))] {
            let mut modified=original.clone();
            modified[k]=v;
            assert!(Release::verify(&channel,&modified).is_err());
        }
    }
}
