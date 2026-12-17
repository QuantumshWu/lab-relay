import {api,type Instance,type Result,type Probe} from "./api.js"
import {action,area,ask,choose,col,el,field,group,info,input,line,link,list,note,row,say,show,space,status,task,two,words,wrap} from "./view.js"
import {course} from "./wizard.js"
import {checkBox,checked,Dialog} from "./zlc/fluent/index.js"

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
    list(line("Docker Desktop",ctrl.env.detail,dReady?status("就绪","running"):link("安装说明","docker")),
    actionLine("pull","运行镜像",__IMAGE__+" · 已含飞书插件",ctrl),
    actionLine("setup","模型接入",p.selectedClient?"自动使用本机 "+(p.selectedClient==="codex"?"Codex":"Claude Code"):"在部署向导中选择助手一次即可。",ctrl),
    actionLine("feishu","飞书应用","选择正确机构，扫码新建或复用现有应用。",ctrl))),
    group("飞书后台",[action("权限清单",scopes),link("开发者后台","feishu"),link("插件说明","hermes")],
      list(line("应用能力","开启机器人，配置 WebSocket 长连接和事件 im.message.receive_v1。"),
        line("最小业务权限","im:message.p2p_msg:readonly\nim:message.group_at_msg:readonly\nim:message:send_as_bot"),
        line("发布并核对","按机构要求审核，确认目标成员在正式版本的可用范围内。插件额外需求以自检和接口反馈为准。"))))
  const right=col(group("人员准入",[status(p.appReady?"已填入凭据":"凭据待核对",p.appReady?"running":"warning")],
      note("名单成员可以私聊或群内 @，也能在同一工作容器运行任意命令和读写共享文件。请仅添加可信成员。"),
      allow,row(action("怎样取得 ID",()=>show("取得本应用的 Open ID","在飞书 API 调试台选定这个应用，找带 user_id_type 或 member_id_type 的接口。选 open_id，点击“复制 open_id”，在组织架构里选择本人或获准同学。若没有入口，见使用指南的飞书实测。\n\n也可以让对方私聊本机器人发送一次约定短语，在该应用的事件记录中核对发件人 sender_id.open_id。不要复制其他应用的值或把原始记录发到群里。")),space(),save),
      !p.configReadable?info("本机配置文件无法安全解析，请先核查实例配置。",true):note("本机标记、专业方向及回答范围不授予访问权限。")),
    group("接入验收",[dockBtn("check",ctrl)],
      info("网关启动后，在飞书里核实一次私聊、一次群内点名和一次非授权拒绝。"),
      row(action("打开验收清单",()=>acceptance(p)),action("转到运行维护",()=>ctrl.go("run"))),note("群内回答对所有群成员可见。上名单只限制谁能提问，请仅将机器人加入获准共享资料的群。")))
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
export async function acceptance(p:Instance){
  const d=new Dialog("飞书实测 · "+p.name)
  const nonce=Date.now().toString(36).slice(-5).toUpperCase()
  const checks=[
    ["私聊机器人，确认收到新标记","只回复 DM_"+nonce],
    ["群内从提及列表点选机器人，确认原群收到回复","只回复 GROUP_"+nonce],
    ["群里不点名时保持安静","用普通问句测试，避免 @所有人。"],
    ["非授权成员无法使用","用同意参加测试的账号，确认不会进入问答。"],
    ["在工作容器执行命令","!run python -c \"print(37*271)\"  应返回 10027。"],
    ["知识与边界符合预期","用一个已知问题、一个反例和一个跨项目问题核对。"],
    ["停止再启动后恢复接收","重新发一条带不同标记的消息，核对原会话。"]
  ].map(([label,detail])=>{const cb=checkBox(label!,()=>{});return {cb,item:wrap("vbox",cb,note(detail!))}})
  d.content.append(words("由本人在飞书客户端核对，仅本次记录。程序不代发消息。"),list(...checks.map(x=>x.item)))
  d.addAction("关闭","close");d.addAction("记录本次结果","save","primary")
  if(await d.open()==="save"){
    const passed=checks.filter(x=>checked(x.cb)).length
    say(p.name+" · 本人手工确认 "+passed+" / "+checks.length+" 项，标记 "+nonce+"。",passed===checks.length?"running":"warning")
  }
}
export function maintenance(host:HTMLElement,p:Instance,ctrl:Ops,state:Result|undefined,history:string[]){
  const folder=action("实例目录",()=>api("folder",{id:p.id}))
  const backup=action("备份知识",async()=>{
    const r=await api<{path:string;truncated?:boolean}>("backup",{id:p.id})
    await show("知识备份已保存",r.path+"\n\n含个人资料、历史正文和停用的技能，不含账号、成员名单、凭据与聊天记录。请按敏感资料保管。"+(r.truncated?"\n体积较大，只打包了可携带的最近版本。":""))
  })
  const gateway=group("Hermes 网关",[dockBtn("status",ctrl),dockBtn("logs",ctrl)],
    line("本机容器",state?.detail??"请刷新状态。",status(state?.running?"运行中":state?.stopped?"未运行":"待检测",state?.running?"running":"idle")),
    line("模型通道",state?.modelOnline?"已连接本机助手。":"确认助手已登录，启动服务后刷新。",status(state?.modelOnline?"已连接":"待连接",state?.modelOnline?"running":"idle")),
    line("工作容器",state?.workRunning?"文件保存在 /workspace。":"与网关一同启动。",status(state?.workRunning?"运行中":"未运行",state?.workRunning?"running":"idle")),
    line("飞书消息","在飞书发送 !run pwd 应返回 /workspace。",action("实测清单",()=>acceptance(p))),
    row(dockBtn("check",ctrl),space(),dockBtn("stop",ctrl),action(state?.running?"重建服务":"启动服务",()=>ctrl.run("start"),"primary")))
  const files=group("实例与数据",[folder,backup],list(line("运行标识","labrelay-"+p.id+"  ·  "+__IMAGE__),
    line("本机知识","版本 v"+p.version+"。修改后请重建服务并新开会话，确认内容更新。"),
    line("运行限制","无宿主机终端与 Docker 管理权限。每个容器上限 2 CPU、2 GiB 内存。")))
  const panel=group("本次操作记录",[],words(history.join('\n')||"此窗口尚无运行记录。诊断只汇总容器日志中的状态线索。","review log"),
    note("未收到回复时，依次检查进程、长连接、应用发布、该应用的 Open ID、模型与回传。每次复测请换一个标记。"))
  host.replaceChildren(two(col(gateway,files),col(panel,group("离线与迁移",[],note("电脑休眠时，其他设备不会代答。离线期间的消息可能丢失。迁机前先停止旧实例，在新主机导入备份并重新授权。"),action("查看接入配置",()=>ctrl.go("access"))))))
}
export function restore(reload:Ops["reload"]){
  choose(".json",3800000,async s=>{
    const backup=JSON.parse(s)
    if(backup?.format!=="LabRelay-knowledge-v1"||!Array.isArray(backup.revisions))throw Error("请选择 LabRelay 导出的知识备份。")
    const d=new Dialog("导入为全新实例")
    const id=input("","新实例 ID",32)
    const r=backup.revisions[0]
    d.content.append(field("实例 ID",id),words(String(r?.name??"")+" · "+backup.revisions.length+" 个版本"),words(String(r?.notes??"").slice(0,1200),"review"),note("仅导入可信备份。包含停用技能，不会替换本机实例或恢复凭据。"))
    d.addAction("取消","cancel");d.addAction("导入","ok","primary")
    if(await d.open()!=="ok")return
    const obj=await api<Instance>("restore",{backup,id:id.value.trim()})
    await reload("已恢复新实例。请复核技能和知识后再绑定飞书。",obj.id)
  })
}
