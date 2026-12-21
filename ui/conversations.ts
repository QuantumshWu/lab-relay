import {api} from "./api.js"
import {action,input,note,row,space,wrap} from "./view.js"
import {checkBox,ComboBox,Dialog,ruledList,setChecked} from "./zlc/fluent/index.js"

export type Conversation={id:string;title:string;source:string;project:string;modified:number;archived:boolean}
type Catalog={items:Conversation[]}
export type Chats={items:Conversation[];selected:Set<string>}
export function emptyChats():Chats{return {items:[],selected:new Set()}}

function date(t:number){
  const d=new Date(t)
  if(!t||Number.isNaN(d.getTime()))return ""
  const pad=(v:number)=>String(v).padStart(2,"0")
  return d.getFullYear()+"-"+pad(d.getMonth()+1)+"-"+pad(d.getDate())+" "+pad(d.getHours())+":"+pad(d.getMinutes())
}
function normalized(text:string){return text.normalize("NFKC").trim().toLowerCase()}

// Selection is local to this dialog until the user confirms. A new import,
// cancellation or a second visit never implicitly selects another conversation.
export async function chooseChats(previous:Chats,local:boolean):Promise<Chats|undefined>{
  const d=new Dialog(local?"选择本机对话":"选择导出包中的对话")
  d.content.classList.add("import-dialog","chat-picker")
  const search=input("","搜索标题、项目或日期",150)
  search.type="search";search.setAttribute("aria-label","搜索对话")
  const filter=new ComboBox(v=>{source=String(v??"");render()},"对话来源")
  filter.root.setAttribute("aria-label","对话来源")
  const list=ruledList("chat-list")
  const status=note("")
  status.setAttribute("aria-live","polite")
  const notice=note("")
  const old=new Set(previous.selected)
  const selected=new Set(previous.selected)
  const entries=new Map(previous.items.map(x=>[x.id,x]))
  let source="",busy=false,visible:Conversation[]=[]
  const clear=action("清空",()=>{selected.clear();render()},"quiet")
  const bulk=action("全选筛选结果",()=>{
    const remove=visible.every(c=>selected.has(c.id))
    for(const c of visible){if(remove)selected.delete(c.id);else selected.add(c.id)}
    render()
  },"quiet")
  const add=action(local?"刷新":"添加导出包",async()=>{await load()},"quiet")
  d.addAction("取消","cancel")
  const confirm=d.addAction("确认选择","save","primary")
  d.content.append(row(search,wrap("field-control",filter.root)),row(status,space(),bulk,clear,add),list,notice)
  function sync(){
    const count=selected.size
    clear.disabled=busy||!count
    bulk.disabled=busy||!visible.length
    bulk.textContent=visible.length&&visible.every(c=>selected.has(c.id))?"取消全选":search.value.trim()||source?"全选筛选结果":"全选"
    confirm.disabled=busy||(!count&&!old.size)
    confirm.textContent=count?"确认选择 · "+count:old.size?"移除所选对话":"确认选择"
    status.textContent=busy?"正在读取会话目录…":"已选 "+count+" 条 · 当前 "+visible.length+" 条"
    filter.disabled=busy
    add.disabled=busy
    search.disabled=busy
    list.inert=busy
  }
  function filters(){
    const names=[...new Set([...entries.values()].map(c=>c.source))].sort()
    filter.setChoices([["","全部来源"],...names.map(n=>[n,n] as const),["selected","只看已选"]])
    if(!names.includes(source)&&source!=="selected")source=""
    filter.value=source
  }
  function render(){
    const terms=normalized(search.value).split(/\s+/).filter(Boolean)
    visible=[...entries.values()].filter(c=>{
      if(source==="selected"?!selected.has(c.id):source&&c.source!==source)return false
      const text=normalized([c.title,c.project,c.source,c.archived?"已归档":"",date(c.modified)].join(" "))
      return terms.every(t=>text.includes(t))
    }).sort((a,b)=>b.modified-a.modified)
    list.replaceChildren()
    const page=(start:number)=>{
      const end=Math.min(start+80,visible.length)
      for(const chat of visible.slice(start,end)){
        const detail=[chat.source,chat.project,date(chat.modified),chat.archived?"已归档":""].filter(Boolean).join(" · ")
        const box=checkBox(chat.title,on=>{
          if(on)selected.add(chat.id);else selected.delete(chat.id)
          if(source==="selected")render();else sync()
        })
        box.title=chat.title+"\n"+detail
        box.setAttribute("aria-description",detail)
        setChecked(box,selected.has(chat.id))
        const meta=note(detail)
        meta.title=detail
        list.append(wrap("list-row",box,meta))
      }
      if(end<visible.length){
        const more=action("显示更多",()=>{more.remove();page(end)},"quiet")
        list.append(more)
      }
    }
    page(0)
    if(!visible.length&&!busy)list.append(note(entries.size?"没有匹配的对话。":local?"没有找到本机对话。":"请选择聊天导出的 ZIP 或 JSON。"))
    list.scrollTop=0
    sync()
  }
  async function load(paths?:string[]){
    if(busy)return
    busy=true;notice.textContent="";sync()
    try{
      if(!local&&!paths)paths=await api<string[]>("studyPick",{export:true})
      if(!local&&!paths?.length)return
      const r=await api<Catalog>("chatCatalog",{local,exports:paths??[]})
      if(!d.root.isConnected)return
      if(local)entries.clear()
      for(const c of r.items)entries.set(c.id,c)
      for(const k of selected)if(!entries.has(k))selected.delete(k)
      source="";search.value=""
    }catch(e){notice.textContent=e instanceof Error?e.message:String(e)}
    finally{
      busy=false
      if(d.root.isConnected){filters();render();search.focus()}
    }
  }
  let paths:string[]|undefined
  if(!local&&!previous.items.length){
    paths=await api<string[]>("studyPick",{export:true})
    if(!paths.length)return
  }
  search.oninput=render
  filters()
  const answer=d.open()
  if(local||paths)void load(paths)
  else{render();search.focus()}
  if(await answer!=="save")return
  return {items:[...entries.values()],selected}
}
