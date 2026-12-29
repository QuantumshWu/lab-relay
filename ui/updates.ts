import {api,type Instance,type Probe,type Release} from "./api.js"
import {action,ask,el,note,reason,row,say,show,task,words,wrap} from "./view.js"
import {permissionPanel} from "./feishu.js"
import {refusedRobot,standing,type Removed} from "./removal.js"
import {Dialog} from "./zlc/fluent/index.js"

export const checkUpdate=()=>api<Release>("checkUpdate")

/** A robot that does not have everything of this program yet. A draft gets it when it is deployed. */
export const behind=(b:Instance)=>b.appReady&&b.behind
const robots=async()=>(await api<Instance[]>("list")).map(b=>({...b,name:b.feishuName||b.name})).filter(b=>b.appReady)
const names=(bots:Instance[])=>bots.map(b=>"「"+b.name+"」").join("")
/** What everybody has to know who says yes to an update. It is asked once, everything after it goes by itself. */
function effect(bots:Instance[]){
  const busy=bots.filter(b=>b.busy)
  return "重启时问答会短暂中断，正在执行的任务会中止。停着的机器人也换成新版，仍然停着。知识、配置和工作文件都会保留。"+
    (busy.length?"\n\n"+names(busy)+"正在执行任务，更新会让它中止。":"")
}

export async function installUpdate(release:Release){
  const v=release.version
  if(!await ask("更新到 v"+v,"程序和所有机器人一起更新。新版从 GitHub 下载，核对签名后自动替换并重新打开，接着重启所有机器人。\n\n"+effect(await robots().catch(()=>[]))+
    (release.file?"\n\n程序文件会改名为 "+release.file+"，指向旧文件的快捷方式要重新建。":"")+
    (release.team?"\n\n当前是带机构邀请的内部版，更新后会变成公开版，不再带邀请。已绑定的机器人不受影响。":""),"全部更新"))return
  const done=await task("正在下载并核对 v"+v+"…",()=>api<Release>("installUpdate",{version:v}))
  if(done.installed)window.ipc!.postMessage(JSON.stringify({op:"exit",args:{ok:true}}))
  else{say("");await show("请手动替换程序",done.detail+"\n"+done.path)}
}

/** The robots that stay. One that Feishu does not take any more goes after a yes. If it is kept, no page of its application is opened. */
async function present(bots:Instance[],removed:Removed){
  const answers=await task("正在向飞书核对机器人…",()=>Promise.all(bots.map(b=>standing(b.id)))),stay:Instance[]=[]
  for(const [i,bot] of bots.entries()){
    const refused=answers[i]?.refused
    if(!refused||!await refusedRobot(bot.id,bot.name,refused,removed))stay.push({...bot,refused})
  }
  return stay
}

/** `url` is what somebody has to confirm, without it `note` says what is being waited for. */
type Permissions={left:number;note:string;url:string|null;opened:boolean}
/** What this version needs and a robot was not granted yet. It is confirmed on the phone, one robot after the other, everything is
 *  already chosen there. The dialog looks again and closes once all is granted. Until then the robot keeps its 「开通新权限」. */
export async function permit(bots:Instance[],removed:Removed){await grant(await present(bots,removed))}
async function grant(all:Instance[]){
  const bots=all.filter(b=>!b.refused)
  if(!bots.length){say("");return}
  const d=new Dialog("机器人要开通新权限"),left=new Set(bots.map(b=>b.id)),place=el("div")
  let shown=""
  d.content.append(place)
  const rows=bots.map(({id,name})=>{
    const text=note(""),bot={id,name,url:"",look}
    async function look(open=false){
      try{
        const now=await api<Permissions>("permissions",{id,open})
        bot.url=now.url??""
        if(now.left)text.textContent="还差 "+now.left+" 项。"+(open&&!now.opened?"浏览器没有打开，请用手机扫码。":now.note)
        else{left.delete(id);text.textContent="已全部开通。"}
      }catch(e){text.textContent="还没有核对到，会自动再试。"+reason(e)}
      if(!left.size)d.close("")
      const next=rows.find(r=>r.url),url=next?.url??""
      if(url===shown)return
      shown=url
      place.replaceChildren(...next?[permissionPanel(next.url,"扫码开通「"+next.name+"」的权限",
        words("请用创建这台机器人的飞书账号，在手机上确认。"),row(action("在电脑上打开",()=>next.look(true))))]:[])
    }
    d.content.append(wrap("action-row",wrap("row-txt",el("span","metric",name),text)))
    return bot
  })
  await task("正在核对飞书权限…",()=>Promise.all(rows.map(r=>r.look())))
  if(!left.size)return
  d.content.append(words("全部生效后自动关闭。要等管理员审核时可以先关掉，之后在主窗口选中机器人，点「开通新权限」。"))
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

/** The robots live in Docker. After the yes it is started here if it does not run. */
async function docker(){
  const look=()=>api<Probe>("probe")
  let now=await look()
  if(now.engine||!now.installed){if(!now.installed)throw Error(now.detail);return}
  await task("正在启动 Docker Desktop，可能要几分钟…",async()=>{
    // It may already be on its way, then there is nothing to start.
    await api("prepareEnvironment",{action:"docker_start"}).catch(()=>undefined)
    for(const until=Date.now()+300_000;!now.engine;now=await look()){
      if(Date.now()>until)throw Error("Docker Desktop 还没有就绪。请打开它看一下。"+now.detail)
      await new Promise(next=>setTimeout(next,2000))
    }
  })
}

/** Claude Code answers in every robot. This PC gets it once, and again when a version brings a newer one. */
async function brain(){
  const look=()=>api<{installed:boolean;progress?:string}>("brains.status")
  if((await look()).installed)return
  let open=true
  // It can take a while, so the line says how far it is.
  const follow=async()=>{
    while(open){
      await new Promise(next=>setTimeout(next,1000))
      const {progress}=await look().catch(()=>({progress:""}))
      if(open&&progress)say(progress,"task")
    }
  }
  try{await task("正在把 Claude Code 安装到机器人里。需要新镜像时会先下载，请稍候…",()=>{void follow();return api("brains.install")})}
  finally{open=false}
}

/** Every robot gets what this program brings: the one that runs is restarted, the one that was stopped stays so.
 *  `asked` is what brought this program here: "updated-all" after the question above, "updated" after the one of a version up to
 *  1.7.7, which did not say that a running task ends, "" if nobody has said yes yet. */
export async function updateRobots(asked:string,removed:Removed){
  const late=(await robots()).filter(behind),newer=late.filter(b=>b.newer)
  const done=()=>say("已更新到 v"+__VERSION__+"。","running")
  if(!late.length){if(asked)done();return}
  if(asked!=="updated-all"&&(asked!=="updated"||late.some(b=>b.busy))&&
    !await ask("更新机器人",names(late)+"还没有换成 v"+__VERSION__+"。更新会重启它们。\n\n"+effect(late)+
      (newer.length?"\n\n"+names(newer)+"用的是更新的 v"+newer[0]!.newer+"，这样会退回旧版。请先看看有没有打开错程序。":""),"全部更新"))return
  try{await docker();await brain()}
  catch(e){say("");await show("机器人还没有更新",reason(e)+"\n\n好了以后点「全部更新」。");return}
  const renewed:Instance[]=[],failed:string[]=[],reach:string[]=[]
  let freed=0
  for(const bot of await present(late,removed)){
    const {id,name}=bot
    try{
      const r=await task("正在更新机器人「"+name+"」，请稍候…",()=>api<{reach:number;freed:number}>("updateRobot",{id}))
      renewed.push(bot);freed+=r.freed
      if(r.reach)reach.push("「"+name+"」的 "+r.reach+" 位实验操作成员")
    }catch(e){failed.push(name+"："+reason(e))}
  }
  say("")
  if(failed.length)await show("以下机器人没有更新完",failed.join("\n")+"\n\n处理好以后点「全部更新」再试。")
  if(reach.length)await show("实验操作成员现在能用整台电脑",reach.join("、")+"以前只能运行准备好的程序，从这一版起可以让机器人像坐在电脑前一样操作这台电脑。\n\n要改的话，打开「管理 → 成员与沙盒」。")
  // Docker may have been too young to ask Feishu above.
  await permit(renewed.filter(b=>!b.refused),removed)
  if(renewed.length)say("已更新到 v"+__VERSION__+"，机器人 "+renewed.map(b=>b.name).join("、")+" 已换成新版。"+(freed?"旧镜像不再使用，已经删除，腾出约 "+(freed/1e9).toFixed(1)+" GB。":""),"running")
  else if(!failed.length)done()
}
