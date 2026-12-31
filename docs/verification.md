# 维护者的检查

只运行与改动有关的测试，写出名字，不运行全部。

| 改了什么 | 运行什么 |
| --- | --- |
| `native/src` | `pwsh -NoProfile -File tools/native.ps1 test docker::tests`，名字换成改动所在的模块 |
| `assets/runtime/policy` | `python -B tests/test_room.py`，每个文件对应一个模块，不需要 Docker 和网络 |
| `native/src/linux`、`unix.rs`、`page.rs` | 推到 `linux` 分支，由 GitHub 在真实的 Docker Engine 上试 |
| `ui/` | `npm run ui` 检查类型并生成页面，`python -B tests/render.py` 在浏览器里检查布局 |
| `assets/image` | `python -B tools/image.py build labtwin:trial`，构建镜像并试画图和排版 |

## 用真实的 Docker 试

部署、更新、断开后接着做，要用真实的 Docker 试，单元测试代替不了。为了不碰自己正在用的机器人，用另外的文件夹和卷：

```powershell
$env:LABTWIN_TRIAL_IMAGE = 'labtwin:trial'      # 只有调试版认得
cargo build --manifest-path native/Cargo.toml
$env:LOCALAPPDATA = 'D:\trial\data'             # 程序自己的数据
$env:LABRELAY_HOME = 'D:\trial\robots'          # 机器人的文件夹
$env:LABTWIN_VOLUMES = 'lt'                     # 卷的名字以 lt 开头
```

试完删除其中的容器、卷和文件夹。所有程序都在后台启动，不弹出窗口。

## 发布之前

- 在真实的飞书里按[飞书实测](acceptance.md)试过这次改动涉及的部分，Codex 和 Claude Code 都试。
- 有更新步骤的改动，从上一版更新过一次，并在中途断开过一次。
- `LabTwin.exe --image-info` 里的 `teamInvite` 是 `false`，也就是没有带上机构邀请。
- 在 [VERIFICATION.md](../VERIFICATION.md) 写明试过什么、用了哪些模拟的部分、什么没有试过。
