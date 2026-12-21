FROM ghcr.io/quantumshwu/labrelay-hermes-feishu@sha256:11129de2183355e87b26ead928b76a3b9f2c399f7f23f5fff9e03d37d21ef57c
# Public content only. The local execution state is always a separate volume.
ADD overlay.tar.gz /
RUN --network=none /usr/bin/python3 -IBS /opt/labrelay/root/layer.py --index 1.0.4-2.0.1-r10
LABEL org.opencontainers.image.title="LabRelay Hermes Feishu" org.opencontainers.image.version="1.0.4-2.0.1-r10" io.labrelay.runtime="4e3747698bdbcf7f32ed68f6cecdfd8bd3eb0d6dd0ea84c62bb06c9fc5f15a9a" io.labtwin.xelatex="bundled-v1" org.opencontainers.image.source="https://github.com/QuantumshWu/lab-relay"
