//! A stored record: one second of wear.
//!
//! What is read here is what the public decoders agree on. The rest of a
//! record (raw optical and temperature counts on a WHOOP 4, whose scale only
//! WHOOP's servers know) is left in the packet, which the caller keeps whole.
//!
//! ```text
//!               WHOOP 4 (v5, 7, 9, 12, 24)    WHOOP 5 (layout 18, 112 bytes)
//! version       1                             1
//! unix seconds  7   u32                       7   u32
//! heart rate    17  u8, 0 = none              14  u8, 0 = none
//! beat count    18  u8                        15  u8, at most 4
//! beats         19… u16 milliseconds          16… u16 of 1/1024 s
//! gravity       36, 40, 44  f32 g (v12, 24)   37, 41, 45  f32 g
//! steps         -                             49  u16 running count
//! skin temp.    -                             65  u16 of 0.01 °C
//! ```

use crate::{Family, PacketType};

/// One second of wear, as the strap stored it.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// The record's layout: a WHOOP 4's version (24 as a rule) or a WHOOP 5's
    /// layout number (18).
    pub version: u8,
    /// When, by the strap's clock.
    pub unix_seconds: u32,
    /// Heart rate in beats a minute; `None` when the strap had no reading
    /// (off the wrist, as a rule).
    pub bpm: Option<u8>,
    /// The beat-to-beat intervals that ended in this second, in milliseconds.
    pub rr_ms: Vec<u16>,
    /// Gravity along the strap's axes, in g: which way up the wrist is.
    pub gravity_g: Option<[f32; 3]>,
    /// The strap's running step count (WHOOP 5).
    pub steps: Option<u16>,
    /// Skin temperature in °C (WHOOP 5), when it is one a wrist can have.
    pub skin_temp_c: Option<f32>,
}

const VERSION: usize = 1;
const TIME: usize = 7;

/// The most beat intervals one WHOOP 4 record has room for.
const W4_MAX_BEATS: usize = 5;
/// A WHOOP 5's biometric layout, its length and the beats it has room for.
const W5_BIOMETRIC: u8 = 18;
const W5_BIOMETRIC_LEN: usize = 112;
const W5_MAX_BEATS: usize = 4;

/// Read a stored record; `None` for another packet, a layout not read here,
/// or one cut short. `None` never means the packet is worthless: keep it.
pub fn decode(family: Family, inner: &[u8]) -> Option<Sample> {
    if PacketType::of(inner) != Some(PacketType::Historical) {
        return None;
    }
    let version = *inner.get(VERSION)?;
    match (family, version) {
        (Family::Whoop4, 5 | 7 | 9 | 12 | 24) => whoop4(inner, version),
        // The layout's fields are at fixed places, so a packet of another
        // length is another layout, not this one with something missing.
        (Family::Whoop5, W5_BIOMETRIC) if inner.len() == W5_BIOMETRIC_LEN => whoop5(inner),
        _ => None,
    }
}

fn whoop4(inner: &[u8], version: u8) -> Option<Sample> {
    let beats = usize::from(*inner.get(18)?).min(W4_MAX_BEATS);
    let rr_ms = (0..beats)
        .map_while(|i| u16_at(inner, 19 + 2 * i))
        .filter(|&ms| ms != 0)
        .collect();
    Some(Sample {
        version,
        unix_seconds: u32_at(inner, TIME)?,
        bpm: bpm(*inner.get(17)?),
        rr_ms,
        gravity_g: match version {
            12 | 24 => vector_at(inner, [36, 40, 44]),
            _ => None,
        },
        steps: None,
        skin_temp_c: None,
    })
}

fn whoop5(inner: &[u8]) -> Option<Sample> {
    let beats = usize::from(*inner.get(15)?).min(W5_MAX_BEATS);
    let rr_ms = (0..beats)
        .map_while(|i| u16_at(inner, 16 + 2 * i))
        .filter(|&ticks| ticks != 0)
        .map(ticks_to_ms)
        .collect();
    Some(Sample {
        version: W5_BIOMETRIC,
        unix_seconds: u32_at(inner, TIME)?,
        bpm: bpm(*inner.get(14)?),
        rr_ms,
        gravity_g: vector_at(inner, [37, 41, 45]),
        steps: u16_at(inner, 49),
        skin_temp_c: u16_at(inner, 65)
            .map(|raw| f32::from(raw) / 100.0)
            .filter(|c| (5.0..=45.0).contains(c)),
    })
}

fn bpm(byte: u8) -> Option<u8> {
    (byte != 0).then_some(byte)
}

/// 1/1024 s to the nearest millisecond.
fn ticks_to_ms(ticks: u16) -> u16 {
    ((u32::from(ticks) * 1000 + 512) / 1024) as u16
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Three floats, when all are there and all are numbers.
fn vector_at(bytes: &[u8], at: [usize; 3]) -> Option<[f32; 3]> {
    let mut vector = [0.0; 3];
    for (value, at) in vector.iter_mut().zip(at) {
        *value = f32::from_bits(u32_at(bytes, at)?);
        if !value.is_finite() {
            return None;
        }
    }
    Some(vector)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(inner: &mut [u8], at: usize, bytes: &[u8]) {
        inner[at..at + bytes.len()].copy_from_slice(bytes);
    }

    /// A WHOOP 4 version-24 record without its envelope, built to
    /// OpenStrap's field table.
    fn whoop4_v24() -> Vec<u8> {
        let mut inner = vec![0u8; 92];
        put(&mut inner, 0, &[47, 24, 5]);
        put(&mut inner, 3, &1234u32.to_le_bytes()); // record counter
        put(&mut inner, 7, &1_718_900_000u32.to_le_bytes());
        inner[17] = 58;
        inner[18] = 2;
        put(&mut inner, 19, &1034u16.to_le_bytes());
        put(&mut inner, 21, &1041u16.to_le_bytes());
        put(&mut inner, 29, &0xAAAAu16.to_le_bytes()); // raw optical, not read
        for (i, g) in [0.02f32, -0.71, 0.70].into_iter().enumerate() {
            put(&mut inner, 36 + 4 * i, &g.to_le_bytes());
        }
        inner
    }

    /// A WHOOP 5 layout-18 record, built to whoop-rs's field table (its
    /// frame offsets less the eight-byte header).
    fn whoop5_r18() -> Vec<u8> {
        let mut inner = vec![0u8; W5_BIOMETRIC_LEN];
        put(&mut inner, 0, &[47, 18, 0]);
        put(&mut inner, 3, &77u32.to_le_bytes()); // record index
        put(&mut inner, 7, &1_760_230_740u32.to_le_bytes());
        inner[14] = 61;
        inner[15] = 2;
        put(&mut inner, 16, &1024u16.to_le_bytes());
        put(&mut inner, 18, &1000u16.to_le_bytes());
        for (i, g) in [0.1f32, 0.2, -0.97].into_iter().enumerate() {
            put(&mut inner, 37 + 4 * i, &g.to_le_bytes());
        }
        put(&mut inner, 49, &4321u16.to_le_bytes());
        put(&mut inner, 65, &3342u16.to_le_bytes());
        inner
    }

    #[test]
    fn a_whoop_4_record() {
        assert_eq!(
            decode(Family::Whoop4, &whoop4_v24()),
            Some(Sample {
                version: 24,
                unix_seconds: 1_718_900_000,
                bpm: Some(58),
                rr_ms: vec![1034, 1041],
                gravity_g: Some([0.02, -0.71, 0.70]),
                steps: None,
                skin_temp_c: None,
            })
        );
    }

    #[test]
    fn a_whoop_5_record() {
        assert_eq!(
            decode(Family::Whoop5, &whoop5_r18()),
            Some(Sample {
                version: 18,
                unix_seconds: 1_760_230_740,
                bpm: Some(61),
                rr_ms: vec![1000, 977], // 1024 and 1000 ticks of 1/1024 s
                gravity_g: Some([0.1, 0.2, -0.97]),
                steps: Some(4321),
                skin_temp_c: Some(33.42),
            })
        );
    }

    #[test]
    fn no_heart_rate_is_none_and_empty_beats_are_left_out() {
        let mut inner = whoop4_v24();
        inner[17] = 0;
        put(&mut inner, 19, &[0, 0]);
        let sample = decode(Family::Whoop4, &inner).unwrap();
        assert_eq!(sample.bpm, None);
        assert_eq!(sample.rr_ms, vec![1041]);
    }

    #[test]
    fn a_beat_count_past_the_records_room_reads_no_further() {
        let mut four = whoop4_v24();
        four[18] = 200;
        // Five words from 19: the two beats, then zeros; never the optical at 29.
        assert_eq!(
            decode(Family::Whoop4, &four).unwrap().rr_ms,
            vec![1034, 1041]
        );
        put(&mut four, 27, &900u16.to_le_bytes());
        assert_eq!(
            decode(Family::Whoop4, &four).unwrap().rr_ms,
            vec![1034, 1041, 900]
        );

        let mut five = whoop5_r18();
        five[15] = 200;
        put(&mut five, 24, &2048u16.to_le_bytes()); // a fifth word: past the room
        assert_eq!(
            decode(Family::Whoop5, &five).unwrap().rr_ms,
            vec![1000, 977]
        );
    }

    #[test]
    fn the_short_whoop_4_versions_have_no_gravity() {
        let mut inner = whoop4_v24();
        inner[VERSION] = 9;
        inner.truncate(24);
        let sample = decode(Family::Whoop4, &inner).unwrap();
        assert_eq!((sample.version, sample.bpm), (9, Some(58)));
        assert_eq!(sample.rr_ms, vec![1034, 1041]);
        assert_eq!(sample.gravity_g, None);
    }

    #[test]
    fn a_skin_temperature_no_wrist_has_is_none() {
        for raw in [0u16, 499, 4501, u16::MAX] {
            let mut inner = whoop5_r18();
            put(&mut inner, 65, &raw.to_le_bytes());
            assert_eq!(decode(Family::Whoop5, &inner).unwrap().skin_temp_c, None);
        }
    }

    #[test]
    fn gravity_that_is_not_a_number_is_none() {
        let mut inner = whoop5_r18();
        put(&mut inner, 41, &f32::NAN.to_le_bytes());
        assert_eq!(decode(Family::Whoop5, &inner).unwrap().gravity_g, None);
    }

    #[test]
    fn what_is_not_read_is_none_not_a_guess() {
        // Another packet type.
        let mut event = whoop4_v24();
        event[0] = 48;
        assert_eq!(decode(Family::Whoop4, &event), None);
        // A layout nobody reads: a WHOOP 4's v25, a WHOOP 5's optical record.
        let mut v25 = whoop4_v24();
        v25[VERSION] = 25;
        assert_eq!(decode(Family::Whoop4, &v25), None);
        let mut optical = whoop5_r18();
        optical[VERSION] = 20;
        assert_eq!(decode(Family::Whoop5, &optical), None);
        // The other family's record.
        assert_eq!(decode(Family::Whoop5, &whoop4_v24()), None);
        assert_eq!(decode(Family::Whoop4, &whoop5_r18()), None);
        // A WHOOP 5 record of another length.
        let mut long = whoop5_r18();
        long.push(0);
        assert_eq!(decode(Family::Whoop5, &long), None);
        // Cut short.
        assert_eq!(decode(Family::Whoop4, &whoop4_v24()[..18]), None);
        assert_eq!(decode(Family::Whoop4, &[]), None);
    }
}
