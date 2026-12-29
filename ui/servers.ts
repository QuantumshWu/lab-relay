import {api} from "./api.js"
import {action,ask,input,note,reason,row,space,words,wrap} from "./view.js"
import {Dialog,PathEdit,StatusLine,form,row as setting} from "./zlc/fluent/index.js"

/** A program of this PC that speaks MCP. LabTwin has its own list of them and looks for none elsewhere. Who writes an entry by hand
 *  may leave out what it does not need. */
type Server={name:string;command?:string;args?:string[];env?:Record<string,string>}

// The arguments as on a command line: a space parts them, quotes keep it. A quote itself is written twice.
const joined=(args:string[])=>args.map(a=>/[\s"]|^$/.test(a)?'"'+a.replaceAll('"','""')+'"':a).join(" ")
const parts=(line:string)=>[...line.matchAll(/(?:"(?:""|[^"])*"|[^\s"])+/g)]
  .map(([a])=>a.replace(/"((?:""|[^"])*)"/g,(_,s:string)=>s.replaceAll('""','"')))

/** Adds a program or changes `item`. Gives the name it has now, or nothing if nothing was saved. */
async function edit(taken:string[],item?:Server){
  const d=new Dialog(item?"修改「"+item.name+"」":"添加 MCP"),issue=note("")
  let saved=""
  d.content.classList.add("settings-dialog")
  issue.setAttribute("role","alert")
  const name=input(item?.name??"","例如 zlc",64),args=input(joined(item?.args??[]),"没有就留空",4096)
  const program=new PathEdit(()=>{},async()=>{
    try{
      const [path]=await api<string[]>("studyPick",{program:true})
      if(path){program.value=path;valid()}
    }catch(e){issue.textContent=reason(e)}
  })
  program.value=item?.command??"";program.browse.text="选择"
  program.input.placeholder="程序的完整路径";program.input.maxLength=1024
  const fields=form("narrow")
  for(const [label,box,control] of [["名称",name,name],["程序",program.input,program.root],["参数",args,args]] as const){
    box.setAttribute("aria-label",label);box.oninput=()=>valid()
    fields.append(setting(label,control))
  }
  d.content.append(fields,note("参数用空格隔开，本身含空格的用双引号括起来。"),issue)
  d.addAction("取消","no")
  const save=action("保存",async()=>{
    // What is not shown here stays as it is.
    const next={env:{},...item,name:name.value.trim(),command:program.value.trim().replace(/^"|"$/g,""),args:parts(args.value)}
    if(next.name!==item?.name&&taken.includes(next.name)){issue.textContent="已经有「"+next.name+"」了，请换一个名称。";return}
    d.root.inert=true;d.hold(issue.textContent="正在保存…")
    try{
      await api("servers.set",next)
      if(item&&item.name!==next.name)await api("servers.remove",{name:item.name})
      saved=next.name;d.close("saved")
    }catch(e){issue.textContent="没有保存。"+reason(e)}
    finally{d.root.inert=false;d.hold()}
  },"primary")
  const valid=()=>{issue.textContent="";save.disabled=!name.value.trim()||!program.value.trim()}
  d.actions.append(save);valid()
  await d.open()
  return saved
}

/** Whether it starts and what it offers. */
function state(name:string){
  const line=new StatusLine("还没有检查"),why=note("")
  const run=async()=>{
    check.disabled=true;line.show("正在启动并检查…","task");why.textContent=""
    try{
      const {tools,title}=await api<{tools:number;title:string}>("servers.check",{name})
      line.show((title?title+" · ":"")+tools+" 个工具","running")
    }catch(e){line.show("没有通过","warning");why.textContent=reason(e)}
    check.disabled=false
  }
  const check=action("检查",run,"quiet")
  check.setAttribute("aria-label","检查 "+name)
  return {root:wrap("robot-state",row(line.root,space(),check),why),run}
}

/** The list in 「管理」. `change` runs what alters it and shows it again. */
export function servers(change:(fn:()=>Promise<string>)=>Promise<void>){
  let all:Server[]=[],fresh=""
  // What a check has shown stays with its entry until somebody changes that.
  const states=new Map<string,ReturnType<typeof state>>()
  const set=(item?:Server)=>change(async()=>{
    fresh=await edit(all.map(s=>s.name),item)
    return fresh?"已保存「"+fresh+"」。":""
  })
  async function rows(){
    all=await api<Server[]>("servers.list")
    return all.map(item=>{
      const {name}=item,key=JSON.stringify(item),now=states.get(key)??state(name)
      states.set(key,now)
      const alter=action("修改",()=>set(item)),remove=action("移除",()=>change(async()=>{
        if(!await ask("移除「"+name+"」？","机器人不能再使用它。程序本身不受影响。","移除",true))return ""
        await api("servers.remove",{name})
        return "已移除「"+name+"」。"
      }),"destructive")
      alter.setAttribute("aria-label","修改 "+name);remove.setAttribute("aria-label","移除 "+name)
      const entry=wrap("list-row",row(wrap("row-txt",words(name,"metric"),note([item.command,joined(item.args??[])].filter(Boolean).join(" "))),space(),alter,remove),now.root)
      if(name===fresh){
        // Whoever has just entered it wants to see whether it works.
        const look=()=>entry.scrollIntoView({block:"nearest"})
        fresh="";requestAnimationFrame(look);void now.run().then(look)
      }
      return entry
    })
  }
  return {add:()=>set(),rows}
}
