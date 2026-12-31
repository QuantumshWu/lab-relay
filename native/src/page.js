// What the window of a desktop gives to the page, given by a browser: window.ipc. The title bar is that of the browser (chrome.ts).
(()=>{
  const lost="和服务器的连接断了。请检查 SSH 连接，然后刷新页面。"
  const wait=seconds=>new Promise(done=>setTimeout(done,seconds*1000))
  window.receiveCaption=()=>{}
  history.replaceState(null,"","/{{START}}")
  // The page asks for this after an update. The service begins anew with it.
  const again=async()=>{
    do await wait(3);while(!await fetch("/host.js").then(r=>r.ok,()=>false))
    location.reload()
  }
  // The answer begins as soon as the service has the request, so they arrive in the order in which the page has sent them.
  let sent=Promise.resolve()
  window.ipc={postMessage(body){
    const {op,seq}=JSON.parse(body)
    if(op==="exit"){void again();return}
    const fail=error=>window.deliver({seq,error})
    const hear=async answer=>{
      const text=await answer.text()
      if(!answer.ok)return fail(text)
      const {visit,reply}=JSON.parse(text)
      for(const url of visit)window.open(url,"_blank","noopener")
      window.deliver(reply)
    }
    sent=sent.then(async()=>{
      const answer=await fetch("/ipc",{method:"POST",headers:{"Content-Type":"application/json"},body})
      hear(answer).catch(()=>fail(lost))
    }).catch(()=>fail(lost))
  }}
})()
