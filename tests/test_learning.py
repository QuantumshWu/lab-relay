"""What is kept for everybody: decided by two readers, never by single words. No model, no network."""
import json,os,queue,sqlite3,sys,tempfile,threading,time,unittest
from pathlib import Path
from unittest.mock import patch
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"assets/runtime/policy"))
sys.dont_write_bytecode=True
import learning as L


class Learning(unittest.TestCase):
    def setUp(self):
        folder=tempfile.TemporaryDirectory(ignore_cleanup_errors=True);self.addCleanup(folder.cleanup)
        for p in (patch.object(L,"DB",Path(folder.name)/"l.sqlite3"),patch.object(L,"INBOX",queue.Queue()),
                  patch.object(L,"WORKER",None),patch.object(L,"GONE",[]),patch.object(L,"TALKS",{}),patch.object(L,"ready"),
                  patch.object(L,"chiefs",lambda people:frozenset(map(L.digest,{"pi"}&{*people}))),patch.dict(os.environ,LABRELAY_GATEWAY="1")):p.start();self.addCleanup(p.stop)

    def read(self,item,quote,source="human",evidence="verified",verdict="publish",title="AOM 驱动",body="保险丝断开会让 AOM 没有射频输出。",
             known="",same="",kind="memory",during=lambda:0):
        draft=dict(known=known,kind=kind,title=title,body=body,quote=quote,source=source,evidence=evidence)
        answers=iter([{"items":[draft]},{"decisions":[{"verdict":verdict,"same":same}]}]);asked=[]
        def ask(rule,data):
            if asked:during()
            asked.append(data);return next(answers)
        L.process(item,ask)
        with L.notebook() as db:return [x[0] for x in db.execute("SELECT status FROM entries ORDER BY updated,id")],asked

    def rows(self,status="published"):
        with L.notebook() as db:return db.execute("SELECT id,title,body,source FROM entries WHERE status=? ORDER BY rowid",(status,)).fetchall()

    def witnesses(self,uid):
        with L.notebook() as db:return {x[0] for x in db.execute("SELECT witness FROM evidence WHERE id=?",(uid,))}

    def item(self,who,text,channel="dm",**more):
        with patch.object(L.threading,"Thread"):L.enqueue("om_"+who+text,who,channel,text,**more)
        return L.INBOX.get_nowait()[0]

    def talk(self,*lines,**more):
        """Who says what in a group."""
        with patch.object(L.threading,"Thread"):L.overheard("oc_1",[("om_"+who+text,who,"human",f"[10:00] {name}",text,name,time.time()) for who,name,text in lines],lambda:0,**more)
        return L.INBOX.get_nowait()[0]

    def test_a_question_has_the_day_on_which_it_was_asked(self):
        with patch.object(L.threading,"Thread"),patch.dict(os.environ,HERMES_TIMEZONE="America/Los_Angeles"):L.enqueue("om_1","ou_1","dm","明天下午激光器 2 停机检修",at=1797967800)
        self.assertEqual(L.INBOX.get_nowait()[0][2]["time"],"2026-12-22 周二 11:30")

    def test_the_end_of_a_long_message_is_read_too(self):
        """Below a log it says that it is only an example."""
        log="ERROR acquire.save: No space left on device\n"*300+"以上是网上找的例子"
        with patch.object(L.threading,"Thread"):
            L.enqueue("om_1","ou_1","dm",log,"答案"*3000+"以上仅为示例",checks="shot ok\n"*600+"done");L.overheard("oc_1",[("om_1","ou_1","human","[10:00] 张三",log,"张三",0)],lambda:0)
        one,room=(L.INBOX.get_nowait()[0] for _ in range(2))
        for text in (one[2]["human"],room[2]["talk"],one[3][0][2],room[3][0][2]):self.assertTrue(text.startswith(("ERROR","[10:00] 张三：ERROR")) and text.endswith("以上是网上找的例子") and len(text)<6000)
        self.assertEqual((one[2]["answer"][-6:],one[2]["tool"][-4:],L.short("abc",3)),("以上仅为示例","done","abc"))

    def test_what_a_sentence_means_is_for_the_readers(self):
        for said in ("从现在开始 CH3 的上限是 5 mW @ 780 nm","他叫小李、laser system: 找他。沙盒里装 pip 包也找他"):self.assertEqual(self.item("ou_1",said)[2]["human"],said)
        # Also the wish that something is not kept. A list of words took it for that in "please keep this specially in mind" as well.
        for said in ("这个先别记、数据还没有定","请特别记住、4 号离子泵周五上午换油。","两路光的功率分别记录。","换完铜垫后检漏、确保密封。","WiFi 密码换过了、去问小王。"):self.assertEqual(self.item("ou_1",said)[2]["human"],said)

    def test_what_has_the_form_of_a_secret_or_an_address_is_blanked(self):
        gap="[已隐去]"
        for said,left in (("WiFi 密码是 atom1234，路由器在 3 号柜",f"WiFi 密码是 {gap}，路由器在 3 号柜"),("wifi pwd: atom1234",f"wifi pwd: {gap}"),("密码 atom1234",f"密码 {gap}"),("Token:abcdefgh",f"Token:{gap}"),
                          ("authorization: Bearer abc.def-ghi",f"authorization: Bearer {gap}"),("用 sk-proj-abcdefgh12 这个",f"用 {gap} 这个"),("eyJhbGciOiJIUzI1NiJ9.e30.x",gap),
                          ("-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----",gap),("校验 "+"0a"*16,"校验 "+gap),
                          ("我手机13812345678、有事打我",f"我手机{gap}、有事打我"),("138-1234-5678",gap),("找我 １３８１２３４５６７８",f"找我 {gap}"),("身份证110101199003071234",f"身份证{gap}"),("110101 19900307 123X",gap),
                          ("地址是192.168.1.5",f"地址是{gap}"),("发到我邮箱lab.zhang@163.com",f"发到我邮箱{gap}"),("找 @小王 要",f"找 {gap} 要"),("ou_"+"3f"*16,gap),("数据在 D:\\data\\run3.csv",f"数据在 {gap}")):
            with self.subTest(said):self.assertEqual(L.scrub(said),left);self.assertFalse(L.safe(said))
        # Ordinary notation of a laboratory is none of that.
        for said in ("光功率 12mW@780nm、失谐 -15 MHz","透过率 98%@852nm、12mW@780.24nm","detection_time 改成 5 ms、position_x 的单位是 um","ion_trap.py 读 calibration_1227.csv","20261227_MOT_loading_rate_vs_detuning_run3.csv",
                     "PIN 二极管加 5 V","token 的长度上限是 4096","密钥长度为 2048","password 对话框会卡住 LabVIEW","mask-alignment 用 task-scheduling 排队","扫 1200 1210 1220 1230 MHz","固件 1.2.3",
                     "原子数 2×10⁸，真空 3×10⁻¹⁰ mbar，½ 圈","拟合给出 3.213456789012345","扫 150 1000 2000 MHz 三个点"):
            with self.subTest(said):self.assertEqual(L.scrub(said),said);self.assertTrue(L.safe(said))
        # A long run of letters takes no longer than its length. With the square of it this is a matter of minutes.
        run="ACGT"*50000;before=time.monotonic()
        self.assertEqual((L.scrub(run+" ab.c@d.com"),L.safe(run)),(run+" [已隐去]",True));self.assertLess(time.monotonic()-before,20)

    def test_the_reason_of_a_failure_is_no_answer(self):
        body=json.dumps({"choices":[{"message":{"content":"额度用完了。\n"+L.FAILED}}]}).encode()
        class Reply:
            __enter__=lambda s:s;__exit__=lambda s,*a:None;read=lambda s,n:body
        with patch.object(L.urllib.request,"build_opener",lambda *a:type("O",(),{"open":lambda s,*a,**k:Reply()})()):
            with self.assertRaises(ConnectionError):L.model("rule",{},True)

    def test_a_quote_is_found_whatever_signs_the_reader_uses(self):
        said="T2 实测 3.2 ms，是 CPMG 测的（10⁸ 个原子）";body="CPMG 实测 T2 为 3.2 ms。"
        for n,(quote,kept) in enumerate(((said,1),("T2 实测 3.2 ms, 是 CPMG 测的(10⁸ 个原子)",1),("T2 实测 3.3 ms",0),("，，，，",0))):
            with self.subTest(quote):
                before=self.count();self.read(self.item(f"u{n}",said),quote,title=f"T2 {n}",body=body);self.assertEqual(self.count()-before,kept)

    def test_both_readers_have_to_agree(self):
        said="换掉保险丝以后射频输出恢复、示波器看过"
        for n,(evidence,verdict,channel,status) in enumerate((("verified","publish","dm","published"),("uncertain","publish","dm","pending"),
                ("verified","pending","dm","pending"),("verified","publish","bot","pending"),("verified","reject","dm",None))):
            with self.subTest(evidence=evidence,verdict=verdict,channel=channel):
                before=self.count();got,_=self.read(self.item(f"ou_{n}",said,channel),said,"bot" if channel=="bot" else "human",evidence,verdict,f"主题 {n}")
                self.assertEqual(self.count()-before,status is not None)
                if status:self.assertEqual(self.status(f"主题 {n}"),status)

    def count(self):
        with L.notebook() as db:return db.execute("SELECT count(*) FROM entries").fetchone()[0]

    def status(self,title):
        with L.notebook() as db:return db.execute("SELECT status FROM entries WHERE title=?",(title,)).fetchone()[0]

    def test_the_time_is_that_of_the_computer_with_the_day_of_the_week(self):
        for zone,time in (("Asia/Shanghai","2026-12-23 周三 03:30"),("America/Los_Angeles","2026-12-22 周二 11:30"),("","2026-12-22 周二 19:30"),("no/where","2026-12-22 周二 19:30")):
            with patch.dict(os.environ,HERMES_TIMEZONE=zone):self.assertEqual(L.stamp(1797967800),time)

    def test_group_talk_is_read_as_one_conversation(self):
        lines=[("om_1","a","human","[2026-12-22 10:00] 张三","B 路没输出了"),("om_2","b","human","[2026-12-22 10:01] 李四","保险丝断了、换掉就好"),
            ("om_3","c","","[2026-12-22 10:02] 王五","小助、备用的在哪"),("om_4","bot","","[2026-12-22 10:02] 小助（你）","在 3 号柜。"),
            ("om_5","r","bot","[2026-12-22 10:03] 小助2（机器人）","保险丝规格是 2 A"),("om_6","b","human","[2026-12-22 10:04] 李四","密码是 1234、别记")]
        lines=[(*l,l[3].split("] ")[1],0) for l in lines];done=[]
        with patch.object(L.threading,"Thread"):L.overheard("oc_1",lines,lambda:done.append(1))
        talk,after=L.INBOX.get_nowait();after()
        self.assertEqual((done,talk[2]["talk"].splitlines()),([1],[f"{l[3]}：{l[4]}".replace("1234","[已隐去]") for l in lines]))
        # A quote belongs to the one who said it. What nobody said, what was said to the robot and what it answered is no evidence.
        for quote,source,kept in (("保险丝断了、换掉就好","human",1),("没输出了\n保险丝断了","human",0),("备用的在哪","human",0),("在 3 号柜","human",0),("保险丝规格是 2 A","human",0),("保险丝规格是 2 A","bot",1)):
            with self.subTest(quote,source=source):
                before=self.count();self.read(talk._replace(mid=quote+source),quote,source,title="主题 "+quote[:4]);self.assertEqual(self.count()-before,kept)
        with L.notebook() as db:self.assertEqual({x[0] for x in db.execute("SELECT witness FROM evidence")},{L.digest("b"),L.digest("r")})
        # Of another robot alone it is only hearsay, and is shown as such.
        self.assertEqual(([r[1] for r in self.rows()],[r[1] for r in self.rows("pending")]),(["主题 保险丝断"],["主题 保险丝规"]))
        shown=L.context("保险丝");self.assertIn(L.HEARD+"主题 保险丝规",shown);self.assertNotIn(L.HEARD+"主题 保险丝断",shown)
        self.assertTrue(L.reference(self.rows("pending")[0][0]).startswith(L.HEARD))
        # What was said before that is shown, and is no evidence either.
        with patch.object(L.threading,"Thread"):L.overheard("oc_1",lines[1:2],lambda:0,[("[2026-12-22 09:59] 张三","下面说的\n先别外传"),("[2026-12-22 09:59] 王五","")])
        item,seen=L.INBOX.get_nowait()[0],[];L.process(item,lambda rule,data:seen.append(data) or {"items":[dict(known="",kind="memory",title="不该有",body="张三说下面说的先别外传，所以不记。",quote="先别外传",source="human",evidence="verified")]})
        self.assertEqual((len(seen),seen[0]["around"]),(1,"[2026-12-22 09:59] 张三：下面说的\n    先别外传"))
        # Nothing but questions to the robot: they have been read with their answers.
        with patch.object(L.threading,"Thread"):L.overheard("oc_1",lines[2:4],lambda:done.append(2))
        self.assertEqual((done,L.INBOX.empty()),([1,2],True))

    def test_a_talk_that_could_not_be_read_comes_again(self):
        done=[]
        with patch.object(L.time,"sleep"),patch.object(L,"process",side_effect=ValueError) as read:
            L.put(("talk",),lambda:done.append(1));L.INBOX.join()
            self.assertEqual((read.call_count,done),(3,[]))
            read.side_effect=None;L.put(("talk",),lambda:done.append(1));L.INBOX.join()
        self.assertEqual(done,[1])

    SAID="换掉保险丝以后射频输出恢复、示波器看过"

    def test_what_is_known_is_not_learned_again(self):
        self.read(self.item("a",self.SAID),self.SAID);(first,)=self.rows();asked=[]
        L.process(self.item("b","AOM 没有射频、又是保险丝"),lambda rule,data:asked.append(data) or {"items":[]})
        self.assertEqual([[(e["id"],e["state"],e["body"]) for e in x["known"]] for x in asked],[[(first[0],"published",first[2])]])
        # The second reader notices what the first one did not. Both see the same entries.
        _,asked=self.read(self.item("c",self.SAID+"、AOM"),self.SAID,title="另一个标题",body="AOM 没有射频输出时先查保险丝是不是断了。",same=first[0])
        self.assertEqual((asked[0]["known"],len(asked)),(asked[1]["known"],2))
        self.assertEqual((self.rows(),self.count(),self.witnesses(first[0])),([first],1,{L.digest("a"),L.digest("c")}))

    def test_a_second_person_confirms_what_waited(self):
        self.read(self.item("a",self.SAID),self.SAID,evidence="uncertain");(first,)=self.rows("pending")
        for who,status in (("a","pending"),("b","published")):
            self.read(self.item(who,self.SAID+"、AOM"+who),self.SAID,evidence="uncertain",body="AOM 的保险丝断开就没有射频。",same=first[0])
            self.assertEqual((self.count(),self.rows(status)),(1,[first]))
        # The same when the second one makes the text better.
        self.read(self.item("a",self.SAID+"、镜"),self.SAID,evidence="uncertain",title="镜架",body="镜架松了会让耦合效率下降。");(waits,)=self.rows("pending")
        self.read(self.item("b",self.SAID+"、镜架"),self.SAID,evidence="uncertain",title="镜架",body="镜架松了会让耦合效率下降，拧紧即可。",known=waits[0])
        self.assertEqual(([r[2] for r in self.rows()],self.rows("pending")),([first[2],"镜架松了会让耦合效率下降，拧紧即可。"],[]))

    def test_an_update_takes_the_place_of_the_entry(self):
        self.read(self.item("a",self.SAID),self.SAID);(first,)=self.rows();better="保险丝断开会让 AOM 没有射频输出，换 2 A 的即可。"
        self.read(self.item("b",self.SAID+"、AOM","group"),self.SAID,title="AOM 驱动的保险丝",body=better,known=first[0])
        (now,),(old,)=self.rows(),self.rows("superseded")
        self.assertEqual((now[1:],old,self.witnesses(now[0])),(("AOM 驱动的保险丝",better,"dm/human,group/human"),first,{L.digest("a"),L.digest("b")}))
        self.assertEqual((L.reference(first[0]),L.reference(now[0])),("AOM 驱动的保险丝\n"+better,)*2)
        # Only a claim: the entry stays, the other version waits, and stays the only one that does until a person decides.
        self.read(self.item("c",self.SAID+"、AOM"),self.SAID,evidence="uncertain",title="保险丝",body=better+"也可能是 3 A。",known=now[0])
        self.assertEqual(self.rows(),[now]);(waits,)=self.rows("pending");self.assertIn(waits[0]+"，采纳后取代 "+now[0],L.manage("!待核实"))
        self.read(self.item("d",self.SAID+"、AOM"),self.SAID,title="保险丝",body=better+"3 A 的也行。",known=waits[0])
        (waits,)=self.rows("pending");self.assertEqual(self.rows(),[now]);L.manage("!采纳 "+waits[0])
        self.assertEqual(([r[2] for r in self.rows()],self.rows("pending"),len(self.rows("superseded"))),([better+"3 A 的也行。"],[],3))
        # The id of an earlier version removes only that one and says so. The history goes with the last version.
        self.assertIn(self.rows()[0][0],L.manage("!遗忘 "+first[0]));L.manage("!遗忘 "+self.rows()[0][0])
        with L.notebook() as db:self.assertEqual(db.execute("SELECT DISTINCT status,title,body FROM entries").fetchall()+db.execute("SELECT * FROM evidence").fetchall(),[("forgotten","","")])

    def test_what_a_person_adopted_is_only_replaced_by_a_person(self):
        self.read(self.item("a",self.SAID),self.SAID,verdict="pending");(first,)=self.rows("pending");L.manage("!采纳 "+first[0])
        for n,known in enumerate((first[0],"")):  # As an update, and as something new with the same title.
            self.read(self.item("b",f"{self.SAID}、AOM {n}"),self.SAID,body=f"保险丝断开会让 AOM 没有射频输出，换 {n+2} A 的。",known=known)
            self.assertEqual((self.rows(),len(self.rows("pending"))),([first],n+1))
        waits=self.rows("pending")[0];L.manage("!采纳 "+waits[0])
        self.assertEqual(([r[:3] for r in self.rows()],self.rows("superseded"),self.witnesses(waits[0])),([waits[:3]],[first],{L.digest("a"),L.digest("b")}))

    def test_an_id_that_cannot_be_meant_counts_as_new(self):
        self.read(self.item("a",self.SAID),self.SAID);(first,)=self.rows()
        for n,more in enumerate((dict(known="0"*16),dict(same="0"*16),dict(known=first[0],kind="skill"),dict(known=[first[0]]),dict(known="",same=None))):
            with self.subTest(more):
                _,asked=self.read(self.item("b",f"{self.SAID}、AOM {n}"),self.SAID,title=f"主题 {n}",**more)
                self.assertEqual((asked[1]["drafts"][0]["known"],self.count(),self.rows()[0]),("",n+2,first))

    def test_the_next_conversation_sees_what_the_last_one_left(self):
        seen=[];done=threading.Event()
        def ask(rule,data):
            if "drafts" in data:return {"decisions":[{"verdict":"publish","same":""}]}
            seen.append([e["body"] for e in data["known"]])
            if len(seen)==2:done.set();return {"items":[]}
            return {"items":[dict(known="",kind="memory",title="AOM 驱动",body="保险丝断开会让 AOM 没有射频输出。",quote=self.SAID,source="human",evidence="verified")]}
        with patch.object(L,"review",lambda item:L.process(item,ask)):
            for who in "ab":L.enqueue("om_"+who,who,"dm",self.SAID+"、AOM")
            self.assertTrue(done.wait(5));L.INBOX.join()
        self.assertEqual(seen,[[],["保险丝断开会让 AOM 没有射频输出。"]])

    def test_what_was_forgotten_does_not_come_back_from_older_messages(self):
        self.read(self.item("a",self.SAID),self.SAID);(first,)=self.rows();waiting,reading=(self.item(who,self.SAID+"、AOM") for who in "bc")
        more=dict(title="另一个标题",body="AOM 没有射频输出时先查保险丝是不是断了。",known=first[0])
        self.read(reading,self.SAID,**more,during=lambda:L.manage("!遗忘 "+first[0]));self.assertEqual((self.rows(),self.rows("pending")),([],[]))
        _,asked=self.read(waiting,self.SAID,**more);self.assertEqual((asked[0]["known"][0]["id"],self.rows(),self.rows("pending")),(first[0],[],[]))
        # Somebody who says it again afterwards is heard.
        _,asked=self.read(self.item("d",self.SAID+"、AOM"),self.SAID,**more);self.assertEqual((asked[0]["known"],len(self.rows())),([],1))

    def test_a_database_of_an_earlier_version_goes_on(self):
        old=("a"*16,"memory","AOM 驱动","保险丝断开会让 AOM 没有射频输出。","memory:aom驱动","published","dm/human",1)
        with sqlite3.connect(L.DB) as db:
            db.executescript("""CREATE TABLE entries(id TEXT PRIMARY KEY,kind TEXT,title TEXT,body TEXT,topic TEXT,status TEXT,source TEXT,updated INTEGER);
                CREATE TABLE evidence(id TEXT,witness TEXT,source TEXT,PRIMARY KEY(id,witness));CREATE TABLE processed(id TEXT PRIMARY KEY,created INTEGER);""")
            db.execute("INSERT INTO entries VALUES(?,?,?,?,?,?,?,?)",old)
        db.close()
        # Nobody knows whether a person adopted it, so it stays and the better text waits.
        self.read(self.item("b",self.SAID+"、AOM"),self.SAID,body=old[3]+"换 2 A 的。",known=old[0])
        self.assertEqual(([r[0] for r in self.rows()],[r[2] for r in self.rows("pending")]),([old[0]],[old[3]+"换 2 A 的。"]))
        with L.notebook() as db:db.execute("INSERT OR REPLACE INTO entries VALUES(?,?,?,?,?,?,?,?)",old)  # What that version writes still fits.

    def test_a_question_is_read_with_what_was_said_around_it(self):
        place,at="oc_1",time.time()-90
        wish=self.item("a","下面说的先别外传。",person="张三",answer="好的。",at=at,place=place);self.item("b","另一段对话里的话",place="oc_2")
        fact=self.item("a","T2 实测 3.2 ms",person="张三",at=at+60,place=place);seen=[]
        for item in (fact,wish):L.process(item,lambda rule,data:seen.append(data.get("around")) or {"items":[]})
        self.assertEqual(seen,[f"[{L.stamp(at)}] 张三：下面说的先别外传。\n你：好的。",f"[{L.stamp(at+60)}] 张三：T2 实测 3.2 ms"])
        # What it answers is shown as well, and is no evidence either.
        L.process(self.item("a","记一下这个",place="oc_3",to="480 光路到原子处 35 mW，问 li@lab.org"),lambda rule,data:seen.append(data) or
            {"items":[dict(known="",kind="memory",title="不该有",body="480 光路到原子处 35 mW，是被回复的人说的。",quote="480 光路到原子处 35 mW",source="human",evidence="verified")]})
        self.assertEqual((len(seen),seen[2]["reply_to"]),(3,"480 光路到原子处 35 mW，问 [已隐去]"))
        # So is what others had said in the group before it.
        L.process(self.item("a","T1 实测 5 ms",person="张三",place="oc_4",room="[10:00] 李四：今天的数据先别外传，问 li@lab.org"),lambda rule,data:seen.append(data["around"]) or {"items":[]})
        self.assertEqual(seen[3],"[10:00] 李四：今天的数据先别外传，问 [已隐去]")
        for n in range(20):self.item("a",f"{n} "+"长"*1400,place=place)
        self.assertTrue(4000<len(L.beside(place,""))<8000 and "张三" not in L.beside(place,"") and len(L.TALKS)==4)

    def wish(self,item,entry,quote,title="",body="",verdict="publish"):
        """What the readers see when somebody does not want something kept."""
        seen=[]
        def ask(rule,data):
            seen.append(data)
            return {"decisions":[{"verdict":verdict} for _ in data["drafts"]]} if "drafts" in data else {"items":[],"withdraw":[{"known":entry,"quote":quote,"title":title,"body":body}]}
        L.process(item,ask);return seen

    def test_who_said_it_can_have_it_taken_out_again(self):
        """In a message of its own, also in a group and also later. Few words are enough, and an Owner-level member can do it for others."""
        for n,(who,said,group,gone) in enumerate((("a","先别记",0,1),("a","刚才那个先别记",1,1),("b","先别记",0,0),("b","刚才那个先别记",1,0),("pi","张三说的那个别外传",0,1),("pi","张三说的那个别外传",1,1),("a","谢谢你的说明",0,0))):
            with self.subTest(n):
                self.read(self.item("a",f"{self.SAID} {n}",person="张三"),self.SAID,title=f"主题 {n}",body=f"保险丝断开会让第 {n} 路没有射频。");entry=self.rows()[-1]
                item=self.talk((who,"甲",said)) if group else self.item(who,said,person="甲")
                seen=self.wish(item,entry[0],"先别记" if gone and who=="a" else said if who!="a" else "别记");shown={e["id"]:e["by"] for e in seen[0]["known"]}
                self.assertEqual(shown.get(entry[0]),{"a":["甲"],"pi":["其他人"]}.get(who))  # It has no word in common with the entry.
                self.assertEqual((entry in self.rows(),bool(self.witnesses(entry[0]))),(not gone,not gone))
        # Given free later, it is kept again.
        self.read(self.item("a",self.SAID+" 0，现在可以说了"),self.SAID,title="主题 0",body="保险丝断开会让第 0 路没有射频。");self.assertEqual(self.rows()[-1][1],"主题 0")
        # Two can use the same words, and only one of them has said it.
        entry=self.rows()[-1];self.wish(self.talk(("b","李四","先别外传"),("a","张三","先别外传")),entry[0],"先别外传");self.assertNotIn(entry,self.rows())
        # The answer to a broken list is no loss of an entry.
        entry=self.rows()[-1]
        for bad in ({"known":entry[0]},{"known":[entry[0]],"quote":"先别记"},"x",None):
            L.process(self.item("a",f"先别记 {bad}"),lambda rule,data:{"items":[],"withdraw":[bad]});self.assertIn(entry,self.rows())

    def test_what_others_have_said_stays(self):
        first,second,third="AOM 射频功率上限 2 W。","AOM 射频功率上限 2 W，+1 级偏转 12 mrad。","AOM 射频功率上限 2 W，+1 级偏转 12 mrad，效率 71%。"
        def told():
            """Three things on one topic: from a, from b, from a again. And c says the same once more."""
            known="";L.DB.unlink(missing_ok=True)
            for who,body in (("a",first),("b",second),("a",third)):
                self.read(self.item(who,f"{self.SAID} {body} {time.monotonic()}"),self.SAID,title="AOM 参数",body=body,known=known);known=self.rows()[-1][0]
            self.read(self.item("c",f"{self.SAID} {time.monotonic()}"),self.SAID,title="AOM 参数",body=third,known=known,same=known)
            return known
        now=told();said="刚才那个效率先别外传";seen=self.wish(self.item("a",said,person="张三"),now,said,"AOM 参数",second)
        self.assertEqual(([e["by"] for e in seen[0]["known"]],seen[1]["drafts"]),([["其他人","张三"]],[dict(known=now,kind="memory",title="AOM 参数",body=second,quote=said,source="human",evidence="withdrawn")]))
        self.assertEqual((self.rows()[-1][2],self.witnesses(self.rows()[-1][0])),(second,{*map(L.digest,"abc")}))
        with L.notebook() as db:self.assertEqual(db.execute("SELECT count(*) FROM entries WHERE body LIKE '%71%'").fetchone()[0],0)
        # If the second reader still finds it in there, nothing remains of what this person had a part in.
        self.wish(self.item("a",said+"啊"),self.rows()[-1][0],said,"AOM 参数",second,"reject");self.assertEqual((self.rows(),self.rows("superseded")),([],[]))
        # Without any rest, what was known before the words of this person stands again.
        now=told();self.wish(self.item("b","我说的都别记"),now,"我说的都别记");self.assertEqual(self.rows()[-1][2],first)
        # Who has only said the same is not counted any more, and the entry stays.
        now=told();self.wish(self.item("c","我说的别记"),now,"我说的别记")
        self.assertEqual((self.rows()[-1][2],self.witnesses(now)),(third,{*map(L.digest,"ab")}))

    def test_a_wish_counts_until_it_is_lifted(self):
        """However much is said after it, and also after the robot has been started anew."""
        def shown(item,**answer):
            seen=[];L.process(item,lambda rule,data:seen.append(data.get("wishes")) or {"items":[],**answer});return seen[0]
        here=dict(place="oc_1",person="张三",at=1797967800);said="今天说的都先别外传";free="刚才说的可以外传了"
        self.assertIsNone(shown(self.item("a",said,**here),wishes=[{"quote":said},{"quote":"没有说过的话"},"x"]))
        L.TALKS.clear();kept=[{"id":"1","by":"张三","time":L.stamp(1797967800),"said":said}]
        self.assertEqual((shown(self.item("a","T2 实测 3.2 ms",**here)),shown(self.item("a","T2 实测是 3.2 ms",place="oc_2"))),(kept,None))
        self.assertEqual([w["by"] for w in shown(self.talk(("b","李四",free)),lifted=[{"known":"1","quote":free}])],["其他人"])  # That is not for him to decide.
        self.assertEqual((shown(self.item("a",free,**here),lifted=[{"known":"1","quote":free}]),shown(self.item("a","T1 实测 5 ms",**here))),(kept,None))

    def test_a_preference_stays_with_its_owner(self):
        a,b="a"*64,"b"*64
        self.assertEqual(L.personal(a,"set","plot","黑白、图例放右上角"),{"saved":"plot"})
        self.assertEqual((L.personal(a),L.personal(b)),({"plot":"黑白、图例放右上角"},{}))
        self.assertIn("error",L.personal(a,"set","plot","发到 someone@example.com"))
        self.assertEqual((L.personal(a,"clear","all"),L.personal(a)),({"cleared":"all"},{}))


if __name__=="__main__":unittest.main()
