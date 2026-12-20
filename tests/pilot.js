  try{
    await until("agent",()=>find("配置助手"),24000)
    if(typeof fullTest!=="undefined"){
      await click("配置助手")
      const control=document.querySelector('select[aria-label="本机权限"]')
      control.value=JSON.stringify("full");control.dispatchEvent(new Event("change"))
      await click("保存")
    }
    await fill("对话","只运行指定测试任务。")
    await trace("pilotconfirm")
    await click("发送")
    await until("freereply",()=>{if(document.body.textContent.includes("隔离测试未完成"))throw Error("native");return find("结束测试")},95000)
    await fill("对话","由你继续进行本地自检，保留所有原资料，不要发到飞书。")
    await click("发送")
    await trace("pilotcli")
    await until("hermes",()=>document.body.textContent.includes("Hermes 正在处理样品 R81")||document.querySelector(".native-preview"),100000)
    await trace("pilotdocker")
    if(typeof fullTest==="undefined"){
    const request=await until("qaapproval",()=>{
      if(document.body.textContent.includes("隔离测试未完成"))throw Error("qaapproval")
      return document.querySelector(".native-preview")
    },30000)
    const preview=request.textContent
    if(!["labrelay-PILOT_ID","sealed.yaml","guard.py","LABRELAY_TEST_ONLY=sealed-fixture","docker.exe","--pull","never","no network"].every(key=>preview.includes(key)))throw Error("wrongrequest")
    await trace("pilotapproval")
    await click("仅允许本次")
    }
    await until("receipt",()=>{if(typeof fullTest!=="undefined"&&document.querySelector(".native-preview"))throw Error("unexpectedApproval");if(document.body.textContent.includes("隔离测试未完成"))throw Error("docker");return find("尚未验证")},145000)
    await click("尚未验证")
    await until("blocked",()=>find("续办"),30000)
    if(!document.body.textContent.includes("真实飞书收发尚未验证"))throw Error("unverified")
    await trace("pilotreceipt")
    await trace("pass")
  }catch(error){marker("failure-"+String(error.message).replace(/[^A-Za-z0-9-]/g,"").slice(0,55))}
})
