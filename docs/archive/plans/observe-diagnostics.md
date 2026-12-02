# SDK Observe 观察与诊断

Agent 通过 `session.samples()` 读取求值结果，通过 `session.observe()` 检查需要渲染语义的画面。对比多次调用时固定同一个 `source`、参数或动画输入。PNG 包头保留来源、视图映射、实际后端和启用的诊断选项。[Python 调用示例](../../crates/zipzi-python/client/python/zipzi/docs/guide.md#observation-examples)

## 五个图例

| 编号 | 图例 | 实现 |
| --- | --- | --- |
| 01 | 骨链叠加 | `BoneOverlay` 在求值后的骨根、骨尖之间绘制带描边的渐尖骨段。标签、局部轴、纯骨架、隐藏骨和未激活骨是同一图层的选项。 |
| 05 | 单骨权重 | `ObservationSkinWeights(mesh_id=…, bone_id=…)` 按稳定顶点 ID 汇总同骨绑定，在三角形内插值。蓝到红对应固定的 0 到 1，帧头的原始数值保留超过 1 的权重。 |
| 09 | 部件隔离 | `ObservationDiagnostics(isolate=…)` 选择 Mesh 或 Part 的颜色绘制，同时保留遮罩来源、Offscreen 和原有顺序。帧头报告依赖与背景相关性。 |
| 26 | 整个 Mesh 的多骨权重 | 省略 `bone_id`，每个顶点按正权重占比混合各骨颜色。调色板沿用编辑器的 Part 内骨骼顺序，帧头返回 `bone_id`、`name` 和 `rgb`。最小值、最大值按顶点总权重计算。 |
| 27 | 顶点权重饼图 | 可选的 Python 客户端函数 `vertex_weight_pies(packet, samples)` 在 26 的各帧 PNG 上绘制扇区。直接复用同一来源、同一输入姿态的顶点采样结果，无需再次请求渲染。零权重跳过，同骨多条绑定共用一个扇区。 |

宿主提供骨架叠加、权重表面着色和隔离渲染。客户端按帧包中的比例和偏移将模型坐标投影到像素。局部放大通过缩小 ROI 实现。[观察契约](../../crates/zipzi-contract/src/observation.rs) · [客户端组合](../../crates/zipzi-python/client/python/zipzi/inspection.py)

## 结构化诊断

- **骨姿态与约束。** `SampleRequest.bones` 返回稳定 ID、父骨、局部姿态、最终世界基、骨尖及激活状态。骨段拾取和包围盒使用相同坐标。`SpatialQueryBoneConstraints` 读取本帧的目标、有效通道和路径成员，保留 IK 与物理回放的求值历史。
- **顶点绑定与形变来源。** `SampleSkinWeights` 按请求顺序返回稳定顶点 ID、本帧位置和原始 influence，包括同骨多条绑定和显式零权重项。缺失的绑定保持缺项，因此可以区分权重图上同为零的两种稀疏布局。设置 `trace=True` 可以读取关键形态、BlendShape、蒙皮、空间父级与 Glue 的阶段位置。BlendShape 的驱动参数和约束参数一起记录，约束权重为零时仍可查到抑制它的参数值。Warp 控制点与 Rotation 基可直接读取 `geometry.deformers`。[配权操作与稀疏布局](editor-sdk-authoring.md#m1-骨骼配权的现行行为与迁移问题)
- **像素归属。** `ObservationPixels` 检查覆盖层绘制前的半开像素区域。正常 source-over 合成返回候选层、贡献、可见像素数、边界与逐行区间。复杂混合或 Offscreen 返回支持状态，`without_mesh` 可测量关闭指定颜色绘制后的实际合成差。预算在剔除投影范围与查询区域不相交的层后计算，保留 64 次重绘和总像素工作量上限。
- **Slot 与拓扑。** 未选中的附件会清空绘制索引，保留稳定顶点及隐藏几何。质量采样可比较附件切换前后的姿态。客户端用创作记录中的稳定顶点 ID 和三角形连接关系判断结构变化，分别记录两帧可见状态。显式 `include_hidden` 允许用创作三角形在隐藏附件上绘制权重。
- **参考与区间。** 客户端可以按目标边界选择 ROI，按稳定 ID 比较几何，在预算内扫描参数或回放时间。`compare_packets` 检查坐标配准与 alpha 约定，返回变化像素数、包围盒和区域内外统计。补采样报告包含实际采样位置、停止原因和剩余区间。

## 验证入口

```sh
./tools/test-sdk.sh python --observation
./tools/test-sdk.sh python --observation --wgpu-backend
cargo test --locked -p zipzi-runtime --features gpu-observation --test observation --test observation_estimates -- --include-ignored
cargo test --locked -p zipzi-sdk --lib mesh_quality::
cargo test --locked -p zipzi-core --test evaluation_workspace_tests animated_workspace_reuses_deformers_and_invalidates_compiled_blend_constraints
```

Python 观察用例同时走 Local 和 Connected，检查帧头中的实际后端。普通采样与观察请求省略未启用的诊断字段，以兼容采用严格字段校验的旧 v4 宿主。Windows 原生 D3D11 可在有 D3D11 适配器和 MSVC 工具链的机器上运行 `uv run --locked python tools/dev.py test sdk python --observation`。[观察回归](../../crates/zipzi-python/tests/observation_cases.py) · [资源预算](../../crates/zipzi-runtime/tests/observation_estimates.rs)
