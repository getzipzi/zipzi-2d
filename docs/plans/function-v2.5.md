# Function v2.5 · 只用 Call 表达嵌套

2026-12-16 · 已实现 · 原生工程 v55 · 对照基线 `2d2a58e4`（v54）

**作者做一次眨眼，就能让动作、表情和骨骼运动分别控制这次眨眼。** 在动作里编辑“哪一帧眨眼”，在角色里编辑“笑到什么程度眼睛会眯起来”，从任一处进入 Blink 都能找到同一份眼皮曲线。作者可以只让左眼响应，也可以让所有读取 EyeOpen 的对象一起响应。

沿用 [v2](function-v2.md) 的 `FunctionDef::Composite` 和 `Call`。只有组合函数能包含调用。Parameter 是角色公开的输入，Slider 是在骨架约束执行到指定位置时采样动作的一种用法。两者都无须维护子节点列表。**要复用一段行为，就把它做成 Function。在别处使用它，就创建 Call。**

[小猫验收场景](#先在小猫身上看出区别) · [数据模型](#一套调用关系) · [参数求值](#角色如何得到这一帧的参数) · [Slider](#slider-如何使用同一个-call) · [编辑器边界](#给-function-editor-的接口) · [交付顺序](#分阶段交付) · [验收](#验收清单)

## 直接试用

打开 [Joy 小猫 v55](../../fixtures/function_v2_5/joy-v55.zipzi)，在建模的参数面板里将 Joy 从 0 拖到 1。Smile 的输入保持 0，右侧箭头显示联动结果 0.8。EyeOpen 的输入保持 1，结果是 0.6。双击 Smile 名称，下方显示它收到的加法贡献和它对 EyeOpen 的乘法贡献。改乘数键会修改共享源，改权重只影响这次应用。取消和撤销可以分别验证预览与正式写入。

要自己接一条线，用 [Blink v54](../../fixtures/function_v2/blink-v54.zipzi) 的副本。双击 Smile，选择“参数联动”里的 EyeOpen 反向映射，或从“映射到动作”中选择 `Blink → EyeOpen`。前者创建局部曲线，后者调用已有动作。选择单独的 Blink 项只驱动 Lid。两种接法可以分别撤销。完整步骤和取值见[样例说明](../../fixtures/function_v2_5/README.md)。

现有面板承载本次功能。[Function Editor 的布局和重写顺序](function-v2.6.md)单独讨论。

## 先在小猫身上看出区别

使用[小猫眨眼工程](../../fixtures/function_v2/blink-v54.zipzi)的副本。保留原来的 Smile、EyeOpen、六个读取 EyeOpen 的网格，以及 Happy、Idle 共用的 Blink。先把 EyeOpen 设为 1，拖动 Smile。

| 作者的选择 | Smile = 0.5 时两个指定网格的输入 | 其余四个网格的输入 | 角色 EyeOpen 的有效值 |
| --- | ---: | ---: | ---: |
| 只给提取出来的 Eyes 调用传入 `1 − Smile` | 0.5 | 1 | 1 |
| 将同一结果应用到角色 EyeOpen，沿用六个原绑定 | 0.5 | 0.5 | 0.5 |

**第一行在 v54 已可复现，第二行是 v2.5 新增的全局参数联动。** 切换方案时先恢复六个原绑定。完成第二行后再加一个读取 EyeOpen 的睫毛网格，它应当自动跟随。删除这次应用，七个网格都回到原来的输入，绑定、形态和 Blink 源键保持完整。

### v54 基线的实测边界

在上述基线上用本地 Python SDK 打开临时副本，每次成功修改后撤销。通过 `FunctionEditExtractMeshes` 提取前两个网格，用 `FunctionEditArgumentKey` 设置两端线性键，再用 `QueryFunctionSamples` 读取轴实参。下表记录命令结果与采样值，v55 的原生画面验收见[小猫窗口测试](../../crates/zipzi-editor/acceptance/screenshots/function_scene.rs)。

| 接法 | Smile 依次取 0、0.5、1 时的结果 |
| --- | --- |
| 直接映射到 Eyes 的局部 EyeOpen 实参 | 两个网格依次收到 1、0.5、0，另四个始终收到 1 |
| 将 Smile 映射到 Blink 的 0 至 1/3 秒，再把 `Blink.open` 传入 Eyes | 两个指定网格依次收到 1、0.5、0，抽查的第三个网格始终收到 1 |
| 同一 Blink 的 Lid 旋转输出应用到骨骼 | 0°、9°、18° |
| 同一 Blink 的开合输出应用到角色 EyeOpen | 提交时返回 `UNSUPPORTED_CHARACTER_OUTPUT` |

[动作播放](../../crates/zipzi-animation/src/motion_tracks.rs)已经能应用 `Target::Control`。v54 的[角色接线校验](../../crates/zipzi-core/src/state/function_data/wiring.rs)只允许额外调用输出写网格和骨骼标量。[函数采样](../../crates/zipzi-core/src/function/program.rs)按传入的一组实参求值。仅放宽校验，即使写入成功，已经取完实参的网格也看不到新值。

## 一套调用关系

以下是[现有类型](../../crates/zipzi-contract/src/function.rs)里与嵌套有关的部分。图中的名字用于阅读，工程中的引用均用稳定 ID。

```text
FunctionGraph
├─ functions[DefId] → FunctionDef
│  ├─ Composite
│  │  ├─ inputs[]  → Input { id, domain }
│  │  ├─ calls[]   → Call { id, function_id → DefId, arguments }
│  │  │               └─ arguments[PortId] → Argument
│  │  │                    ├─ Input(本层输入 ID)
│  │  │                    ├─ Constant(单位, 值)
│  │  │                    └─ Output(本层 Call ID, 输出 ID)
│  │  └─ outputs[] → Export { id, call_id, output_id }
│  └─ Curve / Timeline / MeshGrid / …             持有源键或样本
└─ instances[InstanceId] → Instance
   ├─ function_id → DefId
   ├─ drivers[InputId] → Driver                   由宿主提供输入
   └─ applications[] → Application               将导出结果应用到目标
```

三种关系各有一个保存位置。

| 作者的操作 | 唯一写入处 | 影响范围 |
| --- | --- | --- |
| 修改 Blink 第 10 帧的开合值 | Blink 内的开合曲线和源键 | 所有引用这份定义并采到该区间的调用 |
| 只让 Happy 的第二次眨眼变浅 | Happy 内连接到 Blink.time 的映射曲线，将第 48 帧的采样值从第 10 帧改到第 5 帧 | 这条映射受影响的插值区间。第 30 帧和 Idle 的采样值保持不变 |
| 把开合结果用于整个角色 | 所属组合逐层 Export，角色实例的 Application 指向 EyeOpen | 本次角色求值中随后读取该参数的使用处 |

**调用定义只取返回值。** 被调动作独立播放时的时钟和事件游标归播放会话，目标映射归实例。新建调用可以从模板选取输出和默认目标，确认后由当前实例持有应用。后续编辑模板不改变已有接线。子函数通过端口接受实参，不能按名字寻找外层参数或改写另一个 Call 的内部端口。

小猫的 Happy 只用一个 Blink 调用完成两次眨眼。第 30 和第 48 帧是同一条时间映射上的两个键。按调用独立复制会影响这两次眨眼。只改第二次的采样位置，编辑第 48 帧的映射键就够了。

### 同一个 Blink 的四种用法

假设 Blink 有 `time: Seconds` 输入，导出 `open: Control` 和 `lid: Degrees`。下列各行各有自己的 Call ID，引用同一份定义。

| 使用位置 | 传给 Blink.time 的实参 | 结果去向 |
| --- | --- | --- |
| Happy 动作 | `Pace(time)`，秒映射到秒 | 当前动作导出 open，动作实例应用到 EyeOpen |
| 角色微笑 | `Squint(Smile)`，控制值映射到秒 | open 可以传给局部 Eyes，也可以导出给角色实例 |
| 骨骼约束 | 执行到该位置时，将驱动骨角度映射到秒 | 按 Mix 应用 lid，随后更新骨骼世界变换 |
| 定格预览 | `Constant(Seconds, 1/6)` | 只读本次调用的结果 |

秒、角度、控制值和权重保留各自的域。用映射曲线转换单位。时间轴上看到的“帧”由所选时间端口的 FPS 换算，参数轴保留范围、精度和 Repeat。两个调用可以在同一帧分别取 Blink 第 0 和第 10 帧。一个调用的多个使用处共享这次结果。

## 角色如何得到这一帧的参数

给小猫新增一个公开参数 Joy，避免和已有的 Happy 动作重名。拖动 Joy 可以微笑，微笑又让眼睛变窄，原来的眨眼依然可以完全闭眼。

```text
Character [Composite]                             角色实例上的应用
  Joy [Input: Control]
   └─ Call HappyFace(amount ← Joy)
        └─ Call SmileCurve → delta [Control] ──→ Smile   [Add]

  Smile [Input: Control]
   └─ Call NarrowEyes(amount ← Smile)
        └─ Call GainCurve → gain [Ratio] ─────→ EyeOpen [Multiply]

  EyeOpen [Input: Control]
   ├─ Call LidGrid(EyeOpen)   → 眼皮形态
   └─ Call LashGrid(EyeOpen)  → 睫毛形态
```

图中两个组合经各自的 Export 暴露结果。HappyFace 和 NarrowEyes 是 Character 内的同级调用。**调用路径回答“进哪份函数改键”，参数依赖回答“改完会影响谁”。** 两个问题可以沿同一份工程数据查询。把 NarrowEyes 提取出来供另一个角色使用时，函数内部只知道自己的 amount。

取 `delta = 0.8 × Joy`、`gain = 1 − 0.5 × Smile`，三个参数范围都为 0 到 1，应用权重均为 1。[原生测试](../../crates/zipzi-project/tests/function_native/controls.rs)将两条应用按依赖的反序写入，再验证下表和第七个网格。

| Joy | 进入时的 Smile | 应用后的 Smile | 动作给出的 EyeOpen | 六个原网格收到的 EyeOpen |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 0 | 0 | 1 | 1 |
| 1 | 0 | 0.8 | 1 | 0.6 |
| 1 | 0 | 0.8 | 0.5 | 0.3 |
| 1 | 0 | 0.8 | 0 | 0 |
| 1 | 0.4 | 1 | 1 | 0.5 |

### Application 需要补什么

角色 Parameter 仍由一份 [Input 与 Driver](../../crates/zipzi-core/src/state/character_input.rs) 声明。沿用 `Target::Control { instance_id, input_id }`。新增的是**角色输出的混合规则**，以及执行这条应用时读取哪一份值的约定。沿用现有 Driver 接入控件和时钟，不增加用户需要创建的驱动器对象。

对原生角色控制值应用，令 `v` 为本次应用前的值，`x` 为输出，`w` 为 0 到 1 的权重，默认 1。模式和权重保存在 `Application.control`。缺省沿用全权重 Overwrite。权重沿用 Argument 的常量或输出引用，用根组合的 Call ID 和输出 ID 定位 Weight 值，参与相同的依赖检查。这样就不必为了保存权重给根实例再造一个可写目标。

| 模式 | 输出单位 | 混合结果 |
| --- | --- | --- |
| Overwrite | Control | `v + (x − v) × w` |
| Add | Control | `v + x × w` |
| Multiply | Ratio | `v × (1 + (x − 1) × w)` |

每次有效应用后沿用目标域的[归一化规则](../../crates/zipzi-core/src/evaluation/parameters.rs)。未激活的输出、未激活的权重或零权重跳过。非有限值拒绝发布。参数进入和离开每一步的值可供检查，工程只保存声明和制作数据。原 Motion 的淡化、既有表情队列和 Spine 的骨骼混合继续按各自的规则运行。

### 求值和顺序

1. **编译依赖。** 从写入角色 Control 的 Application 反查 Export、Call、实参和权重。读取 A 才能写 B，就建立 A 到 B 的依赖。按依赖安排目标的求值，同一目标的多条应用沿用 `Instance.applications` 的相对顺序。编译结果可重建，不另存一张参数关系表。面板排序和名称变化不影响结果。
2. **得到入口值。** 建模预览从默认值和手动输入开始。播放时接在[现有动作、表情和呼吸之后，角色物理之前](../../crates/zipzi-animation/src/motion_preview.rs)。由此物理能读取联动后的 Smile。没有新应用的工程保持原路径。
3. **依次计算。** 先完成 Smile 的所有应用，再把所得值传给 NarrowEyes。混合公式只读目标的当前累积值。输出、权重或实参若显式索取本轮尚未得到的目标终值，报告完整依赖路径。例如 `Smile → EyeOpen → Smile` 在提交时失败。普通 Add 读取累积值合法。组合递归和局部实参环继续由现有编译器拒绝。
4. **向下游交付。** 物理及后续宿主步骤可继续更新工作参数。网格、骨骼、命中、SDK 和画布使用同一次求值在各自位置产生的结果。播放快照交给几何求值时标明参数已处理，避免再次乘以 0.6。单独从建模输入启动时走同一个参数求值入口。
5. **区分采样和应用。** 直接采样函数定义仍只返回给定实参下的输出。查询角色实例可查看入口值、逐条贡献、最后结果和路径。纯采样不修改角色、推进播放器或发送事件。每次拖动从当次输入重新求值，上一帧的 0.6 不会累乘成 0.36。

同一次调用若既产生参数贡献也导出骨骼值，应在首次需要它时确定实参，保留这一调用的结果供后续应用。希望在物理后用新参数再次取样时，使用另一个 Call。缓存至少区分文档版本、实例、完整调用路径、有效实参和求值位置。禁止把可复用定义 ID 当作一次调用的身份。

上述依赖排序只适用于新增的原生参数联动。骨架约束和已有的物理组有作者指定的先后顺序，读到的是执行到该位置时的值。跨帧状态仍归播放会话。v3 的状态、回放和旧系统迁移沿用这个边界。

## Slider 如何使用同一个 Call

设有两个按顺序执行的约束。第一个根据头部角度控制一段表情动作，第二个使用手动 Frame 控制眨眼。表情动作里给第二个约束的 Frame 和 Mix 打键。这里沿用小猫的 Blink，约束只选取它的 Lid 输出。

```text
约束位置 1    读此刻的 Head.rotation
              → 映射到秒 → Call FaceMotion(time)
              → Application 写位置 2 的 Time 和 Mix

约束位置 2    读此刻的 Time 和 Mix
              → Call Blink(time)
              → Application 混合到 Lid.rotation → 刷新后代
```

当第一个约束把第二个约束的时间设成 1/6 秒，且第二个约束的 Mix 为 1 时，小猫 Blink 的 Lid 轨取到 9°。两个约束各执行一次。调换顺序，Blink 先使用进入它时已有的时间，本轮不回跑。**如果只是想在 FaceMotion 内部复用 Blink，直接加一个子 Call 即可，骨架里无须多出一条约束。**

### Slider 的存储与执行

- **v54 基线。** [Slider 求解器](../../crates/zipzi-core/src/skeleton/constraints/slider.rs)能采样包含子调用的动作。前一约束改骨骼、后一约束读取该骨骼也有[顺序测试](../../crates/zipzi-spine/tests/slider.rs#L119)。该版本会拒绝目标动作的 `Channel::Constraint`。主动作已有的 Slider 轨继续保留。
- **保存位置。** 原约束 ID 保留顺序、皮肤激活和可被打键的 Time、Mix 等宿主属性。v55 中约束引用 `slider/<约束 ID>` 实例，其根组合的 `sample` 调用引用动作定义。[编译与还原](../../crates/zipzi-core/src/function/slider.rs)共用同一套生成规则。几个约束可以共享动作定义，分别持有输入和应用。读取时从该调用还原骨架编辑入口使用的动作 ID，逐项核对实参、输出和目标。不能无损还原的结构会报错。原生模型无需 `FunctionDef::Slider`。
- **输入与输出。** 手动模式读取当前位置的 Time，骨骼模式在该位置读取局部或世界属性并按原映射换算。沿用宿主输入绑定，保留负时间、零时长、Loop、Additive 和缩放符号规则。骨骼模式按原规则重算时间。支持骨骼标量、槽颜色、附件序列，以及写入另一个 Slider 的 Time、Mix。写入只在本轮求解中有效，目标按序读取，已执行的目标不回跑。对于 Blink 这类同时输出角色参数和骨架轨的动作，菜单标注“仅骨架输出”。Slider 只消费骨架轨，EyeOpen 仍由角色控制。若需要进一步筛选骨架轨，可在组合动作里通过 `AddCall.outputs` 选择。目标事件静默，不启动第二个播放器或重新求解骨架。
- **兼容性。** 导入时由原约束和轨道恢复同一份调用。外部格式的目标身份、映射和混合有无损表示时才写出。不能表达的路径列出调用、通道及原因。保留原数据，不自动烘焙或静默删轨。

这也划清了与 v3 草案的分工。v2.5 先验证普通调用能覆盖参数联动和 Slider，v3 在这个基础上迁移已有 Expression、Physics、Pose 和其余约束的所有权。宿主的执行位置可以来自原有约束序列和播放步骤，不能形成另一棵可嵌套的调用树。

## 给 Function Editor 的接口

[角色联动求值](../../crates/zipzi-core/src/function/controls.rs)只编排参与联动的调用和应用。单个调用的其他输出可以在几何阶段复用。SDK 有三个入口。

- `QueryFunctionDefinition` 返回函数体、应用和调用位置。路径包含 Slider 的 `sample` 调用。
- `QueryFunctionSamples` 纯采样，实参由调用者给定。`QueryFunctionControls` 接收角色输入和想看的导出 ID，返回 `entry`、`contributions`、`parameters` 和 `outputs`。贡献含源调用路径、混合方式、权重及其来源、前值、后值。未指定的参数取默认值，空输出列表只查询联动，不启动播放或物理。
- `ScalarKey` 编辑标量曲线，`ExportOutput` 转发子调用输出，`ApplyControl` 建立或修改应用，`MoveControl` 调整同一目标上的先后顺序，`RemoveControl` 解除应用并保留源。使用 [Python Draft 测试](../../crates/zipzi-python/tests/test_kernel.py)可以复现共享源改键、撤销及重开。

SDK 与编辑器读取同一个候选版本。具体交互、示例、接口清单和 Timeline 的替换顺序移至 [Function v2.6 · Function Editor](function-v2.6.md)。

## 分阶段交付

下表保留原迁移顺序。当前读写版本和操作入口见[直接试用](#直接试用)及[工程升级和回退](#工程升级和回退)。

每批都要能从实际编辑入口操作，通过 SDK 查询同一个结果，再保存重开。沿用 `Editor::document()`、SDK Draft、预览和历史。保留可工作的原入口直到对应操作可在新入口完成，避免重演 [v1 记录的面板断开问题](function-v1.md#上次哪里断了)。Function Editor 可以从第 1 批开始接入。

| 批次 | 用户能验证的结果 | 工程与回退边界 |
| --- | --- | --- |
| 0　固定现状 | 用小猫重复本文的局部传值、全局拒绝和骨骼采样。保留 Happy、Idle、二维转脸、Diamond 原件及旧构建结果 | 从 v54 原件生成独立基线。数值、调用身份和真实窗口表现分别记录 |
| 1　查询与局部调用 | 从一个网格定位到实参、曲线和所有使用处。改父调用、改共享源、只改当前路径均可撤销 | 沿用 v54。先接现有查询和编辑命令，新视图可独立撤回 |
| 2　打通一个角色参数 | 在小猫上把 `Blink.open` 应用到 EyeOpen。六个网格联动，新绑定自动跟随，删除应用恢复原状 | 先做 Overwrite 和新格式副本往返。用真实角色求值验证，不能只看纯函数采样结果 |
| 3　串联与混合 | 建立 Joy → Smile → EyeOpen，改权重、顺序和键，播放 Happy、Idle，同时验证眨眼和微笑 | 加入 Add、Multiply、动态权重和循环诊断。独立验证播放、建模、命中与预览取消。完成后固定一份可读写该格式的构建 |
| 4　迁入 Slider | 先让原 Slider 从 Call 取值并通过新旧对照，再接通一条动作轨写另一个约束的 Time、Mix。交换顺序能看到区别 | 每次只切换一种写入来源。先验证手动小骨架，再验骨骼驱动和 Diamond。原始导入样例留作回退依据 |
| 5　切换与清理 | 新建、导入、编辑、撤销和重开都走同一条调用路径。旧操作仍能定位到同一源 | 新格式回退演练通过后单独切换默认写入。清除已被取代的运行时分支和重复可写字段，保留历史解码 |

### 实现落点

1. **契约与编辑。** 扩展 [FunctionEdit](../../crates/zipzi-contract/src/function/edit.rs) 和[命令实现](../../crates/zipzi-core/src/state/function_data/edit.rs)，允许显式选择导出、应用目标、模式、权重和顺序。沿用现有 AddCall、SetArgument 和 ArgumentKey。创建普通标量映射不应要求先指定骨骼或创建一段动作。删除定义、端口或调用前列出受影响的引用，包含模板、隐藏调用和权重。
2. **编译和执行。** [FunctionPlan](../../crates/zipzi-core/src/function.rs) 校验类型和读写依赖，[FunctionProgram](../../crates/zipzi-core/src/function/program.rs) 提供按输出采样和实参追踪。由角色实例执行有序应用。同步更新[建模](../../crates/zipzi-core/src/evaluation/evaluator.rs)与[播放](../../crates/zipzi-animation/src/motion_preview.rs)入口，验证直接绑定和嵌套网格读到同一版工作参数。旧的批量取样接口仍可用于独立定义。
3. **持久化。** 验证[分离与合并](../../crates/zipzi-core/src/state/function_data/wiring.rs)、[收集](../../crates/zipzi-core/src/state/function_data/collect.rs)、[恢复](../../crates/zipzi-core/src/state/function_data/restore.rs)及[工程编解码](../../crates/zipzi-project/src/codec/functions.rs)均保留局部调用、无外部目标的中间结果、权重来源和 Application 顺序。原约束与新调用转换时保留宿主 ID、原目标轨和所有资源身份。

### 工程升级和回退

v2.5 使用原生文档 v55。角色 Control 输出和 Slider 调用都需要新契约。打开 v54 及更早的工程沿用升级提示，取消原件不变，可以另存为新副本。

- **版本边界。** 默认写入 v55。后续 v3 如需增加不兼容字段，另行升版。回退到 v54 构建时使用保留的原件，不降版写入 v55 工程。
- **保留旧工程。** 沿用[历史分派](../../crates/zipzi-project/src/codec/state_decode.rs)。覆盖 v22–39、v41–48、v53、v54，保留 v25–37 带旧式骨骼附件记录的例外。v40、v49–52、未知版本与损坏布局继续拒绝。每个受支持版本执行打开、存为当前格式、重开、再存、再重开。只打开不改原件，不标脏，不增加历史。
- **回退可验证。** 旧工程由基线构建保留可编辑原件。新格式用两个能理解完整契约的独立构建交叉改键、保存、重开与重放。检查源键、端口、调用路径、顺序、共享与独立关系。发布前模拟写入失败、目标被删除、无效引用与循环。失败时原文件、正式快照、Undo 和已展示画面均不变。

## 验收清单

| 场景 | 必须捕获的错误 |
| --- | --- |
| 小猫局部和全局两种接法 | 局部实参泄漏给其他网格，或全局只更新了显式列出的六个网格。增加第七个网格并验证删除应用后的恢复 |
| 混合与顺序 | 取初值 0.4，先 Add 0.2 再 Multiply 0.5 得 0.3，反序得 0.4。单独对 0.4 以半权重乘 0.5 得 0.3。覆盖 Repeat、首键前无贡献和不合法单位 |
| 调用与循环 | 同帧 Blink 的两个调用分别取 0 和 10 帧，得到开合 1 和 0。检查同一结果多处读取、共享源改键、独立复制、权重成环、定义递归及错误路径 |
| 播放与建模 | Joy 保持 1，Smile 初值为 0，眼睛全开时反复求值保持 0.6。重绘、查询、回拖、切换动作不重复混合。物理读取本次联动值。原工程没有新应用时与基线一致 |
| Slider | 在[已有约束测试](../../crates/zipzi-spine/tests/slider.rs)上增加两个独立约束的 Time、Mix 串联、反序、关闭及骨骼来源。用 [Diamond 两种输入](../../crates/zipzi-project/tests/function_native/slider.rs)检查矩阵、颜色、序列、事件和两次重开 |
| 编辑器与历史 | 从真实入口连续移动两次，候选、画面和关联控件一起更新。分别验证开始、释放、取消、一次 Undo、过期候选及无关投影重建计数。沿用 [UI 性能要求](../references/ui-performance.md)和[小猫窗口验收](../../crates/zipzi-editor/acceptance/screenshots/function_scene.rs) |
| 保存与外部交换 | 在[历史兼容测试](../../crates/zipzi-project/tests/native_compatibility.rs)和[原生调用往返测试](../../crates/zipzi-project/tests/function_native/v54.rs)中交叉验证新旧工程。外部格式无法表示的接线必须能定位，禁止丢失后仍报告成功 |

**交付判断。** 作者可以从任一眼部网格找到驱动它的公开参数，再进入实际调用的函数改键。换成时间或骨骼来源后，同一份函数依然能被复用。整个过程只需要理解输入、调用和结果去向。
