//! The inter-process communication (IPC) framing of a terminal served over a message-passing
//! call: the operations, flags, badges and the one register limit ([`MAXIMUM_REGISTER_BYTES`])
//! shared by the terminal, its clients, its input driver and its supervisor. This is a
//! **userspace protocol**, not a kernel's application binary interface (ABI): a kernel routes
//! these words without reading them.
//!
//! A wire-only leaf: it depends on nothing, so a kernel and every client link the words without
//! linking the line editor that serves them.
//!
//! Every request is a call that sends two words and blocks until the terminal replies. The first
//! word packs an [`Operation`] and a length or count ([`request`]); a server takes it apart with
//! [`Request::decode`]. Bulk data never rides in the words: a client shares an output page (it
//! writes, the terminal reads) and an input page (the terminal writes, it reads) with the terminal.
//!
//! In a reply, the terminal sends zero in every bit and word the contract does not define: `r1` in
//! a reply whose documentation names only `r0`, the bytes of `r1` past the count in a reply that
//! packs bytes, and every [`ReplyFlags`] bit without a name. A client ignores them. Giving one a
//! meaning still raises the breaking part of [`VERSION`].
//!
//! # What the contract needs from a transport
//!
//! The words assume a kernel that passes small messages between processes and nothing else:
//!
//! - **A call**: a client sends two words and blocks until the server answers two. The
//!   documentation calls the request's words the first and second word, and the reply's words
//!   `r0` and `r1`. `CALL` is that operation.
//! - **A one-way send** (`SEND`): two or three words with no reply, which the supervisor's control
//!   messages and the terminal's notes use. A rendezvous is a send that waits until the receiver
//!   takes the message, so the receiver's pace is the flow control. `SEND_CAPABILITY` is a send
//!   that also hands over one capability, such as a run of memory.
//! - **A reply capability**: the one-shot right to answer a call. The server holds it while a read
//!   is parked, and it cannot leave the process that holds it.
//! - **A badge per copy of an endpoint**: a number the kernel stamps on every message sent through
//!   that copy, which the holder cannot change. [`admits`] is the table of what each [`Badge`] may
//!   ask.
//! - **Slots**: the positions in a program's table of capabilities, where the supervisor puts the
//!   terminal's endpoints before it starts.
//! - **Two shared pages** per client, the output page and the input page above.

#![no_std]
#![forbid(unsafe_code)]

//! # Limits
//!
//! The crate fixes no page size and no longest line. The transport fixes the page size, and a
//! terminal bounds every length it reads or writes by the page it shares. The words carry two
//! limits: [`MAXIMUM_REGISTER_BYTES`], the bytes one word packs ([`pack_bytes`]), and each
//! operation's range of counts, which its constant states and [`Request::decode`] enforces.
//!
//! # Examples
//!
//! A client builds a request, and a terminal takes it apart and checks the badge.
//!
//! ```
//! use terminal_contract::{BAD_REQUEST, Badge, Operation, Request, admits, request};
//!
//! // A client asks the terminal to print five bytes from its output page.
//! let word = request(Operation::WRITE, 5)?;
//!
//! // The server takes the word apart, refusing any reserved bit, and checks the badge.
//! let asked = Request::decode(word)?;
//! assert_eq!((asked.operation, asked.count), (Operation::WRITE, 5));
//! assert!(Request::decode(word | 1 << 40).is_err()); // answered with BAD_REQUEST
//! assert!(admits(Badge::UNBADGED, Operation::WRITE));
//!
//! // Only the supervisor's copy may quiesce the terminal.
//! assert!(!admits(Badge::UNBADGED, Operation::QUIESCE));
//! assert!(admits(Badge::SUPERVISOR, Operation::QUIESCE));
//! assert_eq!(BAD_REQUEST, u64::MAX);
//! # Ok::<(), Box<dyn core::error::Error>>(())
//! ```

use core::fmt;

/// The shift of the [`Operation`] in a request's first word, whose bits 63:56 hold it. The low 32
/// bits carry a length or count; bits 55:32 are reserved and must be zero, and a terminal refuses
/// a request that sets one ([`Request::decode`]).
pub const OPERATION_SHIFT: u32 = 56;

/// The bits of a request's first word that carry its length or count.
const COUNT_BITS: u64 = 0xffff_ffff;

/// **A request's operation**, in bits 63:56 of its first word.
///
/// A struct over the wire byte rather than an enum, so a number this contract does not define is
/// still an `Operation`, which [`Request::decode`] refuses and a log can print. Each operation
/// states the counts it takes; [`request`] and [`Request::decode`] refuse any other count.
///
/// ```
/// use terminal_contract::Operation;
///
/// assert_eq!(u8::from(Operation::READ_LINE), 2);
/// assert_eq!(Operation::from(2), Operation::READ_LINE);
/// assert_eq!(format!("{:?}", Operation::READ_LINE), "Operation::READ_LINE");
/// assert_eq!(format!("{:?}", Operation::from(42)), "Operation(42)");
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(transparent)]
pub struct Operation(u8);

impl Operation {
    /// Application → terminal: print `count` bytes from the client's output page, any count the
    /// field holds (0 to `u32::MAX`). Reply when the bytes are on the wire: r0 = bytes consumed.
    pub const WRITE: Operation = Operation(1);
    /// Application → terminal: read one line. The count is a prompt length (0 for none, up to
    /// `u32::MAX`); the prompt bytes are in the client's output page. The reply comes when a line
    /// is ready: r0 = line length (the bytes are in the client's input page), r1 =
    /// [`ReplyFlags::EOF`], [`ReplyFlags::INTERRUPTED`], [`ReplyFlags::RETRY`] or 0.
    #[doc(alias = "readline")]
    pub const READ_LINE: Operation = Operation(2);
    /// Input driver → terminal: `count` (1 to 8) raw wire bytes, packed little-endian in the
    /// second word. Replied immediately (r0 = 0); the rendezvous is the flow control.
    pub const BYTES: Operation = Operation(3);
    /// Application → terminal, count 0: how many `^C` has the terminal seen since boot? Replied
    /// immediately (r0 = the running count). A shell polls it while a foreground job runs and no
    /// read is parked to fail, and escalates its interrupt as the count advances.
    ///
    /// It is a poll, not a delivered signal, so a shell with no non-blocking receive can watch two
    /// things (the job and `^C`) at once by polling and yielding.
    #[doc(alias = "intrcount")]
    pub const INTERRUPT_COUNT: Operation = Operation(4);
    /// Adapter → terminal: print `count` (1 to 8) bytes carried **in registers**, packed
    /// little-endian in the second word. Replied when the bytes are on the wire: r0 = bytes
    /// consumed, exactly as [`Operation::WRITE`] answers.
    ///
    /// It gives the terminal a second writer without a second page: [`Operation::WRITE`] reads the
    /// one client output page, which belongs to the program that owns the terminal. Eight bytes is
    /// the request shape, not a choice: a served request arrives with two data words, the first of
    /// them the request word, so a sixteen-byte message from another writer is two of these.
    pub const PRINT: Operation = Operation(5);
    /// Application → terminal: switch the terminal between line-discipline and raw mode. The count
    /// is 1 to enter raw mode and 0 to leave it. Replied immediately, r0 = 0.
    ///
    /// While raw mode is on, [`Operation::BYTES`] bypasses the line editor entirely, and each
    /// burst the driver delivers reaches the application through [`Operation::READ_RAW`]. A
    /// terminal refuses [`Operation::READ_LINE`] in raw mode and [`Operation::READ_RAW`] outside
    /// it, with [`BAD_REQUEST`]. Switching either way abandons the line in progress in the mode
    /// being left, as `^C` does; history and the kill buffer stay. A full-screen editor is the
    /// client this mode is for.
    #[doc(alias = "rawmode")]
    pub const RAW_MODE: Operation = Operation(6);
    /// Application → terminal, count 0: read raw bytes, no line discipline. Valid only while raw
    /// mode ([`Operation::RAW_MODE`]) is on; a terminal refuses it with [`BAD_REQUEST`] otherwise.
    ///
    /// The reply comes when at least one byte is available, never held back to fill more (raw mode
    /// delivers a keystroke at a time and never batches). It is r0 = byte count (1 to 8) and r1 =
    /// the bytes packed little-endian, the register-only shape of [`Operation::BYTES`] and
    /// [`Operation::PRINT`], so it needs no page either. **At most one read may be outstanding**,
    /// exactly like [`Operation::READ_LINE`]; a terminal refuses a second one while one is parked.
    #[doc(alias = "readraw")]
    pub const READ_RAW: Operation = Operation(7);
    /// Supervisor → terminal, count 0: **stop serving so a replacement can take over**. The served
    /// endpoint's first-in, first-out queue does the draining.
    ///
    /// Parked [`Operation::READ_LINE`] and [`Operation::READ_RAW`] reads get [`ReplyFlags::RETRY`]
    /// (a reply capability cannot leave the process), the reply is r0 = [`QUIESCED`], and the
    /// terminal waits for [`Control::RESUME`] or [`Control::QUIT`] on its control endpoint. A
    /// terminal with none refuses it with [`BAD_REQUEST`], and so does every terminal on a copy
    /// not badged [`Badge::SUPERVISOR`].
    pub const QUIESCE: Operation = Operation(8);
    /// Application → terminal, count 0: how many `^Z` has the terminal seen since boot? Replied
    /// immediately (r0 = the running count). [`Operation::INTERRUPT_COUNT`]'s twin for job
    /// control: a shell polls it while it watches a foreground job, and suspends the job when the
    /// count advances. Only the line discipline counts, so a `^Z` in raw mode is a byte to the
    /// reader.
    pub const SUSPEND_COUNT: Operation = Operation(9);
    /// Application → terminal, count 0, on a [`Badge::STDIN`] copy only: **up to eight bytes of
    /// the line being typed**.
    ///
    /// The terminal's own line discipline echoes and edits the line; once it is complete, the reply
    /// is r0 = count (1 to 8) and r1 = the bytes, packed little-endian as [`Operation::READ_RAW`]
    /// packs them. Later calls drain the rest of the line, its `\n` included, before the next line
    /// begins. r0 = 0, with r1 = 0, is end of input: `^D`, a `^C`, a quiesce, or raw mode, none of
    /// which a reader can wait through. A terminal refuses it in raw mode, and while another such
    /// read is parked. No page takes part.
    pub const READ_LINE_BYTES: Operation = Operation(10);

    /// The operation's name as its constant spells it, or `None` for a number this contract does
    /// not define.
    ///
    /// ```
    /// use terminal_contract::Operation;
    ///
    /// assert_eq!(Operation::QUIESCE.name(), Some("QUIESCE"));
    /// assert_eq!(Operation::from(0).name(), None);
    /// ```
    #[must_use]
    pub const fn name(self) -> Option<&'static str> {
        Some(match self {
            Operation::WRITE => "WRITE",
            Operation::READ_LINE => "READ_LINE",
            Operation::BYTES => "BYTES",
            Operation::INTERRUPT_COUNT => "INTERRUPT_COUNT",
            Operation::PRINT => "PRINT",
            Operation::RAW_MODE => "RAW_MODE",
            Operation::READ_RAW => "READ_RAW",
            Operation::QUIESCE => "QUIESCE",
            Operation::SUSPEND_COUNT => "SUSPEND_COUNT",
            Operation::READ_LINE_BYTES => "READ_LINE_BYTES",
            _ => return None,
        })
    }

    /// The least and the greatest count the operation takes, or `None` for an operation this
    /// contract does not define.
    const fn counts(self) -> Option<(u64, u64)> {
        Some(match self {
            Operation::WRITE | Operation::READ_LINE => (0, COUNT_BITS),
            Operation::BYTES | Operation::PRINT => (1, MAXIMUM_REGISTER_BYTES as u64),
            Operation::RAW_MODE => (0, 1),
            Operation::INTERRUPT_COUNT
            | Operation::READ_RAW
            | Operation::QUIESCE
            | Operation::SUSPEND_COUNT
            | Operation::READ_LINE_BYTES => (0, 0),
            _ => return None,
        })
    }
}

impl fmt::Debug for Operation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name() {
            Some(name) => write!(formatter, "Operation::{name}"),
            None => write!(formatter, "Operation({})", self.0),
        }
    }
}

impl From<u8> for Operation {
    fn from(number: u8) -> Operation {
        Operation(number)
    }
}

impl From<Operation> for u8 {
    fn from(operation: Operation) -> u8 {
        operation.0
    }
}

impl From<Operation> for u64 {
    fn from(operation: Operation) -> u64 {
        operation.0 as u64
    }
}

/// **The badge on a copy of the terminal's endpoint**, which the kernel stamps on every message
/// sent through that copy. [`admits`] states what each badge may ask.
///
/// A struct over the wire word, so a badge this contract does not define is still a `Badge`,
/// which [`admits`] serves nothing.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
#[repr(transparent)]
pub struct Badge(u64);

impl Badge {
    /// No badge: the copy the input driver, the shell and the login program hold.
    pub const UNBADGED: Badge = Badge(0);

    /// The badge on a copy of the terminal endpoint that reads keystrokes and nothing else.
    ///
    /// The terminal serves a badge by its value: on this one only [`Operation::RAW_MODE`] and
    /// [`Operation::READ_RAW`], refusing the rest with [`BAD_REQUEST`], and on an unknown one
    /// nothing. The program that starts sessions mints it for a session that draws its own screen
    /// and has no keyboard of its own. A kernel that refuses to re-badge a badged copy keeps its
    /// holder from widening it back.
    pub const RAW_ONLY: Badge = Badge(1);

    /// **The badge on a copy of the terminal endpoint that is a program's standard input.**
    ///
    /// The terminal serves [`Operation::READ_LINE_BYTES`] on it and refuses everything else with
    /// [`BAD_REQUEST`]. So its holder reads the lines the owner types and can neither type one,
    /// print, nor switch modes. The program that starts processes mints it only for a program its
    /// catalog marks as reading the console.
    pub const STDIN: Badge = Badge(2);

    /// **The badge on the copy of a terminal's endpoint its supervisor quiesces it through.** A
    /// terminal serves [`Operation::QUIESCE`] on this badge and nothing else, and refuses
    /// [`Operation::QUIESCE`] on every other.
    ///
    /// The quiesce still rides the served endpoint, so its queue does the draining; the badge only
    /// says who sent it, and a separate control endpoint would lose that ordering. Minting a badged
    /// copy takes the right to grant the unbadged endpoint, which only the programs that build and
    /// supervise terminals hold. No program a person runs holds it: the shell, the input driver and
    /// every session hold the right to write alone. A kernel never re-badges a badged copy, so a
    /// [`Badge::RAW_ONLY`] or [`Badge::STDIN`] holder cannot reach this one either. The supervisor
    /// mints it for each quiesce and hands it to the program that makes the call.
    pub const SUPERVISOR: Badge = Badge(3);
}

impl From<u64> for Badge {
    fn from(word: u64) -> Badge {
        Badge(word)
    }
}

impl From<Badge> for u64 {
    fn from(badge: Badge) -> u64 {
        badge.0
    }
}

/// **Whether a terminal serves `operation` on a capability badged `badge`.** Every badge is an
/// allowlist, so a terminal refuses an operation added to the contract later on it until somebody
/// decides its holder may send it:
///
/// - [`Badge::UNBADGED`], the copy the input driver, the shell and the login program hold:
///   [`Operation::WRITE`], [`Operation::READ_LINE`], [`Operation::BYTES`],
///   [`Operation::INTERRUPT_COUNT`], [`Operation::SUSPEND_COUNT`], [`Operation::PRINT`],
///   [`Operation::RAW_MODE`] and [`Operation::READ_RAW`]. Not [`Operation::READ_LINE_BYTES`], so
///   nobody reads the shell's lines eight bytes at a time from under it, and not
///   [`Operation::QUIESCE`], so none of them can stop the terminal;
/// - [`Badge::RAW_ONLY`]: [`Operation::RAW_MODE`] and [`Operation::READ_RAW`], so nothing its
///   holder sends reaches the queue the shell reads its next command from;
/// - [`Badge::STDIN`]: [`Operation::READ_LINE_BYTES`] alone;
/// - [`Badge::SUPERVISOR`]: [`Operation::QUIESCE`] alone;
/// - any other badge: nothing.
///
/// `true` says only that the badge admits it; the terminal may still refuse it in its state (a
/// second parked read, a quiesce with no control endpoint).
///
/// ```
/// use terminal_contract::{Badge, Operation, admits};
///
/// // A raw-mode program's copy reads keys and cannot write to the shell's screen.
/// assert!(admits(Badge::RAW_ONLY, Operation::READ_RAW));
/// assert!(!admits(Badge::RAW_ONLY, Operation::WRITE));
/// ```
#[must_use]
pub const fn admits(badge: Badge, operation: Operation) -> bool {
    match badge {
        Badge::UNBADGED => matches!(
            operation,
            Operation::WRITE
                | Operation::READ_LINE
                | Operation::BYTES
                | Operation::INTERRUPT_COUNT
                | Operation::SUSPEND_COUNT
                | Operation::PRINT
                | Operation::RAW_MODE
                | Operation::READ_RAW
        ),
        Badge::RAW_ONLY => matches!(operation, Operation::RAW_MODE | Operation::READ_RAW),
        Badge::STDIN => matches!(operation, Operation::READ_LINE_BYTES),
        Badge::SUPERVISOR => matches!(operation, Operation::QUIESCE),
        _ => false,
    }
}

/// The reply word to [`Operation::QUIESCE`]: the four ASCII bytes `QUIT`, read as a big-endian
/// number.
pub const QUIESCED: u64 = 0x5155_4954;

/// **A supervisor's message to a quiesced terminal**, the first word of a send on the terminal's
/// control endpoint. A struct over the wire word, so a terminal can name a message it does not
/// know.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
#[repr(transparent)]
pub struct Control(u64);

impl Control {
    /// Go back to serving. The swap did not commit, and this instance never lost its state.
    pub const RESUME: Control = Control(1);
    /// Exit. The replacement has taken over.
    pub const QUIT: Control = Control(2);
    /// **Write your state into the run this message carries**, for a terminal whose handoff memory
    /// comes from a reserve the supervisor holds and so has no address when the program is built.
    ///
    /// A `SEND_CAPABILITY` of the run; a plain `SEND` means "into the run you already map", which
    /// is a replacement that absorbed from it earlier in the same swap. The terminal answers
    /// [`Note::WRITTEN`] or [`Note::NOT_WRITTEN`]. A replacement started with
    /// [`StartFlags::ABSORB`] takes the same message, before it serves, and reads the run instead.
    pub const HANDOFF: Control = Control(3);
}

impl From<u64> for Control {
    fn from(word: u64) -> Control {
        Control(word)
    }
}

impl From<Control> for u64 {
    fn from(control: Control) -> u64 {
        control.0
    }
}

/// **A terminal's third start argument**, a set of bits its supervisor passes.
///
/// [`StartFlags::HANDOFF`]: a handoff page is mapped at the address the terminal and its
/// supervisor agree on, so a quiesce writes the blob there. [`StartFlags::ABSORB`]: this instance
/// replaces another, so it reads that blob before serving. It then tells its supervisor
/// [`Note::ABSORBED`] or [`Note::NOT_ABSORBED`] on the slot after its control endpoint. A reader
/// ignores a bit this contract does not define.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
#[repr(transparent)]
pub struct StartFlags(u64);

impl StartFlags {
    /// A handoff page is mapped. See [`StartFlags`].
    pub const HANDOFF: StartFlags = StartFlags(1);
    /// This instance replaces another. See [`StartFlags`].
    pub const ABSORB: StartFlags = StartFlags(1 << 1);

    /// Whether every bit of `flags` is set in `self`.
    ///
    /// ```
    /// use terminal_contract::StartFlags;
    ///
    /// let start = StartFlags::from(0b11);
    /// assert!(start.contains(StartFlags::ABSORB));
    /// assert!(!StartFlags::HANDOFF.contains(StartFlags::ABSORB));
    /// ```
    #[must_use]
    pub const fn contains(self, flags: StartFlags) -> bool {
        self.0 & flags.0 == flags.0
    }
}

impl From<u64> for StartFlags {
    fn from(word: u64) -> StartFlags {
        StartFlags(word)
    }
}

impl From<StartFlags> for u64 {
    fn from(flags: StartFlags) -> u64 {
        flags.0
    }
}

/// **A terminal's note to its supervisor**, the first word of a send on the slot after its control
/// endpoint. A struct over the wire word, so a supervisor can name a note it does not know.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
#[repr(transparent)]
pub struct Note(u64);

impl Note {
    /// The blob was absorbed; this instance is serving.
    pub const ABSORBED: Note = Note(1);
    /// The blob was refused; this instance is leaving without serving. The second word is the
    /// refusal: 0 no blob, 1 malformed, otherwise the layout found.
    pub const NOT_ABSORBED: Note = Note(2);
    /// After [`Control::HANDOFF`]: the blob is written. The second word is its length in bytes.
    pub const WRITTEN: Note = Note(3);
    /// After [`Control::HANDOFF`]: the terminal wrote nothing, because no run came and none is
    /// mapped, or the run would not map. The instance is still quiesced, and waits for
    /// [`Control::RESUME`] or [`Control::QUIT`].
    pub const NOT_WRITTEN: Note = Note(4);
}

impl From<u64> for Note {
    fn from(word: u64) -> Note {
        Note(word)
    }
}

impl From<Note> for u64 {
    fn from(note: Note) -> u64 {
        note.0
    }
}

/// **A request's first word for `operation` and `count`**, or why no first word carries them.
///
/// It refuses an operation this contract does not define and a count outside the operation's
/// range, the requests [`Request::decode`] refuses, so a word it builds always decodes. It never
/// sets a reserved bit.
///
/// # Errors
///
/// [`RequestError::UnknownOperation`] for an operation the contract does not define, and
/// [`RequestError::CountOutOfRange`] for a count the operation does not take.
///
/// ```
/// use terminal_contract::{Operation, RequestError, len, operation, request};
///
/// let word = request(Operation::READ_LINE, 42)?;
/// assert_eq!((operation(word), len(word)), (Operation::READ_LINE, 42));
/// assert!(matches!(
///     request(Operation::PRINT, 9),
///     Err(RequestError::CountOutOfRange { .. })
/// ));
/// # Ok::<(), RequestError>(())
/// ```
pub const fn request(operation: Operation, count: usize) -> Result<u64, RequestError> {
    let Some((least, greatest)) = operation.counts() else {
        return Err(RequestError::UnknownOperation { operation });
    };
    if (count as u64) < least || count as u64 > greatest {
        return Err(RequestError::CountOutOfRange { operation, count });
    }
    Ok(((operation.0 as u64) << OPERATION_SHIFT) | count as u64)
}

/// The operation of a request word, read from bits 63:56 whatever the rest holds.
#[must_use]
pub const fn operation(word: u64) -> Operation {
    Operation((word >> OPERATION_SHIFT) as u8)
}

/// The length or count of a request word, read from bits 31:0 whatever the rest holds.
#[must_use]
pub const fn len(word: u64) -> usize {
    (word & COUNT_BITS) as usize
}

/// Bits 55:32 of a request's first word, which no operation gives a meaning.
const RESERVED_REQUEST_BITS: u64 = ((1 << OPERATION_SHIFT) - 1) & !COUNT_BITS;

/// **A request's first word as a server reads it**: its operation and its length or count.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub struct Request {
    /// The operation, one this contract defines.
    pub operation: Operation,
    /// The length or count, inside the operation's range.
    pub count: usize,
}

impl Request {
    /// **Reads a request's first word**, refusing one that sets a reserved bit (55:32), names an
    /// operation this contract does not define, or carries a count outside the operation's range.
    ///
    /// It checks in that order. A terminal answers a refusal with [`BAD_REQUEST`], so a client
    /// learns of a bit nobody defined at once, and a later version can give the bit a meaning
    /// without a client already relying on it. A word [`request`] builds always decodes. Every
    /// terminal server decodes through this.
    ///
    /// # Errors
    ///
    /// [`DecodeError::ReservedBitsSet`], [`DecodeError::UnknownOperation`] or
    /// [`DecodeError::CountOutOfRange`], as above.
    ///
    /// ```
    /// use terminal_contract::{DecodeError, Operation, Request, request};
    ///
    /// let word = request(Operation::WRITE, 5)?;
    /// assert_eq!(Request::decode(word)?.count, 5);
    /// assert!(matches!(
    ///     Request::decode(word | 1 << 32),
    ///     Err(DecodeError::ReservedBitsSet { .. })
    /// ));
    /// # Ok::<(), Box<dyn core::error::Error>>(())
    /// ```
    pub const fn decode(word: u64) -> Result<Request, DecodeError> {
        let reserved_bits = word & RESERVED_REQUEST_BITS;
        if reserved_bits != 0 {
            return Err(DecodeError::ReservedBitsSet { reserved_bits });
        }
        let operation = operation(word);
        let count = len(word);
        match request(operation, count) {
            Ok(_) => Ok(Request { operation, count }),
            Err(RequestError::UnknownOperation { .. }) => {
                Err(DecodeError::UnknownOperation { operation })
            }
            Err(RequestError::CountOutOfRange { .. }) => {
                Err(DecodeError::CountOutOfRange { operation, count })
            }
        }
    }
}

/// Why [`request`] builds no first word.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum RequestError {
    /// The operation is not one this contract defines.
    #[non_exhaustive]
    UnknownOperation {
        /// The operation asked for.
        operation: Operation,
    },
    /// The count is outside the range the operation takes.
    #[non_exhaustive]
    CountOutOfRange {
        /// The operation asked for.
        operation: Operation,
        /// The count asked for.
        count: usize,
    },
}

impl fmt::Display for RequestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RequestError::UnknownOperation { operation } => write!(
                formatter,
                "operation {} is not one the terminal contract defines",
                operation.0
            ),
            RequestError::CountOutOfRange { operation, count } => write!(
                formatter,
                "a count of {count} is outside the range {operation:?} takes"
            ),
        }
    }
}

impl core::error::Error for RequestError {}

/// Why [`Request::decode`] refuses a first word. A terminal answers each with [`BAD_REQUEST`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum DecodeError {
    /// The word sets bits of 55:32, which no operation gives a meaning.
    #[non_exhaustive]
    ReservedBitsSet {
        /// The reserved bits the word sets.
        reserved_bits: u64,
    },
    /// The word carries an operation this contract does not define.
    #[non_exhaustive]
    UnknownOperation {
        /// The operation the word carries.
        operation: Operation,
    },
    /// The word carries a count outside the range its operation takes.
    #[non_exhaustive]
    CountOutOfRange {
        /// The operation the word carries.
        operation: Operation,
        /// The count the word carries.
        count: usize,
    },
}

impl fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::ReservedBitsSet { reserved_bits } => write!(
                formatter,
                "the request word sets reserved bits {reserved_bits:#x}"
            ),
            DecodeError::UnknownOperation { operation } => write!(
                formatter,
                "the request word carries operation {}, which the terminal contract does not define",
                operation.0
            ),
            DecodeError::CountOutOfRange { operation, count } => write!(
                formatter,
                "the request word carries a count of {count}, outside the range {operation:?} takes"
            ),
        }
    }
}

impl core::error::Error for DecodeError {}

/// **The flags of a read's reply**, in r1 of an [`Operation::READ_LINE`] reply and of a retried
/// [`Operation::READ_RAW`] reply. A terminal sends zero in every bit this contract does not define,
/// and a reader ignores those bits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
#[repr(transparent)]
pub struct ReplyFlags(u64);

impl ReplyFlags {
    /// End of input (`^D` on an empty line). The line length is 0.
    pub const EOF: ReplyFlags = ReplyFlags(1);
    /// The read was interrupted (`^C`). The line length is 0. This is the contract's hook for
    /// interrupt routing.
    pub const INTERRUPTED: ReplyFlags = ReplyFlags(1 << 1);
    /// **Ask again.** The terminal is about to be replaced and could not hold this read across the
    /// swap; nothing typed is lost. Send the same request again, unchanged, and the terminal that
    /// answers it resumes the line where it was.
    ///
    /// An [`Operation::READ_LINE`] reply carries it in r1 with r0 = 0. An [`Operation::READ_RAW`]
    /// reply cannot, because r1 is the data there, so it is r0 = 0 (never a byte count, which is 1
    /// to 8) with this flag in r1. [`is_retry`] reads both.
    pub const RETRY: ReplyFlags = ReplyFlags(1 << 2);

    /// Whether every bit of `flags` is set in `self`.
    ///
    /// ```
    /// use terminal_contract::ReplyFlags;
    ///
    /// assert!(ReplyFlags::from(0b101).contains(ReplyFlags::EOF));
    /// assert!(!ReplyFlags::EOF.contains(ReplyFlags::INTERRUPTED));
    /// ```
    #[must_use]
    pub const fn contains(self, flags: ReplyFlags) -> bool {
        self.0 & flags.0 == flags.0
    }
}

impl From<u64> for ReplyFlags {
    fn from(word: u64) -> ReplyFlags {
        ReplyFlags(word)
    }
}

impl From<ReplyFlags> for u64 {
    fn from(flags: ReplyFlags) -> u64 {
        flags.0
    }
}

/// **Whether a read reply means "ask again"**: r0 is 0 and r1 sets [`ReplyFlags::RETRY`],
/// whatever bits this contract does not define. One test for both read shapes, so a reader cannot
/// check the flag in the wrong register.
///
/// A client reads a raw reply: a retry asks again, a refusal gives up, and anything else is data.
///
/// ```
/// use terminal_contract::{BAD_REQUEST, ReplyFlags, is_retry, unpack_bytes};
///
/// fn read_raw(reply: (u64, u64)) -> Option<[u8; 8]> {
///     let (r0, r1) = reply;
///     if is_retry(r0, r1) || r0 == BAD_REQUEST {
///         return None; // send the read again, or give up
///     }
///     unpack_bytes(r1, r0 as usize)
/// }
///
/// assert_eq!(read_raw((0, u64::from(ReplyFlags::RETRY))), None);
/// assert_eq!(read_raw((BAD_REQUEST, 0)), None);
/// let hi = u64::from_le_bytes(*b"hi\0\0\0\0\0\0");
/// assert_eq!(read_raw((2, hi)), Some(*b"hi\0\0\0\0\0\0"));
/// ```
#[must_use]
pub const fn is_retry(r0: u64, r1: u64) -> bool {
    r0 == 0 && ReplyFlags(r1).contains(ReplyFlags::RETRY)
}

/// **The most bytes one word carries: 8.** [`Operation::BYTES`], [`Operation::PRINT`],
/// [`Operation::READ_RAW`] and [`Operation::READ_LINE_BYTES`] pack up to this many bytes into one
/// word, little-endian.
pub const MAXIMUM_REGISTER_BYTES: usize = 8;

/// **Packs the first bytes of `bytes` into one word**, little-endian, and answers the word with
/// the count it took: all of `bytes` when it holds at most [`MAXIMUM_REGISTER_BYTES`], otherwise
/// the first eight. A sender loops until the count it has sent reaches the length. The bytes past
/// the count are zero.
///
/// ```
/// use terminal_contract::{pack_bytes, unpack_bytes};
///
/// let (word, taken) = pack_bytes(b"hello, world");
/// assert_eq!(taken, 8);
/// assert_eq!(unpack_bytes(word, taken), Some(*b"hello, w"));
/// assert_eq!(pack_bytes(b"hi"), (0x6968, 2));
/// ```
#[must_use]
pub const fn pack_bytes(bytes: &[u8]) -> (u64, usize) {
    let taken = if bytes.len() < MAXIMUM_REGISTER_BYTES {
        bytes.len()
    } else {
        MAXIMUM_REGISTER_BYTES
    };
    let mut word = [0u8; MAXIMUM_REGISTER_BYTES];
    word.split_at_mut(taken)
        .0
        .copy_from_slice(bytes.split_at(taken).0);
    (u64::from_le_bytes(word), taken)
}

/// **Unpacks `count` bytes from a word** packed little-endian, as a reply to
/// [`Operation::READ_RAW`] or [`Operation::READ_LINE_BYTES`] carries them in r1 with the count in
/// r0. The first `count` bytes of the answer are the data and the rest are zero, so a reader takes
/// `&bytes[..count]`. Answers `None` when `count` is past [`MAXIMUM_REGISTER_BYTES`], since no word
/// holds more.
///
/// ```
/// use terminal_contract::unpack_bytes;
///
/// let word = u64::from_le_bytes(*b"abcdefgh");
/// assert_eq!(unpack_bytes(word, 3), Some(*b"abc\0\0\0\0\0"));
/// assert_eq!(unpack_bytes(word, 9), None);
/// ```
#[must_use]
pub const fn unpack_bytes(word: u64, count: usize) -> Option<[u8; MAXIMUM_REGISTER_BYTES]> {
    if count > MAXIMUM_REGISTER_BYTES {
        return None;
    }
    let kept = if count == MAXIMUM_REGISTER_BYTES {
        word
    } else {
        word & ((1 << (count * 8)) - 1)
    };
    Some(kept.to_le_bytes())
}

/// The reply to a request the terminal refuses: one [`Request::decode`] refuses, one the badge
/// does not admit, or one the terminal's state does not allow. r0 = this, r1 = 0. A sentinel
/// rather than silence, so a confused client fails fast instead of hanging.
pub const BAD_REQUEST: u64 = u64::MAX;

/// This interface's identity in a program's `INTERFACES` note: 25, the terminal's requests and
/// replies, with no magic. The number is this interface's for good: no other interface takes it,
/// and a format change is a new version, never a new number. A program declares the pair of this
/// id and [`VERSION`].
pub const INTERFACE_ID: u64 = 25;

/// **The wire's version, 1.0**: the breaking part in bits 31:16 and the additions part in bits
/// 15:0, which stays zero. Any change a peer can see raises the breaking part, a new operation,
/// flag, badge, control message or note included. No message carries it; a program declares it
/// in its `INTERFACES` note.
///
/// It covers every number a second party compiles in: [`OPERATION_SHIFT`], the 32 count bits and
/// the reserved bits 55:32, each [`Operation`] and its range of counts, each [`Badge`] and the
/// [`admits`] table, [`ReplyFlags`], [`QUIESCED`] and [`BAD_REQUEST`], and
/// [`MAXIMUM_REGISTER_BYTES`] with the little-endian packing. It covers the swap messages too:
/// [`Control`], [`StartFlags`] and [`Note`].
pub const VERSION: u32 = 1 << 16;

#[cfg(test)]
mod tests;

#[cfg(kani)]
mod verification;
