# Motion Track 重构方案

以 `codex/spine` 的 `a4d18113` 为实施基线，原生文档版本为 v39。目标是让每条 `MotionClip` 持有一份有类型的轨道集合，时间轴、SDK 和导出器共享轨道身份与访问接口，播放时按通道语义求值。可直接用保留完整 Slot 的项目实施和验收。

本方案负责定义和求值能同时寻址 Slot、独立 Mesh 的绘制顺序轨。Spine 导入时何时移除 Slot、如何处理蒙皮归属，见[单 Mesh Slot 合并方案](spine-single-mesh-slot-merge.md)。

### v43 实施状态

原生文件的每条 Motion 已使用一个带 `kind` 的 `tracks` 数组。表达式内嵌的源场景使用相同格式。`binding_name` 独立保存，因此删掉最后一条骨骼轨道后仍能按原名绑定动作。读入旧项目时保留普通曲线的执行顺序与显式展示顺序。求值器和 SDK 继续使用各类型的载荷，文档查询和资源面板通过 `all_tracks()` 读取完整集合。[v43 编解码](../../crates/zipzi-project/src/codec/motion_tracks.rs) · [兼容性测试](../../crates/zipzi-project/tests/native_compatibility.rs)

## 代码走读

| 路径 | 当前行为 | 对设计的约束 |
| --- | --- | --- |
| 原生存储 | v22–v38 的文件使用分组布局。v39 起，Motion 在 `document.motions`。每条 `MotionClip` 已共享 ID、时间、事件、循环和淡入淡出，但普通曲线在 `tracks`，骨骼动画在 `skeletal.channels`。 | 改动边界是 Motion 内部。保留现有资源身份、注册关系、事件和导入绑定名。[格式读取](../../crates/zipzi-project/src/codec/state_decode.rs) · [MotionClip](../../crates/zipzi-contract/src/document/motion.rs) |
| 时间轴与创作 | 时间轴已经把两类数据投影到同一视图。普通轨道和骨骼轨道分两次遍历。Core 的 `track_order` 只校验普通轨道的排列；SDK 改时也分两路查找和修改键。 | 沿用现有轨道及键 ID、投影和编辑事务。首先统一查找与编辑能力查询，就能减少同一操作的重复分支。[时间轴投影](../../crates/zipzi-editor-core/src/timeline/projection.rs) · [显示顺序校验](../../crates/zipzi-core/src/model_validation/motions.rs) · [SDK 改时](../../crates/zipzi-sdk/src/motion_curve/retiming.rs) |
| 播放 | 编辑预览先采样参数，用参数计算骨骼基础姿势，再在该姿势上应用骨轨。Spine 标量轨在首键前保留基础值。槽选择和排序按阶跃采样，物理重置依赖经过的时间区间。 | 统一存储后，显示顺序、曲线求值、离散状态、跨时刻触发仍各有规则。连续播放、跳转和淡入淡出都要验证。[编辑预览](../../crates/zipzi-animation/src/motion_editing_preview.rs) · [骨骼采样与混合](../../crates/zipzi-animation/src/skeletal.rs) |
| 绘制顺序 | `DrawOrderKey.values` 保存 Slot ID 对应的整数优先级。`sample_slot_orders` 从 setup 开始，覆盖当前键列出的对象。绘制组本身已有 Mesh、Slot 和子组成员，并以组内位置处理同优先级。 | 可以复用现有绘制组。要扩展关键帧寻址、每帧的覆盖值和组内排序范围，单改导入器写入的 ID 不够。[关键帧契约](../../crates/zipzi-contract/src/skeleton/animation.rs) · [排序采样](../../crates/zipzi-core/src/skeleton/rig.rs) · [绘制组](../../crates/zipzi-core/src/evaluation/drawing.rs) |

上一轮重构已让骨骼通道归属 Motion，并支持混合改时和跨快照重绑。本提案沿用这些契约，进一步统一轨道表示、寻址与绘制对象目标。[统一原生创作模型的实施记录](../archive/plans/unified-native-document.md)

### 样本基线

`models/local/char000202/char000202.skel` 的两条动作都包含可编辑的动画数据。旧结构中仅读取 `motion.tracks` 得到的轨道数均为零。下表来自先前导入该文件生成的归档。

| Motion | 普通轨道 | 骨骼体系标量轨 | 附件轨 | 绘制顺序键 | 来源空间变形轨 |
| --- | ---: | ---: | ---: | ---: | ---: |
| idle | 0 | 312 | 27 | 0 | 0 |
| motion | 0 | 571 | 53 | 2 | 4 |

## 建议的原生轨道结构

保留一条 `MotionClip.tracks`。每个元素包含稳定的轨道 ID 和一个有类型的载荷。由载荷决定目标类型、关键帧值、允许的编辑操作。下表是拟定的语义，磁盘字段名和 Rust 类型名可在契约评审时确定。

| 轨道 | 目标和值 | 需要保留的语义 |
| --- | --- | --- |
| 标量 | 参数值、Part 透明度、模型通道、骨骼分量、约束分量、Slot 颜色分量 | 目标决定单位、合法范围、首键前行为和应用方式。例如骨骼位移作用在基础姿势上，Slot Alpha 有自己的取值范围。保留未解析的导入运行时标签。 |
| 绘制顺序 | 每个键携带一组有类型的目标及整数优先级，目标首批支持 Slot 和独立 Mesh | 一个时刻的一次换序可整体选中、改时和撤销。稀疏键、组边界和同优先级的处理见下文。 |
| 附件选择、序列帧 | Slot 选择 placeholder 或空值；序列保留目标、模式、索引与时间参数 | 空附件、首键之前和循环序列应分别表达。 |
| 变形 | Mesh 或控制形状，保留目标允许的键载荷 | 区分来源空间的逐影响项偏移与原生顶点偏移，保留顶点及影响项身份、共享变形来源和求值顺序。 |
| 物理重置 | 约束与触发时间 | 保留跨越关键帧、循环和 seek 的既有语义。普通 MotionEvent 继续由 clip 的事件集合持有。 |

v42 的 `draw_order` 轨沿用原轨道与关键帧 ID。`values` 按 Slot ID 存储绝对优先级，新增的 `mesh_values` 按独立 Mesh ID 存储同类数值。读入旧键时，Mesh 覆盖表默认为空。下面摘取一个键的两个条目，并用对象名代替 UUID。

```json
{
  "id": "<原 0.4 秒键 ID>",
  "time": 0.40000004,
  "values": {"<保留的 Slot ID>": 5},
  "mesh_values": {"<leg_R_2 的 Mesh ID>": 17}
}
```

### 标量轨道与插值

标量轨道在每个时刻输出一个数，例如参数值或骨骼旋转角。关键帧身份、查找和改时可以共用，区间仍需表达线性、阶跃、普通 Bézier、Auto Smooth、Frame Step 及 Spine 已保存的采样点。

v41 的 Spine 导入器把每段曲线的两个时间／值手柄保存到 `ScalarSegment.spine_bezier`。播放时按参数等距取九个内部点，再按来源顺序做时间插值。旧文件继续使用原有 `interior` 样本，保留时间回折和已编辑过的折线。整段改时同步变换手柄时间；在区间内插键时，为保留原有播放形状，将受影响区间拆成两段采样折线。[Spine 导入](../../crates/zipzi-spine/src/clips.rs) · [曲线表示](../../crates/zipzi-contract/src/skeleton/animation.rs) · [播放采样](../../crates/zipzi-animation/src/skeletal.rs)

首轮只统一轨道接口。区间求值器替换前，须用同一段曲线的关键帧和帧间时刻验证等价。轨道级淡入淡出、首键前基础值、扩展字段及来源哈希也属于迁移契约。

保留 `track_order` 的展示用途，扩展为统一轨道集合的排列。旧文件显式定义的普通轨相对顺序应保持，其他轨按旧投影的稳定遍历顺序补齐。用户重排只影响展示。事件、动作注册、空的可打键通道与持久化轨道分别有自己的身份，打开时间轴不会创建空轨。复制动作时为副本重新分配轨道和键 ID，重映射展示顺序，保留所驱动的模型对象 ID。[身份与来源绑定名](../../crates/zipzi-core/src/state/motions.rs) · [动作复制](../../crates/zipzi-core/src/model_validation/motion_authoring.rs)

### 绘制顺序轨的求值契约

- **每个键是该时刻的覆盖表。** 旧 Slot 键中缺席的目标回到 setup，空表重置全部。导入得到的独立 Mesh 要保留这个行为，包括首键前和循环回绕。一般原生 Mesh 若已有参数或 BlendShape 排序，建议显式排序键优先，未写覆盖时沿用原来的 Mesh 求值。对确有两种驱动的目标，应以混合用例固定优先级，再开放编辑。
- **一个可绘制成员只取一个覆盖值。** 带可切换附件的 Slot 统一控制当前显示成员。建议拒绝同一键同时指定 Slot 和它所属的 Mesh；首批只接受独立 Mesh 目标。跨组由各组现有范围与子组优先级处理。同优先级沿用所在绘制组的稳定成员次序。
- **绘制和编辑共用同一个结果。** 更新帧内优先级、组范围、最终绘制列表以及编辑器前后移动所用的排序。独立 Mesh 的动画也应能在没有 Rig 的原生项目中播放。[当前绘制优先级覆盖](../../crates/zipzi-core/src/evaluation/meshes.rs) · [组范围与并列排序](../../crates/zipzi-core/src/evaluation/drawing.rs)

## 实施与验收

| 阶段 | 可独立评审的交付 | 验收 |
| --- | --- | --- |
| 1．统一访问 | 在现有存储之上提供只读轨道视图，包括 ID、目标、键和编辑能力。接入时间轴枚举、查询、选中和改时，复用 `MotionKeyRef` 和既有增量投影。 | 用包含参数、骨骼、排序、变形的混合 clip 核对轨道和键 ID。混合改时、冲突回滚、Undo 及选择保持与基线一致。 |
| 2．绘制顺序 | 扩展排序目标、准入校验、按快照绑定及每帧求值。在小型原生夹具中直接创建混合 Slot/Mesh 排序键。 | 首键前、键边界、空键、稀疏键、重复目标、同优先级、跨组、无 Rig 的独立 Mesh，以及与参数或 BlendShape 排序叠加的规则均有断言。 |
| 3．切换存储 | 新版本写入一份轨道集合。同步切换 Core、SDK、Runtime、Python 生成值、索引、动作复制及引用清理。 | 受支持的旧项目打开、另存、重开保持身份、锁、来源哈希、表达式所持源场景与求值结果。 |
| 4．创作及导出 | 按轨道能力提供曲线编辑、离散切换和整体排序键改时。motion3 与 CAN3 按目标和载荷判断能否表示轨道。 | 加载、编辑、Undo、重开、导出覆盖同一条混合 clip。可表达的输出与旧实现等价，其余走现有拒绝或有损报告流程，诊断定位到 clip、track 和目标。 |

### 第一阶段实施记录

`MotionClip::all_tracks()` 统一枚举普通曲线、骨骼和约束标量、Slot 颜色、附件、绘制顺序、序列、变形及物理重置。每条轨道提供带身份的键、时刻和可选标量值。时间轴按类型建行，SDK 混合改时和 Core 身份检查共用同一轨道视图。[轨道契约](../../crates/zipzi-contract/src/document/motion_tracks.rs) · [混合改时](../../crates/zipzi-sdk/src/motion_curve/retiming.rs)

用原始 `char000202.skel` 重新导入、保存并重开，`idle` 有 339 条轨道、2,210 个键，`motion` 有 629 条轨道、2,960 个键。两条动作的 3,779 段标量 Bézier 从手柄还原的 34,011 个内部点与历史归档逐点一致。4 条来源空间变形轨上的 7 段插值也与历史归档一致。绘制顺序目标扩展和单 Mesh Slot 合并留在后续阶段。

**格式迁移。** 基线读取 v22 专用布局、v23–v38 分组布局和 v39 扁平布局。改写 `MotionClip` 类型时保留各旧入口的 DTO，延用旧版本缺失轨道及键 ID 的补齐逻辑，以及对 v25–v37 含遗留骨骼附件记录项目的既有兼容边界。先按旧表示核验 opaque 来源哈希，再迁移到新表示，保留发现历史编辑的能力。绑定按 Motion ID、轨道类型和目标重建，目标变更后旧绑定须失效。暂存的偏好设置原型曾写出 v40；分配新版本号时避免与这一实验布局冲突。[格式读取](../../crates/zipzi-project/src/codec/state_decode.rs) · [motion3](../../crates/zipzi-project/src/motion.rs) · [CAN3](../../crates/zipzi-cmo3/src/can3.rs)

**交付给导入器的接口。** 能按动作枚举整组排序键，在候选文档中按有类型的对象 ID 重定向其中一项，保留轨道 ID、键 ID、时刻、优先级和其余条目。此接口通过播放、撤销、保存重开验证后，单 Mesh Slot 合并即可接入。

**验证入口。** 从[时间轴混合改时](../../crates/zipzi-editor-core/tests/cases/timeline/retiming.rs)、[Core 骨骼求值](../../crates/zipzi-core/tests/skeletal_rig.rs)、[原生格式兼容](../../crates/zipzi-project/tests/native_compatibility.rs)与 [motion3](../../crates/zipzi-project/tests/motion_tests.rs)扩展夹具。契约切换后运行 Contract 测试及 Python 生成漂移检查；对连续拖键和 scrub 比较候选、已呈现画面、骨架绑定及投影复用情况。[UI 性能验收](../references/ui-performance.md)
