# Function v1 · 用同一套底层模型表达角色和动作

阶段 0–7 已落地 · 基线 `main` 的 `996ed4ab`，原生文档 v48 · Function v1–v4 统一写入 v53

**Function 统一持有输入声明、采样数据和函数之间的调用关系。** Parameter 是角色函数的公开输入，Motion 是以时间为输入的函数，Binding 描述函数如何被调用、结果应用到哪里。用户继续在参数面板、画布、动作库和时间轴工作，SDK 也可以沿用这些领域名称。

迁移按数据种类逐项进行。每次只在现有 `DocumentState` 里更换一类数据的所有者，让相关工具从创建、编辑到保存重开都能用，再迁下一类。**更换内存模型、切换默认保存格式、删除旧实现分开交付。**

[目标模型](#文档里存什么) · [分阶段迁移](#分阶段迁移) · [工程升级和回退](#工程升级和回退) · [验收用例](#验收时实际做什么)

## 用一个眨眼说明目标

角色有一个公开输入 `EyeOpen`，范围 0 到 1。眼皮网格和睫毛各有一套形态。Idle 和 Happy 两个动作都用同一条眨眼曲线，但可以在不同时间开始播放。

```text
Idle(t)  ──调用──┐
                 ├── Blink(t) → 眼睛开合值
Happy(t) ──调用──┘

参数面板、SDK 或动作播放提供本次输入
                         ↓
              Character(EyeOpen)
                 ├── Lid(EyeOpen)  → 眼皮形态
                 └── Lash(EyeOpen) → 睫毛形态
```

- 新建 EyeOpen 时，只给 Character 加输入并接上控件。没有绑定也能保存。新建空动作时，建立带时间输入的组合函数和可播放实例，允许暂时没有输出。
- Lid 和 Lash **共用输入**。拖动一次滑块，两者一起动。修改 Lid 的一个形态，Lash 的数据不变。
- Idle 和 Happy **共用定义**。保存重开后，从 Idle 修改 Blink 的一个键，Happy 也会读到新值。让 Happy 单独编辑时，只复制所选调用需要独立的定义并改接这条调用路径。
- 同时播放两次 Idle，两个播放过程各有时钟、淡化进度和事件游标。停止播放不改工程。删除 Idle 后，Happy 仍能调用 Blink，角色的输入和形态也都在。

最后两项分别检验持久化的共享关系和运行时的独立性。两条碰巧数值相同的旧曲线，升级后必须仍能分别编辑。

## 文档里存什么

```text
Document
├── function_graph
│   ├── functions[]       定义、输入输出、函数体
│   └── instances[]       定义引用、输入来源、输出应用
├── character_instance    角色入口
├── motion_instances[]    有序的动作库入口
├── scene                 层级、静态几何、材质、基础姿势、骨架和约束
└── 宿主与编辑信息          动作注册、资源、表情、Pose、物理、分组、锁和展示顺序
```

### 定义、调用和实例

| 记录 | 持有的数据 | 眨眼例子 |
| --- | --- | --- |
| `FunctionDef` | 独立、持久的 `FunctionId`，有序且有类型的输入、输出和函数体 | Blink 持有原始键和插值段。Character 的输入声明持有 EyeOpen 的范围、默认值、精度和循环规则 |
| `Call` | 组合函数中的局部 ID、被调定义 ID 和实参来源。`arguments` 按端口 ID 转发上层输入，`weights` 引用采样表和约束调用的输出 | Idle 和 Happy 各有一个调用，都指向同一个 Blink。Character 将同一输入传给 Lid、Lash |
| `Instance` | 持久的实例 ID、定义引用、输入驱动、输出目标、应用顺序、空间和混合配置 | 角色实例把控件接到 EyeOpen，把 Lid 的结果应用到具体 Mesh。动作实例把本地时钟接到时间输入，输出指向角色输入 |
| 播放状态 | 每次激活的局部时间、混合权重、事件游标及有状态模拟数据。只存在于运行时 | 两次 Idle 可处在不同帧，共用一份定义 |

角色根输入沿用原参数 ID。名称和输入域只声明一次。外部 `runtime_id`、普通或差分控制分类跟随角色实例的控制来源，面板分组和排序按端口 ID 引用。建模时拖滑块覆盖预览值，动画时打键改当前动作的曲线，修改参数范围则编辑输入声明并检查所有依赖它的网格。

动作时长、帧率和采样策略由时间输入声明，末键可以早于动作结束。循环、默认淡化和通道应用顺序随实例保存。动作库、分组、声音和淡化覆盖按实例引用，允许同一动作多次注册。展示顺序与执行顺序分开。表情引用的源动作也使用实例，无需加入动作库。

### 函数体和原有数据的去向

| 当前记录 | 迁入 Function 的内容 | 保留的联系 |
| --- | --- | --- |
| [Parameter](../../../crates/zipzi-contract/src/model/parameters_transforms.rs) | 角色组合函数的输入端口 | 控件、物理、表情、动作目标按输入身份引用 |
| [MeshBinding、SceneBinding、Offscreen](../../../crates/zipzi-contract/src/model/offscreens_scene_bindings.rs) 和 [Glue](../../../crates/zipzi-contract/src/model/glue_bindings.rs) | 网格函数持有轴、样本和完整形态。输出可为 Mesh、Part、Warp、Rotation、Bone、Glue 强度或 Offscreen 外观 | 调用传入参数，实例指定应用目标。保留 Part 与 Offscreen 的形态映射，静态 Glue 顶点对留在场景 |
| [BlendShape 表、绑定和约束](../../../crates/zipzi-contract/src/model/blendshapes.rs) | 每张表迁为一个采样函数，持有样本和中性点，输出样本权重。各差分函数按样本 ID 持有各自的增量，权重约束接入组合计算 | 只共享采样位置时，多个差分函数使用同一组权重。改共享位置一次更新所有关联行 |
| [MotionClip 及各类轨道](../../../crates/zipzi-contract/src/document/motion_tracks.rs) | 时间曲线、离散序列和事件持有键、区间、控制点及有序载荷。覆盖参数、部件、骨骼、附件、绘制顺序、序列帧、形变和物理重置 | 动作组合函数按本地时间调用它们。实例保留目标映射，来源信息和不透明扩展按原作用域保存 |

统一的是数据所有权和连接方式。网格插值、差分叠加、连续曲线、离散切换和事件区间各自保留采样规则。宿主仍按现有次序处理淡化、表情、呼吸、物理、Pose 和场景求解。可复用现有[网格选择](../../../crates/zipzi-core/src/evaluation/selection.rs)和[动作曲线](../../../crates/zipzi-animation/src/motion.rs)算法，编译索引和缓存都能由冻结文档重建。

### 身份与共享

- 定义、实例有文档内稳定 ID。端口、调用、轴、样本、键和应用项的 ID 带所属作用域。迁移保留原有参数、对象、动作、绑定、轨道、样本和键的可寻址性。新增身份按原所有者和局部 ID 建立映射，再重写分组、选择、锁、引用和导入元数据。名称、数组位置和浮点数都不能作为身份。
- 保存所有定义，包括暂时无调用者的定义。解除绑定只移除对应连接。删除定义前列出引用，仍有使用者时拒绝直接删除。普通复制沿用现有复制规则，显式共享才连接同一来源。独立复制只重映射选中分支，保留分支内部共享关系。
- 冻结时检查引用、调用环、端口类型、单位、样本完整性、展开规模和目标布局。共享形态需要顶点顺序、坐标空间和布局兼容。保留已有的未分配轴和未解析导入目标，显式表示其状态，禁止把断开的内部引用当作合法空值。
- 改共享源先解析全部受影响的使用处。任何一处被锁或拓扑不兼容，整次修改失败。需要只改一处时，沿选定路径复制到足以隔离本次修改为止，改接和写入同一次提交。预览和提交都能列出影响范围。

## 怎样从画面找到编辑源

`sample` 求出这次输入对应的结果。`locate` 根据编辑意图、实例、调用路径和显式选择定位可写记录。属性读取、命令可用性、手势预览和提交共用定位结果。最终画面可能已混入淡化、差分和物理，无法据此唯一确定源值。

| 要做的编辑 | 如何定位 |
| --- | --- |
| 修改普通形态 | 定义、输出和每个有效轴的 `AxisId → SampleId`。按当前轴序取交点。无有效轴时沿用基础值权限 |
| 修改差分或移动共享采样点 | 改增量定位到具体差分输出和行。移动点定位到共享域和样本。显式选中中性点回到底层普通形态，多贡献时核对目标和有效权重 |
| 修改时间键 | 由动作实例、应用项和调用路径定位到定义、输出、键 ID。新键按选定通道和本地时间插入，同一通道有多条轨道须明确选哪条 |

显式选择优先，失效就拒绝。只有参数值时，先按参数规则归一化，再逐轴找精确值。无精确值且 `abs(diff) < 1e-6` 内只有一个候选，求值也吸附到该点时，才能接受近似命中。多解或求值冲突拒绝写入。真正的插值位置只读，显式插点按原网格生成完整形态。时间键沿用导入精度和时间轴吸附规则。

一次手势捕获文档版本、姿势、使用路径和源地址，连续移动复用同一候选。提交时重新检查版本、目标和锁。比如拖动期间 X、Y 轴换序，旧手势必须取消。重新选中同一交点后，仍能按样本 ID 改对形态。成功发布一次，取消、过期、失败和无变化都不增加历史。

## 分阶段迁移

[迁移对照工程](../../../fixtures/function/legacy/README.md)记录了 v48 基线和可复现的测试入口。阶段 1 已在 [Contract](../../../crates/zipzi-contract/src/function.rs) 和 [Core](../../../crates/zipzi-core/src/function.rs) 实现控制与时间输入、按输入传参的组合调用、标量曲线和 Mesh 网格。实验编解码只在 [Project 测试](../../../crates/zipzi-project/tests/function_bindings.rs) 中使用，该阶段的生产格式仍为 v48。

阶段 2 在现有 `DocumentState` 中按参数 ID 存储[角色输入和驱动](../../../crates/zipzi-core/src/state/character_input.rs)。两者作为一条记录跟随快照和历史，原有绑定、分组、Pad 和动作仍引用同一个 ID。帧求值直接借用输入域。需要完整 `Parameter` 的调用方按记录读取只读投影，[v48 编码器](../../../crates/zipzi-project/tests/support/v48/view.rs)从输入和驱动生成旧格式参数。

阶段 3 的第一批已迁入 [Part 普通网格和 Offscreen 映射](../../../crates/zipzi-core/src/state/shape_functions.rs)。网格保存稳定的轴和样本，角色调用传入参数，应用项指向目标。逐帧求值直接借用源行。旧接口需要的数值坐标从样本派生。[SDK 插点、换轴与撤销](../../../crates/zipzi-sdk/tests/binding_authoring/stable_domains/target_grids.rs)和 [Editor 近邻编辑](../../../crates/zipzi-editor-core/tests/cases/function_bindings.rs)会在保存重开后核对源记录。

第二批已迁入 Warp、Rotation 和 Bone。预处理从轴和调用参数生成插值布局，无需复制形态。[旋转轴激活](../../../crates/zipzi-sdk/tests/binding_authoring/stable_domains/rotation.rs)保留未分配轴的身份。[骨骼画布用例](../../../crates/zipzi-editor-core/tests/cases/canvas_rig_roundtrip.rs)验证同一姿势从建模拖动到撤销、重做、动画编辑和重开都保留正确的源。

第三批已迁入 [Mesh 普通网格](../../../crates/zipzi-core/src/state/mesh_functions.rs)。定义保留顶点顺序，未分配轴保留样本且不参与寻址。[联合建网](../../../crates/zipzi-editor-core/tests/cases/function_bindings.rs)在差分和 Glue 仍由旧记录持有时，先验证失败没有历史，再核对成功后的顶点布局、普通形态、差分、共享表和 Glue。

第四批已迁入 [Glue 强度网格](../../../crates/zipzi-core/src/state/glue_functions.rs)。静态顶点对和基础强度仍由场景持有。可区分尚未创建的绑定和已创建的空网格。删除最后一根轴时，按选定的切片或重新采样结果更新基础强度。

第五批已迁入 [BlendShape 采样函数、约束和差分](../../../crates/zipzi-core/src/state/weight_sources.rs)。差分调用按局部调用 ID 引用共享表和有序约束。预处理按目标保存顺序，合并相同的权重计算，逐帧借用各自的增量。[共享表编辑](../../../crates/zipzi-sdk/tests/binding_authoring/stable_domains/shared_tables.rs)核对了单独编辑、中性点变更、插点及全部使用者。联合建网再次运行，检查保留共享域、变更对应的 Mesh 输出和 Glue 端点以及撤销和重开。

阶段 4 已迁入[动作入口](../../../crates/zipzi-core/src/state/motion_source.rs)。时长、帧率和 Bezier 限制随时间端口保存，循环由时钟驱动持有。动作实例保留默认淡化和原 ID，分组与根注册可以指向同一个实例并覆盖淡化。预览使用源帧率编译，调度从实例读取淡化。[连续曲线](../../../crates/zipzi-core/src/state/motion_curves.rs)持有原始键和插值段。动作调用保留轨道身份，应用项连接角色端口或部件、模型及未解析的导入目标，轨道淡化独立于键值。眨眼用例从面板打键，再从时间轴改键，核对源定义、撤销、重做和重开。

[时间序列](../../../crates/zipzi-core/src/state/motion_timelines.rs)已覆盖骨骼与插槽标量、附件、绘制顺序、物理重置、序列帧、Mesh 和源空间形变，以及有序事件。通道按类型保留原始控制点和稀疏偏移。实例保留目标，运行时按每次激活的游标派发事件。旧轨道查询与采样从同一来源取得只读通道。

阶段 4 的[表情源](../../../crates/zipzi-core/src/state/expression_source.rs)使用私有动作实例。它不进入动作库。修改表情名称或贡献项时继续复用源曲线，复制整个表情才分配新的轨道和键。v42 源场景迁移用例还比较了重开前后的 CAN3 导出。

阶段 5 已接入 [Core 的整图收集与恢复](../../../crates/zipzi-core/src/state/function_data.rs)和 [Project 的 v53 读写](../../../crates/zipzi-project/src/codec/functions.rs)。这一阶段默认写出仍为 v48。阶段 5 使用临时开关在副本中测试升级，普通打开再保存会保留 v53。独立解码器检查图的引用、时间域和目标，直接安装类型化记录。没有使用者的定义也会保留。[版本矩阵](../../../crates/zipzi-project/tests/function_native.rs)使用冻结的旧文件和相应的历史布局，验证 26 个受支持版本的另存和两次重开。

[SDK 保存上下文](../../../crates/zipzi-sdk/src/authoring/project.rs)和 Python 会话公开来源版本、保存版本与待升级状态。编辑器第一次覆盖原件前可以取消或另存副本。[故障注入](../../../crates/zipzi-project/src/archive/publication_tests.rs)覆盖资源缺失、写入、同步和发布，验证原件与发布后的持久性警告。[内存预算测试](../../../crates/zipzi-project/src/archive/decode_workspace/tests.rs)对 v53 曲线单独校准，含 8,193 段骨骼曲线的工程用 32 MiB 限额保存重开。

阶段 6 切换了新建和历史工程的默认保存版本。回退点 `1f1758c1` 已经能直接读写 v53 及其跨动作共享曲线。恢复该版本时，新建工程和未升级的旧文件默认写 v48，已升级的文件保留 v53。默认写入切换前已跑通 SDK、Editor、Runtime、Python Local、Connected 和真实 Editor 宿主回归。发布配置的历史升级和重开覆盖 26 个版本。

[共享曲线](../../../crates/zipzi-core/src/state/motion_curves.rs)使用一次定义和每条轨道自己的键 ID。选中一个连续轨道的键，在[关键帧属性](../../../crates/zipzi-editor/src/properties/timeline.rs)中选择“共享关键帧”。“值”修改所有使用者，“独立复制并改值”只改当前轨道。拖动时实时预览，取消恢复原状，提交后一次撤销恢复原值和共享。还可以只选“独立曲线”保留当前各键的值。[SDK](../../../crates/zipzi-sdk/tests/project_io.rs) 和 [Python](../../../crates/zipzi-python/tests/test_kernel.py) 使用同一批命令。删除最后一个使用者会把定义留在[函数库](../../../crates/zipzi-core/src/state/function_data/library.rs)。

回退演练用当前版本从冻结的眨眼工程创建两个共享曲线的动作。用 `1f1758c1` 打开、修改首键到 0.375、保存，再用当前版本打开。两条轨道都读到 0.375，仍然共享，文档仍为 v53。同一回退版本另存未升级工程得到 v48。

阶段 7 在 `2eab8b90` 移除生产写入开关和旧格式写出路径。v48 编码只用于构造历史布局测试输入。生产读入保留历史版本分派。旧格式的参数、绑定和动作字段不会混入 v53。

**v1 可编辑的范围。** 原生工程按现有工具的角色、动作及私有表情入口组织调用。角色的形态可以共用控制输入和 BlendShape 采样表，各自保留完整的网格形态。动作可以显式共用连续曲线。编译器另有嵌套调用的独立用例。初稿设想的通用常量实参和任意输出接线尚未开放，编辑器通过现有面板创建上述连接。

### 上次哪里断了

上次在 `7904281b` 同时切换 Editor、Runtime 和 Python 的默认会话。备份提交 `7857d793` 的实施记录显示，当时生产目标能编译，完整测试入口仍依赖已删除的接口，建网、权重画笔、Glue、Pose 和物理等工具还没有接完。

最能说明问题的是建网。上次复查时，原有建网测试通过，直接调用新 SDK 也能生成网格，但图工程里[命令](../../../crates/zipzi-editor-core/src/commands.rs)和[面板](../../../crates/zipzi-editor/src/ui/mesh_generation.rs)都通过 `editor.document()` 取旧文档，结果拿到空值。用户根本进不了工具。

这次保留 [EditorCore 的文档入口](../../../crates/zipzi-editor-core/README.md)、Runtime 持有的会话、[SDK Draft 和历史](../../../crates/zipzi-sdk/README.md)。改变的是 [Core 的内容记录和 Builder](../../../crates/zipzi-core/src/state.rs)。在同一份快照上，已迁移的数据由图持有，尚未迁移的数据由原记录持有。**按数据种类划界，同一份键或形态始终只有一个可写来源。**

### 每次更换所有者的做法

1. **先固定行为。** 在原命令和真实 UI 入口补例子，记录选区、可用性、数值、拒绝原因、历史和重开结果。测试里可以从同一输入独立运行旧实现和新实现，比较结果。生产会话无需同步两份文档。
2. **先改访问，再搬数据。** 找出该类数据的所有读写者，包括导入、复制、删除、重设父级、拓扑转换、导出和后台任务。先让它们按需查询、通过类型化命令写入，底层仍用旧记录。把要求整份旧对象的接口逐步改成借用视图或局部投影，尤其检查 [EvaluationModel](../../../crates/zipzi-core/src/evaluation/model.rs) 和 SDK 批量命令。
3. **一次转移一类记录。** 在同一次变更里接通新建、打开、导入、求值、编辑和保存，撤掉这一类原有的可写字段。未迁移的调用方仍可读取同形状的视图。写入直接改图，不能用一次整表覆盖破坏共享引用。跨域操作在同一 Draft 中改图、场景和资源，统一冻结，生成一份 WriteSet。
4. **验证真正经过新存储。** 用原工作流执行命令，从冻结快照检查源 ID、变更范围和输出，再撤销、重做、保存重开。测试还要能发现控件被禁用、只刷新了候选、漏掉其他共享使用处等问题。任何一项未接通，保留前一个可用版本，先修断点。已有用例随接口迁移，保留原断言和正常测试入口。

### 交付顺序

| 阶段 | 本阶段交付 | 进入下一阶段前的证据 |
| --- | --- | --- |
| 0　固定基线 | 用 v48 保存小工程和预期结果。列出每个功能的入口、当前所有者、目标所有者和对应测试。记录原有失败和可选资产缺失 | 建网、眨眼、近邻样本、共享差分表都有可重复的输入。先复现近邻误写，单独修复并保留回归用例 |
| 1　验证模型与格式 | 在测试中实现最小的定义、调用、实例、校验和新格式读写。用手写的 Character、Idle、Happy 验证共享，独立运行现有采样算法 | 重开后能从两个动作改同一个键，也能分离其中一个。无调用者定义、空动作和未绑定端口都能保存。环、坏引用和错误布局被拒绝。此时生产仍读写 v48 |
| 2　迁入角色输入 | 先把 Parameter 迁到角色输入和驱动。旧绑定和动作通过原参数 ID 读取端口。新建、删除、改范围、分组、Pad、SDK 输入和预览一起接通 | 从[参数创建用例](../../../crates/zipzi-editor-core/tests/cases/parameter_creation.rs)进入，验证新建只有一步历史。范围修改能同时转换旧网格，锁定则整体失败。撤销和 v48 重开后引用不变 |
| 3　迁入形态 | 先做 Part 的普通网格和关联 Offscreen，再按相同过程迁其余 Scene、Mesh、Glue、共享差分表与差分。每一批都先跑通跨域修改 | 每批分别验收属性、画布和参数面板。Mesh 迁入时就与仍在旧记录中的差分、Glue 联合建网，全部迁完再跑一次。复制、删除和保姿重设父级保持原行为 |
| 4　迁入动作 | 先迁动作入口、时间域和注册，再按[轨道类别](../../../crates/zipzi-contract/src/document/motion_tracks.rs)迁连续曲线、骨骼和离散通道、形变、事件及表情源。中间阶段按稳定轨道 ID 合并展示和执行顺序 | 参数面板与[时间轴](../../../crates/zipzi-editor-core/src/timeline/editing.rs)能交替编辑同一键。验证空动作、导入键、Bezier、Frame Step、循环尾帧、淡化、事件顺序、回放和两次激活。最后一类迁完后去掉临时合并逻辑 |
| 5　验证完整新格式 | 全部数据已由目标模型持有。通过测试入口用正式 Project、SDK、Runtime 和 Editor 打开历史文件，在副本上保存新格式，再走正常打开流程。先交付读取能力 | 下文的版本矩阵、工具回归和故障测试通过。新格式文件直接还原图，即使测试禁用历史解码器也能编辑、保存和重开。默认写入仍为 v48，新格式输入始终按新格式写出 |
| 6　切换默认保存 | 单独切换新建和历史工程的保存策略，再开放 v48 无法表达的共享定义与独立复制命令。使用现有会话和编辑入口 | 用发布配置从旧工程完成首次升级，从新工程修改共享曲线再重开。确认 Editor、Python Local、Connected 和 SDK 都能继续读写。演练回退 |
| 7　清理 | 移除临时 v48 写出投影、失去调用者的转换和重复算法。历史读取留在 Project。保留 SDK 所需的领域视图和外部格式适配 | 正常测试入口保持可编译且行为覆盖未减少。旧工程升级测试和新格式独立往返测试仍通过。清理可单独撤回 |

### 阶段 2 到 4 的临时保存策略

阶段 2 到 4 的生产命令维持 v48 语义。以阶段 3 中途的一次建网为例，普通形态已迁入函数，差分和 Glue 仍由旧记录持有。一次 Draft 同时改场景顶点、函数里的形态、原差分行和 Glue 端点。任何一步失败都丢弃这次候选，成功后一次撤销就能恢复四处数据。

保存时由 [Project 编码器](../../../crates/zipzi-project/tests/support/v48/encode.rs)按需生成 v48 的 MeshBinding，差分和 Glue 继续写原字段。重开时从 MeshBinding 恢复网格函数、调用和应用项。过渡期新生成的内部 ID 由原记录种类、所属 ID 和局部 ID 稳定派生。每帧播放、拖动和撤销直接使用当前快照。

**v48 只能写出可无损往返的内容。** 过渡期间解除绑定沿用原删除语义。保留脱离绑定的独立定义、跨动作共享曲线等新能力先用 v53 测试。若写出检查发现无法表示的关系，必须在替换文件前报错。该批改动缩小范围或留到新格式就绪后合入，不能静默复制共享数据、丢弃定义或写出混合格式。

## 工程升级和回退

沿用 `.zipzi` ZIP 容器 v1、资源路径、哈希、预览和原子发布机制。只升级文档版本。**v53**，避开旧实验分支涉及的 v49–52。所有 Function 阶段共用最终布局。下文的阶段与构建记录仅用于追溯开发过程。

| 输入 | 打开 | 保存与另存 |
| --- | --- | --- |
| 受支持的 v22–39、v41–48 | 沿用历史解码及修正规则，转换成定义、调用、实例和场景，校验完成再发布 | v53 |
| v25–37 含旧式骨骼附件记录 | 保留原有拒绝规则，空表按历史规则处理 | 不写入 |
| v53 | 直接解码图、实例和场景，拒绝重复存放的旧采样字段 | v53 |
| v40、未支持的实验版本和未知版本 | 明确报告不支持。已识别版本的损坏数据按该版本报错 | 不尝试其他布局 |

[版本分派](../../../crates/zipzi-project/src/codec/state_decode.rs)和[解码预算](../../../crates/zipzi-project/src/archive/decode_workspace.rs)把历史上界固定为 48，给 v53 单独分支，避免将中间版本误判为可读。用冻结的旧文件测试历史读取，避免从新格式改个版本号来模拟旧工程。

- **打开。** 只在内存中迁移，原件不变，无 Undo 步。沿用 [SDK 的保存基线](../../../crates/zipzi-sdk/src/authoring/project.rs)，单独记录来源版本和是否待升级。单纯打开再关闭无需保存，用户显式保存时即使未编辑也完成升级。
- **首次写入。** 编辑器说明升级后旧版无法读取，提供另存副本。SDK 和脚本可获知目标版本。沿用资源快照、目标指纹、取消和原子替换，发布成功才更新路径、已保存标记和格式状态。发布前取消、资源失败、外部改写或磁盘错误均保留原件和重试能力。发布后的持久性警告沿用已有语义。
- **回退。** 旧程序使用未升级的原件或副本。分支内早期写出的同名 v53 缺少目录或阶段注册，按损坏布局拒绝，不尝试补全。

## 验收时实际做什么

以下用例从原产品入口执行。按阶段补到现有测试组，工程往返同时检查源记录和求值结果。

1. **近邻样本。** 在 [ordinary_binding](../../../crates/zipzi-editor-core/tests/cases/ordinary_binding.rs) 中建立范围 0 到 1、精度 7 的 Part 参数，插入 `0.0000005`。预览精确设到新点，执行 `PartDrawOrder(12)`。基线的[属性读取](../../../crates/zipzi-editor-core/src/document/properties/read.rs)与[命令](../../../crates/zipzi-editor-core/src/authoring/ordinary_binding.rs)各自扫描，曾得到 `[12, 0, 0]`。两处应定位同一 ID，结果为 `[0, 12, 0]`。两近邻之间的非精确值不能按遍历顺序写入。
2. **带绑定的建网。** 用[现有矩形工程](../../../crates/zipzi-editor-core/tests/cases/mesh_generation.rs)从菜单进入面板并预览。4×3 拒绝且无历史，4×4 得到 25 个顶点，撤销回 4 个。重做并重开后，普通形态中心为 `(138, 133)`，差分为 `(2, 3)`，Glue 端点仍引用顶点 0。另测共享差分表插点、一个使用者锁定时整体回滚，以及独立复制只改选中分支。
3. **眨眼与共享曲线。** Blink 在 0 到 1 秒内从 0 线性变到 1，眼皮不透明度从 1 降到 0，先关闭其他贡献。建模时将 EyeOpen 拖到 0.5，显式插点后把不透明度改成 0.2。动画时在 0.5 秒从面板打键，再从时间轴把同一个键改成 1，眼皮显示 0。撤销改键恢复 0.2，形态仍在。另测首次打键不补零时刻键，淡化不改原始键值。共享版本重开后改 Blink，两个动作同步。选择让 Happy 独立并改键，只有 Happy 改变，一次撤销恢复共享和原值。
4. **工程与客户端。** [原生兼容性测试](../../../crates/zipzi-project/tests/native_compatibility.rs)按支持版本逐一执行打开、保存当前格式、重开，再次保存重开。核对身份、共享、顺序、原始键、几何、资源和诊断，覆盖拒绝及写入失败。对照 Spine、Cubism、PSD 和动作导入导出。外部格式无法表达共享时，在导出边界说明损失，原工程保留引用。

切换前按基线清单复查纹理替换、手工和自动建网、权重画笔、Glue、Pose、物理、层级、复制粘贴、动作库、播放与观察。检查菜单、快捷键、面板、画布的可用性和实际结果。连续输入按 [UI 性能参考](../../references/ui-performance.md)检查开始、连续移动、释放、取消和撤销。每次移动都要更新候选、呈现结果和相关控件，避免重建无关投影或通知整个编辑器。记录基线和迁移后的工作量，缺少实机或资产的项目单列为未验证。

### 本次迁移的验证结果

在 macOS 上完成 SDK 和 Editor 全目标编译检查，Editor 启用 `test-support`。回归测试中 SDK 通过 1,847 项，Editor 通过 1,924 项。以下专项检查与回归组有重叠。

- 发布配置的 [v53 工程测试](../../../crates/zipzi-project/tests/function_native.rs)通过 8 项，覆盖 26 个历史版本、共享曲线、未引用定义和自定义端口身份。另用 `1f1758c1` 实际执行了跨版本回退。
- [动作预览](../../../crates/zipzi-animation/tests/motion_preview/pose_and_tracks.rs)验证同一动作错开 0.125 秒激活两次，事件分别在两个播放进度经过 0.75 秒时触发。重置后整张图保持原样。
- UI 性能组通过 95 项，另两项 GPU 导出用例单独通过。[独立复制并改值](../../../crates/zipzi-editor/headless_tests/ui_performance/animation_pose.rs)覆盖连续移动、局部刷新、取消、提交和撤销。原生窗口与 Editor 验收通过 45 项，另测了 heijiao 的 PSD 导入、保存重开和 Metal 裁剪。
- [Mao 往返对照](../../../crates/zipzi-editor-core/tests/cases/transfer_roundtrip/mod.rs)从工程版和运行时包分别开始，每条路径最多两轮。8 次实际执行的原生保存重开均保留完整图、采样行为和顶点，源文件哈希未变。两项 Mao 网格属性选中和重访测试也通过。
- 外部格式转换有损。混合路径相对初始工程的最大顶点偏移为 0.00098416 px。原始运行时包包含 14 条未解析参数引用和 2 条未解析部件引用，3 条路径在向 Cubism 写出时因不支持的目标等诊断中止。对照测试保留每次导入的诊断，严格检查每个原生步骤。
- Runtime、Python Local、Connected、安装版客户端连接真实 Editor、类型及生成一致性检查通过。未在 Windows 上运行本轮验收。

### 验证入口

日常按改动选择最小一组，新增测试放回原测试入口。下面是实施时的起点，结果随对应改动记录。

```sh
cargo test --locked -p zipzi-core --lib state::character_input::
cargo test --locked -p zipzi-project --test function_bindings
./tools/test-sdk.sh fast binding_authoring::conversions::parameter_range::
./tools/test-editor.sh fast parameter_creation::
./tools/test-editor.sh fast ordinary_binding::
./tools/test-editor.sh fast mesh_generation::
./tools/test-editor.sh fast timeline::
./tools/test-editor.sh ui headless_tests::ui_performance
cargo test --locked -p zipzi-project --test native_compatibility
cargo test --release --locked -p zipzi-project --test function_native
cargo test --locked -p zipzi-sdk --test authoring sharing_is_explicit
cargo test --locked -p zipzi-animation --test motion_preview overlapping_activations
./tools/test-editor.sh ui -- properties::timeline_tests independent_curve_drag

# 需要本地 Mao 素材。报告写入 target/mao-roundtrip-<时间戳>。
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_ROUNDTRIP_ROUNDS=2 cargo test --release --locked -p zipzi-editor-core --test acceptance transfer_roundtrip:: -- --include-ignored --nocapture
```

切换默认格式前，按[仓库测试说明](../../../tools/README.md#test-coverage)验证两域的全部编译目标，包括 Editor 的 `test-support`，再跑 SDK 和 Editor 回归、Runtime、Python Local 与 Connected、真实 Editor 宿主及原生窗口验收。涉及协议的改动同步验证 Contract、Runtime 分派、客户端生成和类型检查。任何一个原有工具在新数据上缺少入口，或正常测试目标因迁移无法编译，都应先修复再切换。
