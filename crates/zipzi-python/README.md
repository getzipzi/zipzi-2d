# Python authoring client and native adapter

The typed [zipzi](client/README.md) client connects to a compatible Editor or runs in-process with the optional `zipzi-native` adapter. Both use the same Runtime API.

## Installation

Use a CPython 3.14 virtual environment. Choose one command.

| Workflow | Install | Entry point |
| --- | --- | --- |
| Connected | `python -m pip install --pre zipzi` | `zipzi.connect()` |
| Local | `python -m pip install --pre zipzi-native` | `zipzi.local()` |

For development Function sessions, use client and host builds from the same revision. [Installation and first scripts](client/python/zipzi/docs/getting-started.md)

## Usage

- [Capabilities](CAPABILITIES.md) and [workflows](client/python/zipzi/docs/guide.md)
- [Draft, Session, Job and Blob lifetimes](client/python/zipzi/docs/lifecycle.md)
- [Generated API reference](client/python/zipzi/docs/reference/index.md) and [runnable recipes](client/python/zipzi/docs/recipes.py)

Inspect the installed API offline with `zipzi.describe("Session.query").format()`.

## Generation and validation

Update Rust contract declarations for generated values and Python docstrings for handwritten APIs. Regenerate values and the reference together. [Repository scripting](../../docs/references/dev-python.md)

```sh
uv run --locked python crates/zipzi-python/tools/generate.py
uv run --locked python crates/zipzi-python/tools/generate.py --check
./tools/test-sdk.sh python
./tools/test-sdk.sh python-connected
```

The Connected gate installs the wheel in isolation. Add `--editor-host /absolute/path/to/zipzi-editor` to exercise the production host.
