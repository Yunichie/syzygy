import heapq
from collections.abc import Sequence

import numpy as np

LONGEST = 9
SYMBOLS = 112


def split(values: np.ndarray, kept_bits: int) -> tuple[np.ndarray, np.ndarray]:
    dropped_bits = np.maximum(np.frexp(values)[1] - kept_bits, 0)
    return (values >> dropped_bits) + (dropped_bits << (kept_bits - 1)), dropped_bits


def code_lengths(counts: Sequence[int], longest: int) -> list[int]:
    weights = {symbol: count for symbol, count in enumerate(counts) if count}
    lengths = dict.fromkeys(weights, 0)
    while weights:
        heap = [(weight, symbol, [symbol]) for symbol, weight in weights.items()]
        heapq.heapify(heap)
        while len(heap) > 1:
            (light, first, some), (heavy, second, others) = heapq.heappop(heap), heapq.heappop(heap)
            for symbol in some + others:
                lengths[symbol] += 1
            heapq.heappush(heap, (light + heavy, min(first, second), some + others))
        if max(lengths.values()) <= longest:
            break
        weights = {symbol: weight // 2 + 1 for symbol, weight in weights.items()}
        lengths = dict.fromkeys(weights, 0)
    return [max(lengths[symbol], 1) if symbol in lengths else 0 for symbol in range(len(counts))]


def codewords(lengths: Sequence[int]) -> list[int]:
    words = [0] * len(lengths)
    at = 0
    for length, symbol in sorted((each, symbol) for symbol, each in enumerate(lengths) if each):
        words[symbol] = at >> (LONGEST - length)
        at += 1 << (LONGEST - length)
    return words


def encode_lengths(lengths: Sequence[int]) -> bytes:
    used = max((symbol + 1 for symbol, length in enumerate(lengths) if length), default=0)
    used += used % 2
    pairs = zip(lengths[:used:2], lengths[1:used:2], strict=True)
    return bytes([used // 2, *(first << 4 | second for first, second in pairs)])


def encode(
    values: np.ndarray, contexts: np.ndarray, context_count: int
) -> tuple[bytes, np.ndarray, np.ndarray]:
    symbols, extra_bits = split(values, 4)
    if len(values) and (values.min() < 0 or symbols.max() >= SYMBOLS):
        raise ValueError(f"values from {values.min()} to {values.max()} do not fit a prefix code")
    counts = np.bincount(contexts * SYMBOLS + symbols, minlength=context_count * SYMBOLS)
    lengths = [code_lengths(row, LONGEST) for row in counts.reshape(-1, SYMBOLS).tolist()]
    words = np.array([codewords(row) for row in lengths])[contexts, symbols]
    extras = values & ((1 << extra_bits) - 1)
    return (
        b"".join(map(encode_lengths, lengths)),
        np.stack([words, extras], axis=1),
        np.stack([np.array(lengths)[contexts, symbols], extra_bits], axis=1),
    )


def pack_bits(values: np.ndarray, widths: np.ndarray) -> bytes:
    values, widths = np.ravel(values), np.ravel(widths)
    ends = np.cumsum(widths)
    bits_after = np.repeat(ends, widths) - np.arange(widths.sum()) - 1
    return np.packbits((np.repeat(values, widths) >> bits_after & 1).astype(np.uint8)).tobytes()
