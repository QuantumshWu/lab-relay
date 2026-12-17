import {checkBox,checked,Dialog,setChecked,Segmented} from "./zlc/fluent/index.js"
import {api,type Instance,type Skill} from "./api.js"
import {action,area,ask,col,diff,el,field,group,info,input,line,list,loadMD,note,row,say,show,space,status,task,two,words,wrap} from "./view.js"
import {identity} from "./wizard.js"

export const author=()=>action("导出提炼包",async()=>{
  const result=await api<{path:string}>("author")
  await show("已导出个人提炼包","请把 lab-publish 文件夹交给本人常用的 Codex 或 Claude Code。明确选择一段讨论或项目资料，请它依据 SKILL.md 整理一份可分享的完整 Markdown。更新时附上旧版正文。\n\n返回本页导入草稿并核对。\n"+result.path)
})
export type Saved=(msg:string)=>Promise<void>
export function library(host:HTMLElement,p:Instance,skills:Skill[],saved:Saved,dirty:(on:boolean)=>void,initial="notes"){
  const mode=new Segmented(v=>{void change(String(v))},"个人资料")
  mode.setChoices([['notes','个人知识'],['skills','操作技能'],['profile','身份与范围']])
  let current=initial,localDirty=false
  const mark=(v:boolean)=>{localDirty=v;dirty(v)}
  const form=identity(p,true);form.root.oninput=()=>mark(true)
  const body=area(p.notes,'知识正文','只粘贴允许该实例所有用户看到的文字。')
  body.classList.add('tall')
  const reviewed=checkBox("已审阅全文，允许本实例所有获准用户查看。",()=>{})
  const changes=el('div')
  function changed(){setChecked(reviewed,false);mark(true);changes.replaceChildren(diff(p.notes,body.value))}
  body.oninput=changed
  function template(){
    if(body.value.trim())body.value=body.value.trimEnd()+'\n\n'+__TEMPLATE__
    else body.value=__TEMPLATE__
    changed()
  }
  const revisions=group("版本记录",[action('恢复上一版',async()=>{
    if(!await ask("恢复上一个版本","将恢复上一次的身份、知识和技能，丢弃当前草稿。不会改动飞书名单。","恢复",true))return
    await api('rollback',{id:p.id,version:p.version})
    await saved("已恢复历史版本。若已接入飞书，请重建容器使内容生效。")
  },"destructive")],line("已发布 v"+p.version,"包含身份、知识和所有启用的技能。"),changes)
  revisions.querySelector("button")!.disabled=!p.canRollback
  changes.append(diff(p.notes,p.notes))
  const scope=group("提炼与审核",[author()],list(
    line("选择资料","只把明确选定的对话、项目说明和经验交给自己的助手。"),
    line("整版导入","请合并旧版后再导入。下方比较新增行和删除行，不表示段落顺序。"),
    line("发布边界","正文会随对话加载，建议保持精炼。授权名单内的用户共享同一份背景。")))
  const publish=async(profile:boolean)=>{
    if(!profile&&!checked(reviewed))throw Error("请先勾选已审阅全文。")
    const change=profile?form.read():{notes:body.value}
    if(!await ask("发布新版本","会更新所选实例的"+(profile?"身份和回答范围":"整版知识正文")+"。已运行的实例需要重建容器。","发布"))return
    await task('正在提交新版本…',()=>api('publish',{id:p.id,version:p.version,...change}))
    await saved("新版本已保存。已有服务请在“运行维护”中重建。")
  }
  const panel=el('div','vbox')
  const skillList=()=>{
    const editSkill=async(item?:Skill)=>{
      const d=new Dialog(item?'编辑技能':'添加技能')
      const name=input(item?.title??"","例如 四端测量换算",60);name.readOnly=!!item
      const text=area(item?.body??"","技能正文","使用条件、判断方法、计算公式、核对结果与例外。",8192)
      text.classList.add("tall")
      const enabled=checkBox("启用并发布给获准用户",()=>{})
      setChecked(enabled,!!item?.enabled)
      d.content.append(wrap("vbox",field("名称",name),row(words("技能说明"),space(),loadMD(text,()=>setChecked(enabled,false))),text,enabled,
        note("技能正文提供方法说明。实际计算由机器人在独立工作容器执行。")))
      d.content.classList.add("skill-dialog")
      d.addAction('取消','cancel')
      const ok=d.addAction('保存版本','save','primary')
      function validate(){ok.disabled=!name.value.trim()||!text.value.trim()}
      name.oninput=text.oninput=validate
      // A file import assigns the value without issuing a key event.
      d.content.addEventListener("change",validate)
      validate()
      if(await d.open()!=="save")return
      try{await mutate({title:name.value.trim(),body:text.value,enabled:checked(enabled)})}
      catch(e){await show("未能保存技能","请核对当前版本、内容长度与敏感信息。\n"+String(e));throw e}
    }
    async function mutate(skill:Skill,remove=false){
      await api("skill",{...skill,remove,id:p.id,version:p.version})
      await saved("技能列表已更新。重建容器后，新对话会使用新版本。")
    }
    const entries=skills.map(s=>line(s.title,s.body.slice(0,76)+(s.body.length>76?"…":""),status(s.enabled?"启用":"停用",s.enabled?"running":"idle"),
      action("编辑",()=>editSkill(s)),
      action(s.enabled?"停用":"启用",async()=>{if(await ask("更新技能",s.enabled?"暂停发布该技能。":"将这项技能加入共享背景。请确认内容已经审核。","确认"))await mutate({...s,enabled:!s.enabled})}),
      action("删除",async()=>{if(await ask("删除技能",s.title+" 将从当前版本中移除。","删除",true))await mutate(s,true)},"destructive")))
    return col(group("个人技能 · "+skills.length+" / 12",[action("添加技能",()=>editSkill(),"primary")],
      entries.length?list(...entries):note("尚无个人技能。可导入已审核的 SKILL.md，或直接编写方法说明。")),
      group("公共规则",[],list(line("来源与范围","回答时给出项目、假设、单位和依据。材料不足时，先追问影响判断的条件。"),
        line("运行限制","已授权成员可在本实例的 /workspace 中运行命令、执行脚本和读写文件。"))))
  }
  function draw(){
    mode.setCurrent(current)
    if(current==="skills")panel.replaceChildren(skillList())
    else if(current==="profile")panel.replaceChildren(two(group("本机身份",[action("发布修改",()=>publish(true),"primary")],form.root),group("飞书显示",[],note("飞书名称和头像在开发者后台设置。本机标记仅用于列表识别。"),info("回答范围会作为上下文给模型。若资料面向不同人群，请分别建实例并设置名单。"))))
    else panel.replaceChildren(two(group("知识正文",[loadMD(body,changed),action("追加模板",template)],body,reviewed,
      row(note("整版发布，最多 65,536 字符。"),space(),action("发布新版本",()=>publish(false),"primary"))),col(scope,revisions)))
  }
  async function change(next:string){
    if(current===next)return
    if(localDirty&&!await ask("切换编辑页","有未提交的修改。切换后会丢弃编辑内容。","放弃草稿",true))return
    if(localDirty){mark(false);library(host,p,skills,saved,dirty,next);return}
    current=next;draw()
  }
  host.replaceChildren(row(mode.root,space(),status(p.name+"  ·  v"+p.version,"task")),panel)
  draw()
}
