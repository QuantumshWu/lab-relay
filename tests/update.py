"""One-click update in the packaged UI, with an in-memory stand-in for Rust."""
from pathlib import Path
from playwright.sync_api import sync_playwright
root=Path(__file__).resolve().parents[1]
STUB=r"""window.requests=[];window.release={version:"9.9.9",available:false,detail:"已是最新版本。"}
const bot=(id,name,more)=>({id,name,users:["ou_one"],appReady:true,configReadable:true,runtimeCurrent:false,permitted:true,version:1,...more})
window.bots=[bot("bot-a","甲"),bot("bot-b","乙"),bot("bot-c","丙",{runtimeCurrent:true}),bot("bot-d","草稿",{appReady:false})]
window.ipc={postMessage(raw){
  const {op,seq,args}=JSON.parse(raw);requests.push({op,args})
  const values={list:bots,localRobots:[],models:[],agentLast:null,discoverMaterials:{items:[]},materials:[],knowledgeOpen:{topics:[]},checkUpdate:release,
    installUpdate:window.blocked?{version:release.version,detail:"没有权限替换当前程序。",path:"C:/updates/LabTwin.exe"}:{version:release.version,installed:true},
    agentDiscover:[{kind:"codex",version:"1",available:true,path:"C:/codex.exe"}],updateRobot:{changed:!!args?.id},permissions:{left:window.needs?.[args?.id]??0,declared:false,note:"",opened:args?.open===true}}
  const error=op==="updateRobot"&&args.id==="bot-b"?"模型未登录。":op==="checkUpdate"&&window.offline?"无法连接 GitHub。":undefined
  if(op==="updateRobot"&&!error)bots.find(b=>b.id===args.id).runtimeCurrent=true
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
        page.goto((root/"build/web/index.html").as_uri()+hash)
        page.get_by_role("button",name="管理",exact=True).wait_for()
        if not hash:page.wait_for_function("requests.some(r=>r.op==='checkUpdate')")
        page.wait_for_timeout(120)
        return page
    def calls(page,op):return page.evaluate("op=>requests.filter(r=>r.op===op).map(r=>r.args)",op)
    newer="release.available=true;release.detail='发现新版本 v9.9.9，已验证发布者签名。';"
    offer=lambda page:page.get_by_role("button",name="更新到 v9.9.9",exact=True)
    shot=lambda page,name:page.screenshot(path=root/"build"/f"update-{name}.png")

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
        offer(page).click();shot(page,f"ask-{width}")
        page.get_by_role("button",name="更新",exact=True).click()
        page.wait_for_function("requests.some(r=>r.op==='exit')")
        assert calls(page,"installUpdate")==[{"version":"9.9.9"}]
        page.close()

    # The same from 「管理」, where the folder of the program is read-only.
    page=start("window.blocked=true;")
    page.evaluate(newer)
    page.get_by_role("button",name="管理",exact=True).click()
    page.get_by_role("button",name="检查更新",exact=True).click()
    offer(page).wait_for();shot(page,"manage");offer(page).click()
    page.get_by_role("button",name="更新",exact=True).click()
    page.get_by_text("C:/updates/LabTwin.exe",exact=False).wait_for()
    assert not calls(page,"exit");page.close()

    # The new program renews the robots in use, one after the other, and names the one that failed.
    page=start(hash="#updated")
    page.get_by_text("乙：模型未登录。",exact=False).wait_for();shot(page,"robots")
    assert [a["id"] for a in calls(page,"updateRobot")]==["bot-a","bot-b"]
    page.get_by_role("button",name="知道了",exact=True).click()
    page.get_by_text("机器人 甲 已换成新版。",exact=False).wait_for()
    page.close()

    # Both robots lack permissions this version needs: each page opens once by itself, in one dialog. Put off, the button
    # stays with the robot until everything is granted, and then the dialog closes by itself.
    both="window.needs={'bot-a':2,'bot-e':1};bots[1]=bot('bot-e','戊',{permitted:false});bots[0].permitted=false;"
    page=start(both,hash="#updated")
    page.get_by_text("还差 2 项。已在浏览器打开申请页。",exact=True).wait_for();shot(page,"permit")
    assert page.locator("dialog[open]").count()==1 and page.get_by_text("还差 1 项。已在浏览器打开申请页。",exact=True).count()==1
    assert calls(page,"permissions")==[{"id":"bot-a","open":True},{"id":"bot-e","open":True}]
    page.get_by_role("button",name="以后再说",exact=True).click()
    page.get_by_text("机器人 甲、戊 已换成新版。",exact=False).wait_for()
    again=page.get_by_role("button",name="开通新权限",exact=True);again.wait_for();shot(page,"permit-later")
    again.click();page.get_by_text("还差 2 项。",exact=False).wait_for()
    page.evaluate("window.needs={}")
    page.get_by_role("button",name="打开申请页",exact=True).click()
    page.wait_for_function("!document.querySelector('dialog[open]')");again.wait_for(state="hidden")
    # The window's X closes the dialog, asks for no other robot and then ends the program.
    page.close();page=start(both,hash="#updated")
    page.get_by_role("button",name="以后再说",exact=True).wait_for();seen=len(calls(page,"permissions"))
    page.evaluate("window.tryClose()");page.wait_for_function("requests.some(r=>r.op==='exit')")
    assert len(calls(page,"permissions"))==seen
    page.close();browser.close()
    assert not errors,errors
print("update UI ok")
