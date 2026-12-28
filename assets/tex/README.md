# LabTwin 中文物理笔记模板

这套样式沿用 Stark Physics Notes v21 的青绿色公式框、旁注与章节版式。正文使用 Latin Modern 和中文宋体，标题使用黑体。模板优先使用思源宋体和思源黑体，其次使用 Noto CJK 或 TeX Live 的 Fandol。

## 选一份示例

- [绘图示例](plot.tex) 使用默认的 ZLC 配色、Helvetica Light 和 PGFPlots。镜像直接加载随附的曲线样式。用户的绘图选项优先。
- [短文](short.tex) 适合一个物理问题，使用 article 和 short 选项，标题与正文同页。
- [长报告](main.tex) 从 Lindblad 方程推导有失谐和自发辐射时的拉比振荡，演示了中文目录、分章编号、可点击引用、旁注与 PGFPlots 矢量图。
- [样式文件](labtwin.sty) 与文稿放在同一目录。数字与曲线都是教学用理论计算。

## 使用 XeLaTeX

将整个目录下载到本机，进入此目录。已有包含中文、XeTeX、常用数学宏包、PGFPlots 和 LaTeX Extra 的 TeX Live 时，运行以下命令。每遍编译都会更新目录和交叉引用。

```shell
xelatex -no-shell-escape -halt-on-error main.tex
xelatex -no-shell-escape -halt-on-error main.tex
xelatex -no-shell-escape -halt-on-error main.tex
```

只在可信的本地稿件上直接运行 TeX。使用 LyX 时需要选择 XeTeX 输出，文档导言区加载 labtwin，并避免重复定义相同宏。

## 使用 Docker

部署完 LabTwin 后，可以直接在飞书要求机器人生成中文物理 PDF。开发者在仓库的 `assets/tex` 目录中也可以使用 Docker 和 Python 3.10 以上版本执行下列命令。请保留相邻的 `assets/image/channel.json`。

```shell
python render.py main.tex
python render.py short.tex
```

脚本使用 LabTwin 的运行镜像和其中的模板。本机没有镜像时 Docker 会先下载，之后可以离线编译。编译时不联网，不挂载主机目录。文稿必须自包含，源文件上限 150 KB，PDF 上限 3 MB。编译失败时会显示报错，保留已有 PDF。脚本不会覆盖现有文件，重新生成时可指定另一个文件名。

```shell
python render.py main.tex -o updated.pdf
```

## 写作约定

正文旁注用 `\snote{内容}`。编号公式中的旁注用 `\snotemark`，紧接公式用 `\snotetext{内容}`。公式本身用 `\label` 和 `\starkeqref` 交叉引用。重点项在数学环境里用 `\focusbox{公式}`。长标题在页眉里可用 `\labrunning{短标题}` 缩写。
