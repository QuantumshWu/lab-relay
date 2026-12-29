  try{
    await until("boot",()=>find("选择记忆与技能"),36000)
    await click("配置助手")
    await click("PILOT_ASSISTANT")
    await click("保存")
    await click("选择记忆与技能")
    await until("ready",()=>find(resumed?"更新蒸馏":"蒸馏全部"))
    if(!includeChats)await until("copied-knowledge",()=>find("移入的主题")&&find("另一台电脑的成果"))
    const long=!includeChats&&"PILOT_ASSISTANT"==="Codex"
    if(!resumed){
    const opt="包含对话"
    // The chats lie folded under their projects.
    const chat=name=>{document.querySelectorAll(".project-toggle[aria-expanded=false]").forEach(b=>b.click());return find(name)}
    if(find(opt).getAttribute("aria-checked")!=="false")throw Error("unexpected-history")
    if(includeChats){
      await click(opt)
      await until("chats",()=>chat("双镜校准笔记"))
      if(!find("归档中的接线图")||!find("探测器标定"))throw Error("chat-names")
      await trace("chats")
      await fill("搜索对话","双镜")
      await click("全选筛选结果")
      await click("确认选择 · 1")
      await click("改选 · 1 条")
      await until("selected",()=>chat("双镜校准笔记")?.getAttribute("aria-checked")==="true")
      await click("探测器标定")
      await click("取消",".chat-picker + * button, dialog:last-of-type button")
      await until("preserved",()=>find("改选 · 1 条"))
      await click("改选 · 1 条")
      await until("compressed",()=>chat("压缩后的对话"))
      await click("压缩后的对话")
      await click("添加导出包")
      await until("chat-file",()=>chat("相位漂移复测"))
      await click("相位漂移复测")
      await until("archive",()=>chat("桌面端实验笔记"))
      await fill("搜索对话","归档的桌面")
      if(!find("归档的桌面对话"))throw Error("archived-desktop")
      await fill("搜索对话","实验笔记")
      await click("桌面端实验笔记")
      await trace("desktopchat")
      const start=performance.now()
      await click("确认选择 · 4")
      await until("chat-set",()=>find("改选 · 4 条"),1200)
      if(performance.now()-start>1300)throw Error("selection-waited")
      if(document.body.innerText.includes("正在读取已选对话"))throw Error("preload")
      await trace("pickerclosed")
    }
    await trace("studyinput")
    await click("蒸馏全部")
    if(long){
      const conversation=document.querySelector(".conversation")
      await until("stream",()=>conversation.innerText.includes("长文末尾已到达")&&conversation.innerText.includes("已保存 1 章"),35000)
      await click("详情")
      await until("details",()=>document.querySelector(".detail-dialog")?.innerText.includes("长文末尾已到达"))
      await trace("longpreview")
      await click("关闭","dialog button")
      await click("暂停并保存")
      await click("继续整理")
      await until("resume-button",()=>find("继续蒸馏"))
      await trace("pausedstudy")
      await click("继续蒸馏")
    }
    await until("finished",()=>{
      if(find("继续整理"))throw Error("incomplete")
      return find("查看并选择成果")
    },160000)
    if(includeChats&&"PILOT_ASSISTANT"==="Codex"){
      await trace("closeandreopen");marker("pass");return
    }
    await click("查看并选择成果")
    }
    if(includeChats&&"PILOT_ASSISTANT"==="Codex"){
      await until("initial-notebook",()=>find("更新蒸馏"))
      await until("remembered",()=>find("改选 · 2 条"))
      await trace("rememberedafterrestart")
      await click("更新蒸馏")
      await until("archive-updated",()=>find("查看并选择成果")&&document.querySelector(".conversation")?.innerText.includes("修订 1 章"),30000)
      await click("查看并选择成果")
      await click("更新蒸馏")
      await until("archive-unchanged",()=>document.querySelector(".conversation")?.innerText.includes("本轮资料没有变化"))
      await click("查看并选择成果")
    }
    if(long){
      await until("incremental",()=>find("更新蒸馏"))
      await click("更新蒸馏")
      await until("changed",()=>find("查看并选择成果")&&document.querySelector(".conversation")?.innerText.includes("修订 1 章"),26000)
      await click("查看并选择成果")
      await click("更新蒸馏")
      await until("nochange",()=>document.querySelector(".conversation")?.innerText.includes("本轮资料没有变化"))
      await click("查看并选择成果")
    }
    await until("project",()=>find("光学台架"))
    const project=find("光学台架").closest(".list-row")
    project.querySelector('button[aria-expanded]').click()
    await trace("studyresult")
    await click("双镜标定")
    await click("确认选择 · 2")
    await until("selected",()=>document.querySelector(".composer")?.innerText.includes("已选 2 项")&&find("部署"),15000)
    await click("部署")
    await until("published",()=>find("续办"),30000)
    marker("pass")
  }catch(e){marker("failure-"+String(e.message).replace(/[^a-zA-Z0-9-]/g,"").slice(0,40))}
})
