//! What the Codex and the Claude Code of this PC say about themselves: whether somebody is signed in, and which models they have.
use crate::{cli,jobs::Held,os};
use serde_json::{json,Value};
use std::{env,fs,io::{BufRead,BufReader,Read,Write},path::PathBuf,process::{Command,Stdio},thread,time::{Duration,Instant}};
type Res<T>=Result<T,String>;
const LIMIT:usize=2_000_000;
pub(crate) const INVALID:&str="Codex 或 Claude Code 没有返回有效回答。请再试一次。如果反复出现，请在运行 LabTwin 的电脑上检查它的登录和版本。";
pub(crate) const SLOW:&str="Codex 或 Claude Code 没有及时完成，本次请求超时。请先核对已有结果，然后重试。";
pub(crate) const LAUNCH:&str="无法启动 Codex 或 Claude Code，可能正在更新或已被移除。请在运行 LabTwin 的电脑上检查，或在 LabTwin 的「机器人模型」中重新选择。";

/// Where the clients run: an empty folder, so that nothing of a project gets into them.
pub(crate) fn work()->Res<PathBuf>{
    let p=crate::data()?.join("inference");
    fs::create_dir_all(&p).map_err(|_|"无法写入本机工作目录。请检查运行 LabTwin 的电脑的磁盘空间和访问权限。")?;
    Ok(p)
}
fn stream(mut pipe:impl Read+Send+'static)->thread::JoinHandle<Vec<u8>>{
    thread::spawn(move||{
        let mut v=Vec::new();
        let mut b=[0;8192];
        while let Ok(n)=pipe.read(&mut b){
            if n==0{break}
            if v.len()+n<=LIMIT{v.extend_from_slice(&b[..n])}
        }
        v
    })
}
fn capture(mut cmd:Command,input:Vec<u8>,seconds:u64)->Res<(bool,Vec<u8>,Vec<u8>)>{
    let mut held=Held::of(cmd.current_dir(work()?).stdin(Stdio::piped()).stdout(Stdio::piped())
        .stderr(Stdio::piped()).spawn().map_err(|_|LAUNCH)?).map_err(|_|LAUNCH)?;
    let mut to=held.child.stdin.take().ok_or(INVALID)?;
    let out=stream(held.child.stdout.take().ok_or(INVALID)?);
    let err=stream(held.child.stderr.take().ok_or(INVALID)?);
    thread::spawn(move||{let _=to.write_all(&input);});
    let now=Instant::now();
    let code=loop{
        if let Some(s)=held.child.try_wait().map_err(|_|INVALID)?{break s}
        if now.elapsed()>Duration::from_secs(seconds){return Err(SLOW.into())}
        thread::sleep(Duration::from_millis(30));
    };
    drop(held);
    let exit=Instant::now();
    while !out.is_finished()||!err.is_finished(){
        if exit.elapsed()>Duration::from_secs(3){return Err(INVALID.into())}
        thread::sleep(Duration::from_millis(15))
    }
    Ok((code.success(),out.join().unwrap_or_default(),err.join().unwrap_or_default()))
}
pub fn bundled_catalog()->Option<Value>{
    let mut cmd=cli::selected("codex","").ok()?;
    cmd.args(["debug","models","--bundled"]);
    let (ok,out,_)=capture(cmd,vec![],5).ok()?;
    if !ok{return None}
    serde_json::from_slice(&out).ok()
}
/// The first message of Claude Code's own protocol returns its models. Nothing goes to a model and no login is needed.
pub fn claude_catalog(custom:&str)->Option<Value>{
    let mut cmd=cli::selected("claude",custom).ok()?;
    cmd.args(["-p","--input-format","stream-json","--output-format","stream-json","--verbose","--no-session-persistence",
        "--strict-mcp-config","--tools","","--disable-slash-commands","--settings",r#"{"disableAllHooks":true}"#]);
    let ask=json!({"type":"control_request","request_id":"models","request":{"subtype":"initialize"}}).to_string()+"\n";
    let (_,out,_)=capture(cmd,ask.into_bytes(),15).ok()?;
    out.split(|b|*b==b'\n').filter_map(|l|serde_json::from_slice::<Value>(l).ok())
        .find(|v|v["type"]=="control_response").map(|mut v|v["response"]["response"]["models"].take())
}
/// What answers for this robot is there: the program is signed in, or the model service has its key.
pub fn answers(id:&str,kind:&str,custom:&str)->Res<()>{
    if kind=="api"{return crate::workspace::model_key(id,&crate::api::address(custom)?).map(|_|())}
    ready(kind,custom)
}
pub fn ready(kind:&str,custom:&str)->Res<()>{
    let mut cmd=cli::selected(kind,custom)?;
    if kind=="codex"{
        if env::var("CODEX_API_KEY").is_ok_and(|v|!v.trim().is_empty()){return Ok(())}
        cmd.args(["login","status"]);
    }else{
        if ["ANTHROPIC_API_KEY","ANTHROPIC_AUTH_TOKEN","CLAUDE_CODE_USE_BEDROCK","CLAUDE_CODE_USE_VERTEX","CLAUDE_CODE_USE_FOUNDRY"]
            .iter().any(|k|env::var(k).is_ok_and(|v|!v.trim().is_empty())){return Ok(())}
        cmd.args(["auth","status","--json"]);
    }
    let (ok,out,_)=capture(cmd,vec![],12)?;
    let logged_in=if kind=="claude"{serde_json::from_slice::<Value>(&out).is_ok_and(|v|v["loggedIn"]==true)}else{ok};
    if ok&&logged_in{return Ok(())}
    Err(if kind=="codex"{"请在这台电脑上登录 Codex，然后点「续办」。"}
        else{"命令行的 Claude Code 还没有登录，它和 Claude 桌面应用的登录是分开的。请在「机器人模型」里点「登录 Claude Code」，然后点「续办」。"}.into())
}
/// The nonsecret choices in the settings of Codex, without the user's plugins, tool integrations, shell hooks or additional model endpoints.
pub(crate) fn preferences(reader:impl BufRead)->Vec<(String,String)>{
    let mut prefs=vec![];
    for line in reader.lines().map_while(Result::ok).take(400){
        let line=line.trim();
        if line.starts_with('['){break}
        let Some((k,v))=line.split_once('=')else{continue};
        let name=k.trim();
        if !matches!(name,"model"|"model_reasoning_effort"|"service_tier"|"cli_auth_credentials_store"){continue}
        let raw=v.split('#').next().unwrap_or("").trim();
        let Some(value)=raw.strip_prefix('"').and_then(|s|s.strip_suffix('"')).or_else(||raw.strip_prefix('\'').and_then(|s|s.strip_suffix('\''))) else{continue};
        if !value.is_empty()&&value.len()<=96 && value.bytes().all(|c|c.is_ascii_alphanumeric()||b".-_".contains(&c)){
            prefs.push((name.to_owned(),value.to_owned()))
        }
    }
    prefs
}
pub(crate) fn codex_config()->Option<impl BufRead>{
    let home=env::var_os("CODEX_HOME").map(PathBuf::from)
        .or_else(||os::home().map(|p|p.join(".codex"))).filter(|p|p.is_absolute())?;
    Some(BufReader::new(fs::File::open(home.join("config.toml")).ok()?.take(128*1024)))
}
/// The model that the user has set for Codex on this PC.
pub fn own_model()->Option<String>{preferences(codex_config()?).into_iter().find(|(k,_)|k=="model").map(|(_,v)|v)}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn only_nonsecret_choices_of_codex_are_taken_over(){
        let text=r#"model="gpt-test"
service_tier="fast"
env_key="secret"
cli_auth_credentials_store="keyring"
model="--malformed echo"
[projects.example]
model="private""#;
        let list=preferences(text.as_bytes());
        assert_eq!(list.len(),3);
        assert!(!format!("{list:?}").contains("secret"));
        assert_eq!(list[0].1,"gpt-test");
    }
}
