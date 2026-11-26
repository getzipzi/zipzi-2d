# Zipzi 统一原生创作模型重构方案

**阶段 1–5 的原生模型已实现，当前格式为 v35。** 本文以 `9d440bf3`、原生文档 v27 为基线。目标是让手工创建、Cubism 导入和 Spine 导入的角色都进入同一套 Zipzi 原生文档模型。来源格式的版本差异由导入器处理，导出器按目标格式的表达能力检查具体对象。

验收时可以让作者导入一个带挥手动作的 Spine 角色，在前臂骨下添加袖口 Warp。从一个空动作开始，作者可直接在 Timeline 给前臂旋转和袖口 Mesh 的顶点形变打键，无需先建参数或绑定参数。随后加一个控制前臂和袖口的参数，原有动作键仍在参数驱动的基础上生效。参数键、骨骼键、deform 键和换装键可以一起改时。复制动作、删除原件、保存重开，副本应保留完整动画。手建同样的角色或给 Cubism 角色添加同样的骨骼后，编辑器和 SDK 应提供相同的操作。[Modeling 骨骼与 Warp](modeling-rig-warp.md) · [骨骼动画与导入基线](native-skeletal-animation.md)

## v27 基线中的四个边界

| 从用户操作追到代码 | v27 行为 | 重构切口 |
| --- | --- | --- |
| 修改一根骨骼的 setup 或图标 | 骨、槽、皮肤等 ID 已参加文档全局去重。SDK 克隆整份 Rig，按 ID 找骨后写回，Core 将 Rig 根变更计入静态帧输入。Editor 能选 Bone，共享 Contract 的对象类型还无法表达它。 | 沿用对象 ID，将骨骼纳入现有的按记录写入、引用、锁定和失效机制。[骨骼写入](../../crates/zipzi-sdk/src/authoring/commands/resources.rs) · [身份校验](../../crates/zipzi-core/src/state/validation.rs) · [Contract 对象类型](../../crates/zipzi-contract/src/authoring/capabilities.rs) |
| 在时间轴查看和复制导入动作 | Spine 导入器创建 MotionClip 并注册，实际骨骼轨道保存在按名称索引的 rig.clips。MotionClip 与 RigClip 各有一份事件表示。时间轴投影遍历 clip.tracks，Core 复制、删除动作时显式同步两份数据。 | 让 MotionClip 持有完整动作，给可编辑轨道、键和事件稳定身份。[动作导入](../../crates/zipzi-spine/src/clips.rs) · [时间轴](../../crates/zipzi-editor-core/src/timeline/projection.rs) · [动作编辑](../../crates/zipzi-core/src/state/motions.rs) |
| 将 Mesh 或 Warp 挂到 Bone | 求值器已把约束后的骨矩阵交给 Transform 和 Mesh。磁盘从 v26 起支持带类型的骨父级，SDK 可查询 BoneLocal。部分写入与校验仍通过字符串查 Transform、再查 Rig 中的 Bone，并检查所属 Part。 | 复用已有坐标空间和转换算法，在 Contract/Core 集中表达空间父级及合法组合。[父级编码](../../crates/zipzi-project/src/codec/types.rs) · [空间查询](../../crates/zipzi-core/src/state/inspection.rs) · [父级校验](../../crates/zipzi-core/src/model_validation/meshes.rs) |
| 修改带权重网格的拓扑 | Mesh 拥有顶点 ID，Attachment 持有逐骨影响的权重和局部绑定点，RigClip 的 deform 按绑定点顺序取值。拓扑替换命令显式接收普通绑定、BlendShape 和 Glue。 | 把蒙皮和 deform 纳入同一次拓扑依赖分析与提交。[拓扑写入](../../crates/zipzi-core/src/state/topology.rs) · [蒙皮求值](../../crates/zipzi-core/src/skeleton/skinning.rs) |

## 目标所有权

| 原生对象或关系 | 持久化职责 |
| --- | --- |
| Document 与 Part | 文档按稳定 ID 持有骨、槽、皮肤、附件和有序约束。Part 表达组织归属，Bone 显式引用所属 Part。阶段 5 移除阶段 1–4 暂留的 Rig 分组及其对象 ID。骨链、几何空间父级和约束顺序继续分别表达。 |
| Bone、Warp、Rotation 与空间父级 | Bone 保存局部 setup、父骨和继承模式。Warp 保存格点，Rotation 保存其原点、角度、镜像和外观继承语义。带类型的空间父引用说明坐标由谁解释。树上的组织归属、空间父级、绘制顺序分别编辑。 |
| Mesh、控制形状与蒙皮绑定 | 几何持有拓扑和稳定顶点身份。蒙皮绑定指向目标几何，记录每个顶点有序的骨 ID、权重和骨局部绑定点。加权 Mesh 可以直接创建绑定；路径控制形状也可消费同一种绑定数据。 |
| Slot、Skin 与 Attachment | Slot 保存骨引用、占位符、颜色与默认槽序。Skin 保存占位符映射、激活骨与激活约束。Attachment 引用 Mesh 或控制形状。保留源序列帧、共享 deform 来源及其作用空间，使换肤、路径约束和 linked mesh 可以正确求值。 |
| 参数绑定、MotionClip 与约束 | 参数绑定按参数轴和关键形采样，MotionClip 按时间持有轨道和事件。两者使用一致的对象 ID 和属性定义，例如某根骨的局部旋转。连续数值、离散选择、有序槽列表、稀疏 deform 和物理 reset 各有适合的载荷与采样规则。约束持有作用对象、目标、顺序和激活条件。 |

Core 继续使用不可变 DocumentState、DocumentBuilder 和 WriteSet。SDK Draft 负责原子提交与撤销，Editor、Runtime 和 Python 通过共享契约访问对象。PreparedRig 等按索引编译的结构可以继续服务求值，所有索引均从快照派生。导入时可保留往返所需的源标识和元数据，常规编辑根据原生对象类型、能力和引用工作。[现有记录容器](../../crates/zipzi-core/src/state/records.rs) · [包职责](../../MONOREPO.md)

## 一帧的合成语义

1. 在当前时间采样动作中的参数轨，结合预览输入和现有参数驱动规则，得到当帧参数。骨局部姿势、Mesh 基础形状以及 Warp 格点从各自的 setup 开始，按已有参数绑定采样关键形。参数绑定可选。
2. 将骨骼动作通道混入当帧局部基础姿势，平移、旋转和剪切加偏移，缩放乘倍率。Mesh deform 键也只记录当前动作贡献的偏移。普通 Mesh 在自身几何空间把偏移加到当帧基础顶点，再经过父空间变换。加权 Mesh 在绑定空间合成参数修形和动作 deform，再按各骨局部绑定点及其权重蒙皮。首键之前，动作的偏移为零、缩放倍率为一。交叉淡化的动作共享同一时刻的参数基础姿势和形状。
3. 解析皮肤、槽和控制附件，确定活动骨与约束；在 FK 后按既有顺序求解 IK、Transform、Path 和物理。加权路径按求解到该约束时的骨矩阵取点。物理子步应采样子步时刻的驱动值，倒带与换肤须重建相应历史。
4. 将最终矩阵用于依赖它的 Warp、刚性几何和加权网格，按几何绑定解释顶点与 deform。随后完成槽的显隐、颜色、序列、排序以及 Glue、遮罩和渲染。预览、拾取和画布逆向编辑使用同一快照、同一姿势对应的坐标空间。[帧求值](../../crates/zipzi-core/src/evaluation/evaluator.rs) · [路径与约束求解](../../crates/zipzi-core/src/skeleton/rig.rs) · [动作与物理预览](../../crates/zipzi-animation/src/motion_preview.rs)

两个数值反例约束迁移设计。父级 X 镜像、子级单位变换时，局部点 (1, 0) 经旧 Rotation 链得到 (1, 0)，经普通 Bone 链得到 (−1, 0)。旧文档必须保留 Rotation 继承语义。两骨各占 50%、姿势分别为 0° 与 90° 时，绑定空间沿 X 修形一单位，蒙皮后得到 (0.5, 0.5)；模型空间在蒙皮后沿 X 修形得到 (1, 0)。因此新增修形能力时，要同时定义存储空间、求值阶段和编辑手柄的逆向映射。[可运行的数值样例](../../crates/zipzi-core/examples/compare_warp_parents.rs)

## 分阶段交付

| 阶段 | 首批改动 | 可观察的完成条件 |
| --- | --- | --- |
| 1 · Bone 成为文档对象 | Contract 补 Bone 引用与操作，Core 为 Bone 增加按 ID 的记录、写集和依赖查询。将 SDK 的创建和属性修改、Editor 选择及属性面板接到同一路径。将显示属性变更和参与求解的 setup 变更分别失效。由 codec 在读写边界映射 v27 的 rig.bones。 | 同一个 ID 可由编辑器和 SDK 查询；修改骨图标可撤销且复用几何求值布局。改 setup 只记录实际编辑的对象，依赖它的子树重新求值。删除被引用骨时给出依赖及处理结果。既有 Bone → Warp → Mesh 帧和 v27 往返通过。 |
| 2 · 动作拥有全部轨道 | 将 RigClip 的轨道及完整事件迁入 MotionClip。时间轴、播放、复制、改时、删除和脚本使用同一份记录。曲线可复用采样实现，保留 Spine 的有序内部采样点、同时间键顺序、首键前行为和离散切换规则。 | 同一动作的参数、骨骼和换图键可一起改时、撤销。复制后删除原件并重开，副本姿势、当前附件、绘制顺序和事件载荷与原件相符。事件每次越过边界只触发一次。 |
| 3 · 骨骼直接打键与参数驱动 | 接通骨局部通道的 Timeline 和 SDK 写键操作。复用参数网格实现骨姿势关键形。建模预览、动作编辑预览和播放共享基础姿势计算，接入有序约束及物理检查点失效。 | 无参数时可从空动作给前臂打键。加入参数后，用同一参数驱动前臂和袖口 Warp，骨骼动作继续叠加。在首键前、精确键时、交叉淡化和倒带时核对骨矩阵及袖口顶点。给定相同输入和历史，连续播放与重放结果一致。 |
| 4 · Mesh deform 直接打键与独立几何绑定 | 接通以 Mesh 几何为目标的 Timeline 和 SDK deform 写键操作。将蒙皮从 Attachment 提取成几何绑定，将权重、deform 与序列位置加入拓扑编辑的依赖集合。Slot、Skin、控制附件和绘制组迁入相应对象操作，逐项移除整份 set_rig 写回。 | 手建 Mesh 可直接打 deform 键，可与参数关键形叠加，也可加权并参与动画。添加换装后只绘制一次。增删或重排顶点时，顶点 ID 和逐影响偏移得到一致重映射，无法无损映射的编辑原子失败。加权路径、皮肤激活、Glue 和槽序回归通过。 |
| 5 · 移除文档一级 `rig` | 将剩余字段交给相应对象或文档设置，移除 Rig 的身份、树节点和针对该 ID 的锁检查。v35 写出原生对象，兼容读取 v22–v34。 | 作者可在模型空间建立多条独立骨链，按对象 ID 打键和换肤。保存重开后，父子关系和动画姿势保持一致。 |

每阶段只保留一份可写数据。过渡期的旧 API 可从新对象生成只读投影，旧格式通过 codec 组装。各阶段落地后，导入器、原生保存、快照求值和公开编辑入口均须读取同一批对象，避免靠同步两个可写模型维持一致。

### Timeline 直接打键的交付与验收

v30 已支持导入键的改时。以下是阶段 3、4 新增的创作能力及其验收条件。

**可以先交付底层。** Contract/Core 定义按动作和目标创建轨道、在指定时间写键、按稳定 ID 更新或删除键的操作。骨骼选择具体的局部通道，Mesh deform 通过稳定顶点 ID 指定偏移，加权几何同时解析对应的骨影响。SDK Draft、Python 和 Editor 的 Timeline 命令共用该写入路径。首键按需创建轨道，轨道与键在同一次编辑中提交。SDK 可先用明确的局部通道值或形变偏移验收写入、采样与持久化。

**Timeline 的完成条件是作者能实际打键。** 作者从对象列表或 Timeline 选择 Bone 或 Mesh，定位播放头，通过 Timeline 或其属性面板输入并写入当前帧。输入骨局部姿势或普通 Mesh 顶点的局部目标位置时，按当帧基础值换算出动作贡献。加权 Mesh 可直接输入绑定点偏移。已有键可以选中、修改和删除。Animation viewport 本阶段只负责预览，显示编辑候选、提交和播放的结果。画布中的骨骼手柄、顶点拖拽及其逆向坐标映射留给后续 Animation viewport 专项重构。下面的用例均可在视口只读时执行。

| 验收场景 | 操作与预期结果 |
| --- | --- |
| 无参数，从空动作写首键 | 建一根 setup 旋转为 20° 的骨和一个普通 Mesh，文档中没有参数、参数绑定或动作轨道。在第 10、20 帧分别写入骨旋转偏移 +10°、+30°，以及同一顶点的局部 X 偏移 +2、+6。采用线性插值、动作满权重。第 5、10、15、20 帧的约束前骨角度依次是 20°、30°、40°、50°，顶点相对基础形状的局部 X 偏移依次是 0、2、4、6。仅生成两条目标轨道，各有两个键，参数和绑定数量均为零。 |
| 在参数基础上打骨骼键 | 骨 setup 为 20°，参数在当前帧贡献 +10°。把约束前的局部旋转打到 45°，键内应保存动作偏移 +15°。将该参数贡献调回 0°，同一帧应得 35°。首键前应只看到当帧的参数基础姿势。 |
| 在参数基础上打 Mesh deform 键 | 普通 Mesh 的一个顶点 setup X 为 10，参数关键形使它在当前帧到达 13。将该顶点局部 X 打到 15，键内应保存 +2。将参数贡献调回零，同一帧应得 12。其余顶点仍按各自的基础形状采样。对两骨各占 50% 的加权样例，在各骨局部绑定点沿 X 加一单位，骨旋转为 0°、90° 时，最终顶点应较同姿势、零 deform 的结果移动 (0.5, 0.5)。 |
| 更新、撤销与隔离 | 对同一帧已选中的键再次写值，原轨道 ID、键 ID 和键数应相同。另一个动作、骨 setup、Mesh 基础顶点及参数关键形应与写键前一致。取消草稿恢复原预览，提交后可撤销和重做。混合选择参数键、骨骼键和 deform 键改时后，键值与引用仍对应原对象。 |
| 保存重开与入口一致性 | 用手建、Cubism 导入后补骨、Spine 导入的等价角色分别执行上述操作。Timeline 与公开 SDK 对相同输入应产生相同的骨局部姿势及顶点坐标。复制动作、删除原件、保存为当前原生格式并重开，副本的键仍可编辑，键时刻和中间帧采样与复制前一致。 |

### 阶段 1 实施记录

Bone 和可选显示属性已进入同一条按 ID 写入的记录。Editor 属性面板与 SDK 共用 Builder 操作，Runtime 与 Python 契约提供骨骼查询、创建和属性更新。删除通过现有依赖审查报告保留的父子关系、网格和变形器空间引用、槽、约束、皮肤、权重与动作引用。移除无引用的末端骨骼可撤销，移除最后一根无引用的骨骼会清理其骨架分组。[记录写入](../../crates/zipzi-core/src/state/bones.rs) · [删除审查](../../crates/zipzi-core/src/state/deletion/bones.rs)

按记录写入复用权重、控制形状、序列和动作载荷。显示属性变更复用已准备的几何求值，setup 变更重新准备求值。v27 仍使用 `rig.bones` 和 `rig.bone_display`，读入时拆为记录，写出时从同一快照组装。[记录与缓存回归](../../crates/zipzi-core/tests/skeletal_rig.rs) · [Runtime 查询与历史回归](../../crates/zipzi-runtime/tests/authoring.rs)

### 阶段 2 动作归属

v28 将连续骨骼和约束通道、换装、槽序、sequence、deform 与物理 reset 保存在 `MotionClip.skeletal`。事件名称、时间、ID 和可选音频等载荷保存在同一条 MotionEvent。动作复制、删除、播放和整体时间伸缩使用同一份记录。原有导入绑定名可以继续查找，动作队列按 Motion ID 绑定。

打开旧版时，按原 motion_id 关联轨道，为无可用关联的片段建立独立动作。旧事件按名称和时间合并唯一配对。有多个候选时保留两侧记录与各自顺序，并在打开工程时提示。未匹配的旧事件保留其载荷与骨骼事件查询行为，普通动作队列继续遵循原来的事件派发。[兼容测试](../../crates/zipzi-project/tests/native_compatibility.rs) · [Spine 动作回归](../../crates/zipzi-sdk/tests/spine_fk.rs)

v29 为骨骼、约束、槽颜色与换装轨道及其键持久化 ID。旧项目打开时补齐 ID，复制动作时为副本重新分配。时间轴概览中可选择这些键，与参数键和事件一起调整时间范围，也可以横向拖动这些键。连续通道按相邻键的新区间缩放内部采样点，换装键保留原来的附件选择。[时间轴回归](../../crates/zipzi-editor-core/tests/cases/timeline/retiming.rs)

v30 将槽序、序列、网格变形和物理重置纳入相同的轨道改时操作。单键拖动和选区伸缩保留序列的每帧间隔，重新映射变形插值的时间坐标，并在新时点切换槽序和重置物理。旧版打开时为这些轨道分配 ID，已有轨道和键保留原 ID。骨骼曲线的值与插值编辑留在后续阶段。[v29 迁移回归](../../crates/zipzi-project/tests/native_compatibility.rs)

### 阶段 3 骨骼直接打键与参数驱动（已完成）

Timeline 可在空动作中为骨局部通道写首键，后续可选中键改值或删除。SDK 可直接指定偏移或倍率。轨道和首键在一次 Draft 中创建，同一时刻改值保留原 ID。显式写值新建的首键前区间和末键后区间默认采用线性插值。按当前采样插键会保留原区间的曲线形状。在原首键之前这样插键，动作贡献保持零偏移或单位倍率，直到原首键时刻。[骨骼写键回归](../../crates/zipzi-editor-core/tests/cases/timeline/bone_authoring.rs)

v31 将骨姿势关键形存入普通 `SceneBinding`，沿用 Warp 的参数轴、样本 ID 和网格求值。关键形保存绝对骨局部姿势。Modeling 中选中 Bone 后，可以在参数面板加删格点，在属性面板编辑格点对应的七个局部通道。格点之间显示求值姿势，局部字段只读。SDK 通过同一个绑定和关键形操作写入。[建模与动作叠加回归](../../crates/zipzi-editor-core/tests/cases/timeline/bone_authoring.rs)

Timeline 以当前键时刻的动作编辑预览为基准，将输入换算为相对基础姿势的动作偏移或缩放倍率。曲线视图显示动作贡献，选中起始键可将出区间切换为线性或阶梯。切换只替换选定区间的插值，沿用轨道与键 ID，其他区间继续采样导入曲线。[插值与稳定 ID 回归](../../crates/zipzi-sdk/tests/spine_fk.rs)

建模显示、动作编辑预览与播放共享基础姿势。播放的每个物理子步使用当时的参数和动作贡献求解。骨姿势关键形的修改会使旧输入的回放失效。测试覆盖共用参数的前臂和袖口 Warp、首键前与精确键时、交叉淡化、倒带、Spine 加权路径与有序约束、连续与重放物理，并验证 Cubism 导入后补骨的 SDK 和 Timeline 结果一致，复制动作并保存重开后仍可编辑。[Editor 回归](../../crates/zipzi-editor-core/tests/cases/timeline/bone_authoring.rs) · [Spine 约束与物理回归](../../crates/zipzi-sdk/tests/spine_fk.rs)

### 阶段 4 Mesh deform 与独立蒙皮绑定（已完成）

v32 在原有动作 deform 轨道中加入普通 Mesh 目标。SDK 可按稳定顶点 ID 在空动作写入偏移，一次编辑创建轨道与首键。同刻更新保留原键 ID，并保留该键中其他顶点的偏移。两键间按线性插值合成，首键前使用零偏移。参数采样和 BlendShape 得到基础形状后，在 Mesh 局部空间加上动作偏移，再应用父空间变换。[SDK、求值与存档回归](../../crates/zipzi-sdk/tests/mesh_deform_motion.rs)

普通 Mesh 改变顶点存储顺序时，动作键仍指向同一顶点。若编辑移除了动作仍引用的顶点，候选会原子失败。Animation 中可从对象列表或 Timeline 选中 Mesh，在属性面板按顶点 ID 选择顶点并输入局部 X 或 Y。时间轴的菱形按钮可写入当前姿势。新键按吸附后的时刻取基础形状，选中已有键时按键时刻取样并保留其 ID。时间轴也支持改时和删除。[写键与保存重开回归](../../crates/zipzi-editor-core/tests/cases/timeline/mesh_deform.rs) · [时间轴改时回归](../../crates/zipzi-editor-core/tests/cases/timeline/retiming.rs)

v33 将渲染网格的蒙皮绑定迁入 Mesh。SDK 可设置独立蒙皮绑定，并按顶点 ID 与骨影响 ID 输入绑定点偏移。Timeline 选择同一 Mesh 轨道中的顶点和骨影响，可以写入与修改 X、Y 偏移。参数关键形和 BlendShape 的偏移先从模型空间换算到各骨的 setup 局部基底，再与每个骨影响的动作偏移叠加，经过当帧骨姿势蒙皮。槽位负责切换 Mesh 并控制显示。历史 Spine 附件的 packed deform 继续按原来的顶点和影响顺序采样，可以与新写的 Mesh 键叠加。[SDK 与持久化回归](../../crates/zipzi-sdk/tests/mesh_deform_motion.rs) · [Timeline 回归](../../crates/zipzi-editor-core/tests/cases/timeline/mesh_deform.rs)

拓扑编辑沿旧顶点到新顶点的映射迁移蒙皮、deform 和序列几何。重排及明确的一对一改 ID 保留骨影响、轨道和键的身份。插值新增顶点时，按几何来源缩放各骨影响的权重，并保留各影响独立的绑定点和偏移；序列位置与 UV 使用相同的顶点来源采样。手动或自动重网格遇到新旧 UV 精确重合且来源唯一时，可沿用原顶点的依赖。

普通重网格拒绝移除仍有 deform 数据的顶点。显式选择移除依赖内容时，可随顶点移除对应的偏移记录，保留动作轨道与键。缺少可用的蒙皮或序列来源，或者旧 Spine 轨道还供其他附件共用且所需的采样布局发生变化时，编辑原子失败。锁定的轨道和键继续受保护。[加权插点与重开回归](../../crates/zipzi-sdk/tests/mesh_deform_motion.rs) · [序列位置与 UV 回归](../../crates/zipzi-core/tests/skeletal_rig.rs)

Slot、Skin、骨架附件和绘制组现按自身身份保存并记录写集。Slot 的占位符与默认顺序、Skin 映射和激活成员、控制形状与序列分别写入所属对象。编辑已有绘制组只提交变化的成员或范围记录。槽位变更所需的动作绘制顺序调整与对象编辑在同一 Draft 完成。共享契约向 SDK、Runtime 和 Python 提供对象操作与查询，Editor 的 Slot、Skin 和绘制组入口使用同一路径。

完整骨架写入用于原生文档载入和 Spine setup 导入。Spine 动作遇到未知占位符时直接更新对应 Slot。[对象写集与重开验证](../../crates/zipzi-sdk/tests/scene_authoring.rs)

v34 将稳定顶点 ID 和蒙皮一起保存在控制形状上。若已有动作按控制点顺序记录 deform，修改控制点顺序会在提交前报告冲突。Spine 导入器把路径控制点及其有序骨影响直接写入控制形状。旧工程打开时按原有顺序生成影响 ID，使原有路径 deform 在相同时间仍驱动出相同的受约束骨姿势。[加权路径迁移与重开](../../crates/zipzi-project/tests/native_compatibility.rs)

带槽的普通 Mesh 可在 Timeline 直接打键。选中顶点时，当帧局部基础位置包含当前序列帧、参数关键形、BlendShape 和导入的附件 deform。输入新的目标位置只写入两者之差。回归用例在实际导入的 Spine 和 Cubism 网格上对照 Timeline 与 SDK 的结果，并在删除原动作、保存和重开后再次采样。[跨入口验收](../../crates/zipzi-editor-core/tests/cases/timeline/mesh_deform.rs)

清除皮肤映射后，可以在 Modeling 的附件属性面板或通过 SDK 解除 Mesh 与 Slot 的关联。若仍有皮肤映射、其他附件共享它的轨道或动作直接引用附件，操作会报告依赖。解除后，Mesh 本身、几何绑定及其原生动作键继续生效，空 Slot 可以删除。[解除换装与动作回归](../../crates/zipzi-sdk/tests/mesh_deform_motion.rs)

### 阶段 5 移除文档一级 `rig`

**创建骨骼。** 选了父骨，新骨挂在它下面，姿势用父骨的局部坐标表示。没选父骨，新骨的 `parent_id` 为空，姿势直接用模型坐标表示。每根无父骨的 Bone 都可以作为一条独立骨链的起点。Part 表示组织归属。对象树在所属 Part 下并列展示这些起点，再按父骨展开子骨。[创建目标解析](../../crates/zipzi-editor-core/src/authoring/scene_creation.rs) · [骨层级与坐标求值](../../crates/zipzi-core/src/skeleton.rs)

Slot 引用 Bone，Attachment 引用 Slot，Skin 直接在文档中创建。Editor、SDK、Runtime 和 Python 按同一组对象 ID 操作。移除 Rig 节点、针对 Rig 的锁检查和整份骨架写回入口。Core 可从原生记录构建只读的 `PreparedRig`，沿每条骨链分别计算 FK，再按文档既有顺序求解约束。[当前对象树](../../crates/zipzi-editor-core/src/objects/skeleton.rs) · [骨架求值](../../crates/zipzi-core/src/skeleton/rig.rs)

#### 字段归属

| v34 字段 | v35 所属对象及迁移规则 |
| --- | --- |
| `rig.id`、`rig.part_id` | 退役 Rig ID。旧工程的每根 Bone 沿用原 Part ID 和 `parent_id`。父骨引用须指向同 Part 内已有的骨，骨链须无环。Mesh/Warp 挂骨沿用同 Part 校验。删除 Part 的依赖报告列出具体 Bone。 |
| `bones`、`bone_display`、`skin_required` | 文档有序 Bone 记录保存 ID、父骨、setup、长度、继承模式、可选显示属性和按皮肤激活标记。保留骨的原始顺序。 |
| `slots` | 文档有序 Slot 记录。骨引用、占位符及其 ID、默认占位符和颜色归 Slot。记录顺序沿用原始的从后到前槽序，动作中的换装键和槽序键仍归 MotionClip。 |
| `skins`、`skin_bones`、`skin_constraints` | 每个 Skin 保存自己的映射、激活骨和激活约束 ID。文档皮肤设置保存原 `default_skin_id` 和按优先级排列的 `setup_skins`。 |
| `attachments`、`controls`、`sequences`、`timeline_sources`、`region_attachments` | 文档附件记录保存槽引用、渲染 Mesh 引用或控制形状、序列帧、共享动画来源引用和 Region 标记。按附件 ID 关联。蒙皮继续归对应 Mesh 或控制形状，保留顶点 ID、骨影响 ID 和顺序。 |
| `constraints` | 文档有序骨骼约束记录，每条保留 ID、类型、目标、作用骨、setup、全局通道和皮肤激活条件。沿用原求解顺序，按 ID 修改其中一条。现有 BlendShape 约束继续使用自己的记录及语义。 |
| 历史 `rig.clips` | v25–v27 读入时沿用已有动作和事件迁移。v35 的骨、换装、deform、序列、槽序和物理 reset 轨道均由 MotionClip 持有。 |

以上字段按现有类型逐项核对。骨、槽、皮肤和附件在 v34 内存中已有记录，阶段 5 复用其 ID 和编辑路径，并将磁盘所有权与其对齐。[v34 字段定义](../../crates/zipzi-contract/src/skeleton.rs) · [当前原生记录](../../crates/zipzi-core/src/state.rs) · [当前存档写入](../../crates/zipzi-project/src/codec/encode.rs)

#### 蒙皮与动作绑定

**几何所属 Part。** 独立加权 Mesh 使用模型空间（空间父级为空），其 Part 须与每个骨影响的 Bone 相同。渲染附件沿 Slot → Bone 确定所属 Part，引用的 Mesh 须归该 Part，且只能被一个渲染附件引用。文档启用显式绘制组时，该 Mesh 还须列在这个 Part 的绘制组中。创建绑定、修改归属和读取 v35 文件都使用这些规则。[现有蒙皮与附件校验](../../crates/zipzi-core/src/skeleton/rig.rs)

**已绑定动作跨快照求值。** `SkeletalClip::evaluate_on` 用持久化文档 ID、Motion ID 和轨道目标的类型及 ID 识别绑定。同一文档产生新快照后，按新快照的动作内容和对象顺序重新解析目标索引，采样新的 setup、键值和几何。换到另一文档时返回 `STALE_CLIP_BINDING`。同一文档中先按 Motion ID 查找，原动作已删除时返回 `MISSING_CLIP`。若动作仍在，但原目标已删除，或同一轨道改指其他类型或 ID，旧绑定返回 `STALE_CLIP_BINDING`，即使新对象同名。使用 `evaluate` 在绑定自带的快照上求值时，仍得到绑定时的结果。[动作绑定与求值](../../crates/zipzi-animation/src/skeletal.rs)

#### 旧工程读取与保存

目前没有实际使用的 v23–v34 工程。v22 的兼容性用已发布版本写出的工程验证。v23–v34 继续按受支持版本读取，用仓库中的格式样例和导入用例验证。[v22 发布版工程样例](../../fixtures/animation_curves/v22-motion.zipzi) · [原生格式兼容用例](../../crates/zipzi-project/tests/native_compatibility.rs)

1. **按版本读取。** v22–v24 沿用各版本的读取规则，骨骼相关集合为空。v25–v34 按源版本校验并执行既有升级，包括 v25/v26 刚性附件的隐式槽骨父级、旧动作和事件、缺失的轨道与键 ID、加权 Mesh 及控制形状。随后按上表分配字段，保留已有对象及动画的 ID、成员顺序和有效引用。[版本分派](../../crates/zipzi-project/src/codec/state_decode.rs)
2. **处理旧骨架字段。** 骨显示属性和 Region 标记随对应的 Bone 和 Attachment 迁移，Skin 的激活约束列表保留能解析到约束的 ID 及其顺序。旧读器容许的缺失目标条目（孤立的骨显示属性、Region 标记或激活约束 ID）在转换时略过。缺失父骨、槽骨等原校验已拒绝的业务引用继续报错。[骨记录拆分](../../crates/zipzi-core/src/state/bones.rs) · [骨架校验](../../crates/zipzi-core/src/skeleton/rig.rs)
3. **退役 Rig ID。** 从对象树、选择和能力查询中移除 Rig，旧句柄再次寻址时返回目标已失效。按源版本读取有效的编辑器状态，保留各对象显式设置的锁和隐藏标记，以及 Part 原有的锁定范围。v34 已将指向 Rig 或 Slot 的编辑器状态条目判为 `INVALID_EDITOR_STATE`，读取 v34 时沿用该结果。[编辑器状态校验](../../crates/zipzi-core/src/model_validation/editor_state.rs)
4. **写入和重开。** 打开时只迁移内存，用户保存或另存时原子写出 v35。新文档省略整个 `document.rig` 键。v35 输入若仍带旧的一级 `rig`，按格式错误拒绝。再次打开 v35 时，ID、锁、顺序和引用稳定。

#### 阶段 5 验收条件

| 场景 | 操作和通过条件 |
| --- | --- |
| 创作入口与身份 | 手建、Cubism 导入后补骨、Spine 导入各走一遍建骨、建槽、创建 Skin、换装和打键。检查对象树、SDK/Runtime 对象查询和 Python 创建命令，全程无需 Rig ID，枚举中没有 Rig 对象。编辑一根骨或一条约束的属性，写集只含实际变化的记录，可撤销和重做。 |
| 两条独立骨链 | 通过 SDK 以空 `parent_id` 建骨 A。已有 A 时，在 Editor 中只选同一 Part 建骨 B，再分别选中 A、B 各建一根子骨。文档中应恰有这四根骨，A、B 均在模型空间。在没有约束的样例中给 A 打旋转键，仅 A 及其子骨随之转动。另存 v35 并重开，逐骨核对 ID、父骨引用和同一帧的世界矩阵。 |
| 删除骨骼 | 删除被引用的骨时列出具体依赖，失败不产生部分写入。删除最后一根无引用的骨，撤销后核对原骨 ID 和 Part 归属。重做、保存并重开，骨集合为空，独立 Mesh、动作和空 Skin 仍在，参数动画和 Mesh deform 照常播放。 |
| 蒙皮与附件绘制组 | 在 Part A 创建骨，让 Part B 中无空间父级的 Mesh 绑定该骨，提交失败。把 Mesh 移到 A 后绑定成功。将 A 的槽关联到 B 中的另一个 Mesh，或把已关联的 Mesh 从 A 的显式绘制组移到 B 的组，均应原子失败。逐次核对失败前后的权重、槽关联和绘制顺序。 |
| 文件往返 | 对 v22 发布版样例及 v23–v34 每个版本的样例执行“打开 → 另存 v35 → 重开 → 再保存”。v22 对照原动作的键 ID、曲线采样和 motion3 导出。骨骼样例覆盖旧事件歧义、加权控制形状及共享附件动画来源，检查对象 ID、显式父级、动作载荷和顺序。重开后可继续编辑。另测含旧一级字段的 v35 文件被拒绝且当前工程保持可用。 |
| 对象锁与隐藏标记 | 用 v34 能保存的 Bone 锁和 Part 锁分别往返，比较显式锁和隐藏标记。只锁 Bone 时，修改该骨 setup 被拒，同 Part 的独立 Mesh 仍可编辑。只锁 Part 时，修改所属骨的 setup 和同 Part 的 Mesh 均被拒。 |
| 帧与时间轴一致 | 对照同一旧工程在 v34 和迁移后 v35 的结果。样本含顺序敏感的约束、叠加皮肤、Bone → Warp → Mesh、加权 deform 和物理 reset。在相同输入及播放历史下检查首键前、键时、中间帧和倒带重放。比较骨世界矩阵与顶点坐标（沿用既有浮点容差），以及活动附件、绘制顺序、事件顺序和次数（精确相同）。在副本中混合改时参数、骨、deform 和换装键，删除原动作并重开，再用 Timeline 和 SDK 修改同一个已有键。Animation viewport 继续承担预览。 |
| 持有动作绑定后编辑 | 保留同一个 SDK 动作绑定，修改目标末端骨的 setup 和 Mesh 显隐后，对新快照调用 `evaluate_on`，跟随该骨的顶点坐标和 Mesh 显隐应与在新快照重新绑定的结果一致。用旧绑定调用 `evaluate`，结果仍与原帧一致。再将骨轨改指同名但 ID 不同的新骨并移除旧骨，旧绑定应报 `STALE_CLIP_BINDING`，重新绑定后能采样新骨。换到另一个文档 ID，旧绑定也应报 `STALE_CLIP_BINDING`。在原文档复制动作再删除原件，旧绑定应报 `MISSING_CLIP`。[现有跨快照求值用例](../../crates/zipzi-sdk/tests/spine_fk.rs) |

SDK 创建第一条骨链，Editor 在同一 Part 添加第二条骨链后，用原生旋转键确认只有第一条骨链改变。相同创作入口已在 Cubism 导入结果上验证。v34 样例迁移后，记录 ID、对象状态、动作、世界矩阵和包括倒带在内的预览帧保持一致。删除最后一根骨的用例覆盖撤销、重做，以及空 Skin 和独立 Mesh deform 的保存重开。[Editor 创作与往返](../../crates/zipzi-editor-core/tests/cases/scene_creation.rs) · [原生版本往返](../../crates/zipzi-project/tests/native_compatibility.rs) · [独立 Mesh deform](../../crates/zipzi-sdk/tests/mesh_deform_motion.rs)

跨 Part 蒙皮、附件引用和绘制组由 Core 在发布前校验。约束属性编辑只替换指定 ID 的记录。绑定中的动作可在同一文档的新快照重新求值，轨道换目标、换文档和删除原动作均有各自的错误断言。[骨骼与皮肤求值](../../crates/zipzi-core/tests/skeletal_rig.rs) · [跨快照求值](../../crates/zipzi-sdk/tests/spine_fk.rs) · [混合改时回归](../../crates/zipzi-editor-core/tests/cases/timeline/retiming.rs)

同一 Skin 可引用多个 Part。增删激活成员时，检查变动骨骼及约束所涉及的 Part 锁。保留锁定成员时，仍可编辑其他 Part 的成员。空选择建骨时，菜单按实际目标 Part 判断可用性。复用轨道 ID 将骨轨改为 Part 透明度轨，或反向转换，旧绑定均返回 `STALE_CLIP_BINDING`。[Skin 激活](../../crates/zipzi-core/tests/skeletal_rig.rs) · [建骨入口](../../crates/zipzi-editor-core/tests/cases/scene_creation.rs) · [轨道换目标](../../crates/zipzi-sdk/tests/spine_fk.rs)

Python 可按类型读取导入的 IK 约束，修改后写回并再次查询。仅有 Skin 的文档导出 CMO3 时，严格模式按 Skin ID 报告格式损失。原生文件批量读入时，Slot 和占位符参与同一轮 ID 去重。空文档请求移动缺失的附件时返回 `MISSING_RIG_ATTACHMENT`。[Python 约束读写](../../crates/zipzi-python/tests/test_kernel.py) · [CMO3 严格导出](../../crates/zipzi-cmo3/tests/export.rs) · [原生记录校验](../../crates/zipzi-core/tests/skeletal_rig.rs)

## 格式升级与验收

- **版本策略。** 从 v22 起保留打开能力。第一阶段在可无损投影时继续写 v27；首个 v27 无法承载的载荷随新的文档版本一起发布。按旧版本先恢复其语义，例如 v22 动作段和 v25/v26 刚性附件隐式槽骨父级，再转入新模型。每个受支持版本均测试打开、以当前版本保存、重开。[版本分派与隐式父级升级](../../crates/zipzi-project/src/codec/state_decode.rs) · [兼容性用例](../../crates/zipzi-project/tests/native_compatibility.rs)
- **动作迁移。** 优先按已存 motion_id 关联并沿用原有 Motion、轨道、键和事件 ID。为无注册的 RigClip 创建独立动作身份，保留原有可发现方式；对原来没有 ID 的键分配并持久化 ID。两份旧事件以顺序、时间和载荷核对，覆盖同名同刻、仅存在一侧及编辑后不一致的样本；有歧义时保留原始数据并给出诊断，避免误合并或重复派发。[RigClip 结构](../../crates/zipzi-contract/src/skeleton/animation.rs) · [复制后重开用例](../../crates/zipzi-project/tests/spine_workflows.rs)
- **导出边界。** MOC3、CMO3、motion3 等导出器按实际使用的父空间、绑定、轨道和约束判断可表达性，并指出受影响的对象。保留可表达的旧工程往返，覆盖独立普通动作与混合动作的不同导出结果。[MOC3 预检](../../crates/zipzi-moc3/src/encoder/validation.rs) · [CMO3 损失报告](../../crates/zipzi-cmo3/src/export/inspection.rs)
- **对照数据。** 用手建角色与结构等价的导入角色执行同一组 SDK 操作。比较编辑前后与保存重开后的对象引用、骨矩阵、顶点、活动附件、绘制顺序和事件。阶段 1 额外记录改图标、拖骨 setup 的写集、缓存失效与耗时；后续阶段补编辑器时间轴和 Python 公共操作用例。

### 阶段 1–4 收尾验收记录

Mesh 和 Warp 的 `parent_id` 共用 `SpaceParentId`，取值为 Transform、Bone 或空。编辑器对象关系、几何空间查询和帧求值都按记录上的类型定位父级。若声明为 Transform 的 ID 实际属于 Bone，或声明为 Bone 的 ID 实际属于 Transform，提交会失败。v34 已能保存这两种引用。兼容测试覆盖从 v22 起的受支持工程，并单独验证 v25/v26 的刚性附件恢复槽骨父级后再保存重开。[父级契约](../../crates/zipzi-contract/src/model/parameters_transforms.rs) · [格式兼容回归](../../crates/zipzi-project/tests/native_compatibility.rs)

旧工程将同一事件存在普通动作和骨架动作两处时，打开工程按时间和名称合并唯一配对，沿用普通键的 ID。同名同刻有多个候选时，加载诊断给出动作 ID、名称和时间，两侧分别保留顺序、键及载荷。两边都有无法配对的事件时也会提示。回归验证普通预览的派发次数、骨架事件的载荷顺序，以及存成 v34 后再次打开的结果。[迁移实现](../../crates/zipzi-core/src/state/motions.rs) · [事件回归](../../crates/zipzi-project/tests/native_compatibility.rs)

motion3 拒绝含原生姿势轨的动作时，错误路径给出动作和第一条轨道的 ID，消息列出其余受影响轨道及目标。这也涵盖无骨架的手建 Mesh deform。CAN3 按轨道报告损失，CMO3 的模型报告可定位骨驱动几何、附件和约束。导出另一个仅含 Cubism 可表达轨道的动作仍可成功。[混合工程导出](../../crates/zipzi-project/tests/spine_workflows.rs) · [无骨架的 deform](../../crates/zipzi-sdk/tests/mesh_deform_motion.rs)

Timeline 端到端用例在同一动作中选中参数、骨骼、Mesh deform、换装四类键并改时，随后单独移动骨骼和换装键，撤销并重做。复制动作、删除原件、保存重开后，在五个时刻对照参数值、骨世界矩阵、当前附件、绘制顺序、显隐和顶点位置。最后在 Timeline 修改副本已有的 deform 键并验证键 ID。[混合改时与重开回归](../../crates/zipzi-editor-core/tests/cases/timeline/retiming.rs)

骨骼编辑耗时在 Apple M4、Cargo 默认 test 配置下测得。样例包含两根骨、三个 Mesh、三个 Slot 和两个 Skin，每种编辑预热 20 次后取 200 次样本。“至下一帧”从开始建草稿计到 CPU 完成该帧的几何求值。两类编辑均只写目标 Bone，Rig 根写集为空。[测量与写集断言](../../crates/zipzi-core/tests/skeletal_rig.rs)

| 单次编辑 | 求值布局 | 构建并冻结草稿 p50 / p95 | 至下一帧 p50 / p95 |
| --- | --- | --- | --- |
| 切换骨图标 | 复用 | 13.7 / 18.5 µs | 23.0 / 39.2 µs |
| 修改根骨 setup X | 重新准备 | 72.3 / 89.5 µs | 139.8 / 182.4 µs |

可用以下命令在本机重复测量。

```sh
cargo test --locked -p zipzi-core --test skeletal_rig measure_bone_display_and_setup_edits -- --ignored --nocapture
```

### v27 基线复核

基线代码上已运行以下三个集成目标，共 19 项通过，并复现上述数值反例。复核基线可在仓库根目录运行：

```sh
cargo test --locked -p zipzi-core --test skeletal_rig
cargo test --locked -p zipzi-project --test native_compatibility --test spine_workflows
cargo run --locked -p zipzi-core --example compare_warp_parents
```
