import type {HostState} from "./host.js"
import {installInfo} from "./host.js"
import {api,type Instance,type Result} from "./api.js"
import {Preferences,Review,type Saved} from "./personal.js"
import {manageLocal} from "./manage.js"
import {deploymentAudience,type Access} from "./audience.js"
import {action,area,ask,clearNotice,diff,el,fail,info,input,link,note,row,show,space,status,words,wrap} from "./view.js"
import {ComboBox,Dialog,Segmented,command,form,checkBox,row as setting,titleRow} from "./zlc/fluent/index.js"
import {privateTest,recordPrivateReceipt} from "./operations.js"
import qr from "qrcode-generator"

type Agent={kind:string;available:boolean;version:string;path:string;detail:string}
type Question={access?:Access;interview?:boolean;number?:number;limit?:number;files?:{id:string;name:string;size?:number}[];preview?:string;nonce:number;type:string;question:string;options?:string[];action?:string;notes?:string;old?:string;title?:string;body?:string;url?:string;users?:string[];feishuName?:string}
type ScopeCheck={total:number;granted?:number;state:string;message:string;missing?:string[];pending?:string[]}
type Snapshot={profileDraft?:Partial<Draft>;materialsApplied?:boolean;creating?:boolean;created?:boolean;study?:{review?:{checked:number;topics:number;unassigned:number};read:number;partial:number;excluded?:number;total:number;chapters:number;questions:number};scopeCheck?:ScopeCheck;quick?:boolean;draft?:string;mode?:string;environment?:HostState;lastText?:string;run:string;rev:number;kind:string;task:string;id:string;active:boolean;status:string;
 steps:{title:string;state:string;detail?:string}[];events:{seq?:number;time:number;text:string;kind:string}[];
 started:number;updated:number;notice:string;report:string;warning?:string;pending?:Question;percent?:number;currentAction?:string}


type Draft={id:string;studyId?:string;name:string;scope:string;domain:string;notes:string}
type Role="operator"|"robot"
const agentName=(kind:string)=>kind==="claude"?"Claude Code":"Codex"
const textButton=(s:string,fn:()=>unknown)=>action(s,fn)
const types:Record<string,string>={
  ...installInfo,
  publish:'将完整正文提供给本实例全部获准提问者。',skill:'保存为文字技能并启用。同名技能会被覆盖。',rollback:'恢复上一版身份、正文和技能。已发出的消息不会撤回。',backup:'个人资料、知识历史和停用技能会在本机实例目录的 backups 子目录保存。',feishu:'请在独立终端按 1 复用已有应用，或按 2 扫码新建。请先核对机构，避免重复创建。',setup:'在独立终端设置这台机器人的 Hermes 模型，凭据不会进入本次对话。',start:'自检后重建容器并连接飞书，可能中断在途问答。',stop:'目标服务将停止，未完成的问答可能中断。',upgrade:'替换公共模板并备份原模板。'}



function disclosure(title:string,...content:HTMLElement[]){
  const details=el('details','wizard-details')
  details.append(el('summary','',title),wrap("section-body",...content))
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
  custom=""
  prefs:Preferences
  constructor(readonly role:Role){this.prefs=new Preferences(role)}
  async load(id:string,agents:Agent[]){
    const saved=await this.prefs.load(this.role==="robot"?id:"")
    let stored=""
    try{stored=localStorage.getItem("labrelay."+this.role+".kind")??""}catch{}
    this.kind=saved?.kind??(agents.find(a=>a.available&&a.kind===stored)??agents.find(a=>a.available))?.kind??"codex"
    this.custom=saved?.custom??""
  }
  fork(){const copy=new Client(this.role);copy.kind=this.kind;copy.custom=this.custom;copy.prefs=this.prefs.copy();return copy}
  value():Saved{
    const settings={...this.prefs.get(this.kind)}
    if(this.role==="robot")settings.access=""
    return {kind:this.kind,custom:this.custom,settings}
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
  private reviewing?:Promise<void>
  private busy=false
  private generation=0
  private turns:string[]=[]
  private bar=wrap("controls chat-bar")
  private thread=wrap("conversation")
  private history=wrap("vbox")
  private live=wrap("agent-output vbox")
  private content=wrap("vbox")
  private reply=area("","对话","",3600)
  private footer=wrap("controls")
  private templates=new Segmented(v=>this.prefill(String(v)),"常用提示")
  private composer=wrap("vbox composer",this.templates.root,this.reply,this.footer)
  private prefill(key:string){
    if(this.active)return
    if(key==="memory"){
      this.templates.setCurrent(null)
      void this.selectMemory().catch(fail);return
    }
    const samples:Record<string,string>={
      deploy:"请部署飞书机器人。\n机器人名称：\n研究方向：\n自动准备运行环境，沿用我选定的模型与资料。",
      check:"请检查这个机器人的飞书连接、权限、公共镜像和模型。说明缺什么，并帮我处理。"
    }
    this.templates.setCurrent(key)
    this.reply.value=samples[key]!
    this.reply.rows=key==="deploy"?4:2
    this.reply.focus()
    if(key==="deploy"){const pos=this.reply.value.indexOf("名称：")+3;this.reply.setSelectionRange(pos,pos)}
    this.enabled()
  }
  private async copyScopes(){
    const {manifest}=await api<{manifest:string}>("feishuScopes")
    try{await navigator.clipboard.writeText(manifest);this.message("飞书","已复制应用权限清单。在飞书开发者后台批量导入并发布后，可向机器人发送「飞书自检」。")}
    catch{const d=new Dialog("飞书应用权限");const t=area(manifest,"权限清单","",30000);t.readOnly=true;t.rows=10;d.content.classList.add("settings-dialog");d.content.append(t);d.addAction("关闭","close");const result=d.open();t.select();await result}
  }
  private deploy=action("部署",()=>this.start(true))
  private submit=action("发送",()=>this.submitText(),"primary")
  private stopButton=action("停止任务",()=>this.stop(),"destructive")
  private memory=action("选择记忆与技能",()=>this.selectMemory())
  private updateSelection=action("应用更新",()=>this.applySelection(),"primary")
  private counter=note("")
  private logs=action("详情",()=>this.details())
  private logPanel?:Dialog
  private lastEvent=0
  private studyTarget=""
  private picker=new ComboBox(v=>void this.change(String(v??"")).catch(fail))
  constructor(private host:HTMLElement){
    this.templates.setChoices([["deploy","部署机器人"],["memory","更新记忆与技能"],["check","检查与维护"]])
    this.reply.rows=2
    this.reply.addEventListener("keydown",e=>{
      if(e.key==="Enter"&&!e.shiftKey&&!e.isComposing){e.preventDefault();this.submit.click()}
    })
    this.reply.oninput=()=>this.enabled()
    this.picker.root.setAttribute("aria-label","当前机器人")
    this.thread.setAttribute("role","log")
    this.live.setAttribute("aria-live","polite")
    this.thread.append(this.history,this.live,this.content)
    this.host.append(this.bar,this.thread,this.composer)
    this.content.append(note("正在连接本机助手…"))
    this.host.inert=true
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
  private available(c:Client){return !!c.custom||this.agents.some(a=>a.kind===c.kind&&a.available)}
  private get active(){return !!this.snap?.active}
  private get resume(){return !!this.selected&&this.last?.id===this.selected&&this.last.status!=="completed"&&this.last.task==="deploy"}
  private storeDraft(draft?:Draft){
    try{
      if(draft){
        localStorage.setItem("labtwin.draft",draft.id)
        localStorage.setItem("labtwin.study",draft.studyId??draft.id)
      }else if(localStorage.getItem("labtwin.draft")===this.draft.id){
        localStorage.removeItem("labtwin.draft")
        localStorage.removeItem("labtwin.study")
      }
    }catch{}
  }
  private async freshDraft(){
    let previous="",studyId=""
    try{
      previous=localStorage.getItem("labtwin.draft")??""
      studyId=localStorage.getItem("labtwin.study")??""
    }catch{}
    // Cached keys identify an unfinished notebook, never an available robot ID.
    if(this.bots.some(p=>p.id===previous)){studyId=previous;previous=""}
    const next=await api<Draft>("draft",{previous,studyId})
    this.draft=this.draft?.id===next.id?{...this.draft,studyId:next.studyId}:next
    this.storeDraft(this.draft)
  }
  private formDraft(){
    const title=this.reply.value.match(/^\s*机器人名称[：:][ \t]*([^\r\n]+)$/m)?.[1]?.trim()
    const domain=this.reply.value.match(/^\s*研究方向[：:][ \t]*([^\r\n]+)$/m)?.[1]?.trim()
    return {...this.draft,...(title?{name:title}:{}),...(domain?{domain,scope:domain}:{})}
  }
  private async change(id:string){
    if(this.busy||this.active)return
    if(this.reply.value.trim()&&!await ask("切换机器人","当前输入尚未发送。","放弃输入并切换")){this.picker.value=this.selected;return}
    this.busy=true;this.host.inert=true
    try{
      clearNotice()
      this.selected=id;this.reply.value="";this.turns=[];this.snap=undefined
      this.history.replaceChildren();this.live.replaceChildren();this.content.replaceChildren()
      if(!id)await this.freshDraft()
      await this.refresh()
    }finally{this.busy=false;this.host.inert=false;this.enabled()}
  }
  private async refresh(){
    const epoch=++this.generation
    this.bots=await api<Instance[]>("list")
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
      const message=this.resume?"上次部署未完成，可以直接续办。":p?.appReady?"可以直接告诉我想修改什么。" :"可以先选资料或讨论配置，点「部署」才会创建机器人。"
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
      review.size?"已生效 "+review.size+" 项":"本机 "+memory+" 条记忆 · "+skill+" 项技能"
  }
  private top(){
    const models=(role:Role)=>{
      const c=this[role],model=c.value().settings.model
      const b=action((role==="operator"?"配置助手":"机器人模型")+" · "+(model||agentName(c.kind)),()=>this.settings(role))
      b.setAttribute("aria-label",role==="operator"?"配置助手":"机器人模型")
      b.title=agentName(c.kind)+" · "+(model||"客户端默认")
      return b
    }
    const manage=action("管理",()=>this.manage(),"quiet","管理成员、本机机器人和镜像")
    manage.classList.add("manage-local")
    this.bar.replaceChildren(wrap("field-control target-picker",this.picker.root),manage,space(),models("operator"),models("robot"))
    this.reply.placeholder="告诉 "+agentName(this.operator.kind)+" 要做什么…"
  }
  private async manage(){
    if(this.active||this.busy)return
    this.busy=true
    try{
      await manageLocal(this.selected,async id=>{
        this.selections.delete(id)
        recordPrivateReceipt(id,false)
        if(this.last?.id===id)this.last=undefined
        try{
          if(localStorage.getItem("labtwin.draft")===id)localStorage.removeItem("labtwin.draft")
          if(localStorage.getItem("labtwin.study")===id)localStorage.removeItem("labtwin.study")
        }catch{}
        if(this.selected===id){
          this.selected="";this.snap=undefined;this.turns=[]
          this.reply.value="";this.beforeStudy=""
          this.history.replaceChildren();this.live.replaceChildren();this.content.replaceChildren()
          await this.freshDraft()
        }
        await this.refresh()
      })
    }finally{this.busy=false;this.enabled()}
  }
  private enabled(){
    this.submit.disabled=this.busy||!this.reply.value.trim()||this.reply.disabled
  }
  private idle(){
    this.bar.inert=false;this.templates.root.hidden=false
    this.templates.setCurrent(null)
    if(!this.reply.value)this.reply.rows=2
    this.deploy.title="绑定后将一次申请标配飞书应用权限，包括群消息、文档管理与成员信息。"
    const needsUpdate=this.current()?.runtimeCurrent===false
    this.deploy.textContent=needsUpdate?"应用新版":this.resume?"续办":this.current()?.appReady?"重新部署":"部署"
    this.reply.hidden=false;this.reply.disabled=false
    this.reply.placeholder="告诉 "+agentName(this.operator.kind)+" 要做什么…"
    const pendingUpdate=this.current()?.appReady&&this.review?.dirty
    this.footer.replaceChildren(this.memory,this.counter,space(),...(this.snap?[this.logs]:[]),
      ...(pendingUpdate?[this.updateSelection]:needsUpdate||!this.current()?.appReady||this.resume?[this.deploy]:[]),this.submit)
    this.enabled()
  }
  private async settings(role:Role){
    if(this.active||this.busy)return
    const c=this[role].fork()
    const isGui=role==="operator"
    const dlg=new Dialog(isGui?"配置助手":"机器人模型")
    dlg.content.classList.add("settings-dialog")
    const detail=wrap("vbox")
    const clients=new Segmented(v=>{if(c.kind!==v){c.kind=String(v);c.custom="";paint()}}, "客户端")
    clients.setChoices([["codex","Codex"],["claude","Claude Code"]])
    const line=form("narrow")
    line.append(setting("客户端",clients.root))
    dlg.content.append(note(isGui?"负责这个窗口里的对话和本机操作。":"负责飞书里的回答，由 Hermes 调用。"),line,detail)
    if(isGui)dlg.addAction("测试连接","test")
    dlg.addAction("取消","no")
    const save=dlg.addAction("保存","save","primary")
    const paint=()=>{
      clients.setCurrent(c.kind)
      const agent=this.agents.find(a=>a.kind===c.kind)
      const found=this.available(c)
      save.disabled=!found
      const state=row()
      detail.replaceChildren(c.prefs.controls(c.kind),state)
      if(!found){
        const path=input("","本机 CLI 可执行文件路径",1024)
        state.append(note(agent?.detail||"未找到本机客户端。"),path,action("使用此路径",async()=>{
          const custom=path.value.trim().replace(/^"|"$/g,"")
          await api("agentVerifyEntry",{kind:c.kind,path:custom});c.custom=custom;paint()
        }))
      }else if(c.kind==="claude"){
        const check=async(deadline=0)=>{
          const result=await api<{ready:boolean}>("claudeStatus",{custom:c.custom}).catch(()=>null)
          if(!state.isConnected)return
          if(result?.ready){state.replaceChildren(status("Claude Code 已就绪","running"));return}
          if(deadline>Date.now()){window.setTimeout(()=>void check(deadline),2500);return}
          state.replaceChildren(status("未确认 CLI 登录","warning"),action("登录 Claude Code",async()=>{
            await api("claudeLogin",{custom:c.custom})
            state.replaceChildren(note("等待官方登录…"));void check(Date.now()+180000)
          }))
        }
        void check()
      }
    }
    paint()
    if(!isGui)dlg.content.append(row(action("复制飞书权限清单",()=>this.copyScopes())))
    const decision=await dlg.open()
    if(decision!=="save"&&decision!=="test")return
    if(!this.available(c))throw Error("未找到该客户端。")
    if(!isGui&&this.selected)await api("saveAssistant",{id:this.selected,...c.value()})
    c.remember();this[role]=c;this.top()
    if(decision==="test")await this.start(false,true)
  }
  private async selectMemory(){
    if(this.active||this.busy)return
    if(!this.review){
      const epoch=this.generation
      await this.reviewing
      if(this.busy||this.active||epoch!==this.generation)return
      if(!this.review){await this.refresh();return}
    }
    const baseline=this.review,review=baseline.copy(),p=this.current()
    const d=new Dialog("选择记忆与技能")
    d.content.classList.add("import-dialog")
    d.addAction("取消","cancel")
    const apply=d.addAction("确认选择","select","primary")
    const validate=()=>{
      apply.disabled=apply.hidden=!review.differsFrom(baseline)
      apply.textContent="确认选择 · "+review.size
    }
    d.content.append(review.view(validate,this.operator.value(),d,this.selected||this.draft.id,this.selected||this.draft.studyId))
    validate()
    const choice=await d.open()
    if(choice==="study"&&review.task){
      if(!this.available(this.operator)){await this.settings("operator");return}
      const study=review.task
      await this.work(async()=>{
        this.studyTarget=p?.id??this.draft.id
        const job=await api<Snapshot>("agentStart",{...this.operator.value(),...study,id:this.studyTarget,studyId:p?.id??this.draft.studyId,task:"distill",new:!p})
        if(!p){
          const prior=this.draft.id
          this.draft.id=job.id;this.draft.studyId=job.id;this.storeDraft(this.draft)
          if(prior!==job.id&&this.selections.has(prior)){
            this.selections.set(job.id,this.selections.get(prior)!);this.selections.delete(prior)
          }
        }
        this.message("你",(study.scope==="all"?"蒸馏全部本机记忆和技能":(study.revision?"继续蒸馏":"开始蒸馏")+" · "+(study.query||"自选范围"))+(study.instructions?"\n"+study.instructions:""))
        this.beforeStudy=this.reply.value;this.reply.value="";this.reply.rows=2;this.lastEvent=0
        this.apply(job)
      })
      this.poll();return
    }
    if(choice!=="select")return
    const key=this.selected||this.draft.id
    this.review=review
    if(review.dirty)this.selections.set(key,review)
    else this.selections.delete(key)
    this.paintSelection()
    this.idle()
  }
  private async applySelection(){
    const p=this.current(),pending=this.review
    if(!p?.appReady||!pending?.dirty||this.busy||this.active)return
    const state=await api<Result>("status",{id:p.id}).catch(()=>undefined)
    const restart=p.runtimeCurrent&&!!(state?.running||state?.workRunning)
    if(restart&&!await ask("应用更新 · "+p.name,"保存所选知识并重启当前机器人，进行中的问答可能中断。","应用并重启"))return
    await this.work(async()=>{
      const id=p.id,selection=pending.copy()
      await selection.includeApprovedCopies(id)
      await api("saveMaterials",{id,version:p.version,materials:selection.items})
      this.selections.delete(id)
      try{
        await api("knowledgePublished",{id}).catch(e=>this.message("LabTwin","已保存，导出 Markdown 失败。"+String(e)))
        if(restart)await api("start",{id})
        this.message("LabTwin","已保存 "+selection.counts+"。"+(restart?"已重启。":"下次启动时生效。"))
      }finally{await this.refresh()}
    })
  }
  private message(by:string,text:string){
    if(!text.trim())return
    this.history.querySelector(".welcome")?.remove()
    this.history.append(wrap("vbox",note(by),words(text)))
    this.thread.scrollTop=this.thread.scrollHeight
  }
  private async work(fn:()=>Promise<void>){
    if(this.busy)return
    this.busy=this.host.inert=true;clearNotice()
    try{await fn()}finally{this.busy=this.host.inert=false;this.enabled()}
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
    if(/^(?:请|帮我|一键|请帮我|直接)*(?:蒸馏(?:全部|所有|全量)|(?:全部|所有|全量)蒸馏)(?:本机|本地|的|记忆|技能|和|与|及|、|[。！!\s])*$/i.test(text)){
      this.reply.value="";this.enabled()
      await this.selectMemory();return
    }
    await this.start(false)
  }
  private async deploymentDraft(){
    const draft=this.formDraft()
    if(draft.name&&draft.domain)return draft
    const d=new Dialog("部署新机器人")
    const name=input(draft.name,"机器人名称",80),domain=input(draft.domain,"研究方向",80)
    d.content.append(labelled("机器人名称",name),labelled("研究方向",domain),note("已选 "+(this.review?.size??0)+" 项，开始部署时生效。"))
    d.addAction("取消","no")
    const yes=d.addAction("开始部署","yes","primary")
    const validate=()=>yes.disabled=!name.value.trim()||!domain.value.trim()
    name.oninput=domain.oninput=validate;validate()
    if(await d.open()!=="yes")return
    this.draft={...draft,name:name.value.trim(),domain:domain.value.trim(),scope:domain.value.trim()}
    return this.draft
  }
  private async start(quick:boolean,test=false){
    if(this.active||this.busy)return
    if(!quick&&!this.available(this.operator)){await this.settings("operator");return}
    if(quick&&this.reviewing)await this.reviewing
    if(quick&&!this.available(this.robot)){await this.settings("robot");return}
    const request=quick||test?"":this.reply.value.trim()
    const history=this.turns.slice(-8).join("\n").slice(-Math.min(2400,4000-request.length))
    const instructions=history&&request?"历史对话（仅供参考）\n"+history+"\n本轮要求\n"+request:request
    const current=this.current()
    const planning=!current&&!quick&&!test
    const draft=!current&&quick?await this.deploymentDraft():undefined
    if(quick&&!current&&!draft)return
    const pending=quick?this.selections.get(this.selected||this.draft.id):undefined
    const replaceRuntime=quick&&current?.runtimeCurrent===false
    if(replaceRuntime&&!await ask("应用新版 · "+current!.name,"本机准备好镜像后会重启这个机器人，进行中的问答可能中断。保留已发布知识、个人配置及工作文件，重新核对飞书权限。","更新并启动"))return
    const args={...this.operator.value(),robot:this.robot.value(),operator:!quick,chat:!quick&&!test,replaceRuntime,
      task:test?"connect":planning?"plan":"deploy",prepare:quick||!!current,new:quick&&!current,resume:this.resume&&!test,
      ...(current?{id:current.id}:draft??this.formDraft()),instructions,
      ...(pending?{materials:pending.items,attachmentIds:pending.attachments,selectionVersion:current?.version}:{}),
      pendingSelection:!quick&&!!this.review?.dirty}
    await this.work(async()=>{
      const j=await api<Snapshot>("agentStart",args)
      if(planning)this.draft=this.formDraft()
      if(request){this.turns.push("你："+request);this.reply.value=""}
      if(draft){this.draft=draft;this.reply.value=""}
      this.message("你",request||(test?"测试配置助手连接":draft?"部署 "+draft.name+" · "+draft.domain+" · 已选 "+(pending?.size??0)+" 项":this.deploy.textContent||"部署"))
      this.apply(j)
    })
    this.poll()
  }
  private poll(){
    if(!this.active)return
    window.setTimeout(async()=>{
      const j=this.snap!
      try{
        const next=await api<Snapshot|null>("agentPoll",{run:j.run,rev:j.rev})
        if(next&&this.snap?.run===j.run)this.apply(next)
      }catch(e){fail(e)}
      this.poll()
    },330)
  }
  private renderDetails(j:Snapshot){
    const d=this.logPanel
    if(!d)return
    const scroll=d.content
    const position=scroll.scrollTop
    const follow=scroll.scrollHeight-scroll.scrollTop-scroll.clientHeight<55
    const names:Record<string,string>={assistant:agentName(j.kind),answer:"你",question:"访谈",message:"助手",step:"进度",action:"工具",ok:"结果",wait:"等待",error:"未完成",finish:"本轮结束",native:"本机工具",plan:"计划",cli:"客户端",connected:"连接",delivery:"交接"}
    const items:HTMLElement[]=[]
    if(j.mode)items.push(note(j.mode))
    for(const x of j.events){
      if(!x.text.trim())continue
      const clock=new Date(x.time).toLocaleTimeString('zh-CN',{hour12:false})
      items.push(wrap("vbox",note(clock+" · "+(names[x.kind]??"记录")),words(x.text)))
    }
    if(j.draft)items.push(wrap("vbox",note(agentName(j.kind)+" · 正在回复"),words(j.draft)))
    if(j.report)items.push(words(j.report))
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
      this.apply(await api<Snapshot>("agentCancel",{run:this.snap.run}));return
    }
    if(!this.active||!await ask("停止任务","已完成的操作会保留。","停止任务",true))return
    if(this.active)this.apply(await api<Snapshot>("agentCancel",{run:this.snap!.run}))
  }
  async close(){
    if(this.busy)return false
    if(this.active){await this.stop();return false}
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
    const title=q.type==="delivery"?"验证飞书私聊":q.type==="access"?"确认谁可以提问":q.type==="qr"?"请用飞书扫码":q.question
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
    if(q.type==="studyFiles"){
      const chosen=new Set<string>(),paths=new Set<string>()
      const files=wrap("vbox")
      const extra=note("")
      const allow=action("仅允许学习",()=>this.send(q,{selected:[...chosen],paths:[...paths]}),"primary")
      const validate=()=>{allow.disabled=!chosen.size&&!paths.size}
      validate()
      for(const f of q.files??[]){
        if(f.id){
          files.append(checkBox(f.name+(f.size?" · "+Math.ceil(f.size/1024)+" KB":""),checked=>{
            if(checked)chosen.add(f.id);else chosen.delete(f.id)
            validate()
          }))
        }else files.append(note(f.name+" · 笔记提到，尚未定位"))
      }
      this.content.append(files,row(action("选择其他原件",async()=>{
        const list=await api<string[]>("studyPick",{folder:false})
        for(const v of list)paths.add(v)
        validate()
        extra.textContent=[...paths].map(x=>x.split(/[\\/]/).at(-1)).join("、")
      }),extra),note("允许学习的文件会先在本机提取文字，再交给本次助手。原文件不会自动发布。"))
      foot(action("不补文件，继续蒸馏",()=>this.send(q,{selected:[],paths:[]})),allow)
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
        this.content.append(labelled("App ID",id),labelled("App Secret",secret),link("打开飞书开发者后台","feishu"))
        foot(action("上一步",()=>this.pending(q,j)),save)
        id.focus()
      }
      this.content.append(note("绑定后自动批量申请飞书权限，包括群消息、通讯录和文档管理。已有应用请直接复用。"),row(action("复制飞书权限清单",()=>this.copyScopes())),
        row(action("复用已有应用",remember)),note("首次创建请确认手机上已切换到实验室所在的飞书机构。"))
      foot(action("稍后绑定",()=>this.send(q,{mode:"later"})),action("扫码新建",()=>this.send(q,{mode:"qr"}),"primary"))
    }else if(q.type==="bindingQr"){
      try{
        const url=new URL(q.url??"")
        if(url.protocol!=="https:"||!["open.feishu.cn","accounts.feishu.cn"].includes(url.host)||url.username||url.password)throw Error()
        const matrix=qr(0,"M");matrix.addData(q.url!);matrix.make()
        const img=el("img","qr-code")
        img.src=matrix.createDataURL(6,18);img.alt="飞书新应用授权二维码"
        this.content.append(img,note("扫码后请在手机上核对机构和权限。收到飞书授权结果后自动继续，无需重复扫码。"))
      }catch{this.content.append(info("无法显示飞书二维码，请停止后核对应用状态。",true))}
      foot()
    }else if(q.type==="native"){
      this.content.append(note("这是本机助手发出的授权请求。请核对操作范围后决定。"),words(q.preview??"","review native-preview"))
      foot(deny,action("仅允许本次",()=>grant(true),"primary"))
    }else if(q.type==="delivery"){
      this.content.append(privateTest(q.feishuName),row(action("复制飞书权限清单",()=>this.copyScopes())))
      foot(action("尚未验证",()=>grant(false)),action("已核对回复",()=>grant(true),"primary"))
    }else if(q.type==="question"){
      this.reply.hidden=false;this.reply.disabled=false;this.reply.placeholder="直接回答，或从上面选择…"
      this.content.append(row(...(q.options??[]).filter(a=>!q.interview||a!=="跳过本题").map(answer=>action(answer,()=>{
        if(q.interview&&answer==="我来补充"){this.reply.focus();return}
        return this.send(q,{answer})
      })),...(q.interview?[action("跳过本题",()=>this.send(q,{answer:"跳过本题"}))]:[])))
      foot(this.submit);this.enabled();this.reply.focus()
    }else if(q.type==="access"){
      const users=area((q.users??[]).join("\n"),"成员名单","每行一个本应用的 Open ID，例如 ou_…",65000)
      users.rows=4
      this.content.append(note("先设置基础成员。部署后可从「管理」添加成员和群。知识共享，个人工作文件按会话隔离。"),users,
        textButton("如何取得 Open ID",()=>show("取得本应用的 Open ID","在飞书 API 调试台选定这个应用，找到支持 user_id_type 的接口。选择 open_id，点“复制 open_id”，从组织内选人。其他应用的 ID 不能直接复用。")))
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
    this.snap=j
    this.renderDetails(j)
    const studying=j.task==="distill"
    this.stopButton.textContent=studying?"暂停并保存":"停止任务"
    const active=j.active
    this.bar.inert=active;this.templates.root.hidden=active
    const assistant=agentName(j.kind)
    const recent=j.events.filter(e=>["assistant","message"].includes(e.kind)&&e.text.trim())
    const latest=j.draft||recent.at(-1)?.text||""
    if(active&&j.pending&&j.pending.nonce===before?.pending?.nonce&&j.run===before.run)return
    const nearEnd=this.thread.scrollHeight-this.thread.scrollTop-this.thread.clientHeight<70
    this.live.replaceChildren();this.content.replaceChildren()
    if(studying){
      if(before?.run!==j.run)this.lastEvent=0
      for(const [index,ev] of j.events.entries()){
        const seq=ev.seq??index+1
        if(seq<=this.lastEvent)continue
        this.lastEvent=seq
        if(ev.kind==="assistant"||ev.kind==="message")this.message(assistant,ev.text)
      }
      if(!active){
        this.message("LabTwin",j.status==="cancelled"?"已暂停，已保存的章节和访谈可以继续使用。":j.notice||"本轮蒸馏已结束。")
        if(j.report&&j.report!==j.notice)this.message(assistant,j.report)
        this.reply.value=this.beforeStudy;this.beforeStudy=""
        this.content.append(row(action(j.status==="completed"?"查看并选择成果":"继续整理",()=>this.selectMemory()),action("打开成果",()=>api("knowledgeFolder",{id:j.id}))))
        this.idle()
        this.content.scrollIntoView({block:"nearest"})
        return
      }
      if(j.draft)this.live.append(note(assistant),words(j.draft))
      if(j.study){
        const s=j.study
        if(s.review)this.live.append(note("已核对 "+s.review.checked+"/"+s.review.topics+" 个专题 · 还有 "+s.review.unassigned+" 份资料待归类"))
        else this.live.append(note("已读 "+s.read+"/"+s.total+" 份"+(s.partial?" · 部分阅读 "+s.partial+" 份":"")+(s.excluded?" · 已略过 "+s.excluded+" 份":"")+" · 已存 "+s.chapters+" 章"+(j.pending?"":" · 访谈 "+s.questions+"/10")))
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
        if(this.draft.name||this.draft.domain)this.content.append(note("部署草稿　"+(this.draft.name||"待命名")+" · "+(this.draft.domain||"待填写方向")))
        this.idle();return
      }
      if(j.materialsApplied||j.created)this.selections.delete(j.creating?this.draft.id:j.id)
      if(j.task!=="connect"){
        this.last=j
        if(j.id&&(!j.creating||j.created)){
          if(j.creating)this.storeDraft()
          this.selected=j.id
        }else if(j.creating){this.selected="";this.last=undefined}
      }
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
      this.content.append(el("h1","question",title),meter,words(c.message))
      if(c.missing&&c.pending){
        const groups:HTMLElement[]=[]
        if(c.missing.length)groups.push(note("待开通 "+c.missing.length),words(c.missing.join("\n")))
        if(c.pending.length)groups.push(note("待审核 "+c.pending.length),words(c.pending.join("\n")))
        this.content.append(disclosure("查看权限明细",...groups,row(action("复制整批清单",()=>this.copyScopes()))))
      }
      this.footer.replaceChildren(this.stopButton,space(),...(c.state==="retry"?[]:[
        action(c.state==="declare"?"打开整批申请":"查看飞书发布",()=>recheck(true))]),action("立即复查",()=>recheck(false),"primary"))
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
      const text=studying?j.notice||step?.detail:step?.detail||j.notice||step?.title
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
