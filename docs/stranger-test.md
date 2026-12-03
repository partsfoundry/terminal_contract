# The stranger cadence

The release's whole claim is that a stranger, given this repository and nothing else, can build
the crate and run its proofs from the README alone. A real agent runs that check on a
cadence, and the weekly `stranger cadence` job fails when the
last run is past 28 days.

What a run is:

1. Clone the repository fresh.
2. Follow the README and nothing else: build, test, and run the proofs.
   The README must name the build and test commands (with any feature a test target needs), the
   bare-metal build with `rustup target add`, the Kani install before the first `cargo kani`, how
   long the proofs take and how to run one harness, what a passing run prints that looks alarming,
   how to run and revert one falsification patch, and how to check the minimum Rust version.
   Each one it lacks is a finding.
3. Note every place the README lied, omitted, or assumed. Those are findings against the README,
   not against the stranger.
4. Record the date on the line below.

Last run: 2026-12-03

Result of that run, against `e48664d`: the stranger built the crate, passed 11 unit tests and 11
documentation tests, built it for the three bare-metal targets, proved all five Kani harnesses in
23 to 26 seconds at about 600 megabytes of peak memory, turned each harness red with its
falsification patch and reverted it, checked the minimum Rust version, and ran a program of its own
against the public interface, without reading a source file. Every promise it tested held. The
bare-metal targets, Rust 1.88 and Kani were already installed, so the run did not show whether the
install steps work.

It found five gaps in the README, which the change that recorded the run fixed: the stated proof
time was too short, the peak memory was missing, three alarming kinds of output were not named, the
README called a line of a falsified run its last, and the example did not compile when copied. It
also noted that the README does not say Kani writes into `target/`, which needed no change.

One finding stays open: `Badge`, `Control`, `Note`, `StartFlags` and `ReplyFlags` print a bare
number in `Debug` output, where `Operation` prints its name.
