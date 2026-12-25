//! Reading patch files. [`Format`] describes how they are built.
use crate::error::*;
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// The description at the start of a patch file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Info {
    /// Version of the patch.
    pub version: String,
    /// Name of the game, for messages.
    pub game: String,
    /// Version of the official update as players know it.
    pub update_name: String,
    /// Internal version of the finished update, above the official one.
    pub meta_version: u32,
    /// Content id of the official Program NCA this patch was made for, in hex.
    pub program_id: String,
    /// Build id of the `main` the code changes fit, in hex.
    pub build_id: String,
    /// Code changes: address in memory and new bytes in hex.
    pub code: Vec<(u32, String)>,
    /// New fs header of the romfs section in hex. It has offsets and hashes only.
    pub romfs_header: String,
    /// Length of the new romfs data.
    pub data: usize,
    /// Length of the BKTR table that maps the romfs, which follows the data.
    pub segs: usize,
    /// Length of the BKTR table with the encryption counters, which follows `segs`.
    pub subs: usize,
    /// Replaced files as (part, path, size). The part is `control`, `legal` or `manual`.
    pub overlays: Vec<(String, String, usize)>,
    /// Parts of the official romfs section that no file needs any more, as offsets from its
    /// start. They are left out of the new update, and what follows moves up.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped: Vec<(u64, u64)>,
}

/// Set in the length of the description if [`Info::dropped`] is used. Version 0.1 takes the
/// length for too large and refuses the patch, where it would write a broken update.
pub(crate) const DROPS: u64 = 1 << 32;

pub(crate) struct Contents<'a> {
    pub info: &'a Info,
    /// New romfs data and tables, then the overlay files in order.
    pub blob: Vec<u8>,
}

fn bad<E>(_: E) -> Error {
    Error::PatchDamaged
}

pub(crate) type Stream = GzDecoder<std::io::BufReader<std::fs::File>>;

/// The kind of patch file a project uses.
///
/// Every project picks its own signature, so that a patch cannot end up in the patcher of
/// another game.
///
/// A patch file has the 8 bytes of [`magic`](Format::magic) and one gzip stream with
///
/// 1. the length of the description (`u64`, little-endian), plus 2^32 if
///    [`Info::dropped`] is used,
/// 2. the description, an [`Info`] as JSON,
/// 3. the new romfs data and its two BKTR tables,
/// 4. the replaced files of the other parts, in the order of [`Info::overlays`].
#[derive(Clone, Copy, Debug)]
pub struct Format {
    /// The first bytes of the file.
    pub magic: [u8; 8],
    /// File extension without the dot, for file dialogs and [`find::patch`](crate::find::patch).
    /// Opening a patch ignores it.
    pub extension: &'static str,
}

/// An opened patch file.
pub struct Patch {
    /// What the patch is for.
    pub info: Info,
    pub(crate) stream: Stream,
}

impl Format {
    /// Opens a patch file and reads its description. The changes are read by
    /// [`Patch::apply`], so damage further back shows up only there.
    pub fn open(&self, path: &Path) -> Res<Patch> {
        let mut f = std::fs::File::open(path).map_err(file(path))?;
        let mut m = [0; 8];
        if f.read_exact(&mut m).is_err() || m != self.magic {
            return Err(Error::NotPatch(path.into()));
        }
        let mut stream = GzDecoder::new(std::io::BufReader::with_capacity(4 << 20, f));
        let mut n = [0; 8];
        stream.read_exact(&mut n).map_err(bad)?;
        let n = u64::from_le_bytes(n);
        if n >= 2 * DROPS {
            return Err(Error::PatchTooNew);
        }
        let n = n % DROPS;
        if n > 64 << 20 {
            return Err(Error::PatchDamaged);
        }
        let mut j = vec![0; n as usize];
        stream.read_exact(&mut j).map_err(bad)?;
        Ok(Patch {
            info: serde_json::from_slice(&j).map_err(bad)?,
            stream,
        })
    }
}

/// The data that follows the description. Gives up early once `cancel` is set.
pub(crate) fn read_blob(info: &Info, mut z: Stream, cancel: &AtomicBool) -> Res<Vec<u8>> {
    let parts = [info.data, info.segs, info.subs]
        .into_iter()
        .chain(info.overlays.iter().map(|o| o.2));
    let want = parts
        .map(|n| n as u64)
        .try_fold(0u64, u64::checked_add)
        .ok_or(Error::PatchDamaged)?;
    let mut blob = Vec::new();
    // never unpacks much more than announced
    while blob.len() as u64 <= want
        && z.by_ref()
            .take(4 << 20)
            .read_to_end(&mut blob)
            .map_err(bad)?
            > 0
    {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
    }
    if blob.len() as u64 != want {
        return Err(Error::PatchDamaged);
    }
    Ok(blob)
}

impl Contents<'_> {
    pub fn overlay(&self, part: &str) -> BTreeMap<String, Vec<u8>> {
        let mut at = self.info.data + self.info.segs + self.info.subs;
        let mut out = BTreeMap::new();
        for (p, name, n) in &self.info.overlays {
            if p == part {
                out.insert(name.clone(), self.blob[at..at + n].to_vec());
            }
            at += n;
        }
        out
    }
}
