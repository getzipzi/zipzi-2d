# Function Grid · 统一容器与结构编辑

2026-12-17 · 已实施 · 设计基线 `codex/function` 的 `a768e1bef` · 未发布的原生工程 v53 使用统一表结构

**七类 Grid 共用格点定位、轴变更和新旧格点映射。** Mesh、Part、Warp、Rotation、Bone、Glue 和 Scalar 各自决定如何解释这些值，以及怎样把结果写回所属对象。

[统一容器](../../../crates/zipzi-contract/src/function/grid.rs)保留七个 `FunctionDef` 标签、现有调用关系和专用编辑入口。[GridLayout](../../../crates/zipzi-core/src/function/layout.rs) 负责寻址。[GridEditPlan](../../../crates/zipzi-core/src/model_validation/conversion/grid_plan.rs) 为形态网格和标量表规划换轴、插点、移点和删点。

本方案承接 [v4 的 Grid 设计](function-v4.md)，与 [Function v5 的封装和属性驱动](function-v5.md) 分开交付。Grid 只处理已确定的输入坐标，不改变端口传值、调用调度、未激活结果的传播或可提取范围。

## 用一张表验收

打开 [grid-v53.zipzi](../../../fixtures/function/scalar/grid-v53.zipzi)。定义 `eye-weight` 的两个轴分别由 AngleX 和 AngleY 驱动，端点都是 −30 和 30。以下用 X+、Y− 表示原工程中对应的样本 ID。表内槽位从 0 开始，首个有效轴变化最快。第一行是现状，后续各行是实施后的预期结果。

| 在同一份草稿中依次操作 | 有效轴与格数 | 按存储顺序列出的权重 | 原地址 X+、Y− 的槽位 |
| --- | --- | --- | ---: |
| 打开原表 | X × Y，2 × 2 | 0, 0.2, 0.6, 0.8 | 1 |
| 在 X 插入 0 | X × Y，3 × 2 | 0, 0.1, 0.2 / 0.6, 0.7, 0.8 | 2 |
| 在 Y 插入 0 | X × Y，3 × 3 | 0, 0.1, 0.2 / 0.3, 0.4, 0.5 / 0.6, 0.7, 0.8 | 2 |
| 将 Y 调到 X 前面 | Y × X，3 × 3 | 0, 0.3, 0.6 / 0.1, 0.4, 0.7 / 0.2, 0.5, 0.8 | 6 |

斜线分隔慢轴上的切片。前三次结构变更都保留原地址的值 0.2。中心权重始终为 0.4，Joy 与 EyeOpen 输入都为 1 时，EyeOpen 仍为 0.92，Cheek 为 0.4。整批确认后一次撤销回到四个原格点，重做并保存重开后再用原地址命中槽位 6。

再把 X 的中间样本从 0 移到 10，中心格的值 0.4 随样本 ID 移到 (10, 0)。此时 (0, 0) 的权重应为 0.375。删除这个中间样本后，含该 ID 的地址失效，原四角仍可读。这个例子能发现把槽位当身份、只插入一个格点、换轴只换标题、移动时误做重采样四类错误。

## 基线与改动范围

| 位置 | 基线行为 | 计划 |
| --- | --- | --- |
| [定义](../../../crates/zipzi-contract/src/function.rs) | 五种载荷用 `OrdinaryGrid<K>`，Mesh 多出顶点布局，Scalar 使用 `cells` 和单位 | 三种定义都持有 `Grid<R>`，输出元数据留在外层 |
| [端口检查](../../../crates/zipzi-core/src/function.rs)与[格点校验](../../../crates/zipzi-core/src/evaluation/function_grid.rs) | 七类共用 Control 轴检查、`validate_cells` 和 `GridPoint::resolve_slot`。可变访问 `resolve_mut` 仅返回 Mesh 行 | 抽出可借用的布局和按类型访问行的接口，去掉 Mesh 专用寻址 |
| [播放选择](../../../crates/zipzi-core/src/evaluation/selection.rs) | 普通直接采样与预编译采样共用 `select_grid`。Scalar 自己查区间，三条路径都用 `expand_grid` | 保留现有权重展开和查区间规则，复用布局提供的有效轴顺序 |
| [普通转换](../../../crates/zipzi-core/src/model_validation/conversion/lattice.rs)与[标量插点](../../../crates/zipzi-core/src/evaluation/function_grid.rs) | `Lattice::convert` 依赖绑定和参数。标量单独算步长、分块插入整片。两处各自处理旧行与新行 | 合并轴变更、尺寸检查和新旧行对应关系。参数约束、数值精度和载荷插值留给调用方 |
| [单格写入](../../../crates/zipzi-core/src/state/authoring.rs)、[时间轴](../../../crates/zipzi-editor-core/src/authoring/grid_cell.rs)与[权重菜单](../../../crates/zipzi-editor/src/panels/timeline/weight_grid.rs) | 有些入口遍历行匹配样本，有些自行算下标、扩容数量 | 用同一布局解析地址，同一计划提供预览和提交依据 |

**范围以完整的笛卡尔积为界。** [Delta](../../../crates/zipzi-core/src/function/weights.rs) 按共享采样表、中性样本和约束计算增量，继续独立。[Offscreen](../../../crates/zipzi-core/src/state/shape_functions.rs) 使用 Part 的行映射，可以多格指向同一行或指向中性外观。它跟随 Part 的转换，不增加独立轴。Warp 控制点的行列和 Mesh 生成工具的网格尺寸也不属于这里的输入轴。

## 容器与所有权

以下为目标内存结构示意。沿用现有行类型，每行只保存一份样本 ID。

```rust
struct Grid<R> {
    axes: Vec<GridAxis>,
    rows: Vec<R>,
}

struct OrdinaryGrid<R> {
    output_id: String,
    table: Grid<R>,
}

struct MeshGrid {
    output_id: String,
    vertex_ids: Vec<VertexId>,
    table: Grid<MeshKeyform>,
}

struct ScalarGrid {
    unit: Unit,
    table: Grid<ScalarCell>,
}
```

`R` 是已有的 `MeshKeyform`、`PartKeyform`、`WarpKeyform`、`RotationKeyform`、`BoneKeyform`、`GlueKeyform` 或 `ScalarCell`。它们已经有 `samples`。额外套一层 `GridCell<R>` 会产生两份坐标，拆掉原行的坐标又会牵动绑定、导入和 SDK。保留行类型也让 [SceneSamples](../../../crates/zipzi-core/src/types.rs) 和 Mesh 求值继续直接借用整段行数据。

| 层 | 持有的数据或职责 |
| --- | --- |
| Contract | `Grid<R>`、`GridAxis`、行类型与七个定义标签。Scalar 的输出端口固定为 `value`。不引入 Core、场景或会话依赖 |
| Core 的布局与寻址 | 借用轴和行。按 ID 定位，检查顺序，按槽位生成坐标。行只需暴露样本 ID、构造新行时设置坐标，以及检查是否混入导入用的数值键 |
| Core 的编辑计划 | 从旧布局和一次结构操作得到目标轴、尺寸、行来源及成本。只处理坐标与来源关系，不复制顶点或控制器 |
| 各载荷与宿主 | 根据行来源复制或插值，检查输出、锁和依赖，发布源记录及相关对象。驱动参数仍在 Call，应用目标仍在 Application |
| SDK、Runtime、Editor | 解析编辑对象、传递命令、预览影响和提交一份历史。界面只做展示与输入转换 |

保留现有[形态源记录](../../../crates/zipzi-core/src/state/shape_functions.rs)、[Mesh 源记录](../../../crates/zipzi-core/src/state/mesh_functions.rs)、[Glue 源记录](../../../crates/zipzi-core/src/state/glue_functions.rs)与[函数库接线](../../../crates/zipzi-core/src/state/function_data/wiring.rs)的所有权。普通绑定的 `BindingAxis` 含参数 ID 和派生数值键，函数定义的 `GridAxis` 只持有局部轴与样本。两者给布局提供借用视图。编辑器不得再保存一份可写网格，普通编辑也不能用整图替换绕过绑定命令。

## 统一寻址

稳定地址继续用 `GridPoint { function_id, output_id, samples }`，其中 `samples` 是轴 ID 到样本 ID 的映射。布局只负责映射与槽位之间的转换，外层先核对定义和输出。绑定命令从当前源记录取得身份，不能把绑定 ID、参数 ID 和轴 ID 混用。

1. 校验最多 16 根声明轴。轴和样本 ID 在表内唯一，样本坐标有限且严格递增。未分配轴可保留样本，不占行坐标。有效轴至少有一个样本。
2. 对有效轴按声明顺序计算步长。第一根步长为 1，后续步长等于前面各轴长度之积。槽位等于各轴样本序号乘步长之和。乘加均检查溢出。无有效轴时存储行数为 0。
3. 从地址解析行时，拒绝缺轴、多轴、错轴、删掉的样本以及输出不符。检查命中行记录的 ID 序列与当前轴顺序一致。反向枚举、存储校验、界面坐标标签和结构转换共用这套规则。
4. 插点、移动、换轴后重新解析稳定地址。新增或移除有效轴会改变地址维度，旧地址须由编辑计划明确补齐或降维。过期的 UI 回调始终拒绝提交，即使该地址仍存在。

把 `GridPoint::resolve_mut` 的调用方改为先选择具体类型的表，再通过同一个地址解析器取得类型明确的行。单格编辑只允许改载荷。结构变化必须走计划。[草稿规范化](../../../crates/zipzi-core/src/state/validation.rs)允许同一批先替换绑定，再改格点或转换结构。编辑前只规范化本次读取的 Mesh、场景或 Glue 源记录，检查[数值键与样本 ID](../../../crates/zipzi-core/src/model_validation/binding_coordinates.rs)是否矛盾，按样本恢复行序。步长和降维区间只取稳定样本。已验证的载荷编辑可以直接复用布局。已冻结定义中的行仍要求样本顺序正确，不能靠重排修复损坏的文件。

## 采样与结构转换

**共享布局，分开查区间和混合载荷。** 三种情形对同一坐标有不同要求。

| 情形 | 区间与边界 | 必须保留的结果 |
| --- | --- | --- |
| 普通形态播放 | 按参数精度调用 [find_key_segment](../../../crates/zipzi-core/src/keyforms.rs)，保留吸附和越界状态 | 直接与预编译选择的槽位、权重顺序和启用状态相同。可写位置仍需唯一命中已存样本 |
| Scalar 播放 | 精确比较坐标，按现有 f64 差值计算比例，继续用 `expand_grid` 展开 | 归一化累加，保留极近样本、极大有限值和常量表。无有效轴或越界时返回未激活 |
| 结构转换 | 先按 ID 匹配。只有新坐标或显式降维才在旧表上做无吸附插值 | 普通转换延续现有 f32 运算及端点规则。标量插点保持 f64 比例和差值插值，最后转为 f32 |

例如 X 和 Y 都恰好落在两个样本之间时，播放可能需要四个旧格点。只向 X 插一次样本时，每个新增行的 Y 已确定，只需两个旧格点。不能用播放时的吸附替代插点，否则新增切片可能误复制最近的旧切片。

普通网格继续通过[预编译布局](../../../crates/zipzi-core/src/evaluation/prepared.rs)按实际参数槽位和键序列共享选择。保留[单次 Mesh 调用的坐标覆盖](../../../crates/zipzi-core/src/evaluation/meshes.rs)。Scalar 仍使用本次调用的实参和工作区。相同定义在两个调用处可以有不同实参，禁止仅按定义 ID 缓存采样结果。

## 一份结构编辑计划

将 [Lattice](../../../crates/zipzi-core/src/model_validation/conversion/lattice.rs) 的轴变更与行来源计算提取到 Core 的 `GridEditPlan`。普通绑定和标量定义在入口处分别校验自己能接受的操作，再交给同一个规划器。标量轴可以接常量或其他调用的输出，不需要为它伪造一个角色参数。

```text
普通绑定命令 → 校验目标、参数域、锁和降维方式 ─┐
标量定义命令 → 校验单位、端口和调用位置 ───────┴→ GridEditPlan
                                                       ↓
                     同一份 Draft 内生成候选，校验受影响记录与调用图
                                                       ↓
                                     预览 → 确认发布一次 / 取消丢弃
```

### 计划如何生成

1. **先计算目标布局。** 一次操作只改变一个采样维度，或重排全部轴。建立按轴 ID 匹配的旧、新位置和每轴样本索引。先算行数、受影响切片和工作量，再分配行数据。预览和提交使用相同的目标轴及预分配的样本 ID。
2. **按目标顺序枚举行来源。** 对未变维度只按样本 ID 查原序号。每个目标行的来源只有三种，取宿主基础值、复制一个旧行、用相邻两个旧行插值。插值记录两个旧槽位和坐标区间，由对应精度策略算比例。旧槽位只在这次计划中有效。
3. **同一步只读原表。** 先算出新切片，再移动可复用的旧行。每行按新轴序写一次样本 ID。移动样本与换轴直接搬移载荷，避免对原值反复插值。多步批处理在同一 Draft 中顺序执行，后一步读取前一步完整的候选表。
4. **校验并发布。** 普通转换继续输出 [ConversionReport](../../../crates/zipzi-core/src/model_validation/conversion/ordinary.rs) 的地址、来源权重、损失与保证。连同依赖对象完成校验后一次发布。任一步失败、取消或版本过期都丢弃整批候选，原表、ID、接线和历史不变。

计划按轴保存映射，按需遍历行来源。Part、Offscreen 和报告复用同一计划。避免为每格再分配一份样本字符串列表和权重向量。标量插点只为新切片构造新行。移除 `lattice::selection` 时，同时把[差分转换的单轴调用](../../../crates/zipzi-core/src/model_validation/conversion/deltas.rs)改用同一无吸附区间计算，继续由差分层跳过中性样本。

### 操作与边界

| 操作 | 公共规则 | 普通绑定 | Scalar 首批 |
| --- | --- | --- | --- |
| 换轴 | 全部轴 ID 必须恰好出现一次，含未分配轴。按新顺序重排行和行内 ID | 保持轴与参数的关系 | 调用实参按端口 ID 保持原值 |
| 插点 | 新 ID 唯一，坐标有限且不重复，在有效轴上新增完整切片 | 保留参数域内向两端扩展及已有待分配轴编辑规则 | 仅允许在有效轴的两个已有样本之间插入 |
| 移点 | 保留 ID 和切片载荷，按坐标重新排序，拒绝重合 | 遵守参数范围 | 复查所有调用的输入域与常量，预览采样范围变化 |
| 删点 | 删除整个切片，保留其余 ID。禁止删掉有效轴最后一个样本 | 需要去掉维度时走显式降维 | 允许剩一个样本。缩小有效范围可能使部分调用未激活 |
| 新增、移除、指派轴 | 明确新维度取值来源或旧维度的切片位置 | 保留 `AddAxis`、`RemoveAxis`、`SetParameter`、`RemapParameter` 及各自策略 | 首批只在创建时声明轴。修改端口集合须同时更新所有调用，另行开放 |

**零有效轴要分别计算存储与转换。** 普通表新增首个有效轴时读取目标当时的基础值。移除最后一个有效轴时，用指定切片或重采样坐标得到一个临时结果，写回基础值，表内最终存零行。保留“没有 Glue 绑定”和“已建空绑定”的区别。Scalar 没有宿主基础值，空表返回未激活，不能合成值为 0 的格点。

**容量与取消。** 有效维度乘积、行大小和临时工作量用检查过的整数运算。普通转换延续 [ConversionLimits](../../../crates/zipzi-core/src/model_validation/conversion/limits.rs) 和报告预算，默认上限为 65,536 个组合与 64 MiB 工作区。Scalar 延续 65,536 格的定义限制。转换预算不作为已有工程的读取上限。长操作在行生成、依赖更新和发布前检查[取消状态](../../../crates/zipzi-core/src/model_validation/conversion/control.rs)。

### 各类载荷仍负责什么

| 载荷 | 必须单独保留和验证的行为 |
| --- | --- |
| Mesh | 顶点 ID 和顺序、局部坐标、外观、可选绘制顺序。相同顶点数但身份不同的布局不能混用 |
| Part | 绘制顺序与 Offscreen 映射同时更新。复制行保留共享索引和中性项，插值行按原外观规则重建 |
| Warp | 控制点、外观与 Bézier 控制器。控制器缺失状态或拓扑不相容时拒绝插值 |
| Rotation | 原点、角度、缩放、反射和外观。反射状态跨段变化且需要插值时拒绝整次转换 |
| Bone | 沿用局部姿势各通道的精度、有限值检查和 Setup 写回规则 |
| Glue | 只修改强度表和必要的基础强度，端点与顶点对保持不变 |
| Scalar | Control、Ratio、Weight 输出均有限，只有 Weight 额外限制在 [0, 1]。修改共享定义时所有引用使用新表 |

## 命令、预览与编辑器

保留两个写入所有者。普通绑定由 [BindingGridEdit](../../../crates/zipzi-contract/src/document/binding_reparent.rs) 和 [GridOperation](../../../crates/zipzi-contract/src/document/binding_grids.rs) 处理。标量定义由 [FunctionEdit](../../../crates/zipzi-contract/src/function/edit.rs) 处理，保留创建、按 ID 改格和插点，新增 `ReorderScalarAxes`、`MoveScalarSample`、`DeleteScalarSample`。这些命令只表达目标与意图，进入 Core 后共用对应的布局操作。禁止另写一套标量重排、移动或删除循环。

- **共享源。** 编辑定义前列出受影响的调用位置，包括未挂到当前角色的引用。改一处调用的实参仍走接线命令。移动或删除端点后若某个常量实参不再合法，报出该调用与端口，整批拒绝。运行时计算出的坐标超界则沿用未激活语义。已提取的 Mesh 保留[投影接线检查](../../../crates/zipzi-core/src/state/function_data/sync.rs)。
- **形态切片。** [参数轴视图](../../../crates/zipzi-editor-core/src/timeline/function_view.rs)按当前切片请求缺失的轴点，在确认前展示旧尺寸、新尺寸和新增格数。多轴补点后重新按 ID 定位交点，再写指定字段。保留当前 Mesh 行、画布与只读预览权限。
- **权重表。** 在[现有菜单](../../../crates/zipzi-editor/src/panels/timeline/weight_grid.rs)选轴、选样本，给出换轴、移动和删除操作。预览列出坐标范围、受影响切片和共享引用。小表格点与大表序号输入都通过同一个布局生成稳定地址。第一批沿用离散确认操作。
- **事务。** 预览绑定文档、版本、源定义、调用路径与选择上下文。权重预览和形态单格编辑共用 `ParameterTimelineSource`。对象选择的顺序、成员或主对象改变时更新选择版本，即使切回原对象也拒绝旧回调。无变化不产生历史。取消不消耗文档中的样本身份。重做恢复原 ID。普通单格载荷改动保留[已有布局复用](../../../crates/zipzi-core/src/state/frame_payload.rs)，结构改动重新验证受影响布局。

本轮不扩展所有场景类型的时间轴行，也不增加通用形态提取命令。以后接入 Part 或 Bone 行时，界面只需提供目标、切片和字段编辑器，格点地址与扩容预览直接使用本方案的接口。

## 文件与接口边界

这条分支的 [v53 原生格式](../../../crates/zipzi-project/FORMAT.md) 尚未发布。七种定义直接序列化 [`Grid<R>`](../../../crates/zipzi-contract/src/function/grid.rs)，统一在 `table.axes` 中保存声明轴，在 `table.rows` 中按首个有效轴变化最快的顺序保存行。输出元数据留在定义上。

| 定义 | 外层字段 |
| --- | --- |
| Part、Warp、Rotation、Bone、Glue | `kind`、`output_id`、`table` |
| Mesh | `kind`、`output_id`、`vertex_ids`、`table` |
| Scalar | `kind`、`unit`、`table` |

只读写这一种 v53 布局。仓库中含网格的 15 个样例已同步更新。旧扁平草稿、混合布局、未知字段、损坏坐标、错误行数和非法载荷都要拒绝，含暂未调用的定义。历史读取范围为 v22–39、v41–48，沿用 v25–37 旧骨架附件例外。现有外部格式的导入、可表达性检查和无损导出规则继续生效。

[标量创建命令](../../../crates/zipzi-contract/src/function/edit.rs)使用独立的 `input::ScalarGrid`，沿用 `unit / axes / cells` 公开字段。Core 取得命令所有权后把轴和行移入表中。[Runtime 查询](../../../crates/zipzi-runtime/src/query/functions.rs)借用表中的轴与行，继续返回普通网格的 `axes / keyforms` 和标量网格的 `axes / cells`。查询字段由 SDK 接口决定，文件读写只依赖定义类型。

## 分阶段实施

| 顺序 | 可独立合入的改动 | 完成条件 |
| --- | --- | --- |
| 0　固定基线 | 扩展现有[六类寻址测试](../../../crates/zipzi-core/src/evaluation/function_grid.rs)，加入 Scalar、非等长轴、未分配轴、单样本轴和零有效轴。记录原工程、求值和转换结果 | 七类都经过真实的校验和取样入口，能分别发现寻址、精度、载荷和文件布局退化 |
| 1　统一布局 | 先让三种现有存储借用同一布局。接入校验、地址、单格读写、坐标展示和预览计数 | 去掉 Mesh 专用可变寻址和 UI 自行计算的槽位。换轴、删点、过期回调和歧义坐标测试通过 |
| 2　统一结构转换 | 提取 `GridEditPlan`，接通普通绑定、`PreparedMeshGrid` 和标量插点。同步处理 Part 映射、转换报告和差分调用方 | 原有命令的数值和拒绝条件一致。删除单独的标量切片算法和重复的普通行来源计算。取消、超限和撤销测试通过 |
| 3　统一容器 | 同批切换定义、源记录、图的收集与恢复、求值借用、计量、序列化及调用方 | 七类定义与 v53 样例统一为 `table.axes / table.rows`，公开命令和查询字段不变，历史工程保存重开通过 |
| 4　开放标量结构编辑 | 三项新命令同步进入 Rust、Runtime、Python 和权重菜单。展示对共享定义及采样范围的影响 | 从实际菜单及 SDK 完成开篇操作，确认、取消、撤销、重做、重开和过期提交行为一致 |

**第 3 阶段完成即可验收底层统一。** 第 4 阶段属于作者能力扩展，可以单独安排。每一阶段都应能打开和保存同一份工程，出现回归时按阶段撤回改动。

### 必须补的对照

- **地址与行序**　在 2 × 3 × 4 的三根有效轴之间插入一根未分配轴。穷举格点与有效轴排列，检查地址到槽位再回到地址。换轴后逆置应恢复原表。缺样本、跨轴引用、重复 ID、重复坐标和错序行必须被拒绝。
- **数值与状态**　保留[标量四角、中心与越界](../../../crates/zipzi-core/src/function/program_tests/scalar_ops.rs)和普通播放精度用例。补充相邻可表示的 f32 样本、接近 f32 上限的常量表、单样本、待分配轴。复制的原载荷按位比较，插值沿用现有运算顺序，开篇小数示例按绝对误差 1e-6 验收。
- **失败原子性**　同批第二次插点超限、转换中途取消、锁定 Offscreen、反射变化、Bézier 布局冲突、另一个调用的常量失效。逐项核对原图、依赖、历史和版本均未改变。
- **文件往返**　按[逐版本测试](../../../crates/zipzi-project/tests/function_native.rs)和[全部 Function 样例](../../../crates/zipzi-project/tests/function_native/stages.rs)打开、另存 v53、重开两次。额外检查原始 JSON 字段集合和行序，构造七类齐全的工程以及损坏的未调用定义。只用新读写器相互验证会漏掉字段同时改名的错误。
- **成本**　在相同机器与构建配置对照编辑前后。补测大 Mesh 换轴、Scalar 从 255 × 256 扩到 256 × 256、再插一点被拒绝。记录耗时、峰值临时内存、旧行复制数和新增行数。确认稳态采样无新增分配，准备场景网格不会构造完整绑定视图。

### 实施与验收记录

本次实现基于 `b2f1f22d9`。在权重来源菜单中插入 X 轴样本，选择“继续编辑”，插入 Y 轴样本，再选择“继续编辑”将 Y 轴前移。确认前预览读取候选表，取消会丢弃全部操作。移动和删除按当前轴从 1 开始选择样本，例如输入 `2 = 10` 将第二个样本移到 10。预览会显示原坐标、范围变化、受影响格数和调用位置。

- [菜单测试](../../../crates/zipzi-editor/headless_tests/ui_performance/function.rs)覆盖连续编辑、整批取消、确认与撤销重做。[SDK 测试](../../../crates/zipzi-sdk/tests/function_properties.rs)另核对槽位 1 → 2 → 2 → 6、重开后命中原地址、移动后的中心权重 0.375、删除后的失效地址和未激活调用的常量冲突。
- [文件测试](../../../crates/zipzi-project/tests/function_native.rs)在原始 v53 数据中加入未调用定义，检查七类字段和行序，拒绝扁平布局、混合布局或行错序的工程。
- [成本测试](../../../crates/zipzi-project/tests/function_costs.rs)在插值和搬移两段分别中途取消，并验证超限的第二次插点不会发布第一步。

[绑定测试](../../../crates/zipzi-sdk/tests/binding_authoring/stable_domains/target_grids.rs)还检查了锁定 Offscreen、混合 Bézier 控制器有无、控制器密度不同这三种失败情形。每次都比较操作前后的函数数据、历史和版本。

[Core 用例](../../../crates/zipzi-core/src/state/frame_payload_tests.rs)覆盖未排好序的 Mesh 和场景记录、数值键降维及冲突输入。[SDK 同批用例](../../../crates/zipzi-sdk/tests/binding_authoring/stable_domains/target_grids.rs)覆盖反序列化 Glue 后立即换轴、仅含数值键时降维及撤销。[编辑器用例](../../../crates/zipzi-editor-core/tests/cases/function_timeline.rs)覆盖追加选择、主对象不变和切回原选择。权重菜单另测非 Mesh 选择变更。

#### 成本对照

同机使用 Rust 1.100.1、Release、单测试线程。基线取改动前的一次记录，完成后停止并发构建再取五次运行的中位数。分配统计与计时分开，峰值为测试线程分配字节减去释放字节的最大增量，包含新结果。单次基线只用于对照，不设耗时门槛。

| 操作 | 基线耗时 | 实施后耗时 | 峰值字节，基线 → 实施后 | 行处理 |
| --- | ---: | ---: | ---: | --- |
| 48 × 48 Mesh 换轴 | 2.069 ms | 0.166 ms | 1,248,924 → 729,068 | 借用旧表，复制 2,304 份载荷，插值 0 行 |
| 255 × 256 Scalar 插点到 256 × 256 | 11.184 ms | 12.067 ms | 22,212,386 → 22,262,354 | 计划搬移 65,280 行，复制 0 行，仅插值 256 行 |

Mesh 分配次数由 32,711 降到 9,341。Scalar 的整次测试还包含草稿、函数图快照和校验，峰值增加 49,968 字节。再次插入返回 `RESOURCE_LIMIT`。使用开篇工程预热后，稳态播放单帧分配次数为 0。

修复草稿规范化与选择校验、统一 v53 表结构后，同机 Release 单线程再跑五次。Mesh 换轴耗时中位数 0.191 ms，Scalar 扩容 11.540 ms，峰值字节与上表实施后数据一致，预热后每帧仍为零分配。Mesh 用例测量已准备好的表换轴，不包含导入草稿的规范化和编辑器提交。

### 聚焦测试入口

以下命令覆盖布局、原生读写、命令、编辑器和成本对照。

```sh
# 布局、选择、单格写入与结构转换
cargo test --locked -p zipzi-core --lib -- grid evaluation::selection:: state::frame_payload::tests
cargo test --locked -p zipzi-sdk --test authoring -- binding_authoring::stable_domains:: binding_authoring::conversions::mesh_grid:: project_io::function_properties::scalar_grid

# 工程读写与文件边界
cargo test --locked -p zipzi-project --test function_bindings --test function_properties --test native_compatibility
cargo test --locked -p zipzi-project --test function_native -- grid every_supported_document_version all_function_fixtures frozen_projects

# 契约、生成客户端与编辑器
cargo test --locked -p zipzi-contract
uv run --locked python crates/zipzi-python/tools/generate.py --check
uv run --locked python tools/test_tools.py -p test_python_codegen.py
./tools/test-sdk.sh python
./tools/test-sdk.sh python-connected
./tools/test-editor.sh fast function_timeline::
./tools/test-editor.sh ui headless_tests::ui_performance::function::

# 播放成本，新增 Grid 案例后与同机基线比较
cargo test --locked --release -p zipzi-project --test function_costs -- --nocapture --test-threads=1
```
