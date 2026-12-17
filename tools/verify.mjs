import {execFileSync} from 'node:child_process'
import {createHash} from 'node:crypto'
import {existsSync,readFileSync,mkdtempSync,rmSync} from 'node:fs'
import {dirname,resolve,join} from 'node:path'
import {tmpdir} from 'node:os'
import {fileURLToPath} from 'node:url'
const repo=resolve(dirname(fileURLToPath(import.meta.url)),'..')
process.chdir(repo)
const run=(exe,args,opts={})=>execFileSync(exe,args,{stdio:'inherit',windowsHide:true,...opts})
run(process.execPath,['tools/ui.mjs'])
for(const command of ['test','build'])run('pwsh',['-NoProfile','-File','tools/native.ps1',command])
run('python',['-B','tests/runtime_guard.py'])
run('python',['-B','tests/binding.py'])
run('python',['-B','tests/feishu_link.py'])
run('python',['-B','tests/bridge_e2e.py'])
if(process.argv.includes('--claude-local')){
  if(!process.env.LABRELAY_CLAUDE_TEST)throw Error('Set LABRELAY_CLAUDE_TEST to an installed Claude Code EXE')
  run('python',['-B','tests/local_claude.py','dist/LabRelay.exe',process.env.LABRELAY_CLAUDE_TEST])
}
if(process.argv.includes('--codex-local')){
  run('python',['-B','tests/local_codex.py'])
  run('python',['-B','tests/model_client.py','dist/LabRelay.exe'])
}
const work=mkdtempSync(join(tmpdir(),'labrelay-ci-'))
const file=resolve("dist/LabRelay.exe")
try{
  run(file,['--self-test'],{timeout:45000,env:{...process.env,TEMP:work,TMP:work}})
  console.log('PASS: packaged WebView2 + native IPC / two isolated instances / knowledge rollback / skill / offline help')
}finally{
  if(dirname(work)===tmpdir() && existsSync(work)) {
    try{rmSync(work,{recursive:true,force:true,maxRetries:12,retryDelay:450})}catch{console.warn("Windows is still using the temporary WebView2 test profile.")}
  }
}
if(process.argv.includes('--ui'))run('python',['-B','tests/render.py'])
if(process.argv.includes('--window'))run('python',['-B','tests/window_probe.py',file])
if(process.argv.includes('--journey'))run('python',['-B','-u','tests/journey.py'])
if(process.argv.includes('--desktop')){
  run('python',['-B','-u','tests/windows_runtime.py',file])
  run('python',['-B','-u','tests/pilot.py'])
  run('python',['-B','-u','tests/quick.py'])
}
console.log("LabRelay.exe SHA-256",createHash('sha256').update(readFileSync(file)).digest('hex'))
