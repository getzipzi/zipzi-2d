# Function v3.1 · 输出依赖与播放求值

2026-12-16 · [审查与实测](#审查与实测) · 基于 [Function v3](function-v3.md) 阶段 8 · 共用原生工程 v53，沿用 v3 的播放顺序

**选中一个输出，能提前知道给定输入能否直接采样。播放时只做这一帧需要的计算，打开来源面板仍能解释屏幕上这一帧。** 先修复会话判断，再减少普通播放为构造查询结果付出的成本。两项工作分别验收，性能改动可以单独撤回。

[最小反例](#最小反例) · [交付顺序](#交付顺序) · [输出需要什么](#输出需要什么) · [组合与执行位置](#组合与执行位置) · [播放成本](#播放成本) · [求值工作区](#求值工作区) · [验收与回退](#验收与回退) · [首个回归用例](#首个回归用例)

## 最小反例

在内存中构造一个没有外部输入的组合 `root`。`blink` 是自动眨眼发生器，`product` 将发生器的输出与 0.8 相乘，`plain` 独立返回 0.8。三个调用各导出一个 `value`，根输出用调用名区分。

```text
AutoEyeBlink(STANDARD) ─┬─────────────────────→ blink
                        └─ effect ─┐
                        base=0.8 ──┴─ EyeBlink → product
Constant(Control, 0.8) ────────────────────────→ plain
```

在 v3 阶段 7b（`3b6c7483d`）用 `FunctionProgram::compile` 直接编译成功。逐个请求输出，得到下表。这个用例验证 Core 的公共采样接口。它没有经过编辑器接线、文档发布或原生文件读取，不能据此推断现有工程里能创建这种组合。

| 请求 | 实测 `requires_session` | 实测 `sample_outputs` | v3.1 预期 |
| --- | --- | --- | --- |
| `blink` | `true` | `FUNCTION_SESSION_REQUIRED` | 保持 |
| `product` | **`false`** | **`FUNCTION_SESSION_REQUIRED`** | 查询返回 `true`，采样在执行前指出 `product.effect ← blink.value` |
| `plain` | `false` | `Scalar(Control, 0.8)` | 保持，可单独采样 |
| `plain` 和 `product` | 分别查询 | 整次失败 | 明确指出受限输出，不能返回半份成功结果 |

[链接过程](../../../crates/zipzi-core/src/function.rs)中的 `Route.source_id` 沿 Export 找到提供结果的叶节点。`product` 的叶节点是纯数值映射。[编译器](../../../crates/zipzi-core/src/function/program.rs)据此填充 `session_outputs`，没有计入 `Argument::Output` 指向的发生器。实际 `eval` 会反向收集实参，`invoke` 到达发生器时才拒绝。两处即使共享同一个叶节点分类函数，仍会漏掉这条边。

**先把[文末用例](#首个回归用例)加入 Core 测试。** 复现 `product` 的误判后，让编译器沿实参边传递执行要求。保留 `output_path` 的转发语义，调用者仍可用它找到映射本身。诊断另行指出限制来自哪个实参。

## 交付顺序

| 批次 | 改动 | 完成条件 |
| --- | --- | --- |
| 0　冻结对照 | 记录 v3 收尾提交、工具链和构建配置，复跑最小反例、Joy 和发梢。把临时分配实验改成可重复运行的测试 | 留下修复前的查询结果、轨迹、分配次数和 Release 耗时。若 v3 已修复某项，直接保留回归用例 |
| 1　修正采样判断 | 集中描述叶节点的输出，沿调用关系传递执行要求，记录限制来自哪个输入 | 直接、间接、嵌套和混合输出均符合预期。独立纯输出不受连带影响 |
| 2　统一入口 | 接入角色应用与权重检查、Runtime 查询、编辑器接线提示。对照原生格式能表达的组合 | 同一版本、同一执行位置下，候选、提交及读取结论一致。现有工程照常打开 |
| 3　优化角色联动 | 先把 Joy 的普通播放接到可复用工作区，保留详细采样对照 | 逐步结果一致，分配下降，绘制和查询不重复混合。此时可独立交付 |
| 4　按实测扩展 | 根据 Release 分项耗时决定是否继续迁移嵌套动作、Slider 和形态调用。核对来源、缓存、拖动和保存 | 记录收益及未覆盖路径。移除已替代的生产分支，保留小型对照测试 |

本次保持 `FunctionDef`、`Driver`、`Target` 的强类型契约。继续用 `RigSolverDef` 区分各类骨骼求解配置，Slider 复用动作调用。执行要求和槽位都从冻结快照推导，不增加工程字段、第二套可写图或新的求解顺序。

## 输出需要什么

沿用 [v3 的依赖规则](function-v3.md#允许哪些依赖)。编译器分别回答三个问题。给定实参能取到什么值？执行时需要宿主提供什么？是否必须读取跨步历史？宿主再判断当前绑定能否满足这些要求。

| 输出或操作 | 给定实参可取得的结果 | 额外上下文 | 跨步历史 |
| --- | --- | --- | --- |
| Constant、Curve、Mapping、标量 Timeline | 带单位的数值或未激活 | 无，时间也由调用方提供 | 无 |
| 形态、非标量 Timeline | 已解析的采样坐标或时间 | 最终几何、槽位等由目标采样器解释 | 取坐标本身无需历史 |
| IK、Transform、Path | 由骨架宿主在约束位置求解 | 当时的姿势，Path 还需已选附件和变形路径 | 无 |
| 骨骼物理 | 在骨架约束位置应用偏移 | 姿势、约束时钟和重置记录 | 弹簧状态 |
| 角色物理 | 子步结果及帧末插值 | 当前组的工作参数、资源时钟 | 粒子和插值历史 |
| Pose、自动眨眼 | 宿主发布的可见度或眨眼值 | 部件控制或眨眼调度条件 | 透明度，或随机状态、阶段和截止时间 |

保留 `requires_session(root, output)` 作为现有查询的简化答案。对有效组合输出，缺少宿主上下文或需要历史时都返回 `true`。例如 IK 仍列入 `session_outputs`，但不分配弹簧历史。`false` 只排除这类限制，输入缺失、坐标越界等仍由原校验报告。事件和 `PhysicsReset` 子轨保持 `Inactive`，根播放器按区间处理副作用。

### 编译和诊断

1. **统一描述叶节点。** 在 Core 内按定义和端口给出结果种类、标量单位、所需上下文与历史。覆盖全部变体，细分 `RigSolverDef.solver` 和 `Timeline`。让 [output_unit](../../../crates/zipzi-core/src/function/schedule.rs)、`scalar_outputs`、预检和执行时的防御检查共用分类。单位相容仅说明数值类型匹配。
2. **沿两层拓扑顺序传播。** 沿用 `routes` 的子定义优先顺序和每个组合的 `Schedule.order`。先取被调定义**指定输出**的要求，再合并本次调用从兄弟调用读取的各个输出要求。局部输入和常量本身不引入会话。最后把结果映射到外层 Export。未导出的中间调用也要参与。同一定义在两处调用时，分别代入各自的实参。
3. **以实际求值范围为准。** v3 的 `invoke` 在进入子组合前求齐这次调用的实参。v3.1 保留该规则，避免静态分析跳过运行时仍要读取的边。只选子组合的一个输出时，不合并该组合其他输出独有的内部调用。增加一对测试区分“另一导出内部用到发生器”和“本次调用的一个实参来自发生器”。若日后按形参裁剪，分析和执行必须一起调整。
4. **应用另算。** [ControlPlan](../../../crates/zipzi-core/src/function/controls.rs)检查贡献源、动态权重和实际保留给后续消费者的端口。`ControlMix.weight` 的依赖属于应用，不能改变原始贡献输出的纯采样结论。保留同目标应用顺序及 `CONTROL_CYCLE`。检查一个 Call 同时供联动和几何读取时的端口集合，避免顺带执行无关求解器。
5. **按需展开诊断。** 编译结果保留指向直接依赖的索引。出错时沿索引还原根、导出、调用、形参、来源端口及所缺上下文。多处受限时按请求顺序和稳定的端口次序选取路径。保持 `FUNCTION_SESSION_REQUIRED`，不覆盖已有的缺失端口、单位、循环和预算错误。沿用 `MAX_CALL_DEPTH` 和 `MAX_EXPANDED_CALLS`，不为共享子图预建所有路径。

举例来说，`root/product → product.effect ← blink.value` 的诊断可以写成“product 的 effect 输入来自自动眨眼，需要播放会话才能取值。”在确实能查看已呈现结果的入口，再提供前往结果预览的操作。

### 查询与编辑

- [Runtime](../../../crates/zipzi-runtime/src/query/functions.rs) 沿用 `FunctionDefinition.session_outputs`。对同一冻结版本的合法请求，逐个比对该列表与 [FunctionSamples](../../../crates/zipzi-runtime/src/query.rs)。`FunctionSamples` 的空输出列表代表全部输出，`FunctionControls` 的空列表只求联动。两者保持各自语义。
- `arguments_at` 只为指定路径及解析实参所需的调用取值，`sample_in_context` 还要考虑预览覆盖的路径。分别测试未导出的调用、未激活的父调用和单处覆盖。不得为检查实参隐式创建会话。`sample_instance` 和联动后的取样沿用实际请求的端口。
- 编辑器列出可接输出时，按当前用途检查单位、执行位置和目标。Draft 提交用同一规则复核，失败不产生历史。底层能分析、编辑器能创建、文件能往返是三个独立的验收项。仅能手构造的图留在 Core 测试里，SDK 与编辑器使用可发布的样例。

## 组合与执行位置

以 [MotionPreview](../../../crates/zipzi-animation/src/motion_preview.rs) 和[骨架约束序列](../../../crates/zipzi-core/src/skeleton/constraints.rs)为准。`StageBinding` 标出宿主位置，枚举的声明次序没有调度含义。角色联动在表情和呼吸之后、角色物理之前执行一次。界面需要区分“联动读到的值”和“物理后的值”，即使它们共用一个参数 ID。

| 作者想做的事 | v3.1 的行为 |
| --- | --- |
| 用 Joy 驱动 Smile，再驱动 EyeOpen | 可以。联动按依赖顺序混合一次，物理读取联动后的 EyeOpen |
| 让第二个物理组读取第一个组写出的 Y | 可以。每个完整子步读取前一组刚写入的值，帧末另做插值 |
| 用本步物理后的 ParamY 驱动发梢形态 | 可以。形态读取物理后的参数。若它复用已参与联动的同一次调用，沿用那次调用的采样结果 |
| 用同一个 ParamY 做角色联动的输入 | 可以读到联动执行时的 ParamY。本步物理随后产生的新值不会触发第二次联动。面板应把读写位置标清，不能仅因参数同名就判环 |
| 让前面的 Slider 写后面的 Time 或 Mix | 可以。只在后者执行时消费一次，反序时不补算，不带到下一帧 |
| 用 Slider 中的动作回写角色参数 | 沿用 [Slider 绑定](../../../crates/zipzi-core/src/function/slider.rs)。混合动作仅消费支持的骨架输出，只有角色联动输出时保留 `UNSUPPORTED_SLIDER_TARGET` 诊断 |
| 在任意 Composite 嵌套求解器并保存 | 本期不开放。[阶段读取器](../../../crates/zipzi-project/src/codec/functions/stages.rs)要求阶段根组合直接调用叶节点，普通组合沿用已支持的嵌套规则 |

若以后确需“本步物理后的 Y 再驱动参数 Z”，另案评估一个显式的物理后联动位置。先定义它读帧末插值还是子步结果、能写哪些目标、哪些后续调用可见、回拖如何复现。直接重跑原 `ControlPlan` 会重复叠加已有 Add 和 Multiply。v3.1 不增加第二次联动、隐式上一帧反馈或全局重排。

**保留每个字段的唯一写入处。** [已发布的源记录](../../../crates/zipzi-core/src/state/functions.rs)可按需生成领域视图，[完整图快照](../../../crates/zipzi-core/src/state/function_data/wiring.rs)可按需收集。用[双束工程](../../../fixtures/function/playback/strands-v53.zipzi)验证旧入口改表情首值保留后续段，改共享配置影响两束，改本地输出只影响一束，独立后可分别编辑。重开后保留所有链接。沿用 v3 的导出预检，禁止默默展开共享或把动态贡献写成常量。

## 播放成本

### 已测数据

2026-12-16 的本机开发构建，Rust 1.100.1，v3 阶段 7b。临时探针统计 `alloc`、`alloc_zeroed` 和 `realloc` 调用次数。计数窗口不含建图、加载、结果校验和打印。下表用于复现，不能当作 Release 耗时或 120 Hz 窗口帧率的证据。

| 工作负载 | 请求 | 分配与重分配次数 |
| --- | --- | ---: |
| 1 / 10 / 100 个 Call，引用同一常量定义 | 只取第一个输出 | 各 18 |
| 同上 | 取全部输出 | 18 / 128 / 1,221 |
| Joy，两条联动 | 第 1 次 `advance` | 96 |
| Joy，直接输入等效参数 | 第 1 次 `advance` | 5 |
| Joy，两条联动 | 第 2–120 次 `advance` | 每步 91 |
| Joy，直接输入等效参数 | 第 2–120 次 `advance` | 每步 0 |

**常量实验。** `Constant(Control, 0.8)` 被同一组合中的 `out_0` 到 `out_n−1` 调用，各导出一个同名输出。无输入，预建请求列表，每种请求先预热一次，再统计一次 `sample_outputs`。这个接口返回拥有完整路径的样本，数字包含结果装配。额外记录申请字节数和耗时，单取一个输出时分配次数相同也可能分配了更大的数组。

**Joy 实验。** 使用[带物理的 Joy](../../../fixtures/function/playback/joy-v53.zipzi)，按运行时名查参数 ID。从同一份冻结文档建立两个会话，无动作和表情。

1. A 保留两条联动，在 0.5 秒输入 Joy = 1。
2. B 在同一个 Builder 中移除 `apply-NarrowEyes` 和 `apply-HappyFace`，冻结后在 0.5 秒同时输入 Joy = 1、Smile = 0.8、EyeOpen = 0.6。
3. 各执行 120 次 `advance(1.0 / 60.0)`，每次只统计 `advance` 内的分配。每步在计数窗口外比较整个参数表和 `physics_snapshot()`。两组实测逐步一致。此实验不在 1 秒恢复 Joy，也不调用绘制，和[已录制的轨迹测试](../../../crates/zipzi-project/tests/function_playback.rs)分开保留。

### 建立可回归的基线

把常量实验放入 Core 的独立测试目标或复用[工作区分配测试](../../../crates/zipzi-core/tests/evaluation_workspace_tests.rs)的计数方式。Joy 实验放在能加载真实工程的 Project 测试目标内。限定测量线程和窗口，计数器只进测试构建。正式对照以 v3 收尾提交复测为准，保留提交、平台、编译配置、采样次数和原始数据。

- **比较同一种输出。** A 与 B 的差值用来定位联动成本。评估优化收益要比较改动前后的 A，另测 B，防止无联动工程付出新开销。分别记录普通推进、完整采样、来源查询和包含 `evaluate_drawables` 的播放。
- **时间与分配分开测。** Release 计时关闭分配计数，固定机器、输入、步长、缓存预算和预热次数。单列首次编译、首帧、稳态每步中位数及 P95、冷暖 seek、检查点字节与淘汰。复用 `playback_costs` 的发梢对照，再加入 Joy 和多层共享调用。必要时按[界面性能参考](../../references/ui-performance.md)测真实窗口。
- **通过条件。** 逐步数值和参与次数先通过。普通 Joy 稳态的分配次数与申请字节均低于同机基线，未查询时不构造完整来源路径。用固定端口和预热工作区比较 1、10、100 条活跃联动，确认数值循环不再按调用次数分配字符串和映射。单列发布结果、缓存持有和查询返回值的成本。对照出现可重复的时间或内存退化时先定位原因，不把本机的 91 或某一帧耗时写成跨平台阈值。

## 求值工作区

[现有 eval 和 invoke](../../../crates/zipzi-core/src/function/program.rs)每次构造局部参数表、需求集合、结果表，再复制路径和实参。[ControlFrame](../../../crates/zipzi-core/src/function/controls.rs)还保留预先算出的样本及贡献。播放层已有可选的 [FunctionTrace](../../../crates/zipzi-animation/src/function_trace.rs)，关掉它仍然会构造上述数据。

```text
冻结定义与接线
    ↓ 编译一次
FunctionProgram   端口索引、依赖、单位、采样器、稳定 ID 对照
    ↓ 同一套求值规则
会话工作区         局部实参、需求标记、中间结果、混合中的参数
    ├─ 普通推进 → 本步需要保留的调用结果 → 物理、骨骼、形态和检查点
    └─ 显式查询 → 选定的路径、实参、贡献和诊断 → SDK 与编辑器
```

1. **先编译角色联动。** 在 `ControlPlan` 的 Call、Apply 步骤中预解析生产者、端口、输入域、权重及目标位置。边界仍可按稳定 ID 接收和返回参数。保留 `Inactive`、单位、时间、形态坐标和实际采样位置。特别核对稀疏曲线，首键前的纯采样值与应用是否生效有不同规则。
2. **复用临时内存。** 每个求值者持有可复用的槽位和需求标记。不同嵌套调用使用各自的局部范围，同一调用的多个消费者只求一次。按需扩容，清理未写槽，验证大图切小图、失败后重试和不同输出集合交替请求。共享 `FunctionProgram` 只读，不在其上放所有视口争用的可变缓冲。
3. **保留本步结果。** 同一次调用同时输出参数和骨骼时，先确定的坐标与结果必须留给[骨骼](../../../crates/zipzi-core/src/evaluation/bones.rs)和[画面求值](../../../crates/zipzi-core/src/evaluation/evaluator.rs)。读取不得再次应用联动。发布帧和检查点持有不可变结果，下一步不能覆盖仍被读取的槽位。更新 `estimated_bytes`，验证小预算淘汰和无缓存回放。
4. **按需恢复详细信息。** 保留 `apply_controls` 等现有详细查询的行为。普通播放用紧凑结果，确需贡献的调用方显式请求。检查 [Runtime 的入口参数还原](../../../crates/zipzi-runtime/src/query.rs)、[参数面板](../../../crates/zipzi-editor/src/panels/parameters/sync.rs)和[时间线来源](../../../crates/zipzi-editor-core/src/timeline/projection/call_fields.rs)，不能把空贡献列表当作优化。解释已呈现帧时使用对应冻结数据或隔离回放，不能用当前游标或物理后的参数倒推旧输入。
5. **区分布局与结果的有效期。** `with_numeric_edits` 可继续复用未变的调度和槽位布局，旧结果仍须被新程序以 `STALE_CONTROL_FRAME` 拒绝。变更端口、单位、接线、应用顺序或求解要求时重新编译受影响的计划。验证取消、撤销、跨 Draft 及两个并发会话互不污染。

## 验收与回退

| 验收面 | 必须观察到的结果 |
| --- | --- |
| 依赖传播 | 最小反例增加两层转发、未导出的发生器、同一定义两次调用各接常量和发生器。两次调用的要求不同。交换存储顺序后结果与错误原因不变 |
| 纯采样与宿主 | 同一组合独立导出曲线和弹簧，单取曲线成功。IK 需要当前姿势，弹簧还需历史。自动眨眼与手工 Blink 分开。查定义、实参或来源均不推进播放 |
| 角色联动 | Joy = 1 后 Smile = 0.8、EyeOpen = 0.6。对照 Add、Multiply、Overwrite、动态权重、零权重、Repeat、首键和循环。贡献路径、权重路径、写前写后值、应用次序均保留 |
| 播放与缓存 | 复跑 [v3 录制轨迹](../../../fixtures/function/playback/README.md)、物理子步、Slider 正反序和双束。对比普通推进与同输入同初值同步长的隔离追踪。冷暖回拖一致，重复绘制无额外积分，取消不替换已呈现帧 |
| SDK 与编辑器 | [Python Local 和 Connected](../../../crates/zipzi-python/tests/test_kernel.py)分别核对已发布版本和 Draft 的定义、采样、贡献。Joy 滑杆连续两次移动，候选、画布和控件一起更新。映射改键分别验证取消、提交、一次 Undo，检查无整窗通知或无关投影重建 |
| 存储与恢复 | 旧工程升级和 v3 工程保存后各重开两次，核对调用 ID、共享关系、曲线、Pose 链接和约束次序。对照旧面板与 SDK 交替编辑。缓存、索引、工作区和来源记录均不入工程或 Undo |

**从改动涉及的最小测试开始。** 分配对照见 [function_costs.rs](../../../crates/zipzi-project/tests/function_costs.rs) 和[实测记录](#审查与实测)。`playback_costs` 只覆盖发梢，不能替代 Joy 实验。

```sh
# 输出分析、宿主上下文
cargo test --locked -p zipzi-core --lib function::program_tests::
cargo test --locked -p zipzi-core --test skeletal_rig ik_calls_bind_the_chain_once

# 联动、阶段、回放与工程往返
cargo test --locked -p zipzi-project --test function_native -- controls:: stages::
cargo test --locked -p zipzi-project --test function_playback
cargo test --locked -p zipzi-animation --test motion_preview -- seek_cache:: continuous_playback::
cargo test --locked -p zipzi-spine --test slider
cargo test --release --locked -p zipzi-project --test function_costs -- --nocapture --test-threads=1
cargo test --release --locked -p zipzi-project --test function_playback -- playback_costs recorded_function --nocapture --test-threads=1

# 查询和编辑入口
./tools/test-editor.sh fast function_timeline::
./tools/test-editor.sh ui headless_tests::ui_performance::function::
./tools/test-sdk.sh python
./tools/test-sdk.sh python-connected
```

**回退按批次进行。** 对照求值仅在测试或独立测量中运行。若工作区改变轨迹、显示了错误的来源或使缓存失效，撤回该调用方的优化，保留已验证的执行要求和查询修复。若接线检查误拒合法旧工程，保留原件和最小用例，修正对应检查，不能通过删线或改写文件绕过。收尾时记录已覆盖的执行入口、剩余开销和测量配置。

## 首个回归用例

最小用例及其变体已加入 [program_tests.rs](../../../crates/zipzi-core/src/function/program_tests.rs)。已在阶段 7b 的 Core 构建上单独编译运行，前面的采样和独立输出检查均通过，最后一项 `product` 断言失败。用 `cargo test --locked -p zipzi-core --lib session_requirement_follows_sibling_output` 单独复跑。

```rust
#[test]
fn session_requirement_follows_sibling_output() {
    let mut g = FunctionGraph::default();
    g.functions.insert(
        "timer".into(),
        FunctionDef::AutoEyeBlink(AutoEyeBlinkDef::STANDARD),
    );
    g.functions.insert(
        "mix".into(),
        FunctionDef::Mapping(ScalarMapping::EyeBlink),
    );
    g.functions.insert(
        "fixed".into(),
        FunctionDef::Constant(Constant { unit: Unit::Control, value: 0.8 }),
    );
    let make = |id: &str, def: &str| Call {
        id: id.into(),
        function_id: def.into(),
        ..Default::default()
    };
    let mut product = make("product", "mix");
    product.arguments.insert(
        "base".into(),
        Argument::Constant { unit: Unit::Control, value: 0.8 },
    );
    product.arguments.insert(
        "effect".into(),
        Argument::Output { call_id: "blink".into(), output_id: "value".into() },
    );
    let calls = vec![make("blink", "timer"), product, make("plain", "fixed")];
    let outputs = calls.iter().map(|c| Export {
        id: c.id.clone(),
        call_id: c.id.clone(),
        output_id: "value".into(),
    }).collect();
    g.functions.insert(
        "root".into(),
        FunctionDef::Composite(Composite { calls, outputs, ..Default::default() }),
    );

    let p = compile(g);
    let sample = |ids: &[&str]| p.sample_outputs("root", &Arguments::new(), ids);
    assert!(p.requires_session("root", "blink"));
    assert!(!p.requires_session("root", "plain"));
    assert_eq!(sample(&["plain"]).unwrap()["plain"].scalar(), Some(0.8));
    for ids in [&["blink"][..], &["product"], &["plain", "product"]] {
        assert_eq!(sample(ids).unwrap_err().code, "FUNCTION_SESSION_REQUIRED");
    }
    assert!(p.requires_session("root", "product"));
}
```

## 审查与实测

审查范围为 `645266b28` 至 `71cec8b66`，含首尾两次提交。修复前在 `71cec8b66` 复现了间接依赖误判。修复后的工作区沿用 v56，未新增序列化字段或播放阶段。

- [执行要求](../../../crates/zipzi-core/src/function/requirements.rs) 按调用及所选端口传递。错误会指出 `product.effect ← blink.value`，`output_path` 仍指向映射。独立导出可以单取，动态权重只限制应用。自由定义不得冒用已注册阶段或在普通图中夹带宿主专用节点。
- [普通播放](../../../crates/zipzi-core/src/function/playback.rs) 只在角色联动上复用数值工作区。每个预览持有临时值，检查点持有不可变结果。首键前、未激活的嵌套调用、权重、重复域和同一次调用的骨骼输出均与详细采样对照。展开实参超过 `MAX_EXPANDED_CALLS` 时回到详细求值。
- 动态表情的复制和草稿投影保留后续关键帧。部件透明度轨道按播放使用的实际参数建立来源索引，仍支持按部件定位。独立 CAN3、CMO3 和 Spine 导出对各自会丢失的联动、曲线或共享物理配置报告阻断原因。
- [Joy 对照](../../../crates/zipzi-project/tests/function_costs.rs) 逐步比较 120 帧的参数和物理快照。另测小缓存淘汰、关闭缓存、回拖取消、重复绘制及隔离追踪。历史轨迹与升级测试保留现有夹具，未重录基准。

### Release 对照

2026-12-16，Apple M4，macOS 27.2.1 arm64，Rust 1.100.1。以上述 `--release` 命令单线程运行。步长 1/60 秒，回拖目标 3.37 秒，默认预算 16 MiB。每项预热一次，再单独计一次当前线程的分配，然后关闭计数，计时 120 次。下表为修复前与修复后首轮数据，时间为微秒。字节为累计申请量，包含重分配。

| 操作 | 修复前次数 / 字节 | 修复后次数 / 字节 | 修复前中位 / P95 | 修复后中位 / P95 |
| --- | ---: | ---: | ---: | ---: |
| Joy 联动推进 | 91 / 11986 | 0 / 0 | 6.125 / 7.542 | 0.583 / 0.625 |
| Joy 联动推进并绘制 | 342 / 43578 | 251 / 31592 | 30.375 / 52.875 | 11.292 / 11.625 |
| Joy 联动冷回拖 | 18861 / 2465196 | 406 / 33678 | 615.167 / 957.583 | 110.041 / 174.667 |
| Joy 联动暖回拖 | 2410 / 299104 | 326 / 24178 | 70.250 / 79.125 | 20.708 / 21.042 |
| 直接输入推进 | 0 / 0 | 0 / 0 | 0.208 / 0.292 | 0.250 / 0.375 |
| 直接输入推进并绘制 | 251 / 31592 | 251 / 31592 | 10.709 / 12.959 | 10.917 / 12.042 |
| 直接输入冷回拖 | 398 / 32718 | 398 / 32718 | 46.792 / 56.083 | 47.750 / 51.875 |
| 直接输入暖回拖 | 325 / 23874 | 325 / 23874 | 13.625 / 15.042 | 13.750 / 14.334 |
| 详细联动贡献 | 90 / 11882 | 87 / 11778 | 2.375 / 2.958 | 2.250 / 2.375 |
| EyeOpen 来源查询 | 1250 / 175289 | 1247 / 176077 | 53.666 / 67.125 | 55.834 / 67.125 |

首次推进包含布局与双缓冲初始化。Joy 从 96 次、12450 字节降至 42 次、4534 字节。直接输入保持 5 次、464 字节。联动检查点估算从 48858 降至 42390 字节，直接输入保持 41574 字节。各保留 3 个检查点，无淘汰，暖回拖从 3 秒恢复并重放 23 步。第二轮复测分配相同，Joy 联动推进中位 0.541 微秒，带绘制为 11.375 微秒。

固定一个参数，1、10、100 个调用复用同一对嵌套组合和同一常量。每个活跃调用写一次参数。首次编译及首步各计一次，稳态使用相同端口和独占的已发布结果。

| 活跃调用 | 编译 µs | 首步 µs | 稳态中位 / P95 µs | 稳态分配次数 / 字节 | 已发布结果估算字节 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 16.209 | 5.625 | 0.083 / 0.125 | 0 / 0 | 328 |
| 10 | 15.083 | 9.958 | 0.583 / 0.584 | 0 / 0 | 1160 |
| 100 | 97.292 | 90.416 | 5.333 / 5.500 | 0 / 0 | 9800 |

发梢 `playback_costs` 按原测试取 9 组中位数。首帧、后续 60 帧、冷回拖、暖回拖从 70.125、293.584、418.250、71.375 微秒变为 21.875、92.916、158.792、29.292 微秒。检查点保持 41914 字节。计时受主机负载影响，发梢的耗时变化无法单独归因于联动工作区。

### 本次边界

显式 `sample_outputs` 仍返回拥有路径和实参的样本。1、10、100 个调用共用常量时，单取一项仍各分配 18 次，取全部仍分配 18、128、1221 次。来源查询保留完整索引，申请字节较基线增加 788。绘制仍有独立开销。骨骼和网格按目标筛选端口，通用嵌套动作、Slider 和形态求值暂沿用原采样器。编辑器使用无界面交互测试，本次未测原生窗口帧率。
