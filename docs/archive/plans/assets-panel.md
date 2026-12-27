# Assets Panel 管理工程资产与引用

首版已合入 `codex/function`。资产与普通对象共用双向引用查询。见[操作说明](../../../crates/zipzi-editor/WORKFLOWS.md#function-editor)、[目录与引用索引](../../../crates/zipzi-editor-core/src/function_assets.rs)和[面板实现](../../../crates/zipzi-editor/src/panels/animation_panel/browser.rs)。

Assets 采用层级树的多选类型过滤器。动画和建模布局默认全选。两种布局共用一棵资产树，标题栏固定显示新建按钮，旁边的工具栏提供类型过滤、搜索和定位当前资产。选中标记和焦点框叠加绘制，保持行内图标、文字和列表高度不变。筛选只改变可见行，单一类型也沿用相同的选区、拖放、右键菜单和快捷键。右键命名函数可重命名、复制或删除。旧版停靠布局会回到各自的默认布局，工程文件格式保持不变。

直接调用数为零的动作作为入口排在前面。分组内和未分组动作分别排序，保留同类登记的原有顺序。查询失败的动作不视为入口。选择资产后，在 [Relations](../../../crates/zipzi-editor/src/panels/document_panel/relations/tree.rs) 逐层查看调用、重复登记、读写对象与共享 Rig，可搜索或固定当前对象。

**Assets 管理用户能独立命名、保存、选择和使用的工程内容。** 首批收录动作、表情、可复用函数、参数物理和姿势。用户在这里组织资产、预览效果，在 Relations 查找使用位置，再到 Function Editor 或 Properties 修改内容。

判断一个新类型是否该进入 Assets，先看它离开某一次调用、某一行轨道或某个编辑标签后，是否仍有独立的用途。例如，删除 Happy 里的眨眼调用后，Blink 仍可播放和复用。打开 AngleX 虽然也会产生标签，它的身份始终是角色输入。

## 五类资产与各自的编辑入口

| 分类 | 资产与列表行 | 单击名称 | 行内或分组操作 |
| --- | --- | --- | --- |
| 动作 Motion | 动作源按用户分组显示，每条登记保留自己的位置 | 在 Function Editor 打开该登记对应的动作 | 双击从头播放。新建分组、添加已有动作的登记、复制内容 |
| 表情 Expression | 按工程顺序列出表情 | 打开表情条目与激活时间曲线 | 行尾眼睛控制预览，组标题提供「清除全部预览」 |
| 函数 Function | 列出 `function_catalog()` 中的命名定义，含尚未调用的定义 | 独立打开定义，可编辑无横轴的数值函数 | 右键管理定义，Relations 展示上下游对象 |
| 参数物理 Physics | 按执行顺序列物理组，共享 Rig 在 Relations 中查看 | 在 Properties 检查该组，保留当前动作和播放位置 | 新建组、启停、调整执行顺序、查看输入输出数量、打开全局设置 |
| 姿势 Pose | 列出当前工程的姿势配置及其组 | 定位到对应组的成员和链接 | 管理组，进入[姿势明细](../../../crates/zipzi-editor/src/panels/animation_panel/pose.rs)编辑成员、链接和淡入设置 |

这里的分类沿用现有工程结构。一个动作可以有多条登记，两个物理组可以共享一份配置，姿势组仍归工程中的 Pose 所有。列表行数不代表独立源的数量。首版不新增文件格式或独立的 Rig、Pose 文件。

### 哪些内容留在原处

| 内容 | 管理入口 | Assets 如何关联 |
| --- | --- | --- |
| 参数、参数组 | Parameters | 参数名双击仍可打开参数轴。Relations 显示读取和写入的参数，点击可定位。参数轴不占资产行 |
| IK、变换、路径、骨骼物理、Slider、Function 约束 | Constraints | 保留[按求解顺序排列的列表](../../../crates/zipzi-editor/src/panels/document_panel/skeletal.rs)和[拖动预览、删除审核](../../../crates/zipzi-editor/src/authoring/constraints/management.rs)。Slider 关联动作，Function 约束关联函数，可双向定位 |
| Bone、Mesh、Deformer 等场景对象 | 层级树、画布和 Properties | 从写入目标定位对象。骨骼物理跟随约束，参数物理组归 Assets |
| 图片、外部附件 | Resources | 从资产的声音、图片等引用跳到资源详情 |
| Track、Key、Call、Application、内部曲线和表 | 所属资产或角色的编辑行 | 能定位来源和写入位置。多个调用共用一条曲线也不会自动入库。显式提取成命名定义后列入「函数」 |

**Function Editor 的标签范围与资产目录不同。** [标签](../../../crates/zipzi-editor-core/src/timeline/tabs.rs)包含动作、表情、函数和参数轴。物理、姿势从 Assets 进入各自的属性或明细。进入参数轴时 Parameters 标记当前轴，Assets 不强选相关函数。Setup、结果预览和调用路径也不产生资产。

## 从找资产到使用资产

```text
资产    ＋    类型筛选 ▾    搜索名称、组、类型或 ID

▾ 动作                           添加引用
  ▾ 日常
      Idle
      Happy
  ▾ 公共动作
      Blink
▾ 表情                           清除预览
    Happy smile                    预览中
    Happy reprise                  预览
▾ 函数
    笑容
    NarrowEyes
▸ 物理
▸ 姿势
```

分类标题可以折叠。Assets 按名称、类型、组和 ID 过滤。引用查找统一在 Relations 中完成。按住 Shift 在可见的同类对象间连续选择。

- **管理。** 「＋」提供当前上下文能创建的类型。右键菜单按类型提供重命名、复制、添加引用、移动和删除等操作。多选、右键、折叠和查看引用不触发打开或预览。混合选择只提供共同适用的动作，快捷键只作用于当前有焦点的可见选区。
- **打开。** 单击名称或在焦点行按 Enter 打开。已在独立编辑同一动作登记时，再次单击只查看属性，保留播放头。双击可播放动作才从头重播。切换标签时同步标记对应资产，不覆盖搜索词。被筛选隐藏时提供「显示当前资产」。
- **预览。** 表情编辑和预览分开，物理组的启停与临时试摆分开。按钮本身拦截点击，不能顺带打开资产。预览、定位、切换标签不增加历史。编辑工程内容时，复用[动画库编辑](../../../crates/zipzi-editor-core/src/authoring/animation_library.rs)和[复制、删除审核](../../../crates/zipzi-editor-core/src/authoring/animation_management.rs)等现有命令，保持原有的预览、提交、取消与撤销规则。
- **使用。** Function Editor 的[添加](../../../crates/zipzi-editor/src/panels/timeline/add.rs)负责在当前上下文写入调用。按动作源去重，保留映射、仅取值和[应用预设](../../../crates/zipzi-editor/src/panels/timeline/ports.rs)的区别。表情映射、求解器、端口单位、循环和只读校验仍由各自命令处理。仅打开资产不会创建调用。

### 精简 Function Editor

资产入口和参数入口均就绪后，移除[标签栏常驻「打开」及起始页四个分类菜单](../../../crates/zipzi-editor/src/panels/timeline/tabs.rs)。标签栏负责切换、关闭和返回。空白页保留「新建动作」，并提供「浏览资产」「打开参数面板」。新增可绑定快捷键的「搜索资产」命令，面板隐藏时可直接检索同一目录。取消后恢复焦点，保留原标签和播放位置。

[Face](../../../fixtures/function/calls/face-v53.zipzi) 只有 AngleX 和 AngleY 两个输入轴。此时 Assets 可以为空，空态给出「去参数面板」。双击 AngleX 两次只打开一个标签。这是目录边界的验收用例。

## 使用位置与影响范围

打开 [Happy](../../../fixtures/function/properties/happy-v53.zipzi)，在 Relations 查看 NarrowEyes 的使用位置。两个表情各自调用一次「笑容」，「笑容」内部只有一处 `narrow` 调用。

```text
函数   NarrowEyes
▾ 使用了什么
▾ 被谁使用   1
    ▾ 笑容                  函数
        Happy smile         表情
        Happy reprise       表情
```

[统一引用查询](../../../crates/zipzi-editor-core/src/function_assets/references.rs) 通过 `Document::references()` 提供 `outgoing` 和 `incoming`。按目标对象合并行，悬停可查看具体关系及调用 ID。展开箭头继续查同一方向，点击名称定位，固定后可以边查边跳转。点击 Happy reprise 会定位到 `face` 映射，不触发表情预览。

- **计数。** Relations 标题统计本层不同对象数。Assets 的数字统计直接调用点。同一父函数调用两次时，父函数在树里只有一行，资产数字为 2。多次采样或重复登记不增加调用数。
- **定位到具体对象。** 入口动作有多条登记时按组和登记选择。直接打开 Blink 不构造父级，沿调用进入才求本地采样值。复用 [follow_source 与返回记录](../../../crates/zipzi-editor-core/src/timeline/tabs/sources.rs)，一次跳转只加一个返回点。返回恢复标签、选行、游标和预览上下文。
- **定位到参数或约束。** 沿实际输入、实参和权重查[关联参数](parameter-key-markers.md)。多根轴共用 Character 时只列相关轴。约束行可打开它使用的 Motion 或 Function，Relations 可反向定位约束并保留求解顺序。找不到唯一行时展示可选目标或原始 ID。
- **维护。** 明确区分「无直接调用」「有调用但无实例路径」「引用失效」「查询失败」。入口动作本身就能独立播放，不能因零调用标成废弃。只在核实全部适用关系后提示可能未使用，不自动清理。删除前列出被删除、保留、迁移和阻塞的对象，确认时按最新版本重新校验。

## 代码和样例核对

以下记录来自 2026-12-19 的实施前调查，基于 `f8341eba4` 及当时的本地改动。用 `ProjectIo::load` 只读加载九份样例，按旧 `Asset::list` 的算法从 `function_program()` 缓存图取非空路径，再对照同一文档 `function_snapshot()` 完整图中的 `call_sites()`、`caller_count()` 和 `locations()`。实施后的回归用例见[核心测试](../../../crates/zipzi-editor-core/tests/cases/function_timeline.rs)与[界面测试](../../../crates/zipzi-editor/headless_tests/ui_performance/function.rs)。

| 样例 | 改动前的数据和行为 | 验收目标 |
| --- | --- | --- |
| [Face](../../../fixtures/function/calls/face-v53.zipzi) | AngleX、AngleY 是输入轴，五类资产均为空。旧「打开」菜单可打开参数轴 | Assets 不列出参数。移除「打开」后仍能从空态进入 Parameters，两轴各自复用标签 |
| [Happy](../../../fixtures/function/properties/happy-v53.zipzi) | 「笑容」即 `SmileResponse`，缓存图有 0 处直接调用，完整图有 2 处。NarrowEyes 在缓存图中有 1 处直接调用，却没有实例路径 | 「笑容」列出两个表情。NarrowEyes 显示 1 处直接调用、2 条路径 |
| [LookAt](../../../fixtures/function/properties/look-at-v53.zipzi) | 缓存图查不到 LookAt 的使用位置，完整图含约束实例的 `apply` 调用 | 区分同名的函数和约束，从函数定位约束 LookAt |
| [骨架 Slider](../../../fixtures/function/playback/slider-v53.zipzi) | `function_program()` 为空。完整图中 face 和 pose 分别通过 `sample` 调用 drive、target | 两个动作都显示为被引用，仍可直接打开。没有动作入口时直接列出约束来源 |
| [嵌套 Slider](../../../fixtures/function/scalar/slider-v53.zipzi) | dst 的来源被写成「角色 › sample」。src 同时有 dst 直达路径和被误标的嵌套路径 | 标出 Slider 约束 pose。src 保留 dst › nested 和 pose › sample › nested 两条路径，直接调用只计 1 次 |
| [Blink](../../../fixtures/function/calls/blink-v53.zipzi) | Happy、Idle 各调用 Blink 一次，Happy 有两次眨眼 | 仍为 2 处调用。两次采样不增加调用数，两个入口都能跳转 |
| [Soften](../../../fixtures/function/properties/soften-v53.zipzi) | 当前能读到 `character › use-SmileResponse › soft`，面板只拼成文本 | 展示「角色 › 笑容 › Soften」，保留原调用 ID 供搜索和定位 |
| [Strands](../../../fixtures/function/playback/strands-v53.zipzi) | 有物理、姿势和一对共享 Rig 的物理组，Assets 只列组名 | 选择物理组不强制切到 Setup。共享关系在分离和撤销后同步更新，姿势组仍能定位到成员 |
| [Shared](../../../fixtures/function/calls/shared-v53.zipzi) | New Motion 和 Happy 共用的轨道曲线有 2 处调用，另一条旧曲线仍存在，调用数为 0 | 保留两个动作。共享曲线可从所属轨道检查，内部曲线不占顶层资产行，也不自动清理 |

**缺口在查询和展示两层。** [缓存图与完整快照](../../../crates/zipzi-core/src/state/function_data/wiring.rs) 的覆盖范围不同。前者可以不存在，后者按需加入表情、物理、姿势、交互、效果和求解阶段，并在编译时绑定 Slider。Assets 和「共享源」各自把找不到动作的实例标成「角色」。只切换到完整快照还会把新查到的表情和约束都标错。

**同一个动作的登记也容易混淆。** [motion_resources](../../../crates/zipzi-editor-core/src/animation/resources.rs) 按组和根目录逐条返回登记，保留 `clip_id + entry`、组、淡入淡出和声音。Assets 只展示动作名，「打开」的行 ID 只含 clip，「共享源」按 clip 取第一条登记。重复登记时用户看不出选的是哪一条。不可播放的动作还会被 `motion_sections` 直接滤掉。

**焦点和当前标签脱节。** Assets 只记录自己点击过的行号。内容版本改变就清空，其他入口切换标签时没有跟随。过滤只改变绘制列表，底部详情和 Enter 仍读取原索引，存在打开隐藏项的风险。

## 替换旧面板前要补齐的能力

[当前 Assets](../../../crates/zipzi-editor/src/panels/animation_panel/browser.rs) 统一处理下表的列表操作。已有的候选校验、属性编辑和撤销机制继续复用。

| 来源 | 迁入 Assets 的行为 | 容易丢失的区别 |
| --- | --- | --- |
| [Motions](../../../crates/zipzi-editor/src/panels/animation_panel/browser/tree.rs) | 组与登记的创建、折叠、多选、拖动、复制粘贴、移入移出、解散和删除审核。保留时长、帧率、循环、淡入淡出、轨道和事件数量及异常提示 | 复制登记仍指向同一动作，复制内容生成新源。「移除登记」与「删除动作」分别审核。不可播放项保留修复入口 |
| [Expressions](../../../crates/zipzi-editor/src/panels/animation_panel/browser/tree.rs) | 新建、重命名、排序、批量复制删除、失效目标、激活状态与清空预览 | 点击名称走 `open_expression`，点击预览走 `select_expression`。播放中淡入，暂停时立即切换。激活图标读取已呈现帧，不能从选中行推断 |
| [Physics](../../../crates/zipzi-editor/src/panels/animation_panel/browser/tree.rs) | 组管理、多选、排序、开关、全局设置、子项反向定位。输入、输出、粒子、试摆和共享分离保留在 [Properties](../../../crates/zipzi-editor/src/panels/properties/physics.rs) | 拖动会改变组执行顺序。开关可撤销且不改变选区。查看属性不离开当前动作。必须在 Setup 执行的编辑明确给出切换入口 |

**两处需要补命令。**

- [表情播放逻辑](../../../crates/zipzi-editor-core/src/animation/playback.rs) 当前支持激活和清空整个预览队列。行尾关闭某个表情需要独立的预览操作，不能调用 `clear_expression()` 误清其他表情。测试两个表情交叠时只关一个、回拖、重复激活、光标模式和全部清空，均不写入工程历史。
- [函数编辑命令](../../../crates/zipzi-contract/src/function/edit.rs) 已有创建、提取和移除调用。为独立定义补齐重命名、复制与删除审核。重命名保持 ID，复制产生新定义并保留显式共享的外部依赖。删除被引用定义时列出调用者和定位入口，先解除引用再允许删除。删除某次调用不删除源。没有可靠操作时显示不可用原因。

### 接入现有编辑器

1. **目录与焦点。** Editor Core 从已提交文档读取五类资产，复用 [AnimationCatalog](../../../crates/zipzi-editor-core/src/animation_resources.rs) 和诊断。按文档、类型、稳定 ID 保存焦点和选区。动作行用完整 `MotionSelection`，标签复用和查引用用源定义 ID。区分列表焦点、批量选区、编辑标签和预览状态。版本变化后按键恢复，过滤后 Enter 只处理可见焦点行。提交属性输入后再次校验文档、编辑上下文、版本和目标。
2. **关系与性能。** 对同一已提交版本按需读取完整快照，一次遍历组合函数建立正反向调用索引。用 [call_sites、caller_count、locations](../../../crates/zipzi-core/src/function/program.rs) 对照。只把 `CHARACTER_INSTANCE` 标成角色，其余按动作源或 [StageBinding](../../../crates/zipzi-contract/src/function.rs) 的实例、阶段和所有者定位。登记与 [Rig 共享](../../../crates/zipzi-core/src/state/physics_source/sharing.rs)单独记录。只展开用户选中的分支，同一路径遇到环时停止。查询失败保留基础行并提示「使用位置暂不可用」，未知宿主保留原 ID。Relations 搜索只过滤已展开分支，保留命中行的祖先。
3. **共享查询。** 没有直接调用者的动作是入口动作。目录筛选、[共享源徽标](../../../crates/zipzi-editor/src/panels/timeline/calls.rs)、[函数调用数](../../../crates/zipzi-editor/src/panels/timeline/flow_edit.rs)使用同一判断，替换仅查缓存图的 `MotionResource.referenced`。[定义键的影响提示](../../../crates/zipzi-editor/src/panels/timeline/definition.rs)也要区分调用数和路径，避免逐行执行 `locations().count()`。按文档和已提交版本缓存，区分名称、调用结构与活动状态变化。普通播放只需基本元数据。搜索、切标签、连续预览和播放均不重建全图。
4. **命令与刷新。** [剪贴板](../../../crates/zipzi-editor-core/src/authoring/object_clipboard.rs)目前依赖 `PanelKind`。改由资产类型、焦点对象和编辑上下文决定可用命令，保留当前模式限制。同步调整[排序](../../../crates/zipzi-editor/src/panels/sorting/commands.rs)、[对象定位](../../../crates/zipzi-editor/src/authoring/presentation.rs)、属性预览通知和[面板刷新](../../../crates/zipzi-editor/src/invalidation.rs)。创建、移动、删除、撤销和重做后定位正确的行。过期菜单和跨文档回调不得触发编辑。
5. **布局与退出条件。** 上述能力在 Assets 验收通过后，移除 Motions、Expressions、Physics 三个独立面板及其专用窗口命令、注册和刷新分支。保留 Parameters、Constraints 和姿势明细。更新 [Dock 预设与版本校验](../../../crates/zipzi-editor/src/docking/layout.rs)。建议动画布局将 Assets 放在 Function Editor 左侧，建模布局沿用层级区标签。每套布局只放一个 Assets，能与 Properties 同时查看。检查 Live2D、Spine、已保存布局和恢复默认布局。旧布局失效时应能恢复默认布局，避免重复面板或空白区域。

## 交付顺序与验收

| 阶段 | 交付 | 通过条件 |
| --- | --- | --- |
| 1　资产边界 | 五类目录、分组、搜索、稳定键、状态分离 | Face 空态能转到参数面板，约束和内部曲线不占资产行。[同一动作两条登记](../../../crates/zipzi-editor-core/tests/cases/animation_library.rs)分别保留 0.25 秒和 0 秒淡入，只复用一个源标签 |
| 2　引用与定位 | 逐层展开、双向跳转、返回和失效诊断 | 九份样例符合上表。无实例的库函数调用同一子函数两次时显示 2 处直接调用、0 条实例路径。从 Happy 第 48 帧沿调用进入 Blink 再返回，仍在第 48 帧。查找 LookAt 不移动约束 |
| 3　管理与预览 | 迁入三套列表操作，补齐定义管理、单项表情预览和姿势定位 | 不打开旧面板即可完成上表操作。撤销一次恢复一次排序或启停。取消删除、仅查看引用或预览不改历史。保存重开保留组序、登记、调用和共享关系 |
| 4　精简界面 | 移除三个旧面板、常驻「打开」和重复分类菜单，接入快速搜索和空态 | 在两种布局、两套预设中可找回五类内容和参数轴。搜索隐藏焦点行后 Enter 不误开，换文档后旧操作失效。补齐中英日文案、读屏名称、键盘操作及[工作流说明](../../../crates/zipzi-editor/WORKFLOWS.md#function-editor) |

**性能验收。** 增加嵌套共享用例，首屏不枚举全部路径，关闭关系视图后普通播放不因读取元数据编译完整图。通过实际控件检查按下、两次连续移动、释放和取消。验证候选、画布及关联控件同步，检查目录构建次数与无关通知。参见 [UI 性能参考](../../references/ui-performance.md)。

**实施时的回归检查。** 扩展[资产导航](../../../crates/zipzi-editor/headless_tests/ui_performance/function.rs)、[动画库管理](../../../crates/zipzi-editor/headless_tests/animation_management.rs)、[剪贴板](../../../crates/zipzi-editor/headless_tests/animation_clipboard.rs)、[物理](../../../crates/zipzi-editor/headless_tests/physics.rs)与[约束](../../../crates/zipzi-editor/headless_tests/ui_performance/constraint_workflow.rs)用例。将旧面板操作迁到真实 Assets 行和按钮，保留原行为断言。新增目录测试使用 `function_assets` 过滤名。

```sh
./tools/test-editor.sh fast function_assets
./tools/test-editor.sh fast animation_library
./tools/test-editor.sh ui function_assets
./tools/test-editor.sh ui function_editor_asset_search_and_shared_source_open_the_entry_motion
./tools/test-editor.sh ui animation_management
./tools/test-editor.sh ui animation_clipboard
./tools/test-editor.sh ui animation_panels
./tools/test-editor.sh ui physics_list
./tools/test-editor.sh ui constraint_workflow
./tools/test-editor.sh ui workspaces
```
