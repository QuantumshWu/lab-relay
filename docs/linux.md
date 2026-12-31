# 在 Linux 服务器上使用

功能和 Windows 版相同，其他文档同样适用，这里只写不同的地方。需要 x64 的 Ubuntu 22.04 或 24.04。服务器不用桌面，LabTwin 作为系统服务运行，你在自己电脑的浏览器里打开它的页面。

**先想清楚**　请用一台专门的服务器。能使用 Docker 的账户等于这台服务器的管理员，LabTwin 的服务账户就是这样。Windows 和 Mac 上的容器在 Docker Desktop 的虚拟机里，这里的容器直接用服务器的内核，少一层隔离。沙盒默认开着。关闭以后，得到授权的人可以让机器人以服务账户的身份在服务器上运行命令，也就能管理整台服务器。

**内存**　每个正在进行的对话最多用 2 核和 3 GB 内存，闲置后关闭。同时使用的人多时，服务器要有相应的内存。

## 安装

1. 按 [Docker 官网](https://docs.docker.com/engine/install/ubuntu/)安装 Docker Engine 和 docker-compose-plugin，版本 26 或以上。不要用 snap 里的 Docker，也不支持 rootless。
2. 安装 LabTwin 用到的程序，建立服务账户。编号要是 10000，机器人的容器用的也是这个编号：

```sh
sudo apt-get install -y curl openssl unzip procps libsqlite3-0
sudo useradd --uid 10000 --create-home --shell /bin/bash labtwin
sudo usermod -aG docker labtwin
```

3. 下载 [LabTwin-linux-x64.tar.gz](https://github.com/QuantumshWu/lab-relay/releases/latest/download/LabTwin-linux-x64.tar.gz)，解压并启动服务。文件夹归服务账户，以后才能在页面上更新：

```sh
sudo install -d -o labtwin -g labtwin /opt/labtwin
sudo -u labtwin tar -xzf - -C /opt/labtwin < LabTwin-linux-x64.tar.gz
sudo install -m 644 /opt/labtwin/labtwin.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now labtwin
```

## 打开页面

在服务器上取得网址：

```sh
sudo -Hu labtwin /opt/labtwin/LabTwin --address
```

它给出一条 `ssh -L` 命令和一个网址。先在自己的电脑上运行那条命令并让它开着，再用浏览器打开网址。网址 10 分钟内有效，只能用一次。以后同一个浏览器直接打开 `http://127.0.0.1:8737/`。

- 能打开页面的人可以管理所有机器人。页面只在服务器的 127.0.0.1 上，不要用反向代理或者端口转发把它放到网上。
- 关掉浏览器或 SSH，机器人继续回答。服务器重启后会自己恢复。
- 要让所有浏览器重新取得网址，删除 `/home/labtwin/.local/share/LabTwin/page.key`，再重启服务。

## 不同的地方

| | Linux 服务器 |
| --- | --- |
| 自己的 `Knowledge`、`ChatGPT`、`Twin*.md` 和离线包 | `/home/labtwin/LabTwin` |
| 机器人的数据和密钥 | `/home/labtwin/.local/share/LabTwin`，只有服务账户和管理员能读 |
| 机器人在服务器上写的命令 | bash |
| 模型 | 用 [API](agent.md#用-api) 最简单。也可以为服务账户安装并登录 Codex 或 Claude Code |

- 页面上没有文件选择框。自己的资料放进上面的文件夹，归服务账户所有。
- 要用代理时，运行 `sudo systemctl edit labtwin`，写入下面两行，再运行 `sudo systemctl kill labtwin`，服务会自己重新启动。只用 restart 时，正在运行的机器人还用原来的设置。容器也用这个代理。容器连不到服务器的 127.0.0.1，所以代理要在容器能到达的地址上。Docker 下载镜像用的代理要另外设置。

```ini
[Service]
Environment=HTTPS_PROXY=http://<地址>:<端口>
```

## 排查

```sh
systemctl status labtwin
journalctl -u labtwin -n 50
```

服务没有权限使用 Docker 时会停在这里，按它说的加入 docker 组，再重启服务。

## 自己制作

在 Ubuntu 22.04 x64 上制作，结果也能在 24.04 上用。需要 `build-essential`、`libsqlite3-dev`、`curl`、`unzip`、Node.js 24 和 Rust。

```sh
npm ci
node tools/linux.mjs
```

结果是 `dist/linux/LabTwin-linux-x64.tar.gz`。
