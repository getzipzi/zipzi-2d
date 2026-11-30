# Zipzi Modeling 骨骼与 Warp 融合方案

**状态：实施中。** 调研基线为原生文档 v25、代码 `0c1ba97a`。目标是让新模型可以用 Bone 完成关节运动、用 Warp 完成局部塑形，并能在同一套 Modeling 工具里检查和编辑导入的 Spine 骨架。阶段 1–3 已落地。普通 Mesh 和 Warp 可绑定到同一 Rig Part 的 Bone，Slot 可以在这些 Mesh 之间换装。v27 将刚性附件的槽骨父级显式写入网格，当前原生文档写入 v34。[数值实验与迁移边界](#数值实验与迁移边界)

## 数值实验与迁移边界

Cubism 中，Rotation 父级可以带动 Warp 整体转动。反向组合也有独立用途：Warp 变形会改变子 Rotation 的原点和朝向，其下图形仍可保持刚性。Zipzi 的旧求值器对 Warp 子级变换格点；对 Rotation 子级则变换原点、估计父级方向并继承缩放。Bone 的普通 FK 直接复合父子仿射基。父节点同样叫“旋转”，在镜像层级中会出现不同结果。[Live2D 父子层级手册](https://docs.live2d.com/en/cubism-editor-manual/combintion-of-parent-child-relation/) · [Zipzi 变形层级求值](../../crates/zipzi-core/src/evaluation/transforms.rs) · [Bone FK](../../crates/zipzi-core/src/skeleton.rs)

[数值实验](../../crates/zipzi-core/examples/compare_warp_parents.rs) 可用下列命令独立运行。左侧创建原生文档并求完整的旧 `Rotation → Warp → Mesh` 帧。右侧用真实 Bone FK 变换同一组格点，再调用现有 Warp 插值。两侧共用 Warp 算法，比较的变量是父空间。实验中的三种表情直接改变一个格点；没有经过参数绑定、动画混合或视口输入。

```sh
cargo run --locked -p zipzi-core --example compare_warp_parents
```

| 问题 | 输入与实测结果 | 设计含义 |
| --- | --- | --- |
| 单层 Bone 能否承接 Rotation 的几何变换 | 基准角 17°，4 个姿势角、3 个缩放、4 组轴镜像、3 个格点形状、2 种 Warp 插值，共 288 组。每组取格内、边界及格外共 42 点，最大格点距离 0.00000900，最大顶点距离 0.00001144 个模型单位 | 这组输入上可以复用 Warp。映射须把基准角计入旋转、把镜像计入有符号轴缩放。数值为本机观察值，不能据此为所有模型设定误差上限 |
| 能否批量替换嵌套 Rotation | 父节点 X 镜像，子节点姿势为单位变换。子节点局部点 (1, 0) 经旧 Rotation 链得到 (1, 0)，经普通 Bone 链得到 (−1, 0) | 即使 setup 只有两个节点，逐节点复制字段也能改变轮廓。旧工程保留原有继承语义 |
| Warp 的修形放在蒙皮前后是否相同 | 两骨各占 50%，绑定时坐标系重合，姿势角为 0° 和 90°。绑定空间 +X 一单位经过蒙皮得到 (0.5, 0.5)，蒙皮结果在模型空间 +X 一单位得到 (1, 0) | 两种修形需要不同的存储空间、编辑手柄与插值规则 |

### 实现路线取舍

| 路线 | 能直接交付的能力 | 代价与选择 |
| --- | --- | --- |
| 给空间父引用加入 Bone | 普通 Mesh 单骨绑定、任意已有 Warp 子树跟随 Bone。用户可以在树和画布中选骨、改 setup、拖格点 | 改动集中于父空间解析和每帧求值顺序。优先做这个原型 |
| 把所有旧 Rotation 转换成 Bone | 理论上可统一创作入口和文档节点类型 | 镜像反例、Warp 父级、参数曲面、BlendShape、外观继承、原始形状和导出都要逐项映射。可做显式的子树转换，先检测可表达性 |
| 给 Mesh 增加任意顺序的变形栈 | 可表达蒙皮前塑形、蒙皮后修形等更广泛的组合 | 每一层都要定义输入空间、输出空间、逆向编辑和约束依赖。现阶段没有证据表明表情 Warp 和头骨跟随需要开放任意顺序 |

## 文档里各对象负责什么

| 对象或关系 | 完成后的职责 |
| --- | --- |
| Document / Part | 文档持有 Mesh、纹理资源、参数、变形器、动作和一个可选 Rig。Part 管组织与启用状态。首版在同一 rig Part 内建立新的骨骼绑定，首根 Bone 创建 Rig，后续 Bone 归入同一根骨下。 |
| Bone | 提供二维局部坐标系。父骨、setup 姿势和继承模式决定 FK，参数与动作改变局部姿势，约束产生最终世界矩阵。新建关节统一使用 Bone。 |
| Warp / 旧 Rotation | Warp 保存格点和参数关键形，可在模型空间、既有 Deformer 或 Bone 下工作。旧 Rotation 保留原有父级、关键形、镜像和外观继承行为。 |
| Mesh | 保存几何、顶点 ID、UV 和材质。每个 Mesh 每帧只有一种确定的顶点计算方式。普通 Mesh 可以直接跟随单骨，或经 Warp 变形。 |
| Slot / Skin / Attachment | Slot 归属骨，控制当前占位符、颜色和槽顺序；Skin 把占位符解析到 Attachment，并可激活骨与约束。可绘制的 Attachment 引用 Mesh。骨骼绑定可单独使用；需要换图、换肤或槽级绘制顺序时才创建 Slot。 |
| 参数与动作 | 模型参数通过参数轴和关键形驱动 Bone、Warp。动作库继续关联已有 RigClip。一次 Modeling 拖动写入当前选定的 setup 或参数关键形；播放动作只产生当帧姿势。 |

**建议的数据改动。** 给普通 Mesh 和 Warp 的空间父级使用带类型的引用，区分模型根、旧 Transform 和 Bone。SDK 的几何空间增加带稳定骨 ID 的 BoneLocal，与模型坐标和 WarpParameter 区分。加入以骨 ID 为目标的参数绑定。首版沿用加权附件的逐影响绑定点，slot 的默认刚性附件仍可从所属骨取得父空间。持久化时每条绑定只有一处可编辑来源；Core 准备求值时将这些表示解析为下面的路径。[现有空间契约](../../crates/zipzi-contract/src/authoring/modeling_query.rs) · [Rig 与权重结构](../../crates/zipzi-contract/src/skeleton.rs)

| 几何路径 | 顶点或格点的解释 |
| --- | --- |
| 普通 Mesh → 模型或旧 Deformer | 沿用原有 Mesh 关键形、BlendShape 与变形层级。 |
| 普通 Mesh → Bone | 顶点位于该骨局部空间；最终骨矩阵作用一次。 |
| Mesh → Warp → Bone | Mesh 顶点位于 Warp 参数空间；Warp 格点位于骨局部空间。骨矩阵变换格点，Warp 用这些格点插值得到最终顶点。 |
| Slot 选中的刚性附件 | 默认取 slot 骨。若 Mesh 已显式绑定到骨或 Warp，使用该绑定求几何，slot 只在其上施加选择、颜色和绘制顺序。 |
| 加权附件或加权路径 | 按顶点 ID 读取每项影响的骨、权重和局部绑定点；源 deform 偏移按原影响顺序作用。带多骨权重的网格继续走这条路径。 |

给已有 Mesh 添加换装时，操作接管该 Mesh 的显示归属，切掉附件后原位置不再绘制一份独立副本。保留当前独占规则，防止多个槽同时写同一张 Mesh。编辑器应分别提供“移到 Part”“修改空间父级”“映射到皮肤”三种操作，并在预览中说明会改变的位置、几何或可见性。换肤时，两个候选 Mesh 可以使用不同的几何绑定。Path 等控制附件可直接提供加权点供约束求解。[Spine Slots](https://esotericsoftware.com/spine-slots) · [Spine Skins](https://esotericsoftware.com/spine-skins)

## 一帧怎样求值

1. **采样驱动。** 先确定当帧模型参数值，再从 setup 与参数关键形得到骨局部基础姿势和 Warp 格点。骨的平移、旋转、剪切使用动作偏移，缩放使用动作倍率。例如 setup 为 20°、参数偏移为 +10°、动作偏移为 +15°，约束前得到 45°。在首键之前或没有该通道时，保留参数姿势。队列混合的各动作使用同一帧的参数基础。
2. **求骨架。** 根据皮肤层与离散动作选择激活骨、控制附件和约束；做 FK，再按已编译的约束顺序求解 IK、Transform、Path 和物理。每个物理子步使用该时刻的参数与动作姿势。参数、setup 或皮肤改变后，使受影响的物理检查点失效。新增跨系统依赖方向为 Bone 驱动 Warp；求解中的加权路径继续使用 rig 自身数据。
3. **求格点和几何。** 把约束后的骨矩阵交给依赖它的 Warp 与刚性 Mesh。旧形变、单骨、Warp 或多骨蒙皮各自完成所属 Mesh 的顶点计算。应用附件选择、外观与绘制顺序，继续处理 Glue、遮罩与渲染。关闭 Mesh 或 Part 仍影响最终输出。Modeling 的眼睛和“显示骨架”开关只控制工作区视图。
4. **复用同一帧结果。** Canvas 绘制、拾取、选中轮廓与 Properties 的世界坐标查询使用同一文档快照和姿势结果。视口拖动把模型点反解到目标父空间，再写入 Draft。模型根坐标、骨局部长度、Warp 参数坐标和贴图 UV 分别标识。

Core 改动集中在当前先求 Deformer、随后执行 rig.apply 的交界处。建议单独准备当帧骨矩阵，再让不同几何路径消费；保留旧文档的求值顺序与数值语义作为对照。现有动作混合从 setup 姿势开始，接入参数后要覆盖交叉淡化、旋转最短弧和负缩放。[帧求值入口](../../crates/zipzi-core/src/evaluation/evaluator.rs) · [附件求值](../../crates/zipzi-core/src/skeleton/rig.rs) · [动画采样和混合](../../crates/zipzi-animation/src/skeletal.rs) · [通道语义](../../crates/zipzi-contract/src/skeleton/animation.rs)

## Modeling 的三个入口

| 入口 | 首版交互 |
| --- | --- |
| Tree | 在所属 Part 下定位 Rig。骨按父子展开，骨下展示 Slot 与占位符；Skins 分支展示映射，Constraints 分支按执行顺序展示。几何关系可从 Mesh 定位到 Bone 或 Warp，槽的全局绘制顺序单独呈现。一个对象在多个视图出现时共用一个 ID。 |
| Properties | Bone 显示父骨、长度、继承模式、可编辑局部 setup 和只读求值结果；区分 setup 编辑与参数关键形编辑。Mesh / Warp 显示空间父级和绑定方式。Slot 显示 setup 占位符、颜色和槽顺序，Skin 可编辑附件映射和激活层。约束可检查类型、目标和执行顺序。 |
| Canvas | 提供骨骼叠加、骨和格点拾取、选择高亮、setup 变换与 Warp 格点编辑；零长度骨有可拾取的关节点，负骨长保留朝向。选择 Slot 高亮当前附件，空槽仍可定位所属骨。选择 Skin 查看其映射，显式激活才改变预览。 |

新建、绑定、换父、编辑映射和撤销均使用 Core / SDK 的同一套原子编辑命令。首次绑定时，用 setup 姿势下新父级的逆矩阵把模型点换算到局部空间，保持画布位置。零缩放仍允许正向显示。重挂已有参数关键形时，检查格点、子网格及其插值区间；不能保持声明的形状时返回对象和原因并保留原稿。父矩阵不可逆或 Warp 反解存在歧义时，画布仍可查看，禁止提交不确定的拖点结果。删除或复制骨子树时，按稳定 ID 检查和处理 slot、约束、权重、参数、动作及新增的空间父引用。[重挂父级的误差分析](../../crates/zipzi-core/src/model_validation/conversion/reparent/residual.rs)

## 兼容范围与取舍

- **原生文档。** v26 在 Mesh 的 `deformer_id` 和 Warp 的 `parent_id` 中用 `{"bone_id": "…"}` 表示骨父，空串表示模型空间，字符串 ID 指向旧 Transform。v27 将旧刚性附件隐含的槽骨父级写入 Mesh。v36 在 Mesh 属性和 Transform 记录中统一写入 `geometry_parent`，用 `kind` 和 `id` 指定父级，模型空间省略该字段。v22–v35 可继续打开，已有 Warp、Rotation 和加权附件沿用各自的数据。验收要覆盖旧工程打开、保存为新版、重开以及新混合工程的撤销和往返。
- **Cubism。** 现有 Rotation 继续支持读取、编辑、求值和旧工程导出。Modeling 可分别新建 Bone 和 Cubism 旋转变形器。显式转换时，需核对参数关键形和启用状态、透明度、乘色及屏幕色的继承。多个顶层 Rotation 迁入同一骨架时，还须处理单根骨和跨 Part 归属。含新混合绑定的 MOC3 / CMO3 导出沿用相应格式的可表达性检查，报告受影响对象。目前 MOC3 编码拒绝带 rig 的模型，CMO3 检查报告损失。要支持反向转换，须用目标格式重开并比对几何与外观。[外观继承](../../crates/zipzi-core/src/evaluation/selection.rs)
- **Spine。** 保留现有 JSON / skel 导入、骨继承、约束、linked mesh、sequence、deform 及换肤语义。含原版 deform 轨道或 sequence 位置帧的刚性附件改挂 Warp 时，两者局部空间不同；首版对需要重映射这些数据的操作给出诊断。普通刚性附件换装优先打通。导入后继续校验 Mesh 的唯一引用、所属 Part 与绘制顺序分组，按原 ID 解析 linked mesh、sequence 几何帧与 deform 轨道来源。
- **交付范围。** 首版支持单骨带 Warp 与现有多骨附件在同一模型中共同工作。时间轴骨骼关键帧创作、多 rig 以及跨 rig 绑定另行规划。

### 多骨网格的修形空间

Spine 每个影响项保存独立的骨局部坐标。加权顶点的计算是 `Σ wᵢ · Bᵢ(t)(pᵢ + dᵢ(t))`，其中每个影响项都可有自己的 deform 偏移。只保留一套 Mesh 模型空间顶点无法重建任意导入文件的全部绑定数据。即使将来更改权重的所有者，也需保留绑定点、顶点 ID、影响顺序和 linked mesh 的轨道语义。[Spine 权重与重绑](https://us.esotericsoftware.com/spine-weights) · [Zipzi 蒙皮](../../crates/zipzi-core/src/skeleton/skinning.rs)

两种值得后续原型验证的操作如下。**改绑定形状**可以在同一个绑定空间求出 Warp 位移，再用各骨绑定矩阵的逆线性部分，将该位移转换到每个影响项的局部空间；遇到不可逆绑定矩阵要定义重绑策略。**改弯肘后的轮廓**则需要显式的修形参考空间，例如前臂骨，并在蒙皮后施加位移。该手柄在换姿势后应如何跟随、与 Glue 谁先执行，都应记录在操作语义中。glTF 的逐顶点 morph 位移在蒙皮前应用，可用来对照第一种语义；它使用共同顶点与逆绑定矩阵，和 Spine 的影响项数据存在区别。[glTF 2.0 Morph Targets 与 Skins](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#_morph_targets)

## 实施与完成条件

首批实现保留 v25。Modeling 对象树、Properties 和选择工具共用骨骼对象 ID。选择工具可以显示及拾取骨骼，骨名、骨长和 setup 变换从 Properties 编辑。首次新建 Bone 可在同一次编辑中创建所属 Part 与 Rig，后续 Bone 接到选定父骨的末端。已有 Spine 附件继续走原生 rig 求值。

阶段 2 已接入 Modeling。选中普通 Mesh 或 Warp，可在 Properties 的「空间父级」选择同一 Rig Part 的骨骼，也可在变形树拖入 Bone。换父使用约束后的 setup 骨矩阵转换基形、参数关键形和 BlendShape 位移，Warp 的 Bézier 控制点同步转换，子网格保留原来的格内坐标。换父在一次历史操作中生效。目标父空间不可逆或误差超过容差时保留原有模型。逐帧求值使用当帧约束后的骨矩阵，画布拖点按显示的父空间逆算。骨父 ID 可由 `DocumentState::geometry_space` 查询。[建模回归](../../crates/zipzi-editor-core/tests/cases/scene_creation.rs) · [骨骼求值回归](../../crates/zipzi-core/tests/skeletal_rig.rs)

阶段 3 已接入 Modeling。选 Bone 创建 Slot 时会生成同名的 setup 占位符，也可选 Slot 再添加占位符。Slot 属性可以设为空、改色或调整默认绘制顺序。Skin 属性按「Slot / 占位符」编辑映射。第一个 Skin 是默认回退层，后续激活的层优先级更高。只选中 Skin 方便检查映射，显式激活才改变预览。删除一条映射后，解析继续向低优先级的皮肤查找。

映射同一 Rig Part 的现有 Mesh 时，模型空间下的 Mesh 会保持画布位置绑定到槽骨，已有 Bone 或 Warp 父级的 Mesh 保留原来的几何路径。一个 Mesh 归一个 Slot，可以在该 Slot 的多个 Skin 和占位符之间复用。未选中附件保留顶点身份并停止绘制。加权 Mesh、带导入 deform 轨道或逐帧替换顶点位置的附件保留原有空间。只有 UV 换帧的序列可更换几何父级。建模回归覆盖换肤、转头、颜色、空槽、默认回退、显式槽顺序、撤销和保存重开。[编辑器回归](../../crates/zipzi-editor-core/tests/cases/scene_creation.rs) · [原生版本兼容](../../crates/zipzi-project/tests/native_compatibility.rs)

| 阶段 | 主要改动 | 可独立验收的结果 |
| --- | --- | --- |
| 1 · 现有 rig 进入 Modeling | Editor Core 的对象索引、树投影、统一选择；Properties 与骨骼叠加 | 在现有 v25 文件中点骨、定位 slot、检查 skin 和约束；树与画布双向选中、编辑 setup、撤销和重开均一致。可先交付。 |
| 2 · 新建与单骨绑定 | Contract 定义空间父引用和坐标查询；Core 验证及求值；Project 编解码；SDK 命令和建模工具 | 从空文档创建骨链，将普通 Mesh 和 Warp 挂到头骨，绑定前后画面连续。旧 Rotation 与新 Bone 的单层样本逐点对照，覆盖格内、格外、镜像和近零缩放。 |
| 3 · 换装与绑定协作 | Slot / Skin 的创建、映射编辑与激活；刚性附件几何路径选择 | 同一眼睛 slot 在蓝眼、棕眼和空槽间切换；在旋转后的头部检查顶点、格点和 draw order，捕获重复乘骨矩阵或重复绘制。 |
| 4 · 参数驱动和播放一致性 | Bone 参数关键形、动作混合基准、物理缓存失效、管线共用 | 单独、组合拖动 AngleX 和 Smile，修改并撤销参数关键形；播放、交叉淡化和从相同历史回放到同一时刻，比较矩阵、顶点和附件。 |
| 5 · 兼容与性能验收 | 旧格式往返、导出诊断、热点和缓存测量 | v22–v25 及新混合工程均通过保存重开。复制、删除父骨并撤销后核对引用 ID 和几何，使用既有 Cubism 样本验证旧 Rotation 的导出往返。记录同一仓库样本在旧、新实现中的帧耗时和拖点刷新耗时，确认一次请求中骨矩阵复用于显示与拾取。 |

日常验收数据放在仓库内。使用小型头部模型覆盖从零建模，用既有 Spine 4.2.43 样本覆盖导入，另加嵌套镜像与加权袖子覆盖已知边界。数值门限按模型尺度和独立基线设定。完成判据是建模师能在同一份保存后重开的工程里，**绑帽子、转头、捏笑脸、换眼睛，并播放已有动作**；Tree 选中的对象、Properties 中的值和 Canvas 上的几何在每一步都对应得上。[仓库内 Spine 样本](../../fixtures/spine_compat/dating) · [现有兼容性测试](../../crates/zipzi-project/tests/native_compatibility.rs)

调研运行了 Core 的 `transform_tests`、`skeletal_rig` 和 Project 的 `spine_dating`、`native_compatibility`，共 14 个现有用例通过。这些用例验证原始行为。阶段 2 已补充混合文档往返与视口拖点逆解用例。参数和物理的联合采样、大模型耗时与 Cubism 反向导出留待后续阶段。
