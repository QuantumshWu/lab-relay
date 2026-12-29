//! Only LabTwin's tagged images, of this version and of earlier ones, on the Docker Desktop engine.
//! Never run Compose in an instance directory or remove anything by image ID.
use super::{cli, engine, executable, hidden, Res, NOT_INSTALLED};
use crate::workspace;
use serde_json::{json, Value};
use std::{collections::{BTreeMap, BTreeSet}, fs, io::Read, path::Path};

const REPO: &str = "labrelay/hermes-feishu:";
const OLD_COMPILER:&str="labtwin/xelatex:1";
const CHANNEL:&str="ghcr.io/quantumshwu/labrelay-hermes-feishu:";
const CHANGED: &str = "镜像标签或内容已变化，请刷新后重新选择。";
const CHECK: &str = "无法完整核对本机镜像和容器，请刷新后再试。";
const LOCAL: &str = "无法核对本机实例的镜像声明，请检查实例目录。";
const INSPECT: &str = concat!(
    r#"{{.Id}}|{{.Size}}|{{index .Config.Labels "org.opencontainers.image.title"}}|"#,
    r#"{{index .Config.Labels "org.opencontainers.image.version"}}|{{json .RepoTags}}|{{json .RepoDigests}}|"#
);

struct Image {
    id: String,
    bytes: u64,
    ids: BTreeSet<String>,
    refs: BTreeSet<String>,
    users: BTreeSet<String>,
}

fn hex_id(s: &str) -> bool {
    s.len()==64 && s.bytes().all(|b|b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn digest(s: &str) -> Option<&str> {
    let s=s.strip_prefix("sha256:").unwrap_or(s);
    hex_id(s).then_some(s)
}
fn official(tag: &str) -> bool {
    if tag==OLD_COMPILER{return true}
    fn digits(s:&str)->bool{!s.is_empty() && s.bytes().all(|b|b.is_ascii_digit())}
    fn version(s:&str)->bool{s.split('.').count()==3 && s.split('.').all(digits)}
    let Some(s)=tag.strip_prefix(CHANNEL).or_else(||tag.strip_prefix(REPO)).filter(|s|s.len()<=128) else{return false};
    // Up to 1.7.13 the versions of two programs stood in the name.
    let Some((versions,release))=s.split_once("-r") else{return false};
    digits(release) && versions.split('-').count()<=2 && versions.split('-').all(version)
}
fn output(exe:&Path,args:&[&str])->Res<String>{
    let result=hidden(cli(exe).args(args),30)?;
    if !result.success() || result.truncated {return Err(CHECK.into())}
    Ok(result.out)
}
fn tags(exe:&Path)->Res<BTreeMap<String,String>>{
    let raw=output(exe,&["image","ls","--no-trunc","--filter","reference=labrelay/hermes-feishu:*",
                          "--filter","reference=ghcr.io/quantumshwu/labrelay-hermes-feishu:*",
                          "--filter","reference=labtwin/xelatex:1",
                          "--format","{{.Repository}}:{{.Tag}}|{{.ID}}"])?;
    let mut tags=BTreeMap::new();
    for line in raw.lines().filter(|l|!l.is_empty()){
        let (tag,id)=line.split_once('|').ok_or(CHECK)?;
        if official(tag){
            tags.insert(tag.to_owned(),digest(id).ok_or(CHECK)?.to_owned());
        }
    }
    Ok(tags)
}
fn inspect(exe:&Path, tag:&str, listed:&str)->Res<Option<Image>>{
    let raw=output(exe,&["image","inspect","--format",INSPECT,tag])?;
    let parts=raw.trim_end().split('|').collect::<Vec<_>>();
    let [id,size,title,version,aliases,digests,_]=parts.as_slice() else{return Err(CHECK.into())};
    let ours=if tag==OLD_COMPILER{*title=="LabTwin XeLaTeX"}else{
        matches!(*title,"LabTwin"|"LabRelay Hermes Feishu") && tag.strip_prefix(CHANNEL).or_else(||tag.strip_prefix(REPO))==Some(*version)
    };
    if !ours {return Ok(None)}
    // The containerd store may list the manifest digest and inspect the
    // configuration digest. Match both, including names under other tags.
    let id=digest(id).ok_or(CHECK)?;
    let mut ids=BTreeSet::from([listed.to_owned(),id.to_owned()]);
    let mut refs=BTreeSet::from([tag.to_owned()]);
    for raw in [aliases,digests]{
        let names:Option<Vec<String>>=serde_json::from_str(raw).map_err(|_|CHECK)?;
        for name in names.into_iter().flatten(){
            if let Some((_,hash))=name.rsplit_once('@') && let Some(hex)=digest(hash){
                ids.insert(hex.to_owned());
            }
            refs.insert(name);
        }
    }
    Ok(Some(Image{id:format!("sha256:{id}"),bytes:size.parse().map_err(|_|CHECK)?,ids,refs,users:BTreeSet::new()}))
}

fn check_containers(exe:&Path,images:&mut BTreeMap<String,Image>)->Res<()>{
    // Docker ps displays a tag when one exists, so inspect the immutable
    // Image value instead. Include stopped, temporary and non-LabTwin containers.
    let raw=output(exe,&["container","ls","--all","--quiet","--no-trunc"])?;
    let ids:Vec<_>=raw.lines().filter(|s|!s.is_empty()).collect();
    if ids.iter().any(|s|!hex_id(s)){return Err(CHECK.into())}
    for batch in ids.chunks(100){
        let mut args=vec!["container","inspect","--format","{{.Image}}|{{.Name}}"];
        args.extend_from_slice(batch);
        let rows=output(exe,&args)?;
        if rows.lines().count()!=batch.len(){return Err(CHECK.into())}
        for row in rows.lines(){
            let (hash,name)=row.split_once('|').ok_or(CHECK)?;
            let hash=digest(hash).ok_or(CHECK)?;
            let name=name.trim_start_matches('/');
            if name.is_empty(){return Err(CHECK.into())}
            for item in images.values_mut().filter(|x|x.ids.contains(hash)){
                item.users.insert(name.to_owned());
            }
        }
    }
    Ok(())
}

fn references(yaml:&str,item:&Image)->bool{
    // Managed templates have fixed image literals. Do not interpolate env,
    // execute a Compose file, or read credentials in order to resolve edits.
    yaml.lines().any(|line|{
        let line=line.trim_start().trim_start_matches('\u{feff}');
        if line.starts_with('#'){return false}
        if line.starts_with("image:")&&line.contains('$'){return true}
        line.split(|c:char|!c.is_ascii_alphanumeric()&&!"._-:/@".contains(c)).any(|word|{
            let word=word.strip_prefix("docker.io/").or_else(||word.strip_prefix("index.docker.io/")).unwrap_or(word);
            let (name,id)=word.split_once('@').unwrap_or((word,word));
            item.refs.contains(word)||item.refs.contains(name)||digest(id).is_some_and(|h|item.ids.contains(h))
        })
    })
}
fn check_instances(images:&mut BTreeMap<String,Image>)->Res<()>{
    // Profiles with unreadable knowledge are absent from list() but still
    // reserve their compose.yaml image, even before a container is created.
    let root=workspace::root()?;
    if !root.try_exists().map_err(|_|LOCAL)?{return Ok(())}
    for result in fs::read_dir(root).map_err(|_|LOCAL)?{
        let entry=result.map_err(|_|LOCAL)?;
        let id=entry.file_name().into_string().map_err(|_|LOCAL)?;
        if id.starts_with('.')||entry.file_type().map_err(|_|LOCAL)?.is_file(){continue}
        workspace::check_link(&entry.path())?;
        let file=workspace::child(&entry.path(),"compose.yaml")?;
        if !file.try_exists().map_err(|_|LOCAL)?{continue}
        if !file.is_file(){return Err(LOCAL.into())}
        let mut yaml=String::new();
        fs::File::open(file).and_then(|f|f.take(1_048_577).read_to_string(&mut yaml)).map_err(|_|LOCAL)?;
        if yaml.len()>1_048_576{return Err(LOCAL.into())}
        for item in images.values_mut().filter(|x|references(&yaml,x)){
            item.users.insert(id.clone());
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn only_managed_release_tags_match(){
        for tag in [crate::image::TAG,"ghcr.io/quantumshwu/labrelay-hermes-feishu:1.0.4-2.0.1-r13","labrelay/hermes-feishu:1.0.4-2.0.1-r2"]{assert!(official(tag),"{tag}")}
        for tag in ["labrelay/hermes-feishu:latest","ghcr.io/quantumshwu/labrelay-hermes-feishu:2.0.0-1.0.4-2.0.1-r1","ghcr.io/quantumshwu/labrelay-hermes-feishu:2.0-r1"]{assert!(!official(tag),"{tag}")}
        assert!(!official(&format!("other/{}",crate::image::TAG)));
        assert!(!official(&format!("{}-test",crate::image::TAG)));
    }
    #[test]
    fn compose_references_protect_the_image_without_running_compose(){
        let tag=crate::image::TAG;
        let hash="a".repeat(64);
        let item=Image{id:format!("sha256:{hash}"),bytes:0,ids:BTreeSet::from([hash.clone()]),
            refs:BTreeSet::from([tag.to_owned()]),users:BTreeSet::new()};
        assert!(references(&format!("    image: '{tag}'"),&item));
        assert!(references(&format!("image: docker.io/{tag}"),&item));
        assert!(references(&format!("image: repo@sha256:{hash}"),&item));
        assert!(references("image: ${CUSTOM_IMAGE}",&item));
        assert!(!references(&format!("# image: {tag}\n  image: {tag}9"),&item));
    }
}
fn inventory(exe:&Path)->Res<BTreeMap<String,Image>>{
    engine(exe)?;
    let mut images=BTreeMap::new();
    for (tag,id) in tags(exe)?{
        if let Some(item)=inspect(exe,&tag,&id)?{images.insert(tag,item);}
    }
    if !images.is_empty(){
        check_containers(exe,&mut images)?;
        check_instances(&mut images)?;
    }
    Ok(images)
}
pub fn list()->Result<Value,String>{
    let exe=executable().ok_or(NOT_INSTALLED)?;
    Ok(Value::Array(inventory(&exe)?.into_iter().map(|(tag,x)|
        json!({"tag":tag,"id":x.id,"bytes":x.bytes,"usedBy":x.users})).collect()))
}
/// After an update: an image of another version goes when no container and no robot names it any more. Says how much room that makes.
pub fn tidy()->u64{
    list().unwrap_or_default().as_array().into_iter().flatten()
        .filter(|x|x["tag"]!=crate::image::TAG&&x["usedBy"]==json!([])&&remove(x).is_ok()).filter_map(|x|x["bytes"].as_u64()).sum()
}
pub fn remove(args:&Value)->Result<Value,String>{
    let tag=args["tag"].as_str().filter(|s|official(s)).ok_or(CHANGED)?;
    let id=args["id"].as_str().filter(|s|s.strip_prefix("sha256:").is_some_and(hex_id)).ok_or(CHANGED)?;
    let exe=executable().ok_or(NOT_INSTALLED)?;
    let lock=fs::OpenOptions::new().create(true).read(true).write(true).truncate(false)
        .open(crate::data()?.join("prepare-image.lock")).map_err(|_|"无法取得镜像管理锁。")?;
    lock.try_lock().map_err(|_|"本机另有镜像操作，请稍后重试。")?;
    let items=inventory(&exe)?;
    let item=items.get(tag).filter(|x|x.id==id).ok_or(CHANGED)?;
    if !item.users.is_empty(){return Err("仍有容器或本机机器人引用这个镜像，已保留。".into())}
    // Check the tag again after scanning container and profile references.
    if !inspect(&exe,tag,digest(id).ok_or(CHANGED)?)?.is_some_and(|x|x.id==id){
        return Err(CHANGED.into())
    }
    let removed=hidden(cli(&exe).args(["image","rm","--no-prune",tag]),60)?;
    if !removed.success(){return Err("Docker 未能移除镜像，请刷新并核对引用状态。".into())}
    if tags(&exe)?.contains_key(tag){return Err(CHANGED.into())}
    Ok(json!({"removed":true,"tag":tag,"id":id,"detail":"已移除所选本机镜像标签，离线包保持不变。"}))
}
