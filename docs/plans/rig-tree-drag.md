# Part Tree 与 Deformer Tree 的骨骼拖放方案

**方案草案 · 2026-11-29**。基于已接入的 [Mesh 创建与 Slot 关联](mesh-tree-authoring.md)。下文记录拆分 Bone Tree 之前的设计讨论。

**2026-11-30 更新**　Part Tree 已专用于 Part 归属，Deformer Tree 按空间父级组织。下文涉及 Slot、直挂骨 Mesh 与候选 Mesh 的骨骼树交互应在独立 Bone Tree 中重新评估。当前 Bone Tree 支持选择和创建，拖放仍属后续方案。

建议先开放同级排序，再开放语义明确的换父。骨骼树里有三种不同的关系。Bone 的父级决定骨链，Slot 决定可切换的内容，Mesh 的空间父级决定几何如何变形。例如，剑在武器 Slot 中，同时是 Warp 的子网格。在 Part Tree 里把剑排到斧前面，只调整候选列表。去 Deformer Tree 把剑移到手骨下面，才进行空间转换。

## 现状核查

| 对象或行 | Part Tree 现有拖放 | Deformer Tree 现有拖放 |
| --- | --- | --- |
| Bone | 两棵树都不能从骨行开始拖。Part Tree 中骨行也不接收拖入。菜单或属性已有“更改骨骼父级”。 | Bone 可作 **Inside 目标**，通过验证的 Mesh 或 Warp 能挂到骨上。子骨不能拖动排序，Bone 也不属于 Mesh 的变形排序集合。 |
| Slot | 出现在所属 Bone 下，不能起拖或接收拖放。属性中的“默认绘制顺序”按整个骨架的 Slot 列表写入。 | 没有 Slot 行。 |
| 普通 Mesh | 可在真实 Part 成员间前后排序、换到其他 Part，或移出 Part。跨容器的边缘落点也可能改变所属 Part，须通过文档校验。 | 可在真实变形兄弟间排序；可拖入支持的 Bone、Warp 或 Rotation，也可拖回模型空间。跨父级落到兄弟边缘会按目标父级转换并插到指定位置。 |
| Part Tree 中直接挂骨的 Mesh、Slot 下的候选 Mesh | 主行指向真实 Mesh。行上的守卫同时关闭了起拖与接收，防止通用组织移动把可见父行误解为 Part。 | Mesh 仍按真实空间父级出现，沿用上述变形拖放能力。Slot 成员资格本身不提供变形父级。 |
| 占位符、控制附件 | 位于 Slot 下，尚未开放拖放。 | 没有对应行。 |

当前鼠标路径是 `hierarchy_tree.rs` 绑定源和目标 → `SortState` 捕获所选对象及文档上下文 → `drop_position` 判定 Before / Inside / After → 悬停检查及缓存 → 松手重新规划并发布。容器行中间 50% 是 Inside，上下各 25% 是边缘；普通叶行按上下半行判断。两棵树的投影不同，现有手势会拒绝跨面板投放。眼睛、锁与展开按钮有各自的输入路径。[树行绑定](../../crates/zipzi-editor/src/panels/hierarchy_tree.rs) · [手势与提交](../../crates/zipzi-editor/src/panels/sorting.rs) · [现有界面测试](../../crates/zipzi-editor/headless_tests/sorting.rs)

排序有三个容易混用的来源。

- 两树先分别使用 `HierarchyOrder.organization` 和 `deformation` 给场景成员定序。构树随后对每个 Bone 的子行再排序，Slot 在前、子 Bone 其次、其余在后。前两组按名称自然排序，例如 `Pelvis2` 排在 `Pelvis10` 前。Part 下及树顶的根骨没有这层自然排序。当前验证器也不会接受把 Bone 或 Slot ID 填入这两条场景顺序。[树投影](../../crates/zipzi-editor-core/src/document/projection.rs) · [顺序校验](../../crates/zipzi-core/src/model_validation/hierarchy_order.rs)
- 普通 Part 成员使用 `OrganizationEdit::Move`。变形集合包含 Mesh 和 Transform，Bone 可以是该集合的父对象。相同变形父级下调整顺序无需转换顶点。改变父级走已有保形规划，悬停做结构检查，提交时才构建数值转换。[移动规划](../../crates/zipzi-editor-core/src/authoring/moving.rs) · [目标与坐标转换](../../crates/zipzi-editor-core/src/authoring/reparenting.rs) · [变形集合](../../crates/zipzi-core/src/model_validation/scene/mod.rs)
- `RigEdit::SetSlotOrder` 移动全局 Slot 记录，求值器在没有动画绘制顺序覆盖时使用这个顺序。骨 A 和骨 B 的 Slot 可以在全局列表中交错。在同一个骨下交换两行时调用这个命令，可能连另一根骨上的图像遮挡都变了。同理，改 setup placeholder 或重写 Skin 映射会切换内容，均不适合作为树排序的写入路径。[Slot 属性](../../crates/zipzi-editor/src/panels/properties/slot_skin.rs) · [Slot 写入](../../crates/zipzi-core/src/state/rig_records.rs) · [骨骼求值](../../crates/zipzi-core/src/skeleton/rig.rs)

## 建议开放的同级排序

| 拖动行 → 上下边缘落点 | 可用视图和范围 | 建议写入 |
| --- | --- | --- |
| Bone → 兄弟 Bone | 两树。相同父 Bone；根骨须同属一个 Part。两树显示相同的骨兄弟顺序。 | 保存该组 Bone 的手工树顺序。父骨、绑定姿势、求解顺序独立。 |
| Slot → 兄弟 Slot | Part Tree。仅同一个 Bone。 | 保存该骨下 Slot 的手工树顺序。绘制顺序继续在 Slot 属性编辑。 |
| Mesh → 同级场景成员 | Part Tree 的真实 Part 成员，Deformer Tree 的真实变形成员。 | 复用现有组织／变形排序，保留当前合法的混合场景成员排序和跨容器行为。 |
| 直挂骨 Mesh → 直挂同一骨的 Mesh | Part Tree。两者均没有所属 Slot。 | 按该投影下可见的同类兄弟重排组织顺序。Deformer Tree 仍读自己的顺序。 |
| 候选 Mesh → 同一 Slot 的候选 Mesh | Part Tree。以真实 Mesh ID 为单位，同一 Mesh 的多个 Skin 映射只对应一个主行。 | 只排这些主行。剑和斧交换行序后，原来显示剑的 setup 与动画仍显示剑。 |

保留骨下“Slot、子骨、其他对象”的分组。Bone 与 Slot 即使相邻也不能互作边缘锚点；不同 Slot 的两把武器也不能用一条插入线表达迁移。新增的骨骼相关边缘落点只表示同级排序，跨父级用容器行中央。过滤时以目标 ID 在**完整兄弟集合**中确定位置，隐藏成员保留相对顺序。从独立的皮肤面板点击映射会定位到 Slot 下的实际对象。后续树操作以该行为准。[现有行引用](../../crates/zipzi-editor-core/src/tree.rs) · [键盘来源](../../crates/zipzi-editor/src/panels/hierarchy_tree/selection.rs) · [步进规划](../../crates/zipzi-editor-core/src/authoring/stepping.rs)

## 建议开放的换父与成员变更

| 源 → 容器中央 | 建议处理 |
| --- | --- |
| Bone → Bone | 两树均支持单根骨带子树移到同 Part 的另一根骨。Part Tree 中拖回**原所属 Part**，或在 Deformer Tree 拖到底部根区，表示成为该 Part 的根骨。复用现有 Bone 换父，保留 bind 与 setup 世界姿势，检查环、自身、锁和无法保形的父空间。现有动作关键帧仍会在新骨链中求值，提示应说明这个影响。 |
| 未加入 Slot 的 Mesh → Bone | 两树均可在同 Part 显式更改空间父级。Part Tree 也调用 Deformer Tree 的保形规划。若 Mesh 当前挂在 Warp 下，落点提示显示“从 Warp 改挂到手骨”。加权 Mesh、由附件变形键或序列位置控制的几何继续执行现有空间限制。 |
| 未加入 Slot 的 Mesh → Slot | 仅 Part Tree。用现有 `AddMeshToSlot` 加入同 Part 的 Slot。原有 Warp、Bone、模型空间或蒙皮保留。落点提示“加入武器槽”，复用首个候选和默认 Skin 规则；需要选 Skin 时，取消选择不产生历史。松手到自己已经所属的 Slot 为无操作。 |
| 已有 Slot 的 Mesh → 新空间父级 | 在 Deformer Tree 仍可按已有规则拖到 Bone、Warp、Rotation 或模型根，成功后保留 Slot 资格。在 Part Tree 中，候选拖到另一骨或 Part 会同时暗示离槽与换父，首版关闭这种组合落点。 |
| Mesh → Part 或模型根 | 普通 Part 成员在 Part Tree 继续改变所属 Part。直挂骨 Mesh 拖回原 Part，首版只通过 Deformer Tree 的根区显式解除空间父级；受保护的离槽操作继续走 Mesh 属性。两个根区按当前操作分别写明“移出 Part”“移到模型空间”或“设为根骨”。 |
| Slot → 另一 Bone | 首版关闭。底层 `PutSlot` 可以写 `bone_id`，但它没有为这次拖动规划槽内控制附件的局部坐标、关联 Mesh 的独立空间、约束目标或已有动画。后续若开放，先做同 Part **空且无引用**的 Slot，再为已用 Slot 定义预览与验收。 |
| 候选 Mesh → 另一 Slot | 首版关闭。已有 `AddMeshToSlot` 拒绝抢占其他槽；低层释放或转移还要检查 Skin 映射、deform、序列和 linked mesh 的时间线引用。后续应以“迁移候选”显式选择如何处理原映射和活动项。 |

在两棵树之间移动指针、Bone 拖入 Slot/Mesh/Warp、Slot 拖入 Mesh、跨 Part 迁移骨链均不给合法落点。上述新增换父先支持单对象，新增同级排序可支持同父同类的多选整体移动。现有场景多选仍走原规划；混合选择中如有受保护的投影行，整次拒绝，避免从普通行起拖绕过单行守卫。[Bone 换父规划](../../crates/zipzi-editor-core/src/authoring/bone_parent.rs) · [姿势与同 Part 校验](../../crates/zipzi-core/src/state/bones.rs) · [Mesh 换父限制](../../crates/zipzi-core/src/model_validation/conversion/reparent.rs) · [Slot 成员写入](../../crates/zipzi-sdk/src/authoring/commands/rig.rs) · [附件转移条件](../../crates/zipzi-contract/src/skeleton.rs)

## 实施范围与顺序

1. **先统一落点判断，再接已有命令。** 在 Editor Core 集中解析树种类、源主行、可见父级、真实父级、目标及边缘／中央。拖拽、上移下移和“移动到”共用同一判断。键盘和多选入口也需要从当前树的主行解析源对象及所在分支。提交复用现有命令和版本检查；悬停缓存目标与操作，骨换父的子树影响扫描及几何转换留到落点确定之后。保持自动展开、滚动、取消及移动后定位。[手势提交](../../crates/zipzi-editor/src/panels/sorting.rs) · [目标选择器](../../crates/zipzi-editor/src/panels/sorting/destination.rs)
2. **交付 Mesh 同级排序、Bone/Mesh 换父及加入 Slot。** 已有 Mesh ID 合法存在于组织顺序。对“同骨直挂”与“同 Slot 候选”，先从完整组织顺序抽取该组，移动后回填该组原来占用的位置；隐藏或属于其他组的行保持原位。旧工程若只有部分显式顺序，先按当前可见投影补齐有效次序。Core 校验同 Part、相同可见父级和完整源集合，一次只写组织顺序。换骨、保形换 Mesh 父级、加入 Slot 各自走现有 Draft 命令。这一阶段可沿用 v35。[组织顺序实现](../../crates/zipzi-core/src/model_validation/organization/scene.rs) · [Mesh 主行投影](../../crates/zipzi-editor-core/src/document/projection.rs)
3. **独立交付 Bone 与 Slot 的手工兄弟顺序。** 建议在 `HierarchyOrder` 增加可选的骨骼兄弟顺序，以“父对象 ID、子类型、子对象 ID 列表”表示；根骨使用所属 Part 作为组主。只保存用户已排序的组，两树共读 Bone 组，Part Tree 另读 Slot 组。首次排序以当前显示顺序初始化；之后改名保留手工位置，新成员追加，移出或删除清理旧组，复制使用新 ID。没有手工顺序的组继续沿用当前显示。Deformer Tree 将同 Part 的根骨回填到其原有位置，其他 Part 的根骨和顶层 Deformer 不随拖动挪位。Core 校验成员身份、父级和唯一性，从共享契约暴露按稳定 ID 和锚点移动的操作，供 Editor 与 SDK 共用。无需再存一份树父级。[顺序契约](../../crates/zipzi-contract/src/document/state_and_pose.rs) · [Core 顺序校验](../../crates/zipzi-core/src/model_validation/hierarchy_order.rs)
4. **格式随第三阶段升级。** 原生 v36 已用于统一几何父级字段，`HierarchyOrder` 拒绝未知字段。建议增加排序字段时另升文档版本，缺省为空，旧文档打开时不生成手工次序。同步更新 codec、二进制／Python 契约生成、复制删除与 Undo/Redo。按仓库要求打开受支持的 v22 起样本，另存当前格式并重开；用 v35 多根骨、多个 Slot 的样本核对首次打开顺序、首次手工排序与重开结果。[当前版本](../../crates/zipzi-project/src/codec/mod.rs) · [解码](../../crates/zipzi-project/src/codec/state_decode.rs) · [兼容测试](../../crates/zipzi-project/tests/native_compatibility.rs)

## 验收

| 场景 | 通过条件 |
| --- | --- |
| 两棵树的骨与根区 | 同骨下拖 `Pelvis10` 到 `Pelvis2` 前，两树同序，改名及保存重开仍同序。跨父边缘不给插入线，中央成功换父。拖向后代、异 Part 或锁定目标，历史和 redo 不变。 |
| Slot 顺序与画面遮挡 | 构造全局顺序 A骨/前景、B骨/角色、A骨/背景。在 A 骨下交换两个 Slot，核对 setup 和含 draw-order 键的动画帧，绘制顺序、图像遮挡与当前候选均保持。 |
| 两把武器和一个 Warp | 剑斧同槽排序只动树；带 Warp 的盾拖入槽后仍跟随 Warp。Deformer Tree 中显式改挂到骨后比较姿势采样；对有权重、deform 或序列位置的样本核对拒绝理由与无部分写入。 |
| 真实输入与历史 | 覆盖行上下边缘／中央、折叠悬停、筛选、从皮肤面板定位后的主行、鼠标和键盘、多选含祖孙或锁定对象、Escape、文档切换、松手前版本变化。有效动作一次 Undo；无操作和取消保留 redo；眼睛和锁仍不会开启拖动。 |

本轮在当前工作区运行了既有基线，Editor 的 `headless_tests::sorting::` 24 项、Editor Core 的 `sorting::` 9 项及 `palette_reparent::` 9 项均通过。其中有一条现有 UI 测试显式断言 Bone 行不能起拖；开放后应改为分别验证骨标签能起拖、状态控件不能起拖。上表是新增行为的验收用例。[Editor 拖放基线](../../crates/zipzi-editor/headless_tests/sorting.rs) · [组织排序基线](../../crates/zipzi-editor-core/tests/cases/sorting.rs) · [变形换父基线](../../crates/zipzi-editor-core/tests/cases/palette_reparent.rs)
