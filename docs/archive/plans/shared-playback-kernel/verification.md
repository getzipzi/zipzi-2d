# 测试入口、合并与回退

[返回总览](../shared-playback-kernel.md) · [首批交付](migration.md) · [后续迁移](integration.md)

## 测试入口

从仓库根目录按修改范围选用下列现有命令。表中列出每阶段的证据。实测结果和配对方法见[实现与验证记录](results.md)，C 和 WASM 命令见[宿主说明](../../../../crates/zipzi-rust/README.md#reproducible-probes)。

| 阶段 | 先执行 | 新增证据 |
| --- | --- | --- |
| 0、1 | Eval、时钟、游戏和预览 | 整模阻塞清单、旧帧和事件轨迹、身份与时间矩阵、依赖树 |
| 2、3 | Core 骨架、变形、Spine、Render 场景 | 准备次数、无变形开销、两实例换装、裁剪视图和源顶点 |
| 4 | 工具与游戏分开构建，工程兼容 | 重新导入两次、固定包、超限或损坏输入、全量成功动作清单、热更新和首帧 |
| 5、6 | Preview、Function、混合网格与渲染 | 状态恢复、事件与取消、共享调用、虚拟目标、像素和跨入口对照 |
| 7 | SDK 候选、Core 缓存和 Editor UI | 冷编译与增量结果、影响范围、操作到实际呈现、资源租约 |
| 8 | 串并行基准、Render 与平台宿主 | 多模型和离屏负载、设备测量、平台分级结果与释放 |

### 独立游戏与基础求值

默认构建和工具构建分两次执行。包读写变更另用[导出与游戏示例](../../../../crates/zipzi-rust/README.md)从源文件完整走一次。工具和游戏分别构建后，从不含源工程的目录加载。

```sh
cargo tree --locked -p zipzi-rust --no-default-features -e normal
cargo tree --locked -p zipzi-render -e normal
cargo test --locked -p zipzi-rust --all-features --test game --test playback --test shared_kernel
cargo test --locked --release -p zipzi-rust --no-default-features --all-targets
cargo test --locked --release -p zipzi-rust --all-features --all-targets
cargo test --locked -p zipzi-eval --lib
cargo test --locked -p zipzi-core --test skeletal_rig --test evaluation_workspace_tests
cargo test --locked -p zipzi-animation --lib replay::
cargo test --locked -p zipzi-sdk --test authoring mesh_deform_motion::
cargo test --locked -p zipzi-project --test spine_dating --test native_compatibility
```

### 预览与编辑

涉及 SDK 发布、会话或 Python 行为时再按 [仓库测试说明](../../../../AGENTS.md) 补对应的 Runtime、Python Local 与 Connected 检查。

```sh
cargo test --locked -p zipzi-animation --test motion_preview --test motion_editing_preview
cargo test --locked -p zipzi-project --test function_native --test function_playback
cargo test --locked -p zipzi-core --test blendshape_glue_tests --test offscreen_tests
cargo test --locked -p zipzi-core --lib state::frame_payload::tests
cargo test --locked -p zipzi-sdk --test authoring candidate_snapshot::
cargo test --locked -p zipzi-sdk --test authoring project_io::function_properties::
./tools/test-editor.sh fast function_playback::viewport_
./tools/test-editor.sh ui headless_tests::ui_performance::playback
./tools/test-editor.sh fast function_playback
./tools/test-editor.sh ui headless_tests::ui_performance
uv run --locked python tools/test_tools.py -p test_animation_trace_report.py
```

### 渲染与基准

GPU 对照需要可用设备，Metal 对照在 macOS 运行。CPU 脚本需要外部 Spine 4.3 checkout、CMake 和 C++ 编译器，起点使用 `b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c`。将 `SPINE_ROOT` 设为该 checkout 的绝对路径。为基准和候选使用独立工作目录，分别保留结果文件。

```sh
cargo test --locked -p zipzi-render --test scene_contract
cargo test --locked -p zipzi-render-wgpu --test gpu_smoke --test cache_contract --test parity
cargo test --locked -p zipzi-render-metal --test metal_smoke
cargo check --locked -p zipzi-render-d3d11 --tests --target x86_64-pc-windows-msvc
env -u ZIPZI_DEV_SESSION_DIR cargo check --locked -p zipzi-editor-render --lib --target x86_64-pc-windows-msvc
cargo run --locked --release -p zipzi-rust --features authoring --example model_cost
cargo run --locked --release -p zipzi-rust --features sdk --example sdk_cost
for name in hair joy slider strands; do
  env -u ZIPZI_DEV_SESSION_DIR cargo run --locked -p zipzi-editor-render --features wgpu-backend --example playback_frames -- "fixtures/function/playback/$name-v53.zipzi"
done
env -u ZIPZI_DEV_SESSION_DIR cargo run --locked -p zipzi-editor-render --example playback_window -- fixtures/function/playback/{hair,joy,strands}-v53.zipzi
uv run --locked python crates/zipzi-rust/bench/compare.py --spine-root "$SPINE_ROOT"
uv run --locked python crates/zipzi-rust/bench/multi.py --spine-root "$SPINE_ROOT" --counts 1 16 64 256 1024 --threads 4 --frames 96
```

[多模型脚本](../../../../crates/zipzi-rust/README.md#mixed-model-crowd)使用五份公开包运行 `crowd` 和 `retirement`。先完成 release 构建，在没有其他编译任务时分别运行。macOS 使用 `/usr/bin/time -l` 直接启动编译好的示例来记录进程峰值，避免把 Cargo 和编译器算进去。

## 合并与回退

每个可合并单元记录受影响的输入、移走的旧实现、新增或删除的拒绝条件、对照结果、性能差异和缺测项。接口、调用方、包生成工具、样本与文档一起更新。优先按能力拆分提交，使修正时钟、共享执行代码和改变包布局可以独立审查。

- **功能对照失败**时保留最小输入、首次分歧帧、局部时间、对象和通道。先判断是旧行为缺陷还是迁移偏差。只有明确说明预期变化并加入独立断言后才更新参考结果。
- **性能回退**时分别检查绑定、求解、几何、输出和资源成本。优先撤下有问题的优化，保留已通过验收的共享语义。若两者不能分开，回退整个迁移单元及关联调用方。避免在生产路径加入旧实现开关。
- **包或依赖边界失败**时将导出器、播放器和测试包作为一组回退，重新从未改动的源工程构建。不得静默忽略不支持的通道、丢弃依赖或借助完整预览掩盖失败。
- **完成标准**为三种入口对已承诺的播放能力共享实现，原有功能与性能检查逐项通过，剩余限制有明确的诊断和样例，独立构建无需作者工具。同步更新 [仓库职责](../../../../MONOREPO.md)、[Core](../../../../crates/zipzi-core/README.md)、[Animation](../../../../crates/zipzi-animation/README.md)、[SDK](../../../../crates/zipzi-sdk/README.md)、[Render](../../../../crates/zipzi-render/README.md) 与 [游戏接入说明](../../../../crates/zipzi-rust/README.md)，保留可复跑的比较记录。

## 完成判定

在[验证记录](results.md)及[同版验收表](acceptance.md)中按阶段 0 至 8 的任务与退出条件逐项登记。阶段 2 拆到 2A 至 2E，阶段 6 拆到 6A 至 6D。每项注明实现位置、调用方、参考输入、命令、结果和未覆盖范围。已有证据能定位到对应版本和用例时直接引用。

1. **代码已迁移。** 从 Editor、SDK 和游戏实际入口追到共享实现。列出删除的重复逻辑和仍由各入口承担的职责。检查默认游戏和 Render 的正常依赖树。仅有新接口、示例或测试调用，仍有独立执行循环或静默回退时，该项保持实施中。
2. **行为已验证。** 对每项能力按[功能一致性](parity.md)核对独立参考、快照与游戏包，补正例、拒绝或失败恢复用例。按源摘要逐条核对原有 223 条成功动作，保留合法空帧。仅两条共享代码路径相等不能证明行为正确。
3. **成本已验证。** 按[同机规则](performance.md#同机比较和处理规则)对照起点和上个验收版本，记录逐例耗时、分配和复用。外部 Spine 对照另列。涉及编辑、批量或设备的改动补对应场景。噪声无法判定时保留原始结果并复测。
4. **整体验收。** 对同一候选提交复核各阶段退出条件，重跑受后续改动影响的检查。阶段 4 只确认整模交付。计划内能力缺失、回归、必测项缺测或未判定时，整份计划保持实施中。阶段 8 允许单列的平台缺测仍标为未验证，限定支持范围。可选实验只有在采用时才需提供相应证据。

涉及工作区或依赖边界变动时另执行以下检查。检查通过后仍需运行上面的功能与性能用例。

```sh
uv run --locked python tools/workspace/cargo_domain.py --check
env -u ZIPZI_DEV_SESSION_DIR cargo check --locked --workspace
git diff --check
```

## 每次验收记录

提交前列出阶段、提交、平台及工具链、固定输入和资源版本、已删除的旧代码位置、实际命令、[功能结果](parity.md)、[配对性能结果](performance.md)、未覆盖项和决定。区分通过、失败、缺测和噪声无法判定。跨语言和设备结果按[宿主集成约束](rendering.md#宿主集成约束)逐项记录。
