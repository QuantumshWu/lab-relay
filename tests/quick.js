  try{
    await until("boot",()=>find("续办")||find("选择记忆与技能"),32000)
    const upgrade=!!find("应用新版")
    const resume=upgrade||!!find("续办")
    if(resume)await trace("quickresume")
    else{
      if("PILOT_ASSISTANT"==="Claude Code"&&!find("配置助手")?.textContent.includes("Codex"))throw Error("operator")
      await click("机器人模型")
      await click("PILOT_ASSISTANT")
      await click("保存")
      await click("选择记忆与技能")
      if(typeof reviewCount!=="undefined"){
        await until("topics",()=>document.querySelector("dialog .topics button.check"),40000)
        if(find("全选专题"))await click("全选专题")
        else for(const check of document.querySelectorAll("dialog .topics button.check"))check.click()
        await click("确认选择 · "+reviewCount)
      }else{
        await click("原始资料")
        await click("R81 reference")
        await click("R81 procedure")
        await click("确认选择 · 2")
      }
      const count=typeof reviewCount!=="undefined"?reviewCount:2
      await until("selected",()=>document.querySelector(".composer")?.innerText.includes("已选 "+count+" 项")&&find("部署"),30000)
    }
    await trace("quickconfirm")
    const t=performance.now()
    await click(upgrade?"应用新版":resume?"续办":"部署")
    if(upgrade)await click("更新并启动")
    await until("binding",()=>find("复用已有应用"),18000)
    marker("elapsed-"+Math.round(performance.now()-t))
    await trace("quickbinding")
    if(typeof postpone!=="undefined"&&postpone){
        await click("稍后绑定")
        await until("saved",()=>find("续办"),15000)
        marker("pass");return
    }
    if(resumed){
        if(!document.querySelector("img.organization-qr")||find("扫码新建"))throw Error("team-invite-missing")
        await click("我已加入，继续")
        await until("scan",()=>document.querySelector("img.application-qr"),50000)
        if(document.querySelector("img.organization-qr"))throw Error("invitation-not-replaced")
        await trace("quickqr")
    }else{
        if(document.querySelector("img.organization-qr")||!find("扫码新建"))throw Error("unexpected-invite")
        await click("复用已有应用")
        await fill("App ID","cli_fixture_manual")
        await fill("App Secret","qa_synthetic_only")
        await click("绑定应用")
    }
    await until("members",()=>document.querySelector(".audience-editor"),150000)
    await until("roster",()=>find("全机构访问")&&find("沙盒隔离")||find("设为 Owner 测试成员甲"),45000)
    await trace("audience")
    if(resumed){
      if(find("沙盒隔离").getAttribute("aria-checked")!=="true"||find("全机构访问").getAttribute("aria-checked")!=="true")throw Error("bad-initial-access")
      await click("确认并继续")
    }else{
      await fill("搜姓名、拼音首字母或成员 ID","测试成员甲")
      await click("在飞书搜索")
      await until("contact-search",()=>find("在飞书搜索"),45000)
      const roster=document.querySelector(".audience-editor")
      if(!roster.querySelector('.member-name[title="ou_permitted_fixture"]')||
         roster.querySelectorAll('.member-name').length!==1||
         /未能|没有完成|不完整/.test(roster.textContent))throw Error("contact-open-id")
      await click("设为 Owner 测试成员甲")
      if(find("全机构访问")?.getAttribute("aria-checked")==="true")await click("全机构访问")
      await click("群聊")
      await click("测试课题组")
      await click("确认并继续")
      await click("确认并继续","dialog button")
    }
    await until("delivery",()=>find("尚未验证"),220000)
    for(const [label,check] of [["中文 PDF","瑞利长度"],["专业问答","具体项目"],["飞书文档","虚构数据"],["计算绘图","激发态概率"]]){
      await click(label)
      if(!document.querySelector(".conversation")?.innerText.includes(check)||
         document.querySelector(".conversation")?.innerText.includes("!run python")||!find("复制问题"))throw Error("bad-example")
    }
    await trace("quickdelivery")
    await click("尚未验证")
    await until("blocked",()=>find("续办"),20000)
    await trace("quickblocked")
    marker("pass")
  }catch(error){marker("failure-"+String(error.message).replace(/[^A-Za-z0-9-]/g,"").slice(0,55))}
})
