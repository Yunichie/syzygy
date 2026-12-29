#[derive(Clone, Debug)]
pub(crate) struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub(crate) fn new(bytes: &'a [u8], at: usize) -> Self {
        Self { bytes, at }
    }

    pub(crate) fn after(&self, count: usize) -> Self {
        Self {
            bytes: self.bytes,
            at: self.at.saturating_add(count),
        }
    }

    pub(crate) fn take(&mut self, width: u32) -> Option<u32> {
        let word = self.word();
        let end = self.at.checked_add(usize::try_from(width).ok()?)?;
        if width > u32::BITS || end > self.bytes.len().checked_mul(8)? {
            return None;
        }
        self.at = end;
        u32::try_from(word & ((1 << width) - 1)).ok()
    }

    pub(crate) fn take_zeros(&mut self) -> Option<u32> {
        let mut count: u32 = 0;
        loop {
            let zeros = self.word().trailing_zeros().min(u32::BITS);
            self.take(zeros)?;
            count = count.checked_add(zeros)?;
            if zeros < u32::BITS {
                self.take(1)?;
                return Some(count);
            }
        }
    }

    fn word(&self) -> u64 {
        let rest = self.bytes.get(self.at / 8..).unwrap_or_default();
        let word = match rest.first_chunk() {
            Some(word) => *word,
            None => std::array::from_fn(|at| rest.get(at).copied().unwrap_or(0)),
        };
        u64::from_le_bytes(word) >> (self.at % 8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_bits_from_the_lowest_up() {
        let mut bits = Bits::new(&[0b1010_0110, 0xFF, 0, 0, 0, 0, 0x80], 1);
        assert_eq!(bits.take(3), Some(0b011));
        assert_eq!(bits.take(0), Some(0));
        assert_eq!(bits.take(12), Some(0b1111_1111_1010));
        assert_eq!(bits.take_zeros(), Some(39));
        assert_eq!(bits.take(1), None);
        assert_eq!(bits.take_zeros(), None);
        assert_eq!(Bits::new(&[0xFF; 9], 7).take(32), Some(u32::MAX));
        assert_eq!(Bits::new(&[0xFF; 9], 0).take(33), None);
        assert_eq!(Bits::new(&[0; 9], 0).take_zeros(), None);
        assert_eq!(Bits::new(&[], usize::MAX).take(1), None);
    }
}
