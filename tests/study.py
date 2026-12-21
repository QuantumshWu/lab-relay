"""End-to-end research case. Real isolated desktop, real CLI and task protocol.
The model and file picker use synthetic, local fixtures. No actual user files."""
import http.server,tempfile,json,os,secrets,shutil,sys,threading,uuid,time,subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import journey,window_probe as win,local_codex
from chooser import exercise
from local_claude import ClaudeFixture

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
            previous=root/"Knowledge"/"library"/"Drafts"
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
        server.task=root/"Knowledge"/"library"/"Drafts"
        if all_scope:
            (root/"Knowledge").mkdir(exist_ok=True)
            (root/"Twin.md").write_text("# 移入的主题 | 温度计标定\n## MEMORY\n在两个已知温度点确定零偏和增益。",encoding="utf8")
            (root/"Knowledge/Twin-B.md").write_text("# 另一台电脑的成果 | 探测器增益\n## SKILL\n保持曝光时间不变，核对双通道相对增益。",encoding="utf8")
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
        source_id="s"+key("Claude Code:projects/demo/memory/detail.md")
        for sub in ("plugins/cache/vendor/demo","skills/.system","skills/artifact-template-operating-calendar"):
            folder=home/sub
            folder.mkdir(parents=True)
            (folder/"SKILL.md").write_text("# INSTALLED_ONLY\nINSTALLATION_SHOULD_NOT_ENTER",encoding="utf8")
        for parent,filename,tid in [(home/'sessions/2025/01/02','codex-history.jsonl','qa-current'),(home/'archived_sessions','past.jsonl','qa-past')]:
            parent.mkdir(parents=True,exist_ok=True)
            (parent/filename).write_text(json.dumps(dict(type="session_meta",payload=dict(id=tid,cwd="D:/lab/Project A")))+"\n"+json.dumps(dict(type="event_msg",payload=dict(type="user_message",message="RAW_CHAT_SHOULD_NOT_ENTER")))+"\n")
        (home/"session_index.jsonl").write_text("\n".join(json.dumps({"id":i,"thread_name":n}) for i,n in [("qa-current","双镜校准笔记"),("qa-past","归档中的接线图")]))
        (source.parent/'claude-history.jsonl').write_text(json.dumps(dict(type="user",cwd="D:/lab/Project B",message=dict(role="user",content="探测器标定")))+"\n")
        # Raw-block Zstandard frames split inside a JSON line. No Python
        # compression library is required on the test or end user's machine.
        packed=b""
        sample="\n".join(json.dumps(v) for v in [
            dict(type="session_meta",payload=dict(id="qa-compressed",cwd="D:/lab/Project C")),
            dict(type="event_msg",payload=dict(type="user_message",message="压缩后的对话")),
            dict(type="response_item",payload=dict(type="function_call_output",output="NO_COMMAND")),
            dict(type="response_item",payload=dict(type="message",role="assistant",content=[dict(type="output_text",text="COMPRESSED_ANSWER")]))]).encode()
        for off in range(0,len(sample),115):
            chunk=sample[off:off+115]
            packed+=b"\x28\xb5\x2f\xfd\x20"+bytes([len(chunk)])+((len(chunk)<<3)|1).to_bytes(3,"little")+chunk
        (home/"archived_sessions/compressed.jsonl.zst").write_bytes(packed)
        import zipfile
        with zipfile.ZipFile(project/"synthetic-chat.zip","w") as z:
            def thread(title,visible):
                return dict(conversation_id="source-"+key(title),title=title,current_node="a",mapping={
                    "u":dict(message=dict(author=dict(role="user"),content=dict(parts=[visible]))),
                    "a":dict(parent="u",message=dict(author=dict(role="assistant"),content=dict(parts=["PUBLIC_ANSWER"]))),
                    "other":dict(parent="u",message=dict(author=dict(role="assistant"),content=dict(parts=["WRONG_BRANCH"])))})
            z.writestr("conversations-000.json",json.dumps([thread("不选的聊天","UNSELECTED_QUESTION")]))
            z.writestr("conversations-001.json",json.dumps([thread("相位漂移复测","SELECTED_QUESTION")]))
            z.writestr("attachments/test.txt","NEVER_SEND_ATTACHMENTS")
        if not all_scope:
            from zipfile import ZipFile
            drop=exe.parent/"ChatGPT"
            drop.mkdir(exist_ok=True)
            primary=thread("桌面端实验笔记","CHATGPT_VERSION_1")
            primary.update(conversation_id="wanted",update_time=1700000010)
            archived=thread("归档的桌面对话","UNSELECTED_QUESTION")
            archived.update(is_archived=True)
            with ZipFile(drop/"old.zip","w") as z:
                z.writestr("conversations.json",json.dumps([primary,archived]))
            server.send_study=lambda *args:False
        server.seen=False
        server.response_text="# 光学台架 | 双镜标定\n依据："+source_id+"\n## MEMORY\n两个光阑处光点的位置用于标定。\n## SKILL\n小角度逐镜扰动，先核对机械角单位再计算灵敏度。"
        if all_scope and not claude:
            # Hold the final event back until WebView has observed both the
            # beginning and end of a long manuscript and the real checkpoint.
            def send_study(handler,events,item):
                if server.turn!=1:return False
                text=server.response_text.replace("\n## SKILL",("\n以机械角为准，以光斑位移为观测量，重复采样并记录回差。"*620)+"\n长文末尾已到达\n## SKILL")
                handler.send_response(200)
                handler.send_header("Content-Type","text/event-stream")
                handler.end_headers()
                def emit(event):
                    handler.wfile.write(f"event: {event['type']}\ndata: {local_codex.dump(event)}\n\n".encode())
                    handler.wfile.flush()
                emit(events[0])
                emit({"type":"response.output_item.added","output_index":0,"item":{**item,"status":"in_progress","content":[]}})
                emit({"type":"response.content_part.added","output_index":0,"content_index":0,"item_id":item["id"],"part":{"type":"output_text","text":"","annotations":[]}})
                for offset in range(0,len(text),700):
                    emit({"type":"response.output_text.delta","item_id":item["id"],"output_index":0,"content_index":0,"delta":text[offset:offset+700]})
                for n in range(170):
                    time.sleep(.1)
                    if not (root/"events").is_file() or "longpreview" not in (root/"events").read_text():continue
                    point=json.loads((server.task/"progress.json").read_bytes())
                    assert point["stats"]["chapters"]==1 and "长文末尾已到达" in point["topics"][0]["body"]
                    assert "机械角单位" in point["unfinished"] and not point["finished"]
                    assert "长文末尾已到达" in (server.task/"Twin.md").read_text("utf8")
                    break
                else:raise AssertionError("Preview did not advance before final event")
                # The desktop cancels this stream before the final item. The
                # next client gets a fresh thread, the saved chapter and tail.
                for _ in range(80):
                    if "pausedstudy" in (root/"events").read_text():break
                    time.sleep(.1)
                return True
            server.send_study=send_study
        def respond(body,answers):
            prompt=json.dumps(body,ensure_ascii=False)
            if 'Twin.md' not in prompt:return None
            assert all(v not in prompt for v in ("study_next","study_catalog","mcp__labrelay__","artifact-template-operating-calendar","INSTALLED_ONLY","RAW_CHAT_SHOULD_NOT_ENTER","synthetic@example","镜子小角扰动"))
            assert not any(n in prompt for n in ("past.jsonl","claude-history.jsonl","synthetic-chat.zip","不选的聊天","归档中的接线图","探测器标定","UNSELECTED_QUESTION","read_thread","DesktopChats","CHATGPT_VERSION_"))
            if not all_scope and not claude and server.turn:
                assert server.turn==1 and "桌面端实验笔记" in prompt and "变化 1 份" in prompt
                assert all(s not in prompt for s in ("相位漂移复测","detail.md","codex-history.jsonl","old.zip","new.zip"))
                clips=[p for p in root.rglob("LabTwin-chat-*.md") if p.name in prompt]
                assert len(clips)==1 and "CHATGPT_VERSION_2" in clips[0].read_text("utf8")
                server.response_text="# 光学台架 | 双镜标定\n依据："+source_id+" s"+key("chatgpt\nwanted")+"\n## SKILL\n根据导出包修订，按小角度复查灵敏度。"
                return None
            assert all((n in prompt)!=all_scope for n in ("codex-history.jsonl","LabTwin-chat-","相位漂移复测"))
            if not all_scope:
                clips=list(root.rglob("LabTwin-chat-*.md"))
                assert len(clips)==3
                excerpt="\n".join(p.read_text(encoding="utf8") for p in clips)
                assert "COMPRESSED_ANSWER" in excerpt and "NO_COMMAND" not in excerpt
                assert "CHATGPT_VERSION_1" in excerpt and "桌面端实验笔记" in prompt
                if not claude:
                    changed={**thread("桌面端实验笔记","CHATGPT_VERSION_2"),"conversation_id":"wanted","update_time":1700000020}
                    with ZipFile(drop/"new.zip","w") as z:
                        z.writestr("conversations_000.json",json.dumps([archived,changed,thread("相位漂移复测","SELECTED_QUESTION")]))
                assert "SELECTED_QUESTION" in excerpt and "PUBLIC_ANSWER" in excerpt
                assert not any(text in excerpt for text in ("UNSELECTED_QUESTION","WRONG_BRANCH","NEVER_SEND_ATTACHMENTS"))
            assert "detail.md" in prompt
            if all_scope and not claude and server.turn:
                if server.turn==1:
                    assert "上次中断的半章" in prompt and "机械角单位" in prompt
                    server.response_text="# 光学台架 | 双镜标定\n依据："+source_id+"\n## SKILL\n恢复后核对机械角单位。"
                    (source/"detail.md").write_text("# 两镜标定\n新测量的两光阑光斑位置是参考值，机械角单位 mrad，先校准偏置。",encoding="utf8")
                elif server.turn==2:
                    assert "MEMORY.md" not in prompt and "变化 1 份" in prompt
                    server.response_text="# 光学台架 | 双镜标定\n依据："+source_id+"\n## SKILL\n更新后先校准偏置。"
                else:raise AssertionError("An unchanged notebook should not call a model")
            server.seen=True
            return None
        server.respond=respond
        name="LabTwinStudy-"+uuid.uuid4().hex
        desk=win.checked(win.create_desk(name,None,None,0,0x8F,None))
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            with ThreadPoolExecutor(max_workers=1) as pool:
                pool.submit(exercise,desk,name,exe,root,env).result(timeout=230)
                if not all_scope and not claude:
                    assert not list(root.rglob("LabTwin-chat-*.md"))
                    pool.submit(journey.exercise,desk,name,exe,root,2,env).result(timeout=180)
            saved=root/"Knowledge"/"library"
            assert server.seen
            if not claude:assert len(list(saved.glob("Archive-*/keep.md")))==1
            state=json.loads((saved/"Drafts/progress.json").read_text(encoding="utf8"))
            assert sum(s["kind"]=="chat" for s in state["sources"].values())==(0 if all_scope else 4)
            assert not list(root.rglob("LabTwin-chat-*.md"))
            assert state["finished"] and state["stats"]["chapters"]==2 and state["stats"]["cited"]==(2 if not all_scope and not claude else 1)
            if all_scope and not claude:
                assert server.turn==3 and not state.get("unfinished")
                assert "长文末尾已到达" in str(state["topics"]) and "更新后先校准偏置" in str(state["topics"])
                print("PASS: interrupted manuscript, resumed chapter, changed-file only and unchanged skip")
            assert bool(state["chats"])!=all_scope and state["framework"]==5
            if not all_scope:
                registry=json.loads((root/"LOCALAPPDATA/LabTwin/chat-imports.json").read_bytes())
                assert len(registry["files"])==1 and len(registry["selected"])==2
                assert "CHATGPT_VERSION" not in str(registry)
                assert not (root/"Knowledge/Requests").exists()
                if not claude:
                    assert server.turn==2 and "导出包修订" in str(state["topics"])
                    print("PASS: process restart, stable thread IDs, only changed conversation delivered, unchanged rerun skipped")
                print("PASS: selected exports only, remembered ZIP + auto-discovery, no external handoff")
            assert "INSTALLATION_SHOULD_NOT_ENTER" not in str(state)
            assert len(list((root/"Knowledge"/bot/"Published/v1").rglob("*.md")))==2
            assert not (root/"Knowledge"/bot/"Drafts").exists()
            portable=(saved/"Twin.md").read_text("utf8")
            assert "双镜标定" in portable and source_id not in portable and "## SKILL" in portable
            if all_scope:
                assert "温度计标定" not in portable and "探测器增益" not in portable
                print("PASS: pasted notebooks recognized next to EXE and under Knowledge, not implicitly deployed or re-exported")
            print("PASS: standalone client, native tool context, no source copies, optional chats, project -> module -> two chapters",kind,flush=True)
        finally:
            server.shutdown()
            win.close_desk(desk)

if __name__=="__main__":run(sys.argv[1] if len(sys.argv)>1 else "codex")
