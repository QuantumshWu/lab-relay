import {mountChrome} from "./chrome.js"
import {frame} from "./zlc/fluent/index.js"
import {smoke} from "./api.js"
import {fail,strip} from "./view.js"
import {AgentPanel} from "./agent.js"

mountChrome()
const surface=frame()
surface.id="surface"
document.querySelector("#app")!.append(surface,strip.root)
const chat=new AgentPanel(surface)
window.tryClose=async()=>{
  if(await chat.close())window.ipc?.postMessage(JSON.stringify({op:"exit",args:{ok:true}}))
}
window.addEventListener("keydown",e=>{
  if(e.key==="F5"||(e.ctrlKey||e.metaKey)&&["r","p"].includes(e.key.toLowerCase()))e.preventDefault()
  // The keys of an input method are not for the page. WebKit marks the one that takes the word by its number alone.
  if(e.isComposing||e.keyCode===229)e.stopImmediatePropagation()
},true)
for(const name of ["dragover","drop"])document.addEventListener(name,e=>e.preventDefault())
window.addEventListener("unhandledrejection",e=>fail(e.reason))
if(location.hash==="#self-test")void smoke()
else void chat.init().then(()=>chat.updates(location.hash.slice(1))).catch(fail)
