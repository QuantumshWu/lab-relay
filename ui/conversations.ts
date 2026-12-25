import {api} from "./api.js"
import {action,ask,el,input,note,row,space,wrap} from "./view.js"
import {checkBox,ComboBox,Dialog,ruledList,setChecked} from "./zlc/fluent/index.js"

export type Conversation={id:string;title:string;source:string;project:string;modified:number;archived:boolean;desktop?:boolean;compressed?:boolean}
type Reader={connected:boolean;connecting?:boolean;cached:number;catalog?:number;launched?:boolean}
type Catalog={items:Conversation[];skipped?:number;errors?:string[];remembered?:number;reader?:Reader}
export type Chats={selected:Set<string>;files:string[]}
export function emptyChats():Chats{return {selected:new Set(),files:[]}}

function date(t:number){
  const d=new Date(t)
  if(!t||Number.isNaN(d.getTime()))return ""
  const pad=(v:number)=>String(v).padStart(2,"0")
  return d.getFullYear()+"-"+pad(d.getMonth()+1)+"-"+pad(d.getDate())+" "+pad(d.getHours())+":"+pad(d.getMinutes())
}
function normalized(text:string){return text.normalize("NFKC").trim().toLowerCase()}
const origin=(c:Conversation)=>c.source

// The picker is shared by local transcripts and user-authorized ChatGPT
// exports. Confirming is a synchronous local selection, never a data transfer.
export async function chooseChats(previous:Chats):Promise<Chats|undefined>{
  const d=new Dialog("选择对话")
  d.content.classList.add("import-dialog","chat-picker")
  const search=input("","搜索标题、项目或日期",150)
  search.type="search";search.setAttribute("aria-label","搜索对话")
  const filter=new ComboBox(v=>{source=String(v??"");render()},"对话来源")
  filter.root.setAttribute("aria-label","对话来源")
  const list=ruledList("chat-list rolls")
  const status=note(""),notice=note(""),counts=note("")
  status.setAttribute("aria-live","polite")
  notice.setAttribute("aria-live","polite")
  const selected=new Set(previous.selected),files=new Set(previous.files)
  const entries=new Map<string,Conversation>()
  let source="",busy=false,visible:Conversation[]=[],remembered=0
  const opened=new Map<string,boolean>(),shown=new Map<string,number>()
  let grouping="",groups=0
  const clear=action("清空",()=>{selected.clear();render()},"quiet")
  const bulk=action("全选筛选结果",()=>{
    const remove=visible.every(c=>selected.has(c.id))
    for(const c of visible){if(remove)selected.delete(c.id);else selected.add(c.id)}
    render()
  },"quiet")
  const reload=action("刷新",()=>load(source,[],true),"quiet")
  const add=action("添加导出包",()=>addFiles(),"quiet","ChatGPT、Claude 导出的 ZIP 或 JSON，也可选本地 JSONL 和 JSONL.ZST")
  let connecting=false
  const desktop=action("同步 ChatGPT",async()=>{
    if(connecting)return
    connecting=true;desktop.disabled=true
    notice.textContent="正在连接 Codex…"
    let before:number|undefined,asked=false,opened=false,until=Date.now()+180000
    const old=()=>before?"列表仍是 "+date(before)+" 同步的。":""
    try{
      // Connecting alone brings no titles. Ask for them on every link, and reload only for a newer catalogue.
      while(d.root.isConnected&&Date.now()<until){
        let link=await api<Reader>("chatConnection")
        if(link.connected){
          if(!asked){
            asked=true;before=link.catalog;until=Date.now()+180000
            notice.textContent="正在同步 ChatGPT 标题…"
            link=await api<Reader>("chatSync")
          }
          if(link.catalog&&link.catalog!==before){await load(source||"ChatGPT");return}
        }else{
          asked=false;before=link.catalog
          if(!link.connecting&&!opened){
            opened=true;notice.textContent="正在打开桌面 Codex…"
            if((await api<Reader>("chatConnect")).launched)notice.textContent="桌面 Codex 已打开。若客户端要求发送，请确认一次，接通后本窗口会自动继续。"
          }
        }
        await new Promise(r=>setTimeout(r,1200))
      }
      notice.textContent=(asked?"没有收到新的标题。":"没有收到连接回执。")+old()+"选择已保留，可以再点「同步 ChatGPT」。"
    }catch(e){notice.textContent=(e instanceof Error?e.message:String(e))+old()}
    finally{connecting=false;desktop.disabled=busy}
  },"quiet")
  const folder=action("打开导入目录",()=>api("openChatImports"),"quiet","将 ChatGPT 官方 ZIP 或 conversations*.json 放在此处")
  const forget=action("清除本机缓存",async()=>{
    if(!await ask("清除 ChatGPT 缓存","清除已缓存的对话正文、已记住的导出包位置和上次勾选。保留标题目录和原文件。","清除"))return
    await api("forgetChatImports");files.clear()
    for(const id of selected)if(entries.get(id)?.source==="ChatGPT")selected.delete(id)
    await load()
  },"quiet")
  forget.hidden=true
  d.addAction("取消","cancel")
  const confirm=d.addAction("确认选择","save","primary")
  d.content.append(row(search,wrap("field-control",filter.root)),row(counts,space(),desktop,folder,add),
    row(status,space(),bulk,clear,reload),list,notice)
  d.actions.prepend(forget,space())
  function sync(){
    const count=selected.size
    clear.disabled=busy||!count
    bulk.disabled=busy||!visible.length
    bulk.textContent=visible.length&&visible.every(c=>selected.has(c.id))?"取消全选":search.value.trim()||source?"全选筛选结果":"全选"
    confirm.disabled=busy||(!count&&!previous.selected.size)
    confirm.textContent=count?"确认选择 · "+count:previous.selected.size?"移除所选对话":"确认选择"
    status.textContent=busy?"正在读取项目和标题…":"已选 "+count+" 条 · "+groups+" 组 · "+visible.length+" 条"
    filter.disabled=busy
    forget.hidden=busy||!remembered||source!=="ChatGPT"
    reload.disabled=add.disabled=folder.disabled=search.disabled=busy
    desktop.disabled=busy||connecting
    list.inert=busy
  }
  function filters(){
    const names=new Map<string,number>([["ChatGPT",0],["Codex",0],["Claude Code",0]])
    for(const c of entries.values())names.set(origin(c),(names.get(origin(c))??0)+1)
    const labels=[...names].map(([n,total])=>[n,n+" · "+total] as const)
    filter.setChoices([["","全部来源"],...labels,["archived","只看归档"],["selected","只看已选"]])
    if(!names.has(source)&&source!=="selected"&&source!=="archived")source=""
    filter.value=source
    counts.textContent=[...names].filter(([k,n])=>k==="ChatGPT"||n).map(([k,n])=>k+" "+n).join("　")
  }
  function projectRow(key:string,title:string,chats:Conversation[],expand:boolean){
    const section=wrap("chat-project")
    const head=wrap("project-heading")
    const children=wrap("chat-children")
    const toggle=action(title,()=>setOpen(children.hidden),"quiet")
    toggle.replaceChildren(el("span","words",title))
    toggle.classList.add("project-toggle")
    toggle.title=title
    toggle.setAttribute("aria-label",title)
    const count=el("span","project-count")
    const project=checkBox("",on=>{
      for(const chat of chats){if(on)selected.add(chat.id);else selected.delete(chat.id)}
      if(source==="selected"){render(true);return}
      for(const [id,box] of boxes)setChecked(box,selected.has(id))
      refreshCount();sync()
    })
    project.setAttribute("aria-label","选择项目 "+title)
    project.title="选择当前筛选范围内的全部 "+chats.length+" 条对话"
    const boxes=new Map<string,HTMLButtonElement>()
    head.append(project,toggle,count)
    section.append(head,children)
    function refreshCount(){
      const n=chats.reduce((sum,c)=>sum+Number(selected.has(c.id)),0)
      project.setAttribute("aria-checked",n>0&&n<chats.length?"mixed":String(n===chats.length))
      count.textContent=n?"已选 "+n+" / "+chats.length:chats.length+" 条"
    }
    function addRows(limit:number){
      for(const chat of chats.slice(boxes.size,limit)){
        const detail=[chat.desktop?"ChatGPT · 桌面":chat.source,date(chat.modified),chat.archived?"已归档":""].filter(Boolean).join(" · ")
        const box=checkBox(chat.title,on=>{
          if(on)selected.add(chat.id);else selected.delete(chat.id)
          if(source==="selected"){render(true);return}
          refreshCount();sync()
        })
        box.title=chat.title+"\n"+detail
        box.setAttribute("aria-description",detail)
        setChecked(box,selected.has(chat.id))
        boxes.set(chat.id,box)
        const meta=el("span","conversation-time",detail);meta.title=detail
        children.append(wrap("chat-child",box,meta))
      }
      if(boxes.size<chats.length){
        const more=action("显示更多 · 还剩 "+(chats.length-boxes.size)+" 条",()=>{
          more.remove()
          shown.set(key,boxes.size+60)
          addRows(boxes.size+60)
        },"quiet")
        more.classList.add("chat-more");children.append(more)
      }
    }
    function setOpen(on:boolean,explicit=true){
      if(explicit)opened.set(key,on)
      children.hidden=!on;toggle.setAttribute("aria-expanded",String(on))
      if(on&&!boxes.size)addRows(shown.get(key)??(expand?8:24))
    }
    toggle.addEventListener("keydown",e=>{
      if(e.key==="ArrowRight"||e.key==="ArrowLeft"){e.preventDefault();setOpen(e.key==="ArrowRight")}
    })
    refreshCount();setOpen(opened.get(key)??expand,false)
    return section
  }
  function render(keep=false){
    const scroll=keep?list.scrollTop:0
    const terms=normalized(search.value).split(/\s+/).filter(Boolean)
    const next=source+"\n"+terms.join(" ")
    if(grouping!==next){opened.clear();shown.clear();grouping=next}
    visible=[...entries.values()].filter(c=>{
      if(source==="selected"?!selected.has(c.id):source==="archived"?!c.archived:source&&origin(c)!==source)return false
      const text=normalized([c.title,c.project,c.source,c.archived?"已归档":"",date(c.modified)].join(" "))
      return terms.every(t=>text.includes(t))
    }).sort((a,b)=>b.modified-a.modified)
    const projects=new Map<string,{title:string;chats:Conversation[]}>()
    for(const c of visible){
      const title=c.project.trim()||"未归入项目"
      const key=c.project.trim()?"p:"+normalized(title):"unassigned"
      const group=projects.get(key)??{title,chats:[]}
      group.chats.push(c);projects.set(key,group)
    }
    groups=projects.size
    const fragment=document.createDocumentFragment()
    let i=0
    for(const [key,group] of projects){
      const expand=terms.length>0||source==="selected"||i++===0
      fragment.append(projectRow(key,group.title,group.chats,expand))
    }
    list.replaceChildren(fragment)
    if(!visible.length&&!busy)list.append(note(entries.size?"没有匹配的对话。":"未找到本机对话，可添加导出包。"))
    list.scrollTop=scroll
    sync()
  }
  function setBusy(value:boolean){
    busy=value
    sync()
  }
  async function load(prefer="",extra:string[]=[],refresh=false){
    setBusy(true);notice.textContent=""
    try{
      const r=await api<Catalog>("chatCatalog",{local:true,refresh,remember:extra.length>0,exports:[...new Set([...files,...extra])]})
      desktop.textContent="同步 ChatGPT"
      remembered=(r.remembered??0)+(r.reader?.cached??0)
      if(!d.root.isConnected)return
      entries.clear()
      for(const c of r.items)entries.set(c.id,c)
      for(const key of extra)files.add(key)
      const old=selected.size
      for(const k of selected)if(!entries.has(k))selected.delete(k)
      source=prefer;search.value=""
      const warning=[old>selected.size?"部分已选会话发生变化，请重新选择。":"",
        r.skipped?r.skipped+" 份文件未能读取。":"",...(r.errors??[])].join("")
      notice.textContent=(r.reader?.catalog?"ChatGPT 标题同步于 "+date(r.reader.catalog)+"。":"")+(warning||(r.reader?.connected?"桌面 Codex 已连接。":"蒸馏时按需接入桌面 Codex。")+"已缓存 "+(r.reader?.cached??0)+" 条。仅在蒸馏时读取所选对话，正文在本机加密保存。")
      filters()
    }catch(e){notice.textContent=e instanceof Error?e.message:String(e)}
    finally{if(d.root.isConnected){setBusy(false);render();search.focus()}}
  }
  async function addFiles(){
    const more=await api<string[]>("studyPick",{export:true})
    if(more.length)await load("",more)
  }
  search.oninput=()=>render()
  filters()
  const answer=d.open()
  void load()
  if(await answer!=="save")return
  return {selected,files:[...files]}
}
