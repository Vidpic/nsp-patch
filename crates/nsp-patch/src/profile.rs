//! Describing and verifying updates.
use crate::apply::inner_pfs;
use crate::bktr::*;
use crate::error::*;
use crate::nca::*;
use crate::romfs;
use crate::util::*;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde::{Deserialize, Serialize};
use std::io::{BufReader, Write};
use std::path::Path;

pub const BLOCK: u64 = 0x4000;

/// A description of an official update, from which patches are built.
///
/// It has tables, checksums and the list of files, but no game content and no keys. A
/// project makes it once per official update and can keep it in a public repository.
#[derive(Serialize, Deserialize)]
pub struct Profile {
    pub(crate) game_id: String,
    pub(crate) program_id: String,
    pub(crate) build_id: String,
    /// fs header of the romfs section
    pub(crate) fs_header: String,
    pub(crate) generation: u32,
    /// everything in the section before this offset stays as it is
    pub(crate) keep: u64,
    /// the image's last bytes, up to 15, because the mapping works in steps of 16
    pub(crate) end: String,
    pub(crate) data_at: u64,
    pub(crate) files: Vec<(String, u64, u64)>,
    /// level 4, and the hashes in the last, partly used block of level 5
    pub(crate) level4: String,
    pub(crate) last_leaf: String,
    pub(crate) segs: Vec<(u64, u64, u8)>,
    pub(crate) subs: Vec<(u64, u32)>,
}

/// The romfs section as the game sees it with the update installed.
struct Virtual<'a> {
    base: &'a Nca<'a>,
    update: &'a Nca<'a>,
    segs: Vec<Seg>,
    subs: Vec<Sub>,
}

impl<'a> Virtual<'a> {
    fn open(base: &'a Nca<'a>, update: &'a Nca<'a>) -> Res<Self> {
        let fs = fs_header(&update.header, 1);
        let sec = update.section(1);
        if &fs[0x110..0x114] != b"BKTR" {
            return Err(Error::Unsupported(
                "update without differences to the base game",
            ));
        }
        let table = |at: usize, generation: u32| -> Res<Vec<u8>> {
            let mut t = vec![0; u64_at(fs, at + 8) as usize];
            update.read_gen(sec, generation, u64_at(fs, at), &mut t)?;
            Ok(t)
        };
        let (subs, _) = read_subs(&table(0x120, sec.generation)?, u32_at(fs, 0x138) as usize)?;
        let g = subs[subs.partition_point(|s| s.offset <= u64_at(fs, 0x100)) - 1].generation;
        let (segs, _) = read_segs(&table(0x100, g)?, u32_at(fs, 0x118) as usize)?;
        Ok(Virtual {
            base,
            update,
            segs,
            subs,
        })
    }
    /// Offset and size of hash level 0-4, or of the image (5).
    fn level(&self, i: usize) -> (u64, u64) {
        let fs = fs_header(&self.update.header, 1);
        (u64_at(fs, 0x18 + 24 * i), u64_at(fs, 0x20 + 24 * i))
    }
    fn read(&self, mut at: u64, len: usize) -> Res<Vec<u8>> {
        let mut out = vec![0; len];
        let mut done = 0;
        while done < len {
            let i = self.segs.partition_point(|s| s.virt <= at) - 1;
            let s = self.segs[i];
            let mut n = self
                .segs
                .get(i + 1)
                .map_or(u64::MAX, |x| x.virt - at)
                .min((len - done) as u64);
            let phys = s.phys + (at - s.virt);
            let (nca, generation) = if s.patch {
                let j = self.subs.partition_point(|x| x.offset <= phys) - 1;
                n = n.min(self.subs.get(j + 1).map_or(u64::MAX, |x| x.offset - phys));
                (self.update, self.subs[j].generation)
            } else {
                (self.base, self.base.section(1).generation)
            };
            nca.read_gen(
                nca.section(1),
                generation,
                phys,
                &mut out[done..done + n as usize],
            )?;
            done += n as usize;
            at += n;
        }
        Ok(out)
    }
}

fn with_programs<T>(
    base: &Path,
    update: &Path,
    keys: &Keys,
    f: impl FnOnce(&Virtual) -> Res<T>,
) -> Res<T> {
    let (b, u) = (Nsp::open(base)?, Nsp::open(update)?);
    let (b, u) = (b.ncas(keys)?, u.ncas(keys)?);
    let pick = |v: &[Nca]| {
        v.iter()
            .position(|n| n.kind() == PROGRAM)
            .ok_or(Error::Unsupported("NSP without a program"))
    };
    let (b, u) = (&b[pick(&b)?], &u[pick(&u)?]);
    if b.header[0x210..0x218] != u.header[0x210..0x218] {
        return Err(Error::BaseMismatch);
    }
    f(&Virtual::open(b, u)?)
}

/// The size of an update.
pub struct Counts {
    /// Files in the romfs.
    pub files: usize,
    /// Pieces of the mapping that lays the update over the base game.
    pub segments: usize,
}

impl Profile {
    /// Reads the tables and checksums of `update`, for which its `base` game is needed.
    pub fn new(base: &Path, update: &Path, keys: &Keys) -> Res<Profile> {
        with_programs(base, update, keys, |v| {
            let upd = v.update;
            let fs = fs_header(&upd.header, 1);
            let ((l4, _), (l5, _), (l6, size)) = (v.level(3), v.level(4), v.level(5));
            let (files, data_at) = romfs::list(|o, n| v.read(l6 + o, n))?;
            let leaves = size.div_ceil(BLOCK);
            let full = leaves / 512;
            let pfs = inner_pfs(fs_header(&upd.header, 0), &upd.plain(0)?)?;
            let main = pfs0_entries(&pfs)
                .and_then(|v| v.into_iter().find(|e| e.name == "main"))
                .ok_or(Error::Damaged("ExeFS"))?;
            let cut = size & !15;
            Ok(Profile {
                game_id: format!("{:016x}", u64_at(&upd.header, 0x210)),
                program_id: upd.entry.name.trim_end_matches(".nca").into(),
                build_id: hex(&pfs[main.offset as usize + 0x40..main.offset as usize + 0x54]),
                fs_header: hex(fs),
                generation: upd.section(1).generation,
                keep: u64_at(fs, 0x100),
                end: hex(&v.read(l6 + cut, (size - cut) as usize)?),
                data_at,
                files: files.into_iter().map(|(p, (o, n))| (p, o, n)).collect(),
                level4: hex(&v.read(l4, full as usize * 32)?),
                last_leaf: hex(&v.read(l5 + full * BLOCK, (leaves % 512) as usize * 32)?),
                segs: v
                    .segs
                    .iter()
                    .map(|s| (s.virt, s.phys, s.patch as u8))
                    .collect(),
                subs: v.subs.iter().map(|s| (s.offset, s.generation)).collect(),
            })
        })
    }

    /// Writes the profile as compressed JSON.
    pub fn save(&self, out: &Path) -> Res<()> {
        let f = std::fs::File::create(out).map_err(file(out))?;
        let mut z = GzEncoder::new(f, Compression::best());
        z.write_all(&serde_json::to_vec(self).unwrap())
            .map_err(Error::Write)?;
        z.finish().map_err(Error::Write)?;
        Ok(())
    }

    /// Reads a profile that [`Profile::save`] wrote.
    pub fn load(path: &Path) -> Res<Profile> {
        let f = std::fs::File::open(path).map_err(file(path))?;
        serde_json::from_reader(BufReader::new(GzDecoder::new(f)))
            .map_err(|_| Error::Damaged("profile"))
    }

    /// How many files and pieces the update has.
    pub fn counts(&self) -> Counts {
        Counts {
            files: self.files.len(),
            segments: self.segs.len(),
        }
    }
}

/// Checks every checksum in the romfs of an official or patched update.
///
/// Fails with [`Error::BadLevel`] or [`Error::BadRange`]. Reads the whole game, which takes
/// some seconds.
pub fn verify(base: &Path, update: &Path, keys: &Keys) -> Res<Counts> {
    with_programs(base, update, keys, |v| {
        let mut above = fs_header(&v.update.header, 1)[0xc8..0xe8].to_vec();
        for i in 0..5 {
            let (o, n) = v.level(i);
            let l = v.read(o, n as usize)?;
            let ok = if i == 0 {
                above[..32] == sha(&l)
            } else {
                above.starts_with(&hash_blocks(&l))
            };
            if !ok {
                return Err(Error::BadLevel(i + 1));
            }
            above = l;
        }
        let (o, size) = v.level(5);
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let mut at = 0;
        while at < size {
            let n = (size - at).min(64 << 20);
            let data = v.read(o + at, n as usize)?;
            let want = &above[(at / BLOCK) as usize * 32..];
            let part = data
                .len()
                .div_ceil(threads)
                .next_multiple_of(BLOCK as usize);
            let bad = std::thread::scope(|s| {
                let jobs: Vec<_> = data
                    .chunks(part)
                    .enumerate()
                    .map(|(i, c)| {
                        s.spawn(move || {
                            want[i * part / BLOCK as usize * 32..].starts_with(&hash_blocks(c))
                        })
                    })
                    .collect();
                jobs.into_iter().any(|j| !j.join().unwrap())
            });
            if bad {
                return Err(Error::BadRange(at, at + n));
            }
            at += n;
        }
        let (files, _) = romfs::list(|p, n| v.read(o + p, n))?;
        Ok(Counts {
            files: files.len(),
            segments: v.segs.len(),
        })
    })
}

/// All files as the game sees them.
#[cfg(test)]
pub fn files(
    base: &Path,
    update: &Path,
    keys: &Keys,
) -> Res<std::collections::BTreeMap<String, Vec<u8>>> {
    with_programs(base, update, keys, |v| {
        let image = v.level(5).0;
        let (files, data) = romfs::list(|o, n| v.read(image + o, n))?;
        files
            .into_iter()
            .map(|(p, (o, n))| Ok((p, v.read(image + data + o, n as usize)?)))
            .collect()
    })
}
