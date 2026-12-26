const LONGEST: u32 = 9;
const SYMBOLS: usize = 112;
pub(crate) const BITS: u32 = 57;

pub(crate) struct Bits {
    left: u64,
    used: usize,
}

impl Bits {
    #[inline]
    pub(crate) fn at(bytes: &[u8], bit: usize) -> Self {
        let word = bytes.get(bit / 8..).and_then(<[u8]>::first_chunk);
        Self {
            left: word.map_or(0, |word| u64::from_be_bytes(*word)) << (bit % 8),
            used: 0,
        }
    }

    pub(crate) fn used(&self) -> usize {
        self.used
    }

    pub(crate) fn zeros(&self) -> u32 {
        self.left.leading_zeros().min(BITS)
    }

    fn peek(&self, count: u32) -> u64 {
        (self.left >> 1) >> (63 - count)
    }

    pub(crate) fn skip(&mut self, count: u32) {
        self.left <<= count;
        self.used += count as usize;
    }

    pub(crate) fn take(&mut self, count: u32) -> u64 {
        let value = self.peek(count);
        self.skip(count);
        value
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PrefixCode {
    entries: Box<[u16]>,
    longest: u32,
}

impl PrefixCode {
    pub(crate) fn read(section: &mut &[u8]) -> Option<Self> {
        let (&pairs, rest) = section.split_first()?;
        let (pairs, rest) = rest.split_at_checked(pairs.into())?;
        *section = rest;
        Self::new(pairs)
    }

    pub(crate) fn new(pairs: &[u8]) -> Option<Self> {
        let lengths = || pairs.iter().flat_map(|pair| [pair >> 4, pair & 15]);
        let longest = u32::from(lengths().max().unwrap_or(0));
        if longest > LONGEST || 2 * pairs.len() > SYMBOLS {
            return None;
        }
        let end = 1 << longest;
        let mut entries = Vec::with_capacity(end);
        for length in 1..=longest {
            for (symbol, _) in (0..)
                .zip(lengths())
                .filter(|each| u32::from(each.1) == length)
            {
                let entry: u16 = symbol << 4;
                let copies = 1 << (longest - length);
                entries.extend(std::iter::repeat_n(
                    entry + u16::try_from(length).ok()?,
                    copies,
                ));
            }
        }
        if entries.len() > end {
            return None;
        }
        entries.resize(end, 0);
        Some(Self {
            entries: entries.into(),
            longest,
        })
    }

    #[inline]
    pub(crate) fn symbol(&self, bits: &mut Bits) -> usize {
        let at = usize::try_from(bits.peek(self.longest)).unwrap_or(0);
        let entry = self.entries.get(at).copied().unwrap_or(0);
        bits.skip(u32::from(entry & 15));
        usize::from(entry >> 4)
    }

    #[inline]
    pub(crate) fn value(&self, bits: &mut Bits) -> u32 {
        let symbol = u32::try_from(self.symbol(bits)).unwrap_or(0);
        let dropped_bits = (symbol >> 3).saturating_sub(1);
        let dropped = u32::try_from(bits.take(dropped_bits)).unwrap_or(0);
        ((symbol - (dropped_bits << 3)) << dropped_bits) + dropped
    }
}

pub(crate) fn kept_symbol(value: u32) -> usize {
    let dropped_bits = (u32::BITS - value.leading_zeros()).saturating_sub(3);
    ((value >> dropped_bits) + (dropped_bits << 2)) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_come_from_the_highest_down() {
        let bytes = [0b1010_0110, 0xFF, 0, 0, 0, 0, 0, 0, 0b0100_0000];
        let mut bits = Bits::at(&bytes, 1);
        assert_eq!(
            [bits.take(3), bits.take(0), bits.take(6)],
            [0b010, 0, 0b011_011]
        );
        assert_eq!(bits.used(), 9);
        assert_eq!(Bits::at(&bytes, 8).take(57), 0xFF << 49);
        assert_eq!(
            [0, 1, 5].map(|bit| Bits::at(&bytes, bit).zeros()),
            [0, 1, 0]
        );
        assert_eq!(Bits::at(&[0; 8], 3).zeros(), BITS);
    }

    #[test]
    fn bits_past_the_end_are_zero() {
        for bit in [8, 64, usize::MAX] {
            assert_eq!(Bits::at(&[0xFF; 8], bit).take(9), 0);
        }
    }

    #[test]
    fn short_codes_come_first_and_then_low_symbols() {
        let code = PrefixCode::new(&[0x21, 0x03, 0x30]).unwrap();
        let bytes = [0b0101_1011, 0b1000_0000, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut bits = Bits::at(&bytes, 0);
        assert_eq!([(); 4].map(|()| code.symbol(&mut bits)), [1, 0, 3, 4]);
        assert_eq!(bits.used(), 9);
    }

    #[test]
    fn large_values_keep_four_bits_in_the_symbol() {
        for value in (0..300).chain([1_023, 1_024, 40_000, 65_535]) {
            let dropped_bits = (u32::BITS - u32::leading_zeros(value)).saturating_sub(4);
            let symbol = (value >> dropped_bits) + 8 * dropped_bits;
            let mut pairs = [0; SYMBOLS / 2];
            pairs[symbol as usize / 2] = if symbol % 2 == 0 { 0x10 } else { 0x01 };
            let code = PrefixCode::new(&pairs).unwrap();
            let dropped = u64::from(value) & ((1 << dropped_bits) - 1);
            let bytes = (dropped << (63 - dropped_bits)).to_be_bytes();
            let mut bits = Bits::at(&bytes, 0);
            assert_eq!(code.value(&mut bits), value);
            assert_eq!(bits.used(), 1 + dropped_bits as usize);
        }
    }

    #[test]
    fn a_table_is_chosen_by_the_three_highest_bits() {
        let symbols = [0, 1, 7, 8, 9, 10, 15, 16, 65_535].map(kept_symbol);
        assert_eq!(symbols, [0, 1, 7, 8, 8, 9, 11, 12, 59]);
    }

    #[test]
    fn unused_codes_read_as_nothing() {
        for pairs in [&[][..], &[0x00], &[0x02]] {
            let code = PrefixCode::new(pairs).unwrap();
            let mut bits = Bits::at(&[0xFF; 8], 0);
            assert_eq!((code.symbol(&mut bits), bits.used()), (0, 0));
        }
    }

    #[test]
    fn bad_codes_are_refused() {
        for pairs in [&[0x11, 0x10][..], &[0xA0], &[0x0F], &[0; SYMBOLS / 2 + 1]] {
            assert!(PrefixCode::new(pairs).is_none(), "{pairs:?}");
        }
        for section in [&[][..], &[2, 0x11]] {
            assert!(PrefixCode::read(&mut { section }).is_none());
        }
        let mut section = &[1, 0x11, 7][..];
        assert!(PrefixCode::read(&mut section).is_some());
        assert_eq!(section, [7]);
    }
}
