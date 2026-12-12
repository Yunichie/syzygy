import hashlib
import tempfile
import unittest
from pathlib import Path

from syzygy_pipeline.fetch import fetch

DATA = b"ephemeris bytes"
DIGEST = hashlib.sha256(DATA).hexdigest()


class FetchUrlTest(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.root = Path(self.directory.name)
        self.remote = self.root / "remote.bin"
        self.remote.write_bytes(DATA)
        self.cache = self.root / "cache"

    def tearDown(self) -> None:
        self.directory.cleanup()

    def source(self, sha256: str) -> dict[str, str]:
        return {"url": self.remote.as_uri(), "file": "local.bin", "sha256": sha256}

    def test_url_source_is_downloaded_and_cached(self) -> None:
        path = fetch(self.source(DIGEST), self.cache)
        self.assertEqual(path, self.cache / "local.bin")
        self.assertEqual(path.read_bytes(), DATA)
        self.remote.unlink()
        self.assertEqual(fetch(self.source(DIGEST), self.cache), path)

    def test_url_source_with_wrong_sha_exits(self) -> None:
        with self.assertRaises(SystemExit) as raised:
            fetch(self.source("0" * 64), self.cache)
        self.assertIn(DIGEST, str(raised.exception))
        self.assertIn("0" * 64, str(raised.exception))

    def test_url_source_without_sha_exits_and_prints_it(self) -> None:
        with self.assertRaises(SystemExit) as raised:
            fetch(self.source(""), self.cache)
        self.assertIn(DIGEST, str(raised.exception))


if __name__ == "__main__":
    unittest.main()
