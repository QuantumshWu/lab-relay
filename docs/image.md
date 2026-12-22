# 一个 EXE，一份公共镜像

将 `LabTwin.exe` 单独发给成员。首次部署会从公开的 [GitHub 容器仓库](https://github.com/QuantumshWu/lab-relay/pkgs/container/labrelay-hermes-feishu) 下载 Linux amd64 镜像，并与程序内置的 SHA-256 摘要核对。下载约 1.84 GB。Docker 报告的逻辑大小约 6.76 GB，实际新增占用受已有缓存影响。成员无需登录 GitHub、克隆仓库、安装 TeX 或在本机构建镜像。

镜像内置 Hermes、飞书适配器、lark-cli、NumPy、SciPy、Matplotlib、XeLaTeX、Helvetica Light、中文字体和 [LabTwin 物理模板](../assets/tex/README.md)。每个机器人的网关与计算容器复用同一个镜像。生成 PDF 时用它启动一个断网、只读的临时容器，只传入 TeX 正文，编译后自动移除。模型客户端留在 Windows，每个机器人独立保存授权、知识、会话和工作卷。

图表样式来自 Zou_lab_control_v3 的 Rust 模块。维护者在本机使用 Python、fontTools 和 rustc，运行 `python -B tools/export_plot.py <Zou_lab_control_v3 目录>`。它编译原始 style.rs，导出 PlotStyle 和派生参数，重建旧字体的 TrueType 表并核对每个编码字符的轮廓与度量。构建镜像只需要仓库中已有的导出文件。Matplotlib 和 PGFPlots 复用同一组颜色与线宽，独立图使用自动留白。计算可用普通 pyplot，或使用 labplot 的 curve、fit、uncertainty、threshold 和 context。

## 检查与离线使用

运行 `LabTwin.exe --image-info` 可查看镜像、模板标记、下载量和离线归档摘要。本机已有匹配镜像时直接复用。在无法访问 GHCR 的电脑上，把同版离线包解压到私人目录，确保 `labtwin-linux-amd64-r13.tar` 在 EXE 旁。程序导入前会校验整个文件。飞书以及需要联网的模型仍需联网。镜像同名但内容不同，或离线包损坏时，程序会停止并提示原因。

## 维护者更新

镜像分两层。底座包含上游 Hermes、中文排版所需的系统包和全部锁定的依赖，完整配方是 [base.Dockerfile](../assets/image/base.Dockerfile)，很少变动。运行镜像由 [Dockerfile](../assets/image/Dockerfile) 在底座上加入 LabTwin 自己的文件，已有旧版的成员只需下载这一小层。

机器人策略 `assets/runtime` 随 EXE 分发并挂载进容器，改动后重建 EXE 即可，成员点「应用新版」生效。改动 `assets/runner`、`assets/tex` 或图表样式时，按下面的步骤发布运行镜像。

### 发布运行镜像

1. 更新 [构建脚本](../tools/image.py)、Dockerfile、Compose 与客户端中的版本和内容标记。仅处理公共依赖，切勿导出成员容器。
2. 在主分支手动运行 [镜像发布](../.github/workflows/publish-runtime.yml)，image 选 runtime。它在独立工作区构建并测试，核对清单与每层摘要，再推送原始清单。每次镜像变更使用新标签，已发布的标签不会被覆盖。
3. 记下成功任务输出的清单摘要。用干净的 Docker 配置匿名拉取该摘要并验证。使用支持 OCI 导出的 Docker Desktop 保存镜像，运行 `python -B tools/lock_release.py <导出文件> --digest <sha256:摘要> --output <外部目录>/labtwin-linux-amd64-r13.tar --write-pin`，生成固定的 [发行清单](../assets/image/channel.json) 与离线归档。制备归档需 Python 3.11 以上。
4. 运行 `npm run verify`。在 Windows Docker Desktop 上用 `python -B tests/single_image.py dist/public/LabTwin.exe` 核验独立 EXE、镜像复用和中文排版，再运行 `pwsh -File tools/package.ps1`。需要离线包时追加 `-Offline -Archive <离线归档路径>`。只分发经过验证的发行文件，不打包成员数据。

### 升级 Hermes、系统库或其他依赖

锁与已发布的底座不一致时，构建会报错停止。先换底座，再发布运行镜像。

1. 改锁。Debian 安全更新运行 `python -B tools/lock_debian.py`，它在上游镜像内解析排版包和待装的安全更新，改写 [debian-packages.json](../assets/image/debian-packages.json)。升级 Hermes 时先改构建脚本的 `HERMES` 和 base.Dockerfile 的 `FROM`，再运行同一命令。飞书插件、lark-cli 和字体锁在构建脚本，科学计算包锁在 [science.json](../assets/image/science.json)。
2. 把构建脚本的 `BASE_TAG` 改成新标签，在本机试建。它从上游重新构建，核对镜像内的版本与锁一致，再叠加当前运行层，测试绘图与离线排版。两个目录都放在仓库之外，输出目录须为空。

   ```powershell
   python -B tools/stage_runtime.py --base --local --cache <缓存目录> --output <输出目录>
   ```

3. 提交后在主分支运行镜像发布，image 选 base。把任务末尾输出的 `BASE` 和 `BASE_LOCKS` 填回构建脚本，Dockerfile 首行换成同一摘要。
4. 按上一节发布新的运行镜像。

r13 保留 ZLC 绘图样式、Helvetica Light 和 XeLaTeX。状态追问直接返回执行记录，不会重新启动原任务。[查看构建记录](https://github.com/QuantumshWu/lab-relay/actions/runs/50803118434)
