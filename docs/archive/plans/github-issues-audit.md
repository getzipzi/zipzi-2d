# GitHub Issues 排查与复现报告（`getzipzi/zipzi-2d` #2 & #3）

- **排查日期**：2026-12-10
- **代码基线**：`HEAD` = `3077d49a`（另标注本地工作区未提交的 `bone-bezier-authoring` 改动影响）
- **复现方式**：基于 Local Runtime 通过 `./tools/dev-python` 编写一次性复现脚本逐项实测，并对 Issue #3 附件 `chibi_spine-p.zip` 做结构、拓扑、权重及 `spine-ts` 4.3 运行时验证。

---

## 一、总览与结论速查

| Issue | 状态 | 作者 / 时间 | 核心结论 | 原核查基线的代码状态 |
| --- | --- | --- | --- | --- |
| [#2 功能建议：让 AI Agent 按路径后台打开 `.zipzi` 工程并获取会话](https://github.com/getzipzi/zipzi-2d/issues/2) | **OPEN**（已回复） | `backtime1993` (2026-12-08) | `zipzi-editor` 命令行参数 `--no-window <path>` 确实会弹窗抢焦点（Zipzi 无独立 CLI 工具）；**Python SDK 其实已具备无窗口冷启动和后台加载能力**，暂不建议新增协议 API，优先通过文档、`describe` 提示与 `recipes.py` 防 Agent 犯错 | 已回复 Issue；仓库内 SDK 文档与代码暂未改动 |
| [#3 Spine 交付工作流：建模、导出和 Spine 编辑器之间往返太多](https://github.com/getzipzi/zipzi-2d/issues/3) | **CLOSED**（作者自闭） | `putx8` (2026-12-08 创建，15h 后 12-09 02:24 UTC 自行关闭) | **并非因已修复而关闭**（0 评论、无关联 commit/PR）。清单中的 **7 大类问题全部在代码中核实存在，且绝大多数已通过脚本直接复现** | 除第 5 项在本地工作区未提交改动中部分改善外，其余均未修复 |

> [!IMPORTANT]
> **关于 Issue #3 为何处于 `CLOSED` 状态**：通过 GitHub Timeline API 核查，关闭事件由提问者 `putx8` 本人发起（`event: "closed"`, `actor: "putx8"`, `commit_id: null`，无任何评论）。内容质量极高且附带了真实导出包 `chibi_spine-p.zip`，所有技术问题均经代码核对属实，建议纳入正式需求与 Bug 跟踪（切勿因状态为 Closed 而遗漏）。

---

## 二、Issue #2 核查：按路径后台打开 `.zipzi` 并获取会话

### 2.1 Issue 反馈的核心现象（代码核实：完全属实）

Issue 作者分析的 `zipzi-editor` 命令行启动参数路径完全准确（注：Zipzi 本身没有独立的 `zipzi` CLI 工具，Issue 原文提到的「CLI」实际是指桌面可执行文件 `zipzi-editor` 接收的命令行参数，见 [launch.rs](../../../crates/zipzi-editor/src/launch.rs#L10-L35)）：

1. **冷启动传路径仍会建窗并激活前台**：
   - [lib.rs](../../../crates/zipzi-editor/src/lib.rs#L443-L452) 在启动阶段就将命令行中的 `options.projects` 入队 `project_queue`。
   - [lib.rs](../../../crates/zipzi-editor/src/lib.rs#L529-L537) 中 `--no-window` 仅跳过初始的 `host::open_window` 与 `cx.activate(true)`，但紧接着调用了 `host::start_project_requests(cx)`。
   - [host.rs](../../../crates/zipzi-editor/src/host.rs#L254-L277) 中一旦 `project_queue` 非空，会直接调用 `open_window(cx, true)`，强制创建窗口并将 Editor 提到前台。
2. **Editor 已运行时命令行传路径同样抢焦点**：
   - 第二个进程在 [lib.rs](../../../crates/zipzi-editor/src/lib.rs#L454-L473) 拿不到 endpoint 锁，调用 `ipc::reopen(&endpoint, &options.projects)`（[ipc.rs](../../../crates/zipzi-editor/src/ipc.rs#L10-L43)），向已有实例发送 `{"op": "open_projects", "paths": ...}`。
   - 已有实例收到后同样入队 `project_queue`，触发 `open_window(cx, true)` 并切走用户当前焦点与文档标签。

### 2.2 现有 Python SDK 实际已具备的能力（但文档未串成完整配方）

排查 SDK 与 Editor 代码发现，**不经过 `zipzi-editor` 命令行传路径，直接走 Python SDK 已经能实现大部分“无窗口/后台加载”目标**：

- **冷启动无窗口**：`zipzi.connect(start=True)` 在未检测到运行中 Editor 时，通过 [_endpoint.py](../../../crates/zipzi-python/client/python/zipzi/_endpoint.py#L137-L147)（Windows 为 `_windows_endpoint.py`）以 `zipzi-editor --no-window` 启动宿主且**不传工程路径**，因此 `project_queue` 为空，不会创建窗口或抢焦点。
- **复用运行中 Editor 且不打扰前台**：`zipzi.connect(start=True)` 检测到运行中实例时直接通过本地 socket 连接；调用 `runtime.sessions.create()` + `session.open(path)`（[_kernel.py](../../../crates/zipzi-python/client/python/zipzi/_kernel.py#L299-L318)、[_kernel.py](../../../crates/zipzi-python/client/python/zipzi/_kernel.py#L510-L519)）会在 Runtime 后台加载工程。
  - 在运行中 Editor 里，`EditorView::connect_runtime_events`（[lib.rs](../../../crates/zipzi-editor/src/lib.rs#L186-L209)）仅调用 `sync_runtime_documents()` → `editor.sync_runtime()`（[io.rs](../../../crates/zipzi-editor-core/src/workspace/io.rs#L800-L848)），**不会自动把外部新建的 Session 挂载为可见标签页，也不会抢窗口焦点**（仅在窗口重开、`show_window` 或 `request_exit` 时才调用 `attach_resident_sessions()`）。

### 2.3 现存真实缺口与复现验证

虽然可以通过组合调用绕行，但实测暴露了 4 个明显短板：

1. **缺少原子的 `open_or_attach(path)` 入口，存在 TOCTOU 竞态与孤儿空会话泄漏**（已复现）：
   - 组合写法必须先 `runtime.sessions.list()` 匹配路径，未命中再 `sessions.create()` + `session.open(path)`。
   - 若在 `list()` 与 `open()` 之间另一方打开了同一路径，或路径因软链接/大小写未规范化一致（如 macOS `/var` vs `/private/var`），`session.open(path)` 会触发 `PROJECT_BUSY`（[runtime.rs](../../../crates/zipzi-runtime/src/runtime.rs#L734-L745)）。
   - **复现结果**：创建 `s2 = runtime.sessions.create()` 后对其调用 `s2.open(已打开路径)` 报 `[PROJECT_BUSY] Project path is owned or reserved`，此时 **`s2` 仍滞留在 Runtime 中（驻留会话数变为 2）**，若调用方未在 `except` 分支手动执行 `s2.close(discard_modified=True)`，会持续残留空白会话（且用户关闭 Editor 时会被 `request_exit()` 挂起要求确认）。
2. **客户端侧无法保证与宿主侧一致的路径规范化**：Runtime 侧用 `io.normalize_path(path)`（[runtime.rs](../../../crates/zipzi-runtime/src/runtime.rs#L755)）登记 `self.paths`，而客户端仅能用 `Path.resolve()` 做尽力匹配。
3. **文档缺少“从路径到后台可编辑会话”的端到端示例**：[guide.md](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md#L129-L152) 和 `#L267-L275` 分别介绍了 `connect(start=True)`、`list()`、`create()` 和 `session.open()`，但未说明运行中/冷启动时的窗口焦点行为，也未给出推荐组合代码。
4. **冷启动驻留生命周期说明缺失**：`connect(start=True)` 用 `--no-window` 启动后，`DesktopHost.resident = no_window = true`（[host.rs](../../../crates/zipzi-editor/src/host.rs#L127-L140)），客户端断开后后台进程会保持驻留，需在文档明确告知。

### 2.4 Agent 易错点评估与分阶段策略（控制 API 膨胀）

#### 已完成
- 已在 [Issue #2 回复](https://github.com/getzipzi/zipzi-2d/issues/2#issuecomment-7574427636)说明冷启动/运行中窗口行为并给出完整组合代码；仓库内的 SDK 文档与测试代码暂未修改。

#### 仅靠 `guide.md` 时 Agent 仍可能踩的 4 类坑
1. **只查 `zipzi.describe()` 不读 `guide.md`（高频且风险最高）**：`describe('Sessions')` 仅列出 `list / create / attach`，Agent 可能误对已 `attach` 的用户当前文档调用 `session.open(path)`，直接覆盖用户打开中的工程与撤销历史。
2. **忘记先查 `list()` 或用原始字符串比对路径（高频）**：直接 `create()` + `open(path)` 或忽略 macOS `/var` vs `/private/var`、大小写/软链接，容易撞上 `PROJECT_BUSY`。
3. **失败后忘记回收临时空会话（高频）**：路径错误、归档损坏或撞上 `PROJECT_BUSY` 时未在异常处理中调用 `session.close(discard_modified=True)`，导致多次重试在运行中 Editor 残留一堆空白 Session（污染 `sessions.list()`，并在用户退出 Editor 时触发 `request_exit()` 拦截）。
4. **多客户端并发竞态（低频）**：`list()` 与 `open()` 之间恰好有其他方打开同一路径导致 `PROJECT_BUSY`。

#### 分阶段建议（优先零协议/零核心 API 成本）
- **阶段一（零 API 膨胀，推荐先做）**：
  1. **补齐 [guide.md](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md#L129-L152)**：在 `Choose a host and document` 下补充按路径后台打开的完整示例与冷启动/运行中窗口行为说明，并在 [test_kernel.py](../../../crates/zipzi-python/tests/test_kernel.py) 增加示例回归测试。
  2. **补强 `_kernel.py` 的 docstring**（[Sessions](../../../crates/zipzi-python/client/python/zipzi/_kernel.py#L285-L318)、[Session.open](../../../crates/zipzi-python/client/python/zipzi/_kernel.py#L510-L519)），让 `zipzi.describe()` 和生成的 `reference/runtime.md` 直接给出正确步骤（先查 `list()` 复用，或新建独立 Session 后 `open()`，切勿覆盖用户已有 Session，失败时 `close(discard_modified=True)`）。
  3. **可选：在 `zipzi.docs.recipes`（[recipes.py](../../../crates/zipzi-python/client/python/zipzi/docs/recipes.py)）增加 `open_or_attach(runtime, path)` 配方**（优先用 `os.path.samefile` 兼容软链接与大小写差异，退回 `Path.resolve()`），在不改动 Rust / Runtime / Wire v4 协议及核心 `Sessions` 接口的前提下，直接挡掉上述 1–3 类高频失误。
- **阶段二（触发条件驱动，暂不实施）**：
  - **仅当后续观察到**以下任一情况持续发生时，再在 Runtime 与 Python SDK 新增原子操作 `OperationOpenSession` / `runtime.sessions.open(path)`：
    - 多 Agent 并发打开同一路径频繁触发 `PROJECT_BUSY` 竞态；
    - 即便已有 `describe` 提示与 `recipes` 配方，Agent 仍反复手写 `create()` + `open()` 并持续在宿主残留空白会话。

---

## 三、Issue #3 逐项核查与复现：Spine 交付工作流

### 3.1 问题 #1：Spine 编辑器导入规则缺少预检（`preflight_export`）

**后续处理（2026-12-10）**：已接入 Editor 和 Python，只读 Job 支持 published 与 Draft。实际接口、包校验和验收见[实施记录](spine-export-preflight.md)。下方为原始核查。

- **代码核实**：
  - 预检设计文档 [spine-export-preflight.md](spine-export-preflight.md) 状态仍为**“设计提案，待实施”**。
  - [inspect.rs](../../../crates/zipzi-spine/src/export/inspect.rs) 和 [export.rs](../../../crates/zipzi-spine/src/export.rs) 目前仅检查 deformer、背面剔除、遮罩/混合模式、缺图、命名冲突、插槽父骨、网格单边界等，**完全不检查单个顶点上的重复骨骼影响项**。
  - Python SDK 目前只有正式写盘的 `session.export(...)`，没有只读结构化的 `session.preflight_export(ExportFormat.SPINE)`。
  - 仓库中尚未集成 `ZIPZI_SPINE_EDITOR` 环境变量驱动的**官方 Spine 编辑器命令行模式**导入校验（Esoteric Software 的付费版 Spine Essential/Pro 自带命令行导入/导出功能；实测本机安装的试用版 `/Applications/SpineTrial.app/Contents/MacOS/Spine Trial` 仅支持打开 GUI，不支持命令行导入验证）。

### 3.2 问题 #2：重建网格时权重迁移产生同一骨骼的重复影响项（**高危 Bug，100% 复现**）

- **根因定位**：
  - 在 [mesh_topology.rs](../../../crates/zipzi-core/src/model_validation/mesh_topology.rs#L105-L188) 的 `fn skinning(...)` 中，注释明确写道：
    > `/// New influences carry distinct identities, including when two inputs use the same bone. Their mass is scaled by the vertex interpolation coefficient.`
  - 具体逻辑（第 168–183 行）：新顶点由源三角形的 3 个顶点按重心坐标插值生成，循环遍历 `for (source, weight) in sources.iter(id)` 时，把每个源顶点的全部 `old_influence` **不做按 `bone_id` 合并**直接 `influences.push(...)`。若源网格顶点绑了 $k$ 根骨骼，三角形内部的新顶点就会得到多达 $3k$ 条重复影响项（如 6 根骨 → 18 条）。
  - 导出阶段 [geometry.rs](../../../crates/zipzi-spine/src/export/geometry.rs#L109-L142) 的 `fn vertices(...)` 直接原样遍历 `inf` 写出到 Spine JSON，既未合并也未报错。
- **实际复现输出**：
  ```text
  Before remesh: verts=4, influences/vert=[2, 2, 2, 2]
  After remesh: verts=5, verts_with_duplicate_bones=1/5, max_influences=6,
    sample=(14, ['8f54ac5f', '5ee9e935', '8f54ac5f', '5ee9e935', '8f54ac5f', '5ee9e935'])
  Exported Spine skeleton.json: exported_dup_verts=1, sample_bone_indices=[1, 2, 1, 2, 1, 2]
  ```
- **修复注意点**：
  - 同一骨骼下多条影响项的线性混合在数学上可以无损合并：$W = \sum_i w_i$，$\mathbf{p}_{\text{local}} = \frac{1}{W}\sum_i w_i \mathbf{p}_i$（因为仿射变换对加权平均可分配）。
  - 需注意 `mesh_topology.rs` 保留独立 `InfluenceAddress` 映射是为了给 **skeletal deform 通道重映射**提供 provenance（第 180 行 `seeded.insert`）。因此建议评估两条路径：
    1. **导出层必做**：Spine 导出器在写出 `vertices`（及对应加权 deform 通道）前按 `bone_id` 合并重复影响项（或至少在无独立 deform 冲突时合并，并纳入 preflight 检查）。
    2. **迁移层优化**：在 `mesh_topology.rs` 迁移时，当无独立 per-influence deform 依赖（或同步合并 deform 位移）时直接按 `bone_id` 合并，避免内部数据膨胀 3 倍。

### 3.3 问题 #3：多岛网格拆分（**已结项**）

**结项决定（2026-12-10）**：以 Spine 导出时自动拆岛结项。导出器将每个无洞连通岛映射为独立附件和相邻 slot，保留原绑定及其动画。原生 `CommandSplitMeshIslands` 移出实施范围。下方保留修复前的复现。[实现与验收](spine-export-preflight.md)

- **代码核实与复现**：
  - 当一个图层包含两个分离连通区域（如两条腿）时，Spine 导出在 `Layout::new` 调用 `triangle_boundary`（[geometry.rs](../../../crates/zipzi-spine/src/export/geometry.rs#L13-L14)），实测报错：
    ```text
    [SPINE_NOT_REPRESENTABLE] SPINE_ENCODING · mesh has holes or separate regions (<mesh_id>). Adjust the indicated geometry or timeline and export again.
    ```
  - 手动复制网格再重建轮廓时，若新生成轮廓的任意顶点 UV 略微超出旧三角网覆盖范围，会命中 [manual_mesh_transfer.rs](../../../crates/zipzi-sdk/src/manual_mesh_transfer.rs#L581-L602) 的 `OUTSIDE_TRANSFER_DOMAIN`（该痛点同样在 [dragon-girl-sdk-experiment-feedback.md](dragon-girl-sdk-experiment-feedback.md#L60-L65) P1-3 中出现）。

### 3.4 问题 #4：自动权重跨岛串权，且缺少整理/修剪权重命令（**已修复**）

**后续处理（2026-12-10）**：自动绑骨和重新计算权重按三角网连通岛分配候选骨骼。权重工具支持选岛指定骨骼，以及对整个 Mesh 或所选顶点清理权重。SDK 的 `AutoIslands` 接受代表顶点与骨骼列表，`Prune` 可组合骨骼范围、阈值和最大影响数。以下保留原始复现。[绑定与清理规则](../../../crates/zipzi-sdk/README.md#native-authoring-workflow)

- **代码核实**：
  - [weights.rs](../../../crates/zipzi-core/src/skeleton/weights.rs#L216-L317) 的 `automatic_weights_with_control` 对所有顶点与所有传入骨骼线段计算全局反平方欧氏距离 $1 / (d^2 + \varepsilon)$，**完全不区分三角网连通分量**（仅在 0.15 邻域平滑时按边邻接不跨岛）。单元测试 [weights.rs](../../../crates/zipzi-core/src/skeleton/weights.rs#L344-L365) `disconnected_islands_share_distance_scale_but_only_smooth_across_their_own_edges` 甚至显式断言了跨岛非零权重（`assert!(both[0][1] > 0. && both[4][0] > 0.)`）。
  - [mesh_weights.rs](../../../crates/zipzi-sdk/src/authoring/commands/mesh_weights.rs) 目前只有 `bind_meshes`、`adjust_mesh_weights`、`edit_mesh_binding`（Bind/Auto/Update/Clear）和全量替换 `set_mesh_skinning`，缺少 `normalize / prune`（`max_influences`、`threshold`、`restrict_to_bones`）以及按连通区域绑定骨骼的选项。
- **实际复现输出**：
  - 在包含左右两个分离三角形（间距 60px）的网格上同时绑定左右腿骨骼，左侧岛顶点获得右侧骨骼的权重为 `[0.0273, 0.0181, 0.1876]`（最高达 **18.76%**，与 Issue 报告的“最高 0.16”高度吻合）。

### 3.5 问题 #5：骨骼曲线显示与编辑（**已结项**）

**结项决定（2026-12-10）**：以骨骼 `spine_bezier` 正确显示为 Bézier、支持插值切换和手柄编辑结项。骨骼缓动预设及 `AutoSmooth` 移出实施范围。[Bézier 实施记录](bone-bezier-authoring.md) · [AutoSmooth 设计记录](../../plans/bone-auto-smooth.md)

- **在 `v0.8.0-alpha.2` 与原核查基线 `3077d49a` 中**：
  - `outgoing_targets`（[motion_curve.rs](../../../crates/zipzi-sdk/src/motion_curve.rs)）仅查找 `clip.tracks`，导致 `MotionCurveEditEasingPreset` 对所有骨骼轨道返回 `MISSING_MOTION_TRACK`。
  - 编辑器时间轴投影 `TimelineKey::set_bone_segment`（[skeletal.rs](../../../crates/zipzi-editor-core/src/timeline/projection/skeletal.rs)）只要 `segment.has_samples()` 为真就标记为 `outgoing_sampled = true`，把带有 `spine_bezier` 的骨骼区间显示为 `"Sampled curve"`。
- **在后续提交 `8f1ce460` 中**：
  - **已改善**：骨骼 `spine_bezier` 区间已能正确识别并显示为 `Bezier`（不再误标为 `"Sampled curve"`）；增量切换 `MotionInterpolation::Bezier` 与手柄拖拽 `set_handle` 已打通；`MotionCurveEditEasingPreset` 的错误码从误导性的 `MISSING_MOTION_TRACK` 修正为与 `QueryMotionIntervals` 一致的 `UNSUPPORTED_BONE_INTERPOLATION`。
  - **仍未支持**（已实测复现）：[intervals.rs](../../../crates/zipzi-sdk/src/motion_curve/intervals.rs#L40-L42) 中 `MotionIntervalCapabilities::supports_easing_preset()` 仍仅返回 `self == Self::Curve`，对 `BoneBezier` 返回 `false`；自动平滑/速度连续切线（`AutoSmooth`）也未对骨骼轨道开放。
  - **原核查实测输出**（基于提交前的工作区编译）：
    ```text
    QueryMotionIntervals(EasingPreset) on bone track -> batch_error: UNSUPPORTED_BONE_INTERPOLATION
    MotionCurveEditEasingPreset on bone track -> [UNSUPPORTED_BONE_INTERPOLATION] <track_id>
    ```

### 3.6 问题 #6：`.DS_Store` 等操作系统元数据文件阻止重新导出（**100% 复现**）

- **代码核实**：
  - [managed.rs](../../../crates/zipzi-project/src/package/managed.rs#L42-L74) 遍历目标目录的所有条目，只要发现既不是 `export-report.json`、也不在本次 `current` 产物列表、也不在上次 `managed_files` 清单中的文件，就立刻返回 `UNMANAGED_OUTPUT`。没有任何 OS 元数据忽略规则。
- **实际复现输出**：
  - 首次 Spine 导出成功后，在导出目录写入 `.DS_Store`，再次执行相同导出即报：
    ```text
    [UNMANAGED_OUTPUT] .DS_Store
    ```
  - 值得注意的是，Issue #3 附带的 `chibi_spine-p.zip` 压缩包中就实际存在 `chibi_spine-p/.DS_Store`（Finder 打开目录即自动生成）。
- **建议修复**：在 `managed::check`（及清理旧文件的逻辑中）将已知 OS 元数据文件（如 `.DS_Store`、`Thumbs.db`、`desktop.ini`、`._*` AppleDouble 文件）视为可忽略元数据（不触发 `UNMANAGED_OUTPUT`，也不必纳入 `managed_files` 哈希校验）。

### 3.7 问题 #7：三项细节体验问题（**全部核实并复现**）

1. **导出贴图以 UUID 命名**：
   - 位置：[export.rs](../../../crates/zipzi-spine/src/export.rs#L329)：`let path = format!("tex-{asset_id}-{}", if repeat { "repeat" } else { "clamp" });`。
   - 复现：导出路径为 `images/tex-b7d7125e-d307-423a-b8ec-8cd74eee29d5-repeat.png`，在 Spine/游戏引擎中难以对应图层；在确保文件名安全化和唯一去重的前提下，优先采用清洗后的图层/资源名（冲突时再加短后缀）体验会好很多。
2. **`inspection.observe_framed` 不接受 `SampleInputClip`**：
   - 位置：[inspection.py](../../../crates/zipzi-python/client/python/zipzi/inspection.py#L30-L35)：
     ```python
     def _one(pose: v.SampleInput, index: int) -> v.SampleInput:
         if isinstance(pose, v.SampleInputAnimation):
             return replace(pose, times=(pose.times[index],))
         if isinstance(pose, v.SampleInputParameters):
             return replace(pose, values=(pose.values[index],))
         raise ValueError("Unsupported pose type")
     ```
   - 复现：传入 `v.SampleInputClip(...)` 直接抛出 `ValueError('Unsupported pose type')`。漏掉了一个 `if isinstance(pose, v.SampleInputClip): return replace(pose, times=(pose.times[index],))` 分支，属极低成本的明确 Bug。
3. **`runtime.sessions.list()` 返回顺序非创建顺序**：
   - 位置：[runtime.rs](../../../crates/zipzi-runtime/src/runtime.rs#L57) 使用 `HashMap<SessionKey, SessionEntry>`，[wire.rs](../../../crates/zipzi-runtime/src/runtime/wire.rs#L42-L53) 直接 `.iter()` 返回。
   - 复现：连续创建 6 个会话后，`sessions.list()` 的 ID 顺序与创建顺序不一致（`False`），使用 `list()[-1]` 会随机命中错误文档。建议在 `Runtime` 侧按创建序（或单调序号/最近使用）稳定排序输出，并在 Python 侧提供按 `path` / `document_id` 查找的便捷方法。

---

### 3.8 附件 `chibi_spine-p.zip` 与“尚未确认”项深度排查

Issue #3 末尾附带了清理权重后的导出包 `chibi_spine-p.zip`，并提到：
> “之后又导出了一版权重已经清理过的文件：只保留同侧骨骼，每个顶点 3 个不重复的影响项，权重和为 1.0。有报告显示这一版在 Spine 编辑器里出现了同样的错误（`Error reading attachment: leg_L … Index -2 out of bounds for length 16`），但还没确认这条日志是不是这次导入产生的。”

我们对 `chibi_spine-p.zip` 做了完整的结构、拓扑、权重与官方运行时验证：

| 检查项 | `chibi_spine-p/skeleton.json` 实测结果 | 结论 |
| --- | --- | --- |
| Spine 版本与结构 | `4.3.26`，13 根骨骼、11 个插槽、2 组 IK 约束（`leg_ik_L`/`leg_ik_R`）、2 段动画（`wave_and_nod`、`jump`） | 正常 |
| `leg_L` 权重合规性 | 149 顶点，每顶点恰好 3 个不重复骨骼 `[7, 8, 11]`（`thigh_L`/`shin_L`/`foot_L`），权重均在 `[0.000579, 0.995940]`，权重和严格为 `1.0` | **已清理干净，无重复骨骼** |
| `leg_L` 网格拓扑 | `nv=149`, `hull=52`, `edges=104`（闭合环 `0..102..0`）, `triangles=244`（严格满足欧拉公式 $2V - 2 - H = 244$）, 0 自相交、0 孤立顶点、0 非流形边、UV/世界空间绕向一致 | 拓扑完全合法 |
| 官方 `spine-ts` 4.3 运行时加载 | 通过 `third_party/spine-runtimes/spine-ts` 实测：`spine-ts loaded OK! bones: 13 slots: 11 anims: ['wave_and_nod', 'jump']` | 正常加载并求解 |
| `leg_L` 与 `arm_L` 的唯一格式差异 | `leg_L` 是 `slots` 中第 1 个加权网格（`slot[1]`，`slot[0]` 为非加权 `hair_back`）。另外 `leg_L`/`leg_R` 不同顶点的 3 根骨骼输出顺序按权重降序排列，呈现多种排列组合（如 `(7,8,11)`, `(11,8,7)`, `(8,7,11)`, `(8,11,7)`），而 `arm_L`/`arm_R` 顺序固定 | 官方 Java 运行时 `spine-libgdx` `SkeletonJson.java`（`readVertices`）并不要求顶点内骨骼有序 |

**综合判断**：
- `Index -2 out of bounds for length 16` 中的 `length 16` 是 libGDX `IntArray`/`FloatArray` 的默认初始容量（16），`leg_L` 恰好是整张表里**第一个被解析的加权网格**。
- `chibi_spine-p/skeleton.json` 本身在字段、拓扑、权重和 `spine-ts` 4.3 运行时上均无异常；上述报错高度吻合“未清理版 `leg_L` 含重复骨骼影响项导致 Spine Editor 内部建表越界”的特征，极大概率确实是用户误读了前一版导入日志。
- **遗留需人工确认项**：由于本机仅有试用版 `SpineTrial.app`（不支持官方 Spine 的命令行导入模式），如团队成员装有正式版 **Spine Editor 4.3.26**，建议用 UI **Import Data** 实测一次 `chibi_spine-p/skeleton.json`（确认无误即可彻底排除“顶点内骨骼顺序不一致”触发编辑器 Bug 的极小概率）。

---

## 四、优先级修复建议路线图

| 优先级 | 关联 Issue | 事项 | 预估改动范围 | 价值 |
| --- | --- | --- | --- | --- |
| **P0（高危 Bug）** | #3.2 | 修复 `remesh` 权重迁移重复骨骼影响项，并在 Spine 导出器增加兜底合并/校验 | [mesh_topology.rs](../../../crates/zipzi-core/src/model_validation/mesh_topology.rs)、[geometry.rs](../../../crates/zipzi-spine/src/export/geometry.rs)、[inspect.rs](../../../crates/zipzi-spine/src/export/inspect.rs) | 消除导致 Spine Editor Import Data 直接崩溃的数据损坏 |
| **P0（Quick Win）** | #3.6 | 导出目录检查忽略 OS 元数据文件（`.DS_Store`、`Thumbs.db`、`._*`） | [managed.rs](../../../crates/zipzi-project/src/package/managed.rs) | 极小改动，彻底消除 macOS Finder 打开目录后无法重导出的高频阻塞 |
| **P0（Quick Win）** | #3.7b | `inspection._one` 补上 `SampleInputClip` 分支 | [inspection.py](../../../crates/zipzi-python/client/python/zipzi/inspection.py#L30-L35) | 2 行修复，恢复 `observe_framed` 对剪辑采样的支持 |
| **P1（Quick Win）** | #3.7c | `Runtime.list_sessions` 按稳定顺序（创建时间/单调序号）返回，SDK 增加按路径查找 | [runtime.rs](../../../crates/zipzi-runtime/src/runtime.rs)、[wire.rs](../../../crates/zipzi-runtime/src/runtime/wire.rs) | 避免 Agent 按列表下标误改错误文档 |
| **P1（体验/文档）** | #2 | 零 API 成本方案：补齐 `guide.md` 后台按路径打开示例与说明、补强 `_kernel.py` docstring（同步到 `describe()`），并可选在 `recipes.py` 加 `open_or_attach`；仅在 Agent 仍持续犯错或并发竞态高频时再考虑新增 Runtime 原子 API | [guide.md](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md)、[_kernel.py](../../../crates/zipzi-python/client/python/zipzi/_kernel.py)、[recipes.py](../../../crates/zipzi-python/client/python/zipzi/docs/recipes.py) | 零核心 API 膨胀拦截 95% Agent 失误，保留清晰升级门槛 |
| **P1（核心工作流）** | #3.1 | 按 [spine-export-preflight.md](spine-export-preflight.md) 实现 `session.preflight_export(ExportFormat.SPINE)`，纳入 Spine Editor 约束校验 | `zipzi-spine`、`zipzi-runtime`、`zipzi-python` | 把“导出→进 Spine 报错→贴日志”压缩为一次本地只读预检 |
| **P1（已结项）** | #3.5 | 骨骼 Bézier 显示与手动编辑 | [Bézier 实施记录](bone-bezier-authoring.md) | 可直接在时间轴上查看和编辑骨骼 Bézier |
| **P2（已结项）** | #3.3 | Spine 导出时自动拆分无洞连通岛 | [Spine 导出实施记录](spine-export-preflight.md) | 原多岛网格可直接导出到 Spine，并保留绑定及动画 |
| **P2（已完成）** | #3.4 | 增加权重整理/修剪命令（`max_influences`、阈值、`restrict_to_bones`），按连通岛限制自动权重 | [weights.rs](../../../crates/zipzi-core/src/skeleton/weights.rs)、`zipzi-sdk` | 减少多部件同图层与手工权重清理的往返（与 [dragon-girl-sdk-experiment-feedback.md](dragon-girl-sdk-experiment-feedback.md) P0-3 协同） |
| **P2（交付体验）** | #3.7a | Spine 导出贴图采用安全化图层/资源名（冲突加后缀）替代 `tex-<uuid>-clamp.png` | [export.rs](../../../crates/zipzi-spine/src/export.rs#L329) | 提升 Spine 编辑器与下游游戏引擎里的资源可读性 |
