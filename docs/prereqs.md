# 准备 Docker

机器人在 Docker Desktop 里运行。Docker 已经可以使用时，LabTwin 直接使用，不改动它。Mac 上请从 [Docker 官网](https://docs.docker.com/desktop/setup/install/mac-install/)安装，Linux 服务器用 Docker Engine，见[在 Linux 服务器上使用](linux.md)。下面说的是 Windows。

LabTwin 可以代为安装 WSL 和 Docker Desktop，每一步都先问你。管理员确认、Docker 的协议和重启由你自己完成，程序不会替你点。

| 窗口显示 | 怎么办 |
| --- | --- |
| 没有 WSL | 同意安装。Windows 可能要求管理员确认。提示重启时，保存工作后重启，再打开 LabTwin 点「续办」 |
| WSL 太旧或不能启动 | 按提示更新 WSL，检查 BIOS 里的虚拟化。Docker 需要 WSL 2.1.5 或以上 |
| 没有 Docker Desktop | 同意安装。没有 WinGet 时，从 [Docker 官网](https://docs.docker.com/desktop/setup/install/windows-install/)下载安装 |
| Docker 没有启动 | 同意打开它。第一次会显示协议，请自己阅读后决定 |
| Docker 已打开但还没有就绪 | 等它启动完，确认用的是 Linux 容器，再点「续办」 |

WSL 用 Windows 自带的 `wsl.exe --install --no-distribution` 安装，不另装 Linux 发行版。Docker Desktop 用 WinGet 的官方来源安装，只装给当前账户，保留安装界面。单位的电脑禁止安装时，请联系管理员。

LabTwin 认得 Docker Desktop 的两个标准安装位置：全机的 `%ProgramFiles%\Docker\Docker` 和当前账户的 `%LOCALAPPDATA%\Programs\DockerDesktop`。它只连接这台电脑上的 Docker，不使用远程的 Docker 和 Windows 容器。

安装时关掉了窗口，或者安装程序报错，先看 Windows 和 Docker 自己的安装窗口，再重新打开 LabTwin。它会从实际状态接着做。
