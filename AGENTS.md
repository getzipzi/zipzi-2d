# Working in this repository

Start at the repository root. Consult the affected crate's README and local
instructions as needed. See [crate ownership](MONOREPO.md) and [docs](docs/README.md).

Update internal APIs and callers together. Avoid aliases, fallbacks and migrations
for retired APIs or settings. Preserve compatibility at file import/export boundaries.

## Native .zipzi files

- Read every version in [PROTECTED_DOCUMENT_VERSIONS](crates/zipzi-project/tests/function_native.rs).
  Write only the last one. Never remove a version without explicit user authorization.
- Real project use establishes protection, even before release. Register unlisted
  formats in use before changing them. Skip abandoned experiments.
- Keep the version for compatible changes. Revise private drafts in place.
  Bump once if either reader would reject files, reinterpret values or lose data
  on save. Never reuse an assigned number for an incompatible layout.
- For a bump, document the incompatibility in [FORMAT.md](crates/zipzi-project/FORMAT.md),
  update the codec, append the version and freeze a representative fixture.
  Never overwrite older fixtures. Test open, save and reopen without changing originals.

```sh
cargo test --locked -p zipzi-project --test function_native --test native_compatibility
```

## Development

Use Rust 1.100.1+, uv 0.10.7+ and CPython 3.14. Run `uv sync --locked` for setup.
Use the root workspace and lockfiles. When adding or moving crates, update
`tools/workspace/package-domains.json` and run
`uv run --locked python tools/workspace/cargo_domain.py --check`.

- Repository tools use `uv run --locked python`. Launch the Editor with
  `uv run --locked python tools/dev.py editor run` (also `reload`, `stop`, `watch`).
- [SDK scripts](docs/references/dev-python.md) use `./tools/dev-python <script>`
  or `uv run --locked python tools/dev.py python <script>`. Keep scratch files in
  `target/python/scratch/` or a temporary directory. Restart changed Connected hosts.

## Tests

Start with the smallest relevant [test suite](tools/README.md#test-coverage).
Use `cargo test --locked -p <crate> --lib <filter>` or `--test <target> <filter>`.
For SDK and Editor tests use `./tools/test-sdk.sh` or `./tools/test-editor.sh`
with a mode and filter. Clear `ZIPZI_DEV_SESSION_DIR` before direct Editor Cargo tests.

For continuous edits, reuse the existing preview. Exercise the real UI in
[`headless_tests::ui_performance`](docs/references/ui-performance.md). Verify
start, consecutive moves, release, cancellation and Undo for document edits.
Moves must update the candidate, display and affected controls without unrelated
projection rebuilds or whole-editor notifications.
