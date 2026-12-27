# 统一为 Bone，移除 Rotation Deformer

**已选定受限嵌套，待实施。** 每个 Live2D Rotation Deformer 导入为一根可编辑、可保存的 Bone。新建、历史工程、模型树、Parameter、Motion、Function、SDK 和播放都使用同一个对象。只有 MOC3 等文件格式及旧版解码器认识源格式的 Rotation Deformer。下文的字段名和测试阈值是实施建议。

[受限嵌套](#受限嵌套) · [文档与属性](#文档与属性) · [求值顺序](#求值顺序) · [编辑与校验](#编辑与校验) · [文件边界](#文件边界) · [实施顺序](#实施顺序) · [验收矩阵](#验收矩阵)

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

在 [Bone 与 BoneRecord](../../crates/zipzi-contract/src/skeleton.rs)、[几何父级](../../crates/zipzi-contract/src/model/parameters_transforms.rs)和[场景关键形](../../crates/zipzi-contract/src/model/scene_keyforms_meshes.rs)一起变更契约。

1. **身份。** 保留稳定文档 ID、独立 runtime ID、名称、顺序、可选 Part、启用和初始形。[骨架装配](../../crates/zipzi-core/src/state/bones.rs)改用骨 ID 索引判断存在性，避免把缺少 Part 的骨判成不存在。7 个无 Part 的样本不造临时 Part。426 条 Bone → Warp 边中有 187 条跨 Part，允许跨 Part 几何父级，维持 Slot、Skin 等各自的所属校验。
2. **父级。** Bone、Warp 和 Mesh 共用一个可空的有类型父引用，空值代表模型空间，非空值明确指向 Bone 或 Warp。移除并行维护的纯骨父 ID。Part 组织关系、绘制顺序和几何树独立。骨骼树从几何树投影，跨 Warp 处显示父级路径，不能把断点当作模型根。
3. **姿势。** 每骨一份 setup，每个样本一份局部姿势。创作侧保留原点的 `f64` 精度，在求值边界检查有限值和转换范围。基准角独立于可打键角，局部实际角为两者之和。保留多圈数值、缩放单位、显式 X/Y 镜像位。等比缩放写同一对轴值，等比编辑同时改两轴，禁止再存第二份可写标量。镜像开关与有符号连续缩放独立。
4. **继承。** 在 `Inherit` 中增加“继承方向与等比缩放”语义供原 Rotation 链使用。普通骨、Spine 骨保留现有矩阵继承模式。继承模式决定数学规则，Warp 祖先决定能力，两者独立。新建直属 Warp 的 Bone 默认使用方向继承。普通骨的既有默认值不变。
5. **显示与重置。** 迁移原来按 Rotation ID 存的手柄长度、显示角偏移与参考缩放到骨骼显示设置。骨长决定骨端和约束，显示用 90° 偏移不改变骨轴。原生骨保留原骨长。转换旧手柄时按参考缩放反算一次局部长度，缺值以[当前显示长度规则](../../crates/zipzi-core/src/model_validation/bone_display.rs)估算。参考缩放为零时用静态显示默认值，禁止除零。保留原形、恢复原形和保持子级位置的编辑语义，显示颜色与渲染外观分开。

### 外观与 BlendShape

两项可复用 [Grid 采样与外观合成](../../crates/zipzi-eval/src/grid.rs)、[增量表](../../crates/zipzi-contract/src/model/blendshapes.rs)和[属性地址](../../crates/zipzi-contract/src/function/property.rs)。主要改动在 Bone 属性接线、求值时点和文件往返。样本中 546 个有参数表，115 个有多轴绑定，57 个含透明度变化或非中性值，16 个含颜色，31 个有 BlendShape。

| 现有数据 | 统一后的写入和求值 |
| --- | --- |
| 普通关键形、Function 输出、Motion | 归入 Bone 的属性地址和 `SceneTrack::Bone`。保留轴顺序、格点 ID、插值、范围外禁用、属性独立打键和稀疏列。角度连续插值，镜像取选中序列首样本，离散轨按原规则覆盖 |
| 启用与 Part | 继承父级有效状态，叠加自身开关、参数范围和适用的 Part 启用链。用明确的 Part 启用策略区分参与显隐的节点和仅作组织归属的骨。原生与 Spine 骨默认维持现有行为，隐藏几何查询仍可求姿势 |
| 透明度、乘色、屏幕色 | 为 setup 和关键形增加中性默认的 `Appearance`。按几何边逐级传递，透明度和乘色相乘，屏幕色逐通道用 `a + b − a·b`。权重边不传外观。Slot tint、遮罩与离屏合成仍各做一次 |
| BlendShape | 增加 Bone 目标和稀疏增量，覆盖原点、角度、等比缩放和外观。保留组合约束、键表共享、有效权重、缺项和相消。各绑定依序累加完再限幅。等比缩放增量加到两轴，不能复用 Motion 的缩放乘数 |

[骨骼通道](../../crates/zipzi-contract/src/skeleton/animation.rs)的 X、Y、Rotation 继续表示局部姿势或相应偏移。直属 Warp 时 X、Y 的单位由父空间提供，UI 和 SDK 都标明参数坐标。原 Scale 输出同时连接 ScaleX、ScaleY，共享一次采样和同一条曲线，编辑单轴前显式拆开。ReflectX/Y 使用离散选择，外观使用独立属性通道。更新[形态函数](../../crates/zipzi-core/src/state/shape_functions.rs)、[场景变化量](../../crates/zipzi-contract/src/animation.rs)与[参数来源索引](../../crates/zipzi-editor-core/src/document/projection/parameters.rs)，检查网格与直接骨轨没有重复应用同一次输出。

先采样局部 setup 和普通参数，按既有顺序应用直接属性变化，再合入 BlendShape，最后组合父空间。复用[现有限幅触发条件](../../crates/zipzi-eval/src/transform.rs)，原等比通道在对应修改层将相对角限至 ±3600°，缩放限至 `[0.0001, 100] × scale_unit`，外观按原规则限幅。无该层时保留负值、零值和过零，不能对所有普通骨统一钳制。父子透明度都从 0 变到 1 时，中点必须为 0.25。

## 求值顺序

在 [Eval 拓扑准备](../../crates/zipzi-eval/src/model/topology.rs)创建一份混合父子顺序、每根骨的能力、前段骨架索引与全局骨索引的双向映射。现有 [BoneTree](../../crates/zipzi-eval/src/lib.rs) 和[约束调度](../../crates/zipzi-eval/src/constraints/schedule.rs)只接收无 Warp 祖先的骨。受限骨保留全局槽位，不放入求解器充当假根。所有骨都受限时允许前段为空。

| 顺序 | 输入与结果 | 约束 |
| --- | --- | --- |
| 1. 局部采样 | 参数、表情、动作、Function、普通关键形与增量生成局部数据 | 保留既有控制器、属性混合和物理子步时钟。受限骨可先算局部值 |
| 2. 常规骨架 | 每个需要的子步取独立表面锚点，执行普通 FK、约束和骨骼物理，写回全局世界姿势 | 禁止读取下游世界姿势。没有第二次物理积分 |
| 3. 蒙皮矩阵 | 用前段骨骼准备模型和绑定参考矩阵，保留 `MotionSpace.neutral` | 中性父空间仅用于蒙皮。真实模拟、约束、刚性挂接仍用实时世界姿势 |
| 4. Warp 与受限骨 | 按父先子后的顺序交替处理。Warp 先在局部求格点及蒙皮，再应用父空间。受限骨从已求出的父级得到世界姿势 | 每个节点一次。支持任意合法深度的 Bone → Warp → Bone → Warp。外观、有效状态和继承缩放一并传递 |
| 5. 输出 | Mesh 局部形变与蒙皮、几何父级、Glue、显隐和绘制，发布最终骨姿势及场景观察数据 | 全局槽位对齐，不能泄漏上一帧或零矩阵。既有 Slot、剪裁、命中与绘制顺序保持一致 |

[Core 完整预览](../../crates/zipzi-core/src/evaluation/evaluator.rs)、[共享播放](../../crates/zipzi-eval/src/model/controls/scene.rs)与[几何输出](../../crates/zipzi-eval/src/model/output.rs)调用同一套局部采样、继承和父空间组合逻辑。仅改姿势复用拓扑。换父、影响骨、约束、锚点、槽位或网格布局变化时更新依赖与关联缓存。由父级脏标记传播到子骨、晶格、Mesh 和观察结果，隐藏后再显示也要更新。

特别检查[按 ID 查询骨骼世界姿势](../../crates/zipzi-core/src/evaluation/bones.rs)的快捷路径。即使 Bone 自己没有任何键，上游 Warp 也可能正在变形。只有祖先依赖都静止时才能直接返回 setup 结果。单骨查询与整帧结果逐项对照，IK 默认弯曲方向等前段查询则先排除受限骨。

### Warp 下的支点和轴

直属 Warp 的局部坐标 `q` 是晶格参数坐标，与贴图 UV 无关。以本帧完成关键形、增量、蒙皮和祖先组合的晶格 `W` 求值。

```text
支点       p = W(q)
方向修正   a = 从负 Y 到 W(q + (0, -0.1)) − p 的有向角
世界角     θ = 基准角 + 本帧局部角 + a
世界缩放   s = 本帧局部缩放 × 上游传下来的等比缩放
```

- 复用[方向采样与外推](../../crates/zipzi-eval/src/deformers.rs)的符号、反向探测、逐步缩小和退化处理。70 个直接子骨的局部支点会动，24 个连接的直接父 Warp 有 BlendShape，不能缓存固定 UV 的世界姿势。Warp 传递上游缩放，局部拉伸不再额外乘到骨长。子 Mesh 只应用骨变换一次。
- 方向继承的 Bone → Bone 用父矩阵映射支点，用去掉平移的父线性部分求负 Y 方向，单独传递带符号的等比缩放，最后施加本骨镜像。父骨仅 X 镜像时，子原点 (1, 0) 到 (−1, 0)，子 X 轴仍向右。此例和父缩放 −1 都要锁定。普通矩阵 FK 仍走现有继承路径。
- 对新创作的非等比或剪切父级，建议用父世界 Y 轴长度作为方向继承的缩放幅值，镜像由方向和本骨开关决定。保有等比继承信息的链始终传递原有符号。补独立期望测试，超出 Cubism 表达范围的编辑在导出预检标明。

### 保住已有蒙皮与表面锚定

[现有蒙皮](../../crates/zipzi-eval/src/skinning.rs)允许有 Transform 父级的带权几何，直接 Bone 父级受限。删除 Rotation 时同步改[父级校验](../../crates/zipzi-core/src/model_validation/meshes.rs)、[绑定命令](../../crates/zipzi-sdk/src/authoring/commands/mesh_weights.rs)、求值和[反向编辑](../../crates/zipzi-core/src/evaluation/pose_edit.rs)，避免旧的合法组合失效。

1. **刚性跟随。** `Bone → Mesh/Warp` 无权重时直接把局部点交给父骨。禁止自动生成 100% 权重。绑定工具的“跟随骨骼”和“骨骼蒙皮”仍是两种操作。
2. **蒙皮后再应用父级。** 允许带权 Mesh/Warp 在有有效参考系的情况下挂 Bone。沿用绑定时冻结的六分量参考系 `F`，逐点计算 `Parent(t)(F⁻¹(Skin(t)))`。父为骨时应用一次世界矩阵，父为 Warp 时应用一次晶格映射。影响骨只来自前段。保留根空间无父绑定、局部形变、逐影响项 Deform、显式零项和绑定顺序。首次绑定前后比较当前造型。新绑定提示同一运动可能重复叠加，不能偷偷摘父级、补权重或改成刚性绑定。
3. **表面锚定。** [SurfaceAnchor](../../crates/zipzi-eval/src/surface.rs)仍驱动独立根骨。锚点源改用有类型的 Warp UV 或 Bone 局部 XY。为[既有 A1/A2](../archive/plans/surface-anchor-review.md)单独编译只读 setup 与普通参数的独立采样路径，取静态到当前的位移和可选水平切线差。复用同一份局部数据与组合函数，不复制对象。只允许可证明独立的源链，排除蒙皮、约束反馈、自引用和求解结果，忽略直接动作与 BlendShape。不得借此把受限骨的最终姿势送回第一段。不能证明独立时报告冲突链。
4. **复验现有设计。** [Warp 蒙皮](../archive/plans/warp-skinning.md)、[组合样例](../archive/plans/warp-skinning-examples.md)、[大肥鱼单链与双链](../archive/plans/fish-rig-regression.md)和[绑定交互](../archive/plans/bone-binding-interaction.md)都列为回归，不改物理历史、双空间分界或绑定平面定义。

## 编辑与校验

### 一次变更的处理顺序

1. 在 [Core 层级](../../crates/zipzi-core/src/state/hierarchy.rs)和[换父校验](../../crates/zipzi-core/src/model_validation/conversion/reparent.rs)构造候选图。按有类型 ID 迭代检查缺失、自环、混合环、层级预算和顺序。重算整个移动子树的能力，包含中间的 Warp。查反向引用时覆盖子树外部对象、禁用的约束、未选中皮肤、路径和间接 Function 输入。
2. 对每条新失效引用返回对象 ID、依赖路径、触发限制的 Warp 和可操作原因。例如“发梢骨 C 正在给网格 M 配权。移入头部 Warp 前请先解除这项权重”。UI 禁用入口并展示原因，命令、SDK、导入和播放包准备独立校验，不能只做界面过滤。
3. 处理坐标转换。模型空间、骨局部 XY、Warp 参数坐标分开。反解以原支点为起点，沿手势起点所在分支持续跟踪，按新支点重算方向，反算局部角和缩放后再正向复核。折叠、多解、零缩放或奇异矩阵时保留最后有效预览，允许直接改局部数值。保持姿势的换父明确保证当前编辑态，涉及多轴格点、增量和轨道时逐项验证，无法满足保持范围就拒绝，不能只改 setup。
4. 全部检查通过后一次提交。失败保留父级、权重、选区、历史和原缓存。移出 Warp 后恢复符合条件的入口，绝不自动重建约束。复制粘贴、删除或提升子级、批量改父、锁定、原形恢复、Undo/Redo 共用校验和 ID 重映射。单独覆盖“移动祖先导致孙骨不合法”和“直接改变影响骨列表”两个方向。

### Editor、SDK 与脚本

- [模型树](../../crates/zipzi-editor-core/src/tree.rs)、[属性面板](../../crates/zipzi-editor/src/properties/bone.rs)、[画布控制](../../crates/zipzi-editor-core/src/control_edit.rs)共用 Bone 选区。只留一个新建骨骼入口。Warp 下可直接创建，树和属性面板标出受限原因及最近的 Warp。配权、建链、目标选择和路径选择共用能力查询。保留支点、角度、缩放、镜像、手柄和原形编辑。
- Parameter、Motion、Function、属性查询和关键点标记按 Bone ID 去重。覆盖普通形态、增量编辑、关联过滤、复制关键形和键间浏览。拖动复用同一编辑预览，只刷新依赖对象和相关控件。发布最终姿势给拾取、叠加层、坐标检查、挂点与截帧。
- 同步修改 [SDK 命令](../../crates/zipzi-sdk/src/authoring/commands/)、运行时查询、[观察坐标](../../crates/zipzi-observe/src/digest/coordinates.rs)、Python Local/Connected、[生成器](../../crates/zipzi-python/tools/generate.py)、样例和本地化。查询返回有类型父级、坐标空间、可用操作和拒绝原因。旧创建命令和专用选择器连同调用方一起删除。

## 文件边界

### Live2D 导入与回导

1. [Model3 入口](../../crates/zipzi-project/src/store/import.rs)与裸 MOC3 共用[解码器](../../crates/zipzi-moc3/src/decoder/transforms.rs)。第一遍分配文档 ID，建立全局 deformer 索引到 Bone/Warp 有类型引用、各类局部索引到目标 ID 的映射。第二遍直接创建 Bone 或 Warp，接回父级、Mesh、参数键表、颜色和 [BlendShape](../../crates/zipzi-moc3/src/decoder/blendshapes.rs)。保留 runtime ID 与配套文件引用。拒绝越界、重复和悬空引用，不依赖两种数组相同顺序。
2. 沿用[坐标换算](../../crates/zipzi-moc3/src/decoder/context.rs)。根位置乘 PPU，骨局部位置沿用源单位，直属 Warp 的支点保留参数坐标。反射画布下按父空间处理 Y 和角度，直属 Warp 的基准角额外修正 180°。每条分支首次遇骨时才将缩放乘 PPU，穿过 Warp 仍算同一条分支。原点增量、缩放增量、初始姿势和每个格点使用同一套单位。
3. 将 [Cubism 预检](../../crates/zipzi-core/src/cubism.rs)中整类拒绝 Bone 的条件改为逐项可表达性检查。完整扫描设置、父级继承、所有格点、增量和驱动，不能只看当前帧。可无损表示的 Bone 由[编码器](../../crates/zipzi-moc3/src/encoder/transforms.rs)临时生成 Rotation 记录，重建联合顺序、局部索引、父引用、键表和 runtime ID，逆转单位与反射。导出不改变文档。
4. 无法等价表示的非等比、剪切、继承、权重、约束、Slot/Skin、锚定和函数输出逐项报告对象路径与属性。独立检查模型、所选动作及完整导出包。不能把直接骨轨写成普通 `motion3` 参数曲线，也不能因另一段动作有骨轨而阻断独立的兼容参数动作。禁止丢数据、移除父级或自动烘焙。纯原生/Spine 骨不能仅凭默认姿势碰巧等比就放行。
5. 对照 [Spine 导出检查](../../crates/zipzi-spine/src/export/inspect.rs)。保留原生骨、Spine 继承、约束、路径、附件、权重和动画的现有往返。遇到 Warp 父级等目标格式不能表示的行为，使用同样粒度的阻断说明。

### 原生工程与播放包

遵循[原生工程格式](../../crates/zipzi-project/FORMAT.md)。只在文件边界解释历史数据。解码时先校验源版本及资源预算，再统一映射对象和引用，最后进行当前领域校验。写盘只走一种当前格式。

| 输入 | 处理及必须保留的数据 |
| --- | --- |
| v22、v23、v24 | 保留旧版分组 Mesh、字符串父引用和动画资产读取。先检查源文件不允许的骨架字段，再将旧 Rotation 映为 Bone，避免把解码生成的骨判为非法源数据。以 `rotated-warp.zipzi` 检查层级 |
| v47、v48 | 接受旧 Transform 和已有骨架并存。分别解析有类型的旧父级，保持已有骨、Slot、Skin、轨道与绑定身份。校验冲突，重写所有目标、原形及编辑器状态引用。以 `nearby-v48.zipzi` 和骨架混合用例验证 |
| 当前 v53 | 同一未发布分支只维护一套 v53 布局。同步更新[编解码](../../crates/zipzi-project/src/codec/)、Function 表、预算、格式说明和当前夹具。用改造前基线留存结果并由生成源刷新必要的开发夹具，不引入第二种过渡布局或历史开发版本迁移。禁止改写用户原文件 |
| `model.zzr` | 更新[播放包](../../crates/zipzi-rust/src/wire.rs)逻辑记录、大小预算和 schema 签名。已对外支持的旧包在解码边界按原签名读取，禁止复用改变含义的枚举序号。未知签名保持明确拒绝。重新准备能力与顺序，不保存某帧的世界矩阵 |

扩展[兼容性测试](../../crates/zipzi-project/tests/native_compatibility.rs)及旧版测试写入器。保留旧版夹具的源字段。调整 `legacy_transform_hierarchy_roundtrips_as_typed_geometry_parents`，分别断言旧文件的 Rotation 父引用和当前版的 Bone 父引用，子 Warp、Mesh 与变换结果都要核对。六个支持版本均走打开 → 另存当前版 → 重开 → 同输入回放。检查对象与引用、资源、外观、初始形、关键形标识、动作、场景几何和保存后无旧对象。保留损坏文件、错误版本及预算超限的负例。

## 实施顺序

各批在同一开发分支完成。内部接口与所有调用方一起改，按可独立验证的依赖拆分。涉及删除旧类型的部分必须原子切换，禁止为拆提交保留双写、别名或运行时选项。

| 批次 | 工作与依赖 | 验收条件 |
| --- | --- | --- |
| 0 · 固定基线 | 固定 `6549b174c` 的样本清单、文件摘要、输入、对象对应表和逐帧结果。补镜像、负缩放、跨 Part、混合层级、旧版文件和已有蒙皮夹具。将实测探针的比较逻辑落入可复跑的测试，私有模型留在本机 | 改造前能重现调研统计和反例。记录普通骨、Spine、Warp 蒙皮的耗时与内存。保存对照数据，不保留产品旧求值器 |
| 1 · 依赖与能力 | 在 Eval 实现拓扑排序、前段索引、全局结果表和引用校验，先用最小图验证。将现有骨架接入同一调度入口 | 纯骨和全受限图、跨 Warp 多次交错、乱序存储、环和受限目标有测试。普通骨数值与顺序不变 |
| 2 · 补 Bone 表达力 | 基于 1 补精度、方向继承、外观、离散镜像、增量、Part 策略和参考平面。先用原生构造用例验证 Core、共享播放、属性编辑及导出判定 | 合成骨链覆盖原特性。手算结果、完整和增量路径一致。既有蒙皮与物理无回归 |
| 3 · 统一切换 | 基于 2 一次接入混合父级、MOC3 双向映射、旧版解码、v53、播放包和全部对象消费者。删除运行时 Rotation 类型、采样分支、专用命令、UI 入口和生成接口。同步更新脚本及示例 | 工作区可构建。样本全部产生真实 Bone，六版原生往返和可表达的 MOC3 往返通过，SDK 能创建、查改、保存与播放 |
| 4 · 编辑体验与回归 | 完成保持姿势换父、反解失败提示、连续预览、原形和多选操作，逐项验证约束与权重禁用入口。对照共享播放、独立包、编辑器和脚本 | 下表全部通过或明确标出待补平台和样本。清理遗留文案、注册项与测试依赖，记录复验数据后再归档 |

**优先验证的风险**是受限骨的求值时点、已有蒙皮的参考空间和可逆回导。外观与 BlendShape 在第 2 批同步做，不能留到导入切换后补。若回归失败，保留失败样本和最小反例，回退未发布的整批改动。旧基线只用于对照，不提供两套生产导入路径。

### 删除清单

- [契约](../../crates/zipzi-contract/src/)清除 `TransformKind::Rotation`、`TransformData::Rotation`、`RotationPose`、`RotationKeyform`、`RotationGrid`、`SceneTrack::Rotation`、`DeltaKeyforms::Rotation`、`BlendShapeTargetKind::Rotation`、`Target::Rotation`、`PropertyKey::Rotation`、`RotationChannel` 和专用局部坐标、保持子级操作。变形器集合仅保留 Warp，去掉失去作用的单分支逻辑。
- Core、Animation、Eval、Runtime、Observe 清理旧 ID 表、独立求值槽、原形引用、编辑器状态中的 `rotation_bone_lengths` 等显示表及能力查询。检查所有引用枚举的序列化、复制、删除、选择、预算和增量失效处理。
- Editor、SDK、Python、测试工具和示例移除 `create_rotation_transform` 一类入口、图标、快捷键、菜单和专用检查器。搜索剩余引用并按用途复核。仅文件边界、对应格式测试和历史记录可描述旧对象。保留 `BoneChannel::Rotation`、局部角、物理旋转、Spine 旋转轨和通用旋转工具。

## 验收矩阵

以下均为**待实施的验收项**。调研中的混合原型使用了旧采样，未保存完整 Bone 文档，也未验证镜像和非正缩放。原型结果只能用来定基线。

| 范围 | 用例 | 通过条件 |
| --- | --- | --- |
| 导入结构 | 13 个文件，分别覆盖裸 MOC3 和有配套文件的 Model3 | 共 596 根对应骨，88 根普通、508 根受限，保留 120 条 Warp 直属边、全部原 ID 对应表、Part 及参数关联。零 Rotation 的文件不新增骨 |
| 混合层级 | Haru 键间支点、两版 Mao 外观、Ren 几何、大肥鱼形变、深层交错、全受限骨、无骨、纯 Spine | 格点与键间都对照，分别输出最大误差所在的文件、输入、对象、点序和所属链。删改父级后增量结果等于重新准备的结果 |
| 数学与外观 | 镜像切换、负值过零、极小缩放、多圈、PPU、双向画布、边界外推、范围外禁用、跨 Part、叠加和相消增量 | 无 NaN 或跳帧，支点与轴方向符合独立期望，离散位完全相同。父子外观只叠一次，权重不传色，Glue、蒙版和离屏效果一致 |
| 合法与非法引用 | 普通骨驱动上游 Warp 和下游带权几何。尝试受限骨影响 Mesh/Warp/路径、作 IK 目标、间接输入、创建环、换父和粘贴 | 合法组合无双重位移。非法操作指出完整原因，文档无变化，Undo 不多一项。恢复合法父级后 UI、SDK、播放能力一致 |
| 文件与动作 | 六版原生保存重开，MOC3 导入 → 原生保存重开 → 回导再导入，兼容与不兼容的 Motion/Spine 各一组 | 逐项核对参数表、稳定引用、原形与最终几何。预期阻断逐对象可见且无半成品文件。回导后再编辑能反映新值，排除仅回写源文件 |
| 交互 | 创建、拖动支点、旋转、缩放、改父、单键和联合键、外观、增量、权重与约束工具、撤销重做 | 从真实 UI 入口分别测开始、连续移动、释放、取消和 Undo。连续帧候选、呈现结果与相关控件同步，不重建无关投影、不通知整个编辑器 |
| 播放和性能 | Core、SDK、Editor、独立 Rust 包同输入，覆盖连续播放、子步、跳转、重置、循环、隐藏后恢复、冷启动与热帧 | 顶点、挂点、世界矩阵、显隐和顺序对齐。普通骨链仍只求一次。记录准备耗时、内存、每帧耗时、交互延迟和重建次数，与第 0 批及[共享内核验收](../archive/plans/shared-playback-kernel/verification.md)同环境对照 |

### 固定样本比较

- 12 个含 Rotation 的文件分别采默认值、各轴同时取最小值、最大值、中点和 32 组联合参数，共 432 帧，包含隐藏几何。每文件重新取 `u32` 种子 314159265。除默认帧外，按文档参数顺序每轴执行 `s = 1664525 × s + 1013904223 mod 2³²`，前三个固定输入也推进状态。随机比例用 `(s >> 8) / 16777216`，映射到各轴范围。
- 以改造前的 Zipzi 完整求值为基线，共比较 4,138,236 个顶点位置。原型最大偏差 0.008954。建议固定样本的顶点、支点、Warp 格点最大欧氏距离各 ≤ 0.01 模型单位，外观各通道绝对差 ≤ 10⁻⁶，启用、可见、绘制及渲染顺序差异为零。保留所有更严格的现有测试。另测每条绑定的关键点和区间中点，不能靠平均误差通过。
- 几何比较不等于像素验证。对代表帧固定画布、贴图、着色和后端，比较最终图像，单独复查遮罩边缘、透明与颜色。能使用 Cubism Core 时再对回导文件做独立对照，报告中区分 Zipzi 基线、Core 与截图结果。

### 复验入口

从仓库根目录按批次选用下列现有入口。新用例加入对应目标，先用具体用例名过滤，再执行整组。遵循[界面性能要求](../references/ui-performance.md)，记录实际执行的平台与跳过项。

```sh
# 领域模型、变换、约束与蒙皮
cargo test --locked -p zipzi-contract
cargo test --locked -p zipzi-eval --lib
cargo test --locked -p zipzi-core --test skeletal_rig --test transform_tests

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
./tools/test-editor.sh ui headless_tests::ui_performance::create_bones
./tools/test-editor.sh ui headless_tests::ui_performance::bone_keyform
./tools/test-editor.sh ui headless_tests::ui_performance::bone_weights
./tools/test-editor.sh ui headless_tests::ui_performance::constraint_workflow
./tools/test-editor.sh ui headless_tests::ui_performance::skinned_mesh
```
