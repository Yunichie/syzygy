import gzip
import hashlib
import tempfile
import time
import urllib.parse
import urllib.request
from collections.abc import Mapping
from concurrent.futures import ThreadPoolExecutor
from http.client import HTTPResponse
from pathlib import Path

POLL_INTERVAL_S = 2
POLL_LIMIT_S = 600
TAP_ROW_LIMIT = 50_000
QUERIES_AT_ONCE = 4
TIMEOUT_S = 60
USER_AGENT = "syzygy-pipeline/0.1"
WDQS = "https://query.wikidata.org/sparql"


def _open(url: str, data: bytes | None = None, accept: str = "*/*") -> HTTPResponse:
    request = urllib.request.Request(url, data, {"User-Agent": USER_AGENT, "Accept": accept})  # noqa: S310
    return urllib.request.urlopen(request, timeout=TIMEOUT_S)  # noqa: S310


def _get(url: str, accept: str = "*/*") -> bytes:
    with _open(url, accept=accept) as response:
        return response.read()


def get_range(url: str, first: int, length: int) -> bytes:
    request = urllib.request.Request(  # noqa: S310
        url, headers={"User-Agent": USER_AGENT, "Range": f"bytes={first}-{first + length - 1}"}
    )
    with urllib.request.urlopen(request, timeout=TIMEOUT_S) as response:  # noqa: S310
        data = response.read(length + 1)
    if response.status != 206 or len(data) != length:
        raise SystemExit(f"{url}: status {response.status}, {len(data)} bytes, expected {length}")
    return data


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


def _query(source: Mapping[str, str], adql: str) -> bytes:
    data = _run_query(source["tap"], adql)
    if data.count(b"\n") > TAP_ROW_LIMIT:
        raise SystemExit(f"result hit the TAP limit of {TAP_ROW_LIMIT} rows, so it is truncated")
    return data


def save(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as file:
        file.write(data)
    Path(file.name).replace(path)


def download(url: str, path: Path, max_age_s: float) -> Path:
    if path.exists() and time.time() - path.stat().st_mtime < max_age_s:
        return path
    headers = {"User-Agent": USER_AGENT, "Accept-Encoding": "gzip"}
    request = urllib.request.Request(url, headers=headers)  # noqa: S310
    try:
        with urllib.request.urlopen(request, timeout=TIMEOUT_S) as response:  # noqa: S310
            data = response.read()
            is_packed = response.headers.get("Content-Encoding") == "gzip"
    except OSError as error:
        if not path.exists():
            raise
        print(f"{url}: {error}, so the older copy is used")
        return path
    save(path, gzip.decompress(data) if is_packed else data)
    return path


def _query_parts(source: Mapping[str, str], cache_dir: Path) -> bytes:
    query = hashlib.sha256(source["adql"].encode()).hexdigest()[:8]

    def read_part(part: int) -> list[bytes]:
        path = cache_dir / f"{source['file']}-parts-{query}" / f"{part}.csv"
        if not path.exists():
            save(path, _query(source, source["adql"].format(part=part)))
        return path.read_bytes().split(b"\n", 1)

    with ThreadPoolExecutor(QUERIES_AT_ONCE) as pool:
        parts = list(pool.map(read_part, range(source["parts"])))
    return parts[0][0] + b"\n" + b"".join(rows for _, rows in parts)


def fetch(source: Mapping[str, str], cache_dir: Path) -> Path:
    path = cache_dir / source["file"]
    if path.exists() and hashlib.sha256(path.read_bytes()).hexdigest() == source["sha256"]:
        return path
    if "url" in source:
        data = _get(source["url"])
    elif "sparql" in source:
        endpoint = source.get("endpoint", WDQS)
        data = _get(f"{endpoint}?{urllib.parse.urlencode({'query': source['sparql']})}", "text/csv")
    elif "parts" in source:
        data = _query_parts(source, cache_dir)
    else:
        data = _query(source, source["adql"])
    save(path, data)
    digest = hashlib.sha256(data).hexdigest()
    if not source["sha256"]:
        raise SystemExit(
            f"{path}: sha256 {digest}\nrecord this sha256 in sources.toml after review"
        )
    if digest != source["sha256"]:
        raise SystemExit(f"{path}: sha256 {digest} does not match pinned {source['sha256']}")
    return path
