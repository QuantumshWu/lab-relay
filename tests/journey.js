// Runs only in the isolated integration build. Submit through the normal controls.
window.addEventListener("DOMContentLoaded", async ()=>{
  if(typeof journeyFixture==="undefined"||journeyFixture!==true||location.hostname!=="labrelay.localhost")return
  const wait=ms=>new Promise(resolve=>setTimeout(resolve,ms))
  function marker(name){window.ipc.postMessage("journey:"+name)}
  async function trace(name){marker(name);await wait(480)}
  function visible(el){return el.getClientRects().length!==0 && !el.closest("[inert]")}
  function find(label,sel="button,summary"){
    return [...document.querySelectorAll(sel)].find(el=>
      visible(el) && !el.disabled && (el.textContent.trim()===label || el.getAttribute("aria-label")===label))
  }
  async function until(label,fn,limit=13000){
    const start=Date.now()
    while(Date.now()-start<limit){
      const value=fn()
      if(value)return value
      await wait(60)
    }
    throw new Error(label)
  }
  async function click(label,sel){
    const el=await until(label,()=>find(label,sel))
    el.scrollIntoView({block:"nearest"});el.click();await wait(90)
  }
  async function fill(label,value){
    const el=await until(label,()=>find(label,"input,textarea"))
    el.value=value;el.dispatchEvent(new Event("input",{bubbles:true}));await wait(90)
  }
  async function stage(label) {
    return until(label,()=>find(label,"h1"))
  }
  async function approve(expected){
    await until(expected,()=>document.querySelector("h1")?.textContent.includes(expected))
    await click("允许本次操作")
  }

  try{
    if(resumed)await until("resume",()=>find("续办"))
    await fill("对话",resumed?"继续上次的配置":"按当前测试要求执行")
    await trace(resumed?"resume":"confirm")
    await click("发送")
    if(!resumed){
      await stage("这台电脑的运行环境由谁准备？")
      await fill("对话","请你自己完成后续配置。遇到必须由我操作的步骤，再来问我。")
      await trace("free-answer")
      await click("发送")
      await until("助手输出",()=>[...document.querySelectorAll(".agent-output")].find(
        el=>visible(el) && el.textContent.includes("我来检查运行环境")),4600)
      await trace("assistant")
      await fill("对话","保留我的旧资料")
      await click("发送")
      await until("native",()=>document.querySelector(".native-preview")?.textContent.includes("docker compose config --quiet"))
      await trace("approval")
      await click("仅允许本次")
      await stage("模拟环境已准备好。接下来要继续吗？")
      await click("停止任务")
      await click("停止任务","dialog button")
      await until("cancelled",()=>document.body.innerText.includes("任务已停止")&&find("续办"))
      await trace("stopped")
    }else{
      await approve("飞书绑定")
      await fill("成员名单","ou_fixture")
      await click("确认名单")
      await approve("审阅整版知识")
      await approve("审阅方法说明")
      await click("已核对回复")
      await until("done",()=>document.body.innerText.includes("隔离测试报告")&&find("详情"))
      await trace("completed")
      await click("详情")
      await until("报告",()=>document.querySelector("dialog")?.innerText.includes("隔离测试报告"))
      await trace("report")
      await click("关闭","dialog button")
      if(!find("对话","textarea"))throw Error("chatMissing")
    }
    marker("pass")
  }catch(e){marker("failure_"+e.message)}
})
