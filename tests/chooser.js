  try{
    await until("installed",()=>find("配置助手"),22000)
    const pick=async(label,want,shot)=>{
      const control=document.querySelector('select[aria-label="'+label+'"]')
      if(!control||control.disabled)throw Error("combo")
      control.dispatchEvent(new MouseEvent("mousedown",{button:0,bubbles:true,cancelable:true}))
      const rows=await until("list",()=>{
        const items=[...document.querySelectorAll(".select-list .select-row")].filter(visible)
        return items.length>1?items:null
      })
      if(shot)await trace(shot)
      const row=want?rows.find(x=>x.textContent.trim()===want):rows[1]
      if(!row)throw Error("option")
      row.dispatchEvent(new PointerEvent("pointerup",{button:0,bubbles:true}))
      await wait(130)
    }
    await click("配置助手")
    await click("Codex")
    await pick("模型",null,"modelchoices")
    await pick("推理强度",null,"effortchoices")
    await click("Claude Code")

    await pick("模型","opus")
    await pick("推理强度","high")
    await pick("本机权限","Auto")
    await pick("速度","标准")
    await trace("claudechoices")
    await click("测试连接")
    await until("auth",()=>{
       if(document.querySelector(".native-preview"))throw Error("approval")
       if(document.body.innerText.includes("助手未能完成任务"))throw Error("client")
       return find("已收到")
    },45000)
    await click("已收到")

    await until("done",()=>find("详情")&&find("部署"),25000)
    await trace("claudeautosuccess")
    marker("pass")
  }catch(e){marker("failure-"+e.message)}
})
