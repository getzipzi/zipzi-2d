# Releases

The first release, `v0.1.0-alpha.1`, contains the Apple Silicon macOS Editor.
Subsequent Alpha releases use one workflow for the macOS and Windows Editors
and the Python packages. Rust crates.io publication remains separate. SDK CI
and Editor CI remain manual-only.

## Alpha versioning

Use `0.X.0-alpha.N`. Keep the patch number at zero.

- New features or breaking changes, even with fixes: increment X and reset N to 1.
- Only fixes or minor improvements: increment N.

## Version identity

`[workspace.package].version` in the root `Cargo.toml` is the release source of
truth. All owned Rust packages use that version. The release tool synchronizes
exact versions on internal path dependencies, workspace entries in `Cargo.lock`,
the Python client version and its native dependency requirement.

| Target | Example |
| --- | --- |
| Rust workspace | `0.1.0-alpha.1` |
| Git tag / GitHub prerelease | `v0.1.0-alpha.1` |
| Python `zipzi` / `zipzi-native` | `0.1.0a1` |
| App `CFBundleShortVersionString` | `0.1.0` |
| App `CFBundleVersion` | numeric workflow run number and attempt |
| App `ZipziReleaseVersion` | `0.1.0-alpha.1` |
| App `ZipziSourceRevision` | source commit SHA |

Prepare the next version from the repository root. Regenerate the Python SDK
catalog and reference so their embedded package version is synchronized:

```sh
python3 tools/packaging/release.py set 0.1.0-alpha.3
uv run --locked python crates/zipzi-python/tools/generate.py
cargo metadata --locked --offline --no-deps --format-version 1 > /dev/null
python3 tools/packaging/release.py check --tag v0.1.0-alpha.3
```

The tool also supports stable, `beta.N` and `rc.N` versions. Only Alpha tags
currently trigger Alpha publication. Project-file schemas, native ABI contracts
and IPC protocol versions are separate compatibility contracts; do not change
them merely to bump a release version.

## Release notes

Start with `## Before you update` when there are compatibility or migration
steps. State which old versions or projects are affected, including users who
skip a version. Add `## Highlights` with a short list of user-visible changes.
Use the names people see in the Editor and tell them what each change lets them
do or what it fixes. Put longer Editor and SDK details under later headings.

The warning and highlights are displayed in the Editor. Keep them within 4,096
characters combined and use headings, bullets, and emphasis. Write the file in
the language of the release audience.

## Alpha publication

The **Alpha release** workflow (`.github/workflows/release-alpha.yml`) builds
five jobs in parallel: the Apple Silicon macOS app and source archive, the
Windows x86-64 portable app, and Python packages on macOS, Windows and Linux. Standard
GitHub-hosted runners use all available CPU cores. App and Python builds cache
dependencies separately in `target/alpha-app-cargo` and `target/alpha-python-cargo`.
Relevant pushes to `main` automatically prebuild and warm default-branch caches;
tag runs can restore these caches. Python's schema exporter and acceptance host are built
together from the extracted archive with one feature resolution. Generation
checks use that compiled export, and wheels use the same release profile and a
stable base interpreter for PyO3. Python
builds rebuild wheels from their source archives and run isolated installed
Local/Connected acceptance. A collection job checks all three acceptance reports,
commit identity, wheel tags and file hashes. It selects the macOS copies of the
source archives and pure wheel and one native wheel per platform, then checks
the distribution metadata. A build manifest binds all release files to the
source commit, version and desktop update configuration. Only tag pushes publish
to GitHub and PyPI.

When that exact commit already has a successful default-branch build with all
required artifacts and the same update configuration available, the tag run
skips all five native builds. It
downloads the validated release, verifies the manifest's commit and version,
every asset hash, and the Python publication bytes, then publishes. It never
selects PR builds, other commits or incomplete builds. If no eligible build is
available, or the lookup fails, the tag run performs a complete build. A downloaded
manifest or hash mismatch fails publication. GitHub and PyPI receive the tested
bytes without repackaging. Changing update enablement, source URL or the public
key forces a new build; those settings are also checked in the build manifest.

Before the first PyPI publication:

1. Configure the GitHub Actions repository secret `PYPI_API_TOKEN` with an
   account-scoped PyPI token able to create and publish both `zipzi` and
   `zipzi-native`. Verify the account email and confirm both project names are
   available or owned by that account. The workflow uses the secret in its two
   publishing jobs, with environments `pypi-zipzi` and `pypi-zipzi-native`.
   Token-based publishing does not produce PyPI Trusted Publisher attestations.
2. Configure the two GitHub environments and their deployment protections as
   appropriate. To rotate the token, replace the existing Actions secret; never
   add a token to the repository or logs.
3. Verify Windows native desktop/GPU acceptance on a real Windows machine;
   hosted build and Python checks do not validate the complete UI experience.
   Also run the appropriate local macOS acceptance and release tooling checks.

For each release:

1. Set the version and write `docs/releases/<tag>.md`. Check both with
   `uv run --locked python tools/packaging/release.py check --tag <tag> --require-notes`,
   then review and commit the changes.
2. Push the intended release commit to `main`. Relevant source/tool changes
   automatically start **Alpha release** without publishing. Wait for it to pass
   to enable the fast tag path. For commits without a matching automatic build,
   **Actions → Alpha release → Run workflow** on `main` can prepare the same
   validated artifacts. Manual runs never publish.
3. Inspect the completed build artifacts and reports, then push an annotated
   Alpha tag matching the workspace version. For example:

   ```sh
   git tag -a v0.1.0-alpha.3 -m 'Zipzi 0.1.0 Alpha 3'
   git push origin main refs/tags/v0.1.0-alpha.3
   ```

4. Follow **Actions → Alpha release**. The tag reuses a successful build of the
   exact same commit when its artifacts are still available; otherwise it builds
   normally. Once verification passes, the workflow creates
   a GitHub prerelease with the Mac DMG, Windows portable ZIP (or installer
   when desktop updates are enabled), complete workspace source (including
   submodules), and `SHA256SUMS`. Enabled updates also include authenticated feeds,
   signatures and packages. Python wheels and sdists go to PyPI and remain in internal
   Actions artifacts for verified reuse; they are not duplicated on the release
   page. GitHub's built-in Source code links are generated separately and are not
   installers. A generated download section links directly to the two desktop
   downloads and provides the matching Python installation command. The release
   page opens with the authored Markdown and includes GitHub's generated changelog.
   Separate PyPI jobs then publish `zipzi` followed by `zipzi-native` using the
   configured API token.

Desktop updates are opt-in through `ZIPZI_DESKTOP_UPDATES=true`. Configure the
repository variables and Ed25519 seed described in the [desktop update reference](references/desktop-updates.md#github-alpha-ci-configuration).
Configuration is validated before any native jobs. Enabled app jobs embed the
fixed GitHub Alpha source, authenticate update packages and verify update behavior.
Without optional OS credentials, macOS uses ad hoc signing and Windows produces
an unsigned installer. Complete developer signing inputs can be added per OS.
After a versioned release succeeds, a separate serialized job uploads immutable
packages and then advances the signed feeds in `desktop-alpha-updates`. Numeric
version checks prevent older tags from replacing newer feeds. Main/manual builds
never advance that channel; the channel job can be retried independently of PyPI.

With updates disabled (the default), the Windows ZIP contains the executable,
licenses/notices and build identity and is unsigned. The macOS app is ad hoc
signed without Developer ID signing or notarization. macOS may block the first
launch; if you trust the build, open System Settings → Privacy & Security → Open
Anyway after attempting to launch it.
Prebuild/manual Actions artifacts expire after one day; tag-run artifacts after
seven days. GitHub Release assets persist. Tag within the prebuild retention
window to reuse it; expiry only disables the shortcut and does not permit
publishing an unverified build.
Python targets CPython 3.14; native wheels cover macOS arm64, Windows x86-64 and manylinux x86-64.
Other platforms can use the pure client; native source builds are not covered by
this matrix. No Rust crates are published by this workflow.

The two external services cannot publish atomically. If GitHub succeeds and PyPI
fails, the GitHub prerelease remains; inspect the failed PyPI job and fix the
token or account configuration before rerunning the failed job. If the client job
succeeded but the native job failed, the client is already public. PyPI uploads individual
files and may partially succeed: check both PyPI projects and all files before
retrying. Already-published files cannot be replaced; use a new Alpha version
if the release needs changed artifacts. Do not blindly rerun the entire workflow
against an existing GitHub release or tag. GitHub Release assets and PyPI
versions must not be overwritten.

Development gates run for relevant pull requests and `main` pushes; SDK CI and
Editor CI remain manual. The Alpha workflow prebuilds on relevant `main` pushes
and manual dispatches; only a matching Alpha tag push publishes.
Packaging success does not establish native UI/GPU or licensed-model acceptance.

## Python package identities

The public client distribution is **`zipzi`**, imported as `zipzi`. The optional
native backend is **`zipzi-native`**, imported as `zipzi_native`. Their sources
remain at `crates/zipzi-python/client` and `crates/zipzi-python`; the Rust
adapter retains its internal `zipzi-python` name. Equivalent local preparation:

```sh
uv sync --locked
python3 tools/packaging/release.py check
uv run --locked python crates/zipzi-python/tools/distribution.py \
  --output target/python-release-0.1.0a3
```

Both distributions use `crates/zipzi-python/client/PYPI.md` for their PyPI
description, with absolute web links and instructions for locating installed
documentation. Source READMEs retain relative links. The client wheel includes
`zipzi/README.md` and `zipzi/docs/`, whose links resolve within the installed
package and whose documentation matches that client version.

## Rust package preparation

List the SDK crates in dependency order:

```sh
python3 tools/packaging/release.py cargo-plan
cargo package --locked -p zipzi-api-derive --list
cargo publish --locked -p zipzi-api-derive --dry-run
```

The plan excludes Editor crates, the benchmark executable and Python adapters.
Published dependencies use the exact synchronized Alpha version. Publish lower
dependencies before their consumers when a future crates.io release is approved.
Before first publication, higher crates cannot complete registry-based packaging
verification until their dependencies exist on the registry. Do not bypass that
verification with `--no-verify`.

Test each packaged crate independently from an extracted `.crate` archive.
In particular, `zipzi-moc3` uses optional Purism sources outside its crate: its
published default-feature behavior must be explicitly validated or made
self-contained before public Rust publication. Review crate metadata, packaged
licenses and resource inclusion, then configure crates.io ownership and publishing
credentials. No current workflow runs `cargo publish`.

## Focused release controls

```sh
uv run --locked python tools/test_tools.py -p test_release.py -v
uv run --locked python tools/test_tools.py -p test_workspace_entrypoints.py -v
uv run --locked python tools/test_tools.py -p test_python_tools.py -v
uv run --locked python tools/test_tools.py -p test_python_distribution.py -v
uv run --locked python tools/test_tools.py -p test_package_source.py -v
```

These controls validate version translation, tag rejection, dependency order,
bundle metadata, path-independent packaging and source boundaries without
compiling the entire SDK or Editor.
