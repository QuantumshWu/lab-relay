"""What the twin knows for everybody (knowledge.py): a folder with a file for each thing and a list of them. What is worth keeping is said by the case in the place of the model, so nothing here shows how well one judges."""
import re,sqlite3
from rig import *
import knowledge


def shelf(r):return {f.name:f.read_text("utf8") for f in (r.folder/"knowledge").iterdir()}
def thing(title,text,file=""):return dict(title=title,text=text,file=file)


@case
async def heard():
    """What a decision in a group remembers is there at once, as a file and a line in the list, which the next decision sees. With the name of an entry in that list it goes behind the entry, with any other name it is a new one. Of a list that is too long the newest lines are seen."""
    async with robot("room.EVERY=.4","room.QUIET=.2") as r:
        a,b=r.group("talks","ou_anna","ou_ben");keeps,known=[],[]
        def mind(system,text,*_):
            q=json.loads(text);known.append(q["known"]);said,keeps[:]=keeps[:],[]
            return "好的：\n"+json.dumps({"answer":[l["n"] for l in q["talk"] if l.get("new") and "机器人" in l["text"]],"join":[],"remember":["only words",*said]},ensure_ascii=False)
        async def hears(text,*things):
            """Something is said, and the model keeps this of it. All that is there afterwards."""
            n=(done:=lambda:r.log().count("things kept"))();keeps[:]=things;b.say(text);await until(lambda:done()>n,8,"a decision");return shelf(r)
        r.mind=mind;same(await hears("三点开会"),{});same(known[-1]["experience"],"");assert "双程 AOM" in known[-1]["taught"]
        now=await hears("我们的 MOT 梯度是 10 G/cm",thing("MOT 的\n梯度","三维 MOT 用 10 G/cm。"),thing("没有写什么",""));line,(name,first)=now.pop("MEMORY.md"),*now.items();same(line,f"- [MOT 的 梯度]({name})");assert first.startswith("# MOT 的 梯度\n\n三维 MOT 用 10 G/cm。\n"),first
        now=await hears("梯度改成 12 了",thing("MOT 的梯度改了","从今天起用 12 G/cm。",name));same((known[-1]["experience"],{*now}),(line,{"MEMORY.md",name}));assert now[name].startswith(first) and "从今天起用 12 G/cm。" in now[name][len(first):],now[name]
        now=await hears("真空 3e-11，21 度",thing("真空","真空计读 3e-11 mbar。","20260101-00000000.md"),thing("温度","21.3 °C。","../people/x/MEMORY.md"));new={*now}-{"MEMORY.md",name}
        same((len(new),[sum(f"[{t}]({n})" in now["MEMORY.md"] and s in now[n] for n in new) for t,s in (("真空","3e-11"),("温度","21.3 °C"))]),(2,[1,1]));assert "20260101-00000000.md" not in new and all(re.fullmatch(r"- \[.+\]\(\S+\.md\)",l) for l in now["MEMORY.md"].split("\n")),now
        keeps[:]=[thing("安娜问过梯度","给的是 12 G/cm。")];m=a.say("机器人，梯度是多少？");d=await a.desk();await d.says("12 G/cm。");await r.says(m,"12 G/cm。");assert "安娜问过梯度" in shelf(r)["MEMORY.md"]
        (r.folder/"knowledge/MEMORY.md").write_bytes("\n".join(f"- [第 {n} 条](x{n}.md)" for n in range(2000)).encode());await hears("还有一件",thing("最新的","一件事。"));await hears("没有了");seen=known[-1]["experience"];assert "\n- [最新的](" in seen and "第 1999 条" in seen and "第 0 条" not in seen,seen[-200:]


@case
async def carried():
    """What a version before 2.0 has kept is carried over once: the entries, with a mark at those that nobody has confirmed, and what people liked into their own memory. What is deleted afterwards does not come back."""
    r=Rig();one,two=(r.folder/"people"/actor(r.person(n).who)/"MEMORY.md" for n in ("one","two"));two.parent.mkdir(parents=True);two.write_bytes("- [讲话](talk.md)".encode())  # The brain has kept something there already.
    with contextlib.closing(sqlite3.connect(r.folder/"labtwin-learning.sqlite3")) as db,db:
        db.executescript("""CREATE TABLE entries(id TEXT PRIMARY KEY,kind TEXT,title TEXT,body TEXT,topic TEXT,status TEXT,source TEXT,updated INTEGER);
            CREATE TABLE preferences(actor TEXT NOT NULL,kind TEXT NOT NULL,value TEXT NOT NULL, PRIMARY KEY(actor,kind));""")
        db.executemany("insert into entries values(?,'memory',?,?,'',?,'human',?)",(("aa","MOT 的梯度","三维 MOT 用 10 G/cm。","published",1760000000),("bb","真空","烘烤后 3e-11 mbar。","pending",1750000000),("cc","旧的梯度","9 G/cm。","superseded",1),("dd","","","forgotten",2)))
        db.executemany("insert into preferences values(?,?,?)",((one.parent.name,"plot","用蓝色"),(one.parent.name,"reply","先说结论"),(two.parent.name,"report","用 A4")))
    await r.up(program=False)
    try:
        same(shelf(r),{"MEMORY.md":"- [真空](bb.md)（听说，未核实）\n- [MOT 的梯度](aa.md)","aa.md":"# MOT 的梯度\n\n三维 MOT 用 10 G/cm。\n\n（2025-10-09 周四 16:53）\n","bb.md":"# 真空\n\n（听说，未核实）烘烤后 3e-11 mbar。\n\n（2025-06-15 周日 23:06）\n"})
        same([f.read_text("utf8") for f in (one,two)],["- 绘图偏好：用蓝色\n- 答复偏好：先说结论","- [讲话](talk.md)\n- 排版偏好：用 A4"])
        (r.folder/"knowledge/aa.md").unlink();(r.folder/"knowledge/MEMORY.md").write_bytes("- [真空](bb.md)".encode());one.unlink();left=shelf(r),two.read_bytes();await r.kill();await r.start();same((shelf(r),two.read_bytes(),one.exists()),(*left,False));await r.kill()
        with contextlib.closing(sqlite3.connect(r.folder/"labtwin-learning.sqlite3")) as db:db.executescript("DROP TABLE preferences;PRAGMA user_version=0")  # As 1.5 has left it.
        await r.start();now=shelf(r);assert "aa.md" in now;await r.kill();await r.start();same(shelf(r),now)
    finally:await r.down()


@case
async def unusable():
    """That database is not there, or is damaged: the robot goes on without it, and the file stays as it is (test_breaks.py has the whole robot)."""
    for data in (None,b"",b"text",b"SQLite format 3\0"+os.urandom(9000)):
        file=knowledge.BEFORE=Path(tempfile.mkdtemp())/"before.sqlite3"
        if data is not None:file.write_bytes(data)
        await knowledge.carry_over();same(file.read_bytes() if file.exists() else None,data)


main()
