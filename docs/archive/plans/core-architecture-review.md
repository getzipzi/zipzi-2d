# Core 建模与求值重构方案

状态为**已实施**，设计与性能对照基线为 `main@0ddf8215`。第一批将基础顶点编辑收进 Core，统一两个 SDK 入口的写入结果。第二批让候选校验状态持有对应的求值缓存，保证不同提交批次得出一致的绘制顺序。

## 目标结构与实施顺序

SDK 的 `Draft` 隔离批次与候选资源，`AuthoringSession` 负责发布与 Undo。Core 的 `DocumentBuilder` 接收建模操作，从当前候选计算关联记录的变更，写入并跟踪这些记录。`freeze` 生成不可变的 `DocumentState` 和记录实际变更的 `WriteSet`。从同一快照执行同一编辑，两个入口应写出等价的记录。对这些记录使用同一组求值输入，结果应与编辑时如何分批无关。[SDK 批次边界](../../../crates/zipzi-sdk/src/authoring/draft.rs#L96) · [SDK 发布与历史](../../../crates/zipzi-sdk/src/authoring/session.rs#L137) · [Core 冻结入口](../../../crates/zipzi-core/src/state.rs#L486)

| 合入批次 | 交付内容 | 顺序与理由 |
| --- | --- | --- |
| 1 · 基础顶点编辑 | 两个 SDK 入口共用一个 Core 写入实现 | 先做。有公开入口对照，范围限于一次编辑 |
| 2 · 候选校验与缓存 | 用一个类型表达求值缓存的复用条件及其所需数据 | 独立修复跨批次的绘制错误 |
| 3 · 变形器分组 | 在实际写入的候选上验证几何保持性 | 接在 2 之后，复用稳定的候选冻结与对照测试 |
| 4 · 双骨 IK | 求解器和手柄共用适用条件，校正镜像加剪切时的骨尖位置 | 独立于 1–3，两个修复可分别合入 |
| 5 · runtime ID 校验 | 全图校验时按记录域一次查重 | 独立实施，先在参数域验证收益，再推广 |

### 1　将基础顶点移动实现为 Core 操作

在 `DocumentBuilder` 增加 `set_vertex_positions`，让同名 SDK 方法直接委托。Core 的这个方法与 `edit_scene_content` 中的 `MeshVertices { target: Base }` 分支共用内部的基础顶点更新函数，输入为网格 ID 和按稳定顶点 ID 寻址的位置、UV 补丁。保留场景内容入口的工作量上限、取消和结果报告。直接设置位置的入口继续接受现有参数和返回类型。[SDK 位置命令](../../../crates/zipzi-sdk/src/authoring/commands.rs#L125) · [Core 场景内容入口](../../../crates/zipzi-core/src/state/scene_content.rs#L18) · [当前 Base 分支](../../../crates/zipzi-core/src/model_validation/scene_content/mesh.rs#L56)

1. 在当前候选中解析顶点，检查锁、重复 ID、数值和顶点数组长度。以候选中的旧坐标计算每个移动顶点的位移。仅编辑 UV 时只修改 UV。
2. 将 SDK 中 `move_skeletal_base_positions` 的联动逻辑移入 Core。按稳定顶点 ID 匹配蒙皮记录，以当前骨骼绑定变换的逆线性变换换算位移，更新非零权重的本地绑定点。图像序列只平移已显式存储位置的帧，沿用网格顶点槽位寻址。[现有联动规则](../../../crates/zipzi-sdk/src/authoring/commands/mesh.rs#L5) · [绑定空间变换](../../../crates/zipzi-core/src/state/bones.rs#L12)
3. 先算完网格与可选的序列更新，再在同一次候选写入中使用 `replace_mesh` 和 `replace_member_sequence` 安装。后者更新序列所属的 Slot，冻结结果应包含该 Slot 的变更。场景内容入口在复制前把联动工作纳入预算。切换两个入口后删除 SDK 中的联动实现。导入完整 Mesh 记录继续走记录替换接口，普通关键形和混合形继续走各自的写入分支。[序列写入](../../../crates/zipzi-core/src/state/rig_records.rs#L888)

**合入条件**　从同一份单骨、单位变换、顶点权重为 1 的快照出发，两个入口分别把 `x` 从 0 改到 0.5。两者发布后，基础位置、绑定点和帧中顶点的 x 都应为 0.5，Undo 后都回到 0。再用非单位骨骼变换、与网格顺序不同的蒙皮顶点、含显式和隐式位置的序列做对照。仅改 UV 和重复提交同一位置应保留原绑定点。重复 ID、奇异绑定变换、超过预算或中途取消时，已发布快照和历史保持原值。

### 2　用类型约束候选校验与缓存复用

移除 `DocumentBuilder` 上可以分别赋值的 `validation` 和 `prepared_evaluation`。改成一个候选状态，以下为拟定的内部表示。带数据的分支直接持有对应求值准备结果。[现有状态定义](../../../crates/zipzi-core/src/state.rs#L261) · [校验分支](../../../crates/zipzi-core/src/state.rs#L679) · [读缓存构造](../../../crates/zipzi-core/src/state/evaluation.rs#L17)

| 候选状态 | `freeze` 的处理 |
| --- | --- |
| `NeedsValidation` | 先运行 `validate_candidate`，由校验路径选择下列结果 |
| `Validated(Base)` | 复用基础快照的求值布局和读缓存。画布标签的变化仍单独更新画布标识 |
| `Validated(DrawOrder(prepared))` | 保留求值布局标识，安装包含新绘制组边界的 `prepared` |
| `Validated(RigSetup(prepared))` | 安装包含骨骼或 Slot 设置的 `prepared`，更新求值布局标识，复用画布拓扑标识 |
| `Validated(Rebuild)` | 完整校验已经成功，新快照在首次读取时重建缓存 |

普通 `write` 先使整个状态失效。`set_mesh_keyform`、`set_scene_keyform` 和 `patch_physics` 只有在本次写入通过相应的局部校验、并满足原有复用条件时，才能移回**完整的前一状态**。移动状态所有权可以避免连续拖动反复克隆 `PreparedEvaluation`。保留新候选第一次编辑骨骼关键形的快速路径。初始化若进一步修改场景记录并触发全量校验，则选择 `Rebuild`。错误沿用 Builder 的失败处理，净变更为空时仍返回原快照。[关键形写入](../../../crates/zipzi-core/src/state/authoring.rs#L43) · [物理补丁](../../../crates/zipzi-core/src/state/physics.rs) · [冻结时的缓存选择](../../../crates/zipzi-core/src/state.rs#L527)

**合入条件**　两个网格的最终绘制优先级为 `[420, 1]`。先改优先级，再移动同一关键形的一个顶点 `0.125`。分别按单批、两批、中间插入预览三种方式冻结，最终帧均应给出 `render_order = [1, 0]`。以强制全量校验并重建缓存的结果为对照，覆盖冷、热缓存，核对旧快照仍能求出旧帧。保留现有快速路径测试对完整校验次数和布局标识的断言。[全量校验对照与布局测试](../../../crates/zipzi-core/src/state/frame_payload_tests.rs#L406)

### 3　在实际分组候选上验证几何

`Model::plan_deformer_group` 继续负责计算层级变更、子节点坐标补偿和 `Delta`。规划阶段保留用于推导新父级坐标系的临时 `SceneWorkspace`。把末尾第二次建立工作区、模拟完整变更和比较两帧的逻辑移到 `DocumentBuilder::group_deformer`。这样，层级顺序和骨骼行经过正式安装逻辑处理后也在检查范围内。此项针对两套应用逻辑可能产生的偏差，目前没有已复现的分组几何错误。[分组规划](../../../crates/zipzi-core/src/model_validation/scene/grouping.rs#L236) · [现有几何对照](../../../crates/zipzi-core/src/model_validation/scene/grouping.rs#L394) · [层级安装](../../../crates/zipzi-core/src/state/organization.rs#L172)

Builder 在同一 `write` 内先从**命令开始时的当前候选**求默认姿态帧，调用 `install_scene_delta` 一次，再从安装后的候选求帧并按 drawable ID 比较。沿用包含隐藏网格的求值、顶点数检查和逐点误差上限 `0.01 + 1e-6 × scale`。只有检查和取消检查均通过才返回 `SceneOutcome`。批次仍可组装前向引用，沿用现有批末校验时机。[分组入口](../../../crates/zipzi-core/src/state/scene.rs#L82)

**合入条件**　在同一批次中先改子网格再分组，验证保留的是刚修改的形状。用隐藏网格、嵌套变形器和骨骼层级行检查发布后的几何与顺序。成功只产生一步 Undo，误差超限或取消时保留原快照和 Redo。记录同一大场景分组前后的工作区构造次数和分配量，再决定其他改父级操作是否值得迁移。[现有分组与历史测试](../../../crates/zipzi-sdk/tests/deformer_grouping.rs#L340)

### 4　统一双骨 IK 的适用条件，修正镜像姿态

先让 `Solver::apply` 和 `bone_effect` 共用双骨链可求解条件。两根骨都使用 `Normal` 继承、当前约束活跃且混合权重非零，才执行现有双骨求解并报告分量受驱动。Editor 继续读取 Core 的驱动结果。用下段骨为 `OnlyTranslation` 的链验收，世界变换应与禁用 IK 一致，手柄应可编辑。正常链与零权重链各做一组对照。[求解器与驱动查询](../../../crates/zipzi-core/src/skeleton/constraints.rs#L154) · [双骨继承条件](../../../crates/zipzi-core/src/skeleton/constraints.rs#L754) · [Editor 手柄](../../../crates/zipzi-editor-core/src/viewport/bone_handles.rs#L294)

几何修正可单独合入。在 `ik_two` 把目标方向和肘部角转换回局部旋转时，按正向骨骼变换的轴向约定处理父级镜像和子骨 `shear_x`。构造上段位于原点、`scale_x = -1`，下段起点为局部 `(5, 0)`、长度 5、`shear_x = 20°`、`rotation = 40°` 的链。把目标放在当前正向求值的骨尖，选用与该姿态相同的弯曲方向。启用满权重 IK 后，骨尖应仍在约 `(-7.50, 4.33)`。以相对原骨尖的世界空间距离验收，同时覆盖正尺度和相反弯曲方向。[局部角度换算](../../../crates/zipzi-core/src/skeleton/constraints.rs#L842) · [正向骨骼变换](../../../crates/zipzi-core/src/skeleton.rs#L90)

### 5　把 runtime ID 查重移到全图校验的域遍历

拆开“单条记录是否合法”和“同域 ID 是否唯一”两项检查。`Content::validate` 遍历参数时，在本轮校验内建立参数 ID 集合，同时收集未解析 CDI 参数的保留 ID。每条参数只做一次插入和冲突查询。单条创建、重命名仍使用支持排除自身的 `check_parameter_runtime_id`。先迁移参数，再以同样方式覆盖 Mesh、Part、Transform，每个域使用自己的集合，Part 还要检查未解析 CDI Part。保留各域现有错误码及范围、引用和结构校验。[全图校验](../../../crates/zipzi-core/src/state/validation.rs#L218) · [参数规则](../../../crates/zipzi-core/src/model_validation/parameters.rs#L3) · [Part 规则](../../../crates/zipzi-core/src/model_validation/parts.rs)

**合入条件**　同域重复、重命名为自身、跨域同名、空 ID、与未解析 CDI 冲突都有回归覆盖。在仅含 250、500、1000 个参数的模型中把导出边距增加一个像素，同一台机器、同一 dev 构建各测 5 次 `validate_candidate()` 的中位数。旧基线分别约 4.2、8.8、33.0 ms。验收时记录前后结果，并确认查重访问次数随本域记录数线性增长。[CDI 冲突用例](../../../crates/zipzi-core/tests/cdi_display_info_tests.rs#L145) · [Mesh 唯一性用例](../../../crates/zipzi-core/tests/core_tests.rs#L94)

## 实施验证与兼容边界

每一批把新回归用例和对应改动一起合入。下表列出承载用例的现有测试入口，可在仓库根目录运行。

| 批次 | 聚焦测试命令 |
| --- | --- |
| 1 | `cargo test --locked -p zipzi-sdk --test authoring mesh_deform_motion::` 和 `cargo test --locked -p zipzi-sdk --test authoring scene_content::` |
| 2 | `cargo test --locked -p zipzi-core --lib state::frame_payload::tests` 和 `cargo test --locked -p zipzi-sdk --lib authoring::tests::domains` |
| 3 | `cargo test --locked -p zipzi-sdk --test authoring deformer_grouping::` |
| 4 | `cargo test --locked -p zipzi-core --test skeletal_rig` 和 `env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration modeling_edits_bone_handles_when_two_bone_ik_cannot_solve` |
| 5 | `cargo test --locked -p zipzi-core --test core_tests --test cdi_display_info_tests` |

五批改动均沿用现有 `.zipzi` 记录格式和 SDK 公共签名，无需项目文件迁移。第 1 批修正以后通过场景入口移动基础顶点的写入结果，第 2、4 批会改变受缺陷影响的现有模型的求值或手柄行为。Undo、Redo 和资源发布继续由 SDK 管理。

Core 全套、SDK 单元测试和方案的聚焦用例、Editor 视口用例均通过。另修复了在 `0ddf8215` 复现的四项 SDK 测试失败。完整 `cargo test --locked -p zipzi-sdk --test authoring` 重跑结果为 500 项通过、0 项失败、24 项按原配置忽略。

| 基线复现用例 | 修复 |
| --- | --- |
| `pending_blend_constraint_entries_pair_weights_by_id_and_export_explicitly` | CMO3 跳过待配置的 BlendShape 绑定，并报告省略原因 |
| `unsaved_psd_draft_exports_without_publishing_or_editing_the_session` | 验证严格导出的采样诊断，并用显式采用模型采样的候选验证 CMO3 和 CAN3 导出 |
| `psd_capture_can_edit_save_and_export_after_source_and_session_are_gone` | 验证严格 Runtime 导出的采样诊断，并用显式采用模型采样的快照验证两种格式的发布 |
| `deleting_the_last_bone_key_preserves_named_bindings_and_other_track_ids` | 将 Spine 零时长标记识别为来源元数据，允许编辑并保留原始时长信息 |

### 性能验收

在同一台 Apple M4 上，使用 Rust 1.99 的未优化测试构建并启用 `bench-instrumentation`。对仅含参数的已冻结模型，将导出外边距增加 1 像素，每轮计时前创建新 Builder。下表为每组 5 次 `validate_candidate()` 的中位数。查重计数按实测遍历的参数记录累加。

| 参数数 | 重构前 | 重构后 | 重构后查重访问次数 |
| ---: | ---: | ---: | ---: |
| 250 | 4.137 ms | 1.019 ms | 250 |
| 500 | 8.573 ms | 1.380 ms | 500 |
| 1,000 | 31.671 ms | 2.002 ms | 1,000 |

分组测试在同一份含 1,000 个三角网格的场景中，将 100 个根网格归入一个 Rotation。只测量 `group_deformer` 的调用，取 5 次分配次数和累计分配字节的中位数。

| 指标 | 重构前 | 重构后 |
| --- | ---: | ---: |
| `SceneWorkspace` 构造次数 | 2 | 1 |
| 分配次数 | 101,999 | 96,985 |
| 累计分配字节 | 8,718,917 | 8,371,438 |

其他改父级操作保留现有校验路径。此次对照仅测量分组，其他入口的迁移需要各自的几何对照和分配测量。
