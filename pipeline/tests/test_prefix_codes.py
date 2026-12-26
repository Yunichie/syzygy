import unittest

import numpy as np

from syzygy_pipeline import prefix_codes


class PrefixCodeTest(unittest.TestCase):
    def test_small_values_have_their_own_symbol_and_large_ones_drop_bits(self) -> None:
        symbols, dropped_bits = prefix_codes.split(np.array([0, 7, 15, 16, 17, 18, 65_535]), 4)
        self.assertEqual(symbols.tolist(), [0, 7, 15, 16, 16, 17, 111])
        self.assertEqual(dropped_bits.tolist(), [0, 0, 0, 1, 1, 1, 12])

    def test_common_symbols_get_shorter_codes(self) -> None:
        self.assertEqual(prefix_codes.code_lengths([8, 0, 4, 2, 2], 9), [1, 0, 2, 3, 3])
        self.assertEqual(prefix_codes.codewords([1, 0, 2, 3, 3]), [0b0, 0, 0b10, 0b110, 0b111])

    def test_codes_stay_short_and_complete(self) -> None:
        lengths = prefix_codes.code_lengths([2**power for power in range(30)], 9)
        self.assertEqual(max(lengths), 9)
        self.assertEqual(sum(2 ** (9 - length) for length in lengths), 2**9)

    def test_a_lone_symbol_still_has_a_code(self) -> None:
        self.assertEqual(prefix_codes.code_lengths([0, 5], 9), [0, 1])
        self.assertEqual(prefix_codes.code_lengths([0, 0], 9), [0, 0])

    def test_lengths_are_written_up_to_the_last_symbol(self) -> None:
        self.assertEqual(prefix_codes.encode_lengths([1, 0, 2, 0, 0, 0]), bytes([2, 0x10, 0x20]))
        self.assertEqual(prefix_codes.encode_lengths([0, 0]), bytes([0]))

    def test_bits_are_packed_from_the_top(self) -> None:
        values, widths = np.array([[0b101, 1], [0, 0b11]]), np.array([[3, 1], [2, 4]])
        self.assertEqual(prefix_codes.pack_bits(values, widths), bytes([0b10110000, 0b11000000]))

    def test_a_long_run_of_zeros_is_a_wide_one(self) -> None:
        self.assertEqual(prefix_codes.pack_bits(np.array([1]), np.array([600])), bytes(74) + b"\1")

    def test_values_no_code_covers_are_refused(self) -> None:
        for value in (-1, 65_536):
            with self.subTest(value), self.assertRaises(ValueError):
                prefix_codes.encode(np.array([value]), np.array([0]), 1)


if __name__ == "__main__":
    unittest.main()
