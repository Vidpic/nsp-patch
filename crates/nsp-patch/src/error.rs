use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

pub type Res<T> = Result<T, Error>;

/// Everything that can go wrong. `Display` is English; programs in other languages match on it.
#[derive(Debug)]
pub enum Error {
    /// for progress callbacks that want to stop the work
    Cancelled,
    /// a file could not be opened, created or renamed
    File(PathBuf, io::Error),
    Read(io::Error),
    Write(io::Error),
    /// the result would replace the update it is made from
    SameFile,

    NotNsp(PathBuf),
    NspTruncated,
    TicketMissing,
    /// the ticket is bound to one console
    TicketPersonal,
    MetaMissing,
    KeyMissing(String),
    WrongKeys,

    NotPatch(PathBuf),
    PatchDamaged,
    /// not the update the patch was made for
    WrongUpdate {
        game: String,
        update: String,
    },
    /// a checksum of the update is wrong
    UpdateModified,
    /// the update's code has another build id
    WrongBuild,
    CodeModified,
    /// a code change points outside of the program
    CodeOutside,

    /// two code changes write to this address
    CodeOverlap(u32),
    /// a patch would contain two files that cannot exist side by side, or an empty name
    BadPath(String),

    /// a part that cannot be read
    Damaged(&'static str),
    /// valid, but nothing this crate can handle
    Unsupported(&'static str),

    /// base game and update belong to different games
    BaseMismatch,
    /// a level of the hash tree is wrong, counted from 1
    BadLevel(usize),
    /// wrong checksum in this range of the image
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
            WrongUpdate { game, update } => {
                write!(f, "this is not the official update {update} of {game}")
            }
            UpdateModified => write!(f, "the update is damaged or was modified"),
            WrongBuild => write!(f, "the program in the update does not fit the patch"),
            CodeModified => write!(f, "the program in the update was already modified"),
            CodeOutside => write!(f, "a code change lies outside of the program"),
            CodeOverlap(a) => write!(f, "two code changes overlap at {a:#x}"),
            BadPath(p) => write!(f, "\"{p}\" cannot be used as a path"),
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
