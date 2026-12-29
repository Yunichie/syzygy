use std::ops::Range;

use crate::bits::Bits;

const HEADER_LEN: usize = 16;
const MAX_ROWS_PER_BLOCK: usize = 4_096;
const SEEN_BITS: usize = 57;
const GROUP_ROWS: usize = 8;
const WINDOW: usize = 264;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Table<'a> {
    row_count: usize,
    block_shift: u32,
    columns: usize,
    blocks: &'a [u8],
    data: &'a [u8],
}

struct Row<'a> {
    lows: &'a [[u8; 4]],
    widths: &'a [u8],
    bits: Bits<'a>,
}

struct Pattern {
    start: usize,
    row_width: usize,
    wanted: u64,
}

impl Pattern {
    fn new<const N: usize>(block: &[u8], wanted: [i32; N]) -> Option<Self> {
        let (start, columns) = block.split_first_chunk()?;
        let (lows, widths) = columns.split_at_checked(N * 4)?;
        let (mut packed, mut row_width) = (0_u64, 0_u32);
        for ((low, width), wanted) in lows.as_chunks().0.iter().zip(widths).zip(wanted) {
            let width = Some(u32::from(*width)).filter(|&width| width <= u32::BITS)?;
            let above_low = i64::from(wanted) - i64::from(i32::from_le_bytes(*low));
            let above_low = u32::try_from(above_low).ok()?;
            if u32::BITS - above_low.leading_zeros() > width {
                return None;
            }
            packed |= u64::from(above_low).unbounded_shl(row_width);
            row_width += width;
        }
        Some(Self {
            start: usize::try_from(u32::from_le_bytes(*start)).ok()?,
            row_width: usize::try_from(row_width).ok()?,
            wanted: packed & (u64::MAX >> (64 - SEEN_BITS)),
        })
    }

    fn find(
        &self,
        data: &[u8],
        groups: usize,
        check: impl Fn(usize) -> Option<usize>,
    ) -> Option<usize> {
        match self.row_width {
            0 => (0..groups).find_map(check),
            1..=8 => self.scan::<1>(data, groups, check),
            9..=19 => self.scan::<2>(data, groups, check),
            20..=SEEN_BITS => self.scan::<4>(data, groups, check),
            _ => self.scan::<GROUP_ROWS>(data, groups, check),
        }
    }

    fn scan<const WORDS: usize>(
        &self,
        data: &[u8],
        groups: usize,
        check: impl Fn(usize) -> Option<usize>,
    ) -> Option<usize> {
        let per_word = GROUP_ROWS / WORDS;
        let seen = self.row_width.min(SEEN_BITS);
        let left_out = (per_word * seen).saturating_sub(SEEN_BITS);
        let words = std::array::from_fn(|word| {
            let bit = self.start % 8 + word * per_word * self.row_width;
            let first = (bit + left_out / 2) / 8;
            let mut fields = [0; 4];
            for start in (0..per_word).map(|row| bit + row * self.row_width) {
                let clipped = (first * 8).saturating_sub(start);
                let shift = start.saturating_sub(first * 8);
                let end = (shift + seen - clipped).min(64);
                let (lowest, highest) = (1 << shift, 1 << (end - 1));
                let wanted = self.wanted >> clipped << shift;
                for (field, bits) in
                    fields
                        .iter_mut()
                        .zip([highest - lowest, wanted, lowest, highest])
                {
                    *field |= bits;
                }
            }
            (first, fields)
        });
        let data = data.get(self.start / 8..)?;
        let step = self.row_width;
        let whole = (data.len() + step).saturating_sub(WINDOW) / step;
        let whole = whole.min(groups);
        let mut group = 0;
        while group < whole {
            let windows = data.get(group * step..(whole - 1) * step + WINDOW)?;
            let Some(skipped) = next_match::<WORDS>(&words, windows, step) else {
                break;
            };
            if let Some(row) = check(group + skipped) {
                return Some(row);
            }
            group += skipped + 1;
        }
        (whole..groups).find_map(|group| {
            let window = padded_window(data.get(group * step..)?);
            next_match::<WORDS>(&words, &window, step).and_then(|_| check(group))
        })
    }
}

#[inline(never)]
fn next_match<const WORDS: usize>(
    words: &[(usize, [u64; 4]); WORDS],
    data: &[u8],
    step: usize,
) -> Option<usize> {
    let words = *words;
    let mut rest = data;
    while let Some(window) = rest.first_chunk::<WINDOW>() {
        let mut hits = 0;
        for (first, [below_highest, wanted, lowest, highest]) in words {
            let first = first & 0xFF;
            let word = u64::from_le_bytes(std::array::from_fn(|byte| window[first + byte]));
            let apart = (word ^ wanted) & below_highest;
            hits |= apart.wrapping_sub(lowest) & highest;
        }
        if hits != 0 {
            return Some((data.len() - rest.len()) / step);
        }
        rest = rest.get(step..)?;
    }
    None
}

fn padded_window(rest: &[u8]) -> [u8; WINDOW] {
    let mut window = [0; WINDOW];
    if let Some(start) = window.get_mut(..rest.len()) {
        start.copy_from_slice(rest);
    }
    window
}

impl<'a> Table<'a> {
    pub(crate) fn split(section: &'a [u8]) -> Option<(Self, &'a [u8])> {
        let (header, rest) = section.split_first_chunk::<HEADER_LEN>()?;
        let mut counts = [0; 4];
        for (count, bytes) in counts.iter_mut().zip(header.as_chunks().0) {
            *count = usize::try_from(u32::from_le_bytes(*bytes)).ok()?;
        }
        let [row_count, rows_per_block, columns, data_len] = counts;
        if !rows_per_block.is_power_of_two() || rows_per_block > MAX_ROWS_PER_BLOCK {
            return None;
        }
        let blocks_len = row_count
            .div_ceil(rows_per_block)
            .checked_mul(block_len(columns)?)?;
        let (blocks, rest) = rest.split_at_checked(blocks_len)?;
        let (data, rest) = rest.split_at_checked(data_len)?;
        let table = Self {
            row_count,
            block_shift: rows_per_block.trailing_zeros(),
            columns,
            blocks,
            data,
        };
        Some((table, rest))
    }

    pub(crate) fn whole(section: &'a [u8]) -> Option<Self> {
        let (table, rest) = Self::split(section)?;
        rest.is_empty().then_some(table)
    }

    pub(crate) fn len(&self) -> usize {
        self.row_count
    }

    pub(crate) fn columns(&self) -> usize {
        self.columns
    }

    pub(crate) fn get<const N: usize>(&self, row: usize) -> Option<[i32; N]> {
        let Row {
            lows,
            widths,
            mut bits,
        } = self.row(row)?;
        let (lows, widths): (&[_; N], &[_; N]) = (lows.try_into().ok()?, widths.try_into().ok()?);
        let mut values = [0; N];
        for ((value, low), width) in values.iter_mut().zip(lows).zip(widths) {
            *value = above(*low, bits.take(u32::from(*width))?)?;
        }
        Some(values)
    }

    pub(crate) fn read(&self, row: usize) -> Option<impl Iterator<Item = Option<i32>> + use<'a>> {
        let Row {
            lows,
            widths,
            mut bits,
        } = self.row(row)?;
        let columns = lows.iter().zip(widths);
        Some(columns.map(move |(&low, &width)| above(low, bits.take(u32::from(width))?)))
    }

    pub(crate) fn find<const N: usize>(&self, wanted: [i32; N]) -> Option<usize> {
        if N != self.columns {
            return None;
        }
        let is_wanted = |row: &usize| self.get(*row) == Some(wanted);
        let rows_per_block = 1 << self.block_shift;
        let mut blocks = self.blocks.chunks_exact(block_len(N)?).peekable();
        let mut first = 0;
        let mut most_joined = 8 * rows_per_block;
        while let Some(mut block) = blocks.next() {
            let pattern = Pattern::new(block, wanted);
            let widths = block.iter().rev().take(N);
            let block_bits = widths.map(|&width| u64::from(width)).sum::<u64>() << self.block_shift;
            let mut end = first + rows_per_block;
            while end - first < most_joined
                && let Some(next) = blocks.next_if(|next| goes_on(block, next, block_bits))
            {
                block = next;
                end += rows_per_block;
            }
            most_joined *= 2;
            let end = end.min(self.row_count);
            let found = pattern.and_then(|pattern| {
                pattern.find(self.data, (end - first).div_ceil(GROUP_ROWS), |group| {
                    let first = first + group * GROUP_ROWS;
                    (first..end.min(first + GROUP_ROWS)).find(is_wanted)
                })
            });
            if found.is_some() {
                return found;
            }
            first = end;
        }
        None
    }

    pub(crate) fn first_at_least(&self, wanted: i32) -> usize {
        let is_less = |value: Option<i32>| value.is_some_and(|value| value < wanted);
        let rows_per_block = 1 << self.block_shift;
        let blocks = 0..self.row_count.div_ceil(rows_per_block);
        let later = partition(blocks, |block| {
            let row = self.read(block << self.block_shift);
            is_less(row.and_then(|mut row| row.next()?))
        });
        let Some(start) = later.checked_sub(1).map(|block| block << self.block_shift) else {
            return 0;
        };
        let rows = start + 1..self.row_count.min(start + rows_per_block);
        let Some((&low, &width, row)) = self
            .row(start)
            .and_then(|row| Some((row.lows.first()?, row.widths.first()?, row)))
        else {
            return start;
        };
        let row_width: usize = row.widths.iter().map(|&width| usize::from(width)).sum();
        partition(rows, |at| {
            let mut bits = row.bits.after((at - start) * row_width);
            is_less(
                bits.take(u32::from(width))
                    .and_then(|more| above(low, more)),
            )
        })
    }

    fn row(&self, row: usize) -> Option<Row<'a>> {
        if row >= self.row_count {
            return None;
        }
        let block_len = block_len(self.columns)?;
        let block = (row >> self.block_shift).checked_mul(block_len)?;
        let (start, block) = self.blocks.get(block..)?.split_first_chunk()?;
        let (lows, block) = block.split_at_checked(self.columns.checked_mul(4)?)?;
        let widths = block.get(..self.columns)?;
        let row_width: usize = widths.iter().map(|&width| usize::from(width)).sum();
        let in_block = row & ((1 << self.block_shift) - 1);
        let start = usize::try_from(u32::from_le_bytes(*start)).ok()?;
        let at = start.checked_add(in_block.checked_mul(row_width)?)?;
        Some(Row {
            lows: lows.as_chunks().0,
            widths,
            bits: Bits::new(self.data, at),
        })
    }
}

fn partition(mut range: Range<usize>, is_before: impl Fn(usize) -> bool) -> usize {
    while !range.is_empty() {
        let middle = usize::midpoint(range.start, range.end);
        if is_before(middle) {
            range.start = middle + 1;
        } else {
            range.end = middle;
        }
    }
    range.start
}

fn above(low: [u8; 4], more: u32) -> Option<i32> {
    i32::from_le_bytes(low).checked_add_unsigned(more)
}

fn goes_on(block: &[u8], next: &[u8], block_bits: u64) -> bool {
    let start = |block: &[u8]| Some(u64::from(u32::from_le_bytes(*block.first_chunk()?)));
    block.get(4..) == next.get(4..) && start(next) == start(block).map(|start| start + block_bits)
}

fn block_len(columns: usize) -> Option<usize> {
    columns.checked_mul(5)?.checked_add(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(counts: [u32; 4], blocks: &[(u32, [i32; 2], [u8; 2])], data: &[u8]) -> Vec<u8> {
        let mut table = counts.map(u32::to_le_bytes).concat();
        for (start, lows, widths) in blocks {
            table.extend(start.to_le_bytes());
            table.extend(lows.map(i32::to_le_bytes).concat());
            table.extend(widths);
        }
        [&table, data].concat()
    }

    fn two_blocks() -> Vec<u8> {
        let blocks = [(0, [-5, 100], [3, 0]), (6, [i32::MIN, 7], [32, 1])];
        table(
            [3, 2, 2, 5],
            &blocks,
            &[0b1100_0101, 0xFF, 0xFF, 0xFF, 0b0111_1111],
        )
    }

    #[test]
    fn reads_every_row_from_its_own_block() {
        let bytes = [two_blocks(), b"rest".to_vec()].concat();
        let (table, rest) = Table::split(&bytes).unwrap();
        assert_eq!((table.len(), table.columns(), rest), (3, 2, &b"rest"[..]));
        let rows = [0, 1, 2, 3].map(|row| table.get::<2>(row));
        assert_eq!(
            rows,
            [Some([0, 100]), Some([-5, 100]), Some([i32::MAX, 8]), None]
        );
        assert_eq!(table.get::<1>(0), None);
        assert_eq!(
            [
                [0, 100],
                [-5, 100],
                [i32::MAX, 8],
                [3, 100],
                [-6, 100],
                [0, 101],
                [0, 8]
            ]
            .map(|row| table.find(row)),
            [Some(0), Some(1), Some(2), None, None, None, None]
        );
        assert_eq!(table.find([0]), None);
        assert!(Table::whole(&bytes).is_none());
        assert!(Table::whole(&two_blocks()).is_some());
    }

    #[test]
    fn finds_the_first_row_at_every_width() {
        for widths in [
            [2, 17],
            [1, 0],
            [0, 5],
            [0, 0],
            [8, 0],
            [9, 0],
            [0, 18],
            [20, 0],
            [25, 32],
            [3, 2],
            [13, 32],
            [32, 30],
            [32, 32],
        ] {
            let mut state = 7_u64;
            let mut value = |width: u8| {
                state = state.wrapping_mul(6_364_136_223_846_793_005) + 1;
                (state >> 40) & ((1 << width) - 1)
            };
            let mut bits = Vec::new();
            for _ in 0..75 {
                for width in widths {
                    let value = value(width);
                    bits.extend((0..width).map(|bit| (value >> bit & 1) == 1));
                }
            }
            let mut data = vec![0; bits.len().div_ceil(8)];
            for (at, _) in bits.iter().enumerate().filter(|(_, bit)| **bit) {
                data[at / 8] |= 1 << (at % 8);
            }
            let row_bits = u32::from(widths[0]) + u32::from(widths[1]);
            let blocks = [(0, [-9, 4], widths), (32 * row_bits, [-9, 4], widths)];
            let blocks = [&blocks[..], &[(64 * row_bits, [-9, 4], widths)]].concat();
            let data_len = u32::try_from(data.len()).unwrap();
            let bytes = table([75, 32, 2, data_len], &blocks, &data);
            let table = Table::whole(&bytes).unwrap();
            let rows: Vec<Option<[i32; 2]>> = (0..75).map(|row| table.get(row)).collect();
            for wanted in rows.iter().flatten().copied().chain([[-8, 5], [-9, 4]]) {
                let first = rows.iter().position(|row| *row == Some(wanted));
                assert_eq!(table.find(wanted), first, "{widths:?} {wanted:?}");
            }
        }
    }

    #[test]
    fn finds_where_a_value_would_begin() {
        let firsts: Vec<i32> = (0..75).map(|row| (row * row / 90) * 2 - 7).collect();
        let lows = [-7, -7, firsts[64]];
        let (mut bits, mut blocks) = (Vec::new(), Vec::new());
        for (row, first) in firsts.iter().enumerate() {
            if row % 32 == 0 {
                let start = u32::try_from(bits.len()).unwrap();
                blocks.push((start, [lows[row / 32], 0], [7, 5]));
            }
            let value = (first - lows[row / 32]).unsigned_abs();
            bits.extend((0..7).map(|bit| (value >> bit & 1) == 1));
            bits.extend([true; 5]);
        }
        let mut data = vec![0; bits.len().div_ceil(8)];
        for (at, _) in bits.iter().enumerate().filter(|(_, bit)| **bit) {
            data[at / 8] |= 1 << (at % 8);
        }
        let counts = [75, 32, 2, u32::try_from(data.len()).unwrap()];
        let bytes = table(counts, &blocks, &data);
        let table = Table::whole(&bytes).unwrap();
        for wanted in -10..130 {
            let expected = firsts.partition_point(|&first| first < wanted);
            assert_eq!(table.first_at_least(wanted), expected, "{wanted}");
        }
    }

    #[test]
    fn a_table_without_rows_is_empty() {
        let bytes = table([0, 1, 0, 0], &[], &[]);
        let table = Table::whole(&bytes).unwrap();
        assert_eq!((table.len(), table.get::<2>(0)), (0, None));
        assert_eq!(table.first_at_least(3), 0);
        assert_eq!(Table::default().len(), 0);
    }

    #[test]
    fn values_past_the_end_or_the_range_are_refused() {
        let past = table([1, 1, 2, 1], &[(1, [0, 0], [4, 4])], &[0xFF]);
        assert_eq!(Table::whole(&past).unwrap().get::<2>(0), None);
        let over = table([1, 1, 2, 1], &[(0, [i32::MAX, 0], [1, 0])], &[1]);
        assert_eq!(Table::whole(&over).unwrap().get::<2>(0), None);
        let wide = table([1, 1, 2, 8], &[(0, [0, 0], [33, 0])], &[0; 8]);
        assert_eq!(Table::whole(&wide).unwrap().get::<2>(0), None);
        for rows_per_block in [0, 3, 8192, u32::MAX] {
            let bytes = table([1, rows_per_block, 2, 0], &[(0, [0, 0], [0, 0])], &[]);
            assert!(Table::split(&bytes).is_none(), "{rows_per_block}");
        }
    }

    #[test]
    fn damaged_tables_never_panic() {
        let bytes = two_blocks();
        for len in 0..bytes.len() {
            assert!(Table::split(&bytes[..len]).is_none(), "{len}");
        }
        for at in 0..bytes.len() {
            for flip in [1, 0x80, 0xFF] {
                let mut bytes = bytes.clone();
                bytes[at] ^= flip;
                if let Some((table, _)) = Table::split(&bytes) {
                    for row in [0, 1, 2, table.len()] {
                        let _ = table.get::<2>(row);
                    }
                    let _ = table.find([0, 100]);
                    let _ = table.first_at_least(1);
                }
            }
        }
    }
}
