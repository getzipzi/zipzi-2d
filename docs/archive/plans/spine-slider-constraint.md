# Spine Slider、Parameter 与 Timeline 统一编辑方案

独立分支 `codex/spine-slider-constraint` 实现过 Slider 与参数切片，从 `6132550b5` 开始交付，后续验收见该分支的同名文档。

2026-12-12 修订 · 设计提案，待实施 · 代码基线为 Zipzi `59d012b6` 及本地工作树。文中的原型、接口名和交付顺序均为建议。实测范围见[验证记录](#验证记录)。

**让 Timeline 一次编辑一个输入维度。** 用户选择时间，就编辑动作。选择参数，就编辑该参数在其他参数固定时对应的一行关键形态。切换横轴只改变查看和编辑的方向，已经做好的形态只有一份。

首版交付两条可以单独验收的工作流。动画师能导入并播放 Spine 4.3 的 Diamond，保存为原生工程后重开。绑定师能在已有的二维转脸绑定上，沿 X 或 Y 编辑同一个关键形态。随后让原生 Parameter 驱动动作采样，连接这两条工作流。多维曲线属于后续扩展，不阻塞首版。

[创作流程](#动画师看到什么) · [设计取舍](#统一哪些能力) · [切片与曲线](#参数切片的实现) · [有序求值](#spine-slider-的运行时契约) · [文件兼容](#文件引用与兼容) · [交付顺序](#实施顺序和验收) · [验证记录](#验证记录)

## 动画师看到什么

### 同一个 K 键，写到哪里

假设有一段 30 FPS 的 `闭眼` 动作。第 0 帧睁眼，第 10 帧闭眼。另有一段主动作 `歪头`。用户选中 `闭眼` 创建 Slider，在 `歪头` 中分别于第 20、30、40 帧给 Slider 的 Frame 打上 0、10、0。主动作播放到第 30 帧，Slider 取 `闭眼` 第 10 帧。再往前播放，眼睛反向睁开。改一次 `闭眼` 的眼皮轨道，所有引用它的动作一起生效。

| 用户当前正在编辑 | 横轴与所选行 | 按 K 的写入位置 | 其他数据 |
| --- | --- | --- | --- |
| 主动作 `歪头` | 主动作第 30 帧，`闭眼 Slider / Frame` | 主动作的控制键。键时间为 1 秒，值为目标动作的 1/3 秒 | `闭眼` 的内容不变 |
| 目标动作 `闭眼` | 目标动作第 10 帧，眼皮骨骼旋转 | 目标动作自己的骨骼轨道 | 主动作的控制键不变 |
| 主动作中的参数 | 主动作第 30 帧，`AngleX` | 时间到参数值的曲线，例如 1 秒取 +15° | 绑定的形态不变 |
| 参数绑定 | 横轴 `AngleX`，固定 `AngleY = +15°`，选中脸部 Mesh | 所选绑定中 `(+15°, +15°)` 的关键形态 | 播放头、所有动作和参数默认值不变 |

Frame 用**目标动作**的 FPS 显示。若把主动作改成 60 FPS，同一个 1 秒控制键显示为主动作第 60 帧，仍取目标第 10 帧。允许子帧和反向取样。只有用户明确吸附时才取整。Mix 决定所取姿势的影响程度，不移动任一播放头。

### 用一条 Timeline 编辑转脸

选中脸部 Mesh，在参数面板把 `AngleX` 和 `AngleY` 配成 Pad。两个参数在这个绑定上各有 −30°、0°、+30° 三个采样。以下用眼睛开合百分比表示一个连续属性。只有右上角需要闭眼，单独右转或单独抬头都要睁眼。

```text
                       AngleX
                 −30°     0°    +30°
     Y = +30°     100    100       0
     Y =   0°     100    100     100
     Y = −30°     100    100     100

选 X，固定 Y = +30°      Timeline   −30° ◆100 ── 0° ◆100 ── +30° ◆0
选 Y，固定 X = +30°      Timeline   −30° ◆100 ── 0° ◆100 ── +30° ◆0
```

两条切片右端的 ◆0 指向同一份关键形态。改成 20%，换轴后仍是 20%。两条独立的一维加法曲线无法表达这个例子。沿中心行、中心列变化都为零，却要在右上角额外闭眼。这里必须保存联合坐标的值。

**具体操作**

1. 在参数面板或已绑定对象的属性区选择“沿 X 编辑”。Timeline 顶部显示 `横轴 AngleX · 固定 AngleY = +15° · 脸部 Mesh`。刻度取参数的真实范围和单位，包括负数。冻结主动作的播放位置，暂停自动播放。返回时间轴时恢复进入前的动作、视区和播放头，保持暂停。
2. 拖动 Timeline 游标只改变 X。拖动 Pad 可同时改变 X、Y。蓝线显示正在查看的一行或一列。切换横轴保持当前坐标和画面不变。三维及以上时，顶部依次显示其余固定参数，可逐个改值或换为横轴。链接 Pad 只改导航，不会替对象新增绑定轴。
3. 进入时捕获当前有效参数，暂停主动作并以建模姿势预览，避免主动作的键盖住编辑结果。参数面板、画布与 Timeline 共用一份预览值。若某个结果再受约束覆盖，标出约束名，编辑的是约束前的输入值。退出切片时丢弃临时预览，保留已提交修改。
4. 在 `(+15°, +15°)` 时，四邻点等权混合得到 75%。用空心菱形表示当前切片上由其他行插出的值。只有所有活动轴都命中已存采样时才显示实心键。空心点可查看、吸附或显式打键，不能被当作已有键删除或移动。
5. 按 K 前显示“新增 X = 15°、Y = 15°，9 → 16 个形态”。按原曲面补齐新行、新列，然后编辑交点。把 75% 改到 25% 后，原来九个点保持原值，相邻区间重新插值。切换到 Y 轴立即看到同一修改。一次自动打键手势应能一次撤销到原来的 3×3。
6. 切回 `歪头`，给 `AngleX` 和 `AngleY` 两条参数轨打键。播放时两个参数在网格中走出一条路径。绑定描述每个位置的形态，主动作控制经过这些位置的时机。

### 命令行为与误操作防护

下表的“参数切片”指普通绑定。参数驱动的引用动作保留原有动作键规则，详见[两类键共用参数横轴](#同一个参数横轴能否同时编辑两类键)。

| 操作 | 动作时间轴 | 参数切片 |
| --- | --- | --- |
| 拖动游标、缩放、框选、定位前后键 | 保留现状 | 使用参数单位。横向吸附到已存坐标或显式步长，禁止按帧率量化 |
| K 与自动打键 | 写当前动作轨道 | 已存点只写选定字段。插值点先补网格再写值。关闭自动打键时，插值姿势只读并显示“在此打键” |
| 拖数值、修改画布 | 写轨道值 | 写实际形态的目标字段。其余字段和共享引用的其他样本不变。锁定、拓扑及坐标补偿遵循原绑定编辑规则 |
| 横向移动键 | 移动所选时间键 | 横坐标属于整条绑定轴。首版禁止普通拖键改坐标，单设“移动整列采样”，预览影响数量，禁止撞键和越过相邻采样 |
| 删除 | 删除时间键 | 分开“重置当前值”和“删除整列”。重置用去除此内点后相邻值的插值，端点取最近保留点。无可用邻点或不可插值时禁用重置。删除最后一个样本走显式降维 |
| 复制、粘贴 | 保留时间与轨道规则 | 首版只粘贴兼容的值到已存点。拓扑、坐标空间、单位或类型不兼容时禁用。整行复制、重采样和跨域转换另行提供 |
| 曲线、播放和事件 | 按轨道已有能力开放 | 首版显示实际插值曲线，关闭自由手柄、播放速度、循环选区、时间事件与物理重放 |

首版只对已有目标和已绑定轴开放写入。某个对象没有 X 轴时，显示“未绑定 X”，通过已有“添加参数轴”命令扩维。跨对象框选按绑定分别计算影响，展示会改动的对象和形态数，任何一个目标失败就整笔回滚。横轴重排、换轴和拖动 Pad 自身都不产生 Undo。

## 统一哪些能力

| 概念 | 负责的事 | 在 Zipzi 中的落点 |
| --- | --- | --- |
| Parameter | 声明标量的 ID、范围、默认值、精度、重复方式。值可由动画、预览或 SDK 提供 | 沿用现有 Parameter 和 `MotionTrackTarget::Parameter` |
| MotionClip | 保存以秒为横轴的轨道、曲线和事件。既可独立播放，也可被引用采样 | 沿用 [MotionClip](../../../crates/zipzi-contract/src/document/motion.rs) |
| Slider | 在约束顺序的指定位置，根据输入取一个动作时刻，以 Mix 和每条轨自己的规则写入当前姿势 | 新增约束种类，引用已有动作，不复制键 |
| 普通参数绑定 | 保存一个目标在一个或多个参数坐标下的形态，按坐标联合求值 | 沿用 [MeshBinding 与 SceneTrack](../../../crates/zipzi-contract/src/model/offscreens_scene_bindings.rs) |
| Timeline | 显示一维横轴、通道、键、曲线与编辑命令。每行声明自己允许的操作 | 扩展 [TimelineProjection](../../../crates/zipzi-editor-core/src/timeline/projection.rs)，按编辑对象读写原始数据 |

**关键取舍**。让同一套编辑器面对不同的存储结构。普通动作的不同轨可以在不同时间打键，关键形态网格的同一轴坐标则由多行共享。每个 Y 值复制一份 `MotionClip` 会产生两套互不知情的交点，沿另一轴编辑时还得同步。把所有对象强行扩成一张全局网格又会产生大量无用组合。切片是临时投影，保存文件时只写各自拥有的数据。

### 参数和 Slider 怎样真正连接

以 `AngleX` 同时控制鼻子透视、耳朵转动为例。鼻子 Mesh 用 `(AngleX, AngleY)` 原生绑定。耳朵动作 `ear-turn` 长 2 秒，原生 Slider 选择 `AngleX` 作为来源，将 −30°、0°、+30° 映射到 0、1、2 秒。主动画把 `AngleX` 推到 +15° 时，鼻子读取当前二维坐标，耳朵只取 `ear-turn` 的 1.5 秒。两者共享一个参数值。

| 想完成的事 | 建议选择 |
| --- | --- |
| 让一根控制骨或一个参数带动许多独立轨道，保留自由打键和贝塞尔曲线 | 一维动作引用。多个 Slider 可共享同一目标动作，各自保有映射与 Mix |
| 只在右上角修正眼皮、脸部轮廓或骨骼 | 为这个目标建立或扩展普通多维绑定 |
| 让外部参数直接控制已导入的 Spine 动作 | 显式改为原生参数驱动，显示导出差异。仅打开 Spine 文件时不创建隐式 Parameter |
| 在原来的耳朵动作上叠加双轴修正 | 先明确修正发生在哪个阶段。首版若同一通道被后置 Slider 满权覆盖，提示覆盖关系。需要保留修正时调整作用对象、顺序或选用已验证的加法混合 |

首期原生参数驱动使用同一文档中的 Normal 参数，目标是同一骨架的动作。先按参数自身的范围和 Repeat 规则求出有效值，再用两端点做一次仿射映射。允许反向，拒绝相同输入端点及非有限数。映射区间外按直线延伸，随后遵循骨骼驱动相同的非负下界或循环策略。重复参数的上界回到下界，预览同时显示请求值和有效值。导航用的参数值不回写成默认值。

### 同一个参数横轴能否同时编辑两类键

可以。原生 Parameter 接入后，在 `AngleX` 的 Timeline 上分组显示两种行。标题标明数据归属，只有明确选择的行接收 K。

| 当前 X = +15°，固定 Y = +15° | 该行显示什么 | 按 K 发生什么 |
| --- | --- | --- |
| 鼻子 Mesh · 二维绑定 | 当前 Y 对应的切片 | 写入 (+15°, +15°) 的形态。其他 Y 位置的已存形态不变 |
| 耳朵旋转 · 引用 ear-turn | 目标旋转轨在参数单位下的投影 | 在 ear-turn 的 1.5 秒写入旋转键。该动作的每一个引用都能看到改动，所有 Y 位置共用它 |

动作中的键原本按秒存储。对单调、可逆的映射，显示时把时间和手柄横坐标反算为参数，写回时再转回秒。例如 `t = (X + 30) / 30`，所以 0.5 秒的键显示在 −15°。横轴反向时，左右手柄和阶跃方向按显示方向翻转，存储顺序保持原样。映射修改只改变显示位置，不能重写目标动作。

首版投影只开放能唯一定位且未被截断的区间。循环重复、常值映射、边界保持等存在多义性时显示只读结果，提供“打开源动作”。共享动作显示引用数，想单独修改可显式复制动作并改绑。骨骼驱动继续在源动作时间轴上编辑，避免从约束后的世界姿势反推输入。跨两类行的批量改键先禁用，防止一次命令意外改变共享动作。

**从一维升级到二维**有两条路径。普通绑定可直接添加 Y 轴，用原形态填充各行，然后修正需要联动的位置。引用动作保留原曲线，增加 Y 轴不会自动创建私有副本。要让耳朵也随 Y 独立变化，优先把需要联动的部件拆出来单独绑定。未来若要把动作转换为网格，必须指定采样点、误差和原驱动的停用方式，避免同一属性重复生效。

**控制规模以绑定为单位。** 头发可只读 X，刘海只读 Y，脸部网格读 X、Y，眼皮确实需要时再加 EyeOpen。同一个 Mesh 的位置、外观和可选绘制顺序目前共享采样坐标。Timeline 可以把它们显示为多行，但移动一个坐标会影响这几行。独立到每个字段的维度需要新存储、冲突规则及迁移，暂不承诺。BlendShape 的差分与权重约束保留原求值路径。

参考 [Cubism 参数面板](https://docs.live2d.com/en/cubism-editor-manual/palametorpalatte/)、[多参数与扩展插值的开销](https://docs.live2d.com/en/cubism-editor-manual/performance/)及 [Blend Shape](https://docs.live2d.com/en/cubism-editor-manual/blend-shape/)。这些资料说明编辑习惯和成本，Zipzi 的网格布局、插键语义和资源上限以本仓库实现为准。

## 参数切片的实现

### 投影、标识与写入

[现有 Timeline](../../../crates/zipzi-editor-core/src/timeline/mod.rs) 的 `TimelineKeyRef` 由 clip、track、key 三个 ID 构成，键的位置使用时间。[普通绑定](../../../crates/zipzi-contract/src/model/glue_bindings.rs) 已有独立的轴 ID 和采样 ID，参数值和数组下标会变。建议在 EditorCore 引入以下视图类型，均不写入工程文件。

```text
编辑视图   TimeView(clip_id) | ParameterView(parameter_id, fixed_values, targets)
行来源     Motion(clip_id) | MappedMotion(slider_id, clip_id) | BindingSlice(binding_id)
横轴       Time(seconds, fps) | Parameter(id, min, max, precision, repeat)
键引用     Motion(existing_key_ref)
         | Form(binding_id, [(axis_id, sample_id)], field)
预览点     Preview(binding_id, coordinates, field)      仅供显示与创建
行能力     可改值 · 可移动坐标 · 可补键 · 可粘贴 · 可编辑曲线
```

- **读取**。按选中目标找到各自的绑定。只取该绑定实际依赖的固定轴，按 ID 对齐，按当前顺序访问底层数据。`Form` 身份使用规范化的 ID 对，网格重排后仍能定位原点。临时点无持久键 ID。`TimelineChannelId::Parameter` 当前表示主动作里的参数轨，不能再用它表示切片中的目标属性。
- **显示**。时间域沿用现有秒、帧和曲线控件。参数域把横向坐标换成参数实值，保留负数、非均匀采样和不同参数精度。绘制参数曲线时用绑定的真实采样结果。Mesh 顶点集显示形态键和画布编辑入口，标量才显示单值曲线。多目标不共享同一组键时，汇总行标记部分命中。
- **写入**。[Timeline 编辑入口](../../../crates/zipzi-editor-core/src/timeline/editing.rs) 根据来源分派。动作继续走原命令，形态交给 [SDK 绑定命令](../../../crates/zipzi-sdk/src/authoring/commands/bindings.rs)。首版可以共用选择、标尺、框选、定位、值编辑、预览与撤销框架。剪贴板格式、整列移动、插值策略由来源决定。
- **手势**。按下时捕获文档版本、目标、固定坐标、采样 ID 与字段。移动过程复用一个预览，不能每次都扩一次网格。释放时通过 Runtime 发布一个候选。取消、换文档、换轴、外部更新导致的版本过期都丢弃候选，不在新坐标上自动重放。连续预览只更新相关行、Pad 与画布。参见 [EditorCore 的会话所有权](../../../crates/zipzi-editor-core/README.md)与 [UI 性能要求](../../references/ui-performance.md)。

### 在插值位置打键

沿用活动轴样本的笛卡尔积，第一轴变化最快。普通绑定中的待分配轴没有 parameter ID，不参与组合。运行时先做[参数归一化](../../../crates/zipzi-core/src/evaluation/parameters.rs)，然后由 [select_prepared_with](../../../crates/zipzi-core/src/evaluation/selection.rs) 调用 [find_key_segment](../../../crates/zipzi-core/src/keyforms.rs)。编辑器不能把屏幕上四舍五入相同的两个值直接判为同一个键。

1. 在捕获的版本上按目标检查锁、可写性、精度、Repeat、选中的可写字段及采样域。对已吸附的坐标引用原 sample ID。处于参数合法范围但超出已采样区域时显示“扩展范围”，不把边界预览伪装成已存键。空绑定、未分配轴及缺少目标轴分别引导创建、指定参数或加轴。
2. 对每个绑定合并缺失坐标。原样本数为 `nᵢ`，每轴新增 `kᵢ` 个，新增形态总数为 `∏(nᵢ + kᵢ) − ∏nᵢ`。同一列只补一次。3×3 同时在 X、Y 插入一个内点时为 `9 → 12 → 16`。三个 Y 行并不代表三条私有的 X 曲线。
3. 在同一个 SDK Draft 中依次执行 [GridOperation::InsertSample](../../../crates/zipzi-core/src/model_validation/conversion/lattice.rs)。每次扩充一轴，用旧网格求出新点的全部字段，保留原点 ID。新点生成真实样本 ID。随后取新交点的完整形态，仅替换所选值，按原有校验发布。给已有位置重复打相同值应为空操作。
4. 重新读取并校验所有目标后一次提交。独立按 K、随后再手动修改是两次用户操作。自动打键触发的补齐和修改合为一次。为多选操作预检最终点数、每个中间网格、临时空间和可撤销历史的成本，不能先改一半再报错。超限时报告目标名、变化量及可减少的轴。

[当前转换限制](../../../crates/zipzi-core/src/model_validation/conversion/limits.rs)默认为 65,536 个组合、64 MiB 工作空间，单个普通绑定最多 16 个轴。它们是已有转换路径的限制。仅计算点数就能看出 3¹⁰ = 59,049，3¹¹ = 177,147。高顶点数的 Mesh 通常更早触及内存限制。运行时若有 d 个轴处于键间，最多访问 2ᵈ 个相邻点。投影按可见行、当前切片延迟取样，避免在每次拖动时生成整张网格或复制顶点数组。

### 曲线先解耦，再逐步开放

**先区分三个位置的曲线**。主动作上的控制曲线决定何时到达某个坐标。目标动作自己的曲线决定选中该时刻能得到什么。多维绑定的插值则决定联合坐标附近的形态。前两种继续使用各自已有的轨道能力。调慢眨眼节奏只需改第一条曲线，通常无需改绑定。

首版普通绑定保持现有分段多线性插值。对于连续标量，设所在单元内两个局部比例为 u、v，角点值为 A、B、C、D。

```text
下边 = lerp(A, B, u)        上边 = lerp(C, D, u)
值   = lerp(下边, 上边, v)
```

固定 Y 时可得到一条 X 曲线。先沿 Y 再沿 X 在实数意义上等价。运行时仍按原顺序运算，换轴只更换投影。几何、旋转、外观、缺省绘制顺序均用原类型的混合规则。附件、序列索引、事件等离散数据没有通用的双线性意义，保留在动作轨内。参考[规则网格插值](https://docs.scipy.org/doc/scipy/reference/generated/scipy.interpolate.RegularGridInterpolator.html)。

**后续曲线提案**。对于需要缓动的连续绑定，为“绑定 ID、轴 ID、相邻样本 ID 对”保存一条从 0 到 1 的单调权重曲线，用 `u′ = Eₓ(u)`、`v′ = Eᵧ(v)` 替换局部比例。默认线性。各平行切片共用该轴区间的权重，面板明确标注“影响此区间的所有行”。可复用贝塞尔手柄交互，横纵轴都显示归一化比例。限制横轴可求逆、权重单调、端点准确、无越界。暂不提供每个交点的任意切线、过冲或阶跃。参见 [W3C 缓动函数](https://www.w3.org/TR/css-easing-1/)。

共享权重的代价是同一轴的各行不能分别做快入、慢入。若日后确有独立切线需求，必须先定义网格单元内部的曲面、混合偏导和相邻单元的连续性。仅允许横纵两个视图各自保存任意曲线，会在同一坐标得到两个结果。验收时在单元内部取样，要求沿 X 和沿 Y 查看得到同一属性值。

**必须先解决插点保形**。设 `E(t) = t²`，两端为 0 和 1。在 0.5 插入值 0.25 后，若左右段各自照搬原缓动，0.75 的值会从 0.5625 变成 0.4375。应截取旧曲线在 [a,b] 的子段并重新归一化。

```text
E子段(s) = (E(a + (b − a)s) − E(a)) / (E(b) − E(a))
```

贝塞尔先从输入求曲线参数，再用 de Casteljau 切分并缩放控制点。权重差为零时原段为常量，写入相同的端值并采用线性权重。删除采样时只有可逆切分能自动还原，否则提示合并会改变曲线。

运行时选择、网格转换、编辑预览及导出必须使用同一权重定义。现有转换的 `selection` 自行计算线性比例，只改运行时会破坏插点保形。[PreparedEvaluation](../../../crates/zipzi-core/src/evaluation/prepared.rs) 还会把参数、顺序和键值位模式相同的轴合并为同一份采样计划。引入缓动后，缓存键必须包含权重曲线。用同一套坐标同时测线性和平方缓动，在区间中点应分别得到 0.5 和 0.25。旧工程保持原路径，新权重数据另做版本迁移。

## Spine Slider 的运行时契约

[官方 Slider 指南](https://esotericsoftware.com/spine-sliders)描述从动作新建、手动 Frame、骨骼来源、Loop、Additive 和 Mix。[约束顺序](https://esotericsoftware.com/spine-constraints)决定某个 Slider 能读到哪些变化。文件和播放细节以仓库固定的 [4.3 TypeScript 实现](https://github.com/EsotericSoftware/spine-runtimes/tree/b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c/spine-ts/spine-core/src)做可复现实测。原生 Parameter 来源是 Zipzi 扩展。

### 数据结构与通道

扩展 [ConstraintKind 和 ConstraintChannel](../../../crates/zipzi-contract/src/skeleton/constraints.rs)。下列字段是建议的逻辑结构。实现时沿用 `RigConstraint` 公共字段，避免双写两份权重或动作引用。

```text
RigConstraint.target       目标 MotionClip 的稳定 ID
RigConstraint.kind         Slider { source, loop, additive }
source                     Manual
                         | Bone { bone_id, property, local, from, to, scale, max }
                         | Parameter { parameter_id, input_start, input_end, time_start, time_end }
RigConstraint.setup        Time（秒）、Mix（权重）
主动作通道                  Constraint(slider_id, Time | Mix)
```

- `target` 的类型由约束种类决定。编译后分为骨骼、槽和动作三类索引。Slider 的 `bones` 允许为空。输出骨、槽、成员和通道从目标动作推导，不在文档中再保存一份列表。源骨负责提供输入，不能被误标为受控骨。
- Manual 使用 Time。Bone 与 Parameter 每次在约束位置重新算出时间。切到受驱动模式隐藏 Frame 打键，Mix 仍能打键。原生切换保留原手动轨并显示“未参与求值”，切回时恢复。Spine [更新记录](https://esotericsoftware.com/spine-changelog)提到设置骨骼时会删除 Frame 轨，因此带有休眠轨的导出需明确处理，禁止默默删除。
- 选中动作创建 Slider 时检查同一骨架、稳定身份、目标轨支持和歧义。原生新建默认 Mix = 0，防止一创建便改动全局设置姿势。提供显式“在当前动作启用”并写 Mix 键。**导入**采用文件默认值，JSON 缺省 Mix = 1。直接编辑目标动作时，可在当前视图临时隔离引用它的 Slider，避免自身效果重复叠加。隔离不写入工程，返回主动作恢复正常求值。
- 每个 Slider 引用一个动作。多个约束共享只读轨道数据，各自拥有来源、映射、时间和 Mix。首版仅允许已实现的骨骼动画载荷和静默事件。若目标含写 Parameter 的主动画轨，拒绝引用并指出轨道，避免出现“读参数 → 写回参数 → 再求绑定”的反馈。普通动作独立播放的能力不变。

### 一帧怎样计算

1. 确定当前帧的有效参数，包含当前主动作的参数键以及宿主采用的预览值。沿用现有优先级和 [normalize](../../../crates/zipzi-core/src/evaluation/parameters.rs)，绑定和参数驱动 Slider 共享同一帧的结果。不要在编译时冻结成默认值。
2. 按[原骨骼绑定](../../../crates/zipzi-core/src/evaluation/bones.rs)形成约束前的局部基姿势，应用主动作的骨骼、槽和约束键。已有 `pose.locals` 的入口由调用者完成这一步，[求值器](../../../crates/zipzi-core/src/evaluation/evaluator.rs)不得再叠加一次。其他 Mesh、Part 等仍按现有顺序求值。
3. 按约束顺序执行。轮到 Slider 时检查皮肤、源骨激活及 Mix。读取此刻已生效的骨骼局部或世界属性，或者手动时间、有效参数。对目标轨逐条取样并写入**当前姿势**，只动已命中的分量。不启动第二个播放器，不推进物理时钟，不发目标动作事件。
4. 刷新被改骨骼及其后代的世界变换，让后面的约束读到新值。后续支持控制其他约束的键时，只改当帧约束值。已经执行过的约束不回跑，不递归调用目标动作引用的 Slider。出现互相控制也按顺序各执行一次。
5. 把同一份求值后的骨骼、槽颜色、序列和其余通道交给后续阶段。设置姿势、播放、前后 seek、物理子步、SDK 帧观察和编辑器画布共享计算语义。物理由主播放器按现有历史重建，Slider 每个子步只做当前采样。

[Solver::compile](../../../crates/zipzi-core/src/skeleton/constraints.rs)目前把非 Path 的目标当骨骼并要求受控骨列表非空。[PreparedRig::solve](../../../crates/zipzi-core/src/skeleton/rig.rs)主要更新骨骼，槽通道仍可从输入读取。需要新增动作绑定分支和当前帧可写的通道缓存。无 Slider 时沿用原快路径。存在 Slider 时按实际写集合准备可复用的暂存区，避免每帧复制完整动作或顶点数组。

[EvaluationModel](../../../crates/zipzi-core/src/evaluation/model.rs) 目前只通过 `skeletal_motions()` 枚举载荷。增加按动作 ID 访问轨道、时长与来源标记的只读接口。将 [Animation 中的纯曲线与序列采样](../../../crates/zipzi-animation/src/skeletal.rs)提取到 Core 可调用的位置，保持 `zipzi-animation → zipzi-core` 的依赖方向。共用找键与插值，另外保留“首键前无写入”、通道掩码、设置值和混合方式。直接拿独立播放的完整姿势覆盖会丢掉先前约束的结果。

**容易遗漏的缓存路径**。当前 `RigPoseInput` 不携带普通参数值，`can_use_setup_worlds` 也不检查参数驱动。原生参数来源接入时，为求解输入提供按槽位索引的只读有效值，并把依赖加入 `world_parameters`、`bone_worlds_at` 和设置帧缓存判断。即使一个普通骨骼绑定也没有，单独拖动驱动 Slider 的参数仍须重算。首版可以对这类骨架禁用设置矩阵复用，待结果一致再按依赖优化。

### 时间、混合与边界

| 情形 | 实施规则与断言 |
| --- | --- |
| 手动 Frame | 内部单位为秒。键的时间属于主动作，键值属于目标动作。目标时长使用源动画时长，保留零源时长标记，不能用带末帧补偿的 `playback_period()`。控制曲线与目标曲线分别采样 |
| 骨骼驱动 | `t = to + (property − from) × scale`。属性为 `rotate / x / y / scaleX / scaleY / shearY`。默认世界空间，local 读取此时的局部值。保留 max 供编辑，运行时按映射系数计算。X/Y 要处理导入单位缩放 |
| Loop | 骨骼驱动在非循环时下界为 0，循环且时长为正时按官方顺序先加时长和有符号余数，再由动画应用取余。手动模式直接遵循动画的余数及首键前规则。不要对所有输入统一做归一化 |
| 负时间 | 设置 X=0，目标 0 秒为 10、1 秒为 20，输入 −0.25 秒。固定 runtime 实测手动 Loop 开关均为 0，骨骼输入关为 10、开为 17.5。与指南关于负帧的概括有差异，导入兼容测试按运行时区分 |
| 零时长 | 本地固定版本的骨骼循环可得到 NaN 时间，当前 [4.3 分支](https://github.com/EsotericSoftware/spine-runtimes/blob/4.3/spine-ts/spine-core/src/Slider.ts)已对零时长加保护。Zipzi 对零源时长采用有限的 0 秒静态采样，拒绝非有限文档值 |
| Mix 与 Additive | Mix = 0 跳过。有限超范围值导入时保留。设置 X=10，主动作已到 30，目标相对设置值 +4，Mix=0.5。普通结果为 22，加法为 32。负缩放、旋转、颜色分别按轨道规则验证，不对所有属性套用同一个加法公式 |
| 首键前与离散轨 | 首键前保留进入约束时的值。Sequence 到键、附件匹配且 Mix 非零时按轨道规则选帧，不设置 0.5 阈值。未设置的索引 −1 表示使用附件的设置帧。链接附件需更新实际共享时间线的槽 |

来源见 [Slider.update 与 sort](https://github.com/EsotericSoftware/spine-runtimes/blob/b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c/spine-ts/spine-core/src/Slider.ts)及 [Animation.apply 和各轨道实现](https://github.com/EsotericSoftware/spine-runtimes/blob/b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c/spine-ts/spine-core/src/Animation.ts)。

## 文件、引用与兼容

### Spine 4.3 的读写

**JSON**。先为所有动作名安排稳定 ID，再解析约束、`skins[].slider`、主动作的 `animations.<clip>.slider.<name>.time` 与 `mix`，最后绑定目标并在同一个 Builder 草稿内验证。JSON 的手动设置值 time 缺省为 0，Mix 为 1，Loop 和 Additive 为 false。两种控制轨的单个键缺省时间为 0，缺省值均为 **1**。骨骼模式的 from 和 to 默认 0，scale 默认 1。仅导入 setup 的低层入口遇到未提供的动作依赖返回明确错误。参见[官方 JSON 读取器](https://github.com/EsotericSoftware/spine-runtimes/blob/b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c/spine-ts/spine-core/src/SkeletonJson.ts)和 Zipzi 的[约束](../../../crates/zipzi-spine/src/constraints.rs)、[皮肤](../../../crates/zipzi-spine/src/regions.rs)、[动作](../../../crates/zipzi-spine/src/clips.rs)。

**二进制**。在 [4.3 专用分支](../../../crates/zipzi-spine/src/binary/v43.rs) 解码约束类型 4。flags 的 1、2、4 分别表示 skin、loop、additive。8 表示额外浮点值，nonessential 且有驱动骨时作 max，否则作 time。16 未置位时 Mix 为 0，置位后由 32 区分显式浮点值与 1。64 表示驱动骨，128 表示 local。校验属性序号和映射。皮肤与[控制轨](../../../crates/zipzi-spine/src/binary/animation.rs)使用全局约束索引，轨类型 0 为 time、1 为 mix。读完全部动画后，按约束顺序为每个 Slider 再读一个动作索引，按文件原顺序解析，再做流末尾校验。保留旧布局探测。参见[官方二进制读取器](https://github.com/EsotericSoftware/spine-runtimes/blob/b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c/spine-ts/spine-core/src/SkeletonBinary.ts)。

**错误边界**。坏索引、重名歧义、缺失动作、错误属性、未支持的目标轨道、坏值都要在发布前失败。错误包含约束名、目标动作、轨道路径和原因，例如 `rotation → rotation → attachments/…/deform`。只在目标动作实际含未支持轨时拒绝该引用。普通主动作继续使用现有能力。打开、粘贴、改键、换目标和 SDK 批处理走同一校验。

### 保存、删除和导出

| 路径 | 策略 |
| --- | --- |
| 原生保存 | 纯切片投影不需要升版。持久化 Slider 时按[当前工程版本](../../../crates/zipzi-project/src/codec/mod.rs)选下一个空闲版本，当前 v48，候选 v49。后续新增 Parameter 来源或曲线时，若前版已发布则另升版。同步契约、序列化、API 生成物和客户端 |
| 旧工程 | [现有解码](../../../crates/zipzi-project/src/codec/state_decode.rs)覆盖 v22–39、v41–48，v40 仍拒绝，保留 v25–37 旧骨骼附件记录的例外。旧版不得提前出现新约束、通道或权重曲线。回归包括打开、另存当前版本、再次打开 |
| 引用与缓存 | 改名保留 ID。删除被引用动作、源骨或参数先列出依赖，允许显式改绑或级联并合并撤销。复制时内部引用整体重映射，跨工程缺失依赖时禁止悬空。改键、换轨、改时长、皮肤或来源以及 Undo/Redo 都要使相应编译结果、设置姿势和受控项查询失效 |
| Spine 4.3 JSON | 仅对可表达的手动或骨骼来源导出。反查导出动作名，保留顺序、皮肤、映射、控制键和曲线。`4.2.43` 兼容路径有冲突时在[预检](../../../crates/zipzi-spine/src/export/preflight.rs)列出。目标轨不支持导出时同样阻断。另用简化样例做官方重读及导回测试 |
| 原生专有能力 | 参数驱动的动作引用、任意多维联动和新增缓动不能假定能直接写成 Spine 或 Cubism 数据。保留原工程，目标格式不支持时报告具体功能和对象。未来只对指定主动作、范围、帧率与误差明确的场景提供显式烘焙，说明会失去运行时独立控制能力 |

## 实施顺序和验收

先做下面两个小改动验证风险。其一，在单个绑定上只读投影 X、Y 切片，证明换轴不改文档。其二，用最小骨架让一条 Slider 同时改骨骼、颜色和序列，证明渲染与 SDK 都能读到结果。两项可独立开发。任一失败，优先修正对应的数据所有权，再铺开界面。

| 批次 | 可交付内容 | 合入条件 |
| --- | --- | --- |
| A1　参数投影 | [参数面板](../../../crates/zipzi-editor/src/panels/parameters.rs)、[Timeline](../../../crates/zipzi-editor/src/panels/timeline/mod.rs)与画布联动。先覆盖已有 Mesh 绑定，提供标量、形态键和只读曲线 | 两轴来回切换不改画面或历史。测试负值、非等距、重复端点、单样本、插值行、三轴固定两个坐标、缺失轴和多选部分命中 |
| A2　切片写入 | 复用[普通绑定编辑](../../../crates/zipzi-editor-core/src/authoring/ordinary_binding.rs)和[参数打键命令](../../../crates/zipzi-sdk/src/authoring/commands/parameter_keyforms.rs)。先完成 Mesh，再按字段开放 Bone、Warp、Rotation、Part。未接入的行只读 | 通过下文 3×3 用例。验证共享形态写时分离、投影过期、批量锁冲突、超限不改历史、取消及 Undo/Redo。只有通过相应测试的字段才开放写入 |
| B1　有序求值 | 契约、绑定、最小手动与骨骼驱动、JSON 导入。目标轨先覆盖骨骼平移、旋转、缩放、剪切，槽亮色与 Alpha，附件 Sequence，事件静默 | 对照首键、末键、循环边界、零时长、两种空间、六属性、父级反射、反向映射、Mix 0/0.25/1、加法、负缩放、阶跃及贝塞尔。让前置约束改源骨、后置约束读输出骨 |
| B2　Spine 首版 | 解码二进制、工程版本与缓存、Editor 和 SDK 正式入口、保存重开 | 下文两份 Diamond 原件均通过。另测切皮肤、源骨失活、合并单 Mesh Slot、默认设置、目标改键及 Undo。未实现的引用必须拒绝，禁止跳过后继续发布 |
| C　原生创作与参数驱动 | A2 与 B2 之后打通来源选择、目标跳转、映射、控制键、预览和引用管理。[约束属性](../../../crates/zipzi-editor-core/src/property/constraint.rs)与[编辑器入口](../../../crates/zipzi-editor/src/authoring/constraints.rs)共用 SDK 命令 | `AngleX = 15°` 同时得到鼻子二维姿势和 `ear-turn` 的 1.5 秒。验证投影改键写回源动作、反向映射、循环只读和共享引用。无主动作时仅改参数也要更新画布、SDK、命中和受控对象 |
| D　扩展兼容 | 手动及骨骼来源的 [4.3 JSON 导出](../../../crates/zipzi-spine/src/export/constraints.rs)可在 B2 后独立做。再逐组开放附件切换、Draw Order、Deform、暗色、其他约束与嵌套 Slider | 每组加入官方对照。附件切换影响后续 Path 和 Deform，区分加权与刚性几何。物理参数和 reset 单测。含暂缺的 [inherit 轨](spine-bone-inherit-timeline.md) 等待对应能力 |
| E　多维缓动 | 需要用户在绑定内部控制非线性时，再引入可选区间权重曲线 | 通过插点保形、轴重排、区间合并、近端点数值稳定、旧工程零变化以及不支持格式的导出预检 |

**持续交互验收**。从真实 Pad、Timeline、画布和属性入口分别覆盖开始、连续移动、释放、取消、失焦和一次撤销。连续移动时，候选、呈现结果和对应控件同步变化，未受影响投影的重建计数与整窗通知计数不得增长。无 Slider 工程保留原快路径。用相同资产、帧序列和构建配置对比改动前后的采样时间、分配数和缓存失效范围。首期不以单个样例推算完整开发周期。

## 验证记录

以下记录区分了既有能力、外部参考结果和新功能的验收目标。**本次只修改方案文档，Zipzi 当前仍不能导入 Slider。**

### 原生二维网格实验

用临时 Rust 探针连接本次构建的 `zipzi-sdk`、`zipzi-core` 和 `zipzi-project`。以[现有绑定测试夹具](../../../crates/zipzi-sdk/tests/binding_authoring.rs)创建矩形 Mesh，两个 Normal 参数范围都为 [−30,30]，轴键均为 [−30,0,30]。用 Mesh 的 opacity 代替示例中眼睛开合这个连续标量。除 `(30,30)` 为 0 外，其余八点为 1。本实验验证网格、提交与求值，没有运行尚未实现的切片 UI。

| 操作 | 观测结果 |
| --- | --- |
| 在同一 Draft 中对两轴分别执行 `InsertSample(15)`，只补点 | 9 → 16 个形态。`(15,15)` 为 0.75，`(7.5,15)` 为 0.875 |
| 补点前后，两个轴均以 1 为步长从 −30 到 30 调 `evaluate_frame` | 比较 61 × 61 = 3,721 个位置，opacity 最大绝对误差 2.3841858 × 10⁻⁷。该数值仅代表此例。精度吸附窗要单测 |
| 撤销。重新在同一 Draft 中补两轴，并按新 sample ID 定位交点，`set_mesh_keyform` 写入 0.25 后发布一次 | `(15,15)` 为 0.25，`(7.5,15)` 为 0.625，`(30,30)` 仍为 0 |
| 保存并重新读取 `.zipzi`，在原会话执行 Undo 和 Redo | 重开的绑定与保存前相等。一次 Undo 恢复原绑定，Redo 后交点为 0.25 |
| 独立数值实验，`t²` 在 0.5 切分，步长 0.001 | 1,001 个输入点中，直接复制缓动最大误差为 0.125，重映射子段最大误差为 0。只验证该函数，未验证任意贝塞尔的浮点实现 |

将前三项固化到 SDK 的 `binding_authoring::conversions`，然后在 EditorCore 加入同数据的 X/Y 互改、换轴不写、只改一个字段与批量回滚测试。手工新建与导入的普通绑定应得到相同结果。

### Spine Diamond 对照

本次重新构建并运行[生产导入探针](../../../crates/zipzi-project/examples/transfer_corpus_case.rs)。[官方 Diamond 4.3.75-beta](https://github.com/EsotericSoftware/spine-runtimes/tree/b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c/examples/diamond/export) 的 JSON 报 `UNSUPPORTED_SPINE_FEATURE · constraint rotation: slider`，二进制报 `UNSUPPORTED_SPINE_FEATURE · slider constraint`。只在临时 JSON 中移除 Slider 定义及其控制轨后，可以导入 30 个 Mesh、8 个动作。该副本导出仍报 `SPINE_ATTACHMENT_SEQUENCE`。因此用独立的骨骼小样例验证 Slider 导出，不能用删轨文件作为播放验收结果。

`rotation` 读取 `diamond-rotation-control` 的局部旋转。90° 约取 `rotation` 动作的 0.5 秒，360° 约为 2 秒。该动作有 2 条骨骼旋转、28 条槽 RGBA、13 条附件序列轨。只比骨骼矩阵会遗漏高光和贴图错误。

下表由 Node 24.12.0 加载固定版本 `b06b747d` 的官方 TypeScript runtime 重测。每行各从新的 Skeleton 和 AnimationState 开始，设置不循环的主动作，前进至该时刻，应用动画并更新世界变换。Mix 取约束 `rotation`，a 取骨骼 `middle-rotation` 世界矩阵，Alpha 取槽 `top-shine`，序列取 `shine/lower-side-2-shine`。连续量为 JSON 参考值，保留六位小数。

| 主动作 | 秒 | Mix | a | Alpha | 序列 JSON / skel |
| --- | ---: | ---: | ---: | ---: | ---: |
| idle-rotating | 0 | 1 | 0.928282 | 1 | 6 / 0 |
| idle-rotating | 0.25 | 1 | 0.659236 | 0.669630 | 0 / 0 |
| idle-rotating | 0.5 | 1 | −0.000047 | 0.200951 | 4 / 4 |
| idle-rotating | 1 | 1 | −0.929616 | 0 | 0 / 0 |
| disappear | 1/3 | 0.5 | −0.569030 | 0.289050 | 0 / 0 |
| idle-still | 0 | 0 | 1 | 1 | −1 / −1 |

**首帧 6 / 0 是可重复的格式差异。** 在最终取余前，两份输入的时间分别为 2 和 1.9999999999993385。提前转成 f32 会丢掉边界差异。保留驱动链必要精度，并从原输入逐段记录源骨值、映射值、余数和序列键索引，不能只在最后一步转 f64。按各自格式的官方结果验收，离散值逐项精确匹配，连续量首轮绝对容差 1e−4。覆盖从头播放、反向拖动、切换动作、保存重开及实际显示图像。正式发布前增加与目标正式版匹配的样例，固定 beta 样本不能证明所有 4.3 小版本都兼容。

### 复核入口

在仓库根目录运行。两份原件在实施前应在 import 阶段失败。实施后先核对 import 阶段的结果，该工具随后还会尝试导出。

```sh
probe_dir="$(mktemp -d)"
for ext in json skel; do
  cargo run --locked -p zipzi-project --example transfer_corpus_case -- spine \
    "third_party/spine-runtimes/examples/diamond/export/diamond-pro.$ext" "$probe_dir/$ext"
done
```

<details>
<summary>用本地官方 runtime 复算 Diamond 表格（Node 24+）</summary>

使用仓库内的[加载器](../../../crates/zipzi-spine/tests/support/spine_runtime.mjs)。输出依次为格式、主动作、秒、Mix、最终取余前的时间、a、Alpha、序列索引。

```sh
node --input-type=module <<'JS'
import fs from 'node:fs'
import os from 'node:os'
import {loadRuntime} from './crates/zipzi-spine/tests/support/spine_runtime.mjs'
const tmp = fs.mkdtempSync(os.tmpdir()+'/slider-check-')
const R = await loadRuntime(tmp)
const base='third_party/spine-runtimes/examples/diamond/export/diamond'
const read=ext=>fs.readFileSync(base+ext)
for (const ext of ['json','skel']) {
  const loader=new R.AtlasAttachmentLoader(new R.TextureAtlas(String(read('.atlas'))))
  const data=ext==='json'
    ? new R.SkeletonJson(loader).readSkeletonData(JSON.parse(read('-pro.json')))
    : new R.SkeletonBinary(loader).readSkeletonData(new Uint8Array(read('-pro.skel')))
  for(const [clip,t] of [['idle-rotating',0],['idle-rotating',.25],['idle-rotating',.5],['idle-rotating',1],['disappear',1/3],['idle-still',0]]) {
    const s=new R.Skeleton(data), a=new R.AnimationState(new R.AnimationStateData(data))
    a.setAnimation(0,clip,false)
    s.update(t); a.update(t); a.apply(s); s.updateWorldTransform(R.Physics.update)
    const p=s.findConstraint('rotation', R.Slider).appliedPose
    console.log(ext,clip,t,p.mix,p.time,s.findBone('middle-rotation').appliedPose.a,
      s.findSlot('top-shine').appliedPose.color.a,s.findSlot('shine/lower-side-2-shine').appliedPose.sequenceIndex)
  }
}
fs.rmSync(tmp,{recursive:true})
JS
```

</details>

本次执行了以下既有回归测试。按不重复用例统计，Core 选择 3、SDK 绑定 71、EditorCore 绑定 10、Timeline 98、工程兼容 26、Spine 工作流 19 加 4，共 **231 个通过**。最后一条需要本地官方 runtime、Node 24+、char000202 和xingdengbao 样本。这些测试覆盖已有行为。新增功能需要按上面的验收条件另写测试。

```sh
cargo test --locked -p zipzi-core --lib evaluation::selection::
cargo test --locked -p zipzi-sdk --test authoring binding_authoring::
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration ordinary_binding::
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration timeline::
cargo test --locked -p zipzi-project --test native_compatibility
cargo test --locked -p zipzi-project --test spine_workflows
cargo test --locked -p zipzi-project --test spine_workflows -- --ignored
```

实施时另增 `slider`、`parameter_slice` 两组专用用例。用自制小骨架和网格作为常规回归，Diamond 作为本地参考对照。以测试实际命中并执行新增断言为准。
