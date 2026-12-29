"""Exercise an EXE copied to an empty directory, including real offline XeLaTeX.

Does not change any robot or delete existing data. On a clean Docker host this
downloads the published image. Pass --cold to require a host without it.
"""
from pathlib import Path
import argparse
import hashlib
import json
import shutil
import subprocess
import tempfile
import time
import fitz

ROOT = Path(__file__).resolve().parents[1]
ENGINE = ["docker", "--host", "npipe:////./pipe/docker_engine"]


def run(*args, **kwargs):
    result = subprocess.run(args, timeout=kwargs.pop("timeout", 40), capture_output=True, **kwargs)
    if result.returncode:
        raise RuntimeError(result.stderr.decode("utf8", "replace")[-500:] or
                           result.stdout.decode("utf8", "replace")[:300])
    return result.stdout


def images():
    return set(run(*ENGINE, "image", "ls", "--no-trunc", "--format", "{{.Repository}}:{{.Tag}} {{.ID}}").splitlines())


def exercise(source, cold=False):
    pin = json.loads((ROOT / "assets/image/channel.json").read_text("utf8"))
    with tempfile.TemporaryDirectory(prefix="LabTwin single ") as tmp:
        exe = Path(tmp) / "LabTwin.exe"
        shutil.copyfile(source, exe)
        assert list(Path(tmp).iterdir()) == [exe]
        def app(*args):
            return json.loads(run(exe, *args, cwd=tmp, timeout=3750))
        info = app("--image-info")
        part = pin[run(*ENGINE, "version", "--format", "{{.Server.Arch}}").decode().strip()]
        assert info["registry"] == pin["repository"] + "@" + pin["digest"]
        assert info["archiveHash"] == part["archive_hash"] and info["downloadBytes"] == part["bytes"]
        if cold:
            assert info["archive"] is None, "Move the cached TAR aside on a disposable test host"
            for name in (info["tag"], info["registry"]):
                check = subprocess.run([*ENGINE, "image", "inspect", name], capture_output=True, timeout=25)
                assert check.returncode and b"no such" in check.stderr.lower(), "Use a clean Docker host"
        begin = time.monotonic()
        assert app("--prepare-image", "--confirmed")["ready"]
        print(f"Ready in {time.monotonic()-begin:.1f} s", flush=True)
        assert "复用" in app("--prepare-image", "--confirmed")["detail"]
        image_id = run(*ENGINE, "image", "inspect", info["tag"], "--format", "{{.Id}}").decode().strip()
        assert image_id in (pin["digest"], part["manifest"], part["config"])
        before = images()
        for example, pages in (("short", 1), ("main", 7)):
            tex = (ROOT / "assets/tex" / (example+".tex")).read_bytes()
            data = run(exe, "--typeset", input=tex, timeout=175, cwd=tmp)
            assert data.startswith(b"%PDF-") and data.rstrip().endswith(b"%%EOF")
            with fitz.open(stream=data, filetype="pdf") as pdf:
                assert len(pdf) == pages
                text = "".join(p.get_text() for p in pdf)
                assert "\ufffd" not in text and sum("\u4e00" <= c <= "\u9fff" for c in text) > 30
                assert all(0 <= link.get("page",-1) < pages for p in pdf for link in p.get_links())
                assert all(0 <= b[0] and 0 <= b[1] and b[2] <= p.rect.width+1 and b[3] <= p.rect.height+1
                           for p in pdf for b in p.get_text("blocks"))
                print(f"PASS: {example}.tex, {pages} pages, {len(data)} bytes", flush=True)
        assert images() == before, "Unexpected image change while rendering"
        print("PASS: one EXE, one immutable image, no secondary TeX download")
        print("LabTwin.exe SHA-256", hashlib.sha256(exe.read_bytes()).hexdigest())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--cold", action="store_true")
    options = parser.parse_args()
    exercise(options.exe.resolve(strict=True), options.cold)
