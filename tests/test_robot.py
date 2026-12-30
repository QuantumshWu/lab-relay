"""The robot's service as a whole (rig.py says what is made up): every message has one card and in it one answer, whatever its author does meanwhile."""
import re
from rig import *


@case
async def one(r):
    """A message goes in, a card says what is being done, and the answer stands in the same card."""
    p=r.person("one");m=p.say("你好");d=await p.desk();l=await d.next(text="你好");same((d.scope,d.actor,l["see"]),(p.scope,actor("ou_one"),[]))
    for word in ("one","ou_one","oc_one","冷原子组","v3-12"):assert word in d.about,d.about
    assert "是这台机器人的所有者" not in d.about,d.about
    await r.shows(m,"正在思考");await until(lambda:r.marks(m)==["Typing"],3,"the reaction");d.begun(l)
    d.step("Bash","看一下");await r.shows(m,"正在运行命令（看一下）");d.up(on="step",id="a",over=True);d.text("你好，");await r.shows(m,"你好，");d.done("你好，one。")
    await r.says(m,"你好，one。");await until(lambda:not r.marks(m),3,"the reaction goes");same(len(r.answers(m)),1)
    same(json.loads((r.folder/".labrelay-link.json").read_text("utf8"))["state"],"connected")  # For the window of LabTwin.


@case
async def three(r):
    """Several messages in quick succession: the first one gets the answer to all, unless a new turn has begun."""
    p=r.person("three");m,d,l=await p.begin("第一条");a=p.say("第二条");k=await d.next(text="第二条");b=p.say("第三条");j=await d.next(text="第三条")
    d.begun(l);await r.shows(a,"做完就看");d.read(k,j);await r.shows(b,"已看到");d.done("三条一起回答。")
    await r.says(m,"三条一起回答。");await r.says(a,"上面的回答");await r.says(b,"上面的回答")
    m=p.say("第四条");l=await d.next();d.begun(l);a=p.say("第五条");k=await d.next();d.done("四。");await r.says(m,"四。");assert not r.finished(a)
    await d.says("五。",k);await r.says(a,"五。");same(d.id in r.desks and len(r.answers(a)),1)


@case
async def question(r):
    """A question in between gets its own answer, while the work goes on. Something said in between ends nothing."""
    p=r.person("question");m,d,l=await p.begin("做一个长任务");d.begun(l);d.text("开始了");await r.shows(m,"开始了")
    q=p.say("现在到哪一步了？");k=await d.next();d.read(k);same(await d.reply(to=k["n"][0],text="第三步，一共五步。"),"已发出。");await r.says(q,"第三步，一共五步。");assert not r.finished(m)
    same(await d.reply(text="先说一句：看起来不错。"),"已发出。");await until(lambda:any("先说一句" in r.words(x) for x in r.answers(m)),5)
    d.done("五步都做完了。");await r.says(m,"五步都做完了。");assert "第三步" in r.card(q) and "没有这个编号" in await d.reply(to=9999,text="x")
    same(await d.reply(to=k["n"][0],text="补充一句。"),"已发出。");await until(lambda:len(r.answers(q))==2,5,"a later word to an old question")


@case
async def stop(r):
    """/stop ends the work at once, and what waits is not begun. The next message is answered. At rest it is a word like any other. A desk that does not listen is closed."""
    p=r.person("stop");m,d,l=await p.begin("长任务");d.begun(l);d.step("mcp__zlc__start_scan");await r.shows(m,"正在用 zlc");s=p.say("/stop");await d.next("stop",seconds=1)
    d.done("",stopped=True);await r.says(m,"已停止");await r.says(s,"仪器正在做的扫描");assert "仪器" not in r.card(m)  # What was begun in another program goes on there.
    m=p.say("继续");await d.says("好的。");await r.says(m,"好的。");s=p.say("/stop");await d.says("现在没有在做的事。",await d.next(text="stop"));await r.says(s,"现在没有在做的事")
    m=p.say("又一个");d.begun(await d.next());s=p.say("/stop");await d.next("stop");await r.says(m,"已停止",15);await r.says(s,"已停止");assert d.id in r.closed and "仪器" not in r.card(s)
    m,d,l=await p.begin("还在吗");await d.says("在。",l);await r.says(m,"在。")


@case
async def files_in(r):
    """A file goes into the folder and along with the words that follow it. Pictures are seen at once, one that is too large in a smaller form."""
    from PIL import Image
    def png(size,kind="PNG"):Image.new("RGB",size,"red").save(b:=io.BytesIO(),kind);return b.getvalue()
    p=r.person("in");data=b"x,y\n1,2\n";x=p.file("数据 1.csv",data);await asyncio.sleep(.4);m,d,l=await p.begin("画出来");assert "inbox/数据_1.csv" in l["text"] and len(l["n"])==1,l
    same((p.folder/"inbox/数据_1.csv").read_bytes(),data);await d.says("画好了。",l);await r.says(m,"画好了。");await until(lambda:not r.marks(x)+r.marks(m),5,"no reaction is left");same(r.answers(x),[])
    m=p.file("",png((300,200)),picture=True);l=await d.next(text="只发了附件");same((len(l["see"]),(p.folder/l["see"][0]).read_bytes()),(1,png((300,200))));await d.says("一张图。",l);await r.says(m,"一张图。")
    m=p.say(kind="post",content={"title":"","content":[[{"tag":"text","text":"看这张"},{"tag":"img","image_key":r.feishu.put("",png((9000,700),"JPEG"),True)}]]})
    l=await d.next(text="看这张");assert ".view." in l["see"][0] and max(Image.open(p.folder/l["see"][0]).size)<=6000,l;await d.says("红色。",l);await r.says(m,"红色。")
    m=p.say("这个文件讲什么",parent=x);l=await d.next(text="<quoted");assert "数据_1.csv" in l["text"];await d.says("两列数。",l);await r.says(m,"两列数。");same(sum("csv" in f.name for f in (p.folder/"inbox").iterdir()),1)


@case
async def files_out(r):
    """Pictures stand in the answer, where it shows them or below it. Files follow. Only what lies in the folder goes out, and what cannot is named."""
    from PIL import Image
    p=r.person("out");m,d,l=await p.begin("给我图和数据");Image.new("RGB",(300,200),"red").save(b:=io.BytesIO(),"PNG")
    for name,data in (("out/plot.png",b.getvalue()),("out/second.png",b.getvalue()),("data.csv",b"1,2\n"),("empty.txt",b"")):p.write(name,data)
    d.begun(l);await r.shows(m,"正在思考");assert "一起发出" in await d.reply(files=["data.csv","out/second.png"])
    for name,why in (("nothing.csv","没有这个文件"),("empty.txt","空的"),("../../../etc/passwd","无效")):assert why in (said:=await d.reply(files=[name])),said
    same(await d.reply(files=["/workspace/data.csv"],text="数据先给你。"),"已发出。");await until(lambda:r.answers(m,"file"),5,"the file comes at once")
    d.done("图在这里：\n\n![频谱](out/plot.png)\n\n完。");await r.says(m,"图在这里");await until(lambda:len(r.answers(m,"file"))==2,5,"the file with the answer")
    same([r.feishu.files[json.loads(x["body"]["content"])["file_key"]][:2] for x in r.answers(m,"file")],[("data.csv",b"1,2\n")]*2)
    card=next(x["body"]["content"] for x in r.answers(m,"interactive") if "图在这里" in r.words(x));assert card.count('"img_key"')==2 and card.index("图在这里")<card.index("img_key")<card.index("完。"),card
    m=p.say("再来");await d.says("看 ![没有](nix.png) 这里");await r.says(m,"这里");assert "nix.png" in r.card(m)
    # What comes later of the same message stands in the same card, with its pictures. Files follow, and a report can be sent on its own.
    m=p.say("慢慢画");d.begun(await d.next(text="慢慢画"));d.done("在画，先看 ![频谱](out/plot.png)",open=["t"]);await r.shows(m,"后台还在做");d.begun(task="t");same(await d.reply(text="快好了。"),"已发出。");assert "一起发出" in await d.reply(files=["out/second.png","data.csv"])
    d.done("画好了。");await r.says(m,"画好了。");await until(lambda:r.answers(m,"file"),5,"the file");same([r.words(x) for x in r.answers(m,"interactive")][1:],["快好了。"]);card=json.dumps(json.loads(r.answers(m)[0]["body"]["content"])["body"],ensure_ascii=False);assert card.count('"img_key"')==2 and card.index("在画")<card.index("img_key")<card.index("画好了")<card.rindex("img_key") and "后台" not in card,card


PART="""## 第 %d 节

效率由 $$\\eta=\\sin^2(\\frac{\\pi}{2}\\sqrt{P/P_s})$$ 给出。

| 频率 (MHz) | 效率 |
|---|---:|
| 80 | 0.72 |

```python
print("你好 $x$")
```
"""

@case
async def long(r):
    """Formulas are pictures, tables are tables. An answer that needs more cards also comes as a PDF, and what no card can hold as a file."""
    p=r.person("long");m,d,l=await p.begin("讲讲双程 AOM");await d.says(PART%1,l);await r.says(m,"第 1 节");card=r.answers(m)[0]["body"]["content"];assert card.count('"img_key"')==1 and '"tag": "table"' in card and '$x$' in card,card
    m=p.say("详细讲");await d.says("\n".join(PART%i for i in range(1,8)));await r.says(m,"第 1 节",20);await until(lambda:r.answers(m,"file"),20,"the PDF")
    name,data,_=r.feishu.files[json.loads(r.answers(m,"file")[0]["body"]["content"])["file_key"]];assert name=="完整回答.pdf" and data[:4]==b"%PDF" and len(r.answers(m,"interactive"))==2
    m=p.say("全部");await d.says("\n\n".join(f"## 第 {i} 段\n\n"+"很长的文字，"*300 for i in range(60)));await r.says(m,"第 0 段",20);await until(lambda:r.answers(m,"file"),20,"the file");assert "回答太长" in r.words(r.answers(m,"interactive")[-1])
    # A card that is full stays as it is, and what comes later stands in the next one.
    m=p.say("还有");much="\n\n".join(f"第 {i} 句。"*200 for i in range(6));d.begun(await d.next(text="还有"));d.done(much,open=["t"]);await r.shows(m,"第 5 句");assert r.open_all_along(m),"a long answer after which something goes on has stood there as a finished card";d.begun(task="t");d.done("最后一句。"*800);await until(lambda:len(r.answers(m,"interactive"))==2,10,"another card");await r.says(m,"最后一句",n=1);assert "第 0 句" in r.card(m) and "第 5 句" in r.card(m) and r.finished(m)


@case
async def two(r):
    """Everybody has a conversation, a folder and a desk of their own. The owner is known to the brain."""
    p,q=r.person("two"),Chat(r,"ou_anna","oc_anna");a,b=p.say("问题一"),q.say("问题二");d,e=await p.desk(),await q.desk();l,k=await d.next(text="问题一"),await e.next(text="问题二")
    assert d.actor!=e.actor and "是这台机器人的所有者" in e.about and "是这台机器人的所有者" not in d.about;await e.says("答二",k);await d.says("答一",l);await r.says(a,"答一");await r.says(b,"答二")


@case
async def typed(r):
    """The commands are carried out at once, also while the brain works, and it is not asked about them."""
    p=r.person("typed");assert "/stop" in await p.typed("/help") and "ou_typed" in await p.typed("/whoami")
    m,d,l=await p.begin("长任务");d.begun(l);assert "oc_typed" in await p.typed("/WhoAmI");d.done("好了。");await r.says(m,"好了。");m=p.say("/new");await d.next("new");await r.says(m,"新的对话")


@case
async def words(r):
    """Whatever else looks like a command goes to the brain like any other word, also those of the versions before."""
    p=r.person("words");m,d,l=await p.begin("!run ls");assert "\n!run ls\n</message>" in l["text"] and l["n"],l;await d.says("a.csv",l);await r.says(m,"a.csv")
    for text in ("!共享记忆","/new 看看这个"):m=p.say(text);await d.says("好。",await d.next(text=text));await r.says(m,"好。")


@case
async def shared(r):
    """A file gets a code, and whoever is told it can fetch the file into a conversation of their own."""
    p,q=r.person("shares"),r.person("fetches");(m,d,l),(n,e,k)=await p.begin(),await q.begin();d.begun(l);e.begun(k);p.write("out/a.csv",b"1,2\n")
    code,name=re.search("取件码：([0-9a-f]{32})\n文件名：(.+)\n",(await d.call("share",file="out/a.csv"))["text"]).groups();same(name,"a.csv")
    assert "/workspace：a.csv" in (await e.call("share",file=name,token=code))["text"];same((q.folder/name).read_bytes(),b"1,2\n");assert "没有" in await e.call("share",file="b.csv",token="0"*32)
    d.done("取件码是……");e.done("取到了。");await r.says(m,"取件码");await r.says(n,"取到了")


@case
async def refused(r):
    """A desk that cannot be opened, ends in the middle, or has a brain that does not start: the card says why, and the work goes on."""
    p=r.person("refused");r.refuse[p.scope]="电脑的磁盘满了";m=p.say("你好");await r.shows(m,"磁盘满了");r.refuse.clear()
    q=p.say("现在呢");d=await p.desk(5);l,k=await d.next(),await d.next();await d.says("你好。",l,k);await r.says(m,"你好。");await r.says(q,"上面")
    m=p.say("继续");d.begun(await d.next());d.gone("no memory left");d=await p.desk();await d.next(text="刚才中断过")
    d.up(on="failed",why="program",text="机器人的助手没有启动：x");await r.shows(m,"没有启动");assert await until(lambda:d.id in r.closed,3);q=p.say("还在？");d=await p.desk(5);l,k=await d.next(),await d.next();await d.says("好。",l,k);await r.says(m,"好。")


@case
async def calls(r):
    """What the brain wants to do in Feishu, the robot allows or refuses (test_rights.py has all of that)."""
    p=r.person("calls");m,d,l=await p.begin();d.begun(l);said=await d.call("feishu",argv=["calendar","+agenda"],stdin=None);same((said["argv"],said["app"],said["token"] in r.feishu.tokens),(["calendar","+agenda"],"cli_madeup",True))
    assert "不能用" in await d.call("feishu",argv=["im","+chat-messages-list","--chat-id","oc_ben4711ben4711"],stdin=None);d.done("ok");await r.says(m,"ok")


@case
async def taken_away(r):
    """The owner takes the right to talk away in the middle of the work."""
    p=r.person("away");m,d,l=await p.begin("长任务");d.begun(l);r.allow(blocked=[p.who]);await d.next("stop");d.done("",stopped=True);await r.says(m,"已停止")
    m=p.say("还在？");await d.quiet(1);same(r.answers(m)+r.marks(m),[])


@case
async def lost(r):
    """Feishu refuses a card, loses answers on their way, or the message is gone: the answer goes out all the same, and only once."""
    f=r.feishu;p=r.person("lost");m,d,l=await p.begin();await until(lambda:r.answers(m),5);f.take_back(m);d.begun(l);d.done("trotzdem fertig");await r.says(m,"trotzdem fertig");same(len(r.answers(m)),1)
    m=p.say("eins");f.take_back(m);await d.says("eins fertig");loose=lambda:[r.words(x) for x in f.messages.values() if x["chat_id"]==p.chat and x["sender"]["id"]==f.app and not x.get("parent_id")];await until(loose,5,"an answer that stands below nothing");same((loose(),r.answers(m)),(["eins fertig"],[]))
    m=p.say("zwei");l=await d.next();card=(await until(lambda:r.answers(m),5))[0]["message_id"];f.fail(card,3,method="PATCH",code=230099,text="bad card");await d.says("**fett** und | Tabelle |",l);await until(lambda:any("fett" in r.words(x) for x in r.answers(m)),10,"in another form")
    m=p.say("drei");l=await d.next();card=(await until(lambda:r.answers(m),5))[0]["message_id"];f.fail(card,2,method="PATCH",drop="after");await d.says("drei fertig",l);await r.says(m,"drei fertig",20);same(len(r.answers(m)),1)
    f.fail("/reply",0);m=p.say("vier");f.fail(m+"/reply",2,drop="after");await d.says("vier fertig");await r.says(m,"vier fertig",20);same(len(r.answers(m)),1)


@case
async def kinds(r):
    """A forwarded record is read with its file, a place in words. What is written to them just afterwards goes along, also as the answer
    that Feishu makes of it. A sticker is a message like any other."""
    f=r.feishu;p=r.person("kinds");key=f.put("Messung.csv",b"1\n");x=[f.message("ou_ben","oc_ben","text",json.dumps({"text":"im Archiv"}))["message_id"],f.message("ou_ben","oc_ben","file",json.dumps({"file_key":key,"file_name":"Messung.csv"}))["message_id"]]
    m=f.send_on(p.who,p.chat,*x);d=await p.desk();l=await d.next(text="Ben：im Archiv");assert "inbox/Messung.csv" in l["text"],l["text"];await d.says("gelesen",l);await r.says(m,"gelesen")
    for note in (False,True):
        y=f.send_on(p.who,p.chat,x[0]);await asyncio.sleep(.4);m=p.say("Wo war das?",parent=y if note else "");l=await d.next(text="Wo war das?")
        same((l["text"].count("Ben：im Archiv"),len(l["n"]),"<quoted" in l["text"],"没有写文字" in l["text"]),(1,1,note,False));await d.says("dort",l);await r.says(m,"dort");same(r.answers(y),[])
    m=p.say(kind="sticker",content={"file_key":"s"});await d.says("Gruß",await d.next(text="[表情]\\n</message>"));await r.says(m,"Gruß");m=p.say(kind="location",content={"name":"Labor","longitude":"8.6","latitude":"49.4"});await d.says("da",await d.next(text="Labor"));await r.says(m,"da")


main(lambda:robot("talk.MOST=50"))
