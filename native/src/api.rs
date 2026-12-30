//! The answers of a model service that the owner has named: an address that speaks the Messages API, a key and a model. What the
//! Claude Code in a desk asks goes there as it is, with this model and this key, and what the service says comes back as it is.
//! The key is sealed on this PC and is handed to nothing but the curl of the system, through a pipe.
use crate::{cli,jobs::{self,Held},os,source::Refused,workspace};
use base64::{Engine,engine::general_purpose::STANDARD};
use serde_json::{json,Value};
use std::{env,fs,io::{BufRead,BufReader,Read,Write},path::PathBuf,sync::{Arc,Mutex,Once,atomic::{AtomicU64,Ordering},mpsc},thread,time::{Duration,Instant}};

type Res<T>=Result<T,String>;
const CURL:&str="无法调用系统自带的 curl，请检查系统组件。";
const WRITE:&str="无法写入本机应用目录。请检查磁盘空间和访问权限。";
const ADDRESS:&str="接口地址要以 https:// 开头，不含空格和中文符号，也不带 ? 和 # 后面的部分。请填这家服务给 Claude Code 用的地址，它的文档里叫 ANTHROPIC_BASE_URL。";
const KEY:&str="API 密钥无效或已过期，或者它不能用所选的模型。请在运行 LabTwin 的电脑上打开「机器人模型」核对。";
const EMPTY:&str="这家模型服务的余额或额度用完了。请充值或等额度恢复，或在 LabTwin 中改选模型。";
const FULL:&str="模型服务暂时不接受更多请求（429）";
const LETTERS:&str="密钥里有空格或不能用的字符。请重新复制一次。";
const SEALED:&str="保存的密钥读不出来了。请在 LabTwin 的「机器人模型」里重新填写密钥。";
pub(crate) const NO_KEY:&str="请填写这个接口地址的密钥。";
const FORMAT:&str="模型服务的回答不是 Claude Code 要的格式。请在运行 LabTwin 的电脑上核对接口地址：要填这家服务给 Claude Code 用的那一个。";
const STOPPED:&str="本轮生成已停止。";
const REQUEST:&str="收到的不是模型请求。";
/// What the model reads when its service has answered a search without searching, and what stands before the words of that answer.
const UNSEARCHED:&str="No web search was run: the model service answered this request without searching.";
const INSTEAD:&str=" What its model wrote instead, without any search:\n\n";
/// For the model, in the place of a recording: the Messages API takes none.
const DEAF:&str="（这是一段语音，当前的模型听不了语音）";
/// So much an answer may have that belongs to no conversation. It is what Claude Code asks for from a model that it does not know.
const SHORT:u64=32000;
/// When nothing at all has come from the service for so many seconds, the connection counts as broken.
const SILENCE:&str="600";
/// More than this is no line of an answer, and no no of a service.
const LINE:u64=64<<20;
const NO:usize=1<<20;
/// More than this is no list of models.
const LIST:usize=16<<20;
/// These belong to the way from Claude Code to this PC, or to the one from here to the service.
const OWN:[&str;14]=["authorization","x-api-key","host","content-length","content-type","connection","accept-encoding","transfer-encoding",
    "expect","te","upgrade","keep-alive","proxy-authorization","proxy-connection"];

/// The address as the service names it for Claude Code, which adds /v1/messages itself. So that is not part of it.
pub fn address(given:&str)->Res<String>{
    let mut a=given.trim().trim_end_matches('/');
    for tail in ["/v1/messages","/v1"]{a=a.strip_suffix(tail).unwrap_or(a).trim_end_matches('/');}
    // Without a lock only on this PC: the key travels with every request.
    let known=["https://","http://127.0.0.1:","http://localhost:"].iter()
        .any(|s|a.strip_prefix(s).is_some_and(|rest|rest.starts_with(|c:char|c.is_ascii_alphanumeric())));
    if !known||a.len()>2000||!a.bytes().all(|b|b.is_ascii_graphic())||a.contains(['@','?','#','"','\'','\\','<','>','{','}','|','^','`']){
        return Err(ADDRESS.into())
    }
    Ok(a.to_owned())
}
fn plain(key:&str)->Res<&str>{
    let key=key.trim();
    if key.is_empty()||key.len()>512||!key.bytes().all(|b|b.is_ascii_graphic()){return Err(LETTERS.into())}
    Ok(key)
}
/// The key as only this user of this PC can read it again: sealed by Windows, and on a Mac kept like everything else of the robot in
/// this user's Library, which the system does not seal.
pub fn seal(key:&str)->Res<String>{
    Ok(STANDARD.encode(os::protect(plain(key)?.as_bytes(),true).ok_or("无法在这台电脑上保存密钥。")?))
}
pub fn unseal(sealed:&str)->Res<String>{
    STANDARD.decode(sealed).ok().and_then(|b|os::protect(&b,false)).and_then(|b|String::from_utf8(b).ok())
        .filter(|k|plain(k).is_ok_and(|p|p==k)).ok_or_else(||SEALED.into())
}

/// Why there is no answer. `status`: what kind of no it is for the desk, 0 when nobody wanted the answer any more. `words`: those
/// of the service or of curl, for the window. `said`: the no of the service itself, for Claude Code.
struct Fault{status:u16,sentence:String,words:String,said:Option<(u16,String)>}
impl Fault{
    fn own(status:u16,sentence:&str)->Self{Self{status,sentence:sentence.into(),words:String::new(),said:None}}
    fn refused(self)->Refused{Refused{status:self.status,sentence:self.sentence,said:self.said}}
    fn window(self)->String{if self.words.is_empty(){self.sentence}else{format!("{}\n{}",self.sentence,self.words)}}
}
/// A page in the place of an answer: a proxy, a page to sign in, or another kind of service.
fn page(kind:&str,body:&[u8])->bool{kind.contains("html")||String::from_utf8_lossy(body).trim_start().starts_with('<')}
/// A service may repeat the key in what it says. From there on it stands nowhere: not in the chat, not in the window, not in the
/// desk. It is taken out before anything of that is cut short. A few letters cannot be told from ordinary words, and are no
/// secret either.
fn hide(text:&str,key:&str)->String{if key.len()<8{text.to_owned()}else{text.replace(key,"***")}}
/// What the service says about its no: the message in its JSON, or what it has written plainly.
fn spoken(text:&str)->String{
    match serde_json::from_str::<Value>(text){
        Ok(v)=>{let e=&v["error"];e["message"].as_str().or(e.as_str()).or(v["message"].as_str()).or(v["msg"].as_str()).map(str::to_owned)}
        Err(_)=>Some(text.to_owned())
    }.map(|w|w.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect::<String>()).unwrap_or_default()
}
/// What the service has said no with. Claude Code gets it as it is: it knows the words of many services for a conversation that has
/// become too long, makes room and asks again, and it asks again without what the service does not take. The people in the chat
/// get a sentence. Nothing is read in the words here: only the status counts.
fn refusal(status:u16,kind:&str,body:&[u8])->Fault{
    // What stands before the service often answers with a page of its own. At a status that is over soon it is tried again like any other.
    if page(kind,body){
        let passing=matches!(status,408|409|425|429|500..=599);
        return Fault{status:if passing{529}else{400},sentence:cli::sentence(if passing{"busy"}else{"page"}).into(),words:format!("HTTP {status}"),said:None}
    }
    let text=String::from_utf8_lossy(body).trim().to_owned();
    let words=spoken(&text);
    let said=Some((status,text.clone()));
    match status{
        401|403=>Fault{status:401,sentence:KEY.into(),words,said},
        402=>Fault{status:429,sentence:EMPTY.into(),words,said},
        // Too many requests at a time, or nothing left on the account: both come with this status, and which it is, only the
        // service says. Its words go on to the chat, and the robot asks again by itself until it is taken.
        429=>Fault{status:429,sentence:if words.is_empty(){format!("{FULL}：请求太频繁，或者余额、额度用完了。")}else{format!("{FULL}。服务的原话：{words}")},
            words:String::new(),said},
        // It is tried again, by Claude Code and then by the robot, until the service is there again.
        408|409|425|500..=599=>Fault{status:529,sentence:cli::sentence("busy").into(),words,said:None},
        413=>Fault{status:400,sentence:cli::sentence("length").into(),words,said},
        _=>{
            // Why, only the service knows. Its words are passed on, and nothing is guessed while there are some.
            let sentence=if words.is_empty(){format!("模型服务拒绝了本次请求（{status}），没有说明原因。请在运行 LabTwin 的电脑上核对接口地址和模型名。")}
                else{format!("模型服务拒绝了本次请求（{status}）。服务的原话：{words}")};
            Fault{status:400,sentence,words:String::new(),said}
        }
    }
}

/// A value among the options that curl reads from its input. Nothing in it begins another option.
fn quoted(text:&str)->String{
    let mut out=String::from("\"");
    for c in text.chars(){
        match c{'\\'=>out+="\\\\",'"'=>out+="\\\"",'\t'=>out.push(' '),c if c.is_control()=>(),c=>out.push(c)}
    }
    out+"\""
}
/// What is asked is a file for as long as curl reads it: its input is taken by the key.
struct Body(PathBuf);
impl Drop for Body{fn drop(&mut self){let _=fs::remove_file(&self.0);}}
/// One request to the service. curl ends with it, and then the file goes.
struct Call{held:Held,lines:mpsc::Receiver<Vec<u8>>,errors:Arc<Mutex<Vec<u8>>>,_body:Option<Body>}
impl Call{
    /// `headers`: those of Claude Code, where it is its request. `body`: what is asked. Without one the service is only read.
    fn new(address:&str,path:&str,key:&str,headers:&Value,body:Option<&Value>)->Res<Self>{
        static NUMBER:AtomicU64=AtomicU64::new(0);
        static SWEPT:Once=Once::new();
        let dir=crate::data()?.join("asking");
        fs::create_dir_all(&dir).map_err(|_|WRITE)?;
        // What a program has left here that was ended in the middle.
        SWEPT.call_once(||for old in fs::read_dir(&dir).into_iter().flatten().flatten(){
            if old.metadata().and_then(|m|m.modified()).ok().and_then(|at|at.elapsed().ok()).is_some_and(|age|age>Duration::from_secs(3600)){
                let _=fs::remove_file(old.path());
            }
        });
        let name=format!("{}-{}.json",std::process::id(),NUMBER.fetch_add(1,Ordering::Relaxed));
        let file=match body{
            Some(body)=>{
                let file=Body(dir.join(&name));
                fs::write(&file.0,body.to_string()).map_err(|_|WRITE)?;
                Some(file)
            }
            None=>None
        };
        let mut cmd=os::curl().ok_or(CURL)?;
        // It finds the file by a name of plain letters, wherever the folder is. Only what is the same for every request is an argument.
        cmd.current_dir(&dir).args(["-q","--silent","--show-error","--no-buffer","--proto","=https,http","--connect-timeout","20",
            "--speed-limit","1","--speed-time",SILENCE,"--suppress-connect-headers","--dump-header","-","--config","-"]);
        if let Some(proxy)=cli::proxy(){cmd.env("HTTPS_PROXY",proxy);}
        cmd.env("NO_PROXY",["localhost,127.0.0.1,::1".to_owned(),env::var("NO_PROXY").unwrap_or_default()].join(",").trim_end_matches(','));
        let mut held=Held::start(&mut cmd).map_err(|_|CURL)?;
        let mut options=format!("url = {}\n",quoted(&format!("{address}{path}")));
        if file.is_some(){
            options+=&format!("request = \"POST\"\ndata-binary = {}\nheader = \"content-type: application/json\"\nheader = \"expect:\"\n",quoted(&format!("@{name}")));
        }
        // The request is the one of Claude Code, and it says so itself.
        let mut version=false;
        for (name,value) in headers.as_object().into_iter().flatten(){
            let Some(value)=value.as_str().filter(|v|!v.trim().is_empty())else{continue};
            if OWN.contains(&name.as_str())||name.is_empty()||!name.bytes().all(|b|b.is_ascii_lowercase()||b.is_ascii_digit()||b==b'-'){continue}
            version|=name=="anthropic-version";
            options+=&format!("header = {}\n",quoted(&format!("{name}: {value}")));
        }
        if !version{options+="header = \"anthropic-version: 2023-06-01\"\n";}
        // Some services read the one, some the other.
        options+=&format!("header = {}\nheader = {}\n",quoted(&format!("x-api-key: {key}")),quoted(&format!("authorization: Bearer {key}")));
        let mut to=held.child.stdin.take().ok_or(CURL)?;
        to.write_all(options.as_bytes()).map_err(|_|CURL)?;
        drop(to);
        let output=held.child.stdout.take().ok_or(CURL)?;
        let errors=jobs::tail(held.child.stderr.take().ok_or(CURL)?);
        let (tx,lines)=mpsc::channel();
        thread::spawn(move||{
            let mut output=BufReader::new(output);
            loop{
                let mut line=vec![];
                match (&mut output).take(LINE).read_until(b'\n',&mut line){
                    Ok(n) if n>0&&(n as u64)<LINE=>{
                        let whole=line.last()==Some(&b'\n');
                        if whole{line.pop();}
                        if tx.send(line).is_err()||!whole{break}
                    }
                    _=>break
                }
            }
        });
        Ok(Self{held,lines,errors,_body:file})
    }
    /// The next line that curl prints. None: it has ended.
    fn line(&self,closed:&dyn Fn()->bool)->Result<Option<Vec<u8>>,Fault>{
        loop{
            if closed(){return Err(Fault::own(0,STOPPED))}
            match self.lines.recv_timeout(Duration::from_millis(100)){
                Ok(mut line)=>{
                    if line.last()==Some(&b'\r'){line.pop();}
                    return Ok(Some(line))
                }
                Err(mpsc::RecvTimeoutError::Timeout)=>(),
                Err(_)=>return Ok(None)
            }
        }
    }
    /// curl has ended and the answer is not whole. Why, it says itself.
    fn broken(&mut self)->Fault{
        self.held.wait(Duration::from_secs(3));
        let said=String::from_utf8_lossy(&self.errors.lock().unwrap_or_else(|e|e.into_inner())).trim().to_owned();
        Fault{status:503,sentence:cli::sentence("network").into(),words:said,said:None}
    }
    /// Whether curl has read the answer to its end.
    fn whole(&mut self)->bool{self.held.wait(Duration::from_secs(3))&&self.held.child.try_wait().is_ok_and(|s|s.is_some_and(|s|s.success()))}
    /// The status of the answer and what kind of content it is. A block with a status below 200 is only a note before it.
    fn head(&mut self,closed:&dyn Fn()->bool)->Result<(u16,String),Fault>{
        loop{
            let Some(first)=self.line(closed)?else{return Err(self.broken())};
            let first=String::from_utf8_lossy(&first).into_owned();
            let Some(status)=first.strip_prefix("HTTP/").and_then(|s|s.split(' ').nth(1)).and_then(|s|s.parse::<u16>().ok())else{return Err(self.broken())};
            let mut kind=String::new();
            loop{
                let Some(line)=self.line(closed)?else{return Err(self.broken())};
                if line.is_empty(){break}
                let line=String::from_utf8_lossy(&line).to_ascii_lowercase();
                if let Some(value)=line.strip_prefix("content-type:"){kind=value.trim().to_owned()}
            }
            if status>=200{return Ok((status,kind))}
        }
    }
}

/// One request. `heard` gets every event of the answer, as the Messages API sends them.
fn ask(address:&str,path:&str,key:&str,headers:&Value,request:&Value,closed:&dyn Fn()->bool,heard:&mut dyn FnMut(Value))->Result<(),Fault>{
    // What curl says goes the same way as what the service says.
    asked(address,path,key,headers,request,closed,heard).map_err(|mut fault|{
        (fault.sentence,fault.words)=(hide(&fault.sentence,key),hide(&fault.words,key));
        fault.said=fault.said.map(|(status,body)|(status,hide(&body,key)));
        fault
    })
}
fn asked(address:&str,path:&str,key:&str,headers:&Value,request:&Value,closed:&dyn Fn()->bool,heard:&mut dyn FnMut(Value))->Result<(),Fault>{
    let mut call=Call::new(address,path,key,headers,Some(request)).map_err(|e|Fault::own(500,&e))?;
    let (status,kind)=call.head(closed)?;
    if status!=200||!kind.starts_with("text/event-stream"){
        let mut body=vec![];
        while body.len()<NO&&let Some(line)=call.line(closed)?{body.extend(line);body.push(b'\n')}
        let body=hide(&String::from_utf8_lossy(&body),key).into_bytes();
        return Err(match status{
            400.. =>refusal(status,&kind,&body),
            _ if page(&kind,&body)=>Fault{status:400,sentence:cli::sentence("page").into(),words:format!("HTTP {status}"),said:None},
            _=>Fault{status:400,sentence:FORMAT.into(),words:format!("HTTP {status} {kind}"),said:None}
        })
    }
    let (mut data,mut done)=(Vec::new(),false);
    loop{
        let line=call.line(closed)?;
        if let Some(l)=line.as_ref().filter(|l|!l.is_empty()){
            if let Some(rest)=l.strip_prefix(b"data:"){
                if !data.is_empty(){data.push(b'\n')}
                data.extend(rest.strip_prefix(b" ").unwrap_or(rest));
            }
            continue
        }
        // An empty line ends an event, and so does the end of everything.
        if let Ok(event)=serde_json::from_slice::<Value>(&data)&&event["type"].is_string(){
            if event["type"]=="error"{
                let status=match event["error"]["type"].as_str(){
                    Some("authentication_error")=>401,Some("billing_error")=>402,Some("permission_error")=>403,Some("not_found_error")=>404,
                    Some("request_too_large")=>413,Some("rate_limit_error")=>429,Some("invalid_request_error")=>400,Some("overloaded_error")=>529,_=>500
                };
                return Err(refusal(status,"",hide(&String::from_utf8_lossy(&data),key).as_bytes()))
            }
            done|=event["type"]=="message_stop";
            heard(event);
        }
        data.clear();
        if line.is_none(){break}
    }
    if done{Ok(())}else{Err(call.broken())}
}
/// The same, for the text of the answer alone.
fn said(address:&str,key:&str,request:&Value,closed:&dyn Fn()->bool)->Result<String,Fault>{
    let mut text=String::new();
    ask(address,"/v1/messages",key,&Value::Null,request,closed,&mut |event|{
        if event["delta"]["type"]=="text_delta"{text.push_str(event["delta"]["text"].as_str().unwrap_or(""))}
    })?;
    Ok(text)
}
/// Where the requests of a robot go and with which key. Without them it is like a program that is not signed in.
fn way(robot:&str,settings:&Value)->Result<(String,String),Fault>{
    let address=address(settings["custom"].as_str().unwrap_or("")).map_err(|e|Fault::own(400,&e))?;
    let key=workspace::model_key(robot,&address).map_err(|e|Fault::own(401,&e))?;
    Ok((address,key))
}

/// Where Claude Code asks: the one place for messages, with what it adds behind the question mark. What comes from a desk reaches
/// nothing else of the service with the key.
fn place(headers:&Value)->&str{
    headers[":path"].as_str().filter(|p|{
        let (path,more)=p.split_once('?').unwrap_or((p,""));
        path=="/v1/messages"&&p.len()<=200&&more.bytes().all(|b|b.is_ascii_alphanumeric()||b"=&_-.".contains(&b))
    }).unwrap_or("/v1/messages")
}
/// Answers a request of the Claude Code in a desk. `emit` gets {"pc":"event","event":{…}} for each event of the answer.
pub fn answer(robot:&str,settings:&Value,request:&Value,headers:&Value,closed:&dyn Fn()->bool,emit:&(dyn Fn(Value)+Sync))->Result<(),Refused>{
    let (address,key)=way(robot,settings).map_err(Fault::refused)?;
    pass(&address,&key,&settings["model"],request,headers,closed,emit)
}
/// With this request Claude Code has the service itself search the web: its one tool is the search of the service, not a tool of
/// the desk. What the brain asks for itself has many tools, and is never touched.
fn searching(request:&Value)->bool{
    request["tools"].as_array().is_some_and(|tools|tools.len()==1&&tools[0]["type"].as_str().is_some_and(|kind|kind.starts_with("web_search_")))
}
/// The service says that it searches, or what has come of it.
fn searches(event:&Value)->bool{
    event["type"]=="content_block_start"&&matches!(event["content_block"]["type"].as_str(),Some("server_tool_use"|"web_search_tool_result"))
}
/// A service that knows no search answers such a request like any other, with words of its model, and Claude Code would hand them
/// on as what the search has found. So the answer says what is true, in the form of a service that searches: none was run. What the
/// model has written follows as what it is.
fn unsearched(held:&[Value])->Vec<Value>{
    let said:String=held.iter().filter(|e|e["delta"]["type"]=="text_delta").filter_map(|e|e["delta"]["text"].as_str()).collect();
    let note=if said.trim().is_empty(){UNSEARCHED.to_owned()}else{format!("{UNSEARCHED}{INSTEAD}{}",said.trim())};
    let usage=held.iter().rev().find(|e|e["type"]=="message_delta").map(|e|e["usage"].clone()).filter(Value::is_object).unwrap_or_else(||json!({"output_tokens":0}));
    let block=|n:u64,block:Value|[json!({"type":"content_block_start","index":n,"content_block":block}),json!({"type":"content_block_stop","index":n})];
    let [search,searched]=block(0,json!({"type":"server_tool_use","id":"srvtoolu_none","name":"web_search","input":{}}));
    let [text,written]=block(2,json!({"type":"text","text":""}));
    [vec![search,json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"query\":\"\"}"}}),searched],
        block(1,json!({"type":"web_search_tool_result","tool_use_id":"srvtoolu_none","content":{"type":"web_search_tool_result_error","error_code":"unavailable"}})).to_vec(),
        vec![text,json!({"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":note}}),written,
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn","stop_sequence":null},"usage":usage}),json!({"type":"message_stop"})]].concat()
}
/// The request goes on as it is, with two things of the owner: every question of Claude Code goes to the model that the owner has
/// named, and an answer is a stream here. One thing of an answer is not left as it is: a search that was not run, see unsearched().
fn pass(address:&str,key:&str,model:&Value,request:&Value,headers:&Value,closed:&dyn Fn()->bool,emit:&(dyn Fn(Value)+Sync))->Result<(),Refused>{
    if !request.is_object(){return Err(Fault::own(400,REQUEST).refused())}
    let mut body=request.clone();
    (body["model"],body["stream"])=(model.clone(),json!(true));
    let out=|event:Value|emit(json!({"pc":"event","event":event}));
    let over=if searching(&body){
        // What it writes is held back until it says that it searches, or has ended without.
        let (mut held,mut found)=(vec![],false);
        let over=ask(address,place(headers),key,headers,&body,closed,&mut |event|{
            if found||matches!(event["type"].as_str(),Some("message_start"|"ping")){return out(event)}
            found=searches(&event);
            held.push(event);
            if found{held.drain(..).for_each(&out)}
        });
        if over.is_ok()&&!found{unsearched(&held).into_iter().for_each(&out)}
        over
    }else{ask(address,place(headers),key,headers,&body,closed,&mut |event|out(event))};
    match over{
        Err(fault) if fault.status!=0=>Err(fault.refused()),
        _=>Ok(())
    }
}
/// One answer without tools and without a desk, of which nothing is kept. `ask` holds system, text and media.
pub fn think(robot:&str,settings:&Value,ask:&Value,closed:&dyn Fn()->bool)->Result<String,(u16,String)>{
    let chat=|fault:Fault|if fault.status==0{(500,STOPPED.to_owned())}else{(fault.status,fault.sentence)};
    let (address,key)=way(robot,settings).map_err(chat)?;
    said(&address,&key,&question(&settings["model"],ask),closed).map_err(chat)
}
/// What `think` asks, as the Messages API takes it.
fn question(model:&Value,ask:&Value)->Value{
    let mut content=vec![];
    if let Some(text)=ask["text"].as_str().filter(|t|!t.trim().is_empty()){content.push(json!({"type":"text","text":text}))}
    for m in ask["media"].as_array().into_iter().flatten(){
        content.push(if m["mime"].as_str().is_some_and(|s|s.starts_with("audio/")){json!({"type":"text","text":DEAF})}
            else{json!({"type":"image","source":{"type":"base64","media_type":m["mime"],"data":m["data"]}})});
    }
    if content.is_empty(){content.push(json!({"type":"text","text":"-"}))}
    let mut request=json!({"model":model,"max_tokens":SHORT,"stream":true,"messages":[{"role":"user","content":content}]});
    if let Some(system)=ask["system"].as_str().filter(|s|!s.trim().is_empty()){request["system"]=json!(system)}
    request
}
/// One short question with what stands in the window, saved or not. What it says names the exact problem. `given`: a key that
/// was typed just now. Without one it is the key that this robot has for this address.
pub fn check(id:&str,custom:&str,given:&str,settings:&Value)->Res<Value>{
    const PATIENCE:u64=120;
    let address=address(custom)?;
    let settings=crate::preferences::validate("api",settings)?;
    let key=if given.trim().is_empty(){workspace::model_key(id,&address)?}else{plain(given)?.to_owned()};
    let start=Instant::now();
    let request=json!({"model":settings["model"],"max_tokens":SHORT,"stream":true,"messages":[{"role":"user","content":"Say hello."}]});
    match said(&address,&key,&request,&||start.elapsed().as_secs()>=PATIENCE){
        Ok(text) if !text.trim().is_empty()=>Ok(json!({"ready":true,"provider":"api","seconds":start.elapsed().as_secs().max(1)})),
        Ok(_)=>Err("模型服务有回应，但回答里没有文字。请核对模型名。".into()),
        Err(fault) if fault.status==0=>Err(format!("{PATIENCE} 秒内没有收到模型的回答。请检查网络和代理设置，然后再测一次。")),
        Err(fault)=>Err(fault.window())
    }
}
/// The models that a service names for a key, as Anthropic's Models API lists them and other services after it, so that the owner
/// chooses one instead of typing its name. `given`: a key that was typed just now. Without one it is the key that this robot has
/// for this address. It goes where every question goes, and nothing is saved.
pub fn models(id:&str,custom:&str,given:&str)->Res<Value>{named(id,custom,given,30)}
/// `patience`: how many seconds the service has for its answer.
fn named(id:&str,custom:&str,given:&str,patience:u64)->Res<Value>{
    const NONE:&str="没有拿到这家服务的模型列表";
    let address=address(custom)?;
    let key=if given.trim().is_empty(){workspace::model_key(id,&address)?}else{plain(given)?.to_owned()};
    let start=Instant::now();
    let late=||start.elapsed().as_secs()>=patience;
    let read=||->Result<(u16,String,Vec<u8>,Vec<Value>),Fault>{
        let mut call=Call::new(&address,"/v1/models?limit=1000",&key,&Value::Null,None).map_err(|e|Fault::own(500,&e))?;
        let (status,kind)=call.head(&late)?;
        let mut body=vec![];
        while body.len()<LIST&&let Some(line)=call.line(&late)?{body.extend(line);body.push(b'\n')}
        let models=if status==200{listed(&body)}else{vec![]};
        // A list that has come whole counts, however the connection has ended. One that has broken off on the way is none: why, curl says.
        if status==200&&models.is_empty()&&body.len()<LIST&&!call.whole(){return Err(call.broken())}
        Ok((status,kind,body,models))
    };
    match read(){
        Ok((200,_,_,models))=>if models.is_empty(){Err(format!("{NONE}：它的回答里没有模型。"))}else{Ok(json!({"models":models}))},
        // Why, the service says. Whether the key is good, only a question to the model tells: a service may keep its list to itself.
        Ok((status,kind,body,_))=>{
            let said=if page(&kind,&body){String::new()}else{spoken(&hide(String::from_utf8_lossy(&body).trim(),&key))};
            Err(if said.is_empty(){format!("{NONE}（HTTP {status}）。")}else{format!("{NONE}（HTTP {status}）。服务的原话：{said}")})
        }
        Err(fault) if fault.status==0=>Err(format!("{NONE}：{patience} 秒内没有回应。")),
        Err(fault)=>Err(hide(&format!("{NONE}：{}",fault.window()),&key))
    }
}
/// How much the model of a robot takes at once, as its service says it now. None: the service does not say it, gives no list, or
/// has not answered within ten seconds: a robot that begins a conversation does not wait longer for that.
pub fn takes(id:&str,settings:&Value)->Option<u64>{
    let said=named(id,settings["custom"].as_str()?,"",10).ok()?;
    said["models"].as_array()?.iter().find(|m|m["id"]==settings["model"])?["context"].as_u64()
}
/// What a list names: every id that can be the name of a model here, once, and how much the model takes at once where the
/// service says so. Nothing else of a list is read.
fn listed(body:&[u8])->Vec<Value>{
    let all:Value=serde_json::from_slice(body).unwrap_or(Value::Null);
    let mut seen=std::collections::HashSet::new();
    all["data"].as_array().into_iter().flatten().filter_map(|m|{
        let id=m["id"].as_str().filter(|id|crate::preferences::service_model(id)&&seen.insert(id.to_string()))?;
        let mut one=json!({"id":id});
        if let Some(size)=m["max_input_tokens"].as_u64().filter(|n|(1000..=9_999_000).contains(n)){one["context"]=json!(size)}
        Some(one)
    }).take(2000).collect()
}

#[cfg(test)]
pub(crate) mod tests{
    use super::*;
    use std::net::{TcpListener,TcpStream};

    /// A service on this PC for one request. It gives back what it was asked, and answers with `reply` in these pieces.
    pub(crate) fn service(reply:Vec<Vec<u8>>,pause:u64)->(String,thread::JoinHandle<(String,Value)>){
        let door=TcpListener::bind("127.0.0.1:0").unwrap();
        let address=format!("http://127.0.0.1:{}",door.local_addr().unwrap().port());
        (address,thread::spawn(move||{
            let (mut stream,_):(TcpStream,_)=door.accept().unwrap();
            let mut all=vec![];
            let mut piece=[0;65536];
            let (head,body)=loop{
                let n=stream.read(&mut piece).unwrap();
                all.extend_from_slice(&piece[..n]);
                let Some(at)=all.windows(4).position(|w|w==b"\r\n\r\n")else{continue};
                let head=String::from_utf8_lossy(&all[..at]).into_owned();
                let length=head.lines().find_map(|l|l.to_ascii_lowercase().strip_prefix("content-length:").map(|v|v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                while all.len()<at+4+length{let n=stream.read(&mut piece).unwrap();all.extend_from_slice(&piece[..n]);}
                break (head,serde_json::from_slice(&all[at+4..at+4+length]).unwrap_or(Value::Null))
            };
            for part in reply{
                if stream.write_all(&part).is_err(){break}
                let _=stream.flush();
                thread::sleep(Duration::from_millis(pause));
            }
            (head,body)
        }))
    }
    pub(crate) fn stream(events:&[Value])->Vec<Vec<u8>>{
        let mut parts=vec![b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream; charset=utf-8\r\nconnection: close\r\n\r\n".to_vec()];
        parts.extend(events.iter().map(|e|format!("event: {}\ndata: {e}\n\n",e["type"].as_str().unwrap()).into_bytes()));
        parts
    }
    pub(crate) fn hello()->Vec<Value>{vec![
        json!({"type":"message_start","message":{"id":"m","type":"message","role":"assistant","model":"theirs","content":[],"usage":{"input_tokens":3,"output_tokens":1}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        json!({"type":"ping"}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"你好"}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"，world"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":4}}),
        json!({"type":"message_stop"}),
    ]}
    fn never()->bool{false}
    fn no(status:u16,kind:&str,body:&str)->Fault{
        let (address,served)=service(vec![format!("HTTP/1.1 {status} No\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",body.len()).into_bytes()],0);
        let fault=said(&address,"k",&json!({"model":"m","messages":[]}),&never).err().unwrap();
        served.join().unwrap();
        fault
    }

    /// The request with which Claude Code has a service search, and what the desk hears of its answer.
    fn search()->Value{json!({"model":"ours","max_tokens":5,"tools":[{"type":"web_search_20250305","name":"web_search","max_uses":8}],
        "messages":[{"role":"user","content":"Perform a web search for the query: x"}]})}
    fn through(events:&[Value],request:&Value)->Vec<Value>{
        let (address,served)=service(stream(events),5);
        let heard=Mutex::new(vec![]);
        pass(&address,"k",&json!("theirs"),request,&json!({}),&never,&|e|heard.lock().unwrap().push(e["event"].clone())).map_err(|no|no.sentence).unwrap();
        served.join().unwrap();
        heard.into_inner().unwrap()
    }
    #[test]fn a_search_that_the_service_has_not_run_is_not_handed_on_as_one(){
        let heard=through(&hello(),&search());
        let blocks:Vec<_>=heard.iter().filter(|e|e["type"]=="content_block_start").map(|e|e["content_block"].clone()).collect();
        assert_eq!(blocks.iter().map(|b|b["type"].as_str().unwrap()).collect::<Vec<_>>(),["server_tool_use","web_search_tool_result","text"],"{heard:?}");
        assert_eq!(blocks[1]["content"],json!({"type":"web_search_tool_result_error","error_code":"unavailable"}));
        assert_eq!(blocks[1]["tool_use_id"],blocks[0]["id"]);
        // Its own words are still there, as what they are.
        let text:String=heard.iter().filter(|e|e["delta"]["type"]=="text_delta").map(|e|e["delta"]["text"].as_str().unwrap()).collect();
        assert!(text.starts_with(UNSEARCHED)&&text.ends_with("你好，world"),"{text}");
        assert_eq!(heard[0],hello()[0]);
        assert_eq!(heard.iter().map(|e|e["type"].as_str().unwrap()).filter(|t|t.starts_with("message_")).collect::<Vec<_>>(),["message_start","message_delta","message_stop"]);
        assert_eq!(heard[heard.len()-2]["usage"],json!({"output_tokens":4}));
        // Every other request goes on as it is, also one that could search besides other things.
        for tools in [json!([{"name":"Bash","input_schema":{}}]),json!([{"name":"Bash","input_schema":{}},{"type":"web_search_20250305","name":"web_search"}])]{
            assert_eq!(through(&hello(),&json!({"model":"ours","max_tokens":5,"tools":tools,"messages":[]})),hello());
        }
    }
    #[test]fn a_search_that_the_service_has_run_goes_on_as_it_is(){
        let mut events=hello();
        events.splice(1..1,[json!({"type":"content_block_start","index":0,"content_block":{"type":"server_tool_use","id":"s","name":"web_search","input":{}}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"web_search_tool_result","tool_use_id":"s","content":[]}}),
            json!({"type":"content_block_stop","index":1})]);
        assert_eq!(through(&events,&search()),events);
    }

    #[test]fn an_address_is_the_one_for_claude_code(){
        for (given,taken) in [("https://api.example.com/anthropic","https://api.example.com/anthropic"),(" https://api.example.com/anthropic/ ","https://api.example.com/anthropic"),
            ("https://api.example.com/anthropic/v1/messages","https://api.example.com/anthropic"),("https://example.com/api/v1/","https://example.com/api"),
            ("https://api.example.com","https://api.example.com"),("http://127.0.0.1:11434","http://127.0.0.1:11434"),("http://localhost:8080/v1","http://localhost:8080")]{
            assert_eq!(address(given).as_deref(),Ok(taken),"{given}");
        }
        for given in ["","api.example.com","http://api.example.com","http://127.0.0.1.example.com:80","http://localhost","https://","https:///x","ftp://example.com",
            "https://me:word@example.com","https://example.com/a?b=1","https://example.com/a b","https://example.com/\"","https://例子.com","https://example.com/a\nurl = x"]{
            assert_eq!(address(given),Err(ADDRESS.into()),"{given}");
        }
    }
    #[test]fn a_key_comes_back_as_it_was_sealed_and_never_stands_there_plainly(){
        let sealed=seal("  sk-test_123.ABC-xyz  ").unwrap();
        assert_eq!(unseal(&sealed).as_deref(),Ok("sk-test_123.ABC-xyz"));
        if cfg!(windows){assert!(!String::from_utf8_lossy(&STANDARD.decode(&sealed).unwrap()).contains("sk-test_123"));}
        for odd in [""," ","two words","line\nbreak","钥匙","a\"b\u{7f}"]{assert_eq!(seal(odd),Err(LETTERS.into()),"{odd:?}");}
        assert_eq!(unseal("not sealed"),Err(SEALED.into()));
        assert_eq!(unseal(""),Err(SEALED.into()));
    }
    #[test]fn nothing_in_an_option_begins_another(){
        assert_eq!(quoted("a: b"),"\"a: b\"");
        assert_eq!(quoted("x\"\nurl = \\evil\r\ty"),"\"x\\\"url = \\\\evil y\"");
    }
    #[test]fn the_request_goes_on_as_it_is_with_the_key_and_the_events_come_back(){
        let (address,served)=service(stream(&hello()),5);
        let heard=Mutex::new(vec![]);
        let headers=json!({"anthropic-version":"2023-06-01","anthropic-beta":"one,two","user-agent":"claude-cli/2.1.358 (external, sdk-cli)","x-app":"cli",
            "x-claude-code-request-class":"auxiliary","x-stainless-lang":"js","authorization":"Bearer of-the-desk","x-api-key":"of-the-desk","host":"127.0.0.1:1",
            "content-length":"3","accept-encoding":"gzip, br","connection":"keep-alive",":path":"/v1/messages?beta=true","Odd Name":"x","empty":" ",
            // What a desk says about its request is not trusted. This line tries to begin options of its own.
            "x-odd":"a\"\r\noutput = \"stolen.txt\"\r\nurl = \"http://127.0.0.1:1/\"\r\nheader = \"x-more: 1\""});
        let request=json!({"model":"ours","max_tokens":5,"stream":false,"system":[{"type":"text","text":"x-anthropic-billing-header: kept"},{"type":"text","text":"You are"}],
            "messages":[{"role":"user","content":"你好 \"quoted\" \\ back"}]});
        pass(&address,"sk-secret",&json!("theirs"),&request,&headers,&never,&|e|heard.lock().unwrap().push(e["event"].clone())).map_err(|no|no.sentence).unwrap();
        assert_eq!(*heard.lock().unwrap(),hello());
        let (head,body)=served.join().unwrap();
        // The line of the desk has arrived as one header with everything in it, and has begun nothing.
        assert_eq!(head.lines().filter(|l|l.to_ascii_lowercase().starts_with("x-odd:")).collect::<Vec<_>>(),
            ["x-odd: a\"output = \"stolen.txt\"url = \"http://127.0.0.1:1/\"header = \"x-more: 1\""],"{head}");
        assert!(!head.to_ascii_lowercase().contains("\nx-more:")&&!crate::data().unwrap().join("asking/stolen.txt").exists());
        let head=head.to_ascii_lowercase();
        assert!(head.starts_with("post /v1/messages?beta=true http/1.1\r\n"),"{head}");
        for line in ["x-api-key: sk-secret","authorization: bearer sk-secret","anthropic-version: 2023-06-01","anthropic-beta: one,two",
            "user-agent: claude-cli/2.1.358 (external, sdk-cli)","x-app: cli","x-claude-code-request-class: auxiliary","x-stainless-lang: js","content-type: application/json"]{
            assert_eq!(head.lines().filter(|l|*l==line).count(),1,"{line} in {head}");
        }
        for not in ["of-the-desk","expect:","gzip","keep-alive","odd name","empty","content-length: 3\r"]{assert!(!head.contains(not),"{not} in {head}");}
        // Of the request only the model and the way of answering are the owner's.
        let mut sent=request.clone();
        (sent["model"],sent["stream"])=(json!("theirs"),json!(true));
        assert_eq!(body,sent);
        // With the key only the one place of Claude Code is asked, whatever a desk names.
        for (named,asked) in [("/v1/messages?beta=true","/v1/messages?beta=true"),("/v1/messages","/v1/messages"),("/v1/messages/../../admin","/v1/messages"),
            ("/v1/messages/batches","/v1/messages"),("/v1/messagesX","/v1/messages"),("/v1/messages?beta=true&to=/../x","/v1/messages"),
            ("/v1/models","/v1/messages"),("/v1/messages?a=%2e%2e","/v1/messages")]{
            assert_eq!(place(&json!({":path":named})),asked,"{named}");
        }
        assert_eq!(place(&Value::Null),"/v1/messages");
        // What is no request is none for the service either.
        for odd in [json!([1]),json!("text"),json!(3),Value::Null]{
            let no=pass("http://127.0.0.1:1","k",&json!("m"),&odd,&Value::Null,&never,&|_|()).err().unwrap();
            assert_eq!((no.status,no.sentence.as_str()),(400,REQUEST));
        }
        // Nothing of what was asked stays on the disk.
        let mine=format!("{}-",std::process::id());
        assert!(!fs::read_dir(crate::data().unwrap().join("asking")).unwrap().flatten()
            .any(|f|f.file_name().to_string_lossy().starts_with(&mine)&&fs::read_to_string(f.path()).is_ok_and(|t|t.contains("quoted"))));
    }
    #[test]fn the_text_of_an_answer_is_put_together(){
        let (address,served)=service(stream(&hello()),0);
        let request=json!({"model":"m","max_tokens":5,"stream":true,"messages":[{"role":"user","content":"hi"}]});
        assert_eq!(said(&address,"k",&request,&never).map_err(|f|f.sentence).as_deref(),Ok("你好，world"));
        let (head,_)=served.join().unwrap();
        let head=head.to_ascii_lowercase();
        assert!(head.starts_with("post /v1/messages http/1.1\r\n")&&head.contains("anthropic-version: 2023-06-01"),"{head}");
    }
    #[test]fn a_no_of_the_service_goes_to_claude_code_as_it_is_and_to_the_chat_as_a_sentence(){
        let json="application/json";
        let wrong=r#"{"type":"error","error":{"type":"authentication_error","message":"Authentication Fails, Your api key: ****-000 is invalid"}}"#;
        let key=no(401,json,wrong);
        assert_eq!((key.status,key.sentence.as_str(),key.said.clone()),(401,KEY,Some((401,wrong.to_owned()))));
        assert!(key.window().ends_with("\nAuthentication Fails, Your api key: ****-000 is invalid"));
        let other=no(403,json,r#"{"error":{"message":"令牌没有这个模型的权限","type":"403"}}"#);
        assert_eq!((other.status,other.said.unwrap().0),(401,403));
        let empty=no(402,json,r#"{"error":{"message":"Insufficient Balance"}}"#);
        assert_eq!((empty.status,empty.sentence.as_str(),empty.said.unwrap().0),(429,EMPTY,402));
        // Too many at a time, or an empty account: which it is, is not guessed. The chat reads what the service says.
        let many=no(429,json,r#"{"error":{"message":"Rate limit reached for requests"}}"#);
        assert_eq!((many.status,many.sentence.as_str(),many.said.unwrap().0),(429,"模型服务暂时不接受更多请求（429）。服务的原话：Rate limit reached for requests",429));
        let none=no(429,json,r#"{"error":{"code":"1113","message":"余额不足或无可用资源包,请充值。"}}"#);
        assert_eq!((none.status,none.sentence.as_str()),(429,"模型服务暂时不接受更多请求（429）。服务的原话：余额不足或无可用资源包,请充值。"));
        assert_eq!(no(429,"text/plain","").sentence,"模型服务暂时不接受更多请求（429）：请求太频繁，或者余额、额度用完了。");
        for status in [500,502,503,529]{assert_eq!(no(status,"text/plain","upstream connect error").status,529,"{status}");}
        // What stands before the service often says so with a page of its own. That is over soon as well.
        for status in [408,429,502,503,504,520]{
            let busy=no(status,"text/html; charset=utf-8","<html><body><h1>Bad Gateway</h1></body></html>");
            assert_eq!((busy.status,busy.sentence.as_str(),busy.said),(529,cli::sentence("busy"),None),"{status}");
        }
        // A conversation that has become too long: Claude Code knows the words of the services for that itself and makes room. So it
        // gets them as they are, and the chat gets them too if it could not help itself.
        for theirs in [r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 250000 tokens > 200000 maximum"}}"#,
            r#"{"error":{"message":"This model's maximum context length is 131072 tokens. However, you requested 140000 tokens","type":"invalid_request_error"}}"#]{
            let long=no(400,json,theirs);
            assert!(long.sentence.starts_with("模型服务拒绝了本次请求（400）。服务的原话："),"{}",long.sentence);
            assert_eq!((long.status,long.said),(400,Some((400,theirs.to_owned()))));
        }
        assert_eq!(no(413,json,r#"{"type":"error","error":{"type":"request_too_large","message":"Request exceeds the maximum size"}}"#).said.unwrap().0,413);
        // What the service does not take, Claude Code leaves out the next time. For that it has to read the words.
        let thinking=r#"{"error":{"message":"thinking.type:  Input  should be\n'enabled'","type":"invalid_request_error"}}"#;
        let odd=no(400,json,thinking);
        assert_eq!(odd.said,Some((400,thinking.to_owned())));
        assert_eq!((odd.status,odd.sentence.as_str()),(400,"模型服务拒绝了本次请求（400）。服务的原话：thinking.type: Input should be 'enabled'"));
        let gone=no(404,json,r#"{"error":"Not Found"}"#);
        assert!(gone.status==400&&gone.sentence.contains("（404）")&&gone.sentence.ends_with("服务的原话：Not Found")&&gone.said.unwrap().0==404);
        // What it writes plainly is passed on as well. Only when it says nothing, the owner is told where to look.
        assert_eq!(no(404,"text/plain","404 page not found\n").sentence,"模型服务拒绝了本次请求（404）。服务的原话：404 page not found");
        assert_eq!(no(422,"text/plain","").sentence,"模型服务拒绝了本次请求（422），没有说明原因。请在运行 LabTwin 的电脑上核对接口地址和模型名。");
        assert!(no(400,json,r#"{"detail":[{"loc":["body"]}]}"#).sentence.ends_with("核对接口地址和模型名。"));
        let page=no(404,"text/html; charset=utf-8","<html><body>nginx</body></html>");
        assert_eq!((page.status,page.sentence.as_str(),page.said),(400,cli::sentence("page"),None));
        assert_eq!(no(403,"text/plain"," <!DOCTYPE html><title>blocked</title>").sentence,cli::sentence("page"));
    }
    #[test]fn what_is_no_stream_is_no_answer(){
        let signin=no(200,"text/html","<html>sign in</html>\n");
        assert_eq!((signin.status,signin.sentence.as_str(),signin.words.as_str()),(400,cli::sentence("page"),"HTTP 200"));
        let whole=no(200,"application/json",r#"{"type":"message","content":[{"type":"text","text":"hi"}]}"#);
        assert_eq!((whole.status,whole.sentence.as_str(),whole.said),(400,FORMAT,None));
        assert_eq!(no(302,"text/plain","").sentence,FORMAT);
    }
    #[test]fn a_key_that_the_service_repeats_goes_no_further(){
        let no=|status:&str,body:&str|vec![format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{body}").into_bytes()];
        // In a no to the key itself, and in a no to something else that names it.
        for (status,body,mine) in [("401 Unauthorized",r#"{"error":{"message":"Incorrect API key provided: sk-secret-1234"}}"#,401),
            ("400 Bad Request",r#"{"error":{"message":"bad request from sk-secret-1234, sk-secret-1234"}}"#,400)]{
            let (address,served)=service(no(status,body),0);
            let fault=said(&address,"sk-secret-1234",&json!({}),&never).err().unwrap();
            served.join().unwrap();
            let (theirs,passed)=fault.said.clone().unwrap();
            assert_eq!((fault.status,theirs),(mine,status[..3].parse::<u16>().unwrap()));
            for text in [fault.sentence.clone(),fault.words.clone(),passed.clone(),fault.window()]{assert!(!text.contains("sk-secret")&&!text.contains("1234"),"{text}");}
            assert!(passed.contains("***")&&serde_json::from_str::<Value>(&passed).is_ok(),"{passed}");
        }
        // A key that stands where the words are cut short does not show in part: not in a plain no, and not in a stream.
        let long=format!("{} sk-secret-1234","x".repeat(292));
        for reply in [no("400 Bad Request",&json!({"error":{"message":long}}).to_string()),stream(&[json!({"type":"error","error":{"type":"invalid_request_error","message":long}})])]{
            let (address,served)=service(reply,0);
            let fault=said(&address,"sk-secret-1234",&json!({}),&never).err().unwrap();
            served.join().unwrap();
            assert!(fault.sentence.ends_with("x ***")&&!fault.sentence.contains("sk-s"),"{}",fault.sentence);
        }
        // In the stream as well.
        let (address,served)=service(stream(&[json!({"type":"error","error":{"type":"invalid_request_error","message":"no model for sk-secret-1234"}})]),0);
        let fault=said(&address,"sk-secret-1234",&json!({}),&never).err().unwrap();
        served.join().unwrap();
        assert_eq!(fault.sentence,"模型服务拒绝了本次请求（400）。服务的原话：no model for ***");
        assert!(!fault.said.unwrap().1.contains("sk-secret"));
    }
    #[test]fn an_answer_that_breaks_off_or_fails_on_the_way_is_none(){
        // The connection ends in the middle.
        let (address,served)=service(stream(&hello()[..4]),0);
        let heard=Mutex::new(0);
        let fault=ask(&address,"/v1/messages","k",&Value::Null,&json!({}),&never,&mut |_|*heard.lock().unwrap()+=1).err().unwrap();
        served.join().unwrap();
        assert_eq!((fault.status,fault.sentence.as_str(),*heard.lock().unwrap()),(503,cli::sentence("network"),4));
        // The service says in the stream that it cannot go on.
        let mut events=hello()[..4].to_vec();
        events.push(json!({"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}));
        let (address,served)=service(stream(&events),0);
        let fault=said(&address,"k",&json!({}),&never).err().unwrap();
        served.join().unwrap();
        assert_eq!((fault.status,fault.sentence.as_str()),(529,cli::sentence("busy")));
        // It says no in the place of an answer.
        let (address,served)=service(stream(&[json!({"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}})]),0);
        let fault=said(&address,"k",&json!({}),&never).err().unwrap();
        served.join().unwrap();
        assert_eq!((fault.status,fault.sentence.as_str(),fault.said.unwrap().0),(401,KEY,401));
        // Nobody is there at all.
        let free=TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let fault=said(&format!("http://127.0.0.1:{free}"),"k",&json!({}),&never).err().unwrap();
        assert_eq!((fault.status,fault.sentence.as_str(),fault.said),(503,cli::sentence("network"),None));
        assert!(fault.words.contains("curl"),"{}",fault.words);
    }
    #[test]fn an_answer_that_nobody_wants_any_more_ends_at_once(){
        // The service begins its answer and then says nothing more. It notices when the other side has gone.
        let door=TcpListener::bind("127.0.0.1:0").unwrap();
        let address=format!("http://127.0.0.1:{}",door.local_addr().unwrap().port());
        let begun=stream(&hello())[..3].to_vec();
        let served=thread::spawn(move||{
            let (mut line,_):(TcpStream,_)=door.accept().unwrap();
            let (mut all,mut piece)=(vec![],[0;65536]);
            while !all.windows(4).any(|w|w==b"\r\n\r\n"){let n=line.read(&mut piece).unwrap();all.extend_from_slice(&piece[..n]);}
            for part in &begun{line.write_all(part).unwrap();}
            line.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            loop{
                match line.read(&mut piece){
                    Ok(0)=>break true,
                    Ok(_)=>(),
                    Err(e) if matches!(e.kind(),std::io::ErrorKind::WouldBlock|std::io::ErrorKind::TimedOut)=>break false,
                    Err(_)=>break true
                }
            }
        });
        let start=Instant::now();
        let fault=said(&address,"k",&json!({"mark":"asked-and-stopped"}),&||start.elapsed()>Duration::from_millis(700)).err().unwrap();
        assert_eq!(fault.status,0);
        assert!(start.elapsed()<Duration::from_secs(3));
        // curl has ended with it, and what was asked is on the disk no more.
        assert!(served.join().unwrap(),"curl still holds the connection");
        assert!(start.elapsed()<Duration::from_secs(6));
        let mine=format!("{}-",std::process::id());
        assert!(!fs::read_dir(crate::data().unwrap().join("asking")).unwrap().flatten()
            .any(|f|f.file_name().to_string_lossy().starts_with(&mine)&&fs::read_to_string(f.path()).is_ok_and(|t|t.contains("asked-and-stopped"))));
    }
    #[test]fn a_question_beside_the_conversation_is_words_and_pictures(){
        let asked=question(&json!("theirs"),&json!({"system":"S","text":"看图","media":[{"mime":"image/png","data":"QUJD"},{"mime":"audio/ogg","data":"T2dn"}]}));
        assert_eq!((asked["model"].as_str(),asked["stream"].as_bool(),asked["system"].as_str(),asked["max_tokens"].as_u64()),(Some("theirs"),Some(true),Some("S"),Some(SHORT)));
        assert_eq!(asked["messages"][0]["content"],json!([{"type":"text","text":"看图"},
            {"type":"image","source":{"type":"base64","media_type":"image/png","data":"QUJD"}},{"type":"text","text":DEAF}]));
        // A recording is not sent to a model that cannot hear it.
        assert!(!asked.to_string().contains("T2dn"));
        let bare=question(&json!("m"),&json!({}));
        assert_eq!((bare["messages"][0]["content"].clone(),bare.get("system")),(json!([{"type":"text","text":"-"}]),None));
    }
    #[test]fn a_note_before_the_answer_is_passed_over(){
        let mut parts=vec![b"HTTP/1.1 100 Continue\r\n\r\n".to_vec()];
        parts.extend(stream(&hello()));
        let (address,served)=service(parts,0);
        assert_eq!(said(&address,"k",&json!({}),&never).map_err(|f|f.sentence).as_deref(),Ok("你好，world"));
        served.join().unwrap();
    }
    #[test]fn a_list_names_the_models_and_how_much_they_take(){
        // As Anthropic's Models API gives it.
        let theirs=json!({"data":[{"type":"model","id":"claude-opus-5-6","display_name":"Claude Opus 5.6","max_input_tokens":1000000,"max_tokens":128000},
            {"type":"model","id":"small","max_input_tokens":null},{"id":"small","max_input_tokens":8000},{"id":"vendor/model:free","max_input_tokens":409600},
            {"id":"two words"},{"id":"模型"},{"id":""},{"id":7},{"name":"none"},{"id":"tiny","max_input_tokens":999},{"id":"huge","max_input_tokens":99999999u64},
            {"id":"odd","max_input_tokens":"many"}],"has_more":false,"first_id":"a","last_id":"b"});
        assert_eq!(json!(listed(theirs.to_string().as_bytes())),json!([{"id":"claude-opus-5-6","context":1000000},{"id":"small"},{"id":"vendor/model:free","context":409600},
            {"id":"tiny"},{"id":"huge"},{"id":"odd"}]));
        // As the services after OpenAI give it: the names, and nothing about how much.
        assert_eq!(json!(listed(br#"{"object":"list","data":[{"id":"gpt-x","object":"model","owned_by":"them"},{"id":"local-35b","object":"model"}]}"#)),
            json!([{"id":"gpt-x"},{"id":"local-35b"}]));
        for none in ["","<html><body>Sign in</body></html>","{}","[]",r#"{"data":"none"}"#,r#"{"data":[]}"#,r#"{"models":[{"name":"x"}]}"#,r#"{"data":[{"id":"cut""#]{
            assert!(listed(none.as_bytes()).is_empty(),"{none}");
        }
    }
    #[test]fn the_models_are_read_with_the_key_where_the_questions_go(){
        let list=r#"{"data":[{"type":"model","id":"one","display_name":"One","max_input_tokens":200000},{"type":"model","id":"two"}],"has_more":false}"#;
        let (address,served)=service(vec![format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{list}",list.len()).into_bytes()],0);
        // The address as the owner may have typed it, with what Claude Code adds by itself.
        assert_eq!(models("none",&format!(" {address}/v1/ "),"  sk-list-1234  "),Ok(json!({"models":[{"id":"one","context":200000},{"id":"two"}]})));
        let (head,body)=served.join().unwrap();
        let head=head.to_ascii_lowercase()+"\r\n";
        assert!(head.starts_with("get /v1/models?limit=1000 http/1.1\r\n"),"{head}");
        for line in ["x-api-key: sk-list-1234","authorization: bearer sk-list-1234","anthropic-version: 2023-06-01"]{assert!(head.contains(&format!("\r\n{line}\r\n")),"{line}: {head}");}
        // Nothing is sent, and nothing was a file.
        assert!(!head.contains("content-type")&&!head.contains("content-length")&&body.is_null(),"{head}");
    }
    #[test]fn a_service_without_a_list_says_so_and_its_words_do_not_show_the_key(){
        let no=|status:&str,kind:&str,body:&str|vec![format!("HTTP/1.1 {status}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",body.len()).into_bytes()];
        for (status,kind,body,told) in [
            ("404 Not Found","application/json",r#"{"error":{"message":"Invalid URL (GET /v1/models)","type":"invalid_request_error"}}"#,"没有拿到这家服务的模型列表（HTTP 404）。服务的原话：Invalid URL (GET /v1/models)"),
            ("404 Not Found","text/html","<html><body>404</body></html>","没有拿到这家服务的模型列表（HTTP 404）。"),
            ("401 Unauthorized","application/json",r#"{"error":{"message":"Incorrect API key provided: sk-list-1234"}}"#,"没有拿到这家服务的模型列表（HTTP 401）。服务的原话：Incorrect API key provided: ***"),
            ("200 OK","text/html","<html><body>Welcome</body></html>","没有拿到这家服务的模型列表：它的回答里没有模型。"),
            ("200 OK","application/json",r#"{"data":[]}"#,"没有拿到这家服务的模型列表：它的回答里没有模型。")]{
            let (address,served)=service(no(status,kind,body),0);
            assert_eq!(models("none",&address,"sk-list-1234"),Err(told.into()),"{status} {kind}");
            served.join().unwrap();
        }
        // A key that stands where the words of the service are cut short does not show in part.
        let long=format!(r#"{{"error":{{"message":"{} sk-list-1234"}}}}"#,"x".repeat(292));
        let (address,served)=service(no("401 Unauthorized","application/json",&long),0);
        let told=models("none",&address,"sk-list-1234").unwrap_err();
        assert!(told.ends_with("x ***")&&!told.contains("sk-l"),"{told}");
        served.join().unwrap();
        // A list that has come whole counts, however the connection has ended.
        let whole=br#"{"data":[{"id":"a"}]}"#;
        let (address,served)=service(vec![format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",whole.len()+9).into_bytes(),whole.to_vec()],0);
        assert_eq!(models("none",&address,"sk-list-1234"),Ok(json!({"models":[{"id":"a"}]})));
        served.join().unwrap();
        // An answer that breaks off is no list without models: why, curl says.
        let cut=b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 500\r\n\r\n{\"data\":[{\"id\":\"a".to_vec();
        let (address,served)=service(vec![cut],0);
        let told=models("none",&address,"sk-list-1234").unwrap_err();
        assert!(told.starts_with("没有拿到这家服务的模型列表：")&&told.contains("curl")&&!told.contains("没有模型"),"{told}");
        served.join().unwrap();
        // Nobody is there: why, curl says.
        let port=TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let gone=models("none",&format!("http://127.0.0.1:{port}"),"sk-list-1234").unwrap_err();
        assert!(gone.starts_with("没有拿到这家服务的模型列表：")&&gone.contains("curl")&&!gone.contains("sk-list"),"{gone}");
        // Nothing is asked where the address or the key cannot be one.
        assert_eq!(models("none","http://192.168.1.20:3000","sk-list-1234"),Err(ADDRESS.into()));
        assert_eq!(models("none","https://api.example.com","two words"),Err(LETTERS.into()));
    }
}
