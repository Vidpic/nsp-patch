//! Writing the patched update.
use crate::bktr::{Sub, dropped_before};
use crate::error::*;
use crate::nca::*;
use crate::patch::*;
use crate::romfs;
use crate::util::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc::sync_channel};
use std::thread::{self, ScopedJoinHandle};

/// The name of an official NCA is the start of its checksum.
fn is_original(nca: &Nca, hash: &[u8]) -> Res<()> {
    if nca.entry.name.starts_with(&hex(&hash[..16])) {
        return Ok(());
    }
    Err(Error::UpdateModified)
}

/// Applies the code changes to the user's own `main`. Changed segments are stored uncompressed.
pub fn patch_main(nso: &[u8], build_id: &str, code: &[(u32, Vec<u8>)]) -> Res<Vec<u8>> {
    if nso.len() < 0x100 || &nso[..4] != b"NSO0" || hex(&nso[0x40..0x54]) != build_id {
        return Err(Error::WrongBuild);
    }
    let mut head = nso[..0x100].to_vec();
    let mut flags = u32_at(nso, 12);
    let mut out = piece(nso, 0, u32_at(nso, 0x10).max(0x100) as u64, "program")?.to_vec();
    let mut used = 0;
    for k in 0..3 {
        let (off, mem, size) = (
            u32_at(nso, 0x10 + 16 * k) as usize,
            u32_at(nso, 0x14 + 16 * k),
            u32_at(nso, 0x18 + 16 * k) as usize,
        );
        let packed = flags >> k & 1 == 1;
        let stored = if packed {
            u32_at(nso, 0x60 + 4 * k) as usize
        } else {
            size
        };
        let raw = nso
            .get(off..off + stored)
            .ok_or(Error::Damaged("program"))?;
        let hits: Vec<_> = code
            .iter()
            .filter(|(a, b)| *a >= mem && *a as usize + b.len() <= mem as usize + size)
            .collect();
        put(&mut head, 0x10 + 16 * k, &(out.len() as u32).to_le_bytes());
        if hits.is_empty() {
            out.extend(raw);
            continue;
        }
        let mut seg = if packed {
            lz4_flex::block::decompress(raw, size).map_err(|_| Error::Damaged("program"))?
        } else {
            raw.to_vec()
        };
        if sha(&seg) != nso[0xa0 + 32 * k..0xc0 + 32 * k] {
            return Err(Error::CodeModified);
        }
        used += hits.len();
        for (a, b) in hits {
            put(&mut seg, (a - mem) as usize, b);
        }
        flags &= !(1 << k);
        put(&mut head, 0x60 + 4 * k, &(size as u32).to_le_bytes());
        put(&mut head, 0xa0 + 32 * k, &sha(&seg));
        out.extend(seg);
    }
    if used != code.len() {
        return Err(Error::CodeOutside);
    }
    put(&mut head, 12, &flags.to_le_bytes());
    put(&mut out, 0, &head);
    Ok(out)
}

/// The PFS0 inside a hashed section.
pub fn inner_pfs(fs: &[u8], section: &[u8]) -> Res<Vec<u8>> {
    piece(section, u64_at(fs, 0x40), u64_at(fs, 0x48), "section").map(<[u8]>::to_vec)
}

/// Called with the bytes done and the bytes in total, every few megabytes.
///
/// An error stops the work, removes the unfinished file and is returned by [`Patch::apply`].
/// [`Error::Cancelled`] is meant for this.
pub type Progress<'a> = &'a mut dyn FnMut(u64, u64) -> Res<()>;

fn find_program<'a, 'n>(ncas: &'a [Nca<'n>], info: &Info) -> Res<&'a Nca<'n>> {
    ncas.iter()
        .find(|n| n.entry.name == format!("{}.nca", info.program_id) && n.kind() == PROGRAM)
        .ok_or_else(|| Error::WrongUpdate {
            game: info.game.clone(),
            update: info.update_name.clone(),
        })
}

impl Patch {
    /// Is this the update the patch was made for?
    ///
    /// Reads only the headers and takes no time. Changes to the contents are found by
    /// [`Patch::apply`].
    pub fn check(&self, update: &Path, keys: &Keys) -> Res<()> {
        let nsp = Nsp::open(update)?;
        let ncas = nsp.ncas(keys)?;
        find_program(&ncas, &self.info).map(|_| ())
    }

    /// Writes the patched update to `target`, replacing a file that is there.
    ///
    /// The work is done in a `.part` file beside it, which is renamed at the end and removed
    /// after an error. The checksums of the official contents are compared while they are
    /// copied; [`Error::UpdateModified`] means that the update is not the official one.
    pub fn apply(self, update: &Path, keys: &Keys, target: &Path, progress: Progress) -> Res<()> {
        apply(self, update, keys, target, progress)
    }
}

struct Out {
    file: std::fs::File,
    hash: Sha256,
    pos: u64,
}
impl Out {
    fn write(&mut self, b: &[u8]) -> Res<()> {
        self.hash.update(b);
        self.pos += b.len() as u64;
        self.file.write_all(b).map_err(Error::Write)
    }
}

const CHUNK: u64 = 4 << 20;

/// What to copy of the official Program NCA.
struct Keep<'a> {
    /// Offsets in the NCA.
    range: std::ops::Range<u64>,
    /// What to leave out of it, in order.
    dropped: &'a [(u64, u64)],
    /// The generations of the romfs section, and the one for what moves up.
    subs: &'a [Sub],
    generation: u32,
}

impl Keep<'_> {
    /// Decrypts data that moves up and encrypts it for its new place.
    fn recrypt(&self, nca: &Nca, at: u64, data: &mut [u8]) {
        let s = nca.section(1);
        let mut done = 0;
        while done < data.len() {
            let from = at + done as u64;
            let i = self.subs.partition_point(|x| s.start + x.offset <= from);
            let generation = self.subs[i.saturating_sub(1)].generation;
            let n = self
                .subs
                .get(i)
                .map_or(u64::MAX, |x| s.start + x.offset - from);
            let to = data.len().min(done.saturating_add(n as usize));
            ctr(&nca.key, s.secure, generation, from, &mut data[done..to]);
            done = to;
        }
        let to = at - dropped_before(self.dropped, at);
        ctr(&nca.key, s.secure, self.generation, to, data);
    }
}

/// Copies `keep` to `out` and returns the checksum of the whole official NCA.
/// Reading, writing and the two checksums run side by side, as each of them takes seconds.
fn copy_official(
    nca: &Nca,
    keep: Keep,
    out: &mut Out,
    cancel: &AtomicBool,
    each: &mut dyn FnMut(u64) -> Res<()>,
) -> Res<Vec<u8>> {
    let Keep { range, dropped, .. } = &keep;
    let gone = dropped_before(dropped, range.end);
    out.pos += range.end - range.start - gone;
    let Out { file, hash, .. } = out;
    thread::scope(|s| {
        let (to_official, official) = sync_channel::<Arc<Vec<u8>>>(4);
        let (to_hash, hashing) = sync_channel::<Arc<Vec<u8>>>(4);
        let (to_file, writing) = sync_channel::<Arc<Vec<u8>>>(4);
        let (to_new, moving) = sync_channel::<(u64, Arc<Vec<u8>>)>(4);
        let official = s.spawn(move || {
            let mut h = Sha256::new();
            official.iter().for_each(|b| h.update(&*b));
            h.finalize().to_vec()
        });
        s.spawn(move || hashing.iter().for_each(|b| hash.update(&*b)));
        let keep = &keep;
        s.spawn(move || {
            for (at, b) in moving {
                let b = match dropped.first() {
                    Some(d) if at >= d.0 => {
                        let mut b = b.to_vec();
                        keep.recrypt(nca, at, &mut b);
                        Arc::new(b)
                    }
                    _ => b,
                };
                // a closed channel means that the writer failed; its error is returned below
                if to_file.send(b.clone()).is_err() || to_hash.send(b).is_err() {
                    break;
                }
            }
        });
        let writer = s.spawn(move || {
            // after an error the chunks still waiting are not worth writing
            writing
                .iter()
                .take_while(|_| !cancel.load(Ordering::Relaxed))
                .try_for_each(|b| file.write_all(&b).map_err(Error::Write))
        });

        let read: Res<()> = (|| {
            let mut at = 0;
            let mut cuts = vec![range.start];
            cuts.extend(dropped.iter().flat_map(|d| [d.0, d.1]));
            cuts.extend([range.end, nca.entry.size]);
            let mut cuts = cuts.into_iter().peekable();
            while at < nca.entry.size {
                while cuts.next_if(|x| *x <= at).is_some() {}
                let to = *cuts.peek().unwrap();
                let wanted =
                    range.contains(&at) && !dropped.iter().any(|d| (d.0..d.1).contains(&at));
                let mut buf = vec![0; (to - at).min(CHUNK) as usize];
                nca.nsp.read(nca.entry.offset + at, &mut buf)?;
                let buf = Arc::new(buf);
                if wanted && to_new.send((at, buf.clone())).is_err() {
                    break;
                }
                at += buf.len() as u64;
                let _ = to_official.send(buf);
                each(at)?;
            }
            Ok(())
        })();
        if read.is_err() {
            cancel.store(true, Ordering::Relaxed);
        }
        drop((to_official, to_new));
        writer.join().unwrap()?;
        read?;
        Ok(official.join().unwrap())
    })
}

/// Writes the new Program NCA. The patch data is still being unpacked meanwhile; it is returned.
fn program(
    nca: &Nca,
    info: &Info,
    blob: ScopedJoinHandle<Res<Vec<u8>>>,
    cancel: &AtomicBool,
    keys: &Keys,
    out: &mut Out,
    progress: Progress,
) -> Res<Vec<u8>> {
    let mut header = nca.header.clone();
    let (code, rom) = (nca.section(0), nca.section(1));
    if &fs_header(&header, 1)[0x110..0x114] != b"BKTR" {
        return Err(Error::Unsupported(
            "update without differences to the base game",
        ));
    }

    // exefs with the changed main
    let pfs = inner_pfs(fs_header(&header, 0), &nca.plain(0)?)?;
    let changes: Vec<(u32, Vec<u8>)> = info
        .code
        .iter()
        .map(|(a, b)| unhex(b).map(|b| (*a, b)))
        .collect::<Option<_>>()
        .ok_or(Error::PatchDamaged)?;
    let mut names = Vec::new();
    let mut bodies = Vec::new();
    for e in pfs0_entries(&pfs).ok_or(Error::Damaged("ExeFS"))? {
        let mut b = piece(&pfs, e.offset, e.size, "ExeFS")?.to_vec();
        if e.name == "main" {
            b = patch_main(&b, &info.build_id, &changes)?;
        }
        names.push((e.name, b.len() as u64));
        bodies.push(b);
    }
    let pfs = [pfs0_header(&names, 0x20), bodies.concat()].concat();
    let block = hash_block(&header)?;
    let mut exefs = hashed_pfs(&mut header[0x400..0x600], &pfs, block);
    pad_to(&mut exefs, 0x200);

    // romfs: the official data as it is, then the new data and tables
    let keep = u64_at(fs_header(&header, 1), 0x100);
    if rom.start < 0xc00
        || rom.end > nca.entry.size
        || rom.end.checked_sub(rom.start).is_none_or(|n| keep > n)
    {
        return Err(Error::Damaged("section table"));
    }
    // offsets in the NCA from here on
    let mut dropped = Vec::new();
    let mut last = 0;
    for &(a, b) in &info.dropped {
        if a < last || a >= b || b > keep || a % 16 != 0 || b % 16 != 0 {
            return Err(Error::PatchDamaged);
        }
        last = b;
        dropped.push((rom.start + a, rom.start + b));
    }
    let gone: u64 = dropped.iter().map(|d| d.1 - d.0).sum();
    let subs = match dropped.is_empty() {
        true => Vec::new(),
        false => nca.subs()?,
    };
    if !dropped.is_empty() && subs.is_empty() {
        return Err(Error::Damaged("BKTR table"));
    }
    let new = unhex(&info.romfs_header)
        .filter(|h| h.len() == 0x200)
        .ok_or(Error::PatchDamaged)?;
    let generation = u32_at(&new, 0x140);
    put(&mut header, 0x600, &new);
    let new_data = info.data + info.segs + info.subs;
    let stop = rom.start + keep;
    let rom_end = stop - gone + align(new_data as u64, 0x4000);
    let end = rom_end + exefs.len() as u64;
    ctr(&nca.key, code.secure, code.generation, rom_end, &mut exefs);
    seal(
        &mut header,
        &[(rom_end, end), (rom.start, rom_end)],
        end,
        keys,
    )?;

    // The official file is read whole, so that its checksum can be compared as well.
    out.write(&header)?;
    let kept = Keep {
        range: 0xc00..stop,
        dropped: &dropped,
        subs: &subs,
        generation,
    };
    let total = end + gone;
    let (mut loading, mut blob) = (Some(blob), None);
    let official = copy_official(nca, kept, out, cancel, &mut |at| {
        // report a damaged patch as soon as it is known
        if let Some(b) = loading.take_if(|b| b.is_finished()) {
            blob = Some(b.join().unwrap()?);
        }
        progress(at.min(stop), total)
    })?;
    is_original(nca, &official)?;
    let blob = match loading {
        Some(b) => b.join().unwrap()?,
        None => blob.unwrap(),
    };
    let mut tail = blob[..new_data].to_vec();
    pad_to(&mut tail, 0x4000);
    ctr(&nca.key, rom.secure, generation, stop - gone, &mut tail);
    out.write(&tail)?;
    out.write(&exefs)?;
    progress(total, total)?;
    Ok(blob)
}

fn small(nca: &Nca, part: &str, patch: &Contents, keys: &Keys) -> Res<Vec<u8>> {
    is_original(nca, &sha(&nca.nsp.whole(nca.entry)?))?;
    let over = patch.overlay(part);
    if over.is_empty() {
        return nca.nsp.whole(nca.entry);
    }
    let mut files = if nca.section(0).enc == 4 {
        // stored as differences to the base game: only a complete replacement is possible
        BTreeMap::new()
    } else {
        let f = fs_header(&nca.header, 0);
        romfs::unpack(piece(
            &nca.plain(0)?,
            u64_at(f, 0x18 + 24 * 5),
            u64_at(f, 0x20 + 24 * 5),
            "section",
        )?)?
    };
    files.extend(over);
    let mut plain = Nca {
        nsp: nca.nsp,
        entry: nca.entry,
        header: nca.header.clone(),
        key: nca.key,
    };
    if plain.section(0).enc == 4 {
        plain.header[0x404] = 3;
        plain.header[0x500..0x540].fill(0);
    }
    rebuild_romfs_nca(&plain, &romfs::build(&files), keys)
}

fn meta(nca: &Nca, version: u32, new: &[(u8, String, [u8; 32], u64)], keys: &Keys) -> Res<Vec<u8>> {
    let pfs = inner_pfs(fs_header(&nca.header, 0), &nca.plain(0)?)?;
    let e = pfs0_entries(&pfs)
        .and_then(|mut v| v.pop())
        .ok_or(Error::Damaged("metadata"))?;
    let old = piece(&pfs, e.offset, e.size, "metadata")?;
    let ext = u32_at(piece(old, 0xc, 4, "metadata")?, 0) >> 16;
    if ext < 0x10 {
        return Err(Error::Damaged("metadata"));
    }
    let mut m = piece(old, 0, 0x20 + ext as u64, "metadata")?.to_vec();
    put(&mut m, 8, &version.to_le_bytes());
    put(&mut m, 0x10, &(new.len() as u16).to_le_bytes());
    put(&mut m, 0x2c, &[0; 4]); // no history: it only describes the official delta downloads
    for (kind, id, hash, size) in new {
        m.extend(hash);
        m.extend(&hash[..16]);
        debug_assert_eq!(&hex(&hash[..16]), id);
        m.extend(&size.to_le_bytes()[..6]);
        m.extend([*kind, 0]);
    }
    m.extend([0; 32]);
    let pfs = [pfs0_header(&[(e.name, m.len() as u64)], 0x20), m].concat();
    rebuild_pfs_nca(nca, &pfs, keys)
}

fn apply(patch: Patch, update: &Path, keys: &Keys, target: &Path, progress: Progress) -> Res<()> {
    let nsp = Nsp::open(update)?;
    let Patch { info, stream } = patch;
    let info = &info;
    let ncas = nsp.ncas(keys)?;
    let old = find_program(&ncas, info)?;

    let part = target.with_extension("part");
    if part == update || target == update {
        return Err(Error::SameFile);
    }
    let cancel = &AtomicBool::new(false);
    let result = thread::scope(|s| {
        let mut loading = Some(s.spawn(move || read_blob(info, stream, cancel)));
        let mut patch = Contents {
            info,
            blob: Vec::new(),
        };
        let file = std::fs::File::create(&part).map_err(file(&part))?;
        let mut out = Out {
            file,
            hash: Sha256::new(),
            pos: 0,
        };
        let tickets: Vec<&Entry> = nsp
            .entries
            .iter()
            .filter(|e| e.name.ends_with(".tik") || e.name.ends_with(".cert"))
            .collect();
        let mut table: Vec<(String, u64)> = Vec::new();
        let mut contents = Vec::new();
        let count = ncas.iter().filter(|n| n.kind() <= MANUAL).count();
        // names have a fixed length, so the header size is known before the names are
        let room = [
            vec![("0".repeat(32) + ".cnmt.nca", 0); 1],
            vec![("0".repeat(32) + ".nca", 0); count - 1],
            tickets.iter().map(|e| (e.name.clone(), 0)).collect(),
        ]
        .concat();
        let head = pfs0_header(&room, 0x20).len();
        out.write(&vec![0; head])?;
        let order = std::iter::once(old).chain(
            ncas.iter()
                .filter(|n| !std::ptr::eq(*n, old) && n.kind() != META && n.kind() <= MANUAL),
        );
        for n in order {
            out.hash = Sha256::new();
            let start = out.pos;
            let html = n.kind() == MANUAL && n.header[0x230..0x240].iter().any(|b| *b != 0);
            let kind = match n.kind() {
                PROGRAM => {
                    patch.blob = program(
                        n,
                        info,
                        loading
                            .take()
                            .ok_or(Error::Unsupported("two programs in one NSP"))?,
                        cancel,
                        keys,
                        &mut out,
                        progress,
                    )?;
                    1
                }
                CONTROL => {
                    out.write(&small(n, "control", &patch, keys)?)?;
                    3
                }
                _ => {
                    out.write(&small(
                        n,
                        if html { "manual" } else { "legal" },
                        &patch,
                        keys,
                    )?)?;
                    if html { 4 } else { 5 }
                }
            };
            let hash: [u8; 32] = out.hash.clone().finalize().into();
            let id = hex(&hash[..16]);
            table.push((format!("{id}.nca"), out.pos - start));
            contents.push((kind, id, hash, out.pos - start));
        }
        let m = ncas
            .iter()
            .find(|n| n.kind() == META)
            .ok_or(Error::MetaMissing)?;
        let m = meta(m, info.meta_version, &contents, keys)?;
        table.push((format!("{}.cnmt.nca", hex(&sha(&m)[..16])), m.len() as u64));
        out.write(&m)?;
        for e in tickets {
            out.write(&nsp.whole(e)?)?;
            table.push((e.name.clone(), e.size));
        }
        let h = pfs0_header(&table, 0x20);
        assert_eq!(h.len(), head);
        out.file
            .seek(SeekFrom::Start(0))
            .and_then(|_| out.file.write_all(&h))
            .and_then(|_| out.file.sync_all())
            .map_err(Error::Write)?;
        Ok(())
    });
    match result {
        Ok(()) => std::fs::rename(&part, target).map_err(file(target)),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}
