  try{
    await until("boot",()=>find("续办")||find("选择本地助手","h1"),25000)
    if(find("续办")){
      await trace("quickresume")
      await click("续办")
      if(find("选择本地助手","h1"))await click("下一步")
      await stage("确认部署")
    }else{
    await stage("选择本地助手")
    await until("ready",()=>find("下一步"),18000)
    await click("PILOT_ASSISTANT")
    await click("下一步")
    await fill("机器人名称","快速部署实验")
    await fill("专业方向","电阻测量")
    await click("其他设置")
    await fill("实例 ID","PILOT_ID")
    await fill("初始知识","Sample R81 measured 37 ohm.")
    await click("其他设置")
    await click("下一步")
    await stage("确认部署")
    }
    await trace("quickconfirm")
    const t=performance.now()
    await click("开始部署")
    await until("binding",()=>find("复用已有应用"),18000)
    marker("elapsed-"+Math.round(performance.now()-t))
    await trace("quickbinding")
    if(typeof postpone!=="undefined"&&postpone){
        await click("稍后绑定")
        await until("saved",()=>find("续办"),15000)
        marker("pass");return
    }
    if(resumed){
        await click("扫码新建")
        await until("scan",()=>document.querySelector("img.qr-code"),50000)
        await trace("quickqr")
    }else{
        await click("复用已有应用")
        await fill("App ID","cli_fixture_manual")
        await fill("App Secret","qa_synthetic_only")
        await click("绑定应用")
        await until("members",()=>find("成员名单","textarea"),50000)
        await fill("成员名单","ou_permitted_fixture")
        await click("确认名单")
    }
    await until("delivery",()=>find("尚未验证"),165000)
    await trace("quickdelivery")
    await click("尚未验证")
    await until("blocked",()=>find("续办"),20000)
    await trace("quickblocked")
    marker("pass")
  }catch(error){marker("failure-"+String(error.message).replace(/[^A-Za-z0-9-]/g,"").slice(0,55))}
})
