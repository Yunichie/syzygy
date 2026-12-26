const BLOCK_LEN: usize = 16;

static TABLES: [[u32; 256]; BLOCK_LEN] = {
    let mut tables = [[0; 256]; BLOCK_LEN];
    let mut byte = 0_u32;
    while byte < 256 {
        let mut crc = byte;
        let mut bit = 0;
        while bit < 8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            bit += 1;
        }
        tables[0][byte as usize] = crc;
        byte += 1;
    }
    let mut at = 256;
    while at < BLOCK_LEN * 256 {
        let before = tables[at / 256 - 1][at % 256];
        tables[at / 256][at % 256] = (before >> 8) ^ tables[0][(before & 0xFF) as usize];
        at += 1;
    }
    tables
};

pub fn crc32(data: &[u8]) -> u32 {
    let (blocks, rest) = data.as_chunks::<BLOCK_LEN>();
    let crc = blocks.iter().fold(!0, |crc: u32, block| {
        let mut block = *block;
        for (byte, before) in block.iter_mut().zip(crc.to_le_bytes()) {
            *byte ^= before;
        }
        let steps = block.iter().zip(TABLES.iter().rev());
        steps.fold(0, |crc, (&byte, table)| crc ^ table[usize::from(byte)])
    });
    !rest.iter().fold(crc, |crc, &byte| {
        (crc >> 8) ^ TABLES[0][usize::from(crc.to_le_bytes()[0] ^ byte)]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn crc32_matches_check_values_longer_than_a_block() {
        assert_eq!(crc32(&[0; 32]), 0x190A_55AD);
        assert_eq!(crc32(&[0xFF; 32]), 0xFF6C_AB0B);
        let rising: Vec<u8> = (0..32).collect();
        assert_eq!(crc32(&rising), 0x9126_7E8A);
        let text = b"The quick brown fox jumps over the lazy dog";
        assert_eq!(crc32(text), 0x414F_A339);
    }
}
