"""Exercise the desktop picker against synthetic Feishu responses; no real identities."""
from pathlib import Path
import sys
import types
import unittest
from unittest import mock

ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT/"native/src"))
sys.path.insert(0,str(ROOT/"assets/runtime/policy"))
import roster as api


class Contacts(unittest.TestCase):
    def service(self,scopes,handler=None):
        def get(path,**params):
            if path=="tenant/v2/tenant/query":return {"tenant":{"name":"Example","tenant_key":"demo"}}
            if path=="im/v1/chats":return {"items":[{"chat_id":"oc_fixture","name":"Group"}]}
            if path=="contact/v3/scopes":return scopes.get(params.get("page_token"),{})
            if path=="contact/v3/users/batch":
                assert len(params["user_ids"])<=40
                return {"items":[{"open_id":x,"name":"Test "+x} for x in params["user_ids"]]}
            if handler:return handler(path,params)
            raise AssertionError(path)
        return get

    def test_direct_only_distinguished_from_small_departments(self):
        one=api.roster(self.service({None:{"user_ids":["ou_owner"]}}),["ou_owner"])
        self.assertTrue(one["scope"]["onlyBound"])
        self.assertFalse(one["partial"])
        self.assertEqual(len(one["users"]),1)
        def tiny(path,args):
            return {"items":[{"open_id":"ou_owner","name":"Owner"}] if "find_by_department" in path else []}
        dept=api.roster(self.service({None:{"department_ids":["od-lab"]}},tiny),["ou_owner"])
        self.assertFalse(dept["scope"]["onlyBound"])
        self.assertEqual(len(dept["users"]),1)
        self.assertFalse(dept["partial"])

    def test_root_nested_departments_pagination_and_deduplication(self):
        scopes={None:{"department_ids":["0"],"has_more":True,"page_token":"2"},
                "2":{"user_ids":["ou_owner"]+["ou_u%d"%i for i in range(91)]}}
        def children(path,args):
            if path.endswith("/children"):
                self.assertTrue(args.get('fetch_child'))
                return {"items":[{"open_department_id":"od-one"},{"open_department_id":"od-two"}]}
            if args.get("page_token")=="people-2":
                return {"items":[{"open_id":"ou_2","name":"Same Name"}]}
            did=args.get("department_id")
            return {"items":[{"open_id":"ou_owner","name":"Duplicate"},{"open_id":"ou_"+did,"name":"Same Name"}],
                    "has_more":True,"page_token":"people-2"}
        data=api.roster(self.service(scopes,children),["ou_owner"])
        self.assertFalse(data["partial"])
        self.assertTrue(data["scope"]["includesRoot"])
        self.assertEqual(len(data["users"]),96)
        self.assertEqual(len({x["id"] for x in data["users"]}),96)

    def test_contact_groups_are_not_chats(self):
        def members(path,args):
            self.assertEqual(path,"contact/v3/group/g1/member/simplelist")
            self.assertEqual(args["member_id_type"],"open_id")
            return {"memberlist":[{"member_id":"ou_other","member_type":"user"}]}
        data=api.roster(self.service({None:{"group_ids":["g1"],"user_ids":["ou_owner"]}},members),["ou_owner"])
        self.assertFalse(data["partial"])
        self.assertEqual({x["id"] for x in data["users"]},{"ou_owner","ou_other"})
        self.assertEqual([x["id"] for x in data["groups"]],["oc_fixture"])

    def test_no_fake_success_on_denied_or_truncated_scope(self):
        def denied(path,args):raise api.ApiError(40004)
        data=api.roster(self.service({None:{"department_ids":["0"],"user_ids":["ou_owner"]}},denied),["ou_owner"])
        self.assertTrue(data["partial"])
        self.assertFalse(data["scope"]["onlyBound"])
        self.assertIn({"part":"departments","reason":"permission"},data["issues"])
        data=api.roster(self.service({None:{"has_more":True,"page_token":"x"},"x":{"has_more":True,"page_token":"x"}}),[])
        self.assertTrue(data["partial"])
        self.assertFalse(data["scope"]["known"])

    def test_search_uses_the_same_open_ids_as_listing_even_for_identical_names(self):
        paths=[]
        def service(path,**args):
            paths.append(path)
            if path=="tenant/v2/tenant/query":return {"tenant":{"name":"Lab","tenant_key":"demo"}}
            if path=="im/v1/chats":return {}
            if path=="contact/v3/scopes":return {"user_ids":["ou_one","ou_three"],"department_ids":["0"]}
            if path=="contact/v3/users/batch":
                return {"items":[{"open_id":"ou_one","name":"张 三","en_name":"Zhang San"},
                                 {"open_id":"ou_three","name":"王五"},{"open_id":"ou_outside","name":"张三"}]}
            if path.endswith("/children"):return {}
            if path.endswith("/find_by_department"):
                return {"items":[{"open_id":"ou_two","name":"张三"},{"open_id":"ou_one","name":"张 三"}]}
            if path.startswith("directory/"):
                return {"employees":[{"base_info":{"employee_id":"ou_wrong","name":{"name":{"default_value":"张三"}}}}]}
            raise AssertionError(path)
        full=api.roster(service,["ou_one"])
        paths.clear()
        data=api.roster(service,["ou_one"],query="张　三")
        self.assertFalse(data["partial"])
        self.assertEqual(data["users"],[u for u in full["users"] if u["id"]!="ou_three"])
        self.assertEqual({u["id"] for u in data["users"]},{"ou_one","ou_two"})
        self.assertTrue(all(u["source"]=="contact" for u in data["users"]))
        self.assertTrue(all(p.startswith("contact/v3/") for p in paths))
        self.assertEqual(data["tenant"],"")
        self.assertEqual(data["groups"],[])
        by_alias=api.roster(service,[],query="ＺＨＡＮＧ san")
        self.assertEqual([u["id"] for u in by_alias["users"]],["ou_one"])
        self.assertFalse(by_alias["partial"])
        missing=api.roster(service,[],query="无匹配")
        self.assertEqual(missing["users"],[])
        self.assertFalse(missing["partial"])

    def test_search_never_falls_back_to_employee_id_on_scope_error(self):
        def failed(path,**kw):
            if path=="contact/v3/scopes":raise api.ApiError(40004)
            raise AssertionError(path)
        data=api.roster(failed,[],query="张三")
        self.assertTrue(data["partial"])
        self.assertEqual(data["users"],[])
        self.assertIn({"part":"contacts","reason":"permission"},data["issues"])
        for term in [" ","x"*81,"bad\nterm"]:
            with self.assertRaises(ValueError):api.roster(failed,[],query=term)

    def test_search_filters_before_limit_and_skips_unrelated_names(self):
        def group(path,args):
            if "/children" in path:return {}
            self.assertEqual(args["user_id_type"],"open_id")
            return {"items":[{"open_id":"ou_"+str(i),"name":"Person"} for i in range(1000)]+
                            [{"open_id":"ou_last","name":"Final"}]}
        get=self.service({None:{"department_ids":["0"]}},group)
        self.assertTrue(api.roster(get,[])["partial"])
        data=api.roster(get,[],query="final")
        self.assertFalse(data["partial"])
        self.assertEqual([u["id"] for u in data["users"]],["ou_last"])

    def test_feishu_says_itself_that_it_does_not_take_the_application(self):
        """A deleted application keeps its long connection. Only these answers tell."""
        def reply(status,**answer):
            def bad():raise api.requests.HTTPError(str(status))
            return types.SimpleNamespace(status_code=status,json=lambda:answer,raise_for_status=bad)
        def asked(*answers,**how):
            left=list(answers)
            class Session:
                __enter__=lambda s:s
                __exit__=lambda s,*a:None
                mount=lambda s,*a:None
                post=get=lambda s,*a,**k:left.pop(0)
            with mock.patch.object(api.requests,"Session",Session), \
                 mock.patch.object(api,"dotenv_values",lambda *a,**k:{"FEISHU_APP_ID":"cli_x","FEISHU_APP_SECRET":"y"}):
                return api.fetch(**how)
        def why(*answers,**how):
            with self.assertRaises(api.Refused) as e:asked(*answers,**how)
            return str(e.exception)
        signed=reply(200,code=0,tenant_access_token="t")
        gone=reply(200,code=10217,msg="app has been deleted")
        self.assertEqual(why(gone,bot_name=True),"app has been deleted")
        self.assertEqual(why(gone),"app has been deleted")
        self.assertEqual(asked(signed,reply(200,code=0,bot={"app_name":"甲","activate_status":2}),bot_name=True),{"name":"甲"})
        self.assertEqual(why(signed,reply(200,code=0,bot={"app_name":"甲","activate_status":1}),bot_name=True),"已停用")
        self.assertEqual(why(signed,reply(400,code=99991662,msg="app not in use"),bot_name=True),"app not in use")
        # A server that is down or overloaded has said nothing about the application.
        for busy in (reply(503),reply(429,code=99991400,msg="request trigger frequency limit")):
            with self.assertRaises(api.requests.HTTPError):asked(busy,bot_name=True)

if __name__=="__main__":unittest.main(verbosity=2)
