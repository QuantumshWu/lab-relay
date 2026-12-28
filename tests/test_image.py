"""Run with python -B tests/test_image.py. No Docker/network."""
from pathlib import Path
import json
import re
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import image

FOLDER = image.RECIPE.parent


class ImageTest(unittest.TestCase):
    def test_everything_from_outside_is_fixed(self):
        recipe = image.RECIPE.read_text("utf8")
        stages = set(re.findall(r"(?m)^FROM \S+ AS (\S+)$", recipe)) | {"scratch", "lark-$TARGETARCH"}
        for source in re.findall(r"(?m)^FROM (\S+)", recipe):
            self.assertTrue(source in stages or re.search(r":\S+@sha256:[0-9a-f]{64}$", source), source)
        downloads = re.findall(r"(?m)^ADD ((?:.*\\\n)*.*)$", recipe)
        self.assertEqual(len(downloads), len(re.findall(r"(?m)^(?!LABEL|\s*org\.).*https?://", recipe)))
        for download in downloads:
            self.assertRegex(download, r"--checksum=sha256:[0-9a-f]{64} ")
        self.assertIn("--require-hashes", recipe)
        # The index of the packages, and with it each version, comes from the archive of one day.
        days = set()
        for name in ("debian", "security"):
            first, *others = (FOLDER / "apt" / (name + ".mirrors")).read_text("utf8").splitlines()
            self.assertRegex(first, r"^http://snapshot\.debian\.org/\S+/\d{8}T\d{6}Z/\tpriority:1 type:index$")
            self.assertEqual([line for line in others if "deb.debian.org/debian" in line and "type:deb" not in line], [])
            days |= set(re.findall(r"\d{8}T\d{6}Z", first + "".join(others)))
        self.assertEqual(len(days), 1)

    def test_a_published_tag_is_never_replaced(self):
        there = mock.Mock(returncode=0, stderr="")
        with mock.patch.object(image.subprocess, "run", return_value=there) as run:
            with self.assertRaisesRegex(SystemExit, "is published"):
                image.channel(Path("nowhere"))
        self.assertEqual(run.call_count, 1)

    def test_the_channel_names_what_the_registry_holds(self):
        part = {name: {"manifest": "sha256:" + str(n) * 64, "config": "sha256:" + "c" * 64, "bytes": 1, "archive_hash": "e" * 64}
                for n, name in enumerate(image.PROCESSORS)}
        def held(parts):
            return json.dumps({"manifests": [{"digest": p["manifest"], "platform": {"architecture": n}} for n, p in parts.items()]}).encode()
        absent = mock.Mock(returncode=1, stderr="not found")
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(image.subprocess, "run", return_value=absent), \
                mock.patch.object(image, "docker"), mock.patch("builtins.print"):
            for name, value in part.items():
                (Path(folder) / (name + ".json")).write_text(json.dumps(value))
            with mock.patch.object(image, "answer", return_value=held(part)):
                image.channel(Path(folder))
            channel = json.loads((Path(folder) / "channel.json").read_text("utf8"))
            self.assertEqual(list(channel), ["repository", "digest", *image.PROCESSORS])
            self.assertEqual(channel["arm64"], part["arm64"])
            with mock.patch.object(image, "answer", return_value=held({**part, "arm64": part["amd64"]})):
                with self.assertRaises(ValueError):
                    image.channel(Path(folder))


if __name__ == "__main__":
    unittest.main(verbosity=2)
