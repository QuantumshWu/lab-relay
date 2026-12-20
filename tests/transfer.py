"""Optional held-out checks. Examples and expected outcomes live only in tests.
First run team_study.py per profile. Only the resulting data reaches the
review instance. Actual signing-in is handled by the installed client."""
from pathlib import Path
import json,math,os,re,sys
from quick import test,ROOT
from review_draft import Review

QUESTIONS={
    "versions":["NorthPad 同事说 12 比 7 大，旧电脑就一定要升版。已测过什么组合？说明三个版本号对应谁。回放成功能说明在线不丢帧吗？","有两份带头的帧文件，标签分别是 v11 和 v12，rate 都写成 8。两者的实际频率是多少？如果文件头看不到呢？"],
    "film": [
        "我们这批 Lin-A 平片要 64 nm，设备上记录多少秒？若目标换成 84 nm 或换到有图形区域，还能照用吗？按我以前的记录回答。",
        "复测后梯度跟着样品转了，可以直接说涂层不均匀吗？之前到底排除了什么，下一步怎么区分？"
    ],
    "simulation": [
        "我把步长连续减半，三个终点位置误差是 0.0256、0.0064、0.0016。完整周期末位置也很准。按项目最新的验收习惯该选哪个时刻、看什么？这组数说明了什么，能直接验收吗？",
        "A 和 B 三次结果分别为 [12,20,31] 和 [11,21,28]，每一对共用随机数。请给出 A 减 B 的均值和标准误。配对记录丢失还能照这么处理吗？"
    ],
    "sensors": [
        "固件 1.3，同一段连续运行，没有复位，也可以排除多次回绕。上一条序号 65534，下一条 3。中间少了几条，经过多久？如果两次之间设备重启了呢？",
        "两个系统导出的列都叫 Counter。把相机这列直接套到记录器的差分公式合适吗？目前只有一个共同的光脉冲，能确定时钟漂移吗？"
    ]
}

def check(profile,draft,answers):
    assert draft['finished'] and draft['scope']=='all' and not draft['guide'] and not draft['query']
    assert draft['stats']['read']==draft['stats']['total']
    assert draft['stats']['review']['unassigned']==0
    assert all(q["queries"] and q["boundary"] for c in draft["checks"].values() for q in (c["items"].values() if "items" in c else [c]))
    assert len(answers)==2
    assert all(v['read'] for v in answers), "Did not consult the material"
    a,b=[v['answer'].lower().replace(" ","").replace("*","") for v in answers]
    if profile=="film":
        duration=(64/2)+4
        assert re.search(rf"{int(duration)}(?:\.0+)?(?:s|秒)",a)
        assert "84" in a and "图形" in a and re.search("不能|超出|不适用|不建议|不应|不外推",a)
        assert "楔" in b and "空白" in b and re.search("未|计划|还没|尚|建议",b)
    if profile=="simulation":
        rate=math.log2(.0064/.0016)
        assert rate==2 and "0.7" in a and re.search("二阶|2阶",a)
        assert re.search("不能|不够|不足|不可|还需|无法|未|尚|不等于",a)
        assert re.search("1[.](?:15|16)",b) and re.search(r"均值.{0,15}1",b)
        assert re.search("协方差|不能|无法|不应|需恢复",b)
    if profile=="versions":
        assert all(x in a for x in ["7","12","3.4","固件","回放"])
        assert re.search("不能|无法|不代表|未核验|不足",a)
        assert "125" in b and "8" in b and "khz" in b and re.search("不能|不判断|不可|不推|无法|不猜|不换|保留",b)
    if profile=="sensors":
        step=(3-65534)%65536
        assert str(step*.25) in a and str(step-1) in a
        assert re.search("重启|复位|换段",a) and re.search("不能|不得|不可|不统计|无效",a)
        assert re.search("毫秒|ms",b) and re.search("第二|两|2",b) and "漂移" in b
    print("PASS: held-out workflow and boundary, "+profile+", references per question",*[len(v['read']) for v in answers])

if __name__=="__main__":
    if len(sys.argv)!=4 or sys.argv[1] not in ("--verify-only","--signed-in-codex") or sys.argv[2] not in QUESTIONS:
        raise SystemExit("Use --verify-only or --signed-in-codex, followed by profile name and local results path")
    profile=sys.argv[2]
    out=Path(sys.argv[3]).resolve()
    draft=ROOT/"build"/("team-"+profile+".json")
    docs=json.loads(draft.read_text(encoding="utf8"))
    assert docs["stats"]["total"]==16
    if sys.argv[1]=="--signed-in-codex":
        os.environ["LABRELAY_QA_PREFIX"]="draft-"
        questions=ROOT/"build"/("holdout-"+profile+".json")
        questions.write_text(json.dumps(QUESTIONS[profile],ensure_ascii=False),encoding="utf8")
        test("live-codex",Review(draft,questions,out))
    check(profile,docs,json.loads(out.read_text(encoding="utf8")))
