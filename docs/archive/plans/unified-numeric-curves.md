# 统一数值曲线的编辑与求值

核心重构及复审修复已实施，见[落地与复验](#落地与复验)和[复审验收](#复审验收)。基线为 `bb466a353`。接续[上一轮轨道存储与编辑重构](motion-track-authoring.md#实际落地)，直接调整未发布的 v53。

## 设计决策

**保留一种原生数值曲线 `Curve`，删除轨道级 `CurveSampling`。** 所有数值目标共用关键帧、区间编辑、编译和求值。新建骨骼旋转轨选择 Bézier 时，与同时间域下的参数轨使用相同的连续三次曲线。调用者无需选择 Standard 或 Spine。

曲线定义决定首键前是否输出，区间决定两个键之间如何插值，应用目标决定所需单位、混合方式和允许的编辑。导入时分别记录这些规则。同一条骨轨可以同时有原生 Bézier 和保留导入手柄的采样区间。

**首个验收用例选用混合轨道。** 在同一个动作中，给参数和骨骼旋转的第一段写入相同的键值、时间与手柄，骨轨第二段保留导入的手柄。两条轨道在第一段内任意时刻的混合前数值应当相同，第二段保留导入时的播放结果。只改第一段手柄、插键、撤销、保存重开，第二段的结果保持不变。Python、Editor 和游戏播放读到相同结果。

本轮不增加骨轨专用命令，不自动开放骨骼 Auto Smooth 或 Slot 颜色手柄。附件、排序、事件、Sequence、物理重置、Warp 和顶点变形保留各自的键类型。

## 为什么不能直接把 sampling 全改为 Standard

上轮已经将数值键统一到 [`FunctionDef::Curve`](../../../crates/zipzi-contract/src/function.rs)，并提供统一的 [`TrackData`](../../../crates/zipzi-contract/src/document/track_data.rs)。重构前，读取之后的投影、编译和编辑仍按轨道类型选择算法。

| 环节 | 重构前行为 | 本轮改动 |
| --- | --- | --- |
| [动作投影](../../../crates/zipzi-core/src/state/motion_source.rs) | 用 `sampling` 选择普通轨或 [`ScalarTrack`](../../../crates/zipzi-core/src/state/motion_timelines.rs)，重新组装区间 | 给全部数值轨提供同一种视图，按绑定生成目标索引 |
| [图调度](../../../crates/zipzi-core/src/function/schedule.rs)与[单次求值](../../../crates/zipzi-core/src/function/program.rs) | `is_spine()` 同时影响单位推导、编译和首键前行为 | 单位由签名与应用校验，缺值由曲线返回 |
| [播放脚本](../../../crates/zipzi-eval/src/function.rs)与[骨骼播放计划](../../../crates/zipzi-eval/src/model/scalars.rs) | 数值走 `Operator::Curve`、`Operator::Timeline` 或独立的骨骼折线采样 | 数值只编译成 `CompiledCurve`，保留目标预绑定和按需采样 |
| [SDK 编辑](../../../crates/zipzi-sdk/src/motion_curve.rs)与 [Python 构造器](../../../crates/zipzi-python/client/python/zipzi/animation/_edit.py) | 同一个工作区仍按两种视图改键。Python 的 `spine` 开关还控制插值、淡化和绑定 | 按区间执行算法，按目标选择创建默认值和检查编辑能力 |

### 相同手柄可以得到两个帧间值

取端点 `(0, 0)`、`(1, 1)` 和手柄 `(1/3, 0)`、`(2/3, 1)`。此时横坐标等于参数，纵坐标为 `3u² − 2u³`。现有[回归用例](../../../crates/zipzi-eval/tests/curve_semantics.rs)给出以下结果。

| 时间 | 连续三次曲线 | 取十段折线 |
| ---: | ---: | ---: |
| 0.25 | 0.15625 | 0.16 |
| 0.50 | 0.5 | 0.5 |
| 0.75 | 0.84375 | 0.84 |

在 0.25 秒，折线取相邻点 0.104 和 0.216 的中值。旋转跨度为 100° 时，这一刻相差 0.375°。只测试端点和中点会漏掉差异。把手柄原样复制给连续曲线会改变播放，把折线展开成可见关键帧又会改变编辑身份并丢掉手柄。

### 首键前的缺值会影响混合

假设底层 Slot Alpha 为 0.7，上层以完整权重写绝对值，首键在 1 秒，值为 0.2，后接线性区间。0.5 秒时，`Inactive` 让下层的 0.7 继续生效。按首段求值则会提前写入 0.2。写零或写初始姿势都会覆盖下层。这个选择与手柄和目标单位无关。

## 数据模型

沿用现有 `MotionKey`、`MotionSegment` 和 `MotionCurve`。下图省略与本次改动无关的字段。图定义拥有端口和共享身份，直属轨道查询返回使用方的局部键 ID。

```text
FunctionDef::Curve { input_id, output_id, signature?, before_first, initial, segments }
TrackContent::Numeric { before_first, initial, segments }

BeforeFirst = Evaluate | Inactive
MotionSegment = { end: MotionKey, curve: MotionCurve, frame_step }
MotionCurve = Linear | Stepped | InverseStepped | AutoSmooth
            | Bezier { control1, control2, preset? }
            | Sampled { interior, stepped }
            | UniformCubic { control1, control2 }
```

- **首键前**。`Evaluate` 沿用首段规则，单键或首段为折线时返回首值。反向阶跃可能输出下一键，不能统一钳制到首值。`Inactive` 返回无贡献。创建时显式写入，换绑和重开都不重算。共享定义的所有调用读取同一策略，局部修改沿用现有独立化规则。
- **原生 Bézier**。普通时间域解 `x(u) = t` 后取 `y(u)`。保留 [motion3 受限时间域](../../../crates/zipzi-eval/src/motion.rs)的线性参数映射、既有非单调求根、预设和 Frame Step。调用提供 FPS 和受限模式。采样折线不受受限模式影响。
- **有手柄的折线**。`UniformCubic` 只存手柄，固定十等分。Spine 导入后，按参数顺序计算九个内部点，沿用[现有精度与运算顺序](../../../crates/zipzi-contract/src/skeleton/animation.rs)。编译时生成一次，文件不存派生点。解码时先校验长度与预算。
- **无手柄的折线**。`Sampled` 保存有序内部点和阶跃标志。保留任意合法点数、时间回折和阶跃附带的原始点。允许空内部点表示一条边，用于保留原 Spine 线性区间的 `f32` 插值顺序。原生 `Linear` 沿用现有较高精度的中间计算。`Sampled` 与 `UniformCubic` 都编译为同一种折线区间，内部点没有键 ID。

第一段为 `Bezier`、第二段为 `UniformCubic` 时，两段共用时间查找函数。核心层依据当前区间和时间域决定插值算法，不用 `before_first`、`skeletal_binding` 或目标类别代替旧开关。

### 目标与图

1. 保留 `MotionSource.tracks`、`MotionClip.tracks` 和 `track_properties`。继续按调用、导出和应用关系识别直属轨，保持执行顺序、显示顺序、共享定义和局部键别名。独立映射、嵌套调用和时间重映射不自动成为直属轨。
2. 有 `signature` 的独立函数按签名确定输入域和输出单位。动作曲线从调用取得时间域，沿嵌套导出解析实际应用。按现有通道契约校验输出单位，保留控制量和未绑定输出原有语义。共享定义收到不兼容的单位要求时，在发布前报告 `INCOMPATIBLE_FUNCTION_TARGET`。不允许最后一个应用覆盖前面的推导。
3. `Application` 和 `TrackBinding` 决定绝对值、偏移或因子。骨骼旋转按角度偏移，缩放按倍数，Slot 颜色保留钳制，离散约束保留取值限制。目标有效性、重复绑定、淡化、扩展和锁在应用层检查。具名空骨骼绑定仍可存在。
4. [`MotionClipView`](../../../crates/zipzi-contract/src/document/motion.rs) 的属性轨和骨骼通道按绑定分别索引，两者共享数值区间格式。[轨道视图](../../../crates/zipzi-contract/src/document/motion_tracks.rs)将 `Curve` 和 `Scalar` 合为 `Numeric`。按目标查询可存索引或借用定义，禁止复制键数组再转换写回。删除数值轨的 `ScalarTrack`、`scalar_playback()` 和双向区间转换。
5. [`DeformKey.interpolation`](../../../crates/zipzi-contract/src/skeleton/animation.rs) 改用不带轨道身份的 `NumericCurve`，复用区间编译和采样。保留原有稀疏顶点载荷，不为进度点分配可编辑的轨道或键 ID。已移除内部 `ScalarCurve` 和 `ScalarSegment`。

## 求值与编辑

```text
数值定义 + 调用时间域 → CompiledCurve
                     → sample(time) → Some(value) → 目标应用与混合
                                    → None        → 跳过本次贡献
```

[现有连续求值器](../../../crates/zipzi-eval/src/motion.rs)增加首键策略及折线区间。自动平滑仍按连续组编译。折线点集中存放，区间只记录范围，避免普通段为每段样本单独分配。编译缓存区分定义内容、首键策略和实际影响编译的时间域。替换手柄、段类型或 FPS 后不能复用过期结果。

1. 用未经帧步进量化的时间判断首键前策略，再查找第一个结束时间大于当前时间的区间。恰好命中键时使用从该键开始的区间，末键后持有末值。合法历史同刻键按源顺序保留，命中时取最后一个，不能合并掉前一区间的终点。零时长区间不参与除法或切线计算。
2. 在选中区间内执行 Frame Step 和插值。折线沿原始顺序使用第一条抵达当前时刻的正向边，保留[回折和阶跃语义](../../../crates/zipzi-eval/src/curve.rs)。基础曲线预览与保形插键可以跳过 Frame Step，仍共用端点归属规则。
3. 单次 Function 查询把缺值映射成 `SampleValue::Inactive`，脚本依赖传播缺值，预绑定目标跳过写入。复用上一帧工作区时清掉过期输出。保留 `ScalarPlan` 的目标索引、写入顺序与观察序号，去掉其独立采样实现。Editor 曲线图、SDK 观察、完整播放和游戏包使用同一个内核。

### 写入规则

沿用 `CommandMotionTracks`、`TrackChange`、`CurveWorkspace` 和 Draft 的原子提交。点编辑、整轨替换和 Editor 预览共用[准入检查](../../../crates/zipzi-sdk/src/motion_curve/admission.rs)与[区间能力](../../../crates/zipzi-sdk/src/motion_curve/intervals.rs)。按目标、当前区间和请求的操作分别判断，去掉以 `BoneBezier` 区分算法的路径。

| 操作 | 规则 |
| --- | --- |
| 新建 | 高层参数和 Mesh 外观轨默认 Auto Smooth，骨骼与 Slot 默认线性，离散约束阶跃。参数、模型和 Mesh 外观默认 `Evaluate`，骨骼、Slot 和约束默认 `Inactive`。显式新建 Bézier 一律为连续曲线 |
| 改手柄 | 连续段使用通用手柄算法。导入的有手柄折线在允许编辑时保留等分数，重新生成采样。显式改为原生 Bézier 才切换算法，保留手柄并提示可能改变帧间值。无手柄折线不自动拟合 |
| 保形插键 | 连续 Bézier 走[现有细分与误差检查](../../../crates/zipzi-core/src/curve/editing.rs)。单调折线按实际边切为两段 `Sampled`，只新增一个可见键。禁止两侧各自重新十等分。回折或精度不足时拒绝无法保证保形的操作 |
| 改时、粘贴、删除 | 同步变换受影响的手柄或内部点。已有同刻组允许整体移动，拒绝新增碰撞。按键 ID 和相邻端点识别改动，检查相邻段、自动平滑组、共享与锁。删末键保留其他轨和具名绑定 |
| 混合批次 | Slot 颜色仍允许写键，手动插值只读。连续约束仍仅开放线性和阶跃。多轨编辑取各操作的能力交集。未改的导入段能原样读回再写入，禁止借整轨替换绕过点编辑限制 |

Python 去掉 `_curve_track(..., spine=...)`。由构造目标选择创建默认值，依据绑定确定是否需要 `skeletal_binding`。保留 `parameter()`、`bone()`、`slot_color()` 和 `Edit.replace_tracks()`。低层查询完整返回 `before_first` 与区间来源，生成类型移除 `CurveSampling`。更新 [SDK 指南](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md)、动画示例和生成参考，同步 Local、Connected 与 Editor 宿主。

## 格式边界

| 边界 | 读写策略 |
| --- | --- |
| 已发布的 `.zipzi` v22、v23、v24、v47、v48 | 在[历史解码入口](../../../crates/zipzi-project/src/codec/state_decode.rs)按原布局读取。按旧语义直接构造首键策略和区间，保留原始控制点或真实折线、同刻顺序及键 ID。历史字段仅由文件适配器认识 |
| 未发布的 v53 | 只写一种布局，数值定义必须有 `before_first`，拒绝旧 `sampling` 和冲突来源。同步重建[当前样例](../../../fixtures/function/)，不改已发布样例，不增加开发版 v53 迁移器。其他对象如 Table 的 `sampling` 不受影响 |
| Spine 导入、原样导出 | 导入手柄转为 `UniformCubic`。保留对应播放规则的区间优先导出原手柄，已有点列沿用可表达的线性展开。验证颜色、约束共用时间网格及同刻键，不能自行排序修复回折 |
| 原生连续曲线导出 Spine | 建议沿用[严格导出与显式烘焙](../../../crates/zipzi-spine/README.md)两种策略。严格模式对目标无法等价表示的区间报告动作、轨道和时间范围。选择烘焙后按现有策略采样并检查端点和帧间误差。预检与发布使用相同判断，不静默切换 |
| motion3 | 保留源时间范围、受限时间、扩展和[内容指纹](../../../crates/zipzi-project/src/motion.rs)。不把新增内部字段混入旧指纹。未编辑的源文件仍能往返 |
| 游戏模型包 | 同步 [播放操作](../../../crates/zipzi-contract/src/function/playback.rs)与[包编解码](../../../crates/zipzi-rust/src/wire.rs)。核对已有包的版本与模式签名，受支持旧包在读取边界转入通用曲线。改变二进制布局时显式区分格式，避免同一签名解释成不同结构 |

同步更新[原生格式说明](../../../crates/zipzi-project/FORMAT.md)、[解码预算](../../../crates/zipzi-project/src/archive/decode_workspace.rs)和[常驻数据计费](../../../crates/zipzi-core/src/state/cost.rs)。移除双份投影的估算，补计折线展开和编译缓存。共享定义按实际引用计费，先检查点数、溢出与资源上限再分配。

## 实施顺序与验收

按以下边界分阶段提交。每次改接口都同步更新调用方及对应测试。只在第 3 步切换一次 v53。

| 阶段 | 提交内容 | 验收重点 |
| --- | --- | --- |
| 1. 固定基线 | 补齐独立参考值、混合动作、文件往返和性能用例 | 连续与折线的四分点、首键前分层、同刻组、回折、受限时间、变形进度。参考值独立于新求值器 |
| 2. 统一求值 | 先从现有输入编译到同一种 `CompiledCurve`。改 Function、预绑定计划、预览和脚本执行，移除重复的查找与采样 | 既有文件及脚本行为不变。本阶段只读写现行契约。覆盖跨帧缺值、共享缓存失效和无分配热路径 |
| 3. 切换契约和存储 | 同步 Contract、Core、v53、历史读取、导入导出、游戏包、SDK、Python 生成物和 Editor。数值视图合并，删除 `CurveSampling` 及原有分流 | 原生和导入区间可混排。逐版本执行打开、保存 v53、重开、再保存重开。核对图关系、别名、键、顺序、外部资源、单位和帧间采样 |
| 4. 合并编辑算法 | 收拢插键、手柄、改时、整轨准入、能力查询和界面。更新 SDK 文档和实际示例 | 参数与骨骼同手柄同结果。混合批次遇到锁、非法插值或共享冲突时零发布。成功提交、Undo、Redo 各一步。预览拖动、释放和取消结果一致 |
| 5. 跨端复验 | 在同机同构建配置下复测基线与最终提交，记录差异和已知限制 | 分开报告导入保真、原生曲线精度、编辑吞吐、播放代价与内存，不能用命令数代表求值开销 |

### 测试入口

以下为实施时的起始检查。扩充[曲线语义测试](../../../crates/zipzi-eval/tests/curve_semantics.rs)、[骨轨与导入编辑测试](../../../crates/zipzi-sdk/tests/spine_fk.rs)和 [Python 混合轨道用例](../../../crates/zipzi-python/tests/motion_track_cases.py)。历史兼容样例对齐原始输出，新建原生曲线用独立数学参考值。缺值、ID、顺序和原始手柄逐项精确比较，数值使用对应算法已有的精度约束。

```sh
cargo test --locked -p zipzi-eval --test curve_semantics
cargo test --locked -p zipzi-sdk --test authoring -- spine_fk::
cargo test --locked -p zipzi-project --test native_compatibility --test function_native --test function_playback
cargo test --locked -p zipzi-spine
cargo test --locked -p zipzi-rust --all-features --test playback
cargo test --locked -p zipzi-contract
uv run --locked python tools/test_tools.py -p test_python_codegen.py
./tools/test-sdk.sh python
./tools/test-sdk.sh python-connected
./tools/test-editor.sh ui headless_tests::ui_performance
```

### 性能对比

- **编辑**。扩展[上轮脚本](../../../tools/benchmarks/motion-track-authoring.py)，Local 和 Connected 分开。分别使用 15 轨和 60 轨，每轨 41 键，手柄场景每轨 40 段、80 个手柄。测量参数、骨骼、Slot 的新建耗时，再测逐手柄、整轨替换和混合写入。记录构造、提交及发布耗时、命令数、字节数和进程峰值。
- **播放**。同一个 60 轨动作分别测连续 Bézier、保留手柄的十段折线、已有点列和混合区间。分开测首次编译、重复采样、单轨修改后重编译、缓存命中与常驻字节。覆盖顺序播放、随机跳时、帧间采样及首键前跳过。基线与新实现先对照相同数学语义，再单列新建骨轨从折线改用连续求根的成本。
- **复现**。记录两个提交、构建模式、机器和样例。预热后交替测量，至少三轮，报告中位数和波动，逐帧场景另列 P95。读回、结果校验与 Undo 放在计时外。高层创建与整轨写入在预算内仍各用一条命令，播放热路径不得逐帧重新展开手柄。

## 落地与复验

| 提交 | 主要变化 |
| --- | --- |
| `cb97bf72d` | 固定连续曲线、导入手柄、同刻键和回折的数学基线 |
| `7f43aea5a` | 用 `CompiledCurve` 统一函数调用和骨骼计划的插值执行 |
| `9d1a26a70` | 切换 v53、播放脚本、导入导出和 Python 生成契约 |
| `52cb4671c` | 统一数值视图，编辑投影共享区间数组，收拢连续手柄编辑与细分 |
| `a2c8c1d19` | 保留单边插值精度，补齐首键前显示、Spine 导出及游戏包样本，扩展性能测试 |
| `447405808` | 将历史区间的 JSON 转换限于 v47 和 v48，v53 和 SDK 的变形进度统一使用数值区间 |
| `cdd81b856` | 新增 Local 与 Connected 的同手柄采样、首键策略、撤销、变形进度往返测试，增加混合写入基准 |

### 实际边界

- 数值定义只在函数图持久化。查询返回 `MotionTrackKind.NUMERIC`，通过 `track.curve_target` 或 `track.channel` 判断绑定。内部 `NumericBinding` 仍区分属性投影与带目标索引的 `BoundChannel`，方便保留淡化、锁、离散约束与混合规则。二者使用相同的 `MotionSegment`，并按需共享定义中的数组。
- 直接在 `MotionCurve` 上定义两种折线来源，省去嵌套的 `SampleSource` 和只允许取 10 的字段。导入手柄仍按原顺序展开，改手柄保留插值规则。明确选择 Bézier 才转换为连续曲线。SDK 用整轨替换批量写入，无骨轨专用命令。
- `LegacyInterval` 用于旧文件读取和 Spine 导入。变形进度使用同一套区间类型，端点 ID 为空字符串，不占用可编辑键的身份。已发布的 .zipzi 文档从 v22、v23、v24、v47、v48 直接读入当前布局。未发布的 v53 仅保留当前格式。实验性 .zzr 需要匹配的导出器和播放器，旧包需从源工程重新导出。
- Spine 严格导出拒绝原生连续三次段。显式烘焙保留原端点，按动作帧率补线性键，并对直接绑定的连续标量和变形进度检查帧间误差。具体阈值及限制见 [Spine 导出说明](../../../crates/zipzi-spine/README.md)。

### 首轮验证结果

- 主回归覆盖 Contract、Core、Eval、Project、SDK 与 Spine，1,174 项通过。修正变形进度的文件转换后，再跑项目相关测试，200 项通过，包含所有支持版本的两次保存和重开。
- 动画测试 88 项、Spine 测试 43 项、独立游戏及播放测试 43 项通过。编辑器 `headless_tests::ui_performance` 通过 187 项。各套件标记忽略的测试未计入。未测原生窗口帧率。
- `./tools/test-sdk.sh python` 和 `./tools/test-sdk.sh python-connected` 均通过。参数与骨骼同一手柄在 1/4、3/4 处分别得到 0.15625 和 0.84375。十等分参考值分别为 0.16 和 0.84。

### 首轮编辑实测

Apple M4，CPython 3.14，开发构建。编辑基线 `cb97bf72d`，复测 `cdd81b856`。运行 `./tools/dev-python tools/benchmarks/motion-track-authoring.py --mixed`，Connected 另加 `--host target/debug/examples/local_host_fixture`。每轨 41 键，40 段，手柄场景每段两只手柄。预热后取三次中位数。计时包括草稿提交与发布，构造、读回验证和撤销在计时外。基线与本次分时测量，不能将小幅波动归因于重构。

下表单位为毫秒，按基线 → 本次中位数（本次最小值–最大值）列出。混合新建按相同比例交错写入参数、骨骼旋转和 Slot Alpha，旧版未测。

| 轨数 | 操作 | 命令数 | Local | Connected |
| ---: | --- | ---: | ---: | ---: |
| 15 | 新建参数 | 1 | 8.02 → 8.01 (7.82–8.83) | 19.60 → 19.08 (17.93–22.21) |
| 15 | 新建骨骼 | 1 | 9.23 → 8.04 (7.69–8.13) | 20.12 → 19.92 (19.58–20.88) |
| 15 | 新建 Slot | 1 | 8.94 → 7.53 (7.45–8.03) | 19.94 → 20.00 (18.47–20.10) |
| 15 | 逐手柄调整 | 1215 | 26.66 → 21.58 (21.04–22.61) | 57.28 → 54.75 (48.97–58.93) |
| 15 | 整轨替换 | 1 | 10.69 → 10.32 (10.10–10.38) | 26.14 → 25.19 (22.40–25.43) |
| 15 | 高层 replace_tracks | 1 | 15.22 → 21.13 (14.94–25.67) | 32.86 → 33.21 (29.86–40.92) |
| 15 | 混合新建 | 1 | — → 7.79 (7.34–7.93) | — → 18.83 (18.80–18.86) |
| 60 | 新建参数 | 1 | 28.12 → 25.96 (25.79–26.06) | 54.83 → 53.11 (52.19–53.31) |
| 60 | 新建骨骼 | 1 | 28.64 → 25.93 (24.89–30.41) | 53.41 → 50.69 (50.38–54.05) |
| 60 | 新建 Slot | 1 | 28.25 → 25.88 (25.53–26.04) | 67.81 → 50.49 (49.91–51.32) |
| 60 | 逐手柄调整 | 4860 | 99.99 → 103.14 (95.48–103.77) | 235.48 → 194.33 (189.04–203.04) |
| 60 | 整轨替换 | 1 | 45.02 → 46.98 (42.05–56.60) | 92.14 → 80.09 (79.83–81.75) |
| 60 | 高层 replace_tracks | 1 | 66.00 → 63.78 (59.64–76.97) | 109.75 → 102.08 (100.75–109.18) |
| 60 | 混合新建 | 1 | — → 26.15 (26.13–26.52) | — → 51.32 (50.13–51.88) |

60 轨逐手柄需 60 批，紧凑 JSON 命令共 1,689,420 字节。整轨写入只用一批，命令共 715,366 字节。Local 客户端峰值 RSS 从 118.7 变为 113.7 MiB，Connected 客户端/宿主峰值从 60.6/77.2 变为 65.5/81.0 MiB。新测量含混合场景，进程峰值不能单独衡量曲线缓存。

60 轨整轨替换在 Local 上比基线多 1.96 ms，Connected 少 12.05 ms。高层 `replace_tracks` 的 15 轨 Local 中位数上升了 5.91 ms，三次样本跨度较大。批量写入减少了命令和数据量，不能据此推断所有编辑路径都会提速。

### 首轮播放实测

Release 构建，`cb97bf72d` 和 `a2c8c1d19` 的 `dense_curve_sampling_cost` 交替运行七轮。每轮预热一次，取七次中位数。60 轨连续 Bézier 共 288,000 次采样的轮间中位数从 9.86 ms（9.75–10.45）变为 9.78 ms（9.60–25.12）。此项只测连续求值，不含图调度、混合与渲染。

以下为 `a2c8c1d19` 版本的 `interval_sampling_cost`，仅测当时的实现。60 轨 × 40 段，4,800 帧，首键在 0.1 秒，含跳过首键前贡献。跳时按互质步长 317 遍历 480 个采样时刻。编译列为全部 60 轨，重编列为改动一个键后仅重编所在轨。每帧 P95 针对整组 60 轨，采样总耗时不含计时结果排序。

| 区间 | 编译 µs | 重编 µs | 顺序 ms | 顺序 P95 µs | 跳时 ms | 跳时 P95 µs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 连续 Bézier | 7.71 | 0.25 | 10.22 | 2.62 | 9.95 | 2.62 |
| 十等分手柄 | 62.71 | 1.08 | 6.45 | 1.71 | 6.99 | 1.92 |
| 显式点列 | 46.92 | 0.96 | 6.35 | 1.71 | 6.91 | 1.88 |
| 混合 | 40.62 | 0.88 | 8.53 | 2.79 | 9.08 | 2.88 |

复现命令为 `cargo test --release --locked -p zipzi-eval --test curve_semantics -- --ignored --nocapture --test-threads=1`。旧版微基准直接复用编译对象。复审后同名测试改为通过真实绑定缓存采样，见[性能复测](#性能复测)。

## 复审验收

| 检查项 | 实现与回归 |
| --- | --- |
| 受限时间、首键激活 | `8a05399e5`、`49364ac84` 将调用时的受限模式传给骨骼播放、手柄、插键、FK 和时间线。SDK 以独立三次多项式核对细分前后的旋转值，首键前 30° 加 5° 得到 35°，并核对撤销与重做。 |
| 单位 | `5f14c0553` 沿嵌套输出追到定义，拒绝同一无签名曲线同时绑定角度和不透明度，交换应用顺序仍然拒绝。 |
| 格式边界 | `3f9019b1b` 在 motion3 预检与发布时拒绝无法表达的延迟激活。`6443e4538`、`91704684b` 覆盖 Spine 受限标量和源变形进度。严格导出定位到动作、轨道和区间，烘焙后重新导入三角网格，按 24 FPS 在 97 个时刻核对首顶点偏移。 |
| 统一求值与缓存 | `fce1bceff`、`54ce6bd38`、`044bc37c9` 预编译变形进度，绑定时复用未改的轨道。只有 Frame Step 依赖 FPS 的定义按不同帧率分别编译。计费包含展开点、区间索引和帧步进，解码预估与历史记录对共享缓存去重。 |
| 导入手柄转换 | `1391af1ae`、`2093604d9` 区分折线与连续段，混合选择保留转换提示。Editor 显式转换保留两只手柄，四分点由 0.16 变为 0.15625，撤销恢复 0.16。首段插键、撤销、重做及重开后，第二段导入手柄和 1.16、1.84 两个采样值保持不变。 |
| 跨端混合轨 | `49364ac84` 中的 Python 用例在同一动作创建参数和骨骼轨，只修改首段手柄并在中点插键。校验第二段的端点身份和导入手柄，撤销、重做及重开后再采样。`91704684b` 单独从游戏包字节加载，以非顺序跳时验证两种区间和激活策略。 |

本次保留 `5e782bd99` 已独立提交的导入 Sequence 只读规则。它属于帧动画编辑权限，不参与数值区间选择。没有新增文件版本或开发版迁移器。

### 复验范围

| 入口 | 通过项 | 重点 |
| --- | ---: | --- |
| Eval 库及曲线语义 | 30 | 键归属、同刻、回折、浮点顺序、预估容量与实际缓冲区。另跑两个 Release 基准。 |
| Core 库及分配计数 | 177 | 单位、共享定义、帧率与激活失效。[缓存命中和跳时](../../../crates/zipzi-core/tests/evaluation_workspace_tests.rs)在混合曲线与变形工作区预热后新增堆分配为零。 |
| Contract 和 Python 生成检查 | 29 + 18 | 契约、生成物及参考文档一致性。 |
| Animation、Spine、独立游戏包 | 88 + 44 + 34 | 播放、预览、显式烘焙、二进制重载。 |
| SDK 曲线单测、骨骼集成 | 29 + 15 | 编辑、回滚、限制与导入。 |
| Project 兼容、函数、播放、motion3 和预算 | 141 | v22、v23、v24、v47、v48 各自升级并两次保存重开，v53 唯一布局，资源、身份和采样检查。 |
| Editor | 187 + 185 + 5 + 1 | 无窗口 UI 性能、时间线集成、绘图和反向重映射。没有测原生窗口帧率。 |
| Python SDK | 304 + 1 | Local 与 Connected 主套件和原生扩展发布检查。 |
| 安装版 Connected | 166 + 15 | 安装包、宿主发现和会话绑定。与编译并行的首次运行有一项 PSD 扩图超时，停止并行编译后按原超时设置完整复跑通过。 |

以上按测试入口分别计数，不计忽略项，不合并不同入口下重复执行的用例。`9c60e12d7` 追加了计费与热路径断言。复现零分配测试可运行 `cargo test --locked -p zipzi-core --test evaluation_workspace_tests mixed_curves`。

### 性能复测

[同机交替测量记录](unified-numeric-curves-benchmarks.md)列出基线 `cb97bf72d` 与修复版 `daf5c15c0` 的命令、样例、耗时分布和内存。后续提交仅更新测试和文档。播放交替测三轮，编辑交替测七轮。

- **导入折线**。60 轨十等分手柄只改一轨，整组重绑从 100.17 µs 降至 2.58 µs，编译数据从 271,712 B 降至 269,792 B。4,800 帧顺序采样从 3.43 ms 增至 3.51 ms，跳时从 3.70 ms 增至 4.76 ms。显式点列跳时也有增加，从 3.65 ms 增至 4.80 ms。
- **原生骨轨**。同一组手柄按连续曲线求根，顺序采样耗时 9.35 ms，约为修复版十等分折线的 2.66 倍。连续曲线保留三次多项式的帧间值，省去预展开点列，编译数据占 73,952 B。
- **编辑**。60 轨高层新建与整轨替换各用一条命令。高层 `replace_tracks` 应用及发布的中位数在 Local 从 58.17 ms 变为 57.76 ms，在 Connected 从 99.79 ms 变为 99.63 ms。Connected 混合新建从 51.59 ms 变为 53.39 ms，两版七轮的波动范围重叠。
