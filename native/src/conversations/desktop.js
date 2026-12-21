// LabTwin desktop handoff. The desktop chat runs this reviewed program with
// its own built-in tools. Never paste tool output or chat text into a shell.
async function syncChatGPT(tools,folder){
  const list=tools.mcp__codex_app__list_threads
  const read=tools.mcp__codex_app__read_thread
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
  async function control(){
    const cmd="if(Test-Path -LiteralPath 'cancel'){Write-Output 'cancel'}elseif(Test-Path -LiteralPath 'choice.json'){[Console]::Write([IO.File]::ReadAllText((Join-Path (Get-Location) 'choice.json')))}"
    const r=await tools.exec_command({workdir:folder,cmd,max_output_tokens:100000,login:false})
    if(r.exit_code!==0)throw Error("Local selection unavailable")
    const text=r.output.trim()
    if(!text)return null
    if(text==="cancel")return {cancel:true}
    return JSON.parse(text)
  }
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
              if((await control())?.cancel)return 0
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
  async function transcript(item){
    const turns=[],seen=new Set(),ids=new Set()
    let cursor,partial=false
    do{
      const page=await call(read,{threadId:item.id,includeTurns:true,includeOutputs:false,turnLimit:10,itemLimit:100,maxOutputCharsPerItem:20000,...(cursor?{cursor}:{})})
      if(page.thread?.id!==item.id||page.thread.kind!=="chatgpt"||!Array.isArray(page.turns))throw Error("Mismatched conversation")
      if(ms(page.thread.updatedAt)>item.updated+1000&&item.updated>0)throw Error("Conversation changed")
      const batch=[]
      for(const turn of page.turns){
        if(turn.id&&ids.has(turn.id))continue
        if(turn.id)ids.add(turn.id)
        const messages=[]
        if(turn.nextItemCursor||turn.hasMoreItems||turn.itemsTruncated)partial=true
        for(const x of turn.items??[]){
          if(x.type==="userMessage"){
            for(const p of x.content??[])if(p.type==="text"&&typeof p.text==="string"&&p.text.trim()){
              messages.push(["user",p.text])
              if(p.truncated)partial=true
            }
          }else if(x.type==="agentMessage"&&(!x.phase||x.phase==="final_answer"||x.phase==="finalAnswer"||x.phase==="final")&&typeof x.text==="string"&&x.text.trim()){
            messages.push(["assistant",x.text])
            if(x.truncated)partial=true
          }
        }
        batch.push(messages)
      }
      if(page.page?.order==="newest_first")turns.unshift(...batch.reverse())
      else turns.push(...batch)
      cursor=page.page?.nextCursor
      if(page.page?.hasMore&&!cursor||cursor&&seen.has(cursor))throw Error("Incomplete page")
      if(cursor)seen.add(cursor)
    }while(cursor)
    if(!turns.flat().length)throw Error("No visible text")
    return {messages:turns.flat(),partial}
  }
  try{
    if(!list||!read)throw Error("No desktop tools")
    let selection=await control(),count=0
    if(!selection){
      count=await catalog()
      if(!count)return {count}
      const end=Date.now()+600000
      while(!selection&&Date.now()<end){
        await new Promise(r=>setTimeout(r,2000))
        selection=await control()
      }
    }
    if(!selection||selection.cancel){
      await write("closed.json",{closed:true})
      return {count,closed:true}
    }
    if(!Array.isArray(selection.items)||!selection.items.every(e=>idOk(e.id)&&typeof e.updated==="number"))throw Error("Invalid selection")
    let done=0
    for(const item of selection.items){
      if((await control())?.cancel)return {count,closed:true}
      const payload=await transcript(item)
      await write("response-"+done+".json",{id:item.id,...payload})
      done++
    }
    await write("done.json",{count:done})
    return {count,selected:done}
  }catch{
    await write("failed.json",{failed:true})
    return {failed:true}
  }
}
