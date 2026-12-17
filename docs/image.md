# 一份公共镜像，多个独立机器人

成员使用 Windows x64 的 LabRelay.exe。每台指定电脑只准备一次 Linux amd64 运行镜像。每人一个 Compose 项目，内含一个网关和一个独立工作容器。二者共用同一镜像。state 目录、计算工作卷、只读发布资料与飞书应用均独立。更换镜像不用复制个人配置。共用 Docker 主机需信任宿主机管理员。

## 成员如何取得镜像

1. EXE 先核对本机已存在的相同版本，匹配则复用。
2. 其次查找 EXE 同目录或 %LOCALAPPDATA%\LabRelay\images 下的 labrelay-hermes-amd64.tar。导入前会校验文件 SHA-256。
3. 如果发行包登记了 GHCR 仓库，则按仓库和固定摘要获取。仓库地址和摘要可以内嵌在 EXE 中。公开包允许匿名拉取。私有包需要本机 Docker 有读取该包的授权。详见 [GitHub Container Registry](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry)。
4. 未登记渠道且没有归档时，EXE 从固定摘要的基础镜像与内置的飞书依赖构建。只有公共材料进入专用构建目录。首次获取基础镜像仍需访问 Docker Hub。

遇到损坏的归档、同名镜像标记冲突、团队渠道不可验证时，会停止并提示原因。请更换错版文件或核对渠道。程序不会静默改用其他来源。离线包只保证镜像可以本地导入。模型、飞书以及助手的实际可用性取决于各自的连接与授权。

## 当前版本

| 项目 | 固定值 |
| --- | --- |
| 本机标签 | labrelay/hermes-feishu:1.0.4-2.0.1-r1 |
| 镜像内容 | Hermes Agent 1.0.4、飞书插件 2.0.1、lark-oapi 1.7.5、requests-toolbelt 1.0.0 |
| 归档 SHA-256 | 833faad8c1e3741933664477a43878eccc2e341f00ff328a553b6626a677216d |
| 镜像清单摘要 | sha256:dbe67e017550e7d927cc581e4d178729ad66185c7400d7a87f298ca024d8ba48 |
| 飞书插件提交 | 4ddf7c2c7ed6d4664e7c17b24f17c20e94225116 |

本版的离线归档为 1,178,081,280 字节。成员端「准备镜像」可由助手执行，以下为维护者可复核的等价操作。只在需要准备镜像且已获授权时使用最后一条。

```powershell
& .\dist\LabRelay.exe --check-host | Out-String
& .\dist\LabRelay.exe --image-info | Out-String
& .\dist\LabRelay.exe --verify-image | Out-String
& .\dist\LabRelay.exe --prepare-image --confirmed | Out-String
```

## 维护者发布一次

把软件源代码和 EXE 放在经批准的仓库、发行渠道。运行镜像建议存放在 GHCR。只发布由公开上游软件组成的镜像，禁止对个人的运行中容器执行 docker commit 或拿实例目录作构建上下文。

先用已验证的归档在 Docker Desktop 上准备好镜像。在项目根目录的 PowerShell 7 中把示例仓库替换成自己的实际目标。默认指令只检查本机归档、镜像摘要和发布目标，不登录、不上传。

```powershell
$repo = 'ghcr.io/example-lab/labrelay-hermes-feishu'
pwsh -NoProfile -File tools/publish-image.ps1 -Repository $repo
```

确认组织的可见范围、再分发许可和包写入权限后，由维护者在自己的 Docker 客户端登录 GHCR。只有在明确决定发布时加上 -Publish。

```powershell
pwsh -NoProfile -File tools/publish-image.ps1 -Repository $repo -Publish
```

脚本只接受与归档一致的本机 manifest，推送固定版本，再按摘要重新拉取核验。通过后才改写 assets/image/channel.json。之后在一台没有本地镜像和 TAR 的试点机验证拉取，再完成[程序构建、验签和发行](releases.md)。确认公开范围之前保持包私有。成员若要免登录拉取，需要维护者自行将纯软件包可见性设为公开，或使用离线包。

没有内嵌渠道的构建也可将 LabRelay.image.json 放在 EXE 旁边。只允许 repository 和 digest 两个字段，digest 必须等于本版已固定的镜像清单摘要。内嵌渠道优先，已发行版本不会被相邻配置改指其他镜像。

## 重建归档

仅维护者使用。Python 3.11 或更高版本，需 requests。使用项目之外的专用缓存。下载器逐层校验 Docker Hub 的上游索引和 linux/amd64 清单，构建器逐项核对飞书插件文件树、两个 wheel、运行层以及完整镜像摘要。输出文件须为新路径。

```powershell
$cache = Join-Path $env:LOCALAPPDATA 'LabRelay-build\image-cache'
python -B tools/fetch_image.py --cache $cache
python -B tools/image.py --cache $cache --archive (Join-Path $cache 'labrelay-hermes-amd64.tar')
```

升级时联动修改上游版本、依赖校验、归档、应用中的固定值、运行模板和测试。给新版本使用新标签，记录确切摘要。先验证新实例和旧版迁移，再通知成员更新。切换前保留上一版程序、镜像和必要的本机备份。不能凭群内指令触发主机执行。
