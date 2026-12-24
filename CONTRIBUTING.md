# Contributing

## Checks

CI runs these on every pull request:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps
cargo test --workspace --all-features
cargo +1.89 check -p nsp-patch    # the `rust-version` in Cargo.toml

python3 -m venv .venv
.venv/bin/pip install maturin==1.17.0 pytest mypy ruff==0.17.8
.venv/bin/ruff check crates/python
.venv/bin/ruff format --check crates/python
.venv/bin/maturin develop -m crates/python/Cargo.toml
.venv/bin/python -m pytest -rs crates/python/tests
.venv/bin/python -m mypy --strict crates/python/python crates/python/tests
.venv/bin/python -m mypy.stubtest nsp_patch._nsp_patch
```

The tests patch a tiny made-up update with invented keys. `cargo test` also writes it to
`target/test-update` for the Python tests. Never commit game files or real keys.

## Workflows

`.github/workflows/actions.lock` holds the commit of every action. After a change to
a `uses:` line, update it with `gh actions-lock`
(`gh extension install github/gh-actions-lock`). Dependabot does this itself.

## Releases

1. In `CHANGELOG.md`, put the date in the heading of the new version.
2. Set the version in `Cargo.toml` under `[workspace.package]` and
   `[workspace.dependencies]`, run `cargo check` to update `Cargo.lock`, and merge to
   `main`.
3. Tag that commit `v<version>` and push the tag.

`publish.yml` waits for CI on that commit, publishes the crate to crates.io and the
wheels to PyPI, and makes a GitHub release. It refuses a tag that is not on `main`,
differs from the workspace version or has no dated changelog entry. A published version
number cannot be used again.
