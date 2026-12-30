import type {HostState} from "./host.js"
import {installInfo} from "./host.js"
import {api,type Instance,type Release,type Result} from "./api.js"
import {behind,checkUpdate,installUpdate,permit,updateRobots} from "./updates.js"
import {Preferences,Review,type Saved} from "./personal.js"
import {manageLocal,robotState} from "./manage.js"
import {standing} from "./removal.js"
import {deploymentAudience,type Access} from "./audience.js"
import {action,area,ask,clearNotice,diff,el,fail,info,input,link,note,row,say,show,space,status,studyLog,summaryLabel,words,wrap} from "./view.js"
import {ComboBox,Dialog,EditableCombo,Segmented,command,form,row as setting,titleRow} from "./zlc/fluent/index.js"
import {privateTest,recordPrivateReceipt} from "./operations.js"
import qr from "qrcode-generator"
import {joinPanel,applicationPanel,permissionPanel,type Invitation} from "./feishu.js"

type Agent={kind:string;available:boolean;version:string;path:string;detail:string;moved?:boolean}
type Question={organization?:Invitation;organizationName?:string;access?:Access;interview?:boolean;number?:number;limit?:number;preview?:string;nonce:number;type:string;question:string;options?:string[];details?:string[];action?:string;notes?:string;old?:string;title?:string;body?:string;url?:string;users?:string[];feishuName?:string}
type ScopeCheck={total:number;granted?:number;state:string;message:string;missing?:string[];pending?:string[];url?:string|null}
type Preview={epoch:number;from:number;next:number;append:string}
type Snapshot={readingChats?:boolean;retryStudy?:boolean;chatIssues?:string[];studyWork?:number;studyIncremental?:boolean;studyBase?:number;profileDraft?:Partial<Draft>;materialsApplied?:boolean;creating?:boolean;created?:boolean;study?:{cited:number;total:number;chapters:number;questions:number;chats?:number;uncited?:number};scopeCheck?:ScopeCheck;quick?:boolean;draft?:string;mode?:string;modeWarning?:string;preview?:Preview;environment?:HostState;lastText?:string;run:string;rev:number;kind:string;task:string;id:string;active:boolean;status:string;
 activity?:string;steps:{title:string;state:string;detail?:string}[];events:{seq?:number;time:number;text:string;kind:string}[];
 started:number;updated:number;notice:string;report:string;warning?:string;pending?:Question;percent?:number;currentAction?:string}


type Draft={id:string;name:string;notes:string}
type Role="operator"|"robot"
const agentName=(kind:string)=>kind==="claude"?"Claude Code":kind==="api"?"API":"Codex"
// Where a model service can be asked: with a lock, or on this PC itself. The PC goes by the same rule.
const serviceAddress=(a:string)=>a.length<=2000&&/^(https:\/\/|http:\/\/(127\.0\.0\.1|localhost):)[A-Za-z0-9][!-~]*$/.test(a)&&!/[@?#"'\\<>{}|^`]/.test(a)
// The address as the PC keeps it: without what Claude Code adds to it by itself.
const serviceBase=(typed:string)=>{
  let a=typed.trim().replace(/\/+$/,"")
  for(const tail of ["/v1/messages","/v1"])if(a.endsWith(tail))a=a.slice(0,-tail.length).replace(/\/+$/,"")
  return a
}
const textButton=(s:string,fn:()=>unknown)=>action(s,fn)
const types:Record<string,string>={
  ...installInfo,
  publish:'将完整正文提供给本实例全部获准提问者。',skill:'保存为文字技能并启用。同名技能会被覆盖。',rollback:'恢复上一版身份、正文和技能。已发出的消息不会撤回。',backup:'个人资料、知识历史和停用技能会在本机实例目录的 backups 子目录保存。',feishu:'请在独立终端按 1 复用已有应用，或按 2 扫码新建。请先核对机构，避免重复创建。',start:'自检后重建容器并连接飞书，可能中断在途问答。',stop:'目标服务将停止，未完成的问答可能中断。',upgrade:'替换公共模板并备份原模板。'}



function disclosure(title:string,...content:HTMLElement[]){
  const details=el('details','wizard-details')
  details.append(summaryLabel(title),wrap("section-body",...content))
  return details
}
function labelled(title:string,control:HTMLInputElement|HTMLTextAreaElement){
  const l=el("label","editor")
  control.setAttribute("aria-label",title)
  l.append(el("span","",title),control)
  return l
}


class Client{
  kind="codex"
  custom=""  // The path of a program that the owner has named, or the address of a model service.
  key=""  // The key for that service, typed just now. The PC keeps it, this window does not.
  kept=""  // The address whose key the PC keeps for this robot.
  // What was chosen for a robot that is not there yet. It stands nowhere but here until the robot is made.
  unborn?:{kind:string;custom:string;key:string;model:string;context?:number}
  found?:Agent  // The program in use, once the PC has been asked.
  prefs:Preferences
  constructor(readonly role:Role){this.prefs=new Preferences(role)}
  async load(id:string,agents:Agent[]){
    const saved=await this.prefs.load(this.role==="robot"?id:"")
    let stored=""
    try{stored=localStorage.getItem("labrelay."+this.role+".kind")??""}catch{}
    const chosen=this.role==="robot"&&!id?this.unborn:undefined
    this.kind=saved?.kind??chosen?.kind??(agents.find(a=>a.available&&a.kind===stored)??agents.find(a=>a.available))?.kind??"codex"
    this.custom=saved?.custom??chosen?.custom??""
    this.key=saved?"":chosen?.key??"";this.kept=saved?.kind==="api"?saved.custom:""
    this.found=undefined
  }
  fork(){
    const copy=new Client(this.role)
    copy.kind=this.kind;copy.custom=this.custom;copy.key=this.key;copy.kept=this.kept;copy.unborn=this.unborn;copy.found=this.found;copy.prefs=this.prefs.copy()
    return copy
  }
  value():Saved{
    const settings={...this.prefs.get(this.kind)}
    if(this.role==="robot")settings.access=""
    return {kind:this.kind,custom:this.custom,settings,...(this.kind==="api"&&this.key?{key:this.key}:{})}
  }
  remember(){
    this.prefs.remember(this.kind)
    try{localStorage.setItem("labrelay."+this.role+".kind",this.kind)}catch{}
  }
}

export class AgentPanel{
  private bots:Instance[]=[]
  private agents:Agent[]=[]
  private selected=""
  private draft!:Draft
  private operator=new Client("operator")
  private robot=new Client("robot")
  private snap?:Snapshot
  private last?:Snapshot
  private review?:Review
  private selections=new Map<string,Review>()
  private beforeStudy=""
  private aside=""
  private studyAttempt?:{task:NonNullable<Review["task"]>;request:string}
  private reviewing?:Promise<void>
  private busy=false
  // What the window is doing right now. It stays open until then.
  private progress?:string
  // Saved, but the restart failed: these robots still work with the old version.
  private unstarted=new Set<string>()
  private generation=0
  private turns:string[]=[]
  private bar=wrap("controls chat-bar")
  private thread=wrap("conversation")
  private history=wrap("vbox")
  private manuscript=words("")
  private detailText=words("")
  private cursor={epoch:-1,offset:0}
  private received=0
  private preview(p?:Preview){
    if(!p)return
    if(p.epoch!==this.cursor.epoch||p.from!==this.cursor.offset){
      if(p.from!==0){this.cursor={epoch:-1,offset:0};return}
      this.received=0
      this.manuscript.replaceChildren();this.detailText.replaceChildren()
    }
    for(const el of [this.manuscript,this.detailText]){
      if(!el.firstChild)el.append(new Text())
      if(p.append)(el.firstChild as Text).appendData(p.append)
    }
    this.received+=p.append.length
    this.cursor={epoch:p.epoch,offset:p.next}
    this.manuscript.hidden=!p.next
  }
  private live=wrap("agent-output vbox")
  private content=wrap("vbox")
  private reply=area("","对话","",3600)
  private footer=wrap("controls")
  private templates=new Segmented(v=>this.prefill(String(v)),"常用提示")
  private composer=wrap("vbox composer",this.templates.root,this.reply,this.footer)
  private template=""
  private preparingMemory=false
  private memoryRequest?:{text:string;recent:Awaited<ReturnType<Review["latest"]>>}
  private prefill(key:string){
    if(this.active||this.busy||this.preparingMemory)return
    this.memoryRequest=undefined
    this.template=key
    this.templates.setCurrent(key)
    if(key==="memory"){void this.fillMemory().catch(fail);return}
    const samples:Record<string,string>={
      deploy:"请部署飞书机器人。\n名称沿用飞书，扫码时填写一次。\n自动准备运行环境，沿用我选定的模型与资料。",
      check:"请检查这个机器人的飞书连接、权限、公共镜像和模型。说明缺什么，并帮我处理。"
    }
    this.reply.value=samples[key]!
    this.reply.rows=key==="deploy"?3:2
    this.reply.focus()
    this.enabled()
  }
  /** What can be applied to this robot is asked about at once, by name. Otherwise a study is prepared, in words that the owner can change. */
  private async fillMemory(){
    const p=this.current(),id=this.selected
    this.preparingMemory=true;this.enabled()
    const previous=this.reply.value
    let selection:Review|undefined
    try{
      if(!this.review)await this.reviewing
      if(this.active||id!==this.selected||previous!==this.reply.value)return
      if(!this.review)throw Error("本机资料还未就绪，请稍后再试。")
      const chosen=p?.appReady&&this.review.dirty?this.review:undefined
      const recent=chosen?undefined:await this.review.latest()
      if(this.active||id!==this.selected||previous!==this.reply.value)return
      selection=chosen??(p?.appReady&&recent?.count?recent.next:undefined)
      if(!selection){
        const text="增量整理本机新增或变化的记忆与技能，保留已有专题。\n先保存到本机，暂不发布。"
        this.memoryRequest={text,recent:recent!}
        this.reply.value=text;this.reply.rows=2;this.reply.focus()
        this.reply.setSelectionRange(text.length,text.length)
      }
    }finally{this.preparingMemory=false;this.enabled()}
    if(selection){this.template="";this.templates.setCurrent(null);await this.applySelection(selection,true)}
  }
  private async sendMemory(text:string){
    const {text:filled,recent}=this.memoryRequest!
    if(recent.revision&&recent.framework!==5){this.message("LabTwin","旧草稿需要先在「选择记忆与技能」中归档。");return}
    if(!this.available(this.operator)){await this.settings("operator");return}
    // Words that the owner has changed go to the assistant as they stand there.
    await this.beginStudy({instructions:recent.guide,extra:text===filled?"":text,paths:[],revision:recent.revision},text)
  }
  private async copyScopes(){
    const {manifest}=await api<{manifest:string}>("feishuScopes")
    try{await navigator.clipboard.writeText(manifest);this.message("飞书","已复制应用权限清单。请在飞书开发者后台批量导入并发布。")}
    catch{const d=new Dialog("飞书应用权限");const t=area(manifest,"权限清单","",30000);t.readOnly=true;t.rows=10;d.content.classList.add("settings-dialog");d.content.append(t);d.addAction("关闭","close");const result=d.open();t.select();await result}
  }
  private deploy=action("部署",()=>this.start(true))
  private submit=action("发送",()=>this.submitText(),"primary")
  private stopButton=action("停止任务",()=>this.stop(),"destructive")
  private memory=action("选择记忆与技能",()=>this.selectMemory())
  private permissions=action("开通新权限",()=>this.work(async()=>{await permit([this.current()!],this.forget);await this.refresh()}))
  private updateSelection=action("应用更新",()=>this.applySelection(),"primary")
  private counter=note("")
  private logs=action("详情",()=>this.details())
  private logPanel?:Dialog
  private release?:Release
  private lastEvent=0
  private picker=new ComboBox(v=>void this.change(String(v??"")).catch(fail))
  constructor(private host:HTMLElement){
    this.templates.setChoices([["deploy","部署机器人"],["memory","更新记忆与技能"],["check","检查与维护"]])
    this.reply.rows=2
    this.reply.addEventListener("keydown",e=>{
      if(e.key==="Enter"&&!e.shiftKey){e.preventDefault();this.submit.click()}
    })
    this.reply.oninput=()=>this.enabled()
    this.picker.root.setAttribute("aria-label","当前机器人")
    this.thread.setAttribute("role","log")
    this.live.setAttribute("aria-live","polite")
    this.manuscript.hidden=true
    this.thread.append(this.history,this.manuscript,this.live,this.content)
    this.host.append(this.bar,this.thread,this.composer)
    this.content.append(note("正在连接本机助手…"))
    this.host.inert=true
    window.addEventListener("focus",()=>{if(!this.busy)void this.look(30000)})
  }
  async init(){
    try{
      const [bots,agents,last]=await Promise.all([api<Instance[]>("list"),api<Agent[]>("agentDiscover"),api<Snapshot>("agentLast").catch(()=>undefined)])
      this.bots=bots;this.agents=agents;this.last=last
      await this.operator.load("",agents)
      await this.change(bots.find(p=>p.id===last?.id)?.id??bots[0]?.id??"")
    }finally{this.host.inert=false}
  }
  private current(){return this.bots.find(p=>p.id===this.selected)}
  private available(c:Client){
    if(c.kind==="api")return serviceAddress(c.custom)&&!!c.prefs.get("api").model&&(!!c.key||c.kept===c.custom)
    return c.found?c.found.available:!!c.custom||this.agents.some(a=>a.kind===c.kind&&a.available)
  }
  private get active(){return !!this.snap?.active}
  private get resume(){return !!this.selected&&this.last?.id===this.selected&&this.last.status!=="completed"&&this.last.task==="deploy"}
  private storeDraft(draft?:Draft){
    try{
      if(draft){
        localStorage.setItem("labtwin.draft",draft.id)
      }else if(localStorage.getItem("labtwin.draft")===this.draft.id){
        localStorage.removeItem("labtwin.draft")
      }
    }catch{}
  }
  private async freshDraft(){
    let previous=""
    try{
      previous=localStorage.getItem("labtwin.draft")??""
    }catch{}
    // A temporary ID keeps an unsent selection separate from existing robots.
    if(this.bots.some(p=>p.id===previous))previous=""
    const next=await api<Draft>("draft",{previous})
    this.draft=this.draft?.id===next.id?this.draft:next
    this.storeDraft(this.draft)
  }
  private async change(id:string){
    if(this.busy||this.active)return
    if(this.reply.value.trim()&&!await ask("切换机器人","当前输入尚未发送。","放弃输入并切换")){this.picker.value=this.selected;return}
    this.busy=true;this.host.inert=true
    try{
      clearNotice()
      this.selected=id;this.reply.value="";this.turns=[];this.snap=undefined;this.template="";this.memoryRequest=undefined
      this.history.replaceChildren();this.live.replaceChildren();this.content.replaceChildren();this.manuscript.hidden=true
      if(!id)await this.freshDraft()
      await this.refresh()
    }finally{this.free()}
  }
  private async refresh(){
    const epoch=++this.generation
    this.bots=(await api<Instance[]>("list")).map(b=>b.feishuName?{...b,name:b.feishuName}:b)
    if(this.selected&&!this.current()){this.selected="";await this.freshDraft()}
    const p=this.current()
    await this.robot.load(this.selected,this.agents)
    this.picker.setChoices([...[...this.bots].map(b=>[b.id,b.name+(this.bots.filter(x=>x.name===b.name).length>1?" · "+b.id:"")] as const),["","新建机器人"]])
    this.picker.value=this.selected
    this.top()
    this.review=undefined
    this.counter.textContent="正在查找本机记忆…";this.memory.disabled=true
    const review=new Review()
    this.reviewing=review.scan(this.selected).then(()=>{
      if(epoch!==this.generation)return
      const key=this.selected||this.draft.id
      const pending=this.selections.get(key)
      if(pending&&!pending.hasSameBaseline(review)){
        this.selections.delete(key)
        this.message("LabTwin","这台机器人的知识版本已改变，请重新核对勾选内容。")
      }
      this.review=this.selections.get(key)??review
      this.memory.disabled=false
      this.paintSelection()
      if(!this.active)this.idle()
    }).catch(e=>{if(epoch===this.generation){this.counter.textContent="扫描失败，点此重试";this.memory.disabled=false;fail(e)}})
    if(!this.history.childElementCount){
      const message=this.resume?"上次部署未完成，可以直接续办。":p?.appReady?"可以直接告诉我想修改什么。" :"可以先选资料，点「部署」后在飞书取名。"
      const intro=words(message);intro.classList.add("welcome")
      this.history.append(intro)
    }
    this.idle()
  }
  private paintSelection(){
    const review=this.review
    if(!review)return
    const {memory,skill}=review.available
    this.counter.textContent=review.dirty?"已选 "+review.size+" 项 · "+(this.current()?.appReady?"待应用":"待部署"):
      this.unstarted.has(this.selected)?"已保存，重启后生效":
      review.size?"已生效 "+review.size+" 项":"本机 "+memory+" 条记忆 · "+skill+" 项技能"
  }
  // 「管理」 names a problem of the selected robot. One look per occasion, no polling.
  private manager=action("管理",()=>this.manage(),"quiet","查看运行状态，管理成员、本机机器人、MCP 和镜像")
  private fault=""
  private seen=""
  private looked=0
  private flag(fault=""){
    this.fault=fault
    this.manager.textContent="管理"+(fault?" · "+fault:"")
    this.manager.classList.toggle("warning-ink",!!fault)
  }
  private async look(pause=0){
    const p=this.current(),valid=()=>!this.active&&p===this.current()
    if(!valid()||Date.now()-this.looked<pause)return
    this.looked=Date.now()
    let state=p?.appReady?await robotState(p):undefined
    if(state&&!state.stopped&&!state.offline&&await standing(p!.id))state=await robotState(p!)
    // The model and Feishu come back by themselves a moment after a start.
    if(state?.fault&&!state.refused&&!state.stopped&&!state.offline&&state.fault!==this.fault&&valid()){
      this.flag()
      await new Promise(done=>window.setTimeout(done,20000))
      if(!valid()||this.busy)return
      state=await robotState(p!)
    }
    if(!valid())return
    this.flag(state?.fault)
    if(p&&state&&!p.refused!==!state.refused){p.refused=state.refused;if(!this.busy)this.idle()}
    if(state?.refused&&!this.told.has(p!.id)){
      this.told.add(p!.id)
      this.message("LabTwin","「"+p!.name+"」收不到飞书消息。"+state.refused+"不再用的话，可以在「管理」中删除本地实例。")
    }
  }
  private told=new Set<string>()
  // A robot that fails verification is missing from the list. Say so once.
  private async missing(){
    const broken=(await api<{id:string;message:string}[]>("issues")).filter(x=>!this.told.has(x.id))
    for(const {id} of broken)this.told.add(id)
    if(!broken.length)return
    const names=await api<{id:string;name:string;feishuName?:string}[]>("localRobots").catch(()=>[])
    for(const {id,message} of broken){
      const p=names.find(x=>x.id===id)
      this.message("LabTwin","「"+(p?.feishuName||p?.name||id)+"」暂时打不开。"+message+"可以在「管理」中查看。")
    }
  }
  private models=wrap("controls chat-models")
  private header(){
    const button=(role:Role)=>{
      const c=this[role],{model}=c.value().settings,name=model?c.prefs.label(c.kind,model):agentName(c.kind)
      const b=action((role==="operator"?"配置助手":"机器人模型")+" · "+name,()=>this.settings(role))
      b.setAttribute("aria-label",role==="operator"?"配置助手":"机器人模型")
      b.title=agentName(c.kind)+" · "+(model||"客户端默认")
      return b
    }
    const at=[...this.models.children].indexOf(document.activeElement!)
    this.models.replaceChildren(button("operator"),button("robot"))
    ;(this.models.children[at] as HTMLElement|undefined)?.focus()
  }
  private top(){
    this.header()
    for(const {prefs,kind,custom} of [this.operator,this.robot]){
      const client=kind==="claude"?custom:""
      if(prefs.asked!==client)void prefs.find(client).then(()=>this.header())
    }
    this.manager.classList.add("manage-local")
    if(this.seen!==this.selected){this.seen=this.selected;this.flag()}
    void this.look()
    void this.missing().catch(()=>{})
    const release=this.release
    const update=release?[action("更新到 v"+release.version,()=>this.update(release))]:
      this.bots.some(behind)?[action("全部更新",()=>this.renew())]:[]
    this.bar.replaceChildren(wrap("field-control target-picker",this.picker.root),this.manager,...update,this.models)
    this.reply.placeholder="告诉 "+agentName(this.operator.kind)+" 要做什么…"
  }
  /** The robots first, also when somebody has put a new program here by hand. Then look for a new version now and again. */
  async updates(asked:string){
    if(asked||this.bots.some(b=>behind(b)&&!b.newer))await this.renew(asked)
    const look=async()=>{
      const found=await checkUpdate().catch(()=>undefined)
      if(!found?.available||found.version===this.release?.version)return
      this.release=found;this.top()
    }
    window.setInterval(()=>void look(),6*3_600_000)
    await look()
  }
  private async renew(asked=""){
    if(!this.active)await this.work(async()=>{await updateRobots(asked,this.forget);await this.refresh()})
  }
  private async update(release:Release){
    if(!this.active&&!this.busy&&await this.close())await installUpdate(release)
  }
  private forget=async(id:string)=>{
    this.selections.delete(id);this.unstarted.delete(id)
    recordPrivateReceipt(id,false)
    if(this.last?.id===id)this.last=undefined
    try{
      localStorage.removeItem("labtwin.left."+id)
      if(localStorage.getItem("labtwin.draft")===id)localStorage.removeItem("labtwin.draft")
    }catch{}
    if(this.selected===id){
      this.selected="";this.snap=undefined;this.turns=[]
      this.reply.value="";this.beforeStudy=""
      this.history.replaceChildren();this.live.replaceChildren();this.content.replaceChildren()
      await this.freshDraft()
    }
  }
  private async manage(){
    if(this.active||this.busy)return
    this.busy=true
    let release:Release|undefined
    try{
      release=await manageLocal(this.selected,this.forget)
      await this.refresh()
    }finally{this.free()}
    if(release)await this.update(release)
  }
  private enabled(){
    this.submit.disabled=this.busy||this.preparingMemory||!this.reply.value.trim()||this.reply.disabled
  }
  private idle(){
    this.bar.inert=false;this.templates.root.hidden=false
    if(!this.reply.value){this.template="";this.memoryRequest=undefined;this.reply.rows=2}
    this.templates.setCurrent(this.template||null)
    this.deploy.title="扫码时会一起开通标配的飞书应用权限，包括群消息、文档管理与成员信息。"
    const late=!!this.current()&&behind(this.current()!)
    this.deploy.textContent=this.resume?"续办":this.current()?.appReady?"重新部署":"部署"
    this.reply.hidden=false;this.reply.disabled=false
    this.reply.placeholder="告诉 "+agentName(this.operator.kind)+" 要做什么…"
    const unpermitted=this.current()?.appReady&&!this.current()!.permitted&&!this.current()!.refused&&!late&&!this.resume
    const pendingUpdate=this.current()?.appReady&&(this.review?.dirty||this.unstarted.has(this.selected))
    this.footer.replaceChildren(this.memory,this.counter,space(),...(this.snap?[this.logs]:[]),...(unpermitted?[this.permissions]:[]),
      ...(pendingUpdate?[this.updateSelection]:!late&&(!this.current()?.appReady||this.resume)?[this.deploy]:[]),this.submit)
    this.enabled()
  }
  private async settings(role:Role){
    if(this.active||this.busy)return
    const c=this[role].fork()
    // How much the model of a service takes belongs to that model at that address: what was saved for this robot, made or not, when
    // the dialog opens.
    const own=c.kept===c.custom?c.prefs.get("api"):c.unborn?.kind==="api"&&c.unborn.custom===c.custom?c.unborn:undefined
    const was=c.kind==="api"&&own?{custom:c.custom,model:own.model,context:own.context}:undefined
    const find=(fresh=false)=>c.prefs.find(c.kind==="claude"?c.custom:"",fresh)
    void find()
    const isGui=role==="operator"
    const dlg=new Dialog(isGui?"配置助手":"机器人模型")
    dlg.content.classList.add("settings-dialog")
    const controls=wrap("vbox"),program=wrap("vbox"),login=wrap("vbox"),probe=wrap("vbox")
    let service=c.kind==="api"?c.custom:c.kept  // The address of the model service, while a program is looked at.
    const clients=new Segmented(v=>{if(c.kind!==v){c.kind=String(v);c.custom=v==="api"?service:"";c.found=undefined;void paint()}}, "客户端")
    clients.setChoices(isGui?[["codex","Codex"],["claude","Claude Code"]]:[["codex","Codex"],["claude","Claude Code"],["api","API"]])
    const line=form("narrow")
    line.append(setting("客户端",clients.root))
    dlg.content.append(note(isGui?"负责这个窗口里的对话和本机操作。":"负责飞书里的回答。用这台电脑上 Codex 或 Claude Code 的订阅，或者用一个按量计费的 API。"),line,program,login,probe,controls)
    dlg.addAction("取消","no")
    const save=dlg.addAction("保存","save","primary")
    let round=0  // Only the last look at the programs counts.
    const paint=async()=>{
      const own=++round,name=agentName(c.kind),here=()=>own===round&&dlg.root.open
      clients.setCurrent(c.kind)
      if(c.kind==="api"){
        // No program of this PC: an address and its key. The model is one of those that the service names: chosen from its list
        // where it gives one, typed where it gives none.
        const address=input(c.custom,"https://…",2000),key=input(c.key,"",512),p=c.prefs.get("api")
        let offered:{id:string;context?:number}[]=[]  // What the service at this address offers for this key.
        let asked=""  // The address and key that the list is being asked for, or has come for.
        let failed=false  // The service was asked and has given no list.
        let turn=0  // Only the last list counts.
        let chosen=p.model  // The model that was chosen last. What is being typed into the field is not chosen yet.
        const ready=()=>serviceAddress(c.custom)&&(!!c.key||c.kept===c.custom)  // The service can be asked: an address, and a key for it.
        // The names on offer. While a name is being typed, those that hold what is typed.
        const names=(part="")=>{
          const all=offered.map(m=>m.id),near=part?all.filter(n=>n.toLowerCase().includes(part.toLowerCase())):all
          return near.length?near:all
        }
        const model=new EditableCombo(name=>{
          p.model=chosen=name;model.fill(names(),name,false)
          result.replaceChildren();typed()
        })
        // `keep`: what is being typed into the field stays as it is.
        const offer=(keep:boolean)=>{
          model.fill(names(),chosen,keep)
          model.root.classList.toggle("no-list",!offered.length)
        }
        key.type="password";key.autocomplete="new-password";model.input.maxLength=200
        address.setAttribute("aria-label","接口地址");key.setAttribute("aria-label","密钥");model.input.setAttribute("aria-label","模型")
        const fields=form("narrow"),result=wrap("vbox"),wrong=note("接口地址要以 https:// 开头，不含空格和中文符号，也不带 ? 和 # 后面的部分。")
        const listing=words("","note-long"),size=words("","context-size")
        fields.append(setting("接口地址",address),setting("密钥",key),setting("模型",model.root),setting("上下文长度",size))
        // What the service at this address offers for this key. A list that has come is not asked for again. One that has not come
        // is asked for again when the owner comes to the model again.
        const look=async()=>{
          const pair=c.custom+"\n"+c.key
          if(!ready()||pair===asked)return
          asked=pair;failed=false
          const mine=++turn
          listing.textContent="正在读取这家服务的模型列表…"
          const got=await api<{models:{id:string;context?:number}[]}>("agentModels",{id:this.selected,custom:c.custom,key:c.key}).then(r=>r.models,(e:Error)=>e.message)
          if(mine!==turn||!here())return
          if(typeof got==="string"){asked="";failed=true;listing.textContent=got+"\n模型名请照这家服务的文档填。";typed();return}
          offered=got;listing.textContent=""
          // One model only: there is nothing to choose.
          const [first,...more]=got
          if(first&&!more.length&&!p.model&&!model.input.value.trim()){p.model=chosen=first.id;offer(false)}else offer(true)
          typed()
        }
        const test=action("测试连接",async()=>{
          test.disabled=true
          result.replaceChildren(note("正在向模型问一个很短的问题，一般十几秒。"))
          const said=await api<{seconds:number}>("agentTest",{id:this.selected,...c.value()})
            .then(r=>[status("连接正常，"+r.seconds+" 秒收到了模型的回答。","running")],(e:Error)=>[status("没有通过","warning"),words(e.message,"copy")])
          if(!here())return
          result.replaceChildren(...said);typed()
        })
        const typed=()=>{
          service=c.custom=serviceBase(address.value);c.key=key.value.trim()
          key.placeholder=c.kept&&c.kept===c.custom?"已保存。要换密钥才填":"这家服务的 API 密钥"
          wrong.hidden=!c.custom||serviceAddress(c.custom)
          // How much the model takes at once is for its service to say, not for the owner: the robot asks the service whenever it
          // begins a conversation. What is saved with the robot stands in where the service says nothing then: what the service says
          // here, or what stood there for this model at this address.
          const said=offered.find(m=>m.id===p.model)?.context??(was&&was.custom===c.custom&&was.model===p.model?was.context:undefined)
          if(said)p.context=said;else delete p.context
          size.textContent=p.model!==chosen?"":said?said.toLocaleString("en-US")+" token":p.model&&offered.length?"这家服务没有给出":""
          model.input.placeholder=offered.length?"点右侧箭头选择，也可以直接填":failed?"这家服务文档里的模型名":ready()?"点这里读取这家服务的模型":"先填接口地址和密钥"
          test.disabled=save.disabled=!this.available(c)
        }
        // What a test has said was about what stood there then.
        model.input.addEventListener("input",()=>{
          p.model=model.input.value.trim();model.fill(names(p.model),chosen,true)
          result.replaceChildren();typed()
        })
        // What was typed and taken back has chosen nothing, and all the names are on offer again.
        model.input.addEventListener("blur",()=>model.fill(names(),chosen,false))
        // A list is the one of that address and that key.
        for(const f of [address,key])f.addEventListener("input",()=>{
          turn++;asked="";failed=false;offered=[];listing.textContent="";offer(true)
          result.replaceChildren();typed()
        })
        // The key goes out for the list when the owner comes to choose the model: then the address and the key stand there as they
        // are meant. Writing into one of the two sends nothing, and neither does leaving it: an address that is half written, or the
        // one of another service while the old key still stands there, does not get the key.
        model.input.addEventListener("focus",()=>void look())
        controls.hidden=true;login.replaceChildren()
        program.replaceChildren(note("接口地址填这家服务给 Claude Code 用的那一个，它的文档里叫 ANTHROPIC_BASE_URL。"),fields,wrong,listing,
          note("上下文长度（模型一次能容纳多少）由这家服务给出，机器人在对话快满时自己整理。服务没给出时，对话装不下会被拒绝一次，整理后接着做。"),
          note("按用量计费，费用由这家服务收取。密钥只存在这台电脑上，机器人的容器拿不到。"),row(space(),test))
        probe.replaceChildren(result)
        // A robot that has its key at this address is shown the list at once: that key has been there before.
        offer(false);typed();if(!c.key)void look()
        return
      }
      controls.replaceChildren(c.prefs.controls(c.kind));controls.hidden=false;login.replaceChildren();probe.replaceChildren()
      if(!c.found){
        save.disabled=true
        program.replaceChildren(note("正在查找 "+name+"…"))
        const found=await api<Agent>("agentLocate",{kind:c.kind,custom:c.custom})
          .catch((e:Error):Agent=>({kind:c.kind,available:false,version:"",path:"",detail:e.message}))
        if(own!==round)return
        c.found=found
        if(found.moved)c.custom=""
      }
      const found=c.found
      // First whether it works, then its settings.
      controls.hidden=save.disabled=!found.available
      const change=()=>{
        const path=input(found.path,name+" 可执行文件的完整路径",1024)
        const use=action("使用这个路径",async()=>{
          const custom=path.value.trim().replace(/^"|"$/g,"")
          const {version}=await api<{version:string}>("agentVerifyEntry",{kind:c.kind,path:custom})
          if(own!==round)return
          c.custom=custom;c.found={kind:c.kind,available:true,version,path:custom,detail:""};void find();void paint()
        })
        const auto=action("重新自动查找",()=>{c.custom="";c.found=undefined;void find();void paint()},"quiet")
        return [path,row(use,auto)]
      }
      if(!found.available){
        program.replaceChildren(status(name+" 现在用不了","warning"),words(found.detail,"copy"),...change())
        return
      }
      const result=wrap("vbox")
      const test=action("测试连接",async()=>{
        test.disabled=true
        result.replaceChildren(note("正在向模型问一个很短的问题，一般十几秒。"))
        const said=await api<{seconds:number}>("agentTest",c.value())
          .then(r=>[status("连接正常，"+r.seconds+" 秒收到了模型的回答。","running")],(e:Error)=>[status("没有通过","warning"),words(e.message,"copy")])
        test.disabled=false
        if(here())result.replaceChildren(...said)
      })
      program.replaceChildren(row(status(name+" "+found.version,"running"),space(),test,action("更换路径",()=>{program.replaceChildren(...change());probe.replaceChildren()},"quiet")),
        words(found.path,"note-long"),...(found.moved?[note("原来填写的路径已经失效，已自动换成这一个。")]:[]))
      probe.replaceChildren(result)
      if(c.kind==="claude"){
        const check=async(signing=false)=>{
          const now=await api<{ready:boolean;open:boolean}>("claudeStatus",{custom:c.custom}).catch(()=>undefined)
          if(!here())return
          if(now?.ready){
            if(signing){await find(true);if(here())void paint()}
            else login.replaceChildren(status("已登录","running"))
            return
          }
          if(signing&&now?.open){window.setTimeout(()=>void check(true),2500);return}
          login.replaceChildren(row(status(signing?"登录没有完成":"还没有登录","warning"),action("登录 Claude Code",async()=>{
            await api("claudeLogin",{custom:c.custom})
            login.replaceChildren(note("请在浏览器里确认授权。完成后登录窗口会自动关闭，这里会显示已登录。"))
            void check(true)
          })),note(signing?"请检查网络和代理设置，再登录一次。":"这里用的是命令行的 Claude Code，和 Claude 桌面应用分开登录。登录一次就行。"))
        }
        void check()
      }
    }
    void paint()
    if(!isGui)dlg.content.append(row(action("复制飞书权限清单",()=>this.copyScopes())))
    if(await dlg.open()!=="save")return
    if(!this.available(c))throw Error(c.kind==="api"?"请填写接口地址、密钥和模型。":"未找到该客户端。")
    if(!isGui&&this.selected){
      await api("saveAssistant",{id:this.selected,...c.value()})
      // The PC keeps the key now, and only for a service: with a program it has dropped the key.
      c.kept=c.kind==="api"?c.custom:"";c.key=""
    }else if(!isGui){
      // A robot that is not there yet gets it when it is made.
      const p=c.prefs.get(c.kind);c.unborn={kind:c.kind,custom:c.custom,key:c.key,model:p.model,context:p.context}
    }
    c.remember();this[role]=c;this.top()
  }
  private async selectMemory(offer?:Review){
    if(this.active||this.busy)return
    if(!this.review){
      const epoch=this.generation
      await this.reviewing
      if(this.busy||this.active||epoch!==this.generation)return
      if(!this.review){await this.refresh();return}
    }
    const baseline=this.review,review=(offer??baseline).copy(),p=this.current()
    const d=new Dialog("选择记忆与技能")
    d.content.classList.add("import-dialog")
    d.addAction("取消","cancel")
    const apply=d.addAction("确认选择","select","primary")
    const validate=()=>{
      apply.disabled=apply.hidden=!offer&&!review.differsFrom(baseline)
      apply.textContent="确认选择 · "+review.size
    }
    d.content.append(review.view(validate,this.operator.value(),d,p?.name??""))
    validate()
    const choice=await d.open()
    if(review.kept.size){
      for(const waiting of [baseline,...this.selections.values()])waiting.renew(review.kept)
      this.paintSelection();this.idle()
    }
    if(choice==="study"&&review.task){
      if(!this.available(this.operator)){await this.settings("operator");return}
      await this.beginStudy(review.task);return
    }
    if(choice!=="select")return
    const key=this.selected||this.draft.id
    this.review=review;review.remember(key)
    if(offer&&!review.dirty)this.message("LabTwin","没有改动。没有勾选的章节以后不再自动列出。")
    if(this.template==="memory"&&this.memoryRequest?.text===this.reply.value){
      this.template="";this.memoryRequest=undefined;this.reply.value=""
    }
    if(review.dirty)this.selections.set(key,review)
    else this.selections.delete(key)
    this.paintSelection()
    this.idle()
  }
  private async beginStudy(study:NonNullable<Review["task"]>,request=""){
    await this.work(async()=>{
      const job=await api<Snapshot>("agentStart",{...this.operator.value(),...study,library:true,task:"distill"})
      this.studyAttempt={task:study,request}
      this.message("你",request||("蒸馏个人研究经验"+(study.conversationIds?.length?" · 已选 "+study.conversationIds.length+" 条对话":"")+(study.instructions?"\n"+study.instructions:"")))
      this.beforeStudy=request?"":this.reply.value;this.reply.value="";this.reply.rows=2;this.lastEvent=0
      this.apply(job)
    })
    this.poll()
  }
  private async applySelection(pending=this.review,quick=false){
    const p=this.current(),again=!!p&&!quick&&!pending?.dirty&&this.unstarted.has(p.id)
    if(!p?.appReady||!pending?.dirty&&!again||this.busy||this.active||this.preparingMemory)return
    // Docker may take seconds to answer. Another click in that time must not open the same question twice.
    this.preparingMemory=true;this.enabled()
    const state=await api<Result>("status",{id:p.id}).catch(()=>undefined)
    this.preparingMemory=false;this.enabled()
    if(this.current()!==p||this.busy||this.active)return
    const restart=again||p.runtimeCurrent&&!!(state?.running||state?.workRunning||this.unstarted.has(p.id))
    if(quick){
      const answer=await pending!.question(p.name,restart)
      if(answer==="review"){await this.selectMemory(pending);return}
      if(answer!=="yes")return
    }else if(restart&&!await ask("应用更新 · "+p.name,(again?"所选知识已经保存。现在重启当前机器人":"保存所选知识并重启当前机器人")+"，进行中的问答可能中断。",again?"重启":"应用并重启"))return
    await this.work(async()=>{
      const id=p.id
      let done="已重启，更新已生效。"
      if(!again){
        const selection=pending!.copy()
        await selection.includeApprovedCopies(id)
        await api("saveMaterials",{id,version:p.version,materials:selection.items})
        this.selections.delete(id)
        await api("knowledgePublished",{id}).catch(e=>this.message("LabTwin","已保存，导出 Markdown 失败。"+e.message))
        done="已保存 "+selection.counts+"。"+(restart?"已重启。":"下次启动时生效。")
      }
      try{
        if(restart){await api("start",{id});this.unstarted.delete(id)}
        this.message("LabTwin",done)
      }catch(e){
        this.unstarted.add(id)
        this.message("LabTwin","已保存，重启没有成功："+(e as Error).message+"\n点「应用更新」可以再试一次。")
      }
      await this.refresh()
    },(again?"正在重启":restart?"正在保存并重启":"正在保存到")+"「"+p.name+"」…")
  }
  private message(by:string,text:string,follow=true){
    if(!text.trim())return
    this.history.querySelector(".welcome")?.remove()
    this.history.append(wrap("vbox",note(by),words(text)))
    if(follow)this.thread.scrollTop=this.thread.scrollHeight
  }
  private async work(fn:()=>Promise<void>,progress=""){
    if(this.busy)return
    this.busy=this.host.inert=true;this.progress=progress;clearNotice()
    if(progress)say(progress,"task")
    try{await fn()}finally{this.free()}
  }
  private free(){
    if(this.progress)clearNotice()
    this.busy=this.host.inert=false;this.progress=undefined;this.enabled()
  }
  private async submitText(){
    const text=this.reply.value.trim()
    if(!text||this.busy)return
    const pending=this.snap?.pending
    if(this.active&&pending?.type==="question"){await this.send(pending,{answer:text});return}
    if(this.active){
      await this.work(async()=>{
        await api("agentSteer",{run:this.snap!.run,text})
        this.message("你",text);this.reply.value="";if(this.snap?.task!=="distill")this.turns.push("你："+text)
      });return
    }
    if(this.template==="memory"&&this.memoryRequest){await this.sendMemory(text);return}
    await this.start(false)
  }
  private async start(quick:boolean){
    if(this.active||this.busy)return
    if(!quick&&!this.available(this.operator)){await this.settings("operator");return}
    if(quick&&this.reviewing)await this.reviewing
    if(quick&&!this.available(this.robot)){await this.settings("robot");return}
    const request=quick?"":this.reply.value.trim()
    const history=this.turns.slice(-8).join("\n").slice(-Math.min(2400,4000-request.length))
    const instructions=history&&request?"历史对话（仅供参考）\n"+history+"\n本轮要求\n"+request:request
    const current=this.current()
    const planning=!current&&!quick
    const draft=!current&&quick?this.draft:undefined
    const pending=quick?this.selections.get(this.selected||this.draft.id):undefined
    // Nothing of a draft runs yet, so it simply gets the files of this version.
    const replaceRuntime=quick&&current?.runtimeCurrent===false
    const args={...this.operator.value(),robot:this.robot.value(),operator:!quick,chat:!quick,replaceRuntime,
      task:planning?"plan":"deploy",prepare:quick||!!current,new:quick&&!current,resume:this.resume,
      ...(current?{id:current.id}:this.draft),instructions,
      ...(pending?{materials:pending.items,attachmentIds:pending.attachments,selectionVersion:current?.version}:{}),
      pendingSelection:!quick&&!!this.review?.dirty}
    await this.work(async()=>{
      const j=await api<Snapshot>("agentStart",args)
      if(request){this.turns.push("你："+request);this.reply.value=""}
      if(draft)this.reply.value=""
      this.message("你",request||(draft?"部署飞书机器人 · 已选 "+(pending?.size??0)+" 项":this.deploy.textContent||"部署"))
      this.apply(j)
    })
    this.poll()
  }
  private poll(){
    if(!this.active){if(this.snap?.task==="distill")void this.look();return}
    window.setTimeout(async()=>{
      const j=this.snap!
      try{
        const next=await api<Snapshot|null>("agentPoll",{run:j.run,rev:j.rev,...this.cursor})
        if(next&&this.snap?.run===j.run)this.apply(next)
      }catch(e){fail(e)}
      this.poll()
    },330)
  }
  private renderDetails(j:Snapshot,followBefore?:boolean){
    const d=this.logPanel
    if(!d)return
    const scroll=d.content
    const position=scroll.scrollTop
    const follow=followBefore??(scroll.scrollHeight-scroll.scrollTop-scroll.clientHeight<55)
    const names:Record<string,string>={assistant:agentName(j.kind),answer:"你",question:"访谈",message:"助手",step:"进度",action:"工具",ok:"结果",wait:"等待",error:j.task==="distill"?"操作提示":"未完成",finish:"本轮结束",native:"本机工具",plan:"计划",cli:"客户端",connected:"连接",delivery:"交接"}
    const items:HTMLElement[]=[]
    if(j.mode)items.push(note(j.mode))
    if(j.task==="distill"){
      items.push(...studyLog(j.events,names,scroll))
      if(j.active&&j.activity)items.push(note(j.activity))
      if(this.detailText.textContent)items.push(this.detailText)
    }else for(const x of j.events){
      if(!x.text.trim())continue
      const clock=new Date(x.time).toLocaleTimeString('zh-CN',{hour12:false})
      items.push(wrap("vbox",note(clock+" · "+(names[x.kind]??"记录")),words(x.text)))
    }
    if(j.draft)items.push(wrap("vbox",note(agentName(j.kind)+" · 正在回复"),words(j.draft)))
    if(j.report&&j.report!==j.lastText)items.push(words(j.report))
    scroll.replaceChildren(...items)
    if(follow)requestAnimationFrame(()=>{scroll.scrollTop=scroll.scrollHeight})
    else scroll.scrollTop=position
  }
  private details(){
    const j=this.snap!
    const d=new Dialog(j.task==="distill"?"专家蒸馏 · 详细记录":"本次记录")
    this.logPanel=d
    d.content.classList.add("detail-dialog")
    this.renderDetails(j)
    d.addAction("关闭","ok","primary")
    void d.open().then(()=>{if(this.logPanel===d)this.logPanel=undefined})
  }
  private async stop(){
    if(this.snap?.task==="distill"&&this.active){
      this.apply(await api<Snapshot>("agentCancel",{run:this.snap.run}));return true
    }
    if(!this.active||!await ask("停止任务","已完成的操作会保留。","停止任务",true))return false
    if(this.active)this.apply(await api<Snapshot>("agentCancel",{run:this.snap!.run}))
    return true
  }
  private closing=false
  /** The window's X. Open dialogs close first. What keeps the window open is always said where it can be seen. */
  async close(){
    if(this.closing)return false // its question is already on the screen
    this.closing=true
    try{return await this.leave()}finally{this.closing=false}
  }
  private async leave(){
    const wait=(doing:string)=>(doing||"正在处理…")+"完成后才能关闭窗口。",shown=!!document.querySelector("dialog[open]")
    if(!await Dialog.leaveAll(wait))return false
    // What follows a dialog, such as reading the list again, ends by itself. The window closes right after it.
    for(let n=0;shown&&this.busy;n++){
      if(n===20)say(wait(this.progress||="正在处理…"),"task")
      await new Promise(done=>window.setTimeout(done,50))
    }
    if(this.busy){say(wait(this.progress||="正在处理…"),"task");return false}
    if(this.active){
      if(!await this.stop())return false
      for(let n=0;this.active&&n<100;n++)await new Promise(done=>window.setTimeout(done,50))
      if(this.active){say(wait("正在停止任务…"),"task");return false}
    }
    if((this.reply.value.trim()||this.selections.size)&&!await ask("关闭窗口",this.selections.size?"未应用的勾选会随窗口关闭而丢失，蒸馏草稿仍保留。":"这条消息还没发送。","关闭"))return false
    return true
  }
  private async send(q:Question,fields:object){
    if(this.snap?.pending?.nonce!==q.nonce||this.busy)return
    await this.work(async()=>{
      const {run,id}=this.snap!
      await api("agentReply",{run,nonce:q.nonce,...fields})
      if(q.type==="delivery")recordPrivateReceipt(id,"approved" in fields&&fields.approved===true)
      if("answer" in fields&&typeof fields.answer==="string"){
        this.message(agentName(this.snap!.kind),q.question)
        this.message("你",fields.answer);if(this.snap?.task!=="distill")this.turns.push("你："+fields.answer);this.reply.value=""
      }
      if(this.snap?.pending?.nonce===q.nonce){
        this.content.replaceChildren(note("正在继续…"))
        this.reply.disabled=true;this.footer.replaceChildren(space(),this.stopButton)
      }
    })
  }
  private screen(title:string){
    this.reply.disabled=true;this.reply.hidden=true
    this.content.replaceChildren(el("h1","question",title))
  }
  private pending(q:Question,j:Snapshot){
    const grant=(v:boolean)=>this.send(q,{approved:v})
    const title=q.type==="delivery"?"试试你的机器人":q.type==="access"?"确认谁可以提问":q.type==="qr"?"请用飞书扫码":q.question
    this.screen(title)
    const deny=action("拒绝",()=>grant(false))
    const foot=(...buttons:HTMLElement[])=>this.footer.replaceChildren(...(j.task==="distill"?[this.logs]:[]),this.stopButton,space(),...buttons)
    if(q.interview)this.content.prepend(note("本轮访谈 "+q.number+" / "+q.limit+" · 可以跳过"))
    if(q.type==="audience"&&q.access){
      const editor=deploymentAudience(q.access,j.id,j.run,q.nonce,selection=>this.send(q,{approved:true,...selection}))
      this.content.append(editor.root)
      foot(editor.save)
      void editor.refresh()
      return
    }
    if(q.type==="binding"){
      const remember=()=>{
        this.screen("复用已有应用")
        const id=input("","cli_ 开头的应用标识",124)
        const secret=input("","仅用于本次绑定",512)
        id.autocomplete="off";secret.type="password";secret.autocomplete="new-password"
        const save=action("绑定应用",async()=>{
          const key=secret.value.trim()
          secret.value="";validate()
          await this.send(q,{mode:"manual",appId:id.value.trim(),secret:key})
        },"primary")
        const validate=()=>save.disabled=!/^cli_[a-z0-9_-]+$/i.test(id.value.trim())||!secret.value.trim()
        validate();id.oninput=secret.oninput=validate
        this.content.append(labelled("App ID",id),labelled("App Secret",secret),row(link("打开飞书开发者后台","feishu"),action("复制飞书权限清单",()=>this.copyScopes(),"quiet")))
        foot(action("上一步",()=>this.pending(q,j)),save)
        id.focus()
      }
      const permissions=disclosure("权限说明",note("扫码时会一起开通所需的飞书权限，包括群消息、通讯录和云文档管理。"),
        row(action("复制飞书权限清单",()=>this.copyScopes(),"quiet")))
      this.content.replaceChildren(joinPanel(q.organization,permissions))
      this.footer.replaceChildren(action("稍后绑定",()=>this.send(q,{mode:"later"}),"quiet"),space(),
        row(action("复用已有应用",remember),action(q.organization?"我已加入，继续":"扫码新建",()=>this.send(q,{mode:"qr"}),"primary")))
    }else if(q.type==="bindingQr"){
      this.content.replaceChildren(applicationPanel(q.url??"",q.organizationName))
      foot()
    }else if(q.type==="native"){
      this.content.append(note("这是本机助手发出的授权请求。请核对操作范围后决定。"),words(q.preview??"","review native-preview"))
      foot(deny,action("仅允许本次",()=>grant(true),"primary"))
    }else if(q.type==="delivery"){
      this.content.append(privateTest(q.feishuName))
      this.footer.replaceChildren(space(),action("尚未验证",()=>grant(false)),action("已核对回复",()=>grant(true),"primary"))
    }else if(q.type==="question"){
      this.reply.hidden=false;this.reply.disabled=false;this.reply.placeholder="直接回答，或从上面选择…"
      // What is just being typed was not meant as the answer. It comes back once the question is gone.
      const typing=!!this.reply.value.trim()
      if(typing){this.aside=this.reply.value;this.reply.value=""}
      const choices=(q.options??[]).map((answer,i)=>({answer,detail:q.details?.[i]??""}))
      if(q.interview)choices.push({answer:"跳过本题",detail:"照原件写，注明未确认"})
      const choose=({answer}:{answer:string})=>action(answer,()=>this.send(q,{answer}))
      this.content.append(q.details?.some(Boolean)?wrap("answers choices",...choices.flatMap(c=>[choose(c),note(c.detail)])):wrap("answers controls",...choices.map(choose)))
      foot(this.submit);this.enabled();if(typing)this.reply.blur();else this.reply.focus()
    }else if(q.type==="access"){
      const users=area((q.users??[]).join("\n"),"成员名单","每行一个本应用的 Open ID，例如 ou_…",65000)
      users.rows=4
      this.content.append(note("先设置基础成员。部署后可从「管理」添加成员和群。知识共享，个人工作文件按会话隔离。"),users,
        row(textButton("如何取得 Open ID",()=>show("取得本应用的 Open ID","在飞书 API 调试台选定这个应用，找到支持 user_id_type 的接口。选择 open_id，点“复制 open_id”，从组织内选人。其他应用的 ID 不能直接复用。"))))
      const ids=()=>[...new Set(users.value.split(/[\s，,]+/).filter(Boolean))]
      const save=action("确认名单",async()=>{
        const approved=ids()
        const removed=q.users?.filter(u=>!approved.includes(u)).length??0
        if(removed&&!await ask("确认缩减名单","将移除 "+removed+" 人，请再次核对。","确认移除",true))return
        await this.send(q,{approved:true,users:approved})
      },"primary")
      const hint=note("需要至少一位成员，标识须以 ou_ 开头。")
      this.content.append(hint)
      const validate=()=>{const all=ids();save.disabled=!all.length||all.some(id=>!/^ou_[a-zA-Z0-9_-]{1,125}$/.test(id));hint.hidden=!save.disabled}
      users.oninput=validate;validate();foot(deny,save)
    }else{
      if(q.action&&types[q.action])this.content.append(note(types[q.action]!))
      const yes=action(q.type==="qr"?"已完成扫码":q.type==="approval"?"同意":"允许本次操作",()=>grant(true),"primary")
      foot(deny,yes)
      if(q.type==="qr"){
        try{
          const url=new URL(q.url??"")
          if(url.protocol!=="https:"||!["open.feishu.cn","accounts.feishu.cn"].includes(url.host)||url.username||url.password)throw Error()
          const image=el("img","qr-code")
          const matrix=qr(0,"M");matrix.addData(q.url!);matrix.make()
          image.src=matrix.createDataURL(5,20);image.alt="本次飞书扫码授权"
          this.content.append(note(q.question),image,note("来源 "+url.host+"，请在手机核对机构和权限。"))
        }catch{yes.disabled=true;this.content.append(info("二维码无效。请拒绝本次请求，改用官方终端。",true))}
      }
      if(q.action==="publish")this.content.append(words(q.notes??"","review"),disclosure("和上一版比较",diff(q.old??"",q.notes??"")))
      if(q.action==="skill")this.content.append(words(q.title??"","metric"),words(q.body??"","review"))
    }
  }

  private apply(j:Snapshot){
    const before=this.snap
    if(before?.run===j.run&&(before.rev>j.rev||!before.active))return
    const nearEnd=this.thread.scrollHeight-this.thread.scrollTop-this.thread.clientHeight<70
    const log=this.logPanel?.content
    const follow=log?log.scrollHeight-log.scrollTop-log.clientHeight<55:false
    if(before?.run!==j.run){
      this.cursor={epoch:-1,offset:0};this.received=0
      this.manuscript.replaceChildren();this.detailText.replaceChildren();this.manuscript.hidden=true
    }
    this.snap=j
    this.preview(j.preview)
    // Keep the same text nodes and the reader's selection during a long answer.
    if(log&&this.detailText.parentElement===log&&before?.events.at(-1)?.seq===j.events.at(-1)?.seq&&
       j.active&&j.preview&&j.preview.epoch===before?.preview?.epoch&&j.activity===before.activity){
      if(follow)log.scrollTop=log.scrollHeight
    }else this.renderDetails(j,follow)
    const studying=j.task==="distill"
    this.stopButton.textContent=studying?"暂停并保存":"停止任务"
    const active=j.active
    this.bar.inert=active;this.templates.root.hidden=active
    const assistant=agentName(j.kind)
    const recent=j.events.filter(e=>["assistant","message"].includes(e.kind)&&e.text.trim())
    const latest=j.draft||recent.at(-1)?.text||""
    if(active&&j.pending&&j.pending.nonce===before?.pending?.nonce&&j.run===before.run)return
    this.live.replaceChildren();this.content.replaceChildren()
    if(!j.pending&&this.aside&&!this.reply.value){this.reply.value=this.aside;this.aside=""}
    if(studying){
      if(before?.run!==j.run)this.lastEvent=0
      for(const [index,ev] of j.events.entries()){
        const seq=ev.seq??index+1
        if(seq<=this.lastEvent)continue
        this.lastEvent=seq
        if(ev.kind==="assistant"||ev.kind==="message")this.message(assistant,ev.text,nearEnd)
      }
      if(!active){
        this.manuscript.hidden=true
        this.message("LabTwin",j.notice||"本轮蒸馏已结束。")
        if(j.report&&j.report!==j.notice&&j.report!==j.lastText)this.message(assistant,j.report)
        if(j.chatIssues?.length){
          const issues=disclosure("未纳入的对话 · "+j.chatIssues.length,words(j.chatIssues.join("\n")))
          if(j.chatIssues.length===1)issues.open=true
          this.content.append(issues)
        }
        if(!this.reply.value.trim())this.reply.value=this.beforeStudy
        this.beforeStudy=""
        const retry=j.retryStudy?this.studyAttempt:undefined
        if(retry){
          this.content.append(row(action("改选资料",()=>this.selectMemory()),space(),
            action("重试本轮",()=>this.beginStudy(retry.task,retry.request),"primary")))
        }else this.content.append(row(action(j.status==="completed"?"查看并选择成果":"继续整理",()=>this.selectMemory()),
          ...(j.status==="completed"?[action("打开成果",()=>api("knowledgeFolder",{library:true}))]:[])))
        this.idle()
        this.content.scrollIntoView({block:"nearest"})
        return
      }
      if(j.readingChats){
        this.live.append(words(j.notice))
        this.reply.hidden=this.reply.disabled=true
        this.stopButton.textContent="停止读取"
        this.footer.replaceChildren(this.logs,space(),this.stopButton)
        if(nearEnd)this.thread.scrollTop=this.thread.scrollHeight
        return
      }
      if(j.chatIssues?.length)this.live.append(note("已跳过 "+j.chatIssues.length+" 条无法读取的对话，其余资料继续整理。"))
      if(j.draft)this.live.append(note(assistant),words(j.draft))
      if(j.modeWarning)this.live.append(note(j.modeWarning))
      if(j.study){
        const s=j.study
        const n=this.received
        const count=j.studyWork??s.total
        const scope=j.studyIncremental?"增量蒸馏 · "+count+" 份变化资料":"本轮 "+count+" 份"
        const saved=j.studyIncremental?" · 已新增 "+Math.max(0,s.chapters-(j.studyBase??0))+" 章":" · 已保存 "+s.chapters+" 章"
        this.live.append(note(scope+saved+(n?" · 已接收 "+n.toLocaleString("zh-CN")+" 字符":"")+(s.questions?" · 访谈 "+s.questions+"/10":"")))
      }
    }
    if(!active){
      const outcome=j.status==="cancelled"?"任务已停止":j.notice||j.lastText||"任务已结束"
      const answer=[...new Set([latest,j.report,outcome].filter(Boolean))].join("\n")
      this.message(j.quick?"LabTwin":assistant,answer)
      if(!j.quick)this.turns.push(assistant+"："+answer.slice(-1600))
      if(j.warning)this.content.append(info(j.warning,true))
      if(j.task==="plan"){
        if(j.profileDraft)this.draft={...this.draft,...j.profileDraft}
        if(this.draft.name)this.content.append(note("部署草稿　"+this.draft.name))
        this.idle();return
      }
      if(j.materialsApplied||j.created)this.selections.delete(j.creating?this.draft.id:j.id)
      this.last=j
      if(j.id&&(!j.creating||j.created)){
        // The robot is there. What was chosen for it is its own now, and the key is the PC's.
        if(j.creating){this.storeDraft();this.robot.unborn=undefined}
        this.selected=j.id
      }else if(j.creating){this.selected="";this.last=undefined}
      this.idle()
      void this.work(async()=>{await this.refresh()}).catch(fail)
      return
    }
    if(j.scopeCheck){
      const c=j.scopeCheck
      const recheck=(open:boolean)=>api("agentScopes",{run:j.run,open})
      this.reply.hidden=this.reply.disabled=true
      const meter=el("progress","job-progress")
      meter.max=c.total
      if(c.granted!==undefined)meter.value=c.granted
      const title=c.granted===undefined?"正在核实飞书权限":"飞书权限已生效 "+c.granted+" / "+c.total
      const about:HTMLElement[]=[meter,words(c.message)]
      if(c.missing&&c.pending){
        const groups:HTMLElement[]=[]
        if(c.missing.length)groups.push(note("待开通 "+c.missing.length),words(c.missing.join("\n")))
        if(c.pending.length)groups.push(note("待审核 "+c.pending.length),words(c.pending.join("\n")))
        about.push(disclosure("查看权限明细",...groups,row(action("复制整批清单",()=>this.copyScopes()))))
      }
      this.content.append(...c.url?[permissionPanel(c.url,title,...about)]:[el("h1","question",title),...about])
      this.footer.replaceChildren(this.stopButton,space(),...(c.state==="retry"?[]:[
        action(c.url?"在电脑上打开":"查看飞书发布",()=>recheck(true))]),action("立即复查",()=>recheck(false),"primary"))
      this.content.scrollIntoView({block:"nearest"})
      return
    }
    if(latest&&!studying)this.live.append(note(assistant),words(latest))
    const progress=j.events.filter(x=>x.kind==="step").at(-1)?.text
    if(progress&&!studying&&!j.quick&&progress!==latest&&(j.pending||progress!==j.steps.find(s=>s.state==="running")?.detail))this.live.append(note(progress))
    if(j.pending){
      this.pending(j.pending,j)
      this.content.scrollIntoView({block:"nearest"})
    }else{
      const step=j.steps.find(s=>s.state==="running")
      const text=studying?(this.manuscript.hidden?j.notice||step?.detail:""):step?.detail||j.notice||step?.title
      if(studying&&step)this.live.append(el("strong","","第 "+(j.steps.indexOf(step)+1)+" 阶段 · "+step.title))
      if(text&&text!==latest)this.live.append(note(text))
      if(j.steps.length){
        const meter=el("progress","job-progress");meter.max=100
        meter.value=j.percent??100*j.steps.filter(s=>s.state==="done"||s.state==="skipped").length/j.steps.length
        this.live.append(meter)
      }
      this.reply.hidden=!!j.quick;this.reply.disabled=!!j.quick
      this.reply.placeholder=studying?"补充研究范围、纠正判断或说明重要文件…":"补充要求…"
      this.footer.replaceChildren(this.logs,space(),this.stopButton,...(j.quick?[]:[this.submit]))
      this.enabled()
      if(nearEnd||before?.pending)this.thread.scrollTop=this.thread.scrollHeight
    }
  }
}
