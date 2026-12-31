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
            m=p.say(text);d=d or await p.desk();d.begun(await d.next(text=text));d.done(answer,open=[*others,task]);await r.shows(m,f"{answer}\n{GOING}")
            assert r.open_all_along(m),"the card of an answer after which something goes on has stood there as a finished one on the way"
            await until(lambda:r.handed(m),5,"the card to belong to what goes on after the answer")  # A break from here on goes on in this card.
            return m
        async def stands(m,*lines):
            try:await until(lambda:[r.words(x) for x in r.answers(m)]==["\n".join(lines)] and r.finished(m),10)
            except AssertionError:raise AssertionError(f"one card should say {lines}, there is {[r.words(x) for x in r.answers(m)]}") from None
        m=await begins("扫描","还在扫。","a");x=p.say("到哪了");d.begun(await d.next(text="到哪了"));d.done("一半了。",open=["a"]);await stands(x,"一半了。");await r.shows(m,GOING)
        d.begun(task="a");d.step("Bash","画图");await r.shows(m,"还在扫。\n正在运行命令（画图）");d.text("扫完");await r.shows(m,"还在扫。\n扫完");d.done("扫完了，在拟合。",open=["b"]);await r.shows(m,"还在扫。\n扫完了，在拟合。\n"+GOING)
        assert r.open_all_along(m),"the card has stood there as a finished one between two things that went on in it"
        d.begun(task="b");d.done("拟合好了。");await stands(m,"还在扫。","扫完了，在拟合。","拟合好了。");await stands(x,"一半了。")
        m=await begins("再来","在做。","c");x=p.say("不做了");d.begun(await d.next(text="不做了"));d.done("停了。");await stands(x,"停了。");await stands(m,"在做。")
        w=await begins("看着温度","在看。","w");m=await begins("也扫描","也在扫。","s","w");d.begun(task="s");d.done("也扫完了。",open=["w"]);await stands(m,"也在扫。","也扫完了。");d.begun();d.done("31 度了。",open=["w"]);await r.shows(w,"在看。\n31 度了。\n"+GOING)
        c=p.say("/stop");await d.next("stop");d.done("",stopped=True);await stands(w,"在看。","31 度了。","已停止。已经完成的操作不会撤销。");await stands(c,"已停止。已经完成的操作不会撤销。")
        # The desk dies, the power is cut, the robot is stopped: the brain is told in its next desk, and goes on in the same card.
        async def again(m,answer,*more):
            nonlocal d
            d=await p.desk();l=await d.next(text="刚才中断过");assert l["n"]==[] and l["task"]=="again" and "重新打开" in l["text"] and "还在等结果" in l["text"],l
            d.begun(task="again");d.done(answer,open=more)
        m=await begins("内存","在算。","e");d.gone("out of memory");await again(m,"内存不够，改小了重算。","e2");await r.shows(m,"在算。\n内存不够，改小了重算。\n"+GOING);d.begun(task="e2");d.done("算完了。");await stands(m,"在算。","内存不够，改小了重算。","算完了。")
        m=await begins("停电","在算了。","f");await r.kill();assert GOING in r.card(m);await r.start();await r.connect();await again(m,"停过电，重新算完了。");await stands(m,"在算了。","停过电，重新算完了。")
        m=await begins("停机","又在算。","g");stop=asyncio.create_task(r.stop());await r.shows(m,"又在算。\n机器人停机了，恢复后会接着做这条。");same(r.light(m)[0],"orange");await stop;await r.start();await r.connect();await again(m,"");await stands(m,"又在算。")
        # A desk that dies of this work again and again is not opened for it for ever.
        m=await begins("总是断","开始了。","k")
        for _ in range(3):d.gone("out of memory");d=await p.desk();await d.next(text="刚才中断过");d.begun(task="again");d.done("",open=["k"])
        d.gone("out of memory");await stands(m,"开始了。",CUT);same(r.light(m),("red","🔴 没有完成"));d=None
        m=await begins("没说完","也在算。","h");d.begun(task="h");d.done("算好了。");await stands(m,"也在算。","算好了。");await r.kill();d=None;await r.start();await r.connect();await asyncio.sleep(1.5);await stands(m,"也在算。","算好了。")
        # The power is cut while the files of such an answer still go out. Its card says by then that the work goes on, and it is not left like that.
        p.write("data.csv",b"1,2\n");m=p.say("带文件");d=await p.desk();d.begun(await d.next(text="带文件"));await r.shows(m,"正在思考");same(await d.reply(files=["data.csv"]),"会和这一轮的回答一起发出。")
        r.feishu.fail(r"im/v1/messages/[^/]+/reply$",code=0,drop="before",delay=3);d.done("在导出。",open=["x"]);await r.shows(m,"在导出。\n"+GOING);await r.kill();r.feishu.faults.clear()
        await r.start();await r.connect();await again(m,"导出完了。")
        try:await until(lambda:[r.words(x) for x in r.answers(m,"interactive")]==["在导出。","导出完了。"] and r.finished(m) and r.finished(m,1) and len(r.answers(m,"file"))==1,15)
        except AssertionError:raise AssertionError(f"the card of the answer should be finished, with what came after the break below it; there is {[r.words(x) for x in r.answers(m)]}, finished: {r.finished(m)}") from None
        # The same with an answer of several cards. Those that follow the first are made once and never written again by the answer,
        # so none of them is made as one that is being written on: it would be left like that.
        LONG="$$x^2$$\n\n"+"\n\n".join(f"第 {i} 句。"*200 for i in range(14))
        def said(m):return [r.words(x) for x in r.answers(m,"interactive")]
        def over(m):return all(r.finished(m,n) for n in range(len(said(m))))
        m=p.say("长的");d.begun(await d.next(text="长的"));await r.shows(m,"正在思考");r.feishu.fail(r"im/v1/files$",times=9,code=0,drop="before",delay=3)
        d.done(LONG,open=["y"]);await until(lambda:len(said(m))==2,15,"the second card of a long answer");await asyncio.sleep(.5);await r.kill();r.feishu.faults.clear()
        await r.start();await r.connect();await again(m,"长的也完了。")
        try:await until(lambda:len(c:=said(m))==3 and "第 13 句" in c[1] and c[2]=="长的也完了。" and over(m),15)
        except AssertionError:raise AssertionError(f"every card of the long answer should be a finished one, with what came after the break in one of its own; finished: {[r.finished(m,n) for n in range(len(said(m)))]}, the last says {said(m)[-1][-30:]!r}") from None
        # The robot is stopped while a later answer in a card still goes out, with more to come after it. The answer stays as it
        # went out, with its pictures, and what comes after it stands below it in the next run.
        from PIL import Image
        def pictures(m):return [e["alt"]["content"] for e in json.loads(r.answers(m,"interactive")[0]["body"]["content"])["body"]["elements"] if e["tag"]=="img"]
        def whole(m):return len(c:=said(m))==3 and len(pictures(m))==2 and "第 0 句" not in c[0] and "第 0 句" in c[1] and "第 13 句" in c[2]
        Image.new("RGB",(50,50),"red").save(b:=io.BytesIO(),"PNG");p.write("a.png",b.getvalue())
        m=await begins("两轮","第一轮。","u");d.begun(task="u");await asyncio.sleep(1);r.feishu.fail(r"im/v1/files$",code=0,drop="before",delay=2)
        d.done("![图](a.png)\n\n"+LONG,open=["v"]);await until(lambda:len(said(m))==3,15,"the cards of the second answer");await asyncio.sleep(.3);await r.stop()
        assert whole(m),f"an answer that had gone out was written again without its pictures when the robot was stopped: pictures {pictures(m)}, cards begin with {[c[:12] for c in said(m)]}"
        await r.start();await r.connect();await again(m,"第三轮完了。")
        try:await until(lambda:whole(m) and said(m)[2].endswith("第三轮完了。") and over(m),15)
        except AssertionError:raise AssertionError(f"what came after the stop should stand below the answer, in its last card; pictures {pictures(m)}, finished: {[r.finished(m,n) for n in range(len(said(m)))]}, the last says {said(m)[-1][-30:]!r}") from None


@case
async def one_write():
    """What becomes of two lines of the robot's file in one step is there whole, or not at all. A card passes like that from an answer to what goes on after it."""
    import inbox
    folder=Path(tempfile.mkdtemp());s=inbox.Store(folder/"inbox.sqlite3")
    try:
        for name in "ab":s.do("insert into marks values(?,1)",name).result()
        s.all([("update marks set at=2 where name=?",("a",)),("update marks set at=2 where name=?",("b",))]).result()
        same(s.do("select name,at from marks order by name").result(),[("a",2),("b",2)])
        logging.disable(logging.CRITICAL)
        try:s.all([("update marks set at=3 where name=?",("a",)),("update nothing set at=3",())]).result()
        finally:logging.disable(logging.NOTSET)
        same(s.do("select name,at from marks order by name").result(),[("a",2),("b",2)])
    finally:
        s.pool.submit(s.db.close).result();s.pool.shutdown();shutil.rmtree(folder,ignore_errors=True)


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
        m,_=await begins("一","一在做。","e");x,_=await begins("二","二在做。","e","f");d.begun(task="e");d.up(on="ready");d.done("一做完了。");await stands(m,"一在做。\n一做完了。");await stands(x,"二在做。\n这里在后台做的事中断了。机器人已经得知，后面的进展见它最新的回答。")
        m,_=await begins("三","三在做。","g");d.up(on="ready");d.begun();d.done("程序断过，我重新开始。",open=["h"]);await r.shows(m,"三在做。\n程序断过，我重新开始。\n"+GOING);d.begun(task="h");d.done("");await stands(m,"三在做。\n程序断过，我重新开始。")
        # The model is away when the work is over, and after that in the middle of a question that has begun some.
        why=["login"];r.mind=lambda *_:{"error":"not signed in","why":why[0]} if why[0] else "1"
        m,_=await begins("四","四在做。","i");d.begun(task="i");d.done("not signed in",why="login");await r.shows(m,"还没有登录");assert r.card(m).startswith("四在做。\n") and r.light(m)[0]=="red",(r.card(m),r.light(m))
        why[0]="";l=await d.next(text="刚才中断过",seconds=20);assert l["n"]==[] and l["task"]=="again" and "现在恢复了" in l["text"],l;d.begun(task="again");d.done("四做完了。");await stands(m,"四在做。\n四做完了。")
        m=p.say("五");d.begun(await d.next(text="五",seconds=20));why[0]="login";d.done("not signed in",why="login",open=["j"]);await r.shows(m,"还没有登录");why[0]="";d.begun(await d.next(text="刚才中断过",seconds=20));d.done("五在做。",open=["j"]);await r.shows(m,"五在做。\n"+GOING);d.begun(task="j");d.done("五做完了。");await stands(m,"五在做。\n五做完了。")
        m=p.say("六");d.begun(await d.next(text="六"));why[0]="login";d.done("not signed in",why="login",open=["k"]);await r.shows(m,"还没有登录");c=p.say("/stop");await d.next("stop");d.done("",stopped=True);await stands(m,STOPPED);await stands(c,STOPPED)


@case
async def not_as_cards():
    """Feishu does not take an answer as the cards that it should be, and something goes on after it. That shows in the card that the answer has in the end, or in one of its own if it has none, and no card is left saying so when all is over."""
    async with robot() as r:
        LONG="\n\n".join(f"第 {i} 句。"*200 for i in range(14));GOING="后台还在做"
        def said(m):return [r.words(x) for x in r.answers(m,"interactive")]
        def over(m):return all(r.finished(m,n) for n in range(len(said(m))))
        # Two cards are out and a file after them is not. At the second attempt Feishu takes the first card only as plain words:
        # that is one card then, and what goes on belongs into it, not into the second card of the first attempt.
        p=r.person("a");p.write("d.csv",b"1,2\n");m,d,l=await p.begin("长");d.begun(l);await r.shows(m,"正在思考");await d.reply(files=["d.csv"])
        lost=r.feishu.fail(r"/reply$",times=6,code=0,drop="before",body=r'"msg_type":\s*"file"');r.feishu.fail(r"im/v1/messages/[^/]+$",method="PATCH",code=230099,after=lost)
        d.done(LONG,open=["x"]);await until(lambda:r.answers(m,"file"),60,"the answer to go out at the second attempt");same(len(said(m)),2)
        try:await until(lambda:GOING in said(m)[0] and not r.finished(m) and r.finished(m,1),10)
        except AssertionError:raise AssertionError(f"what goes on should stand in the first card, which is the whole answer now; finished: {[r.finished(m,n) for n in range(2)]}, they end with {[c[-12:] for c in said(m)]}") from None
        d.begun(task="x");d.done("都完了。")
        try:await until(lambda:said(m)[0].endswith("都完了。") and over(m),10)
        except AssertionError:raise AssertionError(f"every card should be a finished one in the end; finished: {[r.finished(m,n) for n in range(2)]}, they end with {[c[-12:] for c in said(m)]}") from None
        # Feishu takes an answer only as text, and its message has no card yet. What goes on shows in a card of its own.
        p=r.person("b");m=p.say("快");r.feishu.fail(r"/reply$",times=2,code=230099);d=await p.desk();d.begun(await d.next())
        await until(lambda:not any(f["times"]>0 for f in r.feishu.faults),20,"no card for the progress");r.feishu.fail(r"/reply$",times=2,code=230099);d.done("好。",open=["x"])
        try:await until(lambda:[x["msg_type"] for x in r.answers(m)]==["text","interactive"] and GOING in said(m)[0] and not r.finished(m),10)
        except AssertionError:raise AssertionError(f"what goes on after an answer without a card should show in a card of its own; there is {[(x['msg_type'],r.words(x)[:20]) for x in r.answers(m)]}") from None
        d.begun(task="x");d.done("完了。");await until(lambda:said(m)==["完了。"] and over(m),10,"its result in that card")


@case
async def later_work():
    """A card in which more has come to stand since the answer, and then something goes on there once more, begun by a turn that
    nobody asked for. All of it stays in the card, whatever becomes of that work."""
    async with robot() as r:
        LONG="\n\n".join(f"第 {i} 句。"*200 for i in range(14));GOING="后台还在做"
        def said(m):return [r.words(x) for x in r.answers(m,"interactive")]
        def over(m):return all(r.finished(m,n) for n in range(len(said(m))))
        async def want(m,ok,what):
            try:await until(ok,20)
            except AssertionError:raise AssertionError(f"{what}; finished: {[r.finished(m,n) for n in range(len(said(m)))]}, the cards say {[c[:14]+' … '+c[-22:] for c in said(m)]}") from None
        async def first(name):
            p=r.person(name);m,d,l=await p.begin("甲");d.begun(l);d.done("第一。",open=["x"]);await r.shows(m,"第一。\n"+GOING)
            return m,d
        async def two(name):
            m,d=await first(name);d.begun(task="x");d.done("第二。")
            await want(m,lambda:said(m)==["第一。\n第二。"] and over(m),"the second round should stand below the answer")
            return m,d
        # It shows below everything that stands in the card, and what comes of it stands below that.
        m,d=await two("a");d.begun();d.done("",open=["y"])
        await want(m,lambda:said(m)[0].startswith("第一。\n第二。\n"+GOING) and not r.finished(m),"what goes on should show below both rounds")
        d.begun(task="y");d.done("第三。");await want(m,lambda:said(m)==["第一。\n第二。\n第三。"] and over(m),"the third round should stand below both")
        # It ends without a word.
        m,d=await two("b");d.begun();d.done("",open=["y"]);await want(m,lambda:GOING in said(m)[0],"what goes on should show");d.begun(task="y");d.done("")
        await want(m,lambda:said(m)==["第一。\n第二。"] and over(m),"both rounds should stand in a finished card")
        # The second round is not out yet when the work begins: Feishu does not answer when its card is written. Then that
        # work waits for it, and the card passes on from the one to the other.
        m,d=await first("c");r.feishu.fail(r"im/v1/messages/[^/]+$",method="PATCH",code=0,drop="before",delay=2,body="second")
        d.begun(task="x");d.done("second.");d.begun();d.done("",open=["y"])
        await want(m,lambda:said(m)[0].startswith("第一。\nsecond.\n"+GOING) and not r.finished(m),"what goes on should show below the round that came out late")
        d.begun(task="y");d.done("第三。");await want(m,lambda:said(m)==["第一。\nsecond.\n第三。"] and over(m),"the late round should stay in the card")
        # The second round needed several cards. It goes on in the last of them, and the first keeps what it says.
        m,d=await first("d");d.begun(task="x");d.done(LONG);await want(m,lambda:len(said(m))>1 and "第 13 句" in said(m)[-1] and over(m),"a long second round should be out")
        cards_before=said(m);d.begun();d.done("",open=["y"])
        await want(m,lambda:said(m)[-1].startswith(cards_before[-1]+"\n"+GOING) and not r.finished(m,len(said(m))-1) and said(m)[:-1]==cards_before[:-1] and all(r.finished(m,n) for n in range(len(said(m))-1)),"what goes on should show in the last card only")
        d.begun(task="y");d.done("第三。");await want(m,lambda:said(m)==[*cards_before[:-1],cards_before[-1]+"\n第三。"] and over(m),"the third round should stand at the end of the last card")


@case
async def goal():
    """Claude Code goes on by itself until its goal is reached. Every round is reported in the card of the message that began it. The card says what the goal is, what the brain has set out to do and what it has kept, and at a glance how things stand and how they have ended."""
    async with robot("talk=3") as r:
        p=r.person("aims");GOING="后台还在做";STOPPED="已停止。已经完成的操作不会撤销。"
        def raw(m,name):return next((e["text"]["content"] for e in json.loads(r.answers(m,"interactive")[0]["body"]["content"])["body"]["elements"] if e.get("element_id")==name),"")
        async def stands(m,light,*lines):
            try:await until(lambda:[r.words(x) for x in r.answers(m)]==["\n".join(lines)] and r.finished(m) and r.light(m)==light,10)
            except AssertionError:raise AssertionError(f"one card should say {lines} and end as {light}, there is {[r.words(x) for x in r.answers(m)]} and {r.light(m)}") from None
        m,d,l=await p.begin("恢复阵列");await r.shows(m,"正在思考");same(r.light(m)[0],"green");assert re.search(r"^🟢 正在思考.* · 更新于 \d\d:\d\d$",raw(m,cards.OPENED)),raw(m,cards.OPENED)
        # The brain has set itself a goal. Its turn ends, and Claude Code begins the first round for it.
        d.begun(l);d.done("先看相机。",open=["goal"]);d.goal("阵列恢复");await r.shows(m,"先看相机。\n目标：阵列恢复\n"+GOING);d.begun(task="goal")
        d.up(on="list",tasks=[{"what":"复查相机","state":"completed"},{"what":"验证闪烁","state":"in_progress"},{"what":"阵列复测","state":"pending"}]);d.step("Bash","拍一组")
        await r.shows(m,"先看相机。\n目标：阵列恢复\n✓ 复查相机　▶ 验证闪烁　○ 阵列复测\n正在运行命令（拍一组）");same(r.light(m)[0],"green")
        d.up(on="kept",where="共享经验",title="MOT 判据");await r.shows(m,"已记住（共享经验）：MOT 判据\n正在运行命令")
        d.done("第一轮：还没有。",open=["goal"]);d.begun(task="goal");await r.shows(m,"先看相机。\n第一轮：还没有。\n已记住（共享经验）：MOT 判据\n目标：阵列恢复\n✓ 复查相机　▶ 验证闪烁　○ 阵列复测\n")
        assert r.open_all_along(m),"the card has stood there as a finished one between two rounds for the goal"
        d.up(on="list",tasks=[{"what":"复查相机","state":"completed"},{"what":"验证闪烁","state":"completed"},{"what":"阵列复测","state":"completed"}])
        d.goal("",why="met",reason="the array is back");d.done("第二轮：阵列恢复了。");await stands(m,("grey","⚪ 目标已达到"),"先看相机。","第一轮：还没有。","已记住（共享经验）：MOT 判据","第二轮：阵列恢复了。","目标：阵列恢复")
        assert re.search(r"^⚪ 目标已达到 · \d\d:\d\d$",raw(m,cards.ENDED)),raw(m,cards.ENDED)
        x=p.say("谢谢");await d.says("不客气。",await d.next(text="谢谢"));await stands(x,("grey","⚪ 已结束"),"不客气。")
        # A person types the command of Claude Code. Nine rounds without reaching it end the run, and the goal stays.
        m=p.say("/goal 做不完的事");l=await d.next(text="做不完的事");same(l["text"],"/goal 做不完的事");d.goal("做不完的事");d.begun(l);d.done("第一轮。",open=["goal"]);d.begun(task="goal");d.goal("做不完的事",why="cap");d.done("")
        await stands(m,("red","🔴 停了：连续 9 轮都没有达到目标。再说一句话，会接着做"),"第一轮。","目标：做不完的事")
        # The next words go on with it. What cannot be reached ends with the reason of the model.
        m=p.say("再试");d.begun(await d.next(text="再试"));await r.shows(m,"目标：做不完的事\n正在思考");d.goal("",why="impossible",reason="需要人到现场确认光路");d.done("我做不了。");await stands(m,("red","🔴 停了：需要人到现场确认光路"),"我做不了。","目标：做不完的事")
        # A stop gives up the goal too. The service does not look whether it knows of one: after a break it may not have heard of it.
        m=p.say("/goal 一直做");l=await d.next(text="一直做");d.goal("一直做");d.begun(l);d.done("开始。",open=["goal"]);d.begun(task="goal");await r.shows(m,"开始。\n目标：一直做");c=p.say("/stop");await d.next("stop");d.done("",stopped=True);same((await d.next("aim"))["text"],"")
        d.goal("");await stands(m,("grey","⚪ 已结束"),"开始。",STOPPED);x=p.say("好");d.begun(await d.next(text="好"));await r.shows(x,"正在思考");assert "目标" not in r.card(x),r.card(x);d.done("好的。");await stands(x,("grey","⚪ 已结束"),"好的。")
        c=p.say("/stop");same((await d.next("aim"))["text"],"");l=await d.next(text="stop");d.begun(l);d.done("没有在做的事。");await stands(c,("grey","⚪ 已结束"),"没有在做的事。")
        # So it is for somebody whose desk is not there: the next one is told before anything else.
        q=r.person("unheard");c=q.say("/stop");e=await q.desk();same((await e.next("aim"))["text"],"");l=await e.next(text="stop");e.begun(l);e.done("没有在做的事。");await stands(c,("grey","⚪ 已结束"),"没有在做的事。")
        # The run for a goal ends while something of the same card still goes on in the background. How it has ended stands in the card at once, and stays.
        m=p.say("/goal 扫完");l=await d.next(text="扫完");d.goal("扫完");d.begun(l);d.done("在扫。",open=["goal","s"]);d.begun(task="goal");d.goal("",why="impossible",reason="需要人到现场");d.done("我做不了。",open=["s"])
        await r.shows(m,"在扫。\n我做不了。\n目标：扫完\n停了：需要人到现场\n"+GOING);same(r.light(m)[0],"green")
        assert "目标：扫完\\n🔴 停了：需要人到现场" in json.dumps(json.loads(r.answers(m,"interactive")[0]["body"]["content"]),ensure_ascii=False),r.answers(m,"interactive")[0]["body"]["content"]
        d.begun(task="s");d.done("后台的也结束了。");await stands(m,("grey","⚪ 已结束"),"在扫。","我做不了。","目标：扫完","停了：需要人到现场","后台的也结束了。")
        # The model is away when Claude Code asks it whether the goal is reached. When it is back the brain is told, and goes on.
        why=["network"];r.mind=lambda *_:{"error":"offline","why":why[0]} if why[0] else "1"
        m=p.say("/goal 等网络");l=await d.next(text="等网络");d.goal("等网络");d.begun(l);d.done("做了一步。",open=["goal"],lost=["network","offline"])
        await r.shows(m,"做了一步。\n目标：等网络\n现在连不上模型服务");same(r.light(m)[0],"orange")
        why[0]="";l=await d.next(text="刚才中断过",seconds=20);assert l["n"]==[] and l["task"]=="again" and "现在恢复了" in l["text"],l
        d.begun(task="again");d.goal("",why="met");d.done("网络回来了，做完了。");await stands(m,("grey","⚪ 目标已达到"),"做了一步。","网络回来了，做完了。","目标：等网络")


@case
async def lights():
    """How things stand is one line in its colour: also when a step says several lines about itself, and while the model is away in the middle of an answer."""
    async with robot("talk=3") as r:
        p=r.person("lights");m,d,l=await p.begin("画图");d.begun(l)
        d.step("Bash","第一行\n第二行");await until(lambda:r.light(m)[1].startswith("🟢 正在运行命令（第一行 第二行）"),10,"one line");same(r.light(m)[0],"green")
        d.up(on="step",id="a",over=True);d.text("写到一半");await r.shows(m,"写到一半\n正在写回答");same(r.light(m)[0],"green")
        d.up(on="away",why="network",text="offline");await r.shows(m,"写到一半\n现在连不上模型服务");same(r.light(m)[0],"orange")
        d.up(on="away");await r.shows(m,"写到一半\n正在写回答");same(r.light(m)[0],"green")
        d.done("写完了。");await r.says(m,"写完了。");same(r.light(m),("grey","⚪ 已结束"))


@case
async def long_away():
    """The model is away for longer than a conversation without a desk is kept in mind. What it still owes is not forgotten: when the model is back, the brain is told in a new desk."""
    async with robot("talk.REST=1","talk=5") as r:
        p=r.person("owed");why=["network"];r.mind=lambda *_:{"error":"offline","why":why[0]} if why[0] else "1"
        m,d,l=await p.begin("扫描");d.begun(l);d.done("在扫。",open=["a"]);await r.shows(m,"在扫。\n后台还在做")
        d.begun(task="a");d.done("",why="network");await r.shows(m,"现在连不上模型服务");d.gone()
        await asyncio.sleep(12)  # Several times as long as such a conversation is kept.
        why[0]="";e=await p.desk(60);l=await e.next(text="刚才中断过",seconds=20);assert l["task"]=="again",l
        e.begun(task="again");e.done("接着扫完了。");await until(lambda:"接着扫完了。" in r.card(m) and r.finished(m),10,"the card of the work that went on")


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
        # A model service with a key has nobody who signs in. What is wrong with the key, the PC says, and the model of a service hears no recording either.
        r.send({"source":"api"});why[0]="login";m=p.say("换成接口");d.begun(l:=await d.next(text="换成接口"));d.done("key refused",why="login");await r.shows(m,"key refused。恢复后会自动接着做")
        assert "还没有登录" not in r.card(m);why[0]="";l=await d.next();assert "中断" in l["text"];await d.says("好了。",l);await r.says(m,"好了。")
        m=p.say(kind="audio",content={"file_key":r.feishu.put("",b"OggS"),"duration":3000});await d.says("也请写给我。",await d.next(text="听不了语音"));await r.says(m,"也请写给我。")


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
async def settles():
    """Before another model answers, the one so far tidies up the long conversations that are at rest, and the PC is told when that is over, however it has ended. Without a long one it is told at once, and it is not kept waiting longer than it has said."""
    async with robot() as r:
        p,q=r.person("long"),r.person("short");(m,d,l),(n,e,k)=await p.begin(),await q.begin();d.begun(l);e.begun(k);d.done("好。",size=200_001);e.done("好。",size=200_000);await r.says(m,"好。");await r.says(n,"好。")
        r.send({"settle":1,"within":30});same(await d.next("compact"),{"do":"compact"});await e.quiet(.5);same(r.settled,[])
        d.up(on="compacting",over=False);d.begun({"n":[]});d.up(on="compacting",over=True);await until(lambda:r.settled==[1],5,"the robot says that it has settled");d.done("",size=0)
        r.send({"settle":2,"within":30});await until(lambda:r.settled==[1,2],5,"it has settled at once");await d.quiet(.5)
        x=p.say("再来");l=await d.next(text="再来");d.begun(l);d.done("行。",size=300_000);await r.says(x,"行。")
        r.send({"settle":3,"within":1});await d.next("compact");began=time.monotonic();await until(lambda:r.settled==[1,2,3],5,"it does not wait any longer");assert time.monotonic()-began>.8
        # The model so far does not answer: there is nothing to wait for.
        x=p.say("三");l=await d.next(text="三");d.begun(l);d.done("好的。",size=300_000);await r.says(x,"好的。")
        r.send({"settle":4,"within":30});await d.next("compact");d.up(on="compacting",over=False);d.up(on="away",why="other",text="连不上");await until(lambda:r.settled==[1,2,3,4],5,"it goes on without the model")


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
        while (l:=await asyncio.wait_for(d.lines.get(),10))==AIMLESS:pass
        if l["do"]=="stop":d.done("",stopped=True)
        else:await d.says("没有在做的事。",l)
        await until(lambda:r.finished(t),10,"the second /stop is answered")


@case
async def due():
    """What the brain has set comes to it at its time, as a message with a card of its own below the one where it was set. Its words are no command. It goes on after /stop and /new, one run at a time, and only its own conversation sees it and ends it."""
    async with robot("talk=20") as r:
        p,q=r.person("sets"),r.person("else");m,d,l=await p.begin("三秒后看温度");d.begun(l)
        for given,word in ((dict(at="2099-01-04T09:00:00",text="x"),"RFC 3339"),(dict(at="下周一",text="x"),"RFC 3339"),(dict(at=at(-5),text="x"),"没有设定"),(dict(at=at(9),repeat="FREQ=DAILY;UNTIL=20200101T000000Z",text="x"),"没有设定"),(dict(at=at(9)),"text"),
            *((dict(at=at(9),repeat=rule,text="x"),"RRULE") for rule in ("每周","WEEKLY","COUNT=2","FREQ=DAILY;INTERVAL=0","FREQ=DAILY;UNTIL=20990101","DTSTART:20270101T000000Z","DTSTART:20270101T000000Z\nRRULE:FREQ=DAILY","FREQ=DAILY\nFREQ=WEEKLY"))):
            said=await d.schedule(**given);assert word in said,(given,said)
        same(await d.schedule("list"),"这个对话里没有定时。");said=await d.schedule(at=at(3),text="/stop");assert re.fullmatch(r"已设定，编号 1，下一次 \d{4}-\d\d-\d\d 周. \d\d:\d\d。",said),said
        d.done("好，三秒后。");await r.says(m,"好，三秒后。");same(await d.quiet(1),None)
        l=await d.next(text="/stop");t=l["text"];assert "<labtwin>到时间了。这是你自己设的定时 1（一次）" in t and "不是对方刚写的" in t and "\n/stop\n" in t and "typed" not in l,l
        d.begun(l);d.text("我看看");await until(lambda:"我看看\n定时 1：一次\n" in r.card(m,1) and not r.finished(m,1),10,"the run has a card of its own");d.done("21 度。");await r.says(m,"21 度。\n定时 1：一次",n=1);same((len(r.answers(m)),r.card(m),r.rows("select * from schedules")),(2,"好，三秒后。",[]))
        # Every three seconds. As long as one run is not over there is no other one, and after it the next.
        m=p.say("一直看");l=await d.next(text="一直看");d.begun(l);said=await d.schedule(at=at(2),repeat="FREQ=SECONDLY;INTERVAL=3",text="看温度");assert "编号 2" in said,said;d.done("好。");await r.says(m,"好。")
        n=q.say("有什么定时");e=await q.desk();e.begun(await e.next());same((await e.schedule("list"),await e.schedule("cancel",id=2)),("这个对话里没有定时。","这个对话里没有这个编号的定时"));e.done("没有。");await r.says(n,"没有。")
        l=await d.next(text="看温度");d.begun(l);assert "定时 2（FREQ=SECONDLY;INTERVAL=3）" in l["text"],l["text"];await d.quiet(7);same(len(r.runs(m)),1);c=p.say("/stop");await d.next("stop");d.done("",stopped=True);await r.says(m,"已停止。已经完成的操作不会撤销。\n定时 2：FREQ=SECONDLY;INTERVAL=3",n=1);await r.says(c,"已停止")
        l=await d.next(text="看温度");d.begun(l);d.done("22 度。");await r.says(m,"22 度。",n=2);c=p.say("/new")
        while (l:=await asyncio.wait_for(d.lines.get(),10))["do"]!="new":  # A run may have come just before it.
            if l["do"]=="stop":d.done("",stopped=True)
        await r.says(c,"新的对话");l=await d.next(text="看温度");d.begun(l)
        c=p.say("/whoami");await r.says(c,"定时 2 · 下一次 ");assert "FREQ=SECONDLY;INTERVAL=3 · 看温度" in r.card(c),r.card(c)
        assert "2 · 下一次 " in await d.schedule("list");same(await d.schedule("cancel",id=2),"已取消。");d.done("最后一次。");await d.quiet(5);same(r.rows("select * from schedules"),[])


@case
async def due_missed():
    """The robot was away at several of its times. That is made up for once, with the time that was meant, and the next one lies ahead."""
    async with robot("talk=20") as r:
        p=r.person("missed");m,d,l=await p.begin("每两秒");d.begun(l);await d.schedule(at=at(3),repeat="FREQ=SECONDLY;INTERVAL=2",text="看气压");d.done("好。");await r.says(m,"好。");[(meant,)]=r.rows("select next from schedules")
        await r.kill();await asyncio.sleep(8);await r.start();await r.connect();back=time.time();d=await p.desk();l=await d.next(text="看气压");d.begun(l);assert "中断" not in l["text"],l["text"]
        [(event,)]=r.rows("select event from messages where open=1");same(json.loads(event)["message"]["due"]["at"],meant);[(then,)]=r.rows("select next from schedules");assert then>back-1 and (then-meant)%2==0,(then,back,meant)
        await d.quiet(4);same(len(r.answers(m)),2);d.done("都正常。");await r.says(m,"都正常。",n=1);l=await d.next(text="看气压");d.begun(l);d.done("还正常。");await r.says(m,"还正常。",n=2)


@case
async def due_twice():
    """The power is cut at the moment when it is time: as soon as the run is written down, and while its card is on the way. There is one run with one card."""
    async with robot("talk=20") as r:
        for name in ("written","shown"):
            p=r.person(name);m,d,l=await p.begin("等一下");d.begun(l);await d.schedule(at=at(3),text="看激光");d.done("好。");await r.says(m,"好。")
            if name=="shown":f=r.feishu.fail(r"im/v1/messages/[^/]+/reply$",code=0,drop="after",delay=1);await until(lambda:not f["times"],10,"its card is on the way")
            else:await until(lambda:r.runs(m),10,"it is written down")
            await r.kill();same(r.rows("select * from schedules"),[]);await r.start();await r.connect();d=await p.desk();l=await d.next(text="看激光");assert "定时" in l["text"],l["text"]
            d.begun(l);d.done("锁着。");await r.says(m,"锁着。",n=1);await d.quiet(3);same((len(r.answers(m)),r.runs(m)),(2,[]))


@case
async def due_away():
    """The model is away for several of its times. One run waits in its card and is done when the model is back."""
    async with robot("talk=20") as r:
        why=["network"];r.mind=lambda *_:{"error":"offline","why":why[0]} if why[0] else "1"
        p=r.person("away");m,d,l=await p.begin("每两秒");d.begun(l);await d.schedule(at=at(2),repeat="FREQ=SECONDLY;INTERVAL=2",text="看气压");d.done("好。");await r.says(m,"好。")
        d.begun(await d.next(text="看气压"));d.done("offline",why="network");await until(lambda:"现在连不上模型服务" in r.card(m,1),10,"its card says why");await asyncio.sleep(6);same((len(r.answers(m)),len(r.runs(m))),(2,1))
        why[0]="";l=await d.next(text="看气压",seconds=30);d.begun(l);await d.schedule("cancel",id=1);d.done("正常。");await r.says(m,"正常。",n=1);await d.quiet(4);same(len(r.answers(m)),2)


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
