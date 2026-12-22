# Windows 实机操作参考

按本次任务分段执行。先运行第 1 段，之后只处理实测缺口。跨 shell 时重新定义变量。每次执行检查退出码。使用本机 PowerShell，按参数数组调用，避免输出私人路径、身份或凭据。若当地版本不同，查本机 --help 和官方文档再决定替代方案。

## 1. 首先确定实例和真实状态

自定义部署时先处理用户明确提出的特殊要求，常规部署直接调用 continue_deployment 交回桌面。不要重复检查已经核实的项目。仅在需要排障时调用 inspect_instance 获取桌面状态，按需对照终端结果。若窗口报告 engine=true 而终端报告 permissionDenied=true、Docker npipe 拒绝访问或 engine=false，不要重装或反复启动。已经装好的镜像可直接复用。需要实际 Docker 操作时，说明影响，通过本机助手自带的单次命令审批执行具体命令。Codex 当前客户端允许时，为该条 exec_command 设 sandbox_permissions="require_escalated" 并给出具体的 justification，不请求永久授权。若本人拒绝或客户端策略禁止，不可绕过，停在相应步骤并给出可续办的明确原因。

~~~powershell
$lab = {{LAUNCHER}}
$id = {{ID}}
$root = {{ROOT}}
$project = {{PROJECT}}
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
if (!(Test-Path -LiteralPath $root -PathType Container)) { throw '实例尚未建档，先回到 LabTwin 核对' }
Set-Location -LiteralPath $root
$hostInfo = & $lab --check-host | Out-String | ConvertFrom-Json
$hostInfo
$state = & $lab --instance-status $id | Out-String | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or $state.error) { throw '未能核对本机实例及容器归属，请查明原因' }
$state
$docker = @("$env:LOCALAPPDATA\Programs\DockerDesktop\resources\bin\docker.exe","$env:ProgramFiles\Docker\Docker\resources\bin\docker.exe") | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
$engine = @('--host','npipe:////./pipe/docker_engine')
$compose = $engine + @('compose','--project-directory',$root,'--project-name',$project,'--env-file',(Join-Path $root '.env'),'-f',(Join-Path $root 'compose.yaml'))
if ($hostInfo.next -eq 'ready' -and $state.runtimeCurrent -and !$state.permissionDenied) {
    & $docker @engine version --format '{{.Server.Version}}'
    & $docker @engine compose version --short
    & $docker @compose config --quiet
}
~~~

--instance-status 只读，报告模板一致性、知识版本、模型配置文件是否存在、应用字段是否齐全、名单人数及本地服务状态。文件存在不能证明模型可用，日志关键词不能证明真人已收到。切勿打印完整 docker inspect、未过滤日志、compose config 或 .env。始终指定本机管道，不能使用远程 DOCKER_HOST。出现同名项目、路径不符、其他设置容器或不明归属先停下核对。

## 2. 解决所缺的主机条件

- next=ready 直接跳过安装。若 Docker 还没装，先确认 WSL 2。wsl.exe --version 和 wsl.exe --status 可用于复核。只有 WSL 1 不可用不影响 WSL 2。
- next 是 wsl_install、docker_install 或 docker_start 时，结合本人最新授权，用 instance_dialog(action=对应值) 请求一次本人可见的系统操作。它能让安装器和 Docker 窗口独立于当前会话存活，返回后重跑 --check-host。wsl_install 用 Windows 官方 wsl.exe --install --no-distribution。docker_install 仅为当前账户安装 Docker Desktop，使用 WSL 2。
- 你也可以自行检查和修复本机环境。若需要在独立交互终端执行安装，获授权后使用 winget.exe install --id Docker.DockerDesktop --exact --source winget --interactive --no-upgrade --override 'install --user --backend=wsl-2'。不要同时发起两条安装路径。
- next=manual 时读取 detail。已打开 Docker 时请本人在官方窗口处理首次协议，用 ask_user 等本人处理后重查，避免重复启动。遇到管理员确认、重启、授权拒绝则停止对应操作；保留实例，提供续办入口。不要替用户确认协议或重启。每轮轮询有时间上限。
- 引擎就绪后，若 runtimeCurrent=false，先核对服务及备份。确认允许停机且项目归属正确后，按需用 & $docker @compose stop hermes 停止可信旧模板下的服务。旧模板有异常时不要执行它。通过 instance_dialog(action="upgrade") 保存旧模板并换成本版，再重做第 1 段。存在 legacyPlugin 时先说明旧版 state/plugins/feishu 可能遮蔽镜像插件，核对备份后再处理，切勿删除个人配置。

## 3. 直接复用统一镜像

本版统一镜像 {{IMAGE}} 已含 Hermes、飞书、科学计算、XeLaTeX、中文字体和物理报告模板。优先复用本机镜像，缺失时导入已校验的同版离线归档或按固定摘要从 GHCR 匿名下载约 1.8 GB。所有实例共用该镜像，首次生成 PDF 也无需再下载。已选择自动准备时直接执行。窗口已确认 imageReady=true 时跳过本节。若有 imageProblem 先核对，禁止覆盖同名镜像。不要在用户电脑上构建镜像或另装 TeX。

~~~powershell
$tag = {{IMAGE}}
$expected = {{LABEL}}
$archive = {{ARCHIVE}}
$registry = {{REGISTRY}}
$exists = & $docker @engine image ls --quiet --filter "reference=$tag"
if ($LASTEXITCODE -ne 0) { throw '请先核实 Docker 引擎' }
~~~

满足条件后执行下段。--prepare-image 会先核对本机同名镜像和平台，适用于已存在的镜像。导入可能需几分钟，向窗口报告进度，不并发执行。

~~~powershell
$result = & $lab --prepare-image --confirmed | Out-String | ConvertFrom-Json
$result
if ($LASTEXITCODE -ne 0 -or !$result.ready -or $result.tag -ne $tag) { throw '镜像未核实，不启动实例' }
~~~

诊断时可用 & $lab --verify-image | Out-String 核对离线归档，预期 SHA-256 为 {{ARCHIVEHASH}}。严禁从实例目录构建、复制个人数据到镜像、覆盖未经核验的同名镜像、拉取 latest 或绕过摘要校验。下载失败先核对网络、代理及仓库可见性。同一台电脑其他实例无需再下载。

## 4. 设置和自检

- 本机助手选择同时决定机器人模型来源。不要运行 hermes setup 或要求选择 provider，不要复制任何账号文件。部署常规步骤直接交给 continue_deployment，里面会核对已选客户端的本机登录。
- 缺少飞书绑定时，正常自动部署在 LabTwin 窗口选择复用应用或扫码。凭据不可进入聊天、命令参数或环境日志。不要代替本人扫码或重复创建应用。
- 新绑定、名单为空或确需修改时，通过 instance_dialog(action="access") 请本人核对本应用 Open ID，保留有效成员。启用机器人、WebSocket 长连接、im.message.receive_v1 事件，并核对 im:message.p2p_msg:readonly、im:message.group_at_msg:readonly 和 im:message:send_as_bot。若后台要求先连通再保存事件，先限制应用可用范围及名单，再启动。提醒本人在正确的机构完成发布与审批。
- 确认 runtimeCurrent=true、configReadable=true、appReady=true、userCount>0，且模型已配置。保留容器原本的停止状态，未经授权不要启动已停机的实例。

~~~powershell
& $docker @compose run --rm --no-deps --pull never -T hermes /opt/hermes/.venv/bin/python /opt/lab/policy/guard.py --check
if ($LASTEXITCODE -ne 0) { throw '请按失败代码核对原因' }
~~~

同时检查退出码 0 及 LABRELAY_OK。20 查凭据与名单，21 查配置冲突，22 查旧插件、注册和 SDK，23 查知识，24 查策略，25 查环境。仅在本次要求启动且检查通过后执行。

~~~powershell
& $docker @compose up -d --no-build --pull never hermes
if ($LASTEXITCODE -ne 0) { throw '启动失败，需核对本机诊断' }
& $lab --instance-status $id | Out-String
~~~

手动操作只用于排障。启动后窗口约一分钟内重新接上模型，用 inspect_instance 确认 modelOnline 和 workRunning 均为 true。仍未接上时，请本人在任务结束后点「管理」中的「重新连接」。命令在本实例独立 work 容器的 /workspace 执行。新发布的知识需要在获准重建时增加 --force-recreate 重新绑定只读文件，并用新会话复测。分别记录容器、自检、适配器、长连接、实际回复。断线或 No messaging platforms enabled 不可报上线。请本人用新标记进行私聊、群内 @ 和无 @ 对照，核对已审核知识是否生效。用 confirm_delivery 收到本人确认后再报部署成功。
