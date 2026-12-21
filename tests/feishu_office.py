"""No account, credential, network call or real user; test semantic write receipts."""
import importlib.util,io,json,os,sys,tempfile,unittest
from pathlib import Path
from unittest.mock import patch,Mock
from types import SimpleNamespace as N

ROOT=Path(__file__).resolve().parents[1]
def load(name):
    path=ROOT/"assets/runtime/policy"/(name+".py")
    spec=importlib.util.spec_from_file_location(name,path)
    mod=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod

f=load("feishu_actions")
import socketserver
with patch.object(socketserver,"UnixStreamServer",getattr(socketserver,"UnixStreamServer",socketserver.TCPServer),create=True):
    worker=load("worker")
class TestOffice(unittest.TestCase):
    def setUp(self):
        env=patch.dict(os.environ,FEISHU_ALLOWED_USERS="ou_sender,ou_other")
        env.start();self.addCleanup(env.stop)
        f.ROOMS.clear();f.PENDING.clear()
        self.ctx={"user_id":"ou_sender","chat_id":"oc_group","chat_type":"group","user_name":"林"}
    def test_doc_full_chain(self):
        calls=[]
        def api(method,path,params=None,body=None):
            calls.append((method,path,params,body))
            if path=="docx/v1/documents":return {"document":{"document_id":"DocToken"}}
            if path.startswith("tenant"):return {"tenant":{"domain":"example"}}
            if method=="GET":return {"permission_public":{"link_share_entity":"tenant_readable","external_access_entity":"closed"}}
            return {}
        with patch.object(f,"api",api),patch.object(f,"cli",side_effect=[{},{"content":"# 记录\n实测值 37 Ω"}]) as cmd:
            r=f.request({"op":"create","title":"记录","content":"# 记录\n实测值 37 Ω"},self.ctx)
            self.assertTrue(r["tenant_readable"] and r["content_verified"])
            self.assertEqual(r["link"],"https://example.feishu.cn/docx/DocToken")
            self.assertEqual([c.args[0][1] for c in cmd.call_args_list],["+update","+fetch"])
            self.assertEqual(calls[-2][3],{"link_share_entity":"tenant_readable","external_access_entity":"closed"})
            self.assertEqual(calls[-1][0],"GET")
    def test_failed_readback_does_not_duplicate_or_claim_success(self):
        with patch.object(f,"api",return_value={"document":{"document_id":"DocToken"}}) as post,patch.object(f,"cli",return_value={"content":"旧正文"}):
            r=f.request({"op":"create","content":"新正文","title":"文档"},self.ctx)
            self.assertFalse(r["content_verified"] or r["tenant_readable"])
            self.assertIn("warning",r)
            self.assertEqual(sum(c.args[0]=="POST" for c in post.call_args_list),1)
    def test_raw_and_wiki_read(self):
        with patch.object(f,"api",return_value={"node":{"obj_type":"docx","obj_token":"d1"}}),patch.object(f,"cli",return_value={"content":"ok"}) as call:
            self.assertEqual(f.request({"op":"read","doc":"https://q.feishu.cn/wiki/T1"},self.ctx)["content"],"ok")
            self.assertIn("d1",call.call_args.args[0])
            for bad in ("https://q.feishu.cn.other.invalid/wiki/T","file:///opt/data/.env","@/etc/hosts"):
                with self.assertRaises(f.Problem):f.doc_id(bad)
    def test_deletion_sharing_and_send_are_scoped_and_single_use(self):
        with patch.object(f,"api",return_value={"message_id":"sent"}) as api,patch.object(f,"cli",return_value={"changed":True}) as cli:
            for op in ("delete","unshare","share","send"):
                api.reset_mock();cli.reset_mock()
                payload={"op":op,"doc":"Token","to":"ou_other","text":"hi"}
                req=f.request(payload,self.ctx)
                self.assertTrue(req["waiting_for_user"])
                code=next(iter(f.PENDING))
                payload["to"]="ou_different"
                for other in [{"chat_id":"oc_other"},{"user_id":"ou_other"},{"is_bot":True}]:
                    f.confirm("确认 "+code,{**self.ctx,**other})
                api.assert_not_called();cli.assert_not_called()
                f.confirm("确认 "+code,self.ctx);f.confirm("确认 "+code,self.ctx)
                self.assertEqual(api.call_count+cli.call_count,1)
                if op=="send":self.assertEqual(api.call_args.args[3]["receive_id"],"ou_other")
                if op=="delete":self.assertEqual(api.call_args.args[0],"DELETE")
    def test_identity_people_and_group_separation(self):
        self.assertEqual(f.request({"op":"identity"},self.ctx)["user_name"],"林")
        with patch.object(f,"api",side_effect=[
            {"items":[{"name":"李","member_id":"ou_x"}],"has_more":True,"page_token":"next"},
            {"items":[{"name":"李","member_id":"ou_y"}]}]):
            self.assertTrue(f.request({"op":"people","name":"李"},self.ctx)["ambiguous"])
        sender=N(sender_type="user",sender_id=N(open_id="ou_visitor"))
        a=N(_mentions_self=lambda m:False,_bot_open_id="ou_self")
        f.capture_group(a,sender,N(chat_id="oc_group",chat_type="group",message_type="text",content='{"text":"hello"}'))
        self.assertEqual(f.request({"op":"context"},self.ctx)["reference_only"][0]["text"],"hello")
        self.assertEqual(f.request({"op":"context"},{**self.ctx,"chat_id":"oc_private"})["reference_only"],[])
        with self.assertRaises(f.Problem):f.request({"op":"context"},{**self.ctx,"user_id":"ou_visitor"})
    def test_excluded_tools_and_no_cli_file_escape(self):
        with patch.object(f,"cli") as run:
            for command in ("approval +get","mail +search","okr +list","attendance +query","auth login","api +request","moments +list"):
                with self.assertRaises(f.Problem):f.request({"op":"call","command":command},self.ctx)
            for flags in [{"as":"user"},{"input":"secret"},{"json":"@/opt/data/.env"},{"output-path":"x"}]:
                with self.assertRaises(f.Problem):f.shortcut({"command":"base +record-upsert","flags":flags})
            run.assert_not_called()
        f.SCOPE_FILE=ROOT/"assets/image/feishu-scopes.json"
        manifest=json.loads(f.SCOPE_FILE.read_text())["scopes"]
        self.assertEqual(manifest["user"],[])
        self.assertFalse(any(s.split(":")[0] in ("approval","okr","mail","moments","attendance") for s in manifest["tenant"]))
        with patch.object(f,"api",return_value={"scopes":[{"scope_name":"im:message.group_msg","grant_status":1},{"scope_name":"docx:document:create","grant_status":2}]}):
            self.assertIn("docx:document:create",f.scopes()["missing"])
    def test_file_bridge(self):
        # Validate the platform-independent framing here. Real openat/O_NOFOLLOW,
        # ownership and duplicate writes run in the Linux workspace suite.
        with patch.object(f.socket,"AF_UNIX",1,create=True),patch.object(f.socket,"socket") as create:
            conn=create.return_value.__enter__.return_value
            conn.makefile.side_effect=[io.BytesIO(b'{"bytes":2}\n'),io.BytesIO(b'{"data":"b2s="}\n')]
            self.assertEqual(f.work_file("demo.txt",b"ok",ctx=self.ctx)["bytes"],2)
            self.assertEqual(json.loads(conn.sendall.call_args.args[0]),
                {"file":"demo.txt","scope":f.workspace_id(self.ctx),"put":"b2s="})
            self.assertEqual(f.work_file("demo.txt",ctx=self.ctx),b"ok")
        with self.assertRaises(ValueError):worker.transfer({"file":"../other"},Path("."),20000)
if __name__=="__main__":unittest.main(verbosity=2)
