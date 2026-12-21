import {api} from "./api.js"
import {action,ask,input,note,row,space,words,wrap} from "./view.js"
import {checkBox,Dialog,ruledList,Segmented,setChecked,switchButton} from "./zlc/fluent/index.js"

type Kind="users"|"groups"
type Names={id:string;name:string;alias?:string;source?:string}
export type Access={base:string[];owner?:string;tenant:string;revision:string}&Record<Kind,string[]>
type Scope={known:boolean;direct:number;departments:number;contactGroups:number;includesRoot:boolean;onlyBound:boolean}
type Directory={tenant:string;organization:string;partial:boolean;scope?:Scope;issues?:{part:string;reason:string}[]}&Record<Kind,Names[]>

// A local search hint only. No permission is ever granted from an initial,
// display name, prefix or fuzzy match. The save path always uses the Open ID.
const collator=new Intl.Collator("zh-Hans-CN-u-co-pinyin",{usage:"sort"})
const pivots=Array.from("阿八嚓咑妸发旮哈击喀垃妈拿哦啪七然撒他挖昔压匝")
const initials="abcdefghjklmnopqrstwxyz"
function searchKey(value:string){return value.normalize("NFKC").toLowerCase().replace(/\s+/gu,"")}
function phoneticKey(name:string){
  let key=""
  for(const c of name){
    if(!/[㐀-鿿]/.test(c)){if(/[a-z0-9]/i.test(c))key+=c.toLowerCase();continue}
    let lo=0,hi=pivots.length
    while(lo<hi){
      const mid=(lo+hi)>>>1
      if(collator.compare(c,pivots[mid]!)>=0)lo=mid+1
      else hi=mid
    }
    if(lo)key+=initials[lo-1]
  }
  return key
}

export async function manageAudience({id,name}:Names){
  const initial=await api<Access>("audienceGet",{id})
  const d=new Dialog("成员管理")
  d.content.classList.add("settings-dialog","audience")
  const cancel=d.addAction("取消","cancel")
  const editor=audienceEditor(initial,id,name,query=>api<Directory>("audienceDirectory",{id,query}),async selection=>{
    const reply=await api<{saved:true}>("audienceSave",{id,...selection})
    if(!reply.saved)throw Error("保存未完成，请重试。")
    d.close("saved")
  },false)
  d.content.append(editor.root);d.actions.append(editor.save)
  d.root.addEventListener("cancel",e=>{if(editor.root.inert){e.preventDefault();e.stopImmediatePropagation()}},true)
  editor.root.addEventListener("audience-busy",()=>{cancel.disabled=editor.root.inert})
  const result=d.open()
  void editor.refresh()
  return (await result)==="saved"
}

type Selection=Pick<Access,"users"|"groups"|"tenant"|"revision">&{primary?:string}
export function deploymentAudience(initial:Access,id:string,run:string,nonce:number,send:(value:Selection)=>Promise<void>){
  return audienceEditor(initial,id,"",query=>api<Directory>("agentDirectory",{run,nonce,query}),send,true)
}
function audienceEditor(initial:Access,id:string,name:string,load:(query?:string)=>Promise<Directory>,send:(value:Selection)=>Promise<void>,setup:boolean){
  const root=wrap("vbox audience audience-editor")
  const base=new Set(initial.base)
  const original={users:new Set(initial.users),groups:new Set(initial.groups)}
  const chosen={users:new Set(initial.users),groups:new Set(initial.groups)}
  const names=new Map<string,string>()
  const phonetics=new Map<string,string>()
  const aliases=new Map<string,string>()
  const duplicates=new Set<string>()
  function remember({id,name,alias}:Names){
    if(!name)return
    names.set(id,name)
    phonetics.set(id,phoneticKey(name))
    if(alias)aliases.set(id,searchKey(alias))
  }
  function display(id:string){
    const label=names.get(id)
    if(!label)return id
    return label.slice(0,42)+(duplicates.has(id)?" · "+id.slice(-8):"")
  }
  let tenant=initial.tenant,kind:Kind="users",directory:Directory|undefined
  let loading=false,saving=false,checking=false,failed=false,watchUntil=0
  const candidates=new Map<string,Names>()
  const matched=new Set<string>()
  let checkedTerm="",searchProblem=""
  const total=note(""),source=note(""),warning=note(""),error=note("")
  const identity=words(name,"metric")
  identity.title=name
  error.setAttribute("role","alert")
  total.setAttribute("aria-live","polite")
  const all=switchButton(on=>{
    tenant=on?(initial.tenant||directory?.tenant||""):""
    sync()
  },"允许本机构所有人")
  all.title="允许本机构中已能使用此飞书应用的成员。不改变飞书的应用可用范围或通讯录权限。"
  const org=words("","metric")
  const tabs=new Segmented(value=>{
    kind=value==="groups"?"groups":"users"
    checkedTerm=searchProblem=""
    tabs.setCurrent(kind)
    search.value=""
    render()
  },"选择授权对象")
  tabs.setChoices([["users","用户"],["groups","群聊"]])
  tabs.setCurrent(kind)
  const search=input("","",8192)
  search.type="search"
  const list=ruledList("audience-list")
  const add=action("添加 ID",addIds)
  const reload=action("刷新",refresh,"quiet")
  const save=action("保存",submit,"primary")
  const lookup=action("在飞书搜索",findPeople,"quiet")
  const help=action("设置范围",openRange,"quiet")
  const info=row(source,space(),help)
  const primaryHint=note("")
  if(!setup)root.append(row(identity,space(),total))
  root.append(row(all,org,...(setup?[space(),total]:[])),row(tabs.root,space(),reload),row(search,lookup,add),list,primaryHint,warning,info,error)
  source.setAttribute("aria-live","polite")
  let timer=0,detached=false
  const onReturn=()=>{
    if(root.isConnected&&!loading&&!saving&&!checking&&(watchUntil>Date.now()||directory?.scope?.onlyBound))void refresh()
  }
  const dispose=()=>{
    detached=true
    window.clearTimeout(timer)
    window.removeEventListener("focus",onReturn)
    observer.disconnect()
  }
  const observer=new MutationObserver(()=>{if(!root.isConnected)dispose()})
  function recheck(){
    window.clearTimeout(timer)
    if(detached||Date.now()>=watchUntil||!root.isConnected)return
    timer=window.setTimeout(()=>{
      if(saving||checking||loading||!document.hasFocus()||search.value.trim()){
        recheck()
        return
      }
      void refresh()
    },20000)
  }
  async function openRange(){
    const d=new Dialog("让同学出现在名单中")
    d.content.classList.add("settings-dialog")
    d.content.append(words("在飞书管理后台打开「应用可用范围 → 可用成员 → 配置」，添加实验室部门或同学。"),
      note("通讯录默认跟随可用范围。若已单独设置，请在「通讯录设置」核对。保存后返回此页，LabTwin 会自动刷新。"),
      note("这里只同步可选名单。谁可以使用机器人，仍由你勾选确认。"))
    d.addAction("返回","back")
    d.addAction("开发者权限页","auth")
    d.addAction("打开应用管理","admin","primary")
    const result=await d.open()
    if(result!=="admin"&&result!=="auth")return
    watchUntil=Date.now()+10*60*1000
    await api("link",{target:result==="admin"?"audienceAdmin":"audienceAuth",id})
    sync();recheck()
  }
  async function findPeople(){
    const term=search.value.trim()
    if(!term||term.length>80||manual().length||checking||loading||saving||kind!=="users")return
    checking=true;searchProblem="";sync()
    try{
      const result=await load(term)
      if(!root.isConnected||search.value.trim()!==term||kind!=="users")return
      checkedTerm=term
      matched.clear()
      for(const entry of result.users){
        if(entry.source!=="contact"||!/^ou_[a-zA-Z0-9_-]{1,125}$/.test(entry.id))continue
        matched.add(entry.id)
        if(directory?.users.some(u=>u.id===entry.id))continue
        candidates.set(entry.id,entry);remember(entry)
      }
      if(result.partial||result.users.some(entry=>!matched.has(entry.id)))searchProblem="部分账号未能从通讯录核实，请刷新后重试。"
    }catch{if(kind==="users"&&search.value.trim()===term)searchProblem="飞书姓名查询没有完成，请重试。"}
    finally{checking=false;if(root.isConnected)render()}
  }

  const ids=()=>search.value.trim().split(/[\s,，;；]+/).filter(Boolean)
  function manual(){
    const pattern=kind==="users"?/^ou_[a-zA-Z0-9_-]{1,125}$/:/^oc_[a-zA-Z0-9_-]{1,125}$/
    const entered=ids()
    return entered.length&&entered.every(k=>pattern.test(k))?entered:[]
  }
  function addIds(){
    const values=manual()
    if(!values.length)return
    for(const key of values)if(!base.has(key))chosen[kind].add(key)
    search.value=""
    render()
    search.focus()
  }
  search.oninput=()=>{checkedTerm="";searchProblem="";render()}
  search.onkeydown=e=>{
    if(e.key==="Enter"&&!e.isComposing){e.preventDefault();if(manual().length)addIds();else void findPeople()}
  }
  const changed=(key:Kind)=>original[key].size!==chosen[key].size||
    [...original[key]].some(k=>!chosen[key].has(k))
  function sync(){
    setChecked(all,!!tenant)
    all.disabled=!initial.tenant&&!directory?.tenant
    const mismatch=initial.tenant&&directory?.tenant&&initial.tenant!==directory.tenant
    org.textContent=mismatch?"原机构与当前应用不一致":directory?.organization||""
    org.title=org.textContent
    total.textContent="单独授权 "+new Set([...base,...chosen.users]).size+" 人 · "+chosen.groups.size+" 个群"
    const changedSelection=tenant!==initial.tenant||changed("users")||changed("groups")
    if(!saving)save.textContent=!setup?"保存":!changedSelection&&base.size===1&&!chosen.groups.size&&!chosen.users.size&&!tenant?"仅自己使用，继续":"确认并继续"
    save.disabled=saving||(setup?!base.size&&!chosen.users.size:!changedSelection)
    const primary=[...chosen.users][0]
    primaryHint.textContent=setup&&!base.size?(primary?"所有者为 "+display(primary)+"。只有本人私聊时可用 root 并修改 Hermes。":"请先选中机器人所有者，再添加使用成员。"):""
    reload.disabled=loading||checking
    lookup.hidden=kind!=="users"||!search.value.trim()||!!manual().length
    lookup.disabled=loading||checking||search.value.trim().length>80
    const limited=directory?.scope?.onlyBound
    const partial=directory?.issues?.some(i=>kind==="groups"?i.part==="groups":i.part!=="groups")??directory?.partial
    help.hidden=loading||kind!=="users"||(!failed&&!limited&&!partial&&!!directory?.users.length&&!search.value.trim())
    source.textContent=loading?"正在读取飞书通讯录…":checking&&kind==="users"?"正在搜索飞书通讯录…":
      failed?"未能更新飞书通讯录，请检查网络后刷新。":
      kind==="groups"?(partial?"群聊列表未完整加载，请刷新。":"只列出机器人已加入的群。"):
      searchProblem?searchProblem:
      partial?"部分成员未能读取，请刷新或按姓名在飞书搜索。":
      watchUntil>Date.now()?"正在等待飞书同步，保存后会自动刷新。":
      limited?"飞书目前只开放了已绑定账号。请先在飞书「可用成员」添加同学。":
      directory?.scope?.known&&!directory.users.length?"当前应用没有可见的通讯录成员。":
      "已读取飞书通讯录 "+(directory?.users.length??0)+" 人。"
  }
  function render(){
    const user=kind==="users"
    const hint=user?"搜姓名、拼音首字母或成员 ID":"搜群名、拼音首字母或群 ID"
    search.placeholder=hint
    search.setAttribute("aria-label",hint)
    warning.textContent=user?"":"群授权只在该群 @ 机器人时生效。群内可能包含外部成员。"
    add.hidden=!manual().length
    const filter=searchKey(search.value)
    const entries=[...(directory?.[kind]??[]),...(user?[...candidates.values()].filter(x=>
      chosen.users.has(x.id)||!!checkedTerm&&matched.has(x.id)):[])]
    const keys=new Set([...(user?base:[]),...chosen[kind],...entries.map(x=>x.id)])
    const first=new Map<string,string>()
    duplicates.clear()
    for(const [id,label] of names){
      const identity=id.slice(0,3)+searchKey(label)
      const other=first.get(identity)
      if(other){duplicates.add(other);duplicates.add(id)}
      else first.set(identity,id)
    }
    list.replaceChildren()
    const visible=[...keys].filter(k=>!filter||k.toLowerCase().includes(filter)||
      (user&&!!checkedTerm&&checkedTerm===search.value.trim()&&matched.has(k))||
      (/^[a-z0-9]+$/.test(filter)&&phonetics.get(k)?.includes(filter))||
      aliases.get(k)?.includes(filter)||searchKey(names.get(k)??"").includes(filter))
    function page(start:number){
      const end=Math.min(visible.length,start+100)
      for(const key of visible.slice(start,end)){
        const fixed=user&&base.has(key)
        const label=names.get(key)||(fixed&&base.size===1?"已绑定的账号":key)
        const box=checkBox(label,on=>{
          if(on)chosen[kind].add(key)
          else chosen[kind].delete(key)
          sync()
        })
        setChecked(box,fixed||chosen[kind].has(key))
        box.disabled=fixed
        box.title=label===key?key:label+" · "+key
        const detail=[duplicates.has(key)?key.slice(-8):"",fixed?(initial.owner===key?"所有者 · 私聊可维护":"已绑定 · 固定"):""].filter(Boolean)
        list.append(wrap("list-row",row(box,space(),note(detail.join(" · ")))))
      }
      if(end<visible.length){
        const more=action("显示更多",()=>{more.remove();page(end)},"quiet")
        list.append(more)
      }
    }
    page(0)
    if(!visible.length)list.append(note(add.hidden?(loading?"正在加载…":filter?"未找到匹配项。":"暂无条目。"):"点击「添加 ID」加入名单。"))
    list.scrollTop=0
    sync()
  }
  async function refresh(){
    if(loading||checking||saving||detached)return
    if(!directory){
      observer.observe(document.body,{subtree:true,childList:true})
      window.addEventListener("focus",onReturn)
    }
    loading=true;searchProblem=checkedTerm="";matched.clear();sync()
    try{
      const data=await load()
      if(!root.isConnected)return
      if(!data.partial&&directory&&data.users.some(x=>!directory!.users.some(y=>y.id===x.id)))watchUntil=0
      directory=data
      failed=false
      if(!data.partial)candidates.clear()
      for(const x of data.users)candidates.delete(x.id)
      names.clear();phonetics.clear();aliases.clear()
      for(const entry of [...data.users,...data.groups,...candidates.values()])remember(entry)
    }catch{failed=true}
    finally{
      loading=false
      if(root.isConnected){render();recheck()}
    }
  }
  async function submit(){
    if(saving||save.disabled)return
    const users=[...chosen.users],groups=[...chosen.groups]
    const changes:string[]=[]
    if(tenant!==initial.tenant)changes.push(tenant?"允许本机构所有人使用。":"关闭全机构授权，保留单独授权。")
    for(const key of ["users","groups"] as const){
      const unit=key==="users"?"人":"个群"
      for(const [label,from,to] of [["新增",chosen[key],original[key]],["移除",original[key],chosen[key]]] as const){
        const diff=[...from].filter(k=>!to.has(k))
        if(!diff.length)continue
        const shown=diff.slice(0,4).map(display).join("、")
        changes.push(label+" "+diff.length+" "+unit+"　"+shown+(diff.length>4?" 等":""))
      }
    }
    if(groups.length)changes.push("群授权只在该群 @ 机器人时生效，群内可能包含外部成员。")
    if(tenant)changes.push("仅对能在飞书里访问此应用的机构成员生效，不会扩大飞书可用范围。")
    if(setup&&!base.size&&users[0])changes.push("所有者为 "+display(users[0])+"，本人私聊可使用容器 root 并修改 Hermes。")
    changes.push("普通成员可以问答和计算，不能修改机器人。")
    const changedAccess=tenant!==initial.tenant||changed("users")||changed("groups")
    if(changedAccess&&!await ask("确认使用范围",name?["「"+name+"」",...changes].join("\n"):changes.join("\n"),setup?"确认并继续":"确认保存"))return
    saving=true;save.disabled=root.inert=true
    root.dispatchEvent(new Event("audience-busy"))
    save.textContent="保存中…"
    try{
      await send({users,groups,tenant,revision:initial.revision,primary:base.size?undefined:users[0]})
    }catch(e){
      error.textContent=e instanceof Error?e.message:String(e)
      error.scrollIntoView({block:"nearest"})
      saving=false;root.inert=false;root.dispatchEvent(new Event("audience-busy"));sync()
    }
  }
  render()
  return {root,save,refresh}
}
