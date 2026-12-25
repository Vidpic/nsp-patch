//! Building patch files.
//!
//! The new files go in front of the official romfs image. That moves the image by whole
//! 8 MB steps, so all of its checksums stay as they are. For the same reason the replaced
//! files are left out in such steps: one that no remaining file touches goes, together with
//! its checksums and the data of the update that only it used.
use crate::bktr::*;
use crate::error::*;
use crate::nca::{hash_blocks, ivfc_upper};
use crate::patch::{DROPS, Format, Info};
use crate::profile::{BLOCK, Profile};
use crate::romfs::{self, Files};
use crate::util::*;
use flate2::{Compression, write::GzEncoder};
use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use std::ops::Range;
use std::path::Path;

/// Image data covered by one block of hash level 5.
const STEP: u64 = BLOCK * 512;
/// Start of the file data in the image.
const DATA: u64 = 0x200;

/// The contents of a new patch, for [`Format::create`].
///
/// Paths are relative and use `/`, as in `text/hello.txt`.
#[derive(Clone, Debug, Default)]
pub struct Changes {
    /// Version of the patch.
    pub version: String,
    /// Name of the game, for messages.
    pub game: String,
    /// Version of the official update as players know it.
    pub update_name: String,
    /// Internal version of the finished update, such as `15 << 16`. Consoles install it only
    /// if it is above that of the official update.
    pub meta_version: u32,
    /// Changes to `main`: address in memory and new bytes.
    pub code: Vec<(u32, Vec<u8>)>,
    /// New or changed files of the game.
    pub romfs: BTreeMap<String, Vec<u8>>,
    /// Files to replace in the Control NCA, which has the icons and `control.nacp`;
    /// see [`nacp`](crate::nacp).
    pub control: BTreeMap<String, Vec<u8>>,
    /// Files to replace in the legal information.
    pub legal: BTreeMap<String, Vec<u8>>,
    /// Files to replace in the manual. Many updates store only differences to the manual of
    /// the base game; for those, this has to be the complete manual.
    pub manual: BTreeMap<String, Vec<u8>>,
}

struct Section {
    data: Vec<u8>,
    segs: Vec<u8>,
    subs: Vec<u8>,
    header: Vec<u8>,
    dropped: Vec<(u64, u64)>,
}

fn bad_profile() -> Error {
    Error::Damaged("profile")
}

fn check_paths(files: &BTreeMap<String, Vec<u8>>) -> Res<()> {
    for p in files.keys() {
        if p.split('/').any(|s| s.is_empty() || s == "." || s == "..") {
            return Err(Error::BadPath(p.clone()));
        }
    }
    Ok(())
}

/// Files whose path is also a folder of another file.
fn check_folders(files: &Files) -> Res<()> {
    for p in files.keys() {
        let folder = format!("{p}/");
        if files
            .range(folder.clone()..)
            .next()
            .is_some_and(|(q, _)| q.starts_with(&folder))
        {
            return Err(Error::BadPath(p.clone()));
        }
    }
    Ok(())
}

/// The part of the mapping that covers `start..start + size`, moved to `to`.
fn moved(old: &[Seg], start: u64, size: u64, to: u64) -> impl Iterator<Item = Seg> + '_ {
    let first = old.partition_point(|s| s.virt <= start).saturating_sub(1);
    old[first..]
        .iter()
        .take_while(move |s| s.virt < start + size)
        .map(move |s| {
            let v = s.virt.max(start);
            Seg {
                virt: v - start + to,
                phys: s.phys + (v - s.virt),
                patch: s.patch,
            }
        })
}

/// The steps of the official image that stay, as ranges. An incomplete last step always does.
fn kept_steps(prof: &Profile, new: &BTreeMap<String, Vec<u8>>, size: u64) -> Vec<Range<u64>> {
    let mut used = vec![false; size.div_ceil(STEP) as usize];
    if !size.is_multiple_of(STEP) {
        *used.last_mut().unwrap() = true;
    }
    for (p, o, n) in &prof.files {
        if *n > 0 && !new.contains_key(p) {
            let at = prof.data_at + o;
            let last = ((at + n - 1) / STEP).min(used.len() as u64 - 1);
            for s in at / STEP..=last {
                used[s as usize] = true;
            }
        }
    }
    let mut out: Vec<Range<u64>> = Vec::new();
    for s in (0..used.len()).filter(|s| used[*s]).map(|s| s as u64) {
        match out.last_mut() {
            Some(r) if r.end == s => r.end += 1,
            _ => out.push(s..s + 1),
        }
    }
    out
}

/// What `segs` no longer uses of the first `keep` bytes of the update, in whole blocks.
fn unused(segs: &[Seg], end: u64, keep: u64) -> Vec<(u64, u64)> {
    let ends = segs.iter().skip(1).map(|s| s.virt).chain([end]);
    let mut used: Vec<(u64, u64)> = segs
        .iter()
        .zip(ends)
        .filter(|(s, _)| s.patch && s.phys < keep)
        .map(|(s, end)| {
            (
                s.phys / BLOCK * BLOCK,
                align(s.phys + (end - s.virt), BLOCK),
            )
        })
        .collect();
    used.sort();
    // the last, partly used block stays with the data that follows
    used.push((keep / BLOCK * BLOCK, keep));
    let mut out = Vec::new();
    let mut at = 0;
    for (a, b) in used {
        if a > at {
            out.push((at, a));
        }
        at = at.max(b);
    }
    out
}

fn romfs_section(prof: &Profile, new: &BTreeMap<String, Vec<u8>>) -> Res<Section> {
    let hex = |s: &str| unhex(s).ok_or_else(bad_profile);
    let mut fs = hex(&prof.fs_header)?;
    if fs.len() != 0x200 || prof.segs.is_empty() || prof.subs.is_empty() {
        return Err(bad_profile());
    }
    let level = |i: usize| (u64_at(&fs, 0x18 + 24 * i), u64_at(&fs, 0x20 + 24 * i));
    let ((old5, size5), (old6, size6)) = (level(4), level(5));
    let kept = kept_steps(prof, new, size6);
    let gone = size6.div_ceil(STEP) - kept.iter().map(|r| r.end - r.start).sum::<u64>();
    // the number of a kept step among the kept ones
    let step = |s: u64| -> u64 {
        kept.iter()
            .take_while(|r| r.start <= s)
            .map(|r| r.end.min(s) - r.start)
            .sum()
    };

    // the front part of the image: header, new files, tables
    let mut front = vec![0; DATA as usize];
    let mut listing: Files = prof
        .files
        .iter()
        .map(|(p, _, n)| (p.clone(), (0, *n)))
        .collect();
    for (p, b) in new {
        pad_to(&mut front, 16);
        listing.insert(p.clone(), (front.len() as u64 - DATA, b.len() as u64));
        front.extend(b);
    }
    check_folders(&listing)?;
    pad_to(&mut front, 16);
    // the size of the tables depends only on the names
    let tables = romfs::tables(&listing, 0, 0).1.len() as u64;
    let shift = align(front.len() as u64 + tables, STEP);
    for (p, o, n) in &prof.files {
        if !new.contains_key(p) {
            let at = prof.data_at + o;
            // an empty file may stand where nothing is left
            let at = if *n == 0 {
                DATA
            } else {
                shift + step(at / STEP) * STEP + at % STEP
            };
            listing.insert(p.clone(), (at - DATA, *n));
        }
    }
    let (head, body) = romfs::tables(&listing, front.len() as u64, DATA);
    put(&mut front, 0, &head);
    front.extend(body);
    front.resize(shift as usize, 0);

    // checksums: new ones for the front, the official ones behind them
    let leaves = hash_blocks(&front);
    let mut l4 = hash_blocks(&leaves);
    let official = hex(&prof.level4)?;
    let hashes = official.as_chunks::<32>().0;
    for r in &kept {
        // an incomplete last step is not in the list
        let all = hashes.len() as u64;
        l4.extend(hashes[r.start.min(all) as usize..r.end.min(all) as usize].as_flattened());
    }
    let last = hex(&prof.last_leaf)?;
    if !last.is_empty() {
        l4.extend(hash_blocks(&last));
    }
    let levels = ivfc_upper(l4, 3);
    let mut starts = [0; 6];
    let mut at = 0u64;
    let sizes = levels.iter().map(|l| l.len() as u64).chain([
        leaves.len() as u64 + size5 - gone * BLOCK,
        shift + size6 - gone * STEP,
    ]);
    for (i, n) in sizes.enumerate() {
        put(&mut fs, 0x18 + 24 * i, &at.to_le_bytes());
        put(&mut fs, 0x20 + 24 * i, &n.to_le_bytes());
        starts[i] = at;
        at = align(at + n, BLOCK);
    }
    let (new5, new6) = (starts[4], starts[5]);
    put(&mut fs, 0xc8, &sha(&levels[0]));

    // the mapping: new data where something changed, the official data everywhere else
    let old: Vec<Seg> = prof
        .segs
        .iter()
        .map(|&(virt, phys, p)| Seg {
            virt,
            phys,
            patch: p != 0,
        })
        .collect();
    let mut data = Vec::new();
    let mut add = |virt: u64, parts: &[&[u8]]| {
        pad_to(&mut data, 16);
        let phys = prof.keep + data.len() as u64;
        parts.iter().for_each(|b| data.extend(*b));
        Seg {
            virt,
            phys,
            patch: true,
        }
    };
    let cut = size6 & !15;
    let mut segs = vec![add(0, &[&levels.concat(), &leaves])];
    for r in &kept {
        let (at, end) = (r.start * BLOCK, (r.end * BLOCK).min(size5));
        let to = new5 + leaves.len() as u64 + step(r.start) * BLOCK;
        segs.extend(moved(&old, old5 + at, end - at, to));
    }
    segs.push(add(new6, &[&front]));
    drop(front);
    for r in &kept {
        let (at, end) = (r.start * STEP, (r.end * STEP).min(cut));
        let to = new6 + shift + step(r.start) * STEP;
        segs.extend(moved(&old, old6 + at, end - at, to));
    }
    let (cut, size6) = (cut - gone * STEP, size6 - gone * STEP);
    let mut end = new6 + shift + size6;
    if cut < size6 {
        let mut last = hex(&prof.end)?;
        last.resize(16, 0);
        segs.push(add(new6 + shift + cut, &[&last]));
        end = new6 + shift + cut + 16;
    }
    pad_to(&mut data, BLOCK as usize);
    if !segs.is_sorted_by(|a, b| a.virt < b.virt) {
        return Err(bad_profile());
    }
    let dropped = unused(&segs, end, prof.keep);
    for s in segs.iter_mut().filter(|s| s.patch) {
        s.phys -= dropped_before(&dropped, s.phys);
    }
    let keep = prof.keep - dropped_before(&dropped, prof.keep);
    // what moves up is encrypted anew, like the new data
    let renewed = dropped.first().map_or(prof.keep, |d| d.0);
    let generation = prof.generation + 1;
    let mut subs: Vec<Sub> = prof
        .subs
        .iter()
        .filter(|s| s.0 < renewed)
        .map(|&(offset, generation)| Sub { offset, generation })
        .collect();
    subs.push(Sub {
        offset: renewed,
        generation,
    });

    let segs_at = keep + data.len() as u64;
    let seg_table = write_segs(&segs, end);
    let subs_at = segs_at + seg_table.len() as u64;
    let sub_table = write_subs(&subs, subs_at);
    for (pos, at, table, count) in [
        (0x100, segs_at, &seg_table, segs.len()),
        (0x120, subs_at, &sub_table, subs.len()),
    ] {
        put(&mut fs, pos, &at.to_le_bytes());
        put(&mut fs, pos + 8, &(table.len() as u64).to_le_bytes());
        put(&mut fs, pos + 0x18, &(count as u32).to_le_bytes());
    }
    put(&mut fs, 0x140, &generation.to_le_bytes());
    Ok(Section {
        data,
        segs: seg_table,
        subs: sub_table,
        header: fs,
        dropped,
    })
}

fn check_code(code: &[(u32, Vec<u8>)]) -> Res<()> {
    let mut sorted: Vec<_> = code
        .iter()
        .map(|(a, b)| (*a, *a as u64 + b.len() as u64))
        .collect();
    sorted.sort();
    match sorted.windows(2).find(|w| w[0].1 > w[1].0 as u64) {
        Some(w) => Err(Error::CodeOverlap(w[1].0)),
        None => Ok(()),
    }
}

impl Format {
    /// Writes a patch file for the update that `profile` describes, without that update or
    /// any keys.
    ///
    /// Fails with [`Error::CodeOverlap`] or [`Error::BadPath`] if the changes contradict each
    /// other. Whether the code changes lie inside of `main` is found when the patch is applied.
    pub fn create(&self, profile: &Profile, changes: &Changes, out: &Path) -> Res<Info> {
        check_code(&changes.code)?;
        check_paths(&changes.romfs)?;
        let mut overlays = Vec::new();
        let mut contents: Vec<&[u8]> = Vec::new();
        for (part, files) in [
            ("control", &changes.control),
            ("legal", &changes.legal),
            ("manual", &changes.manual),
        ] {
            check_paths(files)?;
            check_folders(&files.keys().map(|p| (p.clone(), (0, 0))).collect())?;
            for (p, b) in files {
                overlays.push((part.to_string(), p.clone(), b.len()));
                contents.push(b);
            }
        }
        let rom = romfs_section(profile, &changes.romfs)?;
        let info = Info {
            version: changes.version.clone(),
            game: changes.game.clone(),
            update_name: changes.update_name.clone(),
            meta_version: changes.meta_version,
            program_id: profile.program_id.clone(),
            build_id: profile.build_id.clone(),
            code: changes.code.iter().map(|(a, b)| (*a, hex(b))).collect(),
            romfs_header: hex(&rom.header),
            data: rom.data.len(),
            segs: rom.segs.len(),
            subs: rom.subs.len(),
            overlays,
            dropped: rom.dropped,
        };
        let json = serde_json::to_vec(&info).unwrap();
        let mut f = BufWriter::new(std::fs::File::create(out).map_err(file(out))?);
        let written = (|| {
            f.write_all(&self.magic)?;
            let mut z = GzEncoder::new(&mut f, Compression::default());
            let flag = if info.dropped.is_empty() { 0 } else { DROPS };
            z.write_all(&(json.len() as u64 + flag).to_le_bytes())?;
            for b in [&json, &rom.data, &rom.segs, &rom.subs] {
                z.write_all(b)?;
            }
            for b in contents {
                z.write_all(b)?;
            }
            z.finish()?;
            f.flush()
        })();
        if let Err(e) = written {
            let _ = std::fs::remove_file(out);
            return Err(Error::Write(e));
        }
        Ok(info)
    }
}
