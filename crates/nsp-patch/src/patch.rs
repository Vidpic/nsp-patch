//! The patch file: 8 bytes signature, then one gzip stream with the length of the description
//! (u64, little-endian), the description (JSON, [`Info`]), the new romfs data, its two BKTR
//! tables and the overlay files in the order of the description.
use crate::error::*;
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a patch says about itself.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Info {
    /// version of the patch
    pub version: String,
    pub game: String,
    /// version of the official update as players know it
    pub update_name: String,
    /// internal version of the finished update, above the official one
    pub meta_version: u32,
    /// content id of the official Program NCA this patch was made for
    pub program_id: String,
    /// build id of the `main` the code changes fit
    pub build_id: String,
    /// address in memory and new bytes, hex
    pub code: Vec<(u32, String)>,
    /// new fs header of the romfs section, hex (offsets and hashes only)
    pub romfs_header: String,
    /// length of the new romfs data and of the two BKTR tables that follow it
    pub data: usize,
    pub segs: usize,
    pub subs: usize,
    /// files to replace, as (part, path, size); part is `control`, `legal` or `manual`
    pub overlays: Vec<(String, String, usize)>,
}

pub(crate) struct Contents<'a> {
    pub info: &'a Info,
    /// new romfs data + tables, then the overlay files in order
    pub blob: Vec<u8>,
}

fn bad<E>(_: E) -> Error {
    Error::PatchDamaged
}

pub(crate) type Stream = GzDecoder<std::io::BufReader<std::fs::File>>;

/// How a project marks its patch files.
#[derive(Clone, Copy, Debug)]
pub struct Format {
    /// the first bytes of the file
    pub magic: [u8; 8],
    pub extension: &'static str,
}

/// An opened patch file, of which only the description has been read.
pub struct Patch {
    pub info: Info,
    pub(crate) stream: Stream,
}

impl Format {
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
