# Editor 创作能力向 SDK 共享层迁移方案

已在 `codex/editor-sdk-authoring` 实施。设计基线为 `d7bbe513`。下文保留迁移前的行为与验收依据，本节列出当前可调用的接口。

## 已实现的入口

| 能力 | Rust / Python v4 入口 |
| --- | --- |
| M1 配权 | `EditMeshBinding` 接受 Bind、Auto 或 Update，`AdjustMeshWeights` 按稳定顶点 ID 设置目标骨权重。两种 Python 后端均公布 `mesh_binding_edits`。 |
| M2、M3、M9、M10 姿态与 Glue | `DisplaceMeshPose` 接受模型空间位移和明确的形状目标。`BlendEditTarget` 查询可写采样及其权重。`BindMatchedGlueVertices` 和 `PaintGlueWeights` 写入同一 Draft。Editor 的拖动复用捕获的反解数据。 |
| M4–M8 便利操作 | `PadMeshTexture`、`EditParameterKeyforms`、`CreateBoneSegment`、`PhysicsEdit::AppendNode` 写入候选。对候选调用 `WarpGridMetrics` 可读到与基线相比的采样误差。 |
| M11 自适应网格 | SDK 的 `adaptive_mesh` 模块承载 CPU 生成器，Runtime 直接调用。Python 的 `generate_editor_mesh` 返回可在 Draft 使用的 MeshGeometry，保留既有三种 stage。 |
| A1–A5 动画 | `MotionCurveEdit::PasteKeys` 消费捕获的关键帧及区间。`MeshDeformSample`、`AnimationDiagnostics`、`MotionRangeEvents`、`MotionIntervals` 分别读取变形、诊断、跨圈事件和出段编辑限制。 |
| Q1–Q5 影响分析 | `ParameterInfluences`、`BoneReparentDependencies`、`AnimationDeletionImpact`、`ParameterRuntimeId`、`ParameterExportDiagnostics` 可从带来源的查询读取。双快照报告将当前候选与该 Draft 的基线比较。 |

共享契约沿用 v4，原生文档版本沿用仓库基线。新宿主通过 `editor_sdk_authoring` 和 `editor_mesh_generate` 公布相应能力。命令参数、报告类型及生成的 Python 文档见[契约](../../crates/zipzi-contract/src/kernel_commands.rs)、[查询](../../crates/zipzi-contract/src/kernel_wire.rs)和[客户端参考](../../crates/zipzi-python/client/python/zipzi/docs/reference/index.md)。

**跨端复现。** Rust、Editor 画布与 Python 共用[稀疏配权样例](../../fixtures/sparse-weights.json)，分别检查 influence ID、绑定点、求值位置和 packed deform 的拒绝码。Python 的 `Lifecycle` 用例在 Local 和 Connected 上执行同一组命令，其中包含纹理扩边后回滚、保存重开、多目标关键形失败、建骨和物理节点、捕获后修改源键、跨圈播放、同名通道诊断、父 Warp 加 Glue 位移的可运行示例。参考生成器的 60 组输入在迁移前后逐项比较了顶点、位置、UV、三角形和边带环。[跨端用例](../../crates/zipzi-python/tests/test_kernel.py) · [生成器参考](../../crates/zipzi-sdk/src/adaptive_mesh/README.md)

**Auto 测量。** macOS arm64，未优化的开发构建，Python Local，32 × 32 网格、1,922 个三角形、8 根骨。先绑定并修改一个顶点，然后在独立进程中计时从新建 Auto Draft 到发布的单次操作。全网格用时 33.7 ms，进程峰值 RSS 56.1 MiB。单顶点用时 23.9 ms，进程峰值 RSS 60.6 MiB。两者在准备工程结束时的峰值分别为 55.2 和 59.5 MiB。小选区仍复用全网格的平均边长、距离和平滑结果，只缩小写入范围。

**验证记录。** 六个共享 crate 的单元、集成及文档测试合计通过 1,315 项。Editor 快速门禁通过 874 项，真实 UI 性能门禁通过 31 项，其中包含用分发样例在画布上拖动稀疏顶点并更新绑定。Python 套件通过 Local、Connected 和原生扩展发布检查，安装包分别通过 Runtime 测试宿主和真实 Editor 宿主检查，独立生成校验通过 14 项。额外运行完整 Editor UI 套件时，“关于”窗口更新用例在单独重跑时通过。紧凑菜单找不到 `parameters-create`、状态栏提示数量期望 2 而实际为 3，两项在迁移基线 `d7bbe513` 上均复现。

## 设计基线与首批交付

同一个工程、姿态、对象集合和操作参数，应让 Editor、Rust 调用方和 Python 脚本得到一致的模型结果或失败原因。当前 SDK 已经拥有正式 Session、Draft、历史和发布权，缺口主要在发布之前。Editor 已实现绑定、自动配权、更新绑定和调权。Rust 的 `set_mesh_skinning` 与 Python 的 `CommandSetMeshSkinning` 接收调用方构造好的整份蒙皮。脚本要复现 Editor 的形变，还需要共享「何时创建影响项、局部绑定点取在哪里、用哪个姿态计算」的规则。[仓库职责说明](../../MONOREPO.md) · [Editor 的配权实现](../../crates/zipzi-editor-core/src/document/weight_binding.rs)

首批交付**骨骼配权与重绑**，走通 Rust、Editor 和 Python 两种后端。第二批统一**捕获关键帧后的粘贴**，消除与现有 TransferKeys 的曲线合并规则重复。**姿态反解**单独交付，它需要确定编辑目标和空间，再处理多个变形来源的组合。只读查询可以按调用方需求独立合入。每批都替换对应 Editor 调用点、验证行为，然后删除已经失去调用方的旧逻辑。

## 能力清单与归属

以下编号用于对应迁移阶段和验收用例。每行链接指向当前实现。「共享」包括 Core、Animation、Project 与 SDK；各自负责模型规则、动画求值、资源以及事务组合。Editor 持有屏幕输入、焦点、选区、剪贴板、播放时钟和视图缓存。

### 建模与几何

| 编号 | 能力及现有边界 | 拟议交付与关键验收 |
| --- | --- | --- |
| M1 | Editor 计算绑定、自动配权、更新绑定及逐顶点调权，SDK 写入并校验蒙皮。相同目标权重可对应不同的局部绑定点。[绑定](../../crates/zipzi-editor-core/src/document/weight_binding.rs) · [权重重分配](../../crates/zipzi-editor-core/src/tools/bone_weights.rs) | Core 共享影响项计算，SDK 按编辑意图组合姿态求值、布局校验及 Draft 写入。下节列出稀疏输入、姿态与写入范围的验收基线。 |
| M2 | 从求值姿态的顶点位移反算可写坐标。Editor 将 Glue、蒙皮、BlendShape 和父 Warp／Rotation 的逆变换组合起来。[网格反解](../../crates/zipzi-editor-core/src/mesh_edit.rs) · [Glue](../../crates/zipzi-editor-core/src/mesh_edit/glue.rs) · [父空间](../../crates/zipzi-editor-core/src/control_edit/space.rs) | Core 提供纯求解，SDK 校验来源并写入指定形状。按稳定顶点 ID 输入模型空间位移，验证重求值后的位移、未选顶点的**创作数据**、奇异变换与弱影响拒绝。受 Glue 影响的邻点允许随正常求值移动。 |
| M3 | Glue 顶点自动配对。SDK 接收明确的顶点对，Editor 在显示姿态上执行唯一重合匹配。[匹配](../../crates/zipzi-editor-core/src/tools/manual_mesh/glue.rs) · [SDK 绑定](../../crates/zipzi-sdk/src/authoring/commands/glue.rs) | 共享匹配器返回稳定 ID 对，交给已有绑定命令。覆盖单对跨间隙、多对唯一匹配、重合歧义、端点已占用。 |
| M4 | 源纹理扩透明边并修正 UV。Editor 同时计算新像素和归一化 UV，随后在一个候选中换图并更新网格。[像素与 UV](../../crates/zipzi-editor-core/src/mesh_generation_alpha.rs) · [提交](../../crates/zipzi-editor-core/src/document/manual_mesh.rs) | 图像处理和尺寸检查复用 Project 资源路径，SDK 组合已有换图与重映射命令。验证非对称扩边、原像素与几何位置、零边距、共享纹理的适用条件、失败时图像和 UV 一起回滚。 |
| M5 | 给多个对象批量增删普通参数关键形。Editor 决定是否建绑定、补轴、插端点或中点，以及删除最后一个样本的降维策略。[批量编辑](../../crates/zipzi-editor-core/src/authoring/ordinary_binding.rs) | 在 SDK 接受显式目标 ID、参数值与操作，组合已有 BindingGridEdit。验证已有样本去重、多目标原子性、删除当前样本与删除整轴的差异。 |
| M6 | 比较 Warp 改密度前后的近似误差。Editor 分别采样基础形状、普通关键形、BlendShape，以及适用的 Bezier 控制器。[采样指标](../../crates/zipzi-editor-core/src/document/warp_grid.rs) | 共享查询接受基线和候选，分别报告形状数、采样数与测得的最大误差；保留「采样误差」含义。验证角点、非节点及控制器网格改变的样例。 |
| M7 | 从模型空间两端点建骨并挂接网格。Editor 反算父骨局部坐标、旋转与长度，组合建骨和保形换父级。[创建计划](../../crates/zipzi-editor-core/src/authoring/scene_creation.rs) | SDK 便利操作接受明确的 Part、父骨、端点、姿态和网格列表。创建默认 Part、命名及选取由调用方决定。验证旋转父骨、已有蒙皮、Slot 成员和事务失败。 |
| M8 | 按物理链末节点追加节点。Editor 复制末节点、重新分配 ID、将半径至少设为 1，再沿 Y 推进该半径。[追加节点](../../crates/zipzi-editor-core/src/authoring/physics.rs) | 作为低优先级的 SDK 便利方法组合已有 InsertNode，并将默认策略写入接口说明。保留显式传入节点的底层入口。 |
| M9 | 解析当前姿态可写入的 BlendShape 关键形。Editor 结合指定绑定或参数、存储采样位置、有效贡献数和权重选出目标。显式选中中性点会落回基础或普通形状。[目标解析](../../crates/zipzi-editor-core/src/control_edit.rs) | 为 M2 提供独立查询，接收可选的显式目标，返回目标与权重、需要指定目标的原因或不可编辑原因。覆盖多贡献、恰在采样点、插值中间值、中性点和低权重。焦点由 Editor 翻译成输入。 |
| M10 | Glue 权重涂改。现有写入命令接收最终两侧权重；Editor 实现按比例、单侧、重新连接和释放等模式的数值规则。[模式与算法](../../crates/zipzi-editor-core/src/tools/glue.rs) | 提取「旧权重、模式、强度、方向 → 新权重」计算，复用 SDK 的 Glue 校验。验收零总量重新连接、单侧边界、导入舍入误差以及反向操作；笔触采样频率和落点仍由工具决定。 |
| M11 | Mesh Edit 的 Alpha 轮廓、边带、内部填充及已有网格再填充由 Editor Core 实现。Python 目前通过 Editor 注册的回调间接调用。[生成器](../../crates/zipzi-sdk/src/adaptive_mesh/mod.rs) · [已有网格填充](../../crates/zipzi-sdk/src/adaptive_mesh/existing.rs) | 将已获 MIT 使用授权的自适应生成算法迁入 zipzi-sdk。Editor 与两种 Python 后端共用一份实现。验收三种阶段、确定性、手工约束和既有顶点身份。 |

### M1 骨骼配权的现行行为与迁移问题

复核基线为稀疏配权修正 `406d8524` 和工具栏调整 `5c38cb68`。现有 Editor 已有真实画布回归，覆盖调权预览与撤销、刚性网格绑定后保存重开，以及更新绑定前后顶点的实际位移。工具栏的活动骨、绘制控件、选骨计数与绑定操作分组归 Editor。首批迁移要让 SDK 与脚本复用这些操作中的模型行为。[画布用例](../../crates/zipzi-editor/headless_tests/ui_performance/bone_weights.rs) · [工具栏](../../crates/zipzi-editor/src/viewports/brush_bar/weights.rs) · [当前 SDK 写入](../../crates/zipzi-sdk/src/authoring/commands/records.rs) · [Python 命令](../../crates/zipzi-python/client/python/zipzi/docs/reference/values-commands.md#zipzi-values-commandsetmeshskinning)

**同样把目标骨刷到 25%，先检查编辑前的绑定记录。** 文中「影响项」指某一顶点的 influence，包含稳定 ID、骨 ID、骨局部绑定点和权重。[调权与影响项分配](../../crates/zipzi-editor-core/src/tools/bone_weights.rs)

| 开始调权时的状态 | 当前 Editor 行为 | 迁移验收 |
| --- | --- | --- |
| 网格其他顶点已引用该骨，当前顶点缺项 | 首次刷入正权重时在该顶点追加一个可用 ID，局部点取骨原点 `(0, 0)`。 | 在单一原影响、无额外变形的设置姿态样例中，结果位置为原顶点位置的 75% 加目标骨世界原点的 25%。核对坐标和占比。 |
| 当前顶点已存该骨的零权重项 | 复用已有 ID 和局部点。同骨各项原总权重为零时，第一个已有项承接新增权重；原总量为正时按原比例分配。调回零保留记录。 | 对同一个顶点另建一份具有非零局部点的零权重记录。两份都刷到 25%，核对相同的按骨汇总值、各自的局部点及不同的求值位置。覆盖同骨多项与超过四项。 |
| 已有蒙皮，整张网格首次通过调权引入该骨 | 从设置姿态的绑定世界变换求出每个顶点在新骨下的局部点，为全网格准备零权重项；有效修改在同一笔提交。 | 选区外顶点也获得局部绑定点并保留既有权重。覆盖空笔、取消、奇异变换、ID 空位和一次 Undo，同时比较整网格布局和本笔实际改权的顶点。 |

**显式绑定、自动配权与更新绑定各有写入范围。** 显式首次绑定使用当前姿态中 Glue 作用前的顶点，按骨段距离和三角邻接平滑配权。带空间父级的刚性 Mesh 会在同一 Draft 中先保形解除父级。已有蒙皮再显式追加骨时，新影响项从零权重开始，按当前姿态记录绑定点。Auto 先在整网格计算权重，有选区时只写选中顶点；被写顶点可能补齐缺项。Update 面向整网格，按当前姿态重录局部点并扣除已由形状系统贡献的位移。同一顶点的权重和为正且与 1 相差超过 `1e-6` 时，Update 按比例归一化。分别验证首次绑定保形、Auto 选区外记录相等、旋转姿态中形状位移只计一次。[绑定、Auto 与 Update](../../crates/zipzi-editor-core/src/document/weight_binding.rs) · [Glue 前坐标](../../crates/zipzi-editor-core/src/picking/scene.rs)

**现有布局约束也是 API 行为。** 对有 packed deform 动画的 Slot 成员，Update 只更新已有影响项，保留稀疏布局；其他网格的 Update 可以为缺项补录当前姿态的绑定点。几何写入若改变被 packed deform 占用的影响项布局，Core 会以 `ATTACHMENT_INFLUENCE_LAYOUT_IN_USE` 拒绝。按稳定 ID 找回单个 influence，与保持 packed 通道要求的槽位顺序，是两项独立的验收条件。[布局身份](../../crates/zipzi-contract/src/skeleton.rs) · [Core 最终校验](../../crates/zipzi-core/src/state/topology.rs)

**首批 SDK 接口要解决的三个问题**

1. **操作输入。** 区分显式绑定、Auto、Update 和调整指定骨权重。SDK 从编辑前快照判定「全网格首次引用」「此顶点缺项」「已有零权重项」，契约明确使用设置姿态或当前姿态。Editor 将笔触换算成稳定顶点 ID 和目标权重；脚本直接给出同等输入。只有 Auto 与局部调权接受顶点作用范围。
2. **预览成本与一致性。** Editor 的每次有效移动仍把候选整份传给 `set_mesh_skinning`，已有复用逻辑会比较骨引用关系并决定能否复用对象索引。先量实际开销，再决定是否引入稀疏写入。迁移测试分别覆盖纯权重变化、零到正、首次引骨的整网格布局变化，并核对画布、控件与历史。[预览写入](../../crates/zipzi-editor-core/src/document/edits.rs)
3. **可重复的跨端验收。** 已有不依赖本地模型的单元测试区分缺项和显式零权重。真实导入网格的画布用例依赖 `models/local/char000202/char000202.skel`，缺文件会提前返回。为 Rust、Python Local 和 Connected 增加同一份可随仓库分发的小型稀疏样例，比较稳定 ID、权重、骨局部点及求值后的位置，分别跑更新绑定前后和 packed 布局拒绝路径。[单元用例](../../crates/zipzi-editor-core/src/tools/bone_weights.rs) · [导入模型画布用例](../../crates/zipzi-editor/headless_tests/ui_performance/bone_weights.rs)

2026-12-01 在当前工作树实跑 M1 基线，3 个调权单元用例、1 个旋转姿态更新绑定用例和 7 个真实 UI 入口用例全部通过。本地导入模型文件存在，稀疏顶点的更新绑定前后对照实际执行。上述结果覆盖 Editor 现状，Rust 与 Python 高层配权契约的对照属于迁移验收。

#### Auto 的权重算法、局限与 SDK 验收

迁移前的数值算法位于 Editor Core 的私有函数 `automatic_weights`，现在由 Core 提供。首次绑定用用户指定的同 Part 骨骼；在已有蒙皮上点 Auto，则按文档骨顺序取该 Mesh 引用过的全部骨骼，包括目前只有零权重记录的骨骼。两条路径使用同一套计算。顶点位置取当前姿态下 Glue 作用前的模型空间位置，骨段取该姿态下的骨原点和骨尖。因此在不同姿态点击 Auto，输入几何和输出权重都可能不同。[算法与调用点](../../crates/zipzi-sdk/src/authoring/commands/mesh_weights.rs) · [骨引用集合](../../crates/zipzi-contract/src/skeleton/relations.rs#L153)

1. **建立邻接与距离尺度。** 从三角形建立去重的双向边，取当前姿态下全网格的平均边长 `L`。距离正则项为 `r² = max((0.05 × L)², 10⁻²⁰)`。没有边时使用下限。
2. **计算每个顶点的初始权重。** 求顶点到每根有限骨段的最短欧氏距离 `d`；垂足超出骨段就取最近端点，零长度骨取骨原点。每骨得分为 `1 / (d² + r²)`，再除以该顶点对所有候选骨的得分之和。
3. **做一轮平滑。** 对每个顶点、每根骨，最终权重为 `0.85 × 本点初始权重 + 0.15 × 一环邻点初始权重的算术平均`。这一轮同时读取初始值；孤立顶点保留初始权重。中间运算使用 f64，权重表输出为 f32。[距离、归一化与平滑](../../crates/zipzi-core/src/skeleton/weights.rs)

可手算的数值基线：三角形顶点依次为 `(0,0)、(2,0)、(0,2)`，骨 A 从 `(0,0)` 到 `(0,2)`，骨 B 从 `(2,0)` 到 `(2,2)`。代入公式，A 的初始权重约为 `[0.996783, 0.003217, 0.996783]`，平滑后为 `[0.922265, 0.152252, 0.922265]`；B 取对应补数。只选择第二个顶点执行 Auto 时，A 的结果仍应为 `0.152252`，其余两个顶点沿用原绑定记录。

| 现有算法的边界 | 迁移决策与检验 |
| --- | --- |
| 相邻但断开的衣片可能互相串权。初始得分让所有候选骨参与，每个顶点到骨的距离只看空间位置。一环平滑沿拓扑边进行；各岛还共用全网格平均边长。 | 建立两个空间相邻、拓扑断开的岛，检查远侧骨的非零贡献和独立的一环平滑。若产品需要按岛指定候选骨或裁剪微小权重，作为显式的新策略另行评估。 |
| Auto 会为写入顶点补齐缺少的候选骨。新影响项用当前姿态和形状位移反算局部绑定点；已有局部点保持原值。同骨多个影响项按旧比例分摊，原总量为零时由首项承接。 | 分别验收普通稀疏网格与布局受 packed deform 占用的网格。前者核对权重、局部点和新增 ID；后者遇到布局变化须得到已有拒绝原因，正式绑定保持原值。[写入](../../crates/zipzi-sdk/src/authoring/commands/mesh_weights.rs) · [布局校验](../../crates/zipzi-core/src/state/topology.rs#L246) |
| 一次选中一个顶点也会计算整网格。设顶点数为 V、去重边数为 E、候选骨数为 B，建邻接后的求权与平滑耗时为 O((V+E)×B)，并持有 V×B 的初始值表与结果表。 | 先记录整网格和小选区的时间与峰值内存。小选区可只计算目标和一环所需的初始值，但须复用同一姿态的全网格平均边长；同一输入下逐项与全算结果比对。 |

**共享接口。** Core 提供纯求解函数，输入稳定顶点顺序、坐标、三角形和有序骨段，输出按顶点及骨 ID 对应的权重。SDK 的首次绑定与 Auto 命令复用该函数，负责捕获同源姿态、选择候选骨、分配影响项和 Draft 发布。Python 经 Runtime 调用同一实现。保留现有算法作为兼容基线，调参或替换算法单独评审。

**数值回归。** Core 用例检查手算三角形、零长度骨、孤点、重复共享边、对称等距骨，以及空间接近却拓扑断开的两个岛。Editor 的真实输入用例检查追加骨后获得正权重、选区外记录与保存重开。[纯求解用例](../../crates/zipzi-core/src/skeleton/weights.rs) · [画布 Auto 回归](../../crates/zipzi-editor/headless_tests/ui_performance/bone_weights.rs)

### M11 将 Mesh Edit 自适应网格生成器迁入 SDK

**实现与来源。** 项目方已确认取得相关算法的 MIT 使用授权。`zipzi-sdk` 提供自适应生成器，覆盖轮廓追踪、单／双／三层边带、细长区域处理、五种内部填充策略、约束三角化与已有几何再填充。SDK 现有 alpha mesh API 继续履行原有调用契约。模块与发布包 notices 保留 PSD2Live 作者、来源版本、文件映射和授权说明。现有参考输出按其单列的许可作为对照数据使用。授权范围对应本次迁移的算法，其他 Editor 文件按各自原有来源处理。[来源与实现差异](../../crates/zipzi-sdk/src/adaptive_mesh/README.md) · [第三方声明](../../THIRD_PARTY_NOTICES.md#psd2live-adaptive-mesh-generator)

| 操作 | 共享 SDK 的输入与结果 |
| --- | --- |
| 生成轮廓 `edges` | 输入宽高、逐行自上而下的单通道 alpha 和 MeshSettings，返回几何及生成的边界／边带环。位置使用左下原点的源图像素坐标，UV 相对源图归一化。 |
| 填充已有几何 `interior` | 输入已有 MeshGeometry、源图尺寸和设置，沿其已编辑的边界和用户约束填充。保留已有顶点的 ID、位置与 UV。既可接上一步的轮廓，也可直接接手工调整后的网格。 |
| 完整生成 `full` | 从 alpha 在一次调用中完成轮廓和内部填充。共享全部模式、默认值、裁切选项、拓扑验证和恢复策略。相同输入在同一构建中得到确定的结果。 |

**调用链。** Rust 公开类型化的 `generate_mesh`、`fill_existing_geometry` 等入口。Rust Editor 调用同一实现，保留纹理选择、工具栏、接受的轮廓、可取消预览及 Apply 操作。生成产出独立几何；把结果装入文档时继续使用现有 SDK 的重网格、依赖转移及 Draft 发布路径，扩边与 UV 处理衔接 M4。Runtime 负责解码、限制和错误映射并直接调用 SDK。Python 保留现有 `generate_editor_mesh()`、`editor_mesh_generate` 能力名和三种 stage，新版 Local 在无 Editor 时可用，Connected 沿用现有协议；连接旧宿主时继续按其能力表处理。[Editor 预览与写入](../../crates/zipzi-editor-core/src/mesh_generation.rs) · [现有协议适配](../../crates/zipzi-runtime/src/protocol/mesh_generation.rs)

**迁移顺序与验收**

1. 先以当前 Rust 生成器记录回归基线，再将纯 CPU 算法、设置与错误类型切到 SDK。用已有椭圆、孔洞、细带和凹形四类参考图覆盖三种边带和五种填充组合，核对连通分量、孔洞、像素覆盖与顶点预算。迁移前后的同构建 Rust 输出逐项比较顶点、UV、三角形和环；与上游参考比较沿用现有拓扑及覆盖指标。[参考用例](../../crates/zipzi-sdk/src/adaptive_mesh/tests.rs)
2. 将 Editor 的三种生成入口全部接到 SDK，覆盖已有手工边界和显式约束。验证连续预览可以替换或取消，Apply 仅增加一次历史，完整重建遇到受保护的 Glue 端点仍走原有检查。[Editor 集成测试](../../crates/zipzi-editor-core/tests/cases/mesh_generation.rs)
3. 将 Runtime 分派切到共享实现，在 Rust、Python Local 和 Connected 输入相同的 alpha 或几何，核对三阶段的几何结果。沿用协议的 4,194,304 源像素上限及原错误码，分别验证空前景、非法设置、超预算和输入几何无效。新版 Local 与 Connected 的测试须断言能力存在，生成前后 Session 与历史相同；显式 Draft 发布后再验收保存重开。旧宿主缺失能力的分支另测。[协议限制与错误](../../crates/zipzi-runtime/src/protocol/mesh_generation.rs) · [现有 Python 测试](../../crates/zipzi-python/tests/test_kernel.py)

### 动画与诊断

| 编号 | 能力及现有边界 | 拟议交付与关键验收 |
| --- | --- | --- |
| A1 | 时间轴粘贴自行重建 MotionClip，再整段写回。Core 的 TransferKeys 已支持按现存 ID 移动或复制。[剪贴板](../../crates/zipzi-editor-core/src/timeline/clipboard.rs) · [已有转移规则](../../crates/zipzi-core/src/model_validation/motion_authoring/transfer_keys.rs) | 在现有轨道编辑实现内共享区间合并逻辑，增加消费**捕获时的值**的操作。验证复制后源键被改、多个轨道、目标范围、存储精度碰撞、相邻和非相邻键、受限 Bezier、预设以及新键身份。 |
| A2 | 给定时刻、顶点和可选 influence，Editor 从参数、刚性附件通道和 deform 轨道组合出基准位置与偏移；SDK 已能写对应关键帧。[查询计算](../../crates/zipzi-editor-core/src/timeline/mesh_deform.rs) · [关键帧写入](../../crates/zipzi-sdk/src/motion_curve/mesh_deform.rs) | Animation 复用现有采样原语，SDK/Runtime 返回标明空间的 base 和 offset。对刚性网格、普通绑定、BlendShape 与加权 influence 做读写回验。 |
| A3 | 动画可用性诊断。Editor 静态扫描 Motion、Expression、Pose、Physics、附件；播放时与 Animation 产生的 coverage 文本做匹配。[静态扫描](../../crates/zipzi-editor-core/src/animation_resources.rs) · [播放诊断](../../crates/zipzi-animation/src/motion_tracks.rs) | 对静态和播放中的同一问题使用稳定代码、对象 ID、必要参数，区分文档缺口与宿主播放能力。保留旧文本输出的适配。验证改名、同名不同对象、播放前后去重和未知诊断。 |
| A4 | 在任意半开区间循环播放时，Editor 自算周期、局部时间和跨越的事件；整段 Motion 播放已有 Animation 实现。[范围播放](../../crates/zipzi-editor-core/src/animation/range.rs) · [整段播放](../../crates/zipzi-animation/src/motion_runtime.rs) | 在 Animation 提供给定区间和两个进度的纯事件枚举。保留尾段、完整周期次数和头段的压缩表示。验证起点事件、终点排除、恢复播放、跨多圈和帧对齐边界。Editor 决定何时接受呈现帧。 |
| A5 | 批量曲线编辑前判定哪些键有出段、哪些被锁、哪些插值适用。Editor 从时间轴投影计算，SDK 命令还要校验实际区间。[投影判定](../../crates/zipzi-editor-core/src/timeline/curve_settings.rs) · [曲线命令](../../crates/zipzi-sdk/src/motion_curve) | 提供按键 ID 与拟议操作查询的可编辑区间和阻塞原因，与写入共用判定。终点键、锁定另一端、骨骼轨道、受限曲线转换分别验收。混合值的展示与事件选区继续由时间轴处理。 |
| Q1 | 参数的直接与间接影响路径由 Editor 从参数绑定、变形父级、蒙皮与 Glue 关系遍历得到。[关系遍历](../../crates/zipzi-editor-core/src/objects/influences.rs) | Core/SDK 提供含关系类型及稳定 ID 的路径查询。明确区分唯一目标数和路径数；保留同目标的不同路径，限制回环、深度与单页工作量。Editor 复用既有缓存失效策略。 |
| Q2 | 骨骼换父级前，Editor 经对象关系寻找受影响的后代、几何与 Motion；正式写入已在 SDK。[影响分析](../../crates/zipzi-editor-core/src/authoring/bone_parent.rs) · [骨骼命令](../../crates/zipzi-sdk/src/authoring/commands/resources.rs) | 共享查询返回依赖对象及关系证据。这个报告描述依赖范围；若要量化动作失真，另需指定姿态与采样时间。覆盖跨层级加权网格、一个 Motion 多条引用的去重。 |
| Q3 | 删除／解散动画资源后，Editor 比较基线与候选，区分删除、移到根、保留的注册、内容和关联资源。[删除报告](../../crates/zipzi-editor-core/src/authoring/animation_management.rs) | 在 SDK 复用真实编辑结果生成影响报告。覆盖删除注册但保留 Clip、解散组保留注册、删除 Clip 连带轨道／键／事件。读报告和最终提交绑定同一候选。 |
| Q4 | 参数表单预检重复处理了 Core 已校验的 runtime ID 占用，包括未解析 CDI 项。[表单](../../crates/zipzi-editor-core/src/parameter.rs) · [Core 约束](../../crates/zipzi-core/src/model_validation/parameters.rs) | 共享层返回面向字段的原因，复用提交校验。先对照 Editor 附加的名称、显示精度和分组要求，保留已有 SDK 接受的输入范围。覆盖编辑时排除自身和未解析 CDI 冲突。 |
| Q5 | 参数命名空间变化后的跨格式导出预检。格式导出器已共享，Editor 执行候选、逐资源调用导出器并判断新增问题。[导出预检](../../crates/zipzi-editor-core/src/parameter_export.rs) | Project 汇总 CDI、Physics、Model3、Motion 和 Expression 的资源诊断；SDK 比较来源明确的快照。按资源身份和代码比较，区分既有与新增错误；候选本身无效时返回对应错误。 |

## 接口设计与兼容性

- **读与写。** 从一个快照即可计算的结果走类型化查询或现有采样任务；修改模型的意图走 Draft 命令。双快照报告先以 Rust 接口接受基线和候选，远端优先用 Draft 自身的基线与当前候选绑定二者。大量路径或诊断按稳定次序分页。资源扩边和复杂求解沿用现有作业、取消及大小限制。[契约入口](../../crates/zipzi-contract/src/kernel_wire.rs) · [Runtime 查询分派](../../crates/zipzi-runtime/src/query.rs)
- **来源与单位。** 明确传入模型、网格局部或骨局部坐标、参数值、动画时间、顶点／influence ID。Editor 从已呈现的姿态捕获输入，脚本从已知快照构造同样的输入。SDK 复核 DraftSource、稳定 ID、锁和图完整性，失败后遵循现有 Draft 生命周期。[SDK 事务说明](../../crates/zipzi-sdk/README.md)
- **高频编辑。** Editor 在手势开始时捕获基线、目标与求解所需数据，同一 Draft 接受连续预览。基线相对的编辑每次按基线计算；具有累计语义的笔刷由调用方传入该笔的累计输入。Rust Editor 可直接调用共享实现，逐顶点运算留在 Rust。松手发布一次，取消丢弃候选。
- **对外发布。** 在现有 Command、Query 或 Sample 家族中添加必要变体，沿用已有低层入口。返回结构与字段语义进入 contract 和 Python 生成文档。Local 与 Connected 对已支持的能力返回等价结果；旧宿主通过可探测的能力或明确的不支持结果处理新请求。协议请求扩展与文档持久化分别验收。[生成说明](../../crates/zipzi-contract/README.md) · [Python 客户端](../../crates/zipzi-python/client/python/zipzi/README.md)
- **格式与来源。** 以上操作可以写入现有模型记录，计划按此保持原生格式版本。若实施中确需新增持久字段，单列格式变更，覆盖支持版本打开、当前格式保存和重开，遵守 v22 起及 v25–v37 旧骨骼附件的兼容边界。Editor 三个 crate 源文件有 GPL 来源；共享实现优先复用已有 MIT 原语，逐项记录实现和测试素材来源。直接迁移代码时须有相应授权并保留 notices。[仓库入口](../../AGENTS.md) · [组件来源](../../LICENSING.md)

## 交付顺序

| 阶段 | 可合入的工作范围 | 退出条件 |
| --- | --- | --- |
| 0 · 建立基线 | 为首批能力记录当前 Editor 的模型输入、动作和预期输出。优先复用已有测试。将有意的交互默认值与必须保持的模型约束分别记入用例。 | SDK 贡献者能用合成工程复现，比较稳定 ID、数值、受影响记录、错误及历史，而无需依赖截图。 |
| 1 · 配权纵向交付 | M1 先共享缺项、显式零权重和整网格首次引骨的处理，再接入显式 Bind、Auto 与 Update。复用现有 Editor 工具与回归，贯通 Draft、契约和 Python。 | 同一用例从 Rust、Editor 和 Python Local／Connected 得到相同的影响项布局及等价的求值位置。连续两次移动更新候选、呈现和权重控件；取消恢复，松手后一次 Undo 恢复原状态。[已归档的交互设计](../archive/plans/bone-weight-tool.md) |
| 1B · 自适应网格生成 | M11 可与配权独立交付。依次迁移 SDK 纯生成器、切换 Editor 工具、接通共享 Runtime 与 Python Local／Connected。 | 三阶段通过同源样例，手工约束、确定性、预算及 Undo 行为通过专项验收，发布包包含对应来源声明。 |
| 2 · 动画写入与采样 | A1 先定义捕获载荷和轨道合并，再替换 Editor 的整段写回；A2 单独接入采样。A3 可并行作为只读改动。 | 曲线与游离控制点的行为通过基线对照，失败不发布，同一静态／播放问题可按稳定身份关联。[已有 Motion 测试](../../crates/zipzi-sdk/src/motion_curve/tests.rs) |
| 3 · 姿态反解 | 先 M9 确定可写目标，再 M2 依次覆盖无约束、父变形器、蒙皮、Glue 与组合求解。M3、M10 可按各自边界独立接入。 | 经过真实 Editor 拖动和脚本两条路径重求值；验证拓扑与无关投影的重建计数、失败原因及旧来源失效。[组合求解基线](../../crates/zipzi-editor-core/src/mesh_edit/tests.rs) |
| 4 · 只读分析 | Q1、Q2 先复用关系遍历，Q3 使用实际候选差异；Q4、Q5 各自复用验证器和导出器。M6、A5 作为专项预检接入。 | 已发布与候选查询均有来源；结果可分页或受界限约束。界面和脚本用同一语料得到相同的对象身份、错误码及指标。 |
| 5 · 便利操作与播放 | 按脚本调用场景分别交付 M4、M5、M7、M8、A4。只有数值算法的部分可先发布为共享 Rust 函数，确定远端输入输出后再投影。 | 每项有一个可运行的调用示例及失败用例；Editor 在切换后移除相应算法副本。 |

## 验证与切换

1. **模型正确性。** 以 M1 表中的三组调权输入为基线，再覆盖断开网格岛、旋转父骨和带 packed deform 的 Slot 成员。对粘贴记录复制时的键值和区间，修改源键后再粘贴，分别比较新 ID 的唯一性、端点、控制点、Frame Step 和采样结果。M2 用当前已有的非线性父 Warp 加 Glue 样例验证正向重求值。身份与未请求写入的记录精确比较，数值采用各算法测试中明确的容差。[配权行为样例](../../crates/zipzi-editor-core/src/tools/bone_weights.rs) · [反解测试](../../crates/zipzi-editor-core/src/mesh_edit/tests.rs)
2. **事务与资源。** 在真实入口分别覆盖成功、无变化、失败、取消和过期来源；检查模型、历史和资源引用。M4 注入换图前后的失败，M5 在同批第二个对象上失败，均核对正式 Session 保留操作前快照。操作成功后 Undo、Redo 并保存重开，核对数据与资源对应。
3. **共享契约。** Rust 检查领域行为，Runtime 检查序列化、来源与失败语义，Python 检查生成签名、类型和两个后端。SDK 客户端向较旧宿主调用新增能力时应能识别不支持。M11 在新版 Local 和 Connected 均需可用，同时覆盖旧宿主的能力协商。
4. **Editor 回归。** 对变更的连续输入运行真实 UI 性能门禁，至少覆盖开始、连续两次移动、释放、取消与 Undo。检查候选和显示的几何／权重一致，面板数据随动；记录无关投影重建和全 Editor 通知。发布切换前保留旧行为用例，避免在生产中并行运行两套算法。[UI 性能约定](../references/ui-performance.md)

从仓库根目录按本批改动选择门禁。M1 当前基线结果记录在配权小节，其他命令供对应阶段实施时使用。

```sh
# 现有 Glue 数值边界、骨权重工具和 Editor 反解基线
cargo test --locked -p zipzi-sdk --lib glue_weight
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --lib bone_weights::
cargo test --locked -p zipzi-core --lib skeleton::weights::
cargo test --locked -p zipzi-sdk --lib sparse_weights_are_distinct
./tools/test-editor.sh ui headless_tests::ui_performance::bone_weights::
./tools/test-editor.sh fast mesh_edit::

# 若改动连续输入、契约或 Python 投影，选择对应门禁
./tools/test-editor.sh ui headless_tests::ui_performance
cargo test --locked -p zipzi-contract
uv run --locked python crates/zipzi-python/tools/generate.py --check
./tools/test-sdk.sh python
./tools/test-sdk.sh python-connected
```

每个迁移提交应能独立回退 Editor 的调用切换。新增 SDK 操作一旦对外发布，进入后续兼容验证范围。完成的判断依据是共享实现、实际调用入口和同一组行为用例均已落地。
