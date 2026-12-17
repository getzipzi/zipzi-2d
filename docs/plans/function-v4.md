# Function v4 · 自由组合与属性驱动

2026-12-17 · 实施中，见[实施记录](#实施记录) · 基线 `8e2c35855`，原生工程 v56 · 首个新增格式暂定 v57

**作者做一次「笑容」，就能用一个力度同时调整眯眼和脸颊。** 眼睛仍然能独立眨动。选中眼皮可以看到笑容贡献了多少，进入源函数能改两者的关系，回到角色后也可以只改这一次调用的力度。

[v3](function-v3.md) 统一了驱动、物理和约束的来源，[v3.1](function-v3.1.md) 能判断每个输出需要什么执行条件，[工作台](function-editor-ui.md) 已可查看连接、追踪结果并返回源。v4 要让作者从属性出发，**选择来源、组合计算、指定去向，再把有用的部分保存为可复用的函数**。原来的参数面板、动作轨道和约束检查器继续可用。

[首个工程](#首个工程) · [类型取舍](#类型取舍) · [端口与接线](#端口与接线) · [执行顺序](#执行顺序) · [工作台与属性](#工作台与属性) · [实施顺序](#实施顺序) · [格式与回退](#格式与回退) · [验收](#验收)

## 首个工程

从[带物理的 Joy 小猫](../../fixtures/function_v3/joy-v55.zipzi)另存副本。原工程已有 `HappyFace` 给 Smile 加上 `0.8 × Joy`，`NarrowEyes` 根据生效的 Smile 输出 `1 − 0.5 × Smile`，乘到 EyeOpen。两条应用在文件里按依赖的反序排列，物理会接着读取 EyeOpen。这份工程能同时检查计算顺序、复用和下游影响。

### 作者要完成的操作

1. 在参数面板新增普通参数 Cheek，范围 0 到 1，默认 0。第一轮直接看它的数值，原有眼皮网格负责显示眯眼效果。
2. 工作台新建复用函数「笑容」`SmileResponse`。添加「微笑」和「力度」两个输入。选择已有的 `NarrowEyes`，再添加两次「插值」，导出「眼睛比例」和「脸颊」。
3. 在 EyeOpen 的原乘法应用上选择「替换来源」。绑定微笑到 Smile，力度设为 0.5，保留原应用 ID、顺序和权重 1。将**同一次调用**的另一个输出接到 Cheek，使用覆盖。确认前显示两处写入及替换的旧来源，两处改线一起提交。
4. 拖动力度，看眼皮和 Cheek 同时变化。沿眼皮来源进入 `NarrowEyes`，改完返回原参数坐标。再将力度从常量换成另一条曲线的 Weight 输出，保留原有眨眼键和物理输入接线。

```text
Character
  Joy → HappyFace.delta → Add → Smile
  SmileResponse(smile ← Smile, strength ← 0.5)
    ├─ eyeRatio → Multiply  → EyeOpen
    └─ cheek    → Overwrite → Cheek

SmileResponse(smile, strength)
  gain     = NarrowEyes(smile).gain
  eyeRatio = Lerp(1, gain,  strength)
  cheek    = Lerp(0, smile, strength)
```

`smile` 是 0 到 1 的 Control，`strength` 是 Weight，接到两次插值的 k 端口。两次插值的起点分别为 Ratio 的 1 和 Control 的 0。函数内部只接收输入，具体角色的 EyeOpen 和 Cheek 由外面的实例指定。力度控制函数内部的变化幅度，外部应用权重保持 1，避免把力度乘两遍。

### 数值验收

固定 Joy 输入为 1、Smile 输入为 0、Cheek 输入为 0，得到 Smile = 0.8，原 `NarrowEyes.gain` = 0.6。下表为**预期结果**，取角色联动结束、物理开始前的值。

| 力度 k | EyeOpen 输入 | 眼睛比例 | EyeOpen 生效值 | Cheek 生效值 |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 0.5 | 1.0 | 0.5 | 0.0 |
| 0.5 | 0.5 | 0.8 | 0.4 | 0.4 |
| 1 | 0.5 | 0.6 | 0.3 | 0.8 |
| 1 | 0 | 0.6 | 0 | 0.8 |

力度为 1 时，原有眼皮和物理轨迹应与升级前一致。力度为 0.5 时，若旧乘法应用还在，EyeOpen 会得到 0.24。这是首个回归用例要抓住的错误。

分别从第二行的状态开始做三次检查。

- **连续拖动。** 力度依次改到 0.75、1。眼睛应为 0.35、0.30，脸颊为 0.60、0.80。取消后两者都回到 0.40。再拖一次并提交，一次 Undo 恢复。
- **解除与恢复。** 只解除脸颊应用，眼睛仍为 0.40。撤销解除，再撤销整次改线，恢复原来的眼睛来源。重做两步，确认各步只影响原来的目标。
- **动态来源。** 用 Joy 到 Weight 的线性曲线替换力度常量，端点为 (0, 0) 和 (1, 1)。把 Joy 调至 0.5，应得到 Smile = 0.4、力度 = 0.5、EyeOpen = 0.45、Cheek = 0.2。保存重开两次，核对共享定义、调用、键和应用 ID。

## 类型取舍

### 从 19 种定义到 13 类计算

以下是内部归类目标。先统一端口说明、校验和求值实现，保留 [v56 的类型标签](../../crates/zipzi-contract/src/function.rs)和专用编辑入口。顶层枚举的数量不作为发布条件。

| 现有定义 | 建议归类 | 共用的能力与必须保留的差异 |
| --- | --- | --- |
| Composite | Composite | 保留输入、局部调用和导出。增加多输入编辑、端口改名、提取和复用 |
| Constant、Mapping | ScalarOp | 统一纯数值操作。一次调用的字面量直接用 Argument。具有独立 ID 的常量、表情条目和映射保留来源身份 |
| Curve | Curve | 保留作者键、插值和输入域。既能按时间，也能按参数值采样 |
| Timeline | Timeline | 标量轨共用数值采样设施。保留首键前未激活、附件、排序、序列、变形和区间事件语义 |
| MeshGrid、WarpGrid、RotationGrid、BoneGrid、PartGrid、GlueGrid | Grid | 共用轴、格点和插值选择。每种载荷保留类型、空间、布局和插值规则，新增标量载荷 |
| MappedAppearance | MappedAppearance | 跟随 Part 的选择映射到 Offscreen 行。保留中性行、多格点共用同一行的关系 |
| SampleWeights | SampleWeights | 输出带采样域和样本身份的稀疏权重，供多份差分共享 |
| WeightConstraint | WeightConstraint | 与 Curve 共用分段线性采样。保留原来的非负系数、端点与多个约束取最小值的规则 |
| Delta | Delta | 保存按样本 ID 定位的增量。完整形态和增量分别校验 |
| PhysicsRig | PhysicsRig | 共享粒子链配置，每次使用保留输入输出、步进和插值历史 |
| RigSolver | RigSolver | IK、Transform、Path、骨骼物理从当前求解位置取得姿势。Slider 继续调用 Motion |
| PoseGroup | PoseGroup | 保留互斥选择、透明度历史和组后链接 |
| AutoEyeBlink | AutoEyeBlink | 保留等待、闭合、停留、张开、随机种子及输入覆盖。出现第二个同类需求再提取公共状态机 |

### 先解开阻碍组合的四处限制

| 当前事实 | v4 的决定 |
| --- | --- |
| [Create](../../crates/zipzi-core/src/state/function_data/edit.rs) 只能新建一个 Control 或 Degrees 输入，Composite 本身已有输入列表 | 增加多输入的创建与修改命令。旧命令继续创建名为 x 的单轴函数 |
| [通用调用](../../crates/zipzi-core/src/state/function_data/edit.rs) 从组合和模板取得默认目标，[普通定义校验](../../crates/zipzi-core/src/state/function_data/restore.rs) 拒绝阶段专用定义，包括 Constant 和 Mapping | 增加创建纯运算的入口，允许无目标的中间结果。阶段注册保持独占，禁止通过放开整张白名单引入物理或伪造宿主 |
| [SampleValue](../../crates/zipzi-core/src/function/program.rs) 直接提供标量，Shape 和非标量 Timeline 还要由目标解释 | 先开放标量。大型输出逐类补齐布局、消费方和生命周期后再开放接线 |
| [v56 阶段读取器](../../crates/zipzi-project/src/codec/functions/stages.rs) 根据宿主重建特定结构，[局部连接](function-editor-ui.md#来源与连接)目前只读 | 第一批只扩展普通组合。属性和工作台先共用同一组命令，后续开放可保存的阶段输入和图形接线 |

## 端口与接线

沿用 [FunctionGraph](../../crates/zipzi-contract/src/function.rs)。定义持有计算及其源数据，Call 决定本次实参，Export 暴露输出，实例用 Driver 接入宿主，用 Application 指定实际目标。StageBinding 关联执行位置，宿主的注册顺序决定先后。查询索引、执行计划和工作台视图从冻结文档派生。

### 传值、导出和应用

| 作者意图 | 持久化操作 | 影响范围 |
| --- | --- | --- |
| 用笑容比例继续计算 | 在同一组合内把对应 Call 的输出接到另一次调用的 Argument | 只传值，角色还没有被修改 |
| 让外层使用脸颊值 | 新增 Export，引用局部调用及其输出 | 只增加接口，已有使用处不自动接线 |
| 让眼皮实际变化 | 在角色实例上创建或替换 Application，明确目标、混合与权重 | 从该执行位置起影响后续读取者 |

可复用定义的目录记录只提供名称和可选的默认目标建议。新建纯函数时允许没有默认目标。选择「只取值」时产生零个应用，选择「应用到…」时预览并创建选中的应用。保留现有 AddCall 省略输出与显式空列表的区别。跨层必须逐级导出，不能从外部直接读取子调用内部字段。

**端口使用稳定 ID。** 改显示名和排序不改接线。新增必填输入时一次列出所有调用者，包括未使用组合中的引用。允许给每处补实参，或用一个合法常量批量补齐并明确写入各次调用。删除端口或改变单位时先列出受影响的实参、导出、权重、应用和模板。仍有未处理的引用就拒绝整批提交。切片里临时固定的输入值不自动写入定义。

### 首批数值运算

每个运算定义有固定的操作种类和已确定的端口单位。选中运算时由首个合法连接或作者选择确定签名，提交 Draft 前必须消除歧义。编译器、普通播放和详细采样共用同一份运算定义和计算规则。

4.0 可声明的组合输入沿用现有 Control、Degrees、Weight、Seconds 四种 Domain。Ratio 和 Distance 可以作为有单位的常量、运算结果、局部实参或导出。要将它们提取为公开输入，须先补齐对应的范围、默认值、编辑器与读写契约。

| 运算 | 允许的输入与输出 | 边界 |
| --- | --- | --- |
| Constant | 带单位的有限值 → 原单位 | 未共享且无需独立身份时直接内联到实参 |
| Lerp | 同单位 a、b 和 Weight k → 同单位值 | 实参均激活后计算 `a + (b − a) × k`，k 为 0、1 时直接返回端点 |
| Add、Subtract | 两个同单位的 Control、Degrees、Distance 或 Ratio → 同单位值 | 不把两个 Weight 相加后自动截断 |
| Multiply | 数值 × Ratio → 原数值单位 | 首批限 Control、Degrees、Distance、Ratio。保留旧 EyeBlink 效果专用签名 |
| Min、Max、Clamp | 同单位输入 → 原单位 | Clamp 下界不得高于上界 |
| Remap | 一个输入区间 → 显式声明单位的输出区间 | 端点可反向，输入跨度不得为零。超出区间时取最近端点，输出端点须合法 |

先用 Lerp 跑通笑容，再交付表中其余运算。除法、条件分支、噪声和任意脚本不进入首批。已有的 Curve 适合非线性映射。缺少 Weight 时，可以明确插入 Control 到 Weight 的映射，不能靠两者恰好都处于 0 到 1 直接换单位。

**错误与未激活分开。** 保留 Control 的范围和 Repeat、Seconds 的时长和帧率、Degrees 的角度域与 Weight 的 0 到 1 约束。常量和固定端点提交前检查。运行时非有限结果或无效区间报告调用路径和端口，丢弃整次候选，保留已呈现帧。首键前未激活的轨道仍传播 Inactive，依赖它的应用跳过，独立输出照常求值。事件和重置不作为可接数值。

### 逐步开放结构化输出

端口说明同时回答「值是什么」「何时可以取」「谁可以消费」。下表的类型表示连接契约。普通播放可以借用只读数据或帧内索引，SDK 通过有界查询取得样本，工程中不保存运行时句柄。

| 值 | 除类型外还要检查 | 首个使用处 |
| --- | --- | --- |
| 标量 | 单位、域、是否激活、所需时钟 | 角色联动、权重和动作采样时间 |
| 采样选择 | 采样域、轴与样本 ID、顺序、中性点 | 多个 Grid 或 Delta 复用权重计算 |
| 完整形态、增量 | 目标种类、局部空间、顶点身份与顺序、布局版本 | 兼容的增量叠加到基础形态 |
| 位置、变换分量 | 骨架和对象身份、局部或世界空间、读取位置 | 骨骼属性映射到 Slider 时间、IK 目标 |
| 骨架姿势、路径、物理工作参数 | 所属会话、求解位置、读写集合和有效期 | 宿主提供只读上下文，指定求解器消费 |

首批不允许传递任意骨架、网格缓冲或可变文档引用。位置和变换先开放有明确读写位置的分量。向量、颜色和完整姿势的通用运算随具体消费方另行验证。

## 执行顺序

### 编译与求值

1. 在[现有链接器](../../crates/zipzi-core/src/function.rs)中解析被调定义、端口、实参及目标。分别检查定义递归和同一组合内的依赖环。沿用 [Schedule](../../crates/zipzi-core/src/function/schedule.rs) 的深度与展开预算，未被调用的库定义也要校验。
2. 按[指定输出和本次实参](../../crates/zipzi-core/src/function/requirements.rs)传播要求。记录需要的宿主、读取位置、跨步历史和可写目标。保留 `requires_session` 作为简化查询。动态权重是否可取归应用检查，独立的贡献值仍可单独采样。
3. 在 [ControlPlan](../../crates/zipzi-core/src/function/controls.rs) 中把 Call 和 Apply 一起排序。先完成同一参数的有序贡献，再让下游读取。实参与权重形成的环都要报告。旧的 Add、Multiply、Overwrite、归一化及稀疏首键行为保持一致。
4. 同一个求值位置、同一逻辑步中的同一次调用只求一次，多个使用者共用结果。使用同一定义的两个 Call 分别代入实参。已参与角色联动的调用结果随 ControlFrame 保留，骨骼和形态读取时不重跑联动。需要在物理后重新采样的作者应创建另一处调用。
5. [普通播放工作区](../../crates/zipzi-core/src/function/playback.rs)和详细采样都执行新增运算。按签名顺序预解析操作数，不能按映射表遍历顺序猜测 Lerp 的 a、b、k。数值修改可以复用布局，旧帧仍按 `STALE_CONTROL_FRAME` 拒绝。端口、单位、连接和应用次序变化时重建受影响计划。

### 在哪里读，在哪里写

沿用 [MotionPreview](../../crates/zipzi-animation/src/motion_preview.rs) 和[骨架约束列表](../../crates/zipzi-core/src/skeleton/rig.rs)的执行位置。箭头表示值可见的先后，实际物理子步、骨架推进和绘制各自沿用宿主时钟。

```text
交互输入、动作与效果 → 表情 → 已启用的呼吸 → 角色联动一次 → 角色物理
                                                        ├─ 子步内按组读写
                                                        └─ 帧末插值 → 后续形态与姿势

骨骼基础姿势与动作通道 → 约束 0 → 约束 1 → … → 最终姿势与蒙皮
```

| 连接 | 决定 |
| --- | --- |
| Smile → 笑容 → EyeOpen → 物理输入 | 允许。物理读取混合后的 EyeOpen |
| EyeOpen → 权重曲线 → 笑容力度 → 同一次 EyeOpen 应用 | 拒绝。沿实参和权重显示完整回路。可以另建独立力度参数 |
| 本步物理后的 Y → 发梢形态 | 允许。显示读的是帧末插值 |
| 本步物理后的 Y → 前面的角色联动 | 拒绝请求未来值。原来读联动时 Y 的工程继续合法，不因同名参数误判循环 |
| IK 后的骨骼角度 → 映射曲线 → 后面的 Slider | 在后者的位置读当时姿势。交换顺序后读取新的当前位置，不补算前面的约束 |
| 子动作事件、PhysicsReset → 数值端口 | 拒绝。触发权归根播放器跨越的时间区间 |

本轮不新增第二次全局联动、任意回写或默认的上一帧反馈。显式延迟需要单独规定初值、步长、暂停、回拖与重置，再讨论开放。

### 状态、时钟与来源

- 纯函数的时间是显式实参。同样的 Seconds 可以来自动作局部时间、表情本次激活时间、会话时钟或固定值。检查器显示实际来源和 FPS。拖动子函数采样轴不启动播放器。
- 状态归求值会话。按宿主实例、调用路径及适用的激活身份区分使用处。共享物理配置的两个组仍独立积分。一处调用分发到多个目标只推进一次。检查点保留不可变结果，回拖恢复后按原输入重放。取消不能替换已呈现帧。
- 静态来源列出所有潜在写入者。给定输入的采样返回原始输出。追踪本帧使用[已呈现请求](../../crates/zipzi-editor-core/src/animation/provenance.rs)或隔离回放，逐步展示实参、端口、权重、读写位置、写前与写后值。图中选中一条线能定位对应调用。重复查看属性、绘制和查源都不推进状态。

## 工作台与属性

**日常操作从目标属性开始。** 原来的「添加联动」「引用动作」「呼吸参数」等入口保留。检查器在已开放的字段旁提供「ƒx 驱动」。第一批只在角色参数及其应用上出现，其他字段等到编辑、求值、存储都支持后再开放。

```text
EyeOpen                           输入 0.50     生效 0.40
  眼睛比例   ← 笑容 · 眼睛比例        × 0.80     权重 1.00
  本次调用     微笑 ← Smile           力度 0.50
  另一个输出   脸颊 → Cheek                      生效 0.40
  [替换来源]   [编辑共享源]   [仅此处独立]   [解除应用]
```

### 三个入口沿用同一条编辑路径

| 入口 | 作者操作 | 提交内容 |
| --- | --- | --- |
| 属性检查器 | 选参数、常量、已有输出或创建映射，查看改前改后 | 替换本次实参，或创建、替换、解除目标应用 |
| 工作台 | 新建多输入函数，选择横轴，固定其他输入，添加运算和导出 | 修改定义、局部 Call、曲线键或格点，保留本次调用的返回位置 |
| 连接视图 | 从端口拖线，选已有调用或新建调用，将选中部分提取成函数 | 复用前两处的命令和预检。取消连线不写文档，排版不改变求值顺序 |

**连接候选与提交共用检查。** 可直接使用的列在前面。需要转换的显示转换方式和范围，确认后把映射作为可编辑调用保存。其余候选说明原因，例如「角度不能直接接入秒，可添加时间映射」「这根骨骼要等后面的 IK 才会到达指定姿势」。提交前重新核对文档版本、锁、引用和目标类型。失败时选区、画布及历史不变。

**本次与共享分开。** 改笑容力度只写父级 Call 的实参。进入 `NarrowEyes` 改键前列出其他引用。选择「仅此处独立」时，只复制从当前调用到待改源之间必须分离的定义，其他子调用保持共用。断开一处应用保留其余消费者。删除仍被引用的定义必须先处理引用。

**提取和返回。** 提取时把跨入选区的值变成 Input，把跨出的值变成 Export，原位置用一次 Call 替换，外部目标和应用顺序不变。首版限同一组合内的纯计算，不能把不同约束位置包成一次调用。提取前后对照所有外部输出和源跳转。工作台按文档保存返回路径、选择、轴值和固定切片，沿用[只读预览规则](function-editor-ui.md#编辑与返回)。

**连续编辑。** 复用同类字段已有的预览会话。拖动期间更新候选、已呈现结果和受影响控件。松开只提交一次，Esc、切换文档及失效回调撤销预览。参数输入、联动生效值和形态写入坐标分开显示。不能根据映射后的眼睛开合度猜测应修改哪个源键。

## 实施顺序

**首个可发布版本是 v4.0 的笑容工程。** 后面各批可以独立排期。版本号表示能力批次，原生文件版本按实际新增的持久化语义决定。

| 批次 | 作者能做什么 | 交付边界与首个验证 |
| --- | --- | --- |
| 4.0 多输入与数值函数 | 在工作台创建笑容，一次调用驱动两个参数 | 先交付 Lerp、具名输入输出和两处应用，再补齐首批数值表。通过[数值验收](#数值验收)和文件往返 |
| 4.1 属性驱动 | 从参数权重和动作引用的采样时间选择来源、插入映射、解除驱动 | 给 Happy 中一次 Blink 引用的原时间映射串接 0.5 倍速映射。第 48 帧的采样从第 10 帧变成第 5 帧。另一处引用和 Blink 源键不变 |
| 4.2 统一 Grid | 用 AngleX、AngleY 联合控制一条参数应用的权重 | 先在现有六种载荷上验证插值与地址不变，再开放标量格点。四角权重 0、0.2、0.6、0.8，中心应为 0.4 |
| 4.3 差分组合 | 两处差分共用采样表，分别选择限制贡献的方式 | 沿用旧约束默认最小值。显式改为相乘只影响当前连接，检查共享样本移动与 Undo |
| 4.4 约束输入 | 用曲线控制 Slider.Time、IK.Mix 和骨骼物理 Wind | 先支持手动 Slider 的 Time，再逐字段开放。保留正反序、皮肤切换、重置与重复绘制结果 |
| 4.5 自动驱动 | 调呼吸的周期和幅度，复用到不同目标，单独设置眨眼时序 | 旧预设轨迹不变。相同时钟可纯采样呼吸，眨眼通过固定种子回放 |
| 4.6 连接与封装 | 在连接视图拖线、替换、断开、提取和复用 | 将笑容内部的纯运算提取为子函数，两处调用分别编辑，保存后仍能沿原路径返回 |

### 4.0 的提交顺序

| 步骤 | 实现落点 | 完成条件 |
| --- | --- | --- |
| 0 固定对照 | [Joy 联动](../../crates/zipzi-project/tests/function_native/controls.rs)、[回放](../../crates/zipzi-project/tests/function_v3.rs)、[成本](../../crates/zipzi-project/tests/function_costs.rs) | 保存基线提交、平台、输入、采样值和分配记录。现有夹具保持原样 |
| 1 纯采样 | [Contract](../../crates/zipzi-contract/src/function.rs)、[Program](../../crates/zipzi-core/src/function/program.rs)、[执行要求](../../crates/zipzi-core/src/function/requirements.rs) | 在内存构造两个不同签名的 Lerp。单取、全取、交换存储顺序、混入未激活源及错误单位都有用例 |
| 2 接入角色 | [联动](../../crates/zipzi-core/src/function/controls.rs)、[工作区](../../crates/zipzi-core/src/function/playback.rs)、[编辑](../../crates/zipzi-core/src/state/function_data/edit.rs) | 同一次调用两处应用。完整求值与普通推进逐步一致。先在测试 Draft 验证，生产入口随可保存版本开放 |
| 3 工程往返 | [图的收集与恢复](../../crates/zipzi-core/src/state/function_data/wiring.rs)、[原生编码](../../crates/zipzi-project/src/codec/functions.rs) | v56 仍拒绝非法自由定义。试写新版本副本、重开、再编辑、再重开，固定可回退构建 |
| 4 SDK 与编辑器 | [编辑契约](../../crates/zipzi-contract/src/function/edit.rs)、[查询](../../crates/zipzi-runtime/src/query/functions.rs)、[编辑计划](../../crates/zipzi-editor-core/src/authoring/functions.rs)、[工作台](../../crates/zipzi-editor/README.md#function-editor) | 从真实入口建立笑容。SDK 与 UI 交替编辑，预览、取消、提交、Undo、Redo、锁和返回路径通过 |
| 5 发布 | 同一构建完成旧工程升级、新工程默认保存、外部导出预检 | 通过[格式与回退](#格式与回退)和[验收](#验收)，公布已开放的端口、测量环境和剩余限制 |

### 命令与查询

下列新增名称是提议的接口。复用现有 Draft、冻结、WriteSet、历史和 SDK 发布流程。端口候选、编辑预览、提交、载入采用同一组语义检查。

| 操作 | 建议接口与语义 |
| --- | --- |
| 声明输入 | 增加 `CreateComposite`、`EditInputs`，使用有序 Input 列表。修改现有签名时同批提交所有调用处的实参变更 |
| 添加运算 | 增加 `AddScalarOp`，指定所属组合、定义与调用 ID、操作种类、已确定的单位及实参。在所属组合创建一次局部调用，默认输出名为 `value` |
| 接线与应用 | 沿用 `AddCall`、`SetArgument`、`ExportOutput`、`ApplyControl`、`MoveControl`、`RemoveControl`。增加导出改名、替换和删除操作，共享输出只改选中应用 |
| 查询候选 | 增加 `FunctionConnections`，提交作用域、目标端口和当前编辑版本。返回可见来源、单位、执行要求、建议映射与不可接原因。按需分页 |
| 核对结果 | [FunctionDefinition、FunctionSamples、FunctionControls、FunctionSources](../../crates/zipzi-runtime/src/query.rs) 保留原语义。定义查询补端口描述。采样空输出仍指全部，联动空输出仍只算联动 |

每次改线复核稳定 ID、受影响使用处和写锁。任何一处失败都不发布半张图。Python Local、Connected 和 Editor 宿主使用同一契约生成类型，通过宿主能力协商决定是否展示新操作。旧客户端遇到无法表示的定义需明确报告版本要求，不能丢弃未知字段后回写。

### 4.1 至 4.3 的具体边界

**属性的求值规则随目标声明。** 每个开放字段明确读写地址、单位、合法域、读取阶段、混合方式、现有键与解除后的行为。参数联动继续有序叠加。单一实参只选一个来源，替换前列出旧连线。解除时可选恢复明确的基础值或重接已有曲线，不能把最后显示值自动烘焙回源。给 Motion 的本地采样时间改线，不自动获得整个 Motion 的混合、片段或遮罩能力。

**Grid 先统一选择，再扩展输出。** 复用[格点校验](../../crates/zipzi-core/src/evaluation/function_grid.rs)和[采样选择](../../crates/zipzi-core/src/evaluation/selection.rs)，保留首个有效轴变化最快、未分配轴不参与寻址、无有效轴沿用基础值和按样本 ID 定位的规则。Mesh 校验顶点身份和顺序。标量 Grid 声明单位，首批支持 Control、Ratio 和 Weight，限制在有效采样范围内才参与应用。新增轴点时预先显示扩容数量，按原函数插值填入新增格点，撤销恢复原样本和 ID。

**差分只在兼容域上组合。** 先保留 [WeightLinks](../../crates/zipzi-core/src/function/weights.rs)。通用连接能检查整个采样域、样本顺序、中性点和空域后，再允许复用选择结果。选中中性点不产生增量。两个约束系数 0.8、0.6，旧行为是 `min(1, 0.8, 0.6) = 0.6`，显式选择相乘后为 0.48。保留[原始非负系数](../../crates/zipzi-core/src/model_validation/blendshapes.rs)的插值精度，不能先把大于 1 的样本截成 1。新增相乘模式按连接顺序相乘后限幅到 0 至 1。允许同布局的增量缩放、相加和应用到完整形态，拒绝跨拓扑叠加。

### 4.4 至 4.6 的具体边界

**约束按位置读取。** 在[约束求解入口](../../crates/zipzi-core/src/skeleton/constraints.rs)读取当前输入。首批新驱动作为该通道的基础来源，现有动画通道优先，前置 Slider 已经写入的待消费值仍按原规则生效。新驱动未激活时沿用原 Setup。接入前显示当前会遮盖它的轨道。禁用、皮肤不激活、Mix 为零和 PhysicsReset 均沿用原求解器规则。

| 约束 | 开放方向 | 必须保留 |
| --- | --- | --- |
| Slider | 手动 Time 接 Seconds，Mix 接 Weight。骨骼模式先读取指定分量，再映射到秒 | [支持的目标](../../crates/zipzi-core/src/skeleton/constraints/slider.rs)、循环、叠加和有序串联。子采样不触发事件或第二次解骨架 |
| IK | 先开放 Mix，再按骨链长度开放 Softness 等合法通道 | 当前目标骨、单骨或双骨、弯曲方向和拉伸规则。位置端口须先定义空间转换 |
| Transform | 允许在指定源分量与受控分量之间使用纯映射 | 局部或世界空间、继承、镜像、分量混合和子骨更新由骨架宿主负责 |
| Path | 按位置和间距模式分别声明距离或比例，开放对应通道 | 当前槽位激活的附件、变形后的路径和切线采样 |
| 骨骼物理 | 从 Wind 开始，逐项开放 Inertia、Strength、Damping、Mass、Gravity、Mix | 正质量、非负阻尼、固定步长和弹簧历史。角色粒子物理另走自己的子步与组间顺序 |

新端口逐项核对[约束通道](../../crates/zipzi-contract/src/skeleton/constraints.rs)的真实含义。旧轨道里用 Control 表示的字段仍按旧解释读取，不能按字段名推断为 Weight 或 Distance。激活目标、皮肤和路径附件继续使用专用引用，首批不做数值驱动。

**自动驱动保留原预设。** [Breath](../../crates/zipzi-contract/src/function.rs) 可用显式时间的周期函数表达，默认周期 3.2345 秒、中心与振幅均为 0.25、相位 0。新增预设允许调这些值，周期必须为正。旧工程沿用原算法的运算顺序，呼吸仍在表情后、联动前叠加。显式替换默认呼吸时撤下同一目标的旧贡献，防止双写。普通预览不因打开函数自动启用交互。鼠标映射保留采集、覆盖和释放。动作 EyeBlink 与 LipSync 可共用乘加运算，成员、淡化和激活规则保留在宿主。

[自动眨眼](../../crates/zipzi-animation/src/eye_blink.rs)保留随机等待和三段眼睛动作，允许把等待上限与各段时长保存为配置。相同种子和时间表下，动作暂停、手动覆盖、释放和回拖应重现原结果。手工 Blink 继续支持任意时间采样。自动眨眼不借用它的播放器。

**连接视图最后开放写入。** 从已有局部连接提供键盘选来源和拖线两种等价入口。跨层时显示待新增的端口和影响到的调用。第一批提取只覆盖纯组合，保留数值输入、稳定的外部端口和原使用处。全局关系仍用于查找引用。跨工程打包、自由脚本和无限画布排版另案处理。

## 格式与回退

**v4 是能力版本。当前写入版本仍为 [v56](../../crates/zipzi-project/src/codec/mod.rs)。** 多输入列表、转发、常量实参和多处应用只要能通过现有读取器并原样恢复，就用现有记录。新的纯运算需要新的持久化语义，本文暂用 v57，落地时核对可用版本号。

### 第一份新格式

沿用 ZIP 容器、`function_graph`、`function_catalog` 和业务注册。增加自由定义 `scalar_op`，用操作种类和单位确定端口签名，实参仍属 Call。导出显示名可单独修改，省略时回退到原 ID。以下为笑容中眼睛分支的**拟议记录片段**，ID 为便于阅读的局部示例。

```json
{
  "functions": {
    "blend-ratio": { "kind": "scalar_op", "op": "lerp", "unit": "ratio" }
  },
  "call": {
    "id": "soften",
    "function_id": "blend-ratio",
    "arguments": {
      "a": { "unit": "ratio", "value": 1.0 },
      "b": { "call_id": "narrow", "output_id": "gain" },
      "k": "strength"
    }
  },
  "export": { "id": "eyeRatio", "name": "眼睛比例", "call_id": "soften", "output_id": "value" }
}
```

上例的定义放入全图定义表，Call 和 Export 分别放入 `SmileResponse` 的 calls、outputs 数组。`narrow` 是其中调用 `NarrowEyes` 的局部 ID，`strength` 是力度输入的 ID。新运算不携带目标对象、播放时钟或当前采样结果。内联常量继续用 Argument。原表情 Constant、宿主 Mapping 和各类 Grid 保留历史编码与来源身份。

新格式按版本分派并严格校验，不能因添加枚举变体而让旧版本接受新标签。新运算需同时覆盖库定义保留、使用处枚举、复制与独立、删除保护、字节预算和损坏文件检查。普通组合不得引用伪造的阶段实例。以后新增标量 Grid、差分连接或约束驱动，若超出已发布读取器的表达范围，另增版本并重复下列演练。

阶段输入开放时，将计算保存在普通定义库中，宿主在对应执行位置绑定一次调用及其目标通道。按宿主现有顺序执行，旧 Setup 与动画键仍各有一个写入处。新增绑定必须能从文件恢复相同的定义 ID、读取位置和应用关系，再加入创建菜单。

### 升级与回退演练

1. **冻结原件。** 按[现有版本分派](../../crates/zipzi-project/src/codec/state_decode.rs)覆盖 v22–39、v41–48、v53–56。v25–37 含旧骨架附件记录的工程继续拒绝。v40、v49–52 和未知版本继续拒绝。打开历史工程只在内存升级。
2. **先试写副本。** 试写期普通工程默认保存仍写 v56，显式升级副本使用未占用路径。只在升级副本内启用依赖新格式的编辑，副本后续保存保持新版本。准备能完整读写首批新记录的构建 A，记录提交、样例与校验值。
3. **交叉编辑。** 构建 B 创建笑容并保存。A 打开后修改共享曲线、保存。B 再把力度改为动态来源。各重开两次，比较原键和样本 ID、两处应用、顺序、资源及逐步结果。对照取消升级、文件冲突和失败写入，原件内容不变。
4. **切换默认写入。** 验收完成后单独切换当前版本。保留历史读取器和首次覆盖升级提示。新副本可回到构建 A 继续编辑，只有 v56 读取能力的构建使用保留的原件。禁止靠删除调用、展开共享、固化动态值来降级。
5. **外部交换。** 分别检查 Cubism、Spine 和独立资源导出的实际表达能力。不能无损表示时，在写文件前报告目标、完整调用路径和丢失的语义。现有可导出的工程继续通过。显式烘焙另案设计。

## 验收

下面是实施时的通过条件，尚未产生 v4 实测数据。

| 验收面 | 必须观察到的结果 |
| --- | --- |
| 组合 | 从空白定义建立双输入、双输出。一个输出供多处使用，同一定义的两次调用可用不同力度。只取脸颊时不触达眼睛分支内部调用 |
| 数值与追踪 | 笑容表逐行通过。追踪 0.4 的 EyeOpen 能看到输入 0.5、Smile 0.8、gain 0.6、力度 0.5、比例 0.8、应用权重 1 及物理读取值 |
| 错误路径 | 端口缺失、单位不符、重复 ID、错误目标、动态权重成环、跨阶段取未来值、预算超限、锁定和过期编辑均有可定位原因，不产生历史 |
| 工作台 | 两种布局都走通创建、替换、共享、独立、返回、断开。结果和父级预览保持只读。从属性和连接视图执行同一改线得到相同的源记录 |
| 连续输入 | 通过真实控件覆盖按下、连续移动至少两次、松开、Esc 和一次 Undo。检查候选、画布、目标值与来源一起刷新，无关轨道不重建，不通知整个编辑器 |
| 运行时 | 详细求值与普通推进逐步比较。检查两个会话、冷暖回拖、取消、重复绘制、小预算淘汰和关闭缓存。状态、工作区和追踪数据不进入文件或 Undo |
| 工程与 SDK | 每个支持版本打开、按新当前格式保存并再次打开。损坏布局和越权阶段记录拒绝发布。Local、Connected、真实 Editor 宿主均核对已发布版本与 Draft |
| 既有工程 | [Joy、发梢、双束和 Slider](../../fixtures/function_v3/README.md) 的旧轨迹与共享关系保持。追加笑容对照，不能用重录历史预期值掩盖回归 |

**性能对照。** 以 [v3.1 的测量方法](function-v3.1.md#审查与实测)在同机比较旧 Joy、笑容、无联动输入和 1、10、100 次共享调用。分别测编译、首帧、稳态、带绘制推进、来源查询、冷暖回拖。记录分配次数和字节、中位数、P95、检查点占用和回退到详细采样的原因。保留原稳态零分配用例，新纯运算的普通推进不按调用次数分配字符串或映射。查源成本单列。UI 检查遵循[界面性能参考](../references/ui-performance.md)。

### 从现有测试开始

按本批影响选择下列入口。先把新反例加入对应目标，并确认已执行到新增用例。以下命令覆盖现有基础行为，不能代替 v4 的新增用例和真实窗口操作。

```sh
# 端口、调用、角色联动与文件边界
cargo test --locked -p zipzi-core --lib function::program_tests::
cargo test --locked -p zipzi-project --test function_native -- controls:: v56::
cargo test --locked -p zipzi-project --test function_v3
cargo test --locked -p zipzi-project --test native_compatibility
cargo test --locked -p zipzi-sdk --test function_v2

# Grid、差分、约束和播放成本
cargo test --locked -p zipzi-core --lib evaluation::selection::
cargo test --locked -p zipzi-core --test skeletal_rig ik_calls_bind_the_chain_once
cargo test --locked -p zipzi-spine --test slider
cargo test --release --locked -p zipzi-project --test function_costs -- --nocapture --test-threads=1

# 编辑、交互和客户端
./tools/test-editor.sh fast function_v2::
./tools/test-editor.sh fast function_v3::
./tools/test-editor.sh ui headless_tests::ui_performance::function::
cargo test --locked -p zipzi-contract
uv run --locked python tools/test_tools.py -p test_python_codegen.py
./tools/test-sdk.sh python
./tools/test-sdk.sh python-connected
```

发布前用[真实 Editor 宿主](../../crates/zipzi-python/README.md)再跑 Connected，并在临时副本完成[工作台原生验收](function-editor-ui.md#原生验收记录)。每批记录提交、可创建的连接、拒绝原因、读写版本、回退构建和未覆盖项。

**首批交付判断。** 作者在工作台做出笑容，从眼皮找到该调用，独立调整力度，撤销并保存重开。另一位作者只需从 EyeOpen 和 Cheek 的属性查看来源，就能继续编辑同一份工程。

## 实施记录

### 4.0 · 0 固定对照

2026-12-17，代码基线 `8e2c35855`，Apple M4、macOS 27.2.1 arm64、Rust 1.100.1。[原始 Joy 对照](../../crates/zipzi-project/tests/function_v4.rs)在旧乘法应用上调整权重，和移除该应用后直接输入眼睛开合的独立会话比较。五组输入、每组五次定位的参数和粒子快照一致。零秒尚未推进，后续每次定位均包含一个物理组。原 v55 轨迹与两次重开通过。

按上面的 Release 单线程命令运行 function_costs，4 项通过。下表单列原工程，单位为微秒。Joy 首次推进 42 次分配、4534 字节。1、10、100 个活跃共享调用的稳态推进均无分配。耗时只供同机复测。

| Joy 操作 | 分配次数 | 申请字节 | 中位数 | P95 |
| --- | ---: | ---: | ---: | ---: |
| 稳态推进 | 0 | 0 | 0.541 | 0.584 |
| 推进并绘制 | 251 | 31592 | 11.375 | 11.708 |
| 冷回拖 | 406 | 33678 | 105.625 | 115.250 |
| 暖回拖 | 326 | 24178 | 21.209 | 21.417 |

### 4.0 · 1 纯采样

在内存图中加入 9 种带单位的 ScalarOp。运算定义给出签名，调用保留实参。两个 Lerp 分别输出 Ratio 与 Control，覆盖按需取值、未激活分支、单位及数值边界。[Program 测试](../../crates/zipzi-core/src/function/program_tests/scalar_ops.rs)所在模块 15 项通过，v56 原生格式组 6 项通过。本阶段未开放工程写入。

### 4.0 · 2 角色联动

同一次调用的 Ratio 以乘法写入眼睛，Control 以覆盖写入脸颊。使用 Remap 动态产生 Weight。四行数值、完整采样和普通推进的两条来源路径及实参均一致。普通推进在构建布局时解析运算的端口顺序，运行时不再按名称查找操作数。另测嵌套调用的动态零跨度，两个执行路径均定位到 `smile/gain/from/to`，保留上帧且能重试。Core 库测试 125 项通过。

### 4.0 · 3 试写副本与构建 A

普通写入保持 v56，另存升级副本使用 v57。新能力跟随文件，保存失败不启用，Undo、Redo 不降级。为避免改动原有导出和宿主重建逻辑，导出显示名放在 `function_catalog[definition].output_names[output_id]`。省略时显示 ID，删除导出同步删除标签。v53–56 拒绝新运算，v57 仍拒绝越权阶段定义。

构建 A 使用 `cargo build --locked -p zipzi-sdk --example function_roundtrip`，保留本机可执行文件 `target/function-v4/reader-a`，SHA-256 为 `4c05c264a117cdf6e09bfbd4ddd7498478d69000d555bb4e51ced436150e24c1`。将原 Joy 以 `upgrade` 另存为 `target/function-v4/joy-a-v57.zipzi`，SHA-256 为 `2d14f0bea07c80ba65c64dac0abf1d970caf9d381d60c5696d9b311ac6eafa4c`。该构建可用 `edit-narrow` 修改已有曲线。历史工程组已覆盖两种保存路径，Project 四个测试目标 88 项通过，1 项历史夹具录制按原配置忽略。SDK 工程读写 24 项通过。

### 4.0 · 4a SDK 命令与交叉编辑

构建 A 为 `20e7a7ba7`。构建 B 经 [SDK 命令](../../crates/zipzi-sdk/examples/function_roundtrip/smile.rs)新建双输入、两次 Lerp、同一次调用的两个导出及两处应用。保留眼睛应用 ID 和次序。A 修改共享曲线并重开，B 再接入 Joy 到 Weight 曲线并重开，最后由 A 再次读取。每次都核对完整 graph、目录和宿主记录。见[复现步骤与固定工程](../../fixtures/function_v4/README.md)。

新增 CreateComposite、EditInputs、SetArguments、AddScalarOp、RenameOutput、ReplaceOutput、RemoveOutput。复用 AddCall 共享运算定义。修改签名时同批修正所有使用处，遗漏未激活的调用者也会拒绝。定义查询附带数值端口的 ID、单位和显示名。SDK 工程组 26 项通过，Python Local / Connected 双输出、Draft、Undo、Redo、重开通过。已将旧升级副本测试的预期版本从 v56 更新到 v57。普通保存的默认版本仍为 v56。
