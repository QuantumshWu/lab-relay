# LabTwin 2.3.0

**[下载 LabTwin.exe · Windows x64](https://github.com/QuantumshWu/lab-relay/releases/latest/download/LabTwin.exe)**　**[下载 LabTwin-macos.zip · macOS 14 以上](https://github.com/QuantumshWu/lab-relay/releases/latest/download/LabTwin-macos.zip)**

[快速入门](docs/start.md) · [在 Mac 上使用](docs/mac.md) · [在 Linux 服务器上使用](docs/linux.md) · [版本与校验值](VERIFICATION.md)

LabTwin 在自己的电脑上运行飞书机器人，给实验室的人用。机器人就是 Claude Code，在 Docker 容器里工作。模型的回答来自这台电脑上已经登录的 Codex 或 Claude Code 订阅，也可以来自你填写的一个按量计费的 API。容器里不用登录，也拿不到密钥。

- **做事**　回答问题、写代码、计算、画图、写带公式的 PDF、处理文件、读写飞书文档和日程。每条消息有自己的卡片，边做边更新，最下面一行用颜色标明是在做、暂时卡住、停了还是已结束。做的过程中可以接着说话，它几秒内就看到。可以让它一直做到某个目标达到为止。`/stop` 立即停下。
- **在群里**　它听得到群里的话，自己判断要不要开口，不必 @。
- **操作这台电脑**　关闭沙盒后，得到授权的人可以让机器人像坐在电脑前一样使用上面的程序、文件和 MCP，例如实验控制程序。
- **积累经验**　可以把自己的记忆、技能和对话整理成资料交给机器人。机器人也会把聊天里大家用得上的事记进共享经验。
- **更新**　有新版时在窗口上方点一次，程序和所有机器人一起更新。

## 需要什么

- Windows 10 或 11 x64，或者 Apple 芯片的 Mac，macOS 14 以上。也可以用 Ubuntu 22.04 或 24.04 x64 的[服务器](docs/linux.md)。
- Docker Desktop。Windows 上没有时，LabTwin 可以代为安装。
- 已经登录的 Codex 或 Claude Code，命令行版和桌面版都可以。两个都有时，每台机器人可以分别选择。都没有时，可以给机器人填一个 [API](docs/agent.md#用-api)。
- 手机上的飞书，用来扫码创建机器人。

打开 LabTwin，点「部署」，用飞书扫码，就可以在飞书里和机器人说话了。运行环境在第一次部署时自动下载，同一台电脑上的机器人共用一份。

发给同学时只发 `LabTwin.exe` 或 ZIP。旁边的 `Knowledge` 和 `ChatGPT` 文件夹是自己的资料，不要一起发。

## 文档

| 想做什么 | 看哪里 |
| --- | --- |
| 部署、更新、搬到别的电脑 | [快速入门](docs/start.md) · [数据在哪里](docs/workspace.md) |
| 在飞书里使用、成员权限、操作电脑 | [使用机器人](docs/research.md) |
| 选择模型，让配置助手帮忙 | [机器人和配置助手](docs/agent.md) |
| 把自己的经验交给机器人 | [整理研究经验](docs/knowledge.md) |
| 没有回答、启动不了 | [排查问题](docs/docker.md) · [准备 Docker](docs/prereqs.md) |
| 了解它怎样连接飞书、谁能看到什么 | [接入与边界](docs/runtime.md) |
| 试用时核对什么 | [飞书实测](docs/acceptance.md) |
| 构建镜像、发布新版 | [运行镜像](docs/image.md) · [发布与更新](docs/releases.md) · [维护者的检查](docs/verification.md) |

## 开发

| 目录 | 内容 |
| --- | --- |
| `native/` | 桌面程序，Rust。窗口用 Tao 和 Wry，在 Windows 上由 WebView2 显示，在 Mac 上由 WebKit 显示。Linux 上没有窗口，页面由程序在本机的 HTTP 上提供 |
| `ui/` | 窗口的页面，TypeScript。`ui/zlc/` 是 Zou_lab_control_v3 的界面组件，版本 `bd443faef5d3fee01078bf2bbe6f3a1313ee6136` |
| `assets/runtime/` | 机器人容器里的 Python 程序，随桌面程序分发 |
| `assets/image/` | 运行镜像的配方 |
| `assets/tex/` | [中文物理报告模板](assets/tex/README.md) |

在 Windows x64 上需要 Node.js 24、PowerShell 7、Rust MSVC、Visual Studio C++ Build Tools 和 Windows SDK：

```powershell
npm ci
npm run build
```

结果是 `dist/public/LabTwin.exe`。Mac 版见[在 Mac 上使用](docs/mac.md#自己制作)，Linux 版见[在 Linux 服务器上使用](docs/linux.md#自己制作)。

EXE 没有 Windows 代码签名，Mac 版没有 Apple 开发者签名。窗口里的一键更新会核对发布者的签名，自己下载时请从上面的链接下载。用到的其他软件见 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)。
