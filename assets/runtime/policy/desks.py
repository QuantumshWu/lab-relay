"""The way to the desks and to the model. A desk is the container of one conversation with the brain in it. The desktop program
starts and ends it. Everything goes through one socket: the program connects to it by pipe.py and passes on the lines of the desks."""
import asyncio
import base64
import contextlib
import itertools
import json
import logging
import os
import secrets
import time

log=logging.getLogger(__name__)
SOCKET="/run/labtwin/pipe.sock"
VERSION=3
LINE=64*1024*1024
NUMBER=itertools.count(1)


class Refusal(Exception):
    """No, with a sentence for the chat. `why`: login, quota, network or other."""
    def __init__(self,text,why=None):
        super().__init__(text)
        self.why=why or "other"


class Broken(ConnectionError):
    """The connection or the desk was gone before the answer came."""


class Asked(dict):
    """Questions by number, as long as they wait for their answer."""
    async def ask(self,send):
        i=next(NUMBER)
        self[i]=answer=asyncio.get_running_loop().create_future()
        try:
            send(i)
            return await answer
        finally:self.pop(i,None)

    def settle(self,line):
        answer=self.get(line["id"])
        if not answer or answer.done():return
        if "error" in line:answer.set_exception(Refusal(str(line["error"]),line.get("why")))
        else:answer.set_result(line)

    def lose(self):
        for answer in self.values():
            if not answer.done():answer.set_exception(Broken("the connection is gone"))


class Program:
    """The desktop program, the only one that touches the PC."""
    def __init__(self):
        self.writer=None
        self.desks={}
        self.asked=Asked()
        self.up=asyncio.Event()
        self.links=0  # Connections so far. What one of them has cut off is nobody's fault.
        self.lost=time.monotonic()
        self.source=""  # Whose subscription answers, "codex" or "claude".

    async def listen(self):
        os.makedirs(os.path.dirname(SOCKET),exist_ok=True)
        with contextlib.suppress(FileNotFoundError):os.unlink(SOCKET)
        return await asyncio.start_unix_server(self.connected,SOCKET,limit=LINE)

    def away(self):
        """Seconds without it."""
        return 0 if self.up.is_set() else time.monotonic()-self.lost

    def write(self,line):self.writer.write((json.dumps(line,ensure_ascii=False)+"\n").encode())

    async def connected(self,reader,writer):
        """The newest connection counts. The one before it is dead, or its program has been replaced."""
        if self.writer:self.down()
        self.writer=writer
        try:
            self.write({"type":"ready","version":VERSION,"desks":[i for i,d in self.desks.items() if d.opened]})
            first=json.loads(await reader.readline() or "{}")
            if self.writer is not writer or not first:return
            if first.get("version")!=VERSION:log.warning("The desktop program speaks version %s",first.get("version"))
            self.source=first.get("source") or self.source
            self.links+=1
            self.up.set()
            log.info("The desktop program is connected")
            for desk in list(self.desks.values()):desk.linked()
            while line:=await reader.readline():
                try:self.take(json.loads(line))
                except Exception:log.exception("A line of the desktop program could not be used")
        except (OSError,ValueError) as e:log.warning("The connection to the desktop program broke: %s",e)
        finally:
            if self.writer is writer:self.down()

    def down(self):
        self.writer.close()
        self.writer=None
        self.lost=time.monotonic()
        self.up.clear()
        self.asked.lose()

    def take(self,line):
        desk=self.desks.get(line.get("desk"))
        if "id" in line:self.asked.settle(line)
        elif "source" in line:self.source=line["source"]
        elif desk and "gone" in line:desk.over(str(line["gone"] or ""))
        elif desk:desk.take(line["line"])

    async def ask(self,do,**more):
        """Raises Refusal, or Broken when nobody knows what has become of it."""
        if not self.up.is_set():raise Broken("the desktop program is not connected")
        return (await self.asked.ask(lambda i:self.write({"id":i,"do":do,**more})))["ok"]

    async def compile(self,source):
        """LaTeX as a PDF, made in a container of its own without a network. A Refusal says why it is none."""
        return base64.b64decode((await self.ask("compile",source=source))["pdf"])

    async def think(self,system,text,media=(),quick=False):
        """One answer of the model to a question that belongs to no conversation. `media`: (kind, data) of pictures and sound."""
        return (await self.ask("think",system=system,text=text,quick=quick,
            **({"media":[{"mime":mime,"data":base64.b64encode(data).decode()} for mime,data in media]} if media else {})))["text"]


class Desk:
    """`heard` gets each of its lines, `again` is called after a break of the connection, and `left` once when it is over, with the
    reason if it did not end by itself."""
    def __init__(self,program,heard,again,left):
        self.program,self.heard,self.again,self.left=program,heard,again,left
        self.id=""
        self.opened=False
        self.held=[]  # Lines for it that wait for the program.
        self.answers=[]
        self.asked=Asked()
        self.ended=asyncio.Event()

    async def open(self,**what):
        """As soon as the program is there. If the connection breaks meanwhile, nobody knows whether this one was opened. Then it
        gets a new name, and the program closes the old one because nobody names it any more."""
        while not self.opened:
            await self.program.up.wait()
            self.id=secrets.token_hex(16)
            self.program.desks[self.id]=self
            try:
                await self.program.ask("open",desk=self.id,**what)
                self.opened=True
            except Broken:self.program.desks.pop(self.id,None)
            except BaseException:
                self.close()
                raise
        if self.ended.is_set():raise Broken("the desk is gone")
        self.flush()

    def say(self,**line):
        self.held.append(line)
        self.flush()

    def answer(self,i,**said):
        """To a call of the brain. It waits for it as long as it takes, so the last ones are sent again after a break. An answer that
        nobody waits for any more is passed over."""
        line={"do":"answer","id":i,**said}
        self.answers=[*self.answers[-7:],line]
        self.say(**line)

    def flush(self):
        while self.held and self.opened and self.program.up.is_set():self.program.write({"desk":self.id,"line":self.held.pop(0)})

    def linked(self):
        if not self.opened:return
        self.held=[*(x for x in self.answers if x not in self.held),*self.held]
        self.flush()
        self.again()

    async def run(self,command,seconds):
        """A command that a person has typed: its exit code and its output."""
        asked=[]
        def send(i):
            asked.append(i)
            self.say(do="run",id=i,command=command,seconds=seconds)
        try:return await self.asked.ask(send)
        except asyncio.CancelledError:
            self.say(do="halt",id=asked[0])
            raise

    def take(self,line):
        if line.get("on")=="ran":self.asked.settle(line)
        else:self.heard(line)

    def over(self,why=""):
        if self.ended.is_set():return
        self.program.desks.pop(self.id,None)
        self.ended.set()
        self.asked.lose()
        self.left(why)

    def close(self):
        """The container is removed at once."""
        if self.id in self.program.desks and self.program.up.is_set():self.program.write({"id":next(NUMBER),"do":"close","desk":self.id})
        self.over()

    async def leave(self,seconds=30):
        """It ends in an orderly way."""
        self.say(do="leave")
        with contextlib.suppress(TimeoutError):await asyncio.wait_for(self.ended.wait(),seconds)
        self.close()
