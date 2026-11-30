# 骨骼树中的 Mesh 创建与 Slot 关联方案

**已接入 Modeling 和 v4 SDK · 2026-11-29**

在手骨上新建袖口，用户只需选中手骨，SDK 调用者只需传手骨的地址。两者都应得到一个跟随手骨的 Mesh，能立即选中、画顶点和撤销。需要在剑和斧之间切换时，才在手骨下创建武器 Slot，再往 Slot 里添加 Mesh。

整体评估为**中等规模的创作接口和树投影改造**。Part 和 Bone 的创建可以先交付。Slot 的工作量更大，涉及候选如何切换、当前显示能否保持、旧的附件操作如何继续访问。现有 v35 记录足以表达目标结构，建议沿用原生格式、蒙皮求值和 Spine 导入路径。[原生创作模型](unified-native-document.md) · [Modeling 骨骼与 Warp](modeling-rig-warp.md) · [当前格式版本](../../crates/zipzi-project/src/codec/mod.rs)

### 已实现的入口

- Part Tree 在所属 Part 下新建 Mesh。Bone Tree 在 Bone 下新建直挂网格，在 Slot 下新建候选，也可以在 Mesh 行新建同级。Deformer Tree 按实际变形父级创建。
- Python 使用 `CommandCreateMeshUnder(under=..., spec=..., skin=...)`。返回值的 `created` 是 Mesh ID，`QueryMeshPlacement(mesh=...)` 返回 `part`、`parent` 和 `slot`。`parent` 包含父对象的种类和 ID。普通模型空间的 Mesh 返回空父级。[可运行的 SDK 示例](../../crates/zipzi-python/client/python/zipzi/docs/recipes.py)
- 已有 Mesh 可从属性的 Slot 菜单加入同 Part 的槽，SDK 对应 `RigEditAddMeshToSlot`。模型空间、Warp 父级和蒙皮各自保留。已关联的 Mesh 属性显示所属槽及解除入口，释放仍遵守旧映射与动画引用检查。Modeling 的 Bone Tree 用链形标记显示设置姿势所选的槽内容。

## 拆分前的实现与原改造范围

| 路径 | 当前行为 | 实施落点 |
| --- | --- | --- |
| Editor 创建 | 菜单、工具栏和快捷键共用场景创建入口。在 Part Tree 新建 Mesh 时，选中的目标必须属于 Part、Mesh、Deformer、Offscreen 四类之一。Deformer Tree 已支持选 Bone 建 Mesh，能推导所属 Part 和骨父级。菜单可用性与实际建模计划各自解析上下文。 | 两处共用目标解析。保留空选择、在普通兄弟后插入、变形器下创建和多选的既有规则。[Editor 命令](../../crates/zipzi-editor/src/authoring/scene_creation.rs) · [创建计划](../../crates/zipzi-editor-core/src/authoring/scene_creation.rs) |
| Core 与 SDK 创建 | Editor 的 `SceneEdit::Create` 能同时写 Part、空间父级、两种插入位置和绘制组，但创建的是空 Mesh。SDK 的 `Command::CreateMesh` 接收纹理和完整几何，`MeshCreateSpec` 没有创建目标。 | 复用 Core 已有的父级、锁、绘制组和排序校验，让空 Mesh 和显式几何共用同一套放置规则。[场景创建](../../crates/zipzi-core/src/model_validation/scene/lifecycle.rs) · [Mesh 契约](../../crates/zipzi-contract/src/authoring/meshes.rs) · [SDK 创建](../../crates/zipzi-sdk/src/authoring/commands/mesh.rs) |
| Slot 与 Skin | 创建 Slot 时已有同名 setup 占位符。首个 Skin 自动成为默认 Skin。现有 `SetSkinMapping` 需要 Skin、Slot、Placeholder，能从 Mesh 创建或复用 Attachment，首次关联时还会维护绘制组，并将无空间父级且无蒙皮的 Mesh 保形换父到槽骨。 | 新增“在 Slot 新建候选”的原子操作，复用映射与绘制组逻辑。把“新 Mesh 的初始父级”和“已有 Mesh 的换父”作为两种独立意图处理。[SDK Rig 命令](../../crates/zipzi-sdk/src/authoring/commands/rig.rs) · [Core Rig 记录](../../crates/zipzi-core/src/state/rig_records.rs) |
| 两棵树与属性 | 普通 Mesh 的父行按 PartOwner 或 DeformParent 计算。Part Tree 另列 Slot 下的 RigAttachment，Skin 映射行也指向附件。索引已有 Attachment 指向 Slot 和 Mesh 的关系。“解除 Mesh 关联”目前挂在 Attachment 属性上。 | 改主行父级、Skin 映射的选中目标和属性入口。保留底层附件身份，供播放、导入和解除关联使用。[树投影](../../crates/zipzi-editor-core/src/document/projection.rs) · [骨骼对象索引](../../crates/zipzi-editor-core/src/objects/skeleton.rs) · [Slot 与 Skin 属性](../../crates/zipzi-editor/src/panels/properties/slot_skin.rs) |

## 新建与读回的公共契约

| 明确指定的创建目标 | 所属 Part | 新 Mesh 的空间父级 | 树中落点 |
| --- | --- | --- | --- |
| Part | 指定的 Part | 无，使用模型空间 | Part Tree 显示在 Part 下，Deformer Tree 进入无父级分组 |
| Bone | 骨所属的 Part | 指定的 Bone | Bone Tree 和 Deformer Tree 都显示 `Bone → Mesh`，Part Tree 显示在所属 Part 下，骨下有几个 Slot 都不影响结果 |
| Slot | 槽骨所属的 Part | 槽骨 | Bone Tree 显示 `Bone → Slot → Mesh`，Part Tree 显示在所属 Part 下，Deformer Tree 显示 `Bone → Mesh` |

建议在现有 v4 Command 契约中增设带目标的创建命令，复用 `MeshCreateSpec` 与类型化的 `ObjectAddress`。目标只填一次，SDK 推导 Part 和初始空间，返回的 `created` 始终是 Mesh ID。无目标的 `CommandCreateMesh` 和可指定两个插入锚点的低层场景命令继续服务既有脚本。Editor 仍负责把选择解析为明确目标或已有插入位置，在同一个 SDK Draft 中提交。从 Rust 契约生成 Python 命令和参考文档，在可运行的 recipe 中演示 Local 和 Connected 共用的 `draft.apply` 入口。[命令与返回值](../../crates/zipzi-contract/src/kernel_commands.rs) · [命令派发](../../crates/zipzi-sdk/src/authoring/commands/dispatch.rs) · [Python 生成与验证](../../crates/zipzi-python/README.md)

下面的 Python 调用使用手骨地址和几何创建袖口。新建时的顶点位置按最终父空间解释，手骨和武器槽都使用对应骨的局部坐标。已有模型空间 Mesh 若要换父并保持画面位置，则使用保形换父。[几何空间查询](../../crates/zipzi-core/src/state/inspection.rs)

```python
with session.draft("新建袖口") as draft:
    result, = draft.apply(v.CommandCreateMeshUnder(
        under=v.ObjectAddress(kind=v.ObjectKind.BONE, id=hand_id),
        spec=v.MeshCreateSpec(name="袖口", geometry=cuff_geometry),
    ))
    cuff_id = result["created"]
```

若从 Bone Tree 的 Mesh 行选择“新建同级 Mesh”，按该主行的可见父级创建。比如右键武器槽里的剑新建同级，应得到同槽的另一个候选。普通 Part 兄弟仍使用既有插入锚点。点击皮肤面板里的映射可定位到 Slot 下的主行，再从实际父级创建。

为 agent 增加按 Mesh ID 读回放置关系的轻量查询，返回所属 Part、实际空间父级及可空的 Slot。查询与树从同一份快照的原生关系推导，支持 Draft 和已发布状态。这样脚本能用一次读回核对结果，无需分页取出全部附件、拼接 ID 或查询整个树。树构建可一次索引全部关联，避免为每行重新扫描 Rig。[现有 Runtime 查询](../../crates/zipzi-runtime/src/query.rs) · [双向关系索引](../../crates/zipzi-editor-core/src/objects.rs)

## Slot 候选的创建和切换

“在 Slot 新建 Mesh”的完成条件是 Mesh 可被选作该槽的内容。一个 Skin 在同一 Slot 的同一 Placeholder 上只映射一个附件。给第二把武器沿用同一个默认映射键，会覆盖第一把。建议采用以下写入规则。[映射写入](../../crates/zipzi-sdk/src/authoring/commands/rig.rs) · [setup 与多层 Skin 的解析](../../crates/zipzi-core/src/skeleton/rig.rs)

| 创建前的状态 | 单次创建提交的结果 |
| --- | --- |
| 槽只有一个占位符，setup 指向它，尚无候选或映射（新建 Slot 的初始状态） | 复用该占位符，把第一把武器映射到默认 Skin。整个文档还没有 Skin 时，在同一 Draft 建立首个默认 Skin。普通 Part 或 Bone 下建 Mesh 不产生这些记录。 |
| 已有候选或映射，包括控制附件、其他皮肤和当前未显示的候选 | 给新 Mesh 分配独立占位符，在默认 Skin 增加一条映射。保留 setup 占位符、已有映射和皮肤层。选中新 Mesh 进行编辑，显示内容仍由原来的 setup 或动画决定。 |
| Slot 已明确设为空，或作者已配置其他占位符 | 保留作者的 setup 选择。为新候选建立独立映射，作者可在 Slot 属性里显式切换。 |
| 已有 Skin，但没有默认 Skin | 先确定映射应写入的 Skin。UI 提示选择，SDK 接受显式的可选 Skin 地址，缺少该参数时，返回相同原因。原有回退层与预览皮肤均保持原值。 |

先确定映射写入哪个 Skin，再按槽的结构选择占位符。显式指定的 Skin 优先，其次使用文档默认 Skin。整个文档没有 Skin 时才自动建第一个。当前动画显示空槽时，树里仍可能已有多把武器，因此第一候选的判定读取槽记录、附件和已有映射。新增候选不写动画键。整次提交只产生一条 Undo，锁定的写入对象、无效所属 Part 或过期 Draft 都应在发布前拒绝，保留原来的 Mesh、映射和历史。

例如剑正在显示时新增斧，树应展开武器槽并选中斧，属性显示它属于哪个 Slot。槽的当前显示标记仍落在剑上。用户可以直接检查斧的属性，需要在画布上查看斧时再显式切换。这里的当前显示标记取自 Slot 求值，编辑器眼睛和锁仍作用于各自的 Mesh。

给**已有 Mesh** 提供单独的“加入 Slot”动作，保留已有空间父级、模型空间或蒙皮。比如一把挂在 Warp 下的剑加入武器槽后，仍跟随 Warp。普通未绑定 Mesh 如需跟随手骨，作者可显式使用已有的保形换父操作。新动作需拆用现有映射助手中的成员关联与换父逻辑，旧 `SetSkinMapping` 的行为保留。跨 Part、已有其他 Slot 所有权、受导入 deform 或序列空间限制的对象给出具体原因。已装到同一 Slot 的 Mesh 复用既有关联。解除关联仅释放成员关系，仍受原有映射和动画引用检查约束。[换父实现](../../crates/zipzi-editor-core/src/authoring/bone_parent.rs) · [附件移动和释放](../../crates/zipzi-core/src/state/rig_records.rs) · [几何约束](../../crates/zipzi-core/src/skeleton/rig.rs)

## 树行与编辑目标

- **Part Tree** 按 Part 的父级与各对象的 Part 归属组织。
- **Bone Tree** 的根行是根骨。每个候选 Mesh 只有一个可编辑主行，显示在所属 Slot 下。直接以 Bone 为变形父级且没有所属 Slot 的 Mesh 显示在该 Bone 下。权重影响的骨不产生额外行。默认折叠、换肤和播放都不改变 Mesh 的结构位置。
- **Deformer Tree** 继续显示真实的空间父级。选中任一树里的同一个 Mesh，都进入同一份 Mesh 属性和几何编辑。Slot 里的 Region 也可能引用 Mesh，应以真实的 `mesh_id` 识别可绘制内容，并保留 Region 的图标与身份。Path、Point、BoundingBox 控制附件没有 Mesh，保留可检查的具体附件行。[附件记录](../../crates/zipzi-contract/src/skeleton.rs) · [类型与图标来源](../../crates/zipzi-editor-core/src/objects/skeleton.rs)
- **独立的皮肤面板**列出皮肤，选中皮肤可查看其映射。映射到可绘制内容时可定位同一 Mesh，映射到控制附件时定位原对象。主行使用 Mesh 名称，映射检查保留导入的附件名。Mesh 的改名、可见性和锁定作用于 Mesh ID。“从 Slot 移除”在已关联 Mesh 的属性里解析真正的 Attachment ID，和删除 Mesh 分开。候选选中态、编辑器可见性和 Slot 当前显示态各自取原来的数据。[皮肤面板](../../crates/zipzi-editor/src/panels/document_panel/skeletal.rs) · [属性操作](../../crates/zipzi-editor/src/panels/properties/slot_skin.rs)
- **选中、展开与排序**按主 Mesh ID 定位创建结果并展开父链。复合命令显式建议选中 Mesh，避免把创建时一并写入的 Skin、Placeholder 或 Attachment 带入多选。过滤、键盘导航与批量显隐按对象 ID 去重。保留现有 8 px 缩进、分叉与连线配色。Part Tree 的 Mesh 行按组织关系拖放，Deformer Tree 的 Mesh 行按变形关系拖放。新增拖拽排序另案交付。[结果选择](../../crates/zipzi-editor-core/src/authoring/results.rs) · [树拖放入口](../../crates/zipzi-editor/src/panels/hierarchy_tree.rs) · [组织排序](../../crates/zipzi-editor-core/src/sorting.rs)

## 交付顺序与验收

| 阶段 | 交付边界 | 可观察的完成条件 |
| --- | --- | --- |
| 1 · Part 与 Bone | Contract、Core/SDK、Runtime/Python、Editor 的创建路由，以及 Bone Tree 对普通直挂骨 Mesh 的投影。交付带目标的创建与读回。 | 同一手骨用两棵树和 Python 分别创建袖口，读回相同的 Part 和空间父级，各树按相同规则定位。用带旋转和平移的骨核对非空几何坐标。骨下有多个 Slot 时普通创建仍只新增 Mesh。锁定、非法目标、过期计划、Undo/Redo 及普通变形器原有插入位置有回归覆盖。 |
| 2 · Slot 创建与附件行合并 | Slot 候选与默认映射原子写入、可绘制附件折叠到 Mesh 主行、Skin 映射跳转和解除关联入口一起上线。 | 空槽创建剑，再创建斧。默认画面仍是剑，两者都能通过占位符切换。显式空槽仍为空。既有多层 Skin、同 Mesh 多映射、控制附件和无映射附件均可检查。创建斧后一次撤销，Mesh 和仅为它生成的记录一并消失。任一步失败无部分写入。 |
| 3 · 现有工程与入口回归 | 提供已有 Mesh 的显式加入操作，联测属性、锁定、绘制组、保存和重开。 | Warp 下的剑加入 Slot 后，三棵树指向相同 ID，Warp 变形、绘制顺序和活动候选正确。覆盖加权 Mesh、Spine Region、linked mesh 的时间线来源、序列和控制附件。切换皮肤与播放不重排树。SDK Local/Connected 与树菜单、工具栏、快捷键得到一致结果。 |

此次不需要新增持久化的“树父级”字段。文档兼容从 v22 起，实施时用支持版本的旧工程打开、另存当前格式并重开，同新建的混合样本核对 Mesh ID、空间父级、Slot、映射、绘制组及采样结果。协议改动另外检查命令生成产物、现有无目标请求和旧调用示例。[兼容回归](../../crates/zipzi-project/tests/native_compatibility.rs) · [Spine 导入回归](../../crates/zipzi-project/tests/spine_dating.rs) · [Python 类型及运行回归](../../crates/zipzi-python/tests/test_kernel.py)

### 实施验证记录

| 已运行的入口 | 已核对的行为 |
| --- | --- |
| Editor Core 创建与导入用例 | 在 Part、Bone、Slot 下创建，选中新 Mesh，核对三棵树的父行、默认候选、撤销重做与保存重开。导入的 Spine Region 可以通过实际 Mesh 选中。[场景创建测试](../../crates/zipzi-editor-core/tests/cases/scene_creation.rs) · [导入场景测试](../../crates/zipzi-editor-core/tests/cases/viewport_rendering.rs) |
| Editor 界面测试 | 另一个对象处于选中状态时，右键 Slot 创建的 Mesh 仍落到该 Slot。检查 Mesh 属性和设置姿势标记，并运行既有创建命令、树选择与两棵树的层级线截图检查。[Slot 菜单测试](../../crates/zipzi-editor/headless_tests/deformation_creation.rs) · [树选择](../../crates/zipzi-editor/headless_tests/tree_selection.rs) |
| SDK Local 和 Connected | 采样带旋转和平移的手骨，核对袖口的三个顶点。读回 Warp 子网格加入 Slot 前后的空间父级。检查首个与后续候选、显式空槽、未选默认 Skin 时的失败及显式指定 Skin 后的成功，并校验生成产物。[Python SDK 测试](../../crates/zipzi-python/tests/test_kernel.py) · [SDK 创建位置回归](../../crates/zipzi-sdk/tests/scene_creation_placement.rs) |
| 原生工程与 Spine 导入 | 原生兼容目标的 15 项测试及 Spine dating 导入目标的 3 项测试通过，覆盖旧工程重开和 Region 身份保留。[原生兼容测试](../../crates/zipzi-project/tests/native_compatibility.rs) · [Spine 导入测试](../../crates/zipzi-project/tests/spine_dating.rs) |
