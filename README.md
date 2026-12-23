# Zipzi 2D

English · [简体中文](README.zh-CN.md) · [日本語](README.ja.md)

Zipzi 2D is an open-source desktop editor for 2D modeling and animation on macOS and Windows. You and an AI agent can edit the same open model through the editor and Python SDK, with one shared undo history.

[Download Alpha](https://github.com/getzipzi/zipzi-2d/releases) · [Python SDK](crates/zipzi-python/README.md) · [Rust SDK](crates/zipzi-sdk/README.md) · [Report an issue](https://github.com/getzipzi/zipzi-2d/issues)

![Zipzi 2D skeletal animation workspace](docs/editor-screenshot.webp)

https://github.com/user-attachments/assets/ce877505-4378-404c-b9a8-6233b4ee3d47

- **Model and animate** meshes, parameters, deformers, BlendShapes and skeletal rigs. Preview motion, expressions, poses and physics in the editor.
- **Exchange assets** with PSD import, Live2D Cubism runtime package import and export, and Spine JSON or binary import and JSON export. Support varies by format and version. [Format and SDK capabilities](crates/zipzi-python/CAPABILITIES.md)

Zipzi 2D is in Alpha. APIs and project formats may change. See the release notes for available builds.

## Python SDK quickstart

Use a CPython 3.14 virtual environment and choose one installation command.

| Workflow | Install | Start |
| --- | --- | --- |
| Connect to a model open in a compatible Editor | `python -m pip install --pre zipzi` | `zipzi.connect()` |
| Run scripts with a local Runtime | `python -m pip install --pre zipzi-native` | `zipzi.local()` |

Try asking your coding agent to inspect the meshes in an open model and rename them in one undoable edit. [Setup and first scripts](crates/zipzi-python/client/python/zipzi/docs/getting-started.md) · [Mesh-naming example](docs/references/mesh-naming.md)

## Contributing

Report reproducible issues with the build version, platform and steps. [Issue tracker](https://github.com/getzipzi/zipzi-2d/issues)

## Development

Use Rust 1.100.1 or later, uv 0.10.7 or later and CPython 3.14. Run from the repository root.

```sh
uv sync --locked
uv run --locked python tools/dev.py editor run
```

[Development prerequisites](AGENTS.md) · [Repository layout](MONOREPO.md) · [Documentation index](docs/README.md)

## Tests

Choose the smallest gate that covers your change. [Focused commands](AGENTS.md#choose-focused-tests) · [Coverage and CI](tools/README.md#test-coverage)

## License and third-party rights

SDK components use [MIT](LICENSE-MIT); Editor components use
[GPL-3.0-only](LICENSE-GPL-3.0). [LICENSING](LICENSING.md) identifies scopes and shared-file origins;
[third-party notices](THIRD_PARTY_NOTICES.md) retain dependency and benchmark exceptions.

Live2D, Cubism, the Live2D Cubism SDK, Cubism Core, Cubism Native Framework,
and associated sample data are owned by or licensed through Live2D Inc. and/or
their respective rightsholders. This project is independent and is not
affiliated with, authorized by, endorsed by, or sponsored by Live2D Inc. The
names “Live2D” and “Cubism” describe interoperability only.

This repository does not distribute the proprietary Cubism Core binary, a
Cubism SDK package, or Live2D sample model assets. Users who obtain, build,
link, publish, or distribute software using Live2D materials are responsible
for complying with all applicable terms, including the
[Live2D Proprietary Software License Agreement](https://www.live2d.com/eula/live2d-proprietary-software-license-agreement_en.html),
[Live2D Open Software License Agreement](https://www.live2d.com/eula/live2d-open-software-license-agreement_en.html),
and any applicable [sample data terms](https://www.live2d.com/eula/live2d-sample-model-terms_en.html).
The MIT License for this repository grants no rights to third-party software,
models, artwork, trademarks, or other materials.
