import {api,type Instance,type Release} from "./api.js"
import {action,ask,el,note,say,show,task,words,wrap} from "./view.js"
import {Dialog} from "./zlc/fluent/index.js"

export const checkUpdate=()=>api<Release>("checkUpdate")

export async function installUpdate(release:Release){
  const v=release.version
  if(!await ask("更新到 v"+v,"从 GitHub 下载新版并核对发布者签名，替换当前程序后自动重新打开，再把正在运行的机器人换成新版。问答会短暂中断。知识、配置和工作文件都会保留。"+
    (release.file?"\n\n程序文件会改名为 "+release.file+"，指向旧文件的快捷方式要重新建。":"")+
    (release.team?"\n\n当前是带机构邀请的内部版，更新后会变成公开版，不再带邀请。已绑定的机器人不受影响。":""),"更新"))return
  const done=await task("正在下载并核对 v"+v+"…",()=>api<Release>("installUpdate",{version:v}))
  if(done.installed)window.ipc!.postMessage(JSON.stringify({op:"exit",args:{ok:true}}))
  else{say("");await show("请手动替换程序",done.detail+"\n"+done.path)}
}

type Permissions={left:number;declared:boolean;note:string;opened:boolean}
/** What this version needs and a robot was not granted yet. Feishu's page opens by itself, everything on it is already chosen.
 *  The dialog looks again and closes once all is granted. Until then the robot keeps its 「开通新权限」. */
export async function permit(bots:Instance[]){
  const d=new Dialog("机器人要开通新权限"),left=new Set(bots.map(b=>b.id))
  const rows=bots.map(({id,name})=>{
    let seen=false
    const text=note("")
    const look=async(open=!seen)=>{
      try{
        const now=await api<Permissions>("permissions",{id,open})
        seen||=now.opened
        if(now.left)text.textContent="还差 "+now.left+" 项。"+(now.declared?now.note:seen?"已在浏览器打开申请页。":"浏览器没有打开，请点「打开申请页」。")
        else{left.delete(id);button.remove();text.textContent="已全部开通。"}
      }catch(e){text.textContent="还没有核对到，会自动再试。"+(e instanceof Error?e.message:String(e))}
      if(!left.size)d.close("")
    }
    const button=action("打开申请页",()=>{text.textContent="正在打开申请页…";return look(true)})
    d.content.append(wrap("action-row",wrap("row-txt",el("span","metric",name),text),button))
    return {id,look}
  })
  await task("正在核对飞书权限…",()=>Promise.all(rows.map(r=>r.look())))
  if(!left.size)return
  d.content.append(words("在申请页点「确认开通权限」，再按提示创建并发布版本。这里会自动复查，全部生效后自动关闭。\n\n要等管理员审核时可以先关掉，之后在主窗口选中机器人，点「开通新权限」。"))
  d.addAction("以后再说","later")
  let open=true
  for(const {id,look} of rows)void (async()=>{
    while(open&&left.has(id)){
      await new Promise(next=>setTimeout(next,10_000))
      if(open&&left.has(id))await look()
    }
  })()
  await d.open();open=false
}

/** Runs once after the program replaced itself. A stopped robot keeps its 「应用新版」. */
export async function updateRobots(robots:Instance[]){
  const renewed:Instance[]=[],failed:string[]=[]
  for(const bot of robots.filter(b=>b.appReady&&!b.runtimeCurrent)){
    const {id,name}=bot
    try{
      const r=await task("正在更新机器人「"+name+"」。需要新镜像时会先下载，请稍候…",()=>api<{changed:boolean}>("updateRobot",{id}))
      if(r.changed)renewed.push(bot)
    }catch(e){failed.push(name+"："+(e instanceof Error?e.message:String(e)))}
  }
  if(failed.length)await show("以下机器人尚未更新",failed.join("\n")+"\n\n选中机器人后点「应用新版」可以重试。没有这个按钮时，在「管理」里启动它。")
  if(renewed.length)await permit(renewed)
  say("已更新到 v"+__VERSION__+(renewed.length?"，机器人 "+renewed.map(b=>b.name).join("、")+" 已换成新版。":"。"),"running")
}
