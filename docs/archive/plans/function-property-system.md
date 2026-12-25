# 拆分 MeshGrid，统一 Parameter 与 Motion 的属性系统

实现记录 · `codex/function` · v53。设计基线为 `38800c802` 加六项回归修复。原设计与验收条件保留在下文，实际接口和验证结果见[实施记录](#实施记录)。

**同一个对象属性只有一个地址。** 作者在 Parameter 里选 Angle X，在 Motion 里选某段动作的本地时间，都能找到 Nose 的 Opacity。存在哪些键、键归谁、何时混合，由这次连接决定。普通形态保留成组编辑能力，存储改为一份采样布局和任意数量的独立输出列。

本方案承接[属性行和独立打键](editor-parameter-keyforms.md)与 [Function Grid](function-grid.md)。它取代前者保留复合 MeshGrid 的决定，沿用后者的格点寻址和轴变更算法。继续使用 Function Graph、现有播放调度、求值阶段和文档事务。

[示例](#用同一个-mesh-验收) · [存储](#布局与独立输出列) · [属性](#两页共用的属性系统) · [求值](#求值与合成) · [实施](#实施顺序) · [验收](#验收与测试)

## 实施记录

| 阶段 | 交付和核对入口 |
| --- | --- |
| 0 | `fa31004be` 冻结 [Face、回放和资源基线](../../../fixtures/function/calls/README.md)。从 `47e7e9c4e` 可取回切换前的工程。 |
| 1 | `f2e9991a8`、`e47b217ac`、`0945aab3d` 贯通 [PropertyKey 和 Contribution](../../../crates/zipzi-contract/src/function/property.rs) 与[宿主属性清单](../../../crates/zipzi-core/src/state/properties.rs)。运行时按 Parameter 或 Motion 分页，来源可沿调用路径追到实际端口。 |
| 2 | `7c90bb02b`、`31e51fac7`、`ae246fb8c`、`dd9b37761` 将普通 Mesh、标量和局部偏移统一为 [SampleTable](../../../crates/zipzi-contract/src/function/table.rs)。`bb09d646d` 按顶点 ID 转移几何。`fe22f7610` 从同一原表补多个轴。磁盘只写[当前 v53](../../../crates/zipzi-project/FORMAT.md)。 |
| 3 | `193974fcd`、`cb5442b3b`、`30e5a0e6d`、`8f52a720d`、`fdc70cf07`、`db2d91a18` 覆盖形态展开、独立打键、共享布局确认、复制、删除、本地结果反算与撤销。参见 [Face 对照](../../../crates/zipzi-project/tests/function_native/samples.rs)和[窗口输入测试](../../../crates/zipzi-editor/headless_tests/ui_performance/function.rs)。 |
| 4 | `3eb626ed0`、`9e9a2fe8b` 统一骨骼、约束、Slot、选择和几何地址。`898899d5c`、`1361c160e`、`5f2b90a49`、`0daef411c`、`1c7677622` 接入模型输出、Part 别名、场景字段和 Warp 时间键。 |
| 5 | `8f46b0545` 的读者查询、[Python 指南](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md)、[格式说明](../../../crates/zipzi-project/FORMAT.md)、[性能测试](../../../crates/zipzi-project/tests/function_costs.rs)和下列实测记录。 |

**写入边界。** 重新归组和断开见 `20c5325cd`、`0e62ba650`。 `IsolateColumn` 保持应用 ID。`RejoinColumn` 只合并采样规则、布局、实参一致且拥有独立路径的列，拒绝有损重采样。`DisconnectColumn` 移除指定的绝对贡献并保留其他读者。共享写入用 `FunctionTableReaders` 获取影响范围，提交 `SetSharedScalar` 或 `EditSharedLayout` 时重新核对。若端口作为参数或权重使用，或连接到其他实例，当前入口返回 `FUNCTION_SOURCE_REQUIRED`，需在所属函数编辑。对象剪贴板支持在两个工程间传递 Mesh、参数和纹理，目标须具备未随选区复制的依赖。编辑器对象剪贴板仍按文档保存，跨文档测试使用 Core 接口。

**共享表回归。** 同一草稿先接线再写值时按最终接线检查读者。两个绑定改写同一列的同一格时，值不一致则整批拒绝。跨绑定连续插点从同一原表插值，多选删除同一样本只执行一次。共享排序列混合显式值与缺省值时，若各 Mesh 的基础排序不同，单个新值无法保持各自的结果，操作返回 `FUNCTION_SOURCE_REQUIRED`。全部角点缺省时仍保留缺省。见 [Core 样例](../../../crates/zipzi-project/tests/function_native/samples.rs)与[时间线测试](../../../crates/zipzi-editor-core/tests/cases/function_timeline.rs)。

**实测。** macOS arm64，Rust 1.100.1。原生函数 64 项、绑定 16 项、历史兼容 27 项、创作格式 12 项、动画预览 42 项、SDK 创作 567 项、EditorCore 集成 906 项、Function 窗口 61 项通过。归档发布并行测试曾遇到一次 `PROJECT_BUSY`，单线程及四线程复跑项目库 97 项均通过。工作区全目标检查、Contract 23 项、Python Local / Connected 行为 270 项、类型检查 1 项和生成一致性 18 项通过。安装后 Connected 的 149 项会话测试与 15 项发现、绑定等测试也通过。

Release 下 48 × 48 Mesh 换轴峰值从 729,068 降至 112,595 字节，单次耗时从 579.25 降至 274.917 µs。Face 单改透明度并发布的峰值为 55,946 字节，耗时 88.458 µs，顶点缓冲和轴布局复用原引用。九列求值中位数 1.125 µs、P95 1.416 µs。标量表稳定播放零分配。耗时为本机单轮观测。

**评审修复后复测。** 原生函数 68 项、属性与导出 6 项、动画预览 43 项、EditorCore 集成 909 项、Function 窗口 61 项通过。窗口用例覆盖从属性列表定位锁定来源且不创建撤销记录。Release 网格测试单线程复跑 5 轮，Face 单改透明度并发布与 48 × 48 Mesh 换轴的耗时中位数分别为 79.083 µs 和 269 µs，峰值仍分别为 55,946 和 112,595 字节。以上耗时仅供本机对照。

**播放基线复核。** 两项差异都早于属性系统切换。`9810ea52c` 改为在 60 Hz 网格上先减帧号再换算秒数，防止离散键迟一帧生效。临时恢复旧的浮点秒数减法可以通过两项旧测试，但会把恰好 0.5 秒的局部时间算成 0.49999997。

- [发梢轨迹](../../../fixtures/function/playback/README.md#回归与录制)首次差异出现在第 3 个样本的 ParamX。回放现在保留激活起点，整帧循环、事件和反向定位使用同一套帧号计算。逐帧核对后更新了编辑前后的两条轨迹，比较精度不变。
- [Spine 弹簧](../../../crates/zipzi-project/tests/spine_workflows.rs)在第 1 步激活，第 31 步命中 0.5 秒的重置键。旧测试用浮点减法选中了第 32 步，读到的 2 是重置后的求解步数。现在严格检查命中前没有重置、命中时仅重置一次且尚未积分、下一步恢复积分。

## 用同一个 Mesh 验收

打开 [Face](../../../fixtures/function/calls/face-v53.zipzi)。选中 [Nose](../../../fixtures/function/calls/README.md)。X 和 Y 各有 −30、0、30 三个样本，普通形态有 9 格。在 (15, 15) 处，普通透明度为 0.75。下面每一行都从原工程独立开始。

| 操作 | 编辑后存储 | 必须观察到的结果 |
| --- | --- | --- |
| 打开工程，展开普通形态 | 一个 X × Y 布局，顶点、七个外观分量和可选排序分别输出 | 没有编辑历史。整组只有一排采样标记，子项标明「随形态」 |
| 在已有格点只改 Opacity | 只改透明度列中的一个值 | 顶点、颜色、排序及所有采样 ID 保持原样 |
| 在 (15, 15) 给普通形态按 K | X 和 Y 各加一个样本，全组 9 → 16 格 | 预览列出联动的属性，按原表重采样，当前画面不跳变，一次撤销 |
| 选择普通 Opacity，执行「独立采样」，再在 (15, 15) 按 K | 复制布局和这一列，保留绝对值。原组仍为 9 格，新透明度表 9 → 16 格 | 拆分瞬间全域结果一致。以后给原组加轴、删点都不动透明度 |
| 选择「添加偏移 → Opacity」，在 X = 15 将本地结果设为 0.25 | 新建一条单轴差值曲线，首键 −0.50，普通表仍为 9 格 | 提示同一 X 的所有 Y 都受影响。断开差值后恢复 0.75 |
| 在 Motion 的 0.5 秒给同一属性写 −0.10 | 动作拥有自己的键和曲线，角色表仍为 9 格 | 满权重时局部结果为 0.65。切回参数页能追踪动作贡献，不把它写进角色数据 |

另用一个没有任何普通绑定的 Mesh 验收。两页都能从空白添加外观和形变。Parameter 可直接选 X、Y 做联合采样，第二轴从可用输入中选取，无需先给 Mesh 建普通形态。Motion 可以给同一属性打时间键，无需复制参数布局。

## 切换前的耦合

| 位置 | 当前约束 | 本次改动 |
| --- | --- | --- |
| [MeshKeyform](../../../crates/zipzi-contract/src/model/offscreens_scene_bindings.rs) 与 [MeshGrid](../../../crates/zipzi-contract/src/function/grid.rs) | 一个格点同时持有绝对位置、整个 Appearance 和可选顺序，整张表只暴露一个输出 | 轴和样本只存一次，每个输出独立寻址、校验和接线 |
| [Mesh 源记录](../../../crates/zipzi-core/src/state/mesh_functions.rs) 与 [图拆装](../../../crates/zipzi-core/src/state/function_data/wiring.rs) | 普通绑定按一个调用、一个导出、一个应用投影。嵌套访问有路径依赖和 ID 相等假设 | 支持一个调用的多个输出，按真实边解析直接和嵌套来源 |
| [属性编辑地址](../../../crates/zipzi-contract/src/function/edit.rs)、[应用目标](../../../crates/zipzi-contract/src/function.rs)、[时间轴通道](../../../crates/zipzi-editor-core/src/timeline/mod.rs) | 同一属性反复分类。Character 的 Mesh 外观也走 Target::Motion，形变走 Target::Timeline | 用统一的对象属性地址贯穿文档、编辑、求值和追踪 |
| [添加面板](../../../crates/zipzi-editor/src/panels/timeline/add.rs) | 共用面板，候选分别从[参数页](../../../crates/zipzi-editor-core/src/timeline/parameter_properties.rs)、[离散键](../../../crates/zipzi-editor-core/src/timeline/steps.rs)和[动作投影](../../../crates/zipzi-editor-core/src/timeline/projection.rs)组装 | 两页共用属性目录、能力查询和写入解析，保留不同的横轴和输入控件 |
| [模型求值](../../../crates/zipzi-core/src/evaluation/meshes.rs) | 每个 Mesh 通过一份普通表取权重、可见性、位置、外观和排序 | 按实际布局与调用计算权重，按属性和阶段合成，显式保留原有可见性 |

## 布局与独立输出列

### 数据关系

采用**一个多输出表函数**。函数定义拥有布局，列以稳定输出端口 ID 寻址。一个 Call 只传一次实参，每个列端口可以分别导出、应用或接到类型兼容的输入。每列都能独立放进只有一个输出的表。这样能表达「同一套采样点」，也能表达「只有透明度有这组采样点」。

```text
Character 的输入 X、Y
        │
        └─ Call C ──► 表定义 F
                       布局    x:[x0,x1,x2]   y:[y0,y1,y2]
                       输出 g  绝对顶点数组 × 9 ──► 导出 Eg ──► 应用 Ag ──► Nose.顶点位置
                       输出 a  标量 × 9         ──► 导出 Ea ──► 应用 Aa ──► Nose.Opacity
                       输出 r  标量 × 9         ──► 导出 Er ──► 应用 Ar ──► Nose.Multiply.R
                       …其余外观分量各一列
                       输出 z  可选顺序 × 9     ──► 导出 Ez ──► 应用 Az ──► Nose.DrawOrder

Character 的输入 Smile ──► 曲线 ──► 应用 A1 ──► Nose.Opacity，角色差值
Motion 的本地秒数       ──► 曲线 ──► 应用 A2 ──► Nose.Opacity，动作差值
```

| 数据 | 唯一责任 | 约束 |
| --- | --- | --- |
| 静态 Mesh | 基础位置、顶点 ID、拓扑、UV、蒙皮、基础外观和排序 | 保持在场景中。没有属性来源时可以独立求值 |
| 表布局 | 有序 GridAxis、样本 ID 与坐标、未配置轴、采样规则 | 定义 ID 即此布局的身份。真实参数连接只存在于 Call。两个布局坐标相等也不自动共享 |
| 输出列 | 端口 ID、值类型、单位和按槽位排列的值 | 每列有独立存储和修改版本。标量列无顶点依赖。一个表只需要实际存在的输出 |
| 应用 | 导出 ID、目标属性、贡献的含义及允许的权重 | 应用顺序独立于 UI 行序。属性名和目标 ID 不写进采样布局 |
| 普通形态组 | 现有绑定的稳定身份、所指调用、成员应用、锁与显示顺序 | 保留被引用的绑定 ID。组只组织编辑和结构操作，不持有格点值，不再输出整份 Mesh |

示意结构如下。以现有 `FunctionDef`、`GridAxis` 和类型化载荷扩展契约。大数组按列共享只读存储，草稿只复制被改列或必要的分块。

```text
SampleTable
  axes       有序 GridAxis
  sampling   普通形态精度 | 精确坐标
  outputs    OutputId → Column

Column
  Scalar             单位 + 每格一个标量
  Positions          顶点 ID 顺序 + 每格一组绝对局部位置
  VertexOffsets      每格稀疏的 (顶点 ID, 局部位移)
  OptionalOrder      每格一个可缺省的连续顺序值
```

- 表定义不要求固定九列。顶点、Opacity、Multiply RGB、Screen RGB、顺序可以任意组合。新建单属性只分配一列。导入整组数据时，即使各格数值相同也保留已有键和缺省信息。
- 布局与列长度由 [GridLayout](../../../crates/zipzi-core/src/function/layout.rs) 校验。首个有效轴最快，列长等于有效轴笛卡尔积。空绑定、未配置轴保留原语义，无有效轴时没有格点。稀疏形变的每格可以是空偏移。
- 格点地址为 `定义 ID + 输出 ID + {轴 ID → 样本 ID}`。槽位只在当前快照使用。换轴重排各列，移点让值跟随样本，删点使旧地址失效。布局只存一份坐标，列中不重复保存每格的样本元组。
- 现有 ScalarGrid 和 DeformGrid 的数据分别落为单列标量表和偏移表，保留单位、采样精度、输出 ID 及有效域。单轴 Curve、时间 Timeline、离散 Steps 继续使用适合自身的键类型。其他普通 Grid 先复用原有载荷与寻址实现。
- 新列使用现有 [GridEditPlan](../../../crates/zipzi-core/src/model_validation/conversion/grid_plan.rs) 生成一次坐标映射，各列分别执行复制、插值和校验。预算计算覆盖全部受影响列、新旧数组并存和复制成本。禁止为改一个标量合成整份 MeshKeyform。

### 共享、独立与删除

**共享布局、共享数值和共享定义要分别判断。** 目前[按调用计数的保护](../../../crates/zipzi-editor-core/src/timeline/parameter_properties.rs)在一个调用只有一个可编辑输出时成立。引入多输出后，按调用统计会把普通形态的所有列都判为共享只读。

| 操作 | 需要检查的范围 | 结果 |
| --- | --- | --- |
| 改已有透明度值 | 定义和列端口的全部使用路径，包括其他调用、导出、实参及权重 | 其他列使用同一布局时仍可改值。同一列有多个使用者时列出影响，默认禁止就地写 |
| 加轴、插点、移动、删除、降维 | 布局的全部列、调用和最终目标 | 共享结构操作只从组或明确的源编辑入口发起。展示每个受影响对象、列、格数、锁和成本 |
| 将一列独立 | 当前应用路径和源列 | 复制原布局、采样策略、实参映射和这一列，重新接线，保持目标、应用 ID 与顺序。原组其他列不动 |
| 断开 | 当前应用、剩余导出和引用 | 仅移除该贡献。按整批编辑后的最终引用清理无用本地调用，保留仍有读者的输出和库定义 |
| 多个独立列重新成组 | 轴身份及映射、坐标、域、插值和所有读者 | 仅在能证明等价时无损合并。需要重采样时单独预览，首次实现可以拒绝有损合并 |

拆分时给新定义和调用分配新 ID，保留在定义内有作用域的轴与样本 ID，跨作用域引用使用显式映射。只重接当前使用路径。共享的上层 Composite 需要先局部复制路径或进入源编辑。保留空组供继续配置，删除整个组、解除最后一个有效轴和断开一条属性是三个操作。降维沿用保留切片或重采样的显式选择。

## 两页共用的属性系统

### 地址、来源和应用

Contract 定义稳定的 `PropertyKey`，以枚举表达合法的对象与分量组合。Core 在冻结文档上解析可用性、实际目标和读写规则。SDK、Runtime、Python 和两个面板都查询这个结果。

| 概念 | 示例 | 明确排除 |
| --- | --- | --- |
| 属性地址 | Mesh(Nose).Opacity、Bone(Head).Rotation、Slot(Hair).Light.R | 横轴、动作 ID、函数类型、UI 名称 |
| 编辑上下文 | Character 实例及 X 轴、固定 Y、当前输入，或 Motion 实例及本地秒数 | 将时间伪装为文档中的一个参数 |
| 行身份 | 上下文 + 属性地址 + 应用 ID + 调用路径，必要时含共享记录成员 | 仅用对象 ID 或属性名区分多条来源 |
| 来源地址 | 定义、输出、路径、键 ID 或格点地址，或排序记录 ID 与成员 ID | 以屏幕位置、浮点显示值或当前行号作为键身份 |
| 应用语义 | 普通绝对值、角色局部偏移、动作偏移、倍率、离散选择 | 由用户任意排列求值阶段或把任意类型相加 |

例如 `Mesh(Nose).Opacity` 只有一个属性地址。它可以有普通绝对值、Character 差值、Motion 差值三条来源。选择属性后能看到这些来源及各自贡献。按 K 只写当前上下文选中的来源。来源不唯一时先选来源。禁止把三个值相加后写回其中一条。

以同一条透明度属性为例，目录与解析器之间的最小接口如下。只有查询时带入上下文，接线时用实际 ID 持久化。

```text
key = Mesh(mesh_id, Opacity)
describe(key)                   → 标量、Ratio、可用的贡献方式和约束
resolve(snapshot, Character, key) → 普通列 Aa、可添加角色偏移、可拆列
resolve(snapshot, Motion M, key)  → 已有时间轨 A2、可定位、可插键
plan(snapshot, context, intent)   → 写入地址、受影响者、成本、预览和可提交的 Draft
```

属性地址相同不代表键相同。库函数可以被两个动作调用。判定两次编辑是否写了同一个键，必须走到最终来源，再按具体写入地址判断。

1. 在 [Contract](../../../crates/zipzi-contract/src/function.rs) 中用统一的属性目标替换状态属性散落在 `Target::Mesh`、`Target::Motion`、`Target::Timeline`、`Target::Steps` 等分支中的重复身份。值类型和贡献方式必须匹配。时间事件、求解器调用、函数实参和应用权重继续有独立身份。
2. [PropertyAddress](../../../crates/zipzi-contract/src/function/edit.rs) 的对象属性分支引用同一个键和可选应用选择。编辑器行、Motion 轨道、来源索引和追踪引用同一键。原有 `MotionTrackTarget`、`TimelineTarget`、`TimelineChannelId` 中的重复对象属性分支随调用方一起退出。时间载荷、动作元数据和无对应对象的诊断项保留专用表示。
3. 从 [property_slot](../../../crates/zipzi-core/src/function/program/properties.rs) 扩展统一查询。静态描述包含对象类型、值类型、单位、默认及中性值、允许的来源和合成方式。实例解析再检查对象存在性、拓扑、约束配置、实际宿主、锁、共享、冲突、反馈环和导出能力。查询返回已有来源、允许的动作和不可用原因。
4. 目录按同一批对象枚举一次，Parameter 和 Motion 各带入上下文。区分「能驱动」「已有来源」「当前可写」「可从此入口创建」。已有来源可以定位。锁定、来自映射或仅允许专用编辑的属性应给出原因和入口，不能在候选中无故消失。
5. 调用图仍允许把参数映射到动作时间。编辑映射键、编辑被调用的动作源键、创建直接属性是三条显式路径。只有唯一可反解的映射才允许从投影编辑源键。保留非激活传播、调用复用和环检测。

### 属性覆盖与例外

默认规则是两页对同一状态属性提供相同地址和创建能力。不同坐标可以用不同数据结构。能力例外必须在目录中有原因、有对应测试。下表是重构交付目标。

| 属性 | Parameter | Motion | 统一后的规则 |
| --- | --- | --- | --- |
| 参数值、骨骼七分量、Slot 明暗色、配置允许的约束输入 | 曲线、兼容的函数输出 | 时间曲线、兼容的函数输出 | 共用单位、配置、目标和写入校验。禁止参数反馈。旋转二次覆盖先确认，缩放中性为 1 |
| Mesh 七个外观分量 | 普通列、独立曲线或联合表 | 本地时间曲线 | 同一分量可查看普通值与各层差值。独立首键默认差值 0 |
| Mesh 几何 | 绝对位置列、局部偏移列 | 时间形变键 | 共用几何属性和顶点工具。明确绝对值、局部偏移、蒙皮影响偏移的空间，不能互换写入 |
| 附件、序列、Slot 与独立 Mesh 的排序 | 精确参数阶跃键 | 专用时间键 | 共用成员地址。首键前未激活，显式隐藏与未激活分开。改一个排序成员保留整条记录的其他成员和键 ID |
| Warp 控制点及外观、Rotation Deformer 姿势及外观、Part 连续顺序、Glue 强度 | 暴露已有普通格点的独立字段和来源 | 补齐直接时间来源 | 控制点使用专用值，保留 Bezier 控制器、反射和单位。普通复合表可以投影为随形态字段，独立打键不能暗中扩整组 |
| Model.Opacity | 增加无播放器时的全局模型输出 | 保留播放快照输出 | 角色默认 1，动作轨激活时沿现有动作覆盖规则，未激活沿用角色值。统一在最终模型合成处应用一次 |
| Part.Opacity | 优先解析真实成员参数 | 使用相同的真实参数解析 | 与直接参数轨做别名冲突检查。虚拟 Pose 通道依赖淡化和播放历史，缺宿主时给出诊断 |
| BlendShape、约束权重、Offscreen 槽 | 保留专用编辑 | 可驱动其公开输入，追踪实际使用者 | 不把共享样本、约束归一化结果和槽映射伪装成独立标量键 |
| EyeBlink、LipSync 效果组、源附件形变 | 可写真实成员或可逆映射的输入 | 保留组效果和源附件身份 | 组调度与不可逆源空间转换有明确限制。不得把效果对同一成员应用两次 |
| 事件、Physics Reset、循环、淡化和队列 | 不生成普通属性行 | 由播放器调度 | 时间跨越、回拖、循环和子步触发独立验收 |

Warp、Rotation Deformer、Part 和 Glue 的新增时间来源单独交付。此次只要求 Mesh 的普通表在物理存储上彻底拆列。其他对象须接入同一属性系统，后续是否改其普通表存储不阻塞 Mesh 切换。

## 求值与合成

### 普通形态的作用范围

现有[普通形态选择](../../../crates/zipzi-core/src/evaluation/selection.rs)会产生格点权重和 `enabled`。后者参与 Mesh 可见性，不能在拆分时丢掉，也不能让每条独立曲线都控制可见性。

- 普通形态的布局提供一个派生的「位于采样域内」结果，显式连接到原 Mesh 的形态有效性检查。它复用同一次采样，无逐格布尔列，独立于几何和颜色。一个 Mesh 至多一条这样的连接。空绑定和没有这条连接时不增加可见性限制。
- 单列独立后沿用原来的插值和吸附规则。原组仍负责原来的有效域，独立列越界只让该贡献失效。拆走最后一列时保留仍有引用的有效域。解除有效域或删除原组须单独预览，列出会改变可见性的范围。
- 新建独立表和 Steps 采用精确坐标。未激活、显式隐藏、标量零、空偏移和缺省排序分别表示。普通列独立后若要改用精确坐标，作为另一次显式转换，不能因换了 UI 行类型改变求值。

### 具体合成规则

[PreparedEvaluation](../../../crates/zipzi-core/src/evaluation/prepared.rs) 按应用把属性解析到目标槽和读取阶段。[FunctionProgram](../../../crates/zipzi-core/src/function/program.rs) 负责端口类型、依赖、可达输出及调用调度。复用同一实例、调用路径、输入快照和采样规则下的布局选择。不能只按定义 ID 缓存，同一函数可以带不同实参执行。

| 目标 | 固定的读取和写入顺序 |
| --- | --- |
| Mesh 外观 | 各分量从基础值开始，存在有效的绝对列则替换。依次应用 Character 差值、[Motion 混合后的差值](../../../crates/zipzi-animation/src/motion_tracks.rs)、BlendShape 和父级外观。逐阶段保持现有截断位置，独立差值阶段透明度下限为 0，高于 1 的合法输入保留，颜色限制在 0 到 1 |
| Mesh 几何 | 基础或绝对局部位置 → 参数局部偏移 → BlendShape → 附件几何与蒙皮、动作形变 → 父空间 → [Glue](../../../crates/zipzi-core/src/evaluation/glue.rs)。蒙皮影响偏移仍在蒙皮路径处理。没有可逆空间转换时拒绝从最终位置回写 |
| 排序 | 绝对列每个缺省格先读取当次基础顺序再插值，保留原取整和增量阶段。最终按 Slot 顺序、独立 Mesh 离散优先级、连续顺序的现有优先级取值。最终 render_order 仅供观察 |
| 骨骼与约束 | 保持[基础姿势和有序分量应用](../../../crates/zipzi-core/src/evaluation/bones.rs)、动作、约束和物理子步的既有位置。覆写相对基础姿势解释，缩放用倍率，零基础缩放不反算 |
| 新增动作通道 | Warp 和 Rotation Deformer 在现有局部形态解析后、子对象变换前消费，位置和角度写局部偏移、缩放写倍率、反射写离散值。Glue 只改求解时读取的强度，Part 顺序只改排序输入。分别测试零权重、满权重、淡化和断开 |

每种贡献方式限定可用类型、冲突策略和读取阶段。每个 Mesh 分量至多一个普通绝对来源，同一 Character 下默认只允许一个直接差值来源。已存在时定位或显式联合采样。Motion 由各动作独立持有，通过现有播放器混合。对外追踪提供属性、实例、调用路径、列、样本或键 ID、阶段、原值、贡献、权重、结果及未生效原因。

### 热路径与拓扑

- 用借用的布局和列视图替换 [MeshRows](../../../crates/zipzi-core/src/evaluation/model.rs) 和按 Mesh 取唯一一张表的假设。编译时解析端口到类型化索引。运行时只采样被请求的列，保留浮点累加顺序，预览、正式播放和追踪不能各推进一次时钟。
- [重建网格](../../../crates/zipzi-core/src/state/topology.rs)、换图、换父级、蒙皮和顶点增删按依赖遍历所有相关列。密集位置依顶点顺序转移，稀疏偏移依顶点 ID 转移，同时检查动作、BlendShape、Glue 及源附件。无法保真的引用显示影响并阻止静默提交。
- 只改外观不得复制顶点缓冲、重建几何采样布局或使无关轨道失效。只改网格拓扑不得重新生成外观键。改变轴结构时先验证所有使用者、成本与容量，超限整批拒绝。

## 编辑、接线与持久化

### 一次编辑如何完成

1. 两页用同一目录生成「对象 → 属性 → 来源」。普通形态可展开，成员显示「随形态」。只在父行展示整组采样。独立行有自己的菱形。跨页可以查看另一个宿主的贡献和来源，默认只选择当前宿主的可写行。
2. 一次请求捕获文档版本、编辑上下文、行和对象选区、横轴、固定坐标和调用路径。解析目标后区分改值、补键、整组改轴、独立采样和断开。普通 K 只补选中且可见的行，已存在的键跳过，重复 K 无历史。
3. 在 [Core 写入校验](../../../crates/zipzi-core/src/state/function_data/wiring.rs)中用同一地址解析对象锁、组锁、上级锁和实际读者。按来源地址去重，按布局合并结构变更。一个多轴操作必须从同一份旧表规划，不能让第一步新插的值充当第二步的原始数据。
4. 生成一份可复用的预览，显示新增或删除的格数、涉及的列、其他使用者、数值或可见性变化。共享改写、覆盖、降维和有损转换须明确确认。回调时重新校验版本与选区，任一行失败则整批不写。一份 Draft 发布，一次 Undo 完整恢复。
5. 编辑曲线沿用[拆段插键](../../../crates/zipzi-core/src/curve/editing.rs)，保留 Bezier、阶跃方向、自动平滑和采样内点规则。Deform 表外新增切片为零偏移，旧端点到新键之间按插值变化。添加第二维时复制旧表到新轴两端和游标，合并重合点。视口只回写所选几何来源。
6. SDK、Runtime、Python 和 Editor 共用查询、编辑意图、影响预览和错误码。现有[布局采样](../../../crates/zipzi-editor-core/src/authoring/sampling.rs)、[格点编辑](../../../crates/zipzi-editor-core/src/authoring/grid_cell.rs)、曲线手柄、颜色选择器和顶点工具保留各自交互。统一入口不要求把所有键降为浮点数。

### 文档只有一份权威数据

- 普通 Mesh 绑定改为对布局、调用和成员应用的引用。表定义持有列值。现有 `MeshBinding.keyforms`、`MeshKeyform`、`FunctionDef::MeshGrid`、整形态输出、全量表写回和 `mesh_grid_for_target` 单表查询退出内部模型。批量创建仍可接受显式布局和列列表。
- 联动修改 [collect](../../../crates/zipzi-core/src/state/function_data/collect.rs)、[split / merge](../../../crates/zipzi-core/src/state/function_data/wiring.rs)、[restore](../../../crates/zipzi-core/src/state/function_data/restore.rs) 和 [sync](../../../crates/zipzi-core/src/state/function_data/sync.rs)。新表函数及其接线由图记录持有一次，普通绑定索引只投影引用。用真实的 Call、Export、Application 边替换三者 ID 相等和按位置一一配对的假设。保留未使用定义、模板、嵌套导出及原有应用顺序。
- 复制、跨文档粘贴、提取函数和「仅此处独立」按实际依赖关系重映射 ID。同批复制的多个消费者仍共享一次复制的源。目标跨文档不存在或布局不兼容时提供明确诊断。删除对象逐边处理依赖，不能因一条路径消失清除其他读者。
- 同步替换 [SDK 绑定命令](../../../crates/zipzi-sdk/src/authoring/commands/bindings.rs)、[命令契约](../../../crates/zipzi-contract/src/authoring/parameter_binding.rs)、观察接口、运行时能力、Python 生成物、示例和测试。调用方随接口一同切换。旧内部类型不保留别名、双写或回退实现。

### 文件边界

遵循 [AGENTS.md](../../../AGENTS.md)、[工程格式](../../../crates/zipzi-project/FORMAT.md#native-project-container) 和[分支版本约定](editor-parameter-keyforms.md#命名与工程版本)。未发布分支只维护一份 v53 布局。先用当前代码冻结基准数据，再一次切换 [v53 编解码](../../../crates/zipzi-project/src/codec/functions.rs)、[阶段登记](../../../crates/zipzi-project/src/codec/functions/stages.rs)、当前样例与校验和。分支中间态 v53 不加第二套读取器。实施前保存需要继续使用的分支样例的可重建输入。

| 输入 | 转换与验证 |
| --- | --- |
| 历史原生 v22–39、v41–48 | 仅在[历史读取边界](../../../crates/zipzi-project/src/codec/state_decode.rs)识别整组旧记录。保留 v25–37 旧骨架附件例外和现有不支持的版本范围。原文件字节不变，打开、编辑、保存 v53、重开、再保存重开 |
| 历史普通 Mesh 绑定 | 保留对象、绑定、轴、样本、顶点身份和顺序。每个旧格点按原槽位分发给位置、七个标量和可选排序列，保留空值、有效域和精度。新增列、导出和应用 ID 使用确定性映射并检查碰撞 |
| 当前 Function 样例 | 用构造工具或切换前冻结的测试输入重新生成。校验调用共享、显式空绑定、外部引用、各阶段结果和轨迹。禁止通过重录期望画面掩盖差异 |
| MOC3、Spine 等 | 各导入器在边界构造列与应用，保留源身份和原坐标空间。各现有导出器逐属性预检，仅在布局、域、插值和混合可无损表达时组装目标格式。不能表达时指出对象、属性、来源和原因，禁止隐式补齐笛卡尔积或丢轨 |

## 实施顺序

先用 Mesh 贯通两条主线。存储切换之前可单独落地测试、属性描述和只读解析。涉及持久化的变化在同一次格式切换中完成。各阶段的中间开发提交不引入可发布的过渡格式。

| 阶段 | 实施内容 | 退出条件 |
| --- | --- | --- |
| 0　冻结行为 | 固定 Face、双 Mesh 共享、嵌套调用、蒙皮、Glue、历史文件和动作样例。输出按属性的来源、采样、可见性与性能基准 | 用现有代码复现所有对照，记录平台差异。覆盖最近六项修复，保留原断言 |
| 1　统一地址和查询 | 定义属性键、贡献类型和能力描述。先让两页、SDK 和追踪通过同一解析器枚举已有目标。以 Nose.Opacity 和 Head.Rotation 验证 | 两页对同一对象返回相同键。不可用原因可查询。候选和写入策略一致。此步不改工程格式 |
| 2　切换存储与求值 | 在同一次格式切换中完成表与列、多输出接线、稳定 ID、拓扑转移、求值、编辑命令、序列化、导入导出和所有调用方切换 | Face 整组和独立编辑均能往返。图拆装无损，旧 Mesh 复合载荷仅可出现在历史文件边界。关键采样和成本基准通过 |
| 3　统一编辑路径 | 完成属性目录驱动的两页、可展开的形态组、单列独立、联合采样自由选轴、共享影响确认和定位。清除重复候选、旧界面分派及重复的编辑判断 | 无普通绑定也能建联合表。跨页同一属性的键互不改写。混选、取消、过期、撤销和连续编辑通过真实 UI 验收 |
| 4　补齐其余状态属性 | 依次覆盖骨骼与约束、Slot 与排序、Warp 与 Rotation Deformer、Part 与 Glue、模型级输出。每组同步两页、播放、SDK 和导出预检 | 逐行通过能力矩阵。新增载荷在阶段 2 一并确定，后续仅开放通过测试的操作。所有宿主例外有原因和测试 |
| 5　收尾 | 核对格式说明、能力名、Python 示例和性能。扫描旧类型及入口，检查无重复数据所有者 | 历史与当前文件、导出、Local / Connected、回放和性能回归通过。记录实测结果并更新计划索引 |

**首个可评审交付物**是两页共用的属性清单和可执行对照测试。第二个交付物必须能把 Face 的 Opacity 从普通形态独立出来，保存重开后继续编辑，再叠加一条 Motion 曲线。仅将 MeshKeyform 的字段换一个结构包装、只共用面板或只通过序列化测试，均不满足这两个交付点。

### 阶段 2 的内部检查点

按下列依赖顺序开发和评审。每一步先用内存样例验证，全部通过后切换唯一的 v53 读写路径。

1. **表与列。** 在 Contract 和 Core 验证单列、九列、异构列的长度、单位、顶点身份和域。用同一套操作序列对照原表与拆列结果，包括空表、换轴和降维。
2. **接线和所有权。** 先在内存中做图拆装往返。覆盖一个调用多列、同列多读者、同定义不同实参、嵌套调用和未使用端口。[来源索引](../../../crates/zipzi-core/src/function/program/sources.rs)要能分别回答「谁读了这一列」和「谁会受布局修改影响」。
3. **求值和转移。** 对照模型求值、动画编辑预览和正式播放。再检查重建网格、改父级及共享源断开。记录布局选择次数、顶点复制字节和轨迹差异。
4. **命令和边界。** 切换格点、普通绑定、属性操作和所有调用方。完成编解码、样例、导入导出与 Python 生成物更新。对照历史输入和新建工程，确认没有第二份可编辑的整组数据。阶段 3 才完善面板交互，本步骤可通过 SDK 验收拆列。

## 验收与测试

| 对照 | 需要证明的结果 |
| --- | --- |
| 两页能力一致 | 从同一文档枚举两页属性地址集合，逐项比对。差集必须能对应上表的宿主例外、对象配置或锁。对所有声称能新建的属性实际创建、改值、删键、断开和撤销 |
| 结构与共享 | 9 → 12 → 16 格、移点、换轴、删片、降维。一个调用多列可独立改值，同一列多读者拒绝隐式改值。共享表结构变更显示全部受影响者，取消和超限均零写入 |
| 有效域与数值 | 普通吸附、相距小于 1e−6 的精确键、循环端点、首键前、越界、空表、单点、未配置轴、缺省排序、透明度大于 1。拆分前后在样本、区间内部和域外逐项比较 |
| 六项回归 | Opacity 与 Multiply R 共享输出不会误改。Deform 表外补键和加轴保留当前结果。第二条旋转来源确认前不生效。锁定对象拒绝离散写入。断开后可删除无引用参数。邻近阶跃键可分别定位 |
| 渲染和追踪 | 无动作试摆、动作编辑预览、正式播放、回拖、淡化、约束和物理子步对照。比较逐顶点、七个本地外观分量、可见性、排序、实际命中的来源及权重。共享调用和时钟每步只推进一次 |
| 编辑与互操作 | 选区与过滤、已有来源定位、复制粘贴、拆列后改拓扑、蒙皮、Glue、两次重开、错误图拒绝、跨格式导出诊断。原生和 Python Local / Connected 使用相同地址与错误语义 |
| 成本 | 对照[现有成本测试](../../../crates/zipzi-project/tests/function_costs.rs)记录发布、求值、改透明度及换轴的分配、峰值和耗时。九列共用一个布局时每次调用只展开一次权重。单改 Opacity 的顶点缓冲复制次数为零 |

按变更选择最小测试入口。涉及连续输入时按 [UI 性能规范](../../references/ui-performance.md)验证开始、连续移动、释放、取消、撤销及无关投影重建次数。集成切换前再跑完整相关范围。

```sh
cargo test --locked -p zipzi-contract
cargo test --locked -p zipzi-core --lib function::
cargo test --locked -p zipzi-animation --test motion_editing_preview --test motion_preview
cargo test --locked -p zipzi-project --test function_bindings --test function_native --test function_properties --test native_compatibility --test authoring_formats
cargo test --locked -p zipzi-project --test function_playback --test spine_workflows --no-fail-fast
cargo test --locked --release -p zipzi-project --test function_costs grid_ -- --nocapture
cargo test --locked -p zipzi-sdk --test authoring mesh_deform_motion::
cargo test --locked -p zipzi-sdk --test authoring frame_animation::
cargo test --locked -p zipzi-sdk --test authoring project_io::function_properties::
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration function_timeline::
./tools/test-editor.sh ui ui_performance::function::
uv run --locked python tools/test_tools.py -p test_python_codegen.py
./tools/test-sdk.sh python
./tools/test-sdk.sh python-connected
```

基线复核时逐帧比对 [Function 发梢轨迹](../../../crates/zipzi-project/tests/function_playback.rs)，检查 [Spine 弹簧重置](../../../crates/zipzi-project/tests/spine_workflows.rs)在键前、命中和下一步的状态。保留严格断言，任何新增差异都要定位到具体阶段和输入。
