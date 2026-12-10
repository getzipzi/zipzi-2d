# Spine 导出兼容性预检

状态：已实现，2026-12-10。Editor 在「文件 → 导出 → 检查 Spine 兼容性」检查当前工程版本。Python Local 和 Connected 用 `session.preflight_export(v.ExportFormat.SPINE, source=...)` 检查已发布版本或指定 Draft。宿主能力为 `spine_export_preflight_v1`。

## 当前实现

- 两个分开的无洞区域可以一起导出。每个岛对应一个 Spine mesh attachment 和一个可同时显示的 slot，新增 slot 与源 slot 相邻。导出器用原三角形、UV 和顶点索引映射权重及 deform 时间线，也处理换肤、附件切换、slot 颜色、绘制顺序及裁剪结束 slot。所有附件复用源纹理。转换仅发生在内存中的 Spine 输出。[附件布局](../../../crates/zipzi-spine/src/export/geometry.rs) · [动画映射](../../../crates/zipzi-spine/src/export/animation.rs)
- 单个连通岛有多个边界环时，报告 `SPINE_MESH_MULTIPLE_BOUNDARIES`，附 mesh ID、名称、从零开始的岛序号和该岛的环数。分支边界和零面积 UV 外轮廓有各自的错误码。[拓扑检查](../../../crates/zipzi-spine/src/export/geometry.rs)
- `job.wait()` 返回 `ExportPreflightReport`。报告携带冻结的 source、content、目标版本、决定、各阶段的覆盖状态和全部阻塞。完整报告通过有预算的 Job blob 传输。检查被取消、请求来源已过期或预算不足时，调用返回作业错误。正式发布继续检查目标路径和写盘条件。[SDK 接口](../../../crates/zipzi-python/client/python/zipzi/docs/reference/runtime.md#zipzi-session-preflight_export)
- 给发布方的 ZIP 验收命令为 `uv run --locked python tools/validation/check_spine_package.py actor.zip`。工具记录 ZIP 的 SHA-256，独立检查官方 runtime 播放、atlas 页解码和 Editor 原图查找。4.3 使用仓库内官方 runtime，4.2 用 `--runtime-42 /path/to/spine-core.mjs` 指定对应的官方模块。设置 `ZIPZI_SPINE_EDITOR` 或传入 `--editor` 可执行授权版 Editor CLI 的实际导入。未运行的桌面检查在报告中显示 `not_run`。[交付包校验](../../../tools/validation/check_spine_package.py)

## 验收记录

双岛夹具将两个岛分别绑到左右骨，叠加 deform 与附件开关，并在播放中切换到只有一个岛的皮肤再切回。官方 Spine 4.3 runtime 对照导出前后的 91 个采样帧，检查全部可见顶点的 UV 和世界坐标。常规工程测试还覆盖独立 Mesh 与有 slot 的 Mesh 两种来源。Editor 测试覆盖检查期间删除网格和重新检查。Connected 测试覆盖读取报告时断线并恢复。[导出回归](../../../crates/zipzi-project/tests/spine_workflows.rs) · [Editor 回归](../../../crates/zipzi-editor/headless_tests/transfer.rs)

星灯堡原版（329 个 Mesh、1 个动作）通过预检。实际导出的 ZIP 经官方 runtime 播放 `normal`，329 张 atlas 页和所有 Editor 引用的原图均成功解码。两个后发版本 `idle-hair-v2`、`idle-hair-v3` 各报告 6 个带多环的连通网格。本机只安装 Spine Trial，未运行授权版 Spine Editor 的 CLI 导入。可用 `cargo test --locked -p zipzi-project --test spine_workflows xingdengbao_preflight -- --ignored` 重跑真实工程验收。

本机 debug Local SDK 单次测量如下。耗时单位为毫秒，RSS 为每约 10 毫秒采样的宿主进程驻留内存最大值（MiB，包含已加载工程），报告大小为 Job blob 的实际字节数。

| 来源 | 预检 / 正式导出耗时 | 预检 / 正式导出 RSS | 报告字节 |
| --- | --- | --- | --- |
| 星灯堡原版 | 125 / 1780 | 400 / 429 | 859 |
| 星灯堡后发 v3（6 个阻塞） | 58 / 51 | 437 / 438 | 3281 |
| 256 个缺图 Mesh | 22 / 6 | 439 / 445 | 78892 |

下面保留原设计和验收依据。

## 已有能力与改动位置

- Rust 的 `export::plan` 先收集场景问题，再为每个 mesh 构造 Spine 顶点布局，最后编码骨架与动画。缺失图片或任一布局失败会使后续编码提前结束；成功路径会生成真实 JSON 与 atlas。现有 `SpineIssue` 有 code、object_id、message、suggestion，转换成 `Status` 时会合并为多行文本。[导出规划](../../../crates/zipzi-spine/src/export.rs) · [现有规则](../../../crates/zipzi-spine/src/export/inspect.rs)
- `TransferSnapshot::spine_issues()` 已经复用并缓存当前快照的导出计划。Editor 的导出对话框已经展示问题，点击可定位对象。Python 只有提交正式 export Job 的入口，缺少等价的只读结构化操作。[工程快照](../../../crates/zipzi-project/src/transfer.rs) · [Editor 问题导航](../../../crates/zipzi-editor/src/transfer.rs)
- Runtime 的 `spine_job_workspace()` 用来估算展开 deform、序列化和图片输出的空间。它会运行部分检查，但成功返回的是字节估算。应保留其内存保护，避免把大小估算当作完整兼容性检查。[工作区估算](../../../crates/zipzi-spine/src/export/workspace.rs)
- 星灯堡的六个后发网格缺少单一可推导边界，在 Spine 顶点布局阶段失败。当时错误为通用的 `SPINE_ENCODING`，脚本需要从文字中提取 mesh ID。实验还发现重打包时可以丢掉独立 PNG。前者可以在导出前从快照定位，后者必须检查实际发布物。[边界推导](../../../crates/zipzi-core/src/geometry/meshing.rs) · [Spine 顶点重排](../../../crates/zipzi-spine/src/export/geometry.rs)

## 公开接口与结果

提议 `session.preflight_export(format, *, source=None)` 返回有类型的 Job；首版声明支持 `ExportFormat.SPINE`。默认检查已发布来源，也可检查未提交的 Draft。复杂模型可能展开大量轨道并生成编码数据，应在有预算、可取消的 worker 上运行。内容不兼容作为**成功完成的诊断报告**返回；宿主不支持、来源过期、取消、预算不够等沿用 Job 错误。执行预算耗尽时不得返回“可导出”。

```python
source = v.QuerySourceDraft(value=draft.source)
with session.preflight_export(v.ExportFormat.SPINE, source=source) as job:
    report = job.wait()
for issue in report.issues:
    print(issue.code, issue.object_name, issue.object_id, issue.details)
if report.decision == "ready":
    with session.export(destination, v.ExportFormat.SPINE, source=source) as job:
        receipt = job.wait()
```

| 报告字段 | 契约 |
| --- | --- |
| 身份与版本 | report schema 版本、规划规则版本、请求的 format、实际目标 Spine 版本、QuerySource 和 ContentId。按当前导出规则解析默认 4.3.26 和适用的旧 4.2.43 路径。任何尚未解析的字段明确为空。 |
| decision / coverage | `ready` 表示所有必需阶段均通过；发现确定的阻塞即为 `blocked`。逐阶段返回 `passed / failed / skipped(prerequisite)`，让脚本知道修完当前错误后可能还需要复检。内部阶段无故缺失属于作业错误。 |
| issues | 稳定 code、severity、stage、对象类型及稳定 ID、显示名和可选父路径、相关对象引用、结构化 details、可读原因和建议。全局问题允许没有目标对象。严重级别区分 blocker、warning、info；现有严格失败继续为 blocker。程序按 code 和字段分支，UI 可本地化文字。 |
| 汇总 | 按阶段及严重性计数、总问题数、返回条数及截断标记。按阶段、稳定对象 ID、code 和相关位置排序去重。大报告按固定快照分页或返回受预算的 Job blob；概要始终含完整 blocker 数，不能因截断改变 decision。首版优先复用 Job blob 来承载明细。 |

示例条目：`code=SPINE_MESH_MULTIPLE_BOUNDARIES`，`stage=mesh_layout`，`object_name=hair_back_main3`，`object_id=<mesh ID>`。details 可携带已计算的连通分量数、边界环数、问题边或顶点 ID 的有界样本。仅发现多环时使用“存在多个边界”；只有完成相应拓扑分类后才写“孔洞”或“分离岛”。骨骼曲线问题同理，定位到 clip、track、channel 及已知的键位置。建议指向具体编辑位置，例如查看轮廓并决定如何拆分附件；预检本身不改三角形、绑定、贴图或时间线。

## 正式导出与预检共用一套判断

1. **冻结与准入。** 使用同一来源的 DocumentState 与 ResourceView，按现有宿主任务契约申请预算。区分“模型缺少导出所需图片”与“主机没有余量进行此次检查”。拆开工作区估算中的语义短路与安全上界计算，使一个独立错误不会压掉其他可负担的检查；只为依赖项完整的阶段申请昂贵的编码预算。
2. **逐阶段收集问题。** 按场景与绑定、资源引用、mesh 布局、slot/skin 映射、clip 编码与包内引用计划组织。保留已有的遮罩/离屏、驱动、混合模式、名称冲突和轨道规则，以现行编码器的实际支持范围为准。单个 mesh 出错仍继续检查其余 mesh 和不依赖它的规则。动画编码需要缺失布局时标出被阻塞的阶段或 clip；不返回笼统的“所有动画已通过”。
3. **共用真实编码路径。** 正式导出和完整预检都调用同一 plan，复用布局重排、deform 映射、目标版本选择和最终编码检查。首版允许在 worker 内生成并丢弃内存中的 JSON/atlas，优先达到同源结论一致。图片可用性通过冻结资源和元数据核对，无须为了预检写出 PNG。后续若增加轻量即时检查，应将其标作部分检查；不得据此发布完整通过结论。
4. **结构化失败。** 在几何/动画原因产生的位置携带类型和上下文，移除从 `Status.message` 切割 ID 的依赖。保留现有对外总错误 `SPINE_NOT_REPRESENTABLE` 和可读摘要，供旧脚本使用。兼容代码和新增细分 code 的映射有回归测试。`allow_loss` 不能消除阻塞的几何条件。
5. **文件与快照生命周期。** 预检不拿目标路径锁、不写入工程历史。正式导出照常检查路径占用、空间、实际资源编码、写入及原子发布。相同结果只可在来源身份、内容、资源版本、规划选项和规则版本一致时复用；不把缓存跨不同的 Draft sequence 使用。可先使用已有快照内缓存，跨 Job 缓存另行按成本决定。Editor 在等待期间若文档变动，显示报告的版本并提供重新检查；“导出此版本”使用对应的冻结来源或明确返回过期。

## Editor 与生产 harness

Editor 在现有 Spine 导出问题列表上增加「检查 Spine 兼容性」入口，允许建模过程中主动运行。成功时显示目标版本和被检查对象的汇总；失败时可按 blocker、图层或 clip 筛选，点击走现有对象定位。运行于后台，动画播放和编辑不阻塞。Local/Connected 调用同一 operation，纯 CPU 宿主也能运行。建议在首个复杂网格完成后和最终发布前各检查一次，避免每次拖顶点都全量编码。

最终包校验属于 harness 的下一步。同一个导出在第三方打包后有可能失效，应从实际 ZIP 解压到空目录，对两种消费方式分别验收：

| 消费端 | 从交付物验证 |
| --- | --- |
| Spine runtime | 从 JSON、atlas、实际纹理页加载；附件区域存在，页可解码，用官方 runtime 播放目标 clip 并核对循环和代表姿态。 |
| Spine Editor 的 Import Data | 按 `skeleton.images` 及各附件有效 path/name（含序列帧）解析独立图片，处理大小写与相对路径；Atlas 可播放时同样做这一项。静态核对与实际桌面导入在报告里分列。[Spine 图片查找规则](https://esotericsoftware.com/spine-images#Image-file-lookup) |

预检报告中只承诺对指定源和目标格式执行过的检查。生产 harness 的发布报告另列包路径、文件散列和实际跑过的消费者测试。它们可以引用同一个 source/content。

## 实施与验收

1. **导出器和工程层。** 整理现有 Issue、错误来源和阶段覆盖，复用 `spine_plan`。小型合成 fixture 同时放入合法单边界、带孔、多岛、退化 UV 的网格，以及可触发独立诊断的命名或轨道问题。验证对象定位、多错误聚合、稳定排序、修复前后码值和部分检查标记。对空报告、无动画、加权 deform、4.2 兼容和 4.3 输出，验证完整预检通过时正式导出无表示性错误。
2. **Runtime 与 Python。** 加只读异步操作、能力标记、生成类型和文档。测试 published、Draft、连续修改、取消、并发、预算耗尽和错误恢复。检查预检前后工程指纹、脏状态与目标目录。相同来源下 Editor、Local、Connected 返回等价的规则结果；输出路径被占用仍由正式导出报错。
3. **Editor 与验收 harness。** 复用已有问题导航做 UI 测试，覆盖异步过期、对象删除、目标版本和重新检查。实际导出包由官方 runtime 加载；额外构造“atlas 完整但独立 PNG 缺失”的包，预期运行时检查成功、编辑器资源检查失败。星灯堡本机 opt-in 案例应一次列出六个布局阻塞，附真实 mesh ID；常规 CI 使用小型合成资源。
4. **性能与发布门槛。** 对合法大模型和高阻塞数模型分别记录耗时、峰值内存及报告尺寸，与现有 export plan 比较。后台取消要能打断逐 mesh/clip 检查，不能在 UI 线程构建完整编码树。文档明确规则版本和失败语义，再发布 SDK 能力标记。[现有导出测试](../../../crates/zipzi-project/tests/spine_workflows.rs) · [官方运行时对照](../../../crates/zipzi-spine/tests/support/spine_export_oracle.mjs)
