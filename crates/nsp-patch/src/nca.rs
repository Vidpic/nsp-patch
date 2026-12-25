//! NSP and NCA containers: opening, reading and building.
use crate::bktr::{Sub, read_subs};
use crate::error::*;
use crate::util::*;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

pub const PROGRAM: u8 = 0;
pub const META: u8 = 1;
pub const CONTROL: u8 = 2;
pub const MANUAL: u8 = 3;

pub struct Entry {
    pub name: String,
    pub offset: u64,
    pub size: u64,
}

/// An opened NSP file, such as a game or an update.
pub struct Nsp {
    pub(crate) file: File,
    pub(crate) entries: Vec<Entry>,
}

/// Parses a PFS0 header; the offsets returned count from the start of the PFS0.
pub fn pfs0_entries(b: &[u8]) -> Option<Vec<Entry>> {
    if b.len() < 16 || &b[..4] != b"PFS0" {
        return None;
    }
    let (n, names) = (u32_at(b, 4) as usize, u32_at(b, 8) as usize);
    let table = 16 + n.checked_mul(24)?;
    let base = table.checked_add(names)?;
    if b.len() < base {
        return None;
    }
    (0..n)
        .map(|i| {
            let e = 16 + 24 * i;
            let s = b[table..base].get(u32_at(b, e + 16) as usize..)?;
            let name = String::from_utf8(s[..s.iter().position(|c| *c == 0)?].to_vec()).ok()?;
            Some(Entry {
                name,
                offset: u64_at(b, e).checked_add(base as u64)?,
                size: u64_at(b, e + 8),
            })
        })
        .collect()
}

pub fn pfs0_header(files: &[(String, u64)], pad: usize) -> Vec<u8> {
    let mut names = Vec::new();
    let mut table = Vec::new();
    let mut off = 0u64;
    for (name, size) in files {
        table.extend(off.to_le_bytes());
        table.extend(size.to_le_bytes());
        table.extend((names.len() as u32).to_le_bytes());
        table.extend([0; 4]);
        names.extend(name.as_bytes());
        names.push(0);
        off += size;
    }
    let total = (16 + table.len() + names.len()).div_ceil(pad) * pad;
    names.resize(total - 16 - table.len(), 0);
    let mut h = b"PFS0".to_vec();
    h.extend((files.len() as u32).to_le_bytes());
    h.extend((names.len() as u32).to_le_bytes());
    h.extend([0; 4]);
    h.extend(table);
    h.extend(names);
    h
}

impl Nsp {
    /// Reads the list of contents, for which no keys are needed. Fails with
    /// [`Error::NotNsp`] for other files and with [`Error::NspTruncated`] if the end is missing.
    pub fn open(path: &Path) -> Res<Nsp> {
        let mut file = File::open(path).map_err(file(path))?;
        let mut head = vec![0; 0x10000];
        let mut n = 0;
        while n < head.len() {
            match file.read(&mut head[n..]).map_err(Error::Read)? {
                0 => break,
                k => n += k,
            }
        }
        let entries = pfs0_entries(&head[..n]).ok_or_else(|| Error::NotNsp(path.into()))?;
        // checked here, so that nobody reads gigabytes before the end turns out to be missing
        let len = file.metadata().map_err(Error::Read)?.len();
        if entries
            .iter()
            .any(|e| e.offset.checked_add(e.size).is_none_or(|end| end > len))
        {
            return Err(Error::NspTruncated);
        }
        Ok(Nsp { file, entries })
    }
    /// Do these keys open the file? Fails with [`Error::KeyMissing`] or [`Error::WrongKeys`]
    /// if not.
    pub fn check_keys(&self, keys: &Keys) -> Res<()> {
        self.ncas(keys).map(|_| ())
    }
    pub(crate) fn read(&self, offset: u64, buf: &mut [u8]) -> Res<()> {
        let mut f = &self.file;
        f.seek(SeekFrom::Start(offset)).map_err(Error::Read)?;
        f.read_exact(buf).map_err(|e| match e.kind() {
            ErrorKind::UnexpectedEof => Error::NspTruncated,
            _ => Error::Read(e),
        })
    }
    pub(crate) fn whole(&self, e: &Entry) -> Res<Vec<u8>> {
        let mut b = vec![0; e.size as usize];
        self.read(e.offset, &mut b)?;
        Ok(b)
    }
    pub(crate) fn title_key(&self, rights: &[u8], keys: &Keys) -> Res<[u8; 16]> {
        for e in self
            .entries
            .iter()
            .filter(|e| e.name.ends_with(".tik") && e.size >= 0x2b0 && e.size < 0x10000)
        {
            let t = self.whole(e)?;
            if &t[0x2a0..0x2b0] != rights {
                continue;
            }
            if t[0x281] != 0 {
                return Err(Error::TicketPersonal);
            }
            let mut k: [u8; 16] = t[0x180..0x190].try_into().unwrap();
            let rev = rights[15].saturating_sub(1);
            ecb(&keys.get(&format!("titlekek_{rev:02x}"))?, &mut k, false);
            return Ok(k);
        }
        Err(Error::TicketMissing)
    }
    pub(crate) fn ncas(&self, keys: &Keys) -> Res<Vec<Nca<'_>>> {
        self.entries
            .iter()
            .filter(|e| e.name.ends_with(".nca"))
            .map(|e| Nca::open(self, e, keys))
            .collect()
    }
}

pub struct Nca<'a> {
    pub nsp: &'a Nsp,
    pub entry: &'a Entry,
    pub header: Vec<u8>,
    pub key: [u8; 16],
}

#[derive(Clone, Copy)]
pub struct Section {
    pub start: u64,
    pub end: u64,
    pub enc: u8,
    pub generation: u32,
    pub secure: u32,
}

pub fn fs_header(h: &[u8], i: usize) -> &[u8] {
    &h[0x400 + 0x200 * i..0x600 + 0x200 * i]
}

pub fn section(h: &[u8], i: usize) -> Section {
    let f = fs_header(h, i);
    Section {
        start: u32_at(h, 0x240 + 16 * i) as u64 * 0x200,
        end: u32_at(h, 0x244 + 16 * i) as u64 * 0x200,
        enc: f[4],
        generation: u32_at(f, 0x140),
        secure: u32_at(f, 0x144),
    }
}

impl<'a> Nca<'a> {
    pub fn open(nsp: &'a Nsp, entry: &'a Entry, keys: &Keys) -> Res<Nca<'a>> {
        let mut header = vec![0; 0xc00];
        nsp.read(entry.offset, &mut header)?;
        xts(&keys.get("header_key")?, &mut header, false);
        if &header[0x200..0x204] != b"NCA3" {
            return Err(Error::WrongKeys);
        }
        let rev = header[0x206].max(header[0x220]).saturating_sub(1);
        let key = if header[0x230..0x240].iter().any(|b| *b != 0) {
            nsp.title_key(&header[0x230..0x240], keys)?
        } else {
            let mut area: [u8; 0x40] = header[0x300..0x340].try_into().unwrap();
            ecb(
                &keys.get(&format!("key_area_key_application_{rev:02x}"))?,
                &mut area,
                false,
            );
            area[0x20..0x30].try_into().unwrap()
        };
        Ok(Nca {
            nsp,
            entry,
            header,
            key,
        })
    }
    pub fn kind(&self) -> u8 {
        self.header[0x205]
    }
    pub fn section(&self, i: usize) -> Section {
        section(&self.header, i)
    }
    /// Reads and decrypts with one generation, `offset` relative to the section.
    pub fn read_gen(&self, s: Section, generation: u32, offset: u64, buf: &mut [u8]) -> Res<()> {
        self.nsp.read(self.entry.offset + s.start + offset, buf)?;
        match s.enc {
            1 => {}
            3 | 4 => ctr(&self.key, s.secure, generation, s.start + offset, buf),
            _ => return Err(Error::Unsupported("section encryption")),
        }
        Ok(())
    }
    /// The encryption generations of an update's romfs section.
    pub fn subs(&self) -> Res<Vec<Sub>> {
        let (fs, s) = (fs_header(&self.header, 1), self.section(1));
        let mut t = vec![0; piece_len(u64_at(fs, 0x128))?];
        self.read_gen(s, s.generation, u64_at(fs, 0x120), &mut t)?;
        Ok(read_subs(&t, u32_at(fs, 0x138) as usize)?.0)
    }
    /// A whole small section without BKTR.
    pub fn plain(&self, i: usize) -> Res<Vec<u8>> {
        let s = self.section(i);
        if s.enc == 4 {
            return Err(Error::Unsupported("section stored as differences"));
        }
        if s.start > s.end || s.end > self.entry.size {
            return Err(Error::Damaged("section table"));
        }
        let mut b = vec![0; (s.end - s.start) as usize];
        self.read_gen(s, s.generation, 0, &mut b)?;
        Ok(b)
    }
}

/// The length of a table, which is never large.
fn piece_len(n: u64) -> Res<usize> {
    if n > 64 << 20 {
        return Err(Error::Damaged("section header"));
    }
    Ok(n as usize)
}

/// Seals the 0xC00 byte header: section table, hashes and size, then encrypts it.
pub fn seal(header: &mut [u8], sections: &[(u64, u64)], size: u64, keys: &Keys) -> Res<()> {
    for (i, (start, end)) in sections.iter().enumerate() {
        put(
            header,
            0x240 + 16 * i,
            &((start / 0x200) as u32).to_le_bytes(),
        );
        put(
            header,
            0x244 + 16 * i,
            &((end / 0x200) as u32).to_le_bytes(),
        );
        let h = sha(fs_header(header, i));
        put(header, 0x280 + 32 * i, &h);
    }
    put(header, 0x208, &size.to_le_bytes());
    xts(&keys.get("header_key")?, header, true);
    Ok(())
}

/// Hash tree of a romfs image. Levels 1-5 rounded to whole blocks, as in official files.
/// `leaf` is the finished level 5 (one hash per 0x4000 block of the image).
pub fn ivfc_levels(leaf: Vec<u8>) -> Vec<Vec<u8>> {
    ivfc_upper(leaf, 4)
}

/// `lowest` and the `count` levels above it, top level first.
pub fn ivfc_upper(lowest: Vec<u8>, count: usize) -> Vec<Vec<u8>> {
    let mut levels = vec![lowest];
    pad_to(&mut levels[0], 0x4000);
    for _ in 0..count {
        let mut up = hash_blocks(&levels[0]);
        pad_to(&mut up, 0x4000);
        levels.insert(0, up);
    }
    levels
}

pub fn hash_blocks(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 0x4000 * 32 + 32);
    for c in data.chunks(0x4000) {
        if c.len() == 0x4000 {
            out.extend(sha(c));
        } else {
            let mut last = c.to_vec();
            last.resize(0x4000, 0);
            out.extend(sha(&last));
        }
    }
    out
}

/// Writes level offsets, sizes and the master hash into an fs header; returns the image offset.
pub fn set_ivfc(fs: &mut [u8], levels: &[Vec<u8>], image: u64) -> u64 {
    let mut off = 0u64;
    let sizes = levels.iter().map(|l| l.len() as u64).chain([image]);
    let mut last = 0;
    for (i, size) in sizes.enumerate() {
        put(fs, 0x18 + 24 * i, &off.to_le_bytes());
        put(fs, 0x20 + 24 * i, &size.to_le_bytes());
        last = off;
        off = align(off + size, 0x4000);
    }
    let h = sha(&levels[0]);
    put(fs, 0xc8, &h);
    last
}

/// A one-section NCA with a new romfs, everything else taken from `old`.
pub fn rebuild_romfs_nca(old: &Nca, image: &[u8], keys: &Keys) -> Res<Vec<u8>> {
    let mut header = old.header.clone();
    let s = old.section(0);
    let levels = ivfc_levels(hash_blocks(image));
    set_ivfc(&mut header[0x400..0x600], &levels, image.len() as u64);
    let mut body: Vec<u8> = levels.concat();
    body.extend(image);
    finish_small(old, &mut header, s, body, keys)
}

/// A one-section NCA with a new PFS0 (the Meta NCA).
pub fn rebuild_pfs_nca(old: &Nca, pfs: &[u8], keys: &Keys) -> Res<Vec<u8>> {
    let mut header = old.header.clone();
    let s = old.section(0);
    let block = hash_block(&header)?;
    let body = hashed_pfs(&mut header[0x400..0x600], pfs, block);
    finish_small(old, &mut header, s, body, keys)
}

/// Block size of the hash table in section 0.
pub fn hash_block(header: &[u8]) -> Res<usize> {
    match u32_at(fs_header(header, 0), 0x28) {
        0 => Err(Error::Damaged("section header")),
        n => Ok(n as usize),
    }
}

/// Hash table plus PFS0, described in the fs header.
pub fn hashed_pfs(fs: &mut [u8], pfs: &[u8], block: usize) -> Vec<u8> {
    let mut table: Vec<u8> = pfs.chunks(block).flat_map(sha).collect();
    put(fs, 8, &sha(&table));
    let old_offset = u64_at(fs, 0x40);
    let offset = align(table.len() as u64, old_offset.max(0x20).min(block as u64));
    put(fs, 0x38, &(table.len() as u64).to_le_bytes());
    put(fs, 0x40, &offset.to_le_bytes());
    put(fs, 0x48, &(pfs.len() as u64).to_le_bytes());
    table.resize(offset as usize, 0);
    table.extend(pfs);
    table
}

fn finish_small(
    old: &Nca,
    header: &mut [u8],
    s: Section,
    mut body: Vec<u8>,
    keys: &Keys,
) -> Res<Vec<u8>> {
    pad_to(&mut body, 0x200);
    ctr(&old.key, s.secure, s.generation, s.start, &mut body);
    let end = s.start + body.len() as u64;
    seal(header, &[(s.start, end)], end, keys)?;
    let mut out = header.to_vec();
    out.resize(s.start as usize, 0);
    out.extend(body);
    Ok(out)
}
