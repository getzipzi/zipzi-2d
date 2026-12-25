# Function v5 · 函数封装与属性驱动

2026-12-17 · 架构设计、实施计划与交付记录 · 基线 `codex/function` 的 `cf472bf9d` · 沿用未发布分支的原生工程 v53

**作者可以只选中笑容里控制眼睛开合的插值计算，把它提取成一个函数，再把同一段插值用在别的比例上。** 提取前后，原角色每一帧的结果都应一致。选中受影响的属性，能看到本帧谁写了它、写了多少、其他来源为什么没有生效。

继承 [v4 的端口与应用](function-v4.md#端口与接线)、[v3.1 的求值要求](function-v3.1.md#输出需要什么)和[工作台的编辑范围](function-editor-ui.md)。本文中“现状”和“实测”指基线已有行为。编号表示交付顺序。5.0 至 5.6 的实际行为和验收入口见各阶段的实施记录。[样例目录](../../../fixtures/function/properties/README.md)包含四个可重开的工程。

[交付路线](#交付路线) · [基线与反例](#基线与反例) · [模型与所有权](#模型与所有权) · [查询与追踪](#查询与追踪) · [端口与求值](#端口与求值) · [提取与重接](#提取与重接) · [属性与应用](#属性与应用) · [表情与骨架](#表情与骨架) · [工程与接口](#工程与接口) · [分阶段实施](#分阶段实施) · [回归与发布](#回归与发布)

## 交付路线

| 阶段 | 作者拿到的能力 | 最小验收 | 依赖 |
| --- | --- | --- | --- |
| 5.0 | 从属性看到实际生效的来源 | Slider 读到 0.4 秒时追踪显示这次写入，改由轨道驱动后说明覆盖原因 | 可独立交付 |
| 5.1 | 声明六种标量单位的输入，按输出独立求值 | 一条支路未激活时，另一条仍能返回 0.2，跨函数传递 1.4 不被截断 | 5.0 的回归基线 |
| 5.2 | 仅提取选中计算，分别管理调用、导出和默认目标 | 只将 `eyeRatio` 提取为 `Soften(gain, strength)`，保留父级 `narrow` | 5.1 |
| 5.3 | 从不同属性使用同一套连接、预览和断开操作 | 同一个检查器能改动作采样时间、应用权重和手动 Slider 的时间 | 5.0–5.2 |
| 5.4 | 将同一次调用的多个输出应用到不同类型的目标 | 一次调用驱动参数和骨骼旋转，分别调权重，一次撤销 | 5.3 |
| 5.5 | 表情调用已有的纯函数 | Happy 用一次 SmileResponse 产生两条贡献，重复激活和淡化可回放 | 5.4 |
| 5.6 | 在指定的骨架求解位置调用纯函数 | Head IK 后读取局部角度，LookAt 写入眼睛和眼皮，交换顺序有可解释的结果 | 5.4 的属性契约，复用 5.5 的阶段引用校验 |

**5.2、5.4、5.6 是三个可独立试用的交付点。** 先证明封装安全，再证明同一套接线能服务不同目标，最后接入有时钟或姿势上下文的宿主。每一个交付点都要能新建、编辑、撤销、保存和重开。

本版保留 Motion 和 Expression 各自的播放队列、物理子步、Pose 历史和自动眨眼状态。通用 Player、可自由重排的执行阶段、完整 Shape 或 Pose 数值运算、统一全部 Grid 结构编辑器另行设计。现有七类 Grid 继续共用[格点寻址](../../../crates/zipzi-core/src/evaluation/function_grid.rs)和[权重展开](../../../crates/zipzi-core/src/evaluation/selection.rs)。保留 Mesh 顶点布局、标量采样精度和差分的采样域身份。

## 基线与反例

### 笑容工程

打开[笑容样例](../../../fixtures/function/scalar/smile-v53.zipzi)，进入函数库的 SmileResponse。下图的名字是当前工程中的调用和端口 ID。单位写在方括号内。

```text
SmileResponse(smile [Control], strength [Weight])
  narrow   = NarrowEyes(smile)
  eyeRatio = Lerp(1 [Ratio], narrow.gain, strength)
  cheek    = Lerp(0 [Control], smile, strength)
  export eyeRatio, cheek

Character
  use-SmileResponse.eyeRatio → EyeOpen  Multiply
  use-SmileResponse.cheek    → Cheek    Overwrite
```

在当前 Python Local SDK 上，只选择 `eyeRatio` 执行 [ExtractPure](../../../crates/zipzi-core/src/state/function_data/edit/extract.rs)，子函数实际包含 `narrow` 和 `eyeRatio`，输入为 `smile`、`strength`。这是 v4 的“包含上游”操作。它能保留本例数值，但作者无法把同一段插值用在另一份比例上。[Unit 和 Domain](../../../crates/zipzi-contract/src/function.rs#L291) 的差异使 `gain: Ratio`、`offset: Distance` 都不能成为组合输入。

第二个问题出现在[调用编辑](../../../crates/zipzi-core/src/state/function_data/edit.rs#L377)。SmileResponse 有两个公开输出，模板没有默认应用。实测 `AddCall(outputs=("eyeRatio",))` 报 `MISSING_FUNCTION_OUTPUT`，在库函数里用空输出列表创建内部调用再执行 `ExportOutput` 可以成功。前一条命令实际筛选的是应用列表。5.2 要把这个选择明确交给作者。

### 两条独立的输出

用一个 0 到 1 的输入 x 和一个采样范围为 [0.25, 0.75] 的一维 ScalarGrid。两个格点值分别等于各自坐标。在同一张图里并列构造两种写法，`+ 0` 使用 Control 类型的 Add。

```text
g = Grid(x)                  b = x + x
平铺    P = g + 0            Q = b + 0
封装    (P, Q) = Inner(g, b)
        Inner 内部分别返回 g + 0、b + 0
```

基线的 Inner 有两个 0 到 1 的 Control 坐标轴。下表来自手工搭建的 SDK 对照图，**没有经过 ExtractPure 自动改写**。用 `QueryFunctionSamples` 请求全部输出和单独请求 Q，观察到相同的 Q 差异。

| x | 平铺 P | 平铺 Q | 现有坐标轴封装 P | 现有坐标轴封装 Q | v5 以传值端口封装的预期 P / Q |
| ---: | ---: | ---: | ---: | ---: | --- |
| 0.1 | 未激活 | 0.2 | 未激活 | 未激活 | 未激活 / 0.2 |
| 0.5 | 0.5 | 1.0 | 0.5 | 1.0 | 0.5 / 1.0 |
| 0.7 | 0.7 | 1.4 | 0.7 | 1.0 | 0.7 / 1.4 |

[当前 invoke](../../../crates/zipzi-core/src/function/program.rs#L542) 在进入子函数前求齐全部实参。任何一个来源未激活都会使整个调用未激活。[coordinate](../../../crates/zipzi-core/src/function/program.rs#L70) 还会按坐标域归一化。两项行为都曾是有意的约定。已有工程可能依赖它们，所以要把“在轴上采样”和“原样传值”分别表达出来，并为两种写法都保留测试。

### Slider 工程

打开[手动 Slider](../../../fixtures/function/scalar/slider-v53.zipzi)。以下问题在基线 SDK 和原生归档中可以交叉验证。

| 操作 | 实测 | 原因与修复位置 |
| --- | --- | --- |
| 检查两个 Motion 定义 | 归档的两个实例均有 Clock。查询能看到各自的应用，却都没有 drivers | [定义查询](../../../crates/zipzi-runtime/src/query/functions.rs#L91) 用定义 ID 反查应用，再拿它当实例 ID 查驱动。必须按实例取两者 |
| 查询约束来源 | 角色的时间驱动被标成 `shape` | [来源索引](../../../crates/zipzi-core/src/function/program/sources.rs#L195) 把角色中除 Control 外的一般应用都归为 Shape |
| 直接连接 Seconds 字面量 | 返回 `FUNCTION_SOURCE_REQUIRED`，改成 Constant 运算的输出可以连接 | [约束编辑](../../../crates/zipzi-core/src/state/function_data/edit.rs#L691) 的参数能表示三种来源，实际只接受输出和断开 |
| 用上一步的 Constant 输出 0.4 秒，采样动画 | Slider 的 input 和 sample_time 都约为 0.4，追踪却显示该来源为 `inactive` | [Trace.finish](../../../crates/zipzi-animation/src/function_trace.rs#L225) 按形态输入枚举贡献。常量没有参数输入，实际的约束读取没有被记录 |

这组案例分别检查了静态查询、改线和实际求值。修复来源名称后仍要检查参与状态。一个没有参数输入的来源完全可以产生有效值。

## 模型与所有权

沿用 [FunctionGraph](../../../crates/zipzi-contract/src/function.rs)、[FunctionData](../../../crates/zipzi-core/src/state/function_data.rs) 和 [FunctionProgram](../../../crates/zipzi-core/src/function/program.rs)。下图中一份定义可以有多个调用位置。一次调用可以向多个消费者提供不同的结果。

```text
定义       Composite
           Input 和常量 ──→ Call A 的实参 ──→ A 的结果 ──→ Call B 的实参 ──→ B 的结果 ──→ Export

实例       Driver ──→ 根输入           根输出 ──→ Application ──→ 目标属性
宿主       StageBinding ──→ 实例       宿主顺序决定读写位置
运行时     本次激活 + 求值位置 ──→ 工作区 ──→ 帧结果和可选追踪
```

| 记录 | 负责的事实 | 身份与边界 |
| --- | --- | --- |
| Definition | 输入、内部计算、作者键或样本、公开输出 | 全图定义 ID。共享修改影响所有引用 |
| Call | 选用哪个定义、每个实参接到哪里 | 所有者定义 ID 与局部调用 ID。常量、同层输入、同层调用输出均由调用方保存 |
| Export | 哪个局部结果对外可见 | 所有者与稳定输出 ID。改名、排序不改 ID，允许一个局部结果有多个公开名字 |
| Instance / Driver | 哪个根定义由宿主执行，如何取得根输入 | 实例 ID 独立于定义 ID。Driver 只连接根输入，普通嵌套调用使用 Argument |
| Application | 把根输出写到什么目标，按什么规则参与混合 | 实例 ID 与应用 ID。多个应用可以引用同一个导出，顺序由所属列表保存 |
| Template | 名称、输出显示名和可选目标预设 | 目录中的定义 ID。预设只有在显式采用后才生成应用 |
| StageBinding | 宿主在何处使用哪个实例 | 宿主 ID、阶段和实例 ID。执行先后由宿主列表决定 |
| Activation / Trace | 哪一次播放、当前步读到什么、哪些结果被使用 | 仅属于运行会话。打开属性、点选来源和重绘都不能推进时钟 |

**每个可编辑字段只有一个所有者。** 普通形态和动作仍由现有源记录持有，复用定义和额外接线由[函数库与根接线](../../../crates/zipzi-core/src/state/function_data/wiring.rs)持有。表情和求解位置只持有自己的局部调用、应用和宿主数据。重建图时按 ID 引用库定义，不复制其函数体。反向索引、目标能力、编译槽位、当前激活和追踪均从快照或播放器派生。

**位置必须能区分同一份定义的不同使用处。** 定义内编辑使用 `(definition, call, port)`。从画面查来源还需要 `(instance, call_path, output, application)`。对同一实例重复激活时再加激活序号、求值步和必要的子步。显示名、列表下标和浮点坐标均不承担持久身份。

## 查询与追踪

### 先回答查的是谁

在 [Contract 查询](../../../crates/zipzi-contract/src/kernel_wire.rs) 和 [Runtime](../../../crates/zipzi-runtime/src/query/functions.rs) 同步调整以下契约。每个响应绑定请求的发布版本或 Draft 序号。下表列的是目标接口，沿用现有名称的查询也需要更新其返回结构。

| 请求 | 输入 | 返回内容 |
| --- | --- | --- |
| FunctionCatalog | 分页条件 | 定义 ID、名称、实例数量和可复用性。取消每个定义只能对应一个 instance 的查表假设 |
| FunctionDefinition | 定义 ID | 计算体、端口、标签、每个输出的求值要求、目标预设。实际驱动和应用移到实例查询 |
| FunctionInstances / FunctionInstance | 定义 ID 分页 / 实例 ID | 全部直接实例 / 指定实例的定义、驱动、有序应用和阶段注册。零个实例合法 |
| FunctionCall | 所有者定义和局部 Call ID，或实例和完整路径 | 被调定义、实参、导出、读者。沿实例路径进入时同时返回每一级的局部身份 |
| FunctionSources | 对象或具体属性地址 | 所有可能写入者及其依赖。按属性查询时包含通道，不能把同一约束的 Time 与 Mix 合并 |
| FunctionSamples / FunctionControls | 定义与输入 / 角色参数 | 独立纯采样 / 有序联动结果。保留空输出列表分别表示“全部导出”和“只求联动”的语义 |
| 帧内 FunctionTrace | 明确的采样请求与目标，或已呈现帧身份 | 实际读取、参与状态、原始贡献、应用前后值和求解位置。没有匹配帧时显示待更新 |

实例、调用位置、扇出读者分别分页，稳定排序。不要先展开全部路径再切页。对共享定义，目录里只出现一次定义。直接实例列表不包含通过父级调用间接到达的路径。实例查询和 Definition 上的建议目标不能互相代填。对目前宿主要求唯一的注册继续执行唯一性检查。

### 在求解器读取处记录决定

按 **目标类型、宿主位置、通道** 对来源分类。先识别角色约束输入、骨骼通道、参数应用和真正的形态，再进入各宿主的 Motion、Expression、Slider 等分类。新增目标遗漏分类应由穷尽匹配或测试发现。静态来源从 [Program 的反向索引](../../../crates/zipzi-core/src/function/program/sources.rs) 取得，实际结果从[追踪器](../../../crates/zipzi-animation/src/function_trace.rs)和[骨架观测记录](../../../crates/zipzi-core/src/skeleton/trace.rs)取得。

以手动 Slider.Time 为例，按以下顺序记录同一步发生的事情。

1. [角色约束输入采样](../../../crates/zipzi-core/src/evaluation/bones.rs)记录应用 ID、单位、取到的候选值或未激活原因。此处尚不知道它是否会被使用。
2. [约束读值](../../../crates/zipzi-core/src/skeleton/constraints.rs#L706)从动画通道、函数和 Setup 取得相应通道的值。前序 [Slider 写入](../../../crates/zipzi-core/src/skeleton/constraints/slider.rs#L284)可以在这个基础上覆盖、加算或部分混合。记录被读的基础来源和每一步写入，保留没有写入的其他通道。
3. 到达当前约束时消费待写值一次。记录最终读数、读取位置、实际采样时间及其使用者。约束禁用、未执行到或 Mix 为零时，分别说明是否读过输入、是否影响姿势。后面的写入不能改变已经执行的步骤。
4. 追踪器按来源和步骤关联记录。**有候选值、被实际读取、对结果有贡献**是不同的事实。保留 `value`、`before`、`weight`、`after` 和覆盖者 ID。没有执行过的来源不补算，无法取得的值留空。无参数常量也能成为生效来源。

单一覆盖时，检查器可以这样显示。

```text
Slider · Time                     0.75 s
  Motion · Time 轨道              0.75 s   本次读取
  Character · SliderPhase         0.50 s   被轨道覆盖
  Setup                           0.00 s   默认值
  采样后 Lid.X                   17.50
```

如果前序 Slider 把 0.75 和 0.25 按 0.5 混合为 0.50，应显示两次贡献和中间值。不能只标一个赢家。解除轨道后函数恢复，解除函数后 Setup 恢复。追踪的 `inactive` 只表示没有有效样本，和未请求、未执行、被覆盖、零权重及执行错误分开。

沿用 [MotionPreview](../../../crates/zipzi-animation/src/motion_preview.rs) 隔离回放和[结果定位](../../../crates/zipzi-editor-core/src/timeline/tabs/sources.rs)。常规播放不构造完整轨迹。点开来源时按已呈现的文档版本、会话、激活序号、时间和输入修订取得匹配结果。异步回放完成时再检查身份。过期结果不能解释新帧，追踪不能向当前播放器再写一次物理、随机状态或事件。

## 端口与求值

### 两种输入意图

作者新建函数时可以选“传入数值”或“作为采样轴”。前者适合插值、算术和转发，后者适合需要拖动、循环或按时间取样的坐标。两者共用单位检查。以下是概念签名，实际字段按[工程与接口](#工程与接口)编码。

```rust
struct Input {
    id: String,
    name: String,
    spec: InputSpec,
}

enum InputSpec {
    Value(Unit),
    Axis(Domain),
}
```

`spec.unit()` 是端口单位的唯一来源。Axis 从 Domain 推导单位，Value 直接声明 Unit。保留现有 `ControlDomain` 的最小值、最大值、默认值、精度和循环，以及时间轴时长、FPS 和曲线限制。Driver 仍在 Instance 上。纯函数的数值端口不会自动生成角色参数或播放器。

| 单位 | 传值端口 | 可声明的坐标轴 | 主要消费者 |
| --- | --- | --- | --- |
| Control | 有限值，允许 1.4、负值等中间量 | 现有 Control 域 | 参数覆盖与加算、Grid 坐标 |
| Degrees | 有限角度，保留负值与多圈 | 现有 Degrees 域 | 骨骼旋转、角度映射 |
| Distance | 有限距离，保留负值 | 本版只开放传值 | 位移、距离运算 |
| Ratio | 有限比例，允许负值及大于 1 | 本版只开放传值 | 比例乘法、表情乘算 |
| Weight | [0, 1]，越界报错 | 现有 Weight 域 | Lerp.k、应用权重、约束 Mix |
| Seconds | 非负有限秒数，无隐含时长 | 现有 Seconds 域 | 动作时间、表情时钟、手动 Slider.Time |

- **传值。** 保留有效输入的原始 f32 值，不按 UI 显示精度舍入，也不自动补零、归一化或套用目标属性的范围。单位约束在创建字面量、实参进入和消费处一致。若旧来源能生成超出新端口契约的数值，提取器须证明能原样通过或拒绝该边，不得悄悄修正。
- **坐标。** 保留既有根采样的范围校验和嵌套调用的坐标转换。曲线、动作和 Grid 继续在自己的采样位置处理时间、吸附、边界和越界。跨入选区的已计算值默认生成 Value，原先在消费端存在的轴转换保留一次。给 Value 添加范围限制必须显式改成轴或插入 Clamp / Remap，并预览受影响的调用。
- **实参与预览。** 每个 Call 仍须为每个形参提供一个来源。独立采样仍要求所有声明的根输入。传值端口没有隐含运行时默认值。独立编辑的试算值由会话持有，新建调用选用的常量明确写入实参。无坐标轴的纯函数显示数值表和连接，不虚构一条时间轴。
- **目标限制。** Character 参数、Motion 时钟及带采样签名的 Curve 保留对应的 Axis 要求。可传入某单位不等于可以注册成任意宿主输入。Control 到 Weight 需要显式映射，Ratio 不能直接当作 Weight。

**Grid 的采样范围由谁决定？** ScalarGrid 可以从 Value(Control) 读取坐标。编译时仍校验轴 ID、样本顺序、格点和单元的对应关系。采样时使用传入的原值，超出格点覆盖范围时返回 Inactive。若上游是 Control 轴，保留原有坐标转换与范围校验。以上例为基础再做一次测试，单独提取 `g = Grid(x)`。若把格点覆盖范围复制为新形参的截断区间，x = 0.1 会被改成 0.25，错误地激活 P。提取后 P 应继续未激活。形态输出仍由专用应用消费，不能接入标量端口。

### 每个输出实际依赖哪些输入

[v3.1](function-v3.1.md#编译和诊断) 按整次调用求齐实参。v5 对 **Value 端口** 引入按输出传播的依赖。所有原有 Axis 继续作为进入该调用的共同条件。这样原 v53 图保持原来的激活与坐标语义，自动提取的新边界可以保持两条支路相互独立。

例如 `Inner(g: Value(Control), b: Value(Control))` 的 P 只读 g，Q 只读 b。若另有一个必须进入的时间轴 t，则 P 需要 t 和 g，Q 需要 t 和 b。即使同时请求 P、Q，也不能把两者所需实参的并集当成每个输出共同的激活条件。

**编译步骤**

1. 按子定义优先的顺序检查所有声明、接线、导出和单位。保留定义递归、局部调用环、资源预算以及未调用定义的检查。无需求的端口仍要通过静态校验。
2. 为每个导出记录直接生产者、依赖形参集合、共同坐标轴、是否需要会话、所需执行位置和跨步状态。纯叶节点使用实际签名。组合输出沿 Export 进入被调定义，把依赖的形参逐个替换为本次 Argument，再沿同层输出回溯。共享定义的要求可以复用，具体依赖在每个 Call 上代入。
3. [需求传播](../../../crates/zipzi-core/src/function/schedule.rs#L198)和[会话分析](../../../crates/zipzi-core/src/function/requirements.rs)读取同一份依赖信息。请求多个输出时按并集安排工作，各输出独立判断有效性。先检查端口存在，再检查当前请求的上下文。若请求包含需要宿主的输出，独立采样整次明确失败，不返回一半结果。
4. [角色联动计划](../../../crates/zipzi-core/src/function/controls.rs)把实际读取的参数、来源端口、应用权重、同属性前序写入纳入排序。动态权重的要求属于应用，不能污染纯输出。只取 Q 时不要因 P 的上游误报反馈环。若按整次 Call 合并步骤引入假环，拆成端口依赖和共享的纯计算步骤，仍拒绝真实的读写闭环。
5. [详细采样](../../../crates/zipzi-core/src/function/program.rs)与[普通推进](../../../crates/zipzi-core/src/function/playback.rs)共用同一份已编译规则。工作区按槽位记录未请求、未激活或有效值。保留每个输出对应的来源路径，原有 Axis 调用未激活时的实参前缀仍可检查。一次只查看实参时显式请求对应端口，不为显示未使用端口偷偷执行宿主。

**求值约束**

- 某个必需实参为 Inactive 时，只让依赖它的计算未激活。合法零值仍然有效。Lerp 的三个实参仍按原规则参与，不能因 k 为零就略过一个必需来源。稀疏首键前的应用规则继续在贡献处处理。
- 图错误、非有限结果或无效区间必须携带调用路径和端口。对实际请求中发生的错误，丢弃整次候选，保留上一次发布的帧和状态。未请求分支的运行时错误不应触发。
- 同一执行位置、同一次激活、同一步、同一调用的共享生产者只执行一次。只在输入和求值位置一致时复用。联动或其他阶段已经取得的值交给后续消费者时保留原采样位置，禁止用物理后的值重算同一次联动。
- 沿用当前深度 64 和展开调用数 100,000 的限制。端口依赖采用局部索引和稀疏集合，按实际边数计入编译预算，禁止预先复制所有嵌套路径。数值编辑可复用不变的布局。改签名、单位、接线、目标、执行顺序时重新编译受影响的定义及调用者，旧帧仍按身份拒绝。

## 提取与重接

### 让命令各自表达一个动作

在 [FunctionEdit](../../../crates/zipzi-contract/src/function/edit.rs) 中明确以下职责。允许 UI 把多条命令组装成一次 Draft。用户看到一次确认，底层仍可独立测试每一步。

| 作者操作 | 目标命令 | 只做什么 |
| --- | --- | --- |
| 插入函数 | `AddCall(owner, id, function, arguments)` | 创建本次调用，不生成导出或应用 |
| 接线 | `SetArgument` / `SetArguments` | 修改本次使用的局部来源，保留被调定义 |
| 对外提供结果 | `ExportOutput` / `ReplaceOutput` / `RemoveOutput` | 按真实输出端口管理 Export，保留外部引用的稳定 ID |
| 写到属性 | `Apply(instance, id, export, target, composition)` | 创建或替换一个明确的应用。现有的混合、顺序和权重仅在显式修改时变化 |
| 采用默认目标 | `ApplyPreset(owner, call, selection)` | 从调用对应的目标预设或明确指定的源实例生成导出和应用，预览全部写入 |
| 解除写入 | `RemoveApplication(instance, id)` | 删除指定应用，保留仍有消费者的导出和定义 |

5.2 先拆出创建调用和采用预设，目标写入用当时已支持的类型实现。5.3–5.4 再将属性连接与应用收敛至共同的命令规划器。内部同步替换 `AddCall.outputs` 和 `ExposeOutputs` 的调用处。原本显式空列表的地方只创建 Call，原本省略输出的地方明确选择“应用所有适用预设”。动作事件和重置继续归根播放器管理。普通运算和无预设的库函数始终可以只取值。

预设按**预设条目身份**选择。一个输出可能同时写到两个不同目标，不能用输出 ID 集合吞掉第二个目标。新调用使用新的应用 ID，保留选择顺序和显式端口映射。应用引用的局部权重若无法映射到新作用域，预览必须要求指定来源。只有端口确实不存在才报 `MISSING_FUNCTION_OUTPUT`。没有预设时显示“此函数没有默认目标”，并提供“只取值”和“选择属性”。

### 两种提取范围

- **仅提取选中部分**为默认操作。只移动选中的局部调用。所有跨入选区的不同来源成为传值输入，所有跨出选区的结果成为导出。
- **包含上游**沿 Argument 的调用输出向前遍历，在父级输入和常量处停止。保留现有[上游遍历](../../../crates/zipzi-core/src/state/function_data/edit/extract.rs)的选择能力。确认前列出实际要移动的额外调用，用户可以切换回精确选区。

第一批允许在库内同一 Composite 中提取签名明确的纯标量计算，包括 ScalarOp、ScalarGrid、带签名的 Curve 以及仅由这些计算构成的纯组合。检查完整被调定义，禁止把宿主注册、时间区间副作用、求解器历史或实际应用搬进子函数。只有常量且有可观察输出的纯选区可产生零输入函数。没有任何外部读者和公开输出时提示先导出结果。Mesh 继续用现有的专用提取路径。

### 精确提取算法

下列步骤以同一个冻结版本为输入。定义 S 为最终选区，父级的输入、导出 ID、实例、应用、模板以及未选 Call 的 ID 都保持稳定。

1. **检查选区。** 校验所有者、局部 ID、纯度、引用、锁与预算。若路径从 S 离开又返回 S，收缩为一个 Call 会形成调用环。例如 A → B → C 只选 A、C 时，返回具体的 A → B → C 路径，允许作者显式补选 B。不得为了成功而偷偷扩大选区。
2. **列出边界。** 逐一访问 S 内调用的实参。同一父级输入按 `input_id` 去重，同一外部调用输出按 `(call_id, output_id)` 去重。来自不同调用的相同定义不能合并。字面量跟随原实参留在子函数内，已有内部边保持不变。若需要把常量做成输入，使用显式“公开为输入”操作。
3. **创建端口。** 每个跨入值生成同单位 Value，父调用的对应实参保留原 Argument。按父级调用列表的顺序遍历选中调用，再按被调定义的形参顺序访问实参，以首次使用的顺序排列跨入值。例如 [Lerp 的端口顺序](../../../crates/zipzi-contract/src/function/scalar.rs)为 a、b、k，跳过字面量 a 后依次生成 gain、strength。每个跨出结果至少有一个导出。已有多个公开别名时保留全部外部 ID 和显示名，内部读者复用确定的转发端口。
4. **替换调用。** 在父级第一个被选调用处插入新调用，其他未选调用相对顺序不动。对外部消费者和父导出逐个重接。选中调用在子函数内保留局部 ID、被调定义 ID、键和样本身份。共享上游只计算一次。新定义的默认目标为空，角色上已有的目标仍在原实例。
5. **重编译并比较。** 在同一 Draft 中检查新旧公开签名、读写集合、顺序、会话要求和依赖环。预览返回旧路径到新路径的映射、端口表、共享影响和当前坐标的数值差异。边界无法无损表达时整次拒绝，不能用当前帧取样值代替来源。
6. **发布与返回。** 预览生成的稳定 ID 随确认提交，版本失效时重新规划。一次发布产生一份 WriteSet 和一条历史。正在编辑的函数标签按路径映射恢复选中项、横轴和固定切片。Undo、Redo、保存重开后跳转到对应源，不用显示名猜路径。

**验收样例 A**　只选 `eyeRatio` 时应得到如下结构。下面的 `result` 是新子函数的公开输出，父级的原 ID 仍为 `eyeRatio`。

```text
Soften(gain [Ratio], strength [Weight])
  eyeRatio = Lerp(1 [Ratio], gain, strength)
  export result = eyeRatio.value

SmileResponse(smile, strength)
  narrow = NarrowEyes(smile)
  soft   = Soften(narrow.gain, strength)
  cheek  = Lerp(0 [Control], smile, strength)
  export eyeRatio = soft.result
  export cheek    = cheek.value
```

独立调用 `Soften(0.6, 0.5)` 得 0.8，`Soften(1.4, 0.5)` 得 1.2。回到角色，固定 Joy 为 1、Smile 输入为 0、EyeOpen 输入为 0.5、力度为 0.5。联动后 Smile 为 0.8，EyeOpen、Cheek 均为 0.4。独立采样 `SmileResponse(1, 0.5)` 则得到比例 0.75 和脸颊 0.5。两种验收使用不同的 Smile 坐标。

另做一份测试，把小型纯子图在测试中内联，对比平铺、精确提取和包含上游三种图。保持数值、激活状态、所需上下文、下游物理输入和每次调用的实际执行次数可解释。提取自然会增加路径层级，按路径映射比较。用户侧的通用内联命令不作为本版交付条件。

## 属性与应用

### 一个属性可以接受什么

从现有 [FunctionBinding](../../../crates/zipzi-core/src/function/program/connections.rs#L120) 扩展。增加从冻结文档解析出的只读属性描述，供 Runtime、SDK、编辑器和提交校验共用。下列结构描述查询结果，工程中只持久化实际接线和目标。

```rust
struct PropertySlot {
    address: PropertyAddress,
    unit: Unit,
    domain: Option<Domain>,
    read_at: ReadPosition,
    write_at: Option<WritePosition>,
    sources: SourceCapabilities,
    composition: CompositionPolicy,
    disconnect: DisconnectPolicy,
}
```

地址使用带类型的变体。典型地址有 `Argument(owner, call, port)`、`ApplicationWeight(instance, application)`、`Parameter(character, parameter)`、`Constraint(rig, constraint, channel)`、`BoneLocal(rig, bone, channel, position)` 和 `ExpressionEntry(expression, entry)`。动作引用的采样时间用其 Call 的 time 实参定位。当前阶段、单位、锁和引用由快照解析，不信任客户端提交的权限或能力描述。

| 属性 | 首批来源 | 目标规则 | 解除后 |
| --- | --- | --- | --- |
| 普通 Call 实参，含 Motion.time | 常量、父输入、相容的同层输出 | 按端口单位、轴域和调用上下文检查 | 必填端口选择合法的替换值。可逆的单层映射可接回原来源 |
| 参数应用 | 角色根导出的标量 | Overwrite、Add 取 Control，Multiply 取 Ratio，按应用顺序混合 | 仅移除选定贡献 |
| 应用权重 | Weight 常量或同层输出 | [0, 1]，独立检查反馈和执行位置 | 显式恢复权重 1 |
| 手动 Slider.Time | Seconds 常量或纯输出 | 一个函数来源，轨道和前序 Slider 可改变实际读数 | 恢复其余来源及 Setup |
| Slider、IK、骨骼物理的 Mix | Weight 常量或纯输出 | 一个函数来源，[0, 1] | 保留原约束配置 |
| 骨骼物理 Wind | Control 常量、可见的角色参数或纯输出 | 按弹簧实际读取的时刻取值 | 保留原 Wind |
| 角色骨骼局部旋转 | Degrees 输出 | 5.4 开放相对基础姿势的有权重角度偏移 | 恢复其他写入和基础姿势 |
| 表情条目 | 原固定值、激活曲线或纯函数输出 | 5.5 按表情混合方式确定单位，沿用队列 | 显式选回固定值、曲线或删除条目 |
| 骨架有序调用 | 当前位置允许的只读输入、常量、纯输出 | 5.6 先写局部旋转 | 移除这次有序调用或指定应用 |

单个参数既可有多个应用，也可能是其他调用的输入。界面中的“替换”必须带应用 ID，“添加”才创建新的贡献。选择一个目标后先按混合方式确定接收单位，例如参数自身是 Control，但乘法应用需要 Ratio。事件、PhysicsReset、附件切换、任意 Transform / Path 通道、IK Softness 和未开放的物理字段不进入标量候选。

### 一次改线如何完成

1. **定位。** 从选中的属性和当前编辑路径解析地址，显示来源、单位、阶段、设定值及上一帧的实际结果。定义视图只有试算上下文时明确标出“试算”。
2. **选来源。** 按当前作用域分页列出合法来源、可以显式转换的来源和被拒绝的原因。允许创建常量、曲线、运算或标量表的地方才显示相应操作。不能让属性菜单和连接图分别维护白名单。
3. **规划。** 接收地址、意图和选择的来源，生成有序编辑命令。目标原生接受 Argument 时直接记录。目标通过根导出写入时，数值常量生成有明确身份的 `ScalarOp::Constant`。对于只接受输出的 Control 目标，直接参数来源通过一个明确的同单位传值运算转发。两种适配都要可追踪、可编辑，预览列出新增记录。单位转换始终由作者确认 Remap 的区间。
4. **校验与预览。** 使用[同一套编辑预览](../../../crates/zipzi-editor-core/src/authoring/functions.rs)执行真实 Draft。重新检查版本、路径、单位、范围、锁、阶段、循环和资源预算。展示新增调用、替换目标、共享读者、可能覆盖该值的轨道和前后数值。失败时保留文档、选区、已呈现结果和历史。
5. **确认或取消。** 确认时发布整批。只替换一个应用时保留它的 ID、顺序、目标和未主动修改的权重。旧导出有其他读者时单独分出新导出。取消、切换文档和过期回调都丢弃候选。断开不能把观测值写回 Setup，也不能删除共享源或用户命名的定义。

约束的“设为固定驱动值”和“编辑 Setup”是两个操作。前者允许输入 0.4 秒并形成局部调用，解除后原始时间仍在。5.0 先修复这种已有接法的追踪，5.3 再开放便捷输入。底层约束命令只接收已解析的输出引用或断开，消除“类型允许三种，执行只接受一种”的歧义。

### 应用规则与权重

保留有序 Application 列表。每个目标选择自己的混合策略，列表位置是同一目标的写入次序，不另存一份容易失配的 order。下表中 b 为本次接收到的基础值，x 为来源，w 为已验证的应用权重。

| 角色参数模式 | 输入单位 | 写入前计算 |
| --- | --- | --- |
| Overwrite | Control | `b + (x - b) × w`，满权重直接取 x |
| Add | Control | `b + x × w` |
| Multiply | Ratio | `b × (1 + (x - 1) × w)` |

沿用 [blend_control](../../../crates/zipzi-core/src/function/controls.rs#L501) 的浮点计算顺序、非有限检查和每次写后的域处理。来源或权重未激活时跳过该应用，w 为 0 时保留 b。函数参数、应用权重、Grid 样本权重和宿主淡化分别记录，避免重复乘算。

**验收样例 B**　打开[二维权重表](../../../fixtures/function/scalar/grid-v53.zipzi)，Joy 和 EyeOpen 都为 1，AngleX、AngleY 在中心。属性检查器应能展开以下计算。

```text
EyeOpen                                         0.92
  本次写入前                                    1.00
  SmileResponse
    NarrowEyes.gain                              0.60
    strength                                     0.50
    eyeRatio = Lerp(1, 0.60, 0.50)              0.80
  应用 Multiply
    权重表四角                    0 / 0.2 / 0.6 / 0.8
    中心权重                                    0.40
    写入变化                                   −0.08
```

**验收样例 C**　在有骨架的测试工程建立一个输入 x 的双输出函数，输出 `amount = x` 和 `turn = Lerp(0°, 20°, k)`，k 由 x 显式映射到 Weight。令 x 为 0.5，第一项覆盖参数到 0.5，第二项以 0.5 权重给基础角 10° 增加 5°，结果为 15°。首批旋转按[既有局部偏移](../../../crates/zipzi-core/src/evaluation/bones.rs#L339)扩展，基准为这组骨骼应用开始前的局部姿势，同一通道多个有效写入仍按原顺序选用，未激活或零权重不覆盖前一项。禁止把角色参数的乘法规则套到角度上。

同一次调用跨越联动和骨骼读取时，应在编译计划里列出该次调用实际需要保留的端口。以联动时的输入计算并留存后续要用的纯值，骨骼阶段只写入一次。若某输出必须等物理后输入才可得，则要求显式创建另一处调用。测试要同时检查两个目标、共享计算次数、单独断开、撤销以及骨架预览与正式播放的一致性。

## 表情与骨架

### 保持宿主顺序

```text
动作及已启用的交互输入和效果
  → 表情队列取值与淡化 → 已启用的呼吸 → 角色联动 → 角色物理
  → 后续形态与骨架读取

骨架基础局部姿势与动画通道
  → 有序步骤 0 → 有序步骤 1 → … → 最终世界姿势与蒙皮
```

图中的箭头表示数据可见性。各宿主沿用原时钟。角色物理、骨骼物理子步和画面采样可能各有自己的读取位置。一次逻辑步内不为检查器重复求解，也不把上一帧的值当作本步尚不可见的输入。

| 想建立的依赖 | 决定 |
| --- | --- |
| 表情输入读取该步动作后的 Smile | 允许，读进入表情队列之前的参数快照 |
| 表情输入读取本步角色联动才生成的 Smile | 拒绝“联动后”的读点，若读同名参数的表情前值则明确显示该位置 |
| 联动后 EyeOpen 进入物理 | 保留现有顺序。读取物理结果不会再触发同一步的角色联动 |
| 同一联动结果用于蒙皮前的形态 | 复用已保留的端口。需要按帧末参数重新采样时使用独立调用 |
| 约束 A 写入后，B 读取该骨骼当前角度 | 在 B 的位置允许。读取指定的未来步骤或要求回头重跑 A 时拒绝 |
| 子动作事件、PhysicsReset 接到数值端口 | 拒绝。区间副作用由根播放器管理 |

### Happy 调用 SmileResponse

[表情源](../../../crates/zipzi-core/src/state/expression_source.rs)目前将一个条目、一份数值和一个 Call 放在一起。支持多输出后，**按表情根持有一次调用，按条目持有一次应用**。表情条目继续拥有稳定 ID、参数目标、混合模式和扩展字段。一个调用可以供多条应用使用，断开一个条目不能删除其他条目的输入。

```text
Happy（本次激活经过的秒数 t）
  smile    ← 表情前的 Smile
  strength ← 本地力度曲线(t) [Weight]
  face     = SmileResponse(smile, strength)
  eye      ← face.eyeRatio   Multiply  → EyeOpen
  blush    ← face.cheek      Overwrite → Cheek
```

- 激活时间沿用[表情时钟](../../../crates/zipzi-core/src/state/expression_source/curves.rs)的起点，时间轴由各自采样器限制。纯函数也可以直接接收未经曲线时长截断的激活秒数。两次播放同一个 Happy 时，经过的时间、淡化和工作区按激活实例隔离。
- 在[表情管理器](../../../crates/zipzi-animation/src/expression.rs)里先取得进入队列时的参数，再按本次激活求出选中的贡献。保留同一表情内首条匹配、跨表情顺序、旧条目淡出、目标限幅和管理器权重。函数不直接写角色，力度曲线不再乘一次队列淡化。
- 先按条目身份判定首条匹配。其来源未激活时沿用缺少该贡献的中性处理，不提升另一条原本被遮蔽的重复记录。其他有效输出继续参与。追踪列出条目 ID、激活序号、局部时间、函数原值、淡化权重和管理器最终写入。
- 原固定值和激活曲线保持可编辑，更新首值时保留后续键。条目已连接函数时，普通数值编辑必须指向来源或显式断开，禁止把函数投影成初始常量写回。独立预览、动画回放和私有导入场景分别验证，私有场景不能再贡献一次。

**验收样例 D**　建立独立 Happy 测试，移除测试角色上原本直连眼睛和脸颊的两处应用，保留库定义。表情前 Smile = 0.8、EyeOpen = 1、Cheek = 0。局部曲线在 0、0.5、1 秒分别为 0、0.5、1。单次激活、满淡化权重时，眼睛和脸颊应依次为 (1, 0)、(0.8, 0.4)、(0.6, 0.8)。再把同一表情安排在两个时刻，分别核对每次激活的原值，并与现有队列使用等值贡献的回放比较。检查向前、回拖、缓存淘汰和重新打开后的结果。

### 在 Head IK 后执行 LookAt

由[骨架宿主](../../../crates/zipzi-core/src/skeleton/rig.rs)在现有有序步骤中插入一个有自己 ID 的函数调用。它有明确的读集合、写集合和执行位置。沿用 [StageBinding](../../../crates/zipzi-contract/src/function.rs#L26) 指向该次使用的实例，顺序只存在于骨架列表。首批只允许无状态的标量计算，读取当前位置可用的局部旋转、已发布的参数和常量，写入指定骨骼的局部旋转偏移。禁止递归启动骨架求解、修改事件队列、写回已经消费的参数或访问任意可变姿势。

```text
有序步骤
  Head IK
  LookAt(angle ← Head.local.rotation, amount ← 0.5, offset ← 5°)
    eye = Lerp(0°, angle + offset, amount)  → Eye.local.rotation 增量
    lid = eye × 0.5 [Ratio]                 → Lid.local.rotation 增量
  后续约束
```

1. 绑定时校验骨架身份、局部空间、角度单位、源可见性、皮肤激活条件和读写集合。对“当前位置”与“必须在某约束之后”分别表达。后一种保存前置步骤 ID，若移动破坏依赖则拒绝并说明原因。第一批禁止同一步重复写同一通道。
2. 执行时在任何写入前一次取得这次调用需要的值。未激活骨骼的读数标记不可用，只有依赖它的输出跳过。先完成整次纯计算和目标检查，再按应用顺序合成到进入该步的局部角度。更新受影响的世界矩阵和后代，后续约束读到新姿势。
3. 追踪记录步骤 ID、输入骨骼、读取前局部角度、输出、应用权重和写后姿势。单独试算 LookAt 可以直接提供三个值。查看角色中的这次使用必须在对应求解位置取值。
4. [现有 Slider](../../../crates/zipzi-core/src/function/slider.rs) 保留 Motion 引用、单一 time 轴、循环、加算、可消费通道和事件隔离。新有序调用不伪装成 Motion。两者复用位置检查、读写观测及顺序校验。只有证明所有 Slider 专用行为等价后，再评估将它作为创建预设。

**验收样例 E**　选择可得到稳定角度的单骨 IK，Head 初始局部角为 0°，IK 后为 15°，Eye 和 Lid 初始局部角均为 0°，写入权重为 1。上例执行后分别为 10° 和 5°。将只要求“当前位置”的调用移到 IK 之前，结果应为 2.5° 和 1.25°。撤销恢复原顺序。再加一个依赖 Eye 的后续约束，验证它观察到更新后的世界矩阵。另测禁用、非活动皮肤、镜像父骨、重开、重复求值和失败时无部分写入。

## 工程与接口

### 一份原生格式

按[仓库约定](../../../AGENTS.md)和[现有工程边界](../../../crates/zipzi-project/README.md)，Function v1–v5 在这条未发布分支共用 [v53](../../../crates/zipzi-project/src/codec/mod.rs)。普通保存、另存和升级副本走同一 writer。**完整现有 v53 必须直接打开并保持原语义。** 新能力用不歧义的类型变体或有明确缺省语义的字段表达。不给每个阶段增加文档版本、临时读取器、设置迁移或重复存储。若将来 v53 已对外发布，再按届时的文件兼容承诺单独决定版本。

| 内容 | 存储决定 | 拒绝的情况 |
| --- | --- | --- |
| 输入 | 保持 `inputs[].domain`。现有 control、degrees、weight、seconds 编码直接表示 Axis。新增 `{"kind":"value","unit":"ratio"}` 等带单位的传值变体 | 重复单位、非法轴字段、把 Value 当作参数注册或占用 Motion 时钟 |
| 调用与提取 | 继续使用 calls、arguments、outputs 和目录标签。提取方式、旧路径映射与当前选区均不写入工程 | 悬空局部引用、改名导致的端口错配、重复 ID、依赖环 |
| 参数、约束、骨骼 | 保留现有目标和 control 的原含义。约束用实例与标量通道共同识别。为明确的局部旋转应用增加可选权重，缺省为原来的满权重。运行时从目标和权重推导混合策略 | 把 control 用于约束、给不支持的通道加权、权重引用越过作用域 |
| 表情 | 表情根保存局部 Call、Export 和有序 Application，条目扩展按应用 ID 关联。已有单条常量和曲线保持原记录。引用库定义时只存 function_id | 阶段冒用、条目丢失、将共享函数误认为表情私有叶节点 |
| 骨架步骤 | 在已有的骨架约束序列中扩展一个带 StageBinding 的有序函数步骤，引用根实例。读取来源和目标用有类型的 Driver 与应用表示 | 非法阶段、未知骨骼、前置依赖倒置、重复注册、无法由该步骤消费的输出 |

以下仅展示同一份 v53 输入列表中的两种合法记录，名称和 ID 均为示意。

```json
[
  {
    "id": "gain",
    "name": "比例",
    "domain": { "kind": "value", "unit": "ratio" }
  },
  {
    "id": "strength",
    "name": "力度",
    "domain": { "kind": "weight" }
  }
]
```

上面的力度是作者显式声明的 Weight 轴。精确提取自动生成的力度端口应写成 `{"kind":"value","unit":"weight"}`。同一字段在一种记录中只表达一种意图。新增记录不能指望旧开发构建识别，需继续使用旧构建时保留原件。

### 阶段引用与加载

[现有阶段读取器](../../../crates/zipzi-project/src/codec/functions/stages.rs#L358)会从全图取走阶段根调用的叶节点，表情按 calls 与 applications 一一配对。该假设无法表达共享纯组合或一次调用的多个消费者。5.5 之前先调整所有权校验。

1. 在有界解析后建立定义、实例、目录和注册的索引。先检查所有者唯一性、命名冲突和预算。用注册记录确定宿主身份，禁止按名称前缀猜归属。
2. 阶段根仍由对应注册消费一次。宿主独占的叶节点继续由注册校验。可复用纯定义由全图持有，阶段只解析引用，不能因先读某个表情就把共享定义移出库。对多次到达的定义分别统计存储成本和调用展开成本。
3. 表情用 `application.output_id → export → call → definition` 解析，不再依靠数组 zip 配对。普通 Character、Motion、Slider 以及其他阶段仍执行各自的布局检查。检查未使用定义和模板，禁止宿主专用节点绕过注册。
4. 完成链接和目标校验后重建源记录，再与原始有类型图比较。保留共享身份、顺序、资源、扩展、原始导入信息和编辑状态。检查失败不发布半份文档。保存前运行相同的验证。

历史兼容范围沿用当前读取器，覆盖 v22–39、v41–48 和完整 v53。v25–37 含旧骨架附件记录的例外继续拒绝。保持 v40、v49–52、错误版本头和缺少必要记录的临时布局不被接纳。历史 reader 只处理原有范围。导入 Live2D、Spine 或其他源格式后保留原算法与可回写信息。目标格式无法表达函数、阶段或共享关系时，由[导出预检](../../../crates/zipzi-core/src/state/function_data/wiring.rs#L648)指出首个阻塞的对象、应用和路径，发布前停止。不得静默改写为某一帧的常量。

### 从契约到界面

| 层 | 首要修改位置 | 负责交付 |
| --- | --- | --- |
| Contract | [Function](../../../crates/zipzi-contract/src/function.rs)、[编辑命令](../../../crates/zipzi-contract/src/function/edit.rs)、[查询](../../../crates/zipzi-contract/src/kernel_wire.rs) | 端口、地址、应用与请求结构，明确必填字段和合法组合 |
| Core | [链接器](../../../crates/zipzi-core/src/function.rs)、[Program](../../../crates/zipzi-core/src/function/program.rs)、[编辑](../../../crates/zipzi-core/src/state/function_data/edit.rs) | 唯一的语义校验、接线规划、编译执行、事务和依赖失效 |
| Project | [原生读写](../../../crates/zipzi-project/src/codec/functions.rs)、[阶段读写](../../../crates/zipzi-project/src/codec/functions/stages.rs) | 文件边界、所有权、限额、重建比较和可追溯的导出失败 |
| Animation | [回放](../../../crates/zipzi-animation/src/motion_preview.rs)、[表情](../../../crates/zipzi-animation/src/expression.rs)、[追踪](../../../crates/zipzi-animation/src/function_trace.rs) | 激活、宿主位置、隔离回放与真实写入记录 |
| SDK / Runtime / Python | [作者命令](../../../crates/zipzi-sdk/src/authoring/commands)、[查询分派](../../../crates/zipzi-runtime/src/query.rs)、[Python 测试](../../../crates/zipzi-python/tests/test_kernel.py) | Rust 和生成客户端同步，Local、Connected、Draft 与已发布快照的行为一致 |
| Editor | [文档预览](../../../crates/zipzi-editor-core/src/authoring/functions.rs)、[连接图](../../../crates/zipzi-editor/src/panels/timeline/flow_edit.rs)、[检查器](../../../crates/zipzi-editor/src/panels/properties/functions.rs) | 显示同一规划结果，处理确认、取消、定位和撤销，不重复实现兼容性规则 |

内部 API 调整与所有调用方、生成文件、示例和参考文档同批提交。更新能力声明和协议校验，旧形状的请求明确失败。生成文件从契约重新生成，不手改客户端来掩盖漂移。调用方传入的 ID、分页、取消和响应大小继续受 Runtime 约束。

## 分阶段实施

每阶段先加入能区分新旧行为的测试，再接通最小的作者操作。以下编号可作为提交拆分建议。每个对外可用的改动同步更新所需的契约、实现、调用方和读写测试。尚不能保存的实验先留在测试构造器中。

### 5.0　修复实例查询和来源追踪

1. **冻结对照。** 用 [Slider](../../../fixtures/function/scalar/slider-v53.zipzi) 固定归档中的定义、两个 Motion 实例及驱动。用 SDK 建立 0.4 秒的 Constant 调用，记录查询、采样及实际追踪的矛盾。保留“有参数输入”和“没有参数输入”两条路径。
2. **按身份拆分查询。** 改 [Runtime 查询](../../../crates/zipzi-runtime/src/query/functions.rs)和 [来源索引](../../../crates/zipzi-core/src/function/program/sources.rs)。覆盖无实例的库函数、定义与实例 ID 不同、多次引用、同名局部 Call 及多个通道。已有宿主不允许的多实例布局只做内存查询测试。
3. **在读取处观测。** 给骨架求解的读值过程增加可选观测，连到 FunctionTrace 和结果检查器。保留原有 SliderStep、写入次序和子步信息。记录函数、动画、Setup 和前序写入的关系。
4. **验证过期结果。** 查询 Draft，取消后与正式文档对比。连续请求不同帧并交换回调顺序，使用[已有结果预览测试](../../../crates/zipzi-editor-core/tests/cases/function_playback.rs)确保旧响应不能覆盖新帧。

**完成条件**　两个 Clock 可分别查询。0.4 秒常量来源正确归类且被使用。用 [Slider 优先级测试](../../../crates/zipzi-sdk/tests/function_timeline.rs#L1145)核对 0.5 秒对应 X = 15、轨道 0.75 秒对应 X = 17.5、解除后 X = 10。打开和关闭追踪的姿势、事件及物理步数一致。此阶段没有原生文件变更。

**5.0 实施记录**　实例驱动和应用由 `FunctionInstance` 或 `FunctionInstances` 查询，调用位置使用 `FunctionLocations` 分页。通过 `FunctionCallAddress` 区分定义内的局部调用和实例路径。Python 客户端可检查 `function_inspection`，见[查询用法](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md#inspect-a-function-and-its-uses)。骨架追踪中的 `candidates` 记录候选值，`reads` 记录求解位置和实际通道，`constraint_decisions` 关联本帧参与情况。弹簧积分读数保留在 `simulation` 中，姿势求解保留在 `rig` 中。沿用 v3、v4 的 Slider 样例，未新增原生字段。回归入口为 [SDK 的 constraint_input 用例](../../../crates/zipzi-sdk/tests/function_timeline.rs)、[Local 与 Connected 的 test_function_v5 用例](../../../crates/zipzi-python/tests/test_kernel.py)和[编辑器乱序回调](../../../crates/zipzi-editor-core/tests/cases/function_playback.rs)。

### 5.1　增加传值端口和按输出求值

1. **输入契约。** 给六种 Unit 增加 Value 端口，接入签名批量编辑、独立试算、候选查询和 v53 读写。Axis 专用消费者显式要求合法的轴。模板没有坐标轴时允许从数值表编辑。
2. **编译依赖。** 先完成每个输出对形参的依赖，再同步替换需求传播、会话分析、联动排序和反向索引中遍历所有实参的逻辑。保留整图静态校验和稳定的错误顺序。
3. **执行与留存。** 对齐普通播放、详细采样、上下文采样和已保留结果。测试混合 Axis / Value、部分未激活、无输入、未使用的宿主来源、重复读同一个输出、保留旧帧后再编辑。
4. **交叉检查。** 建立小型确定性测试图，枚举单输出、全部输出和相反的输出顺序。对照[现有标量测试](../../../crates/zipzi-core/src/function/program_tests/scalar_ops.rs)和[会话测试](../../../crates/zipzi-core/src/function/program_tests.rs)，分别检查坐标转换、单位不匹配、无效权重、超限和真实反馈环。

**完成条件**　两条独立输出反例的每列达到预期。Ratio 1.4、负 Distance、超过子曲线时长的原始 Seconds 均能无损通过传值端口，只有明确的消费者执行限制。已有坐标轴、时间循环、未激活和缓存回放对照通过。普通和详细路径不因只查询某个兄弟输出而改变结果。

**5.1 实施记录**　v53 增加 `Domain::Value { unit }`，已有四种域保留轴语义。编译器为传值输入记录稀疏依赖，角色联动按各输出实际的前序写入排序。保留结果按端口复用。独立查询仍需完整签名，向下检查局部实参时只追溯这次检查需要的来源。Python 入口见[传值端口](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md#pass-a-scalar-without-an-axis)。对照用例覆盖[求值与反馈](../../../crates/zipzi-core/src/function/program_tests/value_inputs.rs)、[无轴编辑](../../../crates/zipzi-editor/headless_tests/ui_performance/function.rs)和[两种 Python 会话的往返](../../../crates/zipzi-python/tests/test_kernel.py)。

### 5.2　精确提取和显式应用预设

1. **拆命令。** 盘点动作插入、工作台、SDK 和 Python 示例中的 AddCall 使用处，逐个说明是否采用默认目标。将真实导出与目标预设分开查询和预览，覆盖两个目标共用一个输出的情况。
2. **先做纯规划。** 在 [extract.rs](../../../crates/zipzi-core/src/state/function_data/edit/extract.rs) 生成选区、跨界连线、端口、路径和影响列表。在调用层次会成环时返回具体路径。拒绝跨所有者、悬空端口、宿主节点和已失效选区。
3. **接入工作台。** [连接视图](../../../crates/zipzi-editor/src/panels/timeline/flow_edit.rs)支持“仅选中”和“包含上游”。同一选区来回切换能准确更新预览。确认后可进入子函数、返回原路径、插入第二次调用并独立改实参。
4. **验证共享。** 为选中节点的外部读者补导出。测试两个父级输出别名、共享中间值、两个不同调用同一源、常量选区、改名和顺序变化。加入发布失败、Undo、Redo、重开后的引用检查。

**完成条件**　样例 A 通过。仅提取产生一个调用的子函数，包含上游产生两个调用的子函数。两种结果保留原角色应用和上游共享。对比提取前后的输出、错误归因和下游状态。形成可供作者独立试用的第一份构建。

**5.2 实施记录**　工作台插入、纯标量复用与 SDK 样例用 `AddCall` 显式传入实参。插入动作、映射动作、采用库预设或同步新增旋转目标时另发 `ApplyPreset`。动作写入明确指定来源实例，映射按应用 ID 选择。连接视图的多选和单行提取共用 [ExtractPure](../../../crates/zipzi-core/src/state/function_data/edit/extract.rs)，选择范围显式传入，预览显示移动调用、输入、转发端口和前后试算结果。单个公开出口在子函数中使用 `result`，外部 ID 不变。见[样例和复现步骤](../../../fixtures/function/properties/README.md)、[Python 调用方法](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md#extract-and-reuse-a-function)。

### 5.3　统一从属性选择来源

1. **抽取共同描述。** 先接已有的局部实参和应用权重，验证现有工作台的候选、映射和错误路径不变。再接动作时间和已有五种约束通道，最后接参数应用的增删与替换。
2. **共用规划与校验。** 让属性地址解析得到可用来源、转换、解除策略和执行位置。SDK 预检、Draft 提交和编辑器菜单都调用同一组规则。直接测试把不支持的来源绕过 UI 传入命令时能否被拒绝。
3. **把隐含步骤展示出来。** 预览列出生成的常量、转发或映射，提供进入来源和接回前一个来源的操作。新增纯标量恒等运算 `ScalarOp::Identity { unit }`，输入 x 与输出 value 同单位。用 Control 的恒等运算直接转发参数，测试负值和 1.4 均能原样通过，不能借用带隐式截断的 Remap。
4. **接通交互。** 从[约束检查器](../../../crates/zipzi-editor/src/panels/properties/constraint.rs)、参数面板和工作台进入相同的来源选择器，保留各处的焦点、读写权限和返回路径。显示绑定位置与最后一次被覆盖的原因。

**完成条件**　手动 Slider.Time 可从属性直接设为 0.4 秒，查询能定位生成的来源。改成曲线、被动画覆盖、解除和撤销都保持 Setup。权重反馈、角度直连秒数、自动 Slider.Time 等不可用操作在候选、提交和重开检查中结论一致。

**5.3 实施记录**　[属性解析](../../../crates/zipzi-core/src/function/program/properties.rs)按地址返回当前来源、单位、读取位置、解除方式及可能覆盖约束的轨道。约束检查器、参数菜单、连接视图和权重菜单共用[来源选择器](../../../crates/zipzi-editor/src/panels/timeline/source_picker.rs)。直接转发 Control 用 Identity，跨单位转换需明确选择 Remap 和区间。底层 SetConstraintInput 只接收 FunctionOutput 或断开。见 [Python 属性预检](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md#connect-a-property)和 [Slider 面板测试](../../../crates/zipzi-editor/headless_tests/ui_performance/constraint_workflow.rs)。

### 5.4　多目标应用与纯周期运算

1. **按目标声明混合策略。** 参数既有三种模式先通过新规划器，保留精度和顺序。单独扩展局部旋转偏移和权重。更新源路径、选择性重接、锁判断、复制、删除影响和导出预检。
2. **跨消费位置共享。** 接通角色联动、[骨骼基础姿势](../../../crates/zipzi-core/src/evaluation/bones.rs)和后续阶段读取，验证已有局部姿势输入与直接画布求值均只应用一次。新增计数测试，核对调用次数及读值发生在哪一步。
3. **开放周期计算。** 为纯标量运算增加以 Seconds 为输入、Control 为输出的 Periodic，复用 [BreathDef](../../../crates/zipzi-contract/src/function.rs#L60) 的参数校验与数值算法。时间必须显式传入，宿主呼吸预设继续管理交互时钟和目标。自动眨眼、物理和 Pose 继续由原宿主持有历史。
4. **验证一次编辑。** 从一个函数输出选择两个不同目标。调节调用力度与单独调节某个应用权重分别预览，检查未选择的兄弟应用和共享函数没有被改写。

**完成条件**　样例 B、C 通过。Periodic 取周期 4 秒、中心 0.5、振幅 0.25、相位 0，在 0 / 1 / 2 / 3 / 4 秒得到 0.5 / 0.75 / 0.5 / 0.25 / 0.5。关闭交互呼吸不应关掉由显式时间驱动的普通函数。旧呼吸预设和种子眨眼回放保持一致。

**5.4 实施记录**　局部旋转应用的可选 `rotation_weight` 接受 Weight 常量或同层输出。在骨骼检查器可按应用选择来源和权重。[联动阶段计数测试](../../../crates/zipzi-core/src/function/program_tests/scalar_ops.rs)验证骨骼读取复用已计算的端口。[双目标工程](../../../fixtures/function/properties/README.md)覆盖两种应用的独立编辑与追踪。Periodic 复用 BreathDef，显式接入 time，保持宿主时钟独立。

### 5.5　由表情使用库函数

1. **先改所有权。** 将表情的局部调用和条目应用拆开。阶段读取按输出引用还原，支持多个表情共用一份纯定义。既有常量、激活曲线、条目扩展及私有场景先完成原样往返。
2. **接入队列。** 给表情根提供本次激活时间和表情前参数的只读来源。每次激活复用一份调用结果，既有管理器只接收本次贡献值。控制权重、条目力度和表情淡化分开观测。
3. **增加作者入口。** 在表情检查器中选择函数和输出，明确映射到条目与混合方式。支持多条目一次绑定、只断开一条、编辑共享源和定位某次激活。禁止通过旧条目整表替换丢掉函数关系。
4. **回放与导出。** 扩展[表情调度测试](../../../crates/zipzi-animation/tests/motion_preview/expression_schedules.rs)。覆盖重复激活、同一帧不同激活、开始前、淡化交叠、取消、回拖、缓存失效，以及外部表情格式无法表达时的报错路径。

**完成条件**　样例 D 通过。两个表情引用同一份定义时，改共享键同时影响两者。改一个表情的实参只影响该处。删除仍被引用的函数被拒绝。保存重开后条目、路径、首条匹配、淡化和来源追踪都可复查。

**5.5 实施记录**　[表情根](../../../crates/zipzi-core/src/state/expression_source/links.rs)按条目 ID 解析输出，保留断开时恢复的本地常量或曲线。库定义只保存一次。[表情面板](../../../crates/zipzi-editor/src/panels/timeline/expressions/links.rs)可选择参数、常量、经过时间或线性力度曲线并分配多个条目，完整曲线可通过 [SDK](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md#use-a-function-in-an-expression) 传入。[Happy 工程](../../../fixtures/function/properties/README.md)与[回放测试](../../../crates/zipzi-animation/tests/motion_preview/expression_schedules.rs)覆盖独立预览、同帧重复激活、回拖和来源追踪。

### 5.6　骨架求解位置的函数调用

1. **定义有序步骤。** 在 [骨架约束模型](../../../crates/zipzi-contract/src/skeleton/constraints.rs)与原生阶段注册中加入可定位的纯函数步骤，更新创建、移动、删除、皮肤引用和锁检查。普通函数库不持有具体骨骼 ID。
2. **编译和求解。** 把读写地址绑定到当前骨架。用 [PreparedRig](../../../crates/zipzi-core/src/skeleton/rig.rs) 的准备过程检查后代更新、缺失引用、非活动骨骼和依赖。执行时使用同一姿势快照取输入，计算成功后集中写入。
3. **在列表中编辑。** 从 IK 后插入 LookAt，选择输入骨骼和输出通道，预览交换位置的影响。沿最终眼睛结果进入这次调用，看到当时读取的 Head 角度，返回时保留播放位置。
4. **隔离旧行为。** 重跑 [Slider 的原生往返](../../../crates/zipzi-project/tests/function_native/slider.rs)与 Spine Slider 测试。验证混合动作不会写回角色参数、子调用不触发根事件、已执行的约束不会重跑、后置写入不跨帧泄漏。

**完成条件**　样例 E 通过。非法移动、跨骨架输出、重复写入、未来值和含状态子调用均在发布前被拒绝。重开后步骤顺序、目标和世界姿势一致，追踪与无追踪回放一致。

**5.6 实施记录**　[约束列表](../../../crates/zipzi-editor/src/authoring/constraints/function.rs)按库定义提供可输出角度的函数。选择插入位置、局部角度来源、参数或常量，并为每个输出选择骨骼和权重。默认读取当前位置，也可指定必须在前的步骤。属性面板能重新绑定。把 LookAt 拖到 IK 前可预览，释放后只产生一条历史，取消不会写入。查看结果时，来源行显示当时的输入、求解序号、权重和角度，跳到约束后可返回原播放位置。

[编译和求解](../../../crates/zipzi-core/src/skeleton/constraints/function.rs)以骨骼所属 Part 为边界。每步先读取全部输入，筛掉不活动的依赖，再计算所有可用输出，检查合成结果后一次写入并更新世界矩阵。应用权重为 0 到 1 的常量。允许同一步读取并写入同一根骨骼，重复写同一通道会被拒绝。库调用只接受纯标量子图。原生 v53 用一个阶段绑定保存调用，普通函数库保留一份定义。Spine 和扁平导出拒绝丢失此步骤。参见 [LookAt 工程](../../../fixtures/function/properties/look-at-v53.zipzi)、[Python 用法](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md#run-a-library-function-after-ik)、[SDK 验收](../../../crates/zipzi-sdk/tests/function_properties.rs)和[编辑器测试](../../../crates/zipzi-editor/headless_tests/ui_performance/constraint_workflow.rs)。

## 回归与发布

### 交付证据

复用 [v4 三份工程](../../../fixtures/function/scalar/README.md)、[双束表情与物理](../../../fixtures/function/playback/README.md)和 [Blink](../../../fixtures/function/calls/README.md)。新增样例放在 `fixtures/function/properties/`，由 SDK 命令从固定输入生成，随各阶段提交生成步骤、预期输出、文件校验值和对应测试。保留基线样例原件。

| 证据 | 每次检查什么 | 阻止交付的情况 |
| --- | --- | --- |
| 数值与状态 | 平铺、封装、普通推进、详细采样和追踪回放。检查零值、区间端点、未激活、错误路径和求解位置 | 兄弟输出被连带跳过、归一化多一次、重复写入、追踪与实际读数矛盾 |
| 编辑完整性 | 预览、确认、取消、撤销、重做、独立复制、共享修改、锁、删除和过期版本 | 影响未选目标、未提交却改变历史、撤销丢失 ID 或作用域 |
| 接口一致性 | Rust、Python Local 和 Connected 分别读取同一份 Draft 和已发布版本，对比候选、错误码、输出与路径 | UI 可以确认而 SDK 拒绝、忽略输入、客户端生成漂移 |
| 文件往返 | 各支持版本打开，保存到当前格式，再打开。对新增样例再保存重开一次，比较图、注册、资源、键、顺序和数值 | 读取后缺字段、不同应用合并、共享变复制、写出后不能重开 |
| 失败边界 | 损坏端口、未知类型、伪造阶段、指向其他宿主、重复身份、环、超限和有损外部导出 | 部分发布、覆盖目标文件、静默改成常量或删除连接 |
| 播放与性能 | 正向、跳转、反复回拖、重复激活、缓存淘汰、取消、换文档。对照物理积分、事件、调用数和帧身份 | 查看来源改变了结果、复用错误帧、未开启追踪却构造完整轨迹 |

保留相同算法的基线浮点顺序。离散身份、调用次数、激活状态和应用顺序精确比较。本文的标量算例使用绝对误差 1e-6，骨骼角度与位移算例使用 1e-5，已有更严格的位级或轨迹对照继续执行。不要用最终画面大致相似替代逐步数值检查。

### 聚焦测试入口

从仓库根运行。以下为按改动选择的测试入口，检查输出中确实运行到了相应的用例。

```sh
# 5.0–5.2  查询、执行要求、提取、属性驱动基线
cargo test --locked -p zipzi-core --lib function::program_tests::
cargo test --locked -p zipzi-sdk --test authoring -- project_io::function_properties:: project_io::function_timeline::constraint_input
./tools/test-editor.sh fast function_playback::

# 5.3–5.4  调用、角色联动、格点和编辑入口
cargo test --locked -p zipzi-project --test function_native -- calls:: controls::
cargo test --locked -p zipzi-core --lib evaluation::selection::
./tools/test-editor.sh fast function_timeline::
./tools/test-editor.sh ui headless_tests::ui_performance::function::

# 5.5–5.6  表情、阶段注册、骨架与 Slider
cargo test --locked -p zipzi-animation --test motion_preview expression_schedules::
cargo test --locked -p zipzi-animation --test expression_preview
cargo test --locked -p zipzi-project --test function_native -- stages:: slider::
cargo test --locked -p zipzi-core --test skeletal_rig ik_calls_bind_the_chain_once
cargo test --locked -p zipzi-spine --test slider

cargo test --locked -p zipzi-sdk --test authoring ordered_look_at
./tools/test-editor.sh ui constraint_workflow::
./tools/test-editor.sh fast function_playback::

# 触及文件边界时，补充历史工程与 Function 工程往返
cargo test --locked -p zipzi-project --test native_compatibility
cargo test --locked -p zipzi-project --test function_bindings --test function_playback --test function_properties
cargo test --locked -p zipzi-project --test function_native frozen_projects_keep_graph_resources_and_order_through_two_saves

# 触及契约与生成客户端时
cargo test --locked -p zipzi-contract
uv run --locked python crates/zipzi-python/tools/generate.py --check
uv run --locked python tools/test_tools.py -p test_python_codegen.py
./tools/test-sdk.sh python
./tools/test-sdk.sh python-connected

# 触及编译、回放或缓存时，固定构建配置并记录前后差异
cargo test --locked --release -p zipzi-project --test function_costs -- --nocapture --test-threads=1
```

历史工程覆盖以[兼容测试](../../../crates/zipzi-project/tests/native_compatibility.rs)和[已有样例的两次往返](../../../crates/zipzi-project/tests/function_native/stages.rs)为起点。逐版本登记输入和重开结果，未覆盖的版本补构造用例。对 v53 的旧样例和含新记录的样例分别检查。用 [dev-python](../../references/dev-python.md) 写临时 SDK 对照时使用副本，临时输出放在 `target/python/scratch/` 或临时目录。

### 编辑体验与成本

- 两套布局都从实际入口完成一次“定位属性 → 选择来源 → 预览 → 确认 → 跳到共享源 → 返回 → 撤销”。覆盖窄面板、只读结果预览、跨文档、锁定对象及关闭后到达的输入回调。
- 新增连续输入复用同一编辑的现有预览。按[界面性能参考](../../references/ui-performance.md)在 [headless_tests::ui_performance](../../../crates/zipzi-editor/headless_tests/ui_performance/function.rs) 从真实控件进入。分别验证按下、至少两次移动、松开、取消和 Undo。每次移动同时核对候选、已呈现结果和相关控件，不重建无关投影，不通知整个编辑器。拖动提交只有一条历史，取消没有历史。
- 用 [function_costs](../../../crates/zipzi-project/tests/function_costs.rs) 固定 Joy、Smile、1 / 10 / 100 次共享调用。记录编译成本、稳态分配、耗时中位数与 P95、追踪额外成本和缓存占用。保持已有零分配路径，补充仅请求一个输出、两个目标共享、双表情和有序骨架步骤。对比同机同构建的相同工作量，不把 CPU 微基准当作窗口帧率。
- 涉及帧调度、渲染机制，或结构计数不能解释的交互退化时，在真实窗口做 Release 前后对照。需要 Metal 的验收留在 macOS，Windows 仍验证 UI 逻辑和文件往返。

### 2026-12-17 的验收记录

- 原生工程通过 48 个 Function 往返与破损输入测试、26 个兼容性测试，以及 v1、v3、v4 的 39 个回归测试。四份 v5 工程与旧工程共用两轮保存重开检查。
- 通过 144 个核心单元测试、29 个骨架集成测试、8 个 Spine Slider 测试、37 个表情和动作预览测试、34 个 SDK Function 测试。LookAt 在 IK 后输出 10°、5°，置于 IK 前输出 2.5°、1.25°。开启追踪得到相同的世界矩阵。
- 无窗口界面测试通过 45 个 Function 用例和 27 个约束工作流用例。编辑器核心另测来源往返及播放位置恢复。生成接口检查、Python Local 和 Connected 均通过。
- 默认跳过独立录制样例、手动骨骼编辑计时及依赖本地 char000202 资源的用例。未做真实窗口帧率或跨平台 GPU 验收。

[Release 成本测试](../../../crates/zipzi-project/tests/function_costs.rs)在本机单测试线程下采样 120 次。表中时间单位为微秒，括号为 P95。分配统计来自独立调用，包含返回值。普通推进与追踪分开计量。以下为本次快照，不能据此推算窗口帧率。

| 工作量 | 中位数（P95） | 每次分配次数 | 备注 |
| --- | ---: | ---: | --- |
| Joy 稳态推进 | 0.541（0.584） | 0 | 等价直接输入为 0.250（0.292），3 个检查点估算 42,462 字节 |
| Smile 稳态推进 | 0.750（0.792） | 0 | 等价直接输入为 0.291（0.334），3 个检查点估算 49,518 字节 |
| 1、10、100 个共享 Lerp | 0.083（0.125）、0.708（0.709）、6.750（6.792） | 均为 0 | 编译用时 12.375、18.084、107.209，保留 360、1,400、12,200 字节 |
| LookAt 单独试算，仅 Eye | 1.583（1.584） | 54 | 同时取 Eye 和 Lid 用时 2.167（2.209），分配 76 次 |
| Turn 定位并计算姿势 | 46.583（47.750） | 670 | 开启追踪为 120.084（125.083） |
| Happy 双表情定位并计算姿势 | 172.625（179.042） | 5,422 | 开启追踪为 255.000（262.000） |
| LookAt 定位并计算姿势 | 34.834（35.541） | 539 | 开启追踪为 116.125（120.042） |

三份新增宿主样例均在 0.5 秒取样，未建立检查点。完整姿势和详细采样仍会分配内存。结果追踪按需执行，常规播放不创建步骤读写记录。

### 合入与回退

首先交付 5.0 的追踪修复，建立可信的测量结果。之后每批记录基线提交、可复现工程、作者操作、实际测试数量、失败或忽略项、性能变化和仍未开放的目标。5.2 以前不以增加可连接属性数量衡量进度。5.4 以前不扩大宿主写入范围。5.6 以后再依据实际的重复需求评估通用激活接口和结构化值。

发现退化时先定位到具体阶段和输入工程，暂停依赖该能力的后续写入。可独立撤回未发布的编辑入口或执行计划改动，保留已经承诺的文件读取与无损保存能力。若已有工程包含新增记录，修复或完整保留对应读写链路后再交付。不要留下两套可切换的求值实现，也不要通过删除记录让工程看似可以重开。
