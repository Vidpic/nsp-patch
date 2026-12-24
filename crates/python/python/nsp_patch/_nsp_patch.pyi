"""The native module, for the package itself. Use `nsp_patch` instead."""

from collections.abc import Callable, Mapping, Sequence
from os import PathLike

__all__ = [
    "PatchError",
    "create_profile",
    "verify",
    "create",
    "read_info",
    "nacp_to_json",
    "nacp_from_json",
    "check",
    "apply",
]

_Path = str | PathLike[str]
_Files = Mapping[str, bytes]
_Info = tuple[str, str, str, int, str, str]

class PatchError(ValueError): ...

def create_profile(base: _Path, update: _Path, keys: _Path, out: _Path) -> None: ...
def verify(base: _Path, update: _Path, keys: _Path) -> int: ...
def create(
    out: _Path,
    magic: bytes,
    profile: _Path,
    version: str,
    game: str,
    update_name: str,
    meta_version: int,
    code: Sequence[tuple[int, bytes]],
    romfs: _Files,
    control: _Files,
    legal: _Files,
    manual: _Files,
) -> _Info: ...
def read_info(patch: _Path, magic: bytes) -> _Info: ...
def nacp_to_json(data: bytes) -> str: ...
def nacp_from_json(text: str, version: str) -> bytes: ...
def check(patch: _Path, magic: bytes, update: _Path, keys: _Path) -> None: ...
def apply(
    patch: _Path,
    magic: bytes,
    update: _Path,
    keys: _Path,
    out: _Path,
    progress: Callable[[int, int], object] | None,
) -> None: ...
