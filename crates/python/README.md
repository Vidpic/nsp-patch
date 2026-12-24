# nsp-patch

Create and apply patches for official updates of Switch games. A patch file has only
what a mod changes; players apply it to their own copy of the update (NSP).

```sh
pip install nsp-patch
```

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

`create_profile` runs once per official update. `create` then needs neither the game nor
any keys. `verify` checks all checksums of a finished update.

The module `nsp_patch.nacp` turns `control.nacp` (name, publisher, version, settings) into
commented JSON and back.

Applying a patch takes the `prod.keys` of your own console. They are not included here.

Needs Python 3.11 or later.
