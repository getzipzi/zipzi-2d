# 项目级架构重构方案

**先把 Editor 导出接入其宿主 Runtime，再优化按 ID 读取对象的路径。** 前者让 Editor 与连接到它的 Python 客户端争用同一目标时接受相同的检查，后者减少脚本批量读取大型工程时遍历的模型记录。两项都能通过现有公开入口验收，也可以独立合入。

本方案以 `main@0ddf8215` 及当前工作区为基线，覆盖导出、查询、渲染、动画采样、网格生成与快照资源管理。第 5–7 项来自第二轮代码审阅和实测。其中第 5 项已有可见性差异的最小复现，可以和导出协调并行修正。此前的 Core 实施记录单独维护。[工作区职责](../../MONOREPO.md) · [Core 实施记录](core-architecture-review.md)

| 编号 | 重构目标 | 首批改动 | 决定是否继续的依据 |
| --- | --- | --- | --- |
| 1 | Runtime 统一导出任务的准入和发布协调 | 把 Editor 的 Runtime 包导出接入现有任务队列 | 两个入口争用目标时得到一致结果，导出内容仍是用户确认的快照 |
| 2 | 按 ID 查对象与按顺序列举分开实现 | Mesh、Parameter 点查直接访问现有记录表 | 每个地址只需一次记录查找，响应顺序、来源和内容相同 |
| 3 | 三种 GPU 后端共享离屏颜色缓冲的规划 | 先提取 Metal 和 wgpu 的纯 CPU 布局与字节计算 | 同等输出条件下布局与字节数一致，原生像素对照通过 |
| 4 | 在 Contract 声明查询的返回类型 | 贯通一个已有类型提示的查询和一个缺少提示的查询 | Rust 返回值、Python 两种查询入口和现有 wire 格式能对照验证 |
| 5 | 统一动画空间查询和画面的可见性 | 让可见命中考虑模型整体不透明度 | 全透明时可见命中为零，原始几何仍可读取 |
| 6 | 将网格生成移到后台任务 | 宿主只做准入，Worker 执行生成 | 生成尚未完成时，另一客户端可以完成查询 |
| 7 | 复用已配对的快照资源表 | 非资源编辑复用已验证的资源映射 | 参数预览无须扫描资产，换图与 Undo 仍持有正确像素 |

## 1　让 Runtime 协调 Editor 和 Connected 客户端的模型导出

Editor 和 Runtime 已经共用 Project 的编解码和文件发布代码，分叉发生在**开始写之前**。Editor 在文件选择器关闭后新建 `zipzi-export` 线程，直接调用 `TransferSnapshot::publish_with_options`。这份快照带有来源会话的保护路径。Runtime 的 `request_export` 还会检查所有驻留工程和待处理任务的目标，申请工作内存并登记目的地。Editor 直接写入时，其他客户端看不到这笔待处理导出。这里确认的是准入差异，尚未观测到文件损坏。[Editor 执行路径](../../crates/zipzi-editor/src/transfer.rs#L194) · [快照捕获范围](../../crates/zipzi-runtime/src/runtime/hosting.rs#L35) · [Runtime 准入](../../crates/zipzi-runtime/src/runtime/tasks.rs#L605) · [Project 文件保护](../../crates/zipzi-project/src/transfer.rs#L209)

**迁移方式。** 在 Runtime 内把“捕获来源”和“为已捕获快照提交任务”拆成两步。现有协议继续按 `QuerySource` 捕获后提交。Editor 从同一个宿主取得绑定客户端和会话的快照句柄，保留到用户选完路径，再走同一个准入函数。这样即使选择路径期间发生新发布，写出的仍是用户确认的版本。Runtime 持有目的地预留、内存和 Job，Project 执行编码和文件发布，Editor 展示完成状态、警告与对象定位。保留 Editor 当前记住导出画布设置的时机。[Editor 准备导出](../../crates/zipzi-editor-core/src/workspace/transfer.rs#L9) · [Runtime Worker](../../crates/zipzi-runtime/src/jobs.rs#L299)

先迁移 Runtime 包，再接入 Cubism、Spine 和 PSD。PSD 已有 Project 实现，当前协议的任务格式只有前三种，可先作为宿主内部格式接入。Spine 的 `spine_issues()` 会在首次调用时构造完整导出计划，Editor 目前在 UI 调用栈上执行它。这一步也迁入可取消的后台准备任务，并把同一份计划交给最终写入。[UI 上的 Spine 预检](../../crates/zipzi-editor/src/transfer.rs#L50) · [Spine 计划缓存](../../crates/zipzi-project/src/transfer.rs#L133) · [协议格式](../../crates/zipzi-contract/src/kernel_tasks.rs#L84)

**验收。** 同一宿主下，Editor 和 Connected 客户端以两个会话分别导出到相同或嵌套目标，后到的一方在写文件前得到 `PROJECT_BUSY`。取消选择不占用目标，任务失败会释放预留，文件已经成功发布后的晚到取消仍报告成功。打开选择器后修改模型，导出的文件应匹配选择器打开时确认的快照。[现有导出集成测试](../../crates/zipzi-runtime/tests/runtime.rs#L191) · [晚到取消测试](../../crates/zipzi-runtime/src/resident_tests.rs#L1841)

## 2　让对象点查使用快照的记录表

`Query::Objects` 接受最多 256 个地址。Bone、Slot 等已有专用查找分支，Mesh 和 Parameter 则对每个地址重新构造 `records(s, kind)` 并从头 `find`。这两个域在 `DocumentState` 上已经支持按 ID 访问。在一个有 10,000 个 Mesh 的快照中，按存储顺序请求末尾 256 个不同 ID，现有循环需要比较 **2,527,360 次 ID**。这是按代码计算的访问次数，未换算为耗时。[对象查询分派](../../crates/zipzi-runtime/src/query.rs#L590) · [枚举实现](../../crates/zipzi-runtime/src/query.rs#L129)

**迁移方式。** 在 Runtime 查询层区分按 `(kind, id)` 取一条记录和按模型顺序取一页。第一批把 Mesh、Parameter 接到 `s.mesh(id)`、`s.parameter(id)`，沿用现有 `QueryRecord` 的输出和大小限制。第二批为其他有直接访问器的域做相同迁移。普通集合分页从对应顺序表的 `offset` 开始取，带过滤条件的 Motion 查询保留“筛选后再计算偏移”的语义。对轨道、关键帧等内嵌记录，先量出剩余扫描成本，再决定是否值得为不可变快照建立惰性索引。[分页实现](../../crates/zipzi-runtime/src/query.rs#L334) · [Motion 范围查询](../../crates/zipzi-runtime/src/query/motion.rs)

**验收。** 用上述 10,000 个对象的样例计数，256 次直接查找应返回同样的 256 条记录。再验证重复地址按请求顺序重复返回、对象类型错误仍报告 `MISSING_OBJECT`、跨页顺序稳定、过期 Draft 来源仍被拒绝。这样可以分别验证读取成本和客户端行为。[分页与来源测试](../../crates/zipzi-runtime/tests/collections.rs#L60)

## 3　将离屏颜色缓冲的规划移入 `zipzi-render`

逻辑场景已经由 `ScenePlan` 统一。下一处适合共享的是从场景到离屏颜色缓冲的计算。Metal 和 wgpu 的 `color_layout`、`color_bytes` 各自计算裁剪范围、比较逐目标与统一尺寸、模拟同尺寸纹理复用，并为读取目标颜色的混合预留快照。D3D11 的 `ColorPlan::lower` 为相近的工作生成显式槽位和操作序列。调整嵌套合成的内存规则，目前需要分别核对三套代码。[Metal 布局](../../crates/zipzi-render-metal/src/native/surface.rs#L20) · [wgpu 布局](../../crates/zipzi-render-wgpu/src/surface.rs#L55) · [D3D11 规划](../../crates/zipzi-render-d3d11/src/encoding.rs#L64)

**迁移方式。** 第一个 PR 在 `zipzi-render` 提供纯 CPU 规划函数。输入是 `ScenePlan`、帧中的可见性与混合信息、视口、主目标尺寸和呈现模式。输出是逐目标尺寸、变换及所需颜色缓冲字节数。先替换 Metal 和 wgpu 的重复计算，保留各自的纹理池、命令提交和主目标额外存储规则。第二个 PR 用同一组 CPU 用例对照 D3D11 的槽位计划，只迁移能对齐的部分。设备尺寸上限、纹理创建以及命令资源生命周期继续由各后端处理。

**验收。** CPU 用例覆盖嵌套离屏、隐藏目标、读取目标颜色的混合、同尺寸缓冲复用和主目标直绘／合成。逐项对照迁移前后的范围、槽位所需字节和预算拒绝结果，再在 macOS 跑 Metal/wgpu、Windows 跑 D3D11/wgpu 的已有像素对照。此项收益是降低跨平台修改成本，目前没有归因于它的像素错误或帧率提升。[共享场景测试](../../crates/zipzi-render/tests/scene_contract.rs) · [macOS 对照](../../crates/zipzi-render-wgpu/tests/parity.rs#L226) · [Windows 对照](../../crates/zipzi-render-d3d11/tests/parity.rs#L290)

## 4　让查询声明同时描述输入与输出

Contract 已为 22 个 `Query` 变体定义输入。返回值有的由 Runtime 直接构造 JSON，有的序列化领域类型。Python 在 `results.py` 维护部分只读结果形状，`Session.query` 和 `Draft.query` 又分别声明重载。逐项对照，两个入口都只给其中 **10 个**变体提供具体返回类型，其余 **12 个**落到通用 `Snapshot`，例如 `ParameterRuntimeId` 和 `MotionIntervals`。这些查询可以执行，缺口在调用者能获得的静态类型信息。[查询定义](../../crates/zipzi-contract/src/kernel_wire.rs#L76) · [Runtime 返回值](../../crates/zipzi-runtime/src/query.rs#L356) · [Python 结果](../../crates/zipzi-python/client/python/zipzi/results.py) · [Session 和 Draft 重载](../../crates/zipzi-python/client/python/zipzi/_kernel.py#L302)

**迁移方式。** 先选 `Summary` 和 `ParameterRuntimeId`。在 Contract 声明前者的字段和后者成功时的 `null`，让 Rust 处理函数返回对应的具体类型，在协议边界序列化。扩展现有生成器，从同一份输入／输出映射生成两个 Python 入口的类型提示。后续按族补齐诊断、动画和分页结果。对象页的载荷随 `ObjectKind` 变化，继续支持 `Snapshot.records(Type)`。这项工作与第 2 项可独立合入。[现有生成入口](../../crates/zipzi-python/tools/generate.py) · [客户端结果投影](../../crates/zipzi-python/client/python/zipzi/_kernel.py#L31)

**验收。** 比较迁移前后的 v4 成功与失败响应，保留 `source`、`content`、`value`、错误码以及 Python 的不可变映射和元组。Local 和 Connected 对同一输入返回等价值，类型检查能在两个入口推导 `Summary` 与 `None`。后续每增加一个 Query，生成检查即可指出缺失的结果声明。[Python 类型用例](../../crates/zipzi-python/tests/type_kernel.py) · [生成一致性测试](../../tools/tests/test_python_codegen.py)

## 5　让动画空间查询和画面使用同一套可见性规则

一个只有单个三角形的动作就能看出差异。让模型整体不透明度在 1 秒内从 1 线性降到 0，用 Runtime 的 `request_samples` 读取动作，并对三角形内部一点执行 `Hits { include_hidden: false }`。作为对照，对同一姿态应用 Editor 和 Observe 使用的 `apply_model_opacity`，再运行同一个 SDK 命中查询。以下结果来自 CPU 对照，未使用 GPU 截图。[Runtime 采样](../../crates/zipzi-runtime/src/runtime/tasks.rs#L310) · [空间查询可见性](../../crates/zipzi-sdk/src/spatial.rs#L245) · [Editor 出帧](../../crates/zipzi-editor-core/src/scene.rs#L62) · [Observe 出帧](../../crates/zipzi-observe/src/lib.rs#L628)

| 采样时间 | 模型不透明度 | Runtime 返回的网格不透明度 / 命中数 | 应用画面规则后的网格不透明度 / 命中数 |
| --- | ---: | ---: | ---: |
| 0.5 秒 | 0.5 | 1 / 1 | 0.5 / 1 |
| 1 秒 | 0 | 1 / 1 | 0 / 0 |

**首批改动。** 动画层继续提供原始几何和独立的 `model_opacity`，由 SDK 的空间查询使用两者计算网格的有效不透明度。Runtime 的可见命中、可见包围盒及质量报告的 `visible` 标记使用同一规则。保留 v4 的原始 `geometry` 字段供建模脚本读取。非动画输入的模型系数为 1，`include_hidden: true` 继续支持查询透明网格。Editor 和 Observe 生成画面时只应用一次系数。[动画层约定](../../crates/zipzi-animation/src/motion_preview.rs#L1043) · [不透明度计算](../../crates/zipzi-animation/src/model_opacity.rs#L7) · [网格质量报告](../../crates/zipzi-sdk/src/mesh_quality.rs#L191)

**验收。** 通过 `Clip` 和组合播放 `Animation` 两个入口验证全透明时可见命中为 0、包含隐藏网格时命中为 1。半透明时仍可命中，命中详情报告有效不透明度。增加带 Part 不透明度、遮罩及离屏合成的用例，防止同一系数被重复相乘。

## 6　让网格生成退出宿主请求处理线程

Python 的 `generate_mesh` 会把 alpha 字节转成十六进制，`EditorMeshGenerate` 在协议处理函数中直接运行完整生成算法。Local 在 Runtime 所有者线程处理它。Connected 的 Editor 在 GPUI 更新回调中持有 Runtime 写锁直到该请求返回。在本机 dev 构建上，以居中的实心矩形和固定间距做完整生成，直接计时 `Protocol::execute`，每档取 5 次中位数。128²、256²、512² 输入分别耗时 **4.3、21.6、208.3 ms**。512² 生成 567 个顶点。计时覆盖协议分派、算法及结果转换，不含 Python 编码、IPC 或窗口呈现。[Python 入口](../../crates/zipzi-python/client/python/zipzi/_kernel.py#L153) · [协议分派](../../crates/zipzi-runtime/src/protocol/mod.rs#L587) · [Local 调用](../../crates/zipzi-python/src/lib.rs#L190) · [Editor IPC 回调](../../crates/zipzi-editor/src/ipc.rs#L140)

**首批改动。** 在 Runtime 增加由客户端持有的后台网格任务，所有者线程负责校验请求、预留预算、入队和交付结果。现有 `JobInfo` 强制关联 `QuerySource`，而这个操作在打开文档前就能使用，因此需要表达“仅属于客户端”的任务来源。Worker 复用现有生成器，在轮廓提取与内部填充阶段检查取消。Python 的同步方法在调用端等结果，仍返回 `MeshGeometry`。用能力协商迁移现有客户端，后续再考虑通过现有 Blob 上传大块 alpha 输入。[任务归属](../../crates/zipzi-runtime/src/types.rs#L122) · [现有预算与入队](../../crates/zipzi-runtime/src/runtime.rs#L480) · [生成算法](../../crates/zipzi-sdk/src/adaptive_mesh/mod.rs#L315)

**验收。** 在测试中挂起已经进入 Worker 的生成任务，另一客户端应能在释放 Worker 前完成轻量查询。检查 `edges`、`interior`、`full` 的顶点 ID、坐标和三角形与迁移前一致，取消及断开连接后释放工作内存和结果。用上述 512² 样例分别记录所有者线程占用和任务总耗时。[分阶段算法用例](../../crates/zipzi-runtime/src/protocol/mesh_generation_tests.rs#L12)

## 7　让连续编辑预览复用已验证的图像资源表

`Draft::prepare_preview` 每次创建候选快照都会调用 `ResourceView::for_state`。它遍历模型的资产、核对资源键和尺寸，再创建一张映射表。即使操作只改参数名，也会走这一遍。批量换图还会触发另一种复制。`replace_image` 每次调用 `with_images`，后者先克隆视图，再触发写时复制。这里复制的是资源表及句柄，像素仍共享。[预览构造](../../crates/zipzi-sdk/src/authoring/draft.rs#L144) · [快照配对](../../crates/zipzi-sdk/src/authoring/snapshot.rs#L12) · [资源表的写入与校验](../../crates/zipzi-project/src/resource_store.rs#L128) · [SDK 换图](../../crates/zipzi-sdk/src/authoring/commands.rs#L154)

用一个参数和多份独立的 1×1 图片做对照，图片在计时前创建。下表是本机 dev 构建各 7 次的中位数，单位为毫秒。“仅配对”单独计时 `Snapshot::new`，最后两列单独计时现有资源表 API。

| 图像资源数 | 准备一次参数改名预览 | 仅配对 | 逐个加入资源表 | 一次批量加入 |
| ---: | ---: | ---: | ---: | ---: |
| 64 | 0.063 | 0.053 | 0.091 | 0.028 |
| 256 | 0.226 | 0.211 | 0.944 | 0.109 |
| 1,024 | 0.878 | 0.853 | 13.509 | 0.442 |

**首批改动。** 让 SDK 从已验证快照派生候选。当 Core 能确认新旧快照共享同一张资产记录表时，新快照直接共享已配对的 `ResourceView`。模型的其他字段可以变化。导入、外部构造和实际改动资产的路径仍执行完整配对。随后将 Draft 内的连续资源写入改为在独占资源表上追加，只在与旧快照共享时执行写时复制。

**验收。** 非资源编辑连续预览的资产遍历次数为 0。覆盖两个资产共享一个资源键、替换后仅剩一个引用、清空图像、尺寸错误、取消和 Undo。旧快照应始终能读取旧像素，新快照只持有实际引用的资源，缺失和尺寸错误仍在发布前报告。用上表同一输入复测两条路径。[资源配对及共享测试](../../crates/zipzi-project/src/resource_store/tests.rs#L107)

## 本轮验证基线

| 已运行的现有测试 | 结果 | 覆盖范围 |
| --- | --- | --- |
| `cargo test --locked -p zipzi-runtime --test runtime export` | 2 项通过 | 宿主导出保护驻留工程路径、Spine 导出采用指定快照 |
| `cargo test --locked -p zipzi-runtime --test collections` | 3 项通过 | 集合分页顺序、快照来源、会话关闭 |
| `cargo test --locked -p zipzi-render --test scene_contract` | 8 项通过 | CPU 端的场景组织、绘制顺序、遮罩与离屏目标 |
| `cargo test --locked -p zipzi-runtime --test spatial` | 3 项通过 | 现有空间查询、取消与快照来源 |
| `cargo test --locked -p zipzi-runtime --lib protocol::mesh_generation::tests` | 3 项通过 | 网格各阶段、输入验证与错误分类 |
| `cargo test --locked -p zipzi-project --lib resource_store::tests` | 10 项通过 | 资源配对、共享、像素生命周期与预算 |

跨客户端争用、记录访问计数和原生 GPU 像素对照属于对应重构的实施验收项。
