"""Packaged UI layout tests with an in-memory stand-in for Rust. No user mounts."""
from pathlib import Path
from playwright.sync_api import sync_playwright
root=Path(__file__).resolve().parents[1]
with sync_playwright() as playwright:
    installed=list((Path.home()/"AppData/Local/ms-playwright").glob("chromium_headless_shell-*/**/*headless*shell.exe"))
    browser=playwright.chromium.launch(headless=True,executable_path=str(installed[-1]) if installed else None)
    page=browser.new_page(viewport={"width":750,"height":555},screen={"width":1536,"height":960},device_scale_factor=1)
    errors=[]
    page.on("pageerror",lambda e:errors.append(str(e)))
    page.add_init_script(r"""window.entries=[];window.starts=0;window.ipc={postMessage(raw){
      const {op,seq,args}=JSON.parse(raw)
      const values={agentPreview:{text:'已选任务，先检查现状，使用 docker compose config --quiet'},agentSteer:{},environment:{next:'manual',wsl:false,engine:false,compose:false,installed:false,detail:"请保存工作并重启 Windows。",rebootRequired:true,wslVersion:[3,0,5]},manual:{text:"试用说明"},list:window.entries,issues:[],skills:[],probe:{installed:false,compose:false,engine:false,detail:'未检测到 Docker Desktop。'},channel:{},agentLast:null,
        agentDiscover:[{kind:"codex",version:"0.178.0-alpha.5",available:true,path:"C:\\Program Files\\OpenAI\\Codex\\codex.exe"},{kind:"claude",available:false,detail:"未找到本机 CLI。"}]}
      if(op==='create'){const e={...args,users:[],appReady:false,configReadable:true,runtimeCurrent:true,version:1};window.entries.push(e);values.create=e}
      if(op==='agentStart'){
        window.starts++;window.job={...args,started:Date.now(),rev:1,kind:'codex',run:'smoke-'+window.starts,active:true,status:'starting',steps:[],events:[],notice:"正在连接…"}
        values.agentStart=structuredClone(job)
        Object.assign(job,{rev:2,status:"waiting",steps:[{title:"核对部署目标",state:"done",detail:"确认单独创建实例"},{title:"配置飞书应用",state:"running",detail:"等待确认应用来源"},{title:"验证收发",state:"pending"}],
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
        assert page.locator("button.primary:visible").count()<=1,(name,"conflicting primary actions")
        assert not page.locator('.wizard-footer:visible').count() or page.locator(".wizard-footer").evaluate('e=>e.getBoundingClientRect().bottom<=innerHeight && e.scrollWidth<=e.clientWidth+1')
        print(name,stats)
    def click(t):page.get_by_text(t,exact=True).first.click()
    def btn(t):return page.get_by_role("button",name=t,exact=True)
    def menu(t):
        btn("更多").click()
        page.get_by_role("menuitem",name=t,exact=True).click()
    page.get_by_text("已检测到",exact=True).wait_for()
    assert not page.get_by_label("机器人名称",exact=True).count()
    assert not btn("交给助手").count()
    snap("home")
    click("Claude Code")
    assert btn("下一步").is_disabled()
    snap("missing")
    click("Codex")
    click("下一步")
    assert btn("下一步").is_disabled()
    bot=page.get_by_label("机器人名称",exact=True)
    bot.fill("小林的实验助手")
    assert btn("下一步").is_disabled()
    page.get_by_label("专业方向",exact=True).fill("薄膜电学测量")
    assert not btn("下一步").is_disabled()
    snap("identity")
    click("其他设置")
    page.get_by_label("实例 ID",exact=True).fill("../test")
    assert btn("下一步").is_disabled()
    page.get_by_label("实例 ID",exact=True).fill("lin-film")
    click("其他设置")
    click("上一步");click("下一步")
    assert bot.input_value()=="小林的实验助手"
    menu("使用指南");click("返回向导")
    assert bot.input_value()=="小林的实验助手"
    click("下一步");snap("confirm")
    assert btn("开始部署").is_enabled()
    click("自定义部署")
    page.get_by_label("补充要求",exact=True).fill("需要定制部署")
    click("查看交接提示词")
    assert "docker compose config" in page.get_by_label("交接提示词").input_value()
    page.locator("dialog").get_by_text("关闭",exact=True).click()
    assert page.evaluate("window.starts")==0
    click("交给助手")
    page.get_by_text("复用已有应用",exact=True).wait_for()
    assert not btn("更多").count()
    assert btn("提交答复").is_disabled()
    snap("interaction")
    click("复用已有应用")
    click("提交答复")
    page.get_by_text("同意",exact=True).wait_for()
    assert page.evaluate('window.answer')=="复用已有应用"
    snap('approval')
    click("同意")
    page.get_by_text("已完成扫码",exact=True).wait_for()
    assert page.locator('img.qr-code').evaluate('e=>e.src.startsWith("data:image/")')
    click("拒绝")
    btn("续办").wait_for()
    snap("report")
    click("续办")
    if btn("下一步").count():click("下一步")
    if btn("下一步").count():click("下一步")
    click("交给助手")
    page.get_by_text("复用已有应用",exact=True).wait_for()
    click("停止任务");page.locator("dialog").get_by_text("停止任务",exact=True).click()
    page.get_by_text("任务已停止",exact=True).wait_for()
    click("返回设置")
    menu("手工建档")
    for name,val in [("机器人名","试点助手"),("专业方向","实验"),("回答范围","薄膜电学"),("实例 ID","local")]:
        page.locator("dialog").get_by_label(name,exact=True).fill(val)
    page.locator("dialog").get_by_text("创建实例",exact=True).click()
    click('返回向导')
    for t,name in [('飞书与权限','access'),('本机概览','overview'),('知识与技能','library'),('运行维护','run'),('软件更新','updates'),('使用指南','help')]:
        menu(t);snap(name);click("返回向导")
    page.evaluate("window.entries=[]")
    # Go through a complete second session with an existing instance and no draft.
    page.add_init_script("""Object.defineProperty(window,'entries',{get:()=>[{id:'lin',name:'小林',domain:'器件仿真',scope:'项目组',users:[],notes:'选定资料',version:2,appReady:false,runtimeCurrent:true}],set:()=>{},configurable:true})""")
    page.reload()
    page.get_by_text("选择机器人",exact=True).wait_for()
    snap("existing")
    menu("准备 Docker")
    page.get_by_text('等待 Windows 重启',exact=True).wait_for()
    snap("host-manual")
    click("返回向导")
    click("继续部署 小林")
    click("下一步")
    assert btn("开始部署").count()
    click("自定义部署")
    page.get_by_label("补充要求",exact=True).fill("继续定制部署")
    assert btn("交给助手").count()
    click("交给助手")
    click("其他回答")
    page.get_by_label("回答",exact=True).fill("请自行配置 Docker")
    click("提交答复")
    page.get_by_text("同意",exact=True).wait_for()
    assert page.evaluate("window.answer")=="请自行配置 Docker"
    click("同意")
    page.get_by_text("已完成扫码",exact=True).wait_for()
    click("拒绝")
    btn("续办").wait_for()
    page.get_by_label("补充要求（选填）",exact=True).fill("检查好环境再继续")
    click("续办")
    page.get_by_text("其他回答",exact=True).wait_for()
    assert page.evaluate("window.job.resume && window.job.id==='lin' && window.job.instructions.includes('检查好环境再继续')")
    page.reload()
    page.get_by_text("选择机器人",exact=True).wait_for()
    click("下一步")
    snap("tasks")
    click("更新知识与技能")
    click("下一步");click("下一步")
    assert btn("下一步").is_disabled()
    page.get_by_label("本次材料").fill("已核对的实验结论")
    click("下一步");snap("knowledge-confirm")
    click("上一步")
    assert page.get_by_label("本次材料").input_value()=="已核对的实验结论"
    click("上一步");click("上一步");click("上一步");click("新建机器人");click("下一步")
    menu('助手联调');click("下一步")
    assert btn("交给助手").count()
    click("上一步");click("上一步")
    page.set_viewport_size({"width":460,"height":340})
    snap("small")
    click("下一步");snap("small-identity")
    page.get_by_label("机器人名称",exact=True).fill("测试")
    page.get_by_label("专业方向",exact=True).fill("测试方向")
    click("下一步");snap("small-confirm")
    assert page.get_by_text("自定义部署",exact=True).evaluate("e=>e.getBoundingClientRect().bottom <= document.querySelector('.wizard-footer').getBoundingClientRect().top")
    assert not errors,errors
    browser.close()
