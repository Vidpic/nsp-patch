"""`control.nacp` as readable text: name, publisher, version and settings of a game.

`to_json` gives JSON with a comment above every value, which can be edited and kept in a
repository. `from_json` turns it back into the file:

    from nsp_patch import nacp

    text = Path("control.nacp.jsonc").read_text(encoding="utf-8")
    control = {"control.nacp": nacp.from_json(text, "1.0.0")}  # for `nsp_patch.create`

The settings are explained on https://switchbrew.org/wiki/NACP. Those without a name here
are kept as bytes under "other", so an unedited file stays the same.
"""

from . import _nsp_patch

__all__ = ["from_json", "to_json"]


def to_json(data: bytes) -> str:
    """Reads a `control.nacp` into commented JSON.

    Raises `PatchError` if the titles are compressed, which games made for system version
    21 or later can have.
    """
    return _nsp_patch.nacp_to_json(data)


def from_json(text: str, version: str = "") -> bytes:
    """Makes a `control.nacp` from JSON, in which `//` starts a comment.

    `{version}` in a text is replaced with `version`. Settings that are left out are 0.
    Raises `PatchError`, which says what is wrong.
    """
    return _nsp_patch.nacp_from_json(text, version)
