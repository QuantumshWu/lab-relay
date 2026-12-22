// Run from an authorized Codex desktop session. Keep the same desktop reader across consecutive studies.
// The client provides its own read_thread tool. Never read a profile or login.
async function serveLabTwin(tools,windowPid) {
  if(!Number.isSafeInteger(windowPid)||windowPid<=0)throw Error("Missing LabTwin window")
  const list=tools.mcp__codex_app__list_threads,projects=tools.mcp__codex_app__list_projects
  const read=tools.mcp__codex_app__read_thread
  if(!read)throw Error("This Codex client does not expose read_thread")
  const run=async cmd=>{
    const r=await tools.exec_command({cmd:"$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.Encoding]::UTF8;$root=Join-Path $env:LOCALAPPDATA 'LabTwin\\DesktopChats';"+cmd,login:false,max_output_tokens:100000})
    if(r.exit_code!==0)throw Error("LabTwin exchange failed")
    return r.output.trim()
  }
  const {id,folder}=JSON.parse(await run(String.raw`$null=New-Item -Path $root -ItemType Directory -Force;[pscustomobject]@{id=[Guid]::NewGuid().ToString('N');folder=$root}|ConvertTo-Json -Compress`))
  const root=folder.replaceAll("\\","/")
  if(!/^[A-Za-z]:\/[^"'\r\n]+\/LabTwin\/DesktopChats$/.test(root)||!/^[a-f0-9]{32}$/.test(id))throw Error("Bad local directory")
  const put=async(name,payload)=>{
    const line=JSON.stringify(payload).replace(/\u2028/g,"\\u2028").replace(/\u2029/g,"\\u2029")
    const r=await tools.apply_patch("*** Begin Patch\n*** Add File: "+root+"/"+name+"\n+"+line+"\n*** End Patch")
    if(r?.isError||typeof r==="string"&&/failed|error/i.test(r))throw Error("Exchange failed")
  }
  const owner="if((Get-Content -LiteralPath (Join-Path $root 'reader.json') -Raw|ConvertFrom-Json).id -ne '"+id+"'){throw 'Another session'};"
  const pulse=owner+"(Get-Item -LiteralPath (Join-Path $root 'reader.json')).LastWriteTimeUtc=[DateTime]::UtcNow;"
  const ok=x=>typeof x==="string"&&/^[a-zA-Z0-9_-]{1,160}$/.test(x)
  const pause=()=>new Promise(r=>setTimeout(r,850))
  const active="$p=Get-Process -Id "+windowPid+" -ErrorAction SilentlyContinue;if(!$p){[Console]::Write('closed');exit 0};"
  const aliveWindow=async()=>await run(pulse+active+"[Console]::Write('open')")==="open"
  async function nextRequest(first){
    return run("$until=[DateTime]::UtcNow.AddSeconds(8);while([DateTime]::UtcNow -lt $until){"+active+pulse+
      "$s=Join-Path $root 'sync-request.json';if((Test-Path -LiteralPath $s) -and (Get-Content $s -Raw|ConvertFrom-Json).reader -eq '"+id+"'){Remove-Item -LiteralPath $s;[Console]::Write('sync');exit 0};"+
      (first?"if(!(Test-Path -LiteralPath (Join-Path $root 'index.json'))){[Console]::Write('sync');exit 0};":"")+
      "foreach($file in (Get-ChildItem -LiteralPath $root -File -Filter 'request-"+windowPid+"-*.json')){if(!$file.Exists){continue};$s=Get-Content -Raw -Encoding utf8 -LiteralPath $file.FullName;$req=$s|ConvertFrom-Json;if($req.reader -eq '"+id+"' -and $file.Name -ceq ('request-'+$req.key+'.json')){[Console]::Write($s);exit 0}};Start-Sleep -Milliseconds 450};exit 0")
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
            if(!await aliveWindow())throw Error("Window closed")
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
    if(partial&&entries.length===0)throw Error("No catalog")
    await put("catalog-"+id+".tmp",{entries,partial})
    await run(pulse+"Move-Item -LiteralPath (Join-Path $root 'catalog-"+id+".tmp') -Destination (Join-Path $root 'index.json') -Force")
    return entries.length
  }

  await run("[IO.File]::WriteAllText((Join-Path $root 'reader.json'),'{\"id\":\""+id+"\",\"pid\":"+windowPid+"}')")
  const handled=new Set()
  let total=0
  try{
    let first=true
    while(true){
      const raw=await nextRequest(first)
      first=false
      if(raw==="closed")break
      if(raw==="sync"){
        if(list)try{await catalog()}catch{if(typeof notify==="function")notify("ChatGPT 标题同步未完成，保留原目录。")}
        continue
      }
      let key="",count=0
      let order
      if(!raw){await pause();continue}
      order=JSON.parse(raw)
      if(handled.has(order.key)){await pause();continue}
      try{
    if(order.reader!==id||!/^\d+-\d+$/.test(order.key)||!Array.isArray(order.items)||!order.items.length||!order.items.every(x=>ok(x.id)))throw Error("Invalid selection")
    key=order.key
    const alive=pulse+"if(!(Test-Path -LiteralPath (Join-Path $root 'request-"+key+".json'))){throw 'Cancelled'};"
    if(!order.key.startsWith(String(windowPid)+"-"))throw Error("Wrong window")
    for(const item of order.items){
      let body
      try{
      let cursor
      const turns=[],seen=new Set()
      do{
        await run(alive)
        if(seen.has(cursor))throw Error("Repeated history page")
        seen.add(cursor)
        const r=await read({threadId:item.id,includeTurns:true,includeOutputs:false,turnLimit:10,itemLimit:100,maxOutputCharsPerItem:20000,...(cursor?{cursor}:{})})
        if(r.isError)throw Error("Thread unavailable")
        const d=r.structuredContent??JSON.parse(r.content.find(x=>x.type==="text").text)
        if(d.thread?.id!==item.id||d.thread.kind!=="chatgpt"||d.page?.nextItemCursor)throw Error("Incomplete conversation")
        turns.push(...(d.page?.order==="oldest_first"?[...d.turns].reverse():d.turns))
        cursor=d.page?.nextCursor||d.nextCursor
        if(d.page?.hasMore&&!cursor)throw Error("Missing page")
      }while(cursor)
      const mapping={}
      let parent=null,seq=0
      for(const t of turns.reverse())for(const m of t.items||[]){
        const user=m.type==="userMessage"
        if(!user&&(m.type!=="agentMessage"||m.phase==="commentary"))continue
        if(m.isHidden||m.hidden)continue
        const visible=p=>typeof p==="string"?p:(p&&["text","input_text","output_text"].includes(p.type)&&typeof p.text==="string"?p.text:"")
        const content=Array.isArray(m.content)?m.content.map(visible).filter(Boolean).join("\n"):visible(m.content)
        const text=user?(content||m.text):(m.text||content)
        if(typeof text!=="string"||!text.trim())continue
        if(m.truncated||m.textTruncated||m.contentTruncated||text.length===20000)throw Error("Incomplete message")
        const n=String(++seq)
        mapping[n]={parent,message:{author:{role:user?"user":"assistant"},content:{content_type:"text",parts:[text]}}}
        parent=n
      }
      if(!parent)throw Error("No visible messages")
      body=JSON.stringify({conversation_id:item.id,current_node:parent,mapping})
      }catch(e){
        if(e?.message==="LabTwin exchange failed")throw e
        const reason=e?.message==="No visible messages"?"empty":/Incomplete|page/.test(e?.message||"")?"partial":"unavailable"
        body=JSON.stringify({conversation_id:item.id,mapping:{},labtwin_unavailable:reason})
      }
      for(let i=0;i<body.length;){
        await run(alive)
        let end=Math.min(i+45000,body.length)
        if(end<body.length&&/[\ud800-\udbff]/.test(body[end-1]))end--
        const part="piece-"+key+".tmp"
        await put(part,body.slice(i,end))
        await run(alive+"$p=Join-Path $root '"+part+"';$s=Get-Content -LiteralPath $p -Encoding utf8 -Raw|ConvertFrom-Json;[IO.File]::AppendAllText((Join-Path $root 'stream-"+key+".tmp'),$s);Remove-Item -LiteralPath $p")
        i=end
      }
      count++
      if(count<order.items.length)await run(alive+"[IO.File]::WriteAllText((Join-Path $root 'progress-"+key+".json'),'{\"done\":"+count+"}')")
    }
    await run(alive+"Move-Item -LiteralPath (Join-Path $root 'stream-"+key+".tmp') -Destination (Join-Path $root 'selected-"+key+".json')")
    total+=count
    if(typeof notify==="function")notify({served:count})
      }catch(e){
        if(!key)throw e
        if(await run("Test-Path -LiteralPath (Join-Path $root 'request-"+key+".json')")==="True")await put("failed-"+key+".json",{count})
        if(typeof notify==="function")notify({interrupted:true,count})
      }finally{
        if(key){
          handled.add(key)
          await run(owner+"foreach($n in 'piece-"+key+".tmp','stream-"+key+".tmp'){Remove-Item -LiteralPath (Join-Path $root $n) -Force -ErrorAction SilentlyContinue};exit 0").catch(()=>{})
        }
      }
    }
    return {total}
  }finally{
    await run(owner+"Remove-Item -LiteralPath (Join-Path $root 'reader.json')").catch(()=>{})
  }
}


