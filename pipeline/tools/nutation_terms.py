import argparse
import hashlib
from collections.abc import Sequence
from pathlib import Path

PSI_SHA256 = "6da73bfe10873ac815520d00fffd67114d647a34afebc5946cfc275e73693f32"
EPS_SHA256 = "f0dff02c78809b629cc64e2a9fbeffaea5ae20f67e1a62a0ed966f8624807557"
THRESHOLD_UAS = 50.0


def terms(path: Path, sha256: str) -> list[str]:
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != sha256:
        raise SystemExit(f"{path}: sha256 mismatch")
    output = []
    power = None
    for line in data.decode().splitlines():
        fields = line.split()
        if fields[:2] == ["j", "="]:
            power = int(fields[2])
            continue
        if power is None or len(fields) != 17 or not fields[0].isdigit():
            continue
        sin_uas, cos_uas = float(fields[1]), float(fields[2])
        multipliers = [int(field) for field in fields[3:]]
        if any(multipliers[5:]) or max(abs(sin_uas), abs(cos_uas)) < THRESHOLD_UAS:
            continue
        moon, sun, f, d, om = multipliers[:5]
        output.append(
            f"    Term {{ power: {power}, l: {moon}, l_sun: {sun}, f: {f}, d: {d}, om: {om}, "
            f"sin_uas: {sin_uas!r}, cos_uas: {cos_uas!r} }},"
        )
    return output


def table(name: str, rows: list[str]) -> str:
    header = f"#[rustfmt::skip]\npub(crate) const {name}: [Term; {len(rows)}] = ["
    return "\n".join([header, *rows, "];"])


def main(argv: Sequence[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog="nutation_terms")
    parser.add_argument("--psi", type=Path, required=True)
    parser.add_argument("--eps", type=Path, required=True)
    arguments = parser.parse_args(argv)
    print(
        "pub(crate) struct Term {\n    power: u8,\n    l: i8,\n    l_sun: i8,\n    f: i8,\n"
        "    d: i8,\n    om: i8,\n    sin_uas: f64,\n    cos_uas: f64,\n}\n"
    )
    print(table("PSI", terms(arguments.psi, PSI_SHA256)))
    print()
    print(table("EPS", terms(arguments.eps, EPS_SHA256)))


if __name__ == "__main__":
    main()
