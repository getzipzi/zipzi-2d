# Animation 工作区交互

## 视口

Animation 画布支持预览、导航、对象单选和骨骼姿势编辑。悬停时使用 Modeling 的拾取顺序，高亮指针下的骨骼、网格轮廓或变形器并显示对象名称。单击当前帧中的对象替换选区，单击空白清空。右键使用 Modeling 的重叠对象列表，前三项直接显示，其余收在「更多对象」中。选择只更新 Animation 的 Tree 和 Properties。

标题栏复用 Modeling 的 Warp、骨骼与旋转变形器、透明背景网格、原点十字四个显示开关。各视口独立保存显示状态。标题栏的「预览效果」菜单独立控制表情、动作淡入淡出和物理，Timeline 的灰色合成曲线使用同一组设置。画布没有一级工具栏。暂停已有 Motion 后，从合成预览开始拖动骨骼会进入当前时间的编辑帧。单击只选中骨骼。拖动骨关节可平移，拖骨身或旋转环可旋转，拖缩放边可改局部缩放。松手写入当前 Motion，Esc 取消本次拖动，随后恢复合成预览。网格变形和参数值通过 Properties、Parameters 和 Timeline 编辑。建模配权使用 Modeling 工作区。

Properties、Parameters 和 Timeline 继续承担字段编辑与打键。切回 Modeling 后仍可使用其一级工具栏和配权工具。

<details>
<summary>前三阶段的原始设计与验收记录（含已移除的画布工具）</summary>

2026-12-03 · 已按三个阶段实施。对象字段打键、动画帧配权和跨面板连续编辑的验证入口见下方验收场景。

动画师可以停在走路动作的第 24 帧，直接在画布上摆前臂、拖袖口顶点，或在 Parameters 里调表情。三种操作都在当前 Motion 打键。如果袖口在多个动作中都跟随不当，动画师可以留在这个姿势上修正蒙皮绑定，随后拖动播放头检验其他姿势。

Animation 沿用 Modeling 的对象拾取、手柄、导航和面板交互，只开放当前工作所需的编辑操作。Tree 和 Parameters 提供完整的对象、参数入口；Timeline 展示当前 Motion 已经创作的内容；Properties 说明当前选中了什么、显示哪一刻的值，以及修改会写到哪里。

## 画布工具与写入范围

| 工具 | 如何选择与操作 | 写入位置 |
| --- | --- | --- |
| **选择**（默认） | 单击骨、Mesh 或 Deformer，Shift 单击可多选。拖骨手柄摆姿势。在选中的 Mesh 上点选或框选顶点，拖动已选顶点可移动整组选区。 | 骨骼变换和网格变形写到当前 Motion 的编辑时间。 |
| **套索** | 沿轮廓圈选对象或当前 Mesh 的顶点。Shift 追加，Alt 移除。 | 选择本身不写入文档。 |
| **笔刷** | 涂选当前帧的顶点。Shift 追加，Alt 擦除。按住主修饰键拖动已涂选顶点，按笔刷权重移动选区。 | 一次拖动写入一个 Mesh Deform 键，共用一次撤销。 |
| **蒙皮权重** | 选定 Mesh 和活动骨，在当前帧的网格上选点、刷权重或精确调整比例。工具栏持续显示目标 Mesh、活动骨和「模型权重」。 | Mesh 的基础蒙皮绑定，对使用该模型的所有 Motion 生效。每笔产生一次模型撤销记录，Timeline 的轨道和键数保持原值。 |

四个一级工具与 Modeling 共用按钮和命令，在 Animation 画布右上方显示。选中多个顶点后，Properties 中修改 X 或 Y 会对选区统一写入该坐标，各顶点保留另一轴。具有多个骨影响的顶点可在二级工具栏指定影响骨。多个对象共有的动画字段也可在 Properties 中一次改值和撤销。

切换工具时保留 Motion、播放头和适用的对象选择。骨与 Mesh 重叠时可从 Tree 精确定位。选中 Warp 或 Rotation Deformer 后显示其控制结构和驱动参数；当姿势由多个参数共同决定时，由动画师选择要写入的参数。骨长、父子关系、网格拓扑和 Deformer 的基础形状在 Modeling 编辑。

配权时以起笔帧的顶点位置拾取，用候选权重在同一时刻重新求值。每次移动都应看到袖口轮廓和权重叠色更新。普通配权沿用已有局部绑定点和影响项身份，已有加权 Deform 键仍指向原来对应的顶点和影响项。「更新绑定姿势」是另一项模型操作。笔画结束后可拖播放头或播放、暂停，到另一姿势继续检查。验证全局影响时，既要比较另一个 Motion 的轮廓，也要核对两个 Motion 的键数据。[现有配权手势](../../../crates/zipzi-editor-core/src/tools/bone_weights.rs) · [权重分配与绑定点](../../../crates/zipzi-core/src/skeleton/weights.rs)

## Parameters、Properties 与播放

有活动 Motion 且暂停在编辑态时，拖参数滑杆、拖骨、拖顶点和输入可打键的属性值，都直接写到播放头对应的编辑时间。第一笔有效变化可以创建轨道；同一时间已有唯一可写键时更新该键。沿用时间吸附、轨道及键锁定、同一目标有多条轨道时明确选择写入轨道的规则。连续手势使用同一份草稿，松手提交一次，Esc 恢复起笔前的值。参数滑杆与画布使用同样的直接打键流程。

- **Parameters** 展示模型的参数，包含还没有轨道的参数。点参数名只定位，拖滑杆才改值。动画面板的菱形操作 Motion Key；Modeling 的 Keyform 表示参数驱动的模型形状，两者使用各自的命令。
- **对象 Properties** 展示所选对象的完整属性。可打键字段旁用菱形区分「没有轨道」「已有轨道，此处无键」「此处有键」。点击菱形可以用原值打键，例如先给第 0 帧定姿再到第 12 帧拖骨。骨长等模型定义以可读的只读字段展示。因锁定等条件暂时不可写的动画字段使用禁用状态，并给出原因。
- **暂停编辑**时，字段显示当前 Motion 在编辑时间的可编辑值。骨骼显示局部值，由现有换算将输入写为相对基础姿势的 Motion 贡献。约束求解后的结果角度如需同时展示，单列为只读结果。画布、Parameters、Properties 和 Timeline 对同一通道共用读值和写值规则。[骨骼值的合成与换算](../../../crates/zipzi-editor-core/src/timeline/projection.rs)
- **播放时**，对象属性与滑杆只读，跟随画布实际呈现帧的结果。暂停后，字段恢复为当前 Motion 的可编辑值，画布继续呈现所选预览效果。键属性页显示所选键自身的时间和值。拖播放头用于定位，物理交互预览按其自身规则接收输入。开始画布编辑前校验呈现帧与编辑时间，尤其要覆盖快速换帧后立即按下的情况。[动画帧与姿势编辑](../../../crates/zipzi-editor-core/src/viewport/pose.rs)

## Timeline 的行组织

Timeline 只展示当前 Motion 中已经有键的项目，统计范围是整个片段。新建 Motion 时列表为空。第一枚键可以从画布、Parameters 或 Properties 创建；删去字段的最后一键后移除该行，失去最后一个有键字段的对象行随之消失。对象仍可在 Tree 中选中并检查。

```text
前臂
  旋转
  平移 X
袖口 Mesh
  网格变形
Parameters
  Angle X
  微笑
```

对象直接拥有已打键字段；参数项本身就是通道，键直接画在参数项行上。整张 Mesh 共用一条变形行。从属明确的项目归对应对象，如约束的 Mix。事件、整体绘制顺序和未解析的导入轨道有内容时也须可见。重复目标可在字段下展开到具体来源轨道，保留各轨道及键的身份、顺序和可编辑性。Dope Sheet、Curves、关键帧移时与插值编辑继续使用具体轨道和键引用。[动作轨道种类](../../../crates/zipzi-contract/src/document/motion_tracks.rs) · [时间轴投影](../../../crates/zipzi-editor-core/src/timeline/projection.rs)

## Tree、Timeline 与 Properties 的选择联动

Tree 和画布共享动画对象选择。Timeline 另存当前 Motion 的字段、键和事件选区。Properties 跟随最后一次**明确选择**；其他面板因联动而产生的高亮不会再触发一次选择。切回 Modeling 时可继续此前的建模选择。

| 用户的操作 | Tree、Parameters 与画布 | Properties | 播放头 |
| --- | --- | --- | --- |
| 点 Timeline 对象行名称 | Tree 定位并高亮对象，画布选中同一对象。 | 打开完整对象属性。 | 原位。 |
| 点对象下的字段名称 | 高亮所属对象。 | 保持对象属性表，滚到并高亮字段。改值写到播放头处。 | 原位。 |
| 点参数项 | Parameters 定位并高亮该滑杆，画布保留当前对象，便于观察驱动结果。 | 显示参数当前值、打键入口及只读定义。 | 原位。 |
| 单击单个键 | 定位所属对象或参数，并高亮字段和键。 | 打开该键的时间、键值及适用的插值设置，标题标明字段和键时间。 | 确认为单击后定位到键时间。 |
| 拖键、框选或 Shift 增减键 | 标出涉及的对象或参数，保留已有画布操作手柄。 | 按实际键选区显示属性；多选显示数量、涉及字段及共同适用的操作。 | 原位。 |
| 点对象行同一时刻的汇总菱形 | 选中该对象该时刻的全部实际子键。 | 显示所选键，可将它们一起移时。 | 拖汇总菱形时保持原位。 |

**展开与定位。** 点箭头只展开或折叠；Parameters 根行仅用于展开和折叠。反向从 Tree 或画布选对象时，Timeline 高亮已有对象行，保留当前展开和过滤状态。选择尚未打键的对象只更新画布和 Properties，首次写键后才出现 Timeline 行。

**字段值与键值。** 播放头在第 24 帧，点「前臂 → 旋转」字段后输入 35°，写到第 24 帧。点第 12 帧的旋转键后输入 35°，修改第 12 帧的那个键。随后单独拖播放头去第 24 帧，键属性页仍标明「旋转 · 第 12 帧」。显式选择对象或字段后，Properties 回到随播放头变化的对象属性表。

**选区与焦点。** 在 Timeline 框选十个键，点 Tree 中的袖口看属性，十个键保留为弱高亮。Delete 等快捷键按当前焦点路由，Tree 获得焦点时不能误删 Timeline 的键。回到 Timeline 后可继续移动原选区。蒙皮权重工具有明确的拾取目标：在 Tree 点骨会更换活动骨，目标 Mesh 继续高亮，Properties 保持该 Mesh 的配权控件；点另一张 Mesh 才更换配权对象。

## 代码架构

`ModelingViewport` 和 `AnimationViewport` 各自提供本工作区的呈现帧、工具列表和命令上下文。GPUI 面板负责输入、焦点与绘制，EditorCore 决定操作对象、编辑时间和写入目标。改 Motion 的入口共用 `TimelineEdit`，改蒙皮绑定的入口共用 `Document` 的模型草稿。现有骨骼拖动已经采用这种分工：`BoneDrag` 计算手柄变化，`PoseTarget` 决定更新模型属性还是 Motion 通道。[姿势手势与写入目标](../../../crates/zipzi-editor-core/src/viewport/pose.rs)

### 复用的实现

| 已有实现 | 在重构中的用途 |
| --- | --- |
| Dock 已注册的 Parts、Deformers、Bone Tree、Parameters 和 Properties 面板实例 | Animation 布局使用同一批实例。Tree 复用行、展开、搜索及范围选择计算，Parameters 复用滑杆、数值框和拖动采样，Properties 复用对象表单、字段控件和键属性页。[面板注册](../../../crates/zipzi-editor/src/docking/registry.rs) |
| `ViewportSurface`、手势捕获、`CanvasScene` 和骨骼手柄 | 复用导航、指针捕获与取消。动画帧已有 `CanvasScene::from_evaluated_animation`，可提供求值后的 Mesh 和 Deformer 拾取几何。骨骼变换、顶点 Deform 和画笔继续使用各自已有的计算。[画布外壳](../../../crates/zipzi-editor/src/viewports/mod.rs) · [手势生命周期](../../../crates/zipzi-editor-core/src/viewport/interaction.rs) · [画布几何](../../../crates/zipzi-editor-core/src/picking/scene.rs) |
| `TimelineEdit`、`TimelineCommand` 和属性控件的 `PreviewToken` | 画布、滑杆和属性框均可通过 `begin_timeline_edit(document, …)` 开始编辑，再更新、提交或取消同一草稿。Timeline 面板内部用 `begin_timeline_edit_for(binding, …)` 附加面板归属校验。关闭 Timeline 后，其他入口仍可打键。[Motion 编辑](../../../crates/zipzi-editor-core/src/timeline/editing.rs) · [面板绑定](../../../crates/zipzi-editor-core/src/timeline/identity.rs) · [属性预览令牌](../../../crates/zipzi-editor/src/properties/editing.rs) |
| `TimelineProjection`、`TimelineChannelId` 和 `TimelineKeyRef` | 共用通道采样、骨骼局部值与 Motion 贡献值换算，以及按稳定引用编辑键的能力。Dope Sheet、Curves、汇总菱形、框选与关键帧移时均指向同一组底层轨道和键。[投影与采样](../../../crates/zipzi-editor-core/src/timeline/projection.rs) · [行与键的身份](../../../crates/zipzi-editor-core/src/timeline/mod.rs) |
| `WeightGesture` 中的笔刷计算、`assign_weight` 和现有蒙皮写入 | 共用起笔基线、笔刷覆盖、按骨分配权重以及 `set_mesh_skinning` 提交。工作区只需提供本次操作的 Mesh、可用顶点与呈现帧。[笔刷实现](../../../crates/zipzi-editor-core/src/tools/bone_weights.rs) · [权重计算](../../../crates/zipzi-core/src/skeleton/weights.rs) |

### 重构前的耦合与设计依据

**1. 树行点击、Timeline 选区与 Properties 来源。** 面板目录把三棵树和 Parameters 限在 Modeling；树行点击也检查 Modeling，读取 `Document.context()` 后发出 `SelectObjects`。另一端，动画画布点骨会改写 `timeline.view.keys`，再调用可能展开祖先、切换过滤或清除搜索的 `reveal_channels()`。Properties 目前从 `inspected`、通道和键集合推断显示目标。将面板可见性与编辑权限分开：复用面板，结构编辑命令仍由 Core 校验。用户的显式选择在 Core 更新一次，面板根据以下状态绘制。[面板目录](../../../crates/zipzi-editor-core/src/panels.rs) · [树行选择](../../../crates/zipzi-editor/src/panels/hierarchy_tree/selection.rs) · [Timeline 定位](../../../crates/zipzi-editor-core/src/timeline/mod.rs) · [现有属性目标推断](../../../crates/zipzi-editor/src/properties/timeline.rs)

| 状态归属 | 负责的内容 |
| --- | --- |
| `AnimationContext` | 收拢现有 `pose_selection` 的职责，保存 Tree 与画布共用的动画对象选择。配权工具另记目标 Mesh 和活动骨，点骨时能继续检查 Mesh。 |
| 每个 Motion 的 `TimelineViewState` | 持有字段、键、事件选区和曲线焦点。仅高亮对象行时保留键选区、过滤与折叠状态；显式请求定位时才展开或滚动。 |
| EditorCore 的 `InspectionSource` | 明确记录最后请求检查的是对象、对象字段、资源还是 Timeline 选区。检查字段时引用所属对象和字段，检查键时读取已有键选区。GPUI 继续管理真正的键盘焦点。 |

**2. 控件定义与字段写入。** 增加一个 EditorCore 查询，将对象与 `PropertyKey` 解析为可选的 `TimelineChannelId`，复用已有骨骼和约束通道对应关系。前臂的旋转可解析为骨骼旋转通道，骨长只读。已有 `PropertySpec.keyframed` 也服务于 Modeling 参数关键形，直接据此开放动画编辑会把两类写入混在一起。Properties 沿用表单，只按字段决定取值、可写状态和命令。Parameters 在手势开始时选择目标：Modeling 使用现有参数预览，Animation 捕获 Motion、编辑时间和参数通道。拖动中两套工作流共用同一批控件。暂停时各入口读取同一候选通道，播放时读取实际呈现帧；最终参数值取自 `MotionSnapshot`，需要展示的求解后骨骼值由同一帧提供。[属性定义](../../../crates/zipzi-editor-core/src/property.rs) · [骨骼手柄映射](../../../crates/zipzi-editor-core/src/viewport/bone_handles.rs) · [约束通道映射](../../../crates/zipzi-editor-core/src/property/constraint.rs) · [滑杆入口](../../../crates/zipzi-editor/src/panels/parameters/drag.rs) · [播放快照](../../../crates/zipzi-contract/src/animation.rs)

**3. 可打键通道与可见行。** 保留 `TimelineProjection.channels` 查询全部可寻址通道；按整段 Motion 中实际有键的轨道生成 `rows`，为对象行和 Parameters 根行赋予稳定身份。Properties、滑杆和画布可直接用通道 ID 创建首键，即使对应行尚未出现。首键、末键或轨道归属变化时更新行结构。键身份和时间均相同、只有值变化时，复用行结构及无关轨道。当前 `WriteMeshDeform` 每次更新都会走完整投影，需补上已有变形键的增量更新；当前连续拖骨专用的局部刷新也应供参数和顶点编辑共用，让候选变化只刷新画布及受影响控件。[候选投影更新](../../../crates/zipzi-editor-core/src/timeline/editing.rs) · [现有增量投影](../../../crates/zipzi-editor-core/src/timeline/projection/curves.rs) · [画布输入后的刷新](../../../crates/zipzi-editor/src/viewports/animation.rs)

**4. 工具输入与呈现帧。** Core 当前将动画画布按下直接交给姿势工具，后续常规拾取依赖 Modeling 帧；动画请求也只有在 Vertices 工具下才捕获完整网格几何。改为由当前工具决定所需几何，从已经呈现且通过身份校验的帧取得坐标变换、骨和 Mesh，再交给共用的命中与手势代码。普通选择可拾取骨、Mesh、Deformer，配权以起笔帧顶点命中。持续播放按观察需要请求数据，避免为每一帧构建整套编辑控件。[输入分派](../../../crates/zipzi-editor-core/src/viewport/interaction.rs) · [动画帧请求](../../../crates/zipzi-editor-core/src/animation/playback.rs)

**5. 配权的目标与预览数据源。** 这是两个独立的接入点，分别决定「写对 Mesh」与「松手前看得到修正」。

- `preview_bone_weights(mesh, …)` 已收到 Mesh ID，内部 `begin_gesture()` 却从 `Document.selected` 取原始 Mesh，并检查 Modeling 选区。改为在起笔时显式传入并验证目标 Mesh；随后整笔绑定这个对象。两边调用同一模型草稿入口，各自保有工作区选区。[模型草稿与蒙皮写入](../../../crates/zipzi-editor-core/src/document/edits.rs)
- `Document::animation_source()` 当前只为 Inspector 编辑取未提交模型快照，动画求值器则从 Timeline 候选取出 Motion。配权期间向同一求值器提供**候选模型、原 Motion、起笔时间**。把模型草稿的修订纳入请求和缓存校验，即使播放头停在原处，下一次移动也能按新权重求值。提交或取消时按版本拒绝迟到的旧结果。这样轮廓、权重叠色与呈现帧一致，历史中只有模型配权这一笔。[模型快照来源](../../../crates/zipzi-editor-core/src/document.rs) · [动画求值与缓存](../../../crates/zipzi-editor-core/src/animation/evaluation.rs) · [帧身份校验](../../../crates/zipzi-editor-core/src/animation/provenance.rs)

## 实施阶段

1. 打通一根骨的完整路径。Tree 选骨，Properties 给旋转打首键，Timeline 出现该行并能修改同一个键。撤销改值，再撤销首键，检查行消失而对象仍选中。隐藏 Timeline 再从 Properties 打键，验证写入独立于面板可见性。
2. 尽早验证配权。让 Modeling 和 Animation 分别选中不同 Mesh，在同一动画帧对目标起笔并连续移动两次，逐次核对呈现的轮廓、权重叠色及键数。分别验证 Esc 恢复、松手提交及 Undo；切换 Motion 检查模型改动的影响范围。
3. 将字段映射和同一 Motion 草稿推广到参数滑杆、网格顶点及其余可写字段。完成汇总行、多选、焦点路由和增量刷新，再通过下列真实 UI 场景验证。

三个阶段分别验证了以下代码路径。

- 对象字段可在 Timeline 关闭时创建首键。同帧修改、撤销改值和撤销首键使用同一组对象与通道身份。[字段写入](../../../crates/zipzi-editor-core/src/animation/fields.rs)
- 配权用例让两个工作区选中不同的 Mesh，检查同一笔的连续预览、取消、提交、Undo，以及保存重开后的绑定与两个 Motion 的加权变形键。[配权用例](../../../crates/zipzi-editor/headless_tests/ui_performance/bone_weights.rs)
- 滑杆、骨骼和顶点的连续输入通过真实面板与画布分发。选区用例覆盖字段定位、单键跳帧、汇总菱形成组移时和 Delete 焦点路由。播放用例在换帧前后核对 Parameters、Properties 与画布的读值。[动画交互用例](../../../crates/zipzi-editor/headless_tests/ui_performance/animation_pose.rs)

## 验收场景

| 场景 | 应观察到的结果 |
| --- | --- |
| 从空 Motion 做第一个动作 | 在 Tree 选前臂，Timeline 为空。第 0 帧用菱形保留原姿势，第 12 帧拖骨，再调一个表情滑杆。Timeline 只有实际写过的骨字段和参数项。Undo 最后一次滑杆编辑只撤销参数变化，骨骼姿势仍可检查。 |
| 同一 Mesh 上修形和配权 | 第 24 帧拖袖口顶点，核对 Deform 键及前后帧插值，确认只有当前 Motion 写入了键。再在该姿势刷前臂权重，核对两个 Motion 按新绑定求值，并将各自的键数据与起笔前逐项对照。撤销笔画恢复绑定和两边的呈现结果。 |
| 时间与选区 | 分别点击对象名、字段名、第 12 帧单键和父行汇总菱形，核对手柄、Properties 标题、实际写入时间与播放头。跨对象框选后点 Tree 检查对象，核对 Timeline 的弱高亮、Delete 的焦点路由及返回 Timeline 后的成组移时。 |
| 连续输入、播放与取消 | 通过真实 UI 入口分别覆盖拖骨、拖顶点、拖参数滑杆和刷权重。检查起笔、连续两次移动、松手、Esc 和 Undo。移动时草稿、呈现画面和受影响控件逐次更新，避免重建无关投影或通知整个编辑器。检查播放时的只读值、暂停时可编辑的 Motion 原值，以及快速换帧后的呈现帧。 |
| 导入与边界 | 同目标多轨、锁定字段、仅有事件的 Motion 及未解析轨道均可定位。根据具体轨道决定可用操作。删除最后一键后核对行消失及对象选择；保存重开后核对写入的键和模型权重。 |

连续输入用例放入 `headless_tests::ui_performance`，从实际面板和画布分发输入。已有姿势、配权和关键帧拖动用例可分别作为手势与选区回归的起点。[动画画布与选区测试](../../../crates/zipzi-editor/headless_tests/ui_performance/animation_pose.rs) · [参数滑杆测试](../../../crates/zipzi-editor/headless_tests/ui_performance.rs) · [配权性能测试](../../../crates/zipzi-editor/headless_tests/ui_performance/bone_weights.rs) · [Timeline 关键帧拖动测试](../../../crates/zipzi-editor/headless_tests/timeline/keys_marquee.rs) · [UI 性能验收](../../references/ui-performance.md)

</details>
