# LabRelay · 实验室个人专家助手

**[下载 Windows x64 版 LabRelay.exe](https://github.com/QuantumshWu/lab-relay/releases/latest/download/LabRelay.exe)**　[发行与校验文件](https://github.com/QuantumshWu/lab-relay/releases/latest)　[快速入门](docs/start.md)

首次部署会从 GHCR 匿名拉取固定摘要的公共镜像。也可在另一台电脑提前拉取或[下载离线镜像](https://github.com/QuantumshWu/lab-relay/releases/download/v0.6.2/labrelay-hermes-amd64.tar)，将 TAR 与 EXE 放在同一目录。

```sh
docker pull ghcr.io/quantumshwu/labrelay-hermes-feishu:1.0.4-2.0.1-r1
```


双击 `LabRelay.exe`，让本机的 Codex 或 Claude Code 带你部署和维护飞书机器人。每台指定电脑可以运行多个独立的 Hermes 实例，每个实例使用自己的飞书应用、成员名单和知识。

## 0.6.2 连接修复

扫码后等待飞书 WebSocket 握手成功，再向指定机器人私聊发送测试。启动线程不会提前显示「已连接」。如果网络超时，网关会自动重试。无需再次扫码或创建应用。连续到达的请求独立排队。只有在可信的测试群里才需要额外测试群聊。

从旧版升级时，先在「运行维护」停止目标机器人的服务，再在新版选择同一机器人和「部署机器人」。已绑定的应用、名单、知识和工作目录会继续使用。

## 第一次部署

选本机已登录的 Codex 或 Claude Code，填名称和专业方向，点「开始部署」。已有实例优先点「续办」。程序检查本机环境、复用镜像、接入你选定的客户端，直接进入缺少的飞书绑定或成员核对。标准流程不发起模型规划，不再要求选择模型供应商。

已在飞书创建应用时选择「复用已有应用」。扫码创建仅用于新应用。现有应用要在正确的机构配置事件、权限与可见范围，完成发布后在原会话验证回复。凭据通过本机通道交给容器，不能发给聊天助手。

特殊要求可在「自定义部署」中填写。助手接手后可查看实时消息、回答问题、补充要求。常规部署可由助手交回 EXE 继续。详见[快速入门](docs/start.md)和[助手任务](docs/agent.md)。

## 在飞书中运行命令

直接发送 `!run python -c "print(37*271)"`，或让机器人用自然语言完成计算。前者不经过模型，后者由 Hermes 调用已选的本机客户端生成判断或工具请求。Linux 命令在本机器人独立的工作容器中运行，工作文件保存在 /workspace。所有名单成员均有完整工作容器命令权限，适合相互信任的用户。宿主机、Docker 控制端和飞书网关不作为命令执行目标。

## 使用条件

- Windows 10 或 11 x64 和 Microsoft Edge WebView2。委托任务需要已登录的 Codex CLI 或 Claude Code。LabRelay 会检查 Claude Code 版本不低于 2.1.199，本次实测 2.1.351。订阅或 API 由客户端自行管理。
- 正式运行需要 Docker Desktop 的 Linux 引擎和 Compose v2 或以上版本，以及可用于该场景的本机客户端账号。没有助手时仍可从「更多」手工建档和维护。飞书里的名称与头像由应用后台管理。
- 运行数据默认在 `%LOCALAPPDATA%\LabRelay\instances\<id>`。不要上传整个目录。只将允许交给所选客户端的材料用于整理。共享主机须信任宿主机和 Docker 管理者。

## 按需维护

| 目标 | 说明 |
| --- | --- |
| 整理或恢复个人知识与文字技能 | [经验提炼](docs/knowledge.md) |
| 绑定飞书、配置名单、确认实际收发 | [接入与运行](docs/runtime.md) · [实测清单](docs/acceptance.md) |
| 排查故障、恢复任务、备份换机 | [Docker 排障](docs/docker.md) · [数据和迁移](docs/workspace.md) |
| 发布统一运行镜像、分发单个 EXE 或离线包 | [镜像发行](docs/image.md) |
| 更新程序、公共模板或六份任务说明 | [维护者发行](docs/releases.md) |

同一机器人内的工作文件对该机器人的全部名单成员可见。请按保密范围分开建实例。Windows 端模型通道使用已安装的 CLI，关闭向导后仍在后台运行。重启 Windows 后需在 Docker Desktop 就绪时重新打开一次 EXE。长时间离线可能漏收消息。

## 开发与验证

界面使用 TypeScript，`ui/zlc/` 复用 Zou_lab_control_v3 的 `apps/desktop/ui/src/fluent`、`scale.ts`、`tokens.css` 和 `fluent.css`。参考检出版本为 `bd443faef5d3fee01078bf2bbe6f3a1313ee6136`。未引用实验控制、采集或仪器后端。对外分发源码前请核对组件授权。

Rust 宿主使用 Tao、Wry 和 WebView2，程序内嵌界面、帮助、任务技能与运行模板。Codex 通过 app-server 接入，Claude Code 使用双向 stream-json 和本次进程专属的 MCP 工具。操作助手保留本机客户端原有原生工具、登录和审批设置。普通部署直接调用 Windows 适配器。飞书问答使用独立的无宿主机执行工具的模型进程，工作命令通过 Hermes 插件送到 Linux 容器。若终端遇到 Docker 管道权限问题，先对照窗口检查结果，再走当前助手的单次命令审批。

在 Windows x64 使用 Node.js 24、PowerShell 7、Rust MSVC、Visual Studio C++ Build Tools 和 Windows SDK。有相邻的 v3 开发环境时，构建脚本可复用对应工具。Cargo 构建缓存单独存放。

```powershell
npm ci
npm run build
npm run verify
```

自动检查需要 Python 3、PyYAML、python-dotenv，包含 Rust 测试、Python 运行策略和桥接测试、打包后的 WebView2 自检。装好 Playwright 和 Chromium 后可用 `npm run verify -- --ui` 追加浏览器交互检查。使用已装的 Codex 和 Docker Desktop 的组合测试见 [分层验收](docs/verification.md)。本地通过后仍需在目标飞书机构验证。请另做真实联调与验收。[验证记录](VERIFICATION.md)以标明的构建版本为准。

EXE 未做 Windows Authenticode 代码签名。实验室渠道的 RSA 签名用于校验后续软件和任务技能更新。首次分发仍需核对来源。
