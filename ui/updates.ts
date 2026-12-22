import {api,type Instance,type Release} from "./api.js"
import {ask,say,show,task} from "./view.js"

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

/** Runs once after the program replaced itself. A stopped robot keeps its 「应用新版」. */
export async function updateRobots(robots:Instance[]){
  const renewed:string[]=[],failed:string[]=[]
  for(const {id,name} of robots.filter(b=>b.appReady&&!b.runtimeCurrent)){
    try{
      const r=await task("正在更新机器人「"+name+"」。需要新镜像时会先下载，请稍候…",()=>api<{changed:boolean}>("updateRobot",{id}))
      if(r.changed)renewed.push(name)
    }catch(e){failed.push(name+"："+(e instanceof Error?e.message:String(e)))}
  }
  say("已更新到 v"+__VERSION__+(renewed.length?"，机器人 "+renewed.join("、")+" 已换成新版。":"。"),"running")
  if(failed.length)await show("以下机器人尚未更新",failed.join("\n")+"\n\n选中机器人后点「应用新版」可以重试。")
}
