# Parameter 名称、关键点与相关参数过滤

名称颜色、关键点高亮和相关参数过滤共用一份选区关联结果。各类键沿用统一的菱形，当前值保留[原有圆形滑块](editor-parameter-keyforms.md#图例与坐标)。[属性与来源](function-property-system.md)和[现有编辑规则](editor-parameter-keyforms.md#编辑规则)保持不变。

## 滑条与二维盘

- **空选区。** 名称使用默认文字色，关键点显示灰色。即使「仅显示相关参数」已开启，所有参数仍可见。
- **命中选区。** 直接控制选区的参数名称变蓝。选中对象或属性行在某个位置有键时，该位置的菱形变蓝。部分命中与全部命中使用同一高亮色，其余位置为灰色。
- **每个位置一个菱形。** 形态、骨骼、变形器、约束、BlendShape 和独立属性共享同一套标记。多条来源同位时只绘制一次，直接键优先。浅色主题下，直接键用深灰色实心菱形，Function 源键用浅灰色实心菱形。深色主题下两档灰度对调。源键只作提示，鼠标操作交给滑条。
- **当前值。** 沿用直径 10、描边 1、命中区 16 的圆形滑块。键间为实心圆，落在键上为圆环。有键时浅色主题用黑色，深色主题用白色。无键时使用前景色，循环参数用洋红色。当前值的颜色独立于选区。

例如，同一个 Mesh 的形态在 −30、0、30 有键，透明度在 0、15 有键。滑条有四个位置，0 只显示一个菱形。选中透明度行时只有 0 和 15 高亮。选中整个 Mesh 时四个位置都高亮，清空选区后四个位置都变灰。

## 名称、关键点和过滤器用同一条规则

对每个参数先找出它和当前选区之间的所有连接。**直接**指参数控制选区自己的属性或该属性的权重。**间接**指它通过其他对象、其他参数或中间计算影响选区。一个参数可以同时有两种连接。

| 参数与选区的关系 | 参数名称 | 滑条或二维盘上的关键点 | 开启「仅显示相关参数」 |
| --- | --- | --- | --- |
| 未选择对象或行 | 默认色 | 所有键为灰色 | 暂时显示全部 |
| 只有直接连接 | 蓝色 | 选区直接有键的位置亮，其余淡化 | 保留 |
| 只有间接连接 | 默认色，带链接图标 | 全部淡化 | 保留 |
| 两者都有 | 蓝色，带链接图标 | 只突出直接有键的位置 | 保留 |
| 无关 | 默认色 | 全部淡化 | 隐藏 |

名称看整条参数，每个亮点只看该位置的键归谁。移动滑块、停在两键之间、权重变成 0 或属性被锁定，都不会使名称变色或参数进出列表。直接接入一个输入却没有本地键时，名称仍为蓝色，提示「直接控制 · 所选属性在此轴没有键」，不补点。蓝色沿用主题强调色。当前编辑的参数用行背景表示，`→ 生效值` 的颜色独立于名称。

**以约束为例。** 同一个参数 P 上，「手臂 IK · Mix」在 −1 和 1 有键，「前臂 · 旋转」在 0 有键。IK 解算会带动前臂和蒙皮网格。

| 选中 | P 的名称 | 亮点 | 过滤后 |
| --- | --- | --- | --- |
| 手臂 IK | 蓝色 | −1、1 | 保留 |
| 前臂 | 蓝色，带链接图标 | 0 | 保留 |
| 只受前臂蒙皮影响的网格 | 默认色，带链接图标 | 无 | 保留 |
| 手臂 IK 和前臂 | 蓝色，带链接图标 | −1、0、1 | 保留 |
| 仅供 IK 读取的目标骨骼，且 P 没有其他路径影响它 | 默认色 | 无 | 隐藏 |

删除前臂的旋转来源后，选前臂仍能通过链接找到 IK，此时 P 恢复默认色，−1、1 都淡化。选 IK 则仍是蓝色，−1、1 都亮。选父级变形器和仅被它带动的 Mesh 也遵循这个区别。

### 选区与明细

- 默认取当前工作区的对象选区。明确选中参数编辑行时，按当前标签中选中且可见的具体来源行查询，包括该行使用的联合轴。选“眼睛 · 透明度”后，同一只眼睛的形态键不能代替透明度键。自动跟随选中的行不缩小对象范围。切换到 Motion 时取动画工作区选区，动作时间键不参与模型键的匹配。
- 明确选行全部被搜索或折叠隐藏时，提示隐藏数量，停止按隐藏行高亮和写入。面板恢复对象选区的关联显示，K 仍只操作显式选中且可见的行。过滤器只消费结果，不回写选区。关联筛选保留命中的分组路径，配对轴只有一条命中时单独展示该轴。
- 多选时任一选中对象或行有键即可高亮。实际打键仍按完整编辑坐标和当前可写的行处理，保留共享表审核、切片移除、末键断开确认和多行一次撤销。

### 不同视图的坐标

| 位置 | 标记依据 |
| --- | --- |
| 一维滑条 | 直接来源的轴样本和可沿原坐标追溯的 Function 源键。相同坐标合并，保留形态与独立属性的标记信息 |
| 二维盘 | 至少有一份联合采样同时包含 X、Y。多张表共用交点仍只画一次 |
| 展开的参数行 | 在当前固定维度下判断存储或插值。实存键用菱形，插值切片与 Offscreen 空槽使用参考刻度 |
| Motion | 时间轨道按动作时间显示键。参数滑条上的模型点只提供参考值 |

例如，X 有 0，Y 只有 −30、0、30。固定 Y = 15 时，X 滑条仍标 0，二维盘 (0, 15) 没有联合点。依赖 X、Y 的行在 0 显示参考刻度，只依赖 X 的透明度若在 0 有键则显示实心菱形。

## 改造前的遗漏

改造前，名称和过滤器只查[普通绑定和 BlendShape 主表](../../../crates/zipzi-sdk/src/dependencies.rs#L180)，间接路径只覆盖部分[父级、蒙皮和 Glue 关系](../../../crates/zipzi-sdk/src/dependencies.rs#L499)。滑条另查了一批来源，又把目标简化成字符串 ID，无法区分同一对象上的具体行。现在三处都读 [Editor Core 的选区投影](../../../crates/zipzi-editor-core/src/document/projection/parameters.rs)。

用 [Slider](../../../fixtures/function/scalar/slider-v53.zipzi)、[Face](../../../fixtures/function/calls/face-v53.zipzi) 与 [Cat](../../../fixtures/function/calls/cat-v53.zipzi) 在 Editor Core 中逐项添加来源，对照选中目标后的键和面板使用的关联查询。约束、骨骼单通道、Part 顺序、模型透明度、参数联动、Mesh 外观、独立 Mesh 离散排序都能出现「键已命中，直接与间接关联均为空」。同一对象在该轴上已有普通绑定时会掩盖问题。另有独立绝对列在参数行有键，滑条与二维盘漏点的情况。

以下缺口可用只有一种来源的工程复现。

| 原有缺口 | 同样受影响的来源 |
| --- | --- |
| 滑条已收集，名称和过滤没有按该来源判断 | 独立变形器通道、Slot 颜色、Glue 强度、Part 透明度、Mesh 独立形变与联合外观、附件、序列帧、Slot 排序、BlendShape 权重 |
| 能显示轴位置，缺少完整的目标和联合点信息 | 随 Part 采样的 Offscreen 外观。滑条收集了一维值，二维配对没有保留它自己的来源 |
| 仅查普通绑定或直连来源，无法解释完整路径 | 函数实参、应用权重、嵌套调用、参数传递、约束对骨骼及下游对象的影响 |

### 属性覆盖表

下表核对 [15 类 PropertyKey](../../../crates/zipzi-contract/src/function/property.rs#L20) 和 [4 类 StepTarget](../../../crates/zipzi-contract/src/function.rs#L780)。每一项按实际存在的来源建立关联。[属性目录](../../../crates/zipzi-core/src/state/properties.rs)负责解释目标与通道，仅出现在「可添加」列表里不产生关联。表中按目标列出普通布局、独立来源与共享采样的覆盖范围。

| 直接目标 | 属性 | 需要一起核对的来源与边界 |
| --- | --- | --- |
| Mesh | `MeshGeometry`、`MeshAppearance`、`MeshOrder` | 普通表的位置、透明度、正片叠底 RGB、滤色 RGB、可选绘制顺序，以及每一列拆出的独立绝对表。另计独立 Deform 偏移、外观差值曲线和联合表。普通表的有效域归所属 Mesh，不给每一列重复造键 |
| Warp、Rotation 变形器 | `WarpPoints`、`Rotation`、`DeformerAppearance` | Warp 控制点随形态取样。Rotation 的原点 X/Y、角度、缩放、反射 X/Y，两类变形器的七个外观分量，均核对整组及已有的独立来源。仅在 Motion 存在的偏移不产生参数键 |
| Bone | `Bone` | 整组姿态和独立 X/Y、旋转、缩放 X/Y、剪切 X/Y。选择单行时区分不同贡献和来源 |
| 骨架约束 | `Constraint` | 直接归属约束本身（`RigConstraint`）。可用通道见下表，受控骨骼另算间接路径 |
| Slot | `SlotColor` | 明色 RGBA，有暗色时再含暗色 RGB。分量独立匹配 |
| Slot 或 Mesh | `Selection` | `Attachment`、`SlotOrder` 归 Slot，`Sequence` 归序列源 Mesh，`MeshOrder` 步进键归无 Slot 的独立 Mesh。与普通绝对排序列分别寻址。显式隐藏也有键，区间保持不造键 |
| Part | `PartOrder`、`PartOpacity` | 顺序含整组与独立来源。透明度按 `resolved` 解析到真实参数，选择 Part 或对应参数都能定位同一来源。虚拟 Pose 透明度不凭空生成可写键 |
| Glue | `GlueIntensity` | 普通表和独立强度都直接归 Glue，受影响的两端 Mesh 通过间接路径查找 |
| 目标参数 Q | `Parameter` | P 对 Q 的加、乘、覆盖都算直接。Q 继续驱动的对象对 P 算间接。仅聚焦参数滑条不视为选择驱动目标 |
| 模型 | `ModelOpacity` | 归文档对象，可从模型透明度行命中。避免把全局透明度关联到每个 Mesh |

### 约束通道

按 [setup_channels](../../../crates/zipzi-contract/src/skeleton/constraints.rs#L373) 和 [constraint_input_unit](../../../crates/zipzi-core/src/function.rs#L49) 解析实际约束，覆盖 20 种通道。下表用于检查覆盖范围，面板无需维护第二份支持列表。

| 类型 | 直接控制的通道或输入 |
| --- | --- |
| IK | `Mix`、`Stretch`。单骨链有 `Compress`，双骨链有 `BendPositive`、`Softness` |
| Transform | 按实际映射的输出分量取 `MixRotate`、`MixX`、`MixY`、`MixScaleX`、`MixScaleY`、`MixShearY` |
| Path | `Position`、`Spacing`、`MixRotate`、`MixX`、`MixY` |
| Physics | `Mix`、`Inertia`、`Strength`、`Damping`、`Mass`、`Wind`、`Gravity` |
| Slider | `Mix`，手动时钟另有 `Time`。骨骼驱动时钟不提供手动时间键 |
| Function | 没有上述固定通道。核对[实际参数输入](../../../crates/zipzi-contract/src/skeleton/constraints.rs#L243)和使用它的输出，直连输入可命中约束，不虚构 Mix 或采样点 |

### 属性目录以外的来源

- **共享采样。** [BlendShape 主表和权重约束](../../../crates/zipzi-editor-core/src/timeline/shared.rs#L85)分别使用自己的参数与样本，关联实际使用它的 Mesh、Warp、Rotation、Part、Glue 或 Offscreen。选择表行按表身份匹配，选择对象按使用者匹配。相同采样只画一次。无使用者的表仍可在管理处查看，不给对象建立关联。BlendShape 权重约束与骨架约束分开寻址。
- **Offscreen。** 沿所属 Part 的联合布局和槽位映射追踪透明度、正片叠底与滤色，名称和键归 Offscreen 自身。共用同一槽的多个坐标仍可逐一定位。中性空槽没有 Offscreen 外观键，保留 Part 自己的键。二维盘同样检查实际映射。
- **函数、参数联动和应用权重。** 从实际写入的属性分别追踪数值与权重，含[函数实参及应用权重](../../../crates/zipzi-contract/src/function/edit.rs#L57)、标量表和嵌套调用。只转接端口且保留原轴的调用仍按直接来源处理。经其他参数、运算或动作时间映射才到达的目标列为间接。可定位的上游样本留在所属来源，不在下游复制键。按[Wind Lag 案例](editor-parameter-keyforms.md#待办在参数面板显示经-function-驱动的属性)追到实际消费输入的 `hair_2`，排除同调用里未使用它的 `hair_1`。
- **下游影响。** 按求值方向跟踪父骨骼、变形父级、有效蒙皮、Glue、约束实际写入的骨骼，以及 Slot 选择、序列源和 Part 合成实际影响的成员。Slider 按被采样动作的实际受控通道追踪。IK 目标、Transform 源骨骼、Path 输入 Slot 等只读端不会因被读取而成为受控对象。
- **边界。** 物理组、Pose、表情、动作和效果组只沿实际读取当前参数并写到目标的路径查找影响。仅向参数写值的外部驱动、同组成员、资源引用、未连接端口和常量都不能据此算出一个受控目标。动作时间键、事件和物理重置不在参数轴生成标记。

## 验收

### 关联一致性

1. **逐项单独建源。** 对照两张表，每次只接一条有效来源，避免普通绑定掩盖遗漏。有选区时，每个亮点对应的参数必须蓝名，蓝名或带链接的参数必须通过过滤。直接接入且无采样时蓝名、无亮点、保留。断开最后一条路径后三处一起更新。用不可用通道和空表做反例。
2. **同轴混用。** 跑完上面的 IK 案例，再为同一对象添加不同坐标的两条属性。切换对象、属性行、多选、取消选择、隐藏行、切换工作区和开关筛选。只改选区就应同步更新三处。验证只移动滑块时关联不变。
3. **共享与间接。** 同一权重表供两个对象使用，逐个解除。检查 Part 透明度别名、Offscreen 空槽、同一函数两次调用、零权重、只读、被覆盖和只接入部分输出。间接项的链接应能解释保留原因，定位到真正的驱动来源。撤销、重做、重开后再核对。

### 标记与交互

1. **清空选区。** 分别从直接控制和间接影响状态取消选择，核对默认色名称、灰色关键点、链接消失及过滤器保留。再次选择后只突出对应关键点。
2. **同值合并。** A 的形态和 B 的透明度都在 0 有键。选 A、选 B、同时选中时都只显示一个高亮菱形。移除 A 的键后仍能看到 B 的菱形。明确选中没有 0 的另一行时不得高亮。
3. **拆分前后不跳动。** 打开 [Face](../../../fixtures/function/calls/face-v53.zipzi)，Nose 原有 3 × 3 格。将 Opacity 拆为独立采样，滑条仍是三个点，二维盘仍是九个点。在 (15, 15) 只给 Opacity 补键后，X、Y 各出现一个 15，盘上合计 16 个位置。原来的九个位置仍然存在。撤销、重做、保存重开都一致。
4. **找得到也点得准。** 同值只需一个命中区。不同原值即使显示文字相同也可分别定位。保留右键吸附、循环上端、拖动、释放、取消和 Motion 的原有语义。核对窄面板、浅深主题、缩放和无彩色情况。圆圈在键间、亮键、淡色键、滑条两端及二维盘四角均应完整可见。

## 实施结果

Editor Core 按已提交的文档内容缓存[来源索引](../../../crates/zipzi-editor-core/src/document/projection/parameters.rs)。面板通过 `workspace_parameter_visuals` 一次取得当前选区下整张参数列表的关联结果。此次改动保留工程格式、SDK 对外接口、求值和写入规则。

1. **建立来源索引。** [普通布局与共享采样](../../../crates/zipzi-editor-core/src/document/projection/parameters.rs)保留带类型的目标、共享使用者和来源行。[函数来源](../../../crates/zipzi-editor-core/src/document/projection/parameters/functions.rs)沿实际输出追踪数值和权重，复用[标量行身份](../../../crates/zipzi-editor-core/src/timeline/parameter_properties.rs)与[属性目标](../../../crates/zipzi-editor-core/src/timeline/mod.rs)。提取后的普通网格以实际调用接线为准，固定成常量的输入不再点亮旧轴。
2. **按选区匹配。** 对象按类型与 ID 匹配，明确选行时按可见行的身份匹配。[间接影响](../../../crates/zipzi-editor-core/src/document/projection/parameters/influences.rs)沿实际读写方向遍历，按目标去重并防环。明确选行时只沿这些行的输入向上查找。对每个参数得到命中的直接来源集合 D 和间接目标集合 I。
3. **先配对，再合并。** 二维盘只在同一来源实例的同一布局内配对。独立表和不同调用不跨表拼点。按原始坐标合并，正负零统一。每个位置保留全部样本来源 S，稀疏 Offscreen 只计已映射的单元。
4. **统一输出。** 有选区时，[蓝色名称](../../../crates/zipzi-editor/src/panels/parameters/view.rs)取 `D 非空`，链接取 `I 非空`，位置高亮取 `S ∩ D 非空`，[过滤通过](../../../crates/zipzi-editor/src/panels/parameters.rs)取 `D 或 I 非空`。没有选区时显示全部参数，名称恢复默认色，关键点为灰色。摘要分别统计去重的直接和间接目标。[链接](../../../crates/zipzi-editor/src/panels/parameters/interactions.rs)优先定位主选对象最近的驱动来源。只经计算间接影响选区时，建模工作区可打开输入参数轴。

当前滑条提示列出该位置的来源，读屏名称同步提供关联状态。完整的逐端口路径面板、可逐项选择的密集点明细及批量打键统计仍属于设计目标。

### 绘制与刷新

- **统一图例。** [滑条与盘](../../../crates/zipzi-editor/src/panels/parameters/track.rs)与[问号图例](../../../crates/zipzi-editor/src/panels/parameters/legend.rs)使用相同的蓝色和灰色菱形，当前值使用原有圆形滑块。[参数行](../../../crates/zipzi-editor/src/panels/timeline/parameter_axis.rs)和[共享行](../../../crates/zipzi-editor/src/panels/timeline/shared_samples.rs)用实心菱形和参考刻度区分采样状态。
- **同步刷新。** 接线、采样、拆分归组、别名、共享使用者、层级或约束变化及撤销重做时更新对应索引。选区、活动标签、可见选行或工作区变化时只重算匹配。连续拖动只刷新当前值与预览。避免[面板同步](../../../crates/zipzi-editor/src/panels/parameters/sync.rs)只检查布局版本而漏掉关联变化。
- **保持写入边界。** [写入计划](../../../crates/zipzi-editor-core/src/authoring/grid_cell.rs)仍按选中且搜索可见的编辑行执行，绝不从汇总点反推写入目标。用 [Core 用例](../../../crates/zipzi-editor-core/tests/cases/function_timeline.rs)、[面板测试](../../../crates/zipzi-editor/headless_tests/parameters.rs)和[真实 UI 入口](../../../crates/zipzi-editor/headless_tests/ui_performance/function.rs)核对上述场景及无关视图复用。

### 回归检查

- [IK 和前臂同轴用例](../../../crates/zipzi-editor/headless_tests/ui_performance/constraint_workflow.rs)切换选中 IK、上臂、前臂、多选和只读目标，核对名称状态、链接、各点高亮和过滤后的可见性。
- [原生截图场景](../../../crates/zipzi-editor/acceptance/screenshots/parameter_pad_scene.rs)在深浅主题和各档缩放下检查间接关联、点击链接后的直接关联、清空选区、滑条端点与二维盘角落。macOS 上可运行 `env -u ZIPZI_DEV_SESSION_DIR ZIPZI_SCREENSHOT_SCENE=parameter-pad ZIPZI_SCREENSHOT_SAVE=1 cargo test --locked -p zipzi-editor --features test-support --test headless_screenshot`。
