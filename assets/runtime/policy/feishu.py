"""The robot's own line to Feishu: one long connection for what happens there, and calls for what the robot does there.

How the long connection works is known by Feishu's own package (lark_oapi). Added here is what a robot needs that runs for
months: the connection comes back whatever broke it, a call is repeated where that does no harm, and Feishu's limits are
kept. What a message means is decided elsewhere.
"""
import asyncio
from concurrent.futures import ThreadPoolExecutor
import contextlib
from datetime import datetime,timezone
import hashlib
from http.cookiejar import DefaultCookiePolicy
import importlib
import json
import logging
import os
from pathlib import Path
import random
import re
import threading
import time
from types import SimpleNamespace
from urllib.parse import parse_qs,urlsplit
import uuid
import weakref

import requests
from requests.adapters import HTTPAdapter
from urllib3.exceptions import HTTPError,NewConnectionError
import websockets

log=logging.getLogger("feishu")
HOME=Path("/opt/data")
HOSTS={"feishu":"https://open.feishu.cn","lark":"https://open.larksuite.com"}
BUSY={99991400,230020,230049,11232,11233,11247,90217,1000004,1000005}  # Too much at once, or the same thing is still being done.
STALE={99991661,99991663,99991664,99991665}  # The key is not valid any more.
GONE={230011,230110,231003,231010,231011}  # The message was taken back or deleted, or the reaction on it was.
DISSOLVED=232009  # There is no such group any more.
PACE=.22  # Feishu takes five messages a second in one chat, and five changes a second of one message.


class Refused(Exception):
    """A no that would be the same the next time: Feishu's own words and code, or ours without a code."""
    def __init__(self,text,code=0):
        super().__init__(f"{text} ({code})" if code else text)
        self.text,self.code,self.gone=text,code,code in GONE


class Later(ConnectionError):
    """Not now: the network, trouble at Feishu, or too much at once. `arrived`: Feishu may have done it all the same."""
    def __init__(self,text,arrived=False,pause=0):
        super().__init__(text)
        self.arrived,self.pause=arrived,pause


class Web(requests.Session):
    """Straight to Feishu, whatever proxy is set for the rest. Connections are kept for the next call."""
    def __init__(self):
        super().__init__()
        self.trust_env=False
        self.cookies.set_policy(DefaultCookiePolicy(allowed_domains=[]))
        self.mount("https://",HTTPAdapter(pool_maxsize=32))

    def request(self,method,url,**rest):
        return super().request(method,url,**{"timeout":(5,10)}|rest)


def settings(path=HOME/".env"):
    """The robot's app, the key of the app, and who may write to it."""
    rows=(line.partition("=") for line in Path(path).read_text("utf-8-sig").splitlines() if not line.lstrip().startswith("#"))
    return {name.strip():value.strip().strip("'\"") for name,sign,value in rows if sign}


def note(state,name=""):
    """What the window of the desktop program shows about the connection. It reads this file (docker.rs, link_status)."""
    file=HOME/".labrelay-link.json"
    said={"state":state,"container":os.getenv("HOSTNAME",""),"observed":datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%S"),"name":name}
    with contextlib.suppress(OSError):
        new=file.with_suffix(".new")
        new.write_text(json.dumps(said,ensure_ascii=False),"utf-8")
        os.replace(new,file)


def brief(e):
    """One short line for the log. Under an error of requests, which is long, lies the one that says what happened.
    The address of a long connection carries its ticket."""
    if isinstance(e,requests.RequestException):
        while isinstance(e.__context__,(OSError,HTTPError)):e=e.__context__
    return re.sub(r"\?[^\s'\")]+","?…",str(e) if isinstance(e,(Refused,Later)) else f"{type(e).__name__}: {e}")[:160]


def verdict(answer):
    """What Feishu said, its code (0 is yes) and its words. A file comes without them."""
    said={}
    if "json" in answer.headers.get("Content-Type","") and not(answer.ok and "Content-Disposition" in answer.headers):
        with contextlib.suppress(ValueError):said=answer.json()
    if not isinstance(said,dict):said={}
    return said,said.get("code") or (0 if answer.ok else answer.status_code),said.get("msg") or f"HTTP {answer.status_code}"


class Feishu:
    """The calls raise Refused when Feishu says no, and OSError when it cannot be reached for now."""
    def __init__(self,env=None):
        env=env or settings()
        self.app_id,self._secret=env["FEISHU_APP_ID"],env["FEISHU_APP_SECRET"]
        place=env.get("FEISHU_DOMAIN") or "feishu"
        self.brand,self._host="lark" if place=="lark" else "feishu",HOSTS.get(place,place)
        self.name=self.open_id=""  # The robot's own, known before the first event.
        self.linked=None  # Not known yet.
        self._stuck=False  # Calls do not get through at the moment.
        self._web,self._threads=Web(),ThreadPoolExecutor(32,"feishu")
        self._key,self._lock=("",0),threading.Lock()
        self._next={}  # When the next message may go to a chat, or the next change to a message.
        self._cards=weakref.WeakValueDictionary()
        self._known={}  # Names, chats and members, each with the time until which it is taken as true.

    # The long connection

    async def start(self,*,event,linked):
        """Does not wait for Feishu: the connection comes by itself, and it always comes back. `event` is called before
        Feishu gets its receipt. If it raises, Feishu brings the event again, after 15 s, 5 min, 1 h and 6 h. What it
        returns for a click on a card is the answer to that click."""
        note("connecting")
        self._event,self._tell=event,linked
        self._sdk=await self._run(importlib.import_module,"lark_oapi.ws.client")  # Takes seconds.
        self._sdk.requests=self._web
        # Without the word "channel" Feishu keeps back the messages of groups that name the robot.
        self._wire=self._sdk.Client(self.app_id,self._secret,domain=self._host,log_level=self._sdk.LogLevel.CRITICAL,
            extra_ua_tags=["channel"],event_handler=SimpleNamespace(_do_without_validation=self._take))
        self._line=asyncio.create_task(self._hold())

    async def stop(self):
        self._line.cancel()
        await asyncio.wait([self._line])
        self._state(False)
        self._threads.shutdown(wait=False,cancel_futures=True)

    async def _hold(self):
        pause,told=1,set()
        while True:
            began=time.monotonic()
            try:await self._listen()
            except Exception as e:
                # A line for the first failure, not for every try. Another kind of failure is news: the network is back, and Feishu says no.
                if self.linked:told.clear()
                if (kind:=type(e)) not in told:log.warning("Feishu: not connected. %s",brief(e))
                told.add(kind)
            pause=1 if time.monotonic()-began>pause else min(15,2*pause)
            self._state(False)
            await asyncio.sleep(pause*random.uniform(.5,1))

    async def _listen(self):
        """One connection, until it breaks."""
        if not self.open_id:
            bot=(await self._ask("GET","bot/v3/info"))[0]["bot"]
            self.name,self.open_id=bot.get("app_name",""),bot["open_id"]
        url=await self._run(self._wire._get_conn_url)
        # Feishu names several machines, and one of them can be dead. A dead line is noticed after 25 s.
        async with websockets.connect(url,proxy=None,happy_eyeballs_delay=.25,open_timeout=10,close_timeout=1,
                                      ping_interval=10,ping_timeout=15,max_size=1<<24) as line:
            self._wire._conn,self._wire._service_id=line,parse_qs(urlsplit(url).query)["service_id"][0]
            beat=asyncio.create_task(self._beat(line))
            try:
                while True:
                    # The line can stand and carry nothing. Only what Feishu sends, at least the answer to our beat, proves it.
                    async with asyncio.timeout(20+(self._rhythm() if self.linked else 0)):frame=await line.recv()
                    self._state(True)
                    await self._wire._handle_message(frame)
            finally:
                self._wire._conn=None
                beat.cancel()

    async def _beat(self,line):
        with contextlib.suppress(websockets.ConnectionClosed):
            while True:
                await line.send(self._sdk._new_ping_frame(int(self._wire._service_id)).SerializeToString())
                await asyncio.sleep(self._rhythm())

    def _rhythm(self):return max(1,self._wire._ping_interval or 120)  # Feishu says how often.

    def _take(self,payload):
        said=json.loads(payload)
        kind=said.get("header",{}).get("event_type") or said.get("event",{}).get("type","")
        try:answer=self._event(kind,said)
        except Exception:
            log.exception("This event was not taken: %s",kind)
            raise
        return answer or ({} if kind=="card.action.trigger" else None)  # A click without an answer looks like a fault.

    def _state(self,on):
        if on==self.linked:return
        self.linked=on
        if on:log.info("Feishu: connected")
        note("connected" if on else "disconnected",self.name)
        if not on:self._web.close()  # What broke the line has most likely broken the idle connections for calls too.
        try:self._tell(on)
        except Exception:log.exception("After a change of the connection")

    # Calls

    async def _run(self,work,*rest):
        """In a thread. A call that is given up is over when this returns, so it cannot overtake the next one."""
        job=asyncio.get_running_loop().run_in_executor(self._threads,work,*rest)
        try:return await asyncio.shield(job)
        except asyncio.CancelledError:
            await asyncio.wait([job])
            raise

    async def _ask(self,method,path,*,again=None,wait=None,**rest):
        """What Feishu says, and its whole answer. A call that never got there, or came at a busy moment, is made again. One that
        may have got there is only made again if twice is the same as once (`again`). Such a call is not waited for long."""
        if again is None:again=method!="POST" or "uuid" in (rest.get("json") or {})
        rest["timeout"]=(5,wait or (10 if again else 30))
        for pause in (.5,1,2,4,8,None):
            try:said=await self._run(self._signed,method,path,rest)
            except Later as e:
                if not self._stuck:log.warning("Feishu: calls have to be repeated. %s %s: %s",method,"/".join(path.split("/")[:3]),e)
                self._stuck=True
                if pause is None or e.arrived and not again:raise
                await asyncio.sleep(e.pause or pause)
            else:
                if self._stuck:log.info("Feishu: calls get through again")
                self._stuck=False
                return said

    def _signed(self,method,path,rest):
        try:return self._once(method,path,headers=self._header(),**rest)
        except Refused as e:
            if e.code not in STALE:raise
            # The clocks of this container stand still while the PC sleeps, so the key is older than it seems.
            return self._once(method,path,headers=self._header(fresh=True),**rest)

    def _header(self,fresh=False):
        """The app's key. Feishu gives a new one when the last one has less than half an hour left, and lark-cli works with it too."""
        with self._lock:
            key,until=self._key
            if fresh or time.monotonic()>until:
                try:said,_=self._once("POST","auth/v3/tenant_access_token/internal",json={"app_id":self.app_id,"app_secret":self._secret})
                except Later as e:
                    e.arrived=False  # The call itself has not been made.
                    raise
                key=said["tenant_access_token"]
                self._key=key,time.monotonic()+said["expire"]-1500
        return {"Authorization":f"Bearer {key}"}

    def _once(self,method,path,**rest):
        try:answer=self._web.request(method,f"{self._host}/open-apis/{path}",**rest)
        except requests.RequestException as e:
            unsent=isinstance(e,requests.ConnectTimeout) or isinstance(getattr(e.args[0] if e.args else None,"reason",None),NewConnectionError)
            raise Later(brief(e),not unsent) from None
        said,code,words=verdict(answer)
        if not code:return said,answer
        if answer.status_code==429 or code in BUSY:
            left=answer.headers.get("x-ogw-ratelimit-reset","")
            raise Later(f"{words} ({code})",pause=min(60,int(left)) if left.isdigit() else 0)
        if answer.status_code>=500:raise Later(f"{words} ({code})",arrived=True)
        raise Refused(words,code)

    async def call(self,method,path,*,params=None,body=None):
        """What Feishu answers under "data"."""
        params={k:str(v).lower() if isinstance(v,bool) else v for k,v in (params or {}).items()}
        return (await self._ask(method,path,params=params,json=body))[0].get("data") or {}

    async def pages(self,path,params,limit):
        """The rows of a list, at most `limit`."""
        params=dict(params)
        while limit>0:
            said=await self.call("GET",path,params=params)
            rows=said.get("items") or []
            for row in rows[:limit]:yield row
            limit-=len(rows)
            if not said.get("has_more") or not said.get("page_token"):return
            params["page_token"]=said["page_token"]

    async def token(self):
        """The app's key for lark-cli, good for at least 25 minutes."""
        return (await self._run(self._header))["Authorization"].removeprefix("Bearer ")

    # Messages

    async def _turn(self,key):
        now=time.monotonic()
        if len(self._next)>999:self._next={k:t for k,t in self._next.items() if t>now}
        at=max(now,self._next.get(key,0))
        self._next[key]=at+PACE
        await asyncio.sleep(at-now)

    async def send(self,to,kind,content,*,reply_to=None,in_thread=False,once=None):
        """The id of the new message. `once` is any name for it: under the same name Feishu takes only one message an hour."""
        body={"msg_type":kind,"content":content if isinstance(content,str) else json.dumps(content,ensure_ascii=False),
              "uuid":hashlib.sha256(f"{self.app_id}|{once or uuid.uuid4()}".encode()).hexdigest()[:40]}
        await self._turn(to)
        if reply_to:said=await self.call("POST",f"im/v1/messages/{reply_to}/reply",body=body|{"reply_in_thread":in_thread})
        else:said=await self.call("POST","im/v1/messages",params={"receive_id_type":"open_id" if to.startswith("ou_") else "chat_id"},body=body|{"receive_id":to})
        return said["message_id"]

    async def patch(self,message_id,card):
        """Changes a card. One change after the other, so the last one stays."""
        lock=self._cards.setdefault(message_id,asyncio.Lock())
        async with lock:
            await self._turn(message_id)
            await self.call("PATCH",f"im/v1/messages/{message_id}",body={"content":json.dumps(card,ensure_ascii=False)})

    async def recall(self,message_id):await self._away(f"im/v1/messages/{message_id}")

    async def react(self,message_id,emoji):
        return (await self.call("POST",f"im/v1/messages/{message_id}/reactions",body={"reaction_type":{"emoji_type":emoji}}))["reaction_id"]

    async def unreact(self,message_id,reaction_id):await self._away(f"im/v1/messages/{message_id}/reactions/{reaction_id}")

    async def _away(self,path):
        try:await self.call("DELETE",path)
        except Refused as e:
            if not e.gone:raise

    # Files

    async def upload(self,name,data,kind="file"):
        """The key under which a message can show it. At most 10 MB for a picture and 30 MB for anything else."""
        if kind=="image":path,form,part,key="im/v1/images",{"image_type":"message"},"image","image_key"
        else:
            ending=Path(name).suffix.lower()[1:4]
            sort={"audio":"opus","video":"mp4"}.get(kind) or (ending if ending in("pdf","doc","xls","ppt") else "stream")
            path,form,part,key="im/v1/files",{"file_type":sort,"file_name":name},"file","file_key"
        said,_=await self._ask("POST",path,again=True,wait=60,data=form,files={part:(name,data)})
        return said["data"][key]

    async def download(self,message_id,key,kind):
        """A picture or a file of a message, and its name if Feishu tells it."""
        from lark_oapi.core.utils.files import Files
        _,answer=await self._ask("GET",f"im/v1/messages/{message_id}/resources/{key}",wait=30,params={"type":"image" if kind=="image" else "file"})
        return answer.content,Files.parse_file_name(answer.headers) or ""

    # People and chats

    async def _recent(self,key,seconds,ask):
        now=time.monotonic()
        until,value=self._known.get(key,(0,None))
        if now<until:return value
        value=await ask()
        if len(self._known)>4999:self._known={k:v for k,v in self._known.items() if v[0]>now}
        self._known[key]=now+seconds,value
        return value

    async def person(self,open_id):
        """The name of a person or a robot, "" if Feishu does not tell it."""
        async def ask():
            with contextlib.suppress(Refused):
                if name:=(await self.call("GET",f"contact/v3/users/{open_id}",params={"user_id_type":"open_id"})).get("user",{}).get("name"):return name
            with contextlib.suppress(Refused):  # The address book knows no robots.
                return (await self.call("GET","bot/v3/bots/basic_batch",params={"bot_ids":open_id})).get("bots",{}).get(open_id,{}).get("name","")
            return ""
        return await self._recent(("person",open_id),3600,ask)

    async def chat(self,chat_id):
        return await self._recent(("chat",chat_id),60,lambda:self.call("GET",f"im/v1/chats/{chat_id}"))

    async def belongs(self,chat_id,open_id):
        """Whether this person is in the group now. Raises Refused if Feishu does not say."""
        async def ask():
            try:
                async for one in self.pages(f"im/v1/chats/{chat_id}/members",{"member_id_type":"open_id","page_size":100},6000):
                    if one.get("member_id")==open_id:return True
            except Refused as e:
                if e.code!=DISSOLVED:raise
            return False
        return await self._recent(("member",chat_id,open_id),60,ask)

    async def member(self,chat_id,open_id):
        """The same for what somebody may see. A group that Feishu does not show to the robot has no members for it."""
        try:return await self.belongs(chat_id,open_id)
        except Refused:return False
