use crate::bits::Bits;

const HEADER_LEN: usize = 16;
const MAX_ROWS_PER_BLOCK: usize = 4_096;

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
        let rows_per_block = 1 << self.block_shift;
        let find_in_block = |first: usize| {
            let Row {
                lows,
                widths,
                mut bits,
            } = self.row(first)?;
            let (lows, widths): (&[_; N], &[_; N]) =
                (lows.try_into().ok()?, widths.try_into().ok()?);
            let mut packed = [(0, 0); N];
            for (index, part) in packed.iter_mut().enumerate() {
                let above_low =
                    i64::from(wanted[index]) - i64::from(i32::from_le_bytes(lows[index]));
                *part = (u32::try_from(above_low).ok()?, u32::from(widths[index]));
                if u32::BITS - part.0.leading_zeros() > part.1 {
                    return None;
                }
            }
            (first..self.row_count.min(first + rows_per_block)).find(|_| {
                packed.iter().fold(true, |same, &(part, width)| {
                    (bits.take(width) == Some(part)) & same
                })
            })
        };
        (0..self.row_count)
            .step_by(rows_per_block)
            .find_map(find_in_block)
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

fn above(low: [u8; 4], more: u32) -> Option<i32> {
    i32::from_le_bytes(low).checked_add_unsigned(more)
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
    fn a_table_without_rows_is_empty() {
        let bytes = table([0, 1, 0, 0], &[], &[]);
        let table = Table::whole(&bytes).unwrap();
        assert_eq!((table.len(), table.get::<2>(0)), (0, None));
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
                }
            }
        }
    }
}
