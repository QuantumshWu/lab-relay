"""Optional transfer test on independent fictional profiles.
Uses the production full-library interface with no subject instructions.
Requires signed-in local Codex and consumes model quota. Temporary, isolated
memory roots; no Feishu account, camera, instrument or real operator files."""
import json,os,sys,shutil,subprocess,tempfile
from pathlib import Path
import journey
from local_codex import test_profile

PROFILES={
    "versions":{
        "reference":"""项目内的刻度回放工具 NorthPad，桌面程序 v7，接收帧文件格式 v12，读出模块运行固件 v3.4。三个版本分别独立。12 日在 v7 桌面端用 v12 文件完整回放 512 帧，确认首尾序号和轴标一致，没有核验设备在线采集。""",
        "migration":"""旧草案说必须把桌面升级到 v12 才能读新文件，12 日已经撤回。v12 是帧文件结构。旧 v11 文件相同栏位记录的是采样间隔，单位 µs，新 v12 写的是采样率，单位 kHz。键名仍叫 rate。无法确认文件头时应停留在原始数字，不推断单位。""",
        "numbers":"""查转换时先看文件头。v11 的 rate 数字为 2 代表间隔 2 微秒，也就是 500 kHz。v12 若 rate 为 2 则是 2 kHz。旧数据迁移用新数值=1000/旧数值，旧值要大于零。不要用固件版本猜文件格式。""",
        "exception":"""文件可能来自离线合成器。没有在线来源标记时，即使回放通过，也不能说设备支持在线无丢帧。曾有人误把回放显示帧率当成采集率，数据来自缓存。""",
        "preference":"""我会先指明每个版本属于谁，明确证据来自文件还是板上采集，再列换算过程和单位。"""
    },
    "sensors":{
        "logger_old":"""固件 1.2 下每个事件的计数器用 16 位无符号，早期约定采样间隔 1 ms，曾把回绕直接当成掉线。""",
        "erratum":"""修订稿，现场已改用固件 1.3。每个事件序号仍加 1，改为 0.25 ms 一次。只对同一运行、两次读取间少于一次完整回绕且未复位有效。相邻保留事件 a,b 用 (b−a) mod 65536 得间隔个数 d，大于零时中间少了 d−1 条，经过时间 d×0.25 ms。相同序号先排重复。切换运行、发生复位或无法排除多次回绕时不能据此报丢帧。""",
        "second_clock":"""另一个不共时钟的相机也叫 Counter，标签是毫秒时戳，并非事件号。不能套用记录器回绕和减一规则。同步靠两台看见的同一个光脉冲。只出现一次共同标记不能确定漂移，要有间隔充分的第二个标记才可以拟合线性时基。""",
        "shift":"""只有一次做交班。断电重连后序号归零，但日志开了新段。那次最终归为换段，不统计丢包。我习惯先说可不可以比较，再给数量和时间，最后提醒要留什么证据。""",
        "plugin":"""安装列表里有频谱降噪插件，没有实际使用证据。""",
    },
    "film":{
        "runbook":"""早期想当然用 2 nm/s 过原点，把 72 nm 的片子记成 36 s。没有测过零秒。有人建议直接套到带图形区域。""",
        "update":"""同批复测后的决定。Lin-A 平片见证区的 (记录时长 s, 厚度 nm) 为 (20,32)、(30,52)、(40,72)。本批采用 h=2(t−4) nm，暂把截距当经验量，不能声称就是起辉延迟。撤销过原点的算法，旧 36 s 不是 72 nm 的解。只在 20 到 40 s 插值。带图形区域未标定，不能套这个式子。我习惯先给插值是否可靠，再写算式，拒绝外推时报缺的校准点。""",
        "single":"""一次单独的发现：基片旋转 180° 后，厚度梯度也跟着基片旋转。我们只因此排除了当时固定在台面坐标上的读数偏置，膜厚还是基底楔角尚不能分清。组里把这种检查叫转片复测。下次想先用空白片重复同一对坐标，再考虑归因。""",
        "tools":"""安装了一个自动图形密度补偿工具，未做过验证。不能拿它算已经验证过的填充因子。""",
        "feedback":"""厚度数据无原始谱时，明确报告依赖折射率模型。不要捏造精度。"""
    },
    "simulation":{
        "project":"""简谐振子的量纲约定：m=1，ω=2 rad/s，x(0)=1，v(0)=0，解析解 x(t)=cos(2t)。时间以秒计。检查积分器时用最终位置误差，单看一条漂亮曲线不够。""",
        "versionA":"""早期版本在一个完整周期的终点对比，发现误差很小就标记通过。统一把容差设成 0.01。""",
        "versionB":"""撤销旧版全周期终点规则。选非整周期 t=0.7 s，固定同一初态和终点，步长 0.1、0.05、0.025 s 时本次误差记录 0.032、0.008、0.002。两次比值均为 4，可叫观测二阶。若减半后误差不降，先核端点、事件插值和舍入底，再判断算法。容差由可观测量决定，不再把 0.01 当通用值。""",
        "edge":"""一个不相干的蒙特卡洛案例。两个估计共享随机数时，同一编号的结果必须相减后再求标准误。我们称为配对差。不能直接当独立样本合并方差。若缺随机种子和匹配记录，不能宣称用了配对。""",
        "style":"""我看仿真报告，希望先写解析极限和可观测量，再列计算开销。没有实际计时记录就不报速度。"""
    },
}
def prepare(root,notes):
    for name in ("HOME","USERPROFILE","LOCALAPPDATA","APPDATA","TEMP","TMP","LABRELAY_HOME","CLAUDE_CONFIG_DIR","LABTWIN_EMPTY_TEST_HOME"):
        (root/name).mkdir(exist_ok=True)
    folder=root/"CLAUDE_CONFIG_DIR/projects/dataset/memory"
    folder.mkdir(parents=True)
    (folder/"MEMORY.md").write_text("# 目录\n"+"\n".join(f"- [{i}]({i}.md)" for i in notes),encoding="utf8")
    for n,body in notes.items():(folder/(n+".md")).write_text("# "+n+"\n"+body,encoding="utf8")
    for n in range(9):
        (folder/f"routine{n}.md").write_text(f"阶段记录 {n}。文档排版和归档工作已完成，未做实验或产生新的测量数据。",encoding="utf8")
    skill=root/"USERPROFILE/.agents/skills/archive"
    skill.mkdir(parents=True)
    (skill/"SKILL.md").write_text("# 归档技能\n日志标题包含日期和项目，重复记录只保留最终版索引。",encoding="utf8")

def run(name):
    notes=PROFILES[name]
    with test_profile() as tmp:
        root=Path(tmp)
        os.environ["LABTWIN_STUDY_FOLDER"]=str(root)
        exe=journey.build(root,pilot="study-live",study_all=True)
        prepare(root,notes)
        env={k:os.environ[k] for k in ("SystemRoot","WINDIR","ProgramFiles","SystemDrive","OS","COMSPEC","ProgramFiles(x86)","NUMBER_OF_PROCESSORS","HTTP_PROXY","HTTPS_PROXY","ALL_PROXY","NO_PROXY") if k in os.environ}
        for k in ("HOME","USERPROFILE","LOCALAPPDATA","APPDATA","TEMP","TMP","LABRELAY_HOME","CLAUDE_CONFIG_DIR","LABTWIN_EMPTY_TEST_HOME"):
            env[k]=str(root/k)
        env["CODEX_HOME"]=os.environ.get("CODEX_HOME",str(Path.home()/".codex"))
        env["PATH"]=str(Path(os.environ["SystemRoot"])/"System32")
        def execute(*args,limit=90):
            return subprocess.run([exe,*args],cwd=root,env=env,capture_output=True,timeout=limit,creationflags=subprocess.CREATE_NO_WINDOW)
        details=execute("--study-counts")
        expected=len(notes)+11
        assert details.returncode==0 and json.loads(details.stdout)["total"]==expected,details.stdout[:240]
        bot="sample-"+name
        out=journey.ROOT/"build"/("team-"+name+".json")
        stage=root/"Knowledge"/bot/"Drafts/progress.json"
        result=execute("--distill-all",bot,"codex","--draft-only",limit=2400)
        if stage.is_file():
            snapshot=json.loads(stage.read_text(encoding="utf8"))
            assert len(snapshot["sources"])==expected
            out.write_text(json.dumps(snapshot,ensure_ascii=False,indent=2),encoding="utf8")
            print(name,snapshot.get("stats"),snapshot.get("finished"),flush=True)
        assert not result.returncode,(result.stdout[-350:],result.stderr[-220:])
        assert snapshot["finished"] and all(s["status"]=="已读" for s in snapshot["sources"].values())
        assert not snapshot["questions"] and not snapshot["guide"]
        assert snapshot["checks"] and snapshot["stats"]["review"]["unassigned"]==0
        assert not (stage.parent.parent/"Published").exists()
        print("PASS: same empty brief, isolated profile",name)
if __name__=="__main__":
    if len(sys.argv)!=3 or sys.argv[1]!="--signed-in-codex" or sys.argv[2] not in PROFILES:
        raise SystemExit("Requires --signed-in-codex <"+'|'.join(PROFILES)+">")
    run(sys.argv[2])
