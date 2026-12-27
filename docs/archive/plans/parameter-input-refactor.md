# Controller 重构方案 · 参数面板与交互预览

**Slider、XY Pad 和整屏交互预览是三种控制器。** 它们提供通道值，Binding 指定这些值怎样影响参数，Parameter 继续定义作者要控制的变量。参数写入是控制器的下游能力。

**实施状态。** 当前工作树已接入通用 Controller 和 Binding 接口。首轮基于 `49b907588`，通用接口基于 `271e2f7e3` 及本地修改。本文记录这次重构的架构与验收边界。视口控制器已搁置。

**当前实现。** 参数滑块、二维盘和数字拖动共享 [ControllerGesture](../../../crates/zipzi-editor-core/src/parameter_input.rs)。手势开始时固定目标顺序与原始输入。面板保留单轴 Motion 的交互方式，单次批量提交也能一次写入多轴。交互预览继续使用独立时钟，释放事件不进入编辑历史。

## 1. Controller 和 Binding 接口

以转头为例。拖动面板滑块、拖动 XY 盘的横轴、在交互预览里按左键水平移动，都可以控制同一个 AngleX。换一种操纵方式只需提供对应的通道和绑定，角色参数及其下游形变关系保持原样。

| 操纵方式 | Controller 本次输出 | Binding 怎样使用它 |
| --- | --- | --- |
| Slider · 一维 | `fractions([Some(t), None])` | 只绑定通道 0，按参数范围线性映射并量化 |
| XY Pad · 二维 | `fractions([Some(u), Some(v)])` | 通道 0 和 1 分别对应两条参数，边缘精确取上下限，两轴整组编辑 |
| 整屏交互预览 · 左右键各二维 | 左键为 `signed([Some(x), Some(y), None, None])`，右键改用后两路 | 以默认值为中心，按每个目标的方向和强度映射。一个轴可带动头、眼和身体 |

产品上，Controller 指用户操作的控件。代码里的 `ControllerSample<N>` 表示**这个控件在某一刻输出的 N 路信号**。外观、设备、手势捕获和时钟由调用方管理。滑块复用了面板的双通道容器，只启用其中一轴。

```text
面板 Slider / XY Pad → ControllerSample<2> → Bindings<2> → ParameterBatch → ControllerGesture → 建模预览或单目标 Motion
精确键 / 数字 / 文本 → ParameterBatch::exact → 连续手势或一次性提交
整屏鼠标 → CursorPointer 按时钟采样 → ControllerSample<4> → Bindings<4>.live → 物理预览输入历史
```

**统一到通道和绑定这一层。** 编辑要得到完整的一组值，实时预览还需要表达释放。因此 `edit` 和 `live` 共用映射规则，各自保留提交语义。数字和精确键已经带有目标值，直接写入可以保留原精度。

| 对象 | 职责 | 有效期 |
| --- | --- | --- |
| [ControllerSample<N>](../../../crates/zipzi-editor-core/src/controller.rs#L10) | 持有 N 个可释放的通道。用 `fractions` 输入 0 到 1，用 `signed` 输入 −1 到 1。越界时取边界，非有限值拒绝整帧 | 一次采样 |
| [Binding](../../../crates/zipzi-editor-core/src/controller.rs#L60) | 将一个从 0 开始的通道编号绑定到参数 UUID，指定线性映射或按默认值分段的映射 | 参数定义域与绑定有效期间 |
| [Bindings<N>](../../../crates/zipzi-editor-core/src/controller.rs#L136) | 校验通道、定义域和目标唯一性，保留声明顺序。同一通道可影响多个不同参数 | 面板按下时建立，交互预览在启用或文档更新时建立 |
| [ParameterBatch](../../../crates/zipzi-editor-core/src/parameter_input.rs#L10) | 承载一次完整的编辑值，继续使用已有的建模或 Motion 提交规则 | 一次更新 |

### 一个通道同时带动两个参数

下面的例子用已有的头部参数和眼球参数定义域创建两条绑定。头部按滑轨的线性范围移动，眼球向反方向移动一半。调用方可以在整个拖动过程中复用 `bindings`。

```rust
use zipzi_editor_core::controller::{Binding, Bindings, ControllerSample, Endpoints};

let bindings = Bindings::<1>::new(vec![
    Binding::linear(0, &head, Endpoints::Pinned),
    Binding::centered(0, eyes_id, eyes_domain, 50.0, true),
])?;
let frame = ControllerSample::fractions([Some(0.75)]).unwrap();
let batch = bindings.edit(frame).unwrap();
```

设两个参数的范围都是 −10 到 30、默认值为 0，结果依次为 20 和 −2.5。[单元测试](../../../crates/zipzi-editor-core/src/controller.rs#L252)也用有符号输入 0.5 验证了同一结果。建模可整组预览。面板 Motion 拖动保留单目标，一次性批量提交用一条 `WriteSelection` 写入同一份草稿。

### 接入规则

- **连续编辑**使用 `edit`。如果任何已绑定通道处于释放状态，整批不提交。单轴滑块与二维盘共用两个通道，滑块只给第一通道配置绑定。按住手柄时，`edit_preserving` 按目标顺序恢复未移动轴各自的原始精度。同一轴可以同时恢复多个不同的参数值。
- **试演**使用 `live`。它按绑定顺序返回借用的参数 ID 和可选值。对于有符号通道，`Some(0.0)` 主动驱动到中心，`None` 释放覆盖。左右键与四条通道的对应关系只存在于[鼠标适配代码](../../../crates/zipzi-editor-core/src/physics/cursor.rs#L18)。
- **精确值**包括已有键、数字拖动和文本输入，直接进入 `ParameterBatch::exact`，以免归一化和再次量化丢失精度。

## 2. 哪些概念发生变化

| 概念 | 决定 |
| --- | --- |
| Parameter | 保留身份、定义域、默认值与现有引用。手柄位置从编辑输入读回，最终生效值可单独显示 |
| Controller | 统一滑块、二维盘与整屏鼠标的通道表示。保留每个入口的坐标换算、精度和取消行为 |
| Controller Binding | 统一「通道 → 参数」的映射。保留工程中的 `CursorPreviewBinding`，由 [cursor_targets](../../../crates/zipzi-editor-core/src/physics/cursor.rs#L18) 转换成运行时绑定。面板在[按下时建立绑定](../../../crates/zipzi-editor/src/panels/parameters/drag.rs#L307) |
| CursorPhysicsPreview | [CursorPointer](../../../crates/zipzi-editor-core/src/physics/cursor.rs#L61) 管理鼠标状态和回正。预览会话持有鼠标状态、绑定、表情和眨眼种子，物理历史继续由原模块管理 |
| Parameter Input | [parameter_input.rs](../../../crates/zipzi-editor-core/src/parameter_input.rs) 承担参数批量编辑和 Motion 手势提交。控制器的通道映射放在 [controller.rs](../../../crates/zipzi-editor-core/src/controller.rs) |
| Driver、Function、Instance、Application | 维持已有含义。Controller Binding 把操纵信号映射到参数，Function Driver 描述实例输入来源，Application 指定计算结果作用到哪里 |

工程继续区分未配置时按标准 ID 推断、显式空表、单条 Disabled。保留 [原有鼠标配置与 Function 投影](../../../crates/zipzi-core/src/state/interactive_source.rs#L90)，不重复保存运行时绑定。Parameter 管理、SDK 协议、文件格式和动画求值顺序均不变。

### 入口迁移对照

| 入口 | 重构前 | 本轮处理 |
| --- | --- | --- |
| [Track / Pad](../../../crates/zipzi-editor/src/panels/parameters/drag.rs#L55) · [步长](../../../crates/zipzi-editor-core/src/document.rs#L75)与[端点](../../../crates/zipzi-editor-core/src/controller.rs#L99) | UI 负责坐标、量化、目标组装和写入。一维轨道有精确键点击，二维盘在端点显式返回上下限 | 保留 UI 命中、边界和缩放，将参数域计算与目标绑定移到 Core |
| [数字控件](../../../crates/zipzi-editor/src/ui/slide_number_input.rs#L524) · [数字订阅](../../../crates/zipzi-editor/src/panels/parameters/sync.rs#L345) | 相对拖动在控件中用 f64 累积，Shift 改精度。面板另持有 `number_edit` | 复用控件输出，不重复量化。Motion 的开始、更新、结束和取消与滑块共用 |
| [文本提交](../../../crates/zipzi-editor/src/panels/parameters/interactions.rs#L153) · [单次写入](../../../crates/zipzi-editor/src/panels/parameters/interactions.rs#L212) | 未编辑文本失焦不写入。建模检查参数范围，Motion 交给通道校验。单次提交与长拖动有不同入口 | 保留一次性提交。非法输入还原显示，不为一次 Enter 重开连续手势 |
| [建模捕获](../../../crates/zipzi-editor-core/src/workspace/lifecycle.rs#L21) · [批量设置](../../../crates/zipzi-editor-core/src/document.rs#L851) | 已有版本、工具和选区保护，批量校验后统一更新。隔离轴有专用 [apply_axis_input](../../../crates/zipzi-editor-core/src/workspace/lifecycle.rs#L86) | 继续复用。面板不得绕过隔离检查，不改变其他命令调用者 |
| [动画滑块](../../../crates/zipzi-editor/src/panels/parameters/drag.rs#L536) · [面板同步](../../../crates/zipzi-editor/src/panels/parameters/sync.rs#L31) | 动画不加载 XY 配对。滑块取 `values[0]`，数字路径单独要求长度为 1 | 用经过检查的单目标表示动画输入，错误数量整组拒绝。保留现有动画 UI |
| [整屏鼠标](../../../crates/zipzi-editor-core/src/physics/cursor.rs#L231) · [采样](../../../crates/zipzi-editor-core/src/physics/cursor.rs#L295) | 捕获、归一化、按键切换、回正、映射及历史写入耦合。表情和眨眼也依附预览会话 | 拆出鼠标采样状态与映射，保留预览会话和历史所有权 |

## 3. 写入与手势生命周期

### 三种写入方式

- **建模。** 连续轨道拖动继续使用 `ParameterPreviewInput` 和 [apply_parameter_preview_input](../../../crates/zipzi-editor-core/src/workspace/lifecycle.rs#L113)。数字拖动同样使用预览手势。文本输入和重置保留原命令入口及焦点行为。重置范围仍是[整个文档](../../../crates/zipzi-editor/src/panels/parameters/interactions.rs#L5)。同一批先全量校验再发布，任何一轴错误都不改另一轴。成功只推进预览版本，不增加 Undo。
- **Motion。** [滑块拖动](../../../crates/zipzi-editor/src/panels/parameters/drag.rs#L325) 和 [数字手势](../../../crates/zipzi-editor/src/panels/parameters/sync.rs#L363) 共用同一套 Core 方法。先检查可写状态、调用来源、锁和键歧义，再开始一个候选。开始时按 [motion_field_command](../../../crates/zipzi-editor-core/src/animation/fields.rs#L458) 生成命令。结束时只提交或取消本手势持有的候选。拖回起点时，[恢复草稿基线](../../../crates/zipzi-editor-core/src/timeline/editing.rs#L1935) 会移除临时轨道和键，保留手势身份并推进候选版本。此时松手或保存都不会产生历史记录。动画面板的有限显示窗口不应截断原本允许的输入值。
- **一次性 Motion 写入。** 文本与步进走 [commit_motion](../../../crates/zipzi-editor-core/src/parameter_input.rs#L48)。先校验所有目标。多个轨道引用同一个曲线函数时，相同值只写一次，冲突值整批拒绝。整批没有变化时跳过写入。
- **实时预览。** 指针移动只记录最新位置和按键。由[播放时钟](../../../crates/zipzi-editor-core/src/animation/playback.rs#L726)在同一时刻取一份完整采样，再按现有绑定顺序写入 [push_cursor_input](../../../crates/zipzi-editor-core/src/physics.rs#L238)。只在批内有变化时通知一次。继续以已映射的值和释放事件[回放](../../../crates/zipzi-animation/src/motion_preview.rs#L616)。普通手动物理 `push_input` 的默认值和基线去重规则保持独立。[历史快照](../../../crates/zipzi-editor-core/src/physics/history.rs) 共享记录块，按参数查询最新输入时才建立各自的索引。帧请求只读取记录，后续追加不会复制整张索引。

### 两条生命周期

面板使用 [FrameInput](../../../crates/zipzi-editor/src/frame_input.rs#L1) 保留首个变化和同帧最后一组值。[松手](../../../crates/zipzi-editor/src/panels/parameters/drag.rs#L437)优先取最终位置，必要时用排队样本。取消、隐藏、切换文档后迟到的回调不能落到新手势。UI 继续负责控件身份、焦点、尺寸、缩放、`desired` 显示以及局部刷新。

鼠标使用预览时钟。保留按下、拖动、松手回正、空闲四个阶段以及重新按下中断回正的行为。左右键变化和重新绑定必须使旧采样失效。松开后按 `max(0, 1 − Δt / 0.18)²` 衰减，到期释放。保持 [reset、稳定化与时钟归零](../../../crates/zipzi-editor-core/src/physics.rs#L139) 和[表情、眨眼及播放状态](../../../crates/zipzi-editor-core/src/animation/session.rs#L13) 的现有归属。

**取消语义要逐项保留。** 建模滑块取消会丢弃待处理样本，已应用的预览保留。数字拖动的 [Esc 路径](../../../crates/zipzi-editor/src/ui/slide_number_input.rs#L626) 可能先发原值再发 Cancel。Motion 取消丢弃候选。整屏鼠标松手目前经 [cancel_viewport_interaction](../../../crates/zipzi-editor-core/src/viewport/interaction.rs#L140) 进入回正。统一入口时按来源处理这些事件，避免通用 Cancel 一律清零或回滚。

## 4. 重构顺序与验收

| 步骤 | 实施边界 | 验收重点 |
| --- | --- | --- |
| 1 · 固定操作行为 | 对照 [参数面板](../../../crates/zipzi-editor/headless_tests/parameters.rs#L666)、[整屏预览](../../../crates/zipzi-editor/headless_tests/physics.rs#L6) 和 [Core 测试](../../../crates/zipzi-editor-core/tests/cases/animation/physics_editing.rs#L211) | 记录每步值、候选身份和历史变化 |
| 2 · 接入面板 Controller | Slider 与 Pad 复用线性 Binding。精确值直接构造 ParameterBatch | 保留端点差别、精确键、同帧最终值和双轴原子性 |
| 3 · 收拢编辑写入 | 滑块和数字拖动共用 [ControllerGesture](../../../crates/zipzi-editor-core/src/parameter_input.rs#L116)，保留 [Dock 隐藏处理](../../../crates/zipzi-editor/src/docking/workspace.rs#L124) | 一次拖动一次提交。过期回调、错误目标与取消均不能误写新手势 |
| 4 · 接入整屏 Controller | 预览会话用四路信号和居中 Binding，按原时钟进入 live 路径 | 对照每条事件的时间、目标、值或释放及顺序。换绑不重算历史，退出恢复时间线 |

**以后接入新控制器时**，先确定通道数量、取值范围和释放条件，再选择目标绑定及 edit 或 live 路径。例如圆形摇杆可先将指针约束到单位圆，再输出两路有符号值。圆形命中和回正留在控件侧，已有参数写入和角色求值可直接复用。若两个控件同时影响同一参数，仍需另行设计接管规则。

**持续回归的四组样例**

1. 对同一非对称参数，分别拖 Track、Pad、数字框和 Cursor。核对两端、默认点、75% 位置、反向和 Shift。额外用一个上限不在量化网格上的参数，锁定轨道与盘面已有的不同处理。
2. 一帧内按下、连续移动、松开，紧接着开启新手势。在旧帧回调执行后检查两轴、面板读数、候选身份和历史长度。另测数值被拒后恢复有效输入。
3. Cursor 从满偏移松手，90 ms 时剩余偏移为 25%，到期产生一次释放。输入正好位于默认值时仍区分 `Set(default)` 和 `Release`，验证自动眨眼是否恢复。
4. 回正期间重新按下、左右键切换、禁用某一绑定、稳定化、退出再进入。对照每个阶段的输入历史、表情、时钟及恢复的原时间线位置。

在 [ui_performance](../../../crates/zipzi-editor/headless_tests/ui_performance.rs#L2572) 走实际入口检查连续更新、最终结算与取消。数字拖动逐帧核对候选版本、画面、滑块和数字读数，检查时间线行复用、属性投影构建次数与编辑器通知次数。每次合入都运行下面的基线和新用例，旧实现与调用点同步删除，不长期保留双路径。

## 5. 已运行的基线

重构前 Editor Core 集成测试 16 项、Editor 无窗口 UI 测试 41 项，共 **57 项通过，0 项失败**。以下命令只复现现有基线。重构后的验证结果见下一节。

```sh
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration -- \
  cursor_preview_ parameter_preview_ manual_physics_and_bypass_replay \
  late_gesture_callbacks_cannot_update_or_commit_a_new_gesture_on_the_same_track

env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor --lib -- \
  headless_tests::parameters:: interactive_preview_routes_left_drag_to_standard_parameters \
  manual_input_drag_updates_before_release_and_uses_one_decimal_display \
  animation_parameter_slider_presents_each_candidate_and_commits_one_edit \
  parameter_previews_refresh_the_canvas_only_when_the_new_frame_arrives \
  parameter_number_changes_request_distinct_poses_without_editor_notifications
```

## 6. 重构后验证

本轮共 **1,172 项通过，0 项失败**。Editor Core 单元测试 123 项、集成测试 951 项，相关无窗口 UI 测试 98 项。集成测试包含单独执行的两项本地 char000202 样例。未运行原生窗口与 GPU 性能测试。

- [控制器](../../../crates/zipzi-editor-core/src/controller.rs#L252) 覆盖单通道映射多个目标、按目标恢复精度、端点量化和释放。
- [参数手势与批量写入](../../../crates/zipzi-editor-core/tests/cases/timeline/parameter_input.rs) 覆盖拖回起点、继续拖动、取消、保存、外部发布、共享曲线冲突与单次撤销。
- [历史快照](../../../crates/zipzi-editor-core/src/physics/history.rs#L191) 检查保留旧帧时写入端复用索引，冻结帧仍能读到冻结时的值。[回正测试](../../../crates/zipzi-editor-core/src/physics/cursor.rs#L344) 检查重新按下可以打断回正。
- [数字拖动](../../../crates/zipzi-editor/headless_tests/ui_performance.rs#L2696) 经过实际控件入口，检查连续帧、显示、通知、取消和撤销。

```sh
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --lib --test integration
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration -- --ignored local_char000202
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor --lib -- --test-threads=4 \
  headless_tests::parameters:: headless_tests::physics:: animation_parameter_ parameter_number_changes \
  headless_tests::slide_number_input:: headless_tests::parameter_navigation:: \
  headless_tests::animation:: headless_tests::timeline_regressions:: \
  headless_tests::ui_performance::parameter_previews_refresh_the_canvas_only_when_the_new_frame_arrives
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor --lib -- --test-threads=4 \
  headless_tests::ui_performance::physics_resource_ headless_tests::ui_performance::timeline_channel_scrubs_ \
  headless_tests::ui_performance::parameter_group_display_ headless_tests::ui_performance::motion_select_keeps_
```

首轮重构时通过 1,129 项，第二轮通过 1,131 项。各轮结果分别记录，不累计。
