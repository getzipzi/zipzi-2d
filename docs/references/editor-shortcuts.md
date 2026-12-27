# Zipzi 编辑器快捷键清单

**Zipzi 预设有 142 条可配置命令，其中 71 条有默认键，71 条默认留空**。默认共有 74 个「命令 × 按键」组合，Windows 另加一个重做键。清单还显示固定的局部操作和跟随工具改键的长按操作。

[默认键](#默认键) · [骨骼和变形器](#骨骼和变形器) · [局部按键和手势](#局部按键和手势) · [可配置但未绑定](#可配置但未绑定) · [改键和排查](#改键和排查) · [设计与试用配置](../plans/editor-shortcuts.md)

- **主键** 在 macOS 为 ⌘，Windows 为 Ctrl。Alt 在 macOS 为 ⌥。表中单写 Ctrl 的地方，macOS 也用 Control。`Shift` 必须明确按下。
- **连发** 表示命令允许系统按住重复。按住笔刷键调大小、按住绘制顺序键做预览另有松键行为。
- 范围为桌面编辑器自己的键盘命令、局部按键和带修饰键的手势。另列会占用按键的系统和组件行为。SDK、测试脚本、未使用的组件及操作系统本身的快捷键不计入命令数。

## 默认键

下表使用 Zipzi 预设。**视图 → 快捷键清单** 或 **偏好设置 → 快捷键清单** 打开预设切换界面。可按名称、按键或区域搜索。点击预设先预览，变化的命令排在前面。点击“应用预设”立即生效，取消或关闭保留原设置。

| 常用操作 | Zipzi | Spine | Live2D |
| --- | --- | --- | --- |
| 直接操作 / 平移 | V / T | B / V | A / V |
| 剪切 / 缩放 / 旋转 | Z / X / C | Z / X / C | Z / X / C |
| 画骨链 / 设置父骨 / 创建 IK | N / P / I | N / P / I | N / 未分配 / I |
| 骨骼绑定 / Glue 权重 | Shift+B / G | G / J | Shift+B / G |
| 笔刷 / 套索 | B / L | Y / Shift+L | B / L |
| 补当前变换组 | Shift+K | L | Shift+K |
| 给获得焦点的画布或函数编辑器选区补键 | K | K | K |
| 变换细调 / 旋转吸附步长 | Alt / 15° | Shift / 15° | Alt / 45° |
| 打开快捷键清单 | 主键+Shift+K | 主键+Shift+K | 主键+Alt+Shift+K |

Spine 增加 D 播放、时间轴 F/R 逐帧、S/W 跳键、Q 到开头。Live2D 增加 S 隔离和主键+Shift+A 生成网格，并交换适合画布和重置视图的按键。

### 窗口、文档与属性

| 默认键 | 操作 | 配置命令 |
| --- | --- | --- |
| 主键加逗号 / 主键+Shift+K | 偏好设置 / 快捷键清单 | `workspace.settings` / `shortcuts.show` |
| 主键+K | 搜索资产 | `assets.search` |
| F6 / F7 / F8 / F9 | 骨骼树 / 属性 / 约束 / 函数编辑器 | `panel.bone-tree` / `panel.properties` / `panel.constraints` / `panel.function-editor` |
| 主键+N / 主键+O | 新建模型 / 打开 | `file.new` / `file.open` |
| 主键+S / 主键+Shift+S | 保存 / 另存为 | `file.save` / `file.save-as` |
| 主键+W / 主键+Q | 关闭模型 / 退出编辑器 | `document.close` / `workspace.quit` |
| Ctrl+Tab / Ctrl+Shift+Tab | 下一个 / 上一个模型 | `document.next` / `document.previous` |
| 主键+Z | 撤销 | `edit.undo` |
| 主键+Shift+Z，Windows 另有 Ctrl+Y | 重做 | `edit.redo` |
| 主键+D | 取消选择，先清组件再清对象 | `edit.deselect` |
| Space | 可播放的动画中播放 / 暂停。绑定选骨时见下文 | `animation.play-pause` |
| Enter / Esc | 属性输入提交 / 取消，部分局部输入也接收这两个命令 | `property.commit` / `property.cancel` |

新建、打开、保存、另存为、关闭、退出、切换文档共 8 条属于 Window，保存和关闭的目标仍是文档。撤销、重做、取消选择和播放属于 Document。属性命令由输入框焦点处理。

### 画布、对象与列表

| 默认键 | 操作 | 配置命令 |
| --- | --- | --- |
| V / L / B | 选择 / 套索 / 笔刷选择 | `tool.select` / `tool.lasso` / `tool.brush-select` |
| T / C / X / Z | 平移 / 旋转 / 缩放 / 剪切原生骨骼 | `bone.translate` / `bone.rotate` / `bone.scale` / `bone.shear` |
| K | 给获得焦点的画布选区补键 | `view.key-selection` |
| Shift+K | 给主骨补齐当前变换组的关键帧，仅暂停且可编辑的 Motion | `bone.key-transform` |
| G / H | 编辑 Glue 权重 / 抓手 | `tool.glue` / `tool.hand` |
| N / Shift+B | 画骨链 / 骨骼绑定 | `tool.draw-bone-chain` / `tool.bone-weights` |
| Shift+H / Shift+W | 显示未选骨骼与旋转变形器 / 显示全部 Warp 网格 | `view.bones` / `view.deformers` |
| 主键+E | 进入或退出网格编辑 | `tool.manual-mesh` |
| 主键+G / 主键+Shift+G | 绑定 / 解绑 Glue 点 | `tool.glue-bind` / `tool.glue-unbind` |
| Shift+M | 生成网格 | `tool.generate-mesh` |
| 主键加等号或加号 / 主键加减号 | 放大 / 缩小，连发 | `view.zoom-in` / `view.zoom-out` |
| 主键+0 / 主键+Shift+0 | 重置视图 / 适合画布 | `view.reset` / `view.fit` |
| / | 隔离所选，再按退出 | `view.isolate-selection` |
| 主键+A | 全选。选中网格时可作用于顶点，网格编辑中作用于编辑点 | `edit.select-all` |
| Esc | 取消手势。空闲时还受工具和模式控制 | `tool.cancel` |
| P / I | 设置父骨 / 创建 IK 约束，限 Setup | `bone.set-parent` / `constraint.start-ik` |
| 主键+J / 主键+Shift+J | 创建对象副本 / 在支持的列表中移到指定位置 | `objects.duplicate` / `palette.move-to` |
| 主键+C / 主键+V | 复制对象 / 原位粘贴 | `objects.copy` / `objects.paste` |
| Backspace 或 Delete | 删除对象，走依赖检查与确认。网格编辑中删除选中的点或边 | `edit.delete-object` |
| = / − | 绘制优先级 +10 / −10，连发 | `draw-order.increase` / `draw-order.decrease` |
| Shift+= / Shift+− | 绘制优先级 +100 / −100，连发 | `draw-order.increase-large` / `draw-order.decrease-large` |
| Alt+↑ / Alt+↓ | 在支持排序的列表上移 / 下移，连发 | `palette.move-up` / `palette.move-down` |

从选择到取消手势属于 Viewport。对象剪贴板、删除、绘制顺序属于 Objects，面板和选区决定可用性。绘制顺序限建模画布、部件树、骨骼树、绘制顺序面板。按住预览，松开启始键提交一次，Esc 回滚。小键盘 `+` 无 Shift 时走 +10，是否放大步长看实际 Shift。Alt+↑/↓ 属于 Palette，要求可排序列表获得焦点，输入框内不排序。[命令目标](../../crates/zipzi-editor/src/input_routing/target.rs) · [绘制顺序](../../crates/zipzi-editor/src/input_routing/drawing.rs)

### 时间轴与函数编辑器

| 默认键 | 操作 | 配置命令 |
| --- | --- | --- |
| K | 给获得焦点的函数编辑器选区补键 | `timeline.key-selection` |
| 主键+A | 全选时间轴内容 | `timeline.select-all` |
| 主键+C / 主键+V | 复制 / 粘贴关键帧或事件 | `timeline.copy` / `timeline.paste` |
| Backspace 或 Delete | 删除时间轴选区 | `timeline.delete` |
| ← / → | 上一帧 / 下一帧，连发 | `timeline.previous-frame` / `timeline.next-frame` |
| 主键+← / 主键+→ | 上一个 / 下一个关键帧，连发 | `timeline.previous-key` / `timeline.next-key` |
| Shift+← / Shift+→ | 跳到动作起点 / 终点 | `timeline.start` / `timeline.end` |

这 11 条是 Timeline 命令。可用范围还取决于当前页签、选区、播放和可写状态。[时间轴命令](../../crates/zipzi-editor-core/src/commands/timeline.rs)

## 骨骼和变形器

**选中原生骨，按 C，再按 ↑ 逆时针旋转 1°。** 按住连续预览，松开提交，撤销一次可还原整段。Esc 取消当前手势，再按一次回到直接操作并保留选区。也可直接按 V 退出模式。建模、参数轴和动作分别写入基础形、参数形或当前动作帧。多选骨时只改主骨，混合选区无法用骨骼方向键编辑。

| 模式 | 画布获得焦点时的方向键 | 拖骨身或空白处 | Shift+K 补键 |
| --- | --- | --- | --- |
| T 平移 | ←→ 沿画布 X，↓↑ 沿画布 Y，每次 1 模型单位 | 平移，Shift 锁轴 | X、Y |
| C 旋转 | ←↑ 加 1°，→↓ 减 1° | 绕关节转动，Shift 按 15° 吸附 | Rotation |
| X 缩放 | ←→ 减加 X，↓↑ 减加 Y，每次 0.01 | 首次越过阈值时按局部投影锁定一轴 | ScaleX、ScaleY |
| Z 剪切 | ←→ 减加 X，↓↑ 减加 Y，每次 1° | 用方向键或属性栏调整，拖动不变形 | ShearX、ShearY |

Alt 细调至 1/10，Shift 放大到 10 倍。同时按下取细调。按变换键不会打键。Shift+K 只补缺失的通道，已有键保留。Spine 预设用 Shift 细调、Alt 粗调、L 补键，Live2D 用 Shift 按 45° 吸附骨骼与 Rotation。两者用 V 平移，分别用 B 和 A 返回直接操作。[方向键处理](../../crates/zipzi-editor/src/input_routing/bone.rs) · [变换目标](../../crates/zipzi-editor-core/src/viewport/pose/transform.rs)

**按 V 后拖关节移动，拖骨身或圆环旋转，拖外框末端或侧边分别缩放 X 或 Y。** 在基础建模中，拖骨尖的长度手柄会改骨长。剪切 X/Y 在属性面板的“局部变换”（Transform）分组中。新建单骨仍从菜单进入。

**在 Setup 中从骨骼树或画布操作。** 选一根可编辑的骨，按 P 打开父骨选择器，查看影响后确认。选一根骨或相邻的父子骨，按 I 进入 IK 目标拾取。可点已有目标骨，或点空白处、链末骨创建控制骨。打开选择器、进入拾取或中途按 Esc 取消都不会新增历史。完成一次操作后可撤销。Live2D 预设下 P 默认留空。

| 位置或状态 | 按键与操作 | 实际效果 |
| --- | --- | --- |
| Bone 选择工具 | 不按修饰键，拖关节 / 骨身或旋转环 / 缩放框 | 平移 / 旋转 / 单轴缩放。可直接抓未选骨。多骨选区中把抓到的骨设为主骨，保留其余骨的选择，只改主骨 |
| Bone 长度手柄 | 拖骨尖，短骨可在延长位置命中 | 仅建模中无角色参数轴、对象属性可编辑时改变骨长。骨长没有动作通道 |
| Bone 姿势 | Shift、Alt 或主键在按下鼠标前已按住 | 直接操作下跳过普通 Bone 姿势手柄入口。开始旋转再按 Shift 可吸附角度。原生骨骼不支持主键保持子级 |
| 创建骨骼工具 | 拖动 / 单击空白 / 点已有骨 / Shift 建骨 | 定起止点 / 零长度骨 / 选父骨 / 建完保持原父级，方便画同级骨 |
| 创建骨骼工具 | 主键点选或框选 Mesh，可配合 Shift 加选、Alt 减选 | 挑选随新骨一起处理的 Mesh。松开主键再画骨。Esc 取消当前笔画，空闲再按退出。撤销后可从保留的父级续画 |
| 绑定拾取 | Enter / Esc，或在目标画布按 Space | 确认 / 取消。此时 Space 优先确认，要求无修饰键、无捕获，且不在光标物理或手动网格编辑中 |
| 骨骼权重 | Alt / 主键拖动 / 按住 B 横拖 | 临时互换添加与移除 / 追加框选 / 调整笔刷直径。此时 B 保持配权工具。Spine 预设下可按住 G 或 Y 横拖。Direct 和 Replace 不反转 |
| IK、变换或路径约束草稿 | Shift 点骨，路径目标阶段 Shift 点插槽，Enter / Esc | 增减受控骨 / 进入绘制路径 / 完成可提交的路径 / 取消草稿。IK 选目标时可点末骨或空白建目标 |
| 旋转变形器（Rotation） | 拖根部 / 骨身 / 方形末端，Alt 起拖末端 | 平移 / 旋转 / 等比缩放，Alt 只调显示长度。操作在按下时确定 |
| Rotation 与 Warp 的可用控制柄 | 主键起拖 | 在支持的编辑范围内保持子级形状。受父空间和可写性限制 |
| 对象框及变形器控制 | Shift 拖平移、旋转或框角，Alt 缩放框，Shift+Alt | 可锁主方向、15° 步进或等比缩放，Alt 以中心缩放。组合键按操作取整到模型单位、1° 或 0.01 比例。Alt 起拖 Rotation 末端仍是显示长度 |

**K 只给键盘焦点所在区域补键。** 鼠标停在另一区域不会改变写入目标。`view.key-selection` 和 `timeline.key-selection` 可以共用同一按键，也能分别改键或解绑。按住不会连发。输入框、输入法组字、弹窗和拖动期间，打键命令让出按键。

| 焦点与目标 | K 写入什么 |
| --- | --- |
| 动画画布，暂停的可写 Motion | 选中可见 Mesh 的变形、Bone 的位置 X/Y、旋转、缩放 X/Y、剪切 X/Y，补缺失键，保留已有键 |
| 建模画布，可写 Character 参数轴 | 选中的可见 Mesh、Bone、变形器按当前坐标采样。Bone 区分普通形和本地属性行，显式选行会改变范围。没有绑定时可建立首个普通形 |
| 函数编辑器 | 按当前选中行、单元格、局部曲线或调用采样写入。参数页没有行时可从画布选区建立首个形。连线视图拦截 K |
| Setup、只读结果、无效目标 | 不通过画布 K 写动作或参数。普通可写的摆姿拖动松手即可提交改变，毋须再按 K |

[手柄与限制](../../crates/zipzi-editor-core/src/viewport/bone_handles.rs) · [命中顺序](../../crates/zipzi-editor-core/src/viewport/pose/hit_test.rs) · [姿势入口](../../crates/zipzi-editor-core/src/viewport/interaction.rs) · [骨链](../../crates/zipzi-editor-core/src/viewport/bone_chain.rs) · [骨骼权重](../../crates/zipzi-editor-core/src/tools/bone_weights.rs) · [通用变换修饰键](../../crates/zipzi-editor-core/src/tools/transform_constraints.rs) · [画布 K](../../crates/zipzi-editor-core/src/authoring/canvas_keys.rs) · [函数编辑器 K](../../crates/zipzi-editor/src/panels/timeline/view.rs)

## 局部按键和手势

在清单里搜索“固定”可查看方向键微调、选骨确认、结束路径、取消、树导航、输入框和上下文菜单等操作。搜索“长按”可查看笔刷调整和绘制顺序预览。切换预设时留意骨骼和普通对象各自的微调倍率。


### 画布

| 按键或手势 | 生效范围与结果 |
| --- | --- |
| ↑ ↓ ← →，加 Shift 或 Alt | 在建模画布移动可编辑对象或选点，每次 1 个模型单位，Shift 为 10，Alt 为 0.1，两者同时按以 Alt 为准。支持 Mesh、变形器、部件或离屏下的可见内容，原生 Bone 需进入上面的变换模式。手动网格编辑、捕获、文本和模态时不走此路径 |
| Shift / Alt 点选、框选、套索 | Shift 追加或切换，Alt 减选。选点状态和对象状态分别计算 |
| 中键拖动，或 H 工具左拖 | 平移视图。精细触控滚动默认平移，按 Control 或平台键改为缩放，普通滚轮缩放。Space 没有临时抓手行为 |
| 笔刷中 Shift / Alt / 主键拖动 | 追加 / 擦除选点，主键抓已涂选的点做加权移动。膨胀时 Shift 收缩 |
| 先按住无修饰 B 或 G，再横拖 | B 对应选择笔刷及已激活的骨骼权重，G 对应 Glue。建模骨权重或 Glue 中，起拖时加 Shift 调非圆笔刷角度、Alt 调硬度。主键起拖会绕过调大小。触发键跟随工具的无修饰按键。Spine 用 Y 调选择笔刷，Y 或 G 调骨权重笔刷，J 调 Glue |
| Glue 涂刷时 Shift | 跟随模式交换两侧，贴合和松开模式反转，单侧松开改为恢复该侧 |
| 网格编辑时主键点虚线或从顶点拖动，主键+Shift 操作 | 固定边或建连接，后者临时切删除。Shift / Alt 调整选点范围。双击网格可从选择工具进入，空闲时可通过取消命令退出 |
| Esc | 正在拖动时取消所属操作。空闲的选择、套索、笔刷、骨权重工具可路由到取消选择。骨链与绑定有各自的退出处理。部分捕获使用配置的 `tool.cancel`，改键不会替换所有局部 Esc |

[窗口按键处理](../../crates/zipzi-editor/src/input_routing.rs) · [微调目标](../../crates/zipzi-editor-core/src/selection_transform.rs) · [画布输入](../../crates/zipzi-editor/src/viewports/input.rs) · [选择与笔刷](../../crates/zipzi-editor-core/src/tools/select.rs) · [网格编辑](../../crates/zipzi-editor-core/src/tools/manual_mesh.rs) · [空闲 Esc](../../crates/zipzi-editor-core/src/tools/gesture.rs)

### 面板、输入框和弹窗

| 区域 | 按键与结果 |
| --- | --- |
| 部件、骨骼、变形树 | ↑↓ 或 Home / End 移游标，←→ 折叠、展开或进入父子行，Enter 选中。可用 Shift+↑↓、Shift+Home / End、Shift+Enter 扩选普通行。Shift 点选连续范围，主键点选切换成员 |
| 参数列表 | 无修饰 ↑↓、Home / End、←→ 导航和折叠，Enter 激活。参数数值输入 Enter 提交、Esc 取消 |
| 资产搜索与资产树 | 搜索中 Enter 转到结果，Esc 取消搜索。在结果中 ↑↓ 导航、←→ 收展组、Enter 选择。Pose 列表用方向键和 Enter 导航、选择及收展 |
| 时间轴与曲线 | Shift 或主键点选增减键。局部曲线 Shift 拖空白选横向范围，展开的曲线中主键拖空白按时间和值框选。Shift 拖标尺设循环。主键滚轮缩放时间，Shift 滚轮横移 |
| 函数编辑器的添加面板 | 搜索框 ↑↓ 选结果，Enter 执行，Esc 关闭当前添加或检查界面。数字、驱动值和内联输入用 Enter / Esc 提交或取消 |
| 资产、树、参数等列表拖放 | Esc 取消排序。切换焦点到输入框后由输入框接管 |
| 可步进数值框 | ↑↓ 增减，Shift+↑↓ 或 Shift 拖动按细步长调整，通常为原步长的 1/10，整数有最小步长。Esc 取消拖动 |
| 颜色选择器 / 导出校准 | 颜色控件的方向键调整 0.01，Shift 为 0.1，Enter / Esc 确定或取消。校准框选中且未裁剪、拖动或平移时方向键按输出像素微调 |
| 骨骼图标搜索 / 菜单 | 图标搜索中 Enter 接受结果，输入法组字中让给输入法。菜单用方向键和 Enter 导航执行，Esc 收起。支持的控件可用 Shift+F10 打开上下文菜单 |
| 其他局部 Esc | 取消绘制顺序预览、动作试听、路径位置编辑、曲线设置、时间轴与分隔条拖动、网格生成或当前属性编辑。一次仅由当前处理者消费 |

[层级树](../../crates/zipzi-editor/src/panels/hierarchy_tree/selection.rs) · [排序](../../crates/zipzi-editor/src/panels/sorting/commands.rs) · [参数](../../crates/zipzi-editor/src/panels/parameters/selection.rs) · [资产](../../crates/zipzi-editor/src/panels/animation_panel/browser/tree.rs) · [时间轴](../../crates/zipzi-editor/src/panels/timeline/input.rs) · [数值框](../../crates/zipzi-editor/src/ui/slide_number_input.rs) · [颜色](../../crates/zipzi-editor/src/ui/color_picker/panel.rs) · [校准](../../crates/zipzi-editor/src/ui/animation_export/calibration.rs)

### 其他按键占用

- macOS 单独注册 ⌘M 最小化、⌘H 隐藏、⌥⌘H 隐藏其他应用。Windows 与 Linux 策略保留 Alt+F4、平台键+L、Ctrl+Alt+Delete。保留键不允许覆盖。
- 文本编辑交给 GPUI Kit。常见键包括主键+A/C/X/V/Z、平台重做键、方向键、Shift 选区、Home / End、Page Up / Down、Backspace / Delete、Tab / Shift+Tab。macOS 用 Option 按词移动或删除，Windows 用 Ctrl。应用层还保护 macOS 的 Control+A/E/B/F/P/N/D/H/K/Y/T 等文本键。文本剪切不会剪切场景对象。
- [调试检查器](../../vendor/gpui-kit/crates/component/src/inspector.rs)启用时使用 macOS ⌥⌘I 或其他平台 Ctrl+Shift+I。[上下文菜单](../../vendor/gpui-kit/crates/component/src/menu/context_menu.rs)使用 Shift+F10。开发版测试时需避开这些键。
- 编辑器外，[macOS Rust 播放器示例](../../crates/zipzi-rust/examples/player/window.rs)单独处理 Space 暂停 / 继续、⌘Q 或 ⌘W 关窗，不读取编辑器的改键文件。

## 可配置但未绑定

以下按配置 ID 分组，覆盖默认没有按键的全部 71 条。命令是否能执行还要看编辑目标、选区和当前视图。相似名称有不同入口，例如从部件树创建网格与从骨骼树创建网格会选用不同的层级。

### 窗口与面板（21）

| 功能 | 配置命令 | 范围 |
| --- | --- | --- |
| 模型制作布局 | `workspace.modeling` | Window |
| 默认布局 | `workspace.animation` | Window |
| Live2D 模型… | `file.import-model3` | Window |
| Spine (.json, .skel)… | `file.import-spine` | Window |
| PSD… | `file.import-psd` | Window |
| 另存升级副本… | `file.save-upgrade-copy` | Window |
| 部件树 | `panel.parts-tree` | Window |
| 变形器 | `panel.deformers` | Window |
| 参数 | `panel.parameters` | Window |
| 绘制顺序 | `panel.draw-order` | Window |
| 关系 | `panel.relations` | Window |
| 关键形 | `panel.keyforms` | Window |
| BlendShapes | `panel.blend-shapes` | Window |
| 皮肤 | `panel.skins` | Window |
| Glue | `panel.glue` | Window |
| 资产 | `panel.assets` | Window |
| Pose | `panel.pose` | Window |
| 资源 | `panel.resources` | Window |
| 重置为 Live2D 布局 | `layout.apply-live2d` | Window |
| 重置为 Spine 布局 | `layout.apply-spine` | Window |
| 恢复默认快捷键 | `shortcuts.reset` | Window |

### 文档与创建（36）

| 功能 | 配置命令 | 范围 |
| --- | --- | --- |
| 回到开头 | `animation.rewind` | Document |
| 清除表情 | `animation.clear-expression` | Document |
| 重置预览 | `animation.reset` | Document |
| 检查 MOC3 兼容性… | `file.preflight-runtime` | Document |
| Live2D 运行时模型… | `file.export-runtime` | Document |
| 导出动画… | `file.export-animation` | Document |
| 检查 Spine 兼容性… | `file.preflight-spine` | Document |
| Spine… | `file.export-spine` | Document |
| 分层 PSD… | `file.export-psd` | Document |
| 新建部件 | `scene.create-part` | Document |
| 添加物理组 | `physics-group.create` | Document |
| 新建 Pose 组 | `pose-group.create` | Document |
| 添加 Pose 成员 | `pose-entry.create` | Document |
| 添加 Pose Link | `pose-link.create` | Document |
| 新建动作 | `motion.create` | Document |
| 新建动作组 | `motion-group.create` | Document |
| 新建表情 | `expression.create` | Document |
| 添加表情成员 | `expression-entry.create` | Document |
| 新建网格 | `scene.create-mesh` | Document |
| 新建弯曲变形器 | `scene.create-warp` | Document |
| 新建旋转变形器 | `scene.create-rotation` | Document |
| 新建骨骼 | `scene.create-bone` | Document |
| 新建插槽 | `scene.create-slot` | Document |
| 新建皮肤 | `scene.create-skin` | Document |
| 新建占位符 | `scene.create-placeholder` | Document |
| 新建离屏合成 | `scene.create-offscreen` | Document |
| 在骨骼树中新建网格 | `skeleton.create-mesh` | Document |
| 在变形树中新建网格 | `deformation.create-mesh` | Document |
| 在变形树中新建曲面变形器 | `deformation.create-warp` | Document |
| 在变形树中新建旋转变形器 | `deformation.create-rotation` | Document |
| 新增参数 | `parameter.create` | Document |
| 编辑参数 | `parameter.edit` | Document |
| 删除参数 | `parameter.delete` | Document |
| 新增参数组 | `parameter-group.create` | Document |
| 编辑参数组 | `parameter-group.edit` | Document |
| 删除分组，保留内容 | `parameter-group.delete` | Document |

### 视图与工具（14）

| 功能 | 配置命令 | 范围 |
| --- | --- | --- |
| 套索选择网格点 | `tool.manual-lasso` | Viewport |
| 扩展源图 | `tool.manual-pad-source` | Viewport |
| 框选网格点 | `tool.manual-select` | Viewport |
| 创建网格点或边 | `tool.manual-create` | Viewport |
| 删除点或边工具 | `tool.manual-delete` | Viewport |
| 重新三角化 | `tool.manual-reconnect` | Viewport |
| 删除选中的网格点或边 | `tool.manual-remove-selection` | Viewport |
| 在源图上编辑 | `tool.manual-source-view` | Viewport |
| 缝合两个部件 | `tool.glue-stitch` | Viewport |
| 在网格编辑中编辑连接 | `tool.glue-edit-stitches` | Viewport |
| 完成 Glue 权重编辑 | `tool.glue-finish` | Viewport |
| 切到 Glue 权重页 | `tool.glue-weights` | Viewport |
| 添加 Glue 点 | `tool.glue-insert-point` | Viewport |
| 显示祖先 Warp 网格 | `view.ancestor-deformers` | Viewport |

## 改键和排查

切换预设仅改变快捷键与骨骼手势修饰键，保留个人绑定。切换布局或导入模型不会改变预设。**恢复默认快捷键** 会回到 Zipzi 并清空个人覆盖。手动编辑文件后重启。配置有误或预览期间文件被修改时，切换界面会阻止覆盖。

- macOS 默认文件为 `~/Library/Application Support/Zipzi Editor/keybindings.json`，Windows 为 `%APPDATA%\Zipzi Editor\keybindings.json`。开发环境如设置 `ZIPZI_CONFIG_DIR`，以它指定的绝对目录为准。
- `data.preset` 可取 `zipzi`（默认）、`spine` 或 `live2d`。个人绑定优先于新增或随预设变化的键位。遇到冲突时清单会显示保留和跳过的命令、所在区域与按键。
- 文件格式为 `{"version":1,"data":{"preset":"spine","bindings":[{"command":"bone.set-parent","keys":["alt-p"]}]}}`。命令名对应上表。用小写字母，`secondary-` 表示主键，`ctrl-` 始终是 Control。每个字符串是一次组合键，数组提供多个可用键。空数组解绑。例如只在函数编辑器改用 Alt+K，可在 `bindings` 中添加 `{"command":"timeline.key-selection","keys":["alt-k"]}`，画布继续使用 K。
- 同一命令的覆盖**替换整组**。可加 `"platform":"macos"`、`"windows"` 或 `"linux"`。平台覆盖优先于通用覆盖，再用出厂键及平台追加键。同一命令在同一平台只能声明一次。两条个人改键冲突或占用受保护的原有键位时整份配置失效，编辑器依次尝试上一次有效配置和出厂值。
- 业务命令一般先看捕获，再看悬停，最后看焦点。对象操作、全选和时间轴复制粘贴优先跟随键盘焦点。建模方向键先看焦点，K 要求相应控件获得焦点。**时间轴删除**走一般目标顺序，**对象删除**走对象目标顺序。两者在跨区域时不能假设总跟随同一目标。
- 组字、弹窗和控件会拦截按键。普通文本输入时主要保留 Window 命令。若命令已匹配但当前禁用，不会继续寻找其他同键命令。固定按键按作用区域检查冲突。例如画布命令不能占用 Shift+←，时间轴仍可用它跳到开头。保留选骨时 Space 确认、其他时候 Space 播放的优先级。快捷键清单会指出冲突的按键、操作和区域。
- 切换预设后，常用工具提示和时间轴导航按实际绑定显示。局部手势仍按上文的区域与目标生效。

[命令表](../../crates/zipzi-editor-core/src/commands/catalog.rs) · [平台差异](../../crates/zipzi-editor-core/src/keyboard.rs) · [配置解析](../../crates/zipzi-editor-core/src/settings.rs) · [配置路径](../../crates/zipzi-editor-core/src/platform_paths.rs) · [安装和显示](../../crates/zipzi-editor/src/keybindings.rs) · [路由策略](../../crates/zipzi-editor/src/input_routing/policy.rs) · [中文资源](../../crates/zipzi-editor/assets/locales/zh-CN.toml)

复核时，用 `env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration keyboard::` 检查策略，用 `./tools/test-editor.sh ui input_routing::` 检查路由，`./tools/test-editor.sh ui shortcuts::` 检查预设界面，`./tools/test-editor.sh ui bone_shortcuts_` 检查父骨与 IK。命令表变化时按序列化 ID 逐项核对默认键和空绑定两节，另查窗口及控件的按键捕获。
