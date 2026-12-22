# 在 Windows 准备 WSL 和 Docker Desktop

LabTwin 在本人同意后可以打开 Windows 的 WSL 安装器、通过 WinGet 安装 Docker Desktop，并打开 Docker Desktop。管理员凭据只在 Windows 本身的安全提示中输入。本人阅读并决定是否接受许可。程序不会点击 UAC、接受协议、重启电脑或自动添加 Windows 用户组权限。

## 看懂本机检测

优先复用已经就绪的本机 Docker Desktop Linux 引擎和 Compose。能直接使用的现有引擎无需为此重新安装 WSL。默认检测 Windows 的系统 WSL 启动器、当前用户的 WinGet 应用执行别名、Docker Desktop 的标准全机与个人安装位置。使用自定义目录的电脑应先核对原有安装，避免重复安装。

| 检测结果 | 可以做什么 |
|---|---|
| 明确缺少 WSL | 确认安装。Windows 可能要求本机管理员批准。系统若提示重启，请保存工作后自行重启，再打开 LabTwin 点「续办」。 |
| WSL 版本太低或状态不明 | 检查 Windows 更新、虚拟化与 WSL 状态。旧版 WSL 可按微软文档更新。程序不会自动改 BIOS 或强制更换后端。 |
| WSL 已就绪，尚无 Docker Desktop | 核对 WinGet 安装目标及 Docker 官方安装窗口。如看不到 WinGet，检查应用安装程序与执行别名，也可以使用 Docker 官网安装包。 |
| Docker Desktop 已安装但尚未启动 | 同意后打开现有程序，并等待引擎最多约 3 分钟。首次使用可能出现许可窗口。若本人不同意，暂停部署。 |
| 窗口显示就绪，终端报告管道拒绝访问 | 请核对本机客户端的单次 Docker 命令审批和系统限制，无需重装。 |
| Docker Desktop 已打开但引擎未就绪 | 检查首次使用提示、Linux 容器模式、资源和引擎错误。等待启动完成，再点「续办」。 |
| 本机引擎和 Compose 均通过检测 | 可以继续准备镜像、个人实例和飞书。正式接入仍要单独通过自检和真人收发验收。 |

## 安装范围

WSL 的安装动作使用 `wsl.exe --install --no-distribution`，跳过额外 Linux 发行版。仅调用 Windows 系统目录的程序，使用 Windows 正常管理员授权流程。[微软 WSL 安装说明](https://learn.microsoft.com/windows/wsl/install)与[参数说明](https://learn.microsoft.com/windows/wsl/basic-commands)列出了管理员要求和安装选项。

Docker 的 WSL 后端要求 WSL 2.1.5 或更高版本，并对 Windows 版本、硬件虚拟化和内存有要求。启动后仍需由本人处理服务协议。详见 [Docker Desktop 官方安装页](https://docs.docker.com/desktop/setup/install/windows-install/)。

LabTwin 只用 WinGet 的 `winget` 源精确查找 `Docker.DockerDesktop`。部分版本的 [WinGet 包清单](https://github.com/microsoft/winget-pkgs/blob/master/manifests/d/Docker/DockerDesktop/4.98.0/Docker.DockerDesktop.installer.yaml)会在默认参数中附带自动接受许可的开关。因此使用 [WinGet 的完整参数替换功能](https://learn.microsoft.com/windows/package-manager/winget/install)，仅为当前 Windows 账户安装，把 `install --user --backend=wsl-2` 传给安装器。保留交互界面，不申请重启或自动接受来源条款。如组织策略禁用相应功能，请联系本机管理员，勿绕过管理策略。

## 安装中断

Windows 授权取消、安装程序返回错误或状态尚未确认时，请先看原安装窗口。环境准备使用跨进程互斥，避免不同向导同时启动系统安装器。30 分钟内未获完整结果时，界面会报告超时，程序不会强行终止仍在运行的 Windows 安装器。关闭窗口、退出账号或强制结束程序后，请先核实系统实际状态，再决定是否重试。
