import {api} from "./api.js"
import {action,ask,input,note,row,space,wrap} from "./view.js"
import {checkBox,ComboBox,Dialog,ruledList,setChecked} from "./zlc/fluent/index.js"

export type Conversation={id:string;title:string;source:string;project:string;modified:number;archived:boolean;desktop?:boolean;compressed?:boolean}
type Catalog={items:Conversation[];skipped?:number;errors?:string[]}
type Progress={state:string;prompt?:string;opened?:boolean;count?:number;received?:number;total?:number;partial?:number}
export type Chats={selected:Set<string>;files:string[]}
export function emptyChats():Chats{return {selected:new Set(),files:[]}}

function date(t:number){
  const d=new Date(t)
  if(!t||Number.isNaN(d.getTime()))return ""
  const pad=(v:number)=>String(v).padStart(2,"0")
  return d.getFullYear()+"-"+pad(d.getMonth()+1)+"-"+pad(d.getDate())+" "+pad(d.getHours())+":"+pad(d.getMinutes())
}
function normalized(text:string){return text.normalize("NFKC").trim().toLowerCase()}
const origin=(c:Conversation)=>c.desktop?"ChatGPT":c.source

// The picker is shared by local transcripts, desktop ChatGPT and user-chosen
// exports. Only an explicit confirmation requests any ChatGPT message bodies.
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
  let source="",busy=false,visible:Conversation[]=[],at=0,operation=0
  const clear=action("清空",()=>{selected.clear();render()},"quiet")
  const bulk=action("全选筛选结果",()=>{
    const remove=visible.every(c=>selected.has(c.id))
    for(const c of visible){if(remove)selected.delete(c.id);else selected.add(c.id)}
    render()
  },"quiet")
  const reload=action("刷新",()=>load(),"quiet")
  const add=action("添加导出包",()=>addFiles(),"quiet","ChatGPT、Claude 导出的 ZIP 或 JSON，也可选本地 JSONL 和 JSONL.ZST")
  const desktop=action("同步 ChatGPT",()=>syncDesktop())
  const forget=action("清除本机目录",async()=>{
    if(!await ask("清除 ChatGPT 标题目录","只清除此 Windows 账户中 LabTwin 缓存的 ChatGPT 目录和已选副本。原对话与机器人资料不变。","清除"))return
    await api("desktopForget");await load()
  },"quiet","仅清除 LabTwin 的 ChatGPT 标题缓存")
  forget.hidden=true
  const waiting=wrap("vbox")
  waiting.hidden=true
  const confirm=action("确认选择",()=>save(),"primary")
  d.addAction("取消","cancel")
  d.actions.append(confirm)
  d.content.append(row(search,wrap("field-control",filter.root)),row(counts,space(),desktop,add),waiting,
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
    forget.hidden=busy||source!=="ChatGPT"||![...entries.values()].some(c=>c.desktop)
    reload.disabled=add.disabled=desktop.disabled=search.disabled=busy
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
    if(!visible.length&&!busy)list.append(note(source==="ChatGPT"?"点「同步 ChatGPT」从桌面端读取目录，或添加导出包。":entries.size?"没有匹配的对话。":"未找到本机对话，可同步 ChatGPT 或添加导出包。"))
    list.scrollTop=0
    sync()
  }
  function setBusy(value:boolean){
    busy=value
    if(!busy){waiting.hidden=true;waiting.replaceChildren()}
    sync()
  }
  async function load(prefer="",extra:string[]=[]){
    setBusy(true);notice.textContent=""
    try{
      const r=await api<Catalog>("chatCatalog",{local:true,desktop:true,exports:[...new Set([...files,...extra])]})
      if(!d.root.isConnected)return
      entries.clear()
      for(const c of r.items)entries.set(c.id,c)
      for(const key of extra)files.add(key)
      const old=selected.size
      for(const k of selected)if(!entries.has(k))selected.delete(k)
      source=prefer;search.value=""
      const warning=[old>selected.size?"部分已选会话发生变化，请重新选择。":"",
        r.skipped?r.skipped+" 份文件未能读取。":"",...(r.errors??[])].join("")
      notice.textContent=warning||([...entries.values()].some(c=>c.desktop)?"只读取确认勾选的桌面对话。":"桌面端的 ChatGPT 和 Codex 分开保存。点「同步 ChatGPT」获取对话目录。")
      filters()
    }catch(e){notice.textContent=e instanceof Error?e.message:String(e)}
    finally{if(d.root.isConnected){setBusy(false);render();search.focus()}}
  }
  async function addFiles(){
    const more=await api<string[]>("studyPick",{export:true})
    if(more.length)await load("",more)
  }
  async function exchange(op:string,ids:string[]=[]){
    const current=++operation
    setBusy(true);waiting.hidden=false;notice.textContent=""
    const reading=op==="desktopRead"
    const hint=note(reading?"正在读取已选 ChatGPT 对话…":"正在打开桌面端…")
    const stop=action("停止同步",async()=>{
      operation++
      await api("desktopCancel")
      setBusy(false);notice.textContent="已停止同步。"
    },"quiet")
    waiting.replaceChildren(hint,row(stop))
    let state=await api<Progress>(op,{ids})
    if(state.prompt&&d.root.isConnected){
      const text=state.prompt
      const copy=action("复制同步请求",async()=>{
        try{await navigator.clipboard.writeText(text);hint.textContent="在桌面应用的 Codex 新对话里粘贴并发送，完成后回到这里。"}
        catch{const field=document.createElement("textarea");field.readOnly=true;field.value=text;waiting.append(field);field.select()}
      },"quiet")
      hint.textContent=state.opened?"请在弹出的 Codex 对话里按一次发送，然后回到这里。"+(reading?"只读取已勾选内容。":"先同步标题，等你勾选。"):
        "请复制同步请求，在 ChatGPT 桌面应用的 Codex 对话里粘贴发送。"
      waiting.replaceChildren(hint,row(copy,space(),stop))
    }
    while(current===operation&&d.root.isConnected){
      if(state.state==="ready"||state.state==="listed")return state
      if(state.state==="reading")hint.textContent="正在读取已选对话　"+(state.received??0)+" / "+(state.total??ids.length)
      else if(state.count)hint.textContent="已读取 "+state.count+" 个 ChatGPT 标题，正在继续加载…"
      await new Promise(resolve=>setTimeout(resolve,850))
      if(current!==operation||!d.root.isConnected)return
      state=await api<Progress>("desktopPoll")
    }
  }
  async function syncDesktop(){
    try{
      const result=await exchange("desktopCatalog")
      if(!result||!d.root.isConnected)return
      await load("ChatGPT")
      notice.textContent=result.partial?"部分项目或归档无法读取。可重试同步或添加导出包。":"已同步 "+result.count+" 条桌面对话标题。确认选择后才读取正文。"
    }catch(e){notice.textContent=e instanceof Error?e.message:String(e);setBusy(false)}
  }
  async function save(){
    if(busy)return
    const ids=[...selected].filter(k=>entries.get(k)?.desktop)
    try{
      if(ids.length){
        const result=await exchange("desktopRead",ids)
        if(!result||!d.root.isConnected)return
        if(result.partial&&!await ask("部分对话被截断",result.partial+" 条对话在桌面端返回的文字不完整。需要完整记录可改用官方导出包。","使用可见部分")){setBusy(false);return}
      }else{await api("desktopCancel",{forget:true})}
      d.close("save")
    }catch(e){notice.textContent=e instanceof Error?e.message:String(e);setBusy(false)}
  }
  search.oninput=render
  filters()
  const answer=d.open()
  void load()
  if(await answer!=="save"){
    operation++
    await api("desktopCancel").catch(()=>{})
    return
  }
  return {selected,files:[...files]}
}
