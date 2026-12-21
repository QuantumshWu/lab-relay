// Exercise the exact packaged desktop handoff with synthetic desktop tools.
import {readFileSync,existsSync,writeFileSync,renameSync,readdirSync} from "node:fs"
import {resolve,join} from "node:path"
import {fileURLToPath} from "node:url"
import {createHash} from "node:crypto"
import assert from "node:assert/strict"
const base=resolve(process.argv[2])
const bridge=readFileSync(fileURLToPath(new URL("../native/src/conversations/desktop.js",import.meta.url)),"utf8")
const group=join(base,"LOCALAPPDATA","LabTwin","DesktopChats")
const start=Date.now()
let dir
while(!dir&&Date.now()-start<45000){
  if(existsSync(group))for(const name of readdirSync(group)){
    if(/^sync-[0-9a-f]+$/.test(name)&&existsSync(join(group,name,"sync.js")))dir=join(group,name)
  }
  if(!dir)await new Promise(r=>setTimeout(r,100))
}
assert(dir)
const script=readFileSync(join(dir,"sync.js"),"utf8")
assert(script.startsWith(bridge))
const embedded=JSON.parse(script.trimEnd().split("text(await syncChatGPT(tools,").at(-1).slice(0,-2))
assert.equal(resolve(embedded),dir)
let pages=0,reads=0
const row=(id,title)=>({id,kind:"chatgpt",title,updatedAt:1720061200,isWork:id==="wanted",summary:"UNSELECTED_SUMMARY"})
const tools={
  mcp__codex_app__list_projects:async()=>({structuredContent:{projects:[{projectId:"sample",projectKind:"chatgpt",label:"实验室"}]}}),
  mcp__codex_app__list_threads:async a=>{
    assert.equal(a.mode,"history");assert.equal(a.source,"chatgpt");pages++
    const threads=a.projectId?[row("wanted","桌面端实验笔记")]:a.archived?[row("closed","归档的桌面对话")]:
      a.cursor?[row("wanted","桌面端实验笔记")]:Array.from({length:95},(_,i)=>row("extra"+i,"普通对话 "+i))
    return {content:[{type:"text",text:JSON.stringify({threads,nextCursor:!a.projectId&&!a.archived&&!a.cursor?"next":null})}]}
  },
  mcp__codex_app__read_thread:async a=>{
    assert(existsSync(join(dir,"choice.json")));assert.equal(a.threadId,"wanted");assert.equal(a.includeOutputs,false)
    reads++
    const messages=a.cursor?[{type:"userMessage",content:[{type:"text",text:"DESKTOP_QUESTION"}]}]:
      [{type:"commandExecution",command:"NO_COMMAND"},{type:"reasoning",text:"NO_REASONING"},{type:"agentMessage",text:"DESKTOP_ANSWER"}]
    return {structuredContent:{thread:row("wanted","桌面端实验笔记"),page:{order:"newest_first",hasMore:!a.cursor,nextCursor:a.cursor?null:"p2"},turns:[{id:String(reads),items:messages}]}}
  },
  exec_command:async({workdir})=>{
    assert.equal(resolve(workdir),dir)
    const choice=join(dir,"choice.json")
    return {exit_code:0,output:existsSync(choice)?readFileSync(choice,"utf8"):""}
  },
  apply_patch:async patch=>{
    const [begin,cmd,data,done]=patch.split("\n")
    const f=cmd.slice("*** Add File: ".length)
    assert.equal(begin,"*** Begin Patch");assert.equal(done,"*** End Patch")
    assert(f.startsWith(dir.replaceAll("\\","/")+"/")&&/\/(?:catalog|done|response-\d+|progress)\.json$/.test(f))
    assert(!data.includes("UNSELECTED_SUMMARY"))
    writeFileSync(f+".tmp",data.slice(1));renameSync(f+".tmp",f)
    return {}
  }
}
const sync=Function(bridge+"\nreturn syncChatGPT")()
const result=await sync(tools,embedded)
assert.equal(result.count,97)
assert.equal(result.selected,1);assert.equal(pages,5);assert.equal(reads,2)
console.log("PASS: desktop history pagination and projects, title-only index, confirmed thread only, both transcript pages",createHash("sha256").update(bridge).digest("hex").slice(0,10))
