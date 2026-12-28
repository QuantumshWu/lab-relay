import {api} from "./api.js"
import {ask,reason,say,show,words} from "./view.js"
import {Dialog} from "./zlc/fluent/index.js"

export type Robot={id:string;name:string;feishuName?:string;version?:number;hasBackups?:boolean;bound?:boolean;runtimeCurrent?:boolean;issue?:string}
type Preview=Robot&{ticket:string;containers:number;running:boolean;volumes:number;networks:number;offline:boolean}
/** What the main window keeps about a robot goes with it. */
export type Removed=(id:string)=>Promise<void>

/** Shows what goes with the robot, and deletes it after a yes. */
export async function removeRobot(item:Robot,doing:(text:string)=>void){
  const name=item.feishuName||item.name
  doing("正在核对这台机器人的资源…")
  const plan=await api<Preview>("robotRemovalPreview",{id:item.id})
  if(plan.id!==item.id||plan.name!==item.name||plan.feishuName!==item.feishuName||plan.version!==item.version)throw Error("配置已变化，请先刷新。")
  const parts=[
    name+"（"+plan.id+"）",
    "将永久删除本机配置、飞书凭据、会话、实验程序、本机任务文件、实例内知识历史"+(plan.hasBackups?"和实例内备份":"")+"。",
    ...(plan.containers||plan.volumes||plan.networks?[
      (plan.running?"将先停止服务。":"")+"同时移除 "+plan.containers+" 个容器、"+plan.volumes+" 个数据卷和 "+plan.networks+" 个专用网络。工作文件、已安装的包和 Hermes 修改会一并删除。"
    ]:[]),
    "保留 Knowledge 目录、原始资料、公共镜像和飞书云端应用。"
  ]
  if(!await ask("删除本机机器人？",parts.join("\n\n"),"确认删除",true))return false
  doing("正在删除 "+name+"…")
  await api("removeLocalRobot",{id:item.id,ticket:plan.ticket,confirmed:true})
  return true
}

/** The connection of a deleted application stands, so Feishu itself has to be asked. Nothing if it cannot be reached. */
export const standing=(id:string)=>api<{name?:string;refused?:string}>("standing",{id}).catch(()=>undefined)

/** Nothing here brings back a robot that Feishu does not take any more. Whoever sits here decides whether it goes. */
export async function refusedRobot(id:string,name:string,why:string,removed:Removed){
  const d=new Dialog("「"+name+"」收不到飞书消息")
  d.content.append(words(why+"\n\n如果只是停用，在飞书里重新启用后可以继续用。不再用的话，可以把它从这台电脑删除。"))
  d.addAction("先留着","keep");d.addAction("删除本地实例","remove","destructive-primary")
  if(await d.open()!=="remove")return false
  try{
    const item=(await api<Robot[]>("localRobots")).find(b=>b.id===id)
    if(!item||!await removeRobot(item,text=>say(text,"task")))return false
    await removed(id)
    return true
  }catch(e){await show("没有删除「"+name+"」",reason(e));return false}
  finally{say("")}
}
