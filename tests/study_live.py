"""Opt-in. Runs one synthetic study with the signed-in Codex CLI. Uses model quota.
No original memories, research data, chat logs, Feishu traffic or deployment."""
import sys,os,uuid,json,tempfile,shutil
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
from local_codex import test_profile
from chooser import exercise
import journey,window_probe as win

def main():
    many=sys.argv[1:]==["--synthetic-topics"]
    chats=sys.argv[1:]==["--synthetic-chatgpt"]
    if not many and not chats and sys.argv[1:]!=["--synthetic-codex"]:raise SystemExit("Explicit opt-in required")
    with tempfile.TemporaryDirectory(dir=journey.ROOT,prefix="synthetic-optics-") as temporary,test_profile() as tmp:
        root=Path(tmp);project=Path(temporary)
        os.environ["LABTWIN_STUDY_FOLDER"]=temporary
        os.environ["LABRELAY_QA_PREFIX"]="live-study-"
        exe=journey.build(root,pilot="study-live",study_all=chats)
        if chats:
            import zipfile
            data=exe.parent/"ChatGPT"; data.mkdir(exist_ok=True)
            cases=["模拟探测器测试，读出时必须先扣暗计数，已复测零点为 7931。","同一探测器的增益设置是 4723，要在扣暗计数以后再除。","模拟探测器的饱和阈值是 39181，超过阈值舍弃该次测量。","不应提交 UNSELECTED_SENTINEL"]
            rows=[dict(conversation_id="probe-"+str(i),title="模拟探测记录 "+str(i),current_node="c",mapping={"c":dict(message=dict(author=dict(role="user"),content=dict(parts=[s])))}) for i,s in enumerate(cases)]
            with zipfile.ZipFile(data/"official.zip","w") as z:z.writestr("conversations.json",json.dumps(rows))
        bot="pilot-"+root.name[-12:]
        source=root/"CLAUDE_CONFIG_DIR/projects/lab/memory"
        source.mkdir(parents=True)
        (source/"MEMORY.md").write_text("# 模拟光学案例\n[双镜光路校准实验原文](mirror.md)",encoding="utf8")
        (source/"mirror.md").write_text("""# 双镜对齐（全部为模拟数据）
记录于这次模拟。光束有水平位置、角度两个自由度。镜子 M1、M2 和孔径 D1、D2 按此顺序排列。
调整前两个孔径处水平偏差为 +0.30 mm 和 +0.60 mm。
M1 单独以机械角度 +0.10 mrad 微调时，两处偏差增量 +0.12 mm 和 +0.20 mm。
M2 单独以机械角度 +0.10 mrad 微调时，两处偏差增量 +0.04 mm 和 +0.12 mm。
先前把反射角和机械角都乘过 2，导致修正不足。后续直接用机械旋钮 mrad 做标定，代码在 align.py。
最后一次 M2 回零后 D1 仍有 +0.03 mm 的差别。怀疑回差或光源漂移，未确定。
一般希望对齐后两处绝对残差都小于 20 微米。我习惯输出先结论和单位，再列复测方法，原始记录与推导分开。""",encoding="utf8")
        (project/"Research").mkdir()
        (project/"Research/align.py").write_text("""# Recorded increments per 0.10 mrad of mechanical tilt
import numpy as np
def correction():
    influence=np.array([[0.12,0.04],[0.20,0.12]])/0.10
    return np.linalg.solve(influence,[-0.30,-0.60])
""",encoding="utf8")
        if many:
            source2=root/"CLAUDE_CONFIG_DIR/projects/model/memory"
            (source2/"notes").mkdir(parents=True)
            (source2/"MEMORY.md").write_text("# 模拟光学案例 · 数值项目\n- [主方程约定](notes/rabi.md)\n- [修订](notes/correction.md)\n# 无关项目\n[无关](notes/hidden.md)",encoding="utf8")
            (source2/"notes/hidden.md").write_text("UNRELATED_TOPIC_NOT_FOR_IMPORT",encoding="utf8")
            (source2/"notes/rabi.md").write_text("""# Rb87 计算练习
这里只研究假想的有效二能级近似。基态 g、激发态 e，初态 g，旋波近似。忽略其他超精细能级。
约定在 (g,e) 基底中 H/ℏ = [[0, Ω/2], [Ω/2, -Δ]]。弛豫算符 sqrt(Γ)|g><e|，另有纯退相干率 γφ，定义为非对角相干的额外衰减率。
记录 A 早期草案把 100 kHz 当 Ω，π 脉冲算成 31.4 微秒。请查后来的勘误。
我先用无耗散共振解验程序，然后检查有耗散时密度矩阵迹、厄米性和本征值，还要做步长减半。""",encoding="utf8")
            (source2/"notes/correction.md").write_text("""# 数值实验修订记录 B，替代 A 的单位
修订为 Ω/(2π)=100 kHz，程序统一输入角频率，内部用每微秒。共振无耗散的 π 脉冲应为 5 μs。
我希望同图列出基态和激发态，两周期 401 个采样点，图上注明模型与单位。
这里的角频率换算和实验机械转角没有任何等价关系。没有提供这台仪器的 Γ、γφ 数字或真实数据。""",encoding="utf8")
        work=root/"Knowledge"/"library"/"Drafts"
        env={k:os.environ.get(k,"") for k in ("HTTP_PROXY","HTTPS_PROXY","ALL_PROXY","NO_PROXY")}
        env["CODEX_HOME"]=os.environ.get("CODEX_HOME",str(Path.home()/".codex"))
        if many:env["JOURNEY_RESUME"]="1"
        name="LabTwinLiveStudy-"+uuid.uuid4().hex
        desk=win.checked(win.create_desk(name,None,None,0,0x8F,None))
        try:
            with ThreadPoolExecutor(max_workers=1) as pool:
                pool.submit(exercise,desk,name,exe,root,env).result(timeout=1440)
        finally:
            win.close_desk(desk)
            if work.is_dir():
                path=journey.ROOT/"build"/("optical-study-"+name[-7:])
                shutil.copytree(work,path,ignore=shutil.ignore_patterns(".lock"))
                print("Synthetic output:",path.name,flush=True)
                data=json.loads((work/"progress.json").read_text(encoding="utf8"))
                print("Finished:",data.get("finished"),"stats:",data.get("stats"),flush=True)
                assert data.get("finished") and data["stats"]["questions"]<=10 and "UNRELATED_TOPIC_NOT_FOR_IMPORT" not in str(data)
                assert data["stats"]["chapters"]>0
                if chats:
                    body=" ".join(row["body"] for row in data["topics"])
                    assert all(n in body.replace(",","") for n in ("7931","4723","39181")) and "UNSELECTED_SENTINEL" not in body
                    assert data["stats"]["chats"]==3 and data["stats"]["uncited"]==0
                    print("PASS: signed-in local Codex read three selected exports and returned every synthetic value, with references")
if __name__=='__main__':main()
