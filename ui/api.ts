export type Instance={id:string;feishuName?:string;name:string;avatar:string;domain:string;scope:string;notes:string;version:number;users:string[];appReady:boolean;permitted:boolean;refused?:string|null;canRollback:boolean;configReadable:boolean;runtimeCurrent:boolean;behind:boolean;newer?:string|null;busy?:boolean;selectedClient?:string;createdAt?:number;memoryCount?:number;skillCount?:number}
export type Skill={title:string;body:string;enabled:boolean}
export type Probe={docker?:string;installed:boolean;engine:boolean;compose:boolean;detail:string}
export type Result={detail:string;running?:boolean;stopped?:boolean;modelOnline?:boolean;workRunning?:boolean;feishu?:"connected"|"connecting"|"disconnected"|"unknown";refused?:string|null}
export type Release={version:string;available:boolean;detail:string;team?:boolean;file?:string;installed?:boolean;path?:string}
type Reply={seq:number;value?:unknown;error?:string}
declare global{
  interface Window {ipc?:{postMessage:(s:string)=>void};deliver:(reply:Reply)=>void;tryClose:()=>void}
  const __VERSION__:string,__IMAGE__:string,__TEMPLATE__:string
}
const pending=new Map<number,{resolve:(v:any)=>void,reject:(e:Error)=>void}>()
let seq=0
window.deliver=reply=>{
  const entry=pending.get(reply.seq)
  if(entry){pending.delete(reply.seq);if(reply.error)entry.reject(new Error(reply.error));else entry.resolve(reply.value)}
}
export function api<T=Result>(op:string,args:object={}):Promise<T>{
  return new Promise((resolve,reject)=>{
    if(!window.ipc) return reject(new Error('请从 LabTwin 打开，浏览器预览不连接本机。'))
    const n=++seq
    const message=JSON.stringify({seq:n,op,args})
    if(new TextEncoder().encode(message).length>16000000)return reject(new Error("文件过大，请分开整理再导入。"))
    pending.set(n,{resolve,reject})
    window.ipc.postMessage(message)
  })
}
export async function smoke(){
  const p={id:"internal-test",name:"自检 A",avatar:"T",domain:"实验",scope:"仅限自检",notes:"这是自检用独立知识正文。"}
  let ok=false
  try{
    if((await api<Instance[]>('list')).length)throw Error("expected isolated workspace")
    const first=await api<Instance>('create',p)
    await api('publish',{...p,version:first.version,notes:"已更新内容"})
    const last=await api<Instance>('rollback',{id:p.id})
    const skill={id:p.id,title:"示例方法",body:"检查前提后回复。",enabled:true}
    await api("skill",skill)
    const [entry]=await api<Skill[]>("skills",{id:p.id})
    const next=await api<Instance>("create",{...p,id:"secondary",name:"仿真助手",notes:"独立实例"})
    const help=await api<{text:string}>("manual",{file:"start.md"})
    const list=await api<Instance[]>("list")
    ok=last.notes.trim()===p.notes.trim()&&last.version===3&&entry?.body===skill.body&&
        list.length===2&&next.notes==="独立实例"&&next.runtimeCurrent&&help.text.includes("LabTwin")&&
        !(await api<Skill[]>("skills",{id:next.id})).length&&!!document.querySelector('#surface')&&document.querySelectorAll('.title-bar').length===1&&!document.querySelector('.header')
  }finally{window.ipc!.postMessage(JSON.stringify({op:'exit',args:{ok}}))}
}
