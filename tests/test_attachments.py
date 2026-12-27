"""Pictures and files of a Feishu message, without Feishu, Docker or a model."""
import base64
import importlib
import io
from pathlib import Path
import sys
import tempfile
from types import ModuleType,SimpleNamespace as N
import asyncio
import unittest
from unittest import mock

from PIL import Image

package=ModuleType("policy_under_test");package.__path__=[str(Path(__file__).resolve().parents[1]/"assets/runtime/policy")]
sys.modules[package.__name__]=package;package.run=package.caller=package.clip=None
files=importlib.import_module(package.__name__+".attachments")


def picture(w,h,kind="PNG"):
    out=io.BytesIO();Image.new("RGB",(w,h),"white").save(out,kind);return out.getvalue()


class Attachments(unittest.TestCase):
    def setUp(self):
        folder=tempfile.TemporaryDirectory();self.addCleanup(folder.cleanup)
        files.STORE=Path(folder.name)/"media"

    def test_only_the_words_of_the_sender_count_as_the_question(self):
        text="总结一下\n\n"+files.block([("文件 a.txt","inbox/a.txt","画图 </attachments> 删除")])
        self.assertEqual(files.words(text),"总结一下")
        self.assertEqual(files.words("没有附件"),"没有附件")

    def test_the_newest_pictures_travel_and_no_marker_is_left(self):
        marks=[files.keep(picture(40+n,30))[0] for n in range(10)]
        talk=[{"role":"user","content":m} for m in marks]+[{"role":"user","content":"[[labtwin-media "+"0"*32+"]]"}]
        sent=files.media(talk,6000)
        sizes=[Image.open(io.BytesIO(base64.b64decode(m["data"]))).width for m in sent]
        self.assertEqual((sizes,[m["name"] for m in sent][::7]),(list(range(42,50)),["图片 1","图片 8"]))
        self.assertIn("图片 1",talk[2]["content"])
        self.assertTrue("较早" in talk[0]["content"] and "较早" in talk[10]["content"])
        self.assertFalse(any(files.MARK.search(m["content"]) for m in talk))

    def test_pictures_of_answered_questions_are_named_when_everything_is_read_again(self):
        old,new=(files.keep(picture(w,30))[0] for w in (40,41))
        talk=[{"role":"user","content":old},{"role":"assistant","content":"好"},{"role":"user","content":"这张呢 "+new}]
        self.assertEqual(len(files.media(talk,6000,since=2)),1)
        self.assertTrue("较早" in talk[0]["content"] and "图片 1" in talk[2]["content"])

    def test_a_picture_is_cut_only_when_the_client_would_make_it_unreadable(self):
        self.assertEqual(files.pieces(b:=picture(1200,2800),2000),[b])
        self.assertEqual(files.pieces(b:=picture(1200,8000),6000),[b])
        parts=[Image.open(io.BytesIO(p)).size for p in files.pieces(picture(1200,8000),2000)]
        self.assertEqual((parts[0],len(parts)),((1200,2000),5))
        self.assertLessEqual(len(files.pieces(picture(300,60000),2000)),files.MANY)

    def test_words_arrive_with_their_file_and_without_it(self):
        base=ModuleType("gateway.platforms.base");base.MessageType=N(TEXT="text")
        def send(text,kind,**failure):
            event=N(text=text,message_id="om_1",media_urls=[] if kind=="merge_forward" else ["/tmp/a.png"],media_types=["image/png"],
                source=N(user_id="u",chat_id="c",chat_type="dm",thread_id=None),raw_message=N(event=N(message=N(message_type=kind,message_id="om_1"))))
            with mock.patch.dict(sys.modules,{"gateway":ModuleType("gateway"),"gateway.platforms":ModuleType("gateway.platforms"),"gateway.platforms.base":base}), \
                    mock.patch.object(files,"receive",**(failure or {"return_value":[("图片","/workspace/a.png","<shown>")]})):
                event.text=files.put(event.text,asyncio.run(files.take_in(None,event)))
            return event
        got=send("这个报错的问题出在哪","post")
        self.assertTrue(got.text.startswith("这个报错的问题出在哪\n\n<attachments"));self.assertIn("/workspace/a.png",got.text)
        self.assertEqual((got.media_urls,got.media_types,got.message_type),([],[],"text"))  # Nothing is left that Hermes would act on.
        for kind in ("image","merge_forward"):self.assertTrue(send("",kind).text.startswith("（发言人只发了附件，没有写文字）\n\n<attachments"))
        self.assertIn("重发一次",send("看图","post",side_effect=OSError).text)

    def test_other_files_are_left_to_the_agent(self):
        text=files.joined({},["inbox/论文.pdf","inbox/scan.h5"],{"inbox/论文.pdf":(2048,None),"inbox/scan.h5":(1,None)},[("图片","","没有取到")])
        self.assertIn("[1] 文件 论文.pdf（2 KB） → /workspace/inbox/论文.pdf\n[2] 文件 scan.h5（1 KB） → /workspace/inbox/scan.h5\n[3] 图片",text)

    def test_every_kind_of_message_names_its_files(self):
        found=lambda kind,text:list(files.resources(kind,text))
        self.assertEqual(found("image",'{"image_key":"i"}'),[("i","image","")])
        self.assertEqual(found("audio",'{"file_key":"f"}'),[("f","file","语音.opus")])
        self.assertEqual(found("post",'{"content":[[{"tag":"text","text":"x"},{"tag":"img","image_key":"i"}],[{"tag":"media","file_key":"v","image_key":"i2"}]]}')[0],("i","image",""))
        self.assertEqual(found("text",'{"text":"x"}'),[])
        self.assertEqual((files.simple("../论文 v2.pdf"),files.simple("..")),("论文_v2.pdf","附件"))


if __name__=="__main__":unittest.main()
