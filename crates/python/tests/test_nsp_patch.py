"""Uses the made-up update that `cargo test` writes to target/test-update."""

from pathlib import Path

import nsp_patch
import pytest
from nsp_patch import nacp

MAGIC = b"PYTHONPA"
UPDATE = Path(__file__).parents[3] / "target/test-update"


@pytest.fixture
def folder(tmp_path: Path) -> Path:
    if not (UPDATE / "update.nsp").exists():
        pytest.fail("run `cargo test` first, it writes the update for these tests")
    for name in ("base.nsp", "update.nsp", "prod.keys"):
        (tmp_path / name).write_bytes((UPDATE / name).read_bytes())
    nsp_patch.create_profile(
        tmp_path / "base.nsp", tmp_path / "update.nsp", tmp_path / "prod.keys", tmp_path / "profile"
    )
    return tmp_path


def create(folder: Path, romfs: dict[str, bytes], code: list[tuple[int, bytes]]) -> nsp_patch.Info:
    return nsp_patch.create(
        folder / "p.patch",
        magic=MAGIC,
        profile=folder / "profile",
        version="1.0",
        game="Spiel für Tests",
        update_name="2.0",
        meta_version=99,
        romfs=romfs,
        code=code,
        control={"a.dat": b"new"},
    )


def test_create_and_apply(folder: Path) -> None:
    info = create(folder, {"text/a.txt": b"new", "more/b": bytes(99999)}, [(0x10, b"\1\2")])
    assert (info.version, info.game, info.meta_version) == ("1.0", "Spiel für Tests", 99)
    patch, keys, new = folder / "p.patch", folder / "prod.keys", folder / "new.nsp"
    assert nsp_patch.read_info(patch, magic=MAGIC) == info
    nsp_patch.check(patch, folder / "update.nsp", keys, magic=MAGIC)

    seen: list[tuple[int, int]] = []
    nsp_patch.apply(
        str(patch),
        folder / "update.nsp",
        keys,
        new,
        magic=MAGIC,
        progress=lambda done, total: seen.append((done, total)),
    )
    assert seen[-1][0] == seen[-1][1] > 0
    before = nsp_patch.verify(folder / "base.nsp", folder / "update.nsp", keys)
    assert nsp_patch.verify(folder / "base.nsp", new, keys) == before + 1


def test_progress_can_stop(folder: Path) -> None:
    create(folder, {}, [])

    def stop(done: int, total: int) -> None:
        raise KeyError("enough")

    before = sorted(folder.iterdir())
    with pytest.raises(KeyError, match="enough"):
        nsp_patch.apply(
            folder / "p.patch",
            folder / "update.nsp",
            folder / "prod.keys",
            folder / "new.nsp",
            magic=MAGIC,
            progress=stop,
        )
    assert sorted(folder.iterdir()) == before


def test_errors(folder: Path) -> None:
    create(folder, {}, [])
    with pytest.raises(nsp_patch.PatchError, match="not a patch file"):
        nsp_patch.read_info(folder / "p.patch", magic=b"OTHERPAT")
    with pytest.raises(FileNotFoundError) as e:
        nsp_patch.read_info(folder / "missing", magic=MAGIC)
    assert e.value.filename == str(folder / "missing")
    with pytest.raises(ValueError):
        nsp_patch.read_info(folder / "p.patch", magic=b"short")
    with pytest.raises(nsp_patch.PatchError, match="not an NSP"):
        nsp_patch.check(folder / "p.patch", folder / "prod.keys", folder / "prod.keys", magic=MAGIC)
    with pytest.raises(nsp_patch.PatchError, match="overlap"):
        create(folder, {}, [(0x10, b"\1\2"), (0x11, b"\1")])
    with pytest.raises(nsp_patch.PatchError, match="path"):
        create(folder, {"../a": b""}, [])


def test_nacp() -> None:
    text = """{
      // the name
      "titles": {"all": {"name": "Spiel für alle", "publisher": "Ich"}},
      "display_version": "2.0|{version}"
    }"""
    data = nacp.from_json(text, "1.5")
    readable = nacp.to_json(data)
    assert '"display_version": "2.0|1.5"' in readable and "Spiel für alle" in readable
    assert nacp.from_json(readable) == data
    with pytest.raises(nsp_patch.PatchError, match="unknown setting colour"):
        nacp.from_json(text.replace("display_version", "colour"))
