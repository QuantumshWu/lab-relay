"""A made-up Feishu: keys, the long connection with Feishu's own frames, messages, groups, people, files, and the scan that sets up a robot.

In a test: `f=Feishu(); f.say("ou_anna","oc_room","hello")`. The robot gets FEISHU_DOMAIN=f.url.
On its own: `python made_up_feishu.py 8790`, and then over HTTP: POST /trial/say {"who","chat","text"}, GET /trial/state.
Its answers are written after Feishu's documents. Nothing here proves how Feishu itself behaves.
"""
import asyncio,email.parser,email.policy,http.server,json,random,re,socket,sys,threading,time,urllib.parse,uuid,warnings
import websockets
warnings.filterwarnings("ignore","pkg_resources")
from lark_oapi.ws.pb.pbbp2_pb2 import Frame


def new(kind):return f"{kind}_{uuid.uuid4().hex}"
def dump(value):return json.dumps(value,ensure_ascii=False)


class No(Exception):
    def __init__(self,code,text,status=400,headers=None,said=None):self.status,self.headers,self.said=status,headers or {},said or {"code":code,"msg":text}


class Feishu:
    app,secret,robot,name="cli_madeup","not-a-secret","ou_robot","Made-up robot"
    life=7200  # Seconds that a key is good for.
    review=""  # The id of a version of the application that waits for an administrator.

    def __init__(self,port=0,host="127.0.0.1",ping=120,part=0,again=(15,300,3600,21600)):
        """`ping`: seconds between two beats. `part`: bytes in one frame, 0 for whole events. `again`: when an event comes again that got no receipt within 3 s."""
        self.host,self.port,self.ping,self.part,self.again=host,port,ping,part,again
        self.people={"ou_anna":"安娜","ou_ben":"Ben","ou_cleo":"Cléo"}
        self.robots={self.robot:self.name,"ou_other":"Other robot"}
        self.chats={}
        for who in self.people:self.chats["oc"+who[2:]]={"name":"","chat_mode":"p2p","members":[who],"bots":[self.robot]}
        self.group("oc_room","课题组","ou_anna","ou_ben",bots=[*self.robots])
        self.group("oc_topics","话题群","ou_anna","ou_ben",mode="topic")
        self.group("oc_secret","没有安娜","ou_ben","ou_cleo")
        self.group("oc_away","机器人不在","ou_anna",bots=[])
        self.messages,self.once,self.files,self.reactions,self.scopes,self.receipts,self.pending={},{},{},{},{},{},{}
        self.registration={"polls":0,"after":1,"brand":"feishu","result":"ok"}
        self.lock=threading.RLock()
        self.log=[]  # (time, method, path) of every call.
        self.faults=[]
        self.lines,self.frozen,self.clients,self.sockets=set(),set(),set(),set()  # A line is a pair of streams of the forwarder. Frozen ones carry nothing any more.
        self.tokens={};self.outer=self.connects=0
        self.mute=False  # Long connections are taken, and nothing is said on them.
        self.loop=asyncio.new_event_loop()
        threading.Thread(target=self.loop.run_forever,daemon=True).start()
        self.up()
        self.url=f"http://127.0.0.1:{self.port}"

    def group(self,chat,name,*members,bots=None,mode="group"):self.chats[chat]={"name":name,"chat_mode":mode,"members":[*members],"bots":[self.robot] if bots is None else bots}

    def person(self,name):
        """Somebody new with a chat of their own: both ids."""
        who,chat="ou_"+name,"oc_"+name
        self.people[who]=name;self.chats[chat]={"name":"","chat_mode":"p2p","members":[who],"bots":[self.robot]}
        return who,chat

    # Being there and not being there

    def up(self):
        made=self
        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version="HTTP/1.1"
            def setup(self):super().setup();made.sockets.add(self.connection)
            def finish(self):
                made.sockets.discard(self.connection)
                try:super().finish()
                except OSError:pass
            def log_message(self,*_):pass
            def do_GET(self):made.serve(self)
            do_POST=do_PATCH=do_PUT=do_DELETE=do_GET
        class Server(http.server.ThreadingHTTPServer):
            daemon_threads=True
            def handle_error(self,*_):pass  # A robot that has gone.
        self.web=Server((self.host,self.port),Handler);self.port=self.web.server_port
        threading.Thread(target=self.web.serve_forever,args=(.05,),daemon=True).start()
        self.run(self.open())

    def run(self,work):return asyncio.run_coroutine_threadsafe(work,self.loop).result(30)

    async def open(self):
        self.ws=await websockets.serve(self.line,"127.0.0.1",0,ping_interval=None)
        self.front=await asyncio.start_server(self.forward,self.host,self.outer)
        self.outer=self.front.sockets[0].getsockname()[1]

    def away(self,seconds=0):
        """Refuses every connection. With seconds it comes back by itself."""
        self.web.shutdown();self.web.server_close()
        for s in list(self.sockets):
            try:s.shutdown(socket.SHUT_RDWR)
            except OSError:pass
        async def close():self.front.close();self.ws.close()
        self.cut();self.run(close())
        if seconds:threading.Timer(seconds,self.up).start()

    def freeze(self):
        """The long connections that stand now carry nothing any more, in neither direction, and nobody is told."""
        self.frozen|=self.lines

    def cut(self):
        async def close():
            for pair in list(self.lines):
                for w in pair:w.transport.abort()
        self.run(close())

    async def forward(self,reader,writer):
        """Stands between the robot and the long connection, so that a dead line can be played."""
        there,here=await asyncio.open_connection("127.0.0.1",self.ws.sockets[0].getsockname()[1])
        pair=(writer,here);self.lines.add(pair)
        async def carry(source,target):
            while data:=await source.read(65536):
                if pair not in self.frozen:target.write(data);await target.drain()
        jobs=[asyncio.create_task(carry(reader,here)),asyncio.create_task(carry(there,writer))]
        try:await asyncio.wait(jobs,return_when=asyncio.FIRST_COMPLETED)
        finally:
            for j in jobs:j.cancel()
            await asyncio.gather(*jobs,return_exceptions=True)
            self.lines.discard(pair);self.frozen.discard(pair)
            for w in pair:w.close()

    # The long connection

    async def line(self,ws):
        if self.mute:return await ws.wait_closed()
        self.clients.add(ws);self.connects+=1
        try:
            async for data in ws:
                f=Frame();f.ParseFromString(data);kind={h.key:h.value for h in f.headers}
                if f.method==0 and kind.get("type")=="ping":await ws.send(self.frame(0,json.dumps({"ReconnectCount":-1,"ReconnectInterval":120,"ReconnectNonce":30,"PingInterval":self.ping}).encode(),type="pong"))
                elif f.method==1:
                    at,done=self.pending.get(kind["message_id"],(0,None));said=json.loads(f.payload)
                    self.receipts.setdefault(kind["message_id"],[]).append((time.monotonic()-at,said))
                    if done and not done.done():done.set_result(said)
        except websockets.ConnectionClosed:pass
        finally:self.clients.discard(ws)

    def frame(self,method,payload,**headers):
        f=Frame();f.SeqID=f.LogID=1;f.service=7;f.method=method;f.payload=payload
        for k,v in headers.items():h=f.headers.add();h.key,h.value=k,v
        return f.SerializeToString()

    def push(self,kind,event):
        """An event on its way to the robot, brought again until there is a receipt. Its id."""
        name=new("ev")
        body=dump({"schema":"2.0","header":{"event_id":name,"token":"","create_time":str(int(time.time()*1000)),"event_type":kind,"tenant_key":"t","app_id":self.app},"event":event}).encode()
        asyncio.run_coroutine_threadsafe(self.bring(name,body),self.loop)
        return name

    async def bring(self,name,body):
        for wait in (0,*self.again):
            await asyncio.sleep(wait)
            if not self.clients:continue
            ws=random.choice(list(self.clients))  # As Feishu does.
            size=self.part or len(body);parts=[body[i:i+size] for i in range(0,len(body),size)]
            done=self.loop.create_future();self.pending[name]=time.monotonic(),done
            try:
                for i,p in enumerate(parts):await ws.send(self.frame(1,p,type="event",message_id=name,trace_id="tr",sum=str(len(parts)),seq=str(i)))
                if (await asyncio.wait_for(done,3)).get("code")==200:return
            except (asyncio.TimeoutError,websockets.ConnectionClosed):pass

    # What people do

    def message(self,who,chat,kind,content,parent=None,mentions=(),robot=False,thread=None):
        now=str(int(time.time()*1000));mid=new("om");up=self.messages.get(parent) or {}
        app=self.app if robot else "cli"+who[2:] if who in self.robots else ""  # Here a robot has another id than in its events.
        if self.chats[chat]["chat_mode"]=="topic" and not up:thread=new("omt")
        row={"message_id":mid,"create_time":now,"update_time":now,"msg_type":kind,"chat_id":chat,"deleted":False,"updated":False,"body":{"content":content},"mentions":list(mentions),
             "sender":{"id":app or who,"id_type":"app_id" if app else "open_id","sender_type":"app" if app else "user","tenant_key":"t"}}
        if parent:row|={"parent_id":parent,"root_id":up.get("root_id") or parent}
        if thread or up.get("thread_id"):row["thread_id"]=thread or up["thread_id"]
        with self.lock:self.messages[mid]=row
        return row

    def say(self,who,chat,text="",*,kind="text",content=None,parent=None,at=()):
        """A person (or another robot) writes. The id of the message. `at`: whom it names, True is the robot."""
        mentions=[{"key":f"@_user_{n}","id":i,"id_type":"open_id","name":(self.people|self.robots)[i],"tenant_key":"t"} for n,i in enumerate([self.robot] if at is True else at or (),1)]
        row=self.message(who,chat,kind,dump(content or {"text":"".join(m["key"]+" " for m in mentions)+text}),parent,mentions)
        self.push("im.message.receive_v1",{"sender":{"sender_id":{"open_id":who,"union_id":"on"+who[2:]},"sender_type":"bot" if who in self.robots else "user","tenant_key":"t"},
            "message":{k:row[k] for k in ("message_id","root_id","parent_id","thread_id","create_time","update_time","chat_id") if k in row}|
            {"chat_type":"p2p" if self.chats[chat]["chat_mode"]=="p2p" else "group","message_type":kind,"content":row["body"]["content"],
             "mentions":[{"key":m["key"],"id":{"open_id":m["id"]},"name":m["name"],"tenant_key":"t"} for m in mentions]}})
        return row["message_id"]

    def put(self,name,data,picture=False):
        """A file that a person sends: its key."""
        key=new("img" if picture else "file");self.files[key]=name,data,"";return key

    def send_on(self,who,chat,*mids):
        """A person forwards what others have written."""
        record=self.say(who,chat,kind="merge_forward",content={"text":"Merged and Forwarded Message"})
        self.messages[record]["inside"]=[self.messages[m]|{"message_id":new("om"),"upper_message_id":record} for m in mids]
        return record

    def edit(self,mid,text):self.messages[mid].update(body={"content":dump({"text":text})},updated=True,update_time=str(int(time.time()*1000)))
    def take_back(self,mid):self.messages[mid]["deleted"]=True

    def fail(self,path,times=1,*,method="",body="",after=None,status=400,code=99991400,text="made-up trouble",headers=None,drop="",delay=0):
        """The next calls whose path matches go wrong: with a no, or (drop "before"/"after" it is done) without an answer. `body`:
        only those that say this. `after`: only when that trouble, which this gave back, is over."""
        self.faults.append(f:={"path":path,"times":times,"method":method,"body":body,"after":after,"status":status,"code":code,"text":text,"headers":headers or {},"drop":drop,"delay":delay})
        return f

    # Calls

    def serve(self,h):
        url=urllib.parse.urlsplit(h.path);path=url.path.removeprefix("/open-apis/")
        query={k:v if len(v)>1 else v[0] for k,v in urllib.parse.parse_qs(url.query).items()}
        data=h.rfile.read(int(h.headers.get("Content-Length") or 0));status,headers,body,fault=200,{},{},None
        with self.lock:
            self.log.append((time.monotonic(),h.command,path))
            for f in self.faults:
                if f.get("after") and f["after"]["times"]>0 or f.get("body") and not re.search(f["body"],data.decode("utf8","replace")):continue
                if f["times"]>0 and re.search(f["path"],path) and f["method"] in("",h.command):f["times"]-=1;fault=f;break
        if fault:
            time.sleep(fault["delay"])
            if fault["drop"]=="before":h.close_connection=True;h.connection.close();return
        try:
            if fault and not fault["drop"] and fault["code"]:raise No(fault["code"],fault["text"],fault["status"],fault["headers"])
            sort=h.headers.get("Content-Type","")
            if "multipart" in sort:body=self.form(sort,data)
            elif data:body=json.loads(data) if "json" in sort else dict(urllib.parse.parse_qsl(data.decode()))
            said=self.answer(h.command,path,query,body,h.headers)
            if fault and fault["drop"]=="after":h.close_connection=True;h.connection.close();return
        except No as e:status,headers,said=e.status,e.headers,e.said
        except Exception as e:status,said=500,{"code":1,"msg":f"the made-up Feishu is broken: {e!r}"}
        if isinstance(said,tuple):name,out=said;headers={"Content-Type":"application/octet-stream","Content-Disposition":f"attachment; filename=\"file\"; filename*=UTF-8''{urllib.parse.quote(name)}"}
        else:out=dump(said).encode();headers={"Content-Type":"application/json; charset=utf-8"}|headers
        h.send_response(status)
        for k,v in headers.items():h.send_header(k,v)
        h.send_header("Content-Length",str(len(out)));h.end_headers();h.wfile.write(out)

    def form(self,sort,data):
        parsed=email.parser.BytesParser(policy=email.policy.HTTP).parsebytes(b"Content-Type: "+sort.encode()+b"\r\n\r\n"+data);out={}
        for part in parsed.iter_parts():
            value=part.get_payload(decode=True)
            out[part.get_param("name",header="content-disposition")]=value if part.get_filename() is not None else value.decode()
        return out

    def answer(self,method,path,query,body,headers):
        if path=="/trial/say":return {"id":self.say(**body)}
        if path=="/trial/state":return {"messages":list(self.messages.values()),"reactions":list(self.reactions.values()),"files":{k:v[0] for k,v in self.files.items()}}
        if path=="/callback/ws/endpoint":
            if body.get("AppSecret")!=self.secret:return {"code":1000040345,"msg":"app secret is wrong"}
            return {"code":0,"msg":"ok","data":{"URL":f"ws://{headers['Host'].split(':')[0]}:{self.outer}/ws/v2?device_id={uuid.uuid4().hex}&access_key=a&service_id=7&ticket=T{uuid.uuid4().hex}",
                    "ClientConfig":{"ReconnectCount":-1,"ReconnectInterval":120,"ReconnectNonce":30,"PingInterval":self.ping}}}
        if path=="auth/v3/tenant_access_token/internal":
            if body.get("app_secret")!=self.secret:raise No(10014,"app secret invalid",200)
            key="t-"+uuid.uuid4().hex;self.tokens[key]=time.monotonic()+self.life
            return {"code":0,"msg":"ok","tenant_access_token":key,"expire":self.life}
        if path=="/oauth/v1/app/registration":return self.register(body)
        if self.tokens.get(headers.get("Authorization","").removeprefix("Bearer "),0)<time.monotonic():raise No(99991663,"Invalid access token for authorization. Please make a request with token attached.")
        if path=="bot/v3/info":return {"code":0,"msg":"ok","bot":{"app_name":self.name,"open_id":self.robot,"activate_status":2}}
        for m,shape,do in self.CALLS:
            if m==method and (hit:=re.fullmatch(shape,path)):
                with self.lock:return said if isinstance(said:=do(self,query,body,*hit.groups()),tuple) else {"code":0,"msg":"success","data":said}
        raise No(99991404,f"the made-up Feishu does not know {method} {path}",404)

    def find(self,mid):
        row=self.messages.get(mid)
        if not row:raise No(230001,"Your request contains an invalid request parameter, ext=invalid message_id")
        if row["deleted"]:raise No(230011,"The message is recalled.")
        return row

    def inside(self,chat):
        room=self.chats.get(chat)
        if not room:raise No(232006,"Your request specifies a chat_id which is invalid.")
        if self.robot not in room["bots"]:raise No(232011,"Operator can NOT be out of the chat.")
        return room

    def create(self,_,body,parent=None):
        if body.get("uuid") in self.once:return self.messages[self.once[body["uuid"]]]
        chat=self.find(parent)["chat_id"] if parent else body["receive_id"]
        if chat.startswith("ou_"):chat=next(c for c,r in self.chats.items() if r["chat_mode"]=="p2p" and chat in r["members"])
        if self.robot not in self.chats.get(chat,{"bots":[]})["bots"]:raise No(230002,"The bot can not be outside the group.")
        thread=new("omt") if body.get("reply_in_thread") and not self.messages[parent].get("thread_id") else None
        row=self.message("",chat,body["msg_type"],body["content"],parent,robot=True,thread=thread)
        if body.get("uuid"):self.once[body["uuid"]]=row["message_id"]
        return row

    def change(self,_,body,mid):row=self.find(mid);row.setdefault("first",row["body"]["content"]);row.update(body={"content":body["content"]},updated=True);row.setdefault("changes",[]).append(body["content"]);return {}
    def erase(self,_,body,mid):self.find(mid)["deleted"]=True;return {}
    def one(self,_,body,mid):row=self.find(mid);return {"items":[row,*row.get("inside",[])]}
    def react(self,_,body,mid):self.find(mid);key=new("r");self.reactions[key]=mid,body["reaction_type"]["emoji_type"];return {"reaction_id":key}
    def reacted(self,q,_,mid):return {"items":[{"reaction_id":k,"operator":{"operator_id":self.app,"operator_type":"app"}} for k,(m,kind) in self.reactions.items() if m==mid and kind==q["reaction_type"]]}

    def unreact(self,_,body,mid,key):
        self.find(mid)
        if not self.reactions.pop(key,None):raise No(231011,"The request has an invalid reaction_id.")
        return {}

    def history(self,q,_):
        kind,box,begin=q["container_id_type"],q["container_id"],int(q.get("start_time") or 0)*1000
        if kind=="chat":self.inside(box)
        rows=[r for r in self.messages.values() if r.get("chat_id" if kind=="chat" else "thread_id")==box and int(r["create_time"])>=begin]
        return self.page(rows[::-1] if q.get("sort_type")=="ByCreateTimeDesc" else rows,q)

    def page(self,rows,q):
        size,at=int(q.get("page_size") or 20),int(q.get("page_token") or 0);more=at+size<len(rows)
        return {"items":rows[at:at+size],"has_more":more}|({"page_token":str(at+size)} if more else {})

    def room(self,_,body,chat):r=self.inside(chat);return {"name":r["name"],"chat_mode":r["chat_mode"],"user_count":str(len(r["members"])),"bot_count":str(len(r["bots"]))}
    def members(self,q,_,chat):return self.page([{"member_id_type":"open_id","member_id":m,"name":self.people.get(m,m),"tenant_key":"t"} for m in self.inside(chat)["members"]],q)
    def rooms(self,q,_):return self.page([{"chat_id":c,"name":r["name"],"owner_id":"","external":False} for c,r in self.chats.items() if self.robot in r["bots"] and r["chat_mode"]!="p2p"],q)

    def who(self,_,body,who):
        if who not in self.people:raise No(41050,"no user authority error")
        return {"user":{"name":self.people[who],"open_id":who}}

    def names(self,q,_):
        ids=q["bot_ids"] if isinstance(q["bot_ids"],list) else [q["bot_ids"]]
        return {"bots":{i:{"bot_id":i,"name":self.robots[i]} for i in ids if i in self.robots}}

    def keep(self,_,body,sort):
        name,part=("image_key","image") if sort=="images" else ("file_key","file");data=body[part]
        if len(data)>(10 if sort=="images" else 30)<<20:raise No(234006,"The file size exceed the max value.")
        if not data:raise No(234010,"File's size can't be 0.")
        key=new("img" if sort=="images" else "file");self.files[key]=body.get("file_name","picture.png"),data,body.get("file_type") or body.get("image_type");return {name:key}

    def fetch(self,q,_,mid,key):
        if not any(key in m["body"]["content"] for m in self.one(q,_,mid)["items"]):raise No(234003,"File not in message.")
        return self.files[key][:2]

    CALLS=(("POST","im/v1/messages",create),("POST","im/v1/messages/([^/]+)/reply",create),("GET","im/v1/messages",history),
        ("GET","im/v1/messages/([^/]+)",one),("PATCH","im/v1/messages/([^/]+)",change),("DELETE","im/v1/messages/([^/]+)",erase),
        ("POST","im/v1/messages/([^/]+)/reactions",react),("GET","im/v1/messages/([^/]+)/reactions",reacted),("DELETE","im/v1/messages/([^/]+)/reactions/([^/]+)",unreact),
        ("GET","im/v1/messages/([^/]+)/resources/([^/]+)",fetch),("POST","im/v1/(images|files)",keep),("GET","im/v1/chats",rooms),
        ("GET","im/v1/chats/([^/]+)/members",members),("GET","im/v1/chats/([^/]+)",room),("GET","contact/v3/users/(ou_[^/]+)",who),("GET","bot/v3/bots/basic_batch",names),
        ("GET","application/v6/scopes",lambda s,q,b:{"scopes":[{"scope_name":n,"scope_type":"tenant","grant_status":g} for n,g in s.scopes.items()]}),
        ("POST","application/v6/scopes/apply",lambda s,q,b:s.scopes.update(dict.fromkeys(s.scopes,1)) or {}),
        ("GET","application/v6/applications/me",lambda s,q,b:{"app":{"app_id":s.app,"unaudit_version_id":s.review}}))

    def register(self,body):
        """Setting up a robot by a scan."""
        r=self.registration;r.setdefault("asked",[]).append(body)
        if body["action"]=="init":return {"supported_auth_methods":["client_secret"]}
        if body["action"]=="begin":return {"device_code":"dev","verification_uri_complete":"https://open.feishu.cn/page/launcher?user_code=ABCD-EFGH","interval":1,"expire_in":600}
        r["polls"]+=1
        if r["polls"]<=r["after"]:raise No(0,"",said={"error":"authorization_pending"})
        if r["result"]!="ok":raise No(0,"",said={"error":r["result"]})
        if r["brand"]=="lark" and not r.get("moved"):r["moved"]=True;return {"user_info":{"tenant_brand":"lark"}}
        return {"client_id":self.app,"client_secret":self.secret,"user_info":{"open_id":"ou_anna","tenant_brand":r["brand"]}}


if __name__=="__main__":
    f=Feishu(int(sys.argv[1]),"0.0.0.0")
    print(f"The made-up Feishu listens on {f.port}",flush=True)
    threading.Event().wait()
