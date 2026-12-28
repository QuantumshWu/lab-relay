"""One-click update in the packaged UI, with an in-memory stand-in for Rust."""
import io
from pathlib import Path
from PIL import Image
from playwright.sync_api import sync_playwright
import zxingcpp
root=Path(__file__).resolve().parents[1]
STUB=r"""window.requests=[];window.release={version:"9.9.9",available:false,detail:"已是最新版本。"}
const bot=(id,name,more)=>({id,name,users:["ou_one"],appReady:true,configReadable:true,runtimeCurrent:!!more?.now,behind:!more?.now,permitted:true,version:1,...more})
window.bots=[bot("bot-a","甲"),bot("bot-b","乙"),bot("bot-c","丙",{now:true}),bot("bot-d","草稿",{appReady:false})]
const lacks=args=>{const left=window.needs?.[args?.id]??0,review=window.review?.includes(args?.id)
  return {left,note:review?"正在等管理员审核。":"",url:left&&!review?"https://open.feishu.cn/page/scope-apply?clientID="+args.id:null,opened:args?.open===true}}
window.ipc={postMessage(raw){
  const {op,seq,args}=JSON.parse(raw);requests.push({op,args})
  const values={list:bots,localRobots:[],models:[],agentLast:null,discoverMaterials:{items:[]},materials:[],knowledgeOpen:{topics:[]},checkUpdate:release,
    installUpdate:window.blocked?{version:release.version,detail:"没有权限替换当前程序。",path:"C:/updates/LabTwin.exe"}:{version:release.version,installed:true},
    agentDiscover:[{kind:"codex",version:"1",available:true,path:"C:/codex.exe"}],updateRobot:{changed:true,reach:window.reach?.[args?.id]??0},probe:{installed:true,engine:!window.asleep,compose:true,detail:"等待 Docker 启动。"},permissions:lacks(args)}
  if(op==="prepareEnvironment")setTimeout(()=>window.asleep=false,300)
  const error=op==="updateRobot"&&args.id==="bot-b"?"文件被占用。":op==="checkUpdate"&&window.offline?"无法连接 GitHub。":undefined
  if(op==="updateRobot"&&!error)Object.assign(bots.find(b=>b.id===args.id),{runtimeCurrent:true,behind:false})
  if(op==="permissions"&&!values.permissions.left)bots.find(b=>b.id===args.id).permitted=true
  setTimeout(()=>window.deliver(error?{seq,error}:{seq,value:Object.hasOwn(values,op)?structuredClone(values[op]):{}}))
}}
"""
with sync_playwright() as playwright:
    installed=list((Path.home()/"AppData/Local/ms-playwright").glob("chromium_headless_shell-*/**/*headless*shell.exe"))
    browser=playwright.chromium.launch(headless=True,executable_path=str(installed[-1]) if installed else None)
    errors=[]
    def start(extra="",hash="",width=750):
        page=browser.new_page(viewport={"width":width,"height":555})
        page.on("pageerror",lambda e:errors.append(str(e)))
        page.set_default_timeout(4000)
        page.add_init_script(STUB+extra)
        if not hash:page.add_init_script("if(!window.keep)for(const b of bots)Object.assign(b,{runtimeCurrent:true,behind:false})")
        page.goto((root/"build/web/index.html").as_uri()+hash)
        page.locator(".manage-local").wait_for()
        if not hash and "keep" not in extra:page.wait_for_function("requests.some(r=>r.op==='checkUpdate')")
        page.wait_for_timeout(120)
        return page
    def calls(page,op):return page.evaluate("op=>requests.filter(r=>r.op===op).map(r=>r.args)",op)
    newer="release.available=true;release.detail='发现新版本 v9.9.9，已验证发布者签名。';"
    offer=lambda page:page.get_by_role("button",name="更新到 v9.9.9",exact=True)
    shot=lambda page,name:page.screenshot(path=root/"build"/f"update-{name}.png")
    read=lambda page:[r.text for r in zxingcpp.read_barcodes(Image.open(io.BytesIO(page.screenshot())))]

    # Nothing new, or GitHub out of reach: the window stays as it was.
    for extra in ("","window.offline=true;"):
        page=start(extra)
        assert offer(page).count()==0 and page.locator(".strip:visible").count()==0
        page.get_by_role("button",name="管理",exact=True).click()
        page.get_by_role("button",name="检查更新",exact=True).click()
        page.get_by_text("无法连接 GitHub。" if extra else "已是最新版本。",exact=True).wait_for()
        page.close()

    # One click and the confirmation. The program ends only after it was replaced.
    for width in (750,460):
        page=start(newer,width=width);offer(page).wait_for();shot(page,f"offer-{width}")
        assert page.locator("button.primary:visible").count()<=1
        size=page.locator("#surface").evaluate("e=>[e.clientWidth,e.scrollWidth]");assert size[1]<=size[0]+2,size
        offer(page).click();page.get_by_role("button",name="取消",exact=True).click()
        assert not calls(page,"installUpdate")
        page.evaluate("bots[0].busy=true");offer(page).click()
        page.get_by_text("「甲」正在执行任务，更新会让它中止。",exact=False).wait_for();shot(page,f"ask-{width}")
        page.get_by_role("button",name="全部更新",exact=True).click()
        page.wait_for_function("requests.some(r=>r.op==='exit')")
        assert calls(page,"installUpdate")==[{"version":"9.9.9"}]
        page.close()

    # The same from 「管理」, where the folder of the program is read-only.
    page=start("window.blocked=true;")
    page.evaluate(newer)
    page.get_by_role("button",name="管理",exact=True).click()
    page.get_by_role("button",name="检查更新",exact=True).click()
    offer(page).wait_for();shot(page,"manage");offer(page).click()
    page.get_by_role("button",name="全部更新",exact=True).click()
    page.get_by_text("C:/updates/LabTwin.exe",exact=False).wait_for()
    assert not calls(page,"exit");page.close()

    # The new program renews all robots by itself, one after the other, says what the list of members means now, and names the
    # one that failed. Its button stays until that one is done as well.
    page=start("window.reach={'bot-a':2};",hash="#updated")
    page.get_by_text("乙：文件被占用。",exact=False).wait_for();shot(page,"robots")
    assert [a["id"] for a in calls(page,"updateRobot")]==["bot-a","bot-b"] and not calls(page,"prepareEnvironment")
    page.get_by_role("button",name="知道了",exact=True).click()
    page.get_by_text("「甲」的 2 位实验操作成员以前只能运行准备好的程序",exact=False).wait_for();shot(page,"reach")
    page.get_by_role("button",name="知道了",exact=True).click()
    page.get_by_text("机器人 甲 已换成新版。",exact=False).wait_for()
    everything=page.get_by_role("button",name="全部更新",exact=True);everything.wait_for();shot(page,"left")
    everything.click();page.get_by_text("「乙」还没有换成 v",exact=False).wait_for();shot(page,"again")
    page.close()

    # A running task was not named by the question of an older version, so this one asks. The later question has named it.
    page=start("bots[0].busy=true;",hash="#updated")
    page.get_by_text("「甲」正在执行任务，更新会让它中止。",exact=False).wait_for();shot(page,"busy")
    assert not calls(page,"updateRobot")
    page.get_by_role("button",name="取消",exact=True).click();page.wait_for_timeout(150)
    assert not calls(page,"updateRobot");page.close()
    page=start("bots[0].busy=true;",hash="#updated-all")
    page.get_by_text("乙：文件被占用。",exact=False).wait_for();page.close()

    # Somebody replaced the program by hand while Docker was off: one question when it opens, Docker is started for it.
    page=start("window.keep=window.asleep=true;")
    page.get_by_text("「甲」「乙」还没有换成 v",exact=False).wait_for();shot(page,"by-hand")
    page.get_by_role("button",name="全部更新",exact=True).last.click()
    page.get_by_text("正在启动 Docker Desktop",exact=False).wait_for()
    page.get_by_text("乙：文件被占用。",exact=False).wait_for()
    assert calls(page,"prepareEnvironment")==[{"action":"docker_start"}] and len(calls(page,"updateRobot"))==2
    page.close()

    # An old program that was opened again does not offer its own files, and warns whoever asks for them.
    page=start("window.keep=true;bots.splice(1);bots[0].newer='99.0.0';")
    everything=page.get_by_role("button",name="全部更新",exact=True);everything.wait_for()
    assert page.locator("dialog[open]").count()==0
    everything.click();page.get_by_text("「甲」用的是更新的 v99.0.0，这样会退回旧版。",exact=False).wait_for();shot(page,"older")
    page.close()

    # Both robots lack permissions this version needs. One dialog shows a code for the phone, one robot after the other. The browser
    # of this computer is only opened on request. Put off, the button stays with the robot until everything is granted, and then the
    # dialog closes by itself.
    both="window.needs={'bot-a':2,'bot-e':1};bots[1]=bot('bot-e','戊',{permitted:false});bots[0].permitted=false;"
    page=start(both,hash="#updated")
    page.get_by_text("还差 2 项。",exact=True).wait_for();shot(page,"permit")
    assert page.locator("dialog[open]").count()==1 and page.get_by_text("还差 1 项。",exact=True).count()==1
    assert calls(page,"permissions")==[{"id":"bot-a","open":False},{"id":"bot-e","open":False}]
    assert read(page)==["https://open.feishu.cn/page/scope-apply?clientID=bot-a"]
    page.get_by_role("button",name="在电脑上打开",exact=True).click();page.wait_for_function("requests.some(r=>r.op==='permissions'&&r.args.open)")
    assert calls(page,"permissions")[-1]=={"id":"bot-a","open":True}
    # An administrator has the first one now: the next robot has its turn.
    page.evaluate("window.review=['bot-a']");page.get_by_text("扫码开通「戊」的权限",exact=True).wait_for(timeout=15000);shot(page,"permit-next")
    page.get_by_text("还差 2 项。正在等管理员审核。",exact=True).wait_for()
    assert read(page)==["https://open.feishu.cn/page/scope-apply?clientID=bot-e"]
    page.evaluate("window.review=[]")
    page.get_by_role("button",name="以后再说",exact=True).click()
    page.get_by_text("机器人 甲、戊 已换成新版。",exact=False).wait_for()
    again=page.get_by_role("button",name="开通新权限",exact=True);again.wait_for();shot(page,"permit-later")
    again.click();page.get_by_text("还差 2 项。",exact=False).wait_for()
    page.evaluate("window.needs={}")
    page.get_by_role("button",name="在电脑上打开",exact=True).click()
    page.wait_for_function("!document.querySelector('dialog[open]')");again.wait_for(state="hidden")
    # The window's X closes the dialog, asks for no other robot and then ends the program.
    page.close();page=start(both,hash="#updated")
    page.get_by_role("button",name="以后再说",exact=True).wait_for();seen=len(calls(page,"permissions"))
    page.evaluate("window.tryClose()");page.wait_for_function("requests.some(r=>r.op==='exit')")
    assert len(calls(page,"permissions"))==seen
    page.close()

    # Feishu does not take a robot any more. It is said at the update, before anything is restarted or asked for. The robot goes after
    # a yes, or stays, and then no page of an application is opened that is not there.
    gone="""window.needs={'bot-a':2};bots.splice(1);bots[0].permitted=false;const first=window.ipc.postMessage;window.why="飞书不接受这个应用：app has been deleted。"
window.ipc={postMessage(raw){const {op,seq,args}=JSON.parse(raw),answer=value=>{requests.push({op,args});setTimeout(()=>window.deliver({seq,value}))}
  const row={...bots[0],bound:true,feishuName:"甲"}
  if(op==="standing"){if(bots[0])bots[0].refused=window.why;return answer({name:"甲",refused:window.why})}
  if(op==="status")return answer({running:true,stopped:false,modelOnline:true,workRunning:true,feishu:"connected",refused:bots[0]?.refused,detail:"运行中。"})
  if(op==="localRobots")return answer(bots.length?[row]:[])
  if(op==="robotRemovalPreview")return answer({...row,ticket:"t",containers:2,volumes:1,networks:1,running:true})
  if(op==="removeLocalRobot"){bots.splice(0);return answer({})}
  if(op==="draft")return answer({id:"bot-new",name:""})
  first(raw)}}
"""
    for keep in (False,True):
        page=start(gone,hash="#updated-all")
        page.get_by_text("「甲」收不到飞书消息",exact=True).wait_for();shot(page,"refused")
        assert not calls(page,"updateRobot") and not calls(page,"permissions")
        if keep:
            page.get_by_role("button",name="先留着",exact=True).click()
            page.get_by_text("机器人 甲 已换成新版。",exact=False).wait_for()
            assert calls(page,"updateRobot")==[{"id":"bot-a"}] and page.locator("dialog[open]").count()==0
            page.get_by_text("「甲」收不到飞书消息。",exact=False).wait_for()
            assert page.get_by_role("button",name="开通新权限",exact=True).count()==0 and not page.evaluate("bots[0].permitted");shot(page,"refused-kept")
            page.get_by_role("button",name="管理 · 飞书不接受此应用",exact=True).click()
            dialog=page.locator("dialog[open]");dialog.get_by_text("运行中 · 收不到飞书消息",exact=True).wait_for();shot(page,"refused-manage")
            assert dialog.get_by_role("button",name="Owner",exact=False).count()==0
            # Once Feishu takes it again, the next look says so.
            page.evaluate("window.why=undefined");dialog.get_by_role("button",name="刷新",exact=True).click()
            dialog.get_by_text("运行中 · 飞书已连接 · 模型已连接",exact=True).wait_for()
            dialog.get_by_role("button",name="Owner",exact=False).wait_for()
        else:
            page.get_by_role("button",name="删除本地实例",exact=True).click()
            page.get_by_text("同时移除 2 个容器",exact=False).wait_for()
            assert not calls(page,"removeLocalRobot")
            page.get_by_role("button",name="确认删除",exact=True).click()
            page.wait_for_function("requests.some(r=>r.op==='removeLocalRobot')&&!document.querySelector('dialog[open]')")
            assert calls(page,"removeLocalRobot")==[{"id":"bot-a","ticket":"t","confirmed":True}] and not calls(page,"updateRobot")
            page.get_by_text("已更新到 v",exact=False).wait_for();shot(page,"refused-gone")
        assert not calls(page,"permissions");page.close()

    # Docker that only takes its time is not one that is off. The list looks again by itself.
    slow="""const send=window.ipc.postMessage;window.docker=""
window.ipc={postMessage(raw){const {op,seq}=JSON.parse(raw),answer=(value,error)=>setTimeout(()=>window.deliver(error?{seq,error}:{seq,value}))
  if(op==="localRobots")return answer(bots.slice(0,2).map(b=>({...b,bound:true,runtimeCurrent:true})))
  if(op==="status"){requests.push({op});return window.docker?answer(undefined,"Docker 操作超时。"):answer({running:true,stopped:false,modelOnline:true,workRunning:true,feishu:"connected",detail:"运行中。"})}
  if(op==="probe")return answer({installed:true,engine:!window.docker,compose:true,late:window.docker==="late",detail:"Docker 说明。"})
  send(raw)}}
"""
    page=start(slow);page.evaluate("requests.length=0;window.docker='late'");page.get_by_role("button",name="管理",exact=True).click()
    dialog=page.locator("dialog[open]");dialog.get_by_text("Docker 还没有回答",exact=True).nth(1).wait_for()
    assert dialog.get_by_text("连上后，这里会自动更新。",exact=True).count()==2 and not dialog.get_by_text("Docker 说明",exact=False).count();shot(page,"slow")
    assert page.evaluate("requests.filter(r=>r.op==='status').length")<=2
    page.evaluate("window.docker=''")
    dialog.get_by_text("运行中 · 飞书已连接 · 模型已连接",exact=True).nth(1).wait_for(timeout=15000);assert dialog.get_by_text("Docker 还没有回答",exact=True).count()==0
    page.close()
    page=start(slow);page.evaluate("window.docker='off'");page.get_by_role("button",name="管理",exact=True).click()
    dialog=page.locator("dialog[open]");dialog.get_by_text("Docker 未启动",exact=True).nth(1).wait_for()
    assert dialog.get_by_text("Docker 说明。",exact=False).count()==1;page.close()
    browser.close()
    assert not errors,errors
print("update UI ok")
