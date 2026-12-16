# Function v3 · 将现有驱动、物理和约束迁入 Function

2026-12-16 · 阶段 0–8 已完成 · 迁移基线 `6f1b74fd4`（v55） · 当前原生工程 v56

**打开一份已经做好的角色，原有动作、表情、物理和约束照常工作。** 选中一缕头发，能看见谁在驱动它。修改源数据后，属性面板、Function Editor 和视口显示一致的结果。拖回两秒前再播放，头发应当沿同样的轨迹摆动。作者不需要重新接线，也不需要知道上一帧的粒子存在哪里。

[v1](function-v1.md) 把角色输入、形态和动作放进同一个模型。[v2](function-v2.md) 打通嵌套调用和参数横轴。[v2.5](function-v2.5.md) 已将角色参数联动和 Slider 调用存入 v55。[v2.6](function-v2.6.md) 统一了 Function Editor、视口和编辑目标。v3 在此基础上**补齐跨阶段的来源追踪，逐项将表情、物理和其余约束迁入 Function**。沿用现有数值算法，每批都要交付能从现有面板实际操作的工程。

[迁移清单](#迁移清单) · [交付顺序](#交付顺序) · [数据归属](#数据归属) · [状态和时钟](#状态和时钟) · [各系统怎样迁移](#各系统怎样迁移) · [编辑器与 SDK](#编辑器与-sdk) · [工程升级和回退](#工程升级和回退) · [验收](#验收)

**当前版本读入旧工程时保留原文件，保存时统一写 v56。** 需要保留 v55 原件时，使用「另存升级副本」。直接试用[双束工程](../../fixtures/function_v3/strands-v56.zipzi)可检查共用物理配置、独立的模拟状态和随激活时间变化的表情。[试用、交叉编辑和回退步骤](../../fixtures/function_v3/README.md)包含修订后的回退构建方法。

## 第一份可以试用的工程

[v55 对照工程与操作步骤](../../fixtures/function_v3/README.md)已留存。发梢工程与[组合播放测试](../../crates/zipzi-animation/tests/motion_preview/common.rs)共用构造和调度代码。保留循环动作 Cache、表情 Add、物理、Pose 和事件。再绑定一个随 `ParamY` 摆动的可见发梢网格，在 Y 接近零的区间布置足够密的形态样本。这个样例没有角色参数联动，另用 Joy 检查联动与物理的衔接。

```text
Cache [Composite] ─── ParamX ──┐
                              ↓
Add [Expression] ── +0.2 ─→ 混合后的 ParamX
                              ↓
                    PhysicsProbe [PhysicsRig] ← 上一步的粒子状态
                              ↓
                            ParamY
                              ↓
                      发梢 [MeshGrid]

同一动作的 Part1 透明度轨 ──→ Pose 分组 [Part0, Part1] ──→ 实际可见度
```

### 窗口中的操作

1. 在 Function Editor 打开 Cache，暂停在第 0 帧，选中 Add。进入只读结果预览，将标尺定位到第一轮的第 30 帧。选发梢，沿 `ParamY` 找到物理输出行，再沿输入找到 `ParamX` 的动作轨和表情贡献。发梢形态、物理设置、表情值各有自己的写入地址。
2. 从来源返回暂停的 Motion，在总览第 0 帧把 Add 的贡献从 `+0.2` 改为 `+0.4`。回到结果预览的第 30 帧，物理前的 X 应从 0.7 增至 0.9。原动作键不变。退出结果预览后撤销一次，再次预览应恢复原值和轨迹。
3. 用预览旁路开关比较物理前后的参数，不产生文档历史。另行进入 Setup，在物理面板禁用该组并撤销。试拉输入、取消、保存重开，原组、输入行、输出行和节点 ID 均保持不变。
4. 往回拖动再回到同一循环、同一局部时间，与相同输入的冷启动结果比较。展开属性区、绘制效果曲线、打开第二个视口都不会让头发多动一步。

阶段 1 已完成第 1 项的只读追踪和第 2 项的原命令验收。第 2、3 项先用原命令操作，随后分别用迁移后的表情和物理命令重复验证。第 4 项从基线开始持续回归。最后再用同一份工程做跨版本回退。

### 可复现的播放对照

[窗口结果预览](../../crates/zipzi-editor-core/src/animation/evaluation.rs)当前从 0 秒调度一个选中的动作，标尺按[循环编号和局部时间](../../crates/zipzi-animation/src/motion.rs)换算会话时间。Cache 为 30 FPS，第一轮第 30 帧是动作局部 1 秒，对应会话约 1.016667 秒。下面的双激活对照由测试程序执行。将时间表与工程分开保存，每次打开或编辑后从冻结文档新建 `MotionPreview`，按以下顺序注入，再按**会话秒数**调用 `seek`。工程不保存播放历史。

| 调用 | 目标和时间 |
| --- | --- |
| `schedule_motion` | 同一 Cache 在 0、2.4 秒各激活一次 |
| `schedule_expression` | 同一 Add 在 0.2、1.5 秒各激活一次，沿用淡入淡出 |
| `schedule_parameter_input` | 1.1 秒将 ParamX 设为 0.8 |

在 `6f1b74fd4` 的 `combined_cache_preview()` 上，只替换 Add 条目的 Value，分别从新会话依次调用 `seek(1.0)`、`seek(3.37)`、`seek(1.01)`、`seek(3.37)`。下表为已复现的 CPU 播放结果，发梢网格已加入回归，来源导航见阶段 1。

| 表情贡献 | 1 秒的 X | 1 秒的 Y | 3.37 秒的 X | 首次到 3.37 秒的 Y | 回拖后再到 3.37 秒的 Y |
| --- | ---: | ---: | ---: | ---: | ---: |
| +0.2 | 0.69166666 | -0.0046584588 | 0.6849999 | -0.0054869647 | -0.0054869647 |
| +0.4 | 0.89166665 | -0.0038300725 | 0.8849999 | -0.0054869647 | -0.0054869647 |

第 1 秒验证编辑确实传到了物理。首个推进步才激活动作，此时动作局部时间约为 0.983333 秒。3.37 秒验证回拖复现，必须同时检查 X、Y、动作局部时间和激活记录。再用三组对照检查时间表。

- **移除第二次动作激活。** 贡献为 `+0.2` 时，3.37 秒的 Y 不变，X 变为 0.85999995，局部时间从约 0.97 秒变为 1.32 秒。
- **移除第二次表情激活。** 两次激活引用同一表情。比较淡化重叠期间的有序队列和激活次数，保留重复 ID。仅比较 Y 会漏掉这次变化。
- **单独验证手动输入。** 原动作轨覆盖了 1.1 秒的输入。移除这次输入后，两种贡献下前 243 个 60 Hz 采样点的快照均未变。对照时取消两次动作激活，保留两次 Add（`+0.2`）和物理。实测 1.25 秒有手动输入时 X 为 1、Y 为 0.13501745，省略输入时 X 为 0.2、Y 约为 0.00001663。

### Joy 联动与物理

阶段 0 已从 [Joy v55](../../fixtures/function_v2_5/joy-v55.zipzi) 另存一份[带物理的副本](../../fixtures/function_v3/joy-v55.zipzi)。保留应用的逆依赖存储顺序。输入 Joy = 1、Smile = 0、EyeOpen = 1 时，先得到 Smile = 0.8，再得到 EyeOpen = 0.6。将 EyeOpen 输入改为 0.5，结果应为 0.3。核对[已有联动用例](../../crates/zipzi-project/tests/function_native/controls.rs)中的贡献路径、网格和两次重开。

在副本中增加范围为 −1 到 1、默认值为 0 的 ParamY，将 [30 FPS 物理组](../../fixtures/animation_cpu/thirty.physics3.json)的输入改接 EyeOpen，输出接 ParamY。两边都从默认姿势启动，不激活动作。联动会话在 0.5 秒将 Joy 设为 1，1 秒恢复 0。无联动的对照会话在相同时刻直接将 EyeOpen 设为 0.6、1。逐步比较物理输入、粒子和 ParamY。重复绘制、稳定化和回拖后，EyeOpen 均只混合一次。

保留[表情先写 0.5、角色再加 0.25](../../crates/zipzi-animation/tests/motion_preview/basic_playback.rs)的现有测试，验证物理读到 0.75。

## 迁移清单

判断一项能力迁到哪里，要分别看**谁保存源数据、谁执行计算、用户从哪里改它**。已有 `FunctionRecord` 包装或一根可打键的轨道，只说明其中一部分已接入。各领域的边界可从 [v53–56 持久化结构](../../crates/zipzi-project/src/codec/functions.rs)、[图的收集过程](../../crates/zipzi-core/src/state/function_data/collect.rs)和[实际播放顺序](../../crates/zipzi-animation/src/motion_preview.rs)核对。

| 系统 | v55 已有内容 | v3 要做的工作 | 继续由原系统负责 |
| --- | --- | --- | --- |
| Parameter、Motion、形态、BlendShape | 输入、组合、曲线、网格、权重约束和差分已入图 | 补齐跨阶段的来源查询，沿用原定义、键和样本 | 注册、分组、原始轨道和形态的专用编辑、几何求值 |
| Character Controls | 角色实例的 `Application.control` 保存混合方式和权重，`ControlPlan` 已编译依赖 | 将输入、贡献、权重来源和联动结果接入跨阶段追踪 | 依赖排序、同目标应用次序、归一化和 `ControlFrame` 复用 |
| Expression | 有源场景时保存私有动作，播放读取有序贡献项 | 每一项的值、目标、混合方式和顺序，提供可调用的表情组合 | 激活队列、过渡、淡化和格式扩展 |
| Live2D Physics | 一个 `PhysicsAsset`，含有序物理组 | 物理组定义、节点、输入映射、输出应用和组间依赖 | 粒子积分、插值、稳定化和检查点 |
| Pose | 独立的分组、链接及渐变配置 | 组选择、真实或虚拟输入、可见度输出及链接 | 随时间变化的透明度和原有互斥算法 |
| EyeBlink、LipSync、呼吸、鼠标跟随 | 效果轨可采样，自动驱动与映射分散在播放和编辑器 | 有序的效果应用、映射曲线、自动驱动的输入输出 | 随机调度、输入采集、覆盖与释放、预览开关 |
| IK、Transform、Path | 可打键通道已在 `Timeline`，求解配置在 `RigConstraint` | 求解参数、输入空间、读写目标和执行顺序 | 骨架层级、蒙皮激活、路径几何和原求解算法 |
| Slider | 独立实例、目标动作 Call 和应用已入图，支持向其他 Slider 写 Time、Mix | 复用实例，补齐求解位置、驱动骨、时间映射和串联写入的来源 | 约束顺序、采样和混合规则、v55 绑定校验 |
| Spine Physics | 骨骼弹簧、约束通道、重置轨 | 弹簧定义、骨骼输入、偏移输出、重置目标 | 骨架求解中的弹簧历史与步进 |
| 播放、事件和资源 | 动作库、时钟、事件游标、场景、外部文件 | 关联到明确的实例、激活、通道和调用路径 | 播放器负责调度和副作用，场景负责几何、材质、骨架及资源身份 |

两处容易重复迁移。BlendShape 的 `WeightConstraint` 已是函数，骨骼约束另有求解顺序。手工制作的 `Blink` 已经能被调用，自动眨眼仍有随机等待、闭合、停留和张开四个阶段。升级时保留两者各自的身份。

## 交付顺序

**先在 v55 工程上完成迁移，再开放需要 v56 的组合。** 下表每行可拆成多个提交。表中保留各阶段实施时的写入策略和验收目标，[阶段 8 的实测结果](#阶段-8-验收记录)单列在文末。

| 阶段 | 改动与用户可见成果 | 通过条件和退路 |
| --- | --- | --- |
| 0　冻结基线 | 留存 `6f1b74fd4` 构建、历史原件、v55 发梢、Joy 联动物理、Slider 串联骨架及各自时间表和轨迹 | 真实窗口能改表情、物理、约束并保存重开。测试程序独立复现双激活和手动输入对照 |
| 1　接通读取 | 扩展已有贡献查询，区分静态使用处、源采样和已呈现结果。先接通发梢到表情行的导航 | 未播放也能查写入者。Result 只读，显式切换目标后才能改源。求值、格式和历史规则不变 |
| 2　迁移表情 | 先迁 `ExpressionEntry`，贯通编辑器、SDK、导入、预览、导出和 v55 往返。用户在原表情行改值 | 既有队列逐帧相同，私有源场景可恢复。新构建存的 v55 能由基线构建修改，再交回新构建 |
| 3　接入状态与回放 | 以现有 `MotionPreview` 为入口，先调度原物理实现。增加调用身份、步进计数和只读输出 | 同一输入独立运行新旧调度，冷启动、缓存、子帧、取消和重复读取一致。此时物理源仍由旧记录持有 |
| 4　迁移角色物理 | 先迁单组，再迁串联组和启停。沿用原物理面板，能从输出返回输入或节点 | 通过联动后输入、组间读写、稳定化、禁用中间组和手动输入测试。v55 存回原物理结构 |
| 5　迁移 Pose 与交互驱动 | 先 Pose，再按效果组、呼吸、鼠标、自动眨眼分别切换。每项独立提交 | 真实与虚拟控制、淡化、输入覆盖、随机序列和结果曲线保持原行为。逐项可退回前一个可用构建 |
| 6　迁移骨骼约束 | 先接入现有 Slider 的来源与执行位置，再逐种迁入 IK、Transform、Path，最后迁骨骼物理与重置 | 新旧约束交错运行。Slider 串联、重排、皮肤切换、父子世界矩阵、重置和 Diamond 双格式对照通过 |
| 7　试写 v56 | 完成新格式读取和显式副本保存，先固定能读写完整新结构的回退构建。再开放表情调用、物理定义复用与局部状态 | 两个构建交叉编辑同一 v56 副本。普通新建、旧工程保存继续默认 v55，不可表达的改动先走升级副本 |
| 8　默认写 v56 | 单独切换默认写入和常规创建入口。最后按系统移除多余的旧写入逻辑 | 版本矩阵、真实 Editor 宿主、Python、外部交换和回退演练全通过。历史读取器长期保留 |

### 从哪几处开始改

| 第一批提交 | 改动边界 | 可独立验证的结果 |
| --- | --- | --- |
| 固定输入与输出 | 从 `combined_cache_preview` 提取工程构造和调度脚本，分别保存 v55 文件、时间表、预期轨迹和窗口操作步骤 | 基线构建打开工程并选择动作后能看到发梢摆动。单独复现[时间表对照](#可复现的播放对照)和[角色联动](#joy-联动与物理)，后续改动不自动刷新预期结果 |
| 从目标反查源 | 由 [`function_snapshot()`](../../crates/zipzi-core/src/state/function_data/wiring.rs) 和 Expression、Physics、Pose 投影构造只读索引。没有常驻 `function_program()` 时也能查普通动作轨和网格 | 未播放时可查 Y 的潜在写入者。按已呈现帧查实际贡献，能区分旁路、未激活及同一表情的多次激活 |
| 接到真实入口 | 扩展 [Inspector 来源菜单](../../crates/zipzi-editor/src/panels/properties/functions.rs)的可见条件和导航，接通 Function Editor 返回路径与 SDK。沿记录 ID 进入已有控件 | 从发梢找到 X 的表情行，切换到可写目标后改值、撤销、保存重开。此时仍使用 v55 的原始记录和求值器 |

以上路径可用后，才把 [`DocumentBuilder` 的表情写入](../../crates/zipzi-core/src/state/expressions.rs)转到函数定义和应用。保留现有 `expression_entry`、`expression_projection` 查询结果与失效规则。后续系统沿用同一个过程。

### 每批怎样换掉旧记录

沿用 [v1 上次重构的教训](function-v1.md#上次哪里断了)。当时建网算法和 SDK 测试都能通过，真实面板却取不到文档。v3 始终保留 `Editor::document()`、Runtime 宿主、SDK Draft、历史和原来的文件入口。一次迁移只更换一个领域的数据来源。

1. **列出读写者。** 先查创建、导入、查询、绘制、编辑、预览、复制、删除、导出和恢复。保留真实入口测试，验证面板能打开、控件可用、选择没有丢失。
2. **统一读取。** 旧记录仍然唯一可写。由它生成只读定义、应用和来源索引。先让面板、播放器、外部格式和 SDK 改用查询。对照求值在两份隔离的测试会话内运行，生产播放只推进一次。
3. **移交写入。** 同一批切换该类所有命令和导入器。图持有迁入的字段，原结构按需投影。撤销、保存与导出都从同一个冻结快照读取。一个旧命令改一项时，只更新对应 ID，保留其他连线和扩展。
4. **验证并收尾。** 从真实入口改值，检查源 ID、`WriteSet`、受影响的使用处和已呈现画面，再撤销、重做、两次重开。任一入口断开时停止下一批，修复该批或回退其提交。禁止在运行中让两套可写副本互相同步。

## 数据归属

沿用 [FunctionGraph 的定义、调用和实例](../../crates/zipzi-contract/src/function.rs)。Parameter 仍是角色函数的公开输入。表情、物理和形态可以依次写、读这个输入，角色只有一份参数声明。动画师可以继续用参数共享运动，也可以显式复用一个子函数。

下图描述逻辑归属。v55 已有 [`Application.control`](../../crates/zipzi-contract/src/function.rs) 和 `ControlMix { blend, weight }`，限角色实例写自身的 `Target::Control`。v3 增加宿主执行位置 `StageBinding`、专用求解定义和各阶段的应用规则。表情队列、物理输出和骨架约束各自保留混合语义，图里的标量实参不能直接承载一副骨架。

```text
DocumentState
 ├─ FunctionGraph
 │   ├─ functions[DefId] → FunctionDef
 │   │   ├─ Composite { inputs, calls: [Call], outputs: [Export] }
 │   │   │    └─ Call { id: CallId, function_id: DefId, arguments, weights? }
 │   │   ├─ Curve / MeshGrid / …                         已有采样定义
 │   │   └─ Constant / PhysicsRig / PoseGroup / IK / …   按阶段引入
 │   └─ instances[InstanceId] → Instance
 │        ├─ function_id → DefId
 │        ├─ drivers[InputId] → Driver                    宿主输入
 │        └─ applications[] → Application { id, output_id, target, control?, … }
 └─ 角色、表情、骨架等原有宿主
      └─ StageBinding { owner, phase, order, instance_id } → InstanceId

EvaluationSession                                         仅运行时
 ├─ 编译后的执行顺序、当步输入和已发布结果
 └─ 每个有状态调用的历史、调度游标和检查点
```

- **定义决定算什么。** 比如“短发弹性”持有节点链和归一化配置，声明水平输入和角度输出。定义里没有角色的 `ParamX`、本次播放时间或当前速度。同一 `Composite` 可嵌套调用纯函数和允许在当前阶段执行的求解器。
- **调用决定怎样连接。** `arguments` 只连局部输入、常量和其他调用的输出。实例用 Driver 绑定宿主输入，Application 指定具体目标和适用的混合规则。同一次调用的同一输出供两处使用只算一次。需要独立历史时创建第二个 Call。
- **宿主决定何时执行。** 每项绑定指向一个根实例。阶段和位置从已有宿主顺序取得，骨架沿用约束 ID 和次序。已有顺序能唯一确定位置时不再另存排序表。混合、启用和资源绑定各有一个写入位置。编译索引、面板分组和反向引用均可重建。
- **按目标明确类型。** 标量保留秒、角度、权重和控制域。骨骼局部变换、世界姿势、路径和槽位以专用端口或只读上下文传入，输出限定为声明过的骨骼、部件和槽位修改。编译时检查空间、单位、目标类型、读写范围与阶段。不能用普通数值边绕过求解顺序。

### 允许哪些依赖

在[现有编译器](../../crates/zipzi-core/src/function/program.rs)按输出收集依赖时，再标出该输出需要的上下文和状态。两者独立。IK 需要当前姿势，可以没有跨步状态。眨眼曲线可以任意取样。弹簧同时需要姿势和历史。同时导出曲线与弹簧的组合，单取曲线仍走原采样接口。

**角色联动按依赖求值。** 沿用 [`ControlPlan`](../../crates/zipzi-core/src/function/controls.rs) 将源调用、实参、动态权重和应用放在同一依赖图。跨目标按拓扑序，同一目标的多条应用保留 `applications` 中的相对次序。即使 Joy 工程先存了读取 Smile 的调用，也要先完成 Smile 的所有写入。混合可以读取当前累积值，显式依赖尚未求出的自身终值仍报 `CONTROL_CYCLE`。

角色应用未指定 `control` 时沿用全权重 Overwrite。权重来自 Weight 常量或角色根组合的调用输出。保留 Add、Multiply、Overwrite 的单位检查、稀疏首键、零权重跳过和每次有效写入后的域归一化。来源查询同时保留贡献值与动态权重各自的路径。

**有序宿主按执行位置取值。** 每次有序写入都产生该目标的新值。表情读动作后的 X 再写 X，物理 B 读物理 A 刚写的 Y 再写 Y，都是合法的。组顺序和约束顺序由宿主确定，不能按角色联动的依赖规则重排。

在现有 `Driver::Control` 和 `Driver::Clock` 之外增加按执行位置读取目标的绑定。物理根实例把 Y 绑定到角色输入 ID，编译时将读写定位到具体组的调用路径和输入、输出行。每个子步先应用 A 的输出，到 B 开始时再读工作区中的 Y 作为实参。纯函数内部仍只能读传进来的实参。

拒绝组合递归、同一步的互相等待和向前一阶段索取未来结果。跨步反馈只能通过求解器声明的上一步状态。保持 v2 的深度和展开预算，另计每个实例的状态空间与单步工作量。错误带根实例、调用路径、端口和冲突目标。新编辑在提交前失败，已有格式允许保留的未解析行则按原规则停用并显示原因。

## 状态和时钟

**纯函数可以反复问“给这个输入，值是多少”。物理要先知道“从哪一个状态，经过了多长时间”。** 可以把一次积分写成显式的状态转换。由播放会话保存状态、决定步长和提交结果。Function 定义保持可共享，原有求解器继续做数值计算。

```text
sample(definition, inputs)                              → outputs
step(definition, inputs, previous_state, dt, context)    → (next_state, outputs)
read(published_step, instance, call_path, output)        → value
```

这三个操作描述语义。实现时允许在隔离的工作区内原地更新粒子，避免每帧复制整张图。

### 两缕头发共用一套设置

```text
角色实例 A / 发饰 / 左束 → 短发弹性(头部 X) → 左发梢角度、左发夹角度
角色实例 A / 发饰 / 右束 → 短发弹性(头部 Y) → 右发梢角度
```

[共享绑定](../../crates/zipzi-core/src/state/physics_source/sharing.rs)将组内输入行和粒子 ID 保留在调用方。共享期间可从任一侧改配置，改节点数量或输入布局前需先独立。导出 physics3 前在副本中独立调用，避免丢失共享关系。

左束和右束共用节点配置。给 X 一个脉冲，Y 保持不变，只有左束出现相应的惯性。左发梢和左发夹读同一次调用，新增一个观察者或交换读取顺序都不能改变结果。独立右束后再改阻尼，左束的定义和结果均保持原样。

| 状态地址的一部分 | 怎样区分 |
| --- | --- |
| 会话 | 播放、独立预览、后台曲线、SDK 离线采样和编辑候选隔离。多个视口可以只读同一份已发布结果 |
| 根实例及其生命周期 | 角色物理归角色实例，切动作延续。属于动作或表情激活的局部状态按激活分开，同一动作重叠播放也独立。重放时用稳定的调度项身份恢复 |
| 完整 Call ID 路径 | 同一子组合由两处引用，即使末级 Call ID 相同也有两个状态。重命名、折叠、重排面板不换地址 |
| 局部状态槽 | 以组、节点或约束的稳定 ID 区分粒子、弹簧、插值历史等。状态布局改变就重新初始化受影响的部分 |

定义 ID、当前帧和参数值都不能单独充当状态地址。会话重置或所属激活结束时释放相应状态。循环、禁用、恢复、皮肤切换分别沿用原系统的生命周期规则。物理状态、事件游标和检查点都不进入工程、剪贴板或 Undo。撤销恢复配置，再从可用的输入历史重建结果。

### 由谁推进

沿用 [MotionPreview](../../crates/zipzi-animation/src/motion_preview.rs) 协调播放，在内部逐批换掉数据入口。按 v55 的实际执行顺序在每个边界留出可比较的输出。

1. 消费到期的动作、输入和覆盖变化，采样动作及组效果，按原条件更新自动眨眼。根动作按跨过的区间收集事件和弹簧重置。
2. 计算表情队列，叠加已开启的呼吸。
3. 用 `apply_character_controls` 在当前参数上执行一次角色联动，保留当步的 `ControlFrame`。没有联动的工程沿用原路径。旁路物理时仍保留联动结果。
4. 用联动后的参数驱动角色物理。每个物理子步内按组顺序立即更新工作参数，帧末再应用插值结果。
5. 用物理后的参数和当步 `ControlFrame` 采样骨骼基础姿势，叠加动作，在原约束序列中处理骨骼弹簧。按原路径更新 Pose 可见度并发布快照。绘制网格、骨骼和命中测试复用已求得的联动样本与弹簧结果，禁止再次应用角色混合或推进历史。
6. 正常播放只派发已提交区间的事件。求来源、看属性、离线回放和子调用均不触发音频等外部行为。保留 [v2 对子调用事件和重置轨的处理](../../crates/zipzi-core/src/function/program.rs)。

推进按调度发生，与当前有哪些面板或输出被请求无关。同一个逻辑步只提交一次，求解器内部可包含零到多次积分。纯采样接口若请求了需要历史的输出，返回缺少会话的错误及路径。调用方可选择读取已有快照，或显式要求从指定起点重放。禁止每次查询都新建一套静止粒子。

### 时间轴往回拖

| 时间 | 规则 |
| --- | --- |
| 源函数坐标 | Happy 的第 30、40、48 帧可以分别取 Blink 的第 10、0、10 帧。允许倒放、停顿和跳变。Slider 改变的也是采样坐标 |
| 播放时间 | 状态跟随所属会话向前推进。上例眼皮可以反向采样，头发仍向前摆动。停在同一采样值期间，只要播放时间在走，弹簧就能逐渐静止 |
| 标准回放 | 沿用[绝对 60 Hz 回放网格](../../crates/zipzi-animation/src/replay.rs)，最后不足一步的部分单算。`seek(0)` 以零步长处理到期激活。从零冷启动直接 seek 到正时间时，首个推进步才激活。只有完整网格步可作下一次重放的起点 |
| 求解器时间 | 角色物理保留资源 FPS、累积余量和输出插值。骨骼物理保留独立时钟和约束步长。外层 60 Hz 不强制求解器也积分 60 次 |

反向跳转恢复不晚于目标的最近有效[检查点](../../crates/zipzi-animation/src/seek_cache.rs)，然后向前补算。没有检查点就从基线开始。检查点覆盖快照、`ControlFrame`、动作与表情队列、输入覆盖、自动眨眼随机状态、事件游标、物理粒子和组间缓存、弹簧及重置、Pose 透明度。联动样本和来源计入缓存预算，不能把旧程序的 `ControlFrame` 交给编辑后的程序。

- **编辑后重放。** 改时间表时从最早差异起失效。改键时回溯到最早受影响的插值段，考虑自动切线、循环、父调用重映射及所有使用处。无法证明前缀相同就从零重算。下游物理即使当前输入重新相同，也不能直接复用改动后的旧历史。
- **隔离实时输入。** 任意 `advance(dt)`、临时稳定化、手动拖动和尾部子帧都不写入标准检查点。需要复现交互时固定初值、种子、输入时间表和步长序列。没有记录的鼠标轨迹不承诺能够重演。
- **取消和过期。** `seek_with_progress` 取消时保留原会话、缓存和统计。`advance_to_with_progress` 取消时可[保留已完成的整步](../../crates/zipzi-animation/tests/motion_preview/continuous_playback.rs)供同一会话续算，丢弃尾部子帧。后台候选与正式会话隔离，发布前核对文档版本、Draft 序号、预览配置和请求身份。取消、过期或求解失败的候选不得替换已呈现帧或派发事件。关闭缓存后也要能正确工作。

## 各系统怎样迁移

### 2 · Expression 先打通整条编辑链

阶段 2 已完成。[表情源](../../crates/zipzi-core/src/state/expression_source.rs)按条目 ID 持有常量调用和有序应用。`expression_binding()` 返回贡献根，`function_snapshot()` 支持按根采样。播放从应用编译贡献，沿用[队列混合](../../crates/zipzi-animation/src/expression.rs)。旧面板与 v55 保存按需还原 `entries`，私有动作场景仍单独保留。[工程测试](../../crates/zipzi-project/tests/function_v3.rs)覆盖重复项、移动、单位与身份，窗口操作和五组 v55 交叉编辑已复测。

| 原字段 | 新位置 | 从现有入口改动时 |
| --- | --- | --- |
| 表情 ID、名称、淡入淡出、来源和扩展 | 注册项，引用一个表情根实例 | 改名和排队不影响图内身份 |
| 每条 `entry.id`、`value` | 以条目 ID 定位的常量调用 | 在[暂停动作的总览第 0 帧](../../crates/zipzi-editor/src/panels/timeline/expressions.rs)改所选表情的贡献值。两个数值碰巧相同的条目仍可分别修改 |
| `target`、`blend`、条目次序 | 有序应用，使用原表情合成规则 | 改目标只换应用，移动行保留 ID。区分缺省 Add 和显式 Add |
| `source_scene` | 原有私有实例 | 不加入动作库，不参与第二次播放。保留源轨道、局部键和扩展，沿用原编辑后的来源有效性判断 |

用 [minimal.exp3.json](../../fixtures/animation_cpu/minimal.exp3.json) 验证。完整权重时 X 覆盖为 0.75，Y 乘 0.5。再插入第二个 X，首个匹配项仍生效，后一个可见、可移动、可保存。未解析目标保留原标识并诊断。切换两张表情时，继续按队列计算覆盖、加法和乘法分量，后一个表情的覆盖从当前模型值取基准。先限制目标范围，再按管理器权重混合。分别测试同刻激活、立即替换、淡入中切换和淡出。

v56 的[贡献曲线](../../crates/zipzi-core/src/state/expression_source/curves.rs)使用激活后的秒数作为输入。旧面板编辑第 0 秒的值，保留后续段。动态贡献无法写入 exp3，预检列出条目与目标。激活队列只加一次淡化。直接调用表情函数取贡献，不向全局队列插入新的播放项。

### 3–4 · Live2D Physics 先迁调度，再迁每组数据

阶段 3 已用 [PhysicsStage](../../crates/zipzi-animation/src/physics/stage.rs) 调度 `MotionPreview` 持有的 [PhysicsRuntime](../../crates/zipzi-animation/src/physics.rs)。`function_states()` 按会话和调用返回节点、积分与稳定化计数，`physics_output()` 只读已发布端口。[独立对照](../../crates/zipzi-project/tests/function_v3.rs)逐步比较旁路后输入与单独求解器的结果，同时覆盖取消、跨会话误读和缓存淘汰。阶段 4 已将[角色物理源](../../crates/zipzi-core/src/state/physics_source.rs)移到按原序执行的 `PhysicsRig` 调用，按位置读参数，输出应用保留节点 ID。`requires_session()` 标明需要历史的输出。工程测试在 30 和 120 FPS 逐步核对串联组的读写，原面板、节点跳转和 v55 交叉编辑已复测。调度传入与 v55 相同的联动后参数表和 `dt`。稳定化启动时先解析基线联动，手动稳定化时复用已有的联动结果。独立 `PhysicsPreview` 仍只处理传入的物理输入。通过逐步对照后，[原编辑命令](../../crates/zipzi-core/src/state/physics.rs)再按下表改写图。多组工程在整套组顺序可表达后一次切换，避免同一个物理资源被推进两遍。

| 原数据 | 迁移目标 | 必须保留 |
| --- | --- | --- |
| 资源与设置列表 | 角色物理根组合，内部按原序调用各组 | FPS、重力、风、字典、导入扩展、启用状态和原有缺省值 |
| 输入行 | 参数 Driver 接到组的输入端口，行内配置保留在定义中 | 输入顺序、权重、反射、X/Y/角度及归一化范围 |
| 粒子节点 | `PhysicsRig` 的节点链 | 原始位置、移动性、延迟、加速度、半径和节点身份 |
| 输出行 | 节点输出端口及有序应用 | 按节点 ID 引用，保存时按目标格式恢复下标。保留缩放、方向、反射、权重、目标范围和诊断 |
| 当前粒子和插值信息 | 会话的组状态及资源级工作区 | 各组独立的粒子、上次和本次输出，整个资源共用的时间余量、输入缓存与临时参数 |

**最重要的兼容用例是[两组串联](../../fixtures/animation_cpu/multi.physics3.json)。** 这个资源为 30 FPS，第二组读写同一个 `ParamY`。简单地让每个调用从帧初读取输入，或者让第一组先跑完本帧全部子步，都将改变结果。

```text
每个完整物理子步
  由缓存和当前输入得到本子步的工作参数
  PhysicsProbe    读 X       → 写 Y₁
  PhysicsChained  读刚写的 Y₁ → 写 Y₂
  记录两组输出，扣除一个子步的时间
所有子步结束后
  按余量插值前后两次输出，依原顺序混合到本帧参数
```

编译时将组的应用安排在各自的子步位置。子步里的临时写入和帧末的插值应用复用同一份映射。验收要能看到 Y₁，不能只比最后的 Y。FPS 缺失或为 0 时沿用本次正步长，覆盖长间隔保护和 `dt = 0` 的重应用分支。

[物理面板](../../crates/zipzi-editor-core/tests/cases/animation/physics_editing.rs)继续支持插入节点、换输出节点、跨组移动、启停和试拉。未指定或暂时失效的行保留位置。仅切换启用时沿用可保留的交互历史，在边界重组结果，其他结构调整按影响范围重建。分别测试从静止开始、稳定化开始和手动稳定化。

### 5 · Pose 和交互驱动逐项接入

1. **Pose（5a 已完成）。** [冻结源](../../crates/zipzi-core/src/state/pose_source.rs)将[部件组](../../fixtures/animation_cpu/minimal.pose3.json)迁成有序 `PoseGroup` 调用，保留组、条目、链接 ID。与 Part 的运行时 ID 同名的真实参数优先，否则读取虚拟部件通道。沿用[可见度算法](../../crates/zipzi-animation/src/pose.rs)，首个大于 0.001 的控制生效，全关时回到首项。各组计算完再复制链接透明度。验证两项同时开启、零时长、缺失链接和跨组链接。可见度历史归会话，禁止给旧工程批量补建同名参数。
2. **EyeBlink / LipSync 效果组（5b 已完成）。** [分组映射](../../crates/zipzi-core/src/state/effect_source.rs)持有成员应用，保留原引用 ID。[动作轨应用](../../crates/zipzi-animation/src/motion_tracks.rs)按组读取映射，追踪模型通道、打键前后的贡献和未打键写入。已打键成员先乘眨眼值再加口型值。直连轨和子调用写入都算已打键。无键成员按两组的既有顺序处理，最后应用部件轨。覆盖同一参数同时属于两组及嵌套调用的情况。
3. **呼吸和鼠标。** 阶段 5c 已将[呼吸](../../crates/zipzi-core/src/state/interactive_source.rs)迁成按会话时间采样的加法贡献，放在表情后、角色联动前。阶段 5d 已由编辑器采集鼠标位置，按目标轴、方向和影响比例采样映射，在输入生效的逻辑步记录贡献。保持覆盖与释放的原有时刻、默认值和退出试用时的 Function Editor 游标。未开启交互的工程不自动增加驱动。
4. **自动眨眼（5e 已完成）。** 把[自动眨眼](../../crates/zipzi-animation/src/eye_blink.rs)的阶段、等待和随机数状态交给会话。保持原来的 `!motion_updated` 条件和手动覆盖优先级。固定种子跑两次，再穿插动作启停、拖眼睛和释放。手工 Blink 继续允许独立调用和倒放。

### 6 · 骨架一次迁一种约束

[现有约束序列](../../crates/zipzi-core/src/skeleton/constraints.rs)始终掌握当前姿势。旧记录和已迁移的实例共用这条序列。保留 `RigConstraint` 的身份、皮肤归属和排序。对 6b–6e，将求解类型与配置迁到定义，将实际骨骼、槽位、路径引用放在实例边界。原设置值和动作覆盖仍按约束 ID、通道绑定，改一条 Mix 轨无需复制整套求解配置。

**6a 已完成，沿用 [v55 的 Slider 绑定](../../crates/zipzi-core/src/function/slider.rs)。** 原生文件中约束指向 `slider/<约束 ID>`，根组合通过 `sample` 调用动作定义。读取时 `restore_slider_calls` 校验完整绑定并投影出供骨架编辑的动作 ID。编译和保存时 `bind_slider_calls` 恢复同一个实例。阶段调度只引用这个求解位置，禁止另建一份调用、另存一份目标动作或再执行一次。

| 顺序 | 接入方式 | 比较位置 |
| --- | --- | --- |
| 6a · [Slider](../../crates/zipzi-core/src/skeleton/constraints/slider.rs) | 追踪手动 Time 或当时的驱动骨属性、时间映射及目标动作输出。只采样所需输出，沿用混合、叠加、反向和循环 | 对比目标骨、槽颜色、附件序列、其他 Slider 的 Time 和 Mix，以及下一条约束看到的世界姿势 |
| 6b · IK（已完成） | 一骨和双骨分别接入。保留目标、骨链、弯曲方向、伸缩和混合。由原算法解局部值并更新后代 | 对比约束前后、负缩放、退化长度、父子变换及后续读取 |
| 6c · Transform（已完成） | 按原局部或世界空间、相对或绝对模式及轴权重调用 | 检查带父级变换、部分权重、重排与旧版兼容分支 |
| 6d · Path（已完成） | 在轮到它时读取已选附件和当前变形后的路径，保留位置、间距、旋转模式和链顺序 | 换皮肤、替换附件、反向路径、空路径和路径受前序骨骼驱动 |
| 6e · [Spine Physics](../../crates/zipzi-core/src/skeleton/constraints/physics.rs)（已完成） | 独立的弹簧定义和每个骨架实例的约束状态。在求解位置计算偏移，绘制时读取偏移 | 对比锚点、速度、余量、平移、旋转、缩放、后代矩阵及重置时刻 |

用一条前置 IK 改变驱动骨，随后执行 Slider，最后让 Transform 读取 Slider 改过的骨骼。交换前两项时结果应随顺序改变。保留直连输出在前、嵌套输出在后的应用顺序。混合动作的角色 Control 输出不在骨架阶段回写，目标事件静默。采样不得重新进入整副骨架求解，超出支持范围的写入在绑定时给出路径。需要历史的子调用不能隐式借用另一播放会话。

再用[串联用例](../../crates/zipzi-spine/tests/slider.rs)让前一个 Slider 写后一个的 Time 和 Mix。后者在自己的位置只消费一次。交换顺序后不得补算已经执行的约束，未消费的值不得带到下一帧。原顺序下目标骨 X 应为 15，反序时为 0。恢复原顺序，将第一个 Slider 的 Mix 分别设为 0、0.5，X 应为 0、6.25。检查自引用拒绝、目标动作改键后重新绑定、v55 两次重开和受支持的 Spine 导出再导入。

骨骼弹簧和角色粒子共用会话生命周期与检查点协议，各自保留积分器。Mix 为 0 或皮肤未激活时跳过该约束，短暂跳过保留惯性，间隔超过现有一秒限制时重新锚定。[根动作](../../crates/zipzi-animation/src/motion_runtime.rs)按跨过的区间处理 `PhysicsReset`，包括循环尾和循环头，重置指定约束。反复画同一帧和拖动子函数采样坐标都不能重复重置。

## 编辑器与 SDK

沿用[统一工作区](../../crates/zipzi-editor/README.md#function-editor)和每份文档的 [`EditTarget` 与函数标签](../../crates/zipzi-editor-core/src/timeline/tabs.rs)。布局只决定面板怎么摆放。Function Editor 使用 [`FunctionProjection`](../../crates/zipzi-editor-core/src/timeline/editor.rs) 组织通道、游标和视图。沿用 [`FunctionView`](../../crates/zipzi-editor-core/src/timeline/function_view.rs) 的实例、调用路径、定义、横轴和固定输入。阶段和预览身份随来源上下文传递。没有横轴的常量、节点链和骨链可直接定位到属性控件。

### 三种查询各自回答什么

| 查询 | 数据来源 | 返回范围 |
| --- | --- | --- |
| 哪些地方可能写它 | 冻结文档的 `function_snapshot()`、宿主投影及反向索引 | 按目标列出所有使用处，包含直连轨、禁用组、未激活项和未解析原因。无需启动播放 |
| 给定输入会得到什么 | [`FunctionSamples` 和 `FunctionControls`](../../crates/zipzi-runtime/src/query.rs) | 前者按定义纯采样，后者在给定输入上计算角色联动，返回入口参数、联动结果、贡献和选定输出。保留原接口语义 |
| 这一帧为什么这样显示 | [`presented_motion_sample()` 与帧身份](../../crates/zipzi-editor-core/src/animation/provenance.rs)、对应的已发布结果或隔离回放 | 按实际执行次序列出输入、权重、写前值、贡献、写后值或跳过原因，区分物理子步与帧末插值 |

扩展 [`function_contributions`](../../crates/zipzi-editor-core/src/timeline/projection/call_fields.rs) 和 Inspector 来源菜单。阶段 1 已接通[发梢来源菜单与 SDK](../../fixtures/function_v3/README.md#从发梢查看来源)，普通网格可直接发起查询。Result 按已呈现帧查源，下一次 seek 尚未显示时，来源仍与屏幕上的旧帧一致。禁止用当前游标重新采样来解释旧帧。

来源记录携带文档或 Draft 版本、会话与请求身份、激活项、根实例、完整 Call ID 路径、应用或宿主记录 ID、逻辑步、阶段、子步和目标。同一动作重复激活时按调度项区分，同一输出应用到多处时按应用 ID 区分。追踪按需开启，常规播放不逐帧留存完整历史。隔离回放使用对应帧的冻结输入和步长，缺失实时输入时显示原因。

### 从结果返回源

| 来源 | 进入的编辑目标 | 可以修改的内容 |
| --- | --- | --- |
| 动作原始键、约束动画通道、调用采样映射 | Motion | 打开源修改源键。留在父级改采样位置只修改该调用的映射 |
| 角色参数联动、形态 | Character | 定位输入轴、应用和源键。区分输入值、联动值和实际形态坐标 |
| 独立定义 | Definition | 编辑定义的源键。进入共享源前列出使用处和锁定状态 |
| 表情条目 | 暂停的 Motion，或在 ChooseFunction 中用现有资源属性入口 | 只写当前所选表情的条目。在 Function Editor 总览行改值时，动作必须可编辑且游标位于第 0 帧 |
| [物理](../../crates/zipzi-editor-core/src/authoring/physics.rs)、[Pose](../../crates/zipzi-editor-core/src/authoring/pose.rs)、约束基础设置 | 显式进入 Setup | 按组、行、节点或约束 ID 修改配置。保留预览旁路和试拉的会话语义 |
| 播放结果、物理结果曲线 | Result | 只读，可查看来源或显式离开预览去编辑。禁止直接写回结果、修改资源或执行 Undo |

[编辑预览](../../crates/zipzi-animation/src/motion_editing_preview.rs)保留默认基线、即时 Pose、无淡化队列和物理历史的行为。显式选中的表情可在联动前立即应用一次。在父级姿势中预览时只覆盖选中的调用实参，独立定义沿用模板输出。[结果预览](../../crates/zipzi-editor-core/src/animation/evaluation.rs)沿用播放会话，区间效果曲线使用独立回放。

打开源前记住来路、精确游标、循环位置和选区。返回时恢复对应视图。切换标签、文档或目标时沿用[编辑生命周期](../../crates/zipzi-editor-core/src/workspace/lifecycle.rs)，过期的写入、拖动和异步结果不得落到新目标。关闭最后一个标签、来源失效或切换布局都不得隐式进入 Setup。只改右束时沿用“仅此处独立”，在一个 Draft 里复制必要路径、改接和编辑，一次撤销恢复共享。

**把写入冲突和有序混合分开判断。** 同一参数可接收多条有序的角色应用。属性面板和 Function Editor 在同一事务里修改同一个源字段时，先按条目、坐标或键 ID 解析真实地址。相同改动合并一次，冲突改动整笔拒绝。交换提交顺序也要得到相同的诊断、文档和历史。

[Runtime 查询](../../crates/zipzi-runtime/src/query/functions.rs)和编辑器使用同一 `QuerySource` 解析已发布版本与 Draft。[表情](../../crates/zipzi-sdk/src/authoring/commands/expressions.rs)、[物理](../../crates/zipzi-sdk/src/authoring/commands/physics.rs)、[Pose](../../crates/zipzi-sdk/src/authoring/commands/pose.rs) 先保持原命令和对象句柄。旧接口无法完整表达新的共享或动态输入时，允许读取明确标注的结果。可能覆盖连线的编辑必须返回具体路径和可用操作，不能把当前值悄悄写回为常量。

每批同步补齐 Rust 契约、Runtime 路由、Python 生成与 Local、Connected 用例。覆盖增删、重排、批量编辑、冲突、锁定、复制、删除被引用对象、旧句柄失效、失败原子性和撤销重做。新旧入口应能交替修改同一个对象，观察到相同的变更范围。

## 工程升级和回退

沿用 ZIP 容器 v1。[当前原生文档版本](../../crates/zipzi-project/src/codec/mod.rs)为 **v56**。阶段 0–6 保持 v55 读写，阶段 7 试写 v56 副本，阶段 8 移除了 v55 生产写入分支。下文保留旧构建的交叉验证流程。v54 只作历史读取和升级对照，不能承载 v55 的角色联动与 Slider 实例。

### 阶段 0–6 · 保证 v55 能来回编辑

```text
历史原件或 v55 原件 → 按原版本解码 → 迁入内存图 → 从现有面板编辑
                                                     ↓
v55 基线构建重开并再编辑 ← v55 副本 ← 检查可表达性、按 v55 布局投影
          ↓
新构建再打开 → 对比身份、共享、结果、资源和编辑能力
```

- 在[读取分派](../../crates/zipzi-project/src/codec/state_decode.rs)保留历史版本专用解码。先按原版规则校验并转换到 v55 语义，再调用同一套按领域迁入逻辑。打开不改写原件、不产生历史、不标脏。
- 优先沿用条目、节点、应用、约束和键的原 ID。缺少图 ID 时按文档、宿主 ID、记录类型、原局部 ID 和角色确定性生成，进行冲突检查。旧布局没有身份的记录在首次迁入时按原位置分配，之后重排不重新编号。v55 无法保存的新身份不得作为跨次打开的公开引用。禁止按名称或浮点值合并定义。
- 在[收集](../../crates/zipzi-core/src/state/function_data/collect.rs)和[恢复](../../crates/zipzi-core/src/state/function_data/restore.rs)边界处理已迁字段。v55 写入时将新系统专用定义还原为原记录，过滤仅为迁移产生的内部节点。保留独立定义、未使用项、别名、共享、角色应用次序和动态权重连线。表情的贡献根与私有源实例分别校验归属。不给旧读者塞入未知枚举或隐藏的第二份图。
- 沿用 [v55 编解码](../../crates/zipzi-project/src/codec/functions.rs)对 Slider 的专门处理。对照约束引用、根实例、`sample` 实参和完整应用列表。损坏的绑定继续拒绝。用 Joy 副本改共享键、用串联骨架改目标动作后交给基线构建，再由新构建重开，核对联动和约束轨迹。
- 迁入一类数据之前，先证明该类所有允许的编辑都能逆向投影。若某项能力必须依赖新格式，推迟开放该项，保留原有编辑。运行时发现不可表示的修改时，在改动生效前指出路径和原因。

### 阶段 7–8 · 用两份构建验证新格式

阶段 7 已用 A（`dbf98c75b`）和 B（`3b6c7483d`）交叉验证。阶段 8 回退请使用带多组 Pose 链接修复的 A，[双束样例和复现步骤](../../fixtures/function_v3/README.md#v56-双束与回退演练)包含 A 的校验值。B 在 v56 副本上开放了物理配置复用、单组独立和表情贡献曲线。B 的普通工程保存仍写 v55，创建这些配置前需要升级副本。阶段 8 已在普通工程中开放相同操作。Local、Connected 和窗口测试覆盖曲线改键、独立、Undo 和重开。

| 位置 | v56 落盘结构 |
| --- | --- |
| `function_graph`、`function_catalog` | 扩展专用定义、输入来源、应用规则和输出目标。可复用模板仍进目录，迁入的内部调用默认不占动作列表 |
| `expressions`、`physics`、`pose` | 保存宿主身份、设置、来源元数据和根实例引用。移走已经由图持有的条目、组、节点和映射。表情的私有源实例单独保留 |
| `scene.skeletal` | 骨架、皮肤和约束位置保留。各约束引用对应实例，求解配置只有一个保存位置 |
| `model3_settings` 和编辑器设置 | 保留格式要求的注册信息和预览偏好。应用关系按唯一来源生成，临时输入、随机进度和求解缓存不落盘 |

[v56 编解码](../../crates/zipzi-project/src/codec/functions/stages.rs)和[逐版副本测试](../../crates/zipzi-project/tests/function_native/v56.rs)已接通。编辑器文件菜单和 Python 的 `session.save_upgrade_copy(path)` 只接受新路径，成功后使用新副本，原件保持不变。

1. **先发布可回退构建 A。** A 能完整读、验证、编辑和保存 v56，普通新建和旧工程默认保存 v55。提供显式“另存升级副本”。读到 v56 后继续写 v56，禁止降级覆盖。验证错误标版、损坏引用、重复身份、超预算和混入旧字段的文件均在发布文档前被拒绝。
2. **再发布创作构建 B。** B 在 v56 副本上开放新组合。创建左右两束共用定义且历史独立的工程，保存后关闭。用 A 打开、改共享节点、保存。B 再打开，确认两边配置都更新，X 脉冲仍只影响左束。再验证独立右束、修改、撤销和保存。A 还必须能把未升级的 v55 继续存为 v55。
3. **单独切换默认写入。** 版本矩阵和回退演练通过后才默认保存 v56。首次升级覆盖沿用提示、另存与取消。检查源文件指纹、资源和临时文件，原子替换。写入失败、文件被外部修改或用户取消时保留原件及未保存编辑。
4. **最后清理。** 关闭旧生产写入路径前，保留 A、旧工程原件、原始运行轨迹和操作记录。v56 出问题回到 A，最多能读 v55 的旧程序使用未升级原件。清理范围限于重复持有或求值的代码，保留历史读入、外部格式转换和原有数值算法。

### 版本与外部交换

- 按[历史兼容用例](../../crates/zipzi-project/tests/native_compatibility.rs)和[原生 Function 往返](../../crates/zipzi-project/tests/function_native.rs)逐版覆盖 v22–39、v41–48、v53、v54、v55，阶段 7 起加入 v56。v25–37 带旧式骨骼附件的工程继续拒绝。v40、v49–52、未知版本和错误布局继续拒绝。
- 每个支持版本都执行“打开 → 存当前格式 → 重开 → 再存 → 再重开”，同时检查资源、调用身份、结果和可编辑性。阶段 7 对旧输入分别跑默认 v55 和显式 v56 副本，阶段 8 对全部输入跑默认 v56。保留 [Blink v54](../../fixtures/function_v2/blink-v54.zipzi)、[Joy v55](../../fixtures/function_v2_5/joy-v55.zipzi) 和阶段 0 冻结的 Slider v55 原件，另测把角色联动错标为 v54、篡改 Slider 实参和把 v56 专用结构错标为 v55。
- 核对[导出预检](../../crates/zipzi-core/src/state/function_data/wiring.rs)和[发布入口](../../crates/zipzi-project/src/transfer.rs)。能无损投影回原格式的迁移内部调用不得阻断原有导出。无法表达的角色联动或嵌套调用仍需报告 `FUNCTION_EXPORT_UNSUPPORTED` 及具体路径，不能用允许损失选项绕过。
- 分别验证现有的 exp3、physics3、pose3 和 Spine 交换范围。检查未解析目标、扩展、组顺序、节点下标与外部标识。对会展开共享的导出明确说明影响。不能还原结果时列出具体调用路径与目标，阻止有损写入。任何烘焙都需显式选择区间、采样率、误差并输出副本。
- [Diamond 原件](spine-slider-constraint.md#spine-diamond-对照)按 JSON 和二进制分别核对，保留各自首帧序列差异。继续用受支持的小骨架验证导出再导入。Diamond 完整导出的 `SPINE_ATTACHMENT_SEQUENCE` 限制单列，不能借迁移删掉序列轨。

## 验收

### 每批交付时要能复现

| 验收面 | 操作和通过条件 |
| --- | --- |
| 发梢与时间表 | 执行[双激活与手动输入对照](#可复现的播放对照)。逐步记录动作局部时间、表情队列、物理前 X、每组子步、最终 Y、发梢位置、部件透明度和跨过的事件区间 |
| 角色联动 | 对比 Joy 联动物理和直接输入的轨迹。核对同目标顺序、逆序存储、动态权重、零权重、首键、Repeat、循环依赖拒绝及过期 `ControlFrame` 拒绝。绘制、检查和稳定化不得重复混合 |
| 来源与导航 | 普通工程无常驻程序时也能查静态来源。拖动中让新请求晚于画面完成，核对来源跟随已呈现帧。Result 拒绝写入及 Undo，打开源和返回保留调用路径、输入轴、精确游标与选区 |
| 约束顺序 | 保留现有 Slider 实例，检查 Time、Mix 串联与倒序、前置 IK、后置 Transform、皮肤切换和重置。核对每个位置的执行次数，反复观察不触发重算历史 |
| 新旧对照 | 同一输入、同一初值和步长序列，逐步比较旧构建与新构建。ID、顺序、离散值、事件及启停原因精确相同。同平台沿用同一算法的路径要求数值一致。已有跨运行时样例沿用原容差，Diamond 矩阵分量、槽透明度与 Mix 绝对误差不超过 0.0001 |
| 有状态调用 | 同一调用多次读取、两个调用共用定义、同一动作重叠激活、两个角色、两个不同 Draft。对比状态槽数量、推进次数和下一步结果。隐藏面板、切视口或增加消费者后轨迹保持一致 |
| 反向拖动 | 对照[冷启动和缓存](../../crates/zipzi-animation/tests/motion_preview/seek_cache.rs)，验证禁用缓存、小预算淘汰、子帧、循环边界、连续播放、重复 seek、改早期键、取消后继续。任意步长播放只与相同步长序列比较 |
| 编辑链 | 现有面板改值 → SDK 查源和结果 → SDK 改同一字段 → 原面板继续拖动 → 取消或释放 → Undo / Redo → 保存两次重开。核对锁、选区、别名、共享、未解析项和其他字段无损 |
| 实际 UI | 从真实窗口启动，在默认布局和模型制作布局中试用表情、物理、约束与 Function Editor 返回路径。切换文档、标签和布局，验证过期手势失效。另做一次网格编辑，保留样例、步骤和前后截图 |
| 成本 | 记录同工程首帧、连续拖动、回放耗时、重编译范围、检查点字节数和淘汰次数。普通播放只运行一套求解。重复读取不积分，改一个局部字段不重建无关投影。与阶段 0 同机数据比较，解释并处理退化后再继续 |

新连续输入沿用[界面性能验收](../references/ui-performance.md)。分别覆盖开始、连续两次移动、释放和取消。复用同一个预览，核对候选、呈现结果与相关控件同步，不重建无关投影、不通知整窗。文档编辑释放只产生一笔可撤销的历史，取消无历史。补充 [Function Editor](../../crates/zipzi-editor/headless_tests/ui_performance/function.rs)、[表情拖动和结果只读](../../crates/zipzi-editor/headless_tests/ui_performance/animation_pose.rs)及[约束](../../crates/zipzi-editor/headless_tests/ui_performance/constraint_workflow.rs)的真实入口用例。涉及原生帧表现时另做 Metal 实测。

### 现有测试基线

2026-12-16 在 `6f1b74fd4` 复跑以下六组命令，**296 项通过，0 项失败，1 项跳过**。SDK 的 `physics_field_patch_benchmark` 按原标记跳过。

| 基线 | 动画 | 工程读写 | Slider | SDK | 编辑器核心 | 无窗口 UI | 通过总数 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `24e38d76` · v54 历史记录 | 38 | 64 | 6 | 43 | 55 | 44 | 250 |
| `6f1b74fd4` · v55 迁移基线 | 40 | 76 | 7 | 51 | 67 | 55 | 296 |

这些结果覆盖迁移前的 v55 读写、联动、Slider 和统一编辑入口。阶段 0 另通过[三份工程轨迹和窗口验收](../../fixtures/function_v3/README.md)。真实窗口已验证表情改值、撤销恢复画布、物理禁用和 Slider 时间修改后保存重开。

以下命令用于复查迁移前的行为。测试按涉及的领域选跑。工程导入用例需要本地 `third_party/spine-runtimes/examples/diamond/export` 下的 JSON、二进制、图集和图片。

```sh
cargo test --locked -p zipzi-animation \
  --test motion_preview \
  --test expression_preview \
  --test motion_editing_preview

cargo test --locked -p zipzi-project \
  --test expression_tests \
  --test physics_tests \
  --test pose_tests \
  --test function_native \
  --test native_compatibility

cargo test --locked -p zipzi-spine \
  --test slider

cargo test --locked -p zipzi-sdk --test authoring -- \
  expression_authoring:: \
  pose_authoring:: \
  physics_authoring:: \
  physics_editing:: \
  project_io::function_v2::

env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration -- \
  animation::physics_editing:: \
  animation::physics_catalog:: \
  animation::expressions:: \
  expression_authoring:: \
  pose_authoring:: \
  function_v2::

env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor --lib -- \
  headless_tests::ui_performance::animation_pose:: \
  headless_tests::ui_performance::function:: \
  headless_tests::ui_performance::constraint_workflow:: \
  headless_tests::ui_performance::physics_resource
```

### 阶段 8 验收记录

2026-12-16 在 macOS / Apple Silicon 上验证。阶段 0 的三份原件及逐帧轨迹未重新录制。默认写入只走 [v56 编码](../../crates/zipzi-project/src/codec/functions.rs)，历史版本仍由[原版分派](../../crates/zipzi-project/src/codec/state_decode.rs)读取。打开 v55 后可立即编辑表情曲线和物理复用关系。首次覆盖原件仍需确认，另存升级副本要求目标路径未被占用。

| 范围 | 实测结果 |
| --- | --- |
| 动画、Spine、SDK、Runtime、Core 和契约 | 152 项通过。包含 Path 与 Physics 官方参考对照。未运行仅用于 release 计时的 `physics_field_patch_benchmark` |
| 工程、兼容性、导入和导出 | 282 项通过。含另外启用的 2 项官方 Cubism 和 4 项 Spine 工作流测试。只跳过一次性 v55 录制器 |
| Editor | 100 项核心集成和 85 项界面测试通过。覆盖升级取消、文件冲突、来源导航、预览只读、共享和独立、网格与撤销 |
| Metal 窗口 | 默认布局与模型制作布局均完成发梢追踪、从源返回、表情改值、物理禁用和 Slider 改时。第 30 帧 X 依次为 0.7、0.9、0.7，撤销后画布像素一致。手工网格重开后顶点和约束一致 |
| Python | 194 项内核与客户端测试、1 项原生扩展切换和 17 项生成测试通过。安装版客户端另通过 110 项连接与恢复、15 项连接管理，以及正式 Editor 宿主的 81 项测试 |
| 回退与成本 | [交叉编辑和测量](../../fixtures/function_v3/README.md)保留 A 的构建步骤、校验值和操作记录。双束工程解码和冻结峰值分别为 301,580 和 136,364 字节，均在估算预算内。发梢回放保留三个检查点、零淘汰，回拖后重放 23 步 |

[Pose 读取器](../../crates/zipzi-project/src/codec/functions/stages.rs)先恢复所有组的可见度应用，再按照写入顺序恢复链接。回退使用包含此修复的 A。共享物理和动态表情在 physics3、exp3 中无法无损表示，导出预检拒绝这些配置。Diamond 的 JSON 和二进制原件均保留各自首帧行为，完整导出仍报告 `SPINE_ATTACHMENT_SEQUENCE`。

以下命令复查工程、SDK 和宿主。窗口和回退命令见[样例说明](../../fixtures/function_v3/README.md)。可选的 Cubism 对照需先从 `tools/validation/probes` 构建 `zipzi_framework_animation_cpu_probe` 并用 `ZIPZI_FRAMEWORK_ANIMATION_PROBE` 指定路径。Spine 的额外对照依赖本地模型、官方运行时和 Node 24。

```sh
cargo test --locked -p zipzi-project --lib \
  --test authoring_formats --test cubism_tests --test expression_tests \
  --test physics_tests --test pose_tests --test function_native \
  --test native_compatibility --test function_v1 --test function_v3 \
  --test spine_workflows --test spine_dating --test model3_tests --test motion_tests
cargo test --locked -p zipzi-project --test motion_tests --test spine_workflows -- --ignored
cargo test --locked -p zipzi-sdk --test authoring -- --ignored \
  spine_fk::path_reference spine_fk::physics_reference
cargo test --locked -p zipzi-contract
./tools/test-sdk.sh python
env -u ZIPZI_DEV_SESSION_DIR cargo build --locked -p zipzi-editor
./tools/test-sdk.sh python-connected --editor-host "$PWD/target/debug/zipzi-editor"
```
