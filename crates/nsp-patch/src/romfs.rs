//! RomFS tables: read the file list, change it, write the tables again.
use crate::error::*;
use crate::util::*;
use std::collections::BTreeMap;

pub const HEADER: usize = 0x50;

/// path -> (offset in the data area, size)
pub type Files = BTreeMap<String, (u64, u64)>;

/// `read(offset, len)` reads from the image. Returns the files and the start of the data area.
pub fn list(mut read: impl FnMut(u64, usize) -> Res<Vec<u8>>) -> Res<(Files, u64)> {
    let h = read(0, HEADER)?;
    if u64_at(&h, 0) != HEADER as u64 {
        return Err(Error::Damaged("RomFS"));
    }
    let dirs = read(u64_at(&h, 0x18), u64_at(&h, 0x20) as usize)?;
    let files = read(u64_at(&h, 0x38), u64_at(&h, 0x40) as usize)?;
    // an entry of a table: the fixed part and the name behind it
    let entry = |t: &[u8], o: u32, fixed: u64| -> Res<(Vec<u8>, String)> {
        let head = piece(t, o as u64, fixed, "RomFS")?.to_vec();
        let name = piece(
            t,
            o as u64 + fixed,
            u32_at(&head, fixed as usize - 4) as u64,
            "RomFS",
        )?;
        Ok((head, String::from_utf8_lossy(name).into_owned()))
    };
    // damaged links could form a circle
    let mut left = 2 * (dirs.len() / 0x18) + files.len() / 0x20;
    let mut count = || {
        left = left.checked_sub(1).ok_or(Error::Damaged("RomFS"))?;
        Ok(())
    };
    let mut out = Files::new();
    let mut todo = vec![(0, String::new())];
    while let Some((d, path)) = todo.pop() {
        count()?;
        let (dir, _) = entry(&dirs, d, 0x18)?;
        let mut c = u32_at(&dir, 8);
        while c != u32::MAX {
            count()?;
            let (e, name) = entry(&dirs, c, 0x18)?;
            todo.push((c, format!("{path}{name}/")));
            c = u32_at(&e, 4);
        }
        let mut f = u32_at(&dir, 0xc);
        while f != u32::MAX {
            count()?;
            let (e, name) = entry(&files, f, 0x20)?;
            out.insert(format!("{path}{name}"), (u64_at(&e, 8), u64_at(&e, 0x10)));
            f = u32_at(&e, 4);
        }
    }
    Ok((out, u64_at(&h, 0x48)))
}

fn hash_count(n: usize) -> usize {
    if n < 3 {
        return 3;
    }
    if n < 19 {
        return n | 1;
    }
    let mut c = n;
    while [2, 3, 5, 7, 11, 13, 17]
        .iter()
        .any(|p| c.is_multiple_of(*p))
    {
        c += 1;
    }
    c
}

fn name_hash(parent: u32, name: &str) -> u32 {
    name.bytes()
        .fold(parent ^ 123456789, |h, b| h.rotate_right(5) ^ b as u32)
}

/// Header plus tables for `files`. The tables go to `at` in the image, the data area starts at `data`.
pub fn tables(files: &Files, at: u64, data: u64) -> (Vec<u8>, Vec<u8>) {
    // every directory with its parts, root first; BTreeMap order keeps siblings sorted
    let mut dirs: BTreeMap<String, u32> = BTreeMap::from([(String::new(), 0)]);
    for p in files.keys() {
        for (i, _) in p.match_indices('/') {
            dirs.insert(p[..=i].to_string(), 0);
        }
    }
    let split = |p: &str| {
        let q = p.trim_end_matches('/');
        let i = q.rfind('/').map_or(0, |i| i + 1);
        (q[..i].to_string(), q[i..].to_string())
    };
    let mut off = 0u32;
    for (p, o) in dirs.iter_mut() {
        *o = off;
        off += 0x18 + split(p).1.len().next_multiple_of(4) as u32;
    }
    let mut dt = vec![0u8; off as usize];
    let mut fo = 0u32;
    let mut place = Vec::new();
    for p in files.keys() {
        place.push(fo);
        fo += 0x20 + split(p).1.len().next_multiple_of(4) as u32;
    }
    let mut ft = vec![0u8; fo as usize];
    let none = u32::MAX.to_le_bytes();
    let mut dh = vec![0xffu8; hash_count(dirs.len()) * 4];
    let mut fh = vec![0xffu8; hash_count(files.len()) * 4];
    let mut last_dir: BTreeMap<u32, u32> = BTreeMap::new();
    let mut last_file: BTreeMap<u32, u32> = BTreeMap::new();
    for (p, &o) in &dirs {
        let (parent, name) = split(p);
        let po = dirs[&parent];
        let b = o as usize;
        put(&mut dt, b, &po.to_le_bytes());
        for k in [4, 8, 0xc] {
            put(&mut dt, b + k, &none);
        }
        put(&mut dt, b + 0x14, &(name.len() as u32).to_le_bytes());
        put(&mut dt, b + 0x18, name.as_bytes());
        if !p.is_empty() {
            match last_dir.insert(po, o) {
                Some(prev) => put(&mut dt, prev as usize + 4, &o.to_le_bytes()),
                None => put(&mut dt, po as usize + 8, &o.to_le_bytes()),
            }
        }
        let slot = name_hash(po, &name) as usize % (dh.len() / 4) * 4;
        let next = u32_at(&dh, slot);
        put(&mut dt, b + 0x10, &next.to_le_bytes());
        put(&mut dh, slot, &o.to_le_bytes());
    }
    for ((p, &(doff, size)), &o) in files.iter().zip(&place) {
        let (parent, name) = split(p);
        let po = dirs[&parent];
        let b = o as usize;
        put(&mut ft, b, &po.to_le_bytes());
        put(&mut ft, b + 4, &none);
        put(&mut ft, b + 8, &doff.to_le_bytes());
        put(&mut ft, b + 0x10, &size.to_le_bytes());
        put(&mut ft, b + 0x1c, &(name.len() as u32).to_le_bytes());
        put(&mut ft, b + 0x20, name.as_bytes());
        match last_file.insert(po, o) {
            Some(prev) => put(&mut ft, prev as usize + 4, &o.to_le_bytes()),
            None => put(&mut dt, po as usize + 0xc, &o.to_le_bytes()),
        }
        let slot = name_hash(po, &name) as usize % (fh.len() / 4) * 4;
        let next = u32_at(&fh, slot);
        put(&mut ft, b + 0x18, &next.to_le_bytes());
        put(&mut fh, slot, &o.to_le_bytes());
    }
    let mut head = (HEADER as u64).to_le_bytes().to_vec();
    let mut body = Vec::new();
    for t in [dh, dt, fh, ft] {
        head.extend((at + body.len() as u64).to_le_bytes());
        head.extend((t.len() as u64).to_le_bytes());
        body.extend(t);
    }
    head.extend(data.to_le_bytes());
    (head, body)
}

/// A complete small image from file contents.
pub fn build(contents: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut files = Files::new();
    let mut data = Vec::new();
    for (p, c) in contents {
        pad_to(&mut data, 16);
        files.insert(p.clone(), (data.len() as u64, c.len() as u64));
        data.extend(c);
    }
    let at = align(0x200 + data.len() as u64, 16);
    let (mut out, body) = tables(&files, at, 0x200);
    out.resize(0x200, 0);
    out.extend(data);
    out.resize(at as usize, 0);
    out.extend(body);
    out
}

/// All files of a small image.
pub fn unpack(image: &[u8]) -> Res<BTreeMap<String, Vec<u8>>> {
    let get = |o: u64, n: usize| piece(image, o, n as u64, "RomFS").map(<[u8]>::to_vec);
    let (files, data) = list(get)?;
    files
        .into_iter()
        .map(|(p, (o, n))| Ok((p, get(data.saturating_add(o), n as usize)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn build_and_unpack() {
        let mut m = BTreeMap::new();
        for p in ["a.txt", "b/c.txt", "b/d/e.bin", "b.x/f", "z", "ü/ö"] {
            m.insert(p.to_string(), p.repeat(40).into_bytes());
        }
        assert_eq!(unpack(&build(&m)).unwrap(), m);
    }
}
