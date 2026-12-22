"""Offline UI checks for the private and public Feishu setup screen.

Use a synthetic invitation by default. An optional --poster is decoded only
in memory and screenshots of a real invitation are never written to disk.
"""
from __future__ import annotations
import argparse
import io
import json
from pathlib import Path
import sys
from PIL import Image
from playwright.sync_api import sync_playwright
import zxingcpp

ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT/"tools"))
from team import invitation,read_poster

MOCK=r"""window.calls=[];window.round=0;
window.ipc={postMessage(raw){
 const {op,args,seq}=JSON.parse(raw);calls.push({op,args})
 const values={list:[],agentLast:null,assistant:null,discoverMaterials:{items:[]},materials:[],
     models:{codex:[{model:"gpt-test",efforts:["high"],speeds:[]}],claude:[]},
     draft:{id:"bot-00000001",name:"实验室助手",scope:"测试",domain:"物理",notes:""},
     agentDiscover:[{kind:"codex",available:true,version:"0.178.0-alpha.5"}]}
 if(op==="agentStart"){
   window.job={...args,started:Date.now(),run:"test",kind:"codex",quick:true,
    rev:1,active:true,status:"waiting",steps:[],events:[],notice:"",
    pending:{type:"binding",nonce:1,question:"连接飞书",organization:window.organization}}
   values.agentStart=structuredClone(job)
 }
 if(op==="agentPoll")values.agentPoll=args.rev===job.rev?null:structuredClone(job)
 if(op==="agentReply"){
   window.mode=args.mode
   if(args.mode==="qr"){
     job.pending={type:"bindingQr",nonce:2,question:"创建飞书机器人",organizationName:window.organization?.name,
       url:"https://accounts.feishu.cn/accounts/test?ticket=localfixture"}
     job.rev++
   }else{
     job.active=false;job.status="blocked";job.pending=null;job.rev++
   }
 }
 window.deliver({seq,value:values[op]===undefined?{}:values[op]})
}}"""

def check(browser,org,real):
    page=browser.new_page(viewport={"width":750,"height":555},screen={"width":1536,"height":960})
    page.set_default_timeout(6000)
    errors=[]
    page.on("pageerror",lambda e:errors.append(str(e)))
    page.add_init_script(MOCK)
    page.context.set_offline(True)
    def button(s):return page.get_by_role("button",name=s,exact=True)
    def start(data):
        page.goto((ROOT/"build/web/index.html").as_uri())
        page.evaluate("x=>{window.organization=x}",data)
        button("部署").click()
        button("复用已有应用").wait_for()
    def capture(name):
        if not real:page.screenshot(path=ROOT/"build"/("invite-"+name+".png"))
    def read(kind,w,h,expected):
        page.set_viewport_size({"width":w,"height":h})
        pic=page.locator("."+kind+"-qr")
        pic.wait_for()
        page.wait_for_function("()=>document.querySelector('img.qr-code')?.naturalWidth>0")
        assert page.locator("img.qr-code").count()==1
        page.evaluate("()=>document.fonts.ready")
        bounds=pic.bounding_box()
        assert bounds and bounds["y"]>=0 and bounds["y"]+bounds["height"]<=h,(kind,w,h,bounds)
        assert page.evaluate("""()=>{
            const e=document.querySelector('.conversation'), qr=document.querySelector('.qr-code').getBoundingClientRect()
            const area=e.getBoundingClientRect()
            return e.scrollWidth<=e.clientWidth+1 && qr.top>=area.top-1 && qr.bottom<=area.bottom+1
              && e.scrollHeight<=e.clientHeight+1 && !document.querySelector('.chat-bar').offsetHeight
        }"""),(kind,w,h,bounds)
        capture(kind+"-"+str(w))
        # Decode the whole visible viewport. Targeted locator screenshots can
        # scroll a clipped code into view and miss a problem on small screens.
        code=zxingcpp.read_barcode(Image.open(io.BytesIO(page.screenshot())))
        if not (code and code.text==expected):raise AssertionError(f"Cannot scan {kind} at {w}x{h}")
    start(org)
    assert button("我已加入，继续").is_visible()
    assert page.get_by_text("加入 "+org["name"],exact=True).is_visible()
    assert org["expires"] in page.locator(".feishu-copy").inner_text()
    if org["phone"]:assert org["phone"] in page.locator(".feishu-copy").inner_text()
    for size in ((750,555),(460,340),(500,690),(1200,740)):
        read("organization",*size,org["url"])
    button("复用已有应用").click()
    page.get_by_label("App Secret",exact=True).fill("test_credential_only")
    button("上一步").click()
    assert page.locator(".organization-qr").is_visible()
    assert not page.evaluate("calls.some(c=>c.op==='agentReply')")
    button("我已加入，继续").click()
    for size in ((750,555),(460,340)):
        read("application",*size,"https://accounts.feishu.cn/accounts/test?ticket=localfixture")
    assert page.evaluate("calls.filter(c=>c.op==='agentReply').length===1&&mode==='qr'")
    assert page.evaluate("!JSON.stringify(calls).includes(organization.url)&&!JSON.stringify(localStorage).includes(organization.url)")
    print("PASS: join and application codes scan independently, no invitation in client requests or browser storage",flush=True)
    page.set_viewport_size({"width":750,"height":555})
    start({**org,"expires":"2002-01-01"})
    assert "失效" in page.locator(".feishu-copy").inner_text() and not page.locator("img.qr-code").count()
    capture("expired")
    button("我已加入，继续").click()
    page.locator(".application-qr").wait_for()
    start({**org,"url":"https://feishu.cn.invalid/invite/untrusted"})
    assert "未能读取" in page.locator(".feishu-copy").inner_text() and not page.locator("img.qr-code").count()
    button("稍后绑定").click()
    page.wait_for_function("mode==='later'")
    start(None)
    assert not page.locator('img.qr-code').count() and button("扫码新建").is_visible()
    capture("public")
    button("复用已有应用").click()
    page.get_by_label("App ID",exact=True).fill("cli_fixture")
    page.get_by_label("App Secret",exact=True).fill("fixture_only")
    button("绑定应用").click()
    page.wait_for_function("mode==='manual'")
    assert not errors,errors
    page.close()
    print("PASS: later, expired and invalid invite, public build and manual binding",flush=True)


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--poster",type=Path)
    p.add_argument("--expires",default="2099-02-01")
    p.add_argument("--phone",default="+86")
    o=p.parse_args()
    org=read_poster(o.poster,o.expires,o.phone) if o.poster else invitation(
        "https://example.feishu.cn/invite/Example123456?join=1&team_name=DemoLab",o.expires,o.phone)
    with sync_playwright() as pw:
        installed=list((Path.home()/"AppData/Local/ms-playwright").glob("chromium_headless_shell-*/**/*headless*shell.exe"))
        browser=pw.chromium.launch(headless=True,executable_path=str(installed[-1]) if installed else None)
        check(browser,org,bool(o.poster))
        browser.close()
