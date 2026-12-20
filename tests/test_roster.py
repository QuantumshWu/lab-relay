"""Exercise the desktop picker against synthetic Feishu responses; no real identities."""
from pathlib import Path
import sys
import types
import unittest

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

    def test_employee_name_search_is_explicit_and_preserves_ambiguous_names(self):
        offsets=[]
        def query(path,**args):
            self.assertEqual(path,"directory/v1/employees/search")
            self.assertEqual(args['employee_id_type'],'open_id')
            self.assertEqual(args["body"]["query"],"测试")
            offset=args["body"]["page_request"]["offset"]
            offsets.append(offset)
            item={"base_info":{"employee_id":f"ou_{offset}","name":{"name":{"i18n_value":{"zh_cn":"测试"}}}}}
            return {"employees":[item,item],"page_response":{"has_more":offset==0}}
        data=api.roster(query,[],query="测试")
        self.assertEqual(offsets,[0,20])
        self.assertFalse(data["partial"])
        self.assertEqual([x["id"] for x in data["users"]],["ou_0","ou_20"])
        self.assertEqual(data["tenant"],"")

if __name__=="__main__":unittest.main(verbosity=2)
