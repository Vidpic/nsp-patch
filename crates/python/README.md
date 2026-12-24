# nsp-patch

Create and apply patches for official updates of Switch games. A patch holds only the
changes; players apply it to their own copy of the update (NSP).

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

`verify` checks every checksum of an update, `check` tells quickly whether a patch fits
and `read_info` what it is for. `apply` takes a `progress` function; an exception raised
there stops the work. Damaged or wrong files raise `PatchError`.

You need the `prod.keys` of your own console. This package does not include keys.

Needs Python 3.11 or later.
