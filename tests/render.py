"""Packaged UI layout tests with an in-memory stand-in for Rust. No user mounts.
LABRELAY_PAGE_ENGINE=webkit draws the pages with the engine of a Mac."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright
root=Path(__file__).resolve().parents[1]
with sync_playwright() as playwright:
    installed=list((Path.home()/"AppData/Local/ms-playwright").glob("chromium_headless_shell-*/**/*headless*shell.exe"))
    if os.environ.get("LABRELAY_PAGE_ENGINE")=="webkit":browser=playwright.webkit.launch()
    # The window has scroll bars that take room. Without them the layout is another one.
    else:browser=playwright.chromium.launch(headless=True,ignore_default_args=["--hide-scrollbars"],executable_path=str(installed[-1]) if installed else None)
    print(browser.browser_type.name,browser.version)
    page=browser.new_page(viewport={"width":750,"height":555},screen={"width":1536,"height":960},device_scale_factor=1)
    errors=[]
    page.on("pageerror",lambda e:errors.append(str(e)))
    page.add_init_script(r"""window.entries=[];window.starts=0;window.requests=[]
    window.oldId="bot-aaaaaaaa";window.newId="bot-bbbbbbbb"
    // An unreadable profile can still occupy its ID without appearing in list.
    window.disk={[oldId]:{notes:"untouched"}}
    localStorage.setItem("labtwin.draft",oldId)
    localStorage.removeItem("labtwin.study")
    window.ipc={postMessage(raw){
      const {op,seq,args}=JSON.parse(raw)
      requests.push({op,args})
      const values={draft:{id:"demo",name:"实验室助手",scope:"测试",domain:"实验",notes:""},models:{codex:[{model:"gpt-test",efforts:["low","high"],speeds:["priority"]},{model:"gpt-alt",efforts:["low"],speeds:[]}],claude:[{model:"",label:"Default",efforts:["low","max"],speeds:[]},{model:"opus",label:"Opus 5.6",efforts:["low","max"],speeds:[]}]},assistant:window.bot??null,materials:window.entries[0]?.materials??[],discoverMaterials:{items:[{key:"second",hash:"b",title:"测量记忆",body:"室温记录",summary:"标样",source:"Claude Code",kind:"memory",category:"项目知识"},{key:"test",hash:"a",title:"膜厚校准",body:"原始记录",summary:"校准参数",source:"Codex",kind:"skill",category:"实验与工艺"}]},agentPreview:{text:'已选任务，先检查现状，使用 docker compose config --quiet'},agentSteer:{},environment:{next:'manual',wsl:false,engine:false,compose:false,installed:false,detail:"请保存工作并重启 Windows。",rebootRequired:true,wslVersion:[3,0,5]},manual:{text:"试用说明"},list:window.entries,issues:[],skills:[],probe:{installed:false,compose:false,engine:false,detail:'未检测到 Docker Desktop。'},channel:{},agentLast:null,
        agentDiscover:[{kind:"codex",version:"0.178.0-alpha.5",available:true,path:"C:\\Program Files\\OpenAI\\Codex\\codex.exe"},{kind:"claude",available:false,detail:"未找到本机 CLI。"}]}
      if(op==="localRobots")values.localRobots=[{id:"qa-bot",name:"测试机器人",version:1,hasBackups:false,bound:true}]
      if(op==="audienceGet")values.audienceGet=window.savedAccess??{base:["ou_owner"],owner:"ou_owner",users:[],groups:[],tenant:"",revision:"qa"}
      if(op==="audienceDirectory"){
        const users=[{id:"ou_owner",name:"王五"},{id:"ou_first001",name:"张三",alias:"Alice Zhang"},{id:"ou_other002",name:"张三"}]
           .map(u=>({...u,source:"contact"}))
        values.audienceDirectory={users:args.query?[...users.slice(1),users[1],{id:"ou_incorrect",name:"张三",source:"employee"}]:users,
          groups:[],tenant:"lab",organization:"测试机构",partial:false}
      }
      if(op==="audienceSave"){
        if(window.rememberAccess)window.savedAccess={base:["ou_owner"],owner:"ou_owner",computer:true,...args}
        values.audienceSave={saved:true}
      }
      if(op==="draft")values.draft={...values.draft,id:newId}
      if(op==="agentDiscover")values.agentDiscover[1]={kind:"claude",path:"C:/fake/Claude-Data/claude_pzs8sxrjxfjjc/claude-code/2.1.352/12345678/claude.exe",available:true,version:"2.1.352"}
      if(op==="agentLocate")values.agentLocate=window.agentMissing?{kind:args.kind,version:"",path:args.custom,available:false,detail:window.agentMissing}:
        args.kind==="codex"?{kind:"codex",version:"0.178.0-alpha.5",available:true,detail:"",path:args.custom||"C:\\Users\\qa\\AppData\\Local\\OpenAI\\Codex\\bin\\0123456789abcdef\\codex.exe",moved:!!window.agentMoved}:values.agentDiscover[1]??{}
      if(op==="agentLocate"&&args.kind==="claude")values.agentLocate={kind:"claude",path:"C:/fake/Claude-Data/claude_pzs8sxrjxfjjc/claude-code/2.1.352/12345678/claude.exe",available:true,version:"2.1.352",detail:""}
      if(op==="agentTest")values.agentTest={seconds:7}
      if(op==="knowledgeOpen")values.knowledgeOpen={revision:4,done:{},query:"",feedback:"已保留关键计算条件。",finished:true,questions:[{}],log:[{time:12345678,kind:"question",text:"如何选择近似？"}],topics:[{key:"testsummary",hash:"1",title:"主方程求解",section:"SKILL",domain:"数值模拟",kind:"skill",body:"核对边界条件",summary:"核对边界条件",source:"AI 蒸馏"}]}
      if(op==="knowledgeOpen")values.knowledgeOpen.log.push(
        {kind:"native",time:12345679,text:"命令 · 开始  〔已隐藏可能含授权或身份信息的行〕"},
        {kind:"native",time:12345680,text:"命令 · 完成 (0)  〔已隐藏可能含授权或身份信息的行〕"},
        {kind:"native",time:12345681,text:"检索相关记录 · 光束配置"},
        {kind:"native",time:12345682,text:"查阅资料 · 版本更正"},
        {kind:"error",time:12345683,text:"读取文件未完成（退出码 2）"},
        {kind:"assistant",time:12345684,text:"已核对测量与模拟结果。"})
      if(op==="knowledgeOpen"&&window.many){
        values.knowledgeOpen.topics=Array.from({length:60},(_,n)=>({key:"k"+n,hash:"h"+n,source:"AI 蒸馏",kind:"memory",title:"任务 "+n,domain:"方向 "+Math.floor(n/10),section:"MEMORY",body:"核对观测口径",summary:"示例"}))
      }
      if(op==="knowledgeOpen"&&window.revisionDemo){
        const local=values.knowledgeOpen.topics
        local[0]={...local[0],hash:"changed",body:"新版校准数据"}
        local.push({...local[0],key:"new-topic",title:"新实验",hash:"new",domain:"新项目"})
      }
      if(op==="knowledgeOpen"&&!args.library)values.knowledgeOpen.topics=[]
      if(op==="saveAssistant")window.bot=args
      if(op==="saveMaterials")window.entries[0].materials=args.materials
      if(op==="claudeStatus")values.claudeStatus={ready:false}
      if(op==='create'){const e={...args,users:[],appReady:false,configReadable:true,runtimeCurrent:true,permitted:true,version:1};window.entries.push(e);values.create=e}
      if(op==='agentStart'){
        window.starts++;window.job={...args,started:Date.now(),rev:1,kind:'codex',run:'smoke-'+window.starts,active:true,status:'starting',steps:[],events:[],notice:"正在连接…"}
        values.agentStart=structuredClone(job)
        if(args.new&&args.task==="deploy"&&!args.operator){
          if(args.id in disk)throw Error("Existing profile must not be overwritten")
          const entry={...args,users:[],appReady:true,configReadable:true,runtimeCurrent:true,permitted:true,version:1}
          disk[args.id]=entry;entries.push(entry);window.bot=args.robot
          Object.assign(job,{rev:2,active:false,status:"completed",quick:true,creating:true,created:true,notice:"已完成模拟部署。"})
        }else Object.assign(job,{rev:2,status:"waiting",steps:[{title:"核对部署目标",state:"done",detail:"确认单独创建实例"},{title:"配置飞书应用",state:"running",detail:"等待确认应用来源"},{title:"验证收发",state:"pending"}],
        notice:"请先确认你所在的飞书机构。",events:[{time:Date.now(),kind:'connected',text:'本机助手已连接'},{time:Date.now(),kind:'action',text:'检查运行环境'},{time:Date.now(),kind:'wait',text:'等待本人答复'}],
        pending:{type:'question',nonce:1,question:'已有可以复用的飞书应用吗？',options:["复用已有应用","创建新应用"]}})
      }
      if(op==="agentPoll")values.agentPoll=job.rev===args.rev?null:structuredClone(job)
      if(op==="agentReply"){
        if(args.nonce===1){window.answer=args.answer;Object.assign(job,{rev:3,pending:{type:'approval',nonce:2,question:'是否确认使用已有应用？'}})}
        else if(args.nonce===2)Object.assign(job,{rev:4,pending:{type:'qr',nonce:3,question:'扫码前请核对机构。',url:'https://accounts.feishu.cn/accounts/test'}})
        else Object.assign(job,{rev:5,active:false,status:"blocked",pending:null,notice:'已结束',report:'本次仅用于 UI 测试。'})
      }
      if(op==="agentCancel")values.agentCancel={...job,rev:8,pending:null,active:false,status:'cancelled'}
      window.deliver({seq,value:Object.hasOwn(values,op)?values[op]:{}})
    }}""")
    page.set_default_timeout(4000)
    page.goto((root/'build/web/index.html').as_uri())
    def snap(name):
        page.wait_for_timeout(85)
        page.screenshot(path=root/'build'/(name+'.png'))
        assert page.locator('.title-bar').count()==1
        assert page.locator('.header,.tab-bar,.brand').count()==0
        stats=page.locator('#surface').evaluate('e=>[e.clientWidth,e.scrollWidth,e.clientHeight,e.scrollHeight]')
        assert stats[1]<=stats[0]+2 and stats[3]<=stats[2]+2,(name,stats)
        if not page.locator("dialog:visible").count():assert page.locator("button.primary:visible").count()<=1
        print(name,stats)
    def click(t):page.get_by_text(t,exact=True).first.click()
    def btn(t):return page.get_by_role("button",name=t,exact=True)
    def pick(title,label,shot=""):
        page.get_by_label(title,exact=True).click()
        options=page.locator(".select-list:visible .select-row")
        options.first.wait_for()
        if shot:snap(shot)
        page.locator(".select-list:visible").get_by_text(label,exact=True).click()
    def submit(text):
        page.get_by_label("对话",exact=True).fill(text)
        btn("发送").click()
    def deploy_selection(count):
        page.locator(".composer").get_by_text(f"已选 {count} 项",exact=False).wait_for()
        assert page.evaluate("entries.length===0&&starts===0&&!requests.some(r=>['create','saveMaterials','knowledgePublished'].includes(r.op))")
        btn("部署").click()
        page.get_by_text("已完成模拟部署。",exact=True).wait_for()
        page.wait_for_function("!document.querySelector('#surface').inert")
        assert page.evaluate("""count=>starts===1&&job.new===true&&job.id===newId&&!job.studyId
            &&entries.length===1&&entries[0].id===newId&&entries[0].materials.length===count
            &&disk[oldId].notes==="untouched"&&!requests.some(r=>r.op==="create")""",count)
    btn("选择记忆与技能").wait_for()
    snap("home")
    # The keys of an input method are not for the page. WebKit tells the Enter that takes a word by its number alone.
    enter="(e,code)=>e.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',keyCode:code,bubbles:true,cancelable:true}))"
    box=page.get_by_label("对话",exact=True);box.fill("双光子")
    before=page.evaluate("requests.length");box.evaluate(enter,229)
    page.wait_for_timeout(60);assert box.input_value()=="双光子" and page.evaluate("requests.length")==before
    box.fill("")
    # A drop-down never changes its choice behind its list, open or closed.
    choice=page.locator("select:visible").first;choice.focus()
    value=choice.evaluate("e=>e.selectedIndex");assert choice.evaluate("e=>e.length")>1
    for opened in (False,True):
        if opened:choice.press("ArrowDown");page.locator(".select-list:visible").wait_for()
        for key in ("ArrowRight","ArrowLeft","PageDown","PageUp"):
            choice.press(key);assert choice.evaluate("e=>e.selectedIndex")==value,(opened,key)
    choice.press("F4")
    def select_contact(lookup):
        page.locator("button.manage-local").click()
        if not lookup:
            btn("管理员 · 范围与启停 测试机器人").wait_for()
            snap("app-portals")
            for label in ("机构全部应用 ↗","我的飞书应用 ↗","管理员 · 范围与启停 测试机器人","Owner · 应用设置 测试机器人"):
                btn(label).click()
            assert page.evaluate("""JSON.stringify(requests.filter(x=>x.op==="link").slice(-4).map(x=>[x.args.target,x.args.id||""]))===JSON.stringify([["adminApps",""],["feishu",""],["audienceAdmin","qa-bot"],["appOwner","qa-bot"]])""")
        btn("管理成员 测试机器人").click()
        people=page.locator(".audience-editor")
        people.get_by_text("王五",exact=True).wait_for()
        assert people.get_by_text("初始 Owner",exact=True).count()==1
        search=people.locator('input[type=search]')
        search.fill("ＡＬＩＣＥ　zhang")
        assert people.locator(".member-role select").count()==1
        search.fill("zs")
        assert people.locator(".member-role select").count()==2
        search.fill("张三")
        if lookup:
            btn("在飞书搜索").click()
            people.get_by_text("部分账号未能从通讯录核实，请刷新后重试。",exact=True).wait_for()
        assert people.locator(".member-role select").count()==2
        assert "first001" in people.inner_text() and "other002" in people.inner_text()
        pick("张三 · other002 的权限","普通")
        search.fill("")
        assert people.locator('.member-role select[title="ou_other002"]').input_value()=='"users"'
        btn("保存").click()
        btn("确认保存").wait_for()
        assert "张三 · other002" in page.locator("dialog:visible").last.inner_text()
        btn("确认保存").click()
        page.get_by_text("已保存「测试机器人」的成员权限。",exact=True).wait_for()
        page.locator(".local-manager").locator("..").get_by_text("关闭",exact=True).first.click()
        return page.evaluate("requests.filter(x=>x.op==='audienceSave').at(-1).args")
    direct=select_contact(False)
    assert select_contact(True)==direct==dict(id="qa-bot",users=["ou_other002"],groups=[],tenant="",revision="qa",blocked=[],admins=[],operators=[],sandbox=True)
    print("PASS: roster and explicit search save identical IDs, duplicate names, owner, stale employee IDs")
    page.evaluate('window.rememberAccess=true')
    def open_access():
        page.locator("button.manage-local").click()
        btn("管理成员 测试机器人").click()
        page.get_by_text("初始 Owner",exact=True).wait_for()
    def save_access():
        btn("保存").click()
        btn("确认保存").click()
        page.get_by_text("已保存「测试机器人」的成员权限。",exact=True).wait_for()
        page.locator(".local-manager").locator("..").get_by_text("关闭",exact=True).first.click()
        return page.evaluate("savedAccess")
    def level(suffix):
        return page.locator('.member-role select[title="ou_'+suffix+'"]').input_value().strip('"')
    all_members=page.get_by_role("switch",name="全机构访问")
    isolation=page.get_by_role("switch",name="沙盒隔离")
    open_access()
    assert not all_members.is_checked() and isolation.is_checked()
    all_members.click()
    assert all_members.is_checked() and level("first001")==level("other002")=="users"
    pick("张三 · first001 的权限","不可用")
    assert not all_members.is_checked() and level("other002")=="users"
    saved=save_access()
    assert saved["tenant"]=="" and saved["blocked"]==["ou_first001"] and saved["users"]==["ou_other002"]
    open_access()
    assert not all_members.is_checked() and level("first001")=="blocked" and level("other002")=="users"
    pick("张三 · first001 的权限","普通")
    assert all_members.is_checked()
    pick("张三 · other002 的权限","实验操作")
    assert not all_members.is_checked()
    pick("张三 · first001 的权限","与 Owner 相同")
    isolation.click()
    assert not isolation.is_checked() and btn("实验程序目录").is_visible()
    snap("permissions-custom")
    saved=save_access()
    assert saved['admins']==["ou_first001"] and saved['operators']==["ou_other002"] and not saved['sandbox']
    # A list from a version before this level meant the whole PC says so, and saving it once is enough.
    page.evaluate("delete savedAccess.computer")
    open_access()
    page.get_by_text("保存后，也可以让机器人操作这台电脑",exact=False).wait_for()
    snap("permissions-older")
    btn("保存").click()
    assert "用当前账户操作这台电脑" in page.locator("dialog").last.inner_text()
    snap("permissions-confirm")
    btn("确认保存").click()
    page.get_by_text("已保存「测试机器人」的成员权限。",exact=True).wait_for()
    page.locator(".local-manager").locator("..").get_by_text("关闭",exact=True).first.click()
    assert page.evaluate("savedAccess.computer")
    open_access()
    assert page.get_by_text("保存后，也可以让机器人操作这台电脑",exact=False).count()==0 and btn("保存").is_disabled()
    assert level("first001")=="admins" and level("other002")=="operators" and not isolation.is_checked()
    all_members.click()
    isolation.click()
    assert level("first001")==level("other002")=="users" and all_members.is_checked()
    saved=save_access()
    assert saved["tenant"]=="lab" and saved["sandbox"] and all(saved[k]==[] for k in ("admins","operators","blocked","users"))
    open_access()
    assert all_members.is_checked() and isolation.is_checked()
    page.set_viewport_size({"width":490,"height":370})
    snap("permissions-small")
    page.set_viewport_size({"width":750,"height":555})
    all_members.click()
    assert level("first001")==level("other002")=="blocked"
    save_access()
    print("PASS: 4 roles, all -> blocked -> reopen -> restore all, reset elevated roles, sandbox round trip")
    click("部署机器人")
    template=page.get_by_label("对话", exact=True).input_value()
    assert "名称沿用飞书" in template and "机器人名称：" not in template and "研究方向" not in template
    click("检查与维护")
    assert "飞书连接" in page.get_by_label("对话", exact=True).input_value()
    page.get_by_label("对话",exact=True).fill("")
    assert '本机 1 条记忆' in page.locator('.composer').inner_text()
    assert not page.locator("h1,dialog,.wizard-body").count()
    btn("配置助手").click()
    assert page.locator(".preferences .form .field-control > select").count()==4
    assert page.locator(".preferences .field-control").first.evaluate("e=>getComputedStyle(e,'::after').maskImage.includes('image/svg+xml')")
    pick("模型","gpt-alt","model-menu")
    assert "Fast" not in page.get_by_label("速度",exact=True).inner_text()
    pick("模型","gpt-test")
    pick("推理强度","high","effort-menu")
    pick("本机权限","Full Access")
    pick("速度","Fast")
    page.get_by_text("0123456789abcdef",exact=False).wait_for()
    snap("operator")
    btn("测试连接").click()
    page.get_by_text("连接正常，7 秒收到了模型的回答。",exact=True).wait_for()
    snap("operator-connected")
    page.evaluate("""window.agentMissing="没有找到能用的 Codex。找过这些位置：\\nC:\\\\Users\\\\qa\\\\AppData\\\\Local\\\\OpenAI\\\\Codex\\\\bin\\\\0123456789abcdef\\\\codex.exe　启动后没有回答\\nC:\\\\Program Files\\\\nodejs\\\\codex.cmd　版本太旧（0.41.0）\"""")
    btn("更换路径").click()
    btn("重新自动查找").click()
    page.get_by_text("Codex 现在用不了",exact=True).wait_for()
    assert "启动后没有回答" in page.locator("dialog").last.inner_text() and btn("保存").is_disabled()
    snap("operator-missing")
    page.evaluate("window.agentMissing='';window.agentMoved=true")
    btn("重新自动查找").click()
    page.get_by_text("原来填写的路径已经失效，已自动换成这一个。",exact=True).wait_for()
    snap("operator-moved")
    click("保存")
    btn("机器人模型").click()
    assert not page.get_by_label("本机权限",exact=True).count()
    page.get_by_role("radio",name="Claude Code",exact=True).click()
    pick("模型","Opus 5.6","claude-models")
    pick("推理强度","low")
    btn("登录 Claude Code").wait_for()
    snap("bot-model")
    click("保存")
    btn("选择记忆与技能").click()
    btn("蒸馏全部").wait_for()
    btn("查看记录").click()
    record=page.locator("dialog .detail-dialog").last
    assert "完成 3 次操作" in record.inner_text()
    assert "已隐藏" not in record.inner_text() and "退出码 2" in record.inner_text()
    record.locator("summary").click()
    assert "查阅资料 · 版本更正" in record.inner_text()
    btn("关闭").last.click()
    page.set_viewport_size({"width":460,"height":360})
    assert btn("蒸馏全部").is_enabled()
    snap("study-compact")
    page.set_viewport_size({"width":750,"height":555})
    assert not btn("添加文件").is_visible()
    assert not btn("确认选择 · 0").is_visible()
    click("数值模拟 · 主方程求解")
    snap("topics")
    click("数值模拟 · 主方程求解")
    click("取消")
    page.evaluate("window.many=true")
    btn("选择记忆与技能").click()
    btn("全选专题").wait_for()
    assert page.locator("dialog .topics button.check:visible").count()==6
    snap("grouped-topics")
    click("方向 0")
    btn("确认选择 · 10").wait_for()
    click("展开 10 个专题")
    click("任务 0")
    btn("确认选择 · 9").wait_for()
    click("全选专题")
    btn("确认选择 · 60").wait_for()
    click("取消全选")
    assert not btn("确认选择 · 0").is_visible()
    click("全选专题")
    click("确认选择 · 60")
    deploy_selection(60)
    assert page.evaluate("entries[0].materials.every(m=>m.source==='AI 蒸馏')")
    page.evaluate("window.revisionDemo=true")
    btn("选择记忆与技能").click()
    btn("选用新版 · 1").wait_for()
    page.get_by_text("已选 60 / 61 项").wait_for()
    snap("deployed-and-local")
    click("新项目")
    btn("确认选择 · 61").wait_for()
    click("选用新版 · 1")
    click("确认选择 · 61")
    assert page.evaluate("entries[0].materials.length===60&&entries[0].materials[0].hash!=='changed'")
    # New isolated in-memory instance for the original raw-material journey.
    page.reload()
    btn("选择记忆与技能").wait_for()
    btn("选择记忆与技能").click()
    click("原始资料")
    snap("materials")
    click("测量记忆")
    click("膜厚校准")
    click("确认选择 · 2")
    deploy_selection(2)
    assert page.evaluate("entries[0].materials.map(m=>m.key).sort().join(',')==='second,test'")
    assert page.evaluate("window.bot.kind==='claude'&&window.bot.settings.model==='opus'&&!window.bot.settings.access")
    btn("选择记忆与技能").click()
    assert not page.get_by_role("checkbox",name="包含对话").is_checked()
    btn("ChatGPT / Codex / Claude Code").wait_for()
    click("取消")
    snap("home-imported")
    submit("给机器人改名叫小林")
    assert page.evaluate("!job.new&&job.id===newId&&entries.length===1&&disk[oldId].notes==='untouched'")
    assert page.evaluate("window.job.settings")==dict(model="gpt-test",effort="high",access="full",speed="priority")
    assert page.evaluate("window.job.robot.kind==='claude'&&window.job.robot.settings.effort==='low'&&window.job.robot.settings.model==='opus'")
    page.get_by_text("复用已有应用",exact=True).wait_for()
    snap("interaction")
    submit("自动配置")
    btn("同意").wait_for()
    assert page.evaluate("window.answer")=="自动配置"
    click("同意")
    page.locator('img.qr-code').wait_for()
    snap("qr")
    click("拒绝")
    btn("续办").wait_for()
    page.set_viewport_size({"width":460,"height":340})
    snap("small")
    assert not errors,errors
    browser.close()
