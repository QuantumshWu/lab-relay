import {api,type Release} from "./api.js"
import {checkUpdate} from "./updates.js"
import {action,ask,note,row,space,words,wrap} from "./view.js"
import {Dialog,Segmented,ruledList} from "./zlc/fluent/index.js"
import {manageAudience} from "./audience.js"

type Robot={id:string;name:string;feishuName?:string;version:number;hasBackups:boolean;bound?:boolean}
type Preview=Robot&{ticket:string;containers:number;running:boolean;volumes:number;networks:number;offline:boolean}
type LocalImage={tag:string;id:string;bytes:number;usedBy:string[]}

function bytes(value:number){
  return value>0?(value>=1e9?(value/1e9).toFixed(2)+" GB":Math.ceil(value/1e6)+" MB"):""
}

// Administrative operations stay in this dialog. The model never receives
// a deletion tool, an authority to confirm, or a Docker command string.
export async function manageLocal(selected:string,onRemoved:(id:string)=>Promise<void>){
  const d=new Dialog("管理")
  d.content.classList.add("settings-dialog","local-manager")
  let tab="robots",generation=0,changing=false
  const feedback=note(""),hint=note("")
  feedback.setAttribute("aria-live","polite")
  const list=ruledList("local-resources")
  const tabs=new Segmented(key=>{
    if(changing||key===tab)return
    tab=String(key);tabs.setCurrent(key);void load()
  },"管理对象")
  tabs.setChoices([["robots","机器人"],["images","镜像"]])
  tabs.setCurrent(tab)
  const refresh=action("刷新",()=>load("",true),"quiet","重新读取飞书名称和本机状态")
  const portals=row(
    action("机构全部应用 ↗",()=>api("link",{target:"adminApps"}),"quiet","在飞书管理后台选择任意应用"),
    action("我的飞书应用 ↗",()=>api("link",{target:"feishu"}),"quiet","打开飞书开发者后台")
  )
  d.content.append(row(tabs.root,space(),refresh),portals,hint,list,feedback)
  const close=d.addAction("关闭","done")
  let release:Release|undefined
  const look=action("检查更新",async()=>{
    look.disabled=true;feedback.textContent="正在检查更新…"
    try{
      const found=await checkUpdate()
      feedback.textContent=found.detail
      if(found.available)look.replaceWith(action("更新到 v"+found.version,()=>{release=found;d.close("update")},"primary"))
    }catch(e){feedback.textContent=e instanceof Error?e.message:String(e)}
    look.disabled=false
  },"quiet")
  const about=row(note("LabTwin v"+__VERSION__),look)
  about.classList.add("about")
  d.actions.prepend(about)
  d.root.addEventListener("cancel",e=>{if(changing){e.preventDefault();e.stopImmediatePropagation()}},true)
  const names=new Map<string,string>()
  function busy(on:boolean){
    changing=on
    close.disabled=refresh.disabled=on
    list.inert=tabs.root.inert=about.inert=on
  }
  async function change(fn:()=>Promise<string>){
    if(changing)return
    busy(true)
    try{
      const text=await fn()
      if(text)await load(text)
      else feedback.textContent=""
    }catch(e){feedback.textContent=e instanceof Error?e.message:String(e)}
    finally{busy(false)}
  }
  function robotRow(item:Robot){
    const name=item.feishuName||item.name
    const members=action("成员与沙盒",()=>change(async()=>{
      feedback.textContent="正在读取成员名单…"
      const saved=await manageAudience({...item,name})
      return saved?"已保存「"+name+"」的成员权限。":""
    }))
    members.setAttribute("aria-label","管理成员 "+name)
    const remove=action("删除本地实例",()=>change(async()=>{
      feedback.textContent="正在核对这台机器人的资源…"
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
      if(!await ask("删除本机机器人？",parts.join("\n\n"),"确认删除",true))return ""
      feedback.textContent="正在删除 "+name+"…"
      await api("removeLocalRobot",{id:item.id,ticket:plan.ticket,confirmed:true})
      names.delete(item.id)
      await onRemoved(item.id)
      return "已删除本机机器人「"+name+"」。"
    }),"destructive")
    remove.setAttribute("aria-label","删除机器人 "+name+" "+item.id)
    const title=words(name+(item.id===selected?" · 当前":""),"metric")
    title.title=item.id
    const legacy=item.feishuName&&item.name!==name&&!item.name.startsWith("待绑定飞书 · ")?item.name:""
    const identity=wrap("row-txt",title,note(legacy?"本地原名 "+legacy+" · "+item.id:item.id))
    const entry=wrap("list-row",row(identity,space(),members,remove))
    if(item.bound){
      const link=(label:string,target:string,hint:string)=>{
        const button=action(label+" ↗",async()=>{
          try{await api("link",{id:item.id,target});feedback.textContent=""}
          catch(e){feedback.textContent=e instanceof Error?e.message:String(e)}
        },"quiet",hint)
        button.setAttribute("aria-label",label+" "+name)
        return button
      }
      entry.append(row(link("管理员 · 范围与启停","audienceAdmin","管理此应用的可用人员范围和启停状态"),
        link("Owner · 应用设置","appOwner","凭证与基础信息。已发布的应用须先由管理员停用，再在页面底部删除。")))
    }
    return entry
  }
  function imageRow(item:LocalImage){
    const used=[...new Set(item.usedBy.map(k=>{
      const project=k.match(/^labrelay-(.+)-(?:hermes|work)-\d+$/)?.[1]
      return names.get(k)??(project&&names.get(project))??k
    }))]
    const release=item.tag.match(/-r(\d+)$/)?.[1]
    const label=words(item.tag===__IMAGE__?"LabTwin · 含中文排版":
      release?"旧版运行镜像 · r"+release:"旧版排版镜像","metric")
    label.title=item.tag
    const remove=action("删除",()=>change(async()=>{
      if(!await ask("删除本机镜像？",item.tag+"\n\n下次部署可能需要重新下载或导入。不会删除本地离线包、机器人资料或远程镜像。","确认删除",true))return ""
      feedback.textContent="正在删除镜像…"
      const result=await api<{detail:string}>("removeLocalImage",{tag:item.tag,id:item.id,confirmed:true})
      return result.detail||"已删除本机镜像。"
    }),"destructive")
    remove.disabled=used.length>0
    remove.setAttribute("aria-label","删除镜像 "+item.tag)
    const status=used.length?"正在使用 · "+used.join("、"):"未占用"
    return wrap("list-row",row(wrap("row-txt",label,note([bytes(item.bytes),status].filter(Boolean).join(" · "))),space(),remove))
  }
  async function load(done="",sync=false){
    const rev=++generation
    list.replaceChildren()
    feedback.textContent=done||"正在读取…"
    portals.hidden=tab!=="robots"
    hint.textContent=tab==="robots"?"删除本机配置会保留飞书应用。要删除已发布的应用，请先在飞书停用。":"只列 LabTwin 的 Docker 镜像。仍有引用时不能删除。"
    try{
      if(tab==="robots"){
        const bots=await api<Robot[]>("localRobots")
        if(rev!==generation)return
        if(sync){
          feedback.textContent="正在从飞书更新名称…"
          let failed=0
          await Promise.all(bots.filter(b=>b.bound).map(async b=>{
            try{b.feishuName=(await api<{name:string}>("refreshBotName",{id:b.id})).name}
            catch{failed++}
          }))
          if(rev!==generation)return
          if(failed)done=failed+" 个应用暂时无法刷新，沿用上次名称。"
        }
        names.clear()
        for(const bot of bots)names.set(bot.id,bot.feishuName||bot.name)
        bots.sort((a,b)=>Number(b.id===selected)-Number(a.id===selected))
        list.replaceChildren(...bots.map(robotRow))
      }else{
        const images=await api<LocalImage[]>("localImages")
        if(rev!==generation)return
        images.sort((a,b)=>Number(b.tag===__IMAGE__)-Number(a.tag===__IMAGE__))
        list.replaceChildren(...images.map(imageRow))
      }
      feedback.textContent=done||(!list.childElementCount?(tab==="robots"?"没有可管理的本机机器人。":"没有找到本机镜像。"):"")
    }catch(e){if(rev===generation)feedback.textContent=e instanceof Error?e.message:String(e)}
  }
  const opened=d.open()
  void load()
  await opened
  generation++
  return release
}
