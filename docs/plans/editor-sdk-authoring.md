# Editor 创作能力向 SDK 共享层迁移方案

状态为设计提案。基线为 2026-12-01 的仓库工作树。下文的接口形态、交付顺序和测试要求均为拟议设计。

## 目标与首批交付

同一个工程、姿态、对象集合和操作参数，应让 Editor、Rust 调用方和 Python 脚本得到一致的模型结果或失败原因。当前 SDK 已经拥有正式 Session、Draft、历史和发布权，缺口主要在发布之前。比如 Editor 能从指定骨段计算顶点权重，脚本拿到的却是写入完整蒙皮记录的接口。给 Python 再包一层这个写入接口，仍然无法复现配权结果。[仓库职责说明](../../MONOREPO.md) · [Editor 的配权实现](../../crates/zipzi-editor-core/src/document/weight_binding.rs)

首批交付**骨骼配权与重绑**，走通 Rust、Editor 和 Python 两种后端。第二批统一**捕获关键帧后的粘贴**，消除与现有 TransferKeys 的曲线合并规则重复。**姿态反解**单独交付，它需要确定编辑目标和空间，再处理多个变形来源的组合。只读查询可以按调用方需求独立合入。每批都替换对应 Editor 调用点、验证行为，然后删除已经失去调用方的旧逻辑。

## 能力清单与归属

以下编号用于对应迁移阶段和验收用例。每行链接指向当前实现。「共享」包括 Core、Animation、Project 与 SDK；各自负责模型规则、动画求值、资源以及事务组合。Editor 持有屏幕输入、焦点、选区、剪贴板、播放时钟和视图缓存。

### 建模与几何

| 编号 | 能力及现有边界 | 拟议交付与关键验收 |
| --- | --- | --- |
| M1 | 骨骼绑定、自动配权、重绑和指定骨权重。Editor 算骨段距离、三角邻接平滑、局部绑定点及剩余权重，再调用 SDK 写蒙皮。[绑定](../../crates/zipzi-editor-core/src/document/weight_binding.rs) · [权重重分配](../../crates/zipzi-editor-core/src/tools/bone_weights.rs) | Core 计算，SDK 以网格、骨骼、顶点范围及姿态执行。首次绑定、追加零权重骨、重新配权、捕获当前姿态分别覆盖。验证同骨多个 influence 的比例、ID、顺序和局部点，已有 deform 引用持续有效。 |
| M2 | 从求值姿态的顶点位移反算可写坐标。Editor 将 Glue、蒙皮、BlendShape 和父 Warp／Rotation 的逆变换组合起来。[网格反解](../../crates/zipzi-editor-core/src/mesh_edit.rs) · [Glue](../../crates/zipzi-editor-core/src/mesh_edit/glue.rs) · [父空间](../../crates/zipzi-editor-core/src/control_edit/space.rs) | Core 提供纯求解，SDK 校验来源并写入指定形状。按稳定顶点 ID 输入模型空间位移，验证重求值后的位移、未选顶点的**创作数据**、奇异变换与弱影响拒绝。受 Glue 影响的邻点允许随正常求值移动。 |
| M3 | Glue 顶点自动配对。SDK 接收明确的顶点对，Editor 在显示姿态上执行唯一重合匹配。[匹配](../../crates/zipzi-editor-core/src/tools/manual_mesh/glue.rs) · [SDK 绑定](../../crates/zipzi-sdk/src/authoring/commands/glue.rs) | 共享匹配器返回稳定 ID 对，交给已有绑定命令。覆盖单对跨间隙、多对唯一匹配、重合歧义、端点已占用。 |
| M4 | 源纹理扩透明边并修正 UV。Editor 同时计算新像素和归一化 UV，随后在一个候选中换图并更新网格。[像素与 UV](../../crates/zipzi-editor-core/src/mesh_generation_alpha.rs) · [提交](../../crates/zipzi-editor-core/src/document/manual_mesh.rs) | 图像处理和尺寸检查复用 Project 资源路径，SDK 组合已有换图与重映射命令。验证非对称扩边、原像素与几何位置、零边距、共享纹理的适用条件、失败时图像和 UV 一起回滚。 |
| M5 | 给多个对象批量增删普通参数关键形。Editor 决定是否建绑定、补轴、插端点或中点，以及删除最后一个样本的降维策略。[批量编辑](../../crates/zipzi-editor-core/src/authoring/ordinary_binding.rs) | 在 SDK 接受显式目标 ID、参数值与操作，组合已有 BindingGridEdit。验证已有样本去重、多目标原子性、删除当前样本与删除整轴的差异。 |
| M6 | 比较 Warp 改密度前后的近似误差。Editor 分别采样基础形状、普通关键形、BlendShape，以及适用的 Bezier 控制器。[采样指标](../../crates/zipzi-editor-core/src/document/warp_grid.rs) | 共享查询接受基线和候选，分别报告形状数、采样数与测得的最大误差；保留「采样误差」含义。验证角点、非节点及控制器网格改变的样例。 |
| M7 | 从模型空间两端点建骨并挂接网格。Editor 反算父骨局部坐标、旋转与长度，组合建骨和保形换父级。[创建计划](../../crates/zipzi-editor-core/src/authoring/scene_creation.rs) | SDK 便利操作接受明确的 Part、父骨、端点、姿态和网格列表。创建默认 Part、命名及选取由调用方决定。验证旋转父骨、已有蒙皮、Slot 成员和事务失败。 |
| M8 | 按物理链末节点追加节点。Editor 复制末节点、重新分配 ID、将半径至少设为 1，再沿 Y 推进该半径。[追加节点](../../crates/zipzi-editor-core/src/authoring/physics.rs) | 作为低优先级的 SDK 便利方法组合已有 InsertNode，并将默认策略写入接口说明。保留显式传入节点的底层入口。 |
| M9 | 解析当前姿态可写入的 BlendShape 关键形。Editor 结合指定绑定或参数、存储采样位置、有效贡献数和权重选出目标。显式选中中性点会落回基础或普通形状。[目标解析](../../crates/zipzi-editor-core/src/control_edit.rs) | 为 M2 提供独立查询，接收可选的显式目标，返回目标与权重、需要指定目标的原因或不可编辑原因。覆盖多贡献、恰在采样点、插值中间值、中性点和低权重。焦点由 Editor 翻译成输入。 |
| M10 | Glue 权重涂改。现有写入命令接收最终两侧权重；Editor 实现按比例、单侧、重新连接和释放等模式的数值规则。[模式与算法](../../crates/zipzi-editor-core/src/tools/glue.rs) | 提取「旧权重、模式、强度、方向 → 新权重」计算，复用 SDK 的 Glue 校验。验收零总量重新连接、单侧边界、导入舍入误差以及反向操作；笔触采样频率和落点仍由工具决定。 |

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

**自适应网格生成单列为宿主能力。** Python 的 generate_editor_mesh 调用 Runtime 的可选服务，目前 Editor 注册了 GPL 的 PSD2Live 派生实现。本地 MIT SDK 另有 alpha mesh 算法。继续公布 capability 和缺服务时的错误；若需要 Local 也支持同一接口，另行决定可分发实现及输出契约，单独验收边界环、孔洞和顶点预算。这个决策独立于上述迁移。[生成器来源](../../crates/zipzi-editor-core/src/adaptive_mesh/README.md) · [宿主注册](../../crates/zipzi-editor/src/host.rs) · [协议分派](../../crates/zipzi-runtime/src/protocol/mod.rs)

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
| 1 · 配权纵向交付 | M1 先做已绑定骨的权重修改，再处理自动配权、首次绑定与重绑。贯通共享算法、Draft、契约、Python 及 Editor 工具。 | 同一用例从 Rust、Python Local／Connected 得到等价蒙皮。连续两次移动更新候选、呈现和权重控件；取消恢复，松手后一次 Undo 恢复原状态。[交互基线](bone-weight-tool.md) |
| 2 · 动画写入与采样 | A1 先定义捕获载荷和轨道合并，再替换 Editor 的整段写回；A2 单独接入采样。A3 可并行作为只读改动。 | 曲线与游离控制点的行为通过基线对照，失败不发布，同一静态／播放问题可按稳定身份关联。[已有 Motion 测试](../../crates/zipzi-sdk/src/motion_curve/tests.rs) |
| 3 · 姿态反解 | 先 M9 确定可写目标，再 M2 依次覆盖无约束、父变形器、蒙皮、Glue 与组合求解。M3、M10 可按各自边界独立接入。 | 经过真实 Editor 拖动和脚本两条路径重求值；验证拓扑与无关投影的重建计数、失败原因及旧来源失效。[组合求解基线](../../crates/zipzi-editor-core/src/mesh_edit/tests.rs) |
| 4 · 只读分析 | Q1、Q2 先复用关系遍历，Q3 使用实际候选差异；Q4、Q5 各自复用验证器和导出器。M6、A5 作为专项预检接入。 | 已发布与候选查询均有来源；结果可分页或受界限约束。界面和脚本用同一语料得到相同的对象身份、错误码及指标。 |
| 5 · 便利操作与播放 | 按脚本调用场景分别交付 M4、M5、M7、M8、A4。只有数值算法的部分可先发布为共享 Rust 函数，确定远端输入输出后再投影。 | 每项有一个可运行的调用示例及失败用例；Editor 在切换后移除相应算法副本。自适应网格走单独的宿主能力决策。 |

## 验证与切换

1. **模型正确性。** 对配权使用带重复 influence、两块断开网格岛及旋转父骨的样例。对粘贴记录复制时的键值和区间，修改源键后再粘贴，分别比较新 ID 的唯一性、端点、控制点、Frame Step 和采样结果。M2 用当前已有的非线性父 Warp 加 Glue 样例验证正向重求值。身份与未请求写入的记录精确比较，数值采用各算法测试中明确的容差。[配权行为样例](../../crates/zipzi-editor-core/src/tools/bone_weights.rs) · [反解测试](../../crates/zipzi-editor-core/src/mesh_edit/tests.rs)
2. **事务与资源。** 在真实入口分别覆盖成功、无变化、失败、取消和过期来源；检查模型、历史和资源引用。M4 注入换图前后的失败，M5 在同批第二个对象上失败，均核对正式 Session 保留操作前快照。操作成功后 Undo、Redo 并保存重开，核对数据与资源对应。
3. **共享契约。** Rust 检查领域行为，Runtime 检查序列化、来源与失败语义，Python 检查生成签名、类型和两个后端。SDK 客户端向较旧宿主调用新增能力时应能识别不支持。宿主专有网格服务另测能力协商。
4. **Editor 回归。** 对变更的连续输入运行真实 UI 性能门禁，至少覆盖开始、连续两次移动、释放、取消与 Undo。检查候选和显示的几何／权重一致，面板数据随动；记录无关投影重建和全 Editor 通知。发布切换前保留旧行为用例，避免在生产中并行运行两套算法。[UI 性能约定](../references/ui-performance.md)

从仓库根目录按本批改动选择门禁。以下是实施时的命令，本提案的交付不代表这些实现测试已执行。

```sh
# 现有 Glue 数值边界、骨权重工具和 Editor 反解基线
cargo test --locked -p zipzi-sdk --lib glue_weight
./tools/test-editor.sh fast bone_weights::
./tools/test-editor.sh fast mesh_edit::

# 若改动连续输入、契约或 Python 投影，选择对应门禁
./tools/test-editor.sh ui headless_tests::ui_performance
cargo test --locked -p zipzi-contract
uv run --locked python crates/zipzi-python/tools/generate.py --check
./tools/test-sdk.sh python
./tools/test-sdk.sh python-connected
```

每个迁移提交应能独立回退 Editor 的调用切换。新增 SDK 操作一旦对外发布，进入后续兼容验证范围。完成的判断依据是共享实现、实际调用入口和同一组行为用例均已落地。
