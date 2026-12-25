import {api,type Probe,type Release,type Result} from "./api.js"
import {checkUpdate} from "./updates.js"
import {action,ask,note,row,space,status,words,wrap} from "./view.js"
import {Dialog,Segmented,StatusLine,ruledList,type StatusWord} from "./zlc/fluent/index.js"
import {manageAudience} from "./audience.js"
import {restore} from "./operations.js"

type Robot={id:string;name:string;feishuName?:string;version?:number;hasBackups?:boolean;bound?:boolean;runtimeCurrent?:boolean;issue?:string}
type Preview=Robot&{ticket:string;containers:number;running:boolean;volumes:number;networks:number;offline:boolean}
type LocalImage={tag:string;id:string;bytes:number;usedBy:string[]}
type Op="start"|"stop"|"setup"
type State={text:string;word:StatusWord;op?:Op;hint?:string;fault?:string;stopped?:boolean;busy?:boolean;offline?:boolean;late?:boolean;pending?:boolean}
// What settles by itself is asked again every few seconds, for two minutes at most.
const PAUSE=3000,PATIENCE=120_000,SOON="连上后，这里会自动更新。",LATER="稍后点「刷新」再看。"
const ops:Record<Op,[string,string]>={start:["启动","正在启动…"],stop:["停止","正在停止…"],setup:["重新连接","正在连接…"]}

function bytes(value:number){
  return value>0?(value>=1e9?(value/1e9).toFixed(2)+" GB":Math.ceil(value/1e6)+" MB"):""
}

// What a robot is doing, in words, with the one command that fits.
// `fault` is the short form for the main window.
export async function robotState({id,runtimeCurrent,issue}:{id:string;runtimeCurrent?:boolean;issue?:string}):Promise<State>{
  let s:Result&{busy?:boolean}
  try{s=await api("status",{id})}
  catch(e){
    const host=await api<Probe&{permissionDenied?:boolean;late?:boolean}>("probe").catch(()=>undefined)
    if(host?.engine!==false)return {text:e instanceof Error?e.message:String(e),word:"warning",fault:"状态未知"}
    const slow="Docker 还没有回答"
    if(host.late)return {text:slow,word:"warning",fault:slow,hint:SOON,late:true,pending:true}
    const text=!host.installed?"未安装 Docker":host.permissionDenied?"无法访问 Docker":"Docker 未启动"
    return {text,word:"warning",hint:host.detail,fault:text,offline:true}
  }
  const {running,stopped,busy}=s
  if(stopped===undefined)return {text:"状态未知",word:"idle"}
  let state:State
  if(stopped)state={text:"已停止",word:"idle",op:"start",fault:"已停止",stopped}
  else if(!running)state={text:s.detail.split("。")[0]!,word:"warning",op:"stop",hint:issue?"":"可以先停止，再重新启动。",fault:"未正常运行",pending:true}
  else{
    const link=s.feishu==="connected"?"":s.feishu==="disconnected"?"飞书已断开":s.feishu==="connecting"?"飞书连接中":"飞书待确认"
    const faults=[...(s.modelOnline?[]:["模型未连接"]),...(s.feishu==="disconnected"?[link]:[]),...(s.workRunning?[]:["工作容器未启动"])]
    const parts=link&&!faults.includes(link)?[...faults,link]:faults
    state={text:["运行中",...(parts.length?parts:["飞书已连接","模型已连接"])].join(" · "),
      word:faults.length?"warning":link?"task":"running",fault:faults[0],busy,pending:!!parts.length,
      op:!s.modelOnline?"setup":!s.workRunning?"start":"stop",
      hint:!link?"":s.feishu==="disconnected"?"请检查网络，恢复后会自动重连。":SOON}
  }
  // A changed template or text makes start and setup fail on purpose.
  if(runtimeCurrent===false||issue)state.op=stopped?undefined:"stop"
  if(runtimeCurrent===false)state={...state,text:state.text+" · 还是旧版",word:"warning",hint:"在主窗口点「全部更新」。"}
  return state
}

// Asked once per program run, silent when GitHub cannot be reached.

// Administrative operations stay in this dialog. The model never receives
// a deletion tool, an authority to confirm, or a Docker command string.
export async function manageLocal(selected:string,onRemoved:(id:string)=>Promise<void>){
  const d=new Dialog("管理")
  d.content.classList.add("settings-dialog","local-manager")
  let tab="robots",generation=0,changing=false
  const feedback=note(""),hint=note("")
  feedback.setAttribute("aria-live","polite")
  const list=ruledList("local-resources rolls")
  const tabs=new Segmented(key=>{
    if(changing||key===tab)return
    tab=String(key);tabs.setCurrent(key);void load()
  },"管理对象")
  tabs.setChoices([["robots","机器人"],["images","镜像"]])
  tabs.setCurrent(tab)
  const refresh=action("刷新",()=>load("",true),"quiet","重新读取飞书名称和本机状态")
  const portals=row(
    action("机构全部应用 ↗",()=>api("link",{target:"adminApps"}),"quiet","在飞书管理后台选择任意应用"),
    action("我的飞书应用 ↗",()=>api("link",{target:"feishu"}),"quiet","打开飞书开发者后台"),
    action("导入知识备份",()=>restore(change),"quiet","由配置助手生成的备份文件建立一台新机器人")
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
  const names=new Map<string,string>()
  type Slot={item:Robot;line:StatusLine;row:HTMLElement;hint:HTMLElement;op?:Op;button?:HTMLElement;until?:number}
  const slots=new Map<string,Slot>()
  // One question at a time, whoever asks it.
  let last:Promise<unknown>=Promise.resolve()
  const read=(item:Robot)=>{const answer=last.then(()=>robotState(item));last=answer.catch(()=>{});return answer}
  // The list itself stays scrollable while a robot starts.
  function busy(on:boolean){
    changing=on;d.hold(on?"":undefined)
    close.disabled=refresh.disabled=on
    tabs.root.inert=portals.inert=about.inert=on
    for(const button of list.querySelectorAll("button"))button.inert=on
  }
  function doing(text:string){feedback.textContent=text;d.hold(text)}
  async function change(fn:()=>Promise<string>,reload=true){
    if(changing)return
    busy(true)
    try{
      const text=await fn()
      if(text&&reload)await load(text)
      else feedback.textContent=text
    }catch(e){feedback.textContent=e instanceof Error?e.message:String(e)}
    finally{busy(false)}
  }
  // Only what differs is written: an answer like the last one changes nothing on the screen, and the focus stays.
  function paint(item:Robot,s:State){
    const slot=slots.get(item.id)
    if(!slot)return
    const {op}=s,hint=s.offline?"":s.hint??""
    slot.until=s.pending?slot.until??Date.now()+PATIENCE:undefined
    slot.line.show(s.text,s.word)
    if(slot.hint.textContent!==hint)slot.hint.textContent=hint
    if(op===slot.op)return
    const held=slot.button===document.activeElement
    slot.button?.remove();slot.button=undefined;slot.op=op
    if(!op)return
    slot.button=action(ops[op][0],()=>control(item,op),op==="stop"?"quiet":"standard")
    slot.button.setAttribute("aria-label",ops[op][0]+" "+(item.feishuName||item.name))
    slot.button.inert=changing
    slot.row.append(slot.button)
    if(held)slot.button.focus()
  }
  // A robot that has just started is not ready at once.
  let following=0
  async function follow(rev:number){
    if(following===rev)return
    following=rev
    const waiting=()=>rev===generation?[...slots.values()].filter(x=>x.until):[]
    while(waiting().length){
      await new Promise(done=>window.setTimeout(done,PAUSE))
      for(const slot of waiting()){
        if(changing)break
        const state=await read(slot.item)
        if(rev!==generation)return
        if(changing)break
        const late=!!slot.until&&Date.now()>slot.until
        paint(slot.item,late&&state.pending?{...state,pending:false,hint:state.hint===SOON?LATER:state.hint}:state)
      }
    }
    if(following===rev)following=0
  }
  function control(item:Robot,op:Op){
    return change(async()=>{
      if(op==="stop"){
        const now=await read(item)
        paint(item,now)
        if(now.offline||now.stopped)return now.hint??""
        if(!await ask("停止 · "+(item.feishuName||item.name),"停止期间不会回复。这段时间的飞书消息会在下次启动后补上。"+(now.busy?"\n正在执行的计算会中止，下次启动后重新做。":""),"停止",true))return ""
      }
      paint(item,{text:ops[op][1],word:"task"})
      doing(ops[op][1]);feedback.textContent="可能需要几分钟，完成前请不要关闭程序。"
      try{
        const {detail}=await api(op,{id:item.id})
        return op==="setup"?"":detail
      }finally{paint(item,await read(item));void follow(generation)}
    },false)
  }
  // One robot after the other. While Docker does not answer, one of them speaks for all.
  async function survey(bots:Robot[],rev:number){
    let down:State|undefined
    for(const bot of bots){
      if(!bot.bound)continue
      const state=down??await read(bot)
      if(rev!==generation)return
      paint(bot,state)
      if(state.offline||state.late)down=state
    }
    if(down?.offline&&down.hint&&!changing)feedback.textContent+=down.hint
    void follow(rev)
  }
  function robotRow(item:Robot){
    const name=item.feishuName||item.name
    const members=action("成员与沙盒",()=>change(async()=>{
      doing("正在读取成员名单…")
      const saved=await manageAudience({...item,name})
      return saved?"已保存「"+name+"」的成员权限。":""
    }))
    members.setAttribute("aria-label","管理成员 "+name)
    const remove=action("删除本地实例",()=>change(async()=>{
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
      if(!await ask("删除本机机器人？",parts.join("\n\n"),"确认删除",true))return ""
      doing("正在删除 "+name+"…")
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
    const folder=action("打开目录",()=>change(async()=>{await api("folder",{id:item.id});return ""}))
    folder.setAttribute("aria-label","打开目录 "+name)
    const entry=wrap("list-row",row(identity,space(),item.issue?folder:members,...(item.version?[remove]:[])))
    if(item.issue)entry.append(wrap("robot-state",row(status(item.issue,"warning")),
      note("请保留这个目录。有知识备份时，可用「导入知识备份」建立新机器人。")))
    if(item.bound||!item.issue){
      const line=new StatusLine(),bar=row(line.root,space()),hint=note("")
      slots.set(item.id,{item,line,row:bar,hint});entry.append(wrap("robot-state",bar,hint))
      paint(item,item.bound?{text:"正在读取状态…",word:"idle"}:{text:"尚未绑定飞书",word:"idle",hint:"在主窗口选中它后继续部署。"})
    }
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
      doing("正在删除镜像…")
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
    list.replaceChildren();slots.clear()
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
        void survey(bots,rev)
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
