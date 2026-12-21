import {api} from "./api.js"
import {chooseChats,emptyChats} from "./conversations.js"
import {action,area,ask,el,field,input,note,row,space,studyLog,summaryLabel,words,wrap} from "./view.js"
import {ComboBox,Dialog,Segmented,checkBox,setChecked,form,row as setting,ruledList} from "./zlc/fluent/index.js"

type Settings = {model:string;effort:string;access:string;speed:string}
type Model = {model:string;efforts:string[];speeds:string[]}
export type Saved = {kind:string;custom:string;settings:Settings}
const defaults=():Settings=>({model:"",effort:"",access:"",speed:""})
const names:Record<string,string>={fast:"Fast",priority:"Fast",ultrafast:"Ultra Fast",standard:"标准",full:"Full Access",workspace:"工作区写入",readonly:"只读",inherit:"跟随客户端",auto:"Auto",manual:"手动批准",acceptEdits:"自动编辑"}
const choice=(label:string,items:string[],selected:string,change:(v:string)=>void,placeholder="跟随客户端")=>{
  const box=new ComboBox(v=>change(String(v??"")))
  box.setChoices([...new Set(["",...items])].map(v=>[v,v?(names[v]??v):placeholder] as const))
  box.value=items.includes(selected)?selected:""
  box.root.setAttribute("aria-label",label)
  return box.root
}

export class Preferences {
  constructor(private role:"operator"|"robot"){}
  private catalog:Model[]=[]
  private settings:Record<string,Settings>={}
  private key(kind:string){return "labrelay."+this.role+".2."+kind}
  async load(id:string){
    const [models,record]=await Promise.all([api<Model[]>("models").catch(()=>[]),
      id?api<Saved|null>("assistant",{id}).catch(()=>null):null])
    this.catalog=Array.isArray(models)?models:[]
    this.settings={}
    for(const kind of ["codex","claude"]){
      let v=defaults()
      try{v={...v,...JSON.parse(localStorage.getItem(this.key(kind))??"{}")}}catch{}
      this.settings[kind]=v
    }
    if(record)this.settings[record.kind]={...defaults(),...record.settings,access:""}
    return record
  }
  get(kind:string){return this.settings[kind]??=defaults()}
  remember(kind:string){try{localStorage.setItem(this.key(kind),JSON.stringify(this.get(kind)))}catch{}}
  copy(){
    const other=new Preferences(this.role)
    other.settings=structuredClone(this.settings);other.catalog=this.catalog
    return other
  }
  controls(kind:string){
    const box=wrap("preferences vbox")
    const paint=()=>{
      const codex=kind==="codex", p=this.get(kind)
      const models=codex?this.catalog.map(m=>m.model):["opus","sonnet","haiku","fable"]
      if(!models.includes(p.model))p.model=""
      const model=this.catalog.find(m=>m.model===p.model)
      const efforts=codex?(model?.efforts??["low","medium","high","xhigh"]):["low","medium","high","xhigh","max"]
      const speeds=codex?["standard",...(model?.speeds??[])]:["standard",...(["opus","fable"].includes(p.model)?["fast"]:[])]
      const controls=form("narrow")
      const add=(k:keyof Settings,title:string,items:string[],hint?:string)=>{
        if(!items.includes(p[k]))p[k]=""
        const control=choice(title,items,p[k],v=>{
          if(v&&!items.includes(v))return
          p[k]=v
          if(k==="model"){p.effort="";p.speed=""}
          paint()
          box.querySelector<HTMLSelectElement>('select[aria-label="'+title+'"]')?.focus({preventScroll:true})
        },hint)
        control.disabled=!items.length
        controls.append(setting(title,control))
      }
      add("model","模型",models,"客户端默认")
      add("effort","推理强度",efforts)
      if(this.role==="operator")add("access","本机权限",codex?["full","workspace","readonly","inherit"]:["auto","acceptEdits","manual","inherit"],"推荐设置")
      add("speed","速度",speeds,codex?"跟随客户端":"客户端默认")
      const hint=!p.access?"蒸馏时使用"+(codex?"工作区写入":" Auto")+"，其他任务跟随客户端。":
        p.access==="full"?"本机配置助手可直接读写电脑并执行命令。":
        p.access==="readonly"?"由 LabTwin 接收并保存蒸馏正文。":"以本机助手实际返回的权限为准。"
      box.replaceChildren(controls)
      if(this.role==="operator")box.append(note(hint))
      if(["priority","ultrafast","fast"].includes(p.speed))box.append(note("加速可能额外计费。"))
    }
    paint()
    return box
  }
}

type Material={queries?:string[];domain?:string;section?:string;stale?:boolean;sources?:string[];file?:string;key:string;hash:string;title:string;summary:string;category:string;source:string;location?:string;modified?:number;kind:"memory"|"skill"|"asset";body:string}
type Found={items:Material[];skipped:number;available?:{memory:number;skill:number;limited:number;excluded?:number}}
const label=(m:Material)=>m.kind==="skill"?"技能":m.kind==="asset"?"原件":"记忆"
export class Review {
  private saved=new Map<string,Material>()
  private chosen=new Map<string,Material>()
  private drafts=new Map<string,Material>()
  private sources=new Map<string,Material>()
  private all:Material[]=[]
  private skipped=0
  private countsForStudy?:Found["available"]
  ready=false
  async scan(id:string){
    const [found,owned]=await Promise.all([api<Found>("discoverMaterials"),id?api<Material[]>("materials",{id}):[]])
    this.countsForStudy=found?.available
    this.skipped=found?.skipped??0
    this.sources=new Map((found?.items??[]).map(x=>[x.key,x]))
    this.saved=new Map((owned??[]).map(x=>[x.key,x]))
    this.chosen=new Map(this.saved)
    this.drafts=new Map([...this.sources,...this.saved])
    this.all=[...this.drafts.values()].sort((a,b)=>Number(this.saved.has(b.key))-Number(this.saved.has(a.key))||a.kind.localeCompare(b.kind)||(b.modified??0)-(a.modified??0))
    this.ready=true
  }
  get available(){
    if(this.countsForStudy)return this.countsForStudy
    const memory=[...this.sources.values()].filter(m=>m.kind==="memory").length
    return {memory,skill:this.sources.size-memory}
  }
  copy(){
    const other=new Review()
    other.countsForStudy=this.countsForStudy
    other.saved=new Map(this.saved);other.chosen=new Map(this.chosen);other.originalFiles=new Set(this.originalFiles);other.sources=new Map(this.sources)
    other.drafts=new Map(this.drafts);other.all=this.all.slice();other.skipped=this.skipped;other.ready=this.ready
    return other
  }
  get size(){return this.chosen.size+this.originalFiles.size}
  differsFrom(other:Review){
    return this.chosen.size!==other.chosen.size||this.originalFiles.size!==other.originalFiles.size||
      [...this.chosen].some(([key,item])=>other.chosen.get(key)!==item)||
      [...this.originalFiles].some(key=>!other.originalFiles.has(key))
  }
  get attachments(){return [...this.originalFiles]}
  hasSameBaseline(other:Review){
    return this.saved.size===other.saved.size&&[...this.saved].every(([key,x])=>{
      const prior=other.saved.get(key)
      return prior?.hash===x.hash&&prior.body===x.body&&prior.title===x.title
    })
  }
  get items(){return [...this.chosen.values()].map(({location,modified,...rest})=>rest)}
  get dirty(){return this.originalFiles.size>0||this.saved.size!==this.chosen.size||[...this.saved].some(([k,v])=>this.chosen.get(k)!==v)}
  get counts(){
    const all=[...this.chosen.values()],n=all.filter(x=>x.kind==="skill").length,f=all.filter(x=>x.kind==="asset").length
    return (all.length-n-f)+" 条记忆 · "+n+" 项技能"+(f?" · "+f+" 份原件":"")
  }
  private state(k:string){
    const old=this.saved.get(k),now=this.sources.get(k)
    if(!old)return "新增"
    if(!now)return "仅保留已发布版"
    return old.hash!==now.hash?"源文件有更新":"已发布"
  }
  private async edit(k:string,paint:()=>void){
    const m=this.drafts.get(k)!,source=this.sources.get(k)
    const dialog=new Dialog("核对"+label(m))
    dialog.content.classList.add("skill-dialog")
    const title=input(m.title,"资料标题"),body=area(m.body,"审核正文","",256000)
    body.rows=11
    dialog.content.append(note(m.source+" · "+(source?.location??"已有版本")+(source?.modified?" · "+new Date(source.modified).toLocaleDateString():"")),
      field("标题",title),body,note("确认选择仅修改草稿。请移除个人路径、凭据和未获准共享的内容。"))
    if(source&&source.body!==m.body)dialog.content.append(row(action("载入本地原文",()=>{body.value=source.body;title.value=source.title})))
    dialog.addAction("取消","no")
    const yes=dialog.addAction("保存并选中","yes","primary")
    const valid=()=>yes.disabled=!body.value.trim()||!title.value.trim()
    body.oninput=title.oninput=valid
    if(await dialog.open()!=="yes")return
    const draft={...m,hash:source?.hash??m.hash,title:title.value.trim(),body:body.value.trim(),summary:body.value.trim().slice(0,120)}
    this.drafts.set(k,draft);this.chosen.set(k,draft);paint()
  }
  private linked(x:Material){
    const src=this.sources.get(x.key)
    if(!src?.location||!src.location.toLowerCase().endsWith("memory.md"))return []
    const paths=new Set<string>()
    for(const m of src.body.matchAll(/\]\(([^()/#]+\.md)(?:#[^)]*)?\)/gi)){
      try{paths.add((src.location.slice(0,src.location.lastIndexOf("/")+1)+decodeURIComponent(m[1]!)).toLowerCase())}catch{}
    }
    return [...this.sources.values()].filter(v=>v.key!==x.key&&v.source===x.source&&paths.has(v.location?.toLowerCase()??""))
  }
  task?:{scope:"all"|"custom";query:string;instructions:string;paths:string[];conversationIds:string[];revision:number}
  private originalFiles=new Set<string>()
  async includeApprovedCopies(id:string){
    if(!this.originalFiles.size)return
    const values=await api<Material[]>("knowledgePin",{id,library:true,files:[...this.originalFiles]})
    for(const v of values)this.chosen.set(v.key,v)
    this.originalFiles.clear()
  }
  view(changed:()=>void,client:Saved,dialog:Dialog,robot:string){
    const page=wrap("review-list"),ai=wrap("review-list")
    const tabs=new Segmented(v=>{
      tabs.setCurrent(v)
      page.replaceChildren(v==="ai"?ai:this.raw(changed))
    },"导入方式")
    tabs.setChoices([["ai","本机成果"],["raw","原始资料"]])
    tabs.setCurrent("ai")
    const status=note("正在读取本机断点…"),results=ruledList("topics")
    // Count only the fresh local scan. A previous publication or older AI draft
    // is never another source when the user asks to process everything.
    const {memory,skill}=this.available
    const found=words("已筛选 "+memory+" 条记忆和 "+skill+" 项技能")
    const sourceHint=(client.kind==="codex"?"Codex":"Claude Code")+" 直接查阅本机原件，已排除系统和插件模板。"+(this.countsForStudy?.limited?"另有 "+this.countsForStudy.limited+" 项超过读取范围。":"")
    const sourceNote=note(sourceHint)
    const deployed=note(robot?"「"+robot+"」已部署 "+this.saved.size+" 项。勾选仅用于这台机器人。":"本机成果可供任何机器人选择。部署时才会应用。")
    type Source={title:string;hash?:string;kind?:string;approved?:boolean;missing?:boolean;status?:string;origin:string}
    type Save={framework?:number;scope?:"all"|"custom";unstructured?:boolean;paths?:string[];log?:{kind:string;time:number;text:string}[];report?:string;revision:number;topics:Material[];query:string;guide:string;feedback:string;questions?:object[];
      finished?:boolean;chats?:boolean;sources?:Record<string,Source>;stats?:{total:number;cited?:number;chapters?:number}
      changes?:{added:number;modified:number;missing:number};updatedKeys?:string[];transfer?:{imported:number;skipped:number;conflicts:number}}
    let saved:Save={revision:0,topics:[],query:"",guide:"",feedback:""}
    const query=input("","只整理这些关键词（可选）",160)
    query.setAttribute("aria-label","研究范围")
    const guide=area("","整理要求","告诉助手你最希望保留的经验、项目或约定。",3800)
    guide.rows=2
    const paths=new Set<string>()
    let local=emptyChats(),imports=emptyChats()
    const files=wrap("vbox")
    const localChats=checkBox("包含本机 Codex / Claude Code 对话",on=>{
      if(!on){local=emptyChats();refreshButton();return}
      setChecked(localChats,false)
      void selectChats(true)
    })
    const changeChats=action("改选",()=>selectChats(true),"quiet")
    async function selectChats(onMachine:boolean){
      try{
        const result=await chooseChats(onMachine?local:imports,onMachine)
        if(result){if(onMachine)local=result;else imports=result}
      }catch(e){status.textContent=e instanceof Error?e.message:String(e)}
      finally{refreshButton()}
    }
    const extra=el("details","wizard-details")
    let ready=false
    const pick=async(folder:boolean)=>{
      const chosen=await api<string[]>("studyPick",{folder})
      for(const path of chosen)paths.add(path)
      renderFiles()
    }
    function renderFiles(){
      files.replaceChildren()
      for(const path of paths){
        const remove=action("移除",()=>{paths.delete(path);renderFiles()})
        const name=note(path.split(/[\\/]/).pop()||path);name.title=path
        files.append(row(name,space(),remove))
      }
      refreshButton()
    }
    function refreshButton(){
      const history=local.selected.size+imports.selected.size
      setChecked(localChats,!!local.selected.size)
      changeChats.hidden=!local.selected.size
      changeChats.textContent="改选 · "+local.selected.size+" 条"
      exported.textContent=imports.selected.size?"导出对话 · "+imports.selected.size+" 条":"选 ChatGPT 导出包"
      const known=saved.framework===5&&!!saved.revision
      allStart.disabled=!ready||!(memory||skill||history||paths.size||query.value.trim()||known)
      allStart.textContent=query.value.trim()?"蒸馏所选范围":known?(saved.finished?"更新蒸馏":"继续蒸馏"):"蒸馏全部"
      privacy.hidden=!history
    }
    const privacy=note("只提供勾选的对话。所选问答可能发送至配置助手使用的模型。")
    const begin=async()=>{
      if(allStart.disabled)return
      allStart.disabled=true
      try{
        if(saved.unstructured||saved.revision&&saved.framework!==5)
          saved=await api<Save>("knowledgeClear",{library:true,revision:saved.revision})
        const term=query.value.trim()
        this.task={scope:term||paths.size?"custom":"all",query:term,
          instructions:guide.value.trim(),paths:[...paths],
          conversationIds:[...new Set([...local.selected,...imports.selected])],revision:saved.revision}
        dialog.close("study")
      }catch(error){refreshButton();status.textContent=String(error)}
    }
    const allStart=action("蒸馏全部",begin,"primary")
    allStart.disabled=true
    query.oninput=refreshButton
    const exported=action("选 ChatGPT 导出包",()=>selectChats(false),"quiet")
    exported.title="可选择 ChatGPT 或 Claude 的对话 ZIP、JSON。不会自动读取云端。"
    const browse=action("添加文件",()=>pick(false))
    extra.append(summaryLabel("自选范围与补充资料（可选）"),wrap("section-body",query,guide,
      row(browse,action("授权项目目录",()=>pick(true)),space()),
      note("选择目录表示允许助手直接查阅其中相关原件。发布原件仍需在成果中勾选。")))
    const folder=action("打开成果",()=>api("knowledgeFolder",{library:true}))
    folder.title="复制 Twin.md 到另一台电脑的 LabTwin.exe 旁边，即可在这里勾选。"
    const history=action("查看记录",async()=>{
      const log=new Dialog("蒸馏记录")
      log.content.classList.add("detail-dialog")
      const names:Record<string,string>={assistant:"助手",answer:"你",question:"访谈",message:"助手",step:"进度",action:"工具",ok:"结果",wait:"等待",error:"操作提示",finish:"本轮结束",native:"本机工具",plan:"计划",cli:"客户端",connected:"连接",delivery:"交接"}
      const changes=saved.changes
      if(changes)log.content.append(note("本轮资料　新增 "+changes.added+" 份 · 变化 "+changes.modified+" 份 · 未找到 "+changes.missing+" 份"))
      const sources=Object.values(saved.sources??{})
      for(const [label,rows] of [
        ["本次勾选但未引用的对话",sources.filter(x=>x.approved&&x.kind==="chat"&&x.status!=="已引用")],
        ["本次未找到的来源",sources.filter(x=>x.missing)]
      ] as const){
        if(rows.length)log.content.append(words(label+"\n"+rows.map(x=>x.title).join("\n")))
      }
      log.content.append(...studyLog(saved.log??[],names,log.content))
      if(saved.report&&!saved.log?.some(e=>e.text===saved.report))log.content.append(words(saved.report))
      log.addAction("关闭","ok","primary")
      await log.open()
    })
    history.hidden=true
    const reset=action("重新整理",async()=>{
      if(!await ask("归档并重新整理","当前研究草稿会移入 Knowledge 归档，机器人已发布的内容保持不变。","归档并重做"))return
      const data=await api<Save>("knowledgeClear",{library:true,revision:saved.revision})
      for(const x of saved.topics){
        this.sources.delete(x.key)
        const prev=this.saved.get(x.key)
        if(prev){this.drafts.set(x.key,prev);this.chosen.set(x.key,prev)}
        else{this.drafts.delete(x.key);this.chosen.delete(x.key)}
      }
      this.originalFiles.clear();paths.clear();local=emptyChats();imports=emptyChats();apply(data);changed()
    })
    reset.hidden=true
    const sections:Record<string,string>={OVERVIEW:"研究地图",SOUL:"研究与交流习惯",MEMORY:"研究记忆",SKILL:"操作方法",
      THEORY:"理论与推导",CONVENTIONS:"符号与约定",TROUBLESHOOTING:"排障",CASES:"案例",REFERENCES:"依据",FILE:"原件"}
    const expanded=new Set<string>()
    const render=()=>{
      const scroll=results.scrollTop
      results.replaceChildren()
      const groups=new Map<string,Material[]>()
      const topics=new Map(saved.topics.map(x=>[x.key,x] as const))
      const rows=[...new Map([...this.saved,...topics]).values()].map(x=>x.stale&&this.saved.has(x.key)?this.saved.get(x.key)!:x)
      for(const x of rows){
        const label=x.domain&&x.domain!==x.title?x.domain+" · "+x.title:x.title
        const group=groups.get(label)??[];group.push(x);groups.set(label,group)
      }
      const ready=rows.filter(x=>!x.stale)
      const changedKeys=new Set(saved.updatedKeys)
      const selected=(x:Material)=>this.chosen.has(x.key)
      const newer=(x:Material)=>this.saved.has(x.key)&&this.saved.get(x.key)!.hash!==x.hash&&this.chosen.get(x.key)?.hash!==x.hash
      const choose=(items:Material[],on:boolean)=>{
        for(const x of items){
          if(on&&!this.chosen.has(x.key))this.chosen.set(x.key,this.drafts.get(x.key)??x)
          else if(!on)this.chosen.delete(x.key)
        }
        changed()
      }
      const many=saved.framework===5||!!robot||!!saved.transfer?.imported||groups.size>4
      const containers=new Map<string,HTMLElement>()
      if(many){
        const domains=new Map<string,Material[]>()
        for(const x of rows){
          const section=x.domain||(x.source==="AI 蒸馏"?"其他":"已部署的原始资料")
          const list=domains.get(section)??[]
          list.push(x);domains.set(section,list)
        }
        const checked=ready.filter(selected).length
        const all=checked===ready.length
        const toggle=action(all?"取消全选":"全选专题",()=>{choose(ready,!all);render()})
        toggle.disabled=!ready.length
        const updates=ready.filter(newer)
        const pickUpdates=()=>{for(const x of updates)this.chosen.set(x.key,this.drafts.get(x.key)??x);changed();render()}
        if(ready.length)results.append(row(note("已选 "+checked+" / "+ready.length+" 项"),space(),
          ...(updates.length?[action("选用新版 · "+updates.length,pickUpdates)]:[]),toggle))
        const priority=(items:Material[])=>items.some(newer)?0:items.some(x=>!this.saved.has(x.key))?1:2
        for(const [domain,items] of [...domains].sort((a,b)=>priority(a[1])-priority(b[1]))){
          const available=items.filter(x=>!x.stale)
          const count=available.filter(selected).length
          const box=checkBox(domain,on=>{choose(available,on);render()})
          box.disabled=!available.length
          setChecked(box,available.length>0&&count===available.length)
          const body=wrap("vbox topic-children")
          body.hidden=!expanded.has(domain)
          containers.set(domain,body)
          const size=new Set(items.map(x=>x.title)).size
          const open=action(body.hidden?"展开 "+size+" 个专题":"收起专题",()=>{
            if(body.hidden)expanded.add(domain);else expanded.delete(domain)
            body.hidden=!expanded.has(domain)
            open.setAttribute("aria-expanded",String(!body.hidden))
            open.textContent=body.hidden?"展开 "+size+" 个专题":"收起专题"
          })
          open.setAttribute("aria-expanded",String(!body.hidden))
          const updated=items.filter(newer).length
          const installed=items.filter(x=>this.saved.has(x.key)).length
          const label=robot?[installed?"已部署 "+installed:"",items.length>installed?"本机新增 "+(items.length-installed):"",updated?"有新版 "+updated:""].filter(Boolean).join(" · "):
            count&&count<available.length?"已选 "+count+" 项":""
          const badge=label?note(label):space()
          results.append(wrap("list-row",row(box,badge,space(),open),body))
        }
      }
      for(const [title,group] of groups){
        const items=group.filter(x=>!x.stale)
        const box=checkBox(many?group[0]!.title:title,on=>{
          choose(items,on)
          if(many)render()
        })
        box.disabled=items.length===0
        setChecked(box,!!items.length&&items.every(selected))
        const open=action("查看专题",async()=>{
          const review=new Dialog(title)
          review.content.classList.add("import-dialog")
          const rows=ruledList("chapter-list")
          for(const chapter of group){
            const m=this.drafts.get(chapter.key)??chapter
            const choice=checkBox(sections[chapter.section??""]??label(chapter),on=>{
              if(on)this.chosen.set(chapter.key,this.drafts.get(chapter.key)??chapter)
              else this.chosen.delete(chapter.key)
              changed()
            })
            choice.disabled=!!chapter.stale
            setChecked(choice,!chapter.stale&&this.chosen.has(chapter.key))
            const controls=row(choice,space())
            const previous=this.saved.get(chapter.key)
            if(previous&&previous.hash!==m.hash){
              const useNew=this.chosen.get(chapter.key)?.hash===m.hash
              const old=el("details","wizard-details")
              old.append(summaryLabel("查看已部署版本"),words(previous.body))
              rows.append(old)
              controls.append(action(useNew?"保留已部署版":"选用新版",()=>{
                this.chosen.set(chapter.key,useNew?previous:m);changed();render();review.close("updated")
              }))
            }
            if(!chapter.stale)controls.append(action("核对与编辑",async()=>{
              await this.edit(chapter.key,()=>{changed();render()})
              review.close("edited")
            }))
            const citations=(chapter.sources??[]).map(k=>(saved.sources?.[k]?.title||k)+(saved.sources?.[k]?.missing?"（本次未找到）":""))
            rows.append(wrap("vbox",controls,...(m.queries?.length?[note("适用问法　"+m.queries.join("　"))]:[]),words(m.body),note(citations.length?"依据 "+citations.join(" · "):"")))
          }
          review.content.append(rows)
          review.addAction("完成","ok")
          await review.open();render()
        })
        const summary=group.map(x=>sections[x.section??""]??label(x)).join(" · ")
        const outdated=group.some(x=>x.stale)
        const updated=group.some(newer)
        const parent=containers.get(group[0]!.domain||(group[0]!.source==="AI 蒸馏"?"其他":"已部署的原始资料"))??results
        const state=outdated?"有来源变化，需核对":updated?"已部署 · 有新版":group.some(x=>this.saved.has(x.key))?"已部署":robot?"本机可用":group.some(x=>changedKeys.has(x.key))&&changedKeys.size<ready.length?"本轮更新":""
        parent.append(wrap("list-row",row(box,space(),open),note([summary,state].filter(Boolean).join("　"))))
      }
      const candidates=Object.entries(saved.sources??{}).filter(([,x])=>x.approved&&x.hash&&x.origin==="项目文件"&&["已读","部分已读","已引用"].includes(x.status??""))
      if(candidates.length){
        const extras=el("details","wizard-details")
        const body=wrap("section-body",note("以下原件默认不附带。勾选后获准成员可以读取完整原件，脚本不会自动执行。"))
        for(const [key,x] of candidates){
          const prev=[...this.saved.values()].find(v=>v.kind==="asset"&&v.sources?.includes(key))
          const box=checkBox(x.title,on=>{
            if(prev)this.chosen.delete(prev.key)
            if(on)this.originalFiles.add(key);else this.originalFiles.delete(key)
            changed()
          })
          setChecked(box,this.originalFiles.has(key)||!!(prev&&this.chosen.has(prev.key)))
          body.append(box)
        }
        extras.append(summaryLabel("可选，附带研究原件 · "+candidates.length),body)
        results.append(extras)
      }
      results.scrollTop=scroll
    }
    const apply=(data:Save)=>{
      saved=data
      for(const x of data.topics){
        this.sources.set(x.key,x)
        const edited=this.drafts.get(x.key)
        if(!x.stale&&(!edited||edited.hash!==x.hash||edited===this.saved.get(x.key)))this.drafts.set(x.key,x)
      }
      query.value=data.framework===5?data.query??"":""
      guide.value=data.framework===5?data.guide??"":""
      ready=true
      reset.hidden=!data.revision||!!data.unstructured
      history.hidden=!data.log?.length
      // File and chat consent applies to this invocation only.
      renderFiles()
      extra.open=!!(query.value||guide.value)
      const t=data.stats
      const uncited=Object.values(data.sources??{}).filter(x=>x.approved&&x.kind==="chat"&&x.status!=="已引用").length
      status.textContent=data.revision&&data.framework!==5?"新版首次整理会归档旧草稿，已发布知识不变。":data.revision?
        "已保存 "+data.topics.length+" 章"+(t?.cited?" · 本轮引用 "+t.cited+" 份资料":"")+
        (data.changes?.missing?" · "+data.changes.missing+" 份来源未找到":"")+
        (uncited?" · "+uncited+" 条对话未引用，见记录":"")+(data.chats?" · 重新读取对话需勾选。":""):""
      sourceNote.textContent=data.framework===5&&data.finished?"默认只整理新增和变化的资料，未改动的章节保留。":sourceHint
      if(data.transfer?.imported)status.textContent+=(status.textContent?" · ":"")+"从本机文件识别 "+data.transfer.imported+" 章"
      if(data.transfer?.skipped)status.textContent+="　"+data.transfer.skipped+" 份成果文件无法读取"
      if(data.transfer?.conflicts)status.textContent+="　"+data.transfer.conflicts+" 章同名，保留本地稿"
      if(!memory&&!skill&&!data.revision&&!data.topics.length&&!this.saved.size)status.textContent="未找到个人研究资料，可选择对话或添加原件。"
      render()
    }
    void api<Save>("knowledgeOpen",{library:true,preview:true}).then(apply).catch(e=>{status.textContent=String(e)})
    ai.append(deployed,results,row(found,space(),allStart),sourceNote,row(localChats,changeChats,space(),exported),privacy,files,status,extra,row(history,space(),folder,reset))
    page.append(ai)
    return wrap("review-list",row(tabs.root),page)
  }
  private raw(changed:()=>void){
    const root=wrap("review-list")
    const search=input("","搜索标题、摘要或来源")
    search.setAttribute("aria-label","搜索资料")
    const count=note("")
    const filters=choice("资料类别",["记忆","技能"],"",v=>{filter=v;paint()},"全部资料")
    let filter=""
    const results=ruledList()
    const category=form("narrow")
    category.append(setting("分类",filters))
    const select=action("选中筛选结果",()=>{
      for(const x of visible)this.chosen.set(x.key,x)
      changed();paint()
    })
    const clear=action("取消选中",()=>{
      for(const x of visible)this.chosen.delete(x.key)
      changed();paint()
    })
    let visible:Material[]=[]
    root.append(row(search,category),row(count,space(),select,clear),results)
    if(this.skipped)root.append(note("另有 "+this.skipped+" 项因疑似凭据、链接、大小或格式限制未列出。"))
    const paint=()=>{
      const text=search.value.toLowerCase()
      count.textContent="已选 "+this.counts
      const rows=this.all.filter(x=>x.kind!=="asset").map(x=>this.drafts.get(x.key)!).filter(x=>
        (!filter||filter===x.source||filter===label(x)||filter===x.category||filter==="已选"&&this.chosen.has(x.key)||filter===this.state(x.key))&&
        [x.title,x.summary,x.source,x.category,this.sources.get(x.key)?.location].join(" ").toLowerCase().includes(text))
      visible=rows
      select.disabled=rows.length===0||rows.every(x=>this.chosen.has(x.key))
      clear.disabled=!rows.some(x=>this.chosen.has(x.key))
      results.replaceChildren()
      if(filter==="对话摘录")results.append(note("仅含最近会话的助手答复摘录。请核对内容，移除私人信息。"))
      if(!rows.length)results.append(note(this.all.length?"没有符合条件的资料。":"未找到可导入的 Markdown 文件。可先跳过，之后在主页更新。"))
      let cursor=0
      const more=action("显示更多",()=>append())
      const append=()=>{
        more.remove()
        for(const x of rows.slice(cursor,cursor+30)){
          const k=x.key
          const check=checkBox(x.title,on=>{
            if(on)this.chosen.set(k,x);else this.chosen.delete(k)
            count.textContent="已选 "+this.counts
            changed()
            select.disabled=visible.every(x=>this.chosen.has(x.key));clear.disabled=!visible.some(x=>this.chosen.has(x.key))
            if(this.linked(x).length)paint()
          })
          setChecked(check,this.chosen.has(k))
          const state=this.drafts.get(k)!==this.saved.get(k)&&this.saved.has(k)?"已编辑":this.state(k)
          const tag=note([label(x),x.source,state].join(" · "))
          const preview=action("核对",()=>this.edit(k,()=>{changed();paint()}))
          const linked=this.linked(x).filter(v=>!this.chosen.has(v.key))
          const dependencies=linked.length?[action("补选 "+linked.length+" 篇关联正文",()=>{
            for(const v of linked)this.chosen.set(v.key,this.drafts.get(v.key)??v)
            changed();paint()
          })]:[]
          results.append(wrap("list-row",row(check,space(),preview),tag,words(x.summary||"打开核对正文"),...dependencies))
        }
        cursor+=30
        if(rows.length>cursor)results.append(more)
      }
      append()
    }
    search.oninput=paint;paint()
    return root
  }
}
