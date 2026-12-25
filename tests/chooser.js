  try{
    await until("installed",()=>find("配置助手"),22000)
    const pick=async(label,want,shot)=>{
      const control=await until("combo",()=>{
        const c=document.querySelector('select[aria-label="'+label+'"]')
        return c&&!c.disabled&&visible(c.parentElement)?c:null
      },20000)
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

    await pick("模型",null)
    await pick("推理强度","high")
    await pick("本机权限","Auto")
    await pick("速度","标准")
    await trace("claudechoices")
    await click("测试连接")
    await until("connected",()=>{
       const text=document.body.innerText
       if(text.includes("没有通过"))throw Error("client")
       return /连接正常，\d+ 秒收到了模型的回答/.test(text)
    },60000)
    await trace("claudeautosuccess")
    marker("pass")
  }catch(e){marker("failure-"+e.message)}
})
