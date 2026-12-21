FROM ghcr.io/quantumshwu/labrelay-hermes-feishu@sha256:11129de2183355e87b26ead928b76a3b9f2c399f7f23f5fff9e03d37d21ef57c
# Public content only. The local execution state is always a separate volume.
ADD overlay.tar.gz /
RUN --network=none /usr/bin/python3 -IBS /opt/labrelay/root/layer.py --index 1.0.4-2.0.1-r13
LABEL org.opencontainers.image.title="LabRelay Hermes Feishu" org.opencontainers.image.version="1.0.4-2.0.1-r13" io.labrelay.runtime="23e8e44924d59ee30b3d5fcbce4d3875cb811f55fe458a4d166835f22572bf5d" io.labtwin.xelatex="bundled-v1" org.opencontainers.image.source="https://github.com/QuantumshWu/lab-relay"
