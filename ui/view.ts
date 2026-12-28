import {command,Dialog,GroupBox,element as el,StatusLine,StatusStrip,ruledList,type StatusWord,type Role} from "./zlc/fluent/index.js";
import {api} from "./api.js";
export {el,ruledList}
export const strip=new StatusStrip()
let busy=false
export const working=()=>busy
export function clearNotice(){strip.root.hidden=true}
export function say(text:string,state:StatusWord="idle"){
  strip.show(text,state)
  strip.root.hidden=!text
}
export const reason=(e:unknown)=>e instanceof Error?e.message:String(e)
export function fail(error:unknown){say(reason(error),"error")}
export function action(label:string,cb:()=>unknown,role:Role="standard",title?:string){
  return command(label,()=>{Promise.resolve().then(cb).catch(fail)},{role,title}).root
}
export function link(label:string,target:string){return action(label,()=>api('link',{target}))}
export async function task<T>(label:string,job:()=>Promise<T>):Promise<T>{
  if(busy)throw Error("请等待当前操作完成。")
  busy=true;say(label,"task")
  const view=document.querySelector<HTMLElement>('#surface')!
  view.inert=true
  try{return await job()}finally{busy=false;view.inert=false}
}
export const words=(t:string,cls="copy")=>el("div",cls,t)
export function summaryLabel(title:string){
  const summary=el("summary","",title)
  // The Fluent dialog supports dragging its background. A disclosure is
  // interactive, so let the browser toggle it without starting a drag.
  summary.addEventListener("pointerdown",e=>e.stopPropagation())
  return summary
}
type LogEntry={seq?:number;time:number;kind:string;text:string}
// A single expandable paragraph per run of local activity. Keep the
// assistant's updates and all failures at their actual position in time.
export function studyLog(rows:LogEntry[],names:Record<string,string>,panel:HTMLElement){
  const items:HTMLElement[]=[]
  const open=new Set([...panel.querySelectorAll("details[open]")].map(v=>v.getAttribute("data-group")))
  let actions:LogEntry[]=[]
  const clock=(v:LogEntry)=>new Date(v.time).toLocaleTimeString("zh-CN",{hour12:false})
  const flush=()=>{
    if(!actions.length)return
    const first=actions[0]!
    const last=actions.at(-1)!
    const caption=clock(first)+(clock(first)===clock(last)?"":" – "+clock(last))+" · 本机操作"
    if(actions.length===1)items.push(wrap("vbox",note(caption),words(last.text)))
    else{
      const d=el("details","wizard-details")
      const key=String(first.seq??first.time)
      d.setAttribute("data-group",key)
      d.open=open.has(key)
      const labels=new Map<string,number>()
      for(const step of actions)labels.set(step.text,(labels.get(step.text)??0)+1)
      const recent=last.text.split(" · ")[0]
      if(labels.size===1)items.push(wrap("vbox",note(caption),words(last.text+" × "+actions.length)))
      else{
        d.append(summaryLabel("完成 "+actions.length+" 次操作 · 最近"+recent))
        for(const [label,n] of labels)d.append(words(label+(n>1?" × "+n:"")))
        items.push(wrap("vbox",note(caption),d))
      }
    }
    actions=[]
  }
  for(const item of rows){
    if(!item.text.trim())continue
    if(item.kind==="native"){
      if(item.text.includes(" · 开始 "))continue
      const text=item.text.includes("〔已隐藏")?"本机操作已完成（旧版未记录具体内容）":item.text
      actions.push({...item,text});continue
    }
    flush()
    const text=item.kind==="error"&&item.text.includes("〔已隐藏")?
      "本机操作未完成"+(item.text.match(/\(-?\d+\)/)?.[0]??""):item.text
    items.push(wrap("vbox",note(clock(item)+" · "+(names[item.kind]??"记录")),words(text)))
  }
  flush()
  return items
}
export const note=(t:string)=>words(t,'note-long')
export const info=(t:string,warn=false)=>words(t,warn?'info warn':'info')
export const space=()=>el('span','spacer')
export const status=(s:string,w:StatusWord='idle')=>new StatusLine(s,w).root
export function group(title:string,acts:HTMLElement[]=[],...items:HTMLElement[]){
  const box=new GroupBox(title,acts);box.body.append(...items);return box.root
}
export function wrap(cls:string,...items:HTMLElement[]){const box=el('div',cls);box.append(...items);return box}
export const col=(...items:HTMLElement[])=>wrap('column',...items)
export const row=(...items:HTMLElement[])=>wrap('controls',...items)
export const list=(...items:HTMLElement[])=>{const r=ruledList();r.append(...items);return r}
export function line(heading:string,detail:string,...items:HTMLElement[]){
  const description=wrap('row-txt',el('span','metric',heading))
  if(detail)description.append(note(detail))
  return wrap('action-row',description,...items)
}
export const two=(l:HTMLElement,r:HTMLElement)=>wrap('columns',l,r)
export const field=(label:string,ctrl:HTMLInputElement|HTMLSelectElement|HTMLTextAreaElement)=>{
  const text=el('label','',label);ctrl.setAttribute("aria-label",label)
  text.addEventListener('click',()=>ctrl.focus())
  return wrap('control-row',text,ctrl)
}
export function input(value:string,hint:string,max=80){
  const e=el('input');e.value=value;e.maxLength=max;e.placeholder=hint;e.spellcheck=false;return e
}
export function area(text:string,label:string,hint:string,max=65536){
  const e=el('textarea');e.value=text;e.maxLength=max;e.setAttribute('aria-label',label)
  e.placeholder=hint;e.spellcheck=false;return e
}
export async function ask(title:string,detail:string,ok:string,danger=false){
  const d=new Dialog(title);d.content.append(words(detail));d.addAction('取消','cancel')
  d.addAction(ok,'yes',danger?'destructive-primary':'primary')
  return await d.open()==='yes'
}
export async function show(title:string,detail:string){
  const d=new Dialog(title);d.content.append(words(detail));d.addAction("知道了","ok","primary");await d.open()
}
export function choose(accept:string,limit:number,loaded:(text:string,name:string)=>unknown,failed:(error:unknown)=>unknown=fail){
  const f=el('input');f.type='file';f.accept=accept
  f.onchange=()=>{const file=f.files?.[0];if(!file)return
    void (async()=>{
      if(file.size>limit)throw Error("文件过大，请精简后重试。")
      const text=new TextDecoder('utf-8',{fatal:true}).decode(await file.arrayBuffer())
      if(text.includes('\0'))throw Error("只支持 UTF-8 文本文件。")
      await loaded(text,file.name)
    })().catch(failed)}
  f.click()
}
export const loadMD=(target:HTMLTextAreaElement,change:()=>void)=>action('导入 Markdown',()=>choose('.md,.txt',262144,async(text)=>{
  if(text.length>target.maxLength)throw Error("超过当前编辑框的字数限制。")
  if(target.value.trim()&&!await ask("替换编辑内容","导入会替换编辑框内的全文。只有确认发布后才生效。","替换"))return
  target.value=text;target.dispatchEvent(new Event("change",{bubbles:true}));change();say("已导入草稿。请检查适用范围、来源和敏感信息。")
}))
export function diff(before:string,after:string){
  const result=el("div","review diff")
  const count=(s:string)=>{const m=new Map<string,number>();for (const l of s.split(/\r?\n/))m.set(l,1+(m.get(l)??0));return m}
  for(const [s,t,mark] of [[before,after,'−'],[after,before,'+']] as const){
    const m=count(t)
    for(const l of s.split(/\r?\n/)){
      const n=m.get(l)??0
      if(n>0)m.set(l,n-1)
      else if(l.trim())result.append(el('div',mark==='+'?'plus':'minus',mark+' '+l))
    }
  }
  if(!result.childElementCount)result.textContent=before===after?"正文未变化。":"行序或空白有变化，请查看全文。"
  return result
}
