//! Creates and applies patches for official updates of Switch games. The player's own update
//! (NSP) plus a patch file gives a new update with changed files and code; the patch holds only
//! the changes. Knows no particular game: which update a patch belongs to is written in it.
//!
//! Applying a patch, with the keys of the player's console:
//!
//! ```no_run
//! use nsp_patch::{Format, Keys};
//! use std::path::Path;
//!
//! // every project picks its own signature and file extension
//! const FORMAT: Format = Format { magic: *b"MYPATCH1", extension: "mypatch" };
//!
//! let patch = FORMAT.open(Path::new("game.mypatch"))?;
//! let keys = Keys::load(Path::new("prod.keys"))?;
//! println!("{} {}", patch.info.game, patch.info.version);
//! patch.apply(Path::new("update.nsp"), &keys, Path::new("new.nsp"), &mut |done, total| {
//!     println!("{} %", done * 100 / total);
//!     Ok(()) // or Err(Error::Cancelled) to stop
//! })?;
//! # Ok::<(), nsp_patch::Error>(())
//! ```
//!
//! Creating one. The [`Profile`] is made once from base game and update; it holds no game
//! content and no keys, so patches can then be built anywhere, also in public CI:
//!
//! ```no_run
//! # use nsp_patch::{Changes, Format, Keys, Profile};
//! # use std::path::Path;
//! # const FORMAT: Format = Format { magic: *b"MYPATCH1", extension: "mypatch" };
//! let keys = Keys::load(Path::new("prod.keys"))?;
//! Profile::new(Path::new("base.nsp"), Path::new("update.nsp"), &keys)?.save(Path::new("profile.json.gz"))?;
//!
//! let changes = Changes {
//!     version: "1.0.0".into(),
//!     game: "My Game".into(),
//!     update_name: "2.0.0".into(),
//!     meta_version: 3 << 16, // the official update has 2 << 16
//!     romfs: [("text/hello.txt".into(), b"Hallo".to_vec())].into(),
//!     code: vec![(0x1234, vec![0x1f, 0x20, 0x03, 0xd5])],
//!     ..Default::default()
//! };
//! let profile = Profile::load(Path::new("profile.json.gz"))?;
//! FORMAT.create(&profile, &changes, Path::new("game.mypatch"))?;
//! # Ok::<(), nsp_patch::Error>(())
//! ```
//!
//! What the update has to look like: one program whose romfs is stored as differences to the
//! base game (BKTR), and a ticket that is not bound to a console.
mod apply;
mod bktr;
mod build;
mod error;
pub mod find;
mod nca;
mod patch;
mod profile;
mod romfs;
#[cfg(test)]
mod tests;
mod util;

pub use apply::Progress;
pub use build::Changes;
pub use error::{Error, Res};
pub use nca::Nsp;
pub use patch::{Format, Info, Patch};
pub use profile::{Counts, Profile, verify};
pub use util::Keys;
