//! Local discovery. Only the reviewed subset is committed.
use crate::workspace::{looks_private,check_link};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{env,fs,io::Read,path::{Path,PathBuf},collections::HashSet};
mod relevance;

fn digest(raw:&str)->String{format!("{:x}",Sha256::digest(raw.as_bytes()))}
fn local(p:&Path)->bool{
    p.is_absolute()&&!p.to_string_lossy().starts_with(r"\\")&&p.ancestors().all(|x|check_link(x).is_ok())
}
pub fn home(kind:&str)->Option<PathBuf>{
    let (key,dir)=if kind=="codex"{("CODEX_HOME",".codex")}else{("CLAUDE_CONFIG_DIR",".claude")};
    env::var_os(key).filter(|v|!v.is_empty()).map(PathBuf::from)
        .or_else(||env::var_os("USERPROFILE").map(|p|PathBuf::from(p).join(dir))).filter(|p|local(p))
}
fn clean(s:&str,n:usize)->String{s.trim().trim_matches(['"','\'','#',' ']).chars().filter(|c|!c.is_control()).take(n).collect()}
fn topic(text:&str)->&'static str{
    let text=text.to_lowercase();
    for (label,keys) in [
        ("排障经验", &["排障","排查","故障","报错","troubleshoot","workaround"][..]),
        ("偏好与规范",&["偏好","约定","规范","preference","style guide","feedback"]),
        ("实验与工艺",&["测量","制备","工艺","加工","实验","fab","measurement","calibration"]),
        ("理论与模拟",&["推导","模拟","仿真","理论","simulation","theory","modeling"]),
        ("工具与流程",&["工具","配置","工作流","workflow","deploy","script","tool"])]{
        if keys.iter().any(|s|text.contains(s)){return label}
    }
    "项目知识"
}
fn extract(raw:&str,fallback:&str)->(String,String){
    let header=raw.strip_prefix("---\n").and_then(|s|s.split_once("\n---"));
    let front=header.map(|h|h.0).unwrap_or("");
    let body=header.map(|h|h.1).unwrap_or(raw);
    let prop=|key:&str|front.lines().filter_map(|l|l.strip_prefix(key)).map(|l|l.trim()).find(|l|!matches!(*l,""|"|"|">"|">-"|"|-"));
    let title=clean(prop("name:").or_else(||body.lines().find_map(|l|l.strip_prefix("# "))).unwrap_or(fallback),72);
    let description=prop("description:").map(str::to_owned).unwrap_or_else(||body.lines().map(str::trim)
        .filter(|l|!l.is_empty()&&!l.starts_with(['#','<','~','\x60'])&&l.len()>3)
        .take(3).collect::<Vec<_>>().join(" "));
    (if title.is_empty()&&!fallback.is_empty(){clean(fallback,72)}else if title.is_empty(){"未命名资料".into()}else{title},clean(&description,160))
}
// Publishing and the WebView IPC have their own small limits. Distillation
// can stream much longer notes through the local reader without making any
// of those notes raw publication candidates.
const RESEARCH_ITEM_BYTES:usize=8_000_000;
const RESEARCH_TOTAL_BYTES:usize=96_000_000;
const RESEARCH_ITEMS:usize=10000;
#[derive(Default)]
struct Scan{items:Vec<Value>, skipped:usize,limited:usize, bytes:usize, visited:usize, seen:HashSet<String>}
// Read only the columns requested by fixed, parameter-free queries.
#[cfg(windows)]
pub(crate) fn sqlite_rows<const N:usize>(file:&Path,sql:&'static std::ffi::CStr,mut visit:impl FnMut([&str;N]))->bool{
    use std::ffi::{CString,CStr,c_char,c_void};
    use std::ptr::{null,null_mut};
    type Ptr=*mut c_void;
    #[link(name="winsqlite3",kind="raw-dylib")]
    unsafe extern "C"{
        fn sqlite3_open_v2(filename:*const c_char,db:*mut Ptr,flags:i32,vfs:*const c_char)->i32;
        fn sqlite3_prepare_v2(db:Ptr,sql:*const c_char,n:i32,statement:*mut Ptr,tail:*mut *const c_char)->i32;
        fn sqlite3_step(s:Ptr)->i32;
        fn sqlite3_column_text(s:Ptr,i:i32)->*const c_char;
        fn sqlite3_finalize(s:Ptr)->i32;
        fn sqlite3_close(db:Ptr)->i32;
    }
    if !file.is_file()||!local(file){return false}
    let Ok(path)=CString::new(file.to_string_lossy().as_bytes())else{return false};
    let mut db=null_mut();
    let mut stmt=null_mut();
    let mut success=false;
    // SQLITE_OPEN_READONLY. Borrow column text only until the next step.
    unsafe{
        if sqlite3_open_v2(path.as_ptr(),&mut db,1,null())==0{
            if sqlite3_prepare_v2(db,sql.as_ptr(),-1,&mut stmt,null_mut())==0 && !stmt.is_null(){
                loop{
                    let code=sqlite3_step(stmt);
                    if code!=100{success=code==101;break}
                    visit(std::array::from_fn(|i|{
                        let p=sqlite3_column_text(stmt,i as i32);
                        if p.is_null(){""}else{CStr::from_ptr(p).to_str().unwrap_or_default()}
                    }));
                }
                sqlite3_finalize(stmt);
            }
        }
        if !db.is_null(){sqlite3_close(db);}
    }
    success
}

#[cfg(windows)]
fn summaries(file:&Path,limited:&mut usize)->Vec<(String,String)>{
    let mut values=vec![];let mut used=0;
    let sql=c"SELECT thread_id,rollout_summary FROM stage1_outputs WHERE length(rollout_summary)>0 ORDER BY generated_at DESC";
    sqlite_rows(file,sql,|[id,text]|{
        if id.is_empty()||text.is_empty()||id.len()>128{return}
        if text.len()>RESEARCH_ITEM_BYTES||used+text.len()>RESEARCH_TOTAL_BYTES||values.len()>=RESEARCH_ITEMS{*limited+=1;return}
        used+=text.len();values.push((id.to_owned(),text.to_owned()));
    });
    values
}

impl Scan{
    fn file(&mut self,root:&Path,path:&Path,src:&str,kind:&str){
        if !path.exists(){return}
        if !local(path){self.skipped+=1;return}
        if self.items.len()>=RESEARCH_ITEMS||self.bytes>=RESEARCH_TOTAL_BYTES||fs::metadata(path).is_ok_and(|v|v.len()>RESEARCH_ITEM_BYTES as u64){
            self.limited+=1;return
        }
        let relative=path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\',"/");
        let key=digest(&format!("{src}:{}",relative.to_lowercase()));
        if !self.seen.insert(key.clone()){return}
        let mut raw=String::new();
        if fs::File::open(path).and_then(|f|f.take((RESEARCH_ITEM_BYTES+1) as u64).read_to_string(&mut raw)).is_err()
            || raw.contains('\0') || looks_private(&raw) || looks_private(&relative){
            self.skipped+=1;return
        }
        if raw.len()>RESEARCH_ITEM_BYTES||self.bytes+raw.len()>RESEARCH_TOTAL_BYTES{self.limited+=1;return}
        let body=raw.trim_start_matches('\u{feff}').trim().replace("\r\n","\n");
        if body.is_empty(){return}
        let fallback=if path.file_name().is_some_and(|v|v.eq_ignore_ascii_case("skill.md")){path.parent().and_then(Path::file_name)}else{path.file_stem()};
        let (title,summary)=extract(&body,&fallback.unwrap_or_default().to_string_lossy());
        self.bytes+=body.len();
        let modified=fs::metadata(path).ok().and_then(|m|m.modified().ok())
            .and_then(|t|t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d|d.as_secs()*1000);
        self.items.push(json!({"key":key,"hash":digest(&body),"title":title,"summary":summary,
            "category":topic(&format!("{title} {summary}")),"kind":kind,"source":src,
            "location":relative,"modified":modified,"body":body}));
    }
    fn tree(&mut self,root:&Path,dir:&Path,src:&str,mode:&str){
        // Depth is not a useful indication of whether a note is relevant.
        // Traverse iteratively; only directories inside known stores, never
        // links. A projects root only leads into each project's memory store.
        let mut todo=vec![(dir.to_owned(),mode)];
        while let Some((path,kind))=todo.pop(){
            if !path.is_dir(){continue}
            if !local(&path){self.skipped+=1;continue}
            let Ok(entries)=fs::read_dir(&path)else{self.skipped+=1;continue};
            for entry in entries.flatten(){
                self.visited+=1;
                if self.visited>100000{self.limited+=1;return}
                let p=entry.path();
                let name=entry.file_name().to_string_lossy().to_lowercase();
                if matches!(name.as_str(),".git"|"node_modules"|"sessions"|"transcripts"|"history"|"credentials"){continue}
                // Only descend into personal skill roots. Do not even open
                // the bundled instructions, or let them consume scan limits.
                if matches!(kind,"skill"|"command") && (name.starts_with('.')||
                    matches!(name.as_str(),"plugins"|"marketplaces"|"builtins"|"bundled"|"vendor"|"node_modules")||
                    name.starts_with("artifact-template-")){continue}
                if check_link(&p).is_err(){self.skipped+=1;continue}
                if p.is_dir(){
                    if kind=="projects"{todo.push((p.join("memory"),"memory"))}
                    else{todo.push((p,kind))}
                }else if name=="skill.md" && matches!(kind,"skill"|"memory"){
                    self.file(root,&p,src,"skill")
                }else if matches!(kind,"memory"|"command")&&name.ends_with(".md"){
                    self.file(root,&p,src,if kind=="command"{"skill"}else{"memory"})
                }
            }
        }
    }
    fn personal(&mut self,root:&Path,src:&str){
        if src=="Codex"{
            self.tree(root,&root.join("memories"),src,"memory");
            #[cfg(windows)]
            for (id,body) in summaries(&root.join("memories_1.sqlite"),&mut self.limited){
                if looks_private(&body)||body.trim().is_empty(){self.skipped+=1;continue}
                if self.bytes+body.len()>RESEARCH_TOTAL_BYTES||self.items.len()>=RESEARCH_ITEMS{self.limited+=1;continue}
                let (title,summary)=extract(&body,&clean(body.lines().next().unwrap_or("Codex 记忆"),52));
                self.bytes+=body.len();
                self.items.push(json!({"key":digest(&format!("codex-db:{id}")),"hash":digest(&body),
                    "title":title,"summary":summary,"body":body,"source":src,"category":topic(&format!("{title} {summary}")),
                    "location":"Codex 记忆库","thread":id,"kind":"memory"}))
            }
        }else{
            self.tree(root,&root.join("projects"),src,"projects");
        }
    }
    fn supporting(&mut self,root:&Path,src:&str){
        // Plugin caches are installations, not a record of work.
        self.tree(root,&root.join("skills"),src,"skill");
        if src=="Codex"{
            self.file(root,&root.join("AGENTS.md"),src,"memory");
        }else{
            self.tree(root,&root.join("commands"),src,"command");
            self.tree(root,&root.join("rules"),src,"memory");
            self.file(root,&root.join("CLAUDE.md"),src,"memory");
        }
    }
    #[cfg(test)]
    fn client(&mut self,root:&Path,src:&str){self.personal(root,src);self.supporting(root,src)}
}
fn scan_local()->Scan{
    let mut scan=Scan::default();
    let roots=[(home("codex"),"Codex"),(home("claude"),"Claude Code")];
    for (path,name) in &roots{if let Some(root)=path{scan.personal(root,name)}}
    for (path,name) in &roots{if let Some(root)=path{scan.supporting(root,name)}}
    if let Some(home)=env::var_os("USERPROFILE"){
        let root=PathBuf::from(home);
        if local(&root){scan.tree(&root,&root.join(".agents/skills"),"Codex","skill")}
    }
    scan.items.sort_by(|a,b|a["title"].as_str().cmp(&b["title"].as_str()));
    scan
}

pub(crate) fn for_study(terms:&[String])->(Vec<Value>,usize,usize){
    let mut scan=scan_local();
    let excluded=relevance::select(&mut scan.items,terms);
    (scan.items,scan.limited,excluded)
}

fn raw_projection(mut scan:Scan)->Value{
    let mut bytes=0;
    let mut count=0;
    let (memory,skill,excluded)=relevance::counts(&scan.items);
    let all=scan.items.len();
    scan.items.retain(|x|{
        let body=x["body"].as_str().unwrap_or("");
        if body.len()>256000||count>=1500||bytes+body.len()>16_000_000{return false}
        count+=1;
        bytes+=body.len();true
    });
    let mut result=json!({"skipped":scan.skipped+scan.limited+all-count,
        "available":{"memory":memory,"skill":skill,"limited":scan.limited,"excluded":excluded}});
    for x in &mut scan.items{if let Some(o)=x.as_object_mut(){o.remove("thread");}}
    result["items"]=Value::Array(scan.items);
    result
}
pub fn discover()->Result<Value,String>{
    Ok(raw_projection(scan_local()))
}

// Match identifier prefixes at token boundaries. Substring checks lost normal
// words like "task-", "mask-" and the "ou_" in "Zou_lab_control".
pub(crate) fn private_identifier(low:&str)->bool{
    ["ou_","oc_","cli_","sk-","ghp_"].iter().any(|prefix|low.match_indices(prefix).any(|(pos,_)|
        pos==0||!low.as_bytes()[pos-1].is_ascii_alphanumeric()))
}
fn has_session_identifier(low:&str)->bool{
    low.contains("originsessionid")||low.contains("origin_session_id")||
    low.split(|c:char|!c.is_ascii_hexdigit()&&c!='-').any(|s|
        s.len()==36&&s.split('-').map(str::len).eq([8,4,4,4,12]))
}

pub(crate) fn clean_excerpt(raw:&str,limit:usize)->String{
    let mut out=vec![];
    for line in raw.lines(){
        let l=line.trim();
        let low=l.to_lowercase();
        if l.is_empty(){if out.last().is_some_and(|s|*s!=""){out.push("")}continue}
        let email=l.split_whitespace().any(|w|w.split_once('@').is_some_and(|(a,b)|!a.is_empty()&&!b.is_empty()));
        if looks_private(l)||email||private_identifier(&low)||has_session_identifier(&low)||
           ["http:","https:",":\\","/home/","/users/","/mnt/","/root/","~/",".env","token=","token:","_token","secret","密码","联系方式","手机号","工号","姓名","密钥","身份证","用户名","收件人","authorization"].iter().any(|s|low.contains(s)) ||
           low.split(|c:char|!c.is_ascii_digit()&&c!='.').any(|w|w.split('.').next().is_some_and(|d|d.len()>=9))||
           low.split(|c:char|!c.is_ascii_alphanumeric()).any(|w|w.len()>=32){continue}
        out.push(line.trim_end());
        if limit==1{break}
    }
    out.join("\n").trim_end().chars().take(limit).collect()
}

/// Stands where a private piece was taken out. Neither the mark nor the text
/// around it may trip `looks_private`, which guards every load of a version.
pub(crate) const HIDDEN:&str="[已隐藏]";
// Behind the first names any value is hidden, `looks_private` would reject it.
// Behind the second ones only a value that looks like a credential.
const SECRETS:&[&str]=&["api_key_id","api_key","apikey","app_secret","appsecret","access_token","refresh_token","client_secret","password","passwd","passphrase","密码","密钥","口令"];
const TOKENS:&[&str]=&["secret_key","access_key","private_key","token","secret","pwd"];
const PERSONAL:&[&str]=&["姓名","手机号码","手机号","手机","电话","联系方式","身份证号码","身份证号","身份证","工号","学号","微信号","微信","用户名","收件人"];
const TEX:&str="to mapsto longmapsto rightarrow longrightarrow leftrightarrow mathcal mathbb mathrm mathbf mathsf mathfrak mathscr boldsymbol operatorname text hat widehat bar tilde vec dot ddot overline left right big Big langle rangle ket bra braket frac sqrt sum prod int partial nabla in subset times otimes oplus cdot dagger circ quad qquad infty ell hbar pm approx sim leq geq hline alpha beta gamma delta epsilon varepsilon zeta eta theta iota kappa lambda mu nu xi pi rho sigma tau upsilon phi varphi chi psi omega Gamma Delta Theta Lambda Xi Pi Sigma Upsilon Phi Psi Omega Re Im Tr";
fn alnum(c:char)->bool{c.is_ascii_alphanumeric()}
fn text(s:&[char])->String{s.iter().collect()}
fn end_of(s:&[char],i:usize,f:impl Fn(char)->bool)->usize{s.iter().skip(i).position(|c|!f(*c)).map_or(s.len(),|n|i+n)}
// Upper case does not matter, and `_` in a name also stands for `-` and a space.
fn starts(s:&[char],i:usize,name:&str)->Option<usize>{
    let mut n=i;
    for a in name.chars(){
        let b=s.get(n)?.to_ascii_lowercase();
        if a!=b&&!(a=='_'&&matches!(b,'-'|' ')){return None}
        n+=1
    }
    Some(n)
}
// `$…$` with Pandoc's rule for the dollar signs, so that a price does not open a formula.
fn formulas(s:&[char],display:&mut bool)->Vec<bool>{
    let mut mask=vec![false;s.len()];
    let mut open=display.then_some(0);
    let (mut i,mut code)=(0,false);
    while i<s.len(){
        match s[i]{
            '\\'=>i+=1,
            '\x60' if open.is_none()=>code=!code,
            '$' if code=>(),
            '$' if s.get(i+1)==Some(&'$')=>{
                if let Some(from)=open.filter(|_|*display){mask[from..i].fill(true)}
                *display=!*display;open=display.then_some(i+2);i+=1
            },
            '$' if !*display=>match open{
                Some(from) if !s[i-1].is_whitespace()&&!s.get(i+1).is_some_and(char::is_ascii_digit)=>{mask[from..i].fill(true);open=None},
                None if s.get(i+1).is_some_and(|c|!c.is_whitespace())=>open=Some(i+1),
                _=>()
            },
            _=>()
        }
        i+=1
    }
    if *display{mask[open.unwrap_or(0).min(s.len())..].fill(true)}
    mask
}
// A public address stays, without its query. Feishu, local and numeric hosts are hidden, and any address with a login.
fn link(s:&[char],i:usize)->Option<(usize,String)>{
    if i>0&&alnum(s[i-1]){return None}
    let scheme=starts(s,end_of(s,i,|c|alnum(c)||matches!(c,'+'|'-')),"://");
    let from=scheme.unwrap_or(i);
    let web=["https://","http://"].iter().any(|p|starts(s,i,p).is_some());
    let login=s[from..].iter().take_while(|c|c.is_ascii_graphic()&&**c!='/').any(|c|*c=='@');
    let port=end_of(s,from,|c|alnum(c)||matches!(c,'.'|'-'));
    let host=text(&s[from..port]).to_ascii_lowercase();
    let lark=host.contains('.')&&host.split('.').any(|p|["feishu","larksuite","larkoffice"].iter().any(|n|p.starts_with(n)));
    if !web&&!(scheme.is_some()&&login)&&!(lark&&s.get(port)==Some(&'/')){return None}
    let (mut end,mut depth,mut query)=(from,0,None);
    while let Some(&c)=s.get(end){
        match c{
            '?'|'#'=>query=query.or(Some(end)),
            '('=>depth+=1,
            ')' if depth==0=>break,
            ')'=>depth-=1,
            // A Chinese search word belongs to the query, the sentence after it does not.
            _ if !c.is_ascii()=>if query.is_none()||!c.is_alphanumeric()||s[end-1].is_ascii()&&!"=+&#".contains(s[end-1]){break},
            _ if !c.is_ascii_graphic()||"<>\"'\x60|\\{}[]^".contains(c)=>break,
            _=>()
        }
        end+=1
    }
    while end>from&&".,;:!?*_~".contains(s[end-1]){end-=1}
    if end==from{return None}
    let kept=&s[from..query.map_or(end,|q|q.min(end))];
    let hidden=lark||login||!host.trim_end_matches('.').contains('.')||host.chars().all(|c|c.is_ascii_digit()||c=='.')||
        [".local",".lan",".home",".corp",".internal",".intranet",".localhost"].iter().any(|t|host.ends_with(t));
    if hidden{return Some((end,HIDDEN.into()))}
    let (mut safe,mut k)=(text(&s[i..from]),0);
    while k<kept.len(){
        // A Git revision belongs to a public address.
        match identifier(kept,k).filter(|e|e-k!=40||!kept[k..*e].iter().all(char::is_ascii_hexdigit)){
            Some(e)=>{safe.push_str(HIDDEN);k=e},
            None=>{safe.push(kept[k]);k+=1}
        }
    }
    Some((end,safe))
}
fn tex(name:&str)->bool{
    let rest=name.trim_start_matches(|c:char|c.is_ascii_alphabetic());
    let word=&name[..name.len()-rest.len()];
    !word.is_empty()&&(rest.starts_with(['{','^'])||rest.starts_with("_{")||!rest.starts_with('.')&&TEX.split(' ').any(|t|t==word))
}
// A folder of this computer, not a map such as `P:\mathcal{H}\to`.
fn path(s:&[char],i:usize)->Option<usize>{
    if i>0&&(alnum(s[i-1])||matches!(s[i-1],'_'|'\\'|'}')){return None}
    if ["~/","/home/","/Users/","/root/","/mnt/"].iter().any(|p|p.chars().eq(s[i..].iter().copied().take(p.len()))){return Some(path_end(s,i,'/'))}
    let drive=s[i].is_ascii_alphabetic()&&s.get(i+1)==Some(&':');
    let root=if drive{i+2}else{i};
    if !(matches!(s.get(root),Some('\\'))&&(drive||s.get(root+1)==Some(&'\\'))||drive&&s.get(root)==Some(&'/')){return None}
    let name=end_of(s,root,|c|matches!(c,'\\'|'/'));
    if !s.get(name).is_some_and(|c|c.is_alphanumeric()||matches!(c,'_'|'.'|'$'|'%'|'~')){return None}
    let end=path_end(s,i,'\\');
    let body=text(&s[name..end]);
    let mut parts=body.split('\\').filter(|p|!p.is_empty());
    let first=parts.next().unwrap_or_default();
    // `"x:\n"` ends in an escape.
    if first.len()<2&&parts.clone().next().is_none(){return None}
    if s[root]=='\\'&&tex(first)&&(first.contains(['{','^'])||parts.clone().all(tex))||!drive&&parts.next().is_none_or(|p|p.len()<2){return None}
    Some(end)
}
// Folder names may hold spaces and Chinese. Go on over them only while the same word holds another separator.
fn path_end(s:&[char],i:usize,sep:char)->usize{
    if i>0&&matches!(s[i-1],'"'|'\''|'\x60')&&let Some(n)=s[i..].iter().position(|c|*c==s[i-1]||"<>|*?".contains(*c)).filter(|n|s[i+n]==s[i-1]){return i+n}
    let stop=|c:char|c.is_whitespace()||!c.is_ascii()&&!c.is_alphanumeric()||"\"'\x60<>|*?".contains(c);
    let word=|i:usize|text(&s[i..end_of(s,i,|c|!stop(c))]);
    let (mut end,mut name,mut depth)=(i,i,0);
    while let Some(&c)=s.get(end){
        let plain=s[name..end].iter().all(char::is_ascii);
        if c=='\\'||c=='/'{name=end+1}
        else if c==' '&&sep=='\\'{
            let next=word(end+1);
            if s[name..end].contains(&'.')||!next.split_once('\\').is_some_and(|(a,b)|!a.is_empty()&&!a.ends_with(':')&&!tex(b)){break}
        }else if stop(c)||matches!(c,')'|']')&&depth==0{break}
        else if matches!(c,'('|'['){depth+=1}
        else if matches!(c,')'|']'){depth-=1}
        else if matches!(c,','|';')||!c.is_ascii()&&plain&&end>name{
            let rest=word(end);
            if !rest.contains(sep)&&!rest.split_once('.').is_some_and(|(_,e)|e.starts_with(|c:char|c.is_ascii_alphabetic())){break}
        }
        end+=1
    }
    while end>i+1&&".,;:!".contains(s[end-1]){end-=1}
    end
}
// A credential or a form field about a person: the name stays, the value goes.
fn field(s:&[char],i:usize)->Option<(usize,String)>{
    if let Some(j)=starts(s,i,"bearer")&&s.get(j)==Some(&' '){
        return Some((end_of(s,end_of(s,j,|c|c==' '),|c|c.is_ascii_graphic()&&!"\"'\x60,;".contains(c)),HIDDEN.into()))
    }
    let name=|list:&[&str]|list.iter().find_map(|k|starts(s,i,k).filter(|j|!k.is_ascii()||!s.get(*j).is_some_and(|c|alnum(*c)||*c=='_')));
    let (secret,personal)=(name(SECRETS),name(PERSONAL));
    let mut j=secret.or(personal).or_else(||name(TOKENS))?;
    let word=text(&s[i..j]).to_lowercase();
    let word=word.starts_with("pass")||matches!(word.as_str(),"密码"|"口令");
    if matches!(s.get(j),Some('('|'（'))&&let Some(n)=s[j..].iter().take(24).position(|c|matches!(c,')'|'）')){j+=n+1}
    let sign=end_of(s,j,|c|" \t\"'\x60*]".contains(c));
    let assigned=matches!(s.get(sign),Some('='|':'|'：'));
    let mut from=if assigned{end_of(s,sign+1,|c|" \t=>*".contains(c))}else{end_of(s,sign,|c|" \t是为".contains(c))};
    let quote=s.get(from).copied().filter(|c|"\"'\x60“「".contains(*c)).map(|c|match c{'“'=>'”','「'=>'」',c=>c});
    if quote.is_some(){from+=1}
    if assigned&&(secret.is_some()||personal.is_some()){
        if from>=s.len(){return None}
        let mut end=from;
        while let Some(&c)=s.get(end){
            let next=s.get(end+1);
            if quote.is_some_and(|q|q==c)||quote.is_none()&&("，；。、）」|".contains(c)||c.is_whitespace()&&next.is_some_and(|c|!c.is_ascii())||
                matches!(c,','|';')&&next.is_none_or(|c|c.is_whitespace())){break}
            end+=1
        }
        // Without the sign the line no longer reads as an assignment.
        if secret.is_some(){return Some((end+usize::from(quote.is_some()&&end<s.len()),text(&s[i..sign]).trim_end().to_owned()+" "+HIDDEN))}
        return Some((end,text(&s[i..from])+HIDDEN))
    }
    let end=end_of(s,from,|c|c.is_ascii_graphic()&&!"\"'\x60()[]{}<>,;|.".contains(c));
    let value=&s[from..end];
    let least=if word{4}else if assigned{8}else{12};
    (personal.is_none()&&value.len()>=least&&s.get(end)!=Some(&'(')&&value.iter().any(char::is_ascii_digit)&&(word||value.iter().any(char::is_ascii_alphabetic)))
        .then(||(end,text(&s[i..from])+HIDDEN))
}
// `T@H.conj()` and `W@self.weight` are products, `5mW@852.3nm` is a laser.
fn mail(s:&[char],i:usize)->Option<usize>{
    if !alnum(s[i])||i>0&&(alnum(s[i-1])||s[i-1]=='_'){return None}
    let at=end_of(s,i,|c|alnum(c)||"._%+-".contains(c));
    if s.get(at)!=Some(&'@')||at<i+2||!(alnum(s[at-1])||s[at-1]=='_')||s[..at].ends_with(&['.','T'])||s[..at].ends_with(&['.','H']){return None}
    let mut end=end_of(s,at+1,|c|alnum(c)||matches!(c,'.'|'-'));
    let next=s.get(end).copied().unwrap_or(' ');
    while end>at+1&&!alnum(s[end-1]){end-=1}
    let domain=text(&s[at+1..end]);
    let top=domain.rsplit('.').next().unwrap_or_default();
    let known=["cn","com","edu","org","net","de","uk","fr","jp","ch"].contains(&top);
    (domain.contains('.')&&domain.split('.').all(|p|!p.is_empty())&&top.len()>1&&top.bytes().all(|b|b.is_ascii_alphabetic())&&
        (top==top.to_lowercase()||domain==domain.to_uppercase())&&(known||!matches!(next,'('|'['|'_'|'@')&&!domain.starts_with("self.")&&
        !["real","imag","conj","dag","data","values","trans","diag","dot","inv","full","mat","shape"].contains(&top))).then_some(end)
}
fn identifier(s:&[char],i:usize)->Option<usize>{
    let part=|c:char|alnum(c)||matches!(c,'-'|'_');
    if !alnum(s[i])||i>0&&alnum(s[i-1]){return None}
    let end=end_of(s,i,part);
    let low=text(&s[i..end]).to_ascii_lowercase();
    if low.len()>15&&(i==0||!part(s[i-1]))&&["sk-","ghp_","github_pat_","gho_","ghs_","akia"].iter().any(|p|low.starts_with(p)){return Some(end)}
    // A signed session token. The part after the first dot names the account.
    if low.len()>15&&(i==0||!part(s[i-1]))&&low.starts_with("eyj"){return Some(i+text(&s[i..end_of(s,i,|c|part(c)||c=='.')]).trim_end_matches('.').len())}
    if low.len()>=36&&has_session_identifier(&low[..36])&&!low[36..].starts_with(alnum){return Some(i+36)}
    if let Some(tail)=["ou_","oc_","on_","om_"].iter().find_map(|p|low.strip_prefix(p))&&tail.len()-tail.trim_start_matches(|c:char|c.is_ascii_hexdigit()).len()>=16{return Some(end)}
    let word=low.strip_prefix("cli_").unwrap_or(&low);
    let n=word.find(|c:char|!alnum(c)).unwrap_or(word.len());
    let digits=word[..n].bytes().filter(u8::is_ascii_digit).count();
    // Three letters: a long decimal with an exponent is a number.
    let long=if word.len()<low.len(){n>=16||n>=12&&digits>0}else{n>=32&&digits>0&&n-digits>2};
    long.then_some(i+low.len()-word.len()+n)
}
// A mobile number or an ID card number standing alone. Frequencies, counts and rows of a table are neither.
fn number(s:&[char],i:usize)->Option<usize>{
    let digit=|i:usize|s.get(i).is_some_and(char::is_ascii_digit);
    if i>0&&(alnum(s[i-1])||matches!(s[i-1],'.'|'_'|'+'))||!digit(i)&&s[i]!='+'{return None}
    let alone=|end:usize|!s.get(end).is_some_and(|c|alnum(*c)||*c=='_')&&!(s.get(end)==Some(&'.')&&digit(end+1));
    let run=end_of(s,i,|c|c.is_ascii_digit());
    let value=|a:usize,b:usize|text(&s[a..b]).parse::<u32>().unwrap_or(0);
    if (run-i==18||run-i==17&&matches!(s.get(run),Some('X'|'x')))&&alone(i+18)&&
        (1900..2100).contains(&value(i+6,i+10))&&(1..13).contains(&value(i+10,i+12))&&(1..32).contains(&value(i+12,i+14)){return Some(i+18)}
    let mut end=["+86","0086","86"].iter().find_map(|p|starts(s,i,p)).map_or(i,|n|n+usize::from(matches!(s.get(n),Some(' '|'-'))));
    if s.get(end)!=Some(&'1')||!matches!(s.get(end+1),Some('3'..='9')){return None}
    let mut groups=false;
    for size in [3,4,4]{
        if size==4&&matches!(s.get(end),Some(' '|'-')){end+=1;groups=true}
        if !(end..end+size).all(digit){return None}
        end+=size
    }
    let gap=|c:char|matches!(c,' '|','|'\t');
    let (before,after)=(text(&s[..i]),text(&s[end..]));
    if (groups||s[..end].ends_with(&['0';5]))&&(before.trim_end_matches(gap).ends_with(|c:char|c.is_ascii_digit())||after.trim_start_matches(gap).starts_with(|c:char|c.is_ascii_digit())){return None}
    let unit=after.trim_start();
    let word=unit.split(|c:char|!c.is_alphabetic()||!c.is_ascii()&&c!='μ'&&c!='µ').next().unwrap_or_default();
    let quantity=unit.starts_with(['个','次','点','帧','倍'])||"Hz kHz MHz GHz mHz rad s ms us μs ns ps fs m mm um μm nm pm K mK uK nK G mG V mV W mW uW A mA J eV counts atoms samples shots".split(' ').any(|u|u==word);
    (alone(end)&&!quantity).then_some(end)
}
/// A chapter keeps its content, only the private piece of a line is replaced.
/// Titles, questions and other short metadata go through `clean_excerpt`.
pub(crate) fn redact(raw:&str,limit:usize)->String{
    let mut out:Vec<String>=vec![];
    let (mut fence,mut display,mut key)=(false,false,false);
    for line in raw.lines(){
        let l=line.trim();
        // The lines of a PEM block below its first one.
        let edges=l.to_ascii_lowercase().matches("private key-----").count();
        if key&&!l.is_empty(){key=edges==0;if !key||l.chars().all(|c|alnum(c)||"+/=".contains(c)){continue}}
        key=edges==1;
        if l.is_empty(){display=false;if out.last().is_some_and(|s|!s.is_empty()){out.push(String::new())}continue}
        if l.starts_with("\x60\x60\x60")||l.starts_with("~~~"){fence=!fence}
        let all:Vec<char>=line.trim_end().chars().collect();
        let math=if fence{vec![false;all.len()]}else{formulas(&all,&mut display)};
        let mut safe=String::new();
        // What follows a replaced piece is looked at like the start of a line.
        let (mut done,mut i)=(0,0);
        while done+i<all.len(){
            let s=&all[done..];
            let place=||if math[done+i]{None}else{path(s,i)};
            match link(s,i).or_else(||field(s,i)).or_else(||place().or_else(||mail(s,i)).or_else(||identifier(s,i)).or_else(||number(s,i)).map(|end|(end,HIDDEN.into()))){
                Some((end,text))=>{safe.push_str(&text);done+=end;i=0},
                None=>{safe.push(s[i]);i+=1}
            }
        }
        out.push(if looks_private(&safe){HIDDEN.into()}else{safe})
    }
    out.join("\n").trim_end().chars().take(limit).collect()
}

/// Some tool adapters return the two printable characters "\n" in a prose
/// paragraph. Restore unambiguous Markdown boundaries without touching TeX
/// control words, escaped backslashes, or code samples.
pub(crate) fn chapter_body(raw:&str)->String{
    let mut out=String::with_capacity(raw.len());
    let mut it=raw.chars().peekable();
    let mut quoted=false;
    let mut prev='\0';
    while let Some(c)=it.next(){
        if c=='\x60'{quoted=!quoted}
        if !quoted&&c=='\\'&&prev!='\\'&&it.peek()==Some(&'n'){
            let mut rest=it.clone();rest.next();
            let next=rest.peek().copied().unwrap_or('\0');
            if !next.is_ascii_alphabetic()&&(!next.is_ascii()||next.is_ascii_whitespace()||
                matches!(next,'#'|'-'|'*'|'|'|'\\'|'>'|'0'..='9'|'\x60')||
                matches!(prev,'。'|'？'|'！'|'：')){
                it.next();out.push('\n');prev='\n';continue
            }
        }
        prev=c;out.push(c)
    }
    out
}

// Strip local locations, timestamps, and arbitrary fields at the IPC boundary.
pub fn validate(input:&Value)->Result<Value,String>{
    if input.is_null(){return Ok(json!([]))}
    let items=input.as_array().ok_or("无效的导入清单。")?;
    let mut saved=vec![];
    let mut seen=HashSet::new();
    for x in items{
        let get=|k:&str|x[k].as_str().unwrap_or("").trim();
        let (key,hash,kind,source,title,body)=(get("key"),get("hash"),get("kind"),get("source"),get("title"),get("body"));
        if ![key,hash].iter().all(|s|s.len()==64&&s.bytes().all(|b|b.is_ascii_hexdigit()))
            || !seen.insert(key)||!matches!(kind,"memory"|"skill"|"asset")||!matches!(source,"Codex"|"Claude Code"|"AI 蒸馏")
            ||title.is_empty()||title.chars().count()>80||title.chars().any(char::is_control)
            ||body.is_empty()||body.len()>256000||body.contains('\0')||looks_private(title)||looks_private(body){
            return Err("请检查选中资料的标题、正文、重复项及疑似凭据。单条上限 256 KB。".into())
        }
        let summary=extract(body,title).1;
        let mut entry=json!({"key":key,"hash":hash,"kind":kind,"source":source,"title":title,"body":body,
            "summary":summary,"category":topic(&format!("{title} {summary}"))});
        if source=="AI 蒸馏" && !get("section").is_empty(){
            let section=get("section");
            if !matches!(section,"OVERVIEW"|"SOUL"|"CONVENTIONS"|"MEMORY"|"SKILL"|"THEORY"|"CASES"|"TROUBLESHOOTING"|"REFERENCES"|"FILE"){
                return Err("专题章节类型无效。".into())
            }
            entry["section"]=json!(section);
            if x["stale"]==true{entry["stale"]=json!(true)}
            if x["own"]==true{entry["own"]=json!(true)}
            let hidden=body.matches(HIDDEN).count();
            if hidden>0{entry["hidden"]=json!(hidden)}
            entry["domain"]=json!(clean(get("domain"),64));
            let refs:Vec<_>=x["sources"].as_array().into_iter().flatten().filter_map(|v|v.as_str())
                .filter(|s|s.len()<70&&s.bytes().all(|c|c.is_ascii_alphanumeric())).take(80).collect();
            entry["sources"]=json!(refs);
            if let Some(questions)=x["queries"].as_array(){
                let list=questions.iter().filter_map(|q|q.as_str()).filter(|q|q.chars().count()<=110&&
                    !q.contains(['\n','\r'])&&clean_excerpt(q,110)==*q).take(4).collect::<Vec<_>>();
                if !list.is_empty(){entry["queries"]=json!(list)}
            }
        }
        if kind=="asset"{
            if entry["section"]!="FILE"||!crate::evidence::valid_filename(get("file")){return Err("授权附件名称无效。".into())}
            entry["file"]=json!(get("file"));
        }
        saved.push(entry);
    }
    let result=json!(saved);
    if items.len()>1500 || result.to_string().len()>12_000_000{return Err("单个机器人最多导入 1500 条、合计 12 MB，请精简正文。".into())}
    Ok(result)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn abstracts_exclude_private_lines(){
        let input="Rb87\nuser@example.org\nou_demo\nC:\\Users\\private\n手机号 13811110000\napi_key=private\nhttps://example.org\nunit Hz";
        assert_eq!(clean_excerpt(input,2048),"Rb87\nunit Hz");
    }
    #[test]fn chapter_boundaries_keep_equations_and_code(){
        assert_eq!(chapter_body(r"一个结论。\n下一段。\n## 复算\n- 下限"),"一个结论。\n下一段。\n## 复算\n- 下限");
        assert_eq!(chapter_body(r"\nu \neq \nabla"),r"\nu \neq \nabla");
        assert_eq!(chapter_body("\x60a\\n中文\x60"),"\x60a\\n中文\x60");
    }
    #[test]fn identifier_filters_keep_skill_names_and_remove_metadata(){
        let t="task-scan\nmask-threshold\nZou_lab_control\nuser ou_demo\noc_private\ncli_example\nsk-disabled\noriginSessionId: demo\n12345678-1234-1234-1234-1234567890ab\n结果";
        assert_eq!(clean_excerpt(t,400),"task-scan\nmask-threshold\nZou_lab_control\n结果")
    }
    #[test]fn extracts_preserve_code_and_scientific_precision(){
        let sample="def det():\n    return 0.123456789123 * (A @ B)\n\n## 观察";
        assert_eq!(clean_excerpt(sample,200),sample);
    }
    #[test]fn chapters_keep_physics_and_hide_only_private_pieces(){
        for line in r#"Cs 钟跃迁频率定义为 9192631770 Hz
Rb87 基态超精细分裂 6834682610.904 Hz，即 6.834682610904 GHz
D2 线频率 384230484.4685 MHz 或 384.2304844685 THz
freqs = [13500000000, 14000000000, 15000000000]
扫描 150 2000 4000 us
光镊功率 5mW@852nm,束腰 1.1 um
5mW@852.3nm 与 5mW@780nm
MOT 线圈电流 12 A @ 55 G/cm
H_rot = U.conj().T@H@U
H_rot = U.conj().T @ H @ U
T@H.conj() 与 W1@self.weight
y = pulse.envelope(t)
dev = open_awg(os.environ["AWG_PORT"])
数据见 Steck 的讲义 https://steck.us/alkalidata/ ,取 D2 线饱和光强 1.67 mW/cm2
Rydberg 阻塞半径约 5.4 um,参考 https://doi.org/10.1103/RevModPhys.82.2313
$P:\mathcal{H}\to\mathcal{K}$ 是到阻塞子空间的投影
映射 P:\mathcal{H}\to 与 f:\mathbb{R} 和 T:\rho\mapsto\sigma
$f:\RR\to\RR$ 与 a \\ b
print("x:\n", x)
resp = client.run(prompt, max_tokens=4096)
磁场扫描范围 1.2 G 到 3.4 G,步长 0.01 G
装载率约 55%,偏振梯度冷却后温度 12 uK
harvard 组用 secret sharing 的比喻解释纠错，authorization 只是授权
量子密钥分发的密钥率为 1 kbps，密钥长度：256 bit
ou_demo cli_example task-scan Zou_lab_control scan_rb87_dipole_trap_loading_v2_final_2024
https://github.com/a/b/blob/4ddf7c2c7ed6d4664e7c17b24f17c20e94225116/x.py"#.lines(){assert_eq!(redact(line,4000),line)}
        for (line,safe) in [
            ("联系人邮箱 zhang@example.edu.cn，","联系人邮箱 ■，"),
            ("password=abc123","password ■"),("密码：abc123，登录后选通道 2。","密码 ■，登录后选通道 2。"),
            ("**密码**：abc123","**密码** ■"),("WiFi 密码是 quantum2021","WiFi 密码是 ■"),
            (r#"{"api_key": "a b", "host": "x"}"#,r#"{"api_key" ■, "host": "x"}"#),
            ("LAB_TOKEN='ab12cd34ef'","LAB_TOKEN='■'"),("Authorization: Bearer abc.def","Authorization: ■"),
            ("姓名：张三，工号：12345，方向：冷原子","姓名：■，工号：■，方向：冷原子"),("手机号：138 1111 0000 微信同号","手机号：■ 微信同号"),
            ("电话 +86 138-1111-0000 找他","电话 ■ 找他"),("手机 13811110000","手机 ■"),("证件 11010519491231002X。","证件 ■。"),
            ("[表](https://example.org/a?key=1#x)","[表](https://example.org/a)"),("见 https://a.feishu.cn/docx/AbC?x=1。","见 ■。"),
            ("http://localhost:8888/lab 打开","■ 打开"),("http://192.168.1.20/scope","■"),("http://nas/data","■"),("rtsp://admin:abc@example.org/1","■"),
            (r"存到 C:\Users\张三\实验 数据\a.csv。","存到 ■。"),(r"在 D:\data下面，H\psi=E\psi",r"在 ■下面，H\psi=E\psi"),(r"\\server\share\x","■"),
            ("cp ~/lab/a.csv data/b.csv","cp ■ data/b.csv"),("/home/x/a.py:3 报错","■ 报错"),("/Users/x，/root/a，/mnt/c/x","■，■，■"),
            ("ou_7d8a6e6df7621556ce0d21922b676706ccs","■"),("cli_9f5343c580712544","■"),("sk-abcdefghijklmnop","■"),("AKIAIOSFODNN7EXAMPLE","■"),
            ("登录 eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ6aGFuZyJ9.c2ln_bmF0dXJl.","登录 ■."),("token: eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ6aGFuZyJ9.c2ln","token: ■.■"),
            ("会话 12345678-1234-1234-1234-1234567890ab","会话 ■"),("d41d8cd98f00b204e9800998ecf8427e","■"),
            ("-----BEGIN PRIVATE KEY-----\nMIIEowIBAAKCAQEAu1SU\nabc=\n-----END PRIVATE KEY-----\nMOT","■\nMOT")]{
            let safe=safe.replace('■',HIDDEN);
            assert_eq!(redact(line,4000),safe);assert_eq!(redact(&safe,4000),safe);assert!(!looks_private(&safe),"{safe}")
        }
        assert_eq!(redact("\n一\n\n\n二  \n",400),clean_excerpt("\n一\n\n\n二  \n",400));
    }
    #[test]fn deeply_nested_skills_keep_their_source(){
        let dir=env::temp_dir().join(format!("nested-skills-{}",std::process::id()));
        let mut folder=dir.join("skills");
        for _ in 0..14{folder.push("sub")}
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("SKILL.md"),"A complete method record").unwrap();
        let mut scan=Scan::default();scan.client(&dir,"Claude Code");
        assert_eq!(scan.limited,0);assert_eq!(scan.items.len(),1);
        fs::remove_file(folder.join("SKILL.md")).unwrap();
        for p in folder.ancestors().take_while(|p|p.starts_with(&dir)){fs::remove_dir(p).unwrap()}
    }
    #[test]fn research_can_read_a_large_note_that_raw_import_cannot_publish(){
        let dir=env::temp_dir().join(format!("long-note-{}",std::process::id()));
        fs::create_dir_all(dir.join("memories")).unwrap();
        let path=dir.join("memories/long.md");
        fs::write(&path,format!("{}\nEnd of reviewed note","long note\n".repeat(40000))).unwrap();
        let mut scan=Scan::default();scan.client(&dir,"Codex");
        assert_eq!(scan.items.len(),1);
        assert!(scan.items[0]["body"].as_str().unwrap().ends_with("End of reviewed note"));
        let ui=raw_projection(scan);
        assert_eq!(ui["available"]["memory"],1);
        assert_eq!(ui["items"],json!([]));
        fs::remove_file(path).unwrap();fs::remove_dir(dir.join("memories")).unwrap();
        fs::remove_dir(dir).unwrap()
    }
    #[test] fn discover_and_review(){
        let dir=env::temp_dir().join(format!("lr-scan-{}",std::process::id()));
        let skill=dir.join("skills/x");let memory=dir.join("projects/p/memory");
        fs::create_dir_all(&skill).unwrap();fs::create_dir_all(&memory).unwrap();
        fs::write(skill.join("SKILL.md"),"---\nname: optics\ndescription: 测量校准\n---\nbody").unwrap();
        fs::write(memory.join("safe.md"),"# 模拟\n先确定边界条件").unwrap();
        fs::write(memory.join("private.md"),"api_key=do-not-publish").unwrap();
        fs::write(dir.join("projects/p/chat.jsonl"),"private").unwrap();
        let mut scan=Scan::default();scan.client(&dir,"Claude Code");
        assert_eq!(scan.skipped,1);assert_eq!(scan.items.len(),2);
        let item=scan.items.iter().find(|v|v["kind"]=="skill").unwrap();
        assert_eq!(item["category"],"实验与工艺");
        let published=validate(&json!([item])).unwrap();
        assert!(!published.to_string().contains("location"));
        assert!(!published.to_string().contains("边界"));
        assert!(validate(&json!([item,item])).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
