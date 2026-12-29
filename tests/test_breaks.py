"""The robot's service while something breaks (rig.py says what is made up): the service itself, the desktop program, Feishu, the way to the model. Nothing is lost and nothing comes twice."""
import re,sqlite3
from rig import *


@case
async def killed():
    """The power is cut in the middle of the work. The next run goes on, in the same card, and answers what was written meanwhile. A command is not carried out twice. What was under way three times may be the reason."""
    async with robot() as r:
        p,q,s=(r.person(n) for n in ("killed","later","types"));m=q.say("你好");e=await q.desk();await e.says("你好。");await r.says(m,"你好。");r.refuse[s.scope]="电脑的磁盘满了";c=s.say("/new");await r.shows(c,"磁盘满了")
        m,d,l=await p.begin("长任务");d.begun(l);d.text("做到一半");await r.shows(m,"做到一半");a=p.say("还有这个");await d.next()
        await r.kill();r.refuse.clear();b=q.say("你在吗");await r.start();same((await r.connect())["desks"],[]);assert d.id in r.closed
        await r.says(c,"可能没有执行完");d,e=await p.desk(),await q.desk();l,k=await d.next(text="刚才中断过"),await d.next(text="刚才中断过");assert "长任务" in l["text"] and "还有这个" in k["text"]
        await d.says("都做完了。",l,k);await r.says(m,"都做完了。");await r.says(a,"上面的回答");l=await e.next(text="你在吗");assert "中断" not in l["text"];await e.says("在。",l);await r.says(b,"在。");same([len(r.answers(x)) for x in (m,a,b,c)],[1]*4);assert s.scope not in [x.scope for x in r.desks.values()],"the command once more"
        m=p.say("会让程序崩溃的一条");await d.next(text="崩溃")
        for n in range(3):
            await r.kill();await r.start();await r.connect()
            if n<2:await (await p.desk()).next(text="崩溃")
        await r.says(m,"多次意外中断")


@case
async def member():
    """Somebody may ask because of the organisation, which Feishu names with every message. After a break nobody has to wait until Feishu names it again."""
    async with robot() as r:
        p=r.person("member");m,d,l=await p.begin("长任务");d.begun(l);d.text("一半");await r.shows(m,"一半")
        await r.kill();r.feishu.fail(r"im/v1/messages$",99,method="GET",code=0,delay=8);await r.start();await r.connect()
        d=await p.desk(5);await d.says("做完了。",await d.next(text="刚才中断过"));await r.says(m,"做完了。",5)


@case
async def goes_on():
    """A message has one card. What goes on in the background after its answer is shown there, below the answer, and what comes of it stands there. That is so for each message on its own, and whatever ends the work, a power cut included."""
    async with robot("talk=3") as r:
        p=r.person("waits");GOING="后台还在做";CUT="还在后台运行的任务中断了，没有做完。还需要的话请再说一次。"
        d=None
        async def begins(text,answer,task,*others):
            nonlocal d
            m=p.say(text);d=d or await p.desk();d.begun(await d.next(text=text));d.done(answer,open=[*others,task]);await r.shows(m,f"{answer}\n{GOING}");return m
        async def stands(m,*lines):
            try:await until(lambda:[r.words(x) for x in r.answers(m)]==["\n".join(lines)] and r.finished(m),10)
            except AssertionError:raise AssertionError(f"one card should say {lines}, there is {[r.words(x) for x in r.answers(m)]}") from None
        m=await begins("扫描","还在扫。","a");x=p.say("到哪了");d.begun(await d.next(text="到哪了"));d.done("一半了。",open=["a"]);await stands(x,"一半了。");await r.shows(m,GOING)
        d.begun(task="a");d.step("Bash","画图");await r.shows(m,"还在扫。\n正在运行命令（画图）");d.text("扫完");await r.shows(m,"还在扫。\n扫完");d.done("扫完了，在拟合。",open=["b"]);await r.shows(m,"还在扫。\n扫完了，在拟合。\n"+GOING)
        d.begun(task="b");d.done("拟合好了。");await stands(m,"还在扫。","扫完了，在拟合。","拟合好了。");await stands(x,"一半了。")
        m=await begins("再来","在做。","c");x=p.say("不做了");d.begun(await d.next(text="不做了"));d.done("停了。");await stands(x,"停了。");await stands(m,"在做。")
        w=await begins("看着温度","在看。","w");m=await begins("也扫描","也在扫。","s","w");d.begun(task="s");d.done("也扫完了。",open=["w"]);await stands(m,"也在扫。","也扫完了。");d.begun();d.done("31 度了。",open=["w"]);await r.shows(w,"在看。\n31 度了。\n"+GOING)
        c=p.say("/stop");await d.next("stop");d.done("",stopped=True);await stands(w,"在看。","31 度了。","已停止。已经完成的操作不会撤销。");await stands(c,"已停止。已经完成的操作不会撤销。")
        m=await begins("内存","在算。","e");d.gone("out of memory");d=None;await stands(m,"在算。",CUT)
        m=await begins("停电","在算了。","f");await r.kill();d=None;assert GOING in r.card(m);await r.start();await r.connect();await stands(m,"在算了。",CUT)
        m=await begins("停机","又在算。","g");stop=asyncio.create_task(r.stop());d=None;await r.says(m,"又在算。\n"+CUT);await stop;await r.start();await r.connect();await stands(m,"又在算。",CUT)
        m=await begins("没说完","也在算。","h");d.begun(task="h");d.done("算好了。");await stands(m,"也在算。","算好了。");await r.kill();d=None;await r.start();await r.connect();await asyncio.sleep(1.5);await stands(m,"也在算。","算好了。")


@case
async def together():
    """Something goes on in the background, and at the same time somebody speaks, the model is away, its program dies, or files take long. Every card gets what belongs to it, and no words are lost."""
    async with robot("talk=3") as r:
        p=r.person("together");GOING="后台还在做";CUT="还在后台运行的任务中断了，没有做完。还需要的话请再说一次。";STOPPED="已停止。已经完成的操作不会撤销。";p.write("data.csv",b"1,2\n")
        def cards_of(m):return [r.words(x) for x in r.answers(m)]
        async def stands(m,*cards):
            try:await until(lambda:cards_of(m)==[*cards] and all(r.finished(m,n) for n in range(len(r.answers(m,"interactive")))),10)
            except AssertionError:raise AssertionError(f"there should be {cards}, there is {cards_of(m)}") from None
        m,d,l=await p.begin("扫描")
        async def begins(text,answer,*tasks):m=p.say(text);d.begun(l:=await d.next(text=text));d.done(answer,open=tasks);await r.shows(m,answer+"\n"+GOING);return m,l
        # Words that are read while the result is being written get their own answer.
        d.begun(l);d.done("在扫。",open=["a"]);await r.shows(m,GOING);d.begun(task="a");d.step("Bash","画图");await r.shows(m,"正在运行命令")
        x=p.say("几点了");k=await d.next(text="几点了");assert f"消息 {l['n'][0]} 还没有答复完" in k["text"] and f"to={k['n'][0]}" in k["text"],k["text"];await r.shows(x,"手上这一步做完就看");d.read(k);await r.shows(x,"已看到")
        d.text("三点。");d.step("Bash","存图",id="b");y=p.say("谢谢");d.read(await d.next(text="谢谢"));assert "一起发出" in await d.reply(files=["data.csv"]);d.done("扫完了，不客气。");await stands(x,"三点。");await stands(y,"已在上面的回答里一并答复。");await stands(m,"在扫。\n扫完了，不客气。","[file]")
        # Files that are up only when the turn is over.
        m,_=await begins("再扫","又在扫。","b");d.begun(task="b");r.feishu.fail(r"im/v1/files$",code=0,delay=1.5);late=asyncio.create_task(d.reply(files=["data.csv"]));await asyncio.sleep(.5);d.done("又扫完了。");same(await late,"已发出。");await stands(m,"又在扫。\n又扫完了。","结果见附件。","[file]")
        # An answer of several cards: the rest stands in the last one.
        long="\n\n".join(f"第 {n} 段。"+"字"*2500 for n in range(1,5));m=p.say("长的");d.begun(await d.next(text="长的"));d.done(long,open=["c"]);await until(lambda:len(c:=cards_of(m))==2 and GOING in c[1] and GOING not in c[0],10,"the work is shown in the last card")
        d.begun(task="c");d.done("补充完了。");await until(lambda:len(c:=cards_of(m))==2 and "第 1 段" in c[0] and "补充" not in c[0] and "第 4 段" in c[1] and c[1].endswith("补充完了。") and r.finished(m) and r.finished(m,1),10,"what comes of it, too")
        # A card that Feishu refuses. What stood there while the brain was at work is gone.
        m=p.say("怪的");d.begun(await d.next(text="怪的"));d.step("Bash","算");await r.shows(m,"正在运行命令");r.feishu.fail(r"im/v1/messages/om_",2,method="PATCH",code=230099);d.done("怪的回答。",open=["d"]);await r.shows(m,"回答见下方。\n"+GOING);d.begun(task="d");d.done("算完了。");await stands(m,"回答见下方。\n算完了。","怪的回答。")
        # The program of the brain dies. It goes on with the turn that was under way.
        m,_=await begins("一","一在做。","e");x,_=await begins("二","二在做。","e","f");d.begun(task="e");d.up(on="ready");d.done("一做完了。");await stands(m,"一在做。\n一做完了。");await stands(x,"二在做。\n"+CUT)
        m,_=await begins("三","三在做。","g");d.up(on="ready");d.begun();d.done("程序断过，我重新开始。",open=["h"]);await until(lambda:cards_of(m)[0]=="三在做。\n"+CUT and cards_of(m)[1].startswith("程序断过，我重新开始。"),10,"the brain can still say something");d.begun(task="h");d.done("");await asyncio.sleep(.5)
        # The model is away when the work is over, and after that in the middle of a question that has begun some.
        why=["login"];r.mind=lambda *_:{"error":"not signed in","why":why[0]} if why[0] else "1"
        m,_=await begins("四","四在做。","i");d.begun(task="i");d.done("not signed in",why="login");await stands(m,"四在做。\n后台的任务有了结果，但模型当时用不了，还没有写出来。需要的话请问一句。");why[0]=""
        m=p.say("五");d.begun(await d.next(text="五",seconds=20));why[0]="login";d.done("not signed in",why="login",open=["j"]);await r.shows(m,"还没有登录");why[0]="";d.begun(await d.next(text="刚才中断过",seconds=20));d.done("五在做。",open=["j"]);await r.shows(m,"五在做。\n"+GOING);d.begun(task="j");d.done("五做完了。");await stands(m,"五在做。\n五做完了。")
        m=p.say("六");d.begun(await d.next(text="六"));why[0]="login";d.done("not signed in",why="login",open=["k"]);await r.shows(m,"还没有登录");c=p.say("/stop");await d.next("stop");d.done("",stopped=True);await stands(m,STOPPED);await stands(c,STOPPED)


@case
async def program_gone():
    """The desktop program is gone and comes back. The desk goes on, and both sides get what the other one has said meanwhile, once."""
    async with robot("talk=5") as r:
        p,q=r.person("gone"),r.person("new");m,d,l=await p.begin("长任务");d.begun(l);d.text("一半");await r.shows(m,"一半")
        r.cut();a=p.say("还有一条");d.text("一半多");d.up(on="call",id=5,name="reply",args={"text":"在中间说的"});b=q.say("新的人");await asyncio.sleep(1);same((await r.connect())["desks"],[d.id])
        k=await d.next(text="还有一条");same("ok" in await d.next("answer"),True);e=await q.desk();await e.says("欢迎。");await r.says(b,"欢迎。");d.read(k);d.done("做完了。")
        await r.says(m,"做完了。");await r.says(a,"上面");same(sum("在中间说的" in r.words(x) for x in r.answers(m)),1)
        m=p.say("下一个");await d.next();r.cut();await r.connect();await d.says("好。",await d.next(text="下一个"));await r.says(m,"好。")  # Nobody knows whether the desk had it.
        m=p.say("还在？");d.begun(await d.next());r.cut();await r.shows(m,"没有连上",15);await r.connect();d.done("在。",open=["t"]);await r.shows(m,"在。\n后台还在做")
        r.cut();await r.shows(m,"没有连上",15);await r.connect();await r.shows(m,"后台还在做");d.begun(task="t");d.done("做好了。");await r.says(m,"在。\n做好了。")


@case
async def feishu_gone():
    """Feishu is gone and comes back: a finished answer goes out then, and what was written meanwhile is found."""
    async with robot(ping=2) as r:
        p=r.person("offline");m,d,l=await p.begin("任务");d.begun(l);await until(lambda:r.answers(m),5);r.feishu.away(6);await asyncio.sleep(.2);d.done("在断网时完成。");await asyncio.sleep(1)
        a=r.feishu.message(p.who,p.chat,"text",json.dumps({"text":"写在断网的时候"}))["message_id"];assert not r.finished(m);await r.says(m,"在断网时完成。",40)
        await d.says("收到了。",await d.next(text="写在断网的时候",seconds=30));await r.says(a,"收到了。",20);same([len(r.answers(x)) for x in (m,a)],[1,1])


@case
async def model_gone():
    """Nobody is signed in on the PC, or the allowance is used up: every card says so, and as soon as the model answers again, everything goes on."""
    async with robot() as r:
        why=["login"];r.mind=lambda *_:{"error":why[0]+" in the words of the PC","why":why[0]} if why[0] else "1";p,q=r.person("out"),r.person("also")
        m,d,l=await p.begin();d.begun(l);d.done("not signed in",why="login");await r.shows(m,"Codex 还没有登录");a=q.say("我也来");await r.shows(a,"Codex 还没有登录")
        why[0]="quota";b=q.say("再来");await r.shows(m,"quota in the words of the PC。恢复后会自动接着做");others=[]
        for why[0],said in (("client","client in the words of the PC。恢复后会自动接着做"),("busy","模型服务繁忙"),("network","的网络和代理")):others.append(q.say(why[0]));await r.shows(m,said)
        why[0]="";c=q.say("还是我");l=await d.next();assert "中断" in l["text"];await d.says("你好！",l);await r.says(m,"你好！")
        e=await q.desk();await e.says("好。",*[await e.next() for _ in range(3+len(others))]);await r.says(a,"好。")
        for x in (b,*others,c):await r.says(x,"上面")
        r.send({"source":"claude"});m=p.say(kind="audio",content={"file_key":r.feishu.put("",b"OggS"),"duration":3000});await d.says("请写给我。",await d.next(text="听不了语音"));await r.says(m,"请写给我。")


@case
async def ended():
    """Docker ends the container in the middle of the work: the cards say so, the desks end in an orderly way, and the next run goes on. What is just going out arrives."""
    async with robot() as r:
        p,q=r.person("ended"),r.person("types");m,d,l=await p.begin("长任务");d.begun(l);d.text("一半");await r.shows(m,"一半");r.refuse[q.scope]="电脑的磁盘满了";a=q.say("/new");await r.shows(a,"磁盘满了")
        ending=asyncio.create_task(r.stop());await d.next("leave");d.gone();took=await ending;assert took<6 and r.robot.returncode==0 and "停机" in r.card(m) and "可能没有执行完" in r.card(a) and not r.finished(m),(took,r.robot.returncode,r.card(m),r.card(a))
        await r.start();await r.connect();await r.says(a,"可能没有执行完");d=await p.desk();await d.says("做完了。",await d.next(text="刚才中断过"));await r.says(m,"做完了。");same(len(r.answers(m)),1)
        from PIL import Image
        Image.new("RGB",(30,20),"red").save(b:=io.BytesIO(),"PNG");p.write("plot.png",b.getvalue());m=p.say("画图");d.begun(await d.next(text="画图"));d.done("在画。",open=["t"]);await r.shows(m,"后台还在做");d.begun(task="t");r.feishu.fail(r"im/v1/images$",code=0,delay=1.5);d.done("画好了：\n\n![图](plot.png)")
        await asyncio.sleep(.5);ending=asyncio.create_task(r.stop());await d.next("leave");await asyncio.sleep(1.5);d.gone();await ending
        if not r.finished(m):await r.start();await r.connect()
        await r.says(m,"画好了");await asyncio.sleep(1);assert r.finished(m) and "[图片" in r.card(m) and "中断" not in r.card(m),r.card(m)


@case
async def places():
    """More people than desks: who waits is told so, and gets the first desk that has nothing to do. A desk at rest ends, one that still works in the background does not, and the conversation goes on in another one."""
    async with robot("talk.MOST=2","talk.REST=1","talk=10") as r:
        a,b,c=(r.person(n) for n in "abc");x,d,l=await a.begin("一");y,e,k=await b.begin("二");d.begun(l);e.begun(k);z=c.say("三");await r.shows(z,"排队")
        d.done("好了。");await r.says(x,"好了。");await d.next("leave");d.gone();f=await c.desk();await f.says("三好了。");await r.says(z,"三好了。");await f.next("leave");f.gone()
        e.done("在后台做。",open=["t"]);await r.shows(y,"在后台做。");await e.quiet(4)
        e.begun(task="t");e.done("后台做完了。");await r.says(y,"后台做完了");await e.next("leave");e.gone()
        y=b.say("还记得吗");await (await b.desk()).says("记得。");await r.says(y,"记得。")


@case
async def compact():
    """A desk at rest with a long conversation has it summarized first, and nobody hears of that, even if it fails. It ends after another rest, that of a short one at once."""
    async with robot("talk.REST=3","talk=20") as r:
        p,q=r.person("long"),r.person("short");(m,d,l),(n,e,k)=await p.begin(),await q.begin();d.begun(l);e.begun(k);d.done("好。",size=200_001);e.done("好。",size=200_000);await e.next("leave");e.gone();same(await d.next("compact"),{"do":"compact"});began=time.monotonic()
        d.up(on="compacting",over=False);d.begun({"n":[]});d.up(on="compacting",over=True);d.done("Error during compaction",why="other");await d.next("leave");assert time.monotonic()-began>2.9;d.gone();same([(len(r.answers(x)),r.card(x)) for x in (m,n)],[(1,"好。")]*2)
        m=p.say("还记得吗");await (await p.desk()).says("记得。");await r.says(m,"记得。")


@case
async def crowded():
    """What a brain has left in the background long ago gives its place to somebody who waits, and its person is told."""
    async with robot("talk.MOST=1","talk.REST=.5","talk=10") as r:
        a,b=r.person("a"),r.person("b");m,d,l=await a.begin("启动服务");await asyncio.sleep(.2);d.begun(l);d.done("在跑。",open=["t"]);await r.shows(m,"在跑。");x=b.say("还有我");await d.next("leave");d.gone();await (await b.desk()).says("好。");await r.says(x,"好。")
        await until(lambda:any("后台运行的任务已经结束" in r.words(y) for y in r.answers(m)),5,"its person is told")


@case
async def early():
    """/stop and /new at moments that are easily forgotten: in the queue for a desk, while the desk is being opened, in the middle of the work, and twice at once."""
    async with robot("talk.MOST=1") as r:
        a,b=r.person("a"),r.person("b");m,d,l=await a.begin("长任务");d.begun(l);x=b.say("要等吗？");await r.shows(x,"排队");s=b.say("/stop");await r.says(x,"已取消");await r.says(s,"已取消");assert not r.finished(m)
        d.done("好了。");await r.says(m,"好了。");x=b.say("现在呢？");await d.next("leave");d.gone();e=await b.desk();l=await e.next(text="现在呢");assert "要等吗" not in l["text"];await e.says("在。",l);await r.says(x,"在。")
        send,held=r.send,[];r.send=lambda l:held.append(l) if l.get("ok")=={} else send(l);m=a.say("太早了");await e.next("leave");e.gone();d=await a.desk();s=a.say("/stop");await r.says(m,"已取消");await r.says(s,"已取消")
        r.send=send;[send(l) for l in held];await d.quiet(1);m=a.say("这次可以");l=await d.next(text="这次可以");assert "太早了" not in l["text"];d.begun(l)
        n=a.say("/new");await d.next("stop");d.done("",stopped=True);await d.next("new");await r.says(m,"已停止");await r.says(n,"新的对话");m=a.say("还认识我吗？");l=await d.next();assert "中断" not in l["text"];d.begun(l)
        s,t=a.say("/stop"),a.say("/stop");await d.next("stop");d.done("",stopped=True);await r.says(m,"已停止");await r.says(s,"已停止")
        if (l:=await asyncio.wait_for(d.lines.get(),10))["do"]=="stop":d.done("",stopped=True)
        else:await d.says("没有在做的事。",l)
        await until(lambda:r.finished(t),10,"the second /stop is answered")


@case
async def broken():
    """Its database and that of the version before are damaged: the robot starts, answers, and keeps the old files."""
    r=Rig();files=[r.folder/f"labtwin-{n}.sqlite3" for n in ("inbox","learning")];old=[b"SQLite format 3\0"+os.urandom(9000) for _ in files]
    for f,data in zip(files,old):f.write_bytes(data)
    await r.up()
    try:m,d,l=await r.person("b").begin();await d.says("在。",l);await r.says(m,"在。");same([files[0].with_suffix(".broken").read_bytes()==old[0],files[1].read_bytes()==old[1]],[True,True])
    finally:await r.down()


@case
async def from_1_7_13():
    """What a robot of 1.7.13 has left: open messages, finished answers that are not out, a command, shared experience and what somebody liked about formats."""
    r=Rig();p,q=r.person("old"),r.person("sent");now=int(time.time()*1000);rows=[r.feishu.message(x.who,x.chat,"text",json.dumps({"text":t})) for x,t in ((p,"offene Frage"),(q,"fertig"),(q,"!run make"))]
    with contextlib.closing(sqlite3.connect(r.folder/"labtwin-inbox.sqlite3")) as db,db:
        db.executescript("""create table messages(mid text primary key,chat text not null,created integer not null,event text not null,asked integer not null default 0,card text not null default '',
            reaction text not null default '',answer text not null default '',tries integer not null default 0,open integer not null default 1,seen real not null);
            create table talks(id text primary key,kind text not null,chat text not null,type text not null,first integer not null,newest integer not null);
            create table marks(name text primary key,at integer not null);create table facts(key text primary key,value text not null,seen real not null);create table tasks(id text primary key,note text not null);""")
        for m,answer,tries in zip(rows,("",json.dumps({"text":"Die fertige Antwort.","files":["notes.txt"],"also":[],"typed":False}),json.dumps({"text":"机器人中途停机，这条指令可能没有执行完。","files":[],"typed":True})),(1,1,0)):
            event={"schema":"2.0","header":{"event_type":"im.message.receive_v1"},"event":{"sender":{"sender_id":{"open_id":m["sender"]["id"],"union_id":None},"sender_type":"user","tenant_key":"t"},
                "message":{"message_id":m["message_id"],"root_id":None,"parent_id":None,"thread_id":None,"create_time":m["create_time"],"chat_id":m["chat_id"],"chat_type":"p2p","message_type":"text","content":m["body"]["content"],"mentions":None}}}
            db.execute("insert into messages(mid,chat,created,event,answer,tries,seen) values(?,?,?,?,?,?,?)",(m["message_id"],m["chat_id"],int(m["create_time"]),json.dumps(event),answer,tries,time.time()))
        db.execute("insert into talks values('oc_old','chat','oc_old','p2p',?,?)",(now-1000,now));db.execute("insert into marks values('up',?)",(now,))
    with contextlib.closing(sqlite3.connect(r.folder/"labtwin-learning.sqlite3")) as db,db:
        db.executescript("""CREATE TABLE entries(id TEXT PRIMARY KEY,kind TEXT,title TEXT,body TEXT,topic TEXT,status TEXT,source TEXT,updated INTEGER);CREATE TABLE evidence(id TEXT,witness TEXT,source TEXT,PRIMARY KEY(id,witness));
            CREATE TABLE processed(id TEXT PRIMARY KEY,created INTEGER);CREATE TABLE preferences(actor TEXT NOT NULL,kind TEXT NOT NULL,value TEXT NOT NULL, PRIMARY KEY(actor,kind));""")
        db.executemany("insert into entries values(?,'memory',?,?,?,?,'human',1760000000)",(("00000000000000aa","MOT 的磁场梯度","三维 MOT 用 10 G/cm 的梯度，压缩时到 40 G/cm。","memory:mot","published"),("00000000000000bb","真空读数","真空计在烘烤后读 3e-11 mbar。","memory:v","pending")))
        db.execute("insert into preferences values(?,'plot','用蓝色，线宽 1.5')",(actor(p.who),))
    q.write("notes.txt",b"alt");await r.up()
    try:
        x,y,z=(m["message_id"] for m in rows);d=await p.desk();l=await d.next(text="offene Frage");assert "刚才中断过" in l["text"],l["text"];await d.says("beantwortet",l);await r.says(x,"beantwortet")
        await r.says(y,"Die fertige Antwort.");await until(lambda:r.answers(y,"file"),5,"the file of the old answer");await r.says(z,"可能没有执行完")
        for file,text in (("knowledge/00000000000000aa.md","40 G/cm"),("knowledge/MEMORY.md","[MOT 的磁场梯度]"),("knowledge/MEMORY.md","[真空读数](00000000000000bb.md)（听说，未核实）"),(f"people/{actor(p.who)}/MEMORY.md","蓝色")):assert text in (r.folder/file).read_text("utf8"),text
    finally:await r.down()


main()
