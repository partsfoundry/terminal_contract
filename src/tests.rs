use crate as proto;
use proto::{
    Badge, Control, DecodeError, Note, Operation, ReplyFlags, Request, RequestError, StartFlags,
};

extern crate std;
use std::format;
use std::string::ToString;

/// Every operation the contract defines, with the least and the greatest count it takes, written
/// from the documentation rather than from the crate's own table.
const DEFINED: [(u8, u64, u64); 10] = [
    (1, 0, 0xffff_ffff),
    (2, 0, 0xffff_ffff),
    (3, 1, 8),
    (4, 0, 0),
    (5, 1, 8),
    (6, 0, 1),
    (7, 0, 0),
    (8, 0, 0),
    (9, 0, 0),
    (10, 0, 0),
];

/// `ReplyFlags::RETRY` is distinguishable from every other read reply, in both shapes: a line
/// reply of length zero with no flags is an empty line, and a raw reply always carries 1 to 8
/// bytes. A bit the contract does not define leaves the answer as it was.
#[test]
fn a_retry_is_never_mistaken_for_data() {
    let retry = u64::from(ReplyFlags::RETRY);
    assert!(proto::is_retry(0, retry));
    assert!(
        proto::is_retry(0, retry | 1 << 40),
        "an unknown bit is ignored"
    );
    assert!(!proto::is_retry(0, 0), "an empty line is not a retry");
    assert!(!proto::is_retry(0, u64::from(ReplyFlags::INTERRUPTED)));
    assert!(
        !proto::is_retry(1, retry),
        "a one-byte raw read of 0x04 is data"
    );
    assert!(!proto::is_retry(u64::MAX, retry));
}

/// The wire values a peer compiles in: a drifted number reassigns another operation's traffic or
/// makes an interrupted read look like a normal empty line.
#[test]
fn the_wire_values_are_pinned() {
    let operations = [
        (Operation::WRITE, 1),
        (Operation::READ_LINE, 2),
        (Operation::BYTES, 3),
        (Operation::INTERRUPT_COUNT, 4),
        (Operation::PRINT, 5),
        (Operation::RAW_MODE, 6),
        (Operation::READ_RAW, 7),
        (Operation::QUIESCE, 8),
        (Operation::SUSPEND_COUNT, 9),
        (Operation::READ_LINE_BYTES, 10),
    ];
    for (operation, number) in operations {
        assert_eq!(u8::from(operation), number);
        assert_eq!(u64::from(operation), u64::from(number));
        assert_eq!(Operation::from(number), operation);
    }
    assert_eq!(u64::from(Operation::from(0xff)), 0xff);
    assert_eq!(u64::from(ReplyFlags::EOF), 1);
    assert_eq!(u64::from(ReplyFlags::INTERRUPTED), 2);
    assert_eq!(u64::from(ReplyFlags::RETRY), 4);
    assert_eq!(ReplyFlags::from(4), ReplyFlags::RETRY);
    assert_eq!(u64::from(Badge::UNBADGED), 0);
    assert_eq!(u64::from(Badge::RAW_ONLY), 1);
    assert_eq!(u64::from(Badge::STDIN), 2);
    assert_eq!(u64::from(Badge::SUPERVISOR), 3);
    assert_eq!(u64::from(Control::RESUME), 1);
    assert_eq!(u64::from(Control::QUIT), 2);
    assert_eq!(u64::from(Control::HANDOFF), 3);
    assert_eq!(Control::from(3), Control::HANDOFF);
    assert_eq!(u64::from(Note::ABSORBED), 1);
    assert_eq!(u64::from(Note::NOT_ABSORBED), 2);
    assert_eq!(u64::from(Note::WRITTEN), 3);
    assert_eq!(u64::from(Note::NOT_WRITTEN), 4);
    assert_eq!(Note::from(4), Note::NOT_WRITTEN);
    assert_eq!(proto::QUIESCED, u64::from_be_bytes(*b"\0\0\0\0QUIT"));
    assert_eq!(proto::BAD_REQUEST, u64::MAX);
    assert_eq!(proto::OPERATION_SHIFT, 56);
}

/// The two start bits are the two lowest bits, one each, and `contains` reads each alone.
#[test]
fn the_two_start_bits_are_distinct_low_bits() {
    assert_eq!(u64::from(StartFlags::HANDOFF), 1);
    assert_eq!(u64::from(StartFlags::ABSORB), 2);
    let both = StartFlags::from(3);
    assert!(both.contains(StartFlags::HANDOFF) && both.contains(StartFlags::ABSORB));
    assert!(!StartFlags::from(1).contains(StartFlags::ABSORB));
    assert!(!StartFlags::from(2).contains(StartFlags::HANDOFF));
    assert!(!StartFlags::from(0).contains(StartFlags::from(3)));
    assert!(StartFlags::from(1 << 9).contains(StartFlags::from(0)));
    assert!(ReplyFlags::from(0b111).contains(ReplyFlags::from(0b101)));
    assert!(!ReplyFlags::from(0b100).contains(ReplyFlags::from(0b101)));
}

/// **Only the supervisor's badge admits a quiesce, and it admits nothing else.** An unbadged copy
/// is what the shell, the login program and the input driver hold; a quiesce honored from one of
/// them stops the terminal until a supervisor that never asked says `Control::RESUME`, which is
/// never.
#[test]
fn only_the_supervisor_badge_admits_a_quiesce() {
    for badge in [0, 1, 2, 4, u64::MAX] {
        assert!(
            !proto::admits(Badge::from(badge), Operation::QUIESCE),
            "badge {badge} admitted the quiesce"
        );
    }
    assert!(proto::admits(Badge::SUPERVISOR, Operation::QUIESCE));
    for number in 0..=u8::MAX {
        let operation = Operation::from(number);
        if operation != Operation::QUIESCE {
            assert!(
                !proto::admits(Badge::SUPERVISOR, operation),
                "the supervisor's badge admitted operation {number}"
            );
        }
    }
}

/// The unbadged surface is exactly the client operations, an allowlist like every other badge's,
/// and the two badged client surfaces are exactly what their constants say; any other badge is
/// served nothing.
#[test]
fn each_badge_admits_exactly_its_surface() {
    for number in 0..=u8::MAX {
        let operation = Operation::from(number);
        assert_eq!(
            proto::admits(Badge::UNBADGED, operation),
            matches!(number, 1..=7 | 9),
            "the unbadged surface on operation {number}"
        );
        assert_eq!(
            proto::admits(Badge::RAW_ONLY, operation),
            matches!(number, 6 | 7),
            "the raw-only badge on operation {number}"
        );
        assert_eq!(
            proto::admits(Badge::STDIN, operation),
            number == 10,
            "the stdin badge on operation {number}"
        );
        assert!(!proto::admits(Badge::from(4), operation));
    }
}

#[test]
fn the_identity_is_interface_25_version_1_0() {
    assert_eq!(proto::INTERFACE_ID, 25);
    assert_eq!(proto::VERSION, 0x0001_0000);
}

/// `request` builds a word for exactly the counts each operation takes, at both ends of each
/// range and one past them, and `Request::decode` reads that word back.
#[test]
fn a_request_is_built_exactly_for_the_counts_its_operation_takes() {
    for (number, least, greatest) in DEFINED {
        let operation = Operation::from(number);
        for count in [least, greatest] {
            let word = proto::request(operation, count as usize).unwrap();
            assert_eq!(word, u64::from(number) << 56 | count);
            assert_eq!(proto::operation(word), operation);
            assert_eq!(proto::len(word), count as usize);
            let decoded = Request::decode(word).unwrap();
            assert_eq!(
                (decoded.operation, decoded.count),
                (operation, count as usize)
            );
        }
        let mut outside = std::vec![greatest as usize + 1];
        if least > 0 {
            outside.push(least as usize - 1);
        }
        for count in outside {
            assert_eq!(
                proto::request(operation, count),
                Err(RequestError::CountOutOfRange { operation, count })
            );
        }
    }
    for number in [0, 11, 0xff] {
        let operation = Operation::from(number);
        assert_eq!(
            proto::request(operation, 0),
            Err(RequestError::UnknownOperation { operation })
        );
    }
}

/// A first word with any reserved bit (55:32) set is refused, each bit alone and all together,
/// before its operation or count is read.
#[test]
fn a_reserved_bit_is_refused() {
    for word in [
        proto::request(Operation::WRITE, 0).unwrap(),
        proto::request(Operation::WRITE, 0xffff_ffff).unwrap(),
        0xff << 56,
    ] {
        for bit in 32..56 {
            assert_eq!(
                Request::decode(word | 1 << bit),
                Err(DecodeError::ReservedBitsSet {
                    reserved_bits: 1 << bit
                }),
                "bit {bit} is reserved"
            );
        }
        assert_eq!(
            Request::decode(word | 0x00ff_ffff_0000_0000),
            Err(DecodeError::ReservedBitsSet {
                reserved_bits: 0x00ff_ffff_0000_0000
            })
        );
    }
}

/// A word with no reserved bit set and an operation the contract does not define is refused as
/// such, and a defined operation with a count outside its range is refused with both.
#[test]
fn an_unknown_operation_and_a_count_out_of_range_are_refused() {
    assert_eq!(
        Request::decode(11 << 56),
        Err(DecodeError::UnknownOperation {
            operation: Operation::from(11)
        })
    );
    assert_eq!(
        Request::decode(0),
        Err(DecodeError::UnknownOperation {
            operation: Operation::from(0)
        })
    );
    assert_eq!(
        Request::decode(3 << 56 | 9),
        Err(DecodeError::CountOutOfRange {
            operation: Operation::BYTES,
            count: 9
        })
    );
    assert_eq!(
        Request::decode(6 << 56 | 2),
        Err(DecodeError::CountOutOfRange {
            operation: Operation::RAW_MODE,
            count: 2
        })
    );
}

/// Each refusal says what it refused, and an operation prints by name.
#[test]
fn a_refusal_displays_and_an_operation_prints_by_name() {
    assert_eq!(
        DecodeError::ReservedBitsSet {
            reserved_bits: 1 << 32
        }
        .to_string(),
        "the request word sets reserved bits 0x100000000"
    );
    assert_eq!(
        DecodeError::UnknownOperation {
            operation: Operation::from(11)
        }
        .to_string(),
        "the request word carries operation 11, which the terminal contract does not define"
    );
    assert_eq!(
        DecodeError::CountOutOfRange {
            operation: Operation::BYTES,
            count: 9
        }
        .to_string(),
        "the request word carries a count of 9, outside the range Operation::BYTES takes"
    );
    assert_eq!(
        RequestError::UnknownOperation {
            operation: Operation::from(0)
        }
        .to_string(),
        "operation 0 is not one the terminal contract defines"
    );
    assert_eq!(
        RequestError::CountOutOfRange {
            operation: Operation::PRINT,
            count: 0
        }
        .to_string(),
        "a count of 0 is outside the range Operation::PRINT takes"
    );
    let names = [
        "WRITE",
        "READ_LINE",
        "BYTES",
        "INTERRUPT_COUNT",
        "PRINT",
        "RAW_MODE",
        "READ_RAW",
        "QUIESCE",
        "SUSPEND_COUNT",
        "READ_LINE_BYTES",
    ];
    for (index, name) in names.iter().enumerate() {
        let operation = Operation::from(index as u8 + 1);
        assert_eq!(operation.name(), Some(*name));
        assert_eq!(format!("{operation:?}"), format!("Operation::{name}"));
    }
    assert_eq!(Operation::from(11).name(), None);
    assert_eq!(format!("{:?}", Operation::from(0)), "Operation(0)");
    let error: &dyn core::error::Error = &DecodeError::UnknownOperation {
        operation: Operation::from(0),
    };
    assert!(error.source().is_none());
}

/// `pack_bytes` takes at most eight bytes, little-endian, and `unpack_bytes` gives back exactly
/// the count asked for, with the rest zero, and refuses a count no word can hold.
#[test]
fn bytes_pack_and_unpack_through_one_word() {
    assert_eq!(proto::pack_bytes(b""), (0, 0));
    assert_eq!(proto::pack_bytes(b"\x01\x02"), (0x0201, 2));
    assert_eq!(
        proto::pack_bytes(b"abcdefgh"),
        (u64::from_le_bytes(*b"abcdefgh"), 8)
    );
    assert_eq!(
        proto::pack_bytes(b"abcdefghi"),
        (u64::from_le_bytes(*b"abcdefgh"), 8)
    );

    let word = u64::from_le_bytes(*b"abcdefgh");
    assert_eq!(proto::unpack_bytes(word, 0), Some([0; 8]));
    assert_eq!(proto::unpack_bytes(word, 1), Some(*b"a\0\0\0\0\0\0\0"));
    assert_eq!(proto::unpack_bytes(word, 7), Some(*b"abcdefg\0"));
    assert_eq!(proto::unpack_bytes(word, 8), Some(*b"abcdefgh"));
    assert_eq!(proto::unpack_bytes(word, 9), None);
    assert_eq!(proto::unpack_bytes(word, usize::MAX), None);
    assert_eq!(proto::MAXIMUM_REGISTER_BYTES, 8);
}
