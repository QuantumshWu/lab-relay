import {api} from "./api.js"
import {el,fail,line,link,note,row,space,words,wrap} from "./view.js"
import {ComboBox} from "./zlc/fluent/index.js"
// The headings of the documents.
const pages:Record<string,string>={"start.md":"快速入门","research.md":"使用机器人","agent.md":"机器人和配置助手","knowledge.md":"整理个人研究经验","runtime.md":"接入与边界",
  "workspace.md":"数据在哪里","acceptance.md":"飞书实测","prereqs.md":"准备 Docker","mac.md":"在 Mac 上使用","linux.md":"在 Linux 服务器上使用","docker.md":"排查问题","image.md":"运行镜像","releases.md":"发布与更新","verification.md":"维护者的检查"}
function plain(t:string){return t.replace(/\[([^\]]+)\]\([^)]+\)/g,"$1").replace(/\*\*/g,"").replaceAll(String.fromCharCode(96),"")}
export function guide(host:HTMLElement){
  const box=el("article","manual")
  const m=new ComboBox(v=>void show(String(v)).catch(fail),"帮助主题")
  m.root.setAttribute('aria-label','帮助主题')
  m.setChoices(Object.entries(pages))
  m.value="start.md"
  async function show(file:string){
    const {text}=await api<{text:string}>("manual",{file})
    if(m.value!==file)return
    box.replaceChildren()
    let literal=false
    for(const l of text.split(/\r?\n/)){
      if(l.startsWith(String.fromCharCode(96).repeat(3))){literal=!literal;continue}
      if(!l.trim()||l.match(/^\|\s*[-:]+[| ]/))continue
      if(literal){box.append(el('code','copy',l));continue}
      if(l.startsWith("|")){const fields=l.split("|").slice(1,-1).map(x=>plain(x.trim()));box.append(line(fields[0]??"",fields.slice(1).join(" · ")));continue}
      if(l.startsWith("#"))box.append(el('h3','',plain(l.replace(/^#+\s*/,''))))
      else box.append(words(plain(l)))
    }
    host.scrollTop=0
  }
  host.replaceChildren(row(m.root,space(),link("飞书后台","feishu"),link("Docker 安装说明","docker")),box)
  void show("start.md").catch(fail)
}
