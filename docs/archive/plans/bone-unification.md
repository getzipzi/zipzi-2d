# 统一为 Bone，移除 Rotation Deformer

**第 0–4 批已完成。** [复验记录](bone-unification-verification.md)列出分阶段提交、实测结果、未测范围和复跑方法。

每个 Live2D Rotation Deformer 导入为一根初始骨长为 0 的可编辑 Bone。旧版工程中的 Rotation 按同一规则转换。Bone 和 Warp 沿用 Mesh 的属性级采样方式，各属性可以共享采样表，也可以独立采样。新建、历史工程、模型树、Parameter、Motion、Function、SDK 和播放都使用同一套对象和属性地址。只有 MOC3 等文件格式及旧版解码器认识源格式的 Rotation Deformer。下文保留原设计与验收标准，字段和测量结果以当前实现与复验记录为准。

[受限嵌套](#受限嵌套) · [文档与属性](#文档与属性) · [共享与独立采样](#共享与独立采样) · [Warp 属性](#warp-属性) · [求值顺序](#求值顺序) · [编辑与校验](#编辑与校验) · [文件边界](#文件边界) · [实施顺序](#实施顺序) · [验收矩阵](#验收矩阵)

## 为什么按祖先限制

[导入调研](live2d-rotation-bones.md)的 13 个文件中有 12 个含 Rotation。596 个节点中，28 个位于根，448 个直接挂在另一个 Rotation 下，120 个直接挂在 Warp 下。沿完整父链判断，**508 根骨骼需要等 Warp 求值，另 88 根可进入常规骨架**。只限制那 120 根会漏掉 388 根间接后代。253 个节点的路径上还出现了 Rotation → Warp → … → Rotation。

导入必须逐个保留节点和参数自由度。Haru 的 `B_CORE_09` 在 `ParamBodyUpper = 5` 时与两个端点支点的均值相差 0.539 模型单位。把世界坐标烘到原参数格点会破坏键间结果。保持每个节点的局部坐标和父级，每次以当前输入求值。

## 受限嵌套

对一根 Bone，从其**几何父级**走到根，途中存在任意 Warp 就受限。Part、树的显示位置、模型来源、骨骼是否带权重均不参与判定。能力由拓扑推导，禁止用户手动切换或另存一个受限标志。移出最后一个 Warp 后重算能力。

| 操作 | 无 Warp 祖先 | 有 Warp 祖先 |
| --- | --- | --- |
| 设置姿势、移动支点、旋转、缩放、骨长和显示 | 支持 | 支持，直属 Warp 的支点用 Warp 参数坐标 |
| Parameter 联合关键形、Motion 直接骨轨、Function 写局部属性、BlendShape、外观 | 支持 | 支持，输入不能依赖本帧尚未求出的世界姿势 |
| 作为 Bone、Warp、Mesh 的几何父级，刚性跟随 | 支持 | 支持，后代 Bone 继续受限 |
| 作为 Mesh 顶点、Warp 晶格、路径控制点的影响骨 | 按现有规则 | 禁止，含手工、自动配权和已登记的零权重引用 |
| 参与 IK、变换约束、路径约束、骨骼物理、骨骼 Slider 或其他前段求解 | 按现有规则 | 禁止作为被解骨、目标、输入、链成员或间接数据源 |
| `MotionSpace` 分界、根骨表面锚定、依赖前段骨架的 Slot 与 Skin 绑定 | 沿用原有前置条件 | 禁止新增这类求解依赖，普通 Mesh 的显隐和外观照常 |
| 读取最终世界姿势、拾取、挂点、观察和渲染 | 支持 | 支持，均在本帧几何求值后读取 |

```text
普通骨 A ──权重──▶ Warp W ──几何父子──▶ Bone B ──▶ Bone C ──▶ Mesh M
普通骨 D ──权重───────────────────────────────────────────▶ Mesh M
```

- W 可以由 A 蒙皮。B、C 可打键和带动子物体，M 可以继续由 D 蒙皮。B 或 C 给 W、M 或场景中另一个对象配权一律拒绝。即使个别组合没有环，也不引入第二次骨架求解。
- A 带动 W，W 带动 B，若 A 又用 B 作 IK 目标就产生回路。校验必须覆盖间接引用。参数物理写入普通参数再驱动 B 仍然成立。
- 不增加另一类骨骼、隐藏代理、逐帧回写、上一帧反馈或通用迭代求解。混合模型烘焙及 `.cmo3` 编辑器文件解析另案处理。

## 文档与属性

### 同一份姿势和层级

在 [Bone 与 BoneRecord](../../../crates/zipzi-contract/src/skeleton.rs)、[几何父级](../../../crates/zipzi-contract/src/model/parameters_transforms.rs)和[场景关键形](../../../crates/zipzi-contract/src/model/scene_keyforms_meshes.rs)一起变更契约。

1. **身份。** 保留稳定文档 ID、独立 runtime ID、名称、顺序、可选 Part、启用和初始形。[骨架装配](../../../crates/zipzi-core/src/state/bones.rs)改用骨 ID 索引判断存在性，避免把缺少 Part 的骨判成不存在。7 个无 Part 的样本不造临时 Part。426 条 Bone → Warp 边中有 187 条跨 Part，允许跨 Part 几何父级，维持 Slot、Skin 等各自的所属校验。
2. **父级。** Bone、Warp 和 Mesh 共用一个可空的有类型父引用，空值代表模型空间，非空值明确指向 Bone 或 Warp。移除并行维护的纯骨父 ID。Part 组织关系、绘制顺序和几何树独立。骨骼树从几何树投影，跨 Warp 处显示父级路径，不能把断点当作模型根。
3. **姿势。** 每骨只存一份 setup。求值时从 setup 开始，按属性合成当帧局部姿势。创作侧保留原点的 `f64` 精度，在求值边界检查有限值和转换范围。基准角独立于可打键角，局部实际角为两者之和。保留多圈数值、缩放单位、显式 X/Y 镜像位。等比编辑同时作用于两轴，不另存可写的 Scale 属性。镜像开关与有符号连续缩放独立。
4. **继承。** 在 `Inherit` 中增加“继承方向与等比缩放”语义供原 Rotation 链使用。普通骨、Spine 骨保留现有矩阵继承模式。继承模式决定数学规则，Warp 祖先决定能力，两者独立。新建直属 Warp 的 Bone 默认使用方向继承。普通骨的既有默认值不变。
5. **骨长。** Rotation 定义支点和方向，没有骨端。导入或转换时统一设 `Bone.length = 0`，不按子骨距离、后代 Mesh 包围盒或旧手柄长度推算。骨端与支点重合时，仍从局部姿势和父空间求出骨轴及子级变换。骨长只在转换时置零，之后可按普通 Bone 编辑。原生工程保存和重开保留用户设置的骨长，已有原生骨与 Spine 骨的长度保持原值。
6. **显示与重置。** 删除 Rotation 专用的手柄长度、参考缩放和显示角度偏移。旧手柄的 90° 显示偏移不写入骨轴、基准角或图标角度。保留姿势的实际缩放、缩放单位和坐标换算。沿用 Bone 的通用显示设置，显示颜色与渲染外观分开。保留原形、恢复原形和保持子级位置的编辑语义。

### 共享与独立采样

沿用 [Mesh 的属性系统](function-property-system.md#布局与独立输出列)。每个 Bone 或 Warp 都可以使用多张 [SampleTable](../../../crates/zipzi-contract/src/function/table.rs)。每张表只存一份有序参数轴、样本 ID 和采样规则，每个输出列只存自己的格点值。调用连接实际输入，应用将输出接到稳定的[对象属性地址](../../../crates/zipzi-contract/src/function/property.rs)。普通形态组保留绑定 ID 和成组编辑能力，不再逐格保存完整的 `BoneLocal` 或将 Warp 晶格与外观打包存储。

下表列出的属性都支持单轴和多轴联合采样。新建时只分配所选列，未绑定的属性沿用 setup。每个属性至多有一个普通形态绝对值来源。直接曲线、动作和增量仍按各自的贡献方式合成。

每列按[表布局](../../../crates/zipzi-core/src/function/layout.rs)覆盖本表全部有效轴的样本组合，首个有效轴变化最快。沿用 Mesh 的格点寻址和预算检查。扩展列类型以保留高精度坐标、离散镜像和整张 Warp 晶格。

#### Bone 属性

| 可独立采样的属性 | 普通关键形的值与采样规则 |
| --- | --- |
| X、Y | 局部支点的两个绝对坐标。表列、编辑和原生往返保留 `f64`，直属 Warp 时使用晶格参数坐标 |
| Rotation、ShearX、ShearY | 各自的角度值。Rotation 不含基准角，按连续多圈值插值 |
| ScaleX、ScaleY | 两轴各有属性地址。等比时共用一个输出，单轴编辑前显式拆分。保留符号、零值和过零 |
| ReflectX、ReflectY | 两个离散布尔值。沿用原 Rotation 对选中序列首样本的选择规则，禁止数值插值后取阈值 |
| Opacity、Multiply R/G/B、Screen R/G/B | 七个独立外观分量，保存父级合成前的局部值 |

以上 16 个属性在普通骨与受限骨上规则一致。骨长、基准角、继承模式、缩放单位和编辑器显示设置不参与采样。

例如五个参数各取三个样本，旋转用 `AngleX × AngleY`，X、Y 共用 `BodyX × BodyY`，等比缩放用 `Breath`。三张表分别有 9、9、3 格，共 21 格。编辑和播放都不展开成 243 格的五维表。

#### Warp 属性

Warp 拆为 **1 个晶格几何属性和 7 个外观分量**。例如脸部 Warp 可以用 `AngleX × AngleY` 驱动晶格，用 `Smile` 单独驱动透明度，乘色 RGB 共用 `Light`，屏幕色沿用基础值。在独立的透明度表上打键时无需创建或复制任何晶格。

| 可独立采样的属性 | 普通关键形的值与采样规则 |
| --- | --- |
| `WarpPoints` | 每个参数格点保存一整张局部绝对晶格，按行排列 `(rows + 1) × (columns + 1)` 个二维点。复用现有逐点插值。画布仍可编辑单点，所有点共用几何列的参数轴和样本 |
| Opacity、Multiply R/G/B、Screen R/G/B | 七个独立的局部绝对值列。各列可随晶格采样、组成单独的外观表或独立采样。只改外观不重写晶格和控制器 |

**贝塞尔控制器随几何样本保存。** 每个几何样本可附带一个[控制器](../../../crates/zipzi-contract/src/warp_bezier.rs)，随该样本复制、移动、拆列和重组。播放始终使用晶格点。沿用[已有插点与降维规则](../../../crates/zipzi-sdk/tests/binding_authoring/stable_domains/target_grids.rs)，混合有无控制器的形状时，插点保留插值晶格，不凭空补手柄。控制器拓扑不兼容或降维会丢失控制器时拒绝操作。

**区分参数轴与晶格细分。** 加减参数轴只影响所选采样表。晶格行列数、`quad`、贝塞尔编辑配置和蒙皮绑定属于 Warp 定义。改变[晶格细分](../../../crates/zipzi-core/src/model_validation/scene_content/warp.rs)时，统一检查基础晶格、全部几何样本、控制器、BlendShape、动作位移和蒙皮。按既有规则重采样，无法兼容时整次拒绝。保持外观列的值和采样布局不变。

#### 共享编辑与有效域

| 操作 | 写入范围 |
| --- | --- |
| 改已有格点 | 同表的 X、Y 共用采样点，各自持有数值。改 X 只写 X 列。若多个属性共用同一输出，先列出受影响的使用者，按共享编辑或先独立采样 |
| 共享采样 | 选多个属性共用一张表。加轴、插点、移点、删点和降维前预览全部受影响的列及格数。按[同一份格点映射](../../../crates/zipzi-core/src/model_validation/conversion/grid_plan.rs)从原表更新各列，保留未改动的样本身份 |
| 独立采样 | 复用[拆列操作](../../../crates/zipzi-core/src/function/independent.rs)，复制布局、采样规则、输入映射和所选列，只重接所选应用，保留其 ID 和顺序。拆分瞬间格点及键间结果不变，后续可单独增删轴和样本 |
| 重新成组或断开 | 仅在输入映射、布局和采样规则等价时合并，禁止隐式重采样。断开只移除所选贡献，保留其他使用者。整次操作一次提交、一次撤销，冲突或超预算时不改文档 |

**参数范围与属性分开处理。** 参照 Mesh 的有效域输出，原 Rotation 和 Warp 的范围外禁用由各自原普通形态表提供。即使最后一个属性拆出，仍保留有效域及原输入映射。独立属性增删采样点不改变对象和子树的启用范围。原生骨延续原有范围外行为。按每次调用的实际输入计算一次格点选择和权重，供同表各列及有效域共用。

### 外观与 BlendShape

两项可复用 [Grid 采样与外观合成](../../../crates/zipzi-eval/src/grid.rs)、[增量表](../../../crates/zipzi-contract/src/model/blendshapes.rs)和[属性地址](../../../crates/zipzi-contract/src/function/property.rs)。主要改动在 Bone 和 Warp 的属性接线、求值时点和文件往返。调研的 Rotation 中有 546 个有参数表，115 个有多轴绑定，57 个含透明度变化或非中性值，16 个含颜色，31 个有 BlendShape。

| 现有数据 | 统一后的写入和求值 |
| --- | --- |
| 普通关键形、Function 输出、Motion | 共用各自的对象属性地址，分别保留参数样本、函数连接和时间键。普通形态列提供绝对值，原有骨轨的位置、旋转和剪切偏移、缩放乘数及离散覆盖规则保持不变 |
| Warp 位移与外观增量 | 普通采样得到局部晶格和外观后，先应用[Motion 的局部位移](../../../crates/zipzi-contract/src/skeleton/animation.rs)等直接属性变化，再合入 Warp BlendShape 增量。动作键的位移控制器与普通几何样本的控制器各自保存。各层只应用一次 |
| 启用与 Part | 继承父级有效状态，叠加自身开关、参数范围和适用的 Part 启用链。用明确的 Part 启用策略区分参与显隐的节点和仅作组织归属的骨。原生与 Spine 骨默认维持现有行为，隐藏几何查询仍可求姿势 |
| 透明度、乘色、屏幕色 | setup 的 `Appearance` 默认为中性，按列采样后沿几何边逐级传递。透明度和乘色相乘，屏幕色逐通道用 `a + b − a·b`。权重边不传外观。Slot tint、遮罩与离屏合成仍各做一次 |
| BlendShape | 增加 Bone 目标和稀疏增量，覆盖原点、角度、等比缩放和外观。保留组合约束、键表共享、有效权重、缺项和相消。各绑定依序累加完再限幅。等比缩放增量加到两轴，不能复用 Motion 的缩放乘数 |

更新[骨骼通道](../../../crates/zipzi-contract/src/skeleton/animation.rs)、[形态函数](../../../crates/zipzi-core/src/state/shape_functions.rs)、[场景变化量](../../../crates/zipzi-contract/src/animation.rs)与[参数来源索引](../../../crates/zipzi-editor-core/src/document/projection/parameters.rs)。原 Scale 曲线同时连接 ScaleX、ScaleY，保留一份曲线。按应用追踪每次贡献，避免参数表和直接骨轨重复应用同一次输出。

先采样局部 setup 和普通参数，按既有顺序应用直接属性变化，再合入 BlendShape，最后组合父空间。复用[现有限幅触发条件](../../../crates/zipzi-eval/src/transform.rs)，原等比通道在对应修改层将相对角限至 ±3600°，缩放限至 `[0.0001, 100] × scale_unit`，外观按原规则限幅。无该层时保留负值、零值和过零，不能对所有普通骨统一钳制。父子透明度都从 0 变到 1 时，中点必须为 0.25。

## 求值顺序

在 [Eval 拓扑准备](../../../crates/zipzi-eval/src/model/topology.rs)创建一份混合父子顺序、每根骨的能力、前段骨架索引与全局骨索引的双向映射。现有 [BoneTree](../../../crates/zipzi-eval/src/lib.rs) 和[约束调度](../../../crates/zipzi-eval/src/constraints/schedule.rs)只接收无 Warp 祖先的骨。受限骨保留全局槽位，不放入求解器充当假根。所有骨都受限时允许前段为空。

| 顺序 | 输入与结果 | 约束 |
| --- | --- | --- |
| 1. 局部采样 | 从 setup 按属性读各表的绝对值，叠加直接属性贡献与 BlendShape，得到骨骼局部姿势、Warp 局部晶格和各自外观 | 同一调用共用格点选择，独立表分别采样。保留既有控制器、属性混合和物理子步时钟。受限骨可先算局部值 |
| 2. 常规骨架 | 每个需要的子步取独立表面锚点，执行普通 FK、约束和骨骼物理，写回全局世界姿势 | 禁止读取下游世界姿势。没有第二次物理积分 |
| 3. 蒙皮矩阵 | 用前段骨骼准备模型和绑定参考矩阵，保留 `MotionSpace.neutral` | 中性父空间仅用于蒙皮。真实模拟、约束、刚性挂接仍用实时世界姿势 |
| 4. Warp 与受限骨 | 按父先子后的顺序交替处理。对第 1 步得到的 Warp 局部晶格应用蒙皮，再应用父空间。受限骨从已求出的父级得到世界姿势 | 每个节点一次。支持任意合法深度的 Bone → Warp → Bone → Warp。外观、有效状态和继承缩放一并传递 |
| 5. 输出 | Mesh 局部形变与蒙皮、几何父级、Glue、显隐和绘制，发布最终骨姿势及场景观察数据 | 全局槽位对齐，不能泄漏上一帧或零矩阵。既有 Slot、剪裁、命中与绘制顺序保持一致 |

[Core 完整预览](../../../crates/zipzi-core/src/evaluation/evaluator.rs)、[共享播放](../../../crates/zipzi-eval/src/model/controls/scene.rs)与[几何输出](../../../crates/zipzi-eval/src/model/output.rs)调用同一套局部采样、继承和父空间组合逻辑。仅改一个格点值时复用布局、未改列和骨架拓扑。拆列、重新成组或改轴时更新相关调用、来源索引和采样缓存。换父、影响骨、约束、锚点、槽位或网格布局变化时更新依赖与关联缓存。由父级脏标记传播到子骨、晶格、Mesh 和观察结果，隐藏后再显示也要更新。

特别检查[按 ID 查询骨骼世界姿势](../../../crates/zipzi-core/src/evaluation/bones.rs)的快捷路径。即使 Bone 自己没有任何键，上游 Warp 也可能正在变形。只有祖先依赖都静止时才能直接返回 setup 结果。单骨查询与整帧结果逐项对照，IK 默认弯曲方向等前段查询则先排除受限骨。

### Warp 下的支点和轴

直属 Warp 的局部坐标 `q` 是晶格参数坐标，与贴图 UV 无关。以本帧完成关键形、增量、蒙皮和祖先组合的晶格 `W` 求值。

```text
支点       p = W(q)
方向修正   a = 从负 Y 到 W(q + (0, -0.1)) − p 的有向角
世界角     θ = 基准角 + 本帧局部角 + a
世界缩放   s = 本帧局部缩放 × 上游传下来的等比缩放
```

- 复用[方向采样与外推](../../../crates/zipzi-eval/src/deformers.rs)的符号、反向探测、逐步缩小和退化处理。70 个直接子骨的局部支点会动，24 个连接的直接父 Warp 有 BlendShape，不能缓存固定 UV 的世界姿势。Warp 传递上游缩放，局部拉伸不再额外乘到骨长。子 Mesh 只应用骨变换一次。
- 方向继承的 Bone → Bone 用父矩阵映射支点，用去掉平移的父线性部分求负 Y 方向，单独传递带符号的等比缩放，最后施加本骨镜像。父骨仅 X 镜像时，子原点 (1, 0) 到 (−1, 0)，子 X 轴仍向右。此例和父缩放 −1 都要锁定。普通矩阵 FK 仍走现有继承路径。
- 对新创作的非等比或剪切父级，建议用父世界 Y 轴长度作为方向继承的缩放幅值，镜像由方向和本骨开关决定。保有等比继承信息的链始终传递原有符号。补独立期望测试，超出 Cubism 表达范围的编辑在导出预检标明。

### 保住已有蒙皮与表面锚定

改造前，[蒙皮](../../../crates/zipzi-eval/src/skinning.rs)允许有 Transform 父级的带权几何，直接 Bone 父级受限。删除 Rotation 时同步修改[父级校验](../../../crates/zipzi-core/src/model_validation/meshes.rs)、[绑定命令](../../../crates/zipzi-sdk/src/authoring/commands/mesh_weights.rs)、求值和[反向编辑](../../../crates/zipzi-core/src/evaluation/pose_edit.rs)，避免旧的合法组合失效。

1. **刚性跟随。** `Bone → Mesh/Warp` 无权重时直接把局部点交给父骨。禁止自动生成 100% 权重。绑定工具的“跟随骨骼”和“骨骼蒙皮”仍是两种操作。
2. **蒙皮后再应用父级。** 允许带权 Mesh/Warp 在有有效参考系的情况下挂 Bone。沿用绑定时冻结的六分量参考系 `F`，逐点计算 `Parent(t)(F⁻¹(Skin(t)))`。父为骨时应用一次世界矩阵，父为 Warp 时应用一次晶格映射。影响骨只来自前段。保留根空间无父绑定、局部形变、逐影响项 Deform、显式零项和绑定顺序。首次绑定前后比较当前造型。新绑定提示同一运动可能重复叠加，不能偷偷摘父级、补权重或改成刚性绑定。
3. **表面锚定。** [SurfaceAnchor](../../../crates/zipzi-eval/src/surface.rs)仍驱动独立根骨。锚点源改用有类型的 Warp UV 或 Bone 局部 XY。为[既有 A1/A2](surface-anchor-review.md)单独编译只读 setup 与普通参数的独立采样路径，取静态到当前的位移和可选水平切线差。复用同一份局部数据与组合函数，不复制对象。只允许可证明独立的源链，排除蒙皮、约束反馈、自引用和求解结果，忽略直接动作与 BlendShape。不得借此把受限骨的最终姿势送回第一段。不能证明独立时报告冲突链。
4. **复验现有设计。** [Warp 蒙皮](warp-skinning.md)、[组合样例](warp-skinning-examples.md)、[大肥鱼单链与双链](fish-rig-regression.md)和[绑定交互](bone-binding-interaction.md)都列为回归，不改物理历史、双空间分界或绑定平面定义。

## 编辑与校验

### 一次变更的处理顺序

1. 在 [Core 层级](../../../crates/zipzi-core/src/state/hierarchy.rs)和[换父校验](../../../crates/zipzi-core/src/model_validation/conversion/reparent.rs)构造候选图。按有类型 ID 迭代检查缺失、自环、混合环、层级预算和顺序。重算整个移动子树的能力，包含中间的 Warp。查反向引用时覆盖子树外部对象、禁用的约束、未选中皮肤、路径和间接 Function 输入。
2. 对每条新失效引用返回对象 ID、依赖路径、触发限制的 Warp 和可操作原因。例如“发梢骨 C 正在给网格 M 配权。移入头部 Warp 前请先解除这项权重”。UI 禁用入口并展示原因，命令、SDK、导入和播放包准备独立校验，不能只做界面过滤。
3. 处理坐标转换。模型空间、骨局部 XY、Warp 参数坐标分开。反解以原支点为起点，沿手势起点所在分支持续跟踪，按新支点重算方向，反算局部角和缩放后再正向复核。折叠、多解、零缩放或奇异矩阵时保留最后有效预览，允许直接改局部数值。保持姿势的换父明确保证当前编辑态，涉及多轴格点、增量和轨道时逐项验证，无法满足保持范围就拒绝，不能只改 setup。
4. 全部检查通过后一次提交。失败保留父级、权重、选区、历史和原缓存。移出 Warp 后恢复符合条件的入口，绝不自动重建约束。复制粘贴、删除或提升子级、批量改父、锁定、原形恢复、Undo/Redo 共用校验和 ID 重映射。单独覆盖“移动祖先导致孙骨不合法”和“直接改变影响骨列表”两个方向。

### Editor、SDK 与脚本

- [模型树](../../../crates/zipzi-editor-core/src/tree.rs)、[属性面板](../../../crates/zipzi-editor/src/properties/bone.rs)、[画布控制](../../../crates/zipzi-editor-core/src/control_edit.rs)共用 Bone 选区。只留一个新建骨骼入口。Warp 下可直接创建，树和属性面板标出受限原因及最近的 Warp。配权、建链、目标选择和路径选择共用能力查询。保留支点、角度、缩放、镜像、骨长和原形编辑。
- 零长度骨沿用[现有 Bone 交互](../../../crates/zipzi-editor-core/src/viewport/bone_handles.rs)。本次不扩展重叠支点选择、父子连线或其他零长度骨交互。
- Parameter 的[普通形态采样](../../../crates/zipzi-editor-core/src/authoring/sampling.rs)支持成组创建和加轴。[添加 → 联合采样](../../../crates/zipzi-editor/src/panels/timeline/add.rs)允许直接选 Bone 或 Warp 属性和参数轴，无需预建普通形态。沿用 Mesh 的[属性展开与独立采样](../../../crates/zipzi-editor/src/panels/timeline/shape_members.rs)，每组显示一排采样标记，独立表各自显示。选中属性打键只写对应来源，涉及共享布局变化时先展示影响范围。
- Parameter、Motion、Function 按对象 ID 组织，按属性和应用区分来源。沿调用路径解析到表定义、输出端口和各轴样本 ID，不能按对象 ID 合并不同表的键。画布、属性面板和时间线写入同一目标。Warp 点和贝塞尔手柄按几何列定位可编辑样本，外观按各分量自己的表判定。几何处于键间时仍可编辑已命中格点的独立外观，反之亦然。
- 覆盖增量编辑、关联过滤、复制关键形、键间浏览、[Warp 换父](../../../crates/zipzi-core/src/model_validation/conversion/reparent/warp.rs)和原形恢复。拖动复用同一编辑预览，只刷新依赖对象和相关控件。发布最终姿势给拾取、叠加层、坐标检查、挂点与截帧。
- 同步修改 [SDK 命令](../../../crates/zipzi-sdk/src/authoring/commands/)、运行时查询、[观察坐标](../../../crates/zipzi-observe/src/digest/coordinates.rs)、Python Local/Connected、[生成器](../../../crates/zipzi-python/tools/generate.py)、样例和本地化。支持按属性创建、写格点、查共享使用者、独立采样、重新成组与断开。查询返回有类型父级、坐标空间、可用操作和拒绝原因。旧创建命令和专用选择器连同调用方一起删除。

## 文件边界

### Live2D 导入与回导

有普通绑定的 Rotation 和 Warp 各按源表建立一张共享采样表。Rotation 的原点、角度、镜像和外观分别输出，等比缩放一列接到两轴。Warp 按行读取局部晶格，几何和各外观分量分别输出，保留原行列数和插值模式。两者都保留轴序、样本身份、插值、有效域和所有原有格点，即使数值相同也不删键。无普通绑定时从 setup 读取基础值，不制造普通采样表。BlendShape 单独保留。

1. [Model3 入口](../../../crates/zipzi-project/src/store/import.rs)与裸 MOC3 共用[解码器](../../../crates/zipzi-moc3/src/decoder/transforms.rs)。第一遍分配文档 ID，建立全局 deformer 索引到 Bone/Warp 有类型引用、各类局部索引到目标 ID 的映射。第二遍直接创建 Bone 或 Warp，接回父级、Mesh、参数键表、颜色和 [BlendShape](../../../crates/zipzi-moc3/src/decoder/blendshapes.rs)。保留 runtime ID 与配套文件引用。拒绝越界、重复和悬空引用，不依赖两种数组相同顺序。
2. 沿用[坐标换算](../../../crates/zipzi-moc3/src/decoder/context.rs)。根位置乘 PPU，骨局部位置沿用源单位，直属 Warp 的支点保留参数坐标。反射画布下按父空间处理 Y 和角度，直属 Warp 的基准角额外修正 180°。每条分支首次遇骨时才将缩放乘 PPU，穿过 Warp 仍算同一条分支。原点增量、缩放增量、初始姿势和每个格点使用同一套单位。
3. 将 [Cubism 预检](../../../crates/zipzi-core/src/cubism.rs)中整类拒绝 Bone 的条件改为逐项可表达性检查。完整扫描设置、父级继承、各属性表、增量和驱动。独立列能无损还原为目标对象的一张 Rotation 或 Warp 表时，由[编码器](../../../crates/zipzi-moc3/src/encoder/transforms.rs)在导出快照中组装，重建联合顺序、局部索引、父引用、键表和 runtime ID，逆转单位与反射。须保证键间插值、镜像选择、等比缩放、晶格变形、外观及范围外禁用均等价，并在展开前检查预算。无法保证时指出对象、属性和冲突的轴或采样规则。导出不改变文档的分表、控制器与接线。
4. 无法等价表示的非等比、剪切、继承、权重、约束、Slot/Skin、锚定和函数输出逐项报告对象路径与属性。独立检查模型、所选动作及完整导出包。不能把直接骨轨写成普通 `motion3` 参数曲线，也不能因另一段动作有骨轨而阻断独立的兼容参数动作。禁止丢数据、移除父级或自动烘焙。纯原生/Spine 骨不能仅凭默认姿势碰巧等比就放行。
5. 对照 [Spine 导出检查](../../../crates/zipzi-spine/src/export/inspect.rs)。保留原生骨、Spine 继承、约束、路径、附件、权重和动画的现有往返。遇到 Warp 父级等目标格式不能表示的行为，使用同样粒度的阻断说明。

### 原生工程与播放包

遵循[原生工程格式](../../../crates/zipzi-project/FORMAT.md)。只在文件边界解释历史数据。解码时先校验源版本及资源预算，再统一映射对象和引用，最后进行当前领域校验。旧 Rotation 和 Warp 的普通绑定按 Live2D 导入规则转为共享属性表，保留原绑定和样本 ID。旧 Warp 每格的可选贝塞尔控制器随晶格写入几何列，保留无控制器的样本。旧文件如含 Rotation 的三项显示设置，按源格式读取后丢弃，包括用户自定义值。旧工程的画布手柄显示会变化，模型姿势和渲染结果应保持一致。写盘只走一种当前格式。

| 输入 | 处理及必须保留的数据 |
| --- | --- |
| v22、v23、v24 | 保留旧版分组 Mesh、字符串父引用和动画资产读取。先检查源文件不允许的骨架字段，再将旧 Rotation 映为 Bone，避免把解码生成的骨判为非法源数据。以 `rotated-warp.zipzi` 检查层级 |
| v47、v48 | 接受旧 Transform 和已有骨架并存。旧 Bone 完整姿势表拆为同一布局上的七个绝对值列，保留原骨长、轴、样本、绑定和动作身份。保持 Slot、Skin 与父级引用。校验冲突，重写所有目标、原形及编辑器状态引用。以 `nearby-v48.zipzi` 和骨架混合用例验证 |
| 当前 v53 | 同一未发布分支只维护一套 v53 布局。按表保存布局、类型化输出列、调用、属性连接和有效域。重开后共享与独立关系不变。同步更新[编解码](../../../crates/zipzi-project/src/codec/)、Function 表、预算、格式说明和当前夹具。用改造前基线留存结果并由生成源刷新必要的开发夹具，不引入第二种过渡布局或历史开发版本迁移。禁止改写用户原文件 |
| `model.zzr` | 更新[播放包](../../../crates/zipzi-rust/src/wire.rs)逻辑记录、大小预算和 schema 签名。保留各表的采样规则、输出映射与共享关系。已对外支持的旧包在解码边界按原签名读取，禁止复用改变含义的枚举序号。未知签名保持明确拒绝。重新准备能力与顺序，不保存某帧的世界矩阵 |

扩展[兼容性测试](../../../crates/zipzi-project/tests/native_compatibility.rs)及旧版测试写入器。保留旧版夹具的源字段。调整 `legacy_transform_hierarchy_roundtrips_as_typed_geometry_parents`，分别断言旧文件的 Rotation 父引用和当前版的 Bone 父引用，子 Warp、Mesh 与变换结果都要核对。六个支持版本均走打开 → 另存当前版 → 重开 → 同输入回放。检查对象与引用、资源、外观、初始形、关键形标识、动作、场景几何和保存后无旧对象。保留损坏文件、错误版本及预算超限的负例。

## 实施顺序

各批在同一开发分支完成。内部接口与所有调用方一起改，按可独立验证的依赖拆分。涉及删除旧类型的部分必须原子切换，禁止为拆提交保留双写、别名或运行时选项。

| 批次 | 工作与依赖 | 验收条件 |
| --- | --- | --- |
| 0 · 固定基线 | 固定 `6549b174c` 的样本清单、文件摘要、输入、对象对应表和逐帧结果。补镜像、负缩放、跨 Part、混合层级、旧版文件和已有蒙皮夹具。将实测探针的比较逻辑落入可复跑的测试，私有模型留在本机 | 改造前能重现调研统计和反例。记录普通骨、Spine、Warp 蒙皮的耗时与内存。保存对照数据，不保留产品旧求值器 |
| 1 · 依赖与能力 | 在 Eval 实现拓扑排序、前段索引、全局结果表和引用校验，先用最小图验证。将现有骨架接入同一调度入口 | 纯骨和全受限图、跨 Warp 多次交错、乱序存储、环和受限目标有测试。普通骨数值与顺序不变 |
| 2 · Bone 与 Warp 属性采样 | 基于 1 扩展 SampleTable 和属性地址，验证共享与独立采样、高精度支点、离散镜像、晶格与贝塞尔控制器、外观列及有效域。补方向继承、增量、Part 策略和参考平面 | 合成骨链与 Warp 覆盖原特性。拆列前后全域等价，完整与增量路径一致。既有 Mesh 采样、蒙皮与物理无回归 |
| 3 · 统一切换 | 基于 2 一次接入 Bone 和 Warp 属性表、混合父级、MOC3 双向映射、旧版解码、v53、播放包和全部对象消费者。移除旧的 Bone 和 Warp 复合关键形，以及运行时 Rotation 类型、专用命令、UI 入口和生成接口。同步更新脚本及示例 | 工作区可构建。样本中的 Rotation 全部转为 Bone，Warp 晶格与外观可独立编辑。六版原生往返和可表达的 MOC3 往返通过，SDK 能创建、查改、保存与播放 |
| 4 · 编辑体验与回归 | 完成属性联合采样、共享编辑、拆列与重新成组、保持姿势换父、反解失败提示、连续预览、原形和多选操作。逐项验证约束与权重禁用入口。对照共享播放、独立包、编辑器和脚本 | 下表全部通过或明确标出待补平台和样本。清理遗留文案、注册项与测试依赖，记录复验数据后再归档 |

**优先验证的风险**是受限骨的求值时点、已有蒙皮的参考空间和可逆回导。外观与 BlendShape 在第 2 批同步做，不能留到导入切换后补。若回归失败，保留失败样本和最小反例，回退未发布的整批改动。旧基线只用于对照，不提供两套生产导入路径。

### 删除清单

- 移除 `BoneKeyform`、`FunctionDef::BoneGrid`、`SceneTrack::Bone`、`SceneKeyform::Bone`、`Target::Bone` 和 `SceneSamples::Bone` 的整姿势存储、接线、采样与写入路径。保留 `BoneLocal` 用于 setup 和求值结果，保留 `PropertyKey::Bone` 及直接骨轨。
- 移除 `WarpKeyform`、`FunctionDef::WarpGrid`、`SceneTrack::Warp`、`SceneKeyform::Warp`、`Target::Warp` 和 `SceneSamples::Warp` 将晶格与外观绑定在一起的路径。保留 Warp 对象、`PropertyKey::WarpPoints`、动作 `WarpKey` 和 `DeltaWarpKeyform`。同步替换按 Bone 或 Warp 只查一张表的调用方。旧复合关键形仅在文件边界处理。
- [契约](../../../crates/zipzi-contract/src/)清除 `TransformKind::Rotation`、`TransformData::Rotation`、`RotationPose`、`RotationKeyform`、`RotationGrid`、`SceneTrack::Rotation`、`DeltaKeyforms::Rotation`、`BlendShapeTargetKind::Rotation`、`Target::Rotation`、`PropertyKey::Rotation`、`RotationChannel` 和专用局部坐标、保持子级操作。变形器集合仅保留 Warp，去掉失去作用的单分支逻辑。
- Core、Animation、Eval、Runtime、Observe 清理旧 ID 表、独立求值槽、原形引用及能力查询。检查所有引用枚举的序列化、复制、删除、选择、预算和增量失效处理。
- 从当前文档和编辑器状态删除 `rotation_bone_lengths`、`rotation_bone_reference_scales`、`rotation_bone_angle_offsets`。一并删除手柄长度估算、参考缩放采集、显示偏移初始化和专用编辑手势，不在 `BoneDisplay` 中新增对应字段。
- Editor、SDK、Python、测试工具和示例移除 `create_rotation_transform` 一类入口、图标、快捷键、菜单和专用检查器。搜索剩余引用并按用途复核。仅文件边界、对应格式测试和历史记录可描述旧对象。保留 `BoneChannel::Rotation`、局部角、物理旋转、Spine 旋转轨和通用旋转工具。

## 验收矩阵

以下是实施时采用的验收标准。[实际结果](bone-unification-verification.md)分开记录 Zipzi 基线、官方 Core 与像素对照。调研原型未保存完整 Bone 文档，仅作为改造前的参考。

| 范围 | 用例 | 通过条件 |
| --- | --- | --- |
| 导入结构 | 13 个文件，分别覆盖裸 MOC3 和有配套文件的 Model3 | 596 根对应骨的初始骨长全部为 0，其中 88 根普通、508 根受限。保留 120 条 Warp 直属边、全部原 ID 对应表、Part 及参数关联。零 Rotation 的文件不新增骨 |
| 骨长与显示 | 旧 Rotation 与已有骨架并存，分别覆盖旧显示设置缺失、使用默认值和用户自定义三种情况。修改骨长后另存当前版并重开 | 旧 Rotation 转换后骨长为 0，支点、骨轴和子级几何不受旧显示设置影响。当前版无三项旧字段。重开后保留手动修改的骨长，其余原生骨和 Spine 骨的长度不变 |
| Bone 属性采样 | 普通骨与受限骨各测 16 个属性。覆盖空白建表、五参数三表、共享等比输出、单轴拆分、缺列和直接骨轨叠加 | 五参数示例只存 21 格，每次表调用只计算一次格点选择和权重。缺列沿用 setup，镜像位精确一致，动作贡献只算一次。单改 X 不复制或重写 Y 列 |
| Warp 属性采样 | 覆盖全部 8 个属性。晶格和外观先共享 3 × 3 表，拆出 Opacity 后在两轴各插一点。另测仅外观建表、单独拆出晶格、重新成组和撤销 | 仅透明度表扩至 16 格，晶格和其余外观仍为 9 格。只改透明度复用晶格和控制器，拖动晶格不改外观键。拆分前后有效域、子骨姿势和 Mesh 几何一致 |
| Warp 几何编辑与播放 | 有无贝塞尔控制器混合、参数插点与降维、改变晶格细分、换父、动作位移、BlendShape 和蒙皮叠加 | 控制器随对应样本保存和重开。晶格点数与顺序正确，位移、蒙皮和父变换各应用一次。无法兼容时不改几何、外观、绑定及撤销历史 |
| 共享与独立编辑 | X、Y 共用 3 × 3 表。在两轴各插一点，另从原表独立出 X 后重复。覆盖重新成组、断开、最后一列拆出、锁定和 Undo/Redo | 共享时两列均为 16 格。独立后仅 X 扩至 16 格，Y 保留原 9 格和样本 ID。拆分时姿势、外观及范围外显隐不变。拒绝有损合并，失败不留部分改动或历史 |
| 采样往返 | 旧 Bone 七分量表、546 个有表的 Rotation（含 115 个多轴绑定）、旧 Warp 复合表、拆列后的当前工程与播放包 | 逐项对照格点、键间和范围外输入。原生重开保留表、列、连接及共享关系。可等价组合的 Bone 和 Warp 分表能回导，无法等价表示时能定位到属性。Editor、SDK、Python 和独立播放结果一致 |
| 混合层级 | Haru 键间支点、两版 Mao 外观、Ren 几何、大肥鱼形变、深层交错、全受限骨、无骨、纯 Spine | 格点与键间都对照，分别输出最大误差所在的文件、输入、对象、点序和所属链。删改父级后增量结果等于重新准备的结果 |
| 数学与外观 | 镜像切换、负值过零、极小缩放、多圈、PPU、双向画布、边界外推、范围外禁用、跨 Part、叠加和相消增量 | 无 NaN 或跳帧，支点与轴方向符合独立期望，离散位完全相同。父子外观只叠一次，权重不传色，Glue、蒙版和离屏效果一致 |
| 合法与非法引用 | 普通骨驱动上游 Warp 和下游带权几何。尝试受限骨影响 Mesh/Warp/路径、作 IK 目标、间接输入、创建环、换父和粘贴 | 合法组合无双重位移。非法操作指出完整原因，文档无变化，Undo 不多一项。恢复合法父级后 UI、SDK、播放能力一致 |
| 文件与动作 | 六版原生保存重开，MOC3 导入 → 原生保存重开 → 回导再导入，兼容与不兼容的 Motion/Spine 各一组 | 逐项核对参数表、稳定引用、原形与最终几何。预期阻断逐对象可见且无半成品文件。回导后再编辑能反映新值，排除仅回写源文件 |
| 交互 | 创建、拖动支点、旋转、缩放、改父、单键和联合键、外观、增量、权重与约束工具、撤销重做 | 从真实 UI 入口分别测开始、连续移动、释放、取消和 Undo。连续帧候选、呈现结果与相关控件同步，不重建无关投影、不通知整个编辑器 |
| 播放和性能 | Core、SDK、Editor、独立 Rust 包同输入，覆盖连续播放、子步、跳转、重置、循环、隐藏后恢复、冷启动与热帧 | 顶点、挂点、世界矩阵、显隐和顺序对齐。普通骨链仍只求一次。记录准备耗时、内存、每帧耗时、交互延迟和重建次数，与第 0 批及[共享内核验收](shared-playback-kernel/verification.md)同环境对照 |

### 固定样本比较

- 12 个含 Rotation 的文件分别采默认值、各轴同时取最小值、最大值、中点和 32 组联合参数，共 432 帧，包含隐藏几何。每文件重新取 `u32` 种子 314159265。除默认帧外，按文档参数顺序每轴执行 `s = 1664525 × s + 1013904223 mod 2³²`，前三个固定输入也推进状态。随机比例用 `(s >> 8) / 16777216`，映射到各轴范围。
- 以改造前的 Zipzi 完整求值为基线，共比较 4,138,236 个顶点位置。原型最大偏差 0.008954。建议固定样本的顶点、支点、Warp 格点最大欧氏距离各 ≤ 0.01 模型单位，外观各通道绝对差 ≤ 10⁻⁶，启用、可见、绘制及渲染顺序差异为零。保留所有更严格的现有测试。另测每条绑定的关键点和区间中点，不能靠平均误差通过。
- 几何比较不等于像素验证。对代表帧固定画布、贴图、着色和后端，比较最终图像，单独复查遮罩边缘、透明与颜色。能使用 Cubism Core 时再对回导文件做独立对照，报告中区分 Zipzi 基线、Core 与截图结果。

### 复验入口

从仓库根目录按批次选用下列现有入口。新用例加入对应目标，先用具体用例名过滤，再执行整组。遵循[界面性能要求](../../references/ui-performance.md)，记录实际执行的平台与跳过项。

```sh
# 领域模型、变换、约束与蒙皮
cargo test --locked -p zipzi-contract
cargo test --locked -p zipzi-eval --lib
cargo test --locked -p zipzi-core --test skeletal_rig --test transform_tests
cargo test --locked -p zipzi-sdk --test authoring binding_authoring::stable_domains::target_grids::warp_grid
cargo test --locked -p zipzi-sdk --test authoring scene_content::warp

# 文件兼容、导入和回导
cargo test --locked -p zipzi-moc3 --test import_tests --test moc3_tests
cargo test --locked -p zipzi-project --test native_compatibility --test function_native
cargo test --locked -p zipzi-project --test authoring_formats --test model3_tests --test spine_bones

# 独立播放及共享求值
cargo test --locked -p zipzi-rust --no-default-features --test game
cargo test --locked -p zipzi-rust --features sdk --test shared_kernel
cargo test --locked -p zipzi-rust --features authoring --test playback

# SDK、生成接口和真实交互
uv run --locked python crates/zipzi-python/tools/generate.py --check
./tools/test-sdk.sh python
./tools/test-sdk.sh python-connected
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration function_timeline::
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration canvas_objects::warp
./tools/test-editor.sh ui headless_tests::ui_performance::function::
./tools/test-editor.sh ui headless_tests::ui_performance::create_bones
./tools/test-editor.sh ui headless_tests::ui_performance::bone_keyform
./tools/test-editor.sh ui headless_tests::ui_performance::bone_weights
./tools/test-editor.sh ui headless_tests::ui_performance::constraint_workflow
./tools/test-editor.sh ui headless_tests::ui_performance::skinned_mesh
```
