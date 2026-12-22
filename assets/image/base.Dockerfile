# The full recipe of the runtime, from the upstream Hermes digest and the locks in
# tools/image.py, science.json and debian-packages.json. Built rarely, published
# under its own tag. Dockerfile then adds LabTwin's own files to that digest.
FROM nousresearch/hermes-agent:v1.0.4@sha256:d4d5a7ccb8970eb225a094b96e310c3ab72f7ce271d79e9c54e91b5e7bf2bd7b
RUN --network=none --mount=type=bind,source=packages,target=/mnt/debian,readonly \
    set -eu; cd /mnt/debian; sha256sum -c SHA256SUMS; \
    export DEBIAN_FRONTEND=noninteractive; \
    apt-get --no-install-recommends -y install /mnt/debian/*.deb; \
    fc-cache -f; xelatex --version; kpsewhich xeCJK.sty; kpsewhich pgfplots.sty
ADD dependencies.tar.gz /
ENV HERMES_DISABLE_LAZY_INSTALLS=1
