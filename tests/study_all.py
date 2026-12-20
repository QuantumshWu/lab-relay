"""Synthetic whole-library fixture for both real Windows clients. No network calls."""
import hashlib,json

def fixture(server,root,source,home,bot,linked,doc):
    for index in range(452):
        body="two mirrors and two angles, a correction needs data."
        if index==1:body="response line\n"*960+"LONG_DOCUMENT_END"
        (source/f"s{index:03d}.md").write_text(f"# Memory {index}\n{body}",encoding="utf8")
    for index in range(50):
        folder=home/"skills"/f"s{index:03d}"
        folder.mkdir(parents=True)
        (folder/"SKILL.md").write_text(f"# Skill {index}\nCheck units before computing.",encoding="utf8")
    skill="s"+hashlib.sha256(b"Codex:skills/s049/skill.md").hexdigest()[:16]
    start=[
        ("study_catalog",{}),
        ("study_propose",dict(files=["align.py"],reason="可否选择研究文件？")),
        ("ask_user",dict(question="请提供一个文件？",options=["上传","不提供"])),
        ("study_skip",dict(sources=[linked],reason="模拟漏读")),
        ("study_read",dict(sources=[linked,skill])),
        doc("OVERVIEW","双镜对齐和单位核对。",[linked],"研究地图"),
        doc("MEMORY","记录双镜对齐时的观测量。",[linked]),
        ("complete_task",dict(summary="过早完成，必须拦截。",success=True)),
    ]
    end=[
        doc("SKILL","用双孔偏差估计两个机械转角。先核对单位。",[linked,skill]),
        ("show_report",dict(text="已读完本机记忆和技能。无需额外文件。")),
        ("complete_task",dict(summary="已整理本机全量资料。",success=True))
    ]
    def respond(body,answers):
        n=server.turn
        whole=json.dumps(body,ensure_ascii=False)
        assert "NEVER_READ_UNAPPROVED" not in whole and "synthetic@example" not in whole
        if n==0:assert "study_next" in whole and "全量蒸馏" in whole
        checkpoint=json.loads((root/"Knowledge"/bot/"Drafts/progress.json").read_text(encoding="utf8"))
        s=checkpoint['stats']
        assert s['total']==505 and not checkpoint['query'] and not checkpoint.get('chats')
        assert not s['questions'] and not s['excluded']
        if n<len(start):return start[n]
        if s['read']!=505:
            assert n<40 and not checkpoint["finished"]
            print("No-file study",s['read'],s['partial'],flush=True)
            return ("study_next",{})
        if not end:return None
        return end.pop(0)
    return respond

def verify(saved,kind):
    data=json.loads((saved/"Drafts/progress.json").read_text(encoding="utf8"))
    assert data["scope"]=="all" and data["finished"] and not data["questions"]
    assert data["stats"]==dict(read=505,total=505,excluded=0,partial=0,chapters=3,questions=0,review=dict(unassigned=0,checked=1,topics=1))
    assert len(data["routes"])>=500
    assert any("原文定位失败" in line["text"] for line in data["log"] if line["kind"]=="error")
    preview=(saved/"Drafts/INDEX.md").read_text(encoding="utf8")
    assert "两镜系统调节先观测什么" in preview and "SKILL.md" in preview
    assert len(data["done"])==505 and len(data["sources"])==505
    assert all(v["status"]=="已读" and v["read_to"]==v["characters"] for v in data["sources"].values())
    assert any(v["read_to"]>12500 for v in data["sources"].values())
    assert any(e["kind"]=="error" and "全量蒸馏尚有" in e["text"] for e in data["log"])
    assert len(list((saved/"Published/v1").rglob("*.md")))==2
    assert any("先标定机械角" in f.read_text(encoding="utf8") for f in (saved/"Published/v1").rglob("SKILL.md"))
    print("PASS: full library",kind,"505 of 505, zero files, no prompts, long note and premature finish checked")

def with_audit(author,source,linked):
    actions=None
    def route(body,output):
        nonlocal actions
        payload=json.dumps(body,ensure_ascii=False)
        if "LabTwin · 专题独立校对" not in payload:
            return author(body,output)
        if actions is None:
            data=json.loads(source.read_text(encoding="utf8"))
            assert data["reviewing"] and not data["finished"]
            used=set(a for t in data["topics"] if t["section"]!="OVERVIEW" for a in t["sources"])
            pending=[k for k,v in data["sources"].items() if v["approved"] and not v["index"] and k not in used]
            proof=dict(key="双镜对齐",queries=["两镜系统调节先观测什么？"],answer="先标定机械角和光点位移的关系。",boundary="只适用于小角线性区。",source=linked)
            actions=[("study_pending",{}),("complete_task",dict(success=True,summary="校对不完整，必须拦截。")),
                ("study_topic",dict(key="双镜对齐")),("study_read",dict(sources=[linked])),
                ("study_check",dict(**proof,anchor="虚构而且从未出现的依据")),
                ("study_check",dict(**proof,anchor="记录两个光阑处光点位置"))]
            groups=[{"sources":pending[i:i+24],"use":"duplicate","why":"重复记录不导致任何步骤或条件改变。"} for i in range(0,len(pending),24)]
            for j in range(0,len(groups),16):
                actions.append(("study_account",dict(groups=groups[j:j+16])))
            actions.extend([("study_pending",{}),("show_report",dict(text="专题查阅与版本核对完毕。")),
                ("complete_task",dict(summary="已回查来源。",success=True))])
        if not actions:return None
        step=actions.pop(0)
        print("Review fixture",step[0],flush=True)
        return step
    return route
