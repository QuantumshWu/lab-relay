  try{
    await until("boot",()=>find("选择记忆与技能"),36000)
    await click("配置助手")
    await click("PILOT_ASSISTANT")
    await click("保存")
    await click("选择记忆与技能")
    await until("ready",()=>find("蒸馏全部"))
    const opt="包含本机 Codex / Claude Code 对话"
    if(find(opt).getAttribute("aria-checked")!=="false")throw Error("unexpected-history")
    if(includeChats){
      await click(opt)
      await click("选 ChatGPT 导出包")
      await until("chat-file",()=>document.querySelector("dialog").innerText.includes("synthetic-chat.zip"))
    }
    await trace("studyinput")
    await click("蒸馏全部")
    await until("finished",()=>{
      if(find("继续整理"))throw Error("incomplete")
      return find("查看并选择成果")
    },160000)
    await click("查看并选择成果")
    await until("project",()=>find("光学台架"))
    await click("展开 1 个专题")
    await trace("studyresult")
    await click("双镜标定")
    await click("确认选择 · 2")
    await until("selected",()=>document.querySelector(".composer")?.innerText.includes("已选 2 项")&&find("部署"),15000)
    await click("部署")
    await until("published",()=>find("续办"),30000)
    marker("pass")
  }catch(e){marker("failure-"+String(e.message).replace(/[^a-zA-Z0-9-]/g,"").slice(0,40))}
})
