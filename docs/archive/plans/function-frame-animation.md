# 帧动画与 Function 属性驱动

2026-12-18 · P0–P2 已实现 · 基线 `codex/function` 的 `97850eb5d` · 延续 [Function v5](function-v5.md) 和未发布的原生工程 v53

**作者在 EyeOpen 参数上选择一段眨眼动作，只勾选眼睛的序列帧轨道。拖动参数，画布在闭眼、半闭、睁眼之间切换，不用创建 Slider，也不用启动播放器。** 选中眼睛能看到当前帧来自哪个键、哪个应用，以及换肤后它为什么没有显示。

Slot 负责选择候选，Sequence 负责在同一 Mesh 上换图。Function 计算采样坐标，Application 指定写入目标。先沿用现有的秒数端口和离散时间线。普通 Mesh 的序列资源单独交付，通用离散端口和独立序列资源库留待有实际复用需求时评审。

[交付范围](#交付范围) · [验收样例](#验收样例) · [现有行为](#现有行为) · [序列帧创作](#p0-序列帧创作) · [角色接线](#p1-角色接线) · [求值与覆盖](#求值与覆盖) · [普通网格](#p2-普通-mesh) · [兼容与回归](#兼容与回归)

## 在编辑器里试用

1. 在建模工作区选中 Mesh，打开属性面板的“序列帧”。导入多张图片或逐张选择已有图片，调整顺序，指定默认帧后应用。独立 Mesh 可以直接操作。
2. 在动画工作区新建或选择动作，选中同一 Mesh，在播放头处点击“写入序列帧键”。眨眼用“保持”键。循环播放选择“循环”，切换到 FPS 后输入 12。把动作时长设到足以覆盖完整周期。
3. 双击参数打开参数轴，从“添加”菜单选择“映射到动作”，选择正向或反向，再勾选所需输出。确认前检查当前参数值对应的帧或占位符。替换已有连接需要明确勾选。
4. 在结果预览中检查当前帧和来源。拖动参数验证切换。测试动作的独立效果时可临时静音轨道。断开单项应用会保留同一调用上的其他输出。

## 交付范围

| 阶段 | 作者能完成的任务 | 交付边界 |
| --- | --- | --- |
| P0　序列帧创作 | 给已有 Slot 的 Mesh 成员导入图片，编辑帧表和播放键，在时间线上单独预览或静音 | 沿用现有资源和轨道结构。编辑器、Rust SDK、Python Local 和 Connected 可完成同一组编辑 |
| P1　角色接线 | 用参数直接驱动一段 Motion 中的 Sequence、Attachment 或两者，能查来源和断开 | 沿用现有调用、导出和目标。无需 Slider。可用现有导入工程独立开发和验证 |
| P2　普通 Mesh | 在没有骨骼的空白工程给一个 Mesh 做循环特效，用 Motion 播放或用参数定位 | 消除序列资源和求值对 Slot 的强制依赖。与 P0 共用编辑入口，与 P1 共用应用规则 |
| P3　按需评审 | 同一套表情状态适配帧数、顺序或占位符不同的目标 | 本轮不新增通用选择类型、资源目录或播放器 |

**首个完整交付点是 P0 + P1。** P0 的目标校验和离散采样测试应先合入。P1 的执行路径可以用导入样例先做，随后接上 P0 的新建流程。P2 可单独评审和发布，不阻塞角色接线。

## 验收样例

### 眨眼与换肤

建立一个 Eyes 插槽，默认选中 Normal 占位符。默认皮肤把 Normal 映射到 EyeMesh，另一个占位符 Star 映射到静态星星。替换皮肤把 Normal 映射到另一个静态 Mesh。EyeMesh 的帧表依次是闭眼、半闭、睁眼，Setup 为第 2 帧。本文帧索引从 0 开始。

创建时长 1 秒的 Blink 动作，在 0、0.25、0.75 秒分别放置指向 0、1、2 的 Hold 键。在 Character 中将 EyeOpen 的 [0, 1] 线性映射到 Blink 的 [0, 1] 秒，只应用 EyeMesh 的 Sequence 输出。

| 操作 | 预期画面 | 检查器应能解释的结果 |
| --- | --- | --- |
| 依次输入 0、0.249、0.25、0.749、0.75、1 | 闭、闭、半闭、半闭、睁、睁 | 帧索引依次为 0、0、1、1、2、2。恰好落在键上时取新键 |
| 输入 0.5，播放另一个动作，在 0.4 秒显式选择 Star | 切到静态星星 | Character 仍采到第 1 帧，当前成员不使用该序列 |
| 同一动作在 0.6 秒显式清空插槽 | 不显示眼睛 | 有效的清空覆盖下层选择，不能回到 Normal |
| 停止动作，保持 0.5，切换到替换皮肤再切回 | 静态眼睛 → 半闭 | 占位符不变，皮肤解析出的成员改变。没有残留帧或额外计时 |
| 加一条显式写帧 0 的 Motion 轨，首键在 0.4 秒 | 0.399 秒半闭，0.4 秒闭眼 | 首键前没有写入。到达首键后 Motion 覆盖 Character |
| 静音该轨，断开 Character 应用，再撤销断开 | 半闭 → 睁眼 → 半闭 | 依次取 Character、Setup、Character。原动作和参数值不变 |

再建立一个 Switch 动作，只含选择 Normal、Star 和清空的 Attachment 键。用第二个参数控制 Switch 的时间。两个参数可独立调整。将两个输出放入同一动作后，再验证一次调用可以分别应用、断开这两个目标。

### 循环火焰

给 Flame 导入 8 帧，首键为 `Loop(index=0, delay=1/12 s)`。用时长覆盖完整周期的动作在局部时间 0、1/12、7/12、8/12 秒采样，应得到 0、1、7、0。先用 Slot 成员完成，再在 P2 用不含 Rig 的独立 Mesh 重做。两者的图片、UV 和帧切换时点一致。

序列的帧间隔、动作的时间标尺 FPS、外层播放器的循环边界是三个独立设置。创建循环预设时显示并写入实际动作时长，不能让唯一位于 0 秒的键决定整段时长。分别验证局部时间采样和播放器跨循环边界的结果。

## 现有行为

以下是基线事实，后续各节描述拟议行为。可用仓库的 [Spine 定时轨道样例](../../../fixtures/spine_compat/dating/timed-tracks.json) 构造两帧序列。隔离 Sequence 轨，保留 0 秒的第 0 帧和 0.5 秒开始的循环键，后者从 1 起步，间隔 0.125 秒。补一个 1 秒的结束键，另建只切换占位符的动作。

| 已验证的行为 | 对设计的影响 |
| --- | --- |
| 父 Motion 在 0 秒调用子 Motion 的 0.5 秒，得到第 1 帧。Character 直接应用这两类输出均报 `UNSUPPORTED_CHARACTER_OUTPUT` | [Motion 采样](../../../crates/zipzi-animation/src/skeletal.rs) 已能消费嵌套时间线。需扩展 [Character 校验](../../../crates/zipzi-core/src/state/function_data/wiring.rs) 和实际读取处 |
| 手动 Slider 的时间由参数映射到秒数。输入 0.25、0.5、0.625 得到 0、1、0，保存重开一致。Slider 拒绝 Attachment | 保留 [Slider](../../../crates/zipzi-core/src/skeleton/constraints/slider.rs) 的约束顺序和通道范围。新接线无需创建约束 |
| 相同循环键在 0.625 秒作用于两帧、三帧资源，分别得到 0、2 | 保留 [Timeline 采样结果](../../../crates/zipzi-core/src/function/program.rs) 中的定义身份及秒数，由目标提供帧数给 [sequence_frame](../../../crates/zipzi-core/src/curve.rs) |
| SDK 整段替换动作可将 0.5 秒的结果从 1 改为 0，Undo 回到 1。编辑器已有[重定时和撤销测试](../../../crates/zipzi-editor-core/tests/cases/timeline/retiming.rs) | 补充帧表、键载荷编辑和 [Solo / Mute](../../../crates/zipzi-animation/src/clip_selection.rs)，继续使用现有轨道和键 ID |
| 普通动作可将 Sequence 写到无序列的静态成员，绑定 Slider 时却报 `UNSUPPORTED_SLIDER_TARGET` | [现有轨道校验](../../../crates/zipzi-core/src/skeleton/animation.rs)只验证成员存在。新增或重定向时应检查真实资源及链接源 |

## P0 序列帧创作

### 从图片到可播放动作

1. 选中 Mesh 成员，打开“序列帧”。选择已有图片资产或批量导入，按文件名中的数字自然排序。确认前显示顺序、缩略图、尺寸和 Setup 帧，允许手动排序。一次确认发布图片和帧表，失败或取消不留下孤立资产。
2. 首版对新导入的独立整图沿用当前 Mesh 的 UV，预览每一帧的裁切结果。允许显式提供逐帧 UV。遇到图集区域、尺寸或裁切差异时提示用户检查映射，不假定顶点坐标应随图片缩放。保留导入工程已有的逐帧位置和单独 UV。
3. 在 Motion 时间线上选择“添加序列帧键”。可设起始索引、播放模式、帧间隔，输入播放帧率时换算成秒。逐帧点选默认生成 Hold。循环、单次、往返及反向沿用 [SequenceMode](../../../crates/zipzi-contract/src/skeleton/animation.rs)。
4. 轨道行显示真实关键帧，播放产生的中间帧只作预览。检查器分开展示“键的起始索引”和“当前显示帧”。移动键只改键时间，保持模式、间隔和索引。整段变速是否同步缩放间隔须由独立操作明确表达。

### 数据与编辑约定

| 记录 | 唯一编辑位置 | 规则 |
| --- | --- | --- |
| 图片 | Asset 和项目资源存储 | 一张图可被多帧引用。移除帧只解除引用。引用分析覆盖 Setup 以外的所有图片 |
| 帧表 | P0 的 [SlotMember::Mesh](../../../crates/zipzi-contract/src/skeleton.rs) | 沿用 `AttachmentSequence { setup, frames }`。非空、Setup 有效、图片可解析，UV 和可选位置逐项有限且与 Mesh 顶点顺序一致 |
| 播放键 | Motion 所有的 [SequenceKey](../../../crates/zipzi-contract/src/skeleton/animation.rs) | 轨道和键沿用稳定 ID。新建 Hold 使用有效帧索引，播放模式使用合法起始偏移和正的有限间隔。存量零间隔继续按已有采样器处理 |
| 占位符键 | Motion 的 Attachment 轨 | 沿用 `WriteSlotAttachment`。键引用所属 Slot 的占位符或明确清空，不能写入皮肤解析后的 Mesh ID |

**重排和删除先显示影响，再整体提交。** 现有图片帧没有独立 ID。一次编辑用快照版本、目标 Mesh 和旧位置区分帧，同一图片出现多次也能精确定位。拖动过程中始终从手势开始时的帧表生成候选。

- 重排时 Setup 和有效 Hold 键跟随原图所在的帧，按旧位置到新位置的映射重写引用。循环、反向和往返键的 `index` 表示播放偏移，保留数值，预览重排后的播放结果。不能把反向偏移当作正向图片下标。
- 删除被引用的帧时列出受影响动作和键。有剩余帧时，必须为被删除的 Setup 指定替代帧。相关 Hold 键可以改指其他帧或删除。移除整个序列时同时处理引用它的轨道、调用和应用，恢复 Mesh 的基础图片和 UV。锁定、共享定义冲突或过期候选使整批修改失败。
- 同一份键数据可能经多个应用使用。只修改拥有该键的定义一次。若不同目标需要互相矛盾的重映射，列出冲突并要求先分离共享定义。撤销一次恢复图片引用、帧顺序、键和选择。
- 贴图扩边需要更新使用该页的全部帧。增删和重排顶点继续通过[拓扑编辑](../../../crates/zipzi-core/src/model_validation/mesh_topology.rs)同步所有帧。刚性成员的逐帧位置遵守原附件空间，蒙皮 Mesh 继续使用骨骼局部绑定点，不能把两套位置叠加。

例如将眨眼帧表从“闭、半闭、睁”重排为“睁、闭、半闭”。Setup 从 2 改到 0，三个 Hold 键从 0、1、2 改到 1、2、0，拖动 EyeOpen 看到的状态不变。另一段从偏移 0 开始的 Loop 则会从睁眼开始播放。用这个例子验证预览、确认和撤销。

### 命令和预览

在 [Mesh 创作契约](../../../crates/zipzi-contract/src/authoring/meshes.rs)中提供按 Mesh ID 寻址的帧表编辑，在 [MotionCurveEdit](../../../crates/zipzi-contract/src/kernel_commands.rs) 中增加写入和更新序列键的操作。复用现有删除、移动、复制、锁检查与 SDK Draft。P0 检查目标属于 Slot，P2 放开对独立 Mesh 的限制。Editor 和 Python 均提交同一批类型化操作，避免各自改写整段 Motion。

Core 提供统一的目标解析，包括所属成员、有效时间线源、帧表和可写能力。新建、重定向、整段替换中的新增绑定、函数预设及 Slider 绑定共用检查。区分存在合法链接的源、无序列的静态成员和非绘制 Control。对支持读取的存量无效目标，保留原记录及已有显示行为，给出可定位的诊断，允许修复或删除。无关编辑不能因此破坏旧工程。

扩展 `ClipFilter` 的直接轨和嵌套应用检查，同时让直接 Sequence 采样循环遵守过滤结果。Solo / Mute 只过滤当前 Motion 的写入，不改文档、资源、Character 连接和 Slider。保留对无法隔离的混合调用的明确拒绝。单独预览某帧只改变临时预览，写键和设置 Setup 必须分别执行。

## P1 角色接线

### 作者操作

在参数轴的“映射动作”中选择 Blink。按输出列出目标、类型、当前来源和是否可用。默认只勾选用户发起操作的属性。也可从 Mesh 的“当前帧”或 Slot 的“当前占位符”进入同一选择器。没有可用动作时，可按 P0 新建一段有名称、能在动作列表里找到的 Motion。

预览参数范围到动作秒数的映射，支持反向和已有的曲线、ScalarGrid。确认时在同一 Draft 中创建调用、设置时间实参并应用所选预设。多个目标共享同一次调用，只采样所需输出。取消恢复原画面，确认后一次 Undo 恢复整套接线。

在属性上断开只移除该 Application，保留其余读者、调用和动作。若调用已无读者，提供单独的删除操作。编辑原动作前列出共享调用，改动某次调用的时间映射只影响该处。时间映射不能唯一反解时，可查看当前落点并跳到源键，沿用[参数轴投影](../../../crates/zipzi-editor-core/src/timeline/remap.rs)的编辑限制。

### 图中的实际记录

下图展示将两条轨合入 Blink 后的接线。两个输出可独立勾选。只勾选 `eye` 时，这次调用不会改变 Eyes 的占位符。

```text
Character
  EyeOpen [Control] → Remap [0, 1] → [0, 1] s → blink.time [Seconds]
  blink = Call(Blink)
    导出 blink.eye  → Application → TimelineTarget::Sequence   { attachment: EyeMesh }
    导出 blink.slot → Application → TimelineTarget::Attachment { slot: Eyes }

Blink
  time → Timeline::Sequence   → eye
  time → Timeline::Attachment → slot
```

- 复用 [AddCall、时间实参和 ApplyPreset](../../../crates/zipzi-core/src/state/function_data/edit.rs)。通过源实例和预设 ID 选目标，按输出 ID 建立导出。沿用 [Target::Timeline](../../../crates/zipzi-contract/src/function.rs) 和[两种时间线目标](../../../crates/zipzi-contract/src/function/timeline.rs)。普通 Motion 的键仍由源轨持有，Character 保存调用、实参、导出和应用。
- 允许 Character 消费来源匹配的 Sequence、Attachment 时间线。检查最终叶子、目标类型、目标归属和有效引用。Control 到 Seconds 必须显式转换。在接线候选、提交、载入和重开时执行同一组检查。
- 通过 [FunctionProgram](../../../crates/zipzi-core/src/function/program.rs) 取得本次调用的叶子定义和局部秒数。Attachment 取不晚于该时刻的最后一个键。Sequence 由绑定目标提供帧数，调用同一份 `sequence_frame`。不将帧索引加入标量单位，不允许插值、加算、乘算或旋转权重。
- 混合动作只应用作者选中的输出。调用不启动 Motion 队列，不推进时钟，不派发事件，不触发物理重置，也不隐式写入其他骨骼和参数。Expression 可继续影响 EyeOpen。首版不扩展 Expression 和有序骨架 Function 的输出种类。

只保留一条数值计算链。以 EyeOpen 为例，连线求出 0.5 秒，序列键负责把该时刻解释为半闭。若预先得到一个固定整数，跨两帧和三帧目标时就丢失了各自的循环语义。

## 求值与覆盖

### 两种属性分别合并

以下是单个求值步的语义。实现可缓存已编译的目标及键数据，每一帧的候选和覆盖结果都从该步输入重建。

| 属性 | 写入地址 | 有效写入 | 无写入 |
| --- | --- | --- | --- |
| Attachment | Slot ID | 选择所属占位符，或显式清空 | 来源未激活、首键之前或被过滤 |
| Sequence | 有效时间线源 ID，普通独立 Mesh 使用自身 ID | 包括 0 在内的有效帧索引 | 来源未激活、首键之前或被过滤 |

显式清空、选中未映射的占位符、没有来源分别保留。前两种可以产生同样的空画面，但检查器、换肤和后续求解需要知道原因。链接成员按 `timeline_source` 或自身 ID 读取。冲突检测使用解析后的写入地址，不能靠显示名或当前皮肤选中的 Mesh 去重。

| 优先级，从低到高 | Attachment | Sequence |
| --- | --- | --- |
| Setup | Slot 的初始占位符，可为空 | 最终成员自己的 Setup 帧 |
| Character | 每个 Slot 至多一个直接应用 | 每个有效时间线源至多一个直接应用 |
| Motion | 已完成动作混合的占位符写入，含显式清空 | 已完成动作混合的帧写入 |
| Slider | 仍不接受 Attachment | 按约束顺序写入，须有激活骨骼和匹配的已选成员 |

对 Character 重复写入，提交时返回 `BINDING_CONFLICT` 并定位两个应用。属性面板允许在同一批操作中明确替换。不同层之间的覆盖合法。

**先按原规则混合 Motion，再把最终存在的写入覆盖到 Character 上。** 一个 Motion 内先读直接轨，再按应用顺序处理嵌套调用，后一个有效写入生效。[动作混合](../../../crates/zipzi-animation/src/skeletal.rs)在权重达到 0.5 时整组替换离散通道。后一个动作缺失的地址不会从前一动作逐项补回。最终 Motion 表中缺失的地址才露出 Character 或 Setup。此规则应以多动作淡入淡出测试固定。

例如底层 Character 选择半闭，动作 A 以权重 1 写闭眼，随后混入只有骨骼轨的动作 B。B 权重为 0.49 时仍显示闭眼，达到 0.5 时显示半闭。若另有匹配的 Slider 写睁眼，Mix 为 0 时保持原结果，0.01 时已能切到睁眼。保留两种宿主的既有语义。

### 在哪里读和写

1. **确定输入。** 播放沿用 Motion 参数、表情、呼吸、角色联动、物理的现有次序。角色应用复用 [ControlFrame](../../../crates/zipzi-core/src/function/controls.rs) 和 `sample_calls_with_controls`。同一次调用若在联动阶段已采样，保留所需端口供后续读取。仅在姿势阶段使用的调用读取该阶段参数。检查普通和紧凑播放路径，打开追踪后不得改变结果。
2. **生成候选。** Core 按需批量采样 Character 的离散应用，分别产生占位符和帧的稀疏写入。动画层沿用现有 Motion 直接轨、嵌套调用和队列混合。将最终 Motion 写入合到本步姿势输入。没有播放动作、没有骨骼轨或只拖参数时也要执行 Character 应用。
3. **解析成员。** 在 [Rig 的成员选择](../../../crates/zipzi-core/src/skeleton/rig.rs) 前合并 Attachment，随后按现有皮肤层顺序、默认皮肤和骨骼激活规则解析成员。路径约束可能使用 Slot 中的 Control，必须让骨架求解和画面消费同一选择。不得在渲染末尾补切贴图来模拟 Attachment。
4. **执行约束。** 将合并后的 Sequence 候选作为外观输入。Slider 继续读取已有姿势和约束通道，只有选中成员匹配才写序列。保留 [Slider.Time 的轨道覆盖规则](../../../crates/zipzi-core/src/skeleton/constraints.rs)。未选中的序列候选不能切换成员、激活隐藏网格或向下一帧泄漏。
5. **形成画面。** 对最终成员读取有效源的帧，没有写入时使用成员自己的 Setup。链接成员继续按源帧数求索引，再把超出该成员帧表的索引限制到它的最后一帧。图片、UV 和可选刚性位置来自同一帧，沿用既有导入变形、原生 Mesh 键、蒙皮和 Glue 的合成顺序。Setup 取值也应能在检查器中看到。

合并逻辑由 Core 提供，动画层传入宿主已经选出的写入。覆盖 [FrameEvaluator](../../../crates/zipzi-core/src/evaluation/evaluator.rs)、[动作编辑预览](../../../crates/zipzi-animation/src/motion_editing_preview.rs)、[播放和物理子步](../../../crates/zipzi-animation/src/motion_preview.rs) 以及路径、骨架检查入口。每个求值位置只合并一次，不能让预览提前合并后在 Core 再执行一遍。纯参数采样、编辑采样和队列播放各自保留原有时钟与淡化规则。

### 来源与诊断

[静态来源索引](../../../crates/zipzi-core/src/function/program/sources.rs)应覆盖两种新增的 Character 应用。属性地址区分 Slot 选择和序列源，记录实例、调用路径、导出、应用和源轨。链接成员可反查源轨，并能列出共享该来源的其他成员。

[FunctionTrace](../../../crates/zipzi-animation/src/function_trace.rs) 在实际选择和覆盖的位置记录决定。增加有类型的离散记录，保留占位符 ID、清空状态、帧索引和原因，避免把 ID 写入浮点贡献值。沿用激活序号、步骤和物理子步身份。一个可检查的结果如下。

```text
Eyes / Normal → EyeMesh      默认皮肤
  Setup                      帧 2
  Character / blink.eye      EyeOpen 0.5 → 0.5 s → 键 0.25 s → 帧 1
  Motion / wink              局部 0.4 s → 帧 0，覆盖 Character
  Slider / detail            Mix 0，未写入
  最终                        帧 0，闭眼
```

区分未激活、首键前、被过滤、被上层覆盖、成员未选中、占位符未映射、Mix 为零和目标失效。检查器读已呈现帧，查询不推进时钟。[Runtime 采样](../../../crates/zipzi-runtime/src/runtime/tasks.rs) 返回实际解析的占位符、成员和最终帧，不能再仅用 Motion 覆盖表和 Setup 推算占位符。Python 在同一采样结果中可读取最终帧、图片资产及是否使用 Setup。即使没开 Trace，也能得到正确的最终显示结果。

## P2 普通 Mesh

在空白文档创建一个四顶点 Mesh，选择“序列帧”并导入图片。作者可直接用 P0 时间线和 P1 参数接线。保存后文档中仍然没有 Bone、Slot、Skin、占位符或辅助 Slider。

### 一份帧表，一个所有者

建议在内存中由 [Mesh](../../../crates/zipzi-contract/src/model/scene_keyforms_meshes.rs) 统一拥有可选帧表。Slot 成员继续持有 Mesh 引用、区域信息和链接源。P0 先将所有帧表查询及编辑集中到以 Mesh ID 为参数的接口，P2 一次切换其实现和调用方，删除原来的成员存储和内部旧接口。

| 数据 | 改动后的职责 |
| --- | --- |
| Asset | 管理图片内容、资源租约和引用。不同 Mesh 可共享同一图片 |
| Mesh | 管理基础图片、基础 UV、顶点 ID、可选帧表及 Setup。无帧表时沿用静态显示 |
| Slot 与 Skin | 选择哪个成员参与求值。链接成员可读相同时间线，仍使用自己的图片和 UV |
| Sequence 目标 | 内部统一按源 Mesh ID 绑定。独立 Mesh 以自身为源，保留现有导入成员的源身份。同步更新契约、引用索引、删除分析、复制和查询 |

顶点数相同无法证明两张网格的顶点顺序、UV 和局部空间相同。第一版共享图片与计算，逐帧几何映射留在各自 Mesh。独立刚性 Mesh 的帧位置使用与基础顶点相同的局部空间，按帧位置相对基础顶点的差值叠加到已有形态，随后应用 Mesh 变形和父空间。未给位置时该差值为零。蒙皮 Mesh 只切换图片和 UV，新建时不接受替换绑定点的帧位置。已有导入数据继续保持原样和原求值语义。

### 无骨架也能求值

- [动画校验](../../../crates/zipzi-core/src/skeleton/animation.rs)按目标能力判断。只有独立 Mesh 序列的动作允许没有 Rig。Attachment、骨骼和约束通道继续要求相应对象存在，不放宽其他通道。
- [动作绑定](../../../crates/zipzi-animation/src/skeletal.rs)按源 Mesh 建立帧数表，直接轨和嵌套调用都使用它。保留一份 [Motion 时间线投影](../../../crates/zipzi-core/src/state/motion_timelines.rs)，不增加第二种序列轨。P2 不给 Slider 增加独立 Mesh 写入能力，继续在绑定时检查其可消费目标。
- 将准备好的帧图片、纹理槽、UV 和几何数据放入无 Rig 也可访问的 Mesh 求值布局。从[网格求值](../../../crates/zipzi-core/src/evaluation/meshes.rs)读取最终帧，移除 Slot 路径里的重复贴图替换。保留 Slot 的可见性、颜色、排序、遮罩和 Glue 行为。仅有帧索引变化时复用布局、拓扑和纹理资源。
- 同步更新编辑器的无 Rig 轨道投影、参数预览、变形编辑基准、截图和动画导出。无活动动作时按 Character 或 Setup 显示，不能因骨骼列表为空跳过序列。
- 加入或移出 Slot 时保留 Mesh、帧表、轨道与键的身份。仅因自有序列而禁止移出的[旧检查](../../../crates/zipzi-core/src/state/mesh_placement.rs)应收窄。涉及链接源、Skin 映射、Slider、导入变形或空间不兼容时先列出影响。不能保持语义的操作明确拒绝，禁止隐式烘焙或丢弃帧。

## P3 何时需要通用离散输出

若多个目标能共享时间曲线，各自用 Hold 键即可表达状态，继续沿用 P1。当同一份逻辑需要按名字重用选择结果、在多个函数间传递状态，或跨资源重排后仍保持含义时，再用以下案例检验引入类型的收益。

| 逻辑选择 | 左眼 | 右眼 | 特殊皮肤 |
| --- | ---: | ---: | ---: |
| Closed | 0 | 2 | 0 |
| Half | 1 | 1 | 3 |
| Open | 2 | 0 | 5 |

届时可评估由函数输出稳定的状态标识，Application 保存到具体帧或占位符的映射。需先定义选项集合、缺失映射、显式清空、重命名、引用删除和端口兼容性。禁止对状态标识进行数值插值。独立图片序列库另行判断，只有图片集合的批量替换、统一排序和跨 Mesh 发布确有需求时才引入。状态复用与图片共享可以分别决定。

## 兼容与回归

### 文件边界

P0、P1 使用既有序列和 Function 图结构，P1 扩展可合法应用的目标。P2 沿用一套 v53 格式，建议把内存所有权与文件字段的对应关系限定在 Project 编解码边界。

| 场景 | 读写约定 |
| --- | --- |
| 已属于 Slot 的 Mesh | 文件沿用成员上的 `sequence` 字段。读取时按 Mesh ID 归入唯一帧表，写入时由编解码器投影回所属成员 |
| 独立 Mesh | v53 在 Mesh 记录上使用可选的 `sequence`。所属 Slot 存在时此字段必须缺省。同一帧表不得出现两份 |
| 既有时间线及链接 | 文件保留原目标字段、轨道 ID、键 ID 和链接源。内部寻址改动集中在边界转换，不新增并行的旧 API 或中间版本读取器 |
| 历史工程 | 按[现行版本表](../../../crates/zipzi-project/FORMAT.md)覆盖 v22–39、v41–48 和 v53。含旧式骨骼附件记录的 v25–37 仍拒绝，v40 和 v49–52 不扩为支持版本 |

使用 [ProjectIo](../../../crates/zipzi-project/README.md) 打开支持的工程，分别验证不编辑直接保存、编辑后另存、重开，再保存并再次重开。比较帧表、资源内容、键与目标身份、Function 接线、皮肤和采样结果。无序列工程不写空帧表。首次打开历史工程不得改动源文件。P2 同步更新格式文档和固定样例。

Spine JSON 与二进制导入分别校验图集裁切、Setup、链接成员和变形。当前 [Spine 导出检查](../../../crates/zipzi-spine/src/export/inspect.rs) 会报告不支持的附件序列。加入独立 Mesh 后也要扫描无 Slot 的序列。其他外部格式沿用各自能力，在导出前定位无法表达的序列或动态应用，不能静默只导出 Setup。视频、逐帧图片等渲染输出按每帧实际结果验收。

### 实施与验收清单

| 顺序 | 涉及模块 | 合入前应通过的验证 |
| --- | --- | --- |
| 0.1　固定基线 | Contract、Core、Animation、Project | 把两帧样例和反例加入受版本控制的测试。覆盖单帧、首键前、恰好命中、末键后、所有播放模式、零间隔旧键、不同帧数、逆向跳转和重复采样 |
| 0.2　资源和键编辑 | Core、SDK、Runtime、Python | 新建帧表、写键、重排、删除引用、取消、锁定、Undo / Redo、保存重开。整段替换和专用命令对非法新目标给出一致结果 |
| 0.3　编辑器 | Editor Core、Editor | 新建眨眼和循环火焰。直接轨与嵌套调用分别 Solo / Mute，恢复后画面一致。移动键保持载荷，缩略图与当前帧一致 |
| 1.1　角色求值 | Function、Animation、Core | 完成眨眼与换肤样例。加入显式清空、未映射、链接、重复写入、路径约束、多动作淡化、Slider 覆盖、物理子步和无动作场景 |
| 1.2　接线和检查 | Editor、Runtime、Python | 一次调用应用两类输出，单独断开和撤销。预览与同源提交一致。共享调用不重复推进，Trace 开关不改变几何、事件和物理步数 |
| 2.1　独立 Mesh | Contract、Core、Project、各导入导出端 | 无 Rig 的完整创作与保存重开，加入和移出 Slot，重排顶点、扩边、删除和复制。验证无重复存储及历史工程往返 |
| 2.2　绘制与交付 | Animation、Editor、渲染与观察 | 同一输入下对照图片资产、纹理槽、UV、顶点、可见性、遮罩和最终像素。切帧、暂停、拖动和导出没有一帧延迟 |

三种采样入口分别测试。纯参数采样看 Character 与 Setup，编辑采样使用动作局部时间，播放采样使用实际激活位置、淡化和物理。比较前先对齐输入、局部时间、皮肤和有效权重。离散身份精确比较，数值与像素沿用各自已有容差。Local 和 Connected 运行同一份用例，生成契约与客户端文档一起更新。

连续输入复用已有编辑预览。在真实 UI 入口测试按下、连续两次移动、释放和取消。每次移动都检查候选、画布、当前帧标记和受影响的控件。无关投影不重建，不通知整个编辑器。文档编辑释放后只产生一次 Undo，预览和静音不产生历史。缩略图按可见范围加载，缓存按资产内容和帧映射失效，遵循 [UI 性能参考](../../references/ui-performance.md)。

### 现有测试入口

2026-12-17 在基线 `97850eb5d` 上复跑以下七条命令，全部通过。它们覆盖已有行为。上面的新增验收场景需随各阶段实现，在对应 crate 中补充可重复运行的测试。

```sh
cargo test --locked -p zipzi-core --test skeletal_rig sequence
cargo test --locked -p zipzi-core --test skeletal_rig slot
cargo test --locked -p zipzi-project --test function_native slider::
cargo test --locked -p zipzi-sdk --test authoring mesh_deform_motion::extending_a_sequence
cargo test --locked -p zipzi-sdk --test authoring project_io::function_timeline::constraint_input
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration timed_skeletal_tracks_keep_payloads
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration clip_preview::
```

格式变化时运行 `cargo test --locked -p zipzi-project --test native_compatibility` 和新增的序列往返用例。契约变化时运行 `cargo test --locked -p zipzi-contract`、`uv run --locked python tools/test_tools.py -p test_python_codegen.py` 及 `./tools/test-sdk.sh python`。连续输入通过 `./tools/test-editor.sh ui headless_tests::ui_performance` 下新增的对应测试。各阶段分别记录实际执行结果和未覆盖的场景。

## 实施记录

**0.1**　[两帧与静态皮肤样例](../../../fixtures/spine_compat/dating/sequence.json)和 [SDK 回归](../../../crates/zipzi-sdk/tests/frame_animation.rs)固定了不同长度的循环结果、嵌套秒数、Slider 的零与非零 Mix、清空与换肤、UV 和保存重开的表现。`cargo test --locked -p zipzi-core --lib sequence_tests` 和 `cargo test --locked -p zipzi-sdk --test authoring frame_animation::` 已通过。

**0.2**　新增 `EditMeshSequence`、`WriteSequenceKey`、删除键和生成的 Python 类型。重排按旧位置重写 Setup 与 Hold，播放偏移保持原值。移除仍被使用的整表需在同一批操作中先解除相关引用，存在冲突的共享定义拒绝修改。新增目标校验与历史无效轨诊断分离。SDK 的四个 `frame_animation::` 测试、Contract、Python 生成测试和 `./tools/test-sdk.sh python` 已通过，含 Local、Connected、取消、锁定、撤销、重做和重开。交互预览留在 0.3。

**0.3**　建模属性中的“序列帧”支持导入多张 PNG、选择已有图片、按 UV 查看缩略图、重排、设置默认帧和重定向删除引用。动画属性和选中的单个序列键可设置七种模式、偏移、秒数或 FPS。动作时长沿用时间线的时长编辑，面板显示实际时长。已通过 SDK 的直接与嵌套隔离用例、Editor Core 的 `timeline::retiming` 七项测试以及 UI 的 `mesh_sequence_dialog_stages_reorders_and_cancels_before_single_undo`。帧表预览限对话框内的裁切结果，未覆盖原生文件选择器和 GPU 像素验收。

**1.1**　Character 的 Attachment 与 Sequence 应用按动作局部秒数稀疏采样，输入与物理子步共用。骨架按 Setup、Character、Motion 顺序解析占位符，再按皮肤选成员，帧索引交给有序 Slider 处理。SDK `frame_animation::` 七项、`function_timeline::` 22 项、Animation `discrete_blend` 和 Core `skeletal_rig` 29 项通过（另有一项默认忽略），Editor 编译检查通过。新用例覆盖三帧边界、重复接线、换肤、显式清空、稀疏覆盖和重开。路径、物理和链接沿用原有测试，未单独构造三者组合的工程。

**1.2a**　新增单独断开应用的 `RemoveDiscrete`。Runtime 采样使用求解器实际选择的占位符及成员，返回每张序列 Mesh 的源、索引、资产和 Setup 标志。Python 的 `Frame.sequences`、`Pose.explain` 和轨道过滤共用这份结果。Trace 保留局部秒数、键 ID、键时刻和离散值，可定位被覆盖的 Character 写入。八项 SDK 帧动画回归、Contract、Python 生成检查、Local / Connected 和 Editor 编译检查通过。参数轴选择器在 1.2b 交付。

**1.2b**　参数轴和属性面板可选择动作与离散输出，显示输入范围、局部秒数范围、当前轴值的候选结果和已有调用。替换需要明确确认，可单独断开属性。Editor Core 的 `function_timeline::` 21 项和 UI 的 `sequence_mapping_preview_cancel_apply_and_undo` 通过，覆盖取消后立即重开、单次提交和撤销。预览显示候选值，尚未在画布上临时覆盖角色。

**2.1**　Mesh 在内存中统一持有序列，Project 仅在编解码时把有 Slot 的表放回成员。独立 Mesh 可创建帧表、写键、接线、求值和保存。上层编辑器、资源替换、拓扑转移、复制、图集和 Spine 检查已切换到相同所有者。[SDK 回归](../../../crates/zipzi-sdk/tests/frame_animation.rs)覆盖无 Rig 双重保存、帧位置、不同 UV、图片删除保护、8 帧 12 FPS、加入与移出 Slot 后的轨道身份和重复跳转。[原生兼容性](../../../crates/zipzi-project/tests/native_compatibility.rs) 27 项通过，含历史帧表和重复存储拒绝。另通过 Core 骨架 29 项（默认忽略 1 项）、SDK 28 项、Slider 3 项、Contract、生成检查与 Python Local / Connected。GPU 验收在 2.2 记录。

**2.2**　截图和导出按完整帧表规划纹理。60 Hz 回放网格上的两个时间点先按整数步相减，再换算为秒，避免恰好命中保持键时迟一帧。非网格时间保留原精度。变形编辑会读取角色接线、嵌套调用或 Slider 选中的帧位置。Cubism 模型导出和 Spine 导出对无法表达的帧表报告 Mesh ID。

[GPU 对照](../../../crates/zipzi-observe/tests/capture.rs)在 Metal 和 wgpu 上通过，覆盖重复采样、逆向跳转、蓝色切换、透明帧与遮罩。动画库 73 项、Metal 截图 12 项、纹理规划 11 项、编辑器时间线 8 项和界面 3 项通过。Python 的 Local 和 Connected 均通过独立 Mesh 动作采样、PNG 序列和 H.264 导出用例。另验证了只复制 Mesh 与同时复制图片时的资源引用、本地 Spine 参考工程及图集裁切。界面自动化使用已有图片，未自动操作系统文件选择器。未做 Windows 原生验收。

本轮止于 P2。帧表对话框用裁切缩略图预览，映射对话框显示候选值，应用后画布更新。P3 保留为评审条件。
