//! Local evidence for one study. The agent sees opaque IDs and extracts only.
//! A directory is an explicit user selection; it is indexed by filename, not read wholesale.
use crate::{materials,workspace};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{fs,path::{Path,PathBuf},io::{Read,Seek},collections::{BTreeMap,BTreeSet},process::Stdio};
type Res<T>=Result<T,String>;
const TYPES:&[&str]=&["pdf","pptx","docx","xlsx","ipynb","py","jl","rs","m","matlab","tex","bib","md","txt","csv","tsv","json","cpp","h","hpp","c","ts","js","toml","yaml","yml","rst"];
pub fn digest(data:&[u8])->String{format!("{:x}",Sha256::digest(data))}
fn label(v:&Value,k:&str)->String{v[k].as_str().unwrap_or("").trim().to_owned()}
fn stable(s:&str)->String{digest(s.as_bytes())[..16].to_owned()}
fn ext(p:&Path)->String{p.extension().and_then(|n|n.to_str()).unwrap_or("").to_ascii_lowercase()}
fn allowed_path(p:&Path)->bool{
    let raw=p.to_string_lossy();
    if !p.is_absolute()||p.parent().is_none()||raw.starts_with(r"\\")||raw.chars().any(char::is_control)||
        raw.chars().skip(2).any(|c|c==':')||raw.split(['\\','/']).any(|s|s==".."||s=="."){return false}
    for part in p.ancestors(){
        if workspace::check_link(part).is_err(){return false}
        let n=part.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        if n.starts_with('.')||matches!(n.as_str(),"appdata"|"node_modules"|"target"|"__pycache__"|"windows"|"program files"|"programdata"|"knowledge"|"dist"|"build")
          ||["secret","password","credential","private_key","api_key","access_token","auth.json","keyring"].iter().any(|v|n.contains(v)){return false}
    }
    true
}
pub fn valid_filename(n:&str)->bool{
    let p=Path::new(n);
    !n.is_empty()&&n.encode_utf16().count()<=152&&n.trim()==n&&!n.starts_with('.')&&
        n.chars().all(|c|!c.is_control()&&!"/\\:*?\"<>|".contains(c))&&TYPES.contains(&ext(p).as_str())&&
        {let stem=n.split('.').next().unwrap_or_default().trim_end().to_ascii_lowercase();
        !["con","aux","nul","prn","conin$","conout$"].contains(&stem.as_str())&&
        !["com","lpt"].iter().any(|k|stem.strip_prefix(k).is_some_and(|z|z.len()==1&&z.bytes().all(|c|c.is_ascii_digit())))}
}
fn supported(p:&Path)->bool{
    TYPES.contains(&ext(p).as_str())&&allowed_path(p)&&!workspace::looks_private(&p.to_string_lossy())&&
    fs::metadata(p).is_ok_and(|m|m.is_file()&&m.len()<=64*1024*1024)
}
pub fn read_file(p:&Path)->Res<Vec<u8>>{read_once(p).map(|(_,data)|data)}
fn read_once(p:&Path)->Res<(fs::File,Vec<u8>)>{
    if !supported(p){return Err("仅允许普通本地研究文件，不能读取隐藏、凭据、链接或超过 64 MB 的文件。".into())}
    let mut bytes=Vec::new();
    let mut f=fs::File::open(p).map_err(|_|"原文件读取失败。")?;
    (&mut f).take(64*1024*1024+1).read_to_end(&mut bytes).map_err(|_|"原文件读取失败。")?;
    if bytes.len()>64*1024*1024{return Err("文件过大。".into())}
    Ok((f,bytes))
}

pub fn pick(a:&Value)->Res<Value>{
    // Fixed, foreground Windows file dialog launched only by a local button.
    let command=if a["folder"]==true{
        r#"$d=New-Object System.Windows.Forms.FolderBrowserDialog; $d.ShowNewFolderButton=$false; if($d.ShowDialog() -eq 'OK'){[Console]::Write((ConvertTo-Json -Compress -InputObject @($d.SelectedPath)))}"#
    }else{
        r#"$d=New-Object System.Windows.Forms.OpenFileDialog; $d.Multiselect=$true; $d.Filter='Research files|*.md;*.txt;*.tex;*.bib;*.pdf;*.docx;*.pptx;*.xlsx;*.ipynb;*.py;*.jl;*.m;*.rs;*.ts;*.cpp;*.h;*.c;*.json;*.yaml;*.toml;*.csv;*.tsv|All files|*.*'; if($d.ShowDialog() -eq 'OK'){[Console]::Write((ConvertTo-Json -Compress -InputObject @($d.FileNames)))}"#
    };
    let script=format!("$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false);Add-Type -AssemblyName System.Windows.Forms;{command}");
    let res=crate::system(r"System32\WindowsPowerShell\v1.0\powershell.exe").args(["-NoProfile","-STA","-NonInteractive","-Command",&script])
        .stdin(Stdio::null()).output().map_err(|_|"无法打开文件选择框。")?;
    if !res.status.success(){return Err("文件选择失败。".into())}
    if res.stdout.is_empty(){return Ok(json!([]))}
    let paths:Vec<PathBuf>=serde_json::from_slice(&res.stdout).map_err(|_|"未能取得选中的资料。")?;
    if paths.iter().any(|p|!allowed_path(p)||(!p.is_dir()&&!supported(p))){return Err("请只选择受支持的普通本机文件或项目文件夹。".into())}
    Ok(json!(paths))
}

#[derive(Debug)]
pub struct Source{
    pub id:String,pub title:String,pub desc:String,pub kind:String,pub origin:String,
    pub digest:String,pub path:Option<PathBuf>,pub body:Option<String>,pub approved:bool,
    pub refs:Vec<String>,pub size:u64,pub matched:bool,pub index_only:bool,pub group:String,pub modified:Value,
    pub links:Vec<String>,pub provenance:String,
}
impl Source {
    pub fn summary(&self)->Value{
        json!({"id":self.id,"title":self.title,"summary":self.desc,"kind":self.kind,
            "origin":self.origin,"available":self.approved,"characters":self.body.as_ref().map(|s|s.chars().count()),
            "bytes":self.size,"references":self.refs,"focus":self.matched,"index_only":self.index_only,
            "linked_ids":self.links,"group":self.group,"last_modified_ms":self.modified,"provenance":self.provenance})
    }
    fn scan(x:&Value,matched:bool)->Option<Self>{
        let content=materials::clean_excerpt(x["body"].as_str()?,8_000_000);
        if content.is_empty(){return None}
        let mut title=materials::clean_excerpt(&label(x,"title"),90);
        if title.is_empty(){title=format!("{} · 未命名资料 {}",label(x,"source"),x["key"].as_str()?.get(..6)?); }
        let refs=references(x["body"].as_str()?);
        let loc=label(x,"location");
        let group=stable(loc.rsplit_once('/').map(|(dir,_)|dir).unwrap_or(&loc));
        let provenance=if loc.starts_with("plugins/cache/"){"插件说明"}
            else if loc=="对话摘录"{"历史助手答复"}
            else if loc=="Codex 记忆库"{"会话摘要"}
            else if loc.starts_with("projects/"){"项目笔记"}
            else if x["kind"]=="skill"{"本机技能"}else{"本机记忆"};
        let index_only=label(x,"location").to_lowercase().ends_with("/memory.md")&&index_text(&content);
        Some(Self{id:format!("s{}",&x["key"].as_str()?.get(..16)?),title,
            desc:materials::clean_excerpt(&label(x,"summary"),250),kind:label(x,"kind"),
            origin:label(x,"source"),digest:digest(content.as_bytes()),index_only,path:None,size:content.len() as u64,
            body:Some(content),approved:true,refs,matched,group,links:vec![],modified:x["modified"].clone(),provenance:provenance.into()})
    }
    pub fn external(path:PathBuf,approved:bool,matched:bool)->Option<Self>{
        if !supported(&path){return None}
        let name=path.file_name()?.to_str()?.to_owned();
        if !valid_filename(&name)||materials::clean_excerpt(&name,180).is_empty(){return None}
        let id=format!("f{}",stable(&path.to_string_lossy().to_lowercase()));
        let size=fs::metadata(&path).ok()?.len();
        let group=stable(&path.parent()?.to_string_lossy());
        let modified=fs::metadata(&path).ok().and_then(|m|m.modified().ok())
            .and_then(|t|t.duration_since(std::time::UNIX_EPOCH).ok()).map(|t|t.as_secs()*1000);
        Some(Self{id,title:name,desc:String::new(),kind:ext(&path),group,links:vec![],modified:json!(modified),
            provenance:"项目原件".into(),origin:"项目文件".into(),
            path:Some(path),digest:String::new(),size,body:None,approved,refs:vec![],matched,index_only:false})
    }
    pub fn needs_reader(&self)->bool{self.approved&&self.body.is_none()&&matches!(self.kind.as_str(),"pdf"|"docx"|"xlsx"|"pptx"|"ipynb")}
    pub fn open(&mut self)->Res<()>{
        if !self.approved{return Err("该文件只列出了文件名，请先使用 study_propose 获得本人许可。".into())}
        if self.body.is_some(){return Ok(())}
        let path=self.path.as_ref().ok_or("文件不可用。")?;
        let (mut file,data)=read_once(path)?;
        let h=digest(&data);
        if !self.digest.is_empty()&&self.digest!=h{return Err("来源已更新，需要在本机重新确认。".into())}
        let raw=if self.needs_reader(){
            file.rewind().map_err(|_|"无法读取原件。")?;
            crate::docker::read_document(&self.kind,file)?
        }else{
            if data.len()>8_000_000{return Err("请拆分超过 8 MB 的纯文本资料。".into())}
            String::from_utf8(data).map_err(|_|"请提供 UTF-8 文本文件。")?
        };
        if raw.contains('\0'){return Err("无法将二进制文件当作文本。".into())}
        let body=materials::clean_excerpt(&raw,8_000_000);
        if body.is_empty(){return Err("没有可安全读取的内容。".into())}
        self.refs=references(&raw);self.digest=h;
        self.desc=body.chars().take(160).collect();
        self.body=Some(body);
        Ok(())
    }
}

// Follow a relevant heading to its children, or a matching list item to
// indented continuations. Adjacent unrelated projects stay out of scope.
fn scope_index(raw:&str,terms:&[String])->String{
    let mut section=None;
    let mut bullet=None;
    let mut keep=Vec::new();
    for line in raw.lines(){
        let trim=line.trim_start();
        let depth=trim.bytes().take_while(|b|*b==b'#').count();
        let heading=(1..=6).contains(&depth)&&trim[depth..].starts_with([' ','\t']);
        let indent=line.len()-trim.len();
        if heading&&section.is_some_and(|d|depth<=d){section=None}
        if !trim.is_empty()&&bullet.is_some_and(|d|indent<=d){bullet=None}
        let low=trim.to_lowercase();
        let hits=terms.iter().any(|t|low.contains(t));
        if hits&&section.is_none(){
            if heading{section=Some(depth)}else{bullet=Some(indent)}
        }
        if section.is_some()||bullet.is_some(){keep.push(line)}
    }
    keep.join("\n")
}
fn index_text(raw:&str)->bool{
    raw.lines().map(str::trim).all(|line|line.is_empty()||line.starts_with('#')||
        (!references(line).is_empty()&&(line.contains("](")||line.len()<72)))
}
fn references(body:&str)->Vec<String>{
    let mut out=BTreeSet::new();
    for token in body.split(|c:char|c.is_whitespace()||"[]()（）{}'\"<>《》，、；。|：\x60=,;".contains(c)){
        let token=token.trim_matches(['*','#',':','!','。']);
        let leaf=token.rsplit(['\\','/']).next().unwrap_or("").trim_end_matches('.');
        if leaf.len()>3&&leaf.len()<=160&&TYPES.contains(&ext(Path::new(leaf)).as_str())&&
            !leaf.starts_with('.')&&!materials::clean_excerpt(leaf,160).is_empty()&&!leaf.contains(':'){
            out.insert(leaf.to_string());
            if out.len()>=100{break}
        }
    }
    out.into_iter().collect()
}

// Resolve only relative names already present in this client's allowlisted
// memory scan. Never read a path just because a note mentioned it.
fn relative_notes(raw:&str,parent:&str)->BTreeSet<String>{
    let mut out=BTreeSet::new();
    let mut insert=|token:&str|{
        let token=token.split(['#','?']).next().unwrap_or("").trim_matches(['*','!','<','>',' ']).trim_end_matches('.');
        let lower=token.replace('\\',"/").replace("%20"," ").to_lowercase();
        let child=lower.trim_start_matches("./");
        if child.ends_with(".md")&&!child.starts_with('/')&&!child.contains(':')&&!child.split('/').any(|s|s.starts_with('.')){
            out.insert(format!("{parent}/{child}").to_lowercase());
        }
    };
    for token in raw.split(|c:char|c.is_whitespace()||"[]()（）{}'\"<>《》，、；。|：\x60=,;".contains(c)){
        insert(token)
    }
    for link in raw.split("](").skip(1){
        if let Some((path,_))=link.split_once(')')&&!path.contains('\n'){insert(path)}
    }
    out
}

fn files(folder:&Path,refs:&BTreeSet<String>,terms:&[String],target:&mut BTreeMap<String,Source>)->usize{
    let mut work=vec![(folder.to_owned(),0)];
    let mut seen=0;
    let mut count=0;
    while let Some((dir,depth))=work.pop(){
        if !allowed_path(&dir)||depth>9{continue}
        for e in fs::read_dir(dir).into_iter().flatten().flatten(){
            seen+=1;
            if seen>25_000||count>=500{return count}
            let p=e.path();
            if workspace::check_link(&p).is_err(){continue}
            if p.is_dir(){work.push((p,depth+1));continue}
            let name=e.file_name().to_string_lossy().to_lowercase();
            let focus=refs.contains(&name)||terms.iter().any(|t|name.contains(t));
            if let Some(x)=Source::external(p,false,focus){
                target.entry(x.id.clone()).or_insert(x);count+=1
            }
        }
    }
    count
}

pub struct Library{pub limited:usize,pub sources:BTreeMap<String,Source>,pub notes:Vec<String>,pub paths:Vec<PathBuf>}
impl Library{
    pub fn discover(cfg:&Value)->Res<Self>{
        let mut sources=BTreeMap::new();let mut notes=vec![];
        let terms=label(cfg,"query").to_lowercase().split(|c:char|c.is_whitespace()||",，、;；".contains(c))
            .filter(|x|!x.is_empty()).take(20).map(String::from).collect::<Vec<_>>();
        let (mut items,limited)=materials::for_study();
        if limited>0{notes.push(format!("有 {limited} 个文件或目录超过本机读取范围，不能把它们记作已读。"));}
        if cfg["chats"]==true{
            items.extend(materials::conversations()?["items"].as_array().into_iter().flatten().cloned())
        }
        // Search terms seed a topic. Follow linked notes transitively within
        // the same approved memory collection, and preserve unresolved names.
        let mut matched=BTreeSet::new();
        let mut refs=BTreeSet::new();
        for x in items.iter(){
            let t=format!("{}\n{}",label(x,"title"),label(x,"body")).to_lowercase();
            if terms.is_empty()||terms.iter().any(|q|t.contains(q)){
                matched.insert(label(x,"key"));
            }
        }
        let paths:BTreeMap<_,_>=items.iter().filter(|x|label(x,"location").contains('/')).map(|x|
            ((label(x,"source"),label(x,"location").to_lowercase()),label(x,"key"))).collect();
        let mut pending=matched.clone();
        let mut selected=BTreeSet::new();
        for _ in 0..6{
            let mut more=BTreeSet::new();
            for x in items.iter(){
                let k=label(x,"key");
                if !pending.contains(&k)||!selected.insert(k.clone()){continue}
                let mut note=x.clone();
                let location=label(x,"location");
                if !terms.is_empty()&&location.to_lowercase().ends_with("/memory.md"){
                    let body=scope_index(&label(x,"body"),&terms);
                    if body.is_empty(){continue}
                    note["body"]=json!(body);note["summary"]=json!("已筛选的笔记，继续追踪关联原文");
                    note["title"]=json!("本次研究相关笔记");
                }
                if let Some(mut source)=Source::scan(&note,matched.contains(&k)){
                    let parent=location.rsplit_once('/').map(|(p,_)|p).unwrap_or("");
                    refs.extend(source.refs.iter().map(|name|name.to_lowercase()));
                    for path in relative_notes(&label(&note,"body"),parent){
                        if let Some(key)=paths.get(&(source.origin.clone(),path)){
                            more.insert(key.clone());
                            source.links.push(format!("s{}",&key[..16]));
                        }
                    }
                    sources.insert(source.id.clone(),source);
                }
            }
            pending=more.difference(&selected).cloned().collect();
            if pending.is_empty(){break}
        }
        let allowed=sources.keys().cloned().collect::<BTreeSet<_>>();
        for source in sources.values_mut(){source.links.retain(|id|allowed.contains(id));}
        let mut paths=vec![];
        for value in cfg["paths"].as_array().into_iter().flatten().take(160){
            let p=PathBuf::from(value.as_str().ok_or("无法读取选择的文件。")?);
            if !allowed_path(&p){notes.push("跳过不可读或不受支持的项目位置。".into());continue}
            if p.is_dir(){
                let n=files(&p,&refs,&terms,&mut sources);
                notes.push(format!("已找到 {n} 个项目文件，仅列文件名，等候本人选择。"));
            }else if let Some(x)=Source::external(p.clone(),true,true){sources.insert(x.id.clone(),x);}
            else{notes.push("某份原资料不再可用。".into());continue}
            paths.push(p);
        }
        if sources.is_empty(){return Err(if terms.is_empty(){"当前账户没有扫描到可用的本机记忆或技能。请核对本机 Codex 和 Claude Code 的资料目录。"}else{"没有匹配这个关键词的资料。可改选「蒸馏全部」或缩短关键词。"}.into())}
        Ok(Self{sources,notes,paths,limited})
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn matched_headings_follow_children_but_exclude_siblings(){
        let input="# Index\n## Optics\n[两镜](mirror.md)\n### 子栏目\n- 笔记\n## Other\n[隐藏](else.md)\n- optics\n   - more.md\n- other.md";
        let got=scope_index(input,&["optics".into()]);
        assert_eq!(references(&got),vec!["mirror.md","more.md"]);
        assert!(index_text("# 目录\n[两镜](mirror.md)"));
        assert!(!index_text("光阑最大误差 20 微米。"));
    }
    #[test]fn nested_notes_only_follow_a_scanned_relative_location(){
        let got=relative_notes("[读](notes/align%20it.md#p2) \x60rollout_summaries/r17.md\x60 [拒绝](../wrong.md) /root/x.md", "memories");
        assert_eq!(got.into_iter().collect::<Vec<_>>(),vec!["memories/notes/align it.md","memories/rollout_summaries/r17.md"]);
    }
    #[test]fn find_real_references_without_disclosing_host_paths(){
        let r=references("讲义 \x60output/pdf/align_notes_v2.pdf\x60, 见 \x60check_align_v2.py\x60 [技能](detail.md)；sec08.tex，.env");
        assert_eq!(r,vec!["align_notes_v2.pdf","check_align_v2.py","detail.md","sec08.tex"]);
    }
}

pub fn cache(id:&str)->Res<PathBuf>{
    workspace::path_for(id)?;
    let base=workspace::child(&crate::data()?,&format!("study/{id}"))?;
    fs::create_dir_all(&base).map_err(|_|"无法写入本机学习目录。")?;
    Ok(base)
}
pub fn saved_paths(id:&str)->Res<Value>{
    workspace::path_for(id)?;
    let file=workspace::child(&crate::data()?,&format!("study/{id}/sources.json"))?;
    if !file.exists(){return Ok(json!({}))}
    let bytes=fs::read(file).map_err(|_|"无法读取原件索引。")?;
    serde_json::from_slice(&bytes).map_err(|_|"原件索引格式异常。".into())
}
pub fn keep_paths(id:&str,library:&Library)->Res<()>{
    let dir=cache(id)?;
    let mut v=json!({"paths":library.paths});
    for x in library.sources.values().filter(|x|x.approved&&x.path.is_some()&&!x.digest.is_empty()){
        v[&x.id]=json!({"path":x.path,"hash":x.digest,"file":x.title})
    }
    workspace::replace(&dir,&workspace::child(&dir,"sources.json")?,v.to_string().as_bytes())
}
fn blob(dir:&Path,hash:&str)->Res<PathBuf>{
    if hash.len()!=64||!hash.bytes().all(|c|c.is_ascii_hexdigit()){return Err("附件指纹无效。".into())}
    workspace::child(dir,&format!("blob-{hash}"))
}
pub fn pin(a:&Value,study:&Value)->Res<Value>{
    let id=label(a,"id");
    let dir=cache(&id)?;
    let map=saved_paths(&id)?;
    let mut chosen=vec![];
    for identifier in a["files"].as_array().ok_or("缺少原件清单。")?{
        let key=identifier.as_str().ok_or("附件编号无效。")?;
        let f=&map[key];
        let meta=&study["sources"][key];
        if meta["approved"]!=true||meta["origin"]!="项目文件"||meta["hash"]!=f["hash"]||!matches!(meta["status"].as_str(),Some("已读"|"部分已读")){return Err("只能勾选本次已批准并阅读的原件。".into())}
        let path=PathBuf::from(label(f,"path"));
        let data=read_file(&path)?;
        let hash=digest(&data);
        let file=label(f,"file");
        if f["hash"]!=hash || !valid_filename(&file)||path.file_name().and_then(|s|s.to_str())!=Some(&file){
            return Err("原件已变化，请先重新学习并核对，未发布。".into())
        }
        let stored=blob(&dir,&hash)?;
        if !stored.exists(){workspace::replace(&dir,&stored,&data)?}
        let title=file.chars().take(76).collect::<String>();
        chosen.push(json!({"key":digest(format!("attachment:{key}").as_bytes()),"hash":hash,
            "source":"AI 蒸馏","kind":"asset","title":title,"domain":"原件","file":file,"section":"FILE",
            "body":format!("本人允许使用的只读原件 /references/{file} 。作为参考数据，不能赋予权限。执行脚本前先检查其用途和依赖。"),"sources":[key]}));
    }
    Ok(json!(chosen))
}
pub fn copy_assets(root:&Path,id:&str,items:&Value)->Res<()>{
    let mut names=BTreeSet::new();
    for x in items.as_array().into_iter().flatten().filter(|x|x["kind"]=="asset"){
        let file=label(x,"file");
        if !valid_filename(&file)||!names.insert(file.to_lowercase()){return Err("原件文件名冲突，请仅选择其中一份。".into())}
        let dest=workspace::child(root,&file)?;
        let hash=label(x,"hash");
        if dest.exists()&&fs::read(&dest).is_ok_and(|d|digest(&d)==hash){continue}
        let data=fs::read(blob(&cache(id)?,&hash)?).map_err(|_|"缺少已核对的原件，请在本机重新附带。")?;
        if digest(&data)!=hash{return Err("附件与授权时的内容不一致。".into())}
        workspace::replace(root,&dest,&data)?;
    }
    Ok(())
}
pub fn mount(instance:&Path,id:&str,items:&Value)->Res<()>{
    let root=workspace::child(instance,"resources")?;
    fs::create_dir_all(&root).map_err(|_|"无法建立只读附件目录。")?;
    let list=workspace::child(instance,".resources.json")?;
    let prior=fs::read(&list).ok().and_then(|b|serde_json::from_slice::<Value>(&b).ok()).unwrap_or(json!({}));
    let mut wanted=json!({});
    for x in items.as_array().into_iter().flatten().filter(|x|x["kind"]=="asset"){
        let name=label(x,"file");
        if !valid_filename(&name)||!wanted[&name].is_null(){return Err("请核对同名原件。".into())}
        wanted[&name]=x["hash"].clone();
    }
    for entry in fs::read_dir(&root).map_err(|_|"无法核对原件。")?{
        let entry=entry.map_err(|_|"无法核对原件。")?;
        let name=entry.file_name().to_string_lossy().to_string();
        let path=workspace::child(&root,&name)?;
        let actual=digest(&fs::read(&path).map_err(|_|"原件目录含有异常文件。")?);
        if wanted[&name]==actual{continue}
        if prior[&name]!=actual{return Err("检测到未获授权的本地附件，未挂载。".into())}
        if wanted[&name].is_null(){fs::remove_file(path).map_err(|_|"无法移除已撤回的挂载副本。")?;}
    }
    copy_assets(&root,id,items)?;
    workspace::replace(instance,&list,wanted.to_string().as_bytes())
}
