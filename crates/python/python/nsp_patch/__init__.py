"""Create and apply patches for official updates of Switch games.

A patch file has only what a mod changes. Players apply it to their own copy of the
official update (NSP) and get a new update to install.

- `create_profile` describes an official update. The profile has no game content and no
  keys, so a project can publish it.
- `create` builds a patch from a profile and the changes, without the game or any keys.
- `check` tells whether a patch fits an update, `apply` writes the patched update.
- `verify` checks every checksum of an update.
- The module `nacp` edits the name, publisher and version that the HOME Menu shows.

`magic` is the start of a patch file, 8 bytes that every project picks for itself.

Damaged or wrong files raise `PatchError`. Files that cannot be opened raise `OSError`.
"""

from collections.abc import Callable, Iterable, Mapping
from dataclasses import dataclass
from os import PathLike

from . import _nsp_patch, nacp
from ._nsp_patch import PatchError

__all__ = [
    "Info",
    "PatchError",
    "apply",
    "check",
    "create",
    "create_profile",
    "nacp",
    "read_info",
    "verify",
]

Path = str | PathLike[str]
Files = Mapping[str, bytes]


@dataclass(frozen=True)
class Info:
    """The description at the start of a patch file."""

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
    - `meta_version`: internal version of the finished update, such as `15 << 16`. Consoles
      install it only if it is above that of the official update.
    - `romfs`: new or changed files of the game, by path.
    - `code`: address in memory and new bytes for `main`.
    - `control`, `legal`, `manual`: files to replace in the icons and `control.nacp` (see
      `nacp`), the legal information and the manual. Many updates store only differences to
      the manual of the base game; for those, `manual` has to be complete.
    """
    files = [dict(f or {}) for f in (romfs, control, legal, manual)]
    return Info(
        *_nsp_patch.create(
            out, magic, profile, version, game, update_name, meta_version, list(code), *files
        )
    )


def read_info(patch: Path, *, magic: bytes) -> Info:
    """Reads what a patch is for."""
    return Info(*_nsp_patch.read_info(patch, magic))


def check(patch: Path, update: Path, keys: Path, *, magic: bytes) -> None:
    """Raises `PatchError` if the patch is not for this update.

    Reads only the headers and takes no time. Changes to the contents are found by `apply`.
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
