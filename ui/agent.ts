import {installInfo,installLabels,type HostState} from "./host.js"
import qr from 'qrcode-generator'
import {checkBox,checked,setChecked,Dialog} from './zlc/fluent/index.js'
import {api,type Instance} from './api.js'
import {privateTest,recordPrivateReceipt} from './operations.js'
import {action,ask,area,clearNotice,diff,el,fail,field,info,input,line,link,list,loadMD,note,row,say,show,space,status,words,wrap} from './view.js'

type Agent={kind:string;available:boolean;version:string;path:string;detail:string}
type Question={preview?:string;nonce:number;type:string;question:string;options?:string[];action?:string;notes?:string;old?:string;title?:string;body?:string;url?:string;users?:string[];feishuName?:string}
type Snapshot={quick?:boolean;draft?:string;mode?:string;environment?:HostState;lastText?:string;run:string;rev:number;kind:string;task:string;id:string;active:boolean;status:string;
 steps:{title:string;state:string;detail?:string}[];events:{time:number;text:string;kind:string}[];
 started:number;updated:number;notice:string;report:string;warning?:string;pending?:Question;percent?:number;currentAction?:string}

type App={more:(button:HTMLButtonElement)=>void;dirty:(value:boolean)=>void;done:(id:string)=>Promise<void>;selected:(id:string)=>void}
type Page='target'|'task'|'provider'|'identity'|'material'|'confirm'
type Option={value:string;label:string;note?:string;detail?:string;unavailable?:boolean}
const titles:Record<string,string>={deploy:"部署机器人",knowledge:"更新知识与技能",health:"检查运行状态",repair:"诊断与修复",upgrade:"更新运行模板",migrate:"迁移与备份",connect:"助手联调"}
const goals:Record<string,string>={
  deploy:"沿用已选助手。名单成员可以在本机器人的独立 Linux 工作容器内执行命令，共用工作文件。",
  knowledge:"助手会阅读所选资料和当前正文。发布前，你可以检查每一处改动。",
  health:"只检查本机环境、容器状态和收发线索，不会更改配置。",
  repair:"助手会先定位问题，涉及停机或改动时再请你确认。",
  upgrade:"将运行模板更新到当前版本，保留个人知识和凭据。",
  migrate:"助手会指导你导出备份或在新电脑上接入已有机器人。",
  connect:"用当前账号发起一次简短问答，检验助手和窗口能否双向通信。不操作 Docker 或飞书。"
}
const agentName=(k:string)=>k==='codex'?'Codex':'Claude Code'
const formatTime=(ms:number)=>new Date(ms).toLocaleTimeString('zh-CN',{hour12:false})
const formId=()=> 'bot-'+crypto.getRandomValues(new Uint32Array(1))[0]!.toString(36).slice(0,6)

const types:Record<string,string>={
  ...installInfo,
  publish:'将完整正文提供给本实例全部获准提问者。',skill:'保存为文字技能并启用。同名技能会被覆盖。',rollback:'恢复上一版身份、正文和技能。已发出的消息不会撤回。',backup:'个人资料、知识历史和停用技能会在本机实例目录的 backups 子目录保存。',feishu:'请在独立终端按 1 复用已有应用，或按 2 扫码新建。请先核对机构，避免重复创建。',setup:'在独立终端设置这台机器人的 Hermes 模型，凭据不会进入本次对话。',start:'自检后重建容器并连接飞书，可能中断在途问答。',stop:'目标服务将停止，未完成的问答可能中断。',upgrade:'替换公共模板并备份原模板。'}


const who:Record<string,string>={native:"本机工具",answer:"你",delivery:"窗口",ok:"本机",error:"操作失败",action:"执行",cli:"连接",wait:"等待",step:"进度",finish:"结果",plan:"计划",connected:"连接"}
const textButton=(s:string,fn:()=>unknown)=>{const b=action(s,fn,"quiet");b.classList.add('text-action');return b}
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
function options(label:string,items:Option[],value:string,onChange:(v:string)=>void){
  const group=el('div','choices')
  group.setAttribute('role','radiogroup');group.setAttribute('aria-label',label)
  for(const opt of items){
    const b=el('button','choice')
    b.type="button";b.setAttribute("role","radio");b.setAttribute("aria-label",opt.label)
    const name=wrap("choice-main",el("span","choice-title",opt.label))
    if(opt.note)name.append(note(opt.note))
    const mark=el("span","radio-mark");mark.setAttribute('aria-hidden','true')
    b.append(mark,name)
    if(opt.detail)b.append(status(opt.detail,opt.unavailable?"idle":"running"))
    b.setAttribute('aria-checked',String(opt.value===value))
    b.onclick=()=>{
      for(const other of group.querySelectorAll('button'))other.setAttribute('aria-checked',String(other===b))
      onChange(opt.value)
    }
    b.onkeydown=e=>{
      const delta=["ArrowRight","ArrowDown"].includes(e.key)?1:["ArrowLeft","ArrowUp"].includes(e.key)?-1:0
      if(!delta)return
      e.preventDefault()
      const buttons=[...group.querySelectorAll('button')]
      const next=buttons[(buttons.indexOf(b)+delta+buttons.length)%buttons.length]!
      next.focus();next.click()
    }
    group.append(b)
  }
  return group
}

export class AgentPanel {
  private providers:Agent[]=[]
  private instances:Instance[]=[]
  private last?:Snapshot
  private snap?:Snapshot
  private kind="codex"
  private task="deploy"
  private selected=""
  private custom:Record<string,string>={}
  private step:Page="provider"
  private resuming=false
  private detailsLog?:HTMLElement
  private currentDetail?:Dialog
  private followup=area("","补充说明","例如，请帮我准备 Docker，保留已建档的实例。",2048)
  private feed=el("div","agent-output")
  private testing=false
  private oldTask="deploy"
  private returnStep:Page="provider"
  private pollTimer=0
  private sending=false
  private busy=false
  private detecting=false
  private gate?:()=>boolean
  private forward?:HTMLButtonElement
  private form=el('form','wizard-body')
  private content=el('div','step-content')
  private footer=el('footer','wizard-footer')
  private goal=area("","补充要求","例如，复用已有的飞书应用。",4096)
  private source=area("","本次材料","粘贴你选中的对话片段或笔记。")
  private initial=area("","初始知识","只填写已经审核过的内容。")
  private name=input("","例如，林同学的实验助手")
  private domain=input("","例如，光学测量")
  private scope=input("","留空时使用专业方向",300)
  private id=input(formId(),"小写字母开头，可含数字和连字符",32)
  private prep=checkBox("缺少环境时自动准备 WSL、当前账户 Docker 和镜像",()=>this.app.dirty(true))
  private extra=disclosure("其他设置",labelled("实例 ID",this.id),labelled("回答范围",this.scope),
    labelled("初始知识",this.initial),row(loadMD(this.initial,()=>this.app.dirty(true))))
  constructor(private host:HTMLElement,private app:App){
    setChecked(this.prep,true)
    this.feed.setAttribute('role','log')
    this.feed.setAttribute('aria-live','polite')
    this.followup.rows=2
    this.goal.rows=3;this.source.rows=6;this.initial.rows=3
    this.form.append(this.content)
    host.replaceChildren(this.form,this.footer)
    this.form.onsubmit=e=>e.preventDefault()
    this.form.oninput=()=>{if(!this.snap){this.app.dirty(true);this.validate()}}
    this.form.addEventListener("keydown",e=>{
      if(!this.snap&&e.key==="Enter"&&e.target instanceof HTMLInputElement&&!e.isComposing&&this.step!=="confirm"){
        e.preventDefault();this.forward?.click()
      }
    })
  }
  get active(){return this.busy||!!this.snap?.active}
  private get creating(){return !this.selected&&this.task==="deploy"}
  private current(){return this.instances.find(i=>i.id===this.selected)}
  async init(items:Instance[]){
    this.instances=items
    this.last=await api<Snapshot>("agentLast").catch(()=>undefined)
    this.selected=items.find(b=>this.last?.id===b.id)?.id??items[0]?.id??""
    this.step=this.selected?"target":"provider"
    this.detecting=true;this.draw()
    await this.detect(true)
  }
  private async detect(first=false){
    if(!first){this.detecting=true;this.draw()}
    try{
      this.providers=await api<Agent[]>("agentDiscover")
      if(first)this.kind=this.providers.find(p=>p.available&&p.kind===(this.current()?.selectedClient??this.last?.kind))?.kind??this.providers.find(p=>p.available)?.kind??"codex"
      else if(!this.providers.find(p=>p.kind===this.kind)?.available&&!this.custom[this.kind])this.kind=this.providers.find(p=>p.available)?.kind??this.kind
    }finally{this.detecting=false;if(this.step==="provider"&&!this.snap)this.draw()}
  }
  sync(items:Instance[]){this.instances=items}
  reset(id=""){
    if(this.active)return
    this.snap=undefined;this.resuming=false;this.testing=false;this.task="deploy"
    this.selected=id||this.instances[0]?.id||""
    this.id.value=formId()
    for(const f of [this.goal,this.initial,this.name,this.domain,this.scope,this.source])f.value=""
    this.extra.open=false;setChecked(this.prep,true);this.app.dirty(false)
    this.step=this.instances.length?"target":"provider";this.draw()
  }
  checkConnection(){
    if(this.active)return
    if(this.snap)this.reset(this.selected)
    if(!this.testing){this.oldTask=this.task;this.returnStep=this.step}
    this.testing=true;this.task="connect";this.step="provider";this.draw()
  }
  private exitTest(){
    this.snap=undefined;this.testing=false;this.task=this.oldTask;this.step=this.returnStep;this.draw()
  }
  private journey():Page[]{
    if(this.testing)return ["provider","confirm"]
    const path:Page[]=[]
    if(this.instances.length&&!this.resuming)path.push('target')
    if(this.selected&&!this.resuming)path.push("task")
    path.push('provider')
    if(this.creating)path.push('identity')
    if(this.task==="knowledge")path.push("material")
    path.push('confirm')
    return path
  }
  private get quick(){return this.task==="deploy"&&!this.goal.value.trim()}
  private validate(){
    if(!this.forward)return
    this.forward.disabled=this.busy||!this.gate?.()
    if(this.step==="confirm"&&!this.snap)this.forward.textContent=this.quick?"开始部署":"交给助手"
  }
  private back(){
    const journey=this.journey(),at=journey.indexOf(this.step)
    if(at>0){this.step=journey[at-1]!;this.draw()}
    else if(this.testing)this.exitTest()
    else this.reset(this.selected)
  }
  private async next(){
    if(this.busy||this.detecting&&this.step==="provider"||!this.gate?.())return
    if(this.step==='confirm'){await this.start();return}
    if(this.step==='target'){
      const previous=this.current()?.selectedClient
      if(previous&&this.providers.some(p=>p.available&&p.kind===previous))this.kind=previous
      this.app.selected(this.selected)
      if(!this.selected)this.task='deploy'

    }
    const journey=this.journey()
    this.step=journey[journey.indexOf(this.step)+1]!
    this.draw()
  }
  private resume(s:Snapshot){
    this.kind=this.instances.find(i=>i.id===s.id)?.selectedClient??s.kind;this.task=s.task;this.resuming=true;this.snap=undefined
    this.selected=this.instances.some(b=>b.id===s.id)?s.id:""
    this.id.value=s.id
    const known=this.selected&&s.task==="deploy"&&!this.detecting&&this.providers.some(p=>p.kind===this.kind&&p.available)
    this.step=known?"confirm":"provider";this.draw()
  }
  private async path(){
    const d=new Dialog(agentName(this.kind)+" 路径")
    const f=input(this.custom[this.kind]??"",this.kind==="codex"?"C:\\…\\codex.exe":"C:\\…\\claude.exe",1024)
    d.content.append(wrap("vbox cli-dialog",note("指定可信的本机程序。留空使用自动检测结果。"),f))
    d.addAction("取消","no");d.addAction("确定","yes","primary")
    const kind=this.kind
    const answer=d.open()
    f.focus()
    if(await answer!=="yes")return
    const path=f.value.trim().replace(/^"|"$/g,"")
    this.detecting=true;this.draw()
    try{
      if(path)await api("agentVerifyEntry",{kind,path})
      this.custom[kind]=path
    }catch(e){
      await show("无法使用这个助手",e instanceof Error?e.message:String(e))
    }finally{this.detecting=false;if(!this.snap)this.draw()}
  }
  private screen(stepName:string,title:string,description:string,...children:HTMLElement[]){
    const eyebrow=el('div','step-index',stepName)
    const heading=el('h1','step-title',title)
    const lead=el('p','lead',description)
    this.content.dataset.page=this.snap?"live":this.step
    this.content.replaceChildren(eyebrow,heading,...(description?[lead]:[]),...children)
    if(!this.snap?.active||this.snap.pending)this.form.scrollTop=0
  }
  private draw(){
    if(this.snap)return
    clearNotice()
    this.form.inert=false;this.footer.inert=false
    this.gate=()=>true
    const journey=this.journey(),index=journey.indexOf(this.step)
    const setupStart=journey.indexOf("provider")
    const stamp="第 "+(index-setupStart+1)+" 步，共 "+(journey.length-setupStart)+" 步"
    const current=this.last
    const canResume=this.step==="target"&&current?.task==="deploy"&&current.status!=="completed"&&current.id===this.selected
    const forward=canResume?action("续办",()=>this.resume(current!),"primary"):
      action(this.step==="confirm"?"交给助手":"下一步",()=>this.next(),"primary")
    this.forward=forward
    const more=textButton("更多",()=>this.app.more(more))
    more.setAttribute("aria-haspopup","menu")
    const footer:HTMLElement[]=[more,space()]
    if(canResume)footer.push(action("其他任务",()=>this.next()))
    if(index>0||this.testing||this.resuming)footer.push(action("上一步",()=>this.back()))
    footer.push(forward)
    this.footer.replaceChildren(...footer)
    if(this.step==="target"){
      const all=this.instances.map(p=>({value:p.id,label:p.name,note:p.domain+"  ·  "+p.id}))
      this.screen("本机机器人","选择机器人","",options("机器人",[{value:"",label:"新建机器人"},...all],this.selected,value=>{
        if(this.selected!==value){this.selected=value;this.goal.value="";this.source.value="";this.task="deploy";setChecked(this.prep,true);this.draw()}
      }))
    }else if(this.step==="task"){
      const all=Object.entries(titles).filter(([k])=>k!=="connect").map(([value,label])=>({value,label}))
      const group=options("选择任务",all,this.task,t=>{if(t!==this.task){this.goal.value="";this.source.value="";this.task=t}})
      group.classList.add('compact-choices')
      this.screen(this.current()?.name??"本机机器人","选择任务","",group)
    }else if(this.step==="provider"){
      this.gate=()=>!this.detecting&&!!(this.custom[this.kind]||this.providers.some(a=>a.kind===this.kind&&a.available))
      const config=wrap("provider-tools")
      const settings=()=>{
        const cli=this.providers.find(a=>a.kind===this.kind)
        const found=this.gate!()
        config.replaceChildren()
        if(this.detecting){config.append(note("正在检测这台电脑上的助手…"));return}
        const actions=row(textButton("重新检测",()=>this.detect()),textButton("指定路径",()=>this.path()))
        const detail=note(this.custom[this.kind]||cli?.path||cli?.detail||"请安装助手或指定本机程序。")
        if(!found)config.append(detail,actions)
        else config.append(disclosure("重新检测或指定路径",detail,actions))
      }
      const opts=["codex","claude"].map(kind=>{
        const cli=this.providers.find(a=>a.kind===kind)
        const available=!!this.custom[kind]||!!cli?.available
        return {value:kind,label:agentName(kind),detail:this.detecting?"检测中":this.custom[kind]?"已指定路径":available?"已检测到":"未检测到",unavailable:!available}
      })
      this.screen(stamp,"选择本地助手",this.testing?"选择要测试的助手。":this.task==="deploy"?"机器人会直接使用这个客户端。已登录就无需再选模型。":"由本机助手处理「"+titles[this.task]+"」。",
        options("本地助手",opts,this.kind,k=>{this.kind=k;settings();this.validate()}),config)
      settings()
    }else if(this.step==="identity"){
      const validId=()=>/^[a-z](?:[a-z0-9-]{0,30}[a-z0-9])?$/.test(this.id.value.trim())&&!this.instances.some(p=>p.id===this.id.value.trim())&&!/^(con|prn|aux|nul|com[0-9]|lpt[0-9])$/.test(this.id.value.trim())
      const idError=el("div","field-error","请使用未占用的 ID。首字符为小写字母，只含小写字母、数字和连字符，不能以连字符结尾。")
      this.gate=()=>{
        const valid=validId()
        idError.hidden=valid
        return valid&&!!(this.name.value.trim()&&this.domain.value.trim())
      }
      this.screen(stamp,"设置机器人","",labelled("机器人名称",this.name),labelled("专业方向",this.domain),this.extra,idError)
      this.name.focus({preventScroll:true})
    }else if(this.step==="material"){
      this.gate=()=>!!(this.source.value.trim()||this.goal.value.trim())
      this.screen(stamp,"选择要整理的材料","只提交这次允许助手阅读的内容。",this.source,
        row(loadMD(this.source,()=>{this.app.dirty(true);this.validate()})),labelled("整理要求",this.goal))
    }else{
      const title=this.testing?"测试助手连接":this.task==="deploy"?"确认部署":"确认任务"
      const receipt=list(line("本地助手","",words(agentName(this.kind))))
      if(!this.testing){
        receipt.append(line("机器人","",words(this.creating?this.name.value.trim():this.current()?.name??"")))
        if(this.creating)receipt.append(line("专业方向","",words(this.domain.value.trim())))
        else receipt.append(line("任务","",words(titles[this.task]!)))
      }
      receipt.classList.add('receipt')
      const extra:HTMLElement[]=[]
      if(!this.testing&&this.task!=="knowledge"){
        this.goal.placeholder=this.task==="repair"?"例如，私聊有回复，群内点名没有反应。":"留空直接部署。填写特殊要求后，将交给助手执行。"
        if(this.task==="deploy"){
          extra.push(disclosure("自定义部署",note("仅当有特殊要求时填写。普通部署不用等模型规划。"),this.goal,
            textButton("查看交接提示词",()=>this.preview())))
        }else extra.push(this.task==="repair"?labelled("遇到的问题",this.goal):disclosure("补充要求（选填）",this.goal))
      }
      if(this.creating&&this.initial.value.trim())extra.unshift(disclosure("随部署发布初始知识（名单成员可见）",words(this.initial.value,"review")))
      if(["deploy","repair","upgrade","migrate"].includes(this.task))extra.push(this.prep)
      this.screen(stamp,title,goals[this.task]!,receipt,...extra)
      if(this.task!=="deploy")this.content.append(textButton("查看交接提示词",()=>this.preview()))
      if(this.goal.value)for(const detail of this.content.querySelectorAll("details"))detail.open=true
    }
    if(this.step==="target" && this.instances.length===1 && !this.instances[0]?.appReady && this.last?.id!==this.instances[0]?.id){
      const existing=this.instances[0]!
      this.content.append(row(note("已建档，尚未接入飞书。"),textButton("继续部署 "+existing.name,()=>{this.task="deploy";this.selected=existing.id;this.resuming=true;this.step="provider";this.draw()})))
    }
    if(this.last&&!this.resuming&&!this.testing&&index===0&&this.last.status!=="completed"&&this.last.task!=="connect"&&
         (this.last.task==="deploy"||this.instances.some(b=>b.id===this.last?.id))){
      const l=this.last
      const old=this.instances.find(b=>b.id===l.id)
      this.content.append(canResume?note("上次未完成 · "+(old?.name??l.id)+"。点「续办」继续。"):
        row(note("上次未完成 · "+(old?.name??l.id)),textButton("续办",()=>this.resume(l))))
    }
    this.validate()
  }

  private async start(){
    if(this.active||this.step!=="confirm")return
    if(!this.testing&&!this.creating&&!this.current())throw Error("该实例已不可用。请重新选择机器人。")
    const args=this.arguments()
    if(args.notes.trim()&&!this.quick&&!await ask("确认初始知识","所有获准成员都可以查看以下正文。请确认允许分享。\n\n"+args.notes,"确认并交给助手"))return
    this.busy=this.footer.inert=this.form.inert=true
    clearNotice()
    try{
      const j=await api<Snapshot>("agentStart",args)
      if(!this.testing)this.app.dirty(false)
      this.apply(j)
      this.poll()
    }finally{this.busy=this.footer.inert=this.form.inert=false}
  }
  private arguments(){
    return {kind:this.kind,custom:this.custom[this.kind],operator:!this.quick,task:this.task,id:this.creating?this.id.value.trim():this.selected,
      resume:!this.testing&&this.resuming,new:this.creating,prepare:checked(this.prep)&&["deploy","repair","upgrade","migrate"].includes(this.task),
      name:this.creating?this.name.value.trim():"",domain:this.creating?this.domain.value.trim():"",
      scope:this.creating?(this.scope.value.trim()||this.domain.value.trim()):"",
      instructions:this.testing?"":this.goal.value,notes:this.creating?this.initial.value:"",source:this.task==="knowledge"?this.source.value:""}
  }
  private async preview(){
    const text=(await api<{text:string}>("agentPreview",this.arguments())).text
    const dialog=new Dialog("本次交接提示词")
    const body=area(text,"交接提示词","",300000)
    body.readOnly=true;body.classList.add("prompt-preview")
    const mark=note(this.quick?"当前将直接部署。填写特殊要求后才会把这份说明交给助手。":"交给助手的内容可能包含本机路径或选定的资料，请勿直接转发。")
    dialog.content.classList.add("prompt-dialog")
    dialog.content.append(mark,body)
    dialog.actions.append(action("复制全文",async()=>{
      try{
        await navigator.clipboard.writeText(text)
        mark.textContent="已复制到剪贴板。"
      }catch{
        body.focus();body.select();mark.textContent="已选中全文，请按 Ctrl+C。"
      }
    }))
    dialog.addAction("关闭","close","primary")
    await dialog.open()
  }
  private async steer(){
    const j=this.snap
    if(!j?.active||j.pending)return
    const dialog=new Dialog("补充要求")
    const body=area("","补充要求","继续当前任务，或说明需要改动的地方。",4096)
    body.rows=4
    dialog.content.classList.add("skill-dialog")
    dialog.content.append(body,note("不要输入令牌、授权码或密码。"))
    dialog.addAction("取消","cancel")
    const submit=dialog.addAction("发送","send","primary")
    submit.disabled=true
    body.oninput=()=>submit.disabled=!body.value.trim()
    const answer=dialog.open()
    body.focus()
    if(await answer==="send"){
      try{await api("agentSteer",{run:j.run,text:body.value})}
      catch(error){
        await show("未能发送补充要求",String(error)+"\n\n"+body.value)
      }
    }
  }
  private poll(){
    window.clearTimeout(this.pollTimer)
    if(!this.snap?.active)return
    this.pollTimer=window.setTimeout(async()=>{
      const was=this.snap!
      try{
        const update=await api<Snapshot|null>("agentPoll",{run:was.run,rev:was.rev})
        if(update&&this.snap?.run===was.run)this.apply(update)
      }catch(e){fail(e)}
      this.poll()
    },450)
  }
  async stop(){
    if(!this.snap?.active||this.snap.status==="stopping")return
    if(!await ask("停止任务？","已完成的改动会保留。再次打开向导时可以续办。","停止任务",true))return
    if(this.snap?.active)this.apply(await api<Snapshot>("agentCancel",{run:this.snap.run}))
  }
  private async send(q:Question,fields:object){
    if(this.sending||this.snap?.pending?.nonce!==q.nonce)return
    this.sending=true;this.form.inert=this.footer.inert=true
    clearNotice()
    try{
      const {run,id}=this.snap
      await api("agentReply",{run,nonce:q.nonce,...fields})
      if(q.type==="delivery")recordPrivateReceipt(id,"approved" in fields&&fields.approved===true)
      if(this.snap?.pending?.nonce===q.nonce){
        this.screen("已答复",this.snap?.quick?"正在继续部署":"等待助手继续","")
        this.footer.replaceChildren(this.details(),space(),this.stopButton())
      }
    }finally{this.sending=this.form.inert=this.footer.inert=false}
  }
  private renderEvents(j:Snapshot){
    const agent=agentName(j.kind)
    const entries=j.events.filter(e=>e.kind!=="wait"&&e.kind!=="delivery")
    if(j.draft)entries.push({kind:"assistant",time:j.updated,text:j.draft})
    if(this.detailsLog){
      const log=this.detailsLog
      const tail=log.scrollTop+log.clientHeight>log.scrollHeight-50
      log.replaceChildren(...entries.map(e=>wrap("event-line",
        note(formatTime(e.time)+"   "+(e.kind==="assistant"||e.kind==="message"?agent:who[e.kind]??"进度")),words(e.text))))
      if(tail)log.scrollTop=log.scrollHeight
    }
    const visible=entries.filter(e=>["assistant","message","step","answer","action","ok","error","native"].includes(e.kind))
    const recent=visible.filter((e,i)=>!(e.kind==="action"&&visible[i+1]?.kind==="ok"&&visible[i+1]?.text.startsWith(e.text))).slice(-4)
    const lastText=[...visible].reverse().find(e=>e.kind==="assistant"||e.kind==="message")
    if(lastText&&!recent.includes(lastText))recent.unshift(lastText)
    const nodes=recent.filter((e,i)=>e.text!==recent[i-1]?.text).map(e=>{
      const from=e.kind==="answer"?"你":e.kind==="assistant"||e.kind==="message"?agent:who[e.kind]??"进度"
      return wrap("output-line",el("span","output-source",from),words(e.text))
    })
    const follow=this.feed.hidden||!this.feed.isConnected||this.feed.scrollTop+this.feed.clientHeight>=this.feed.scrollHeight-24
    const top=this.feed.scrollTop
    this.feed.replaceChildren(...nodes)
    this.feed.hidden=!nodes.length
    if(nodes.length)requestAnimationFrame(()=>{this.feed.scrollTop=follow?this.feed.scrollHeight:top})
  }
  private details(){
    return textButton("查看详情",()=>{
      const j=this.snap!
      const d=new Dialog("任务详情")
      d.content.classList.add("detail-dialog")
      d.content.append(note(agentName(j.kind)+(j.id?"  ·  "+j.id:"")+"  ·  "+formatTime(j.started)))
      if(j.mode)d.content.append(note(j.mode))
      if(j.report)d.content.append(words(j.report,"review report"))
      if(j.steps.length){
        const plan=j.steps.map(s=>line(s.title,s.detail??"",status(({running:'进行中',done:'完成',blocked:'待处理',skipped:'跳过',pending:'待开始'} as Record<string,string>)[s.state]??s.state,
          s.state==='done'?'running':s.state==='running'?'task':s.state==='blocked'?'warning':'idle')))
        d.content.append(list(...plan))
      }
      this.detailsLog=el('div','live-log')
      this.detailsLog.setAttribute("role","log")
      d.content.append(words("实时记录","metric"),this.detailsLog)
      this.renderEvents(j)
      if(["deploy","repair","migrate"].includes(j.task))d.content.append(row(link("Docker 安装说明","docker"),link("飞书开发者后台","feishu")))
      this.currentDetail=d;d.addAction("关闭","close","primary");void d.open().then(()=>{this.currentDetail=undefined;this.detailsLog=undefined})
    })
  }
  private stopButton(){
    const b=textButton("停止任务",()=>this.stop())
    b.classList.add('stop')
    b.disabled=this.snap?.status==="stopping"
    return b
  }
  private pending(q:Question,j:Snapshot){
    const grant=(v:boolean)=>this.send(q,{approved:v})
    const title=q.type==="delivery"?"验证飞书私聊":q.type==="access"?"确认谁可以提问":q.type==="qr"?"请用飞书扫码":q.question
    this.screen(agentName(j.kind)+(j.id?"  ·  "+(this.current()?.name||this.name.value.trim()||j.id):""),title,"")
    this.content.querySelector("h1")?.classList.add("pending-question")
    const deny=action("拒绝",()=>grant(false))
    const foot=(...buttons:HTMLElement[])=>this.footer.replaceChildren(this.details(),this.stopButton(),space(),...buttons)
    if(q.type==="binding"){
      const remember=()=>{
        this.screen("飞书应用","复用已有应用","凭据通过本机通道交给飞书插件，不发送给模型。")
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
      this.content.append(note("本机助手和镜像已就绪。已有飞书应用请直接复用，避免重复创建。"),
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
      this.content.append(privateTest(q.feishuName))
      foot(action("尚未验证",()=>grant(false)),action("已核对回复",()=>grant(true),"primary"))
    }else if(q.type==="question"){
      const free=area("","回答","请勿输入密码、令牌或验证码。",2048)
      let selected=""
      const list=(q.options??[]).map((v,i)=>({value:String(i),label:v}))
      const custom="other"
      const submit=action("提交答复",()=>{
        const answer=free.hidden?list[Number(selected)]?.label:free.value.trim()
        if(answer) return this.send(q,{answer})
      },"primary")
      submit.disabled=true
      const validate=()=>{submit.disabled=free.hidden?!selected:!free.value.trim()}
      if(list.length){
        free.hidden=true
        this.content.append(options("回答选项",[...list,{value:custom,label:"其他回答"}],"",v=>{
          selected=v;free.hidden=v!==custom;validate()
          if(!free.hidden){free.focus();free.scrollIntoView({block:"nearest"})}
        }))
      }
      free.oninput=validate;this.content.append(free);foot(submit)
    }else if(q.type==="access"){
      const users=area((q.users??[]).join("\n"),"成员名单","每行一个本应用的 Open ID，例如 ou_…",65000)
      users.rows=4
      this.content.append(note("只允许名单内成员使用。所有成员均可执行命令、读写本机器人共享文件。"),users,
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
  private async prepareHost(j:Snapshot){
    if(this.busy)return
    this.busy=true
    const op=j.environment?.next??""
    const draft=this.followup.value
    try{
      if(installLabels[op]&&!await ask(installLabels[op]+"？",types[op]!,"继续"))return
      this.footer.inert=this.form.inert=true
      this.screen("本机环境",installLabels[op]??"重新检查",installLabels[op]?"请在 Windows 系统窗口检查授权提示。完成后将重新检测。":"正在核对 Windows 与 Docker 状态。")
      const env=installLabels[op]?await api<HostState>('prepareEnvironment',{action:op}):await api<HostState>('environment')
      this.snap=undefined
      this.apply({...j,notice:env.detail,environment:env,lastText:""})
    }catch(e){
      this.snap=undefined
      this.apply({...j,notice:String(e),lastText:""})
    }finally{this.followup.value=draft;this.busy=false;this.footer.inert=this.form.inert=false}
  }
  private async finish(j:Snapshot){
    if(this.testing){this.exitTest();return}
    if(j.status==="completed")this.reset(j.id)
    else{
      this.snap=undefined;this.step="provider"
      if(j.id&&this.instances.some(b=>b.id===j.id))this.selected=j.id
      this.draw()
    }
  }
  private apply(j:Snapshot){
    const prev=this.snap
    if(prev&&prev.run===j.run&&(prev.rev>j.rev||!prev.active))return
    this.snap=j
    this.renderEvents(j)
    if(j.pending&&j.active&&prev?.run===j.run&&prev.pending?.nonce===j.pending.nonce)return
    clearNotice()
    if(j.pending&&j.active){
      this.currentDetail?.close("refresh")
      this.pending(j.pending,j)
      const latest=[...j.events].reverse().find(e=>e.kind==="assistant"||e.kind==="message")
      if(latest&&j.pending.type!=="delivery"&&latest.text!==j.pending.question){
        const blurb=wrap("agent-output recent-output",wrap("output-line",el("span","output-source",agentName(j.kind)),words(latest.text)))
        this.content.querySelector("h1")?.after(blurb)
      }
      return
    }
    if(!j.active){
      const done=j.status==="completed"
      const title=done?(this.testing?"助手连接正常":"任务已完成"):j.status==="cancelled"?"任务已停止":j.quick?"等待继续":j.status==="failed"?"助手未能完成任务":"需要继续处理"
      const message=j.notice||(done?"已收到助手报告。":"请检查本机助手的登录和网络。")
      this.screen(agentName(j.kind)+"  ·  "+titles[j.task],title,message)
      if(!j.report&&!done&&j.lastText&&j.lastText!==message)this.content.append(disclosure("助手最后的消息",words(j.lastText,"copy")))
      if(j.report&&j.report.trim()!==message.trim())this.content.append(disclosure("查看验收报告",words(j.report,"copy")))
      if(!done&&!this.testing){
        this.followup.value=""
        this.content.append(labelled("补充要求（选填）",this.followup))
        if(["deploy","repair","migrate"].includes(this.task)&&j.environment?.next&&installLabels[j.environment.next]){
          this.content.append(textButton("直接"+installLabels[j.environment.next],()=>this.prepareHost(j)))
        }else if(j.environment?.next==="manual"){
          this.content.append(textButton("重新检查运行环境",()=>this.prepareHost(j)))
        }
      }
      if(j.warning)this.content.append(info(j.warning,true))
      if(!this.testing)this.last=j
      const finish=action(done||this.testing?"完成":"返回设置",()=>this.finish(j),done||this.testing?"primary":"standard")
      const receipt=[this.details(),space(),finish]
      if(!done&&!this.testing)receipt.push(action("续办",async()=>{
        const follow=this.followup.value.trim()
        if(follow)this.goal.value=(this.goal.value+"\n最新要求："+follow).trim().slice(-4096)
        const exists=this.instances.some(b=>b.id===j.id)
        if(!exists||!['deploy','repair','health','migrate','upgrade'].includes(this.task)){
          this.resume(j);return
        }
        this.resuming=true;this.selected=j.id;this.step="confirm"
        try{await this.start()}catch(err){this.step="provider";throw err}
      },"primary"))
      this.footer.replaceChildren(...receipt)
      this.footer.inert=true
      void this.app.done(j.id).catch(fail).finally(()=>{this.footer.inert=false})
      return
    }
    const stopping=j.status==="stopping"
    const current=j.steps.find(s=>s.state==="running")??j.steps.find(s=>s.state==="blocked")
    const done=j.steps.filter(p=>p.state==="done"||p.state==="skipped").length
    const subtitle=(j.quick?"本机部署":agentName(j.kind))+(j.steps.length?"  ·  已完成 "+done+" / "+j.steps.length+" 步":"")
    const title=stopping?"正在停止任务":current?.title??(j.quick?"正在准备部署":j.status==="starting"?"正在连接助手":"助手正在处理")
    const body=this.feed.hidden?(j.notice&&j.notice!==title?j.notice:current?.detail??""):""
    const progress=el("progress","job-progress")
    progress.max=100;progress.setAttribute("aria-label","任务进度")
    if(j.steps.length||typeof j.percent==="number")progress.value=j.percent??Math.floor(100*done/j.steps.length)
    if(j.quick)this.screen(subtitle,title,j.notice===title?"":j.notice,progress)
    else this.screen(subtitle,title,body,progress,this.feed)
    if(j.currentAction&&installLabels[j.currentAction])this.content.append(info("请在 Windows 系统窗口检查授权或安装提示。不要重复发起安装。"))
    if(["setup","feishu"].includes(j.currentAction??""))this.content.append(info("请在单独打开的终端完成设置，退出后会自动继续。"))
    if(j.warning)this.content.append(note(j.warning))
    this.footer.replaceChildren(this.details(),this.stopButton(),space(),...(stopping||j.quick?[]:[action("补充要求",()=>this.steer())]))
  }
}






