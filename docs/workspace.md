# 数据在哪里

## 机器人的文件夹

Windows 上是 `%LOCALAPPDATA%\LabTwin\robots\<编号>`，Mac 上是 `~/Library/Application Support/LabTwin/robots/<编号>`。

| 位置 | 内容 |
| --- | --- |
| `state/` | 飞书应用的密钥和收到的消息。不要发给别人 |
| `published/SOUL.md`、`resources/` | 交给机器人的资料和原件 |
| `history/` | 这些资料的每个版本 |
| `access/` | 成员的档位和沙盒开关 |
| `assistant.json` | 选用的模型。用 API 时还有它的密钥，不要发给别人 |
| `instruments/`、`machine-work/` | 实验程序，在电脑上做过什么 |
| `backups/` | 自己导出的知识备份 |
| `compose.yaml`、`policy/` | LabTwin 写入的程序文件，不要手工改 |
| `runtime-backups/` | 更新时换下来的程序文件 |

大家的文件、对话和共享经验不在这个文件夹里，在 Docker 的卷 `labrelay-<编号>_workspace` 里；共用的 Python 环境在 `labrelay-<编号>_work-link` 里。所有机器人共用的 Claude Code 在 `labtwin-programs` 里，删除后会自动重新下载。

更新、重启和重新部署都保留这些内容。在「管理」里删除机器人，或者清理 Docker 的卷，会把大家的文件和共享经验一起删除。

## 资料的版本

每次发布资料会生成一个新版本，可以退回上一版。退回也会生成新版本。撤回的内容可能还留在旧版本、导出的备份和已经发出的消息里。

机器人在「管理」里显示资料与存档不一致时，说明 `published/SOUL.md` 被 LabTwin 以外的程序改过。有备份时用「导入知识备份」建立一台新机器人。

## 换电脑

1. 在原来的电脑上选中机器人，请配置助手备份知识，得到一个 JSON 文件。
2. 在原来的电脑上停止机器人。
3. 在新的电脑上打开 LabTwin，点「管理 → 导入知识备份」，再点「部署」，选择复用原来的飞书应用。
4. 核对成员名单。

备份里有资料和较新的历史版本，不包括原件、飞书密钥、成员名单、共享经验和大家的文件。需要的文件请先让机器人发出来，或者另外备份 Docker 的卷。

自己整理的资料只要复制 `Knowledge/library/Twin.md`，见[整理研究经验](knowledge.md)。
