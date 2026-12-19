"""Build a self-contained LabTwin paper in a throwaway XeLaTeX container."""
import argparse
import base64
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parent
IMAGE = "labtwin/xelatex:1"


def render(document: bytes) -> bytes:
    if not 0 < len(document) <= 150000 or b"\0" in document:
        raise ValueError("Expected UTF-8 source of 1 to 150,000 bytes.")
    document = document.decode("utf-8-sig").encode()
    inspect = ["docker", "image", "inspect", "--format",
               '{{.Id}}|{{index .Config.Labels "io.labtwin.compiler"}}|{{.Os}}/{{.Architecture}}', IMAGE]
    check = subprocess.run(inspect, capture_output=True, timeout=20)
    if check.returncode:
        subprocess.run(["docker", "build", "--platform", "linux/amd64", "--tag", IMAGE, "-"],
                       input=(ROOT / "Dockerfile").read_bytes(), check=True, timeout=1800)
        check = subprocess.run(inspect, capture_output=True, timeout=20, check=True)
    image, _, label = check.stdout.decode().strip().partition("|")
    if label != "1|linux/amd64" or not image.startswith("sha256:"):
        raise RuntimeError("Unexpected local compiler image.")
    data = b"".join(base64.b64encode(part)+b"\n" for part in ((ROOT/"labtwin.sty").read_bytes(), document))
    command = ["docker", "run", "--rm", "-i", "--pull", "never", "--network=none",
               "--read-only", "--cap-drop=ALL", "--security-opt=no-new-privileges", "--user=65534:65534",
               "--tmpfs", "/tmp:rw,nosuid,nodev,noexec,size=192m,mode=1777", "--workdir=/tmp",
               "--memory=1g", "--cpus=2", "--pids-limit=96", "--ulimit", "fsize=16000000:16000000",
               "--entrypoint=/usr/bin/timeout", image, "-k", "2", "135", "/bin/sh", "-c",
               (ROOT/"compile.sh").read_text("utf-8")]
    result = subprocess.run(command, input=data, stdout=subprocess.PIPE, timeout=155, check=True)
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
