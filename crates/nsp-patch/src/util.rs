//! Small helpers: little-endian access, keys and AES modes.
use crate::error::*;
use aes::Aes128;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit, KeyIvInit, StreamCipher};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;

pub fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
pub fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
pub fn put(b: &mut [u8], o: usize, v: &[u8]) {
    b[o..o + v.len()].copy_from_slice(v);
}
/// `n` bytes from `o`, or an error naming the part that is too short.
pub fn piece<'a>(b: &'a [u8], o: u64, n: u64, what: &'static str) -> Res<&'a [u8]> {
    let end = o
        .checked_add(n)
        .filter(|e| *e <= b.len() as u64)
        .ok_or(Error::Damaged(what))?;
    Ok(&b[o as usize..end as usize])
}
pub fn align(v: u64, a: u64) -> u64 {
    v.div_ceil(a) * a
}
pub fn pad_to(v: &mut Vec<u8>, a: usize) {
    v.resize(v.len().div_ceil(a) * a, 0);
}
pub fn sha(b: &[u8]) -> [u8; 32] {
    Sha256::digest(b).into()
}
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// The keys of a console, read from a `prod.keys` file.
pub struct Keys(HashMap<String, Vec<u8>>);

impl Keys {
    /// Reads lines like `header_key = 00ff…`. Other lines are skipped, so a file without
    /// any keys loads, too; [`Keys::get`] and [`Nsp::check_keys`](crate::Nsp::check_keys)
    /// tell whether the right ones are there.
    pub fn load(path: &Path) -> Res<Keys> {
        let text = std::fs::read(path).map_err(file(path))?;
        let text = String::from_utf8_lossy(&text);
        let map = text
            .lines()
            .filter_map(|l| l.split_once('='))
            .filter_map(|(k, v)| Some((k.trim().to_lowercase(), unhex(v.trim())?)))
            .collect();
        Ok(Keys(map))
    }
    /// The key called `name`, which is lowercase. Fails with [`Error::KeyMissing`] if it is
    /// not in the file or does not have `N` bytes.
    pub fn get<const N: usize>(&self, name: &str) -> Res<[u8; N]> {
        self.0
            .get(name)
            .and_then(|v| v.as_slice().try_into().ok())
            .ok_or_else(|| Error::KeyMissing(name.into()))
    }
}

pub fn ecb(key: &[u8; 16], data: &mut [u8], encrypt: bool) {
    let c = Aes128::new(key.into());
    for b in data.as_chunks_mut::<16>().0 {
        let b = b.into();
        if encrypt {
            c.encrypt_block(b)
        } else {
            c.decrypt_block(b)
        }
    }
}

/// AES-XTS over 0x200 byte sectors with the big-endian sector number NCA headers use.
pub fn xts(key: &[u8; 32], data: &mut [u8], encrypt: bool) {
    let c = Aes128::new(key[..16].try_into().unwrap());
    let t = Aes128::new(key[16..].try_into().unwrap());
    for (n, sector) in data.as_chunks_mut::<0x200>().0.iter_mut().enumerate() {
        let mut tw = (n as u128).to_be_bytes();
        t.encrypt_block((&mut tw).into());
        let mut tw = u128::from_le_bytes(tw);
        for b in sector.as_chunks_mut::<16>().0 {
            let x = u128::from_le_bytes(*b) ^ tw;
            b.copy_from_slice(&x.to_le_bytes());
            let g = (&mut *b).into();
            if encrypt {
                c.encrypt_block(g)
            } else {
                c.decrypt_block(g)
            }
            let x = u128::from_le_bytes(*b) ^ tw;
            b.copy_from_slice(&x.to_le_bytes());
            tw = (tw << 1) ^ if tw >> 127 != 0 { 0x87 } else { 0 };
        }
    }
}

/// NCA section encryption. `offset` counts from the start of the NCA, any alignment.
pub fn ctr(key: &[u8; 16], secure: u32, generation: u32, offset: u64, data: &mut [u8]) {
    let mut iv = [0u8; 16];
    iv[..4].copy_from_slice(&secure.to_be_bytes());
    iv[4..8].copy_from_slice(&generation.to_be_bytes());
    iv[8..].copy_from_slice(&(offset >> 4).to_be_bytes());
    let mut c = ctr::Ctr128BE::<Aes128>::new(key.into(), &iv.into());
    let skip = (offset & 15) as usize;
    c.apply_keystream(&mut [0u8; 16][..skip]);
    c.apply_keystream(data);
}
