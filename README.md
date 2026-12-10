# terminal_contract

[![check](https://github.com/partsfoundry/terminal_contract/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/partsfoundry/terminal_contract/actions/workflows/ci.yml?query=branch%3Amain)
[![proofs](https://github.com/partsfoundry/terminal_contract/actions/workflows/proofs.yml/badge.svg?branch=main)](https://github.com/partsfoundry/terminal_contract/actions/workflows/proofs.yml?query=branch%3Amain)
[![license](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](https://github.com/partsfoundry/terminal_contract#license)
[![minimum Rust version](https://img.shields.io/badge/rust-1.88%2B-blue.svg)](https://github.com/partsfoundry/terminal_contract/blob/main/Cargo.toml)

> This crate moved to the module `moho_abi::terminal` in [nifeos/moho_abi](https://github.com/nifeos/moho_abi).
> This repository is archived, and no change lands here.

The request and reply words of a terminal that serves its clients over a message-passing call.
`no_std`, no dependencies, and `#![forbid(unsafe_code)]`. The terminal, its clients, its input driver and its
supervisor share this one definition, so none of them can drift from the others.

The crate is the wire half only. It carries the operations, the reply flags, the badges that limit
what a copy of the terminal's endpoint may ask, and the messages a supervisor uses to swap one
terminal for another. The line editor that serves the words lives elsewhere, so a kernel or a
client links the words without linking the editor.

## The protocol

- Every request is a call of two words that blocks until the terminal replies. The first word
  carries the operation in bits 63 to 56 and a length or count in bits 31 to 0. No operation
  gives bits 55 to 32 a meaning yet. `request(operation, count)` builds the word, and refuses an
  operation the contract does not define or a count outside the range that operation takes.
- A server reads the first word with `Request::decode`, which refuses a word that sets one of
  those bits, names an unknown operation, or carries a count out of range, and says which. The
  terminal answers a refused request with `BAD_REQUEST`, so a confused client fails fast instead
  of hanging.
- The operation, the badge, the control message, the note and the two flag sets are each a word
  type with named values (`Operation::WRITE`, `Badge::SUPERVISOR`, `Control::RESUME`), so a value
  the contract does not define still survives a round trip.
- Bulk data never rides in the words. A client shares an output page and an input page with the
  terminal, and `Operation::WRITE` and `Operation::READ_LINE` name lengths in them.
  `Operation::BYTES` and `Operation::PRINT` carry one to eight bytes in the second word instead,
  packed little-endian, and `Operation::READ_RAW` and `Operation::READ_LINE_BYTES` answer up to
  eight that way. `pack_bytes` packs them, and `unpack_bytes` reads them back and refuses a count
  past `MAXIMUM_REGISTER_BYTES`, which is 8. The transport fixes the page size, and the crate
  states no other limit.
- In a reply, the terminal sends zero in every bit and word the contract does not define, and a
  client ignores them. Giving one a meaning still raises the breaking part of `VERSION`.
- A badge on a copy of the endpoint is an allowlist, and `admits(badge, operation)` is the whole
  table. An unbadged copy serves the client operations. `Badge::RAW_ONLY` serves raw mode alone,
  and `Badge::STDIN` serves the line the owner types and nothing else. `Badge::SUPERVISOR` serves
  `Operation::QUIESCE` alone, and no other copy serves it.
- A quiesce stops the terminal so a replacement can take over. A parked read gets
  `ReplyFlags::RETRY`, which `is_retry` reads in both reply shapes. The terminal then waits on its
  control endpoint for `Control::RESUME`, `Control::QUIT` or `Control::HANDOFF`.
- The identity is `INTERFACE_ID` 25 and `VERSION` 1.0, `1 << 16`, with no magic. The breaking part
  sits in bits 31 to 16, and every change a peer can see raises it, a new operation or flag
  included.

## EXAMPLES

```rust
use terminal_contract::{admits, request, Badge, Operation, Request, BAD_REQUEST};

fn main() -> Result<(), Box<dyn core::error::Error>> {
    // A client asks the terminal to print five bytes from its output page.
    let word = request(Operation::WRITE, 5)?;

    // The server takes the word apart, refusing any reserved bit, and checks the badge.
    let asked = Request::decode(word)?;
    assert_eq!((asked.operation, asked.count), (Operation::WRITE, 5));
    assert!(Request::decode(word | 1 << 40).is_err()); // answered with BAD_REQUEST
    assert!(admits(Badge::UNBADGED, Operation::WRITE));

    // Only the supervisor's copy may quiesce the terminal.
    assert!(!admits(Badge::UNBADGED, Operation::QUIESCE));
    assert!(admits(Badge::SUPERVISOR, Operation::QUIESCE));
    assert_eq!(BAD_REQUEST, u64::MAX);
    Ok(())
}
```

## What is proven

Five Kani harnesses in `src/verification.rs` hold for every input, not a sample:

- `Request::decode` answers every first word without panicking, and a word it accepts is the
  word `request` builds from the operation and count it answers. `admits` answers every badge and
  operation.
- `Request::decode` refuses a word for a reserved bit exactly when one of bits 55 to 32 is set.
- `request` builds a word for exactly the operations and counts the documentation states.
- `admits` is the table its documentation states, for every badge and every operation.
- `unpack_bytes` reads back what `pack_bytes` packed, for every run of up to nine bytes. For
  every word it answers the first `count` bytes followed by zeros, and it refuses every count past
  eight.

Each harness has a patch in `falsifications/` that breaks the code it checks and turns that harness
red. The unit tests also pin the wire values of every word type and the identity, and the
doctests run the examples above.

## Building and testing

```sh
cargo test
rustup target add x86_64-unknown-none aarch64-unknown-none-softfloat riscv64imac-unknown-none-elf
cargo build --lib --target x86_64-unknown-none   # also aarch64-unknown-none-softfloat, riscv64imac-unknown-none-elf
```

Run `rustup target add` once, before the first bare-metal build. The tests need no terminal: they
check the words alone. A test that drives a real terminal over these words lives with the program
that serves them.

### Running the proofs

Install Kani 0.68.0, the version CI uses, with `cargo install --locked kani-verifier --version
0.68.0`, then `cargo kani setup`, which downloads a model checker and so needs network access.
After that, `cargo kani` runs the five harnesses in about half a minute, the build included, at
about 600 megabytes of peak memory.

A passing run prints lines that look like failures:

- checks marked `UNREACHABLE`, which no input reaches;
- a passing check whose description is `internal error: entered unreachable code`;
- a warning that `register_tool` is an unstable feature;
- a warning that lists unsupported constructs (`caller_location`, a foreign function) and says
  verification fails if one is reachable, and none is;
- many `aborting path on assume(false)` lines from the solver.

Only the final line, `Complete - 5 successfully verified harnesses, 0 failures, 5 total.`, matters.

To run one harness, use
`cargo kani --harness verification::admits_follows_the_documented_badge_table --exact`.

To replay one falsification patch:

```sh
git apply falsifications/verification.admits_follows_the_documented_badge_table.patch
cargo kani --harness verification::admits_follows_the_documented_badge_table --exact
# prints VERIFICATION:- FAILED and exits 1
git checkout -- src
```

## BUGS

- `Operation::INTERRUPT_COUNT` and `Operation::SUSPEND_COUNT` are polls. A client that wants to learn of a
  `^C` while it waits on something else has to poll them.

## Minimum Rust version

Rust 1.88. To check it:

```sh
rustup toolchain install 1.88 --profile minimal --target x86_64-unknown-none
cargo +1.88 test
cargo +1.88 build --lib --target x86_64-unknown-none
```

## License

Licensed under either of MIT (LICENSE-MIT) or Apache-2.0 (LICENSE-APACHE), at your option.
