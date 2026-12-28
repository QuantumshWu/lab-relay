"""Chapters and conversations in the packaged UI against a small stand-in for the notebook and one robot. Invented texts, nothing live.
Run after `node tools/ui.mjs`. Another bundle can be given as the first argument, case names after it."""
import re,sys,traceback
from pathlib import Path
from playwright.sync_api import sync_playwright
root=Path(__file__).resolve().parents[1]
HOST=r"""
const ch=(key,title,body,more={})=>({key:key.repeat(64),hash:"h-"+body,title,body,domain:"示例课题",section:"MEMORY",kind:"memory",source:"AI 蒸馏",category:"",summary:body,sources:[],...more})
window.ch=ch
window.book={revision:3,framework:5,finished:true,done:{},query:"",guide:"保留推导",before:{},updatedKeys:[],recentKeys:[],questions:[],log:[],sources:{},
  topics:[ch("a","冷却参数","A 原文"),ch("b","成像标定","B 原文，含同学姓名"),ch("c","未发表结果","C 原文")]}
for(const x of book.topics)book.before[x.key]=x.hash
window.robot={id:"bot-1",name:"测试机器人",avatar:"T",domain:"",scope:"",notes:"",users:["ou_owner"],appReady:true,configReadable:true,runtimeCurrent:true,permitted:true,canRollback:true,version:3}
window.deployed=[ch("a","冷却参数","A 原文"),ch("b","成像标定","B 原文，含同学姓名")]
window.running=false;window.calls=[];window.refuse={};window.slow={};window.chats={selected:[]}
const chat=(id,title)=>({id,title,source:"ChatGPT",project:"",modified:1765000000000,archived:false})
window.threads=[chat("t1","上周的对话")];window.link={connected:false,cached:0,catalog:+new Date(2025,11,6,12)}
// The desktop client answers later. Only then is there a newer list of titles.
window.fresh=()=>{link.catalog+=60000;threads.push(chat("t"+threads.length,"今天的对话"))}
window.job={run:"r1",rev:1,kind:"codex",task:"distill",id:"library",active:false,status:"completed",events:[],steps:[],notice:"本轮资料没有变化。",started:0,updated:0,report:""}
const run={
  list:()=>[robot],agentDiscover:()=>[{kind:"codex",version:"1",available:true,path:"codex",detail:""}],agentLocate:({kind})=>run.agentDiscover().find(x=>x.kind===kind),models:()=>[],draft:()=>({id:"bot-9",name:"",notes:""}),
  discoverMaterials:()=>({items:[],skipped:0,available:{memory:4,skill:2,limited:0}}),materials:()=>deployed,knowledgeOpen:()=>book,chatImports:()=>chats,
  knowledgeEdit:a=>{
    if(a.revision!==book.revision)throw Error("本机笔记已有变化。请复制这段文字，重新打开后再改。")
    const x=book.topics.find(x=>x.key===a.key);x.body=x.summary=a.body;x.hash="h-"+a.body
    book.edited={...book.edited,[a.key]:x.hash};delete book.revised?.[a.key];book.revision++;return book
  },
  saveMaterials:a=>{deployed=a.materials;robot.version++;return robot},status:()=>({detail:"",running,workRunning:running}),
  agentStart:()=>job,agentPoll:()=>window.ended?{...job,rev:2,active:false,status:"completed"}:null,
  chatCatalog:()=>({items:threads,reader:link}),chatConnection:()=>link,chatSync:()=>{setTimeout(()=>window.late||fresh(),200);return link},
  chatConnect:()=>{setTimeout(()=>link.connected=true,200);return {connected:false,launched:true}},
}
window.ipc={postMessage(raw){
  const {op,seq,args}=JSON.parse(raw);calls.push({op,args})
  setTimeout(()=>{
    try{if(refuse[op])throw Error(refuse[op]);deliver({seq,value:structuredClone(run[op]?.(args)??null)})}
    catch(e){deliver({seq,error:e.message})}
  },slow[op]??5)
}}
"""
class Page:
    """One fresh window. `setup` changes the stand-in before the UI loads."""
    def __init__(self,browser,web,setup=""):
        self.p=browser.new_page(viewport={"width":820,"height":640});self.errors=[]
        self.p.on("pageerror",lambda e:self.errors.append(str(e)))
        self.p.add_init_script("if(!window.book){"+HOST.replace("const ch=","var ch=").replace("const run=","var run=")+setup+"}");self.p.set_default_timeout(4000)
        self.p.goto((web/"index.html").as_uri());self.button("选择记忆与技能").wait_for();self.p.wait_for_timeout(60)
    def button(self,name,last=True):
        found=self.p.get_by_role("button",name=name,exact=isinstance(name,str))
        return found.last if last else found
    def click(self,*names):
        for name in names:self.button(name).click();self.p.wait_for_timeout(40)
    def has(self,name):return self.button(name,False).count()>0
    def calls(self,op):return self.p.evaluate("op=>calls.filter(c=>c.op===op).map(c=>c.args)",op)
    def deployed(self):return {x["title"]:x["body"] for x in self.p.evaluate("deployed")}
    def dialog(self):return self.p.locator("dialog[open]").last.inner_text()
    def home(self):return self.p.locator(".composer").inner_text()
    def talk(self):return self.p.locator(".conversation").inner_text()
    def notice(self):s=self.p.locator("#app>.strip");return s.inner_text() if s.is_visible() else ""
    def close(self):self.p.evaluate("tryClose()");self.p.wait_for_timeout(60);return bool(self.calls("exit"))
    def topics(self):
        self.click("选择记忆与技能");self.button(re.compile("^(全选专题|取消全选)$")).wait_for()
        for b in self.button(re.compile("^展开"),False).all():b.click()
    def row(self,title):return self.p.locator(".topic-children .list-row").filter(has_text=title)
    def chapter(self,title):self.row(title).get_by_role("button",name="查看专题").click();self.p.wait_for_timeout(40)
    def chats(self):self.click("选择记忆与技能","ChatGPT / Codex / Claude Code");self.p.get_by_text("已选 0 条").wait_for()
    def template(self):self.p.locator(".composer").get_by_text("更新记忆与技能",exact=True).click();self.p.wait_for_timeout(80)
    def quick(self,more=""):
        """The template above the box, then 「发送」. Returns the text that was filled in."""
        self.template();box=self.p.get_by_label("对话",exact=True);self.p.wait_for_function("document.querySelector('.composer textarea').value")
        text=box.input_value()
        if more:box.fill(more(text) if callable(more) else text+more)
        self.click("发送");self.p.wait_for_timeout(80);return text
    def apply(self):
        self.click(re.compile("^确认选择"),"应用更新");self.p.wait_for_timeout(120)
        if self.p.locator("dialog[open]").count():self.click("应用并重启");self.p.wait_for_timeout(120)

def older_edit_survives_ticking(new):
    """Edited in the window of an older version. The notebook has the same hash and the old text."""
    w=new('deployed[1].body="B 已删去姓名"');w.topics()
    w.click(re.compile("^(全选专题|取消全选)$"));w.click(re.compile("^(全选专题|取消全选)$"));w.click(re.compile("^全选专题$")) if w.has("全选专题") else None
    w.chapter("成像标定");assert "B 已删去姓名" in w.dialog() and "同学" not in w.dialog();w.click("完成")
    if w.has(re.compile("^确认选择")):w.apply()
    assert w.deployed()["成像标定"]=="B 已删去姓名"
def edit_goes_to_the_notebook(new):
    w=new('refuse.knowledgeEdit="另一窗口正在整理这份知识。"');w.topics();w.chapter("成像标定");w.click("核对与编辑")
    box=w.p.get_by_label("审核正文");box.fill("B 已删去姓名")
    assert w.p.get_by_label("标题",exact=True).count()==0 and "示例课题 · 成像标定" in w.dialog()
    w.click("保存并选中")
    assert "没有保存。另一窗口正在整理这份知识。文字仍在这里。" in w.dialog() and box.input_value()=="B 已删去姓名"
    w.p.evaluate("refuse={}");w.click("保存并选中")
    assert w.calls("knowledgeEdit")[-1]=={"library":True,"revision":3,"key":"b"*64,"body":"B 已删去姓名"}
    w.chapter("成像标定");assert "B 已删去姓名" in w.dialog() and "查看已部署版本" in w.dialog();w.click("完成");w.apply()
    assert w.deployed()["成像标定"]=="B 已删去姓名"
    w.topics();assert not w.has(re.compile("^选用新版"));w.chapter("成像标定");assert "同学" not in w.dialog()
def edit_known_only_to_the_robot_waits_too(new):
    """B was edited with an older version, or before 「重新整理」. The notebook has another text of it now and no record of the edit."""
    setup='deployed[1]={...ch("b","成像标定","B 已删去姓名"),own:true};book.topics[1]=ch("b","成像标定","B 新文，又有姓名");book.topics[0]=ch("a","冷却参数","A 新文")'
    w=new(setup);w.quick();assert "另有 1 章你改过，有新版" in w.dialog() and "更新 1 章\n冷却参数" in w.dialog() and "成像标定" not in w.dialog();w.click("取消")
    w=new(setup);w.topics();assert "你改过，有新版" in w.row("成像标定").inner_text();w.click("选用新版 · 1")
    w.click("全选专题","取消全选","全选专题");w.apply();assert w.deployed()=={"冷却参数":"A 新文","成像标定":"B 已删去姓名","未发表结果":"C 原文"}
    w=new(setup);w.topics();w.chapter("成像标定");w.click("用回你改的文本");assert w.calls("knowledgeEdit")[-1]["body"]=="B 已删去姓名" and "你改过" not in w.row("成像标定").inner_text()
    # His next edit in the notebook is his own text again and is offered as usual. The robot learns that it is his.
    w=new(setup+';book.topics[1].body="B 再改";book.topics[1].hash="h-B 再改";book.edited={[deployed[1].key]:"h-B 再改"}')
    w.quick();assert "更新 2 章" in w.dialog() and "你改过" not in w.dialog();w.click("更新");w.p.wait_for_timeout(120)
    assert w.deployed()["成像标定"]=="B 再改" and w.p.evaluate("deployed.map(x=>!!x.own)")==[False,True]
def saved_edit_reaches_waiting_selections(new):
    """C waits for 「应用更新」 with the name in it. The owner removes the name, here or with another robot selected, and cancels the dialog."""
    for elsewhere in (False,True):
        w=new('book.topics[2]=ch("c","未发表结果","C 原文，含同学姓名");window.second={...robot,id:"bot-2",name:"第二台"};run.list=()=>[robot,second]')
        def switch(name):w.p.locator(".target-picker select").select_option(label=name);w.p.wait_for_timeout(200)
        w.topics();w.row("未发表结果").get_by_role("checkbox").click();w.click(re.compile("^确认选择"))
        if elsewhere:switch("第二台")
        w.topics();w.chapter("未发表结果");w.click("核对与编辑");w.p.get_by_label("审核正文").fill("C 已删去姓名");w.click("保存并选中","取消")
        if elsewhere:switch("测试机器人")
        w.click("应用更新");w.p.wait_for_timeout(120);assert w.deployed()["未发表结果"]=="C 已删去姓名"
    # Back to the text the robot has: nothing is left to apply.
    w=new('book.topics[1]=ch("b","成像标定","B 新文，又有姓名");deployed[1].body="B 已删去姓名";deployed[1].hash="h-B 已删去姓名";book.revised={[deployed[1].key]:{hash:deployed[1].hash,body:deployed[1].body}}')
    w.topics();w.chapter("成像标定");w.click("选用新版",re.compile("^确认选择"));assert w.has("应用更新")
    w.topics();w.chapter("成像标定");w.click("用回你改的文本","取消");assert not w.has("应用更新") and "已生效 2 项" in w.home()
def robot_only_chapter_is_edited_in_the_window(new):
    w=new('deployed.push(ch("d","旧专题","D 原文"))');w.topics();w.chapter("旧专题");w.click("核对与编辑")
    assert w.p.get_by_label("标题",exact=True).count()==1;w.p.get_by_label("审核正文").fill("D 改过");w.click("保存并选中");w.apply()
    assert not w.calls("knowledgeEdit") and w.deployed()["旧专题"]=="D 改过"
def later_version_of_an_edit_waits(new):
    """A run rewrote chapter B, which the owner had edited, and chapter A, which he had not."""
    setup='''const own=ch("b","成像标定","B 已删去姓名");deployed[1]=own;book.revised={[own.key]:{hash:own.hash,body:own.body}}
      book.topics[0]=ch("a","冷却参数","A 新文");book.topics[1]=ch("b","成像标定","B 新文，又有姓名");book.updatedKeys=[own.key,deployed[0].key]'''
    w=new(setup);w.topics()
    assert "你改过，有新版" in w.row("成像标定").inner_text() and "你改过" not in w.row("冷却参数").inner_text()
    w.click("选用新版 · 1");w.click(re.compile("^(全选专题|取消全选)$"));w.click(re.compile("^(全选专题|取消全选)$"))
    if w.has("全选专题"):w.click("全选专题")
    w.apply();assert w.deployed()=={"冷却参数":"A 新文","成像标定":"B 已删去姓名","未发表结果":"C 原文"}
    w.topics();w.chapter("成像标定");text=w.dialog()
    assert all(x in text for x in ["你改过，有新版","B 新文，又有姓名","查看已部署版本"]);w.p.screenshot(path=root/"build"/"chapter.png")
    w.click("选用新版");w.apply();assert w.deployed()["成像标定"]=="B 新文，又有姓名"
    # A robot that never had the chapter gets the owner's text too.
    w=new(setup+";deployed.pop()");w.topics();w.click("全选专题");assert "你改过，有新版" in w.row("成像标定").inner_text();w.apply()
    assert w.deployed()=={"冷却参数":"A 原文","成像标定":"B 已删去姓名","未发表结果":"C 原文"}
    w=new(setup+";deployed.pop()");w.topics();w.chapter("成像标定");assert "查看你改过的文本" in w.dialog();w.p.screenshot(path=root/"build"/"undecided.png")
    w.click("选用新版");w.apply();assert w.deployed()["成像标定"]=="B 新文，又有姓名"
    w=new(setup);w.topics();w.chapter("成像标定");w.click("核对与编辑","保存并选中")
    assert w.calls("knowledgeEdit")[-1]["body"]=="B 新文，又有姓名" and "你改过" not in w.row("成像标定").inner_text()
    w=new(setup);w.topics();w.chapter("成像标定");w.click("用回你改的文本")
    assert w.calls("knowledgeEdit")[-1]["body"]=="B 已删去姓名" and "你改过" not in w.row("成像标定").inner_text() and not w.has(re.compile("^确认选择"))
    w=new(setup+";deployed.pop()");w.topics();w.chapter("成像标定");w.click("用回你改的文本")
    assert w.row("成像标定").get_by_role("checkbox").get_attribute("aria-checked")=="false" and not w.has(re.compile("^确认选择"))

def quick_update_lists_before_it_publishes(new):
    """A changed, C and D new to the notebook, E known for long and never published. No confirmation is on record."""
    setup='''book.topics[0]=ch("a","冷却参数","A 新文");book.topics.push(ch("d","装载率","D 原文",{section:"SKILL"}),ch("e","旧笔记","E 原文"))
      book.before=Object.fromEntries("abe".split("").map(k=>[k.repeat(64),"h"]))'''
    for running in (False,True):
        w=new(setup+";running="+str(running).lower());text=w.quick();ask=w.dialog()
        assert "共 3 章更新到「测试机器人」" in text
        assert "更新 1 章\n冷却参数 · 研究记忆" in ask and "新增 2 章\n未发表结果 · 研究记忆\n装载率 · 操作方法" in ask and "旧笔记" not in ask and "成像标定" not in ask
        assert ("立即重启" if running else "下次启动时生效") in ask
        w.click("取消");assert not w.calls("saveMaterials")
        w.click("发送");w.p.wait_for_timeout(80);w.click("更新并重启" if running else "更新");w.p.wait_for_timeout(120)
        assert set(w.deployed())=={"冷却参数","成像标定","未发表结果","装载率"} and len(w.calls("start"))==running
    w=new('book.before={};for(let n=0;n<20;n++)book.topics.push(ch(String.fromCharCode(103+n),"专题 "+n,"正文 "+n))');w.quick()
    assert w.p.locator("dialog[open]").count()==1 and "新增 21 章" in w.dialog() and "专题 10" in w.dialog() and "专题 11" not in w.dialog() and "等 21 章" in w.dialog();w.p.screenshot(path=root/"build"/"question.png")
    # Docker is slow to answer and the owner clicks again.
    w=new(setup+";slow.status=400");w.quick();w.p.locator(".composer").get_by_role("button",name="发送").click(force=True);w.p.wait_for_timeout(900)
    assert w.p.locator("dialog[open]").count()==1
def left_out_chapters_stay_out(new):
    w=new('book.before={};book.topics[0]=ch("a","冷却参数","A 新文")');w.topics();w.click("选用新版 · 1");w.apply()
    assert set(w.deployed())=={"冷却参数","成像标定"}
    w.p.evaluate("()=>{book.topics.push(ch('d','装载率','D 原文'));book.revision++}")
    w.quick();ask=w.dialog();assert "新增 1 章\n装载率" in ask and "未发表结果" not in ask
    w.click("逐章核对");w.button("取消全选").wait_for() if w.has("取消全选") else w.button("全选专题").wait_for()
    assert w.row("装载率").get_by_role("checkbox").get_attribute("aria-checked")=="true" and w.row("未发表结果").get_by_role("checkbox").get_attribute("aria-checked")=="false"
    w.row("装载率").get_by_role("checkbox").click();w.click(re.compile("^确认选择"));assert "以后不再自动列出" in w.talk()
    w.template();assert "增量整理" in w.p.get_by_label("对话",exact=True).input_value()
    assert len(w.calls("saveMaterials"))==1
def quick_update_never_takes_a_later_version_of_an_edit(new):
    w=new('book.topics[0]=ch("a","冷却参数","A 新文");book.topics[1]=ch("b","成像标定","B 新文，又有姓名");book.revised={[deployed[1].key]:{hash:deployed[1].hash,body:deployed[1].body}}')
    w.quick();assert "另有 1 章你改过，有新版，不会自动更换" in w.dialog() and "成像标定" not in w.dialog()
    w.click("更新");w.p.wait_for_timeout(120);assert w.deployed()=={"冷却参数":"A 新文","成像标定":"B 原文，含同学姓名"}
def added_words_open_the_picker_or_go_along(new):
    w=new('book.topics[0]=ch("a","冷却参数","A 新文")');w.quick("不要动别的")
    assert "你写的要求不会替你勾选" in w.dialog() and "选用新版" not in w.dialog() and "已部署 · 已选新版" in w.row("冷却参数").inner_text() and not w.calls("agentStart")
    w.apply();assert w.deployed()["冷却参数"]=="A 新文"
    w=new('book.query="MOT";chats.selected=["x"]');text=w.quick("重点看装载");args=w.calls("agentStart")[0]
    assert "沿用上次的关键词「MOT」" in text and (args["task"],args["query"],args["scope"],args["instructions"],args["extra"])==("distill","MOT","custom","保留推导","重点看装载") and "conversationIds" not in args
    w=new('book.query="MOT"');w.quick(lambda text:text.replace("沿用上次的关键词「MOT」。\n",""));args=w.calls("agentStart")[0]
    assert (args["query"],args["scope"],args["extra"])==("","all","")
    w=new('book.query="MOT"');w.quick(lambda text:text.replace("沿用上次的关键词「MOT」。\n","")+"补上 MOT 的装载率");args=w.calls("agentStart")[0]
    assert (args["query"],args["scope"],args["extra"])==("","all","补上 MOT 的装载率")
    w=new("robot.appReady=false");w.quick("重点看装载");args=w.calls("agentStart")[0];assert (args["extra"],args["instructions"])==("重点看装载","保留推导")
def confirmed_selection_is_listed_too(new):
    w=new();w.topics()
    for title in ("成像标定","未发表结果"):w.row(title).get_by_role("checkbox").click()
    w.click(re.compile("^确认选择"));text=w.quick();ask=w.dialog()
    assert "将我已勾选的资料应用到" in text and "新增 1 章\n未发表结果" in ask and "移除 1 章\n成像标定" in ask and "更新 1" not in ask
    w.click("更新");w.p.wait_for_timeout(120);assert set(w.deployed())=={"冷却参数","未发表结果"}

def applying_says_what_happens(new):
    """The button and the typed request. The window stays open until the robot is back, and says so."""
    for typed in (False,True):
        w=new('running=true;slow={saveMaterials:250,start:500};book.topics[0]=ch("a","冷却参数","A 新文")')
        if typed:w.quick();w.click("更新并重启")
        else:w.topics();w.click("选用新版 · 1",re.compile("^确认选择"),"应用更新","应用并重启")
        assert w.notice()=="正在保存并重启「测试机器人」…"
        assert not w.close() and w.notice()=="正在保存并重启「测试机器人」…完成后才能关闭窗口。"
        w.p.screenshot(path=root/"build"/"applying.png");w.p.wait_for_timeout(900)
        assert not w.notice() and re.search("已保存 .+。已重启。",w.talk()) and "已生效 2 项" in w.home() and not w.has("应用更新")
        assert w.close()
    w=new('slow.saveMaterials=250;book.topics[0]=ch("a","冷却参数","A 新文")');w.topics();w.click("选用新版 · 1",re.compile("^确认选择"),"应用更新")
    assert w.notice()=="正在保存到「测试机器人」…";w.p.wait_for_timeout(350);assert "下次启动时生效" in w.talk() and not w.notice()
    w=new('running=true;refuse.saveMaterials="此实例已有新版本，请刷新后重新核对。";book.topics[0]=ch("a","冷却参数","A 新文")');w.topics()
    w.click("选用新版 · 1",re.compile("^确认选择"),"应用更新","应用并重启");assert "已有新版本" in w.notice() and w.has("应用更新") and not w.calls("start")
def failed_restart_can_be_repeated(new):
    w=new('running=true;refuse.start="服务启动失败。请检查 Docker Desktop。";book.topics[0]=ch("a","冷却参数","A 新文")')
    w.topics();w.click("选用新版 · 1");w.apply()
    assert "已保存，重启没有成功：服务启动失败。请检查 Docker Desktop。\n点「应用更新」可以再试一次。" in w.talk() and "已重启" not in w.talk()
    assert "已保存，重启后生效" in w.home() and "已生效" not in w.home() and w.deployed()["冷却参数"]=="A 新文";w.p.screenshot(path=root/"build"/"unstarted.png")
    w.p.evaluate("running=false");w.click("应用更新");assert "已经保存" in w.dialog();w.click("重启");w.p.wait_for_timeout(120)
    assert w.talk().count("重启没有成功")==2 and "重启后生效" in w.home()
    w.p.evaluate("refuse={}");w.click("应用更新","重启");w.p.wait_for_timeout(120)
    assert "已重启，更新已生效。" in w.talk() and "已生效 2 项" in w.home() and not w.has("应用更新")
    assert len(w.calls("saveMaterials"))==1 and len(w.calls("start"))==3
    # Stopped by the failed restart, and changed again before the next attempt: it still has to come back.
    w=new('running=true;refuse.start="服务启动失败。"');w.topics();w.row("未发表结果").get_by_role("checkbox").click();w.apply()
    w.p.evaluate("()=>{running=false;refuse={}}");w.topics();w.row("成像标定").get_by_role("checkbox").click();w.apply()
    assert len(w.calls("saveMaterials"))==2 and len(w.calls("start"))==2 and "已生效 2 项" in w.home()

def first_click_synchronises(new):
    """Linked since the picker was opened, still linking in the background, or not linked at all."""
    for setup,opens in (("link.connected=true",0),("setTimeout(()=>{link.connecting=false;link.connected=true},900);link.connecting=true",0),("",1)):
        w=new();w.chats();assert "标题同步于 2025-12-06" in w.dialog()
        w.p.evaluate("()=>{"+setup+"}");w.click("同步 ChatGPT")
        assert "今天的对话" not in w.dialog() and w.button("同步 ChatGPT").is_disabled() and len(w.calls("chatCatalog"))==1
        w.p.get_by_text("今天的对话").wait_for()
        assert (len(w.calls("chatSync")),len(w.calls("chatConnect")),len(w.calls("chatCatalog")))==(1,opens,2) and "标题同步于" in w.dialog()
def old_titles_are_never_shown_as_new(new):
    w=new("link.connected=true;late=true");w.chats();w.click("同步 ChatGPT");w.p.wait_for_timeout(1500)
    assert "正在同步 ChatGPT 标题…" in w.dialog() and len(w.calls("chatCatalog"))==1
    # The link breaks and comes back: the new one is asked again.
    w.p.evaluate("link.connected=false");w.p.wait_for_timeout(1500);w.p.evaluate("link.connected=true");w.p.wait_for_timeout(1500)
    assert len(w.calls("chatSync"))==2
    w.p.evaluate("()=>{const now=Date.now;Date.now=()=>now()+200000}");w.p.wait_for_timeout(1500);text=w.dialog()
    assert re.search("没有收到新的标题。列表仍是 2025-12-06 .+ 同步的。选择已保留",text) and not w.button("同步 ChatGPT").is_disabled();w.p.screenshot(path=root/"build"/"chats.png")
    w.p.evaluate("()=>{refuse.chatSync='桌面端拒绝或未能读取这条记录。'}");w.click("同步 ChatGPT");w.p.wait_for_timeout(80)
    assert "桌面端拒绝或未能读取这条记录。列表仍是 2025-12-06" in w.dialog()
def text_typed_during_a_run_stays(new):
    for typed,left in (("","先查飞书权限"),("注意单位","注意单位")):
        w=new('job={...job,active:true,status:"running"}');box=w.p.get_by_label("对话",exact=True);box.fill("先查飞书权限")
        w.click("选择记忆与技能","更新蒸馏");w.button("暂停并保存").wait_for();assert box.input_value()==""
        box.fill(typed);w.p.evaluate("ended=true");w.button("查看并选择成果").wait_for();assert box.input_value()==left
def claude_names_its_models_and_signs_in(new):
    """The list and the names come from the client. A login window that closes without success is reported at once."""
    w=new('''run.agentDiscover=()=>["codex","claude"].map(kind=>({kind,version:"1",available:true,path:kind,detail:""}))
      window.sign={ready:false,open:false};run.claudeStatus=()=>sign;run.claudeLogin=()=>{sign.open=true;return {}}
      run.models=()=>({codex:[{model:"gpt-x",efforts:["low"],speeds:[]}],claude:[{model:"",label:"Default",efforts:["low","max"],speeds:[]},
        {model:"opus",label:sign.ready?"Opus 5.7":"Opus 5.6",efforts:["low","max"],speeds:[]},{model:"fable",label:"Fable 5.2",efforts:["low"],speeds:["fast"]}]})
      run.assistant=()=>({kind:"claude",custom:"",settings:{model:"opus",effort:"max",access:"",speed:""}});slow.models=300''')
    menu=lambda title:(w.p.get_by_label(title,exact=True).click(),w.p.wait_for_timeout(60),w.p.locator(".select-list:visible .select-row").all_inner_texts(),w.p.keyboard.press("Escape"))[2]
    w.click(re.compile("^机器人模型"));shown=lambda title:w.p.get_by_label(title,exact=True).inner_text()
    w.p.wait_for_timeout(450);assert "Opus 5.6" in shown("模型") and "Max" in shown("推理强度").title(),(shown("模型"),shown("推理强度"))
    assert [x.strip() for x in menu("模型")]==["客户端默认","Opus 5.6","Fable 5.2"]
    assert "还没有登录" in w.dialog() and "和 Claude 桌面应用分开登录" in w.dialog()
    w.click("登录 Claude Code");w.p.wait_for_timeout(100);assert "请在浏览器里确认授权" in w.dialog() and not w.has("登录 Claude Code")
    w.p.evaluate("sign.open=false");w.p.wait_for_timeout(2700);assert "登录没有完成" in w.dialog() and "网络和代理" in w.dialog()
    w.click("登录 Claude Code");w.p.evaluate("()=>{sign.open=false;sign.ready=true}");w.p.wait_for_timeout(3200)
    assert "已登录" in w.dialog() and "Opus 5.7" in shown("模型") and "分开登录" not in w.dialog() and w.calls("models")[-1]["fresh"]
    w.click("保存");w.p.wait_for_timeout(80);assert w.calls("saveAssistant")[0]["settings"]["model"]=="opus" and w.calls("saveAssistant")[0]["settings"]["effort"]=="max"

if __name__=="__main__":
    web=Path(sys.argv[1]).resolve() if len(sys.argv)>1 else root/"build"/"web"
    cases=[v for k,v in list(globals().items()) if callable(v) and getattr(v,"__module__","")=="__main__" and k!="Page" and (len(sys.argv)<3 or k in sys.argv[2:])]
    failed=0
    with sync_playwright() as playwright:
        installed=list((Path.home()/"AppData/Local/ms-playwright").glob("chromium_headless_shell-*/**/*headless*shell.exe"))
        browser=playwright.chromium.launch(headless=True,executable_path=str(installed[-1]) if installed else None)
        for case in cases:
            pages=[]
            def new(setup=""):pages.append(Page(browser,web,setup));return pages[-1]
            try:
                case(new);assert not [e for w in pages for e in w.errors],pages[-1].errors
                print("ok  ",case.__name__)
            except Exception as e:
                at=[f for f in traceback.extract_tb(e.__traceback__) if f.name==case.__name__][-1:]
                failed+=1;print("FAIL",case.__name__,*("line %d: %s"%(f.lineno,f.line) for f in at),"\n    ",str(e).strip().replace("\n","\n     ")[:600])
            for w in pages:w.p.close()
        browser.close()
    print("Notebook UI",len(cases)-failed,"of",len(cases));sys.exit(bool(failed))
