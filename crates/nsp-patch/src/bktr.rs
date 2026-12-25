//! BKTR: the two tables that lay an update over the base game.
use crate::error::*;
use crate::util::*;

const NODE: usize = 0x4000;

/// `virt..` comes from `phys..` of the base game (`patch == false`) or of the update.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seg {
    pub virt: u64,
    pub phys: u64,
    pub patch: bool,
}

/// From `offset` on the update is encrypted with this generation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sub {
    pub offset: u64,
    pub generation: u32,
}

/// How much of `dropped`, which is in order, lies before `at`.
pub fn dropped_before(dropped: &[(u64, u64)], at: u64) -> u64 {
    dropped
        .iter()
        .take_while(|d| d.0 < at)
        .map(|d| d.1.min(at) - d.0)
        .sum()
}

fn buckets(t: &[u8], entry: usize, count: usize) -> Res<(Vec<&[u8]>, u64)> {
    let bad = || Error::Damaged("BKTR table");
    if t.len() < NODE * 2 {
        return Err(bad());
    }
    let (n, end) = (u32_at(t, 4) as usize, u64_at(t, 8));
    if n > (NODE - 16) / 8 || t.len() < NODE * (1 + n) {
        return Err(bad());
    }
    let mut out = Vec::new();
    for b in t[NODE..].chunks(NODE).take(n) {
        let c = u32_at(b, 4) as usize;
        if 16 + c * entry > NODE {
            return Err(bad());
        }
        out.extend(b[16..16 + c * entry].chunks(entry));
    }
    if out.len() != count {
        Err(bad())
    } else {
        Ok((out, end))
    }
}

pub fn read_segs(t: &[u8], count: usize) -> Res<(Vec<Seg>, u64)> {
    let (e, end) = buckets(t, 20, count)?;
    Ok((
        e.iter()
            .map(|e| Seg {
                virt: u64_at(e, 0),
                phys: u64_at(e, 8),
                patch: u32_at(e, 16) != 0,
            })
            .collect(),
        end,
    ))
}

pub fn read_subs(t: &[u8], count: usize) -> Res<(Vec<Sub>, u64)> {
    let (e, end) = buckets(t, 16, count)?;
    Ok((
        e.iter()
            .map(|e| Sub {
                offset: u64_at(e, 0),
                generation: u32_at(e, 12),
            })
            .collect(),
        end,
    ))
}

/// An index block, then blocks of entries. Each entry starts with its offset.
fn table(entries: &[Vec<u8>], end: u64) -> Vec<u8> {
    let sets: Vec<_> = entries.chunks((NODE - 16) / entries[0].len()).collect();
    let mut out = [0u32.to_le_bytes(), (sets.len() as u32).to_le_bytes()].concat();
    out.extend(end.to_le_bytes());
    sets.iter().for_each(|s| out.extend(&s[0][..8]));
    pad_to(&mut out, NODE);
    for (i, s) in sets.iter().enumerate() {
        out.extend((i as u32).to_le_bytes());
        out.extend((s.len() as u32).to_le_bytes());
        match sets.get(i + 1) {
            Some(next) => out.extend(&next[0][..8]),
            None => out.extend(end.to_le_bytes()),
        }
        s.iter().for_each(|e| out.extend(e));
        pad_to(&mut out, NODE);
    }
    out
}

pub fn write_segs(segs: &[Seg], end: u64) -> Vec<u8> {
    let entry = |s: &Seg| {
        [
            &s.virt.to_le_bytes()[..],
            &s.phys.to_le_bytes(),
            &(s.patch as u32).to_le_bytes(),
        ]
        .concat()
    };
    table(&segs.iter().map(entry).collect::<Vec<_>>(), end)
}

pub fn write_subs(subs: &[Sub], end: u64) -> Vec<u8> {
    let entry = |s: &Sub| {
        [
            &s.offset.to_le_bytes()[..],
            &[0; 4],
            &s.generation.to_le_bytes(),
        ]
        .concat()
    };
    table(&subs.iter().map(entry).collect::<Vec<_>>(), end)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn write_and_read() {
        for n in [1, 818, 819, 3000] {
            let segs: Vec<_> = (0..n)
                .map(|i| Seg {
                    virt: i * 32,
                    phys: i * 7,
                    patch: i % 3 == 0,
                })
                .collect();
            assert_eq!(
                read_segs(&write_segs(&segs, n * 32), n as usize).unwrap(),
                (segs, n * 32)
            );
            let subs: Vec<_> = (0..n)
                .map(|i| Sub {
                    offset: i * 16,
                    generation: i as u32,
                })
                .collect();
            assert_eq!(
                read_subs(&write_subs(&subs, n * 16), n as usize).unwrap(),
                (subs, n * 16)
            );
        }
    }
}
