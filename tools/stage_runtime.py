"""Recreate the exact tested image using public inputs. No account login is used."""
from pathlib import Path
import argparse
import gzip
import json
import os
import tarfile

import image
from fetch_image import base_image


def stage(cache, output):
    cache, output = cache.resolve(), output.resolve()
    for directory in [cache, output]:
        if directory.is_relative_to(image.ROOT):
            raise ValueError("Use scratch directories outside the repository.")
    output.mkdir(parents=True, exist_ok=True)
    layout = output / "manifest"
    layout.mkdir()
    packaged = image.OUT / "overlay.tar.gz"
    if image.hash_file(packaged) != image.LAYER_SHA:
        raise ValueError("Bundled layer has changed.")
    packed = packaged.read_bytes()
    base_image(cache)
    archive = output / "labrelay-hermes-amd64.tar"
    image.archive(cache, archive, gzip.decompress(packed), packed)
    # Skopeo's dir transport can preserve the exact media type, compression
    # and manifest digest, even if the runner uses a different Docker store.
    with tarfile.open(archive, "r:") as src:
        def blob(key):
            f = src.extractfile("blobs/sha256/" + key)
            if f is None:
                raise ValueError("Missing pinned image blob")
            return f.read()
        manifest = blob(image.MANIFEST_SHA)
        if image.sha(manifest) != image.MANIFEST_SHA:
            raise ValueError("Manifest mismatch")
        (layout / "manifest.json").write_bytes(manifest)
        (layout / "version").write_bytes(b"Directory Transport Version: 1.1\n")
        data = json.loads(manifest)
        for descriptor in [data["config"], *data["layers"]]:
            key = descriptor["digest"].removeprefix("sha256:")
            target = layout / key
            if target.exists():
                continue
            original = cache / "oci/blobs/sha256" / key
            if original.exists():
                os.link(original, target)
            else:
                target.write_bytes(blob(key))
            if image.hash_file(target) != key:
                raise ValueError("Layer mismatch")
    (output / "runtime.sha256").write_text(
        f"{image.ARCHIVE_SHA}  {archive.name}\n", encoding="ascii", newline="\n")
    (output / "digest").write_text("sha256:" + image.MANIFEST_SHA, encoding="ascii")
    (output / "tag").write_text(image.TAG.rsplit(":", 1)[1], encoding="ascii")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    stage(args.cache, args.output)
