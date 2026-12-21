import {api} from "./api.js"
import {action,ask,input,note,row,space,wrap} from "./view.js"
import {checkBox,ComboBox,Dialog,ruledList,setChecked} from "./zlc/fluent/index.js"

export type Conversation={id:string;title:string;source:string;project:string;modified:number;archived:boolean;compressed?:boolean}
type Catalog={items:Conversation[];skipped?:number;errors?:string[];remembered?:number}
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
  const list=ruledList("chat-list")
  const status=note(""),notice=note(""),counts=note("")
  status.setAttribute("aria-live","polite")
  notice.setAttribute("aria-live","polite")
  const selected=new Set(previous.selected),files=new Set(previous.files)
  const entries=new Map<string,Conversation>()
  let source="",busy=false,visible:Conversation[]=[],at=0,remembered=0
  const clear=action("清空",()=>{selected.clear();render()},"quiet")
  const bulk=action("全选筛选结果",()=>{
    const remove=visible.every(c=>selected.has(c.id))
    for(const c of visible){if(remove)selected.delete(c.id);else selected.add(c.id)}
    render()
  },"quiet")
  const reload=action("刷新",()=>load(source,[],true),"quiet")
  const add=action("添加导出包",()=>addFiles(),"quiet","ChatGPT、Claude 导出的 ZIP 或 JSON，也可选本地 JSONL 和 JSONL.ZST")
  const folder=action("打开导入目录",()=>api("openChatImports"),"quiet","将 ChatGPT 官方 ZIP 或 conversations*.json 放在此处")
  const forget=action("忘记已添加的文件",async()=>{
    if(!await ask("忘记 ChatGPT 文件","清除已记住的导出包位置和上次勾选。原文件会保留，导入目录里的文件仍会自动识别。","忘记"))return
    await api("forgetChatImports");files.clear()
    for(const id of selected)if(entries.get(id)?.source==="ChatGPT")selected.delete(id)
    await load()
  },"quiet")
  forget.hidden=true
  d.addAction("取消","cancel")
  const confirm=d.addAction("确认选择","save","primary")
  d.content.append(row(search,wrap("field-control",filter.root)),row(counts,space(),folder,add),
    row(status,space(),bulk,clear,reload),list,notice)
  d.actions.prepend(forget,space())
  function sync(){
    const count=selected.size
    clear.disabled=busy||!count
    bulk.disabled=busy||!visible.length
    bulk.textContent=visible.length&&visible.every(c=>selected.has(c.id))?"取消全选":search.value.trim()||source?"全选筛选结果":"全选"
    confirm.disabled=busy||(!count&&!previous.selected.size)
    confirm.textContent=count?"确认选择 · "+count:previous.selected.size?"移除所选对话":"确认选择"
    status.textContent=busy?"正在读取…":"已选 "+count+" 条 · 当前 "+visible.length+" 条"
    filter.disabled=busy
    forget.hidden=busy||!remembered||source!=="ChatGPT"
    reload.disabled=add.disabled=folder.disabled=search.disabled=busy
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
  function page(){
    const end=Math.min(at+80,visible.length)
    const fragment=document.createDocumentFragment()
    for(const chat of visible.slice(at,end)){
      const detail=[chat.source,chat.project,date(chat.modified),chat.archived?"已归档":""].filter(Boolean).join(" · ")
      const box=checkBox(chat.title,on=>{
        if(on)selected.add(chat.id);else selected.delete(chat.id)
        if(source==="selected")render();else sync()
      })
      box.title=chat.title+"\n"+detail
      box.setAttribute("aria-description",detail)
      setChecked(box,selected.has(chat.id))
      const meta=note(detail);meta.title=detail
      fragment.append(wrap("list-row",box,meta))
    }
    at=end
    list.append(fragment)
  }
  list.onscroll=()=>{if(at<visible.length&&list.scrollTop+list.clientHeight+500>=list.scrollHeight)page()}
  function render(){
    const terms=normalized(search.value).split(/\s+/).filter(Boolean)
    visible=[...entries.values()].filter(c=>{
      if(source==="selected"?!selected.has(c.id):source==="archived"?!c.archived:source&&origin(c)!==source)return false
      const text=normalized([c.title,c.project,c.source,c.archived?"已归档":"",date(c.modified)].join(" "))
      return terms.every(t=>text.includes(t))
    }).sort((a,b)=>b.modified-a.modified)
    list.replaceChildren();at=0
    page()
    if(!visible.length&&!busy)list.append(note(source==="ChatGPT"?"将 ChatGPT 官方导出包放在导入目录后点「刷新」。":entries.size?"没有匹配的对话。":"未找到本机对话，可添加导出包。"))
    list.scrollTop=0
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
      remembered=r.remembered??0
      if(!d.root.isConnected)return
      entries.clear()
      for(const c of r.items)entries.set(c.id,c)
      for(const key of extra)files.add(key)
      const old=selected.size
      for(const k of selected)if(!entries.has(k))selected.delete(k)
      source=prefer;search.value=""
      const warning=[old>selected.size?"部分已选会话发生变化，请重新选择。":"",
        r.skipped?r.skipped+" 份文件未能读取。":"",...(r.errors??[])].join("")
      notice.textContent=warning||"ChatGPT 官方 ZIP 或 conversations*.json 放在 EXE 旁的 ChatGPT 文件夹即可。手动添加的 ChatGPT 导出包也会记住位置。"
      filters()
    }catch(e){notice.textContent=e instanceof Error?e.message:String(e)}
    finally{if(d.root.isConnected){setBusy(false);render();search.focus()}}
  }
  async function addFiles(){
    const more=await api<string[]>("studyPick",{export:true})
    if(more.length)await load("",more)
  }
  search.oninput=render
  filters()
  const answer=d.open()
  void load()
  if(await answer!=="save")return
  return {selected,files:[...files]}
}
