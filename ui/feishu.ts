import qr from "qrcode-generator"
import {el,info,note,words,wrap} from "./view.js"

export type Invitation={name:string;url:string;expires:string;phone?:string}

function code(value:string,alt:string,kind:"organization"|"application"|"permission"){
  // The list of permissions makes a long address. The lowest correction keeps the squares large, nothing covers a screen.
  const matrix=qr(0,"L")
  matrix.addData(value)
  matrix.make()
  const image=el("img","qr-code "+kind+"-qr")
  image.alt=alt
  image.draggable=false
  image.style.setProperty("--squares",String(matrix.getModuleCount()+8))
  // Four quiet modules on every edge. Render locally, without a QR service.
  image.src=matrix.createDataURL(6,24)
  return image
}

function checkInvitation(invite:Invitation){
  const {name,url,expires,phone}=invite
  if(!name||name.length>64||!/^https:\/\/[a-z0-9][a-z0-9-]{0,62}\.feishu\.cn\/invite\/[A-Za-z0-9_-]{1,128}\?[!-~]{1,768}$/.test(url))return false
  const address=new URL(url)
  const query=address.searchParams
  if(address.hash||url.includes("\\")||query.size!==2||query.get("join")!=="1"||query.get("team_name")!==name)return false
  if(phone&&!/^\+[1-9]\d{0,3}$/.test(phone))return false
  const day=new Date(expires+"T00:00:00Z")
  return /^\d{4}-\d\d-\d\d$/.test(expires)&&Number.isFinite(+day)&&day.toISOString().slice(0,10)===expires
}

function panel(title:string,...items:HTMLElement[]){
  const copy=wrap("vbox feishu-copy",el("h1","question",title),...items)
  return wrap("feishu-connect",copy)
}

export function joinPanel(invite:Invitation|undefined,permissions:HTMLElement){
  if(!invite)return panel("连接飞书",
    words("请在手机飞书里切换到要部署机器人的机构。"),
    note("新建机器人需要扫码授权。已有应用可以直接复用。"),permissions)
  function unavailable(message:string){
    return panel("加入飞书机构",info(message,true),
      note("已加入的同学切换到对应机构后即可继续。"),permissions)
  }
  try{
    if(!checkInvitation(invite))throw Error()
    const {name,url,expires,phone}=invite
    const end=Date.parse(expires+"T00:00:00+08:00")
    const expired=()=>unavailable(name+" 的邀请已于 "+expires+" 失效。请联系管理员获取新邀请。")
    if(Date.now()>=end)return expired()
    const guidance=phone?"仅限 "+phone+" 手机号 · ":""
    const result=panel("加入 "+name,
      words("新成员请用飞书扫码，已加入可跳过。"),
      note(guidance+expires+" 失效"),
      words("切换到 "+name+"，点「我已加入，继续」。"),permissions)
    result.prepend(code(url,"加入 "+name+" 的飞书机构邀请二维码","organization"))
    // A window can stay open during a pending membership request.
    const update=()=>{
      if(!result.isConnected)return
      if(Date.now()>=end){result.replaceWith(expired());return}
      window.setTimeout(update,Math.min(60_000,Math.max(1,end-Date.now())))
    }
    queueMicrotask(update)
    return result
  }catch{
    return unavailable("未能读取机构邀请。需要加入时，请向管理员索取新邀请。")
  }
}

export function applicationPanel(value:string,organization?:string){
  try{
    const url=new URL(value)
    if(url.protocol!=="https:"||!["open.feishu.cn","accounts.feishu.cn"].includes(url.host)||url.username||url.password)throw Error()
    const result=panel("创建飞书机器人",
      words(organization?"切换到 "+organization+"，再用飞书扫码授权。":"请用飞书扫码，核对机构并确认创建应用。"),
      note("需要的权限已经选好，会一起开通。在手机上确认后，这里会自动继续。"))
    result.prepend(code(value,"飞书新应用授权二维码","application"))
    return result
  }catch{
    return panel("创建飞书机器人",info("无法显示飞书授权码，请先停止任务并核对应用状态。",true))
  }
}

/** What a robot still lacks. The phone that created it has the right account, whoever is signed in to the browser of this computer. */
export function permissionPanel(value:string,title:string,...items:HTMLElement[]){
  const result=panel(title,...items)
  result.prepend(code(value,"飞书权限申请二维码","permission"))
  return result
}
