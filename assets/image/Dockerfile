FROM ghcr.io/quantumshwu/labrelay-hermes-feishu@sha256:11129de2183355e87b26ead928b76a3b9f2c399f7f23f5fff9e03d37d21ef57c
# Public content only. The local execution state is always a separate volume.
ADD overlay.tar.gz /
RUN --network=none /usr/bin/python3 -IBS /opt/labrelay/root/layer.py --index 1.0.4-2.0.1-r12
LABEL org.opencontainers.image.title="LabRelay Hermes Feishu" org.opencontainers.image.version="1.0.4-2.0.1-r12" io.labrelay.runtime="a5fc9d94c278810f17e7614490911c6af5d57af1f9254c3573f97750216d8bc8" io.labtwin.xelatex="bundled-v1" org.opencontainers.image.source="https://github.com/QuantumshWu/lab-relay"
