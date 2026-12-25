# Changelog

## 0.2.0 - 2026-12-25

- replaced files are left out of the new update, in steps of 8 MB; before, their old
  contents stayed in it and only took up space
- such patches need this version to be applied, 0.1 refuses them as damaged
- `Error::PatchTooNew` for patch files of a later version
- `Info::dropped`

## 0.1.0 - 2026-12-24

First release.

- create patches from the changes and a profile of the official update
- apply a patch to the official update
- verify all checksums of an update
- convert `control.nacp` to commented JSON and back
- Python package `nsp-patch`
