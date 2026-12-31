//! The page without a window, for a server: this program serves it, on this computer only, and a browser elsewhere comes through SSH
//! (docs/linux.md). Whoever has the page can do everything that the window can. So a browser is let in once with a code that only this
//! account can make, and every request has to come from the page itself.
use crate::{agreed,asset,os,workspace,RULES};
use serde_json::{json,Value};
use std::{fs,io::{self,Read,Write},net::{TcpListener,TcpStream},path::{Path,PathBuf},sync::{Arc,Mutex,atomic::{AtomicUsize,Ordering},mpsc},
    thread,time::{Duration,Instant}};

type Res<T>=Result<T,String>;
#[cfg(target_os="linux")] const PORT:u16=8737;
const COOKIE:&str="labtwin=";
/// The largest head and the largest body of a request, and how many are served at a time.
const HEAD:usize=16*1024;
const BODY:usize=16*1024*1024;
const MANY:usize=64;
/// So long a browser may take for a request, and so long a code lets one in.
const PATIENCE:Duration=Duration::from_secs(30);
const CODE:Duration=Duration::from_secs(600);
const CLOSED:&str="这个浏览器还没有打开 LabTwin 的权限，或者权限已经失效。请在服务器上运行 sudo -Hu labtwin /opt/labtwin/LabTwin --address，再打开它给出的网址。";
const FOREIGN:&str="这个请求不是从 LabTwin 的页面来的。";
const BROKEN:&str="LabTwin 看不懂这个请求。";

/// Pages for the browser of whoever looks at LabTwin. They go with the next reply.
static VISITS:Mutex<Vec<String>>=Mutex::new(Vec::new());
pub fn visit(url:&str)->bool{
    if !url.starts_with("https://"){return false}
    VISITS.lock().unwrap_or_else(|e|e.into_inner()).push(url.to_owned());
    true
}

/// What counts of a request.
#[derive(Debug,PartialEq,Default)]
struct Head{post:bool,path:String,host:String,origin:Option<String>,cookie:String,length:usize}
/// Anything unusual is refused: a header that counts and comes twice, a body without a length, a second line of a header.
fn parse(raw:&[u8])->Option<Head>{
    let mut lines=std::str::from_utf8(raw).ok()?.split("\r\n");
    let first=lines.next()?.split(' ').collect::<Vec<_>>();
    let [method,path,"HTTP/1.1"|"HTTP/1.0"]=first[..]else{return None};
    if !matches!(method,"GET"|"POST")||!path.starts_with('/'){return None}
    let (mut host,mut origin,mut cookie,mut length)=(None,None,None,None);
    for line in lines{
        let (name,value)=line.split_once(':')?;
        if name.is_empty()||!name.bytes().all(|b|b.is_ascii_alphanumeric()||b"-_".contains(&b)){return None}
        let slot=match name.to_ascii_lowercase().as_str(){
            "host"=>&mut host,"origin"=>&mut origin,"cookie"=>&mut cookie,"content-length"=>&mut length,
            "transfer-encoding"=>return None,
            _=>continue
        };
        if slot.replace(value.trim().to_owned()).is_some(){return None}
    }
    let post=method=="POST";
    let length=match length{
        Some(n)=>n.parse::<usize>().ok().filter(|size|*size<=BODY&&n.bytes().all(|b|b.is_ascii_digit()))?,
        None if post=>return None,
        None=>0
    };
    Some(Head{post,path:path.to_owned(),host:host?,origin,cookie:cookie.unwrap_or_default(),length})
}
/// This computer by its own name. A page elsewhere that lets its name point here (DNS rebinding) brings that name.
/// The number belongs to the tunnel and can be another one than ours.
fn local(host:&str)->bool{
    let (name,port)=host.split_once(':').unwrap_or((host,"80"));
    matches!(name,"127.0.0.1"|"localhost")&&port.parse::<u16>().is_ok()&&port.bytes().all(|b|b.is_ascii_digit())
}
/// Takes as long wherever the two differ.
fn same(a:&str,b:&str)->bool{a.len()==b.len()&&a.bytes().zip(b.bytes()).fold(0,|all,(a,b)|all|(a^b))==0}

#[derive(Debug,PartialEq)]
enum Way<'a>{Enter(&'a str),Show(&'a str),Ask}
/// What becomes of a request. `key` is what a browser that was let in has as its cookie.
fn judge<'a>(head:&'a Head,key:&str)->Result<Way<'a>,(u16,&'static str)>{
    let own=format!("http://{}",head.host);
    if !local(&head.host)||head.origin.as_ref().is_some_and(|o|*o!=own){return Err((403,FOREIGN))}
    if !head.post&&let Some(code)=head.path.strip_prefix("/enter?"){return Ok(Way::Enter(code))}
    if key.is_empty()||!head.cookie.split(';').any(|c|c.trim().strip_prefix(COOKIE).is_some_and(|v|same(v,key))){return Err((403,CLOSED))}
    if !head.post{return Ok(Way::Show(&head.path))}
    // A browser names the page that sends something.
    if head.origin.is_none(){return Err((403,FOREIGN))}
    if head.path=="/ipc"{Ok(Way::Ask)}else{Err((404,BROKEN))}
}

fn secret()->Res<String>{Ok(os::random().ok_or("系统没有给出随机数。")?.iter().map(|b|format!("{b:02x}")).collect())}
/// The key of this account's browsers. It stays the same, so that a page goes on after an update.
fn key(dir:&Path)->Res<String>{
    let file=dir.join("page.key");
    if let Ok(key)=fs::read_to_string(&file)&&key.len()==64{return Ok(key)}
    let key=secret()?;
    workspace::replace(dir,&file,key.as_bytes())?;
    Ok(key)
}
fn code(dir:&Path)->Res<String>{
    let code=secret()?;
    workspace::replace(dir,&dir.join("page.code"),code.as_bytes())?;
    Ok(code)
}
/// A code holds once, and not for long. Then the address in the history of a browser is worth nothing.
fn enter(dir:&Path,said:&str)->bool{
    let file=dir.join("page.code");
    let young=fs::metadata(&file).and_then(|m|m.modified()).is_ok_and(|t|t.elapsed().is_ok_and(|age|age<CODE));
    young&&fs::read_to_string(&file).is_ok_and(|code|code.len()==64&&same(&code,said))&&fs::remove_file(file).is_ok()
}
/// What the person needs to open the page.
#[cfg(target_os="linux")]
pub fn address()->Res<String>{
    Ok(format!("先在你自己的电脑上运行，并让它开着：\n  ssh -L {PORT}:127.0.0.1:{PORT} <你的账户>@<这台服务器>\n再在那台电脑的浏览器里打开（10 分钟内有效，只能用一次）：\n  http://127.0.0.1:{PORT}/enter?{}",code(&crate::data()?)?))
}

type Answer=Box<dyn FnOnce(String)+Send>;
struct Room{dir:PathBuf,key:String,asked:mpsc::Sender<(Value,Answer)>}
/// Until the program ends. `take` gets the requests of the page one after the other.
fn serve(on:TcpListener,dir:PathBuf,take:impl Fn(Value,Answer)+Send+'static)->Res<()>{
    let (asked,line)=mpsc::channel::<(Value,Answer)>();
    let room=Arc::new(Room{key:key(&dir)?,dir,asked});
    thread::spawn(move||for (req,to) in line{take(req,to)});
    static OPEN:AtomicUsize=AtomicUsize::new(0);
    for stream in on.incoming(){
        let Ok(stream)=stream else{thread::sleep(Duration::from_millis(100));continue};
        if OPEN.fetch_add(1,Ordering::AcqRel)>=MANY{OPEN.fetch_sub(1,Ordering::AcqRel);continue}
        let room=room.clone();
        thread::spawn(move||{
            let _=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||room.hear(stream)));
            OPEN.fetch_sub(1,Ordering::AcqRel);
        });
    }
    Ok(())
}
impl Room{
    /// One request for each connection.
    fn hear(&self,mut with:TcpStream)->io::Result<()>{
        with.set_read_timeout(Some(PATIENCE))?;with.set_write_timeout(Some(PATIENCE))?;
        let Some((head,mut body))=head(&mut with)?else{return say(&mut with,400,"text/plain","",BROKEN.as_bytes())};
        match judge(&head,&self.key){
            Err((status,why))=>say(&mut with,status,"text/plain","",why.as_bytes()),
            Ok(Way::Enter(code)) if enter(&self.dir,code)=>
                say(&mut with,303,"text/plain",&format!("Location: /\r\nSet-Cookie: {COOKIE}{}; Path=/; HttpOnly; SameSite=Strict\r\n",self.key),b""),
            Ok(Way::Enter(_))=>say(&mut with,403,"text/plain","",CLOSED.as_bytes()),
            Ok(Way::Show(path))=>match file(path){
                Some((bytes,mime))=>say(&mut with,200,mime,"",&bytes),
                None=>say(&mut with,404,"text/plain","",b"")
            },
            Ok(Way::Ask)=>{
                if body.len()>head.length{return say(&mut with,400,"text/plain","",BROKEN.as_bytes())}
                let had=body.len();
                body.resize(head.length,0);
                with.read_exact(&mut body[had..])?;
                match serde_json::from_slice::<Value>(&body){
                    Ok(req) if req.is_object()=>self.ask(&mut with,req),
                    _=>say(&mut with,400,"text/plain","",BROKEN.as_bytes())
                }
            }
        }
    }
    /// The answer begins at once and ends with the reply. Some take an hour, and a browser that hears nothing gives up.
    fn ask(&self,with:&mut TcpStream,req:Value)->io::Result<()>{
        let (to,reply)=mpsc::channel();
        if self.asked.send((req,Box::new(move|text|{let _=to.send(text);}))).is_err(){return say(with,500,"text/plain","",BROKEN.as_bytes())}
        with.write_all(top(200,"application/json","").as_bytes())?;
        loop{
            match reply.recv_timeout(Duration::from_secs(15)){
                Ok(text)=>{
                    let visits=std::mem::take(&mut *VISITS.lock().unwrap_or_else(|e|e.into_inner()));
                    return with.write_all(format!("{{\"visit\":{},\"reply\":{text}}}",json!(visits)).as_bytes())
                }
                Err(mpsc::RecvTimeoutError::Timeout)=>with.write_all(b" ")?,
                Err(_)=>return Ok(())
            }
        }
    }
}
/// The head of a request, and what has come of its body already. None: there is none that we would take.
fn head(from:&mut impl Read)->io::Result<Option<(Head,Vec<u8>)>>{
    let (mut all,mut part,begin)=(Vec::new(),[0;4096],Instant::now());
    loop{
        let n=from.read(&mut part)?;
        all.extend_from_slice(&part[..n]);
        if let Some(end)=all.windows(4).position(|w|w==b"\r\n\r\n"){
            let body=all.split_off(end+4);
            return Ok(parse(&all[..end]).map(|head|(head,body)))
        }
        if n==0||all.len()>HEAD||begin.elapsed()>PATIENCE{return Ok(None)}
    }
}
/// The files of the page, and before them all the one that stands for the window.
fn file(path:&str)->Option<(Vec<u8>,&'static str)>{
    if path=="/host.js"{return Some((include_str!("page.js").replace("{{START}}",if agreed(false){"#updated-all"}else{""}).into_bytes(),"text/javascript"))}
    let (bytes,mime)=asset(path);
    let bytes=bytes?.to_vec();
    Some((if path=="/"{String::from_utf8_lossy(&bytes).replacen("<script ","<script src=\"host.js\"></script><script ",1).into_bytes()}else{bytes},mime))
}
fn top(status:u16,mime:&str,more:&str)->String{
    let word=match status{200=>"OK",303=>"See Other",400=>"Bad Request",403=>"Forbidden",404=>"Not Found",_=>"Internal Server Error"};
    format!("HTTP/1.1 {status} {word}\r\nContent-Type: {mime}; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\
        Cross-Origin-Resource-Policy: same-origin\r\nContent-Security-Policy: {RULES}; connect-src 'self'\r\nConnection: close\r\n{more}\r\n")
}
fn say(to:&mut TcpStream,status:u16,mime:&str,more:&str,body:&[u8])->io::Result<()>{
    to.write_all(top(status,mime,&format!("Content-Length: {}\r\n{more}",body.len())).as_bytes())?;
    to.write_all(body)
}

/// The service: the robots have their model as long as it runs, whether anybody looks at the page or not.
#[cfg(target_os="linux")]
pub fn boot()->Res<()>{
    os::docker::allowed()?;
    let on=TcpListener::bind(("127.0.0.1",PORT)).map_err(|_|format!("127.0.0.1:{PORT} 已被占用。LabTwin 可能已经在运行。"))?;
    crate::begin(false);
    println!("LabTwin v{} 在 127.0.0.1:{PORT}。打开页面的网址用 LabTwin --address 取得。",env!("CARGO_PKG_VERSION"));
    serve(on,crate::data()?,crate::take)
}
/// A server has no taskbar.
#[cfg(target_os="linux")]
pub fn call_owner(){}

#[cfg(test)]
mod tests{
    use super::*;
    const KEY:&str="0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    fn get(more:&str)->Option<Head>{parse(format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:8737{more}").as_bytes())}
    #[test] fn only_a_plain_request_is_read(){
        let head=parse(b"POST /ipc HTTP/1.1\r\nHOST: localhost:9\r\nOrigin:http://localhost:9\r\ncookie: a=b; labtwin=x\r\nContent-Length: 12\r\nAccept: */*").unwrap();
        assert_eq!(head,Head{post:true,path:"/ipc".into(),host:"localhost:9".into(),origin:Some("http://localhost:9".into()),cookie:"a=b; labtwin=x".into(),length:12});
        assert!(get("").is_some_and(|h|!h.post&&h.origin.is_none()&&h.length==0));
        for more in ["\r\nHost: 127.0.0.1","\r\nCookie: a\r\nCookie: b","\r\nOrigin: a\r\norigin: a","\r\nTransfer-Encoding: chunked","\r\nContent-Length: 1\r\nContent-Length: 1",
            "\r\nContent-Length: +1","\r\nContent-Length: -1","\r\nContent-Length: 16777217","\r\nno colon","\r\nX: a\r\n folded: b","\r\nHost : 127.0.0.1"]{assert!(get(more).is_none(),"{more}")}
        for raw in ["GET / HTTP/1.1","POST / HTTP/1.1\r\nHost: localhost","PUT / HTTP/1.1\r\nHost: localhost","GET http://localhost/ HTTP/1.1\r\nHost: localhost",
            "GET / HTTP/2\r\nHost: localhost","GET /  HTTP/1.1\r\nHost: localhost",""]{assert!(parse(raw.as_bytes()).is_none(),"{raw}")}
    }
    #[test] fn a_request_from_elsewhere_or_without_the_key_does_nothing(){
        let head=|post:bool,path:&str,host:&str,origin:Option<&str>,cookie:&str|Head{post,path:path.into(),host:host.into(),origin:origin.map(Into::into),cookie:cookie.into(),length:0};
        let own=format!("theme=1; labtwin={KEY}");
        let (here,page)=("127.0.0.1:8737",Some("http://127.0.0.1:8737"));
        assert_eq!(judge(&head(true,"/ipc",here,page,&own),KEY),Ok(Way::Ask));
        assert_eq!(judge(&head(true,"/ipc","localhost:1234",Some("http://localhost:1234"),&own),KEY),Ok(Way::Ask));
        assert_eq!(judge(&head(false,"/app.js",here,None,&own),KEY),Ok(Way::Show("/app.js")));
        assert_eq!(judge(&head(false,"/enter?abc",here,None,""),KEY),Ok(Way::Enter("abc")));
        // Another name for this computer, another page, no page at all.
        for host in ["evil.example","evil.example:8737","127.0.0.1.evil.example","127.0.0.1:8737.evil.example","127.0.0.1:","127.0.0.1:x","127.0.0.1:+1","0.0.0.0:8737","localhost@evil.example",""]{
            let origin=format!("http://{host}");
            for origin in [None,Some(origin.as_str())]{
                for (post,path) in [(true,"/ipc"),(false,"/"),(false,"/enter?abc")]{assert_eq!(judge(&head(post,path,host,origin,&own),KEY),Err((403,FOREIGN)),"{host}")}
            }
        }
        for origin in ["http://127.0.0.1:3000","http://localhost:8737","https://127.0.0.1:8737","https://evil.example","null",""]{
            for (post,path) in [(true,"/ipc"),(false,"/"),(false,"/enter?abc")]{assert_eq!(judge(&head(post,path,here,Some(origin),&own),KEY),Err((403,FOREIGN)),"{origin}")}
        }
        assert_eq!(judge(&head(true,"/ipc",here,None,&own),KEY),Err((403,FOREIGN)));
        // The key is wrong, short, long, of another name, or there is none.
        for cookie in ["".to_owned(),"labtwin=".into(),format!("labtwin={}",&KEY[1..]),format!("labtwin={KEY}0"),format!("xlabtwin={KEY}"),KEY.into(),format!("labtwin={}",KEY.replace('0',"1"))]{
            for (post,path) in [(true,"/ipc"),(false,"/"),(false,"/host.js")]{assert_eq!(judge(&head(post,path,here,page,&cookie),KEY),Err((403,CLOSED)),"{cookie}")}
        }
        assert_eq!(judge(&head(false,"/",here,None,"labtwin="),""),Err((403,CLOSED)));
        assert_eq!(judge(&head(true,"/enter?abc",here,page,&own),KEY),Err((404,BROKEN)));
    }
    #[test] fn a_browser_is_let_in_once_and_then_uses_the_page(){
        let dir=os::temp().join(format!("labtwin-page-{}",std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let on=TcpListener::bind("127.0.0.1:0").unwrap();
        let place=on.local_addr().unwrap();
        let own=dir.clone();
        thread::spawn(move||serve(on,own,|req,to|{
            if req["op"]=="link"{assert!(visit("https://open.feishu.cn/app")&&!visit("/home/x")&&!visit("codex://new"));}
            thread::spawn(move||to(json!({"seq":req["seq"],"value":req["args"]}).to_string()));
        }));
        let call=|text:String|{
            let mut with=TcpStream::connect(place).unwrap();
            with.write_all(text.as_bytes()).unwrap();
            let mut all=String::new();with.read_to_string(&mut all).unwrap();all
        };
        let get=|path:&str,cookie:&str|call(format!("GET {path} HTTP/1.1\r\nHost: {place}\r\nCookie: {cookie}\r\n\r\n"));
        let post=|cookie:&str,body:&str|call(format!("POST /ipc HTTP/1.1\r\nHost: {place}\r\nOrigin: http://{place}\r\nCookie: {cookie}\r\nContent-Length: {}\r\n\r\n{body}",body.len()));
        assert!(get("/","").starts_with("HTTP/1.1 403 "));
        let code=code(&dir).unwrap();
        assert!(get(&format!("/enter?{}","0".repeat(64)),"").starts_with("HTTP/1.1 403 "));
        let let_in=get(&format!("/enter?{code}"),"");
        assert!(let_in.starts_with("HTTP/1.1 303 ")&&let_in.contains("\r\nLocation: /\r\n"));
        let cookie=let_in.split_once("Set-Cookie: ").unwrap().1.split_once("; Path=/; HttpOnly; SameSite=Strict\r\n").unwrap().0.to_owned();
        assert!(!let_in.contains(&code)&&get(&format!("/enter?{code}"),"").starts_with("HTTP/1.1 403 "));
        // The page as it is, with the file in front that stands for the window.
        let page=get("/",&cookie);
        assert!(page.contains("connect-src 'self'")&&page.find("host.js").unwrap()<page.find("scale.js").unwrap()&&page.contains("app.js"));
        let stand=get("/host.js",&cookie);
        assert!(stand.starts_with("HTTP/1.1 200 ")&&stand.contains("text/javascript")&&stand.contains("window.ipc=")&&!stand.contains("{{"));
        assert!(get("/page.key",&cookie).starts_with("HTTP/1.1 404 "));
        let reply=|all:&str|serde_json::from_str::<Value>(all.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(reply(&post(&cookie,r#"{"seq":7,"op":"list","args":{"a":"值"}}"#)),json!({"visit":[],"reply":{"seq":7,"value":{"a":"值"}}}));
        assert_eq!(reply(&post(&cookie,r#"{"seq":8,"op":"link"}"#))["visit"],json!(["https://open.feishu.cn/app"]));
        assert!(post("",r#"{"seq":9,"op":"list"}"#).starts_with("HTTP/1.1 403 ")&&post(&cookie,"[]").starts_with("HTTP/1.1 400 "));
        // The key stays when the program starts again. An old code lets nobody in.
        assert_eq!(cookie,format!("{COOKIE}{}",key(&dir).unwrap()));
        let late=super::code(&dir).unwrap();
        fs::File::options().write(true).open(dir.join("page.code")).unwrap().set_modified(std::time::SystemTime::now()-CODE).unwrap();
        assert!(!enter(&dir,&late)&&!enter(&dir,""));
        fs::remove_dir_all(dir).unwrap();
    }
}
