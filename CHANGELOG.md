# Changelog

One line per change, what changed and why, so a reader of the diff has the sentence beside it. A
release's heading gets its date, in UTC, when the tag goes on; no release has one yet.

## Unreleased

- First version.
- Kani harnesses for `admits` and `decode`, each with a falsification patch.
- `#![forbid(unsafe_code)]`, so the compiler checks the crate's promise of no `unsafe`.
- `pack_bytes`, `unpack_bytes` and `MAXIMUM_REGISTER_BYTES`: the four operations that carry bytes
  in a word now share one packing, and the unpacking refuses a count past eight. A Kani harness
  proves that one reads back the other.
- The crate page says what the words need from a transport, defines the terms its documentation
  uses, states its one limit, and carries the README's example and one that reads a reply.
- A `documentation` key, and an `include` list so the package ships the source and not the CI
  files.
- The operation, badge, control, note, start-flag and reply-flag words are each a
  `#[repr(transparent)]` word type with named values, in place of bare `u64` constants. The
  compiler then catches a value of one kind passed where another belongs, and an unknown value
  survives. The
  operations take spelled-out names (`Operation::READ_LINE`, `Operation::INTERRUPT_COUNT`,
  `Operation::RAW_MODE`, `Operation::READ_RAW`), and an operation prints by name.
- `request(operation, count)` replaces `req`, and refuses an operation the contract does not
  define or a count outside the range that operation takes, rather than masking it into another
  word. `Operation::BYTES` and `Operation::PRINT` take one to eight bytes, so `request` refuses
  a count of zero.
- `Request::decode` replaces `decode`, and says why it refused a word: a reserved bit, an unknown
  operation or a count out of range. A Kani harness proves `request` takes exactly the documented
  counts.
- `VERSION` is 1.0, `1 << 16`, with the breaking part in bits 31 to 16, so every contract states
  its version the same way. Its documentation lists every number a peer compiles in.
- `is_retry` ignores reply-flag bits the contract does not define, so a later flag does not hide a
  retry.
- The documentation says a terminal sends zero in every reply bit and word the contract does not
  define, the writer's half of the rule that a client ignores them.
- The README states what the proofs cost and what a passing run prints, and its example compiles
  when copied into a program, all found by the first stranger run.

## BUGS

- The template's lag check guards the CI pin, not this file; a change that matters to a user of
  the crate belongs in a release line here.
