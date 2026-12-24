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

    def test_a_source_can_name_its_own_endpoint(self) -> None:
        with (
            tempfile.TemporaryDirectory() as directory,
            mock.patch("urllib.request.urlopen") as urlopen,
        ):
            urlopen.return_value.__enter__.return_value.read.return_value = DATA
            source = {
                "endpoint": "https://mirror.test/sparql",
                "sparql": "SELECT ?hip",
                "file": "names.csv",
                "sha256": DIGEST,
            }
            fetch(source, Path(directory))
        request = urlopen.call_args.args[0]
        self.assertEqual(request.full_url, "https://mirror.test/sparql?query=SELECT+%3Fhip")


class FetchPartsTest(unittest.TestCase):
    def fetch(self, answers: list[bytes], sha256: str, cache: Path) -> Path:
        source = {
            "tap": "https://archive.test/tap",
            "adql": "SELECT x FROM y WHERE part = {part}",
            "parts": 2,
            "file": "sums.csv",
            "sha256": sha256,
        }
        with mock.patch("syzygy_pipeline.fetch._run_query", side_effect=answers) as self.query:
            return fetch(source, cache)

    def test_parts_are_joined_under_one_header(self) -> None:
        joined = b"x\n1\n2\n3\n"
        with tempfile.TemporaryDirectory() as directory:
            digest = hashlib.sha256(joined).hexdigest()
            path = self.fetch([b"x\n1\n2\n", b"x\n3\n"], digest, Path(directory))
            self.assertEqual(path.read_bytes(), joined)
        self.assertEqual(
            [call.args[1] for call in self.query.call_args_list],
            ["SELECT x FROM y WHERE part = 0", "SELECT x FROM y WHERE part = 1"],
        )

    def test_fetching_again_carries_on_after_an_aborted_part(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaises(SystemExit):
                self.fetch([b"x\n1\n", SystemExit("ABORTED")], "", Path(directory))
            digest = hashlib.sha256(b"x\n1\n2\n").hexdigest()
            self.fetch([b"x\n2\n"], digest, Path(directory))
        self.assertEqual(self.query.call_count, 1)

    def test_a_truncated_part_is_refused(self) -> None:
        with tempfile.TemporaryDirectory() as directory, self.assertRaises(SystemExit):
            self.fetch([b"x\n" + b"1\n" * 50_000, b"x\n1\n"], "", Path(directory))


if __name__ == "__main__":
    unittest.main()
