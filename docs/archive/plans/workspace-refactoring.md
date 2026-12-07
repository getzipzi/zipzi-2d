# 项目级架构重构方案

**架构主线和七项局部改进已实施。** Runtime 统一报告草稿状态并交付改父级候选与报告，Editor 在工作区现有宿主创建空白会话，SDK 执行时间轴事件编辑。Project 迁移旧骨架记录并为 Spine 文件和 Draft 导入提供同一套图集转换。模型统一遮罩关系，类型化表情来源场景和动作来源时间范围。SDK 的 `AuthoringSession` 持有正式内容和 Undo/Redo 历史，Runtime 持有驻留会话并检查客户端权限，Editor 可以直接读取不可变的 SDK 快照。[依赖声明](../../../crates/zipzi-editor-core/Cargo.toml) · [Runtime 持有会话](../../../crates/zipzi-runtime/src/runtime.rs#L21) · [SDK 发布与历史](../../../crates/zipzi-sdk/src/authoring/session.rs#L137)

## Editor、Runtime 与 SDK 的职责

| 模块 | 应由它决定的问题 |
| --- | --- |
| Editor | 用户选中了什么、怎样吸附和预览、手势何时提交或取消、发布后刷新哪些视图。桌面宿主组装 Runtime，文档视图使用绑定到会话的客户端。 |
| Runtime | 哪个客户端有权操作这个会话或 Draft、哪个 Worker 持有它、这次调用之后草稿处于什么状态、哪些发布需要通知订阅者。 |
| SDK | 对指定对象执行一次编辑会产生什么模型结果，候选是否可以安装，以及一次正式发布如何进入历史。领域校验继续复用 Core。 |

### Runtime 草稿状态与工作区新建会话

桌面宿主组装 Runtime。首批收回两个由宿主掌握的决定，即草稿操作之后的生命周期与新建会话的归属。[桌面宿主组装](../../../crates/zipzi-editor/src/host.rs#L55)

- **新建标签页。** `Editor::new_document` 直接用工作区 Runtime 创建会话并初始化视图。运行时锁覆盖会话创建、空白标记和初始化失败时的清理。新标签页打开时视为干净，重新附着时按原始版本识别空白状态。独立调用 `Document::new_blank` 时创建自己的宿主。[工作区新建](../../../crates/zipzi-editor-core/src/workspace.rs#L156) · [空白文档初始化](../../../crates/zipzi-editor-core/src/document.rs#L451)
- **编辑失败后的草稿状态。** 原生批处理、预览、发布和对应的协议入口共用 Runtime 的 `DraftOperationError`。状态在同一次宿主访问内采集，按调用者权限披露。Editor 在 `ready` 或 `working` 时保留手势，在草稿结束或调用者失去访问权限时释放手势。协议把状态编码进原响应，重试时直接重放。[结果类型](../../../crates/zipzi-runtime/src/types.rs#L14) · [协议编码](../../../crates/zipzi-runtime/src/protocol/mod.rs#L397) · [Editor 手势状态](../../../crates/zipzi-editor-core/src/runtime_host.rs#L656)

直接拖动和确认对话框的改父级预览都使用 Runtime 的原生任务。任务在同一次完成中交付候选草稿来源和转换报告。报告按保留内存计入结果预算，Job 释放后仍由持有报告的预览负责这笔预算。超预算、取消或来源失效时，Runtime 一并丢弃候选和报告。桌面宿主继续选择执行器，确认时发布已经预览的候选。[改父级预览](../../../crates/zipzi-editor-core/src/authoring/reparenting.rs) · [Runtime 任务准入](../../../crates/zipzi-runtime/src/runtime/hosting.rs) · [结果预算与取消用例](../../../crates/zipzi-runtime/src/resident_tests.rs)

**验收覆盖。** 两个客户端操作同一会话，覆盖准入拒绝、已受理命令失败、无效预览、外部发布和无权访问。原生与协议路径对照草稿状态，协议用例还检查原响应重放。工作区用例检查宿主的容量限制、空白标签页的重新附着，以及第二个客户端在同一 SessionKey 上发布和 Undo 后的内容与历史。[协议重放](../../../crates/zipzi-runtime/src/protocol/tests.rs#L35) · [原生与协议对照](../../../crates/zipzi-runtime/src/protocol/tests.rs#L83) · [工作区新建与历史](../../../crates/zipzi-editor-core/tests/cases/runtime.rs#L681)

### 由 SDK 执行时间轴事件编辑

时间轴将当前 clip 的事件 ID 交给 SDK 的 `DeleteEvents`，与 `DeleteKeys` 一起在同一个基线候选中执行。Editor 在准备命令时验证目标属于当前 clip，提交时只发布一次。[时间轴命令准备](../../../crates/zipzi-editor-core/src/timeline/editing.rs)

原生 SDK 和协议使用 `MotionEdit::PatchEvent` 修改指定 clip 中的现有事件。时间和文本均可独立更新。Core 以单个 clip 执行校验和写入，保留事件 ID、原有顺序与剩余载荷。`SetEvent` 继续提供插入、整条替换和按时间排序。Editor 计算吸附位置，文本编辑沿用已存储的亚帧时间。[公开操作](../../../crates/zipzi-contract/src/document/pose_motion_edits.rs) · [Core 写入](../../../crates/zipzi-core/src/state/motions.rs)

**验收覆盖。** 同一初始快照分别经时间轴、Rust SDK 和协议执行文本修改、时间修改与混合删除，对照事件 ID、亚帧时间、骨架事件载荷、存储顺序和 Undo。混合删除只写入一条历史记录，取消保留已发布内容，非法预览保留上一次合法候选。SDK 用例还检查跨 clip 修改、事件锁和未知扩展载荷。[时间轴候选用例](../../../crates/zipzi-editor-core/tests/cases/timeline/playback_clipboard.rs#L223) · [三入口对照](../../../crates/zipzi-editor-core/tests/cases/timeline/playback_clipboard.rs#L281) · [SDK 事件约束](../../../crates/zipzi-sdk/tests/motion_library.rs#L1230)

## 已记录的模型与格式边界

### Core 定义当前模型，边界模块负责兼容

Cargo 的编译依赖是 Core → Contract、Project → Core、SDK → Core 和 Project。真正限制模型演进的，是同一个类型或入口还承担了什么兼容义务。沿着动作的读写链，可以看到来自旧文件和现有客户端的两种约束。[Core 依赖](../../../crates/zipzi-core/Cargo.toml) · [Project 依赖](../../../crates/zipzi-project/Cargo.toml) · [SDK 依赖](../../../crates/zipzi-sdk/Cargo.toml)

| 变化来自哪里 | 今天在哪里作决定 | 对下一次修改的影响 |
| --- | --- | --- |
| 历史工程升级 | Project 识别版本、迁移旧 `rig`，并收集可恢复的诊断。Core 的 `OwnedDocument` 接收当前骨架记录。[版本分派](../../../crates/zipzi-project/src/codec/state_decode.rs) · [构造输入](../../../crates/zipzi-core/src/state/domains.rs#L6) | 旧事件的时间和名称配对规则只在 Project 解码时使用。Core 统一校验当前对象身份、引用与轨道。[旧骨架迁移](../../../crates/zipzi-project/src/codec/legacy_skeleton.rs) |
| 当前客户端协议 | Core 的记录表直接存 Contract 的 `MotionClip`。公开的 `CreateMotion`、`PutMotion` 接收同一个类型，Python 类也暴露了普通轨道和骨架通道的组织方式。[Core 记录表](../../../crates/zipzi-core/src/state.rs#L89) · [类型来源](../../../crates/zipzi-core/src/document/motions.rs#L102) · [公开命令](../../../crates/zipzi-contract/src/kernel_commands.rs#L633) · [Python 载荷](../../../crates/zipzi-python/client/python/zipzi/values/motion.py#L230) | 如果想重新组织内存里的轨道集合，又要兼容既有客户端，今天就得在这个共享类型上同时解决两个问题。Project 已经有一个成功对照：v43 引入独立的 `MotionWire`，磁盘可以使用统一轨道数组，客户端继续使用原来的形状。[文件表示与双向转换](../../../crates/zipzi-project/src/codec/motion_tracks.rs#L17) |

**旧骨架迁移已移到 Project。** v25–v27 的旧轨道归入已有动作或新建独立动作。唯一匹配的事件沿用普通时间轴 ID，歧义事件保留原交付路径并产生定位到动作的诊断。旧骨架的根约束和退役 ID 冲突由 Project 检查，骨骼、插槽和皮肤到当前记录的转换与 Spine 导入共用。加载预算涵盖解码时的迁移和保留的诊断。兼容性用例覆盖保存重开，以及不支持的旧附件记录。[骨架记录转换](../../../crates/zipzi-core/src/state/bones.rs#L7) · [v27 端到端用例](../../../crates/zipzi-project/tests/native_compatibility.rs#L685) · [迁移内存用例](../../../crates/zipzi-project/src/archive/decode_workspace/tests.rs)

表情来源场景由 Core 的类型化记录持有，SDK 的命令入口和 Runtime 查询出口适配原有 Contract 载荷。对象 ID 和枚举等值类型继续共用，Contract 可独立生成 Python schema。下面的往返测试覆盖现有命令、查询结果和当前原生文件形状。[SDK 的命令分派](../../../crates/zipzi-sdk/src/authoring/commands/dispatch.rs#L261) · [Contract 的独立生成约定](../../../crates/zipzi-contract/README.md#L20)

### 让文件导入和 Draft 导入共用格式转换流程

文件导入和 SDK Draft 导入共用 Project 的 Spine 图集资源转换。流程根据 Spine 的页标记和版本规则转换预乘 Alpha，登记图像资产，再解析图集区域。文件入口逐页读取图像并登记到新工程。Draft 入口在一次导入中为同一源资源复用转换后的资产，保留场景中已有网格使用的原图。[Project 图集转换](../../../crates/zipzi-project/src/spine.rs) · [SDK Draft 入口](../../../crates/zipzi-sdk/src/authoring/commands/resources.rs#L70) · [Spine 图集规则](../../../crates/zipzi-spine/src/atlas.rs#L31)

文件发现、受管导出包回读和裁图仍由文件入口处理。Draft 检查编辑锁，并在骨架导入成功后将新增图像纳入候选资源。失败的批次由 SDK 会话丢弃，Undo 一次恢复导入前的模型和资源。[文件导入](../../../crates/zipzi-project/src/spine.rs) · [Draft 资源安装](../../../crates/zipzi-sdk/src/authoring/commands/resources.rs#L79)

**验收覆盖。** 同一份骨架、图集和像素分别经两个入口导入，对照 Spine 4.2 和 4.3 的显式标记、未标记页、像素及 UV。还覆盖共享原图、重复页资源、图集区域越界时的失败回滚和 Undo。[跨入口对照](../../../crates/zipzi-sdk/tests/spine_fk.rs#L313) · [文件导入、裁图与保存重开](../../../crates/zipzi-project/tests/spine_workflows.rs)

## 文档模型内部的重构

### 由模型声明对象之间的关系

Core 统一定义 Mesh、Offscreen 的遮罩字段和遍历顺序。每条引用携带持有者类型、持有者 ID、列表位置和目标网格 ID，其中位置只在来源快照内有效。Core 引用查询、删除索引和 SDK 依赖展示共用这份定义。Part 复制将新旧 ID 映射交给同一处逻辑，按列表顺序重映射范围内的目标。现有文档记录可直接使用这套遍历。[Core 遮罩关系](../../../crates/zipzi-core/src/state/masks.rs) · [Core 引用查询](../../../crates/zipzi-core/src/model_validation/references.rs) · [Part 复制](../../../crates/zipzi-core/src/model_validation/organization/lifecycle.rs)

删除索引按原预算逐持有者和逐引用检查，将列表位置投影到现有报告字段。删除最后一个 Mesh 遮罩时会清除反转标志。Editor 经 SDK 读取遮罩边，可单独刷新遮罩投影。[删除索引](../../../crates/zipzi-core/src/state/deletion/index.rs) · [Editor 遮罩投影](../../../crates/zipzi-editor-core/src/objects/masks.rs)

**验收覆盖。** 同一 Part 中的 Mesh 和 Offscreen 按不同顺序引用内部、外部遮罩。复制后对照两种持有者的目标与顺序，再删除原内部遮罩，核对 Core 引用查询、SDK 与 Editor 的关系、删除预检槽位和提交结果。Undo 恢复原关系和列表顺序。[场景验收](../../../crates/zipzi-editor-core/tests/cases/scene_lifecycle.rs#L336) · [反转标志回归](../../../crates/zipzi-sdk/tests/deletion.rs#L352)

如果新增遮罩持有者，模型注册后 Core 查询和 SDK／Editor 依赖展示即可读取。它还需要在自己的复制路径调用重映射，并为删除预检和提交接入相应的字段地址与改写规则。

### 将可编辑的来源数据建模为显式字段

原生表情记录直接持有可选的类型化来源场景。Core 直接校验场景身份，遍历其轨道和引用，并在修改时保留候选与既有快照的隔离。只编辑表情条目或属性时可以复用已验证的场景。表情参数条目决定播放贡献，CAN3 导出读取来源场景的布局和非参数轨道。[表情记录](../../../crates/zipzi-core/src/document/expressions.rs) · [Core 校验](../../../crates/zipzi-core/src/model_validation/expressions.rs) · [CAN3 重建表情](../../../crates/zipzi-cmo3/src/can3.rs#L369)

Project 根据文档版本解析 `extensions["ZipziSourceScene"]` 的轨道布局，当前格式仍写入原键。Runtime 命令与 Python 保留现有载荷，通过同一适配层读写。第三方扩展和来源 ID、内容哈希按原有约定保存。[Project 编解码](../../../crates/zipzi-project/src/codec/motion_tracks.rs#L176) · [Runtime 查询](../../../crates/zipzi-runtime/src/query.rs) · [SDK 命令](../../../crates/zipzi-sdk/src/authoring/commands/dispatch.rs)

**验收覆盖。** v42 工程以当前格式保存并重开后，来源轨道和关键帧 ID、Part 引用约束以及 CAN3 导出结果一致。测试还用旧算法生成不透明来源哈希，验证重开后仍可导出第三方字段。Python 测试通过 Local 与 Connected 执行创建、替换和查询，并检查无效场景被拒绝。[v42 保存重开与导出](../../../crates/zipzi-project/tests/motion_tests.rs#L91) · [Python 往返](../../../crates/zipzi-python/tests/test_kernel.py#L1301)

动作元数据将来源时间范围保存为类型化区间，Core 校验和 SDK 缩放直接使用区间。文件和公开载荷仍通过 `meta_extensions["ZipziSourceKeyRange"]` 传递，解码保留旧值的表示以兼容不透明内容哈希。Contract 用例逐字节对照原 JSON 和二进制映射，包括未知字段。v42 保存重开和 motion3 导出用例对照范围与裁剪结果，Python Local 和 Connected 对照写入、缩放、撤销和非法范围拒绝。[类型化元数据](../../../crates/zipzi-contract/src/document/motion_metadata.rs) · [原生往返与裁剪](../../../crates/zipzi-project/tests/motion_tests/curve_authoring.rs) · [Python 往返](../../../crates/zipzi-python/tests/test_kernel.py)

## 已实施的七项局部工程改进

### 1　由 Runtime 协调 Editor 和 Connected 的模型导出

Editor 在打开文件选择器前捕获文档版本。选择目标后，Runtime 和 Connected 协议入口共用宿主、会话权限、目的地预留与任务预算检查。Runtime 包、Cubism、Spine 和 PSD 都由 Worker 调用 Project 发布。Spine 在后台准备诊断和编码计划，关闭窗口或开始另一笔导出会请求取消准备。正式写入复用准备好的计划。Editor 仍在用户确认导出设置时将设置写入工程。[Editor 导出入口](../../../crates/zipzi-editor/src/transfer.rs) · [Runtime 准入](../../../crates/zipzi-runtime/src/runtime/tasks.rs)

跨客户端测试覆盖同名和嵌套目标、取消选择、写入失败后重试、发布后的迟到取消，以及选择目标期间编辑模型时仍使用原快照。[Runtime 导出测试](../../../crates/zipzi-runtime/tests/runtime.rs) · [Editor 导出测试](../../../crates/zipzi-editor-core/tests/cases/transfer.rs)

### 2　用快照记录表处理对象点查

有直接访问器的对象按类型和 ID 查记录，普通集合页从有序记录表的偏移量开始读取。动作轨道和关键帧先应用筛选条件，再计算偏移量。包含 10,000 个 Mesh 的回归样例读取末尾 256 条记录，从原先按实现计算的 2,527,360 次 ID 比较降为 256 次表查找。测试还核对页序、重复地址、错类型和过期 Draft 来源。[查询实现](../../../crates/zipzi-runtime/src/query.rs) · [分页测试](../../../crates/zipzi-runtime/tests/collections.rs)

### 3　共享离屏颜色缓冲规划

`zipzi-render` 计算目标裁剪区域、坐标转换、目标颜色快照及复用纹理所需字节，比较逐目标尺寸和全场景统一尺寸。Metal、wgpu 和 D3D11 共用规划，各后端继续管理纹理创建、设备限制和命令提交。CPU 测试覆盖嵌套离屏、隐藏目标、颜色快照、同尺寸复用，以及主目标直绘和合成。macOS 的 Metal/wgpu 像素对照通过，D3D11 已通过 Windows ARM64 交叉编译，Windows 原生像素对照需要 Windows GPU 环境。[共享规划](../../../crates/zipzi-render/src/color_surfaces.rs) · [CPU 测试](../../../crates/zipzi-render/tests/scene_contract.rs) · [macOS 像素对照](../../../crates/zipzi-render-wgpu/tests/parity.rs) · [Windows 像素对照](../../../crates/zipzi-render-d3d11/tests/parity.rs)

### 4　由 Contract 声明查询返回形状

Contract 为 22 个查询声明成功结果形状，Python 从同一声明生成 `Session.query` 和 `Draft.query` 的重载。Rust 用结构体返回 `Summary`，`ParameterRuntimeId` 成功时返回 `null`。生成器会拒绝缺失或重复的声明。Local 和 Connected 回归核对两种查询入口的快照身份、不可变结果、成功值和错误码。[Contract 声明](../../../crates/zipzi-contract/src/kernel_wire.rs) · [生成检查](../../../tools/tests/test_python_codegen.py) · [Python 生命周期](../../../crates/zipzi-python/tests/test_kernel.py)

### 5　让动画空间查询使用画面的有效不透明度

`Clip` 与组合播放 `Animation` 采样将模型不透明度传给 SDK。可见命中、可见包围盒和网格质量报告共用有效不透明度判断，命中详情返回乘积。原始几何和包含隐藏对象的查询仍可用于建模。回归用例包含带遮罩的离屏组及 Part 不透明度，检查模型不透明度为零时可见命中为空，以及半透明时每个命中只应用一次模型系数。[采样任务](../../../crates/zipzi-runtime/src/runtime/tasks.rs) · [空间查询](../../../crates/zipzi-sdk/src/spatial.rs) · [动画采样测试](../../../crates/zipzi-runtime/tests/spatial.rs)

### 6　把网格生成移到后台任务

Runtime 为客户端接收可在打开文档前提交的网格生成任务。Worker 解码 alpha、生成网格并写入绑定资源租约的结果缓冲。Python 同步方法等待任务并读取结果，Connected 对旧宿主使用原有能力协商。回归挂起已派发的 Worker，验证另一客户端可以读文档。三种生成阶段的结果与旧入口逐字节一致，取消、释放 Job 和断开客户端时释放对应资源。[网格后台任务](../../../crates/zipzi-runtime/src/protocol/mesh_generation.rs) · [任务回归](../../../crates/zipzi-runtime/src/protocol/mesh_generation_tests.rs)

### 7　在连续编辑预览中复用已配对的图像资源表

SDK 从已验证快照派生候选。Core 确认资产记录表共享时，候选直接共享已配对的资源视图，资产遍历次数为零。资源编辑和外部构造仍执行完整配对。连续换图在 Draft 的独占资源表追加，只有第一次写入共享表时需要复制。测试验证共享资源键、尺寸校验、取消、换图和 Undo 后的资源生命周期。[快照派生](../../../crates/zipzi-sdk/src/authoring/snapshot.rs) · [资源测试](../../../crates/zipzi-project/src/resource_store/tests.rs) · [SDK 快照测试](../../../crates/zipzi-sdk/src/authoring/tests.rs)

### 性能复测

旧方案的 macOS dev 构建基线记录如下。网格生成通过 `Protocol::execute` 测量，128²、256² 和 512² 输入分别为 4.3、21.6 和 208.3 ms，各取 5 次中位数。资源基线使用一个参数和预先创建的 1×1 图像，各取 7 次中位数，单位为毫秒。

| 图像资源数 | 参数改名预览 | 仅配对 | 逐个复制资源表 | 批量加入资源表 |
| ---: | ---: | ---: | ---: | ---: |
| 64 | 0.063 | 0.053 | 0.091 | 0.028 |
| 256 | 0.226 | 0.211 | 0.944 | 0.109 |
| 1,024 | 0.878 | 0.853 | 13.509 | 0.442 |

当前 dev 构建用一个 512² 居中矩形分别走同步与后台协议入口，生成的 570 个顶点和其余输出字节一致。5 次中位数分别为同步 323.05 ms、宿主准入 0.04 ms、后台任务从准入到完成 318.24 ms。计时包含本机线程启动和结果编码，未计入 Python 或 IPC。

当前 dev 构建资源复测也各取 7 次中位数，单位为毫秒。「完整配对」单独调用外部快照构造入口，「逐个复制」和「独占追加」使用同一批图像句柄。

| 图像资源数 | 参数改名预览 | 完整配对 | 逐个复制 | 独占追加 |
| ---: | ---: | ---: | ---: | ---: |
| 64 | 0.011 | 0.055 | 0.094 | 0.030 |
| 256 | 0.063 | 0.410 | 2.106 | 0.258 |
| 1,024 | 0.039 | 1.261 | 23.906 | 0.725 |

### 验收结果

| 验收项 | 结果 |
| --- | --- |
| Runtime 单元测试、会话集成、集合分页、空间查询 | 80 项通过 |
| SDK 单元测试、Project 资源配对、Spine 单元测试 | 分别通过 136、10、8 项 |
| Editor 导出与格式转换 | 12 项通过，原生 Editor 编译检查通过 |
| Python Local 与 Connected、代码生成与静态类型 | 分别通过 4、16 项 |
| 渲染规划、macOS Metal/wgpu | 分别通过 43、3 项 |
| Windows D3D11 | ARM64 像素对照测试目标交叉编译通过，原生运行待 Windows GPU 环境 |
