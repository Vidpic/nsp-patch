"""Create and apply patches for official updates of Switch games.

A patch holds only the changes. Applied to the player's own update (NSP), it gives a
new update that replaces the official one.

- `create_profile` describes an official update once. The profile holds no game content
  and no keys.
- `create` builds a patch from a profile and the changes. It needs no NSP and no keys.
- `apply` writes the patched update, `check` tells beforehand whether a patch fits.
- `verify` checks every checksum of an update.

`magic` are the 8 bytes a patch file starts with. Every project picks its own.

Damaged or wrong files raise `PatchError`, files that cannot be opened `OSError`.
"""

from collections.abc import Callable, Iterable, Mapping
from dataclasses import dataclass
from os import PathLike

from . import _nsp_patch
from ._nsp_patch import PatchError

__all__ = [
    "Info",
    "PatchError",
    "apply",
    "check",
    "create",
    "create_profile",
    "read_info",
    "verify",
]

Path = str | PathLike[str]
Files = Mapping[str, bytes]


@dataclass(frozen=True)
class Info:
    """What a patch says about itself."""

    version: str
    """Version of the patch."""
    game: str
    update_name: str
    """Version of the official update the patch is for."""
    meta_version: int
    """Internal version of the finished update."""
    program_id: str
    """Content id of the official program."""
    build_id: str
    """Build id of the official `main`."""


def create_profile(base: Path, update: Path, keys: Path, out: Path) -> None:
    """Describes an official update in `out` (compressed JSON).

    `base` is the NSP of the game itself, `keys` a `prod.keys` file.
    """
    _nsp_patch.create_profile(base, update, keys, out)


def create(
    out: Path,
    *,
    magic: bytes,
    profile: Path,
    version: str,
    game: str,
    update_name: str,
    meta_version: int,
    romfs: Files | None = None,
    code: Iterable[tuple[int, bytes]] = (),
    control: Files | None = None,
    legal: Files | None = None,
    manual: Files | None = None,
) -> Info:
    """Writes a patch file.

    - `version`, `game`, `update_name`: shown to players, see `Info`.
    - `meta_version`: internal version of the finished update, such as `15 << 16`. It has
      to be above the official one, so that consoles install it.
    - `romfs`: new or changed files of the game, by path.
    - `code`: address in memory and new bytes for `main`.
    - `control`, `legal`, `manual`: files to replace in the icon and name data, the legal
      information and the manual. If the update stores only differences to the base
      game's manual, `manual` has to be complete.
    """
    files = [dict(f or {}) for f in (romfs, control, legal, manual)]
    return Info(
        *_nsp_patch.create(
            out, magic, profile, version, game, update_name, meta_version, list(code), *files
        )
    )


def read_info(patch: Path, *, magic: bytes) -> Info:
    """What the patch is for. Does not read the changes themselves."""
    return Info(*_nsp_patch.read_info(patch, magic))


def check(patch: Path, update: Path, keys: Path, *, magic: bytes) -> None:
    """Raises `PatchError` if the patch is not for this update.

    Quick, because it does not read the update whole; `apply` does.
    """
    _nsp_patch.check(patch, magic, update, keys)


def apply(
    patch: Path,
    update: Path,
    keys: Path,
    out: Path,
    *,
    magic: bytes,
    progress: Callable[[int, int], object] | None = None,
) -> None:
    """Writes the patched update to `out`, replacing a file that is there.

    `progress` is called with the bytes done and in total. An exception it raises stops
    the work and is passed on. After any error, nothing is left behind.
    """
    _nsp_patch.apply(patch, magic, update, keys, out, progress)


def verify(base: Path, update: Path, keys: Path) -> int:
    """Checks every checksum of an update's files, official or patched.

    Returns the number of files. Raises `PatchError` if something is wrong.
    """
    return _nsp_patch.verify(base, update, keys)
