FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
ENV LANG=C.UTF-8
RUN apt-get -o Acquire::Retries=4 update && \
    DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=4 install -y --no-install-recommends \
      texlive-xetex texlive-lang-chinese texlive-latex-extra texlive-science texlive-pictures \
      lmodern fonts-noto-cjk fontconfig && \
    rm -rf /var/lib/apt/lists/* && fc-cache -f && xelatex --version
LABEL org.opencontainers.image.title="LabTwin XeLaTeX" io.labtwin.compiler="1"
USER 65534:65534
WORKDIR /tmp
