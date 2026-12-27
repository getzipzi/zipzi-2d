# Shared fixtures

Small model, animation, texture and image-reference data shared by Rust crates,
the Python SDK and validation tools. Crate-private data stays in each crate's
`tests/fixtures/`; tooling regression tests live in `tools/tests/`.

| Directory | Contents |
| --- | --- |
| `animation_cpu/` | Synthetic motion, expression, pose and physics inputs |
| `external_v42/`, `external_v50/`, `external_v50_bs_glue/`, `external_cyclic/` | MOC3 interoperability fixtures and associated resources |
| `gpu/` | Shared GPU package inputs |
| `observe_inspection/` | Small authored projects and textures for inspection |
| `render_reference/` | Pinned render captures and provenance metadata |

Fixture generators live in `tools/fixtures/create_*` and
`observe_inspection/build_fixtures.py`. Run them from the repository root using
the documented SDK environment; rebuilding references is an explicit operation.

The three Observe inspection projects are pinned v22 compatibility inputs.
Run `./tools/dev-python fixtures/observe_inspection/build_fixtures.py --verify`
to check their hashes and compare five decoded geometry samples with freshly
authored projects. Omit `--verify` to keep current-format copies under
`target/python/scratch/observe-inspection/`. Use `--replace` to refresh those
copies. The generator leaves the v22 files and their manifest intact.

Keep fixtures small and reproducible. Preserve provenance, hashes and capture
settings when changing render references. Do not copy licensed local models into
tracked fixtures; those belong in ignored `models/local/`. See
[model inventory](../models/README.md) and [third-party notices](../THIRD_PARTY_NOTICES.md).

`mesh-edit-dependencies.rs` is a shared synthetic SDK/Runtime/Editor fixture with
non-contiguous vertex IDs, a non-affine base, a parent Bone with direction
inheritance, ordinary shapes, two BlendShapes, a zero-strength seam and a
half-configured self Glue. It uses no licensed model assets.
