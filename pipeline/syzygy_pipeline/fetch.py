import hashlib
import tempfile
import time
import urllib.parse
import urllib.request
from collections.abc import Mapping
from pathlib import Path

POLL_INTERVAL_S = 2
POLL_LIMIT_S = 600
TAP_ROW_LIMIT = 50_000
TIMEOUT_S = 60


def _get(url: str) -> bytes:
    with urllib.request.urlopen(url, timeout=TIMEOUT_S) as response:  # noqa: S310
        return response.read()


def _run_query(tap: str, adql: str) -> bytes:
    form = urllib.parse.urlencode(
        {"REQUEST": "doQuery", "LANG": "ADQL", "FORMAT": "csv", "PHASE": "RUN", "QUERY": adql}
    ).encode()
    with urllib.request.urlopen(f"{tap}/async", data=form, timeout=TIMEOUT_S) as response:  # noqa: S310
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
