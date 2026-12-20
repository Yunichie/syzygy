import hashlib
import tempfile
import time
import urllib.parse
import urllib.request
from collections.abc import Mapping
from http.client import HTTPResponse
from pathlib import Path

POLL_INTERVAL_S = 2
POLL_LIMIT_S = 600
TAP_ROW_LIMIT = 50_000
TIMEOUT_S = 60
USER_AGENT = "syzygy-pipeline/0.1"
WDQS = "https://query.wikidata.org/sparql"


def _open(url: str, data: bytes | None = None, accept: str = "*/*") -> HTTPResponse:
    request = urllib.request.Request(url, data, {"User-Agent": USER_AGENT, "Accept": accept})  # noqa: S310
    return urllib.request.urlopen(request, timeout=TIMEOUT_S)  # noqa: S310


def _get(url: str, accept: str = "*/*") -> bytes:
    with _open(url, accept=accept) as response:
        return response.read()


def _run_query(tap: str, adql: str) -> bytes:
    form = urllib.parse.urlencode(
        {"REQUEST": "doQuery", "LANG": "ADQL", "FORMAT": "csv", "PHASE": "RUN", "QUERY": adql}
    ).encode()
    with _open(f"{tap}/async", form) as response:
        job = response.url
    deadline = time.monotonic() + POLL_LIMIT_S
    while (phase := _get(f"{job}/phase").decode().strip()) != "COMPLETED":
        if phase in ("ERROR", "ABORTED"):
            raise SystemExit(f"TAP job {job} ended in phase {phase}")
        if time.monotonic() > deadline:
            raise SystemExit(f"TAP job {job} still {phase} after {POLL_LIMIT_S} s")
        time.sleep(POLL_INTERVAL_S)
    return _get(f"{job}/results/result")


def fetch(source: Mapping[str, str], cache_dir: Path) -> Path:
    path = cache_dir / source["file"]
    if path.exists() and hashlib.sha256(path.read_bytes()).hexdigest() == source["sha256"]:
        return path
    if "url" in source:
        data = _get(source["url"])
    elif "sparql" in source:
        data = _get(f"{WDQS}?{urllib.parse.urlencode({'query': source['sparql']})}", "text/csv")
    else:
        data = _run_query(source["tap"], source["adql"])
        if data.count(b"\n") > TAP_ROW_LIMIT:
            raise SystemExit(
                f"result hit the TAP limit of {TAP_ROW_LIMIT} rows, so it is truncated"
            )
    cache_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=cache_dir, delete=False) as file:
        file.write(data)
    Path(file.name).replace(path)
    digest = hashlib.sha256(data).hexdigest()
    if not source["sha256"]:
        raise SystemExit(
            f"{path}: sha256 {digest}\nrecord this sha256 in sources.toml after review"
        )
    if digest != source["sha256"]:
        raise SystemExit(f"{path}: sha256 {digest} does not match pinned {source['sha256']}")
    return path
