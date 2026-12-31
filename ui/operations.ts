import {api,type Instance,type Result,type Probe} from "./api.js"
import {action,area,ask,choose,col,el,group,info,line,link,list,note,row,say,show,space,status,task,two,words,wrap} from "./view.js"
import {course} from "./wizard.js"
import {Dialog,Segmented} from "./zlc/fluent/index.js"

export const dockerActions:Record<string,string>={pull:"准备镜像",setup:"检查连接",feishu:"绑定飞书",check:"启动前自检",start:"启动服务",stop:"停止服务",logs:"诊断日志",status:"刷新状态"}
export const envLabel=(e:Probe)=>e.installed&&e.engine&&e.compose
export type Ops={
  run:(key:string)=>Promise<void>;reload:(msg:string,focus?:string)=>Promise<void>;go:(key:string)=>void;env:Probe;refresh:()=>Promise<Probe>
}
function dockBtn(k:string,ctrl:Ops,primary=false){
  return action(dockerActions[k]!,()=>ctrl.run(k),k==='stop'?'destructive':primary?'primary':'standard')
}
function actionLine(k:string,title:string,detail:string,ctrl:Ops){
  return line(title,detail,dockBtn(k,ctrl))
}
export function access(host:HTMLElement,p:Instance,ctrl:Ops,dirty:(v:boolean)=>void){
  const allow=area(p.users.join('\n'),"获准的 Open ID","每行一个 ou_…，仅接受本应用的标识。")
  allow.rows=4;allow.oninput=()=>dirty(true)
  const save=action("保存名单",async()=>{
    const users=[...new Set(allow.value.split(/[\s,，]+/).filter(Boolean))]
    if(users.some(u=>!/^ou_[a-zA-Z0-9_-]+$/.test(u)))throw Error("请使用本应用的 Open ID，不支持昵称、通配符或群号。")
    const del=p.users.filter(x=>!users.includes(x))
    const details="将名单从 "+p.users.length+" 人改为 "+users.length+" 人。"+(del.length?"\n将移除 "+del.length+" 人，请确认无误。":"")+(users.length?"":"\n名单为空时禁止启动。")
    if(!await ask("确认成员权限",details,"保存",!!del.length))return
    await task("核对停止状态和名单…",()=>api("access",{id:p.id,version:p.version,users,previousUsers:p.users}))
    await ctrl.reload("名单已更新。启动前请重新自检。")
  },"primary")
  const dReady=envLabel(ctrl.env)
  const left=col(group('本机接入',[action("重新检测",async()=>{if(allow.value!==p.users.join('\n')&&!await ask("重新检测","这将丢弃未保存的名单修改。","放弃并刷新"))return;await ctrl.refresh();await ctrl.reload("已重新检查本机环境。")})],
    list(line(ctrl.env.docker??"Docker Desktop",ctrl.env.detail,dReady?status("就绪","running"):link("安装说明","docker")),
    actionLine("pull","运行镜像","飞书连接和中文排版共用一份镜像",ctrl),
    actionLine("setup","模型接入",p.selectedClient==="api"?"使用填写的 API":p.selectedClient?"自动使用本机 "+(p.selectedClient==="codex"?"Codex":"Claude Code"):"在部署向导中选择助手一次即可。",ctrl),
    actionLine("feishu","飞书应用","选择正确机构，扫码新建或复用现有应用。",ctrl))),
    group("飞书后台",[action("权限清单",scopes),link("开发者后台","feishu")],
      list(line("应用能力","开启机器人，配置 WebSocket 长连接和事件 im.message.receive_v1。"),
        line("最小业务权限","im:message.p2p_msg:readonly\nim:message.group_at_msg:readonly\nim:message:send_as_bot"),
        line("发布并核对","按机构要求审核，确认目标成员在正式版本的可用范围内。插件额外需求以自检和接口反馈为准。"))))
  const right=col(group("人员准入",[status(p.appReady?"已填入凭据":"凭据待核对",p.appReady?"running":"warning")],
      note("名单成员可以私聊或在群里使用，也能在同一工作容器运行任意命令和读写共享文件。请仅添加可信成员。"),
      allow,row(action("怎样取得 ID",()=>show("取得本应用的 Open ID","在飞书 API 调试台选定这个应用，找带 user_id_type 或 member_id_type 的接口。选 open_id，点击“复制 open_id”，在组织架构里选择本人或获准同学。若没有入口，见使用指南的飞书实测。\n\n也可以让对方私聊本机器人发送一次约定短语，在该应用的事件记录中核对发件人 sender_id.open_id。不要复制其他应用的值或把原始记录发到群里。")),space(),save),
      !p.configReadable?info("本机配置文件无法安全解析，请先核查实例配置。",true):note("本机标记仅用于识别机器人。")),
    group("接入验收",[dockBtn("check",ctrl)],
      info("飞书长连接就绪后，请在机器人私聊里验证回复。无需发到群里。"),
      row(action("验证私聊",()=>acceptance(p)),action("转到运行维护",()=>ctrl.go("run"))),note("群聊另行测试。群内回复对全群可见，请仅在获准共享资料的群里使用。")))
  const n=!dReady?0:!p.appReady?1:!p.users.length?2:3
  host.replaceChildren(course(["运行环境","应用配置","人员准入","验证收发"],n,"本机检查与飞书实测分开记录"),two(left,right))
}
async function scopes(){
  const d=new Dialog("飞书应用 · 最小消息权限")
  const text=area(JSON.stringify({scopes:{tenant:["im:message.p2p_msg:readonly","im:message.group_at_msg:readonly","im:message:send_as_bot"],user:[]}},null,2),"权限 JSON","")
  text.readOnly=true;text.rows=10
  d.content.append(note("在权限管理中核对已有授权。仅当确实缺少这些权限时，复制下方内容供后台批量导入。"),text,note("事件订阅和版本发布需在目标机构另行确认。"))
  d.addAction("关闭","close","primary")
  const wait=d.open();text.focus();text.select();await wait
}
// A manual observation belongs to this window and instance. Never infer it
// from a running process, a WebSocket handshake, or a copied test message.
const receipts=new Map<string,string>()
export function recordPrivateReceipt(id:string,confirmed:boolean){
  if(confirmed)receipts.set(id,new Date().toLocaleTimeString("zh-CN",{hour12:false}))
  else receipts.delete(id)
}
function messageToCopy(value:string,label:string){
  const text=words(value)
  const hint=note("")
  hint.setAttribute("role","status")
  hint.hidden=true
  const copy=action(label,async()=>{
    try{
      await navigator.clipboard.writeText(value)
      hint.textContent="已复制，请粘贴到机器人私聊并发送。"
    }catch{
      const range=document.createRange()
      range.selectNodeContents(text)
      const selection=window.getSelection()
      selection?.removeAllRanges()
      selection?.addRange(range)
      hint.textContent="请复制选中的文字，再到飞书私聊发送。"
    }
    hint.hidden=false
  })
  return wrap("vbox",text,row(copy,hint))
}
const examples=[
  ["plot","计算绘图",
    "请用 Python 计算理想二能级系统的共振拉比振荡。初态为基态，Ω/(2π) = 100 kHz，忽略耗散。画出 0–20 μs 的激发态概率，标出第一个峰，并把图和 CSV 数据发给我。",
    "应收到曲线图和 CSV，第一峰在 5 μs，周期为 10 μs。"],
  ["pdf","中文 PDF",
    "请用实验室的 LaTeX 模板生成一页中文 PDF，解释高斯光束的束腰与瑞利长度。给出公式、示意图，并计算波长 780 nm、束腰半径 10 μm 时的瑞利长度。请直接发 PDF 附件。",
    "打开 PDF，核对中文、公式和示意图。空气中的瑞利长度约为 0.40 mm。"],
  ["ask","专业问答",
    "从你已掌握的研究资料中选一个具体项目，讲一次容易出错的判断。你会先查什么，怎样验证？请注明依据和适用条件。如果还没有相关资料，就用测量中的随机误差和系统误差举例，并说明这是通用示例。",
    "核对项目背景、判断依据和验证方法。没有导入资料时应明确说明。"],
  ["doc","飞书文档",
    "请新建一份飞书云文档《实验记录示例》，用虚构数据演示如何记录实验条件、测量结果和待复核事项。请标明是示例，写完回读检查，把能打开的文档链接发给我。",
    "会新建真实文档，机构内凭链接可读。打开链接，核对三项内容。"]
] as const
export function privateTest(feishuName?:string){
  const body=wrap("vbox")
  const tabs=new Segmented(v=>showExample(String(v)),"试用机器人")
  tabs.setChoices(examples.map(([id,title])=>[id,title] as const))
  function showExample(key:string){
    const [id,,prompt,expected]=examples.find(x=>x[0]===key)??examples[0]
    tabs.setCurrent(id)
    body.replaceChildren(messageToCopy(prompt,"复制问题"),note(expected))
  }
  showExample("plot")
  const target=feishuName?"「"+feishuName+"」":"刚绑定的机器人"
  return wrap("vbox",words("任选一个示例，复制后在飞书里私聊"+target+"。"),row(tabs.root),body,
    note("收到并核对这次回复后，点「已核对回复」。"))
}
export async function acceptance(p:Instance,onChange?:()=>void){
  const d=new Dialog("验证飞书私聊 · "+p.name)
  d.content.append(privateTest())
  d.addAction("尚未验证","later")
  d.addAction("已核对回复","confirmed","primary")
  const result=await d.open()
  if(result!=="later"&&result!=="confirmed")return
  recordPrivateReceipt(p.id,result==="confirmed")
  onChange?.()
  say(p.name+(result==="confirmed"?" · 本人已核对私聊回复。":" · 私聊尚未验证。")+"群聊未测试。",result==="confirmed"?"running":"idle")
}
function feishuConnection(state?:Result){
  const heading="飞书长连接"
  if(state?.refused)return line(heading,state.refused,status("不可用","warning"))
  if(state?.running===false)return line(heading,"启动网关后再刷新。",status("未连接"))
  switch(state?.feishu){
    case "connected":return line(heading,"已完成飞书握手。",status("已连接","running"))
    case "connecting":return line(heading,"请稍后刷新，连接成功后再发送测试消息。",status("连接中","task"))
    case "disconnected":return line(heading,"请检查网络和诊断日志，恢复后重新发送。",status("已断开","warning"))
    default:return line(heading,"请刷新状态，确认已连接后再测试。",status("待确认"))
  }
}
export function maintenance(host:HTMLElement,p:Instance,ctrl:Ops,state:Result|undefined,history:string[]){
  const folder=action("实例目录",()=>api("folder",{id:p.id}))
  const backup=action("备份知识",async()=>{
    const r=await api<{path:string;truncated?:boolean}>("backup",{id:p.id})
    await show("知识备份已保存",r.path+"\n\n含个人资料、历史正文和停用的技能，不含账号、成员名单、凭据与聊天记录。请按敏感资料保管。"+(r.truncated?"\n体积较大，只打包了可携带的最近版本。":""))
  })
  const receipt=note("")
  const updateReceipt=()=>{
    const when=receipts.get(p.id)
    receipt.textContent=(when?`本窗口曾于 ${when} 核对私聊回复。`:"本窗口尚未核对私聊回复。")+"群聊未测试。"
  }
  updateReceipt()
  const gateway=group("机器人",[dockBtn("status",ctrl),dockBtn("logs",ctrl)],
    line("本机容器",state?.detail??"请刷新状态。",status(state?.running?"运行中":state?.stopped?"未运行":"待检测",state?.running?"running":"idle")),
    feishuConnection(state),
    line("模型通道",state?.modelOnline?"已连接本机助手。":"确认助手已登录，启动服务后刷新。",status(state?.modelOnline?"已连接":"待连接",state?.modelOnline?"running":"idle")),
    line("工作容器",state?.workRunning?"文件保存在 /workspace。":"与网关一同启动。",status(state?.workRunning?"运行中":"未运行",state?.workRunning?"running":"idle")),
    wrap("action-row",wrap("row-txt",words("消息实测","metric"),receipt),action("验证私聊",()=>acceptance(p,updateReceipt))),
    row(dockBtn("check",ctrl),space(),dockBtn("stop",ctrl),action(state?.running?"重建服务":"启动服务",()=>ctrl.run("start"),"primary")))
  const files=group("实例与数据",[folder,backup],list(line("运行标识","labrelay-"+p.id+"  ·  "+__IMAGE__),
    line("本机知识","版本 v"+p.version+"。修改后请重建服务并新开会话，确认内容更新。"),
    line("运行限制","容器不能打开这台电脑的终端，也不能管理 Docker。每个容器上限 2 CPU、2 GiB 内存。")))
  const panel=group("本次操作记录",[],words(history.join('\n')||"此窗口尚无运行记录。诊断只汇总容器日志中的状态线索。","review log"),
    note("未收到回复时，依次检查进程、长连接、应用发布、该应用的 Open ID、模型与回传。每次复测请换一个标记。"))
  host.replaceChildren(two(col(gateway,files),col(panel,group("离线与迁移",[],note("电脑休眠时，其他设备不会代答。离线期间的消息可能丢失。迁机前先停止旧实例，在新主机导入备份并重新授权。"),action("查看接入配置",()=>ctrl.go("access"))))))
}
export function restore(run:(job:()=>Promise<string>)=>unknown){
  const wrong=async():Promise<string>=>{throw Error("请选择 LabTwin 导出的知识备份。")}
  choose(".json",15000000,text=>run(async()=>{
    let backup
    try{backup=JSON.parse(text)}catch{}
    if(backup?.format!=="LabTwin-knowledge-v1"||!Array.isArray(backup.revisions))return wrong()
    const d=new Dialog("导入为新机器人"),r=backup.revisions[0],notes=String(r?.notes??"").slice(0,1200)
    d.content.append(words(String(r?.name??"")+" · "+backup.revisions.length+" 个版本 · "+(r?.materials?.length??0)+" 项资料"),...(notes?[words(notes,"review")]:[]),note("仅导入可信备份。包含停用技能，不会替换本机实例或恢复凭据。"))
    d.addAction("取消","cancel");d.addAction("导入","ok","primary")
    if(await d.open()!=="ok")return ""
    const {id}=await api<{id:string}>("draft")
    await api("restore",{backup,id})
    return "已导入为新机器人。请复核技能和知识后再部署。"
  }),()=>run(wrong))
}
