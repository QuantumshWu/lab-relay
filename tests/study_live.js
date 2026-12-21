  try{
    await until("boot",()=>find("选择记忆与技能"),32000)
    await click("配置助手")
    await click("Codex")
    const effort=document.querySelector('select[aria-label="推理强度"]')
    if(effort){effort.value=JSON.stringify("medium");effort.dispatchEvent(new Event("change"))}
    await click("保存")
    await click("选择记忆与技能")
    await click("自选范围与补充资料（可选）")
    if(chatProof){
      await fill("研究范围","模拟探测记录")
      await fill("整理要求","仅整理勾选的三份虚构模拟记录。先读取三个原件，合并为同一个探测器模块的记忆和操作步骤，按原文保留全部数值，标明每条依据。不要提问。不访问网络，不部署。")
      await click("包含对话")
      for(const i of [0,1,2])await click("模拟探测记录 "+i)
      await click("确认选择 · 3")
    }else{
    await fill("研究范围","模拟光学案例")
    await fill("整理要求",resumed?"均为模拟资料。分别整理两镜两光阑对准和 Rb87 有效二能级主方程两个方向。清楚展示结论修订、单位、公式、操作方法和不适用条件。请核实原文，阅读所选项目里的 align.py，针对未知距离时的做法提一个选择题。请控制篇幅，避免重复。只做纸面核对。":"这个案例完全虚构。请打开笔记里关联的细节，阅读所选项目里的 align.py。请就未知距离时的做法问我一个选择题。优先给能照着做的方案，保留计算和误差边界。不要实际操作仪器、发消息或运行代码。")
    await click("授权项目目录")
    }
    await click("蒸馏所选范围")
    let answered=0
    const start=performance.now()
    while(performance.now()-start<1200000){
      if(find("查看并选择成果")){await trace("studydone");marker("pass");return}
      if(find("继续整理")){marker("failure-early");return}
      if(find("选择其他原件")){
        const script=[...document.querySelectorAll("button.check")].find(x=>x.textContent.includes("align.py"))
        if(script&&script.getAttribute("aria-checked")!=="true")script.click()
        await click(find("仅允许学习")?"仅允许学习":"不补文件，继续蒸馏");answered++
      }else if(find("跳过本题")){
        if(answered>9){marker("failure-limit");return}
        await fill("对话",answered<2?"模拟案例中，我优先实测影响矩阵。每次微调前后都记录两个光阑，先确认回零，再比较正反扫。没有证据时不猜物理原因。":"这里没有额外记录，这点请标注不确定。")
        await click("发送");answered++
      }
      await wait(500)
    }
    marker("failure-time")
  }catch(e){marker("failure-"+e.message)}
})
