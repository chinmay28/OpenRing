//! The three checksums a frame carries.

/// CRC-8, polynomial `0x07`, initial value 0: a WHOOP 4 header's check, over
/// its two length bytes.
pub fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |mut crc, &byte| {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
        crc
    })
}

/// CRC-16/MODBUS: a WHOOP 5 header's check, over its first six bytes.
pub fn crc16_modbus(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |mut crc, &byte| {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
        }
        crc
    })
}

/// CRC-32 as zlib computes it: every frame's check over its inner packet.
pub fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(0xFFFF_FFFF, |mut crc: u32, &byte| {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
        crc
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The catalogue's check values for each algorithm.
    #[test]
    fn the_standard_check_values() {
        assert_eq!(crc8(b"123456789"), 0xF4);
        assert_eq!(crc16_modbus(b"123456789"), 0x4B37);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn nothing_in_is_the_initial_value_out() {
        assert_eq!(crc8(&[]), 0);
        assert_eq!(crc16_modbus(&[]), 0xFFFF);
        assert_eq!(crc32(&[]), 0);
    }
}
