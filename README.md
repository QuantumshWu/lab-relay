# LabTwin 1.7.13

**[下载 LabTwin.exe · Windows x64](https://github.com/QuantumshWu/lab-relay/releases/latest/download/LabTwin.exe)**　**[下载 LabTwin-macos.zip · macOS 14 以上](https://github.com/QuantumshWu/lab-relay/releases/latest/download/LabTwin-macos.zip)**

[在 Mac 上使用](docs/mac.md) · [快速入门](docs/start.md) · [版本与校验值](VERIFICATION.md)

只需把 EXE 发给同学，用 Mac 的同学发 ZIP。首次部署会自动下载一个约 1.8 GB 的镜像，含 Hermes、飞书、Python 科学计算、XeLaTeX、中文字体和物理报告模板。同机多台机器人可复用。请将个人 `Knowledge` 和 `ChatGPT` 目录留在自己电脑上。

GitHub 公开版不含机构邀请。拿到实验室内部版的同学可以在部署时扫码加入，已加入可直接继续。[如何制作内部版](docs/releases.md)

用一个窗口配置本机 Codex 或 Claude Code，整理个人研究方法，部署有独立飞书身份的 Hermes 机器人。每位成员拥有独立的应用、知识、会话与容器工作卷。

- **部署**　点「新建机器人」，点「部署」建档。名称在飞书创建时只填一次，绑定后自动同步。扫码新建时一次开通全部 78 项租户权限。已有机器人缺权限时，窗口会显示二维码，用手机飞书扫码确认即可。需要机构审核时会说明，通过后自动继续。见[快速入门](docs/start.md)。
- **知识**　「选择记忆与技能 → 蒸馏全部」由配置助手用原生文件工具直接整理个人资料。按项目和子系统归并，默认排除官方插件与模板。可逐条选择本机 Codex、Claude Code 会话和 ChatGPT 官方导出包中的对话，草稿勾选后点「部署」或「应用更新」才会发布。见[研究资料整理](docs/knowledge.md)。
- **问答**　「配置助手」管理本机任务。「机器人模型」是飞书里那台机器人的大脑，两边分别使用各自的模型设置。机器人自己动手做事，需要时才派 Codex 或 Claude Code。问「画出两个周期的拉比振荡，附上 CSV」，可直接收到图和附件。慢任务用卡片显示进度。见[两套模型](docs/agent.md)。
- **更新**　有新版时，窗口上方会出现「更新到 v…」。点一次并确认，程序和所有机器人就一起更新：从 GitHub 下载、核对签名、替换程序，再重启机器人。原来停着的机器人换好后仍然停着。其他电脑可用包含完整公共镜像的离线包。见[镜像发行](docs/image.md)。

新部署核实飞书机构后，默认本机构成员可私聊，在已加入的群里 @ 机器人，或者不 @、直接对它说。外部成员无默认授权。进入「管理 → 成员与沙盒」逐人选择不可用、普通、实验操作或与 Owner 相同。沙盒默认开启，容器可联网，禁止任务在 Windows 上执行。

[中文物理报告模板与编译方法](assets/tex/README.md) · [成员、工作目录与报告交付](docs/research.md)

蒸馏无需先部署。将 `Knowledge/library/Twin.md` 复制到另一台电脑的 `LabTwin.exe` 旁或 `Knowledge` 目录，打开「选择记忆与技能」即可勾选。各机器人保留各自已部署的版本。见[整理与复用](docs/knowledge.md)。

## 在飞书中运行命令

首次部署收尾可从计算绘图、中文 PDF、专业问答和飞书文档中任选一项试用。图表沿用 Zou_lab_control_v3 的科学绘图样式和 Helvetica Light，PDF 默认使用实验室模板。可临时指定风格，也可请机器人以后只为自己使用某种格式。需要源码时请明确提出。

回答边生成边显示。运行中可以随时提问、补充要求或叫停，不需要固定说法，由模型自己判断。详见[运行中继续对话](docs/research.md)。

同一台机器人的成员共享已发布的 Memory、Skills、审核通过的新增知识以及 Owner 级用户安装的公共包。每个人在不同私聊、群和话题中保留独立上下文和工作目录。权限跟随发言人，在私聊和群里一致。

Owner 级成员可以说「安装需要的系统包和 Python 包，再跑一次」，或要求修改并测试 Hermes 的 Python 源码。系统修改随任务结束保存。通过测试后可在私聊发送 `!hermes apply`，再用 `!hermes reload` 重新加载，使用 `!hermes status` 核对。冲突、重载和回退见[运行说明](docs/runtime.md)。

直接发送 `!run python -c "import scipy; print(scipy.__version__)"`，或让机器人用自然语言完成计算。前者不经过模型，后者由 Hermes 调用已选的本机客户端生成判断或工具请求。每次执行在独立的 Linux 容器中进行，按使用者和会话挂入相应工作目录。可用 !bg 提交后台命令。详见[多人使用和科研报告](docs/research.md)。关闭沙盒后，实验操作和 Owner 级成员可以让机器人操作这台电脑，像远程桌面一样使用上面的程序、文件和已配好的 MCP。

## 使用条件

- Windows 10 或 11 x64 和 Microsoft Edge WebView2，或者 [macOS 14 以上](docs/mac.md)。机器人回答和做事都需要已登录的 Codex CLI 或 Claude Code。LabTwin 会检查 Claude Code 版本不低于 2.1.248，桌面版内置 CLI 也可用。订阅或 API 由客户端自行管理。
- 正式运行需要 Docker Desktop 的 Linux 引擎和 Compose v2 或以上版本，以及可用于该场景的本机客户端账号。配置助手与机器人可使用不同的本机客户端。飞书里的名称与头像由应用后台管理。
- 运行数据默认在 `%LOCALAPPDATA%\LabTwin\robots\<id>`。不要上传整个目录。只将允许交给所选客户端的材料用于整理。共享主机须信任宿主机和 Docker 管理者。

## 按需维护

| 目标 | 说明 |
| --- | --- |
| 整理或恢复个人知识与文字技能 | [经验提炼](docs/knowledge.md) |
| 绑定飞书、配置名单、确认实际收发 | [接入与运行](docs/runtime.md) · [实测清单](docs/acceptance.md) |
| 排查故障、恢复任务、备份换机 | [Docker 排障](docs/docker.md) · [数据和迁移](docs/workspace.md) |
| 发布统一运行镜像、分发单个 EXE 或离线包 | [镜像发行](docs/image.md) |
| 更新程序、公共模板或六份任务说明 | [维护者发行](docs/releases.md) |

同一机器人的已发布资料和获准原件由授权成员共享，个人计算文件按会话分开。群内的回复和附件对群成员可见。模型通道使用本机已安装的 CLI，关闭窗口后仍在后台运行。重启电脑后需启动 Docker Desktop，并重新打开一次 LabTwin，等「管理」中显示「模型已连接」再关闭。长时间离线可能漏收消息。

## 开发与验证

界面使用 TypeScript，`ui/zlc/` 复用 Zou_lab_control_v3 的 `apps/desktop/ui/src/fluent`、`scale.ts`、`tokens.css` 和 `fluent.css`。参考检出版本为 `bd443faef5d3fee01078bf2bbe6f3a1313ee6136`。未引用实验控制、采集或仪器后端。对外分发源码前请核对组件授权。

Rust 宿主使用 Tao 和 Wry，界面在 Windows 上由 WebView2 显示，在 Mac 上由 WebKit 显示。程序内嵌界面、任务技能与运行模板。Codex 通过 app-server 接入，Claude Code 使用双向 stream-json 和本次进程专属的 MCP 工具。操作助手沿用本机客户端和登录，并使用本次选择的权限模式。普通部署直接调用程序自己的 Docker 适配器。飞书问答使用独立的模型进程，它只有 Hermes 的工具，工作命令通过 Hermes 插件送到 Linux 容器。沙盒关闭且发言人获授权时，Hermes 直接在电脑上运行命令和调用 MCP，也可以另开一个有完整权限的 Codex 或 Claude Code 进程作子 agent。直接点击「部署」会使用本机检查，不调用配置助手规划。输入文字后点击「发送」则由配置助手处理。

在 Windows x64 使用 Node.js 24、PowerShell 7、Rust MSVC、Visual Studio C++ Build Tools 和 Windows SDK。有相邻的 v3 开发环境时，构建脚本可复用对应工具。Cargo 构建缓存单独存放。

```powershell
npm ci
npm run build
npm run verify
```

自动检查需要 Python 3、PyYAML、python-dotenv、Pillow，包含 Rust 测试、Python 运行策略和桥接测试、打包后的 WebView2 自检。装好 Playwright 和 Chromium 后可用 `npm run verify -- --ui` 追加浏览器交互检查。使用已装的 Codex 和 Docker Desktop 的组合测试见 [分层验收](docs/verification.md)。每台机器人应在本机构完成私聊验收。[验证记录](VERIFICATION.md)以标明的构建版本为准。

EXE 未做 Windows Authenticode 代码签名，Mac 版没有 Apple 开发者签名。一键更新会核对发布者签名。自己从发布页下载时，请核对来源。
