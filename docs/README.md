# Documentation

- [Repository layout](../MONOREPO.md) and [licensing](../LICENSING.md)
- [SDK boundaries](../MONOREPO.md#sdk-and-language-boundaries), [Python SDK](../crates/zipzi-python/README.md)
- [Editor development](../crates/zipzi-editor/README.md) and [dependencies](../vendor/README.md#dependencies)
- [Bone 与 Warp 的属性级采样](archive/plans/bone-unification.md#共享与独立采样)支持共用采样表和独立分组。Live2D 旋转变形器导入为零长度 Bone。[受限嵌套](archive/plans/bone-unification.md#受限嵌套) · [复验结果](archive/plans/bone-unification-verification.md)
- 从骨骼树或画布创建 IK、变换、路径和骨骼物理约束，在约束面板调整求解顺序，并在 Animation 编辑约束键。[骨骼约束的创建与编辑方案](archive/plans/editor-skeletal-constraints.md)
- [Test domains and CI](../tools/README.md#test-coverage)
- [Source, wheel and app artifacts](../tools/README.md#local-distribution-artifacts)
- [Versioning, Alpha releases and package publication preparation](RELEASING.md)
- [Tool guide](../tools/README.md) and [model inventory](../models/README.md)
- [Editor application](../crates/zipzi-editor/README.md), [editing core](../crates/zipzi-editor-core/README.md) and [render adapter](../crates/zipzi-editor-render/README.md)
- [Current topic references](references/README.md) and [benchmark guides](../tools/benchmarks/README.md)
- [Tooling tests](../tools/tests/README.md) and [shared fixtures](../fixtures/README.md)

See the [plan index](plans/README.md) for current design proposals and investigations.
`references/` holds current topic guides. [archive/](archive/) retains completed plans and
historical commands, measurements and paths.
Historical records may describe pre-merge layouts; do not run old commands verbatim.
Current tool paths are listed by function in [tools/README.md](../tools/README.md#directory-ownership).
Current commands run from the repository root unless a guide explicitly says otherwise.
