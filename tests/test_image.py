"""Run with python -B tests/test_image.py. No Docker/network."""
from pathlib import Path
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import image


class ImageLockTest(unittest.TestCase):
    def test_recipes_and_published_base_match_the_locks(self):
        image.check_base()
        self.assertTrue((image.OUT / "Dockerfile").read_text("utf8").startswith("FROM " + image.BASE + "\n"))
        self.assertIn("@sha256:" + image.HERMES + "\n", (image.OUT / "base.Dockerfile").read_text("utf8"))

    def test_a_changed_lock_cannot_reuse_the_published_base(self):
        packages = dict(image.DEBIAN["packages"])
        packages.popitem()
        for name, value in (("DEBIAN", {**image.DEBIAN, "packages": packages}), ("HERMES", "0" * 64),
                            ("SCIENCE", {}), ("LARK", ("0.0.0", image.LARK[1]))):
            with self.subTest(name), mock.patch.object(image, name, value):
                with self.assertRaisesRegex(ValueError, "published base"):
                    image.overlay()


if __name__ == "__main__":
    unittest.main(verbosity=2)
