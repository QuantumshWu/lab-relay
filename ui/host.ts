import {api} from './api.js'
import {action,ask,info,line,link,list,note,row,say,space,status,task,words} from './view.js'

export type HostState={docker?:string;wsl?:boolean;engine:boolean;compose:boolean;installed:boolean;busy?:boolean;rebootRequired?:boolean;next:string;detail:string;wslVersion?:number[]}
export const installLabels:Record<string,string>={wsl_install:'安装 WSL',docker_install:'安装 Docker Desktop',docker_start:'启动 Docker Desktop'}
export const installInfo:Record<string,string>={
  wsl_install:"使用 Windows 官方安装程序准备 WSL，不安装额外 Linux 发行版。可能需要管理员确认或重启。不会自动重启。",
  docker_install:"通过 WinGet 仅为当前 Windows 账户安装 Docker Desktop，使用 WSL 2。请本人阅读并决定是否接受首次使用协议。",
  docker_start:"启动本机 Docker Desktop。首次启动请在官方窗口确认协议，等待 Linux 引擎就绪。"
}
export function hostPage(host:HTMLElement){
  const render=(env:HostState)=>{
    const step=env.next,label=installLabels[step]
    const controls=row(action("重新检查",()=>check()))
    if(label){
      controls.append(space(),action(label,async()=>{
        if(await ask(label+"？",installInfo[step]!,"继续"))await check(step)
      },"primary"))
    }else if(!env.installed&&!env.rebootRequired&&!env.busy)controls.append(link("安装说明","docker"))
    const ready=env.engine&&env.compose
    const state=(ok:boolean)=>status(ok?"就绪":"未就绪",ok?"running":"idle")
    host.replaceChildren(words(ready?"运行环境已就绪":env.rebootRequired?"等待 Windows 重启":"准备运行环境","step-title"),
      info(env.detail,env.next==="manual"),list(
        ...env.wsl===undefined?[]:[line("WSL",env.wslVersion?.join(".")??"",state(env.wsl))],
        line(env.docker??"Docker Desktop","",state(env.installed)),
        line("Linux 引擎与 Compose","",state(ready))
      ),controls)
    if(ready)host.append(note("返回向导，选择已有机器人继续部署。"))
  }
  const check=async(step?:string)=>{
    const text=step?"请查看系统的授权或安装窗口，完成后会重新检测。":"正在检查本机运行环境…"
    host.replaceChildren(note(text))
    try{
      const result=await task(text,()=>step?api<HostState>("prepareEnvironment",{action:step}):api<HostState>("environment"))
      say("");render(result)
    }catch(e){host.replaceChildren(info(String(e),true),row(action("重新检查",()=>check())));say("")}
  }
  void check()
}
