import {execFileSync,spawn} from 'node:child_process'
import {createHash} from 'node:crypto'
import {existsSync,readFileSync,writeFileSync,mkdtempSync,rmSync} from 'node:fs'
import {dirname,resolve,join} from 'node:path'
import {tmpdir} from 'node:os'
import {fileURLToPath} from 'node:url'
const repo=resolve(dirname(fileURLToPath(import.meta.url)),'..')
process.chdir(repo)
const file=resolve(process.env.LABRELAY_STAGE_DIR||"dist/public","LabTwin.exe")
const run=(exe,args,opts={})=>execFileSync(exe,args,{stdio:'inherit',windowsHide:true,...opts})
run(process.execPath,['tools/ui.mjs'])
for(const command of ['test','build'])run('pwsh',['-NoProfile','-File','tools/native.ps1',command])
if(JSON.parse(run(file,['--image-info'],{stdio:'pipe',encoding:'utf8'})).teamInvite!==false||
   readFileSync(file).includes('LT.TeamInvite.v1'))throw Error("Refusing to verify a private invitation for publication")
run('python',['-B','tests/runtime_guard.py'])
run('python',['-B','tests/test_image.py'])
run('python',['-B','tests/binding.py'])
run('python',['-B','tests/feishu_link.py'])
run('python',['-B','tests/test_delivery.py'])
run('python',['-B','tests/feishu_office.py'])
run('python',['-B','tests/test_model_parallel.py'])
run('python',['-B','tests/test_live.py'])
run('python',['-B','tests/test_learning.py'])
run('python',['-B','tests/test_roster.py'])
run('python',['-B','tests/bridge_e2e.py','--exe',file])
if(process.argv.includes('--claude-local')){
  if(!process.env.LABRELAY_CLAUDE_TEST)throw Error('Set LABRELAY_CLAUDE_TEST to an installed Claude Code EXE')
  run('python',['-B','tests/local_claude.py',file,process.env.LABRELAY_CLAUDE_TEST])
}
if(process.argv.includes('--codex-local')){
  run('python',['-B','tests/local_codex.py',file])
  run('python',['-B','tests/model_client.py',file])
}
const work=mkdtempSync(join(tmpdir(),'labrelay-ci-'))
try{
  run(file,['--self-test'],{timeout:45000,env:{...process.env,TEMP:work,TMP:work}})
  console.log('PASS: packaged WebView2 + native IPC / two isolated instances / knowledge rollback / skill / offline help')
}finally{
  if(dirname(work)===tmpdir() && existsSync(work)) {
    try{rmSync(work,{recursive:true,force:true,maxRetries:12,retryDelay:450})}catch{console.warn("Windows is still using the temporary WebView2 test profile.")}
  }
}
if(process.argv.includes('--ui'))for(const name of ['render','update'])run('python',['-B',`tests/${name}.py`])
if(process.argv.includes('--invite'))run('python',['-B','tests/feishu_invite.py'])
if(process.argv.includes('--window'))run('python',['-B','tests/window_probe.py',file])
// QA copies run on distinct private desktops and disposable Docker projects.
// Bound concurrency on workstations. The default still runs sequentially.
const checks=[]
if(process.argv.includes('--journey')){
  checks.push(['journey'])
  if(process.argv.includes('--claude-local'))checks.push(['chooser'],['study','claude'],['study','claude','--all'])
  if(process.argv.includes('--codex-local'))checks.push(['study','codex',...(process.argv.includes('--desktop')?['--readback']:[])],['study','codex','--all'])
}
if(process.argv.includes('--desktop')){
  checks.push(['study_docs',file],['windows_runtime',file],['pilot'],['pilot','--full'],['quick','manual'],['quick','qr'],['quick','resume'],['quick','upgrade'])
  if(process.env.LABRELAY_CLAUDE_TEST)checks.push(['quick','claude'])
}
async function checkWorker(){
  while(checks.length){
    const [name,...args]=checks.shift()
    const prefix=name==='quick'&&args[0]!=='resume'?args[0]+'-':args[0]==='--full'?'full-':''
    await new Promise((ok,bad)=>{
      const child=spawn('python',['-B','-u','tests/'+name+'.py',...args],{stdio:'inherit',windowsHide:true,
        env:{...process.env,LABRELAY_QA_PREFIX:prefix}})
      child.on('error',bad)
      child.on('exit',code=>code===0?ok():bad(Error([name,...args,code].join(' '))))
    })
  }
}
const results=await Promise.allSettled(Array.from({length:process.argv.includes('--parallel')?3:1},checkWorker))
for(const r of results)if(r.status==='rejected')throw r.reason
const verified="LabTwin.exe SHA-256 "+createHash('sha256').update(readFileSync(file)).digest('hex')
writeFileSync(resolve(repo,"build/verified-exe.sha256"),verified+"\n")
console.log(verified)
