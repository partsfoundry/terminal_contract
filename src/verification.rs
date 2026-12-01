//! **Machine-checked proofs (Kani) of the request word, the badge table and the byte packing**:
//! [`decode`] and [`admits`] answer every input without panicking, [`decode`] refuses exactly the
//! words with a reserved bit set, [`admits`] is the table its documentation states, and
//! [`unpack_bytes`] reads back what [`pack_bytes`] packed. Behind `#[cfg(kani)]`, so only `cargo
//! kani` compiles them.

use super::*;

/// Falsification: replayable `falsifications/verification.decode_answers_every_word_and_reads_it_back.patch`
/// **[`decode`] answers every first word without panicking**, and a word it accepts is the word
/// [`req`] builds from the operation and length it answers. [`admits`] answers every badge and
/// operation without panicking too.
#[kani::proof]
fn decode_answers_every_word_and_reads_it_back() {
    let word: u64 = kani::any();
    if let Some((operation, length)) = decode(word) {
        assert_eq!(req(operation, length as u64), word);
    }
    let badge: u64 = kani::any();
    let _ = admits(badge, operation(word));
}

/// Falsification: replayable `falsifications/verification.decode_refuses_exactly_the_words_with_a_reserved_bit.patch`
/// **[`decode`] answers `None` exactly when one of bits 55 to 32 is set**, written here from the
/// bit numbers rather than from the crate's own mask.
#[kani::proof]
fn decode_refuses_exactly_the_words_with_a_reserved_bit() {
    let word: u64 = kani::any();
    let reserved = (word >> 32) & 0x00ff_ffff;
    assert_eq!(decode(word).is_none(), reserved != 0);
}

/// Falsification: replayable `falsifications/verification.admits_follows_the_documented_badge_table.patch`
/// **[`admits`] is the table its documentation states**, for every badge and every operation: the
/// unbadged copy serves the eight client operations, [`RAW_ONLY_BADGE`] raw mode alone,
/// [`STDIN_BADGE`] the typed line alone, [`SUPERVISOR_BADGE`] the quiesce alone, and any other
/// badge nothing.
#[kani::proof]
fn admits_follows_the_documented_badge_table() {
    let badge: u64 = kani::any();
    let operation: u64 = kani::any();
    let client = [
        OPERATION_WRITE,
        OPERATION_READLINE,
        OPERATION_BYTES,
        OPERATION_INTRCOUNT,
        OPERATION_SUSPEND_COUNT,
        OPERATION_PRINT,
        OPERATION_RAWMODE,
        OPERATION_READRAW,
    ];
    let expected = if badge == 0 {
        client.contains(&operation)
    } else if badge == RAW_ONLY_BADGE {
        operation == OPERATION_RAWMODE || operation == OPERATION_READRAW
    } else if badge == STDIN_BADGE {
        operation == OPERATION_READ_LINE_BYTES
    } else if badge == SUPERVISOR_BADGE {
        operation == OPERATION_QUIESCE
    } else {
        false
    };
    assert_eq!(admits(badge, operation), expected);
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
