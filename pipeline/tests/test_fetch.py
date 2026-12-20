import hashlib
import tempfile
import unittest
from pathlib import Path
from unittest import mock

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


class FetchSparqlTest(unittest.TestCase):
    def test_sparql_source_queries_wikidata_as_csv(self) -> None:
        with (
            tempfile.TemporaryDirectory() as directory,
            mock.patch("urllib.request.urlopen") as urlopen,
        ):
            urlopen.return_value.__enter__.return_value.read.return_value = DATA
            source = {"sparql": "SELECT ?hip", "file": "names.csv", "sha256": DIGEST}
            self.assertEqual(fetch(source, Path(directory)).read_bytes(), DATA)
        request = urlopen.call_args.args[0]
        self.assertEqual(request.full_url, "https://query.wikidata.org/sparql?query=SELECT+%3Fhip")
        self.assertEqual(request.get_header("Accept"), "text/csv")
        self.assertEqual(request.get_header("User-agent"), "syzygy-pipeline/0.1")


if __name__ == "__main__":
    unittest.main()
