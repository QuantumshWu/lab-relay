# The container image of LabTwin: one recipe for linux/amd64 and linux/arm64.
# Everything from outside is fixed: the two official base images by digest, Debian's packages by the
# day of its dated archive (folder apt; apt checks Debian's signatures), the rest by SHA-256.
# "python tools/image.py build" builds and tries it. docs/image.md says how a change is made.
FROM node:26-trixie-slim@sha256:a74d637856659a6f5bb7e8e815a0c9c0be1901711ae0d0279c1e8a53e8d0c27e AS node

FROM scratch AS lark-amd64
ADD --unpack --checksum=sha256:4cc1d7b6b9c24421ee6a4e16341928640e3d007251b55437c0070e4d53b3d28a \
    https://github.com/larksuite/cli/releases/download/v1.0.102/lark-cli-1.0.102-linux-amd64.tar.gz /
FROM scratch AS lark-arm64
ADD --unpack --checksum=sha256:09a7b2a0d0bb22ba578203ced14b98eadbbb0a92b7940818f39f585319d64e8b \
    https://github.com/larksuite/cli/releases/download/v1.0.102/lark-cli-1.0.102-linux-arm64.tar.gz /
FROM lark-$TARGETARCH AS lark

# Python 3.14 at /usr/local/bin/python3: people's own environments point there.
FROM python:3.14-slim-trixie@sha256:6d1ef73b35eb9aa9e2e268517bc82e2e8ec7a74dbac397b46c70b020331084d0

# Debian's packages in three steps, so that a download has parts of a moderate size. Whatever an owner
# has added with apt in an older image finds its dependencies here: take no package out.
RUN --mount=type=bind,source=assets/image/apt,target=/etc/apt/sources.list.d \
    apt-get -o Acquire::Retries=5 update \
 && DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=5 install -y --no-install-recommends \
      ca-certificates cmake curl g++ gcc git iputils-ping libffi-dev make openssh-client pkg-config procps \
      python-is-python3 python3 python3-dev python3-venv ripgrep tmux xz-utils \
 && rm -rf /var/lib/apt/lists/*
# Pictures, sound and PDF, and the libraries of a browser or a window that a person's program may bring.
RUN --mount=type=bind,source=assets/image/apt,target=/etc/apt/sources.list.d \
    apt-get -o Acquire::Retries=5 update \
 && DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=5 install -y --no-install-recommends \
      ffmpeg libasound2t64 libatk-bridge2.0-0t64 libatk1.0-0t64 libatomic1 libatspi2.0-0t64 libcairo2 libcups2t64 \
      libdbus-1-3 libgbm1 libglib2.0-0t64 libnspr4 libnss3 libpango-1.0-0 libtk8.6 libx11-6 libxcb1 libxcomposite1 \
      libxdamage1 libxext6 libxfixes3 libxkbcommon0 libxrandr2 poppler-utils \
 && rm -rf /var/lib/apt/lists/*
RUN --mount=type=bind,source=assets/image/apt,target=/etc/apt/sources.list.d \
    apt-get -o Acquire::Retries=5 update \
 && DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=5 install -y --no-install-recommends \
      fontconfig fonts-noto-cjk lmodern texlive-lang-chinese texlive-latex-extra texlive-pictures texlive-science \
      texlive-xetex \
 && rm -rf /var/lib/apt/lists/*

# Node and npm: for people's work, and to install Claude Code (policy/programs.py).
COPY --from=node /usr/local/LICENSE /usr/local/share/doc/node/LICENSE
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
COPY --from=node /usr/local/bin/node /usr/local/bin/node
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
 && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx

# All Python packages in the one folder that people's environments already have in their path (labtwin-science.pth).
RUN --mount=type=bind,source=assets/image/requirements.txt,target=/tmp/requirements.txt \
    pip install --no-cache-dir --disable-pip-version-check --root-user-action=ignore --only-binary=:all: --require-hashes \
      --target=/opt/labtwin/science -r /tmp/requirements.txt \
 && echo /opt/labtwin/science >/usr/local/lib/python3.14/site-packages/labtwin.pth

ADD --chmod=u=rwX,go=rX --checksum=sha256:faa6c9df652116dde789d351359f3d7e5d2285a2b2a1f04a2d7244df706d5ea9 \
    https://raw.githubusercontent.com/notofonts/noto-cjk/Sans2.004/Sans/SubsetOTF/SC/NotoSansSC-Regular.otf \
    /usr/local/share/fonts/labtwin/NotoSansSC-Regular.otf
ADD --chmod=u=rwX,go=rX --checksum=sha256:6a73f9541c2de74158c0e7cf6b0a58ef774f5a780bf191f2d7ec9cc53efe2bf2 \
    https://raw.githubusercontent.com/notofonts/noto-cjk/Sans2.004/LICENSE \
    /usr/local/share/fonts/labtwin/OFL-NotoSansSC.txt

# Feishu's own tool. Nobody but root may read the file: so nobody can read the environment of a running
# one either, and the access token in it stays hidden from the person it works for.
COPY --from=lark --chown=0:0 /LICENSE /usr/local/share/doc/lark-cli/LICENSE
COPY --from=lark --chown=0:0 --chmod=0711 /lark-cli /usr/local/bin/lark-cli

# LabTwin's own files: the drawing style of the lab, the notes template, the PDF of an answer.
COPY --chmod=u=rwX,go=rX THIRD-PARTY-NOTICES.txt /usr/local/share/doc/labtwin/THIRD-PARTY-NOTICES.txt
COPY --chmod=u=rwX,go=rX assets/runner/Helvetica-Light.ttf /usr/local/share/fonts/labtwin/
COPY --chmod=u=rwX,go=rX assets/runner/labplot.py assets/runner/zlc-plot.json /opt/labtwin/science/
COPY --chmod=u=rwX,go=rX assets/tex/labtwin.sty /usr/local/share/texmf/tex/latex/labtwin/
COPY --chmod=u=rwX,go=rX assets/image/compile.sh /opt/labrelay/tex/

RUN --mount=type=bind,target=/tmp/src python3 -IB - <<'END'
# One theme, written for Matplotlib and for pgfplots.
import json,sys
from pathlib import Path
sys.path.insert(0,"/tmp/src/tools")
import export_plot
theme=json.loads(export_plot.THEME.read_bytes())
Path("/opt/labtwin/science/labtwin.mplstyle").write_bytes(export_plot.matplotlibrc(theme))
Path("/usr/local/share/texmf/tex/latex/labtwin/labtwin-plot.tex").write_bytes(export_plot.pgfplots(theme))
END

# The users: the robot service, the person of a conversation, and the group of the brain.
# The index comes last: by it layer.py tells an owner's own changes of the system from the image.
ARG VERSION=2.0.0-r1
RUN --mount=type=bind,target=/tmp/src \
    useradd --no-log-init --uid 10000 --user-group --home-dir /opt/data --shell /bin/sh robot \
 && useradd --no-log-init --uid 20000 --user-group --home-dir /workspace/.home --shell /bin/bash person \
 && groupadd --gid 19999 brain \
 && mktexlsr /usr/local/share/texmf && fc-cache -f \
 && python3 -IBS /tmp/src/assets/runtime/policy/layer.py --index "$VERSION"
LABEL org.opencontainers.image.title="LabTwin" \
      org.opencontainers.image.version="$VERSION" \
      org.opencontainers.image.source="https://github.com/QuantumshWu/lab-relay"
