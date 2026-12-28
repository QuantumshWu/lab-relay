# 在 Mac 上操作

## 1. 查看状态

先用 inspect_instance，它给出窗口看到的状态。要在终端里看时：

~~~zsh
lab={{LAUNCHER}}
id={{ID}}
root={{ROOT}}
project={{PROJECT}}
"$lab" --check-host
"$lab" --instance-status "$id"
for app in /Applications "$HOME/Applications"; do docker="$app/Docker.app/Contents/Resources/bin/docker"; [ -x "$docker" ] && break; done
socket="$HOME/.docker/run/docker.sock"; [ -S "$socket" ] || socket=/var/run/docker.sock
compose=(--host "unix://$socket" compose --project-directory "$root" --project-name "$project" --env-file "$root/.env" -f "$root/compose.yaml")
"$docker" $compose ps --all
~~~

- LabTwin 的这两条命令只读，输出 JSON。runtimeCurrent 表示机器人的文件与本版一致，appReady 表示绑定了飞书应用，modelOnline 表示接上了电脑上的模型，feishu 是与飞书的连接。
- 窗口能连上 Docker 而你的终端被拒绝访问，是你的沙盒没有权限。按你自己的审批方式申请那一条命令，不用重装或重启 Docker。
- 只连这个本机套接字。`docker inspect` 和 `compose config` 的全文里有密钥，不要显示。
- 同名项目属于另一个文件夹时停下来问本人。

## 2. 准备 Docker

`--check-host` 的 next 说明还缺什么。

- ready：不用处理。
- docker_start：用 instance_dialog 做同名的操作。本人同意后由窗口打开 Docker。
- manual：原因写在 detail 里。没有 Docker Desktop 时，请本人从 https://docs.docker.com/desktop/setup/install/mac-install/ 下载与芯片对应的版本，拖进「应用程序」并打开一次。已有 Homebrew 时，本人同意后也可以用 brew install --cask docker-desktop。第一次的协议由本人接受。

runtimeCurrent 为 false 时，先停下机器人，再用 instance_dialog 的 upgrade 换成本版的文件。本人也可以在主窗口点「全部更新」，一次做完。

## 3. 准备运行环境

所有机器人共用镜像 {{IMAGE}}，里面有 Python 科学计算、XeLaTeX、中文字体和 lark-cli。Claude Code 在卷 labtwin-programs 里。imageReady 为 true 时两样都已经有了，否则运行：

~~~zsh
"$lab" --prepare-image --confirmed
~~~

- 镜像取自程序旁的离线包 {{ARCHIVE}}（SHA-256 {{ARCHIVEHASH}}，可用 --verify-image 核对），没有时取自 {{REGISTRY}}。Claude Code 取自 npm。两样都核对以后才使用，中断后可以再运行一次。
- 不在这台电脑上构建镜像，不用别的标签代替，不跳过核对。下载失败时看网络和代理。

## 4. 绑定、自检和启动

常规部署用 continue_deployment 交回窗口，由它绑定飞书、启动并核对收发。以下只用于排查。

- 飞书应用由本人在窗口里扫码新建，或者选用已有的。需要的权限在扫码时一起开通。
- 自检不收发消息，退出码 0 表示通过，没有通过时最后几行是原因：

~~~zsh
"$docker" $compose run --rm --no-deps --pull never -T --entrypoint /usr/local/bin/python3 robot -I -B -u /opt/lab/policy/robot.py --check
~~~

- 启动 `robot` 时 `work` 会一起启动。换过知识以后要加 --force-recreate。原来停着的机器人，本人同意才启动。

~~~zsh
"$docker" $compose up -d --no-build --pull never robot
~~~

- LabTwin 在一分钟左右接上模型。没有接上时，请本人在「管理」里点「重新连接」。
- 容器在运行不等于能回答。feishu 为 connected，workRunning 和 modelOnline 为 true 以后，用 confirm_delivery 请本人在飞书里试一句。
