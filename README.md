<h1 align="center">nsp-patch</h1>

<p align="center">
  Create and apply patches for <b>official updates of Switch games</b>,<br>
  from Rust and Python
</p>

<p align="center">
  <a href="https://crates.io/crates/nsp-patch"><img alt="crates.io: nsp-patch" src="https://img.shields.io/badge/crates.io-nsp--patch-e43716?style=flat-square&logo=rust&logoColor=white"></a>
  <a href="https://pypi.org/project/nsp-patch/"><img alt="PyPI: nsp-patch" src="https://img.shields.io/badge/PyPI-nsp--patch-3775a9?style=flat-square&logo=pypi&logoColor=white"></a>
  <a href="https://docs.rs/nsp-patch"><img alt="docs.rs: nsp-patch" src="https://img.shields.io/badge/docs.rs-nsp--patch-1f6feb?style=flat-square&logo=docsdotrs&logoColor=white"></a>
  <a href="https://github.com/Vidpic/nsp-patch/blob/main/LICENSE"><img alt="license: MIT" src="https://img.shields.io/badge/license-MIT-22c55e?style=flat-square"></a>
</p>

A mod or translation is published as a small patch file. Players apply it to their own
copy of the official update (NSP) and get a new update that replaces the official one.

- changes files, code (`main`), name, icons, legal information and manual
- a patch holds only the changes, no game files and no keys
- building a patch needs neither the game nor keys, so it also works in public CI
- checks the official update completely while patching it
- cleans up after errors and can be stopped at any time

You need the `prod.keys` of your own console to apply a patch. This project does not
include or provide keys.

## Python

```sh
pip install nsp-patch
```

```python
import nsp_patch

MAGIC = b"MYPATCH1"  # 8 bytes of your choice, every project has its own

# once per official update; the profile can be published with the project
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

## Rust

```sh
cargo add nsp-patch
```

```rust,no_run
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

Creating a patch is shown in the [documentation](https://docs.rs/nsp-patch).

## Limits

- The update must contain one program and store its files as differences to the base
  game (BKTR), and its ticket must not be bound to a console. Anything else is refused.
- The new update has no valid signature. A console needs Atmosphère and signature
  patches to install it.
- Tested with one real game so far.

## License

[MIT](https://github.com/Vidpic/nsp-patch/blob/main/LICENSE). Checks and releases:
[CONTRIBUTING.md](https://github.com/Vidpic/nsp-patch/blob/main/CONTRIBUTING.md).
[Changelog](https://github.com/Vidpic/nsp-patch/blob/main/CHANGELOG.md).
Not affiliated with Nintendo.
