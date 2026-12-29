// The tests by name. Each one stands alone, so run the one or two that cover a change. Nothing here runs them all.
//   node tools/verify.mjs                      looks at the finished program, starts its self-test and writes the proof that package.ps1 asks for
//   node tools/verify.mjs --list               the names, what each one shows and how long it takes
//   node tools/verify.mjs test_robot test_room these two, one after the other
//   node tools/verify.mjs --desk               the same as the name desk
// LABTWIN_PYTHON: a Python with the packages. LABRELAY_CLAUDE_TEST: the Claude Code of this PC.
import {execFileSync} from 'node:child_process'
import {createHash} from 'node:crypto'
import {readFileSync,writeFileSync,mkdtempSync,rmSync} from 'node:fs'
import {dirname,resolve,join} from 'node:path'
import {tmpdir} from 'node:os'
import {fileURLToPath} from 'node:url'
const repo=resolve(dirname(fileURLToPath(import.meta.url)),'..')
process.chdir(repo)
const exe=resolve(process.env.LABRELAY_STAGE_DIR||'dist/public','LabTwin.exe')
const claude=process.env.LABRELAY_CLAUDE_TEST||''
const tests={
  'The robot, without Docker, a network or a model. Python with websockets, requests, markdown-it-py and pillow':{
    test_feishu:['11 s','what Feishu gets and gives, a scan, the permissions, against a made-up Feishu'],
    test_rights:['2 s','who may read and do what in Feishu, and the ways round that'],
    test_robot:['13 s','one message, one card, one answer; words, stop, files, many at once'],
    test_breaks:['15 s','a kill, a restart, a lost link to Feishu, the program or the model, damaged files, and the inbox of 1.7.13'],
    test_room:['12 s','groups: when it speaks, and what it knows of the talk'],
    test_knowledge:['4 s','the shared experience: what is kept, and what comes over from 1.7.13'],
    test_cards:['1 s','tables, formulas and long answers'],
    test_desk:['1 s','the way to the model, turns of Claude Code, the tools for the PC'],
    test_roster:['1 s','names of people and groups for the window'],
    test_image:['1 s','what the image is made of'],
  },
  'The page of the window in a browser. Python with playwright, after node tools/ui.mjs':{
    render:['12 s','layout'],
    update:['27 s','one click updates everything'],
    notebook:['51 s','chapters, chats, what a robot gets of them'],
    feishu_invite:['5 s','the invitation of a team'],
  },
  'The finished program with the real Codex and Claude Code, whose model is scripted':{
    scripted:['3 s','both answer for a robot, without private notes and without a tool that touches the PC',exe],
    local_codex:['2 s','Codex sets a robot up: plan, command, question, report',exe],
    local_claude:['3 s','the same with Claude Code',exe,claude],
    bridge_e2e:['1 s','the pipe between that assistant and the window','--exe',exe],
    'desktop_reader.mjs':['23 s','chats out of the desktop program of Codex'],
  },
  'The real window on a desktop that nobody sees. Only on the PC that builds the Windows version':{
    window_probe:['15 s','title bar, size, two windows',exe],
    journey:['22 s','an assistant sets a robot up, is stopped and goes on'],
    chooser:['16 s','choice of the client, its model and effort'],
    study:['14 s','memories and pasted notebooks become chapters, which a robot gets','claude','--all'],
    'study:chats':['19 s','of the chats only the chosen ones are read','claude'],
  },
  'By hand, with Docker':{
    desk:['12 s','one conversation in a real container with the real Claude Code, whose model is scripted'],
  },
}
const all=Object.assign({},...Object.values(tests)),names=process.argv.slice(2).map(a=>a==='--desk'?'desk':a)
const run=(program,args,more={})=>execFileSync(program,args,{stdio:'inherit',windowsHide:true,...more})
if(names[0]==='--list'){
  for(const [about,some] of Object.entries(tests)){
    console.log('\n'+about)
    for(const [name,[time,what]] of Object.entries(some))console.log('  '+name.padEnd(19)+time.padEnd(6)+what)
  }
}else if(names.length){
  const unknown=names.filter(n=>!all[n])
  if(unknown.length)throw Error('Not in the list: '+unknown.join(', '))
  for(const name of names){
    const args=all[name].slice(2),file='tests/'+name.split(':')[0]
    if(args.includes(''))throw Error('Set LABRELAY_CLAUDE_TEST to the Claude Code of this PC')
    if(name.endsWith('.mjs'))run(process.execPath,[file,...args])
    else run(process.env.LABTWIN_PYTHON||'python',['-B','-u',file+'.py',...args])
  }
}else{
  if(JSON.parse(run(exe,['--image-info'],{stdio:'pipe',encoding:'utf8'})).teamInvite!==false||readFileSync(exe).includes('LT.TeamInvite.v1'))
    throw Error('Refusing to verify a private invitation for publication')
  const work=mkdtempSync(join(tmpdir(),'labtwin-self-test-'))
  try{run(exe,['--self-test'],{timeout:45000,env:{...process.env,TEMP:work,TMP:work}})}
  finally{try{rmSync(work,{recursive:true,force:true,maxRetries:12,retryDelay:450})}catch{console.warn('Windows is still using the folder of the self-test: '+work)}}
  const proof='LabTwin.exe SHA-256 '+createHash('sha256').update(readFileSync(exe)).digest('hex')
  writeFileSync('build/verified-exe.sha256',proof+'\n')
  console.log(proof)
}
