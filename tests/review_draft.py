"""Opt-in, offline Feishu transport. Sends selected draft text and study questions to
the signed-in Codex model. Never targets the original instance. Keeps answers local."""
import os,json,sys,shutil
from pathlib import Path

from quick import test,ROOT,docker,PY

class Review:
    def __init__(self,draft,queries,out):
        snapshot=json.loads(draft.read_text(encoding="utf8"))
        assert snapshot["finished"] and snapshot["topics"]
        self.topics=snapshot["topics"]
        self.checks=snapshot.get("checks",{})
        assert all(t["source"]=="AI 蒸馏" and t["kind"] in ("memory","skill") and not t.get("stale") for t in self.topics)
        self.questions=json.loads(queries.read_text(encoding="utf8"))
        assert type(self.questions) is list and 0<len(self.questions)<=15
        assert all(type(q) is str and 0<len(q)<3000 and not q.startswith("!") for q in self.questions)
        self.out=out
        assert not self.out.exists() and not out.is_relative_to(ROOT/'dist')
    def seed(self,home,bot):
        draft=home/"Knowledge"/"library"/"Drafts"
        draft.mkdir(parents=True,exist_ok=False)
        data=dict(finished=True,topics=self.topics,checks=self.checks,sources={},done={},revision=1,scope="all",query="",guide="")
        (draft/"progress.json").write_text(json.dumps(data,ensure_ascii=False),encoding="utf8")
    def run(self,root,service):
        # This method is invoked after quick.test independently checks that the
        # two containers have no network and all credentials are synthetic.
        (root/"state/review-questions.json").write_text(json.dumps(self.questions,ensure_ascii=False),encoding="utf8")
        file=root/"state/review-answers.json"
        try:
            output=docker("exec","-u","hermes","-e","LABTWIN_DRAFT_REVIEW=yes","-e","HOME=/opt/data",
                "-e","HERMES_MANAGED_DIR=/opt/lab/managed","-e","LABRELAY_TEST_ONLY=sealed-fixture",
                service,PY,"-B","-u","/opt/data/hermes_live.py",timeout=600+len(self.questions)*450)
            assert "PASS: draft review completed" in output
        finally:
            if file.is_file():
                data=json.loads(file.read_text(encoding="utf8"))
                with self.out.open("x",encoding="utf8") as f:json.dump(data,f,ensure_ascii=False,indent=2)
        assert len(data)==len(self.questions)
        print("PASS: sealed LabTwin / Hermes / signed-in Codex, no production writes,",len(data),"questions")

if __name__=="__main__":
    if len(sys.argv)!=5 or sys.argv[1]!="--signed-in-codex":
        raise SystemExit("Use --signed-in-codex <draft-progress.json> <questions.json> <new-results.json>")
    os.environ['LABRELAY_QA_PREFIX']='draft-'
    test('live-codex',Review(*(Path(x).resolve() for x in sys.argv[2:])))
