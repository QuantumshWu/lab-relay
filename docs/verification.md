# 怎样验证一次部署

## 成员验收

打开「更多」里的「助手联调」。它会使用当前登录的助手，尝试无副作用的原生命令并询问是否收到消息。核对回传结果。正式机器人沿用所选客户端的登录，部署本身不调用模型。联调不操作机器人，不写入飞书，可能消耗模型额度。

正式验收应区分桌面助手、镜像、自检、容器、应用授权和实际收发。即使所有本地测试通过，也要在目标机构核对应用、事件订阅、可用范围、长连接以及私聊和群内点名的实际回复。按[飞书实测清单](acceptance.md)完成正反例。没有看到真实回复时选择「尚未验证」。

## 维护者本地回归

在 Windows x64 使用 Node.js、PowerShell 7、Rust 工具链及 WebView2。Python 需 PyYAML、python-dotenv、Pillow、Playwright 和 Chromium。窗口测试使用单独的桌面与临时目录。完整旅程测试复用相邻 Zou_lab_control_v3 的编译工具，或通过 ZLC_V3_TOOLS 指定等价目录。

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
npm run verify -- --ui --window --codex-local --claude-local --journey --desktop *> build/verify06.log
if ($LASTEXITCODE -ne 0) { throw '验证失败，请检查 build/verify06.log' }
pwsh -NoProfile -File tools/package.ps1 -Offline
```

windows_runtime.py 使用正式 EXE 和 Docker Desktop，验证镜像复用、名单拦截、双实例隔离、工作容器卷和只重建其中一个实例。pilot.py 使用真实 WebView、Codex app-server、Docker 和 Hermes。测试副本增加窗口驱动和专用临时目录，禁用安装器。临时模型发出预设工具调用，测试驱动只对匹配隔离项目和断网验证脚本的命令执行一次测试审批，最后选择「尚未验证」。正式程序不包含驱动或自动审批逻辑。

quick.py 测试默认部署、应用表单、扫码回调、后台模型通道，以及窗口关闭后的计算。它编译一个只将飞书认证回调换为测试返回、禁止安装并关闭容器外网的测试版本。通过真实飞书适配器接收模拟事件，交给 Hermes GatewayRunner。!run 在访问控制通过后直接执行，自然语言指令由实际 Codex 或 Claude Code 客户端生成工具请求。两条路径均验证 Linux 工作容器中的真实文件和命令退出码。飞书发送在 SDK 传输前截获。未授权事件不能产生工作文件。另可用 python -B tests/quick.py resume 验证旧断点和旧模板。

仅在明确需要实际使用当前登录的 Codex 时运行 python -B tests/quick.py live-codex。该项使用本机模型额度，发送不含个人信息的合成样品问题。容器和飞书通信仍保持隔离。

镜像推送、真实模型账号、飞书扫码、机构审批与线上消息需要分别核实。正式版本未发布前不能声称远程升级或真实收发已验收。
