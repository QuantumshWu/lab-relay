import {api} from "./api.js"
import {action,ask,input,note,row,space,words,wrap} from "./view.js"
import {checkBox,ComboBox,Dialog,ruledList,Segmented,setChecked,switchButton} from "./zlc/fluent/index.js"

type Kind="users"|"groups"
type Names={id:string;name:string;alias?:string;source?:string}
type Role="blocked"|"users"|"operators"|"admins"
const levels:Record<Role,string>={blocked:"不可用",users:"普通",operators:"实验操作",admins:"与 Owner 相同"}
const roles=Object.keys(levels) as Role[]
type Selection=Record<Role|"groups",string[]>&{tenant:string;sandbox:boolean;revision:string;primary?:string}
export type Access=Selection&{base:string[];owner?:string;suggestAll?:boolean;configured?:boolean;computer?:boolean}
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
  const d=new Dialog("成员与沙盒")
  d.content.classList.add("settings-dialog","audience")
  const cancel=d.addAction("取消","cancel")
  const editor=audienceEditor(initial,id,name,query=>api<Directory>("audienceDirectory",{id,query}),async selection=>{
    const reply=await api<{saved:true}>("audienceSave",{id,...selection})
    if(!reply.saved)throw Error("保存未完成，请重试。")
    d.close("saved")
  },false)
  d.content.append(editor.root);d.actions.append(editor.save)
  editor.root.addEventListener("audience-busy",()=>{
    cancel.disabled=editor.root.inert;d.hold(editor.root.inert?"正在保存…":undefined)
  })
  const result=d.open()
  void editor.refresh()
  return (await result)==="saved"
}

export function deploymentAudience(initial:Access,id:string,run:string,nonce:number,send:(value:Selection)=>Promise<void>){
  return audienceEditor(initial,id,"",(query,tenantOnly)=>api<Directory>("agentDirectory",{run,nonce,query,tenantOnly}),send,true)
}
function audienceEditor(initial:Access,id:string,name:string,load:(query?:string,tenantOnly?:boolean)=>Promise<Directory>,send:(value:Selection)=>Promise<void>,setup:boolean){
  const root=wrap("vbox audience audience-editor")
  const base=new Set(initial.base)
  const original=new Map<string,Role>()
  for(const role of roles)for(const k of initial[role]??[])original.set(k,role)
  const assignments=new Map(original)
  const groups=new Set(initial.groups)
  const names=new Map<string,string>(),phonetics=new Map<string,string>(),aliases=new Map<string,string>()
  const duplicates=new Set<string>(),candidates=new Map<string,Names>(),matched=new Set<string>()
  let tenant=initial.tenant,primary=initial.owner||"",sandbox=initial.sandbox!==false
  let kind:Kind="users",directory:Directory|undefined
  let loading=false,saving=false,checking=false,failed=false,watchUntil=0
  let first=setup&&!!initial.suggestAll&&!initial.configured
  let compact=first&&!!primary
  let checkedTerm="",searchProblem=""
  const ownerNeeded=setup&&!base.size
  const total=note(""),source=note(""),warning=note(""),error=note("")
  const identity=words(name,"metric")
  identity.title=name
  error.setAttribute("role","alert")
  source.setAttribute("aria-live","polite")
  total.setAttribute("aria-live","polite")
  function remember({id,name,alias}:Names){
    if(!name)return
    names.set(id,name);phonetics.set(id,phoneticKey(name))
    if(alias)aliases.set(id,searchKey(alias))
  }
  function display(id:string){
    const label=names.get(id)
    return label?label.slice(0,42)+(duplicates.has(id)?" · "+id.slice(-8):""):id
  }
  function members(){
    return new Set([...(directory?.users??[]).map(u=>u.id),...candidates.keys(),...base])
  }
  function roleOf(key:string):Role{
    if(key===primary)return "admins"
    return assignments.get(key)??(tenant||base.has(key)?"users":"blocked")
  }
  // The all-members switch is a bulk operation. On any individual change
  // freeze the other visible members at their current level before leaving
  // tenant mode. No tenant-wide grant survives an exception.
  function setRole(key:string,value:Role){
    if(key===primary||roleOf(key)===value&&!(value==="blocked"&&groups.size&&!assignments.has(key)))return
    const known=members()
    if(tenant){
      for(const k of known)if(k!==primary&&!base.has(k))assignments.set(k,"users")
      tenant=""
    }
    if(value==="users"&&base.has(key))assignments.delete(key)
    else assignments.set(key,value)
    if(directory?.tenant&&!directory.partial&&known.size>0&&[...known].every(k=>k===primary||roleOf(k)==="users")&&
       [...assignments].every(([k,v])=>known.has(k)&&v==="users")){
      tenant=directory.tenant;assignments.clear()
    }
    sync()
  }
  function customize(){
    if(!compact)return
    compact=false
    render()
    void refresh()
  }
  const all=switchButton(on=>{
    first=false
    assignments.clear()
    tenant=on?(directory?.tenant||initial.tenant):""
    if(!on){
      for(const key of base)if(key!==primary)assignments.set(key,"blocked")
      if(compact){customize();return}
    }
    render()
  },"全机构访问")
  all.title="开启后，除初始 Owner 外，机构成员统一恢复为普通。关闭后可逐人选择。"
  const isolation=switchButton(on=>{sandbox=on;sync()},"沙盒隔离")
  isolation.title="开启时，机器人只在容器里工作，可以联网。关闭后，实验操作和 Owner 级成员可以让它操作这台电脑。"
  const org=words("","metric")
  const tabs=new Segmented(value=>{
    kind=value==="groups"?"groups":"users";tabs.setCurrent(kind)
    checkedTerm=searchProblem=search.value=""
    render()
  },"选择授权对象")
  tabs.setChoices([["users","成员"],["groups","群聊"]]);tabs.setCurrent(kind)
  const search=input("","",8192)
  search.type="search"
  const list=ruledList(setup?"audience-list":"audience-list rolls")
  const add=action("添加 ID",addIds)
  const reload=action("刷新",()=>refresh(),"quiet")
  const save=action("保存",submit,"primary")
  const lookup=action("在飞书搜索",findPeople,"quiet")
  const help=action("设置范围",openRange,"quiet")
  const info=row(source,space(),help)
  const primaryHint=note(""),summary=note(""),risk=note("")
  const show=action("调整成员",customize,"quiet")
  const programs=action("实验程序目录",()=>api("instrumentFolder",{id}),"quiet")
  programs.title="可选。放在这里的程序，机器人可以按名称直接调用。不放也能使用这台电脑上的程序。"
  const controls=row(tabs.root,space(),reload)
  const finder=row(search,lookup,add)
  const settings=row(all,org,space(),isolation)
  const compactInfo=row(summary,space(),show)
  const details=row(risk,space(),programs)
  if(!setup)root.append(row(identity,space(),total))
  root.append(settings,compactInfo,details,primaryHint,controls,finder,list,warning,info,error)
  if(setup)root.append(note("新对话会提取脱敏后的共享经验。保密内容请注明「不要记住」。"))
  if(setup)controls.insertBefore(total,reload)
  let timer=0,detached=false
  const onReturn=()=>{
    if(root.isConnected&&!loading&&!saving&&!checking&&(watchUntil>Date.now()||directory?.scope?.onlyBound))void refresh()
  }
  const dispose=()=>{
    detached=true;window.clearTimeout(timer)
    window.removeEventListener("focus",onReturn);observer.disconnect()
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
      note("这里只同步可选名单。访问级别在 LabTwin 中设置。"))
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
    const keys=manual()
    if(!keys.length)return
    if(kind==="groups")for(const k of keys)groups.add(k)
    else for(const k of keys){
      if(ownerNeeded&&!primary){primary=k;continue}
      if(k!==primary&&!tenant)assignments.set(k,"users")
    }
    search.value=""
    render()
    search.focus()
  }
  search.oninput=()=>{checkedTerm="";searchProblem="";render()}
  search.onkeydown=e=>{
    if(e.key==="Enter"&&!e.isComposing){e.preventDefault();if(manual().length)addIds();else void findPeople()}
  }
  // Saved before the level meant the whole PC: until it is saved again, it means the prepared programs only.
  const widened=()=>!sandbox&&initial.configured!==false&&!initial.computer&&[...assignments.values()].includes("operators")
  function changed(){
    return widened()||tenant!==initial.tenant||sandbox!==(initial.sandbox!==false)||groups.size!==initial.groups.length||
      initial.groups.some(k=>!groups.has(k))||assignments.size!==original.size||
      [...original].some(([k,v])=>assignments.get(k)!==v)||ownerNeeded&&!!primary
  }
  function sync(){
    setChecked(all,!!tenant);setChecked(isolation,sandbox)
    const mismatch=!!initial.tenant&&!!directory?.tenant&&initial.tenant!==directory.tenant
    all.disabled=loading||checking||!!mismatch||(!tenant&&!directory?.tenant)
    isolation.disabled=!primary
    org.textContent=mismatch?"机构不匹配":directory?.organization??""
    org.title=org.textContent
    show.disabled=loading
    for(const node of [controls,finder,list,warning])node.hidden=compact
    compactInfo.hidden=!compact
    summary.textContent=loading?"正在核对飞书机构…":tenant?"机构成员可私聊，也可在机器人所在群里使用。":"只有 Owner 可用。"
    risk.textContent=sandbox?"":widened()?"实验操作成员目前只能运行实验程序目录里的程序。保存后，也可以让机器人操作这台电脑。":"实验操作和 Owner 级成员可以让机器人操作这台电脑。"
    details.hidden=programs.hidden=sandbox
    primaryHint.textContent=ownerNeeded?(primary?"初始 Owner 为 "+display(primary)+"，保存后固定。":"先指定一位初始 Owner，再设置其他成员的权限。"):""
    const allowed=new Set([...base,...assignments.keys()].filter(k=>roleOf(k)!=="blocked"))
    if(primary)allowed.add(primary)
    total.textContent=(tenant?"全员普通":allowed.size+" 人可用")+(groups.size?" · "+groups.size+" 个群":"")
    save.disabled=saving||loading||checking||mismatch||(setup?ownerNeeded&&!primary:!changed())
    if(!saving)save.textContent=!setup?"保存":!tenant&&allowed.size===1&&!groups.size?"仅自己使用，继续":"确认并继续"
    reload.disabled=loading||checking
    lookup.hidden=kind!=="users"||!search.value.trim()||!!manual().length
    lookup.disabled=loading||checking||search.value.trim().length>80
    const limited=directory?.scope?.onlyBound
    const partial=directory?.issues?.some(i=>kind==="groups"?i.part==="groups":i.part!=="groups")??directory?.partial
    help.hidden=compact||loading||kind!=="users"||(!failed&&!limited&&!partial&&!!directory?.users.length&&!search.value.trim())
    info.hidden=compact
    source.textContent=loading?"正在读取飞书通讯录…":checking&&kind==="users"?"正在搜索飞书通讯录…":
      failed?"通讯录更新失败，请检查网络后刷新。":
      kind==="groups"?(partial?"群聊列表未完整加载，请刷新。":"只列出机器人已加入的群。"):
      searchProblem?searchProblem:
      partial?"部分成员未能读取，请刷新或按姓名在飞书搜索。":
      watchUntil>Date.now()?"正在等待飞书同步，保存后会自动刷新。":
      limited?"飞书目前只开放了已绑定账号。请先在飞书「可用成员」添加同学。":
      !directory?.tenant?"未核实飞书机构，暂时只能逐人授权。":
      "已读取 "+directory.users.length+" 人。权限在私聊和群里一致。"
  }
  function render(){
    const user=kind==="users"
    const hint=user?"搜姓名、拼音首字母或成员 ID":"搜群名、拼音首字母或群 ID"
    search.placeholder=hint;search.setAttribute("aria-label",hint)
    warning.textContent=user?"":"勾选的群允许群内其他人使用普通功能，可能包含外部成员。已禁用的人员仍不可用。"
    add.hidden=!manual().length
    const filter=searchKey(search.value)
    const keys=user?new Set([...base,...(primary?[primary]:[]),...assignments.keys(),...(directory?.users??[]).map(x=>x.id),
      ...[...candidates.keys()].filter(k=>!!checkedTerm&&matched.has(k))]):new Set([...groups,...(directory?.groups??[]).map(x=>x.id)])
    const firstIds=new Map<string,string>()
    duplicates.clear()
    for(const [id,label] of names){
      const ident=id.slice(0,3)+searchKey(label)
      const other=firstIds.get(ident)
      if(other){duplicates.add(other);duplicates.add(id)}
      else firstIds.set(ident,id)
    }
    list.replaceChildren()
    const visible=[...keys].filter(k=>!filter||k.toLowerCase().includes(filter)||
      (user&&!!checkedTerm&&checkedTerm===search.value.trim()&&matched.has(k))||
      (/^[a-z0-9]+$/.test(filter)&&phonetics.get(k)?.includes(filter))||
      aliases.get(k)?.includes(filter)||searchKey(names.get(k)??"").includes(filter))
    function page(start:number){
      const end=Math.min(visible.length,start+100)
      for(const key of visible.slice(start,end)){
        const label=display(key)
        if(!user){
          const box=checkBox(label,on=>{if(on)groups.add(key);else groups.delete(key);sync()})
          setChecked(box,groups.has(key));box.title=key;list.append(wrap("list-row",row(box)));continue
        }
        const person=words(label,"member-name")
        person.title=key
        let level:HTMLElement
        if(ownerNeeded&&!primary){
          level=action("设为 Owner",()=>{assignments.delete(key);primary=key;search.value="";render()})
          level.setAttribute("aria-label","设为 Owner "+label)
        }else if(key===primary){
          level=ownerNeeded?action("Owner · 更换",()=>{primary="";sandbox=true;render()},"quiet"):note("初始 Owner")
          level.title="初始 Owner 身份固定"
        }else{
          const box=new ComboBox(v=>setRole(key,String(v) as Role),"",true)
          box.setChoices(roles.map(k=>[k,levels[k]] as const))
          box.value=roleOf(key)
          box.root.setAttribute("aria-label",label+" 的权限");box.title=key
          level=wrap("field-control member-role",box.root)
        }
        list.append(wrap("list-row",row(person,space(),level)))
      }
      if(end<visible.length){
        const more=action("显示更多",()=>{more.remove();page(end)},"quiet")
        list.append(more)
      }
    }
    page(0)
    if(!visible.length)list.append(note(add.hidden?(loading?"正在加载…":filter?"未找到匹配项。":"暂无条目。"):"点击「添加 ID」加入名单。"))
    list.scrollTop=0;sync()
  }
  async function refresh(){
    if(loading||checking||saving||detached)return
    if(!directory){
      observer.observe(document.body,{subtree:true,childList:true})
      window.addEventListener("focus",onReturn)
    }
    loading=true;searchProblem=checkedTerm="";matched.clear();sync()
    try{
      const data=await load(undefined,compact)
      if(!root.isConnected)return
      if(!data.partial&&directory&&data.users.some(x=>!directory!.users.some(y=>y.id===x.id)))watchUntil=0
      directory=data
      failed=false
      if(first&&data.tenant){tenant=data.tenant;first=false}
      if(!data.tenant)compact=false
      if(!data.partial)candidates.clear()
      for(const x of data.users)candidates.delete(x.id)
      names.clear();phonetics.clear();aliases.clear()
      for(const entry of [...data.users,...data.groups,...candidates.values()])remember(entry)
    }catch{failed=true;compact=false}
    finally{
      loading=false
      if(root.isConnected){render();recheck()}
    }
  }
  async function submit(){
    if(saving||save.disabled)return
    const values:Selection={users:[],operators:[],blocked:[],admins:[],sandbox,tenant,
      groups:[...groups],revision:initial.revision}
    if(ownerNeeded&&primary){values.primary=primary;values.users.push(primary)}
    for(const [key,role] of assignments)if(key!==primary)values[role].push(key)
    const changes:string[]=[]
    if(ownerNeeded&&primary)changes.push("初始 Owner 为 "+display(primary)+"，保存后固定。")
    if(tenant!==initial.tenant)changes.push(tenant?"本机构全员恢复普通权限，初始 Owner 不变。":"关闭全机构访问，按当前名单逐人授权。")
    for(const role of roles){
      const keys=values[role].filter(k=>k!==primary&&original.get(k)!==role&&!(initial.tenant&&role==="users"))
      if(keys.length)changes.push(levels[role]+" · "+keys.length+" 人　"+keys.slice(0,4).map(display).join("、")+(keys.length>4?" 等":""))
    }
    if(values.groups.some(g=>!initial.groups.includes(g)))changes.push("新增群授权可能让外部成员使用普通功能。")
    const removed=initial.groups.filter(g=>!groups.has(g))
    if(removed.length)changes.push("取消 "+removed.length+" 个群的授权。")
    if(values.admins.length)changes.push("与 Owner 同级的成员可使用容器 root 和维护 Hermes，在群里也一样。")
    if(!sandbox)changes.push("沙盒关闭。实验操作和 Owner 级成员可以让机器人用当前账户操作这台电脑和接在上面的设备，不再逐次确认。")
    else if(initial.sandbox===false)changes.push("沙盒开启，所有成员都不能操作这台电脑。")
    if(!tenant&&(initial.tenant||!assignments.size))changes.push("普通及以上成员 "+(new Set([...base,...values.users,...values.operators,...values.admins].filter(k=>!values.blocked.includes(k))).size)+" 人。")
    const needsConfirm=!setup||ownerNeeded||!sandbox||values.groups.length||values.admins.length||values.operators.length
    if(!changes.length)changes.push("按当前名单保存。")
    if(needsConfirm&&changed()&&!await ask("确认使用范围",[name?"「"+name+"」":"",...changes].filter(Boolean).join("\n"),setup?"确认并继续":"确认保存"))return
    saving=true;save.disabled=root.inert=true
    root.dispatchEvent(new Event("audience-busy"))
    save.textContent="保存中…"
    try{
      await send(values)
    }catch(e){
      error.textContent=e instanceof Error?e.message:String(e)
      error.scrollIntoView({block:"nearest"})
      saving=false;root.inert=false;root.dispatchEvent(new Event("audience-busy"));sync()
    }
  }
  render()
  return {root,save,refresh}
}
