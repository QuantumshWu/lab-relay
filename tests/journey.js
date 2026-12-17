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
    if(resumed)await click("续办")
    await until("assistant",()=>find("选择本地助手","h1")||find("确认部署","h1"))
    if(find("选择本地助手","h1")){await until("检测完成",()=>find("下一步"));await click("下一步")}
    if(!resumed){
      await fill("机器人名称","林同学的实验助手")
      await fill("专业方向","薄膜电学测量")
      await click("其他设置")
      await fill("实例 ID","journey-film")
      await click("其他设置")
      await trace("identity")
      await click("下一步")
    }
    await stage("确认部署")
    await click("自定义部署")
    await fill("补充要求","按当前测试要求执行")
    await click("查看交接提示词")
    await until("prompt",()=>document.querySelector("textarea.prompt-preview")?.value.includes("guard.py --check"))
    await trace("prompt")
    await click("关闭","dialog button")
    await trace(resumed?"resume":"confirm")
    await click("交给助手")
    if(!resumed){
      await click("其他回答")
      await fill("回答","请你自己完成后续配置。遇到必须由我操作的步骤，再来问我。")
      await trace("free-answer")
      await click("提交答复")
      await until("助手输出",()=>[...document.querySelectorAll(".agent-output")].find(
        el=>visible(el) && el.textContent.includes("我来检查运行环境")),4600)
      await trace("assistant")
      await click("补充要求")
      await fill("补充要求","保留我的旧资料")
      await click("发送","dialog button")
      await until("native",()=>document.querySelector(".native-preview")?.textContent.includes("docker compose config --quiet"))
      await trace("approval")
      await click("仅允许本次")
      await stage("模拟环境已准备好。接下来要继续吗？")
      await click("停止任务")
      await click("停止任务","dialog button")
      await stage("任务已停止")
      await trace("stopped")
    }else{
      await approve("飞书绑定")
      await fill("成员名单","ou_fixture")
      await click("确认名单")
      await approve("审阅整版知识")
      await approve("审阅方法说明")
      await click("已核对回复")
      await stage("任务已完成")
      await trace("completed")
      await click("查看详情")
      await until("报告",()=>document.querySelector("dialog")?.innerText.includes("隔离测试报告"))
      await trace("report")
      await click("关闭","dialog button")
      await click("完成")
      await stage("选择机器人")
    }
    marker("pass")
  }catch(e){marker("failure_"+e.message)}
})
