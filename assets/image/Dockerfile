FROM ghcr.io/quantumshwu/labrelay-hermes-feishu@sha256:11129de2183355e87b26ead928b76a3b9f2c399f7f23f5fff9e03d37d21ef57c
# Public content only. The local execution state is always a separate volume.
ADD overlay.tar.gz /
RUN --network=none /usr/bin/python3 -IBS /opt/labrelay/root/layer.py --index 1.0.4-2.0.1-r8
LABEL org.opencontainers.image.title="LabRelay Hermes Feishu" org.opencontainers.image.version="1.0.4-2.0.1-r8" io.labrelay.runtime="3a241996700b100ab2c63f33dde93b8ccea1157e872d0b6b9d3b4ee8b86b3052" io.labtwin.xelatex="bundled-v1" org.opencontainers.image.source="https://github.com/QuantumshWu/lab-relay"
