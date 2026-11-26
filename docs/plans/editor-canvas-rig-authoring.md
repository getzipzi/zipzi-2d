# Editor 画布创作方案：画骨链、摆姿势与直接打键

**状态：四批已实施。** 2026-11-27，以 `474e48cb`、原生文档 v35 为基线。作者可以在 Modeling 沿着原画画出肩、肘、腕，将袖口 Warp 挂到前臂。切到 Animation，在两个时刻拖动前臂做出挥手动作，再拖袖口顶点修正轮廓。保存重开后，骨链、参数关键形和动作键均可继续编辑。[原生模型与已有创作能力](unified-native-document.md) · [Bone 与 Warp 的绑定语义](modeling-rig-warp.md)

两个视口共用命中测试、骨骼手柄和拖动计算。每个视口保有自己的相机、已显示帧和工具入口，Modeling 与 Animation 各自决定把拖动写到哪里。第一批在两个视口接通同一根无约束骨的旋转手柄，随后实现建链、换父和顶点动作键。顶点动画使用文档中已有的蒙皮。创建蒙皮、刷骨权重、创建约束和编排换装轨道属于后续创作工具。

## 拖动会修改什么

| 作者所在的位置 | 画布反馈 | 松手后的结果 |
| --- | --- | --- |
| Modeling，Bone 的 setup 可编辑 | 选中骨后显示关节与旋转手柄，提示“基础姿势 · 前臂” | 只写变化的局部 setup 通道。现有 FK、Warp 和蒙皮显示编辑的结果。 |
| Modeling，Bone 已选中精确参数关键形 | 显示参数名、样本值和骨名，例如“AngleX = 30 · 前臂” | 写该格点的绝对局部姿势。参数位于格点之间时可拾取、查看插值姿势，提示定位或创建关键形，沿用 Properties 的可编辑条件。 |
| Animation，暂停在动作的编辑预览 | 选择“摆姿势”后显示动作名、写入帧和目标通道。单击只选对象；拖动中图像、手柄、Properties 和 Timeline 显示同一草稿的结果。 | 在目标时刻为变化的通道创建或更新键。同一时刻重拖沿用原键 ID；一次拖动产生一次 Undo。 |
| Animation，播放、结果预览或鼠标物理预览 | 保留播放、导航和已有物理交互。要摆姿势时可显式进入编辑预览并暂停。 | 开始写键前先显示对应动作局部时刻的编辑帧。在混合、淡入或物理作用下看到的最终角度可能来自多个输入。 |

例如前臂 setup 为 20°，参数格点使局部基础姿势达到 30°。在 Modeling 把该格点拖到 45°，格点保存 45°。从原来的 30° 基础在 Animation 拖到 45°，动作键保存 +15°。将参数恢复到 20° 基础后，同一动作帧得到 35°。画布和属性面板共用同一个换算入口。[Bone 属性作用域](../../crates/zipzi-editor-core/src/document/properties.rs) · [关键形写入](../../crates/zipzi-editor-core/src/property/bone.rs) · [Timeline 写键](../../crates/zipzi-editor-core/src/timeline/editing.rs)

## 两个 viewport 怎样共用编辑能力

| 实施前的入口 | 实施改动 |
| --- | --- |
| 两个 GPUI 面板都建立在 `ViewportSurface` 上，已有导航、焦点、指针捕获和工具栏注册。Animation 原先传入空的工具输入处理函数。 | 保留两个面板注册和独立视图状态。让当前工具决定左键用于平移、选取或拖动；中键导航、Esc、失焦和捕获释放沿用公共入口。在 Animation 的编辑模式接入骨与顶点工具，在 Modeling 保留拓扑、Glue 和 Warp 工具。[共用表面](../../crates/zipzi-editor/src/viewports/mod.rs) · [Animation 入口](../../crates/zipzi-editor/src/viewports/animation.rs) |
| Modeling 的已显示 `CanvasFrame` 携带可拾取几何。当前骨叠加从 setup 或建模参数重建骨矩阵。Animation 后台已经求出动作帧，交给面板的已显示对象携带图像、快照、投影和帧身份。 | 为可编辑的显示帧提供只读几何。动作求值时从同次姿势计算取出实际骨矩阵、活动附件和可见顶点；图像与几何使用同一个视口投影并一起发布。避免从建模 setup 重算动画手柄。普通播放无需为每帧准备顶点命中数据，多视口可复用同一姿势的模型空间数据。[建模骨叠加](../../crates/zipzi-editor-core/src/picking/scene.rs) · [动作求值](../../crates/zipzi-editor-core/src/animation/evaluation.rs) · [动作帧交付](../../crates/zipzi-editor/src/animation.rs) |
| 指针已有绑定到视口实例的交互 token；开始画布编辑时当前只接受 Modeling。Timeline 已有 begin、更新候选、取消和提交。 | 在现有捕获生命周期中增加动画姿势编辑。公共手柄接收按下时的几何与当前指针，给出目标局部值。Modeling 复用属性草稿，Animation 复用 Timeline 草稿。双轴平移若涉及两个骨通道，用一次草稿批量写入，任一通道不可写就取消整次操作。[视口交互所有权](../../crates/zipzi-editor-core/src/viewport/interaction.rs) · [Timeline 草稿](../../crates/zipzi-editor-core/src/timeline/editing.rs) |

**按下时固定编辑对象和时间。** 捕获视口绑定、文档版本、对象 ID、按下位置和源几何；动画另记动作 ID、局部写键时刻、目标通道及已有键身份。写入时刻沿用 Timeline 的吸附规则。如果吸附改变时刻，先把播放头定位到写键时刻并呈现该姿势，再开始拖动。其他时刻选中的旧键不接收此次改值。在同一通道、同一时刻有多个导入键时，由 Timeline 的明确选键消除歧义。[动作帧身份](../../crates/zipzi-editor-core/src/animation/provenance.rs) · [时间轴目标与采样](../../crates/zipzi-editor-core/src/timeline/editing.rs)

**每次移动从按下时的基准计算。** 连续预览可合并请求，同一拖动内允许已求完的中间候选先显示，图像和手柄始终成对更新。松手用最后一个指针位置同步结算最终值。单击、拖回原值或 Esc 均不留空键和历史。拖动期间切动作、跳帧、切工作区、失去捕获或外部编辑使源版本过期时，清理原草稿。旧视口的延迟回调只能结束它持有的手势。一个视口停在第 12 帧、播放头已到第 20 帧时，可继续显示旧图，等第 20 帧图像和几何到齐后才开放新的姿势拖动。[候选帧与撤销回归](../../crates/zipzi-editor-core/tests/cases/timeline/candidates_gestures.rs) · [多视口回归](../../crates/zipzi-editor-core/tests/cases/viewport_rendering.rs)

## Modeling 画骨链与摆关节

1. **沿原画建链。** 选择 Part，启用“画骨链”。点击肩部定起点，移到肘部预览长度和朝向，再点击生成上臂；移到腕部点击生成前臂。已有父骨时，从其当前显示的末端续画。每个已确认线段是一项创建操作，Esc 或结束工具只丢弃尚未落点的线段。首根骨沿用现有 Part 归属规则，允许同 Part 有多条根骨链。给现有创建计划增加端点输入。根骨使用模型坐标；子骨用落点时显示的父骨矩阵将两个端点换算到父空间，写入新骨的 setup。这样即使父骨正受参数驱动，新骨首次显示也能对准原画。[建骨与归属](../../crates/zipzi-editor-core/src/authoring/scene_creation.rs)
2. **移动关节和旋转骨骼。** 拖选中骨的原点改变它的局部平移，拖骨身绕原点旋转，后代按既有 FK 跟随。单独的骨末端长度手柄只在 setup 下提供；长度和子骨局部平移是独立字段，单独改长度时保持子骨局部值。在建链时则显式把下一节的原点接到上一节末端。零长度骨可点关节并用屏幕尺寸固定的旋转环；已有负骨长按显示方向拾取和旋转，保持长度符号。原生 Bone 和 Cubism Rotation 各用自己的命中类型，重叠处沿用既有选择优先级与候选列表。[原生 Bone 拾取](../../crates/zipzi-editor-core/src/picking/hit.rs) · [现有变形器手柄](../../crates/zipzi-editor-core/src/tools/controls.rs)
3. **局部姿势反解。** 普通 FK 先在父空间解释指针方向，保留按下时的缩放、剪切与旋转分支，使角度连续越过 ±180°。镜像与五类继承按 Core 的实际 FK 定义处理；方向或长度反解后用正向 FK 对照手柄。父空间退化、当前通道受约束且无法唯一反解时，保留选择，指出具体骨和原因。已有 IK 目标骨若自身可作普通 FK 编辑，仍可拖动。第一批先验收普通继承、无约束样例。[Bone 局部与世界变换](../../crates/zipzi-core/src/skeleton.rs)
4. **给已有骨换父。** 在树上选同 Part 的另一根骨，或改挂模型根。预览旧父、新父，以及子树引用的 Mesh/Warp、蒙皮、Slot、约束和动画。首版承诺保持 setup 中目标骨的世界原点与两根基向量；选择等价局部表示时优先保留原有缩放符号和角度分支，并正向验证子树。已有参数与动作仍按原局部值驱动，新父会改变其他姿势，在预览中列出受影响对象。环、跨 Part、锁定和无法达到上述保形条件的操作给出原因，整次撤回。现有 `replace_bone` 会明确拒绝修改父 ID，应新增专用的原子换父命令，供树与属性面板复用。[Bone 记录写入](../../crates/zipzi-core/src/state/bones.rs) · [Mesh/Warp 换父的现有入口](../../crates/zipzi-editor-core/src/authoring/moving.rs)

## Animation 在画布上编辑动作

**骨姿势。** 从画布选骨后，Timeline 定位对应骨通道。旋转写一个角度通道，平移写实际变化的 X/Y 通道。首次写入一并创建轨道与键，同刻修改保留已有身份，其他通道沿用既有曲线。骨长属于 setup。编辑时沿用现有动作局部时间、参数基础姿势和锁定判断，从空动作开始即可打首键。[已有骨键行为](../../crates/zipzi-editor-core/tests/cases/timeline/bone_authoring.rs)

**普通 Mesh 顶点。** 选择当前可见的袖口 Mesh 后显示顶点，点选与 Timeline 共用稳定顶点 ID。把指针从模型空间反解到该帧的几何空间，覆盖模型根、骨局部和可唯一反解的 Warp 参数空间。将局部目标位置交给 `WriteMeshDeform`，由现有采样扣除参数、BlendShape 及适用的附件序列和导入 deform 的基础贡献。基础 X 为 13，拖到 15 时键内写 +2。折叠 Warp 或 Glue 等后续变形使最终位置无法唯一反解时，显示具体原因，仍可从 Timeline 编辑局部值。拖动只修改动作偏移，顶点 ID、UV、拓扑和参数关键形保留原值。[父空间转换](../../crates/zipzi-editor-core/src/control_edit.rs) · [动作顶点采样](../../crates/zipzi-editor-core/src/timeline/mesh_deform.rs)

**已有蒙皮的顶点。** 选中顶点后列出影响骨与权重，单一影响可直接使用，多影响先明确选定一项，并在手柄旁显示骨名。冻结该帧其余影响与绑定值。若该影响权重为 `w`，骨世界矩阵的线性部分为 `A`，编辑前后顶点模型位移满足 `Δp = w · A · Δd`。将反解出的 `Δd` 加到该影响已有的动作偏移，按顶点 ID 和影响 ID 写键，再用正常蒙皮复核最终位置。例如权重 0.5、骨转 +90°、模型向右拖 1 单位，对应绑定点局部偏移增量为 (0, −2)。零权重、病态基底或下游变形使结果无法稳定复现时，保持上次可解释的预览并提示原因；在无效位置松手则取消此次拖动。输入锁定于按下时的影响项，其他影响与权重保持原值。[蒙皮求值](../../crates/zipzi-core/src/skeleton/skinning.rs) · [逐影响动作键回归](../../crates/zipzi-editor-core/tests/cases/timeline/mesh_deform.rs)

## 实施顺序与完成条件

| 批次 | 可交付的操作 | 验收 |
| --- | --- | --- |
| 1 · 共用骨骼旋转手柄 | Modeling 拖转一根无约束前臂，支持 setup 和精确参数格点；Animation 进入摆姿势，在空动作创建旋转键。 | 用前述 20° / 30° / 45° 样例核对三个写入目标。动画在第 0、12 帧分别打键，重拖第 12 帧沿用 ID。Esc、Undo/Redo、松手前切工作区、跳帧时后台返回旧图均覆盖；建模放大与动画全身构图分别保留。 |
| 2 · 建链与关节编辑 | Modeling 连续画出肩、肘、腕，调 setup 骨长、预览并提交换父。两个视口共用关节平移手柄，Animation 可一次写入 X/Y 两通道。 | 从空文档做出带袖口 Warp 的手臂。在可逆的镜像、非均匀缩放和不同继承样例上比对指针与求值结果，验证零长与负长骨。换父前后比 setup 子树矩阵和袖口顶点。平移键遇到一个锁定通道时，另一通道也不产生写入。 |
| 3 · 普通 Mesh 动作键 | 在动画画布选顶点、拖轮廓并预览稀疏 deform 键。 | 在同一动作保留前臂旋转，同时给袖口写 +2 的修形。与 Timeline 数值输入逐顶点比较；覆盖骨父、Warp 父、非唯一逆解、隐藏附件、锁定和同刻修改。 |
| 4 · 加权 Mesh 动作键 | 在现有蒙皮上选择一个骨影响，直接拖动该点。 | 两骨各 50% 的袖子验证上述 (0, −2) 案例，再在另一个姿势采样。逐项核对其他影响、原始权重、已有导入 deform 和其他动作。手建、Spine 导入、Cubism 导入后补骨的等价样例都走同一入口。 |

每批用 Editor Core 的指针输入和实际呈现的帧验证拾取、预览和提交，再从原生 Editor 走一遍按下、拖动、松手和 Esc。最终验收以“一条手臂、一个袖口、一个挥手动作”保存为 v35 并重开，对照键时刻和中间帧的骨矩阵、顶点及轨道 ID，在重开的画布继续改键。重点观察连续拖动时的输入至呈现耗时，以及两个视口显示同一姿势时的求值次数。手柄绘制和拾取的耗时与姿势求值分别记录。[建模建骨与往返用例](../../crates/zipzi-editor-core/tests/cases/scene_creation.rs) · [工作区切换用例](../../crates/zipzi-editor-core/tests/cases/workspaces.rs)

编写方案时运行了 10 项现有 Editor Core 集成用例，覆盖 Bone/Warp 绑定、骨键、普通与加权 Mesh 键、连续候选帧、多视口和工作区切换，全部通过。

## 实施记录

- 第一批接通 Modeling 与 Animation 的骨旋转。Editor Core 以已呈现的帧验证 setup、参数格点、动作偏移、同帧键身份、吸附、Undo/Redo、Esc 和工作区切换。GPUI 事件测试覆盖“摆姿势”入口、拖动、松手结算和 Esc。
- 第二批加入“画骨链”、关节平移和 setup 骨长手柄。树和 Properties 共用换父预览。测试核对镜像与五种继承、锁定 Y 时整次平移取消，以及换父前后的 setup 子树矩阵与袖口顶点。GPUI 事件测试覆盖连续落点、预览、Esc 和从 Properties 改挂模型根。
- 第三批加入 Animation 的“顶点”工具。与 Timeline 数值写入逐点比对模型根、骨父和 Warp 父的结果。验证折叠 Warp、锁定和停用附件的处理，以及同帧保留键身份。GPUI 事件测试覆盖选取、候选帧和松手后的顶点位置。
- 第四批加入逐影响顶点拖动。手建、Spine 和 Cubism 样例验证 50% 权重下的两个姿势，并核对其他影响、权重、导入 deform 和其他动作。空白文档往返用例创建骨链、袖口 Warp、参数关键形和挥手动作，在 v35 重开后比对第 0、6、12 帧的骨矩阵、顶点、轨道及键身份，并在画布继续编辑原键。[逐影响回归](../../crates/zipzi-editor-core/tests/cases/timeline/mesh_deform.rs) · [v35 往返](../../crates/zipzi-editor-core/tests/cases/canvas_rig_roundtrip.rs)

macOS 调试构建中，往返用例的 8 次指针更新在两个视口共用 8 次姿势求值和 8 次模型空间几何构建，各视口单独更新叠加层。从输入到 Editor Core 交付两个候选帧耗时约 0.46–0.84 ms，拾取、几何、叠加和姿势求值分别计时。原生 Metal 用例另外测量输入到候选帧实际呈现的 8 次更新，耗时约 27–42 ms，同时验证逐影响菜单、末次指针结算和 Esc。[原生 Metal 场景](../../crates/zipzi-editor/acceptance/screenshots/rig_authoring_scene.rs)
