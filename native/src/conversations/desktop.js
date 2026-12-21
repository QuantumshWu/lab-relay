// LabTwin desktop handoff. The desktop chat runs this reviewed program with
// its own built-in tools. Never paste tool output or chat text into a shell.
async function syncChatGPT(tools,folder){
  const list=tools.mcp__codex_app__list_threads
  const projects=tools.mcp__codex_app__list_projects
  const windows=folder.replaceAll("\\","/")
  if(!/^[A-Za-z]:\/[^"\r\n]*\/LabTwin\/DesktopChats\/sync-[0-9a-f]+$/.test(windows)||windows.split("/").includes(".."))throw Error("Invalid exchange folder")
  const file=name=>windows+"/"+name
  async function write(name,value){
    const line=JSON.stringify(value).replace(/\u2028/g,"\\u2028").replace(/\u2029/g,"\\u2029")
    const result=await tools.apply_patch("*** Begin Patch\n*** Add File: "+file(name)+"\n+"+line+"\n*** End Patch")
    if(result?.isError)throw Error("Write failed")
  }
  async function call(method,params){
    const r=await method(params)
    if(r?.isError)throw Error("Desktop lookup failed")
    return r.structuredContent??JSON.parse(r.content.find(x=>x.type==="text").text)
  }
  const idOk=id=>typeof id==="string"&&/^[a-zA-Z0-9_-]{1,160}$/.test(id)
  const ms=t=>Math.floor(Number(t)>1e11?Number(t):1000*Number(t))||0
  async function catalog(){
    const result=new Map(),groups=new Map()
    let partial=0
    if(projects){
      try{
        for(const p of (await call(projects,{})).projects??[]){
          if(idOk(p.projectId)&&/chatgpt|private/i.test(p.projectKind||""))groups.set(p.projectId,String(p.label||"").slice(0,100))
        }
      }catch{partial++}
    }
    for(const projectId of [undefined,...groups.keys()]){
      for(const archived of [false,true]){
        let cursor
        const seen=new Set()
        try{
          do{
            const page=await call(list,{mode:"history",source:"chatgpt",limit:50,archived,...(projectId?{projectId}:{}),...(cursor?{cursor}:{})})
            if(!Array.isArray(page.threads))throw Error("History unavailable")
            for(const t of page.threads){
              if(!idOk(t.id)||t.kind&&t.kind!=="chatgpt")continue
              const prior=result.get(t.id)
              const project=groups.get(t.projectId??projectId)||prior?.project||""
              const info={id:t.id,title:String(t.title||"").slice(0,240),updated:ms(t.updatedAt??t.createdAt),project,archived,work:!!t.isWork}
              if(!prior||info.updated>prior.updated)result.set(t.id,info)
              else if(project)prior.project=project
            }
            if(result.size&&result.size%250===0){
              const probe=await tools.exec_command({workdir:folder,cmd:"Test-Path -LiteralPath 'cancel'",login:false})
              if(probe.output.trim()==="True")return 0
              await write("progress.json",{count:result.size})
            }
            cursor=page.nextCursor
            if(cursor&&seen.has(cursor))throw Error("Repeated page")
            if(cursor)seen.add(cursor)
          }while(cursor)
        }catch{
          if(!result.size&&!projectId&&!archived)throw Error("ChatGPT not connected")
          partial++
        }
      }
    }
    const entries=[...result.values()]
    await write("catalog.json",{entries,partial})
    return entries.length
  }
  try{
    if(!list)throw Error("No desktop directory")
    return {count:await catalog()}
  }catch{
    await write("failed.json",{failed:true})
    return {failed:true}
  }
}
