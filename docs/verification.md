# 怎样验证一次部署

## 成员验收

等飞书长连接就绪，窗口会给出四个可复制的问题。任选一项，在飞书里私聊刚绑定的机器人。搜索时用飞书应用名。窗口不会代发消息。

| 示例 | 核对结果 |
| --- | --- |
| 计算绘图 | 共振拉比振荡的第一峰在 5 μs，周期为 10 μs，能看到曲线图并下载 CSV |
| 中文 PDF | 附件能打开，中文、公式与示意图清楚，瑞利长度约 0.40 mm |
| 专业问答 | 能说出具体项目、判断依据和验证方法。资料不足时明确说明 |
| 飞书文档 | 会用虚构数据新建真实文档，机构内凭链接可读。检查链接和正文 |

收到并核对本次回复后点「已核对回复」，否则点「尚未验证」。这项确认只记录本人核实的私聊结果。其余三项和群聊无需逐项测试。

若处于连接中或已断开，等待后台重试。SDK 线程启动和容器自检通过均可能早于 WebSocket 握手。恢复后发送新测试消息，再核对本次私聊。详见[飞书实测清单](acceptance.md)。

「配置助手」→「测试连接」只检查所选客户端能否找到、是否已登录、能否回答一句话。它不会向飞书发消息，会用极少的模型额度。

## 单文件与镜像验收

检查 `--image-info` 中的 `teamInvite`。公开版必须为 false，内部版为 true。测试二维码使用虚构邀请，本机实际邀请与生成的二维码应按解码后的内容比对，不进入仓库或测试报告。新建应用前必须先完成机构选择，已有应用必须可直接复用。

用 `python -B tests/single_image.py dist/public/LabTwin.exe` 验证独立目录中的 EXE、固定镜像摘要、重复使用和中文排版。干净的 Docker 环境可加 `--cold`，该选项检查没有预装本版镜像或离线包。工具不会删除已有镜像。运行后应能得到一页短文和七页报告，且 Docker 镜像列表保持不变。`python -B tests/quick.py qr` 会在隔离的扫码测试中关闭主窗口，调用 Hermes 的 `lab_report` 工具，检查默认 PDF、显式请求的源码包和按发言人区分的排版偏好。

## 所有者与公共镜像升级

`python -B tests/quick.py qr` 在隔离桌面验证飞书接入、Owner 级写入和重载真实 Hermes 模块、普通成员私聊和群里拒绝维护、源码回退。身份和飞书收发使用合成数据。用 `python -B tests/root_upgrade.py <镜像标签> --apt` 创建一次性测试卷，安装 Debian hello 和本地测试 wheel，再切换到上游内容不同的测试镜像，核对程序、包记录、模块载入、冲突及工作文件。用 `python -B tests/registry_upgrade.py <旧镜像摘要引用> <新镜像摘要引用>` 验证两份公开镜像之间的实际升级。用 `python -B tests/legacy_upgrade.py <旧版引用> <新版引用>` 核对旧版会话的私有包、命令及新增共享依赖。这些测试不使用真实机器人或个人配置。

## 维护者本地回归

在 Windows x64 使用 Node.js、PowerShell 7、Rust 工具链及 WebView2。Python 需 PyYAML、python-dotenv、Pillow、PyMuPDF、Playwright 和 Chromium。窗口测试使用单独的桌面与临时目录。完整旅程测试复用相邻 Zou_lab_control_v3 的编译工具，或通过 ZLC_V3_TOOLS 指定等价目录。

连接状态回归应覆盖线程创建后握手超时、后台重连、握手成功和断开。检查旧连接的成功记录不会覆盖较新的失败记录。只有成功握手才进入私聊验收。点击复制不会自动登记收到回复。测试环境的模拟握手和消息不能计入真实机构的结果。

```powershell
npm ci
npm run verify
npm run verify -- --ui --window --codex-local --journey
```

--codex-local 使用本机 Codex，--claude-local 使用 LABRELAY_CLAUDE_TEST 指向的真实 Claude Code 可执行文件。联调模型由回环 HTTP 服务模拟，客户端必须用原生工具读出随机值。--journey 在隔离的 WebView 测试副本中操作界面，核对自由回答、中途补充、审批、取消、断点恢复、知识和技能两次审阅。系统安装器、外部助手、Docker 和飞书在这一项中由测试程序替代。

## 真实 Docker Desktop 和本地 Codex 串联

--desktop 仅用于已准备好本版镜像、Docker Desktop 和 Codex 的 Windows 测试机。测试用独立的临时实例、合成的样品资料和凭据，容器使用 network_mode=none。运行前请留出空间。它不需要接入真实的实验室应用。

```powershell
$env:LABRELAY_CLAUDE_TEST = (Get-Command claude.exe).Source
npm run verify -- --ui --window --codex-local --claude-local --journey --desktop *> build/verify11.log
if ($LASTEXITCODE -ne 0) { throw '验证失败，请检查 build/verify11.log' }
pwsh -NoProfile -File tools/package.ps1 -Offline
```

windows_runtime.py 使用正式 EXE 和 Docker Desktop，验证镜像复用、名单拦截、双实例隔离、工作容器卷和只重建其中一个实例。pilot.py 使用真实 WebView、Codex app-server、Docker 和 Hermes。测试副本增加窗口驱动和专用临时目录，禁用安装器。临时模型发出预设工具调用，测试驱动只对匹配隔离项目和断网验证脚本的命令执行一次测试审批，最后选择「尚未验证」。正式程序不包含驱动或自动审批逻辑。

quick.py 测试默认部署、应用表单、扫码回调、后台模型通道，以及窗口关闭后的计算。它编译一个模拟飞书认证回调与连接事件、禁止安装并关闭容器外网的测试版本。通过真实飞书适配器接收模拟事件，交给 Hermes GatewayRunner。!run 在访问控制通过后直接执行，自然语言指令由实际 Codex 或 Claude Code 客户端生成工具请求。两条路径均验证 Linux 工作容器中的真实文件和命令退出码。飞书发送在 SDK 传输前截获。未授权事件不能产生工作文件。另可用 python -B tests/quick.py resume 验证旧断点和旧模板。

仅在明确需要实际使用当前登录的 Codex 时运行 python -B tests/quick.py live-codex。该项使用本机模型额度，发送不含个人信息的合成样品问题。容器和飞书通信仍保持隔离。

镜像推送、真实模型账号、飞书扫码、机构审批与线上消息需要分别核实。正式版本未发布前不能声称远程升级或真实收发已验收。

## 专家整理和图文交付

完整套件使用 `npm run verify -- --ui --window --codex-local --claude-local --journey --desktop --parallel`。设置 `LABRELAY_CLAUDE_TEST` 为本机 Claude Code 可执行文件。除基础环境外需要 Pillow、ReportLab 和 openpyxl 生成合成测试材料。正式程序不依赖 Windows Python。

- 用 python -B tests/study.py codex --all 和 python -B tests/study.py claude 在隔离桌面通过真实客户端与模拟模型检查来源清单、桌面同步与选取范围、压缩记录、草稿保存、项目选择和发布。运行 LabTwin.exe --conversation-counts 只打印各来源数量，不显示标题或正文。
- `tests/study_docs.py` 在隔离容器阅读 163 页 PDF、无文字 PDF、Office 文件和 IPYNB。`tests/test_delivery.py` 覆盖同卡更新、竞态、附件失败、越界路径、用户隔离及补图。`tests/live_talk.py` 在断网容器里随机地同时进行 10 段对话，检查每条消息都恰好得到一次回答。`tests/quick.py upgrade` 检查模板更新和个人状态保留。
- 另行选择 `python -B tests/study_live.py --synthetic-topics` 和 `python -B tests/quick.py live-codex` 可使用已登录的 Codex 处理合成资料并消耗模型额度。后者在断网网关内生成图和采样数据，拦截飞书收发。两者都不代替真实飞书私聊验收。

## 全量工作流与跨专业复测

正式 UI 检查纯本地资料及可选对话两种路径。校验官方技能和模板未进入上下文，原文没有作为初始提示批量转发。覆盖一个项目下的记忆、技能选择及授权发布。

`tests/team_study.py` 提供相互独立的虚构资料集，`tests/transfer.py` 的问题只在成稿后发给隔离的 Hermes 实例。配置助手使用通用规则和本轮资料，测试预期不会放入生成提示。使用已登录的本机 Codex 需要额度。仅在需要复测时运行以下命令，各次选用新的本地输出文件。

```powershell
foreach ($profileName in 'film','simulation','sensors','versions') {
    python -B tests/team_study.py --signed-in-codex $profileName
    if ($LASTEXITCODE -ne 0) { throw '初稿或校对未通过' }
    $out = Join-Path $env:TEMP ("labtwin-" + [guid]::NewGuid().ToString() + ".json")
    python -B tests/transfer.py --signed-in-codex $profileName $out
    if ($LASTEXITCODE -ne 0) { throw '问答复测未通过' }
}
```

测试关注新数值复算、撤回条件、缺失输入、只出现一次的实际案例、同名量的不同含义，以及多个版本号各自修饰的对象。自动断言核对关键数值和部分用词，仍需阅读完整回复判断是否误用了前提。测试结果不代表对任何新成员的专业能力作出保证。
