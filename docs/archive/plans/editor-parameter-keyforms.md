# Parameter 与 Motion 的属性行和独立打键

阶段 0–5 已实施 · 设计基线的现状按 `codex/function` 的 `8a02ccf2c` 及工作区中的面板改动核对。本文的示意图、实施顺序和验收条件描述目标行为。已交付的入口见 [Editor workflows](../../../crates/zipzi-editor/WORKFLOWS.md)。

**Parameter 和 Motion 都按「对象 → 属性」组织。作者选择属性，沿当前横轴独立打键。** Motion 的横轴是动作时间，Parameter 的横轴是选中的参数值。Function 已经能存储和求值独立曲线。两页共享属性选择器。参数页把独立属性、整组采样和共享表呈现在同一条输入轴上，每一类沿用自己的写入规则。

| 评审时先看这四类差异 | 建议 |
| --- | --- |
| 两页都能写，入口不同 | 参数值、骨骼旋转、部分约束先统一到属性行 |
| Motion 有独立轨，Parameter 只能映射或整组编辑 | 先用同一根骨骼的 X 和 Rotation 验证两个分量可以独立创建和修改 |
| 两页共用的新增目标 | Mesh 本地透明度与颜色差值独立打键，保留原有形态表 |
| 由当前横轴决定的能力 | Parameter 保留多维形态表。Motion 保留只在时间推进时触发的事件与物理重置 |

**本分支只维护一份 v53 工程格式，不保证分支内不同提交之间的兼容性。** 计划迭代代号只在计划中使用。代码、协议能力名、测试和样例按功能命名。

[操作示例](#操作示例) · [属性支持对照](#属性支持对照) · [底层能力与缺口](#底层能力与缺口) · [编辑规则](#编辑规则) · [面板分工](#面板分工) · [命名与工程版本](#命名与工程版本) · [实施顺序](#实施顺序) · [验收与验证](#验收与验证)

## 实施记录

下文的属性对照以设计基线为准。已交付的变化按阶段记录在这里。

- **阶段 0**（`5fd21776d`）完成能力、场景、测试与样例改名。保留工程 v53，未引入中间格式。原生往返、历史导入、Local 和 Connected 均已覆盖。原有发梢轨迹严格对比在 Apple Silicon 的第 3 个样本有浮点差异，已用改名前的代码与样例复现，未重录或放宽断言。
- **阶段 1**（`1692e416d`）在同一条参数轴上显示可直接寻址的参数联动、骨骼旋转、约束输入曲线及 Mesh 形态表。两页共用搜索添加区域。已有映射保留独立的来源与编辑路径。用 [Editor Core 混选测试](../../../crates/zipzi-editor-core/tests/cases/function_timeline.rs) 和 [真实 UI 场景](../../../crates/zipzi-editor/headless_tests/ui_performance/function.rs) 验证行选区、过滤、标签切换、重复 K 和一次撤销。曲线插入复用[区间拆分](../../../crates/zipzi-core/src/curve/editing.rs)，自动平滑会改变原曲线时拒绝写入。二维盘按绑定匹配，移除水平轴采样前显示每行的格数变化。

- **阶段 2**（`ca1449933`）[普通形态行](../../../crates/zipzi-editor-core/src/timeline/function_view.rs)覆盖 Mesh、Warp、Rotation Deformer、Bone 和 Part。通过[采样预览](../../../crates/zipzi-editor/src/panels/timeline/sampling.rs)逐对象勾选，检查新建绑定、加轴、补点或降维的格数，确认时发布同一份[草稿](../../../crates/zipzi-editor-core/src/authoring/sampling.rs)。保留当前切片要求每个目标都已有该样本，重采样则按各表范围截取当前值。最后一个采样只能走降维。绑定管理保留空绑定、未配置轴、改值和删除整个绑定，已配置轴及其样本可直接跳到参数页。

- **阶段 3**（`69db497e6`）按骨骼、通道和应用 ID 独立解析七个局部分量。X/Y 使用距离，旋转及剪切使用角度，缩放使用倍率。满权重时倍率直接乘基础值，部分权重从 1 混合，基础缩放为零时保持零。新增六个分量禁止重复创建直接来源，旋转仍支持有序覆盖。属性连接、采样、权重、断开和追踪使用同一通道。标量表按输出单位检查值域。Runtime 与 Python 统一为 `function_bone_channels` 和 `drive_bone`。v53 的权重字段为 `bone_weight`，已同步 Turn 和 LookAt 样例及校验和。[七通道编辑测试](../../../crates/zipzi-editor-core/tests/cases/function_timeline.rs)覆盖普通姿势表并存与重开，[SDK 测试](../../../crates/zipzi-sdk/tests/function_properties.rs)验证共享来源、零缩放、权重和实测轨迹。

- **阶段 4**（`a534818f5`）为 Mesh 增加本地外观差值和独立形变。Parameter、Motion 共用七个外观分量。普通形态后依次合成角色、动作差值，再应用 BlendShape 和继承外观。[Face 验收](../../../crates/zipzi-editor-core/tests/cases/function_timeline.rs)覆盖独立外观、联合采样、按顶点 ID 存储的形变、编辑预览和正式播放。独立形变的[网格转换](../../../crates/zipzi-core/src/function/deform.rs)沿用普通表的切片方案。[视口拖动](../../../crates/zipzi-editor-core/src/control_edit.rs)写入所选的 Deform 格点，断开后保留普通表。Python 提供 `drive_mesh_appearance`、`deform` 和 Motion 的 `mesh_appearance`，能力名为 `mesh_property_keys`。

- **阶段 5a**（`5cd540b20`）两页共用 [约束可用通道](../../../crates/zipzi-contract/src/skeleton/constraints.rs)，根据 IK 链长、变换映射、路径单位和 Slider 时钟筛选。IK 开关用 0/1 阶跃键，骨架物理输入在实际子步追踪。Slot 明色 RGBA 与可用的暗色 RGB 可按分量添加，保留 Motion 颜色选择器的成组提交。播放时按分量应用动作权重，再执行有序 Slider。[SDK 验收](../../../crates/zipzi-sdk/tests/mesh_deform_motion.rs)覆盖同一 Slot 多通道、首键前后、回拖和重开。Python 提供 `drive_slot_color` 与 `slot_color`。

- **阶段 5b**（`22dabdfae`）在参数坐标上直接选择附件、序列帧、Slot 或独立 Mesh 的整数绘制优先级。首键前未激活，∅ 是明确隐藏，序列索引从零开始。按 K 保留当前选项，删除末键需要确认断开。参数键和映射输出共用目标冲突检查。Motion 的排序仍是一条共享记录，改写同一时间的一个成员保留键 ID 和其他成员，新时间的排序继承上一条记录。参数和时间来源分别记录坐标、秒数及其实际命中的键。见[跨入口验收](../../../crates/zipzi-sdk/tests/frame_animation.rs)和[编辑测试](../../../crates/zipzi-editor-core/tests/cases/function_timeline.rs)。Python 能力为 `parameter_steps`。事件、循环和物理重置继续使用动作时钟。

- **阶段 5c** 在参数页接入 [Glue 强度、Offscreen 映射、BlendShape 共享表与约束权重](../../../crates/zipzi-editor-core/src/timeline/shared.rs)。Glue 强度可单独打键，保留顶点对和权重。相同外观槽之间插入 Part 采样仍引用原槽，两端均为中性时维持中性。点击槽号重新映射，点击不透明度修改所有引用该槽的格点，先创建独立槽可只改当前格点。共享表和权重使用[自己的预览与确认](../../../crates/zipzi-editor/src/panels/timeline/shared_samples.rs)，普通 K 不改这两类表。变更基准点时若约束使原结果无法保留，整次操作拒绝写入。[共享编辑测试](../../../crates/zipzi-editor-core/src/property/glue.rs)和[外观槽测试](../../../crates/zipzi-editor-core/tests/cases/ordinary_binding.rs)覆盖取消、过期、撤销及保存重开。

### 补键与断开的边界

- 离散键、Deform 和联合外观表按精确坐标识别键，普通形态仍按参数精度吸附。一次调用的输出被多个属性、权重或调用参数使用时，参数页标出共享源，禁止就地改表。断开最后一个使用者时清理不再被引用的本地调用，保留可复用的定义。
- 在 Deform 的已有采样范围外按 K，新切片写零偏移，旧端点和新键之间按表的规则插值。给已有 Deform 添加一维时，在新轴的两端和游标处复制原表，重合的采样只保留一份。见 [Face 回归测试](../../../crates/zipzi-editor-core/tests/cases/function_timeline.rs)。
- 在另一条参数轴上添加已有的骨骼旋转时，先提示覆盖范围并允许输入相对基础姿势的角度。确认后创建新来源，取消不写入。见[旋转覆盖交互测试](../../../crates/zipzi-editor/headless_tests/ui_performance/function.rs)。

### 保留的边界

- [动作轨道](../../../crates/zipzi-animation/src/motion_tracks.rs)负责模型透明度、EyeBlink 和 LipSync。全局透明度留在播放快照，效果组按既有顺序作用于成员。参数页可驱动真实成员参数。无播放器时的全局输出和效果组重复作用规则尚未定义，暂不提供同名组轨。
- [Pose](../../../crates/zipzi-animation/src/pose.rs)先解析 Part 对应的真实参数。存在时可直接为它打键。虚拟通道需要播放宿主处理淡化和缺少 Pose 的情况，参数页保留普通 Part 绘制顺序与 Offscreen 映射。
- Source Deform 保留导入的附件身份及运动轨道。无可逆映射时不能把 Mesh 的局部位移回写成源附件变形。事件和 Physics Reset 仅随时间推进触发。

## 操作示例

在 Parameter 打开 Angle X，选中眼睛。使用「＋ 添加 → 属性」搜索 Opacity。当前 X 为 15，眼睛还有一份由 X、Y 共同驱动的普通形态。添加透明度时，只给透明度写一个键。原来的形态表、形变和绘制顺序都不变。给 Deform 在 X = 0 处单独打键，再回到 X = 15，透明度仍然只有 15 这一个键。

```text
Parameter / Angle X      [＋ 添加] [关键点  曲线  连接]   X = 15   Y = 15   [打键 K]
                                         −30       0      15     30
▾ Head
    ◇  Rotation           +6°              ◆        ◆             ◆
    ◇  Position X         +2               ◆                      ◆
▾ Eye
    ◆  Opacity            0.75                              ◆
    ◇  Deform             形变                      ◆
    ◇  普通形态            X × Y            ○        ○             ○
▾ Parameters
    ◆  Smile              0.40             ◆               ◆
```

图中的 ◆ 是本行的键，◇ 是当前坐标可补键。普通形态行的 ○ 表示 X 有采样，但固定的 Y = 15 尚未采样。只有这行需要同时判断 X、Y。切到 Motion 后，标尺变成帧，写入当前动作的本地时间。两页共用搜索、分组、选择、数值输入、菱形和 K，工具栏只提供当前目标可执行的操作。

**独立打键的判据**是新增、移动、删除某个属性的键后，同一对象其他属性的键 ID、坐标、插值及源数据保持不变。移动骨骼会带动子对象，改变透明度会影响最终画面，这些求值结果的变化不算给其他属性打键。作者显式复用了同一曲线时，界面必须标出共享关系。

已有工程中的「普通形态」仍代表一整组采样。展开后可查看和编辑格点里的字段，子项标明「随形态」，只在父行显示一套采样菱形。独立的 Opacity、Deform 另有各自的键。打开工程、展开行或切换标签都不拆表。

## 属性支持对照

下面三张表记录**当前实现**。最后一列是建议补齐的工作。表中的「添加」指可从空白状态通过页内「＋ 添加」创建普通轨道。「专用」指另有明确的编辑入口。「映射」指参数决定源 Motion 的采样时间，属性键仍属于源动作。「整组」指多个字段共用一套格点。「无」指该页没有这种直接目标，仍可能通过其他参数、父对象或效果间接改变画面。

### 参数、骨骼与约束

| 属性 | Motion 当前能力 | Parameter 当前能力 | 下一步 |
| --- | --- | --- | --- |
| 参数值，如 Smile | 添加参数轨，在时间上独立打键 | 「驱动参数」可建本地曲线，支持覆盖、加法、乘法、权重和顺序。也能映射动作的参数输出 | 复用现有曲线。按每次应用分行，区别源值、混合权重和最终值，拒绝反馈环 |
| Bone · Rotation | 添加独立旋转轨，存局部角度偏移 | 已有独立旋转曲线、旋转应用和权重。可通过函数检查器创建，也可映射骨骼动作。普通 Bone 形态另存完整姿势 | 直接提供旋转属性行，隐藏创建函数和接线的常规步骤。保留「普通姿势」行 |
| Bone · X、Y | 各有独立位置轨，存局部位移 | 已有通道、距离单位、骨骼求值和动作映射。普通姿势整组存储。通用属性连接仅开放旋转这个骨骼目标 | 为 X、Y 增加直接建曲线、应用、断开和追踪，两个位置通道独立 |
| Bone · ScaleX、ScaleY | 两条独立轨，存倍率 | 可随普通姿势或映射动作生效，缺少直接属性入口 | 按倍率接入。1 为中性值，基础缩放为 0 时禁用从最终值反算 |
| Bone · ShearX、ShearY | 两条独立轨，存角度偏移 | 可随普通姿势或映射动作生效，缺少直接属性入口 | 分别接入角度曲线，不能与 Rotation 合并计键 |
| Slider · Time、Mix | 手动 Slider 有 Time，手动和自动都有 Mix | 同样的目标可在参数检查器接曲线、常量或兼容输出 | 将已有来源投影成行。Time 用秒，自动 Slider 仍由其时钟控制 |
| IK · Mix | 添加权重轨 | 已有权重输入和检查器 | 补行和打键入口，显示被动作轨覆盖的情况 |
| IK · Softness、BendPositive、Stretch、Compress | 双骨有 Softness 和 BendPositive，单骨有 Compress，均有 Stretch | 无对应的直接约束输入 | Softness 按距离处理。后三项为离散开关，使用阶跃键并验证骨链条件 |
| Transform 约束 | 按实际映射生成 MixRotate、MixX、MixY、MixScaleX、MixScaleY、MixShearY | 无对应的直接约束输入 | 按映射目标去重，补输入单位、读取顺序和合法范围。与 Rotation Deformer 分开 |
| Path 约束 | Position、Spacing、MixRotate、MixX、MixY 可添加 | 无对应的直接约束输入 | Position、Spacing 按路径模式决定距离或比例，保留原有导入单位。其余三项按各自混合规则处理 |
| 骨骼 Physics · Mix、Wind | 两条可添加轨 | 已有 Mix 和 Wind 的独立输入 | 复用权重和 Control 输入，分别在约束及物理子步的实际读取位置验证 |
| 骨骼 Physics · Inertia、Strength、Damping、Mass、Gravity | 可添加对应轨 | 无对应的直接约束输入 | 扩展输入校验和子步采样。Mass 必须为正，Damping 不得为负。与角色物理组的配置分开 |
| 有序骨架 Function | 本身不生成一组通用约束轨 | 在指定求解位置读取局部姿势和可见参数，属于专用调用 | 查看实际读写和顺序，进入调用源。不能把求解中的姿势当作求解前的普通骨骼键 |

核对入口包括 [Motion 标量候选](../../../crates/zipzi-editor-core/src/timeline/projection/skeletal.rs)、[七个骨骼通道及合成](../../../crates/zipzi-contract/src/skeleton/animation.rs)、[各约束实际开放的通道](../../../crates/zipzi-contract/src/skeleton/constraints.rs)、[Character 可连接的约束输入](../../../crates/zipzi-core/src/function.rs)和[骨骼应用求值](../../../crates/zipzi-core/src/evaluation/bones.rs)。约束应按「约束种类 + 通道 + 当前配置」查询。例如同为 Mix，IK 已有入口，Path 的 MixRotate 仍需接入。

### 外观、形变与排序

| 属性 | Motion 当前能力 | Parameter 当前能力 | 下一步 |
| --- | --- | --- | --- |
| Model · Opacity | 添加模型透明度轨，结果单独保留在动画快照中 | 无直接的模型透明度应用 | 如需参数控制全局透明度，补无播放器时的结果输出及与 Motion 的合成顺序 |
| Model · EyeBlink、LipSync | 配置了对应组或已有轨时可见，由动作宿主作用到成员参数 | 可直接驱动成员参数。没有同名的角色效果组轨 | 保留动作效果组的执行顺序。参数侧优先提供成员参数，整体控制需先定义组的宿主和避免重复作用的规则 |
| Part · Opacity | 添加部件透明度轨。可能落到同名真实参数或虚拟 Pose 通道，无 Pose 有诊断 | 可驱动已存在的真实参数。普通 Part 形态只存绘制顺序 | 能解析到真实参数时指向同一来源。虚拟通道需定义 Pose 读取、淡化及无 Pose 时的行为 |
| Slot · RGBA、Dark RGB | 专用颜色控件成组提交，底层分通道存储。已有轨可见 | 无 Slot 颜色的直接应用 | 为各分量接入目标、合成和来源。保留颜色选择器的一次提交，标明暗色通道可用条件 |
| Mesh · Opacity、Multiply RGB、Screen RGB | 本地差值时间轨，每个分量独立 | 单轴差值曲线或独立联合表，也保留普通形态和 BlendShape | 首次 K 的中性差值为 0，按分量追踪 |
| Mesh · Deform | 专用视口和顶点工具可写局部偏移或蒙皮影响偏移。已有时间轨可见 | Deform 独立存局部顶点偏移，普通形态保留绝对顶点、外观和绘制顺序 | 选定 Deform 格点后拖动视口顶点，增删切片只作用于这张表 |
| Source Deform | 保留已有附件变形轨及其键，按源和导入布局解析 | 无直接附件变形应用 | 保留源身份及稀疏布局。可以定位来源，具备可逆的几何映射后再开放直接编辑 |
| Mesh、Slot · Draw Order | 可显示已有的阶跃式排序键。一键可包含多个 Slot 和独立 Mesh 的优先级，不在普通属性添加列表中 | 普通 Mesh 形态可含连续绘制顺序，也可有增量。Slot 成员受 Slot 顺序控制 | 区分局部顺序、动作排序记录和最后的渲染序号。单项改写不得清空同一排序键的其他成员 |
| Part · Draw Order | 无独立 Part 排序轨 | 普通 Part 表和增量表已有此值，缺普通参数行 | 先开放普通表编辑。新建独立曲线时明确与 Part 表的关系 |
| Warp · 控制点、Bezier 控制器、外观 | 无直接轨，可通过参数轨间接驱动 | 普通 Warp 形态整组存储，另有控制点与外观增量 | 先显示普通 Warp 行。独立外观复用外观通道，控制点保留阵列尺寸、控制器和专用编辑器 |
| Rotation Deformer · 原点、角度、缩放、翻转、外观 | 无直接轨，可通过参数轨间接驱动 | 普通旋转形态和外观整组存储，部分字段有增量 | 先显示普通行。原点保留创作精度，角度和缩放分别建轨，翻转按离散值处理 |
| Glue · 强度 | 无直接轨 | 已有仅包含强度的普通表及增量，顶点对权重另由画笔编辑 | 直接展示已有强度表，补其专用结构操作。打强度键不改顶点权重 |
| Offscreen · 外观 | 无直接轨 | 普通外观由 Part 格点映射到外观槽，可共享或为中性。另有独立增量目标 | 显示所属 Part、槽和共享范围。映射编辑与独立外观应用分开 |
| BlendShape · 增量及约束权重 | 可打驱动参数的时间键 | 已有共享采样表、基准点、约束及各目标的增量，检查器能显示关系 | 用专用行显示表与使用者。增删遵循共享表规则，不能由普通形态命令代写 |

四种常被混淆的透明度分别作用于全局结果、部件的 Pose 输入、Slot 颜色和 Mesh 本地外观。在一只眼睛上改透明度，不应给眼睛所在的整个 Slot 或 Part 建键。可对照 [Motion 写入](../../../crates/zipzi-animation/src/motion_tracks.rs)、[Mesh 形态与 Offscreen 映射](../../../crates/zipzi-contract/src/model/offscreens_scene_bindings.rs)、[场景形态](../../../crates/zipzi-contract/src/model/scene_keyforms_meshes.rs)、[增量类型](../../../crates/zipzi-contract/src/model/blendshapes.rs)、[Glue 求值](../../../crates/zipzi-core/src/evaluation/glue_controls.rs)和[排序键及变形键](../../../crates/zipzi-contract/src/skeleton/animation.rs)。

### 离散属性、调用和时间行为

| 属性 | Motion 当前能力 | Parameter 当前能力 | 下一步 |
| --- | --- | --- | --- |
| Slot · Attachment | 专用命令可选占位符或显式隐藏 | 可映射动作中的附件输出、预览和断开 | 先显示来源及当前选择。若要在参数轴直接打键，增加按参数取离散值的来源，区分隐藏、未激活和无键 |
| Mesh · Sequence | 专用序列帧键保存模式、帧索引、间隔，支持无骨架 Mesh | 可映射动作中的序列输出，按共享序列源检查冲突 | 直接键只选择帧。循环、延时等带时间行为继续由动作采样，保留链接源和换肤规则 |
| 引用 Motion 的采样时间 | 父动作的时间映射到子动作的秒数 | 参数可映射到秒数，可选骨骼、参数及离散输出。映射曲线和源属性各有自己的键 | 两页共用调用行。编辑映射只改本次调用，编辑动作键须定位源并说明共享范围 |
| 函数输入、应用权重和多维标量表 | 可编辑兼容调用的输入，源轨与调用分开 | 有实参曲线、参数和旋转应用权重、ScalarGrid 及来源选择器 | 只有直接沿当前轴可寻址的来源显示可写菱形。常量、计算结果、共享源提供对应的修改或定位操作 |
| 事件、Physics Reset | 独立的事件记录和物理重置时间键 | 参数试摆没有跨帧事件语义 | 保留在 Motion。来回拖动参数不派发事件、不重置物理、不启动播放 |
| FPS、帧吸附、Frame Step、循环播放 | 动作时间和区间设置 | 参数有范围、精度、循环取值和固定维度 | 参数使用本域坐标。时间映射的纵轴可显示秒或源帧，横轴不套用 FPS |
| 未解析目标、未知模型通道、受保护的导入轨 | 可保留记录并显示诊断，部分操作受限 | 不自动产生可写属性 | 保留来源和原因，禁止通过新入口绕过导入保护 |

可对照 [Motion 轨道投影](../../../crates/zipzi-editor-core/src/timeline/projection.rs)、[专用写入命令](../../../crates/zipzi-editor-core/src/timeline/editing.rs)、[参数映射的候选及反解](../../../crates/zipzi-editor-core/src/timeline/remap.rs)和[帧动画的输出合并规则](function-frame-animation.md)。自动眨眼配置、表达式、角色物理组和有序求解仍按各自的宿主编辑。能够影响某属性只意味着可以查到这条路径。

## 底层能力与缺口

### 已有能力可以直接复用到哪一步

完整的属性行要能回答四个问题。谁持有这组键？当前轴值怎样到达它？采样结果写入哪个对象的哪个属性？在当前编辑上下文中能否改写这个来源？据此可以区分三种工作量。

| 现状 | 例子 | 需要修改的层 |
| --- | --- | --- |
| 已有来源、目标和写入命令，缺统一入口 | Smile、骨骼旋转、IK Mix、已有的普通 Warp 绑定 | Editor Core 枚举和规划，UI 统一行及操作。沿用现有工程数据 |
| 能表示或求值，缺少直接创作路径 | Bone X、Y、缩放、剪切，动作映射得到的骨骼属性 | 补属性地址、建键和解除命令、单位校验及来源追踪，验证原有输出能否直接复用 |
| 缺独立目标，或缺对应的键数据 | Mesh 本地透明度、独立参数形变、直接按参数选择附件 | 扩展契约、文档校验、求值和保存重开，随后接入 SDK 和 UI。每种值单独验收 |

[Function 定义](../../../crates/zipzi-contract/src/function.rs)已将轴、调用、输出和应用分开。[编辑命令](../../../crates/zipzi-contract/src/function/edit.rs)的 `ScalarKey` 可沿参数轴创建或更新一条标量曲线，`ArgumentKey` 改调用实参，`RotationKey` 在单输入定义里编辑独立旋转，`SetProperty` 将兼容来源接到属性。给 Character 新建本地曲线之后，还需要显式应用输出，才能改变画面。

例如同在 Angle X 页，下面三行的键分属不同位置。

| 选中的行 | 采样路径 | 按 K 应修改的内容 |
| --- | --- | --- |
| Head · Rotation | Angle X → 本地角度曲线 → 骨骼旋转应用 | 本地曲线的一个角度键 |
| Blink · 采样时间 | Angle X → 本地秒数曲线 → Blink 的 time 输入 | 本次调用的一个映射键。Blink 的源轨保持不变 |
| Eye · 普通形态 | Angle X 和固定的 Angle Y → MeshGrid → Eye | 整个格点。缺轴样本时先扩展对应切片 |

[双骨骼测试](../../../crates/zipzi-sdk/tests/function_timeline.rs#L303)在同一参数驱动的函数里给两根骨骼分别设 −30、0、30 和 −30、10 两套旋转键。把后一条曲线的 10 移到 20，保存重开，前一条定义保持不变。它验证了独立曲线和持久化能力，尚未覆盖同一骨骼的不同分量。后者是本方案的第一项新增验收。

### 1. 统一可选属性和已有行

[Motion 的添加面板](../../../crates/zipzi-editor/src/panels/timeline/add.rs)只列 `editable`、无已有轨且 `has_scalar_value()` 的候选。[行投影](../../../crates/zipzi-editor-core/src/timeline/projection.rs)则从有键的通道构建树。因此「能看见」「能从零添加」「能在当前行按 K」在 Motion 里也有区别。现有 Slot、序列和形变工具应继续使用各自的写入命令。

[ParameterTimeline](../../../crates/zipzi-editor-core/src/timeline/function_view.rs)的 `GridRow` 当前只收集直接读该参数的 Mesh Grid。[参数联动](../../../crates/zipzi-editor/src/panels/timeline/control_links.rs)、[约束输入](../../../crates/zipzi-editor/src/panels/timeline/constraint_inputs.rs)、[调用与旋转](../../../crates/zipzi-editor/src/panels/timeline/control_functions.rs)和[动作映射](../../../crates/zipzi-editor/src/panels/timeline/mapped.rs)又分别组织曲线或检查器控件。只把 `row.mesh` 改为任意对象，仍然无法区分同一骨骼的 X 和 Rotation。

建议在 [Core 的属性解析](../../../crates/zipzi-core/src/function/program/properties.rs)和[连接检查](../../../crates/zipzi-core/src/function/program/connections.rs)上扩展查询。Editor Core 从同一份文档快照取得两份结果。「可添加属性」包含未绑定的合法目标，「已有行」逐项解析已经写到该目标的来源。候选、行菜单、Properties、快捷键与提交使用同一套规则。

| 查询结果 | 必须包含的信息 | 用途 |
| --- | --- | --- |
| 目标属性 | 宿主、对象类型和稳定 ID、属性及分量、单位、合法范围、中性值、读取阶段 | 选择器区分 Head.X 和 Head.Rotation，同一属性跨两页定位 |
| 来源和作用域 | 动作轨 ID 或实例、调用路径、应用 ID、定义与输出、绑定 ID、共享使用者 | 同一目标的多条贡献分别列出。调用的局部实参与共享源曲线拥有不同编辑地址 |
| 当前坐标 | 本地秒数或轴 ID 与精确值、固定维度、映射后的源坐标、是否可逆 | 直接编辑、编辑本次映射或跳到源。不能靠显示数值反推地址 |
| 键和采样 | 曲线键 ID、排序或离散记录 ID，或轴 ID 到样本 ID 的完整组合 | 分开判断已存键、插值、未激活、无来源和不可写。避免把相邻点合并 |
| 操作范围 | 创建、补键、数值修改、移动、删除、断开、跳转、隔离预览分别是否可用及原因 | 行可见时也能解释为什么不能建键，禁止靠一个 `editable` 决定所有按钮 |

行身份包含当前页、目标属性和具体来源。场景选区只定位对象并展开分组，行选区决定 K 写入的属性。反向选择行可高亮对象，但选 Head.X 后回传的场景选择不得顺带选中 Head.Rotation。缓存的行结构只在目标、文档结构或来源变化时更新。游标、键状态、当前值和锁单独刷新。开启另一个参数标签后保留各自的行选区、切片、搜索和滚动位置。

### 2. 补齐曲线编辑与多维标量表

- **局部曲线。** [现有 K](../../../crates/zipzi-editor-core/src/authoring/function_curve.rs)能对唯一调用、直接沿当前轴取值的局部曲线插入采样值，也能移动、删除和编辑曲线。主视图目前把[曲线选择和网格选择分开派发](../../../crates/zipzi-editor/src/panels/timeline/view.rs)。改成先收集明确选中的行，再按来源生成一批命令。共享或间接映射不能靠新建同名曲线绕过。
- **插值保真。** [Function 的插键实现](../../../crates/zipzi-core/src/state/function_data/edit.rs#L1168)给新段使用 Linear。[Motion 的普通曲线插键](../../../crates/zipzi-sdk/src/motion_curve.rs#L539)按原区间拆分。前者即使在游标处写入精确采样值，也可能改变两侧的 Bezier 或阶跃结果。抽出按原曲线类型拆段的逻辑，保留已有键 ID、手柄和方向。自动平滑需验证相邻区间，不能保证等价时提示影响。带采样内点的骨骼段继续使用专用规则。非秒轴禁止 Frame Step。
- **标量表。** [ScalarGrid 校验与求值](../../../crates/zipzi-core/src/evaluation/function_grid.rs)当前只接受 Control、Ratio、Weight 输出，最多 65,536 格。现有角度、距离、秒单位的单轴曲线可以直接用。要让它们由 X、Y 联合采样，需扩展表的输出校验或显式接单位转换，保持端口和运行时范围一致。现有表的插点限内部区间，增减输入端口、扩展边界、曲线转表都需显式规划，不能给曲线自动加第二根轴。
- **寻址和重采样。** 沿用 [Function Grid](function-grid.md) 中的 `GridLayout`、`GridPoint` 和 `GridEditPlan`。普通表沿用形态精度和吸附，纯标量表按精确样本判断，越界可能未激活。编辑表时先检查完整组合和容量。单独的 X 与 Y 曲线永远不会自动合成一张二维表。

### 3. 从旋转扩展到七个骨骼分量和约束

[属性地址](../../../crates/zipzi-contract/src/function/edit.rs#L57)目前覆盖调用实参、骨骼旋转、应用权重、约束输入和目标参数。[目标单位](../../../crates/zipzi-core/src/function/schedule.rs)与骨骼求值已识别七个分量。建议按骨骼 ID、`BoneChannel` 和应用 ID 解析属性，更新创建、改接、解除、锁、复制、引用清理及查询的所有调用处。工程中已存在的旋转应用与权重保持原有含义。

以 Head 为例，普通姿势在当前位置给出 X = 12、Rotation = 10°。希望写到局部 X = 17、Rotation = 16°，在没有其他贡献且旋转满权重时，两条曲线分别存 +5 和 +6°。之后只给 X 补键，Rotation 的键集合不变。ScaleX 的基础值 2、目标值 3，存 1.5。旋转应用原有的权重和覆盖顺序不能直接套给缩放。新增分量首版只开放单个直接来源，已有多来源逐项显示，新增冲突要显式改接。

约束新增通道须同时更新可见条件、单位、允许的值、函数应用校验和求解读取。优先接已有的五种组合，随后逐项开放其他约束。保留 Setup 基准值、有效 Motion 轨的优先级和前序 Slider 的实际贡献。离散开关拒绝平滑插值。自动 Slider 的 Time 始终归自身时钟。不能通过菜单外的 SDK 请求绕过这些检查。

### 4. 让同一 Mesh 的透明度和形变真正独立

[现有 MeshGrid](../../../crates/zipzi-core/src/state/mesh_functions.rs)只有一个形态输出。[网格写入](../../../crates/zipzi-editor-core/src/authoring/grid_cell.rs)先补齐缺失的整片，再修改目标格的透明度。[运行时](../../../crates/zipzi-core/src/evaluation/meshes.rs)也用同一组格点和权重采样顶点、外观及排序。单改已有格的透明度已经可行，独立新增透明度键仍缺少单独的应用目标。

建议保留现有 MeshGrid，为新创建的独立属性增加以下路径。下列合成方式是本提案的设计选择，需要通过样例验收。

1. **先接本地透明度。** 为 Mesh ID 和 Opacity 分量声明独立的标量目标。Parameter 使用已有参数曲线，Motion 使用本地秒数曲线，两者拥有各自的应用和键 ID。两页缺少这一目标，不能借用 Model、Part 或 Slot 的地址。源曲线存相对本地基础透明度的差值，0 为中性值。首次 K 写 0，原表在别处的透明度变化仍保留。
2. **定义合成位置。** 建议在基础值或普通形态求值后，依次加上 Parameter、Motion 的有效本地差值，再按现有顺序应用 BlendShape、父级外观及后续合成。无贡献、断开或未激活时完全沿用原结果。新输入校验有限值，合成后的局部透明度不得为负。保留合法导入的高于 1 的值，不能在加载或首次 K 时统一截断。UI 同时提供本行差值和本阶段结果，不能从带父级、遮罩或播放混合的最终像素反算。
3. **再接几何。** Parameter 的新 Deform 行只保存几何偏移，单轴和多轴沿用网格寻址及转换规则，按稳定顶点 ID 对应，首次以零偏移建立中性采样。没有有效贡献时不改变可见性。已有普通形态保留绝对顶点。Motion 继续用原有的顶点和蒙皮影响偏移。必须分别覆盖重建网格、蒙皮、父空间、Glue、源附件及撤销。不能借几何 K 顺带创建外观和绘制顺序样本。
4. **处理多来源。** 同一宿主内再次添加同一属性，默认定位现有行。需要第二维时显式选择联合采样，列出转换前后的格数与插值影响。需要独立叠加时先明确来源、顺序和中性值。首版不静默叠加同一属性的多个写入者。原形态可以继续单独编辑，断开独立属性只去掉该贡献。

例如在 [Face 工程](../../../fixtures/function/calls/face-v53.zipzi)的 (15, 15) 处，普通形态结果为 0.75。通过**普通形态**写入 0.25，现有[回归用例](../../../crates/zipzi-editor-core/tests/cases/function_timeline.rs#L54)验证了 9 格扩成 16 格。通过**独立 Opacity** 写入本地结果 0.25，只产生 −0.50 的透明度贡献，普通表仍为 9 格，形变没有新键。只沿 X 建曲线时，同一个 X 的其他 Y 切片也受该差值影响，创建时应显示「作用于所有 Y」。若只想控制特定组合，显式选择 X、Y 联合采样。

### 5. 补齐存储、求值与对外接口

| 环节 | 必须补齐的能力 |
| --- | --- |
| Contract 和 Core | 对照 [Function 类型](../../../crates/zipzi-contract/src/function.rs)、[通道类型](../../../crates/zipzi-contract/src/function/timeline.rs)和[接线规则](../../../crates/zipzi-core/src/state/function_data/wiring.rs)，补齐目标身份、宿主白名单、值类型、单位、冲突与断开策略。已有 Timeline 使用本地秒数。直接参数离散键需按参数坐标采样，不能依赖隐藏动作或虚构 FPS |
| 编辑命令和 SDK | 将查询与写入使用的属性解析统一。空白目标可在同一 Draft 建来源、接应用、写首键。解除一条应用不删其他使用者，删除末键先处理来源依赖。同步更新命令契约、Runtime 查询、Python 生成和调用处 |
| 求值和预览 | 对照[角色联动](../../../crates/zipzi-core/src/function/controls.rs)、[紧凑播放](../../../crates/zipzi-core/src/function/playback.rs)、[动作编辑预览](../../../crates/zipzi-animation/src/motion_editing_preview.rs)和[正式播放](../../../crates/zipzi-animation/src/motion_preview.rs)。无 Motion 试摆也要读到 Character 属性。已有调用的多个输出只计算所需部分，同一步不重复求值或推进时钟 |
| 来源与影响 | 扩展[来源索引](../../../crates/zipzi-core/src/function/program/sources.rs)和[动画追踪](../../../crates/zipzi-animation/src/function_trace.rs)。查询到属性分量，记录路径、源键或样本 ID、合成前后值、权重和未生效原因。锁、复制、删除、跨文档粘贴和引用计数都要识别新增目标 |
| 持久化与导出 | 纯行投影和复用现有应用不改格式。新增目标或几何载荷直接更新[唯一的 v53 布局](#命名与工程版本)，同步处理原生编码、解码、校验、函数图拆分与重组。保存重开后比对键身份、共享关系和求值。Spine、Cubism 导出逐目标预检，不能无损表达时指出具体属性与原因，禁止静默丢轨 |

## 编辑规则

### 添加、打键和删除

两页的「＋ 添加」都在工具栏下展开同一个可搜索区域。默认列出选中对象及可用属性，支持按名称、属性和 Runtime ID 搜索。属性、参数、引用动作、复用函数的相对位置一致。Parameter 额外提供「普通形态」和当前轴的采样预设。第一次打开空白参数就能创建第一行，无需先去 Parameter Panel 绑定。

| 意图 | 操作和反馈 |
| --- | --- |
| 从零添加独立属性 | 点选没有歧义的候选，在当前坐标创建来源、应用和首键，自动选中新行。位置和旋转用中性偏移，缩放用 1。已有来源则定位。替换、共享、选择混合方式或改变现有结果时先在原处预览 |
| 补键 | 空菱形只写该行。K 和工具栏「打键」只补选中且可见的属性行，已有键跳过。重复 K 不加历史。数值输入显式修改该行的值 |
| 删除普通独立键 | 实心菱形与 Motion 的普通键一致，可移除当前位置的独立键。末键会让函数来源失效时，提供「断开此应用」并列出影响，不能自动删除共享定义 |
| 编辑整组形态 | 空菱形或 K 按完整坐标补格。实心菱形只定位已有形态。在视口或 Properties 改其内容。删除采样只能由明确选中的轴样本发起 |
| 编辑离散值 | 当前区间正在显示一个附件或帧，不等于游标处已有键。只在精确键位置显示实心菱形，值用选项或帧选择器编辑 |
| 改映射或共享源 | 默认编辑本次映射。显式进入源才改共享内容，显示使用者和返回入口。可独立复制时提供「仅此处独立」。非唯一地址不开放就地写入 |

**不能由当前画面反推所有来源。** 参数联动的加法新贡献从 0 起，乘法从 1 起。覆盖会改变其他坐标的结果，先预览范围。已有曲线补键采用原曲线的采样值。普通形态补格使用未修改的原表重采样。运动中的淡化、父级变换、权重、物理和约束结果均不自动写回源。

[动作映射](../../../crates/zipzi-editor-core/src/timeline/remap.rs)只对覆盖参数域的单段、非循环、无 Frame Step、斜率非零且端点在动作范围内的线性映射生成可反解的骨骼曲线投影。正向和反向都需要保留阶跃方向与手柄。[已有的源键写入计划](../../../crates/zipzi-editor-core/src/authoring/functions.rs#L130)改的是源 Motion。UI 需把「修改映射」和「修改源轨」分成两个明确的操作。非线性或往返映射仍可编辑映射本身、查看当前落点并进入源。

### 多选、焦点与事务

1. Shift 多选属性行。组标题负责展开和定位，若需选中所有子项，提供显式的「选择可见属性」。被筛选或折叠隐藏的行不写入，提示隐藏数量。未绑定对象只出现在添加候选，不随 K 新建来源。
2. 先取得文档版本、标签、调用路径、精确坐标和固定维度、行选区版本、对象选区版本及锁。将每行解析到实际写入地址。两个视图命中同一个源键或格点时只写一次，请求冲突则整批拒绝。选中只读行、过期来源、超限网格或有歧义的共享目标时列出原因，不提交其他行。
3. 同一文档的一次 K 可以包含独立曲线和整组形态。先生成所有修改和容量预估，再用同一份 Draft 完成建键、接线、补格与校验。不可逐行调用各自提交历史的命令。一次 Undo 完整恢复，取消、无变化和过期回调均无历史。
4. 只有获得焦点的工作台响应 K。输入框、连接视图、拖动过程、播放中、联动预览、Result 或只读父级禁止借 K 改写源。Properties 若在改已有格点内容，必须显示所属行和坐标。参数面板不转发 K 给后台标签。
5. 固定菱形列和可用的 Solo/Mute 列，树层级只缩进名称。Motion 的[隔离预览](../../../crates/zipzi-animation/src/clip_selection.rs)当前支持参数轨、骨骼标量、Attachment、Sequence 和受支持的调用。Parameter 要隔离某条贡献，须先能保留它的依赖、还原其他贡献的基准值，并处理共享调用。缺少这些能力时不显示可用的 S/M 按钮。

### 多维表删除的实际范围

在 Face 的原始 3 × 3 网格上，X、Y 采样均为 −30、0、30。把 X 放在 0，Y 放在 15。X 轴虽然已有 0，完整的 (0, 15) 仍是插值。

| 操作 | 格点数 | 结果 |
| --- | --- | --- |
| 在普通形态行按 K | 9 → 12 | 只缺 Y = 15，新增三个形态 |
| 接着移除 X = 0 | 12 → 8 | 删除四个形态，包括原有的三点。不能用它还原上次 K |
| 在 12 格的状态下改为移除 Y = 15 | 12 → 9 | 移除刚增加的三个形态。如要精确还原整次操作，使用 Undo |
| 从原始状态在 (15, 15) 按 K | 9 → 16 | 两个维度各补一点，合计新增七格 |
| 从原始状态在独立 Opacity 行按 K | 9 → 9 | 只改本行曲线，不扩展任何普通形态轴 |

删除前在工具栏下显示「移除 Angle X = 0 · 左眼、右眼 · 共删除 8 个形态　[取消] [确认移除]」，可展开查看各行前后尺寸和共享使用者。Esc 取消。最后一个样本改走移除轴流程，明确保留哪个切片或按何值重采样。删除整个绑定另列命令。确认前重新检查原计划，选区变化后不在新对象上执行旧确认。

## 面板分工

**Parameter Panel 保留试摆、查看和定位，模型打键集中在 Function Editor。** 在 Setup 里选中左眼和眼睑，先调 Angle X、Angle Y，再双击参数名或点「打开参数页」。复用已有标签，保留姿态、场景选区和面板筛选，展开相应对象并聚焦工作台。只选对象且有多种属性时等作者明确选行。拖其他参数不会抢走标签。

| 上下文 | Parameter Panel | Function Editor |
| --- | --- | --- |
| Setup | 管理参数定义、分组、配对，滑条、数值框和二维盘只试摆，标记可定位 | 打开相应参数页后再进行模型打键 |
| Parameter 编辑 | 被隔离的轴显示隔离状态，其他参数仍能试摆 | 显示源坐标和固定维度。曲线、格点、画布和写入使用相同位置 |
| 联动预览 | 输入与生效值分开显示 | 可转入「编辑此处」，在切换前禁止写入。离开隔离时恢复原始输入 |
| Motion 编辑 | 保留动画打键和快速调值，显示目标动作和帧。点模型标记只借用其数值 | 只写当前动作或明确选择的调用来源，不改模型采样 |
| 播放、Result、只读父级 | 查看结果和定位来源 | 进入可写来源后才允许提交 |
| 其他标签 | 按实际上下文显示输入或结果 | Definition、Expression、约束和各专用工具保留自己的编辑范围 |

### 图例与坐标

- **滑条看这根轴。** 分开显示普通形态采样、独立属性键和 BlendShape 基准点。悬浮给出类别、所属对象、命中属性数和覆盖范围。只选择对象时按对象汇总，选择具体行后显示该行的键。间接关系只用于筛选和查源。活动绑定不能覆盖其他对象的统计。
- **二维盘看同一来源。** 两轴必须来自同一绑定或同一张多维表。A 只有 X、B 只有 Y，或同一 Mesh 的透明度只读 X、形变只读 Y，都不能生成已存储的交点。仍可联动试摆。
- **属性行看写入地址。** 独立键只查本行的源坐标，格点查完整组合。循环上端 1 求值回绕至 0 时按作者选择的样本 ID 定位，显示「编辑 1 · 求值 0」。滑条的截断文本不能参与判断。
- **联动不能烘焙。** [Joy 样例](../../../fixtures/function/controls/joy-v53.zipzi)中，输入 1.0、生效 0.6 时同时显示二者。选择「编辑此处」带入 0.6，后续可独立移动。若编辑的是上游曲线，则仍以那条曲线的输入为横坐标。返回 Setup 不改原始输入。
- **选择要跟随工作区。** 修正[现有汇总](../../../crates/zipzi-editor-core/src/document/projection.rs)、[二维标记](../../../crates/zipzi-editor/src/panels/parameters/track.rs)和[间接对象定位](../../../crates/zipzi-editor/src/panels/parameters/interactions.rs)。Motion 中通过当前工作区选区定位祖先，避免调用只能在建模上下文执行的命令。

### 旧工具栏何时退出

[参数面板](../../../crates/zipzi-editor/src/panels/parameters.rs)已移除五个模型打键按钮。未绑定对象和批量预设由参数页承接。[编辑器命令](../../../crates/zipzi-editor-core/src/authoring/ordinary_binding.rs)与 [SDK 的普通形态操作](../../../crates/zipzi-sdk/src/authoring/commands/parameter_keyforms.rs)支持 Normal 参数下的 Mesh、Warp、Rotation Deformer、Bone 和 Part。以下是阶段 2 的对应入口。

| 现有能力 | 参数页入口及迁移条件 |
| --- | --- |
| 添加当前 | 已有绑定在普通形态行按 K。未绑定对象用「＋ 添加 → 普通形态」，明确选择「新建绑定」或「为已有表增加当前轴」，预览格数和首次采样后一次提交 |
| 添加两点 | 「采样 → 补两端」，按参数范围只补当前轴的缺失端点。首次绑定时可直接选此预设 |
| 添加三点 | 「采样 → 补两端和中点」，中点为范围中点。保留已有点及内容，不额外插入游标值 |
| 删除当前 | 选中普通形态行，点轴工具栏的「移除采样」，展示完整切片影响 |
| 删除全部 | 「采样 → 从所选绑定移除当前轴」，给出降维策略和后果。旧行为按当前值在有效范围内重采样，保留该选项 |

混选已绑定和未绑定对象时，添加区可显式勾选两组并一次提交，K 只操作所选已有行。原 Keyforms 面板保留查看组合和定位功能，绑定管理中的同类增删定位到参数页。同步移除标题栏五个按钮、快捷事件及旧提示，重新计算最小宽度，更新中英日文案、工作流和相关测试。SDK 的显式编辑能力继续保留。

## 命名与工程版本

### 移除代码里的计划代号

`Function vX` 是计划的迭代代号。阶段 0 已将代码、测试和样例改为按用途命名。后续只在计划与归档中保留迭代标题，工程版本独立记录。

| 范围 | 实施结果 |
| --- | --- |
| Runtime 和 Python | [Runtime 握手](../../../crates/zipzi-runtime/src/protocol/mod.rs)、[Python 创作接口](../../../crates/zipzi-python/client/python/zipzi/animation/_edit.py)与[能力清单](../../../crates/zipzi-python/CAPABILITIES.md)统一使用 `function_inspection`、`function_values`、`function_properties`、`function_bone_channels`、`function_expressions`、`function_solver`。缺失能力时客户端在提交前报错 |
| 测试 | [Editor Core](../../../crates/zipzi-editor-core/tests/integration.rs)、[SDK](../../../crates/zipzi-sdk/tests/project_io.rs)和 Project 按 `function_bindings`、`function_timeline`、`function_playback`、`function_properties` 等场景组织。[Python 用例](../../../crates/zipzi-python/tests/animation_cases.py)分别验证 Local 和 Connected |
| 编辑器验收 | [截图入口](../../../crates/zipzi-editor/acceptance/screenshots.rs)只接受各场景的独立名称 `function-workbench`、`function-playback`、`function-playback-modeling` |
| 样例 | [fixtures/function](../../../fixtures/function) 下的 `legacy`、`calls`、`controls`、`playback`、`scalar`、`properties` 分别保存历史导入、调用、联动、播放、标量表与属性驱动样例。同名的 Joy 和 Slider 工程仍按场景分别保存。25 份工程、输入与轨迹文件逐字节核对一致 |

### 兼容边界

- **分支内部。** [当前工程版本](../../../crates/zipzi-project/src/codec/mod.rs)固定为 53。整条分支只保留当下的读写布局。结构变化时一起更新定义、写入器、读取器、调用方和当前样例。旧提交保存的中间态 v53 工程无需继续可读，不加子版本、旧字段别名、双读取路径或分支内迁移器，也不为计划迭代递增工程版本。
- **历史文件。** 继续按[已有导入边界](../../../crates/zipzi-project/FORMAT.md#native-project-container)打开支持的 v22–39、v41–48 工程，保留 v25–37 旧骨架附件例外。v40 和 v49–52 不在支持范围内。历史 v48 输入样例保持原始字节，另存为当前 v53 后重开。当前样例文件名中的 `-v53.zipzi` 表示真实工程版本，可以保留。
- **其他版本。** ZIP 容器版本、`zipzi-runtime-v4` 协议、其他独立能力的版本和外部格式版本各有自己的含义。本次仅清理从 Function 计划带入的编号，不能全仓删除所有版本后缀。

### 清理验收

1. 对代码内容和文件路径分别检索，覆盖 `Function vX`、`FunctionVX`、`function_vX`、`function-vX.Y` 和 `function_*_vX`。检查命中项的含义。实现、测试、样例路径及可执行说明中不应再出现计划编号。指向历史计划本身的链接可保留。
2. 检查 Local、Connected 返回的能力清单和 Python 的实际建图操作。六个新名字各出现一次，旧名字不再发布。缺少必要能力时客户端仍给出准确诊断。运行改名后的测试组及三个截图场景，确认每组实际覆盖原有用例。
3. 只改名称时验证移动前后的样例内容一致。若同批调整 v53 结构，则按新布局更新当前样例并比较预期结果。运行[原生工程往返测试](../../../crates/zipzi-project/tests/function_native.rs)，覆盖受支持的历史输入和当前布局。验收不要求读取本分支早期提交产生的中间态 v53 工程。

## 实施顺序

| 阶段 | 交付内容 | 退出条件 |
| --- | --- | --- |
| 0　清理计划代号（已完成） | 按[命名与工程版本](#命名与工程版本)同步更新代码、能力名、测试和样例引用 | 旧代号退出代码和可执行入口。客户端和 Runtime 使用同一套能力名，当前工程只按 v53 的单一布局读写 |
| 1　统一属性行（已完成） | 共用候选查询、来源地址、行选区、搜索和添加区域。先接已有的参数联动、旋转、五种约束输入、映射和 Mesh 普通形态。优先修正多维删除、坐标与图例 | 在同一个参数页能看见独立曲线和普通形态。K 只补明确选中的行，混选一次撤销。Motion 原有写入、调用和隔离不回退 |
| 2　完成普通形态迁移（已完成） | 将 [普通形态行](../../../crates/zipzi-editor/src/panels/timeline/parameter_axis.rs)扩展到其他普通绑定，完成首次绑定、批量预设、降维和影响预览 | 通过[旧工具栏的五项等价检查](#旧工具栏何时退出)后切换入口 |
| 3　验证同对象独立键（已完成） | 用一根骨骼的 Rotation 和 X 打通首键、移动、删除、断开、追踪、保存和重开。再覆盖 Y、缩放和剪切 | 七个通道各自持有键。分别检查有无 BoneGrid、基础缩放为零、共享源、叠加 Motion 和约束后的结果 |
| 4　补外观和几何目标（已完成） | 以 Mesh Opacity 为首个两页都缺少的标量目标，先验收独立打键，再增加颜色及几何专用参数表 | 同一 Mesh 的 Opacity、Deform 和普通形态可以拥有三套不同的采样。断开任一独立属性后其他来源不变 |
| 5　逐类补齐（已完成） | 依次扩展约束和 Slot 颜色、直接离散键、排序及特殊形态。Model 效果组和虚拟 Pose 先确定读取位置再开放 | 每类通过目标校验、源追踪、跨入口结果一致、导出预检和重开测试。事件和 Physics Reset 保持时间语义 |

第 1 阶段包含已有曲线插键的区间拆分和回归测试。第 2、3 阶段都建立在第 1 阶段的属性行上，可分别交付。参数面板的切换只依赖前两阶段。骨骼分量用来验证已有通道的独立写入，Mesh 独立透明度则验证新增目标能否贯穿存储和求值过程。

## 验收与验证

### 新增验收场景

| 场景 | 必须观察到的结果 |
| --- | --- |
| 命名与版本 | 通过[清理验收](#清理验收)。不保留计划代号对应的兼容路径，历史文件导入范围不变 |
| 同骨骼不同属性 | 在 Angle X 上给 Head.Rotation 建 −30、0、30 三键，给 Head.X 建 −30、10 两键。移动 X 的 10 到 20，删除后撤销，保存重开。Rotation 的键、手柄和采样保持原样 |
| 独立属性与整组形态 | 在 Face 的 (15, 15) 只写 Opacity，形态仍 9 格。另给 Deform 打键，Opacity 无新键。只在普通形态行 K 才扩到 16 格。两页对同一 Mesh 的写入分别可追踪 |
| 第一次添加 | 空白参数、已有其他轴的对象和已绑定行混选，预览新建、加轴和格数。取消无历史。确认后一次撤销。分别覆盖 Mesh、Warp、Rotation、Bone、Part |
| 曲线与多维表 | 在直线、阶跃、反向阶跃及 Bezier 中间补键，比较插入点和两侧采样。固定另一个轴后编辑标量表，旧样本 ID 仍可定位。越界或超过容量时整批不写入 |
| 删除与共享 | X = 0、Y = 15 补形态得到 12 格。移除 X = 0 预览 12 → 8，取消不改文档。确认前换选区旧回调失效。共享曲线仅断开一条使用路径，另一条仍可求值 |
| 选择和图例 | 选择 Head.X 不会连选 Rotation。切换主对象不改覆盖数，二维盘不拼接独立来源。循环端点和显示值相同的相邻点可分别定位，BlendShape 基准标记保留 |
| 来源与阶段 | 反向映射与正向映射可定位正确源键，非唯一映射只改映射。联动、约束、动作覆盖、物理子步、共享调用在编辑预览和正式播放下的来源与结果一致 |
| 离散和专用目标 | 拖参数可切换附件与序列而不触发事件或重置。排序记录中的其他成员不丢失。Offscreen 共用槽和中性映射、Glue 顶点权重、共享增量表都不被普通 K 修改 |
| 交互与性能 | 明暗主题和窄面板下列宽稳定。真实 UI 连续拖动时复用预览，候选、画面及相关控件同步，未涉及的投影不重建。释放只提交一次，Esc、切页、失焦和撤销分别验证 |

### 已有测试能证明什么

下表记录设计基线的覆盖范围。新增属性、混选和共享表的验收见[实施记录](#实施记录)。

| 证据 | 已验证范围 |
| --- | --- |
| [参数轴与调用编辑用例](../../../crates/zipzi-editor-core/tests/cases/function_timeline.rs)和[骨骼编辑用例](../../../crates/zipzi-editor-core/tests/cases/timeline/bone_authoring.rs) | 完整坐标写入、映射反解、未绑定对象的选择范围、循环上端、骨骼基础姿势与时间轨、约束及重置 |
| [Motion 轨道用例](../../../crates/zipzi-editor-core/tests/cases/timeline/retiming.rs)和[Mesh 变形用例](../../../crates/zipzi-editor-core/tests/cases/timeline/mesh_deform.rs) | 部分轨道重定时、序列帧创作与顶点写入 |
| [SDK 的独立曲线和约束用例](../../../crates/zipzi-sdk/tests/function_timeline.rs)及[属性和标量表用例](../../../crates/zipzi-sdk/tests/function_properties.rs) | 两根骨骼的独立曲线、参数应用增删、权重、反馈环、约束覆盖、表格寻址和撤销 |
| [Function Editor UI 用例](../../../crates/zipzi-editor/headless_tests/ui_performance/function.rs) | Motion 搜索添加、参数页菱形与 K、联动、调用映射、锁、预览和取消。原生布局与 GPU 画面另按 [UI 性能参考](../../references/ui-performance.md)验收 |

实施时可从仓库根目录按改动选用以下聚焦命令。新增的属性行用例应从真实 UI 控件进入。若改动工程结构，另执行 [工程编解码与版本覆盖](../../../crates/zipzi-project/README.md)中的相关测试。

```sh
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration -- both_slices_share_one_cell_and_one_publication control_axis_writes_only_invertible_source_keys parameter_row_shortcut_and_sampling_respect_mixed_selection_scope offscreen_mapping_keeps_shared
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --lib property::glue::
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration timeline::bone_authoring::
cargo test --locked -p zipzi-sdk --test authoring -- negative_angle_axis_has_independent_curves_and_no_clock constraint_input_ parameter_property_add_replace_and_remove_are_independent scalar_grid_insertion_preserves_addresses
./tools/test-editor.sh ui ui_performance::function::
./tools/test-editor.sh ui parameter
```

## 待办：在参数面板显示经 Function 驱动的属性

2026-12-18 建模实验记录，基线 `fa31004be`，待设计和实现。

**复现。** 打开本地实验工程 `models/local/demon_slayer_2k/demon_slayer_2k.zipzi`，选中 Wind Lag。滑杆缺少关联键标记，参数时间轴也没有列出受影响的骨骼旋转。固定 Wind Main 为 0.7、Wind Strength 为 0.9、VFX Surge 为 0.63、VFX Intensity 为 0.85，将 Wind Lag 从 −0.5 调到 0.8，实测 74 根骨骼的局部姿势和 54 个网格的顶点发生变化。

例如，Wind Lag 接到 `wind_left_flame` 调用的 `Lib_WindSway.lag`。函数在 −1、0、1 处取 −5°、0°、5.2°，乘以 1.12 和该调用的 flex 后，经 `hair_2` 写入 `c01_yoriichi_top_HairBack_2.Rotation`。Wind Strength 经 `weight` 调节应用权重。同一调用的 `hair_1` 只读取 wind 和 flex，不能因为它与 `hair_2` 同属一次调用，就把它也算到 lag 上。

**现状。** [参数属性行](../../../crates/zipzi-editor-core/src/timeline/parameter_properties.rs)收集直接连接当前参数的 Curve。[滑杆标记](../../../crates/zipzi-editor-core/src/document/projection.rs)复用这些属性行，部分其他来源只处理单层调用。用户难以区分没有本地键、经函数驱动和未使用三种情况。

**验收建议**

- 滑杆提示存在间接连接。参数时间轴按对象和属性列出目标，区分数值与权重，支持沿调用路径定位源函数和端口。面板与检查器共用同一份依赖查询。
- 按实际输出端口追踪嵌套调用和权重，按目标属性去重并保留各条路径。区分静态依赖与当前帧的实际贡献。零权重或被覆盖时仍能查到来源。只有写入、没有下游使用的参数不计入驱动目标。
- 可准确映回参数坐标的源键使用独立标记。共享源编辑前提示影响范围。多输入计算可固定其他输入预览响应曲线，计算结果不提供直接打键或删除源键操作。直接属性原有打键行为保持不变。
- 本地模型的骨骼旋转属性数应为 Wind Main 77、Wind Lag 74、VFX Surge 23（数值），Wind Strength 128、VFX Intensity 3（权重）。自动化测试用小型合成工程覆盖多输出、权重和空参数，避免依赖本地素材。
