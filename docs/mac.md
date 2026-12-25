# 在 Mac 上使用 LabTwin

功能和 Windows 版相同，其他文档同样适用，这里只写不同的地方。需要 macOS 14 或以上，Apple 芯片和 Intel 都能用。

**第一次打开**　下载 [LabTwin-macos.zip](https://github.com/QuantumshWu/lab-relay/releases/latest/download/LabTwin-macos.zip)，解压后把 LabTwin 拖进「应用程序」再打开。它没有 Apple 开发者签名，macOS 会先拦下来。打开「系统设置 → 隐私与安全性」，在靠下的位置点「仍要打开」，再确认一次。以后直接打开。

**准备**　从 [Docker 官网](https://docs.docker.com/desktop/setup/install/mac-install/)安装最新的 Docker Desktop，打开一次并等它就绪。以前装过的请先更新到 4.100 或以上，更早的版本处理共享文件有错误。Apple 芯片的 Mac 如果询问是否安装 Rosetta，请同意，运行机器人要用它。Mac 不需要 WSL。Codex 或 Claude Code 装好并登录后，LabTwin 会自己找到，也认得终端里设置的路径和代理。

| | Windows | Mac |
| --- | --- | --- |
| 自己的 `Knowledge`、`ChatGPT`、`Twin*.md` 和离线包 | `LabTwin.exe` 旁边 | 个人文件夹里的 `LabTwin` |
| 机器人的数据 | `%LOCALAPPDATA%\LabTwin` | `~/Library/Application Support/LabTwin` |
| 机器人在电脑上写的命令 | PowerShell | zsh |
| 实验程序目录 | `.py`、`.ps1`、`.exe` | `.py`、`.sh`、可以直接运行的程序 |

**访问询问**　关闭沙盒后，macOS 会依次询问是否允许 LabTwin 访问「桌面」「文稿」「下载」和局域网，请都点「允许」，机器人才能读这些文件、连上局域网里的仪器。外接磁盘在第一次用到时才问。更新后可能会再问一次。

**速度**　运行镜像是 Intel 版。Apple 芯片的 Mac 由 Docker Desktop 用 Rosetta 转换后运行，机器人在容器里做大计算会慢一些，直接在电脑上运行的程序不受影响。Docker Desktop 的设置请保持默认。换成 Docker VMM 就不能用 Rosetta，会慢很多。

**关闭**　关掉窗口或退出 LabTwin 后，机器人继续回答。注销或重启 Mac 后，先启动 Docker Desktop，再打开一次 LabTwin。

## 自己制作

只能在 Mac 上制作。需要 Xcode 命令行工具、Node.js 24 和 Rust，Rust 要有 `aarch64-apple-darwin` 和 `x86_64-apple-darwin` 两个目标。

```sh
npm ci
node tools/mac.mjs
```

结果是 `dist/mac/LabTwin-macos.zip`，同时适合两种芯片。
