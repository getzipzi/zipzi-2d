# 用 Unicode 字符作为 Bone 控制器图标

**待评审，尚未实施。** 动画师可以在 Bone 属性里输入 `右`、`↻` 或 `①`，让字符出现在骨骼支点、层级树和 SDK 骨骼观察图中。图标沿用骨骼颜色、缩放和旋转设置。换图标只改变编辑与观察时的显示，骨长、姿势、约束、蒙皮、动画及模型成片保持不变。

[首版范围](#首版范围) · [工程与接口](#工程与接口) · [字形与渲染](#字形与渲染) · [编辑交互](#编辑交互) · [实施顺序与验收](#实施顺序与验收)

## 首版范围

保留现有 63 个内置 SVG 图标与默认显示。增加单个 Unicode 标量值对应的单色矢量字形。先用 `→` 验证方向、`①` 验证孔洞、`右` 验证系统字体、`T` 验证与内置名称共存。普通骨和零长度控制骨都支持。可独立于 [Bone 统一计划](bone-unification.md) 交付。

| 用户操作 | 首版行为 |
| --- | --- |
| 输入或粘贴一个字符 | 按实际字形预览，显示码点，例如 `右` 对应 `U+53F3`。支持基本多文种平面以外的单个标量 |
| 输入空白、控制字符、孤立组合标记或不可见格式字符 | 提示请输入可见字符，保留原图标。清空图标使用“恢复默认” |
| 粘贴多个字符、组合序列、带变体选择符的字符或 ZWJ 序列 | 提示首版只支持单个码点，不截取首字符，不静默删除后缀 |
| 本机没有可用单色轮廓 | 新输入给出缺字提示。已保存的值保留原文并显示统一占位图标，仍可选中和替换 |

多码点字素簇与文本塑形、彩色 Emoji、字体选择和工程内嵌字形留待后续评估。首版不承诺不同机器的系统字体外观相同。

## 工程与接口

沿用 [`BoneDisplay.icon: String`](../../crates/zipzi-contract/src/skeleton.rs) 和 [`display.icon` 文本属性](../../crates/zipzi-editor-core/src/property/bone.rs)。建议为字符图标预留 `unicode:` 前缀，用户只输入后面的字符。Python SDK 示例为 `BoneDisplay(icon="unicode:右", icon_size=1.5, icon_rotation=90)`。

| 存储值 | 解释 |
| --- | --- |
| `""` | 自动显示。普通骨沿用关节，零长度骨沿用十字 |
| `"T"`、`"ik"`、`"arrowRight"` | 按原名查内置资源，保留已有的特殊绘制和交互规则 |
| `"unicode:T"`、`"unicode:右"` | 明确指定字符。即使字形看起来像圆环或十字，也按普通自定义图标处理 |
| 未知名称、未加前缀的 `"右"`、`"unicode:"`、`"unicode:AB"` | 保留原始字符串，按已有未知图标规则处理。不得猜测、截断或在保存时改写 |

在 `zipzi-contract` 集中定义前缀、解析与编码规则，区分默认、名称和字符。仅资源使用方判断名称是否已知。解析不访问字体，Core、SDK 和无图形环境都能读写同一工程。更新契约注释和生成的 Python 说明，沿用 [BoneDisplay](../../crates/zipzi-python/client/python/zipzi/values/rig.py) 的字符串类型。系统字体可用性不参与文档校验。

按当前 [v53 编码](../../crates/zipzi-project/src/codec/functions.rs) 保存原字符串，无需增字段、迁移或另开版本。字体文件、字体路径、字形索引和缓存均不写入工程。打开旧文件、Undo/Redo、复制和另存都保留原值。用已发行 v22、v23、v24、v47、v48 和当前格式执行“打开 → 保存为当前格式 → 重开”，跳过未发行版本。[兼容测试](../../crates/zipzi-project/tests/native_compatibility.rs)

**前缀冲突是评审点。** [Spine 导入](../../crates/zipzi-spine/src/lib.rs)允许任意图标名。历史值若恰好为 `unicode:右`，原字符串可完整往返，但新版本会把它显示成字符。实施前检查现有工程夹具和 Spine JSON、二进制导入样本，添加同名用例，明确这一保留语法的影响。若必须区分完全相同的历史名称与新字符，需改用独立字段并重新评估格式。沿用[当前 Spine 导出](../../crates/zipzi-spine/src/export.rs)的骨骼字段集合，不把自定义串作为 Spine 图标名输出。

## 字形与渲染

### 共用字形轮廓

建议在 [zipzi-render](../../crates/zipzi-render/Cargo.toml) 增加可选的 `bone-glyphs` 功能，由 Editor Render 与 [Observe 的 GPU 功能](../../crates/zipzi-observe/Cargo.toml) 启用。这里提供字体查找和几何路径，保持 [SDK 与 Editor 的依赖边界](../../MONOREPO.md)。常规播放、契约生成和无 GPU 的观察服务无需扫描字体。保留两端原有的内置图标资源。

1. **选字。** 优先使用随包分发的单色符号字体，缺字时通过 `fontdb` 按固定优先级查系统字体。先确定内置覆盖清单，至少验证 `← → ↑ ↓ ↻ ★ ① L R T`。记录字体来源、版本、再分发许可、安装包和原生 Python 适配器的体积变化，并随交付物提供[第三方声明](../../THIRD_PARTY_NOTICES.md)。测试可注入固定字体集合，避免依赖 CI 主机安装的字体。
2. **取轮廓。** 用 `ttf-parser` 读取选定字体及其集合索引。跳过缺字符号、空轮廓和仅有彩色位图的字形。按实际墨迹边界居中，翻转 Y 轴，等比缩放到 `[-8, 8]²`。保留直线、二次和三次曲线、闭合轮廓及绕向。拒绝非有限坐标和退化边界。
3. **处理缺字。** 找不到可用轮廓时返回明确状态与一枚固定的矢量占位符，例如带斜线的空框。占位符与字符使用同一局部范围、旋转和拾取规则，避免把缺字误认为“恢复默认”。字体环境变化后重新解析，原文档不产生编辑记录。

### Editor 画布、层级树与拾取

[构建脚本](../../crates/zipzi-editor-render/build.rs)继续编译内置 SVG。在 [bone_icons.rs](../../crates/zipzi-editor-render/src/bone_icons.rs) 提取共用的轮廓合并、描边和三角剖分步骤，让静态路径和运行时字形共用 `IconMesh`。内置 `ik`、`circle` 和 `square` 的面、圆环和凹口规则只对原名称生效。更新持有静态引用的调用点，动态数据由缓存和当前绘制任务共同持有，避免泄漏为 `'static`。

| 位置 | 实施要求 |
| --- | --- |
| [几何准备](../../crates/zipzi-editor-render/src/canvas_overlay/bone_geometry.rs)与[画布绘制](../../crates/zipzi-editor-render/src/canvas_overlay.rs) | 先根据图标类型计算尺寸和剔除范围，可见时再取网格。沿用 `icon_angle`、`glyph_scale`、描边、悬停、选中、权重颜色和绘制顺序。Metal 与 D3D11 继续消费相同的三角形 |
| [场景](../../crates/zipzi-editor-core/src/picking/scene.rs)、[屏幕尺寸](../../crates/zipzi-editor-core/src/canvas_style.rs)与[拾取](../../crates/zipzi-editor-core/src/picking/hit.rs) | 逆旋转后用现有 16 × 16 局部方框拾取，孔洞也可点击。保持 X 轴反射下的朝向和 Y 轴绝对缩放。Y 缩放为零时保留支点，图标尺寸为零或完全透明时按现有规则隐藏并排除命中。鼠标移动不查字体 |
| [层级树](../../crates/zipzi-editor/src/panels/hierarchy_tree.rs)与选择器 | 共用字形生成的填充与描边蒙版，保持固定图标槽位。树中保持正向显示，画布使用骨骼变换。检查 1×、2× DPI 下的基线、边缘和裁切 |

### SDK 观察图

[观察图](../../crates/zipzi-observe/src/topology/bones.rs)用 `cosmic-text` 绘制名称，现有[内置图标](../../crates/zipzi-observe/src/topology/bones/icons.rs)则是 12 单位方框内的描线。新增字符按 `12 / 16` 缩放共享轮廓，用 `tiny-skia` 绘制外描边和实心填充，保留内部孔洞。沿用观察图的投影、尺寸上限、可见性和标签布局。用实际绘制边界更新 `BonePickTarget`、裁切和像素预算。两端按同一字体比较形状与朝向，观察图继续使用自己的缩略图比例。

### 性能与资源上限

- 分开缓存字符查找结果、字体轮廓和按缩放分级的网格。查找结果包含缺字状态，轮廓键包含字体身份、集合索引和字形 ID。字体集合更新时使相关记录失效。网格沿用每倍频程 32 档和每图标最多 6 档。位置、旋转、颜色、悬停和选中均不进入缓存键。
- 给动态缓存设置总字节上限和最近最少使用淘汰策略，计入轮廓、三角形和树蒙版。限制单字形的路径命令数、细分量和三角形数。单项超限或剖分失败时显示占位符，保持现有画布实例和观察图预算。用实际测量确定上限并记录。
- 让 500 根骨骼先使用同一字符，再各用不同字符，分别测冷启动、平移、旋转和连续缩放。记录字体扫描、轮廓提取、网格构建次数、峰值缓存和画布图元数。相同字形与缩放档在缓存淘汰或失效前只构建一次网格。每根骨仍需提交图元，单独检查密集汉字场景的帧耗时。

## 编辑交互

在 [BoneIconPicker](../../crates/zipzi-editor/src/ui/bone_icon_picker.rs) 中保留内置搜索和七列网格，增加“字符”页，提供输入、预览、码点、常用符号和“恢复默认”。最近使用可在确认后按字符去重，仅保留在本次编辑器会话。同步中、英、日文提示和无障碍名称。

1. 输入或粘贴只刷新弹窗内的候选预览。输入法组字期间由输入法处理 Enter，完成组字后再确认。不把用户输入直接当作 SVG 源码。
2. 让 `BoneIconPicker::choose` 接受运行时字符串。确认时编码一次，通过[属性控件](../../crates/zipzi-editor/src/panels/properties/controls/widgets.rs)现有 `PropertyValue::Text` 提交。一次选择生成一条 Undo，选择相同值不写历史。
3. Esc、关闭弹窗、切换对象或对象变为不可编辑时丢弃候选。撤销、重做和恢复默认同步更新选择器、树与画布。已有尺寸和角度拖动沿用 Bone 预览事务。

## 实施顺序与验收

| 顺序 | 交付与通过条件 |
| --- | --- |
| 1. 固定语义与样本 | 评审前缀冲突和内置字体清单。覆盖默认、内置 `T`、`unicode:T`、未知名、无效输入及缺字。执行原生版本往返、Spine 导入与导出对照、Python Local/Connected 读写与生成检查 |
| 2. 打通共享轮廓 | 用固定字体验证方向、孔洞、居中、长宽比、缺字和非 BMP 字符。禁用系统字体仍可绘制内置清单。无 GPU 构建不引入字体扫描 |
| 3. 接入 Editor | 对照 63 个既有图标，测试 0°、90°、负缩放、零缩放、零骨长、重叠 IK、视口边缘、透明和隐藏。验证实际命中对象及支点。通过真实选择器测试中文输入、粘贴、取消、重置、锁定、Undo/Redo |
| 4. 接入 Observation | 在同一骨架上核对方向、孔洞、颜色、大小、缺字占位和 PNG 拾取。关闭骨骼叠加后，替换图标前后的模型像素和姿势相同。覆盖 [Python 观察用例](../../crates/zipzi-python/tests/observation_cases.py) |
| 5. 跨平台与性能 | 在 macOS Metal、Windows D3D11 分别检查内置符号与系统汉字。记录缓存命中、淘汰、实例预算和相对现有 SVG 的帧耗时。检查源代码包、应用包和原生适配器均带所需资源和声明 |

实施时先扩展[现有图标测试](../../crates/zipzi-editor/headless_tests/scene_creation_commands.rs)和[画布交互测试](../../crates/zipzi-editor-core/tests/cases/viewport_rendering.rs)。在 `headless_tests::ui_performance` 中从属性面板拖动字符图标的尺寸和角度，分别检查开始、连续两次移动、释放、取消和 Undo。候选值、画布与相关控件同步更新，无关投影保持复用，不通知整个编辑器。[UI 性能验收](../references/ui-performance.md)

以下为分阶段回归入口。新增字形单测随对应模块运行，GPU 用例在具备相应后端的主机执行。

```sh
cargo test --locked -p zipzi-project --test native_compatibility
uv run --locked python tools/test_tools.py -p test_python_codegen.py
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-render --lib bone_icons::
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration viewport_rendering::modeling_bone_icons
./tools/test-editor.sh ui bone_icon
cargo test --locked -p zipzi-observe --no-default-features --lib
./tools/test-sdk.sh python --observation
```
