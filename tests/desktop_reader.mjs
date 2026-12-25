// The desktop chat reader (tools/desktop-codex.js) with stand-in tools of the Codex app and the real shell of this system.
import {readFileSync,writeFileSync,mkdtempSync,existsSync,rmSync,mkdirSync,readdirSync,statSync,utimesSync} from "node:fs"
import {tmpdir} from "node:os"
import {join} from "node:path"
import {spawn} from "node:child_process"
import assert from "node:assert"
const mac=process.platform==="darwin",home=mkdtempSync(join(tmpdir(),"labtwin-reader-"))
const env={...process.env,...mac?{HOME:home}:{LOCALAPPDATA:home}}
const root=mac?join(home,"Library/Application Support/LabTwin/DesktopChats"):join(home,"LabTwin","DesktopChats")
const waiting=spawn(process.execPath,["-e","setTimeout(()=>{},120000)"],{stdio:"ignore"})
const text="他说：\"先关光\"\n再关磁场 C:\\x $HOME `a` %s 'q' \u2028 😀 "+"温度".repeat(30000)+" 结尾空格 "
const say=o=>({structuredContent:o})
const calls=[]
const tools={
  exec_command:({cmd})=>new Promise(done=>{
    const p=mac?spawn("/bin/zsh",["-c",cmd],{env}):spawn("powershell.exe",["-NoProfile","-Command",cmd],{env,windowsHide:true})
    let out="",err="";p.stdout.setEncoding("utf8").on("data",d=>out+=d);p.stderr.on("data",d=>err+=d)
    p.on("close",code=>{if(code)calls.push([code,cmd.slice(0,300),err.slice(0,300)]);done({exit_code:code,output:out})})
  }),
  apply_patch:async patch=>{
    const m=/^\*\*\* Begin Patch\n\*\*\* Add File: (.*)\n([\s\S]*)\n\*\*\* End Patch$/.exec(patch);assert(m)
    const lines=m[2].split("\n");assert(lines.every(l=>l.startsWith("+")));writeFileSync(m[1],lines.map(l=>l.slice(1)+"\n").join(""));return "Done!"
  },
  mcp__codex_app__list_threads:async({archived,cursor})=>say(archived?{threads:[]}:cursor?{threads:[{id:"b2",title:"第二个",updatedAt:1766600000}]}:{threads:[{id:"a1",title:"第一个 'x'",updatedAt:1766600001}],nextCursor:"n"}),
  mcp__codex_app__list_projects:async()=>say({projects:[]}),
  mcp__codex_app__read_thread:async({threadId})=>{
    if(threadId==="b2")return say({thread:{id:"b2",kind:"chatgpt"},turns:[]})
    return say({thread:{id:"a1",kind:"chatgpt"},turns:[{items:[{type:"userMessage",content:[{type:"text",text:"怎么做？"}]},{type:"agentMessage",text}]}]})
  }
}
globalThis.notify=()=>{}
const serve=new Function("tools","pid","mac",readFileSync(new URL("../tools/desktop-codex.js",import.meta.url),"utf8")+"\nreturn serveLabTwin(tools,pid,mac)")
const until=async f=>{for(let n=0;n<600;n++){try{const v=f();if(v)return v}catch{}await new Promise(r=>setTimeout(r,100))}throw Error("timeout "+JSON.stringify(calls)+readdirSync(root))}
const json=name=>JSON.parse(readFileSync(join(root,name),"utf8").replace(/^\ufeff/,""))
try{
  const end=serve(tools,waiting.pid,mac)
  const reader=(await until(()=>json("reader.json"))).id
  assert.deepEqual((await until(()=>json("index.json"))).entries.map(e=>e.id),["a1","b2"])
  const key=waiting.pid+"-1"
  const old=new Date(Date.now()-60000);utimesSync(join(root,"reader.json"),old,old)
  writeFileSync(join(root,`request-${key}.json`),JSON.stringify({reader,key,items:[{id:"a1"},{id:"b2"}]}))
  // One JSON text after the other, as the window reads them.
  const raw=await until(()=>existsSync(join(root,`selected-${key}.json`))&&readFileSync(join(root,`selected-${key}.json`),"utf8"))
  const cut=raw.indexOf('{"conversation_id":"b2"'),[a,b]=[raw.slice(0,cut),raw.slice(cut)].map(JSON.parse)
  assert.equal(a.mapping["2"].message.content.parts[0],text);assert.equal(b.labtwin_unavailable,"empty")
  assert(Date.now()-statSync(join(root,"reader.json")).mtimeMs<30000)
  rmSync(join(root,`request-${key}.json`))
  const before=statSync(join(root,"index.json")).mtimeMs
  writeFileSync(join(root,"sync-request.json"),JSON.stringify({reader}))
  await until(()=>statSync(join(root,"index.json")).mtimeMs>before&&!existsSync(join(root,"sync-request.json")))
  // The window takes a request back at any moment, also between finding and reading it.
  const pause=ms=>new Promise(r=>setTimeout(r,ms))
  let gone;end.catch(e=>gone=e)
  for(let n=0;n<600&&!gone;n++){
    const key=waiting.pid+"-"+(100+n),name=join(root,`request-${key}.json`)
    writeFileSync(name,JSON.stringify({reader,key,items:[{id:"a1"}]}));await pause(n%25)
    await until(()=>{rmSync(name);return true})
  }
  waiting.kill()
  assert.deepEqual(await end,{total:2})
  console.log("ok",readdirSync(root).sort().join(" "),JSON.stringify(calls))
}catch(e){console.log("failed:",e);process.exitCode=1}
finally{waiting.kill();await new Promise(r=>setTimeout(r,1500));rmSync(home,{recursive:true,force:true,maxRetries:40,retryDelay:100})}
