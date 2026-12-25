//! Patches a tiny made-up update. Its keys are invented, nothing here comes from a game.
use crate::bktr::*;
use crate::error::*;
use crate::nca::*;
use crate::romfs;
use crate::util::*;
use crate::{Changes, Format, Keys, Profile, profile, verify};
use flate2::{Compression, write::GzEncoder};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

const FORMAT: Format = Format {
    magic: *b"TESTPAT1",
    extension: "test",
};
const HEADER_KEY: [u8; 32] = [0x11; 32];
const AREA_KEY: [u8; 16] = [0x22; 16];
const TITLE_KEK: [u8; 16] = [0x33; 16];
const KEY: [u8; 16] = [0x44; 16];
const RIGHTS: [u8; 16] = [0x55, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
const BUILD: [u8; 20] = [0xab; 20];

/// A folder of its own for each test, removed at the end.
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("nsp-patch-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn file(&self, name: &str, b: &[u8]) -> PathBuf {
        std::fs::write(self.0.join(name), b).unwrap();
        self.0.join(name)
    }
    fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        v.sort();
        v
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn noise(n: usize, seed: u32) -> Vec<u8> {
    (0..n as u32)
        .map(|i| (i.wrapping_mul(2654435761).wrapping_add(seed) >> 13) as u8)
        .collect()
}

fn keys(dir: &Dir) -> Keys {
    let text = format!(
        "header_key = {}\nkey_area_key_application_00 = {}\ntitlekek_00={}\n",
        hex(&HEADER_KEY),
        hex(&AREA_KEY),
        hex(&TITLE_KEK)
    );
    Keys::load(&dir.file("prod.keys", text.as_bytes())).unwrap()
}

fn fs(enc: u8) -> Vec<u8> {
    let mut f = vec![0; 0x200];
    f[4] = enc;
    put(&mut f, 0x140, &7u32.to_le_bytes());
    put(&mut f, 0x144, &9u32.to_le_bytes());
    f
}

fn pfs(files: &[(&str, &[u8])]) -> Vec<u8> {
    let names: Vec<_> = files
        .iter()
        .map(|(n, b)| (n.to_string(), b.len() as u64))
        .collect();
    [
        pfs0_header(&names, 0x20),
        files.iter().map(|f| f.1).collect::<Vec<_>>().concat(),
    ]
    .concat()
}

/// `sections` as (index in the header, fs header, data), in the order they are stored.
fn nca(kind: u8, sections: Vec<(usize, Vec<u8>, Vec<u8>)>, rights: bool, keys: &Keys) -> Vec<u8> {
    let mut h = vec![0; 0xc00];
    put(&mut h, 0x200, b"NCA3");
    h[0x205] = kind;
    put(&mut h, 0x210, &0x1234u64.to_le_bytes());
    if rights {
        put(&mut h, 0x230, &RIGHTS);
    } else {
        let mut area = [0; 0x40];
        area[0x20..0x30].copy_from_slice(&KEY);
        ecb(&AREA_KEY, &mut area, true);
        put(&mut h, 0x300, &area);
    }
    let mut body = Vec::new();
    let mut table = vec![(0, 0); sections.len()];
    for (i, fs, mut data) in sections {
        pad_to(&mut data, 0x200);
        let start = 0xc00 + body.len() as u64;
        put(&mut h, 0x400 + 0x200 * i, &fs);
        ctr(&KEY, 9, 7, start, &mut data);
        body.extend(data);
        table[i] = (start, 0xc00 + body.len() as u64);
    }
    seal(&mut h, &table, 0xc00 + body.len() as u64, keys).unwrap();
    [h, body].concat()
}

fn text() -> Vec<u8> {
    vec![0x5a; 0x1000]
}

/// A program with a compressed text segment and two stored ones.
fn nso() -> Vec<u8> {
    let mut h = vec![0; 0x100];
    put(&mut h, 0, b"NSO0");
    put(&mut h, 12, &1u32.to_le_bytes());
    put(&mut h, 0x40, &BUILD);
    let packed = lz4_flex::block::compress(&text());
    put(&mut h, 0x60, &(packed.len() as u32).to_le_bytes());
    let mut out = Vec::new();
    for (k, (plain, stored)) in [
        (text(), packed),
        (noise(0x300, 1), noise(0x300, 1)),
        (noise(0x80, 2), noise(0x80, 2)),
    ]
    .into_iter()
    .enumerate()
    {
        put(
            &mut h,
            0x10 + 16 * k,
            &(0x100 + out.len() as u32).to_le_bytes(),
        );
        put(&mut h, 0x14 + 16 * k, &(0x1000 * k as u32).to_le_bytes());
        put(&mut h, 0x18 + 16 * k, &(plain.len() as u32).to_le_bytes());
        put(&mut h, 0xa0 + 32 * k, &sha(&plain));
        out.extend(stored);
    }
    [h, out].concat()
}

struct Update {
    base: Vec<u8>,
    nsp: Vec<u8>,
    /// the update's romfs data without the tables
    rom: Vec<u8>,
    program: String,
    rom_header: Vec<u8>,
    /// where the Program NCA starts in the NSP
    program_at: usize,
}

/// The files of the game before the patch.
fn official() -> BTreeMap<String, Vec<u8>> {
    BTreeMap::from([
        ("big.bin".into(), noise(0x9007, 6)),
        ("text/a.txt".into(), b"official a".to_vec()),
        ("text/b.txt".into(), b"official b".to_vec()),
        ("z/empty".into(), vec![]),
    ])
}

fn update(keys: &Keys) -> Update {
    update_of(&official(), 0x3210, None, keys)
}

/// `files` up to `half` of the image are in the update, the rest in the base game. From
/// `renewed` on the romfs section has another generation, if given.
fn update_of(
    files: &BTreeMap<String, Vec<u8>>,
    half: usize,
    renewed: Option<u64>,
    keys: &Keys,
) -> Update {
    let hashed = |data: Vec<u8>| {
        let mut f = fs(3);
        put(&mut f, 0x28, &0x1000u32.to_le_bytes());
        put(&mut f, 0x40, &0x200u64.to_le_bytes());
        let body = hashed_pfs(&mut f, &data, 0x1000);
        (0, f, body)
    };
    let image = romfs::build(files);
    let levels = ivfc_levels(hash_blocks(&image));
    let mut rom_header = fs(4);
    set_ivfc(&mut rom_header, &levels, image.len() as u64);
    let mut whole = [levels.concat(), image].concat();
    pad_to(&mut whole, 16);
    let half = levels.concat().len() + half;
    let mut rom = whole[..half].to_vec();
    pad_to(&mut rom, 0x4000);
    let segs = [
        Seg {
            virt: 0,
            phys: 0,
            patch: true,
        },
        Seg {
            virt: half as u64,
            phys: 0x800,
            patch: false,
        },
    ];
    let segs_at = rom.len() as u64;
    let segs = write_segs(&segs, whole.len() as u64);
    let subs_at = segs_at + segs.len() as u64;
    let mut subs = vec![Sub {
        offset: 0,
        generation: 7,
    }];
    subs.extend(renewed.map(|offset| Sub {
        offset,
        generation: 5,
    }));
    let sub_count = subs.len() as u32;
    let subs = write_subs(&subs, subs_at);
    for (pos, at, table, count) in [
        (0x100, segs_at, &segs, 2u32),
        (0x120, subs_at, &subs, sub_count),
    ] {
        put(&mut rom_header, pos, &at.to_le_bytes());
        put(
            &mut rom_header,
            pos + 8,
            &(table.len() as u64).to_le_bytes(),
        );
        put(&mut rom_header, pos + 0x10, b"BKTR");
        put(&mut rom_header, pos + 0x18, &count.to_le_bytes());
    }
    let old = [noise(0x800, 5), whole[half..].to_vec()].concat();
    let base = nca(
        PROGRAM,
        vec![(1, fs(3), old), hashed(pfs(&[("main", b"old")]))],
        false,
        keys,
    );
    let base = pfs(&[("base.nca", &base)]);

    let mut data = [&rom[..], &segs].concat();
    if let Some(at) = renewed {
        // `nca` encrypts all with generation 7, which this takes back
        let part = &mut data[at as usize..];
        ctr(&KEY, 9, 7, 0xc00 + at, part);
        ctr(&KEY, 9, 5, 0xc00 + at, part);
    }
    let rom_section = (1, rom_header.clone(), [data, subs].concat());
    let program = nca(
        PROGRAM,
        vec![
            rom_section,
            hashed(pfs(&[("main", &nso()), ("main.npdm", b"npdm")])),
        ],
        true,
        keys,
    );

    let files = BTreeMap::from([
        ("a.dat".into(), b"old a".to_vec()),
        ("dir/b.dat".into(), b"old b".to_vec()),
    ]);
    let image = romfs::build(&files);
    let levels = ivfc_levels(hash_blocks(&image));
    let mut f = fs(3);
    set_ivfc(&mut f, &levels, image.len() as u64);
    let control = nca(
        CONTROL,
        vec![(0, f, [levels.concat(), image].concat())],
        false,
        keys,
    );

    let mut cnmt = vec![0; 0x20 + 0x10 + 2 * 0x38 + 0x20];
    put(&mut cnmt, 0xe, &0x10u16.to_le_bytes());
    let meta = nca(
        META,
        vec![hashed(pfs(&[("Patch.cnmt", &cnmt)]))],
        false,
        keys,
    );

    let mut tik = vec![0; 0x2c0];
    let mut k = KEY;
    ecb(&TITLE_KEK, &mut k, true);
    put(&mut tik, 0x180, &k);
    put(&mut tik, 0x2a0, &RIGHTS);

    let id = |b: &[u8]| hex(&sha(b)[..16]);
    let names = [
        format!("{}.nca", id(&program)),
        format!("{}.nca", id(&control)),
        format!("{}.cnmt.nca", id(&meta)),
        "x.tik".into(),
    ];
    let nsp = pfs(&[
        (&names[0], &program),
        (&names[1], &control),
        (&names[2], &meta),
        (&names[3], &tik),
    ]);
    let program_at = pfs0_entries(&nsp).unwrap()[0].offset as usize;
    Update {
        base,
        nsp,
        rom,
        program: id(&program),
        rom_header,
        program_at,
    }
}

const CODE: [u8; 4] = [1, 2, 3, 4];
const OVERLAY: &[u8] = b"new content of b";

fn patch(u: &Update, program: &str) -> Vec<u8> {
    let mut header = u.rom_header.clone();
    put(&mut header, 0x140, &8u32.to_le_bytes());
    let info = serde_json::json!({
        "version": "1.0", "game": "Test", "update_name": "2.0", "meta_version": 99,
        "program_id": program, "build_id": hex(&BUILD), "code": [[0x10, hex(&CODE)]],
        "romfs_header": hex(&header), "data": 0x5000, "segs": 0x100, "subs": 0x80,
        "overlays": [["control", "dir/b.dat", OVERLAY.len()]],
    })
    .to_string();
    let mut z = GzEncoder::new(FORMAT.magic.to_vec(), Compression::fast());
    z.write_all(&(info.len() as u64).to_le_bytes()).unwrap();
    z.write_all(info.as_bytes()).unwrap();
    z.write_all(&noise(0x5180, 4)).unwrap();
    z.write_all(OVERLAY).unwrap();
    z.finish().unwrap()
}

/// Everything a run needs, with the file names it leaves in the folder.
struct Case {
    dir: Dir,
    keys: Keys,
    update: Update,
}
impl Case {
    fn new(name: &str) -> Case {
        let dir = Dir::new(name);
        let keys = keys(&dir);
        let update = update(&keys);
        dir.file("update.nsp", &update.nsp);
        dir.file("p.test", &patch(&update, &update.program));
        Case { dir, keys, update }
    }
    fn path(&self, name: &str) -> PathBuf {
        self.dir.0.join(name)
    }
    fn run(&self, target: &Path) -> Res<()> {
        let p = FORMAT.open(&self.path("p.test"))?;
        p.apply(&self.path("update.nsp"), &self.keys, target, &mut |_, _| {
            Ok(())
        })
    }
    fn error(&self) -> Error {
        let e = self.run(&self.path("new.nsp")).unwrap_err();
        assert_eq!(
            self.dir.names(),
            ["p.test", "prod.keys", "update.nsp"],
            "left behind after: {e}"
        );
        e
    }
}

#[test]
fn applies_a_patch() {
    let c = Case::new("apply");
    FORMAT
        .open(&c.path("p.test"))
        .unwrap()
        .check(&c.path("update.nsp"), &c.keys)
        .unwrap();
    c.run(&c.path("new.nsp")).unwrap();
    assert_eq!(
        c.dir.names(),
        ["new.nsp", "p.test", "prod.keys", "update.nsp"]
    );

    let nsp = Nsp::open(&c.path("new.nsp")).unwrap();
    for e in nsp.entries.iter().filter(|e| e.name.ends_with(".nca")) {
        assert_eq!(e.name[..32], hex(&sha(&nsp.whole(e).unwrap())[..16]));
    }
    let ncas = nsp.ncas(&c.keys).unwrap();
    let get = |kind| ncas.iter().find(|n| n.kind() == kind).unwrap();
    for n in &ncas {
        for i in 0..if n.kind() == PROGRAM { 2 } else { 1 } {
            assert_eq!(
                n.header[0x280 + 32 * i..0x2a0 + 32 * i],
                sha(fs_header(&n.header, i))
            );
        }
    }

    // code: only the changed bytes differ
    let p = get(PROGRAM);
    let exefs = crate::apply::inner_pfs(fs_header(&p.header, 0), &p.plain(0).unwrap()).unwrap();
    let main = pfs0_entries(&exefs)
        .unwrap()
        .into_iter()
        .find(|e| e.name == "main")
        .unwrap();
    let main = &exefs[main.offset as usize..][..main.size as usize];
    let mut want = text();
    put(&mut want, 0x10, &CODE);
    let at = u32_at(main, 0x10) as usize;
    assert_eq!(main[at..at + 0x1000], want);
    assert_eq!(main[0xa0..0xc0], sha(&want));

    // romfs: the official data stays, the new data follows under a new generation
    let s = p.section(1);
    let (mut old, mut new) = (vec![0; c.update.rom.len()], vec![0; 0x5180]);
    p.read_gen(s, 7, 0, &mut old).unwrap();
    p.read_gen(s, 8, c.update.rom.len() as u64, &mut new)
        .unwrap();
    assert!(old == c.update.rom && new == noise(0x5180, 4));

    let n = get(CONTROL);
    let at = u64_at(fs_header(&n.header, 0), 0x18 + 24 * 5) as usize;
    let len = u64_at(fs_header(&n.header, 0), 0x20 + 24 * 5) as usize;
    let files = romfs::unpack(&n.plain(0).unwrap()[at..at + len]).unwrap();
    assert_eq!(files["a.dat"], b"old a");
    assert_eq!(files["dir/b.dat"], OVERLAY);

    let m = get(META);
    let m = crate::apply::inner_pfs(fs_header(&m.header, 0), &m.plain(0).unwrap()).unwrap();
    let cnmt = &m[pfs0_entries(&m).unwrap()[0].offset as usize..];
    assert_eq!((u32_at(cnmt, 8), cnmt[0x10]), (99, 2));
    for i in 0..2 {
        let hash = &cnmt[0x30 + 0x38 * i..][..32];
        assert!(
            nsp.entries
                .iter()
                .any(|e| e.name == format!("{}.nca", hex(&hash[..16])))
        );
    }
}

/// The whole way: profile, patch, new update, then every checksum and every file.
#[test]
fn creates_a_patch() {
    let c = Case::new("create");
    let base = c.dir.file("base.nsp", &c.update.base);
    let (old, new) = (c.path("update.nsp"), c.path("new.nsp"));
    assert_eq!(verify(&base, &old, &c.keys).unwrap().files, 4);
    assert!(profile::files(&base, &old, &c.keys).unwrap() == official());
    Profile::new(&base, &old, &c.keys)
        .unwrap()
        .save(&c.path("profile"))
        .unwrap();
    let profile = Profile::load(&c.path("profile")).unwrap();

    let changes = Changes {
        version: "1.1".into(),
        game: "Test".into(),
        update_name: "2.0".into(),
        meta_version: 99,
        code: vec![(0x10, CODE.to_vec()), (0x14, vec![5])],
        // one file replaced, one new next to it, one in a new folder
        romfs: BTreeMap::from([
            ("text/a.txt".into(), b"a longer text than before".to_vec()),
            ("text/new.txt".into(), noise(0x4321, 8)),
            ("a/b/c".into(), vec![]),
        ]),
        control: BTreeMap::from([("dir/b.dat".into(), OVERLAY.to_vec())]),
        ..Default::default()
    };
    let info = FORMAT
        .create(&profile, &changes, &c.path("p.test"))
        .unwrap();
    assert_eq!((info.version.as_str(), info.overlays.len()), ("1.1", 1));
    c.run(&new).unwrap();
    assert_eq!(verify(&base, &new, &c.keys).unwrap().files, 6);
    let mut want = official();
    want.extend(changes.romfs.clone());
    assert!(profile::files(&base, &new, &c.keys).unwrap() == want);

    // a patch without new files works, too
    FORMAT
        .create(&profile, &Changes::default(), &c.path("p.test"))
        .unwrap();
    c.run(&new).unwrap();
    verify(&base, &new, &c.keys).unwrap();
    assert!(profile::files(&base, &new, &c.keys).unwrap() == official());

    // a changed byte in the new data
    let mut b = std::fs::read(&new).unwrap();
    let at = b.len() / 2;
    b[at] ^= 1;
    let bad = c.dir.file("bad.nsp", &b);
    assert!(matches!(
        verify(&base, &bad, &c.keys),
        Err(Error::BadRange(..))
    ));

    let fails = |changes: Changes| {
        FORMAT
            .create(&profile, &changes, &c.path("bad.test"))
            .unwrap_err()
    };
    let code = vec![(0x14, vec![1]), (0x10, vec![0; 5])];
    assert!(matches!(
        fails(Changes {
            code,
            ..Default::default()
        }),
        Error::CodeOverlap(0x14)
    ));
    for path in ["", "/a", "a/", "a//b", "../a", "text", "big.bin/x"] {
        let romfs = BTreeMap::from([(path.to_string(), vec![1])]);
        assert!(
            matches!(
                fails(Changes {
                    romfs,
                    ..Default::default()
                }),
                Error::BadPath(_)
            ),
            "{path}"
        );
    }
    assert!(!c.path("bad.test").exists());
}

/// Replaced files leave the update in steps of 8 MB, wherever they are stored.
#[test]
fn leaves_out_what_was_replaced() {
    const MB: usize = 1 << 20;
    let dir = Dir::new("drop");
    let keys = keys(&dir);
    let files: BTreeMap<String, Vec<u8>> = [
        ("a", 3 * MB + 5),
        ("b", 27 * MB + 1),
        ("c", 9 * MB),
        ("d", 0),
        ("e", 18 * MB),
        ("f", 100),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (p, n))| (p.to_string(), noise(n, 1000 * i as u32)))
    .collect();
    // the base game starts within `e`, the other generation within `c`
    let u = update_of(&files, 45 * MB + 0x3210, Some(33 * MB as u64), &keys);
    let base = dir.file("base.nsp", &u.base);
    let old = dir.file("update.nsp", &u.nsp);
    let profile = Profile::new(&base, &old, &keys).unwrap();
    let (p, new) = (dir.0.join("p.test"), dir.0.join("new.nsp"));

    let run = |names: &[&str]| {
        let romfs: BTreeMap<_, _> = names
            .iter()
            .map(|n| (n.to_string(), format!("new {n}").into_bytes()))
            .collect();
        let changes = Changes {
            romfs: romfs.clone(),
            ..Default::default()
        };
        let info = FORMAT.create(&profile, &changes, &p).unwrap();
        let mut last = (0, 0);
        FORMAT
            .open(&p)
            .unwrap()
            .apply(&old, &keys, &new, &mut |done, total| {
                assert!(done >= last.0 && done <= total);
                last = (done, total);
                Ok(())
            })
            .unwrap();
        assert_eq!(last.0, last.1);
        verify(&base, &new, &keys).unwrap();
        let mut want = files.clone();
        want.extend(romfs);
        assert!(
            profile::files(&base, &new, &keys).unwrap() == want,
            "{names:?}"
        );
        let nsp = Nsp::open(&new).unwrap();
        for e in nsp.entries.iter().filter(|e| e.name.ends_with(".nca")) {
            assert_eq!(e.name[..32], hex(&sha(&nsp.whole(e).unwrap())[..16]));
        }
        let gone: u64 = info.dropped.iter().map(|d| d.1 - d.0).sum();
        // the new front of the image takes a step of its own
        let size = std::fs::metadata(&new).unwrap().len() + gone;
        assert!(size.abs_diff(u.nsp.len() as u64 + 8 * MB as u64) < 1 << 20);
        gone / MB as u64
    };
    assert_eq!(run(&["f"]), 0);
    assert_eq!(run(&["b"]), 16);
    assert_eq!(run(&["b", "c"]), 24);
    assert_eq!(run(&["a", "b", "c"]), 32);
    // most of `e` is in the base game
    assert_eq!(run(&["a", "e"]), 5);
    assert_eq!(run(&["a", "b", "c", "e", "f"]), 45);

    // version 0.1 reads the length as larger than any description
    let b = std::fs::read(&p).unwrap();
    let mut z = flate2::read::GzDecoder::new(&b[8..]);
    let mut n = [0; 8];
    std::io::Read::read_exact(&mut z, &mut n).unwrap();
    assert!(u64::from_le_bytes(n) > 64 << 20);
}

#[test]
fn refuses_newer_and_impossible_patches() {
    let c = Case::new("newer");
    let write = |n: u64, json: &str| {
        let mut z = GzEncoder::new(FORMAT.magic.to_vec(), Compression::fast());
        z.write_all(&n.to_le_bytes()).unwrap();
        z.write_all(json.as_bytes()).unwrap();
        z.write_all(&noise(0x5180, 4)).unwrap();
        z.write_all(OVERLAY).unwrap();
        c.dir.file("p.test", &z.finish().unwrap());
    };
    write(2 << 32, "");
    assert!(matches!(c.error(), Error::PatchTooNew));
    let info = FORMAT
        .open(&c.dir.file("p.test", &patch(&c.update, &c.update.program)))
        .unwrap()
        .info;
    for dropped in [
        vec![(8, 32)],
        vec![(32, 32)],
        vec![(64, 32)],
        vec![(32, 64), (48, 96)],
        vec![(0, 1 << 40)],
        vec![(u64::MAX - 15, 16)],
    ] {
        let json = serde_json::to_string(&crate::Info {
            dropped,
            ..info.clone()
        })
        .unwrap();
        write((1 << 32) + json.len() as u64, &json);
        assert!(matches!(c.error(), Error::PatchDamaged), "{json}");
    }
}

/// The Python tests use the same update (`crates/python/tests`).
#[test]
fn saves_the_update_for_python() {
    let c = Case::new("python");
    let to = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-update");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::write(to.join("base.nsp"), &c.update.base).unwrap();
    for name in ["update.nsp", "prod.keys"] {
        std::fs::copy(c.path(name), to.join(name)).unwrap();
    }
}

#[test]
fn stops_when_told_to() {
    let c = Case::new("cancel");
    let p = FORMAT.open(&c.path("p.test")).unwrap();
    let e = p.apply(
        &c.path("update.nsp"),
        &c.keys,
        &c.path("new.nsp"),
        &mut |_, _| Err(Error::Cancelled),
    );
    assert!(matches!(e, Err(Error::Cancelled)));
    assert_eq!(c.dir.names(), ["p.test", "prod.keys", "update.nsp"]);
}

#[test]
fn never_replaces_the_update() {
    let c = Case::new("same");
    assert!(matches!(c.run(&c.path("update.nsp")), Err(Error::SameFile)));
    assert!(std::fs::read(c.path("update.nsp")).unwrap() == c.update.nsp);
}

#[test]
fn refuses_other_updates_and_keys() {
    let mut c = Case::new("wrong");
    c.dir.file("p.test", &patch(&c.update, "00"));
    assert!(matches!(c.error(), Error::WrongUpdate { .. }));
    c.dir.file("p.test", b"something else");
    assert!(matches!(c.error(), Error::NotPatch(_)));
    c.dir.file("p.test", &patch(&c.update, &c.update.program));

    // one changed byte in the data that is only copied
    let mut bad = c.update.nsp.clone();
    bad[c.update.program_at + 0x2000] ^= 1;
    c.dir.file("update.nsp", &bad);
    assert!(matches!(c.error(), Error::UpdateModified));

    c.dir.file("update.nsp", &c.update.nsp);
    let k = c.dir.file(
        "prod.keys",
        format!("header_key = {}", "00".repeat(32)).as_bytes(),
    );
    c.keys = Keys::load(&k).unwrap();
    assert!(matches!(c.error(), Error::WrongKeys));
    c.keys = Keys::load(&c.dir.file("prod.keys", b"")).unwrap();
    assert!(matches!(c.error(), Error::KeyMissing(_)));
}

#[test]
fn reports_cut_files() {
    let c = Case::new("cut");
    let n = c.update.nsp.len();
    for len in (0..n).step_by(n / 20).chain([n - 1]) {
        c.dir.file("update.nsp", &c.update.nsp[..len]);
        assert!(matches!(c.error(), Error::NotNsp(_) | Error::NspTruncated));
    }
    c.dir.file("update.nsp", &c.update.nsp);
    let p = patch(&c.update, &c.update.program);
    for len in (8..p.len()).step_by(p.len() / 20) {
        c.dir.file("p.test", &p[..len]);
        assert!(matches!(c.error(), Error::PatchDamaged));
    }
}

/// Damaged headers may give any error or even work, but must not panic.
#[test]
fn survives_damaged_headers() {
    let c = Case::new("damaged");
    let header = c.update.program_at;
    let mut plain = c.update.nsp[header..header + 0xc00].to_vec();
    xts(&HEADER_KEY, &mut plain, false);
    let try_it = |nsp: &[u8]| {
        c.dir.file("update.nsp", nsp);
        let _ = c.run(&c.path("new.nsp"));
    };
    for at in 0..header {
        let mut b = c.update.nsp.clone();
        b[at] ^= 0xff;
        try_it(&b);
    }
    // section table, both fs headers
    for at in (0x240..0x260).chain(0x400..0x550).chain(0x600..0x750) {
        let mut h = plain.clone();
        h[at] ^= 0xff;
        xts(&HEADER_KEY, &mut h, true);
        let mut b = c.update.nsp.clone();
        put(&mut b, header, &h);
        try_it(&b);
    }
}

#[test]
fn survives_damaged_romfs() {
    let files = BTreeMap::from([
        ("a".to_string(), vec![1; 40]),
        ("b/c".into(), vec![2; 9]),
        ("b/d/e".into(), vec![]),
    ]);
    let image = romfs::build(&files);
    for at in 0..image.len() {
        for bit in [1, 0x80, 0xff] {
            let mut b = image.clone();
            b[at] ^= bit;
            let _ = romfs::unpack(&b);
        }
    }
}
