"""End-to-end research case. Real isolated desktop, real CLI and task protocol.
The model and file picker use synthetic, local fixtures. No actual user files."""
import http.server,tempfile,json,os,secrets,shutil,sys,threading,uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import journey,window_probe as win,local_codex
from chooser import exercise
from local_claude import ClaudeFixture

def readback(instance):
    from windows_runtime import docker,app,PY
    tag=app("--image-info")["tag"]
    code="""import json,sys
from pathlib import Path
sys.path.insert(0,'/opt/hermes')
from plugins.lab_shell import reference
manifest=json.loads(Path('/opt/data/labrelay/index.json').read_text())
assert len(manifest)==5
docs=[json.loads(reference({"id":k}))["body"] for k in manifest]
assert any("优先实测影响矩阵" in text for text in docs)
assert any("辨识失败时停止" in text and "优先实测影响矩阵" in text for text in docs)
assert not any("NEVER_READ" in text for text in docs)
assert json.loads(reference({"id":"v0-1"})).get("error")
assert Path('/references/align.py').read_text().startswith('# EXAMPLE_ALIGNED')
assert not Path('/references/unused.py').exists()
try:Path('/references/align.py').write_text('unwanted change')
except OSError:pass
else:raise AssertionError("references are writable")
print("readback success")
"""
    data=docker("run","--rm","--pull","never","--network","none","--read-only","--user","hermes",
        "--cap-drop","ALL","--security-opt","no-new-privileges","--tmpfs","/tmp:rw,noexec,nosuid,size=32m",
        "--mount",f"type=bind,src={instance/'state/labrelay'},dst=/opt/data/labrelay,readonly",
        "--mount",f"type=bind,src={instance/'resources'},dst=/references,readonly",
        "--entrypoint",PY,tag,"-I","-B","-c",code)
    assert "readback success" in data
    print("PASS: Hermes resolved studied MEMORY and SKILL, only approved script mounted read-only")

def run(kind):
    claude=kind=="claude"
    all_scope="--all" in sys.argv
    os.environ['LABRELAY_QA_PREFIX']='study-claude-' if claude else 'study-'
    if all_scope:os.environ['LABRELAY_QA_PREFIX']="study-all-"+kind+"-"
    with tempfile.TemporaryDirectory(dir=journey.ROOT,prefix="student-fixture-") as temporary,local_codex.test_profile() as tmp,http.server.ThreadingHTTPServer(("127.0.0.1",0),ClaudeFixture if claude else local_codex.Mock) as server:
        root=Path(tmp)
        os.environ["LABTWIN_STUDY_FOLDER"]=temporary
        project=Path(temporary)
        exe=journey.build(root,pilot="study-claude" if claude else "study",study_all=all_scope)
        bot="pilot-"+root.name[-12:]
        if not claude:
            previous=root/"Knowledge"/bot/"Drafts"
            previous.mkdir(parents=True)
            (previous/"progress.json").write_text(json.dumps({"revision":2,"topics":[],"query":"旧稿","done":{}},ensure_ascii=False),encoding="utf8")
            (previous/"keep.md").write_text("do not rewrite",encoding="utf8")
        source=root/"CLAUDE_CONFIG_DIR/projects/demo/memory"
        source.mkdir(parents=True)
        (source/"MEMORY.md").write_text("# 目录\n## 光学项目\n- [原文](detail.md)\n## 其他项目\n[隐藏](private.md)",encoding="utf8")
        (source/"detail.md").write_text("# 两镜标定\n参考 align.py 和拒绝阅读的 unused.py。\n镜子小角扰动，记录两个光阑处光点位置，角度单位 mrad。\n个人邮箱 synthetic@example.invalid",encoding="utf8")
        (source/"private.md").write_text("OUTSIDE_TOPIC_PRIVATE",encoding="utf8")
        (project/"Research").mkdir()
        (project/"Research/align.py").write_text("# EXAMPLE_ALIGNED\nscale=2\n",encoding="utf8")
        (project/"Research/unused.py").write_text("NEVER_READ_UNAPPROVED",encoding="utf8")
        if claude:
            cli=Path(os.environ["LABRELAY_CLAUDE_TEST"]).resolve()
            assert cli.is_file() and cli.name.lower()=="claude.exe"
            bundle=root/"LOCALAPPDATA/Claude-Data/claude_pzs8sxrjxfjjc/claude-code/2.1.352/0123456789ab"
            bundle.mkdir(parents=True)
            shutil.copyfile(cli,bundle/"claude.exe")
        server.task=root/"LOCALAPPDATA/LabTwin/study"/bot/"session"
        server.turn=0;server.lock=threading.Lock()
        base=f"http://127.0.0.1:{server.server_port}"
        home=root/"CODEX_HOME";home.mkdir()
        (home/"config.toml").write_text(f"""model_provider="labfixture"
model="gpt-5.4"
[windows]
sandbox="unelevated"
[projects.'{server.task.as_posix()}']
trust_level="trusted"
[model_providers.labfixture]
name="fixture"
base_url="{base}/v1"
wire_api="responses"
env_key="LAB_MOCK_KEY"
[analytics]
enabled=false
""",encoding="utf8")
        env=dict(ANTHROPIC_API_KEY="test-only",ANTHROPIC_BASE_URL=base,DISABLE_AUTOUPDATER="1",
                 CLAUDE_CODE_GIT_BASH_PATH=str(Path(os.environ["ProgramFiles"])/"Git/bin/bash.exe"),
                 CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",NO_PROXY="127.0.0.1,localhost",ALL_PROXY=base,
                 OPENAI_BASE_URL=base+"/v1",LAB_MOCK_KEY="test-only",HTTP_PROXY=base,HTTPS_PROXY=base)
        import hashlib
        def key(s):return hashlib.sha256(s.encode()).hexdigest()[:16]
        index="s"+key("Claude Code:projects/demo/memory/memory.md")
        linked="s"+key("Claude Code:projects/demo/memory/detail.md")
        script="f"+key(str(project/"Research/align.py").lower())
        denied="f"+key(str(project/"Research/unused.py").lower())
        doc=lambda section,body,refs,topic="双镜对齐":("study_write",dict(domain="实验光学",topic=topic,section=section,body=body,sources=refs))
        steps=[
            ("show_message",dict(text="正在建立光学项目的证据地图。")),
            ("study_catalog",{}),
            ("study_read",dict(sources=[index,linked])),
            doc("OVERVIEW","对齐与标定 · 两镜两光阑和角度约定。",[index,linked],"研究地图"),
            ("study_propose",dict(files=[script,denied],reason="需要核对角度定义。可以读取哪几份源文件？")),
            ("study_read",dict(sources=[script])),
            ("study_search",dict(query="小角扰动")),
            ("ask_user",dict(question="未知传播距离时通常如何确定调镜方向？",options=["实测影响矩阵","估计几何距离"])),
            doc("MEMORY","本人确认优先实测影响矩阵。标定角度单位为 mrad。",[linked,"Q2"]),
            doc("SKILL","先记录基线，逐一扰动镜子，计算位移差与扰动角的比值；辨识失败时停止并复核配对。",[linked,script,"Q2"]),
            doc("THEORY","在小角模型中，区分反射镜机械转角与光线偏角，读取脚本内因子 2 的定义。",[linked,script]),
            ("study_drafts",{}),
            ("show_report",dict(text="完成 1 个光学专题。原件由本人另选。")),
            ("complete_task",dict(summary="研究地图和专题已保存。",success=True))
        ]
        def respond(body,answers):
            n=server.turn+getattr(server,'offset',0)
            if n>=len(steps):return None
            whole=json.dumps(body,ensure_ascii=False)
            assert "NEVER_READ_UNAPPROVED" not in whole and "OUTSIDE_TOPIC_PRIVATE" not in whole and "synthetic@example" not in whole
            if n==0:
                assert "study_catalog" in whole and "study_read" in whole
                assert "configure_robot" not in whole and "continue_deployment" not in whole
            if n==3:assert "mrad" in whole and "align.py" in whole
            if n==6:assert "EXAMPLE_ALIGNED" in whole, str(answers)[-350:]
            if n==8:assert "实测影响矩阵" in whole and "questions" in whole
            print("Study fixture",n,steps[n][0],flush=True)
            return steps[n]
        if all_scope:
            from study_all import fixture
            server.respond=fixture(server,root,source,home,bot,linked,doc)
        else:server.respond=respond
        from study_all import with_audit
        server.study_review=True
        server.respond=with_audit(server.respond,root/"Knowledge"/bot/"Drafts/progress.json",linked)
        name="LabTwinStudy-"+uuid.uuid4().hex
        desk=win.checked(win.create_desk(name,None,None,0,0x8F,None))
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            with ThreadPoolExecutor(max_workers=1) as pool:pool.submit(exercise,desk,name,exe,root,env).result(timeout=260)
            saved=root/"Knowledge"/bot
            if all_scope:
                from study_all import verify
                verify(saved,kind)
                return
            if not claude:
                old=list(saved.glob("Archive-*/keep.md"))
                assert len(old)==1 and old[0].read_text(encoding="utf8")=="do not rewrite"
                print("PASS: previous unstructured draft archived only after explicit click")
            first=json.loads((saved/"Drafts/progress.json").read_text(encoding="utf8"))
            assert len(first["questions"])==2 and not first["finished"] and "answer" not in first["questions"][1]
            assert first["stats"]["read"]==3 and first["stats"]["chapters"]==1
            assert "student-fixture-" not in str(first)
            assert "未知传播距离" in str(first["log"])
            server.turn=0;server.offset=8
            def reopen():
                win.checked(win.set_desk(desk))
                win.checked(win.permonitor(-4))
                journey.exercise(desk,name,exe,root,2,pilot=env)
            with ThreadPoolExecutor(max_workers=1) as pool:pool.submit(reopen).result(timeout=260)
            meta=json.loads((saved/"Drafts/progress.json").read_text(encoding="utf8"))
            assert meta["finished"] and len(meta["questions"])==2 and len(meta["topics"])==4
            assert meta["stats"]["review"]==dict(checked=1,topics=1,unassigned=0)
            assert (saved/"Drafts/CHECKS.md").is_file()
            assert any("先标定机械角" in f.read_text(encoding="utf8") for f in (saved/"Drafts").rglob("SKILL.md"))
            assert meta["stats"]["read"]==3 and "NEVER_READ_UNAPPROVED" not in str(meta)
            assert (saved/"Drafts/OVERVIEW.md").exists()
            published=saved/"Published/v1"
            assert len(list(published.rglob("*.md")))==3
            assert any("先标定机械角" in f.read_text(encoding="utf8") for f in published.rglob("SKILL.md"))
            assert (published/"references/align.py").read_bytes()==(project/"Research/align.py").read_bytes()
            assert not (published/"references/unused.py").exists()
            instance=root/"LABRELAY_HOME"/bot
            assert (instance/"resources/align.py").read_bytes()==(project/"Research/align.py").read_bytes()
            assert not (instance/"resources/unused.py").exists()
            if "--readback" in sys.argv:readback(instance)
            print("PASS: expert session",kind,"index -> original -> proposal -> pause -> reopen -> interview -> chapters -> selected source only")
        finally:
            server.shutdown()
            win.close_desk(desk)
if __name__=="__main__":run(sys.argv[1] if len(sys.argv)>1 else "codex")
