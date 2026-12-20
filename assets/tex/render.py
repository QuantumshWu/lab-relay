"""Build a self-contained LabTwin paper in a throwaway XeLaTeX container."""
import argparse
import base64
import json
import re
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parent
REPO = "ghcr.io/quantumshwu/labrelay-hermes-feishu"


def runtime():
    """Use the same content-addressed software as LabTwin, even when offline."""
    pin = json.loads((ROOT.parent / "image/channel.json").read_text("utf8"))
    if pin["repository"] != REPO or not all(re.fullmatch(r"sha256:[a-f0-9]{64}", pin[k])
                                            for k in ("config", "digest")):
        raise ValueError("Invalid LabTwin release metadata.")
    reference = REPO + "@" + pin["digest"]
    inspect = ["docker", "image", "inspect", "--format",
               '{{.Id}}|{{index .Config.Labels "io.labtwin.xelatex"}}|{{.Os}}/{{.Architecture}}']
    # Classic Docker can lack a repository digest after docker load.
    for ref in (reference, pin["config"], pin["digest"]):
        check = subprocess.run(inspect + [ref], capture_output=True, timeout=20)
        if not check.returncode:
            break
    else:
        subprocess.run(["docker", "pull", "--platform", "linux/amd64", reference],
                       check=True, timeout=3600)
        check = subprocess.run(inspect + [reference], capture_output=True, timeout=20, check=True)
    image, _, label = check.stdout.decode().strip().partition("|")
    if image not in {pin["config"], pin["digest"]} or label != "bundled-v1|linux/amd64":
        raise RuntimeError("Unexpected LabTwin image.")
    return image


def render(document: bytes) -> bytes:
    if not 0 < len(document) <= 150000 or b"\0" in document:
        raise ValueError("Expected UTF-8 source of 1 to 150,000 bytes.")
    document = document.decode("utf-8-sig").encode()
    image = runtime()
    command = ["docker", "run", "--rm", "-i", "--pull", "never", "--network=none",
               "--read-only", "--cap-drop=ALL", "--security-opt=no-new-privileges", "--user=65534:65534",
               "--tmpfs", "/tmp:rw,nosuid,nodev,noexec,size=192m,mode=1777", "--workdir=/tmp",
               "--memory=1g", "--cpus=2", "--pids-limit=96", "--ulimit", "fsize=16000000:16000000",
               "--entrypoint=/usr/bin/timeout", image, "-k", "2", "135", "/bin/sh",
               "/opt/labrelay/tex/compile.sh"]
    result = subprocess.run(command, input=document, stdout=subprocess.PIPE, timeout=155, check=True)
    pdf = base64.b64decode(result.stdout, validate=True)
    if not (pdf.startswith(b"%PDF-") and pdf.rstrip().endswith(b"%%EOF")):
        raise RuntimeError("The compiler did not return a complete PDF.")
    return pdf


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("source", type=Path)
    parser.add_argument("-o", "--output", type=Path)
    options = parser.parse_args()
    path = options.output or options.source.with_suffix(".pdf")
    if path.exists():
        parser.error(f"{path} already exists. Use -o to choose another output.")
    pdf = render(options.source.read_bytes())
    with path.open("xb") as dst:
        dst.write(pdf)
    print(path)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as exc:
        print(f"Typesetting failed ({type(exc).__name__}).", file=sys.stderr)
        sys.exit(1)
