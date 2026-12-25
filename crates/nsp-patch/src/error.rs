use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// The result of everything in this crate that can fail.
pub type Res<T> = Result<T, Error>;

/// Everything that can go wrong.
///
/// The messages are English. A program in another language can match on the variants and
/// use its own.
#[derive(Debug)]
pub enum Error {
    /// A [`Progress`](crate::Progress) callback returns this to stop the work.
    Cancelled,
    /// This file could not be opened, created or renamed.
    File(PathBuf, io::Error),
    /// Reading an opened file failed.
    Read(io::Error),
    /// Writing failed, most often because the disk is full.
    Write(io::Error),
    /// The result would replace the update it is made from.
    SameFile,

    /// This file is not an NSP file.
    NotNsp(PathBuf),
    /// The NSP file ends too early, as after an aborted download.
    NspTruncated,
    /// The NSP file has no ticket for its encrypted contents.
    TicketMissing,
    /// The ticket is bound to one console. The update has to be dumped with a common ticket.
    TicketPersonal,
    /// The NSP file has no Meta NCA.
    MetaMissing,
    /// The key file does not have the key of this name.
    KeyMissing(String),
    /// The NSP file cannot be decrypted with these keys.
    WrongKeys,

    /// This file does not start with the signature of the [`Format`](crate::Format).
    NotPatch(PathBuf),
    /// The patch file is cut off or changed.
    PatchDamaged,
    /// The patch file needs a newer version of this crate.
    PatchTooNew,
    /// The patch was made for another update than the one given.
    WrongUpdate {
        /// The game the patch is for.
        game: String,
        /// The version of the official update the patch is for.
        update: String,
    },
    /// The update differs from the official one.
    UpdateModified,
    /// The `main` in the update has another build id than the patch expects.
    WrongBuild,
    /// The code in the update does not match its own checksum.
    CodeModified,
    /// A code change points outside of the program.
    CodeOutside,
    /// Two code changes write to this address.
    CodeOverlap(u32),
    /// This path is empty, has an empty, `.` or `..` part, or is a file and a folder at once.
    BadPath(String),

    /// The JSON for a `control.nacp` has this mistake.
    BadNacp(String),

    /// This part of a file cannot be read.
    Damaged(&'static str),
    /// The file is valid, but this crate cannot handle it.
    Unsupported(&'static str),

    /// The base game and the update belong to different games.
    BaseMismatch,
    /// This level of the hash tree is wrong. The top level is 1.
    BadLevel(usize),
    /// The romfs image has a wrong checksum between these two offsets.
    BadRange(u64, u64),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        use Error::*;
        match self {
            Cancelled => write!(f, "cancelled"),
            File(p, e) => write!(f, "{}: {e}", p.display()),
            Read(e) => write!(f, "read error: {e}"),
            Write(e) => write!(f, "write error (disk full?): {e}"),
            SameFile => write!(f, "the new file must not replace the update"),
            NotNsp(p) => write!(f, "{} is not an NSP file", p.display()),
            NspTruncated => write!(f, "the NSP file is incomplete"),
            TicketMissing => write!(f, "the NSP file has no ticket"),
            TicketPersonal => write!(
                f,
                "the ticket is bound to a console, a common ticket is needed"
            ),
            MetaMissing => write!(f, "the NSP file has no metadata"),
            KeyMissing(k) => write!(f, "the key \"{k}\" is missing"),
            WrongKeys => write!(f, "the NSP file cannot be decrypted with these keys"),
            NotPatch(p) => write!(f, "{} is not a patch file", p.display()),
            PatchDamaged => write!(f, "the patch file is damaged"),
            PatchTooNew => write!(f, "the patch file needs a newer version of the patcher"),
            WrongUpdate { game, update } => {
                write!(f, "this is not the official update {update} of {game}")
            }
            UpdateModified => write!(f, "the update is damaged or was modified"),
            WrongBuild => write!(f, "the program in the update does not fit the patch"),
            CodeModified => write!(f, "the program in the update was already modified"),
            CodeOutside => write!(f, "a code change lies outside of the program"),
            CodeOverlap(a) => write!(f, "two code changes overlap at {a:#x}"),
            BadPath(p) => write!(f, "\"{p}\" cannot be used as a path"),
            BadNacp(text) => write!(f, "control.nacp: {text}"),
            Damaged(what) => write!(f, "damaged {what}"),
            Unsupported(what) => write!(f, "not supported: {what}"),
            BaseMismatch => write!(f, "base game and update do not belong together"),
            BadLevel(n) => write!(f, "hash level {n} is wrong"),
            BadRange(a, b) => write!(f, "wrong checksum between {a:#x} and {b:#x}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::File(_, e) | Error::Read(e) | Error::Write(e) => Some(e),
            _ => None,
        }
    }
}

/// For `map_err` on calls that open or move `path`.
pub(crate) fn file(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |e| Error::File(path.into(), e)
}
