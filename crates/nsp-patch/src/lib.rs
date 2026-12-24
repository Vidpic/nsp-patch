//! Creates and applies patches for official updates of Switch games.
//!
//! A mod or translation is published as a patch file with the new files and code. Players
//! apply it to their own copy of the official update (NSP) and get a new update.
//!
//! # Applying a patch
//!
//! ```no_run
//! use nsp_patch::{Format, Keys};
//! use std::path::Path;
//!
//! // The signature and extension are up to your project.
//! const FORMAT: Format = Format { magic: *b"MYPATCH1", extension: "mypatch" };
//!
//! let patch = FORMAT.open(Path::new("game.mypatch"))?;
//! println!("{} {}", patch.info.game, patch.info.version);
//!
//! let keys = Keys::load(Path::new("prod.keys"))?;
//! patch.apply(Path::new("update.nsp"), &keys, Path::new("new.nsp"), &mut |done, total| {
//!     println!("{} %", done * 100 / total);
//!     Ok(()) // Err(Error::Cancelled) would stop here
//! })?;
//! # Ok::<(), nsp_patch::Error>(())
//! ```
//!
//! # Creating a patch
//!
//! First describe the official update in a [`Profile`]. This is the only step that needs the
//! game and the keys:
//!
//! ```no_run
//! use nsp_patch::{Keys, Profile};
//! use std::path::Path;
//!
//! let keys = Keys::load(Path::new("prod.keys"))?;
//! let profile = Profile::new(Path::new("base.nsp"), Path::new("update.nsp"), &keys)?;
//! profile.save(Path::new("profile.json.gz"))?;
//! # Ok::<(), nsp_patch::Error>(())
//! ```
//!
//! Then build as many patches from it as you like:
//!
//! ```no_run
//! use nsp_patch::{Changes, Format, Profile};
//! use std::path::Path;
//!
//! # const FORMAT: Format = Format { magic: *b"MYPATCH1", extension: "mypatch" };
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
//! [`verify`] checks the finished update. The [`nacp`] module edits the name, publisher and
//! version that the HOME Menu shows.
//!
//! # Supported updates
//!
//! The update has to have exactly one program, with the romfs stored as differences to the
//! base game (BKTR), and a common ticket. Others fail with [`Error::Unsupported`] or
//! [`Error::TicketPersonal`].

#![warn(missing_docs)]

mod apply;
mod bktr;
mod build;
mod error;
pub mod find;
pub mod nacp;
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
