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

## BUGS

- The template's lag check guards the CI pin, not this file; a change that matters to a user of
  the crate belongs in a release line here.
