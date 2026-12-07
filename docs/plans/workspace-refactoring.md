# 项目级架构重构方案

**首批已实施。Runtime 统一报告草稿状态，Editor 在工作区现有宿主创建空白会话。** SDK 的 `AuthoringSession` 持有正式内容和 Undo/Redo 历史。Runtime 持有驻留会话并检查客户端权限，Editor 可以直接读取不可变的 SDK 快照。[依赖声明](../../crates/zipzi-editor-core/Cargo.toml) · [Runtime 持有会话](../../crates/zipzi-runtime/src/runtime.rs#L21) · [SDK 发布与历史](../../crates/zipzi-sdk/src/authoring/session.rs#L137)

## Editor、Runtime 与 SDK 的职责

| 模块 | 应由它决定的问题 |
| --- | --- |
| Editor | 用户选中了什么、怎样吸附和预览、手势何时提交或取消、发布后刷新哪些视图。桌面宿主组装 Runtime，文档视图使用绑定到会话的客户端。 |
| Runtime | 哪个客户端有权操作这个会话或 Draft、哪个 Worker 持有它、这次调用之后草稿处于什么状态、哪些发布需要通知订阅者。 |
| SDK | 对指定对象执行一次编辑会产生什么模型结果，候选是否可以安装，以及一次正式发布如何进入历史。领域校验继续复用 Core。 |

### Runtime 草稿状态与工作区新建会话

桌面宿主组装 Runtime。首批收回两个由宿主掌握的决定，即草稿操作之后的生命周期与新建会话的归属。[桌面宿主组装](../../crates/zipzi-editor/src/host.rs#L55)

- **新建标签页。** `Editor::new_document` 直接用工作区 Runtime 创建会话并初始化视图。运行时锁覆盖会话创建、空白标记和初始化失败时的清理。新标签页打开时视为干净，重新附着时按原始版本识别空白状态。独立调用 `Document::new_blank` 时创建自己的宿主。[工作区新建](../../crates/zipzi-editor-core/src/workspace.rs#L156) · [空白文档初始化](../../crates/zipzi-editor-core/src/document.rs#L451)
- **编辑失败后的草稿状态。** 原生批处理、预览、发布和对应的协议入口共用 Runtime 的 `DraftOperationError`。状态在同一次宿主访问内采集，按调用者权限披露。Editor 在 `ready` 或 `working` 时保留手势，在草稿结束或调用者失去访问权限时释放手势。协议把状态编码进原响应，重试时直接重放。[结果类型](../../crates/zipzi-runtime/src/types.rs#L14) · [协议编码](../../crates/zipzi-runtime/src/protocol/mod.rs#L397) · [Editor 手势状态](../../crates/zipzi-editor-core/src/runtime_host.rs#L656)

这种混用在后台操作上也有成本。改父级的预览要同时得到更新后的草稿和一份供用户确认的转换报告。Runtime 的批处理任务只返回新的草稿来源，于是 Editor 的 `worker_batch` 自己取出 Work、接回 Completion、释放 Job，另用共享变量把报告带回来。将来迁移这条路径时，桌面宿主可以继续选择执行器，Runtime 的原生接口应将报告和草稿更新作为同一次任务结果交付，并把报告计入结果预算。[改父级预览](../../crates/zipzi-editor-core/src/authoring/reparenting.rs#L72) · [Editor 取回报告](../../crates/zipzi-editor-core/src/runtime_host.rs#L549) · [Runtime 批处理结果](../../crates/zipzi-runtime/src/runtime.rs#L940)

**验收覆盖。** 两个客户端操作同一会话，覆盖准入拒绝、已受理命令失败、无效预览、外部发布和无权访问。原生与协议路径对照草稿状态，协议用例还检查原响应重放。工作区用例检查宿主的容量限制、空白标签页的重新附着，以及第二个客户端在同一 SessionKey 上发布和 Undo 后的内容与历史。[协议重放](../../crates/zipzi-runtime/src/protocol/tests.rs#L35) · [原生与协议对照](../../crates/zipzi-runtime/src/protocol/tests.rs#L83) · [工作区新建与历史](../../crates/zipzi-editor-core/tests/cases/runtime.rs#L681)

### 由 SDK 执行时间轴事件编辑（后续）

这项迁移需要明确公开操作的语义。现有 `SetEvent` 支持插入并按时间排序。Editor 修改已有事件时允许保留原顺序和亚帧时间，需先为这组行为建立 Rust、协议和时间轴的对照用例。

**时间轴的一次删除暴露了第二条边界。** 同一次选择里可以既有关键帧又有事件。Editor 为关键帧生成 `DeleteKeys`，为事件却自行过滤 `clip.events`，随后把整个 `MotionClip` 交给 SDK 替换。改事件时间或文本也走整片替换。与此同时，脚本可以通过 Runtime 调用 SDK 的 `edit_motion`，它已支持 `DeleteEvents` 和 `SetEvent`。两条路径最终共享校验和历史，但“改哪个事件、怎么改”在校验之前已经各实现了一次。类似分叉也出现在普通通道写入第一个关键帧时，Editor 直接构造完整的 `MotionTrack`。[混合选择删除](../../crates/zipzi-editor-core/src/timeline/editing.rs#L379) · [事件编辑](../../crates/zipzi-editor-core/src/timeline/editing.rs#L459) · [整片替换](../../crates/zipzi-editor-core/src/timeline/editing.rs#L1255) · [SDK 命令分派](../../crates/zipzi-sdk/src/authoring/commands/dispatch.rs#L329) · [首个关键帧](../../crates/zipzi-editor-core/src/timeline/editing.rs#L785)

**先迁移事件删除。** Editor 提供当前 clip、选中的事件和关键帧 ID，在同一个基线预览里组合现有 SDK 操作，仅在松手时发布一次。该路径要保留“目标属于当前 clip”的约束。再迁移事件修改。现有 `SetEvent` 同时支持新增、替换和按时间排序，而 UI 只允许修改已存在的事件，并且只改文本时要保留亚帧时间。由 SDK 提供符合这项语义的操作，保留原事件的其余载荷和既有顺序约定。吸附、选区、最后一次合法预览和重绘仍由 Editor 控制，Runtime 负责来源、准入与发布路由。[现有事件操作](../../crates/zipzi-core/src/model_validation/motion_authoring.rs#L514) · [SDK 预览机制](../../crates/zipzi-sdk/src/authoring/draft.rs#L126) · [亚帧用例](../../crates/zipzi-editor-core/tests/cases/timeline/clips_keys.rs#L442)

**验收。** 用同一初始快照分别走时间轴、Rust SDK 和协议入口。对同一组目标比较提交后的事件 ID、时间、载荷、顺序和 Undo 结果。混合删除只有一次历史记录，拖动中的非法输入仍显示上一次合法候选，取消不发布。此后改一条事件编辑规则，应只需改 SDK 所调用的领域实现，各入口仅更新各自的交互或编码。[时间轴候选用例](../../crates/zipzi-editor-core/tests/cases/timeline/playback_clipboard.rs#L223) · [SDK 事件与历史用例](../../crates/zipzi-sdk/tests/motion_library.rs#L1073)

## 已记录的模型与格式边界

### Core 定义当前模型，边界模块负责兼容

Cargo 的编译依赖是 Core → Contract、Project → Core、SDK → Core 和 Project。真正限制模型演进的，是同一个类型或入口还承担了什么兼容义务。沿着动作的读写链，可以看到来自旧文件和现有客户端的两种约束。[Core 依赖](../../crates/zipzi-core/Cargo.toml) · [Project 依赖](../../crates/zipzi-project/Cargo.toml) · [SDK 依赖](../../crates/zipzi-sdk/Cargo.toml)

| 变化来自哪里 | 今天在哪里作决定 | 对下一次修改的影响 |
| --- | --- | --- |
| 历史工程升级 | Project 识别版本，Core 的 `OwnedDocument` 同时接受旧 `rig` 和当前 `skeletal`。归档加载再通过 Core 的诊断回调取回迁移警告。[版本分派](../../crates/zipzi-project/src/codec/state_decode.rs#L21) · [构造输入](../../crates/zipzi-core/src/state/domains.rs#L22) · [加载回调](../../crates/zipzi-project/src/archive/state_io.rs#L108) | 修改“同名同时间的旧事件如何匹配”，需要改通用模型构造器背后的迁移代码。这个决定只在解释旧工程时有意义。[事件匹配与歧义诊断](../../crates/zipzi-core/src/state/motions.rs#L95) |
| 当前客户端协议 | Core 的记录表直接存 Contract 的 `MotionClip`。公开的 `CreateMotion`、`PutMotion` 接收同一个类型，Python 类也暴露了普通轨道和骨架通道的组织方式。[Core 记录表](../../crates/zipzi-core/src/state.rs#L89) · [类型来源](../../crates/zipzi-core/src/document/motions.rs#L102) · [公开命令](../../crates/zipzi-contract/src/kernel_commands.rs#L633) · [Python 载荷](../../crates/zipzi-python/client/python/zipzi/values/motion.py#L230) | 如果想重新组织内存里的轨道集合，又要兼容既有客户端，今天就得在这个共享类型上同时解决两个问题。Project 已经有一个成功对照：v43 引入独立的 `MotionWire`，磁盘可以使用统一轨道数组，客户端继续使用原来的形状。[文件表示与双向转换](../../crates/zipzi-project/src/codec/motion_tracks.rs#L17) |

**第一步先迁移一条真实的历史规则。** 以 v27 骨架动作为验收样例，在 Project 解码后统一处理支持版本中的旧骨架布局，把轨道和事件归入当前动作。Project 收集可恢复的迁移诊断，再把当前记录交给 Core。Core 继续决定当前文档的 ID、引用和轨道是否合法。借此逐步收窄 `OwnedDocument` 的旧输入。Spine 也在使用的骨架写入与校验可以继续复用。沿用当前打开工程的内存预算并保留错误定位。仓库已有一条 v27 用例同时覆盖已注册／未注册动作、重名同时间事件、诊断和保存重开。实施时还要走原有支持版本的打开、保存、重开门槛，以及旧附件记录的拒绝用例。[旧骨架入库](../../crates/zipzi-core/src/state/bones.rs#L117) · [Spine 的当前写入路径](../../crates/zipzi-spine/src/clips.rs#L668) · [v27 端到端用例](../../crates/zipzi-project/tests/native_compatibility.rs#L685) · [旧附件兼容约定](../../crates/zipzi-project/tests/native_compatibility.rs#L1563)

**第二步选一个确实要改变内存结构的类型。** 下文的表情来源场景就是候选。由 Core 持有类型化场景，在 SDK 命令入口把 Contract 表情转换为原生记录，在公开读取出口做反向投影。稳定的 ID、枚举等值类型继续共享，Contract 仍能独立生成 Python schema。验收时，一次内部表示调整应能让现有 Python 命令、查询结果和当前文件形状逐项保持兼容，Core 的编辑与校验则直接使用新结构。只搬 Rust 文件不能达到这个目标。[SDK 的命令分派](../../crates/zipzi-sdk/src/authoring/commands/dispatch.rs#L261) · [Contract 的独立生成约定](../../crates/zipzi-contract/README.md#L20)

### 让文件导入和 Draft 导入共用格式转换流程

文件导入从路径创建新工程，Draft 导入把内容追加到已有 Part。两者本应分别负责找文件、检查编辑锁和提交事务。然而，Project 和 SDK 还分别决定何时将预乘 Alpha 像素转换为非预乘 RGBA、把转换后的图像登记为哪个资产、再用哪组资产解析图集区域。Spine 已经统一了解析器、透明度规则和骨架构造。中间这段把格式结果落到 Zipzi 资源与文档的流程仍有两个实现。[Project 文件入口](../../crates/zipzi-project/src/spine.rs#L150) · [SDK Draft 入口](../../crates/zipzi-sdk/src/authoring/commands/resources.rs#L70) · [Spine 图集规则](../../crates/zipzi-spine/src/atlas.rs#L31)

提交 `dd9e1d94` 调整了没有显式透明度标记的图集页。除了 Spine 本身，Project 的文件入口和 SDK 的编辑命令都要跟进。新工程可以直接登记转换后的图片，已有工程里的原图可能被其他网格共用，必须保留原资产。值得共享的是页解释、转换和区域映射的顺序，以及它们之间传递的数据。资产的来源和归属应显式传入。[新工程用例](../../crates/zipzi-project/tests/spine_workflows.rs#L85) · [已有工程共享原图用例](../../crates/zipzi-sdk/tests/spine_fk.rs#L313)

**首批只收拢 Spine 图集导入。** 可以先放在现有 Project 的 Spine 模块，它已经能同时使用格式解析器和图像资源，SDK 也已有到 Project 的依赖。让文件入口提供读出的图像，Draft 提供已有资产及其图像。共同流程产出页到目标资产的映射和待加入的资源，再调用已有的区域解析。文件发现、受管导出包的回读和可选裁图仍属于文件导入，锁检查、出错时中止批次仍由 Draft 处理，最终发布归 SDK 会话。验收用同一份骨架、图集和像素分别走两个入口，对照有标记和无标记页的有效像素及 UV，同时检查已有工程的共享原图，以及失败后正式快照和历史是否保持原状。今后改页解释规则，应能在一处完成，两个入口各自的事务测试继续通过。[Project 对裁图与回读的处理](../../crates/zipzi-project/src/spine.rs#L184) · [Draft 的资源登记](../../crates/zipzi-sdk/src/authoring/commands/resources.rs#L122)

在这个方向内，先迁移旧骨架动作，已有保存重开对照。随后在表情场景真正需要换表示时引入公开载荷转换。Spine 共用流程可独立实施。

## 文档模型内部的重构

### 由模型声明对象之间的关系

以“网格 M 被用作遮罩”为例。消费方可以是另一个网格，也可以是离屏合成对象。下面四条路径都要认出这两种对象的 `masks` 字段，各自真正需要回答的问题却不同。

| 入口 | 它需要决定什么 | 它今天还需要知道什么 |
| --- | --- | --- |
| Core 引用查询 | 向调用者报告哪些对象引用 M | 遍历 Mesh、Offscreen，分别匹配它们的遮罩 ID。[引用查询](../../crates/zipzi-core/src/model_validation/references.rs#L87) |
| 删除预检 | 删除 M 会改写哪些字段，能否提交 | 再遍历两类对象，把每个命中转成带数组位置的删除报告项。[删除索引](../../crates/zipzi-core/src/state/deletion/index.rs#L292) |
| 复制 Part | 复制范围内的遮罩指向副本，范围外的继续指向原对象 | 在两类对象各自的复制代码中寻找并改写遮罩 ID。[网格复制](../../crates/zipzi-core/src/model_validation/organization/lifecycle.rs#L279) · [离屏对象复制](../../crates/zipzi-core/src/model_validation/organization/lifecycle.rs#L321) |
| Editor 对象关系视图 | 按场景顺序展示“使用／被用作遮罩” | Editor 已调用 SDK，其下的 SDK 又遍历同一对字段。[Editor 投影](../../crates/zipzi-editor-core/src/objects/masks.rs#L30) · [SDK 遍历](../../crates/zipzi-sdk/src/dependencies.rs#L339) |

**值得收回到模型里的知识是“引用存在哪里、指向哪类对象”。** 删除最后一个遮罩时如何处理反转标志、复制多大范围、界面如何排序，各自有独立的业务含义。仓库里已有可借鉴的设计。提交 `bb357df3` 给骨架加了类型化的关系遍历，如今 Core 引用查询和 SDK 依赖展示都调用它。遮罩还需要识别可改写的具体字段，现有 `DeletionIndex` 已经能表达持有者、字段位置和目标。[骨架关系](../../crates/zipzi-contract/src/skeleton/relations.rs#L71) · [Core 调用](../../crates/zipzi-core/src/model_validation/references.rs#L32) · [SDK 调用](../../crates/zipzi-sdk/src/dependencies.rs#L373) · [删除策略](../../crates/zipzi-core/src/state/deletion/index.rs#L452)

**第一个 PR 只迁移遮罩。** 在 Core 为持有遮罩的记录提供按顺序枚举和按 ID 映射改写的操作，两者共用同一处字段定位。每条引用带持有者、遮罩位置、目标网格。位置只在读取它的快照内有效。先让查询、SDK 展示和删除索引消费同一份定义，再让 Part 复制传入自己的新旧 ID 映射。删除仍按现有预算建立索引并生成变更报告，Editor 仍能单独刷新遮罩。整个改动可以在现有文档记录和文件格式上完成。[删除索引预算与作用域](../../crates/zipzi-core/src/state/deletion/mod.rs#L23) · [复制时的 ID 映射](../../crates/zipzi-core/src/model_validation/organization/lifecycle.rs#L842)

**用一个场景决定是否推广。** 让一个 Part 内的网格和离屏对象都引用 M，其中一个还引用范围外的 N。复制带 M 的 Part，两个副本应指向 M 的副本，N 仍指向原对象。再删除原 M，对照引用查询、Editor 展示、删除预检和提交后的文档，Undo 后应恢复原关系与顺序。评审时假设第三种对象也支持遮罩且沿用相同规则。把它接入模型的遮罩关系后，还得改哪一个入口才能发现它？如果四个入口仍需逐一适配，就把试点停在这里。[复制用例](../../crates/zipzi-sdk/tests/organization_authoring.rs#L757) · [删除与 Undo 用例](../../crates/zipzi-sdk/tests/deletion.rs#L242)

### 将可编辑的来源数据建模为显式字段

CAN3 表情同时有两类内容。播放时使用表情参数条目，导回 CAN3 时还需要原场景的布局和非参数轨道。一份已有测试清空了表情的全部参数条目，原场景里的轨道仍引用 Parameter 和 Part，删除任一对象都会被拒绝。可见这份场景有模型身份、引用和生命周期。今天它作为整段 JSON 存在 `ExpressionAsset.extensions["ZipziSourceScene"]`，这个字段在 Rust 和 Python 的声明里都被描述为保留未知来源数据。[表情模型](../../crates/zipzi-contract/src/document/motion.rs#L341) · [现有删除用例](../../crates/zipzi-cmo3/tests/import.rs#L579) · [CAN3 重建表情](../../crates/zipzi-cmo3/src/can3.rs#L373) · [Python 声明](../../crates/zipzi-python/client/python/zipzi/values/expressions.py#L11)

这个边界已经影响过格式演进。v43 统一动画轨道时，提交 `9ef17b9a` 还要在原生编解码器里按这个字符串找出内嵌动作，转换其中的轨道。今天 Core 删除关键帧也要先把整段 JSON 还原成 `MotionClip`，改完再写回。同类问题还出现在动作的来源时间范围上，SDK 缩放时间必须直接把新范围写入 `"ZipziSourceKeyRange"`。如果继续沿用这个设计，每接入一种需要编辑的来源数据，原生编辑操作都可能再承担一部分格式知识。[v43 编解码](../../crates/zipzi-project/src/codec/motion_tracks.rs#L176) · [Core 删除](../../crates/zipzi-core/src/state/deletion/leaves.rs#L163) · [SDK 缩放时间](../../crates/zipzi-sdk/src/motion_curve.rs#L1038)

**先迁移表情来源场景。** 让原生表情记录显式持有可选的类型化场景，以表情为所有者。Core 直接校验和遍历其中的轨道与引用。表情参数条目继续决定播放贡献，CAN3 导出按现有规则合成两者。Project 在文件边界读写原来的键，Runtime 命令和 Python 仍可通过现有载荷读写，由边界适配成同一份内存数据。格式无法解释的第三方扩展以及用于检验往返保真度的来源 ID、哈希继续按原有约定保存。[表情校验](../../crates/zipzi-core/src/model_validation/expressions.rs#L7) · [公开命令](../../crates/zipzi-contract/src/kernel_commands.rs#L647)

**验收看两条路径。** 其一，打开含内嵌场景的 v42 工程，以当前格式保存并重开，源轨道和关键帧 ID、引用约束、CAN3 导出结果与迁移前一致。其二，用现有 Python 载荷写入表情并读回，同时验证未知字段、来源哈希及格式错误的拒绝行为。完成后，删除和校验代码应能在完全不知道 JSON 键名的情况下处理内嵌场景。再用同一判据决定是否迁移动作的来源时间范围。[v42 保存重开用例](../../crates/zipzi-project/tests/motion_tests.rs#L91) · [未知同名字段的往返用例](../../crates/zipzi-project/tests/motion_tests.rs#L223)

## 已记录的局部工程改进

以下七项保留前两轮在 `0ddf8215` 附近记录的实现路径与测量结果，编号仅用于查阅。它们可以按具体故障、性能需求和交付计划独立排期。

| 编号 | 重构目标 | 首批改动 | 决定是否继续的依据 |
| --- | --- | --- | --- |
| 1 | Runtime 统一导出任务的准入和发布协调 | 把 Editor 的 Runtime 包导出接入现有任务队列 | 两个入口争用目标时得到一致结果，导出内容仍是用户确认的快照 |
| 2 | 按 ID 查对象与按顺序列举分开实现 | Mesh、Parameter 点查直接访问现有记录表 | 每个地址只需一次记录查找，响应顺序、来源和内容相同 |
| 3 | 三种 GPU 后端共享离屏颜色缓冲的规划 | 先提取 Metal 和 wgpu 的纯 CPU 布局与字节计算 | 同等输出条件下布局与字节数一致，原生像素对照通过 |
| 4 | 在 Contract 声明查询的返回类型 | 贯通一个已有类型提示的查询和一个缺少提示的查询 | Rust 返回值、Python 两种查询入口和现有 wire 格式能对照验证 |
| 5 | 统一动画空间查询和画面的可见性 | 让可见命中考虑模型整体不透明度 | 全透明时可见命中为零，原始几何仍可读取 |
| 6 | 将网格生成移到后台任务 | 宿主只做准入，Worker 执行生成 | 生成尚未完成时，另一客户端可以完成查询 |
| 7 | 复用已配对的快照资源表 | 非资源编辑复用已验证的资源映射 | 参数预览无须扫描资产，换图与 Undo 仍持有正确像素 |

### 1　让 Runtime 协调 Editor 和 Connected 客户端的模型导出

Editor 和 Runtime 已经共用 Project 的编解码和文件发布代码，分叉发生在**开始写之前**。Editor 在文件选择器关闭后新建 `zipzi-export` 线程，直接调用 `TransferSnapshot::publish_with_options`。这份快照带有来源会话的保护路径。Runtime 的 `request_export` 还会检查所有驻留工程和待处理任务的目标，申请工作内存并登记目的地。Editor 直接写入时，其他客户端看不到这笔待处理导出。这里确认的是准入差异，尚未观测到文件损坏。[Editor 执行路径](../../crates/zipzi-editor/src/transfer.rs#L194) · [快照捕获范围](../../crates/zipzi-runtime/src/runtime/hosting.rs#L35) · [Runtime 准入](../../crates/zipzi-runtime/src/runtime/tasks.rs#L605) · [Project 文件保护](../../crates/zipzi-project/src/transfer.rs#L209)

**迁移方式。** 在 Runtime 内把“捕获来源”和“为已捕获快照提交任务”拆成两步。现有协议继续按 `QuerySource` 捕获后提交。Editor 从同一个宿主取得绑定客户端和会话的快照句柄，保留到用户选完路径，再走同一个准入函数。这样即使选择路径期间发生新发布，写出的仍是用户确认的版本。Runtime 持有目的地预留、内存和 Job，Project 执行编码和文件发布，Editor 展示完成状态、警告与对象定位。保留 Editor 当前记住导出画布设置的时机。[Editor 准备导出](../../crates/zipzi-editor-core/src/workspace/transfer.rs#L9) · [Runtime Worker](../../crates/zipzi-runtime/src/jobs.rs#L299)

先迁移 Runtime 包，再接入 Cubism、Spine 和 PSD。PSD 已有 Project 实现，当前协议的任务格式只有前三种，可先作为宿主内部格式接入。Spine 的 `spine_issues()` 会在首次调用时构造完整导出计划，Editor 目前在 UI 调用栈上执行它。这一步也迁入可取消的后台准备任务，并把同一份计划交给最终写入。[UI 上的 Spine 预检](../../crates/zipzi-editor/src/transfer.rs#L50) · [Spine 计划缓存](../../crates/zipzi-project/src/transfer.rs#L133) · [协议格式](../../crates/zipzi-contract/src/kernel_tasks.rs#L84)

**验收。** 同一宿主下，Editor 和 Connected 客户端以两个会话分别导出到相同或嵌套目标，后到的一方在写文件前得到 `PROJECT_BUSY`。取消选择不占用目标，任务失败会释放预留，文件已经成功发布后的晚到取消仍报告成功。打开选择器后修改模型，导出的文件应匹配选择器打开时确认的快照。[现有导出集成测试](../../crates/zipzi-runtime/tests/runtime.rs#L191) · [晚到取消测试](../../crates/zipzi-runtime/src/resident_tests.rs#L1841)

### 2　让对象点查使用快照的记录表

`Query::Objects` 接受最多 256 个地址。Bone、Slot 等已有专用查找分支，Mesh 和 Parameter 则对每个地址重新构造 `records(s, kind)` 并从头 `find`。这两个域在 `DocumentState` 上已经支持按 ID 访问。在一个有 10,000 个 Mesh 的快照中，按存储顺序请求末尾 256 个不同 ID，现有循环需要比较 **2,527,360 次 ID**。这是按代码计算的访问次数，未换算为耗时。[对象查询分派](../../crates/zipzi-runtime/src/query.rs#L590) · [枚举实现](../../crates/zipzi-runtime/src/query.rs#L129)

**迁移方式。** 在 Runtime 查询层区分按 `(kind, id)` 取一条记录和按模型顺序取一页。第一批把 Mesh、Parameter 接到 `s.mesh(id)`、`s.parameter(id)`，沿用现有 `QueryRecord` 的输出和大小限制。第二批为其他有直接访问器的域做相同迁移。普通集合分页从对应顺序表的 `offset` 开始取，带过滤条件的 Motion 查询保留“筛选后再计算偏移”的语义。对轨道、关键帧等内嵌记录，先量出剩余扫描成本，再决定是否值得为不可变快照建立惰性索引。[分页实现](../../crates/zipzi-runtime/src/query.rs#L334) · [Motion 范围查询](../../crates/zipzi-runtime/src/query/motion.rs)

**验收。** 用上述 10,000 个对象的样例计数，256 次直接查找应返回同样的 256 条记录。再验证重复地址按请求顺序重复返回、对象类型错误仍报告 `MISSING_OBJECT`、跨页顺序稳定、过期 Draft 来源仍被拒绝。这样可以分别验证读取成本和客户端行为。[分页与来源测试](../../crates/zipzi-runtime/tests/collections.rs#L60)

### 3　将离屏颜色缓冲的规划移入 `zipzi-render`

逻辑场景已经由 `ScenePlan` 统一。下一处适合共享的是从场景到离屏颜色缓冲的计算。Metal 和 wgpu 的 `color_layout`、`color_bytes` 各自计算裁剪范围、比较逐目标与统一尺寸、模拟同尺寸纹理复用，并为读取目标颜色的混合预留快照。D3D11 的 `ColorPlan::lower` 为相近的工作生成显式槽位和操作序列。调整嵌套合成的内存规则，目前需要分别核对三套代码。[Metal 布局](../../crates/zipzi-render-metal/src/native/surface.rs#L20) · [wgpu 布局](../../crates/zipzi-render-wgpu/src/surface.rs#L55) · [D3D11 规划](../../crates/zipzi-render-d3d11/src/encoding.rs#L64)

**迁移方式。** 第一个 PR 在 `zipzi-render` 提供纯 CPU 规划函数。输入是 `ScenePlan`、帧中的可见性与混合信息、视口、主目标尺寸和呈现模式。输出是逐目标尺寸、变换及所需颜色缓冲字节数。先替换 Metal 和 wgpu 的重复计算，保留各自的纹理池、命令提交和主目标额外存储规则。第二个 PR 用同一组 CPU 用例对照 D3D11 的槽位计划，只迁移能对齐的部分。设备尺寸上限、纹理创建以及命令资源生命周期继续由各后端处理。

**验收。** CPU 用例覆盖嵌套离屏、隐藏目标、读取目标颜色的混合、同尺寸缓冲复用和主目标直绘／合成。逐项对照迁移前后的范围、槽位所需字节和预算拒绝结果，再在 macOS 跑 Metal/wgpu、Windows 跑 D3D11/wgpu 的已有像素对照。此项收益是降低跨平台修改成本，目前没有归因于它的像素错误或帧率提升。[共享场景测试](../../crates/zipzi-render/tests/scene_contract.rs) · [macOS 对照](../../crates/zipzi-render-wgpu/tests/parity.rs#L226) · [Windows 对照](../../crates/zipzi-render-d3d11/tests/parity.rs#L290)

### 4　让查询声明同时描述输入与输出

Contract 已为 22 个 `Query` 变体定义输入。返回值有的由 Runtime 直接构造 JSON，有的序列化领域类型。Python 在 `results.py` 维护部分只读结果形状，`Session.query` 和 `Draft.query` 又分别声明重载。逐项对照，两个入口都只给其中 **10 个**变体提供具体返回类型，其余 **12 个**落到通用 `Snapshot`，例如 `ParameterRuntimeId` 和 `MotionIntervals`。这些查询可以执行，缺口在调用者能获得的静态类型信息。[查询定义](../../crates/zipzi-contract/src/kernel_wire.rs#L76) · [Runtime 返回值](../../crates/zipzi-runtime/src/query.rs#L356) · [Python 结果](../../crates/zipzi-python/client/python/zipzi/results.py) · [Session 和 Draft 重载](../../crates/zipzi-python/client/python/zipzi/_kernel.py#L302)

**迁移方式。** 先选 `Summary` 和 `ParameterRuntimeId`。在 Contract 声明前者的字段和后者成功时的 `null`，让 Rust 处理函数返回对应的具体类型，在协议边界序列化。扩展现有生成器，从同一份输入／输出映射生成两个 Python 入口的类型提示。后续按族补齐诊断、动画和分页结果。对象页的载荷随 `ObjectKind` 变化，继续支持 `Snapshot.records(Type)`。这项工作与第 2 项可独立合入。[现有生成入口](../../crates/zipzi-python/tools/generate.py) · [客户端结果投影](../../crates/zipzi-python/client/python/zipzi/_kernel.py#L31)

**验收。** 比较迁移前后的 v4 成功与失败响应，保留 `source`、`content`、`value`、错误码以及 Python 的不可变映射和元组。Local 和 Connected 对同一输入返回等价值，类型检查能在两个入口推导 `Summary` 与 `None`。后续每增加一个 Query，生成检查即可指出缺失的结果声明。[Python 类型用例](../../crates/zipzi-python/tests/type_kernel.py) · [生成一致性测试](../../tools/tests/test_python_codegen.py)

### 5　让动画空间查询和画面使用同一套可见性规则

一个只有单个三角形的动作就能看出差异。让模型整体不透明度在 1 秒内从 1 线性降到 0，用 Runtime 的 `request_samples` 读取动作，并对三角形内部一点执行 `Hits { include_hidden: false }`。作为对照，对同一姿态应用 Editor 和 Observe 使用的 `apply_model_opacity`，再运行同一个 SDK 命中查询。以下结果来自 CPU 对照，未使用 GPU 截图。[Runtime 采样](../../crates/zipzi-runtime/src/runtime/tasks.rs#L310) · [空间查询可见性](../../crates/zipzi-sdk/src/spatial.rs#L245) · [Editor 出帧](../../crates/zipzi-editor-core/src/scene.rs#L62) · [Observe 出帧](../../crates/zipzi-observe/src/lib.rs#L628)

| 采样时间 | 模型不透明度 | Runtime 返回的网格不透明度 / 命中数 | 应用画面规则后的网格不透明度 / 命中数 |
| --- | ---: | ---: | ---: |
| 0.5 秒 | 0.5 | 1 / 1 | 0.5 / 1 |
| 1 秒 | 0 | 1 / 1 | 0 / 0 |

**首批改动。** 动画层继续提供原始几何和独立的 `model_opacity`，由 SDK 的空间查询使用两者计算网格的有效不透明度。Runtime 的可见命中、可见包围盒及质量报告的 `visible` 标记使用同一规则。保留 v4 的原始 `geometry` 字段供建模脚本读取。非动画输入的模型系数为 1，`include_hidden: true` 继续支持查询透明网格。Editor 和 Observe 生成画面时只应用一次系数。[动画层约定](../../crates/zipzi-animation/src/motion_preview.rs#L1043) · [不透明度计算](../../crates/zipzi-animation/src/model_opacity.rs#L7) · [网格质量报告](../../crates/zipzi-sdk/src/mesh_quality.rs#L191)

**验收。** 通过 `Clip` 和组合播放 `Animation` 两个入口验证全透明时可见命中为 0、包含隐藏网格时命中为 1。半透明时仍可命中，命中详情报告有效不透明度。增加带 Part 不透明度、遮罩及离屏合成的用例，防止同一系数被重复相乘。

### 6　让网格生成退出宿主请求处理线程

Python 的 `generate_mesh` 会把 alpha 字节转成十六进制，`EditorMeshGenerate` 在协议处理函数中直接运行完整生成算法。Local 在 Runtime 所有者线程处理它。Connected 的 Editor 在 GPUI 更新回调中持有 Runtime 写锁直到该请求返回。在本机 dev 构建上，以居中的实心矩形和固定间距做完整生成，直接计时 `Protocol::execute`，每档取 5 次中位数。128²、256²、512² 输入分别耗时 **4.3、21.6、208.3 ms**。512² 生成 567 个顶点。计时覆盖协议分派、算法及结果转换，不含 Python 编码、IPC 或窗口呈现。[Python 入口](../../crates/zipzi-python/client/python/zipzi/_kernel.py#L153) · [协议分派](../../crates/zipzi-runtime/src/protocol/mod.rs#L587) · [Local 调用](../../crates/zipzi-python/src/lib.rs#L190) · [Editor IPC 回调](../../crates/zipzi-editor/src/ipc.rs#L140)

**首批改动。** 在 Runtime 增加由客户端持有的后台网格任务，所有者线程负责校验请求、预留预算、入队和交付结果。现有 `JobInfo` 强制关联 `QuerySource`，而这个操作在打开文档前就能使用，因此需要表达“仅属于客户端”的任务来源。Worker 复用现有生成器，在轮廓提取与内部填充阶段检查取消。Python 的同步方法在调用端等结果，仍返回 `MeshGeometry`。用能力协商迁移现有客户端，后续再考虑通过现有 Blob 上传大块 alpha 输入。[任务归属](../../crates/zipzi-runtime/src/types.rs#L122) · [现有预算与入队](../../crates/zipzi-runtime/src/runtime.rs#L480) · [生成算法](../../crates/zipzi-sdk/src/adaptive_mesh/mod.rs#L315)

**验收。** 在测试中挂起已经进入 Worker 的生成任务，另一客户端应能在释放 Worker 前完成轻量查询。检查 `edges`、`interior`、`full` 的顶点 ID、坐标和三角形与迁移前一致，取消及断开连接后释放工作内存和结果。用上述 512² 样例分别记录所有者线程占用和任务总耗时。[分阶段算法用例](../../crates/zipzi-runtime/src/protocol/mesh_generation_tests.rs#L12)

### 7　让连续编辑预览复用已验证的图像资源表

`Draft::prepare_preview` 每次创建候选快照都会调用 `ResourceView::for_state`。它遍历模型的资产、核对资源键和尺寸，再创建一张映射表。即使操作只改参数名，也会走这一遍。批量换图还会触发另一种复制。`replace_image` 每次调用 `with_images`，后者先克隆视图，再触发写时复制。这里复制的是资源表及句柄，像素仍共享。[预览构造](../../crates/zipzi-sdk/src/authoring/draft.rs#L144) · [快照配对](../../crates/zipzi-sdk/src/authoring/snapshot.rs#L12) · [资源表的写入与校验](../../crates/zipzi-project/src/resource_store.rs#L128) · [SDK 换图](../../crates/zipzi-sdk/src/authoring/commands.rs#L154)

用一个参数和多份独立的 1×1 图片做对照，图片在计时前创建。下表是本机 dev 构建各 7 次的中位数，单位为毫秒。“仅配对”单独计时 `Snapshot::new`，最后两列单独计时现有资源表 API。

| 图像资源数 | 准备一次参数改名预览 | 仅配对 | 逐个加入资源表 | 一次批量加入 |
| ---: | ---: | ---: | ---: | ---: |
| 64 | 0.063 | 0.053 | 0.091 | 0.028 |
| 256 | 0.226 | 0.211 | 0.944 | 0.109 |
| 1,024 | 0.878 | 0.853 | 13.509 | 0.442 |

**首批改动。** 让 SDK 从已验证快照派生候选。当 Core 能确认新旧快照共享同一张资产记录表时，新快照直接共享已配对的 `ResourceView`。模型的其他字段可以变化。导入、外部构造和实际改动资产的路径仍执行完整配对。随后将 Draft 内的连续资源写入改为在独占资源表上追加，只在与旧快照共享时执行写时复制。

**验收。** 非资源编辑连续预览的资产遍历次数为 0。覆盖两个资产共享一个资源键、替换后仅剩一个引用、清空图像、尺寸错误、取消和 Undo。旧快照应始终能读取旧像素，新快照只持有实际引用的资源，缺失和尺寸错误仍在发布前报告。用上表同一输入复测两条路径。[资源配对及共享测试](../../crates/zipzi-project/src/resource_store/tests.rs#L107)

### 局部改进的验证基线

| 已运行的现有测试 | 结果 | 覆盖范围 |
| --- | --- | --- |
| `cargo test --locked -p zipzi-runtime --test runtime export` | 2 项通过 | 宿主导出保护驻留工程路径、Spine 导出采用指定快照 |
| `cargo test --locked -p zipzi-runtime --test collections` | 3 项通过 | 集合分页顺序、快照来源、会话关闭 |
| `cargo test --locked -p zipzi-render --test scene_contract` | 8 项通过 | CPU 端的场景组织、绘制顺序、遮罩与离屏目标 |
| `cargo test --locked -p zipzi-runtime --test spatial` | 3 项通过 | 现有空间查询、取消与快照来源 |
| `cargo test --locked -p zipzi-runtime --lib protocol::mesh_generation::tests` | 3 项通过 | 网格各阶段、输入验证与错误分类 |
| `cargo test --locked -p zipzi-project --lib resource_store::tests` | 10 项通过 | 资源配对、共享、像素生命周期与预算 |

跨客户端争用、记录访问计数和原生 GPU 像素对照属于对应重构的实施验收项。
