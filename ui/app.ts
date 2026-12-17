import {hostPage} from "./host.js"
import {mountChrome} from "./chrome.js"
import {guide} from "./guide.js"
import {Menu, ComboBox, Dialog, type MenuItem} from './zlc/fluent/index.js'
import {api,smoke,type Instance,type Probe,type Result,type Skill} from './api.js'
import {action,ask,clearNotice,col,el,fail,group,info,line,list,note,row,say,show,space,status,strip,task,two,working,words,wrap} from './view.js'
import {identity} from './wizard.js'
import {AgentPanel} from './agent.js'
import {author,library} from './library.js'
import {access,maintenance,restore,envLabel,dockerActions,type Ops} from './operations.js'
import {updates,readChannel,autoCheck} from './updates.js'

const app=document.querySelector<HTMLElement>('#app')!
const surface=el("div")
surface.id="surface"
const host=el("section","wizard")
const aux=el("div","tool-page")
const labels:Record<string,string>={environment:"准备 Docker",overview:"本机概览",library:"知识与技能",access:"飞书与权限",run:"运行维护",updates:"软件更新",help:"使用指南"}
const picker=new ComboBox(v=>void switchBot(String(v)).catch(fail),"选择机器人")
const current=()=>bots.find(p=>p.id===selected)
const panel=(_key:string)=>aux
let agent:AgentPanel,selected="",page="wizard",editing=false,draft=false
let env:Probe={installed:false,engine:false,compose:false,detail:"尚未检测"}
let bots:Instance[]=[],skills:Skill[]=[],issues:{id:string;message:string}[]=[]
let state:Result|undefined
let availableUpdate=""
const historyById=new Map<string,string[]>()
async function manual(){
  const d=new Dialog("手工建档")
  const f=identity({})
  d.content.classList.add("skill-dialog")
  d.content.append(f.root,note("仅创建本机实例，不启动服务。"))
  d.addAction("取消","cancel");d.addAction("创建实例","ok","primary")
  if(await d.open()!=="ok")return
  const obj=await api<Instance>("create",{...f.read(),notes:""})
  await reload("已手工建档，尚未绑定飞书。",obj.id)
}
function mark(v:boolean){editing=v}
async function discard(){
  if(!editing)return true
  if(!await ask("离开当前编辑","尚未保存的修改会丢失。","放弃修改",true))return false
  editing=false;return true
}

function openMore(anchor:HTMLButtonElement){
  if(working()||agent.active)return
  const items:MenuItem[]=[]
  const add=(label:string,cb:()=>unknown)=>items.push({label,action:()=>{Promise.resolve().then(cb).catch(fail)}})
  const tools=(...names:string[])=>names.forEach(k=>add(labels[k]!+(k==="updates"&&availableUpdate?" · 有新版":""),()=>go(k)))
  add("助手联调",()=>agent.checkConnection())
  tools("environment","help")
  items.push("separator")
  if(bots.length||issues.length)tools("overview")
  if(bots.length)tools("library","access","run")
  add("手工建档",manual)
  add("导入备份",()=>restore(reload))
  tools("updates")
  const m=new Menu(items),box=anchor.getBoundingClientRect()
  m.root.classList.add("extras")
  m.openAt(box.left,box.top-5)
  m.root.style.left=box.left+"px"
  m.root.style.top=Math.max(38,box.top-m.root.offsetHeight-5)+"px"
  const buttons=Array.from(m.root.querySelectorAll("button"))
  m.root.addEventListener("keydown",e=>{
    if(e.key==="ArrowUp"||e.key==="ArrowDown"){
      e.preventDefault()
      buttons[(buttons.indexOf(document.activeElement as HTMLButtonElement)+(e.key==="ArrowDown"?1:-1)+buttons.length)%buttons.length]?.focus()
    }
  })
  buttons[0]?.focus({preventScroll:true})
}
async function go(key:string,clear=true){
  if(working()||agent.active||!await discard())return
  if(clear)clearNotice()
  page=key
  if(page==="wizard"){surface.replaceChildren(host);return}
  renderTool()
  if(page==="access"&&!env.installed){
    const probe=await api<Probe>("probe")
    env=probe
    if(page==="access"&&!editing)renderTool()
  }
}
function renderTool(){
  if(page==="wizard")return
  const nav=row(action("返回向导",()=>go("wizard")),words(labels[page]??"","metric"),space())
  const p=current()
  if(p&&["run","library","access"].includes(page)){
    picker.setChoices(bots.map(b=>[b.id,b.name+" · "+b.id] as const))
    picker.value=p.id
    picker.root.setAttribute("aria-label","当前机器人")
    nav.append(picker.root)
  }
  if(page==="help"||page==="updates")nav.append(note("v"+__VERSION__))
  nav.classList.add("tool-nav")
  aux.replaceChildren()
  surface.replaceChildren(nav,aux)
  if(page==="environment")hostPage(aux)
  else if(page==="help")guide(aux)
  else if(page==="updates")updates(aux,bots,reload)
  else if(page==="overview")overview(p)
  else if(p&&page==="library")library(aux,p,skills,m=>reload(m),mark)
  else if(p&&page==="access")access(aux,p,operations(),mark)
  else if(p&&page==="run")maintenance(aux,p,operations(),state,historyById.get(p.id)??[])
  else aux.append(note("请先在向导中创建机器人。"))
  aux.scrollTop=0
}
function overview(p:Instance|undefined){
  const issue=issues.map(i=>info(i.id+"  "+i.message,true))
  const l=group("本机实例 · "+bots.length,[action("手工建档",manual),action("重新读取",async()=>{await reload("已重新读取实例。")})],
    bots.length?list(...bots.map(b=>{
      const e=line(b.name+"  ·  v"+b.version,b.domain+"  /  "+b.id,
        status(!b.runtimeCurrent?"模板待核对":!b.appReady?"待接入":!b.users.length?"待授权":"已配置",b.runtimeCurrent&&b.appReady&&b.users.length?"running":"warning"),
        action(b===p?"管理":"选择",()=>b===p?go('run'):switchBot(b.id)))
      if(b===p)e.classList.add("active-row");return e
    })):note("本机还没有机器人。可在向导中创建，或从备份恢复。"),...issue)
  const r=p?group(p.name,[action("实例目录",()=>api('folder',{id:p.id}))],
    list(line("专业方向",p.domain),line("回答范围",p.scope),line("使用者",p.users.length+" 位获准成员",action("配置权限",()=>go("access"))),
    line("知识与技能",p.notes.length+" 字符 · "+skills.filter(s=>s.enabled).length+" 项已启用技能",action("查看知识",()=>go("library")))),
    info("只有本机受理的请求才可能获得回复。主机休眠或断网期间，请求可能需要重发。")):
    group("建立第一个实例",[action("开始建档",()=>go("wizard"),"primary")],note("先选择身份与资料并确认发布，再绑定飞书和启动服务。个人知识和共用软件各自保存。"))
  panel("overview").replaceChildren(two(col(l,group("个人助手与共享实例",[author()],note("原始记忆、历史对话和草稿保留在个人环境。只把经本人审核的知识发布到团队机器人。"))),r))
}

function operations():Ops{return {env,run:operate,go:k=>void go(k),reload,refresh}}
async function refresh(){
  env=await task("正在检测 Docker…",()=>api<Probe>("probe"))
  say(env.detail,envLabel(env)?"running":"warning")
  return env
}
async function load(id?:string){
  const next=await api<Instance[]>("list")
  issues=await api("issues")
  const key=id??selected
  const pick=next.find(b=>b.id===key)??next[0]
  skills=pick?await api<Skill[]>("skills",{id:pick.id}):[]
  if(selected!==pick?.id)state=undefined
  selected=pick?.id??"";bots=next
  agent?.sync(bots)
}
async function reload(msg:string,focus?:string){
  await load(focus);mark(false)
  if(focus){if(!draft)agent.reset(focus);await go("access")}else renderTool()
  say(msg,"running")
}
async function switchBot(id:string){
  if(!await discard()){picker.value=selected;return}
  try{
    await load(id);renderTool()
    say("已切换至 "+current()?.name+"。","running")
  }catch(e){picker.value=selected;throw e}
}
async function operate(key:string){
  const p=current()
  if(!p||working())return
  if(editing){if(!await discard())return;renderTool()}
  if(!envLabel(env)){
    if(!envLabel(await refresh())){await show("需要本机 Docker",env.detail);return}
  }
  const confirmText:Record<string,string>={
    start:"将对 "+p.name+" 做启动检查，然后创建或重建容器并建立飞书长连接。若已有服务，当前任务可能中断。请先确认实例资料、名单和应用身份。",
    stop:"停止 "+p.name+" 的容器。未完成的问答可能中断。",
    feishu:"请在独立终端按 1 复用已有应用，或按 2 扫码新建。请先核对机构，避免重复创建。"
  }
  if(confirmText[key]&&!await ask(dockerActions[key]!,confirmText[key]!,key==="stop"?"确认停止":"继续",key==="stop"))return
  const history=historyById.get(selected)??[]
  const log=(d:string)=>{history.unshift(new Date().toLocaleTimeString()+"  "+dockerActions[key]+"\n"+d);historyById.set(selected,history.slice(0,30))}
  try{
    const result=await task(dockerActions[key]+(key==="feishu"?" · 请在独立终端内完成设置。":" · 请稍候…"),()=>api(key,{id:p.id}))
    log(result.detail)
    if(key==="status")state=result
    if(key==="start"||key==="stop")state=await api("status",{id:p.id})
    await reload(result.detail)
    if(key==="check"||key==="logs")await go("run",false)
  }catch(e){log(String(e));renderTool();await show(dockerActions[key]+"未完成",String(e));throw e}
}

async function init(){
  mountChrome()
  clearNotice()
  app.append(surface,strip.root)
  surface.append(host)
  if(location.hash==="#self-test"){await smoke();return}
  host.replaceChildren(words("正在检测本地助手…","boot"))
  await load()
  agent=new AgentPanel(host,{more:openMore,dirty:v=>{draft=v},done:async id=>{state=undefined;await load(id||selected)},selected:id=>{if(id&&selected!==id)void load(id).catch(fail)}})
  await agent.init(bots)
  if(issues.length)say("有实例无法读取，请在「更多」的本机概览中检查。","warning")
  void readChannel().then(()=>autoCheck(msg=>{availableUpdate=msg;if(page==="updates")renderTool()})).catch(()=>{})
}
window.tryClose=async()=>{
  if(agent?.active){await agent.stop();return}
  if(working()){say("请等待当前操作结束。","warning");return}
  if(!await discard())return
  if(draft&&!await ask("关闭向导","未提交的内容不会保存。","关闭",true))return
  window.ipc?.postMessage(JSON.stringify({op:"exit",args:{ok:true}}))
}
window.addEventListener("keydown",e=>{
  if(e.key==="F5"||e.ctrlKey&&["r","p"].includes(e.key.toLowerCase()))e.preventDefault()
  if(e.key==="Escape"&&!document.querySelector('dialog[open],:popover-open')&&page!=="wizard")void go("wizard")
})
for(const ev of ["dragover","drop"])document.addEventListener(ev,e=>e.preventDefault())
window.addEventListener("unhandledrejection",e=>fail(e.reason))
init().catch(e=>{host.replaceChildren(info("启动未完成。"+String(e),true),action("重试",()=>location.reload()))})
