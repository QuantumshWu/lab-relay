# 公共版本怎样更新

## 两个分发文件

普通构建与验证只生成 `dist/public/LabTwin.exe`。GitHub 上传这一份。公开镜像不需要包含机构邀请。

实验室内部分发时，维护者将飞书的机构邀请海报保存在仓库之外。在打包机上安装 Pillow 和 zxing-cpp，用海报上的实际失效日期运行以下命令。仅当海报注明手机区号限制时才加 `--phone`。

```powershell
npm run build:team -- "D:\Private\invitation.jpg" --expires YYYY-MM-DD --phone +86
```

生成的 `dist/LabTwin.exe` 只发给拟邀请的成员。二维码直接由内置的邀请链接在本机生成。无需另发海报或配置文件。该文件的持有者都能提取邀请信息。切勿公开上传或把它放进镜像。邀请码变更时用新海报重新打内部包即可。已加入机构、已绑定应用的机器人不受邀请失效影响。

发布者维护一份已经试用过的 LabTwin。成员只需从受信渠道取得公共程序，选择本机需要更新的实例。个人知识、技能、飞书凭据、模型接入、白名单和会话留在本机。

**应用内一键更新**　程序内置了发布仓库和签名公钥。它在打开时和之后每六小时查看一次最新的正式 Release，有新版才在窗口上方显示「更新到 v…」。只有本人点击并确认后才会下载和替换，不会自行更新。首次部署只需 LabTwin.exe，统一镜像的校验信息已经内置。若程序包含实验室私有代码，请沿用组织内部的软件分发方式。1.6.11 及更早的版本没有这个按钮，需要最后手动替换一次。

公共运行镜像与 Windows EXE 分开发布。镜像变更时先发布 [GHCR 镜像](image.md)，再用得到的仓库及固定摘要构建 EXE。仅更新任务说明时不用重建镜像。旧渠道中依赖 run_action 的 0.4 任务说明不兼容，请发布新版任务说明，或删除 `%LOCALAPPDATA%\LabTwin\update-channel.json` 使用内置版本。签名任务说明会直接影响本机助手执行的内容，发布前需审阅其权限要求和操作范围。

## 第一次建立发布渠道

签名渠道的工具和校验代码仍然保留，当前窗口没有订阅入口。只发布公开 Release 时，可跳过本节、下一节的签名命令和「只更新任务技能」，直接上传 `dist/public/LabTwin.exe`。

由发布者在安装了 Node.js 的 Windows 主机上操作。在项目根目录运行以下示例前，先把 `your-lab/lab-relay` 换成实验室真实仓库。密钥目录必须在代码仓库之外，并限制仅发布者可读。

```powershell
$keyDir = Join-Path $env:LOCALAPPDATA 'LabTwinReleaseKeys'
node tools/release.mjs init your-lab/lab-relay $keyDir
```

脚本拒绝复用非空目录。`private.pem` 是未加密的签名私钥，应离线保管并按实验室要求做好受保护的备份。不要把它放进 Git、同步盘、聊天、更新包或共享目录。`channel.json` 只含仓库名和公钥，可以公开。

把仓库名和 `channel.json` 里的 `publicKey` 写入 `native/src/update.rs` 的 `REPO` 和 `KEY`，再构建程序。私钥一旦丢失，已经装出去的程序就不再接受任何更新，只能请每个人手动换一次程序，所以一定要备份。

公钥字段 `publicKey` 是 RSA-3072 模数的无填充 Base64URL，公钥指数固定为 65537。指纹为解码后 384 字节模数的 SHA-256 大写十六进制，测试会核对程序里写的就是它。需要时在 `channel.json` 所在目录重新计算。

```powershell
node -e "const c=JSON.parse(require('node:fs').readFileSync('channel.json','utf8')); console.log(c.repo, require('node:crypto').createHash('sha256').update(Buffer.from(c.publicKey,'base64url')).digest('hex').toUpperCase())"
```

更换或丢失私钥后，用新目录生成新密钥，写入程序后重新分发。现有签名无法替代首次建立信任。

## 发布者准备一次发行

在 `package.json` 和 `native/Cargo.toml` 中同步更新三段式版本号并重建。确认构建产物就是本次代码生成的版本，先在试用机跑过安装、知识导入、回退、飞书验收和重启测试。签名工具读取 Cargo 版本，不会替你检查 EXE 内嵌版本。

```powershell
$keyDir = Join-Path $env:LOCALAPPDATA 'LabTwinReleaseKeys'
node tools/release.mjs sign $keyDir dist/public/LabTwin.exe dist/release
```

输出目录必须为空。脚本只在本地生成 `LabTwin.exe` 和 `labrelay.json`。Mac 版先[在 Mac 上制作](mac.md#自己制作)，再对 `LabTwin-macos.zip` 执行同样的命令，得到 `labrelay-macos.json`。发布者将这些文件一起上传至指定仓库的正式 Release，标签严格采用 `v主版本.次版本.修订号`，并标为最新正式版。「管理」中的新版提示只认这种标签。不要覆盖已发布过的版本，修订应递增版本号。GitHub 的[最新发行附件链接](https://docs.github.com/en/repositories/releasing-projects-on-github/linking-to-releases)负责指向当前清单。

## 只更新任务技能

只改任务说明时无需重建 EXE。发布者审阅 `assets/skills` 中 deploy、health、knowledge、migrate、repair、upgrade 六个子目录的 `SKILL.md`，确认可以公开，然后复用原有渠道密钥在项目根目录执行以下命令。示例的修订号为 7，每次内容变动都要递增。

```powershell
$keyDir = Join-Path $env:LOCALAPPDATA 'LabTwinReleaseKeys'
node tools/release.mjs skills $keyDir 7
```

默认输出 `dist/labrelay-skills.json`。末尾可另传文件路径。已有文件不会被覆盖。把这个 JSON 作为该仓库最新正式 Release 的同名附件，保留既有程序与清单。后续发布新 EXE 时，最新正式发行也应带上这份技能包。仓库若禁止修改已发布的附件，需创建新的正式发行。

更新任务技能时，程序用已信任的仓库和公钥核验六份说明及修订号。每项限 32 KiB UTF-8 文字，总包限 256 KiB。下载或验证失败不会替换旧包。同一渠道和公钥下的本机缓存拒绝倒退或同号不同内容。要撤回有误的说明，可以把正确内容以更高修订号重新签发。

技能缓存在 `%LOCALAPPDATA%\LabTwin`，按仓库和公钥分开存放。每次开始任务会重新验签。未订阅或没有对应缓存时使用内置说明。该包只改变任务指导文字，不会加载新程序或扩大本机操作范围，个人知识和技能不随之更新。

## 成员使用

检查更新时，程序通过系统 curl 从 GitHub 拉取公开清单，校验仓库和公钥签名。网络走 Windows 的代理设置。检查过程不上传本机实例信息，连不上 GitHub 时不打扰，在「管理」里手动点「检查更新」才会提示原因。

成员点「更新到 v…」并确认后，程序按签名版本拼出固定的发行附件路径，校验文件长度和 SHA-256。核对无误才替换：旧程序先改名为 `LabTwin.replaced`，新程序放到原来的位置并打开，旧文件随后删除。文件名带版本号时（如 `LabTwin-1.7.0.exe`），会跟着改成新的版本号，指向它的快捷方式要重新建。不带版本号时，文件名和快捷方式都不变。任何一步失败都保留原程序。程序所在文件夹不可写时，新版会放到 `%LOCALAPPDATA%\LabTwin\updates` 下独立目录，并打开文件夹供成员手动替换。

重新打开后，所有机器人依次换成新版，不用再操作。正在运行的先停机，备份并替换公共模板，再启动，正在执行的任务会中止。原来停着的只换模板，仍然停着。Docker Desktop 没有运行时会先启动它。以前保存的实验操作成员按新版的含义生效，并提示一次。

有机器人没换完，或者直接换了程序文件，窗口打开时会问一次，上方也留着「全部更新」。没换的机器人在电脑重启后不能回答。每个机器人的 `runtime.json` 记着它用的是哪一版的模板，误开旧程序时不会主动提出换回旧版。每个实例的个人知识分别管理。

使用新版本的独立目录创建机器人。只在当前版本创建的机器人上验证部署和续办。

### 维护者发布前自检

从仓库根目录运行 `npm run verify`，检查本机构建、Rust 测试、Python 启动策略测试及打包后 WebView2 自检。配置好浏览器测试依赖后可用 `npm run verify -- --ui` 追加界面测试。记录本次 EXE 的版本和 SHA-256，签名前确认发布的就是已验证文件。

再用测试电脑核对两类结果。先用 `LabTwin.exe --check-agent codex` 和 `--check-agent claude` 分别接上真实客户端，确认计划、问题、回复和完成报告能双向到达。再在「配置助手」点「测试连接」，确认显示连接正常。然后在临时试点实例测试模板切换、错误处理、断点恢复、个人资料保留、容器自检和重建。最后在飞书中检查私聊、群内点名、未授权拒绝及一条已知知识。未能实测的项目单独列出。联调和离线测试都不能代替这些外部验证。

### 发行完整性与测试范围

签名渠道使用 [Windows BCrypt](https://learn.microsoft.com/en-us/windows/win32/api/bcrypt/nf-bcrypt-bcryptverifysignature) 校验 RSA-PSS、SHA-256 和 32 字节盐。签名数据按 UTF-8 编码，依次写入 `LabTwin-release-v1`、仓库名称、三段式版本号、`LabTwin.exe`、文件字节数、SHA-256 小写十六进制。每项末尾均为单个 LF。签名使用无填充 Base64URL。清单不能指定任意下载地址、程序参数或目标目录。

这是 LabTwin 自有发行核验机制。Windows Authenticode 证书签名、首次安装包来源验证和组织软件审批仍需分别处理。该机制也无法替你审核发布者所签代码。

```powershell
pwsh -NoProfile -File tools/native.ps1 test update::
```

上述离线测试在内存中生成一次性密钥，验证 Node.js 生成的签名可被 Windows 核验，并检查篡改后的来源、版本、签名、长度、摘要和二进制内容均被拒绝。离线测试无法验证实际 GitHub Release 是否存在、网络代理或重新部署后的飞书消息是否送达。
