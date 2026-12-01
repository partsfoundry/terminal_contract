//! **Machine-checked proofs (Kani) of the request word, the badge table and the byte packing**:
//! [`Request::decode`] and [`admits`] answer every input without panicking, [`Request::decode`]
//! refuses exactly the words with a reserved bit set, [`request`] builds a word for exactly the
//! documented counts, [`admits`] is the table its documentation states, and [`unpack_bytes`] reads
//! back what [`pack_bytes`] packed. Behind `#[cfg(kani)]`, so only `cargo kani` compiles them.

use super::*;

/// Falsification: replayable `falsifications/verification.decode_answers_every_word_and_reads_it_back.patch`
/// **[`Request::decode`] answers every first word without panicking**, and a word it accepts is
/// the word [`request`] builds from the operation and count it answers. [`admits`] answers every
/// badge and operation without panicking too.
#[kani::proof]
fn decode_answers_every_word_and_reads_it_back() {
    let word: u64 = kani::any();
    if let Ok(asked) = Request::decode(word) {
        assert_eq!(request(asked.operation, asked.count), Ok(word));
    }
    let badge: u64 = kani::any();
    let _ = admits(Badge::from(badge), operation(word));
}

/// Falsification: replayable `falsifications/verification.decode_refuses_exactly_the_words_with_a_reserved_bit.patch`
/// **[`Request::decode`] answers [`DecodeError::ReservedBitsSet`] exactly when one of bits 55 to
/// 32 is set**, carrying those bits, written here from the bit numbers rather than from the
/// crate's own mask.
#[kani::proof]
fn decode_refuses_exactly_the_words_with_a_reserved_bit() {
    let word: u64 = kani::any();
    let reserved = word & (0x00ff_ffff << 32);
    let refused = matches!(
        Request::decode(word),
        Err(DecodeError::ReservedBitsSet { reserved_bits }) if reserved_bits == reserved
    );
    assert_eq!(refused, reserved != 0);
}

/// Falsification: replayable `falsifications/verification.request_is_built_exactly_for_the_documented_counts.patch`
/// **[`request`] builds a word for exactly the operations and counts the documentation states**,
/// written here from the operation numbers and ranges rather than from the crate's own table: 1
/// and 2 take any count of 32 bits, 3 and 5 take 1 to 8, 6 takes 0 or 1, and 4 and 7 to 10 take
/// 0. The word it builds carries the operation in bits 63:56 and the count in bits 31:0.
#[kani::proof]
fn request_is_built_exactly_for_the_documented_counts() {
    let number: u8 = kani::any();
    let count: usize = kani::any();
    let wide = count as u64;
    let expected = match number {
        1 | 2 => wide <= 0xffff_ffff,
        3 | 5 => (1..=8).contains(&wide),
        6 => wide <= 1,
        4 | 7..=10 => wide == 0,
        _ => false,
    };
    match request(Operation::from(number), count) {
        Ok(word) => {
            assert!(expected);
            assert_eq!(word, (u64::from(number) << 56) | wide);
        }
        Err(_) => assert!(!expected),
    }
}

/// Falsification: replayable `falsifications/verification.admits_follows_the_documented_badge_table.patch`
/// **[`admits`] is the table its documentation states**, for every badge and every operation: the
/// unbadged copy serves the eight client operations, [`Badge::RAW_ONLY`] raw mode alone,
/// [`Badge::STDIN`] the typed line alone, [`Badge::SUPERVISOR`] the quiesce alone, and any other
/// badge nothing.
#[kani::proof]
fn admits_follows_the_documented_badge_table() {
    let badge: u64 = kani::any();
    let number: u8 = kani::any();
    let expected = match badge {
        0 => matches!(number, 1..=7 | 9),
        1 => matches!(number, 6 | 7),
        2 => number == 10,
        3 => number == 8,
        _ => false,
    };
    assert_eq!(
        admits(Badge::from(badge), Operation::from(number)),
        expected
    );
}

/// Falsification: replayable `falsifications/verification.unpack_bytes_reads_back_what_pack_bytes_packed.patch`
/// **[`unpack_bytes`] reads back what [`pack_bytes`] packed**, for every run of up to nine bytes:
/// the count taken is the length capped at eight, and the bytes unpacked at that count are the
/// bytes taken, followed by zeros. For every word and count, [`unpack_bytes`] answers the word's
/// first `count` bytes followed by zeros, and `None` for every count past eight.
#[kani::proof]
fn unpack_bytes_reads_back_what_pack_bytes_packed() {
    let bytes: [u8; 9] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= bytes.len());
    let (word, taken) = pack_bytes(&bytes[..length]);
    assert_eq!(taken, length.min(8));
    let unpacked = unpack_bytes(word, taken).unwrap();
    for index in 0..8 {
        let expected = if index < taken { bytes[index] } else { 0 };
        assert_eq!(unpacked[index], expected);
    }
    let word: u64 = kani::any();
    let count: usize = kani::any();
    match unpack_bytes(word, count) {
        None => assert!(count > 8),
        Some(unpacked) => {
            assert!(count <= 8);
            let packed = word.to_le_bytes();
            for index in 0..8 {
                let expected = if index < count { packed[index] } else { 0 };
                assert_eq!(unpacked[index], expected);
            }
        }
    }
}
