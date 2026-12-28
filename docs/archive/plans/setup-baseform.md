# Setup 下编辑已绑定对象的基础形状

2026-12-28 · 基于 `3a0fc1f2e` 复现，已实施。下文保留修复前的调查与验收方案。

**用户在 Setup 选中已绑定的网格，应该能直接拖动基础顶点，松手后看到结果，切回 Character 时保留原来的关键形状。** 同一规则适用于 Warp 基础晶格和 Bone 基础姿态。对象有没有绑定、参数恰好停在键上还是两键之间，都不应改变这一次操作的写入位置。

修复需要同时处理三个问题。当前 Setup 会拒绝部分基础编辑，即便直接写入基础数据，画面也可能继续显示参数采样结果。反过来，Character 下编辑未采样的属性，有时会静默修改基础值。**先防止写错数据，再让显示和编辑使用同一份基础姿态。**

## 实施结果

Setup 直接显示和编辑基础姿态，保留蒙皮、层级和 Glue。参数输入仍会保存。切回 Character 后，画面重新应用采样和增量。未采样的成员不能通过属性编辑写回基础值，画布补键仍按原规则执行。仅有样本映射的 Offscreen 在 Setup 显示中性外观，基础顺序与合成开关仍可独立编辑。整根骨骼恢复原形需要所有几何通道都可写，部分采样时无法在 Character 整体恢复。

用原工程的临时副本按下表相同入口复测。每次成功操作都检查历史和画面，再撤销。绘制顺序只检查能开始微调，随后取消。未向原文件写入。

| 对象 | 复测结果 |
| --- | --- |
| Mesh | 185 个中 86 个移动后画面变化，95 个没有可编辑目标，3 个由 Glue 固定顶点，1 个受 Glue 影响过弱。185 个均能开始微调绘制顺序 |
| Warp | 114 个都能移动且画面变化 |
| Part | 21 个移动后画面变化，7 个没有可编辑目标，3 个受 Glue 混选限制 |
| Bone | 56 根旋转后画面均有变化 |

按最终顶点位置比较，`ArtMesh124`、`Warp59`、`Heart`、`Rotation29` 各有 1、157、8、178 个绘制对象变化。这里统计的是 Editor Core 提交的画布帧。GPUI 连续拖动和保存重开使用独立的小型测试工程。

## 工程复现

用 `mao_pro.zipzi` 的临时副本启动 Editor Core，进入 Modeling，显式调用 `enter_setup`，保留打开时的参数值。每次单选一个对象，用 `preview` 和 `present_frame` 提交画布帧，再调用下表的入口。成功的移动立即 Undo，未保存工程。这里测的是编辑器命令，未模拟 GPUI 鼠标操作，也无法确定用户当时选中了哪个对象。

| 对象与操作 | 本次检查范围 | 结果 |
| --- | --- | --- |
| Mesh 平移，`nudge_selection(+1, 0)` | 260 个中作用域为 `MeshCell` 的 185 个 | 90 个报 `Open a character axis to edit the keyform`，如 `ArtMesh124`。其余 95 个提示没有可编辑的画布对象 |
| Warp 同样平移 | 116 个中作用域为 `Shape` 的 114 个 | 114 个都报同一句，如 `Warp59` |
| Part 同样平移 | 全部 31 个，Part 自身作用域均为 `Object` | 19 个报同一句，如 `Heart`。7 个没有可编辑目标，3 个受 Glue 混选限制，2 个成功 |
| Bone 选择旋转工具，`begin_bone_nudge(Right, 1)` | 59 根中 55 根为 `Shape`，1 根为 `BlendShapeBaseRequired` | 56 根都报 `Select the matching edit target`，如 `Rotation29` 和 `Rotation3` |
| Mesh 绘制顺序，`begin_draw_order_nudge(1)` | 同一批 185 个 Mesh | 185 个都报 `Property target changed` |

同一个 Mesh 可能既被单独选中又属于某个 Part，表中各行不能相加。没有可编辑目标与 Glue 混选分别由[可见成员筛选](../../../crates/zipzi-editor-core/src/selection_transform.rs#L6)和[批量编辑校验](../../../crates/zipzi-editor-core/src/control_edit.rs#L625)处理，不计入本次关键形状报错。

**单独验证预览。** 对可见的 `ArtMesh124` 使用 [场景内容命令](../../../crates/zipzi-editor-core/src/authoring/content.rs#L48)，显式指定 `ShapeTarget::Base`，把顶点 ID 1 的局部 X 从 0.3696851 改到 1.3696852。基础数据更新、绑定不变、历史增加一步，但重新出帧后该 Mesh 的全部求值顶点与操作前相同。Undo 恢复原值。[网格求值](../../../crates/zipzi-core/src/evaluation/meshes.rs#L123)会优先取位置列。只调整编辑权限仍会出现拖动没有视觉反馈的问题。

### 补充实验

| 条件 | Editor Core 实测 | 修复要求 |
| --- | --- | --- |
| 新建 Bone，只为旋转建三点采样。另建 Warp，只为晶格建三点采样 | 在 Character 用 `commit_properties` 提交未绑定的模型不透明度，两次都成功，基础不透明度均从 1 变为 0.4。切到 Setup，原来的 `Shape` 作用域却不允许写入 | 逐字段确定目标。Character 属性面板里没有可写样本的字段只读，画布已有的自动建键能力保留 |
| 原工程的 7 个 Glue 都返回 `Object`。在副本中给首个 Glue 新增普通三点采样 | 切回 Setup 后为 `GlueKeyform`，`property_write_allowed` 拒绝该作用域、允许 `Object` | 区分基础强度、普通采样、BlendShape 增量与接缝顶点权重 |
| 原工程没有 Offscreen。另建 Part，增加普通参数轴并开启离屏合成 | Setup 得到 `OffscreenKeyform`，常规作用域写入被拒。显式执行 `OrdinaryBindingAction::PartDrawOrder` 却可将样本绘制顺序从 0 改成 1 | 区分 Part 基础顺序、绑定面板的样本顺序和 Offscreen 映射外观 |

## 各入口为什么会选错

1. **画布控制点先看绑定。** [resolve_target](../../../crates/zipzi-editor-core/src/control_edit.rs#L361) 在 Setup 仍可能查找 Mesh 的 BlendShape、普通位置样本或 Warp 样本，再用 `check_destination` 拒绝。位于插值位置时，查找样本还会更早报“请调到已有关键形状”。[操作提示](../../../crates/zipzi-editor-core/src/tools/access.rs#L111)、[拖动](../../../crates/zipzi-editor-core/src/tools/controls.rs#L211)、[键盘与容器平移](../../../crates/zipzi-editor-core/src/selection_transform.rs#L160)、[膨胀笔刷](../../../crates/zipzi-editor-core/src/tools/inflate.rs#L77)、[变形器调整](../../../crates/zipzi-editor-core/src/deformer.rs#L446)和 [Warp 形状命令](../../../crates/zipzi-editor-core/src/document/warp_grid.rs#L30)共享这个判断。Part、Offscreen 的整组操作会展开到成员，任一目标失败都可能拦住整组。
2. **Bone 和属性面板先按对象选样本。** [属性读取](../../../crates/zipzi-editor-core/src/document/properties/read.rs#L292)根据绑定返回整组作用域，[模式校验](../../../crates/zipzi-editor-core/src/timeline/tabs.rs#L292)在 Setup 仅接受对象或资源。[骨骼手柄与实际变换](../../../crates/zipzi-editor-core/src/viewport/pose.rs#L261)因此同时受阻。[长度柄命中](../../../crates/zipzi-editor-core/src/viewport/pose/hit_test.rs#L13)也要求 `Object`，所以属性面板可改骨长时，画布仍可能没有长度柄。零长度旋转骨保留自身的手柄规则。
3. **Character 的检查只到组，写入却按成员。** [Shape 分组](../../../crates/zipzi-editor-core/src/property/shape.rs#L37)允许缺少分组的成员，`stage` 返回 `false` 后，[Bone](../../../crates/zipzi-editor-core/src/property/bone.rs#L543) 和 [Warp](../../../crates/zipzi-editor-core/src/property/deformer.rs#L387) 把这些成员写回基础值。插值、共享列、分别绑定的 X/Y、颜色的不同分量都要独立校验。
4. **其他入口单独决定可写性。** [Inspector](../../../crates/zipzi-editor/src/properties/editing.rs#L383) 只为 Mesh、Bone 和 Warp 分开判断静态字段与姿态字段。Part、Glue 可能连名称等静态字段也被整组禁用。[绘制顺序](../../../crates/zipzi-editor-core/src/draw_order.rs#L19)能生成样本补丁，直到[开始预览](../../../crates/zipzi-editor-core/src/property.rs#L905)才被拒绝。[原形记录与恢复](../../../crates/zipzi-editor-core/src/deformer_original.rs#L33)也捕获当前作用域。这些入口都需要与画布对齐。

## 建议的编辑规则

由编辑器当前的 [EditTarget](../../../crates/zipzi-editor-core/src/timeline/tabs.rs#L204)、操作和具体字段共同决定写入地址。布局名、后台标签、选中对象的绑定数量、参数值是否为零都不能代替这次选择。基础形状与参数默认值处的关键形状可以完全不同。

| 对象或字段 | Setup 直接编辑 | Character 形状编辑 |
| --- | --- | --- |
| Mesh | `base_positions`、基础外观、归自己所有的绘制顺序 | 继续按现有规则选择普通样本、指定 Deform 或 BlendShape 增量，保留中性点规则 |
| Warp | `warp.points`、`warp.bezier` 和基础外观 | 晶格与外观按各自采样组寻址。保留共享输出、非中性增量等限制 |
| Bone，含导入的旋转骨 | `bone.setup` 的局部变换和模型外观。骨长、继承与图标仍为基础字段 | 仅写可定位的采样成员或已有的可编辑曲线。沿用当前手势允许的自动建键 |
| Part、DrawOrderGroup、Slot | 按[顺序所有者](../../../crates/zipzi-editor-core/src/document/properties/read.rs#L273)写 Part、独立 Mesh 或 Slot。名称、启用等静态字段独立判断 | 仅写有对应地址的样本。Slot 的基础顺序不改成 Mesh 样本 |
| Offscreen | 静态合成设置按原有权限编辑。未绑定 Part 的静态外观可改，只有样本映射的外观只读 | 经 Part 样本定位外观，保留共享索引的分离规则和负数中性标记 |
| Glue | [基础强度](../../../crates/zipzi-editor-core/src/property/glue.rs#L166)写 `glue.intensity`。顶点对权重继续由接缝工具管理 | 普通强度样本或明确的增量样本。混合来源不明确时只读 |

**保留的边界。** Motion 只走已支持的动作通道。结果预览、父级预览、联动预览和未选函数不能借此写基础形状。`SetupWeights` 仍只在参考姿势上改权重。锁定、不可逆父空间、约束占用和隔离范围继续生效。检查了[属性适配器](../../../crates/zipzi-editor-core/src/property.rs#L533)，Slot、RigConstraint、Placeholder 和 ControlShape 未经过上述普通形状作用域分支，作为回归对照。骨骼图标、拓扑编辑、保形换父、调整网格密度等有自己的写入规则。特别是显式结构转换可能需要同步多个样本，应保留其确认和撤销语义。

## 修复顺序

### 1. 先把写入地址固定下来

- 给 [Editor 属性写入](../../../crates/zipzi-editor-core/src/property.rs#L889)和[命令执行](../../../crates/zipzi-editor-core/src/workspace.rs#L506)共用的检查传入实际修改字段。在 Character 下，缺少目标的成员不得落到 setup。属性面板禁用并说明需要在哪个参数上采样。X/Y 成组输入、颜色部分通道、共享列要按实际变化的分量校验，任一分量不可写就整笔拒绝。保留[画布自动补样本](../../../crates/zipzi-editor-core/src/authoring/canvas_keys.rs#L188)的独立路径。
- 把[绑定面板的 Part 样本顺序](../../../crates/zipzi-editor/src/panels/properties/binding.rs#L43)与普通顺序编辑分开。[现有命令](../../../crates/zipzi-editor-core/src/authoring/ordinary_binding.rs#L363)直接写样本，建议仅在匹配的 Character 轴和样本有效时允许执行，同时调整该动作的 [Setup 限制](../../../crates/zipzi-editor-core/src/authoring/ordinary_binding.rs#L528)。新建绑定、增删轴等显式管理操作维持原权限。
- 指针按下或属性输入开始时，记录文档及版本、模式、对象、字段、样本身份和原值。开始、预览、提交共用判定。切轴、切模式、删除绑定、撤销或外部发布后废弃过期操作。保留[已有的切换清理](../../../crates/zipzi-editor-core/src/workspace.rs#L293)，不把旧手势重放到新目标。

### 2. 让 Setup 显示可编辑的基础姿态

建议普通 Setup 使用整场景的基础姿态，保留原有参数输入与各标签光标，切回 Character 再按原输入求值。需要观察参数结果时切到 Character 查看参数预览。这样会改变部分工程进入 Setup 时的显示，尤其是靠参数隐藏的部件，需以实际工程对照检查。避免只替换选中物体的顶点，否则父级变形、蒙皮和拾取仍可能取自另一帧。

- 在 [PreviewState](../../../crates/zipzi-core/src/preview.rs#L37) 区分基础姿态与正常求值，默认保持现有行为，由 Editor 显式选择。使[正式帧与候选帧](../../../crates/zipzi-editor-core/src/document.rs#L1142)、[场景缓存](../../../crates/zipzi-editor-core/src/session.rs#L791)和[绑定预览](../../../crates/zipzi-editor-core/src/document/weight_binding.rs#L38)采用相同策略。模式变化应使相关缓存失效，即使参数值和文档版本未变。不要修改文件数据、SDK 默认求值、播放或导出。
- 基础姿态读取原始位置、外观、顺序和强度，跳过覆盖这些字段的普通样本、Character 应用、Deform 与 BlendShape 增量。继续求解基础父子关系、蒙皮、接缝和必要约束。参数归零仍可能命中关键形状。[现有预览排除项](../../../crates/zipzi-core/src/preview.rs#L19)可复用，但还要处理[独立采样的增量](../../../crates/zipzi-core/src/evaluation/evaluator.rs#L542)。
- **Offscreen 需单独处理。** [Part 外观读写](../../../crates/zipzi-editor-core/src/property/part.rs#L135)在缺少样本地址时仍可能取槽位 0。把作用域统一改成 `Object` 会有改写首个映射的风险。[合成求值](../../../crates/zipzi-eval/src/composite.rs#L148)在没有选择时按未绑定处理，多槽映射可能触发 `INVALID_LENGTH`。建议明确区分“已绑定但 Setup 不采样”和“未绑定”，前者显示中性外观并保留静态合成设置，后者读取原静态外观。保留 [Part 基础顺序](../../../crates/zipzi-editor-core/src/property/part.rs#L231)的独立读数。
- 渲染、选框、命中、工具提示、变换手柄和反算用同一帧。[Bézier 控制器](../../../crates/zipzi-editor-core/src/warp_bezier.rs#L78)目前单独查样本，Setup 要从原始控制器或基础晶格生成。骨骼使用基础局部值做编辑基线，世界坐标只用于定位。暂停动作参考轮廓、权重参考帧与普通 Setup 分开。

### 3. 同步开放画布与属性编辑

在同一批修改内接通第 2、3 步，避免出现可保存却看不到结果的中间状态。

- [控制点解析](../../../crates/zipzi-editor-core/src/control_edit.rs#L361)先分支。`Setup` 直接取 `MeshSource::Base` 或 `ResolvedControl::Deformer(transform, None)`，不查询参数槽位或增量编辑目标。Character 才进入样本逻辑。保留最终校验，避免在 Character 找不到样本时退回基础编辑。
- 复用现有 [Mesh 写入](../../../crates/zipzi-editor-core/src/control_edit.rs#L1132)与 [Warp 写入](../../../crates/zipzi-editor-core/src/control_edit.rs#L1375)。复核基础 Warp 分支里原样替换绑定的必要性，禁止无关表重写。Mesh 基础位移按[现有规则](../../../crates/zipzi-core/src/state/scene_content.rs#L20)携带蒙皮绑定点和显式序列位置，连续移动[从按下时的基线重算](../../../crates/zipzi-editor-core/src/document/edits.rs#L264)。普通形状编辑不批量平移关键形状，不修改增量或动作键。
- 将“有哪些采样组”与“当前字段写到哪里”分开。让属性读数、补丁的 `expected`、[基线校验](../../../crates/zipzi-editor-core/src/document/properties.rs#L119)、手柄、原形记录与恢复、[顺序面板](../../../crates/zipzi-editor/src/panels/document_panel/drawing.rs#L426)和快捷键复用字段判断。静态字段不受其他字段插值影响，失效或只读原因在操作前显示，沿用中英文本地化。涉及保留子物体、自动记录原形等额外写入时，单独验证其既有边界。

## 验收与回归

自动化使用小型构造工程，不依赖本地模型。先固定失败用例，再验证修复后的数据和画面。

| 用例 | 必须观察到的结果 |
| --- | --- |
| 同一网格顶点基础 X 为 10，默认参数处普通样本 X 为 18，无其他变形 | Setup 初始显示 10，连续拖到 11、13 后松手，基础值为 13。Character 仍为 18。切回 Setup 仍为 13，Undo 恢复 10。键间、多轴、非零增量和仅外观绑定重复检查 |
| Warp 嵌套在 Bone 下，分别测试基础晶格、Bézier、旋转与长度柄 | 点、手柄、图像、属性读数同步。普通拖动只改对应基础记录。插值位置也可编辑。共享表、独立外观组、零长度骨和约束限制保留 |
| 部分采样和反向写入 | 重跑补充实验，Character 的未绑定字段不再改基础值。已有键、补键、Deform 和增量仍能按原规则编辑，基础值不变。非法或过期补丁不产生历史 |
| Part、Offscreen、Glue、Slot | 混合绑定成员只移动一次，任一成员不合法时整笔取消。绘制顺序的按钮、输入和微调结果相同。覆盖共享映射、负索引、未绑定静态外观、Glue 强度与接缝权重、Slot 所有权 |
| 切换与持久化 | Setup、Character、Motion 来回切换，输入、光标和样本身份保持。测试取消、切换时旧回调、Undo、Redo、另存副本重开，核对绑定、共享关系、关键形状、增量及动作键。无需修改原生格式 |

更新两处固化旧行为的断言。[Warp 只读选择测试](../../../crates/zipzi-editor-core/tests/cases/canvas_objects/selection.rs#L1201)改用真正只读的场景，另断言 Setup 中允许选择。[已绑定对象属性测试](../../../crates/zipzi-editor/headless_tests/properties.rs#L162)改为按模式验证基础值和样本隔离，保留静态字段覆盖。补充 [Offscreen](../../../crates/zipzi-editor-core/src/document/properties/part_tests.rs#L101)、[Glue](../../../crates/zipzi-editor-core/src/property/glue.rs#L506)、[顺序微调](../../../crates/zipzi-editor-core/tests/cases/document.rs#L640)和[分组采样](../../../crates/zipzi-editor-core/tests/cases/function_timeline.rs#L3488)回归。

在 [ui_performance](../../references/ui-performance.md) 中沿用 [Mesh/Warp](../../../crates/zipzi-editor/headless_tests/ui_performance/skinned_mesh.rs) 和 [Bone](../../../crates/zipzi-editor/headless_tests/ui_performance/bone_keyform.rs) 的真实控件测试。验证开始、至少两次连续移动、松手、Esc、Undo。每次移动复用同一候选，检查候选数据、画面、受影响的控件同步更新，不重建无关投影，也不通知整个 Editor。松手提交一步，回到起点和取消均零提交。

以下为修复后的建议命令。新用例统一带 `setup_baseform` 前缀，执行时确认命中测试。

```sh
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration setup_baseform
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --lib part_offscreen
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --lib glue_strength
./tools/test-editor.sh ui setup_edits_bound_objects
./tools/test-editor.sh ui setup_baseform
```

最后用工程副本重测表中的同一批对象。先核对 `ArtMesh124`、`Warp59`、`Heart` 和 `Rotation29` 的可视结果，再按错误类别统计。若基础姿态改变了可见成员，单列差异并检查原因，避免把空选择或未执行的命令算作通过。
