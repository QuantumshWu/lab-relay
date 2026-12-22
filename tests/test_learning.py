"""What is kept for everybody: decided by two readers, never by single words. No model, no network."""
import json,os,queue,sys,tempfile,threading,time,unittest
from pathlib import Path
from unittest.mock import patch
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"assets/runtime/policy"))
sys.dont_write_bytecode=True
import learning as L


class Learning(unittest.TestCase):
    def setUp(self):
        folder=tempfile.TemporaryDirectory(ignore_cleanup_errors=True);self.addCleanup(folder.cleanup)
        for p in (patch.object(L,"DB",Path(folder.name)/"l.sqlite3"),patch.object(L,"INBOX",queue.Queue()),
                  patch.object(L,"WORKER",None),patch.dict(os.environ,LABRELAY_GATEWAY="1")):p.start();self.addCleanup(p.stop)

    def read(self,item,quote,source="human",evidence="verified",verdict="publish",title="AOM 驱动"):
        draft=dict(kind="memory",title=title,body="保险丝断开会让 AOM 没有射频输出。",quote=quote,source=source,evidence=evidence)
        answers=iter([{"items":[draft]},{"decisions":[verdict]}]);asked=[]
        L.process(item,lambda rule,data:asked.append(data) or next(answers))
        with L.notebook() as db:return [x[0] for x in db.execute("SELECT status FROM entries ORDER BY updated,id")],asked

    def item(self,who,text,channel="dm",chat=""):
        with patch.object(L.threading,"Thread"):L.enqueue("om_"+who+text,who,channel,text,chat=chat)
        return L.INBOX.get_nowait()[1]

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

    def test_group_talk_is_read_as_one_conversation(self):
        read=[];done=threading.Event()
        with patch.object(L,"TALK_SECONDS",.4),patch.object(L,"review",lambda item:read.append(item) or (len(read)==2 and done.set())):
            for who,text,chat in (("a","B 路没输出了","oc_1"),("b","保险丝断了、换掉就好","oc_1"),("a","晚上开会","oc_2"),("c","好","oc_1")):
                L.enqueue("om_"+text,who,"group",text,chat=chat)
            self.assertTrue(done.wait(5))
        self.assertEqual(sorted(x[2]["human"] for x in read),["B 路没输出了\n保险丝断了、换掉就好\n好","晚上开会"])
        talk=max(read,key=lambda x:len(x[3]))
        # A quote belongs to the one who said it, and one that nobody said is not kept.
        for quote,kept in (("保险丝断了、换掉就好",1),("没输出了\n保险丝断了",0)):
            with self.subTest(quote):
                before=self.count();self.read((quote,*talk[1:]),quote,title="主题 "+quote[:2]);self.assertEqual(self.count()-before,kept)
        with L.notebook() as db:self.assertEqual(db.execute("SELECT witness FROM evidence").fetchall(),[(L.digest("b"),)])

    def test_what_somebody_keeps_private_is_not_read(self):
        with patch.object(L.threading,"Thread"):
            for text in ("T2 = 3.2 ms，未发表，别记","!run ls","谢谢"):L.enqueue("om_1","ou_1","dm",text)
        self.assertTrue(L.INBOX.empty())

    def test_a_preference_stays_with_its_owner(self):
        a,b="a"*64,"b"*64
        self.assertEqual(L.personal(a,"set","plot","黑白、图例放右上角"),{"saved":"plot"})
        self.assertEqual((L.personal(a),L.personal(b)),({"plot":"黑白、图例放右上角"},{}))
        self.assertIn("error",L.personal(a,"set","plot","发到 someone@example.com"))
        self.assertEqual((L.personal(a,"clear","all"),L.personal(a)),({"cleared":"all"},{}))


if __name__=="__main__":unittest.main()
