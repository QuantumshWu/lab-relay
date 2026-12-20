FROM nousresearch/hermes-agent:v1.0.4@sha256:d4d5a7ccb8970eb225a094b96e310c3ab72f7ce271d79e9c54e91b5e7bf2bd7b
# The builder supplies a verified, read-only set of Debian trixie packages.
# No apt indexes, network, profiles or credentials are needed in this stage.
RUN --network=none --mount=type=bind,source=packages,target=/mnt/tex,readonly \
    set -eu; cd /mnt/tex; sha256sum -c SHA256SUMS; \
    export DEBIAN_FRONTEND=noninteractive; \
    apt-get --no-install-recommends -y install /mnt/tex/*.deb; \
    fc-cache -f; xelatex --version; kpsewhich xeCJK.sty; kpsewhich pgfplots.sty
ADD overlay.tar.gz /
ENV HERMES_DISABLE_LAZY_INSTALLS=1
LABEL org.opencontainers.image.title="LabRelay Hermes Feishu" org.opencontainers.image.version="1.0.4-2.0.1-r7" io.labrelay.runtime="153c367835fe4d8ff79a60b7d725aa466bc09210773fedb6714e406744c75cab" io.labtwin.xelatex="bundled-v1" org.opencontainers.image.source="https://github.com/QuantumshWu/lab-relay"
