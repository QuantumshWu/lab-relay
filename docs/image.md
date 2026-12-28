# 运行镜像

机器人在 Docker 里使用一个公开的[镜像](https://github.com/QuantumshWu/lab-relay/pkgs/container/labrelay-hermes-feishu)，第一次部署时自动下载，约 1 GB，不需要 GitHub 账号。同一台电脑上的机器人共用一份，机器人容器、工作容器和每段对话的容器都用它。Intel、AMD 和 Apple 芯片各有自己的版本，Docker 会选对。

里面有 Python 3.14 和常用的科学计算、文档处理库，XeLaTeX、中文字体和实验室的[报告模板](../assets/tex/README.md)，编译器、Git、FFmpeg、Node，以及飞书的 lark-cli。没有 Claude Code：它由 npm 从发布者那里安装到这台电脑的 Docker 卷 `labtwin-programs`，版本和校验值写在 `assets/runtime/policy/brains/package-lock.json`。

LabTwin 内置了镜像的校验值，核对一致才使用。

## 离线包

访问不了 `ghcr.io` 的电脑可以用离线包，也就是同一个镜像的文件，在发布页下载：Intel 和 AMD 用 `labtwin-linux-amd64-2.0.0-r1.tar`，Apple 芯片用 `labtwin-linux-arm64-2.0.0-r1.tar`。Windows 上放在 `LabTwin.exe` 旁边，Mac 上放在个人文件夹的 `LabTwin` 里，再点「部署」。

`LabTwin.exe --image-info` 显示这台电脑需要的镜像、文件名和校验值，`LabTwin.exe --verify-image` 核对离线包。Claude Code 仍要从 npm 下载，飞书和模型也需要网络。

## 清理

「管理 → 镜像」列出这台电脑上的 LabTwin 镜像，没有机器人使用的可以删除。

## 维护者：修改镜像

配方是 [assets/image/Dockerfile](../assets/image/Dockerfile)，两种处理器共用。外部来源都固定：基础镜像按摘要，Debian 软件包按存档的日期，Python 包按 `requirements.txt` 里的校验值，其余文件按 SHA-256。

`assets/runtime` 里的程序不在镜像里，随 LabTwin 分发。只改它们时不用重做镜像。

1. 修改配方。
   - Debian 软件包要更新时，把 `assets/image/apt` 里两个 `.mirrors` 文件的日期改成新的。
   - Python 包写在 `requirements.in`，再按 `requirements.txt` 第二行的命令重新生成。
   - 不要去掉已有的软件包，Owner 自己安装的软件可能依赖它们。
2. 把 Dockerfile 里的 `ARG VERSION`、`native/src/image.rs` 的版本和 `assets/runtime/compose.yaml` 里的标签改成新的。已经发布的标签不会被替换。
3. 在本机试做。它会构建镜像，再试其中的工具、画图和排版：

   ```powershell
   python -B tools/image.py build labtwin:trial
   ```

   想让 LabTwin 使用它，先设置环境变量 `LABTWIN_TRIAL_IMAGE=labtwin:trial`，再构建调试版。正式版不认这个变量。

4. 建一个草稿 Release，在主分支手动运行 [publish-runtime](../.github/workflows/publish-runtime.yml)。两种处理器各自构建、试用并上传，然后合成一个标签，离线包放进草稿。没有改动的层沿用上一个已发布的镜像，成员只下载改动的部分。
5. 把任务生成的 `channel.json` 放到 `assets/image/channel.json`，再构建 LabTwin。
