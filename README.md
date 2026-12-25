<h1 align="center">nsp-patch</h1>

<p align="center">
  Create and apply patches for <b>official updates of Switch games</b>:<br>
  new files, code, name, icons and manual
</p>

<p align="center">
  <a href="https://crates.io/crates/nsp-patch"><img alt="crates.io: nsp-patch" src="https://img.shields.io/badge/crates.io-nsp--patch-e43716?style=flat-square&logo=rust&logoColor=white"></a>
  <a href="https://pypi.org/project/nsp-patch/"><img alt="PyPI: nsp-patch" src="https://img.shields.io/badge/PyPI-nsp--patch-3775a9?style=flat-square&logo=pypi&logoColor=white"></a>
  <a href="LICENSE"><img alt="license: MIT" src="https://img.shields.io/badge/license-MIT-22c55e?style=flat-square"></a>
  <br>
  <a href="Cargo.toml"><img alt="Rust 1.89+" src="https://img.shields.io/badge/Rust-1.89%2B-dea584?style=flat-square&logo=rust&logoColor=white"></a>
  <a href="Cargo.toml"><img alt="edition 2024" src="https://img.shields.io/badge/edition-2024-e43716?style=flat-square&logo=rust&logoColor=white"></a>
  <a href="crates/python/"><img alt="Python 3.11+" src="https://img.shields.io/badge/Python-3.11%2B-3776ab?style=flat-square&logo=python&logoColor=white"></a>
</p>

- players patch their own copy of the update (NSP) and get a new one to install
- a patch file has only what the mod changes
- large files that the mod replaces are left out of the new update
- `control.nacp` (name, publisher, version, settings) can be edited as commented JSON
- patches are built without the game or any keys, for example in public CI
- the official update is checked against its checksums while it is patched
- after an error or a stop, no unfinished file is left behind

Applying a patch takes the `prod.keys` of your own console. They are not included here.

## Usage

Describe the official update once, build a patch from that and apply it. `MAGIC` is the
start of your patch files, 8 bytes of your choice.

Python, `pip install nsp-patch`:

```python
import nsp_patch

MAGIC = b"MYPATCH1"

nsp_patch.create_profile("base.nsp", "update.nsp", "prod.keys", "profile.json.gz")

nsp_patch.create(
    "game.mypatch",
    magic=MAGIC,
    profile="profile.json.gz",
    version="1.0.0",
    game="My Game",
    update_name="2.0.0",
    meta_version=3 << 16,  # the official update has 2 << 16
    romfs={"text/hello.txt": b"Hallo"},
    code=[(0x1234, bytes.fromhex("1f2003d5"))],
)

nsp_patch.apply("game.mypatch", "update.nsp", "prod.keys", "new.nsp", magic=MAGIC)
```

Rust, `cargo add nsp-patch`:

```rust
use nsp_patch::{Format, Keys};
use std::path::Path;

const FORMAT: Format = Format { magic: *b"MYPATCH1", extension: "mypatch" };

fn main() -> Result<(), nsp_patch::Error> {
    let patch = FORMAT.open(Path::new("game.mypatch"))?;
    let keys = Keys::load(Path::new("prod.keys"))?;
    patch.apply(Path::new("update.nsp"), &keys, Path::new("new.nsp"), &mut |done, total| {
        println!("{} %", done * 100 / total);
        Ok(())
    })
}
```

Creating a patch in Rust is shown in the [API documentation](https://docs.rs/nsp-patch).

## Limits

The update has to have exactly one program, with its files stored as differences to the
base game (BKTR), and a common ticket. Other updates give an error. So far the only game
tested is Yo-kai Watch 4.

The new update has no valid signature, so a console needs Atmosphère and signature
patches to install it.

## Tests

```sh
cargo test --workspace --all-features
```

The Python tests run separately, see [CONTRIBUTING.md](CONTRIBUTING.md).

## Documentation

- Rust API: [docs.rs](https://docs.rs/nsp-patch) or `cargo doc --open`
- Editing `control.nacp`: [`nacp`](https://docs.rs/nsp-patch/latest/nsp_patch/nacp/)
- Patch file format: [`Format`](https://docs.rs/nsp-patch/latest/nsp_patch/struct.Format.html)
- Python API: the docstrings in
  [`nsp_patch`](crates/python/python/nsp_patch/__init__.py)
- [Changelog](CHANGELOG.md)

## License

[MIT](LICENSE). Checks and releases: [CONTRIBUTING.md](CONTRIBUTING.md).

Not affiliated with Nintendo.
