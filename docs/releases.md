# 公共版本怎样更新

发布者维护一份已经试用过的 LabRelay。成员只需从受信渠道取得公共程序，选择本机需要更新的实例。个人知识、技能、飞书凭据、模型接入、白名单和会话留在本机。

**适用范围**　当前实现支持 GitHub 公开仓库。下载前会核验实验室的发行签名。程序不会自行安装新版本、批量停机、执行来自群聊的脚本或发布任何内容。若程序包含实验室私有代码，请沿用组织内部的软件分发方式。

公共运行镜像与 Windows EXE 分开发布。镜像变更时先发布 [GHCR 镜像](image.md)，再用得到的仓库及固定摘要构建 EXE。仅更新任务说明时不用重建镜像。旧渠道中依赖 run_action 的 0.4 任务说明不兼容，请发布新版任务说明或取消旧订阅使用内置版本。签名任务说明会直接影响本机助手执行的内容，发布前需审阅其权限要求和操作范围。

## 第一次建立发布渠道

由发布者在安装了 Node.js 的 Windows 主机上操作。在项目根目录运行以下示例前，先把 `your-lab/lab-relay` 换成实验室真实仓库。密钥目录必须在代码仓库之外，并限制仅发布者可读。

```powershell
$keyDir = Join-Path $env:LOCALAPPDATA 'LabRelayReleaseKeys'
node tools/release.mjs init your-lab/lab-relay $keyDir
```

脚本拒绝复用非空目录。`private.pem` 是未加密的签名私钥，应离线保管并按实验室要求做好受保护的备份。不要把它放进 Git、同步盘、聊天、更新包或共享目录。只将 `channel.json` 发给成员，通过另一个可信渠道公布仓库全名及 64 位十六进制指纹。

成员在左下角「更多」中打开「软件更新」，点「导入渠道」，核对仓库与指纹。公钥字段 `publicKey` 是 RSA-3072 模数的无填充 Base64URL，公钥指数固定为 65537。指纹为解码后 384 字节模数的 SHA-256 大写十六进制。收到渠道文件后，可在文件所在目录独立计算公钥指纹。

```powershell
node -e "const c=JSON.parse(require('node:fs').readFileSync('channel.json','utf8')); console.log(c.repo, require('node:crypto').createHash('sha256').update(Buffer.from(c.publicKey,'base64url')).digest('hex').toUpperCase())"
```

指纹不匹配时解除订阅并重新核对。更换或丢失私钥后，用新目录生成新密钥，重新通过受信路径分发渠道和指纹。现有签名无法替代首次建立信任。

## 发布者准备一次发行

在 `package.json` 和 `native/Cargo.toml` 中同步更新三段式版本号并重建。确认构建产物就是本次代码生成的版本，先在试用机跑过安装、知识导入、回退、飞书验收和重启测试。签名工具读取 Cargo 版本，不会替你检查 EXE 内嵌版本。

```powershell
$keyDir = Join-Path $env:LOCALAPPDATA 'LabRelayReleaseKeys'
node tools/release.mjs sign $keyDir dist/LabRelay.exe dist/release
```

输出目录必须为空。脚本只在本地生成 `LabRelay.exe` 和 `labrelay.json`。发布者将这两个文件上传至指定仓库的正式 Release，标签严格采用 `v主版本.次版本.修订号`，并标为最新正式版。不要覆盖已发布过的版本，修订应递增版本号。GitHub 的[最新发行附件链接](https://docs.github.com/en/repositories/releasing-projects-on-github/linking-to-releases)负责指向当前清单。

## 只更新任务技能

只改任务说明时无需重建 EXE。发布者审阅 `assets/skills` 中 deploy、health、knowledge、migrate、repair、upgrade 六个子目录的 `SKILL.md`，确认可以公开，然后复用原有渠道密钥在项目根目录执行以下命令。示例的修订号为 7，每次内容变动都要递增。

```powershell
$keyDir = Join-Path $env:LOCALAPPDATA 'LabRelayReleaseKeys'
node tools/release.mjs skills $keyDir 7
```

默认输出 `dist/labrelay-skills.json`。末尾可另传文件路径。已有文件不会被覆盖。把这个 JSON 作为该仓库最新正式 Release 的同名附件，保留既有程序与清单。后续发布新 EXE 时，最新正式发行也应带上这份技能包。仓库若禁止修改已发布的附件，需创建新的正式发行。

成员在「更多」的「软件更新」页点「更新任务技能」后，程序用已信任的仓库和公钥核验六份说明及修订号。每项限 32 KiB UTF-8 文字，总包限 256 KiB。下载或验证失败不会替换旧包。同一渠道和公钥下的本机缓存拒绝倒退或同号不同内容。要撤回有误的说明，可以把正确内容以更高修订号重新签发。

技能缓存在 `%LOCALAPPDATA%\LabRelay`，按仓库和公钥分开存放。每次开始任务会重新验签。未订阅或没有对应缓存时使用内置说明。该包只改变任务指导文字，不会加载新程序或扩大本机操作范围，个人知识和技能不随之更新。

## 成员使用

检查更新时，程序通过系统 curl 从 GitHub 拉取公开清单，校验仓库和公钥签名。检查过程不上传本机实例信息。启用自动检查只影响检查时机。成员确认下载后，程序按签名版本拼出固定的发行附件路径，校验文件长度和 SHA-256，将 EXE 放到 `%LOCALAPPDATA%\LabRelay\updates` 下独立目录，打开资源管理器供成员手动运行。

打开已核验的新程序，先选机器人，再选「更新运行模板」和本地助手。助手只将当前实例切换到程序内置的模板。要同时更新本机的多个实例，从左下角「更多」进入「软件更新」，核对目标范围并停机后再点「批量更新」。更新应用程序、任务说明、公共模板和个人知识分别进行。

启动新向导仍会识别原实例。确认没有待完成的任务，停机后再更新实例模板。若固定镜像已变化，先下载新镜像，再进行启动前自检。原本已停止的实例按本人意愿保持停机。原本在线的实例恢复服务后须用飞书实测。模板只涉及 `compose.yaml` 和 `policy/`。上一个模板保存在实例的 `runtime-backups` 下。切换失败会尝试恢复旧文件。中断后请保持停机并重试升级，程序会先恢复中断前的模板。若本机的 `state` 已被新版 Hermes 迁移，切换旧模板不会逆转数据库迁移，应提前停机并按机构规定另存受保护的完整数据备份。

### 维护者发布前自检

从仓库根目录运行 `npm run verify`，检查本机构建、Rust 测试、Python 启动策略测试及打包后 WebView2 自检。配置好浏览器测试依赖后可用 `npm run verify -- --ui` 追加界面测试。记录本次 EXE 的版本和 SHA-256，签名前确认发布的就是已验证文件。

再用测试电脑核对两类结果。先从「更多」打开「助手联调」，分别使用支持的真实客户端，确认计划、问题、回复和完成报告能双向到达。然后在临时试点实例测试模板切换、错误处理、断点恢复、个人资料保留、容器自检和重建。最后在飞书中检查私聊、群内点名、未授权拒绝及一条已知知识。未能实测的项目单独列出。联调和离线测试都不能代替这些外部验证。

### 发行完整性与测试范围

更新程序使用 [Windows BCrypt](https://learn.microsoft.com/en-us/windows/win32/api/bcrypt/nf-bcrypt-bcryptverifysignature) 校验 RSA-PSS、SHA-256 和 32 字节盐。签名数据按 UTF-8 编码，依次写入 `LabRelay-release-v1`、仓库名称、三段式版本号、`LabRelay.exe`、文件字节数、SHA-256 小写十六进制。每项末尾均为单个 LF。签名使用无填充 Base64URL。清单不能指定任意下载地址、程序参数或目标目录。

这是 LabRelay 自有发行核验机制。Windows Authenticode 证书签名、首次安装包来源验证和组织软件审批仍需分别处理。该机制也无法替你审核发布者所签代码。

```powershell
pwsh -NoProfile -File tools/native.ps1 test update::
```

上述离线测试在内存中生成一次性密钥，验证 Node.js 生成的签名可被 Windows 核验，并检查篡改后的来源、版本、签名、长度、摘要和二进制内容均被拒绝。离线测试无法验证实际 GitHub Release 是否存在、网络代理或重新部署后的飞书消息是否送达。
