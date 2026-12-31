# 发布与更新

## 更新怎样进行

LabTwin 打开时和之后每六小时查看一次 GitHub 上最新的正式 Release，有新版就在窗口上方显示「更新到 v…」。连不上时不提示，在「管理」里点「检查更新」可以看到原因。

点一次并确认以后：

1. 下载程序，核对发布者的签名、大小和 SHA-256。
2. 旧程序改名为 `LabTwin.replaced`，新程序放到原处并打开，然后删除旧的。文件名里有版本号时会一起改。所在的文件夹不能写入时，新程序放在 `%LOCALAPPDATA%\LabTwin\updates`，由你自己替换。
3. 准备新的运行镜像和 Claude Code。这时机器人还在正常工作。
4. 依次更新机器人：停下，换上新的程序文件，再启动。原来停着的仍然停着。大家的文件、共享经验、成员、资料和飞书应用都不变。
5. 没有机器人再使用的旧镜像会自动删除。

中途断开、关机或者下载失败时，已经完成的部分不会重做。再次打开 LabTwin 会接着做，窗口上方的「全部更新」也可以随时点。

每台机器人的 `runtime.json` 记着它用的是哪一版。误开旧程序时，不会主动把机器人换回旧版。

## 发布新版

需要改版本号的地方：`package.json`、`package-lock.json`、`native/Cargo.toml` 和 `native/Cargo.lock`。镜像有变化时先[发布镜像](image.md)。

1. 构建 Windows 版：`npm run build`，得到 `dist/public/LabTwin.exe`。
2. 构建 Mac 版：在 Mac 上运行 `node tools/mac.mjs`，或者把改动推到 `macos` 分支，由 GitHub 构建，得到 `LabTwin-macos.zip`。
3. 构建 Linux 版：在 Ubuntu 22.04 上运行 `node tools/linux.mjs`，或者把改动推到 `linux` 分支，由 GitHub 构建，得到 `LabTwin-linux-x64.tar.gz`。
4. 签名。每个平台各做一次，输出文件夹要是空的：

   ```powershell
   $keys = Join-Path $env:LOCALAPPDATA 'LabTwinReleaseKeys'
   node tools/release.mjs sign $keys dist/public/LabTwin.exe dist/release
   node tools/release.mjs sign $keys LabTwin-macos.zip dist/release-mac
   node tools/release.mjs sign $keys LabTwin-linux-x64.tar.gz dist/release-linux
   ```

5. 把 `LabTwin.exe`、`labrelay.json`、`LabTwin-macos.zip`、`labrelay-macos.json`、`LabTwin-linux-x64.tar.gz`、`labrelay-linux.json` 和离线包放进同一个 Release。标签是 `v主版本.次版本.修订号`，设为最新的正式版。已经发布的版本不再改动。
6. 在 [VERIFICATION.md](../VERIFICATION.md) 写明试过什么、没有试过什么，以及文件的 SHA-256。

## 签名密钥

发布者的公钥和仓库名写在 `native/src/update.rs`。私钥 `private.pem` 没有加密，要放在仓库和同步盘以外，并做好备份。私钥丢失以后，已经装出去的程序不再接受更新，只能请每个人手动换一次程序。

新建一套密钥：

```powershell
node tools/release.mjs init <所有者>/<仓库> <新的空文件夹>
```

把生成的 `channel.json` 里的 `publicKey` 和仓库名写进 `native/src/update.rs`，再构建程序。

签名是 RSA-3072 的 RSA-PSS，SHA-256，盐长 32 字节。签名的内容依次是 `LabTwin-release-v1`、仓库名、版本号、文件名、字节数和 SHA-256，每项后面一个换行。

## 内部版

给机构里的人用的版本可以带上机构的邀请，新成员在部署时扫码加入。准备好飞书的邀请海报，在装有 Python、Pillow 和 zxing-cpp 的电脑上运行：

```powershell
npm run build:team -- "D:\Private\invitation.jpg" --expires YYYY-MM-DD
```

海报注明手机区号限制时加上 `--phone +86`。得到的 `dist/LabTwin.exe` 里可以读出邀请，只发给要邀请的人，不要公开上传。从 GitHub 更新以后它会变成公开版，已经绑定的机器人不受影响。
