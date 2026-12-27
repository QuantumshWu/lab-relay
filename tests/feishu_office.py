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
            # What the tool cannot read is read as plain text, unless only a part of it was wanted.
            call.side_effect=f.Problem("no")
            f.request({"op":"read","doc":"https://q.feishu.cn/docx/d1"},self.ctx);self.assertEqual(f.api.call_args.args[1],"docx/v1/documents/d1/raw_content")
            with self.assertRaises(f.Problem):f.request({"op":"read","doc":"https://q.feishu.cn/docx/d1","keyword":"x"},self.ctx)
            for bad in ("https://q.feishu.cn.other.invalid/wiki/T","file:///opt/data/.env","@/etc/hosts"):
                with self.assertRaises(f.Problem):f.doc_id(bad)
    def test_what_the_model_decides_on_is_done_at_once_for_those_who_may_use_the_robot(self):
        """Whether it asks before is its own judgement."""
        with patch.object(f,"api",return_value={"message_id":"sent"}) as api,patch.object(f,"cli",return_value={"changed":True}) as cli:
            for op in ("delete","unshare","share","send"):
                api.reset_mock();cli.reset_mock();action={"op":op,"doc":"Token","to":"ou_other","text":"hi"}
                for other in ({"user_id":"ou_visitor"},{"is_bot":True}):
                    with self.assertRaises(f.Problem):f.request(action,{**self.ctx,**other})
                api.assert_not_called();cli.assert_not_called()
                f.request(action,self.ctx);self.assertEqual(api.call_count+cli.call_count,1)
                if op=="send":
                    self.assertEqual(api.call_args.args[3]["receive_id"],"ou_other")
                    # Known to be out, it may go out again, for example as a reminder. Not known, it keeps its number, and Feishu takes it only once.
                    api.side_effect=[f.Problem("no answer"),*[{"message_id":"sent"}]*2]
                    with self.assertRaises(f.Problem):f.request(action,self.ctx)
                    f.request(action,self.ctx);f.request({**action,"text":"ho"},self.ctx);api.side_effect=None
                    first,lost,again,other=(c.args[3]["uuid"] for c in api.call_args_list);self.assertEqual((again,len({first,lost,other})),(lost,3))
                if op=="delete":
                    self.assertEqual(api.call_args.args[0],"DELETE")
                    with patch.object(f,"api",return_value={}):self.assertEqual(f.request(action,self.ctx),{"done":True})
    def test_identity_people_and_group_separation(self):
        self.assertEqual(f.request({"op":"identity"},self.ctx)["user_name"],"林")
        with patch.object(f,"api",side_effect=[
            {"items":[{"name":"李","member_id":"ou_x"}],"has_more":True,"page_token":"next"},
            {"items":[{"name":"李","member_id":"ou_y"}]}]):
            self.assertTrue(f.request({"op":"people","name":"李"},self.ctx)["ambiguous"])
        with self.assertRaises(f.Problem):f.request({"op":"context"},{**self.ctx,"user_id":"ou_visitor"})
    def test_excluded_tools_and_no_cli_file_escape(self):
        with patch.object(f,"cli") as run:
            for command in ("approval +get","mail +search","okr +list","attendance +query","auth login","api +request","moments +list"):
                with self.assertRaises(f.Problem):f.request({"op":"call","command":command},self.ctx)
            for flags in [{"as":"user"},{"input":"secret"},{"json":"@/opt/data/.env"},{"output-path":"x"}]:
                with self.assertRaises(f.Problem):f.shortcut({"command":"base +record-upsert","flags":flags})
            run.assert_not_called()
            # A folder of Feishu is none of this computer.
            f.shortcut({"command":"base +record-upsert","flags":{"folder-token":"fld1"}});self.assertIn("--folder-token=fld1",run.call_args[0][0])
        f.SCOPE_FILE=ROOT/"assets/runtime/policy/feishu-scopes.json"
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
            conn.makefile.side_effect=[io.BytesIO(b'{"bytes":2}\n'),io.BytesIO(b'{"data":"b2s="}\n'),io.BytesIO(b'{"error":"size"}\n')]
            self.assertEqual(f.work_file("demo.txt",b"ok",ctx=self.ctx)["bytes"],2)
            self.assertEqual(json.loads(conn.sendall.call_args.args[0]),
                {"file":"demo.txt","scope":f.workspace_id(self.ctx),"put":"b2s="})
            self.assertEqual(f.work_file("demo.txt",ctx=self.ctx),b"ok")
            with self.assertRaisesRegex(f.Problem,"文件超过 16 MB"):f.work_file("scan.h5",ctx=self.ctx)
        with self.assertRaises(ValueError):worker.transfer({"file":"../other"},Path("."),20000)
def im(verb,**flags):return {"op":"call","command":"im +"+verb,"flags":{k.replace("_","-"):v for k,v in flags.items()}}
class TestRooms(unittest.TestCase):
    """A and B share one group. The fake CLI separates looking up a chat from reading or writing in it."""
    def setUp(self):
        env=patch.dict(os.environ,FEISHU_ALLOWED_USERS="ou_a,ou_b")
        env.start();self.addCleanup(env.stop)
        getattr(f,"MEMBER",{}).clear()
        self.chats={"oc_a":("p2p",["ou_a"]),"oc_b":("p2p",["ou_b"]),"oc_common":("group",["ou_a","ou_b"]),"oc_topic":("topic",["ou_b"]),
                    "oc_closed":("group",["ou_a"]),"oc_odd":(None,["ou_b"]),"oc_large":("group",["ou_%d"%i for i in range(13)]+["ou_b"])}
        self.at={"om_a":"oc_a","omt_a":"oc_a","om_b":"oc_b","om_common":"oc_common","omt_common":"oc_common","om_closed":"oc_closed"}
        self.b={"user_id":"ou_b","chat_id":"oc_b","chat_type":"dm","message_id":"om_b","thread_id":""}
        self.looked,self.done=[],[]
        for name,fake in (("cli",self.cli),("work_file",Mock(return_value=b"x"))):
            p=patch.object(f,name,fake);p.start();self.addCleanup(p.stop)
    def cli(self,args,stdin="",cwd=None,**_):
        if args[:2]==["api","GET"] and not args[2].endswith("/announcement"):
            self.looked.append(args[2])
            query=json.loads(args[args.index("--params")+1]) if "--params" in args else {}
            kind,*rest=args[2].removeprefix("/open-apis/im/v1/").split("/")
            try:
                if kind=="messages":return {"items":[{"chat_id":self.at[rest[0] if rest else query["container_id"]]}]}
                mode,users=self.chats[rest[0]]
            except KeyError:raise f.Problem("飞书操作未能核实。")
            if len(rest)==1:return {"chat_mode":mode} if mode else {"name":"?"}
            at=int(query.get("page_token",0))
            return {"items":[{"member_id":users[at],"name":users[at]}],"has_more":at+1<len(users),"page_token":str(at+1)}
        self.done.append(args)
        if "+messages-resources-download" in args:(Path(cwd)/"a.pdf").write_bytes(b"x")
        if "+chat-list" in args:return {"chats":[{"chat_id":k,"chat_mode":m} for k,(m,_) in self.chats.items()],"has_more":True,"page_token":"next"}
        return {"message_id":"om_new","chat_id":"oc_a","member":[{"chat_id":"oc_a","perm":"view"}]}
    def test_no_foreign_chat_can_be_read_or_used(self):
        asked=[im(verb,chat_id=chat) for verb in ("chat-messages-list","chat-members-list") for chat in ("oc_a","oc_closed","oc_odd","oc_unknown")]
        asked+=[im("messages-mget",message_ids=ids) for ids in ("om_a","om_common,om_a","om_common, om_closed",["om_common","om_a"],"om_unknown")]
        asked+=[im("threads-messages-list",thread=t) for t in ("om_a","omt_a","omt_unknown")]
        asked+=[{"op":op,"message_id":m,"text":"hi","file_key":"file_1","file":"a.pdf"} for op in ("attachment","reply","pin") for m in ("om_a","om_closed","om_unknown")]
        asked+=[{"op":op,"chat_id":c} for op in ("announcement","people") for c in ("oc_a","oc_closed","oc_unknown")]
        asked+=[{"op":op,"to":c,"text":"hi","card":{},"file":"a.pdf"} for op in ("send","card","file_send") for c in ("oc_a","oc_closed")]
        asked+=[{"op":"call","command":"drive +search","flags":{"chat-ids":ids}} for ids in ("oc_common,oc_a",["\noc_closed"])]
        for a in asked:
            with self.subTest(a):
                with self.assertRaises(f.Problem) as e:f.request(a,self.b)
                self.assertEqual(str(e.exception),"只能查看本会话，或你所在群里的内容。")
        # The same rule for the other side, whoever that is, and from inside the common group.
        for ctx in ({**self.b,"user_id":"ou_a","chat_id":"oc_a"},{**self.b,"user_id":"ou_a","chat_id":"oc_common","chat_type":"group"}):
            with self.assertRaises(f.Problem):f.request(im("chat-messages-list",chat_id="oc_b"),ctx)
        self.assertEqual(self.done,[])
    def test_only_checked_flags_reach_the_im_commands(self):
        for a in (im("chat-messages-list",user_id="ou_a"),im("chat-messages-list",chat_id="oc_common",user_id="ou_a"),
                  im("chat-messages-list",chat_id="oc_common",download_resources=True),im("chat-messages-list",chat_id="oc_common",container_id="oc_a"),
                  im("chat-messages-list",chat_id=True),im("chat-messages-list"),im("messages-mget"),im("threads-messages-list",thread="oc_common"),
                  im("messages-mget",message_ids=["om_common"]*21)):
            with self.subTest(a),self.assertRaises(f.Problem):f.request(a,self.b)
        self.assertEqual(self.done,[])
    def test_own_groups_stay_usable_and_are_looked_up_once_a_minute(self):
        for a in (im("chat-messages-list",chat_id="oc_common",page_size=20),im("chat-messages-list",chat_id="oc_topic"),im("chat-members-list",chat_id="oc_common"),
                  im("messages-mget",message_ids=["om_common","om_b"]),im("threads-messages-list",thread="omt_common"),{"op":"pin","message_id":"om_common"},
                  {"op":"attachment","message_id":"om_common","file_key":"file_1","file":"a.pdf"},{"op":"announcement","chat_id":"oc_common"},
                  im("chat-messages-list",chat_id="oc_large")):
            f.request(a,self.b)
        self.assertEqual(len(self.done),9)
        self.assertIn(["im","+messages-mget","--message-ids=om_common,om_b","--as","bot"],self.done)
        self.assertEqual(self.looked.count("/open-apis/im/v1/chats/oc_common"),1)
        self.assertEqual(len(f.request({"op":"people","chat_id":"oc_common"},self.b)["members"]),2)
        # Membership counts as it is when something is sent.
        self.chats["oc_common"]=("group",["ou_a"])
        with patch.object(f.time,"monotonic",return_value=f.time.monotonic()+61):
            with self.assertRaisesRegex(f.Problem,f.FOREIGN):f.request({"op":"send","to":"oc_common","text":"hi"},self.b)
        self.assertEqual(len(self.done),9)
    def test_the_current_chat_needs_no_lookup(self):
        ctx={**self.b,"thread_id":"omt_now"}
        for a in (im("chat-messages-list",chat_id="oc_b"),im("threads-messages-list",thread="omt_now"),{"op":"pin","message_id":"om_b"},{"op":"announcement"}):f.request(a,ctx)
        f.execute({"op":"reply","message_id":"om_b","text":"任务完成"},ctx)
        self.assertEqual((len(self.done),self.looked),(5,[]))
    def test_chat_list_names_only_own_groups(self):
        result=f.request(im("chat-list"),self.b)
        self.assertEqual([r["chat_id"] for r in result["chats"]],["oc_b","oc_common","oc_topic","oc_large"])
        self.assertEqual((result["range"],result["has_more"],result["page_token"]),("发言人所在的群",True,"next"))
        self.chats={"oc_%d"%i:("group",["ou_b"]) for i in range(31)}
        result=f.request(im("chat-list",page_size=50),self.b)
        self.assertEqual(len(result["chats"]),30)
        self.assertIn("只核对了前 30 个",result["range"])
    def test_a_receipt_does_not_name_the_chat(self):
        for op in ("send","card","file_send"):
            told=json.dumps(f.request({"op":op,"to":"ou_a","text":"hi","card":{},"file":"a.pdf"},self.b))
            self.assertNotIn("oc_",told)
            self.assertIn("om_new",told)
if __name__=="__main__":unittest.main(verbosity=2)
