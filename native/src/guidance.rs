//! Render once from the actual selected profile. Preview and run share this renderer.
use crate::{assets,image,os::{self,quoted},workspace,update};
use serde_json::{json,Value};
type Res<T>=Result<T,String>;
fn reference(name:&str)->Res<String>{
    assets::GUIDES.iter().find(|(n,_)|*n==name).map(|(_,b)|String::from_utf8_lossy(b).into_owned()).ok_or_else(||"缺少部署操作参考。".to_string())
}
fn shell(v:&Value)->String{v.as_str().map(os::quoted).unwrap_or_else(||os::NOTHING.into())}

pub fn render(c:&Value)->Res<String>{
    let task=c["task"].as_str().ok_or("未选任务")?;
    let prefix=if c["kind"]=="claude"{"mcp__labrelay__"}else{"labrelay_"};
    if task=="plan"{
        let fields=json!({"name":c["name"],"instructions":c["instructions"]});
        return Ok(format!("你正在讨论一份尚未部署的机器人草稿。只回答问题。机器人名称在飞书创建时填写，窗口会读取实际名称。无需询问本地名称、方向或回答范围。需要补充时用 {prefix}ask_user。记忆与技能由本人点「选择记忆与技能」整理和勾选，勾选资料只在窗口暂存，禁止读取、建档、发布、启动或修改服务。准备好后提示本人点「部署」，用 {prefix}complete_task 结束本次讨论，不能宣称已部署。草稿和本轮要求：{fields}"))
    }
    if task=="connect" {
        return Ok(format!("本次只进行本地助手联调，不操作机器人和系统。调用 {prefix}set_plan(steps=[\"本机工具与窗口双向联调\"])，然后使用你的原生终端输出短标记 LABRELAY_NATIVE_OK（{}）。禁止任何文件改动、外部操作或询问个人信息。用 {prefix}ask_user 询问“是否收到联调消息？”，给出“已收到”和“结束测试”两个选项。等待窗口的答复，收到后用 {prefix}show_report 报告终端是否成功和答复已收到，再用 {prefix}update_step 标记第 1 步 done，调用 {prefix}complete_task，最后简短结束。命令未获准或失败时如实说明。不要模拟工具调用。",os::ECHO))
    }
    let id=c["id"].as_str().ok_or("缺少实例")?;
    let work=workspace::path_for(id)?;
    let path=format!("{task}/SKILL.md");
    let (revision,skill)=match update::active_skill(task)?{
        Some((r,s))=>{
            if s.contains("run_action"){return Err("当前渠道仍使用旧版固定动作说明，请更新任务技能或移除旧版订阅后使用内置指引。".into())}
            (format!("已验签 r{r}"),s)
        },
        None=>("内置".to_string(),String::from_utf8_lossy(assets::SKILLS.iter().find(|(name,_)|*name==path)
              .ok_or("缺少任务说明")?.1).to_string())
    };
    let mut selected=json!({"工作目录":work,"Compose项目":format!("labrelay-{id}"),"任务说明版本":revision});
    for k in ["task","id","name","new","runtimeCurrent","appReady","userCount","version","previous","instructions"]{
        if !c[k].is_null(){selected[k]=c[k].clone()}
    }
    selected["配置助手"]=json!({"kind":c["kind"],"settings":c["settings"]});
    selected["机器人推理"]=json!({"kind":c["robot"]["kind"],"settings":c["robot"]["settings"]});
    if c["chat"]==true{
        selected["配置对话"]=json!("你负责本机配置对话，与飞书机器人的推理模型完全独立。只按用户本次要求处理，不要主动部署或改动现有服务。用 configure_robot 设置机器人名称或其独立模型；绝不从本机助手推断机器人设置。指定了部署才在配置完成后调用 continue_deployment，常规问题直接回答并 complete_task。用户在主窗口点「选择记忆与技能」暂存选择，由本人点击部署或应用更新后生效，不读取未选择的个人资料。若用户要求整理其在本次发送的知识笔记，可用 instance_dialog 发布。只有本轮消息是最新指令，历史仅作参考。");
    }
    selected["常规检查"]=json!("优先调用 inspect_instance。正常部署交回 continue_deployment，不在终端重复检查 Docker 或枚举个人资料。只使用本任务明确提交的材料。");
    if task=="knowledge"{selected["existing"]=c["existing"].clone();selected["source"]=c["source"].clone()}
    if c["new"]==true{selected["新建说明"]=json!("窗口已负责初次建档及发布本人核对过的初始材料，请先验证实际文件。")}
    let mut guide=String::new();
    if task!="knowledge"{
        let env=image::describe(&crate::docker::processor())?;
        let launcher=std::env::current_exe().map_err(|_|"无法确定当前程序位置。")?;
        let launcher=quoted(launcher.to_str().ok_or("程序路径不可用")?);
        let root=quoted(work.to_str().ok_or("实例目录不可用")?);
        let project=quoted(&format!("labrelay-{id}"));
        let reftext=reference(os::GUIDE)?;
        // Read-only checks receive only the inspection portion.
        let reftext=if task=="health"{reftext.split("## 2.").next().unwrap_or("")}else{&reftext};
        guide=reftext.replace("{{LAUNCHER}}",&launcher).replace("{{ID}}",&quoted(id)).replace("{{ROOT}}",&root).replace("{{PROJECT}}",&project)
            .replace("{{IMAGE}}",&shell(&env["tag"]))
            .replace("{{ARCHIVE}}",&shell(&env["archive"])).replace("{{ARCHIVEHASH}}",&shell(&env["archiveHash"]))
            .replace("{{REGISTRY}}",&shell(&env["registry"]));
        selected["允许自动准备镜像和 Claude Code"]=c["prepare"].clone();
    }
    let summary=serde_json::to_string_pretty(&selected).map_err(|_|"无法准备交接参数。")?;
    Ok(format!("{}\n\n本次窗口工具前缀为 {prefix}。\n\n## 当前任务\n\n{}\n\n{}\n\n## 本人选择和任务数据\n\n{}\n",reference("operator.md")?,skill,guide,summary))
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn shell_values_are_literal(){
        assert!(quoted("a'$x;!").contains("$x;!'")&&quoted("a b")=="'a b'");
        assert_eq!(shell(&Value::Null),os::NOTHING);
    }
    #[test] fn packaged_skills_are_independent_of_old_dispatch(){
        assert_eq!(assets::SKILLS.len(),6);
        for (_,b) in assets::SKILLS{assert!(!String::from_utf8_lossy(b).contains("run_action"))}
        // Every place in the commands is filled in, and the self-check is the one that docker.rs runs.
        for guide in ["windows.md","macos.md"]{
            let text=reference(guide).unwrap();
            assert!(text.contains("robot.py --check")&&text.contains("
## 2."));
            for part in text.split("{{").skip(1){
                assert!(matches!(part.split("}}").next(),Some("LAUNCHER"|"ID"|"ROOT"|"PROJECT"|"IMAGE"|"ARCHIVE"|"ARCHIVEHASH"|"REGISTRY")));
            }
        }
    }
}
