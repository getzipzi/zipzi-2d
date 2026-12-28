# 历史工程导入对照

这三份原生 v48 工程以 `996ed4ab` 为基线，使用编辑器命令和合成测试数据在迁移前写出，供 [函数图迁移](../../../docs/archive/plans/function-v1.md) 迁移前后对照。测试复制到临时目录再打开，保存到另一个文件并重开。保留原始输入，避免用待测版本的写入器重新生成历史样本。

| 工程 | 操作与预期 | v48 的数据来源 | 目标模型 |
| --- | --- | --- | --- |
| [nearby-v48.zipzi](nearby-v48.zipzi) | Part 的三个点为 0、0.0000005 和 1。选中第二点改绘制顺序，读回 `[0, 12, 0]`。两近邻之间不能写入 | SceneBinding 和 7 位精度的参数 | 角色输入端口、网格函数和 Part 应用项 |
| [shared-table-v48.zipzi](shared-table-v48.zipzi) | 复制带普通绑定、差分和 Glue 的矩形网格后，两份差分共用一张表。只给原网格做 4×4 建网，中心点为 `(138, 133)`，增量为 `(2, 3)`，副本不变 | MeshBinding、BlendShapeKeyTable、两个 BlendShapeBinding 和 Glue 顶点对 | 独立网格函数、共享采样域、各自的差分和场景连接 |
| [blink-v48.zipzi](blink-v48.zipzi) | Lid、Lash 共用 EyeOpen。0 到 1 秒线性变化。在 0.5 处只改 Lid，再交替从参数控件和时间轴打键。撤销改键后不透明度为 0.2 和 0.5 | 一个参数、两个 MeshBinding、一条 MotionTrack | 角色函数的同一个输入、两个网格函数及一个时间曲线调用 |

[EditorCore 验收用例](../../../crates/zipzi-editor-core/tests/cases/function_bindings.rs)从文档、属性、建网、参数和时间轴命令进入。另有[动态插点测试](../../../crates/zipzi-editor-core/tests/cases/ordinary_binding.rs)，可在未修复的基线上复现写到第一个样本的问题。原生窗口里的菜单和面板还需单独验证。

[阶段 1 实验](../../../crates/zipzi-project/tests/function_bindings.rs)用眨眼工程构造角色、两个网格、共享曲线的 Idle 和 Happy，以及空动作。图单独写入 ZIP 后重开，从 0 到 2 秒按每秒 30 帧对照 v48 的参数值、顶点、颜色、不透明度、绘制顺序和可见性。另测分离共享曲线、嵌套调用、未绑定输入、插点、换轴和原样本失效。实验文件也标有 v53，但只包含局部图，生产读取器会拒绝。完整的 v53 工程由[原生格式测试](../../../crates/zipzi-project/tests/function_native.rs)覆盖。

阶段 2 用正式读写器打开眨眼工程，修改名称、外部 ID、精度和默认值。阶段 2 检查 v48 参数表、绑定和动作引用，切换后改为检查 v53 角色端口、驱动和调用关系，重开后核对角色输入和驱动。[参数创建](../../../crates/zipzi-editor-core/tests/cases/parameter_creation.rs)和[范围转换](../../../crates/zipzi-sdk/tests/binding_authoring/conversions/parameter_range.rs)还会在撤销、重做和锁定拒绝后直接检查源记录。

已知基线失败见 [PSD 嵌套分组往返](../../../crates/zipzi-project/tests/authoring_formats.rs)。在 `996ed4ab` 和角色输入迁移后均能复现，重导入报告 4 个分组，预期 3 个。该例没有参数。已保留原断言并修复。新的 PSD 导入用专用的 runtime_id 标识合成根分组，导出时跳过未修改的合成根。用户创建的同名分组、改名或隐藏的根仍保留。

```sh
./tools/test-editor.sh fast function_bindings::
./tools/test-editor.sh fast ordinary_binding::part_nearby_samples
./tools/test-editor.sh fast parameter_creation::
./tools/test-sdk.sh fast binding_authoring::conversions::parameter_range::
cargo test --locked -p zipzi-core --lib state::character_input::
cargo test --locked -p zipzi-project --test function_bindings
cargo test --locked -p zipzi-project --test native_compatibility
cargo test --locked -p zipzi-project --test function_native
cargo test --locked -p zipzi-project --lib archive::decode_workspace::
```

## 骨骼重构前后的固定样本

[rotated-warp-v53.zipzi](rotated-warp-v53.zipzi) 来自重构前的写入器，
输入为 `fixtures/observe_inspection/projects/rotated-warp.zipzi`。
[rotated-warp-v54.zipzi](rotated-warp-v54.zipzi) 由首次支持 v54 的写入器
打开上述 v53 样本后另存。两者保留相同的旋转中心、25 度旋转和子网格。
后续版本应追加样本，保留这两份文件的原始字节。

[v53 回归样本](v53/)由发布版 `v0.10.0-alpha.1`（`95a0992c5`）保存并重开。
覆盖两种锚点来源的基础工程、共享角度曲线、插值、等比缩放淡入、未使用的模板与网格、
导出 ID 冲突及恒零镜像绑定。[兼容性测试](../../../crates/zipzi-project/tests/native_compatibility/v53.rs)
只对临时副本修改输入。

[shared-bone-v54.zipzi](shared-bone-v54.zipzi) 是 v54 共享曲线的冻结样本。
它从 [shared-angle.zipzi](v53/shared-angle.zipzi) 的副本升级，包含两个动作共用的
Bone 角度曲线、局部键别名、自动平滑、每两帧采样、淡入淡出和轨道扩展。
