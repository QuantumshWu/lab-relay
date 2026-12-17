import {api,type Channel,type Instance} from './api.js'
import {checkBox,checked,Dialog} from './zlc/fluent/index.js'
import {action,ask,choose,col,group,info,line,list,note,row,say,show,space,status,task,two,words} from './view.js'
type Release=Channel&{available?:boolean}
let channel:Channel={}
let latest:Release={}
export async function readChannel(){channel=await api<Channel>("channel");return channel}
export async function autoCheck(notify:(msg:string)=>void){
  if(channel.auto){
    latest=await api<Release>("checkUpdate")
    if(latest.available)notify("新版 v"+latest.version+" 可用，请查看“软件更新”。")
  }
}
async function fingerprint(n:string){
  const raw=atob(n.replaceAll("-","+").replaceAll("_","/"))
  const bytes=Uint8Array.from(raw,c=>c.charCodeAt(0))
  if(bytes.length!==384)throw Error("该文件不包含受支持的公钥。")
  return Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",bytes)),x=>x.toString(16).padStart(2,"0")).join("").toUpperCase()
}
export function updates(host:HTMLElement,data:Instance[],reload:(msg:string)=>Promise<void>){
  const draw=()=>updates(host,data,reload)
  const subscribe=action("导入渠道",()=>choose('.json',20480,async text=>{
    const cfg=JSON.parse(text)
    if(typeof cfg?.publicKey!=="string"||typeof cfg?.repo!=="string")throw Error("请导入框架维护者提供的 channel.json。")
    const fp=await fingerprint(cfg.publicKey)
    const dialog=new Dialog("核对发布者")
    const auto=checkBox("打开管理器时自动检查新版本",()=>{})
    dialog.content.append(words("仓库  "+cfg.repo),words("签名公钥指纹\n"+fp),info("请从独立的可信渠道核对完整指纹，再订阅。程序只检查版本，不会自动执行新文件。",true),auto)
    dialog.addAction("取消","cancel");dialog.addAction("信任并订阅","save","primary")
    if(await dialog.open()!=="save")return
    channel=await api<Channel>("subscribe",{repo:cfg.repo,publicKey:cfg.publicKey,auto:checked(auto)})
    latest={};draw();say("已保存经本人核对的更新渠道。")
  }))
  const check=action("检查更新",async()=>{
    latest=await task("正在验证发布清单…",()=>api<Release>("checkUpdate"))
    draw();say(latest.detail??"检查完成。")
  },"primary")
  check.disabled=!channel.repo
  const forget=action("取消订阅",async()=>{
    if(!await ask("取消订阅","将移除本机信任的发布渠道。现有实例不会受影响。","取消订阅",true))return
    channel=await api("forget");latest={};draw();say("已取消订阅。")
  },"destructive")
  const buttons=[subscribe]
  if(channel.repo)buttons.push(forget)
  const download=action("下载已签名版本",async()=>{
    const r=await task("下载并验证程序文件…",()=>api<Release>("downloadUpdate",{version:latest.version}))
    say(r.detail??"已验证文件。");await show("版本下载",r.detail+"\n"+(r.path??""))
  },"primary")
  const revision=note("使用随程序交付的六份任务技能。")
  if(channel.repo)void api<{revision:number|null}>("skillsRevision").then(r=>{if(r.revision)revision.textContent="正在使用已验签的第 "+r.revision+" 版任务技能。"}).catch(()=>revision.textContent="本机技能签名待核对，请重新获取。")
  const updateSkills=action("更新任务技能",async()=>{
    if(!await ask("只更新任务技能","将从当前渠道下载六份部署与维护说明，核对签名及修订号。下次交给助手时生效，不更新 EXE。","更新"))return
    const r=await task("正在核对技能包…",()=>api<{revision:number;detail:string}>("updateSkills"))
    say(r.detail,"running");draw()
  })
  updateSkills.disabled=!channel.repo
  const left=col(group("桌面程序",[check],line("LabRelay","当前版本 v"+__VERSION__,status("Windows x64","task")),
    line("公共镜像",__IMAGE__),
    note(latest.detail??"安装包内含运行模板和飞书接入策略。不同主机各自检查版本。"),
    ...(latest.available?[row(space(),download)]:[])),
    group("任务技能",[updateSkills],revision,note("维护者可独立更新部署、知识、检查、修复、升级和迁移说明。")),
    group("GitHub 发布渠道",buttons,channel.repo?words(channel.repo+"\n"+channel.fingerprint+"\n"+(channel.auto?"启动时自动检查":"手动检查")):note("尚未订阅。请导入维护者提供的 channel.json 并核对签名公钥指纹。"),
      note("只从指定的公开仓库读取签名清单和程序文件。不会上传知识、身份或消息。")))
  const pending=data.filter(p=>!p.runtimeCurrent)
  async function apply(instances:Instance[]){
    if(!await ask("替换公共运行模板","仅更新已停机实例的 Compose 与公共策略，保留原文件备份。不会改动个人知识、名单和凭据。\n\n"+instances.map(i=>i.name+" / "+i.id).join("\n"),"更新模板"))return
    const failed:string[]=[]
    await task("正在检查各实例并升级…",async()=>{
      for(const p of instances)try{await api("upgrade",{id:p.id,version:p.version})}catch(e){failed.push(p.id+"  "+String(e))}
    })
    await reload("已更新 "+(instances.length-failed.length)+" 个实例。核对模板后请下载对应镜像并重新自检。")
    if(failed.length)await show("以下实例尚未升级",failed.join("\n"))
  }
  const upgrade=action("批量更新",()=>apply(pending))
  upgrade.disabled=!pending.length
  const right=col(group("本机公共模板",[upgrade],
    data.length?list(...data.map(p=>line(p.name,p.id,p.runtimeCurrent?status("一致","running"):action("核对并更新",()=>apply([p]))))):note("创建实例后可核对模板。"),
    info("更新前先停止目标实例。模板不一致也可能来自本地编辑，请先核对。更新后再到“飞书与权限”准备镜像。")),
    group("维护者发布",[],note("用源码包里的 tools/release.mjs 生成渠道文件和签名发布包。私钥放在仓库外，发布渠道只发送公钥。详细步骤见 docs/releases.md。")))
  host.replaceChildren(two(left,right))
}
