# Editor 重构计划

第 1–14 项及附录的改动已分批实施，覆盖 `zipzi-editor-core`、`zipzi-editor-render`、`zipzi-editor` 与 [渲染和 SDK 公共实现](#渲染与-sdk-重复实现)。第 13 项的 Windows 原生 GPU 验收需要在 Windows 上执行。

**规模基线（`20b324fd`）。** `git ls-files 'crates/**/*.rs'` 共 1,573 个文件、542,271 个物理行，含注释和空行。按测试、验收目录和测试文件命名可识别 232,132 行。其余 `src/` 文件共 299,781 行，包含内联测试及基准代码，其中三个 Editor crate 合计 143,763 行（48%）。其余 10,358 行在示例、独立基准及 crate 根目录。后续用需要同步修改的实现数量和正常入口的行为衡量重构收益。

## 已定原则与退场边界

1. **按重构目标组织工作，每次提交可独立验收。** 第 4 项先修复并测试 `CreateBoneTreeMesh` 的原生菜单分发，再处理命令目录和基准开关。
2. **对象索引做彻底重构。** 不止于单迁 `MotionKey`，而是清掉全部 6 处标量直读、改为单对象按需详情查询、移除 `ObjectInfo.properties`，同步删减 11 个文件中约 1,300 行增量 JSON 补丁代码。
3. **清理未渲染代码、历史 A/B 开关与生产基准代码。**
   - **删除 `StatusBar` 未渲染的快捷键提示链路**：移除 `StatusBarState` 中的 `hint_context` / `bindings_digest`、`status_bar.rs` 的 `binding_key` / `push_cmd_hint` / `build_hints` / `render_hint_item`，以及只服务于它的 `panels/timeline/hints.rs`、`DockWorkspace.timeline_hints`、`Timeline.hints`。
   - **`benchmark` 移出默认生产构建**：将 `mod benchmark` 收进独立 Cargo feature（默认关闭时提供 `#[inline(always)]` 零开销空桩）。退役已固化的历史 A/B 慢路径开关（`uncached_creation_menus`、`eager_canvas`、`eager_viewport_layout`、`unlayered_markers`、`tessellated_edges`、`legacy_edge_bounds`、`animation_viewport_style`），同步更新基准脚本、报告字段和运行说明。保留仍有现网排查/后端对照价值的开关（`ZIPZI_PREVIEW_LATCH`、`ZIPZI_PREVIEW_BACKEND`、以及用于 GPUI fallback 对照的 `ZIPZI_TRACE_BATCH_MESH_EDGES` / `native_canvas_overlay`）。
   - **退役旧渲染与测试脚手架**：迁移残余 `draw_pass` 断言后移除旧 Mesh 专用 GPU Overlay 管线（`OverlayPass`、`OverlayStyle`、`draw`/`draw_pass`、旧着色器入口与 80 字节死 Uniform）；先固化独立的关键像素预期，再迁移 `canvas_overlay/tests.rs` 和原生 `overlay` 测试对 `reference.rs` 的调用，最后删除旧实现；保留 `mesh_edges.rs` 中实际在用的直接四边形条带绘制（~60 行）并合入 `canvas_overlay`，移除其余历史基准分支；删除死接口 `preview::init`、`preview::autorelease` 与未用 `preview::Context`。
   - **恢复死代码检查**：移除 `ui/compact.rs`（23 处）与 `ui/slide_number_input.rs`（4 处）过期 `#[allow(dead_code)]`；移除永久关闭的 `SHOW_BINDING_SUMMARY`（`panels/parameters/summary.rs`）。
4. **明确不乱动的既有好设计**：保留 `authoring/preview.rs`（`EditPreview`/`FieldCapture`）、`objects/table.rs`（`SnapshotTable`）、`objects/{masks,influences}.rs`、`property/physics.rs`（纯类型化属性样板）、`control_edit/space.rs`、`manual_mesh/mapping.rs`、`tools/{access,region,transform_constraints,brush_select}.rs`、`picking/alpha.rs`、`viewport/interaction.rs`、`timeline/{identity,curve_settings,loop_range}.rs`、`CanvasDrawList` 与共享片段着色器、`bone_icons.rs`、Windows D3D11/D3D12 不可变帧与有界池/Fence 契约、`worker_queue.rs`、`frame_input.rs`、`mesh_thumbnails.rs`，以及 `viewports/painting.rs` 的 prepaint 无变更跳过守卫。

## 总览与实施顺序

| 批次 | 编号 | 重构目标 | 现有代码证据与实测 | 关键依赖与落点 |
| --- | --- | --- | --- | --- |
| 第一批（地基） | 1 | 统一 `Document` 快照视图与派生缓存键（含 `ObjectStateIndex` 与编辑槽） | 外部提交后导出留白在模型为 200、索引为 50；`ObjectStateIndex` 每次非状态提交全量重建；3 组待定编辑槽并列 | 决定第 3 项详情快照来源 |
| 第一批（地基） | 2 | 明确后台文件 I/O 归属并实现单一结算入口 | 一次重开计为 2。Core 中先同步保存任务再调用 `finish_save` 会重复结算，窗口误报仍待复现 | 独立实施，覆盖有窗口与无窗口两条路径 |
| 第一批（地基） | 3 | 彻底剥离 `ObjectInfo.properties` 急切 JSON 镜像并收拢增量补丁 | 本地样本 8,080 动画键冷开即构造 774 KB JSON；全仓仅 1 处 `$details` 通用读取 + 6 处标量直读，却维持 11 文件 ~1,300 行补丁 | 承接第 1 项，为第 7、8 项扫清障碍 |
| 第一批（地基） | 4 | 穷举化 `CommandId` 并把 `benchmark` 与历史 A/B 慢路径移出生产构建 | `CreateBoneTreeMesh` 掉入 `_ =>` 静默失效；`ImportSpine`/`ExportSpine` 缺 serde rename；`benchmark` 进入默认构建，基准脚本仍接受待退役的 A/B 参数 | 先修菜单分发，再同步迁移基准工具 |
| 第二批（UI 骨架） | 5 | 拆解 `EditorView`（51 字段）、建立类型化失效总线、清除渲染期副作用与死状态栏 | `render()` 内重入 `redraw()` 且每帧对 129 命令求值两遍；17+ 面板无过滤 `observe`；面板的鼠标移动监听范围过大，时间线标尺依赖空闲悬停；`StatusBar` 每次同步克隆全量未渲染快捷键；`PropertiesPanel` 释放泄漏 `TimelineId` | 承接第 1、2 项，与第 7 项协同 |
| 第二批（UI 骨架） | 6 | 让 `ParametersPanel` 真正按可见行虚拟化 | 128 参数首次同步即建 4×N 实体与 ~10×N 订阅；全行监听 `sorting` 悬停广播；Animation 渲染遍历全表；`parameter_visuals` 无缓存 | 可在 GPUI 内独立推进，承接第 5 项通知总线 |
| 第三批（编排与边界） | 7 | 用 `DocumentEffect`、`CommandPolicy` 与 `publish_preview` 统一命令/发布/失效编排 | `session.rs` 581 行靠 11 个预判布尔猜副作用；15 处复制 `execute_*` 已出现 `pristine_blank`/idle/`before` 漂移；`ALL_RECORD_DOMAINS` 与 `only_locks` 非穷举 | 承接第 3、5 项，合并同一回执对多个视图的影响 |
| 第三批（编排与边界） | 8 | 消除 `property/` 全量 JSON 往返并重构 Properties 为 `InspectorSubject` / Adapter | 14+ 处平行 `ObjectKind` 分支；`Mesh` 属性编辑全量序列化全部顶点（`editor.mesh_full_json`）；Mesh 重复参数夹紧语义漂移；`Physics` 438 行寄生在 `PropertiesPanel` | 承接第 3 项，以 `property/physics.rs` 为样板 |
| 第三批（编排与边界） | 9 | 收口 `zipzi-editor` 业务泄漏并拆分多合一面板 | GPUI 内含 `FrameEvaluator` 路径蒙皮数学、IK 校验、DrawOrder 逐次生成行并读取快照已有的求值布局；`DocumentPanel` 9 合 1、`AnimationViewport` 建 12 个无用 `BrushSelectionBar` 实体、372 行 `modeling_input` | 承接第 5、8 项 |
| 第四批（专项子系统） | 10 | 物理预览共享输入历史、表情冷热缓存对齐与拆解 `AnimationSession`（33 字段） | 1,024 次物理输入复制 524,800 条记录；同一表情请求热求值 0 个、冷求值 1 个；`AnimationSession` 持整份过时 `DocumentState` 且 `reconcile` 截断 Spine 尾键 | 独立推进 |
| 第四批（专项子系统） | 11 | 集中管理 `Timeline` 手势状态机与增量 `TimelineProjection` 热路径 | 4 套活动交互碎片导致失焦/Esc 漏清 `expression_edit` 等；贝塞尔手柄与垂直拖拽每帧全量重建投影；`Debug` 字符串比对 target；提交时按文档代次重新核对投影，可在候选与发布内容一致时复用 | 可与第 10 项并行 |
| 第四批（专项子系统） | 12 | 画布拾取一次覆盖采样与消除悬停/拖拽热路径分配 | `candidates_for` 对同一点跑两遍 `mesh_hits`（实测 11/58 次分配）；`hit_with_state` 判距前 clone 上万次 `ObjectRef` 字符串；拖拽 O(N·M) 选区扫描 | 独立推进 |
| 第四批（专项子系统） | 13 | 统一 `zipzi-editor-render` 与预览管线、退场旧 Overlay 并修取消竞态与 Fallback Bug | 隐藏视口无法阻止 Windows 回压重入队；旧 Mesh 管线仍在编译（Windows 多 4 次 `D3DCompile`）；Windows 逐帧建 4x MSAA 与 D3D12 CommandAllocator；GPUI Fallback 三角形误按顶点 X 合批；7/8 单测只测冻结的 `reference.rs` | 先固定像素预期，在 macOS 和 Windows 分别验收 |
| 第四批（专项子系统） | 14 | 拆解 `Tools`、`ControlEdit`、`ManualMeshSession` 与 `OverlaySnapshot`（含 Warp/Rotation 共享） | `OverlaySnapshot` 61 字段混载几何与 DOM 文案（`CanvasOverlayCache` 频繁误失效）、`overlay_for_mode` 826 行先建后清；`ManualMeshSession` `DerefMut` 乒乓；`ControlEdit` `describe`/`prepare` 漂移与死代码 | 承接第 12、13 项 |

---

## 第一批：核心地基与运行时正确性

### 1. 统一 `Document` 快照视图与派生缓存键（含 `ObjectStateIndex` 与编辑槽）

模型、对象索引、对象状态、图层和层级树现由 `DocumentView` 固定到同一份快照。Modeling 的帧求值和画布几何也共用这份快照。对象索引在回执连续且变更受支持时增量更新，回执缺失或变更超出增量范围时重建。对象状态索引按场景锁布局和 `EditorState` 身份复用，三种交互候选由 `ActiveCandidate` 互斥持有。[快照视图](../../../crates/zipzi-editor-core/src/document/view.rs) · [对象状态缓存](../../../crates/zipzi-editor-core/src/object_state.rs) · [外部发布回归](../../../crates/zipzi-editor-core/tests/cases/runtime.rs)

Editor Core 快速套件通过 882 项，2 项保持忽略。SDK authoring 通过 49 项，定向 UI 通过 15 项。骨骼权重和蒙皮网格拖拽测试确认每次移动只冻结一次候选。

#### 改造前的问题与原验收要求

`HostedSession::document()` 从 Runtime 取最新的已发布快照。`Document` 上的派生缓存却各自使用三套版本键：`object_index` 用本地 `projection_revision`，`object_state_index` 用实时 `session.version().revision`（且分两次独立锁读 `version()` 和 `document()`），`canvas_topology` 用 `(QuerySource, ContentId)`。外部发布与 Editor 消费回执之间，模型读取与索引读取遵循不同版本规则；`Document::layers()` 与 `Document::structure_tree()` 也会跨越多次锁读拼装同一份视图。[Runtime 快照与回执游标](../../../crates/zipzi-editor-core/src/runtime_host.rs#L293) · [图层读取](../../../crates/zipzi-editor-core/src/document.rs#L625) · [索引缓存](../../../crates/zipzi-editor-core/src/document.rs#L720) · [对象状态索引缓存](../../../crates/zipzi-editor-core/src/object_state.rs#L272) · [结构树缓存](../../../crates/zipzi-editor-core/src/document/projection.rs#L417)

同时，`ObjectStateIndex` 按 `session.version().revision` 缓存且只在锁/可见性编辑时刷新，导致每次普通提交（不透明度、姿势、关键帧、`DisplayColor`）都会重建整份 `ObjectStateLayout`；`ensure_tree_editable()` 在持有索引时线性扫描全部 `part_ancestors` 并对每个子孙重复加锁；`part_ancestors` 构造缺少环保护。此外，`Document` 用三个独立字段并列管理 `pending`、`manual_pending`、`generation_pending`，缺少类型级互斥约束。[树可编辑性检查](../../../crates/zipzi-editor-core/src/object_state.rs#L317) · [祖先表构造](../../../crates/zipzi-editor-core/src/object_state.rs#L100) · [三组待定编辑槽](../../../crates/zipzi-editor-core/src/document.rs#L583)

**已复现。** 在空白 Editor 中先取得对象索引。第二个 Runtime 客户端把 `export_settings.padding_pixels` 从 50 改为 200 并发布。在调用 `Editor::sync_runtime()` 前，`doc.export_settings()` 返回 200，此时重新调用 `doc.object_index()` 仍返回原来的索引，属性值是 50。同步后，两条路径都返回 200，先前持有的索引仍是 50。[现有外部发布用例](../../../crates/zipzi-editor-core/tests/cases/runtime.rs#L141)

**改造步骤。**
1. 引入一次性不可变读取句柄 `DocumentView`，在单一快照/唯一激活候选上统一读取模型字段、对象索引、对象状态与图层/结构树；索引缓存记录来源标识，命中时复用，来源变化时按连续回执增量更新，缺口时走重建路径。可沿用 `prepare_runtime_view` 的内容标识和 `poll_receipts` 单锁取事件+版本的做法，锁外构造面板数据。[视图准备](../../../crates/zipzi-editor-core/src/document.rs#L483) · [回执读取](../../../crates/zipzi-editor-core/src/runtime_host.rs#L327) · [事件缺口处理](../../../crates/zipzi-editor-core/src/document.rs#L259)
2. 将 `ObjectStateIndex` 缓存键解耦为 `(structural_layout_id, editor_state_identity)`：结构与 `EditorState` 均未变时 O(1) 复用，仅 `EditorState` 变化时增量刷新（顺手覆盖 `DisplayColor` 提交）；改写 `ensure_tree_editable` 复用 `visit_descendants` 直接查已持有的 `locks.states`，并为 `part_ancestors` 增加环保护。
3. 把 `pending`、`manual_pending`、`generation_pending` 收拢为单一 `Option<ActiveCandidate>` 枚举，收口 `Document::model()` / `mesh()` 的候选选择规则。[候选模型](../../../crates/zipzi-editor-core/src/document.rs#L613) · [动画数据来源](../../../crates/zipzi-editor-core/src/document.rs#L360)

**验收。** 写入前取得的句柄始终返回 50，同步后新句柄两条路径均返回 200；发布与同步之间捕获的任一句柄两条路径必须一致。覆盖外部连续两次发布、本地 Undo/Redo、普通建模/手工网格/网格生成候选取消及 Animation 检查器/骨骼权重选源。验证普通非状态提交和 `DisplayColor` 提交不再重建 `ObjectStateLayout`。[候选取消测试](../../../crates/zipzi-editor-core/tests/cases/panels.rs#L339)

---

### 2. 明确后台文件 I/O 归属并实现单一结算入口

本地打开、重开和保存按 Job 统一登记。窗口和停放工作区共用结算入口，结果在工作区重新附着后仍可交付。窗口消费同一份类型化结果来更新近期文件、显示写入警告和处理保存冲突。原生弹窗由 `ModalGuard` 管理，项目队列使用有界唤醒信号。[Core 结算](../../../crates/zipzi-editor-core/src/workspace/io.rs) · [窗口结果交付](../../../crates/zipzi-editor/src/project.rs)

Core 的 17 项定向测试和窗口的 41 项工程 I/O、Runtime 生命周期测试通过，覆盖两种结算顺序、重开计数、窗口关闭后恢复、警告和冲突交付，以及模态关闭后的队列唤醒。

#### 改造前的问题与原验收要求

`EntryState::Saving` 用于本地保存、重开时冻结旧文档和外部保存占用。`prepare_reopen` 先调用 `begin_save`，再登记到 `Editor::loads`，一次重开因此在 `pending_io_count()` 中计为 2。[冻结会话](../../../crates/zipzi-editor-core/src/workspace/entry.rs#L92) · [重开登记](../../../crates/zipzi-editor-core/src/workspace/io.rs#L247) · [待办计数](../../../crates/zipzi-editor-core/src/workspace/io.rs#L519)

此外，[project.rs](../../../crates/zipzi-editor/src/project.rs#L234) 在 6 处异步弹窗链中手工切换 `self.modal = true/false`，异常路径容易卡死模态状态；[lib.rs](../../../crates/zipzi-editor/src/lib.rs#L138) 与 [host.rs](../../../crates/zipzi-editor/src/host.rs#L253) 各跑一条 100ms 永久轮询定时器检查 `ProjectOpenQueue`。

**Core 已复现。** 单独启动一次 `prepare_reopen`，完成前待办计数是 2，完成后是 0。手动执行 `prepare_save → task.run → completion.publish → sync_runtime_jobs → finish_save`，文件已经写入、修改标记已经清除，第二次结算返回 `Unknown save completion`。[保存结算](../../../crates/zipzi-editor-core/src/workspace/io.rs#L469) · [任务同步](../../../crates/zipzi-editor-core/src/workspace/io.rs#L527)

**窗口行为待验证。** 后台写入返回后，同一个 GPUI 前台任务先 `publish`，再同步 `update_in` 并调用 `finish_save`。两步之间没有 `await`。`_runtime_events` 收到通知后由前台调度，`host.completed()` 只对停放的工作区调用 `sync_runtime_jobs`。窗口误报、近期文件漏记和冲突弹窗丢失均需通过实际窗口回调验证。[窗口保存](../../../crates/zipzi-editor/src/project.rs#L382) · [事件订阅](../../../crates/zipzi-editor/src/lib.rs#L238) · [停放工作区](../../../crates/zipzi-editor/src/host.rs#L173)

**改造步骤。**
1. 拆分 `EntryState::Busy` 显式标注操作类型（`LocalSave`、`LocalReopen`、`ExternalSave`），冻结视图只负责展示；用统一操作表以 `OperationId` / `JobId` 登记一次，准确计数并区分外部保存归属。
2. 窗口回调与无窗口 `sync_runtime_jobs` 进入同一个幂等结算入口：按操作身份恢复会话、释放 Job 恰好一次，并将带类型结果（路径、警告、持久化标志、冲突错误）缓冲交付给窗口一次；迟到的旧回调识别已结算状态，拒绝不匹配 ID。后台写入完成后，保留先 `publish` 再尝试更新弱窗口引用的顺序。[加载与保存完成对象](../../../crates/zipzi-editor-core/src/workspace/io.rs#L87) · [无窗口任务同步](../../../crates/zipzi-editor-core/src/workspace/io.rs#L527)
3. UI 侧在 `project.rs` 引入 RAII `ModalGuard` 取代手工 `self.modal` 切换；用 `async_channel` 唤醒信号替代两个 100ms 永久轮询循环。

**验收。** 在 Core 中分别让窗口结算入口和 `sync_runtime_jobs` 先取得同一次保存的结果，检查两种顺序都只释放一次 Job。另走窗口的真实保存入口，检查成功时近期文件只更新一次，写入警告和保存冲突各交付一次。覆盖保存中关窗后重新附着并保留历史、重开失败保留脏文档、保存后关闭、写入失败及外部保存期间的只读视图。[Runtime 生命周期](../../../crates/zipzi-editor-core/tests/cases/runtime.rs#L207) · [保存冲突与重开](../../../crates/zipzi-editor-core/tests/cases/workspaces.rs#L404)

---

### 3. 彻底剥离 `ObjectInfo.properties` 急切 JSON 镜像并收拢增量补丁

六处标量读取已迁到类型化模型或同一份 `DocumentView`。所有对象详情均通过该视图按需查询，曲线轨道的 `initial` 从检视的快照读取。索引按领域构建，旧的 JSON 缓存与逐字段修补已删除。只改关键帧数值、Mesh 外观或几何、注册淡入淡出时复用索引。保留轨道坐标及键的包含边供对象关系导航使用，按对象行位置直接定位键。

实际时间线拖拽和五项重定时集成用例通过，覆盖连续移动、取消、提交、撤销、重做和旧快照读取。两个本地样本和五个仓库样本中，除已单独验收的轨道和键外，旧索引与按需查询的 1,400 个详情逐项一致。索引构建路径没有详情序列化，窗口测试确认 Details 在初始折叠状态构造 0 次详情。Editor Core 快速套件通过 885 项，2 项忽略；定向 UI 通过 141 项。

在 macOS 的 dev 构建中，对已加载快照预热一次，随后独立执行七次 `ObjectIndex::build`。耗时取中位数，分配量统计构建期间的分配和重分配请求字节。

| 工程 | 构建耗时（原 → 新） | 分配与重分配次数（原 → 新） | 请求字节（原 → 新） |
| --- | ---: | ---: | ---: |
| `char000202.zipzi` | 35.78 → 27.90 ms | 193,605 → 115,582 | 17,363,089 → 9,205,372 |
| `xingdengbao-idle.zipzi` | 19.11 → 13.62 ms | 103,340 → 53,671 | 9,267,732 → 4,505,214 |

`ObjectIndex::build_from_previous`（651 行，且 `previous` 仅在末尾用于 `build_influences`）在冷打开与结构重建时，为模型里的每一个对象急切构造 `serde_json::Value` 存入 `ObjectInfo.properties`——包括全部 `MotionKey`、全部 `BindingAxis`/`BindingSample`、完整 `Warp` 点阵，以及互相重复的 `Document`/`PhysicsGroup`/子项 JSON。[对象类型](../../../crates/zipzi-editor-core/src/objects/types.rs#L143) · [索引全量构建](../../../crates/zipzi-editor-core/src/objects/build.rs#L104)

用 `Document::open` 打开以下工程（未启动 GPUI），仅 `MotionKey` 一项的预生成规模如下：

| 工程 | 模型中的键 | 索引全部对象行 | 键的对象行 / 包含边 | 键属性 JSON 字节 |
| --- | ---: | ---: | ---: | ---: |
| 仓库样本 [v22-motion.zipzi](../../../fixtures/animation_curves/v22-motion.zipzi) | 5 | 12 | 5 / 5 | 373 |
| 本地样本 `models/local/char000202-rig-round2/char000202.zipzi` | 8,080 | 9,136 | 8,080 / 8,080 | 774,534 |
| 本地样本 `models/local/xingdengbao/xingdengbao-idle.zipzi` | 3,162 | 4,074 | 3,162 / 3,162 | 263,424 |

**全仓生产调用方穷举结果**：除测试和索引内部刷新器外，真正消费 `ObjectInfo.properties` 的通用入口**只有 1 处**——[rows.rs](../../../crates/zipzi-editor/src/panels/properties/rows.rs#L331) 在展开当前单个检视对象的 `$details` 时构造通用只读行。其余 6 处只取 1 个简单标量：
- `properties/scene.rs`: [Glue pair 数量](../../../crates/zipzi-editor/src/properties/scene.rs#L147)、[Deformer kind](../../../crates/zipzi-editor/src/properties/scene.rs#L232)、[Part runtime_id](../../../crates/zipzi-editor/src/properties/scene.rs#L256)
- [CursorMapping runtime_id](../../../crates/zipzi-editor/src/properties/cursor_mapping.rs#L108)、[Mesh runtime_id](../../../crates/zipzi-editor/src/properties/mesh.rs#L70)、[骨骼树零长度图标判断](../../../crates/zipzi-editor-core/src/document/projection.rs#L517)

然而为了避免交互编辑时重序列化全部 JSON，代码库在 11 个文件中维持了 **1,300+ 行**增量 JSON 修补与整结构体深克隆比对（[objects/properties.rs](../../../crates/zipzi-editor-core/src/objects/properties.rs#L1) 400 行、[objects/motions.rs](../../../crates/zipzi-editor-core/src/objects/motions.rs#L40) 243 行、[objects/scene.rs](../../../crates/zipzi-editor-core/src/objects/scene.rs#L19) 为比对外观深克隆含全量顶点 `Vec` 的 `Mesh`、[publication.rs](../../../crates/zipzi-editor-core/src/authoring/publication.rs#L150) 285 行）。

**首个可验收切片。** 先迁移 `MotionKey`。建索引时每个键同时生成行名和属性 JSON，刷新时又要写回两者。曲线轨道的首键还会出现在轨道详情的 `initial` 里。把这两个详情入口改为从第 1 项的同一快照读取，保留树的身份、包含边和随键时间变化的行名。用时间线连续拖动键、取消、提交、撤销、重做分别验收。只改值时复用结构索引。改时间时树标签跟随新值。展开键和所属轨道时都能读到对应快照的值。这一切片通过后，再迁其余对象并删除字段。[建索引](../../../crates/zipzi-editor-core/src/objects/build.rs#L427) · [更新键](../../../crates/zipzi-editor-core/src/objects/motions.rs#L171) · [轨道与首键的历史断言](../../../crates/zipzi-editor-core/src/document/properties/tests.rs#L80)

**改造步骤（彻底大重构）。**
1. 将上述 6 处标量读取全部改为直接从类型化 `Document`/`DocumentState` 读取（如确需快速展示 `runtime_id`，可在 `ObjectInfo` 上保留极轻量的类型化字段而非 JSON）。
2. 提供按需单对象详情查询 `Document::object_details_json(&self, object: &ObjectRef)`（绑定到第 1 项的一致快照；为 `MotionKey` 保留直接定位坐标，避免退化为全轨道扫描 [键查找实现](../../../crates/zipzi-core/src/state/inspection.rs#L55)），将 `panels/properties/rows.rs` 切换过去。
3. 删除 `ObjectInfo.properties: serde_json::Value`，使 `ObjectIndex` 成为纯粹的**对象身份、显示名、诊断、启用态、正反向关系图与绑定/影响索引**。
4. 删减/折叠已失去存在意义的增量 JSON 刷新器（`objects/properties.rs`、`objects/motions.rs`、`objects/scene.rs`、`objects/skeleton.rs`、`objects/organization.rs`、`objects/pose.rs`、`objects/resources.rs`、`objects/references.rs` 及 `publication.rs` 的逐字段深克隆比对），绝大多数值类编辑（不透明度、颜色、draw_order、网格顶点数、骨骼/变形器姿势、物理滑块、关键帧数值）不再修改 `ObjectIndex`，直接复用或推进版本。
5. 拆分 `build_from_previous`（651 行）为按域划分的构建函数，并评估是否将 `MotionKey` 节点/包含边从 `ObjectIndex` 急切建图中迁出（改按轨道/clip 按需解析）。

**验收。** 冷打开工程且 Details 折叠时，详情 JSON 构造次数为零；展开任意对象（含 `MotionKey`、`PhysicsGroup`、`Mesh`、`Deformer`、`Glue`）后，详情内容与旧实现逐项一致；编辑、删除与 Undo 后，旧快照仍还原旧值，新快照准确反映变化。在 `char000202.zipzi` 与 `xingdengbao-idle.zipzi` 上记录改造前后索引构建耗时与内存分配对照。[已有索引与历史测试](../../../crates/zipzi-editor-core/src/document/properties/tests.rs#L8) · [关系测试](../../../crates/zipzi-editor-core/tests/cases/panels.rs#L356)

---

### 4. 穷举化 `CommandId` 并把 `benchmark` 与历史 A/B 慢路径移出生产构建

原生菜单和快捷键的 `CreateBoneTreeMesh` 已共用创建命令分类与能力判断。Spine 导入、导出的快捷键配置支持规范的序列化名称和旧名称。命令枚举从规格表生成，按位置直接查表。分发目标独立于快捷键冲突域，可用性和两端分发均穷举命令。

默认构建与启用 `test-support,bench-instrumentation` 的 Release 构建通过。七个历史 A/B 开关已退役，脚本对两个已移除的参数均在启动前报错。macOS 的 `selected` 原生报告记录了 360 个输入和 93 个发生形变的 Mesh，`run.json` 与 `results.json` 的场景一致。命令集成通过 15 项，定向 UI 通过 41 项。

129 个变体的 `CommandId` 目前存在多处结构性盲区：[catalog.rs](../../../crates/zipzi-editor-core/src/commands/catalog.rs#L838) 的 `spec()` 每次调用 O(129) 线性扫描 `COMMANDS`；[commands.rs](../../../crates/zipzi-editor-core/src/commands.rs#L326) 的 `command_enabled`、`dispatch` 以及 UI 侧 [commands.rs](../../../crates/zipzi-editor/src/commands.rs#L302) 均以 `_ =>` 通配符兜底。这已导致真实 Bug：`CommandId::CreateBoneTreeMesh` 已定义在 [catalog.rs](../../../crates/zipzi-editor-core/src/commands/catalog.rs#L120) 并挂入原生菜单 [menus.rs](../../../crates/zipzi-editor/src/menus.rs#L461)，但在 `command_enabled`（绕过 `authoring_available()` 与 `exiting()`）和 UI host `dispatch`（静默 no-op）中均被漏写；`ImportSpine` 与 `ExportSpine` 漏写 `#[serde(rename = "file.*")]`（[catalog.rs](../../../crates/zipzi-editor-core/src/commands/catalog.rs#L45)）。`Save`/`SaveAs`/`Close` 标为 `CommandScope::Window` 却在 3 处被特判覆盖为文档目标。

`zipzi-editor` 默认声明 `mod benchmark`，菜单和视口的生产代码仍读取历史 A/B 开关。基准脚本接受 `--unlayered-markers` 和 `--tessellated-edges`，将选择传给 Editor 并写进 `run.json`。如果只删除渲染分支，两份使用同一路径的报告仍可能标成不同实现。[模块入口](../../../crates/zipzi-editor/src/lib.rs#L9) · [脚本传参](../../../tools/benchmarks/parameter-overlay-benchmark.py#L113) · [报告元数据](../../../tools/benchmarks/parameter-overlay-benchmark.py#L148)

**改造步骤。**
1. 首先让原生菜单生成的 `RunCommand::targeted` 走正常 action 路由，在有效骨骼选区验证新增 Mesh 和一次 Undo，退出或不可编辑时验证命令禁用。此项缺口已按源码核对，原生窗口复现待补。用现有 `scene_creation_type()` / `business_creation_kind()` 驱动分发与可用性判断，去掉手写的创建命令清单。另为 `ImportSpine`/`ExportSpine` 补齐 `#[serde(rename = "...", alias = "...")]` 保持旧配置兼容。[菜单 action](../../../crates/zipzi-editor/src/menus.rs#L347) · [窗口路由](../../../crates/zipzi-editor/src/actions.rs#L132) · [命令分类](../../../crates/zipzi-editor-core/src/commands/catalog.rs#L800)
2. 在 `CommandSpec` 上分离**快捷键冲突域**与**目标绑定类型**（移除 `Save`/`SaveAs`/`Close` 特判）；按 `COMMANDS[self as usize]` 做 O(1) 查表（用单测断言顺序一致）；清除 `command_enabled` 与两端 `dispatch` 的 `_ =>` 通配符，让 `command_enabled` 直接返回 `Result<(), CommandDisabledReason>` 避免重复求值。
3. 将 `mod benchmark` 收进默认关闭的 Cargo feature，由现有 `bench-instrumentation` 启用它，使脚本沿用 `test-support,bench-instrumentation` 的构建入口。按开头的退场清单删除 7 个历史开关，在同一改动中移除脚本的两个旧参数、对应环境变量和 `run.json` 字段，更新基准运行说明。保留生产诊断开关，清理 `ui/compact.rs` 与 `ui/slide_number_input.rs` 的过期 `#[allow(dead_code)]`。[Editor features](../../../crates/zipzi-editor/Cargo.toml#L10) · [基准运行说明](../../../tools/benchmarks/README.md#L482)

**验收。** 从原生菜单与已绑定的快捷键均可触发 `CreateBoneTreeMesh`，并遵循 `authoring_available()`。新增 `CommandId` 漏写分发或可用性规则时编译失败。分别验证默认构建和带基准功能的构建。在 macOS 上用保留的 `selected` 场景生成一份报告，核对 `run.json` 和 `results.json` 记录了实际运行的场景及结果。分别传入两个退役参数时，脚本应在启动 Editor 前明确报错。[报告生成](../../../tools/benchmarks/parameter-overlay-benchmark.py#L160)

---

## 第二批：UI 协调架构、通知风暴与虚拟化

### 5. 拆解 `EditorView`（51 字段）、建立类型化失效总线、清除渲染期副作用与死状态栏

已删除状态栏未渲染的快捷键提示链路。时间线空闲悬停由标尺处理，活动拖拽保留窗口级捕获。Keyforms 预绘只记录布局尺寸，Properties 释放时始终注销时间线绑定。34 项定向 UI 测试通过，覆盖标尺与清除按钮、面板外释放、无关指针移动和空闲面板析构。

窗口已按展示、项目 I/O、创作会话、反馈和菜单五类职责组织状态。原生菜单生成一次求值获得每条命令的目标及状态。

窗口同步由编辑事件与绘制前的窗口事件触发。开发会话持久化响应编辑与 Runtime 通知，原生菜单按失效版本更新。Runtime 在 UI 通知任务唤醒前发布外部保存时，绘制前事件会先结算文档的 Busy 或 Ready 状态。730 项 Headless UI 测试通过。

层级树、文档面板、动画资源、Properties、Parameters 和 Timeline 已订阅类型化失效。隐藏 Tab 的过滤在进入实体更新前完成，重新显示时补齐最新数据。Timeline 隐藏时单独处理手势清理。树状态和动画帧由同一总线通知受影响面板，隐藏 Tab 和空闲画布锁定回归覆盖在 731 项通过的 Headless UI 测试中。

Properties 表单提交、Timeline 生命周期、层级树搜索控件与排序手势同步已移到绘制前事件。Properties 标题栏只读状态，层级树连线列数在布局回调后更新。列表行控件与 Timeline 图层数据的更新分别随第 6、8、11 项调整。

[lib.rs](../../../crates/zipzi-editor/src/lib.rs#L58) 的 `EditorView` 承载 51 个字段涵盖 10 类职责；[ui.rs](../../../crates/zipzi-editor/src/ui.rs#L58) 的 `Render::render()` 在渲染期内同步执行 `sync_runtime()`、`sync_workspace_layout()`、`dev_session.sync()`（写盘）、属性表单提交/取消以及 4 处重入 `self.redraw(cx)`。[menus.rs](../../../crates/zipzi-editor/src/menus.rs#L187) 在每次 `EditorView::render()` 中分配能力表、把全部 129 条 `COMMANDS` 求值两遍并克隆 recent files，只为做一次 `menu_state` 相等比对。

同时，17+ 个常驻面板直接 `cx.observe(&owner)`，几乎每次 `redraw()` 都无条件唤醒所有面板（含隐藏 Tab）；为了绕开风暴，树按钮 [locking.rs](../../../crates/zipzi-editor/src/panels/hierarchy_tree/locking.rs#L45) 与动画刷新 [lib.rs](../../../crates/zipzi-editor/src/lib.rs#L414) 被迫硬编码脆弱的跨面板通知逻辑。伴随暴露的三个独立 UI 热路径/泄漏问题也归入本项根治：
- **死状态栏快捷键计算**：[status_bar.rs](../../../crates/zipzi-editor/src/workspace/status_bar.rs#L217) 在每次同步（含指针移动、预览帧）时全量克隆全部快捷键到 `bindings_digest` 并计算 `hint_context`，但渲染函数 [status_bar.rs](../../../crates/zipzi-editor/src/workspace/status_bar.rs#L329) 从未渲染快捷键提示（已标 `#[allow(dead_code)]`），连带 [hints.rs](../../../crates/zipzi-editor/src/panels/timeline/hints.rs#L1) 也全为死链路。
- **窗口级鼠标移动监听。** `DocumentPanel` 和 `Timeline` 在绘制时注册窗口级监听器，空闲移动也会进入实体更新。Timeline 用它跟踪循环区间标尺和清除按钮的悬停与离开，`DocumentPanel` 还在 `on_prepaint` 中更新实体。[文档面板监听](../../../crates/zipzi-editor/src/panels/document_panel.rs#L802) · [时间线监听](../../../crates/zipzi-editor/src/panels/timeline/view.rs#L270) · [标尺悬停](../../../crates/zipzi-editor/src/panels/timeline/loop_range.rs#L421) · [布局回调](../../../crates/zipzi-editor/src/panels/document_panel.rs#L456)
- **实体释放泄漏与渲染期写实体**：[properties.rs](../../../crates/zipzi-editor/src/panels/properties.rs#L106) 的 `on_release` 仅在 `preview.is_some()` 时才调用 `unregister_timeline(panel)`；多处面板在 `render()`/`prepaint` 中调用 `owner.update` 或子实体 `.update`。

**改造步骤。**
1. 按已定原则删除 `StatusBar` 未渲染的 `hint_context`/`bindings_digest`/`render_hint_item`、`timeline/hints.rs`、`DockWorkspace.timeline_hints` 与 `Timeline.hints`。
2. 把 Timeline 的空闲悬停跟踪限定在标尺与清除按钮组成的区域，处理区域内移动和离开。`DocumentPanel` 与 `Timeline` 在活动拖拽时使用窗口级捕获，以便指针离开面板后仍能移动、释放或取消手势。`Keyforms` 的 `bounds` 改用 `Rc<Cell<Bounds<Pixels>>>`。`PropertiesPanel::on_release` 在有无预览时都注销 `TimelineId`。
3. 将 `EditorView` 拆为职责清晰的子协调器：`PresentationHost`（GPU/预览帧/动画时钟与 worker）、`ProjectIoController`、`AuthoringSession`（约束草稿/路径/试演/网格生成）、`FeedbackHost`、`MenuController`（按状态 revision 缓存，移出 `render()`）。
4. 用类型化 `EditorInvalidation` 事件（如 `Document | Selection | Structure | TreeState | PosePreview | AnimationFrame | Workspace | Modal`）替代泛化 `cx.observe(&owner)`；隐藏 Tab 延迟同步直到激活；把 `sync_runtime`、`sync_workspace_layout`、`dev_session.sync` 和面板子实体 `.update` 全部移出 `render()` 放到事件/命令边界。

**验收。** 指针在无关区域移动时，`DocumentPanel`、`Timeline` 与 `StatusBar` 的无效更新数为零。已有循环区间时，指针进入区间显示清除按钮，移到按钮上仍可见且可点击，离开命中区域后隐藏。拖拽移出面板仍可释放或取消。切换无关状态时隐藏面板保持空闲。锁定未选中对象时空闲画布通知数为零，树、Properties 和原生菜单状态正确。销毁无预览的 `PropertiesPanel` 后，其 `TimelineId` 已注销。[悬停和点击用例](../../../crates/zipzi-editor/headless_tests/timeline/loop_range.rs#L156)

---

### 6. 让 `ParametersPanel` 真正按可见行虚拟化

参数列表以共享切片持有布局，只为 `uniform_list` 请求的范围组装参数行和组标题。已删除停用的绑定摘要。轻量行模型独立于输入、滑块和行实体，控件按可见区创建，并为焦点输入、活动拖拽和相邻联动行保留。排序更新只通知活跃行，动画参数同步在绘制前处理可见控件。128 行回归断言首次创建的控件数接近可见行数，并继续验证末行输入与滚回首行后的值。59 项参数测试、731 项 Headless UI 测试及基准功能构建通过。

参数键标记与 Keyform 工具栏可用性已由 Core 的快照缓存提供。参数预览值变化时复用键布局和目标覆盖信息，工具栏仍按当前值更新。

`uniform_list` 按屏幕范围绘制行，但首次同步一个文档时，`sync_with_editor` 遍历全部参数，`create_row` 为每个参数创建 `SliderState`、`InputState`、`SlideNumberInput`（内部再建 `FocusHandle` + 4 订阅）和 `ParameterRowView`，并持有 3 份面板事件订阅（120 参数即约 **480 个实体、1,100 个订阅**）。同时每行都订阅 `self.sorting`（[sync.rs](../../../crates/zipzi-editor/src/panels/parameters/sync.rs#L273)），排序悬停广播全部 N 行；每次 `render()` 为全量可见行重新组装 `Vec<ParameterListEntry>`（[parameters.rs](../../../crates/zipzi-editor/src/panels/parameters.rs#L872)）；Animation 模式下 [sync.rs](../../../crates/zipzi-editor/src/panels/parameters/sync.rs#L176) 在 `render()` 中遍历全部 N 行；Core 侧 [projection.rs](../../../crates/zipzi-editor-core/src/document/projection.rs#L303) 的 `parameter_visuals_for_targets` 每次无缓存全量扫描全部绑定；[parameters.rs](../../../crates/zipzi-editor/src/panels/parameters.rs#L48) 还保留了永久关闭的 `SHOW_BINDING_SUMMARY`（`summary.rs` 145 行）。[整表同步与控件创建](../../../crates/zipzi-editor/src/panels/parameters/sync.rs#L130) · [拖拽与联动](../../../crates/zipzi-editor/src/panels/parameters/drag.rs#L151) · [128 行滚动用例](../../../crates/zipzi-editor/headless_tests/parameters.rs#L1054)

**改造步骤。**
1. 拆出轻量的按参数 ID 访问的行数据模型 `Vec<ParameterRowModel>`，以不可变 `Arc` 切片提供给 `uniform_list`，消除每次渲染全量克隆装配 `ParameterListEntry`。
2. 普通空闲行用无状态元素直接绘制轨道与读数，只为可见/聚焦/拖拽/双参数联动所需的活跃行保有 `InputState`/`SlideNumberInput` 等有状态控件（沿用现有 token 校验）。
3. 移除 `ParameterRowView` 对 `self.sorting` 的逐行订阅（改由 `ParametersPanel` 刷新可见项），把 `sync_motion_values` 限制到可见范围并移出 `render()`；把 `keyform_toolbar_state`（[parameters.rs](../../../crates/zipzi-editor/src/panels/parameters.rs#L475)）与 `parameter_visuals` 缓存下沉到 `zipzi-editor-core`；删除 `SHOW_BINDING_SUMMARY` 与死模块 `summary.rs`。

**验收。** 在已有 128 参数滚动用例中，首次打开创建的数值输入/滑块控件数随可见行数（而非 128）变化；滚到末行可正常输入与拖动，滚回首行读到已提交值；排序拖拽不唤醒屏幕外行；动画参数连续两次移动分别核对候选值、呈现结果和控件，释放只产生一条 Undo，取消恢复旧值。[动画参数交互用例](../../../crates/zipzi-editor/headless_tests/ui_performance.rs#L2340)

---

## 第三批：命令/发布编排、属性去 JSON 化与业务边界收口

### 7. 用 `DocumentEffect`、`CommandPolicy` 与 `publish_preview` 统一命令/发布/失效编排

命令准入与编辑意图已集中到穷举策略。属性、手势以及常规作者工具共用回执消费，Runtime 混合批次、Undo/Redo、显示色与锁定均有回归覆盖。Core 验证混合批次的网格标签、动作键值及对应失效域。Headless 窗口测试验证层级树与时间线同步更新，以及一次 Undo 或 Redo 同时切换两处值。[混合发布窗口测试](../../../crates/zipzi-editor/headless_tests/runtime_host.rs)

[session.rs](../../../crates/zipzi-editor-core/src/session.rs#L222)（581 行 `execute_with_parameter_revision`）与 [workspace.rs](../../../crates/zipzi-editor-core/src/workspace.rs#L346) 在执行命令前靠 11–12 组分散的 `matches!(&command, ...)` 和布尔标志猜测副作用，约 14 个纯工具开关在 `match` 中途早退绕过收尾逻辑。`authoring/` 下 ~15 个复制粘贴的 `execute_*` 适配器已出现行为漂移：[bone_parent.rs](../../../crates/zipzi-editor-core/src/authoring/bone_parent.rs#L103) 与 [constraints.rs](../../../crates/zipzi-editor-core/src/authoring/constraints.rs#L356) 漏清 `pristine_blank = None`；[binding.rs](../../../crates/zipzi-editor-core/src/authoring/binding.rs#L75) 漏调 `ensure_authoring_idle()`；7 处 `execute_*` 传 `before = None` 放弃增量刷新。

此外，[publication.rs](../../../crates/zipzi-editor-core/src/authoring/publication.rs#L437) 手工维护 `ALL_RECORD_DOMAINS`/`ALL_CONTENT_ROOTS` 数组，[edits.rs](../../../crates/zipzi-editor-core/src/document/edits.rs#L606) 用负向字段排除判断 `only_locks`（已漏掉 `display_color`），新增域或字段会静默破坏失效逻辑；[edits.rs](../../../crates/zipzi-editor-core/src/document/edits.rs#L385) 的 `finish_edit` 在 `commit_to` 成功前就调用 `invalidate_projection`，提交失败且草稿仍活跃时会导致缓存被提前撕毁。

**改造步骤。**
1. 为 `EditorCommand` 建立单一穷举的 `policy(&self) -> CommandPolicy`，把 14 个纯建模工具状态切换拆出文档变更主链。
2. 从实际写入的回执生成可合并的 `DocumentEffect`。按对象和变更域汇总选区、锁、显示色、外观、可见性、姿势、结构、对象名称及动作通道等影响，取并集后一次通知第 5 项的 `EditorInvalidation`。同一批中改网格名和动作键时，树标签与时间线都要更新。仅在整笔回执确实只涉及一种影响时走专用刷新路径。遇到未识别的组合、事件缺口或工程替换时做完整同步。本地命令、树按钮、Undo/Redo 和外部 Runtime 发布共用这一规则，可据此移除 `session.rs` 和 `locking.rs` 的预判。[回执写集合](../../../crates/zipzi-core/src/state/writes.rs#L39) · [跨域批量编辑](../../../crates/zipzi-editor-core/tests/cases/runtime.rs#L846)
3. 抽出 `Document::publish_preview`、`Document::capture_field`、`SessionCapabilities<T>` 与 `authoring::unique_name`，合并 15 处 `execute_*`、8 个雷同 `*AuthoringCapabilities`、4 份 `unique_name` 和 5 份 `ObjectKind` 映射子集；修复 `finish_edit` 失效时机，并在剥离 `ObjectInfo.properties`（第 3 项）后让 `set_prepared_properties` 与 `finish_edit` 统一走 `consume_authoring_receipt`。
4. 把 `WriteSet` 全域判定与 `EditorStateDiff` 穷举解构下沉到 `zipzi-core`，依靠编译器守住完整性。

**验收。** 在同一笔外部发布中改网格名和动作关键帧，检查树标签和时间线键值均已更新。一次 Undo 同时恢复两处，一次 Redo 同时重新应用。单域用例仍需验证锁定未选中对象时空闲画布保持静止，锁定父节点后子对象权限与 Properties 更新，隐藏对象后 Animation 拒绝旧帧。Undo/Redo 覆盖 `DisplayColor`、锁与可见性。`execute_*` 校验编辑空闲态，确实发布了变更时清除 `pristine_blank`。[跨域发布与历史](../../../crates/zipzi-editor-core/tests/cases/runtime.rs#L846) · [锁与历史](../../../crates/zipzi-editor-core/tests/cases/locks.rs) · [可见性与几何复用](../../../crates/zipzi-editor-core/tests/cases/visibility.rs)

---

### 8. 消除 `property/` 全量 JSON 往返并重构 Properties 为 `InspectorSubject` / Adapter 架构

Core 的 Mesh、Bone、Constraint、Part 和 Deformer 属性已切换为类型化读写，按对象注册描述表、作用域、读取与编辑计划。Mesh 属性路径不再序列化几何，普通关键形与求值器共用参数归一化。Core、边界与集成门共 887 项通过。

属性描述声明动画通道，共用的只读作用域记录实际写入目标。Properties 通过 `InspectorSubject` 区分普通对象、动作对象、时间线、物理组和光标映射。对象适配器提供动态表单、读值和附加行类型，面板复用已解析的表单。Physics 和 Cursor Mapping 按需挂载各自的子视图。Headless UI 覆盖建模骨骼关键形、动画属性编辑、物理手动拖动及键盘恢复播放。

**Core 侧**：增改一个属性需跨 14+ 处平行 `ObjectKind` 分支（[property.rs](../../../crates/zipzi-editor-core/src/property.rs#L488)、[document/properties.rs](../../../crates/zipzi-editor-core/src/document/properties.rs#L322)）。[property/mesh.rs](../../../crates/zipzi-editor-core/src/property/mesh.rs#L189)（`editor.mesh_full_json`）将含全部顶点/UV/三角形/蒙皮的 `Mesh` 全量序列化为 JSON、改一个字段后再反序列化回 `Mesh`；`bone.rs`、`constraint.rs` 同样依赖 JSON Pointer。同时暴露两处隐蔽缺陷：[read.rs](../../../crates/zipzi-editor-core/src/document/properties/read.rs#L202) 对 `Mesh` 的重复参数先 clamp 再 wrap 且缺非有限数保护，与 [read.rs](../../../crates/zipzi-editor-core/src/document/properties/read.rs#L15) 语义漂移；[document/properties.rs](../../../crates/zipzi-editor-core/src/document/properties.rs#L288) 查找 spec 用 `==` 而非 `spec.accepts(*id)`，对 `.indexed()` 字段有运行时 panic 风险。

**UI 侧**：[properties.rs](../../../crates/zipzi-editor/src/properties.rs#L34) 的 `PropertyTarget` 用扁平 `Option` 混载 5 种检视主体（Modeling 对象、Animation Motion 对象、Timeline、PhysicsGroup、CursorMapping）；[editing.rs](../../../crates/zipzi-editor/src/properties/editing.rs#L222) 与 [rows.rs](../../../crates/zipzi-editor/src/panels/properties/rows.rs#L80)（344 行 `sync_rows`）绕过 `PropertyProvider` 重复 6 套 `ObjectKind` 分支；`controls/sync.rs` 单次同步最多调 3 次 `target.definition(&editor)`；[physics.rs](../../../crates/zipzi-editor/src/panels/properties/physics.rs#L214)（438 行）作为完整独立子面板寄生在 `PropertiesPanel` 中。

| 骨骼 X 所处的上下文（目标解析试点） | 控件应使用的数据 |
| --- | --- |
| Modeling，编辑设置姿势 | 读写骨骼的设置姿势 |
| Modeling，编辑参数关键形 | 按当前绑定和关键形读写该姿势 |
| Animation，暂停且可编辑 | 读取编辑时间的 Motion 原始通道值，向目标 Motion 和选中的对象写键 |
| Animation，播放中 | 从已呈现帧读取姿势，控件只读 |

**改造步骤。**
1. 修复 `property_scope` 复用 `property_parameter_values` 与 `spec.accepts(*id)`。
2. Core 侧以纯类型化的 [property/physics.rs](../../../crates/zipzi-editor-core/src/property/physics.rs#L1) 为样板，建立单一按 `ObjectKind` 分发的内部 `PropertyAdapter`（`specs`、`scope`、`read`、`plan_typed`），优先将 `property/mesh.rs` 迁为纯类型化读写（立斩 `editor.mesh_full_json`），再依次迁 `bone`/`deformer`/`part`/`constraint`；把联动预览组、Animation 可编辑性和视口失效级别声明到 `PropertySpec` 上，收敛 16 变体的 `PropertyScope`（[property.rs](../../../crates/zipzi-editor-core/src/property.rs#L532)）。
3. UI 侧先以骨骼 X 试点在目标解析入口确定取值来源、写入位置与有效性条件，再把 `PropertyTarget` 改为类型化枚举 `InspectorSubject` + 真正完整的 `InspectorAdapter`；把 `PhysicsInspectorView` 与 `CursorMappingView` 拆为按需挂载的独立子实体，传递已计算的 `FormDefinition` 避免重复构造。[Motion 字段](../../../crates/zipzi-editor-core/src/animation/fields.rs#L147) · [表单复用](../../../crates/zipzi-editor/src/properties/form.rs#L1)

**验收。** Mesh 属性编辑零 `editor.mesh_full_json` 序列化；骨骼 X 在三种可写上下文拖动与文本提交写入同一位置且播放时对照已呈现帧；拖动中切换文档或 Motion 后旧 token 不能写入；Physics 与 CursorMapping 面板行为与 Undo 一致。[建模骨骼测试](../../../crates/zipzi-editor/headless_tests/ui_performance/bone_keyform.rs) · [动画姿势测试](../../../crates/zipzi-editor/headless_tests/ui_performance/animation_pose.rs)

---

### 9. 收口 `zipzi-editor` 业务泄漏并拆分多合一面板

路径草稿与蒙皮点变换、约束选择验证、皮肤映射候选、删除对象类型映射和导入格式识别已下沉。两骨 IK 的默认弯曲方向由 Core 直接从当前参数姿势求出。Modeling 输入按约束、阻断、手势和刷新四步路由。直接打开 Animation 窗口时两个视口均不创建画笔栏，首次进入 Modeling 时再初始化。各文档面板持有独立的模式状态，Draw Order、Motions 和 Expressions 按可见范围创建列表元素。Draw Order 在同一快照上连续重绘两次，新增 `PreparedEvaluation` 为 0 次，行投影查询总计约 14 微秒，6 次可见范围构造总计约 81 微秒。删除审阅按需创建决策控件，网格生成使用类型化字段与逐字段错误。[工作区与 Draw Order 窗口测试](../../../crates/zipzi-editor/headless_tests/workspaces.rs)

`zipzi-editor` 当前直接依赖 `zipzi-core`、`zipzi-sdk`、`zipzi-contract` 并在 GPUI 层承载了大量本属 Core 的数学与校验逻辑，同时多个面板演变成巨型多路复用器：
- **业务泄漏**：[path.rs](../../../crates/zipzi-editor/src/authoring/constraints/path.rs#L14)（持有 `FrameEvaluator`、Catmull-Rom 切线与逆骨骼矩阵蒙皮增量）、[constraints.rs](../../../crates/zipzi-editor/src/authoring/constraints.rs#L264)（IK 双骨链顺序与祖先环校验）、[slot_skin.rs](../../../crates/zipzi-editor/src/panels/properties/slot_skin.rs#L77)、[object_deletion.rs](../../../crates/zipzi-editor/src/authoring/object_deletion.rs#L643)（手工 45 分支 `DeletionKind -> ObjectKind`）、[project.rs](../../../crates/zipzi-editor/src/project.rs#L64)（JSON 导入格式嗅探）、Core 侧 [authoring/constraints.rs](../../../crates/zipzi-editor-core/src/authoring/constraints.rs#L201)（IK 默认 `BendPositive` 计算宜下沉至 `zipzi-core`/`zipzi-sdk`）。
- **多合一巨型面板**：
  - [document_panel.rs](../../../crates/zipzi-editor/src/panels/document_panel.rs#L38)（946 行，一个结构体复用 9 个 `PanelKind` 且列表未虚拟化）。
  - [viewports/mod.rs](../../../crates/zipzi-editor/src/viewports/mod.rs#L93)（27 字段）在 [mod.rs](../../../crates/zipzi-editor/src/viewports/mod.rs#L154) 为每个 `AnimationViewport` 无条件创建 `BrushSelectionBar`（12 个无用 GPUI 实体 + 订阅）；[modeling.rs](../../../crates/zipzi-editor/src/viewports/modeling.rs#L217) 的 `modeling_input`（372 行）交织 7 个状态机并重复调用两次 `path_position_input`。
  - [resources.rs](../../../crates/zipzi-editor/src/panels/animation_panel/resources.rs#L240)（634 行 `render_resources` 混装 Motions/Expressions 且未虚拟化）；[mesh_generation.rs](../../../crates/zipzi-editor/src/ui/mesh_generation.rs#L123)（11 项魔法数组下标，且 [L422](../../../crates/zipzi-editor/src/ui/mesh_generation.rs#L422) 全字段解析报错错用 `invalid_alpha` 键）；`authoring/object_deletion` 无决策项时也急切创建 6 个输入控件并线性扫描 `object_index.objects`。

DrawOrder 面板每次绘制都会生成行并读取 `prepared_evaluation()`。传入的 `DocumentState` 通过 `get_or_init` 缓存求值布局，同一快照重复读取会命中该缓存。布局的实际构建次数与面板生成行的开销应分别测量。[DrawOrder 行构造](../../../crates/zipzi-editor/src/panels/document_panel/drawing.rs#L37) · [快照求值缓存](../../../crates/zipzi-core/src/state/evaluation.rs#L105)

**改造步骤。**
1. 将路径约束草稿、约束链校验、Slot 皮肤映射查询、`DeletionKind -> ObjectKind` 转换与导入格式嗅探下沉到 `zipzi-editor-core`。DrawOrder 继续读取快照内的求值布局，先测面板构行开销。若需缓存行数据，明确区分依赖呈现帧的排序与依赖选区、折叠态的行展示。
2. `ViewportSurface` 用 `enum SurfaceMode { Modeling(ModelingState), Animation(AnimationState) }` 隔离模式状态（立刻消除 `AnimationViewport` 的 12 个死实体），将 `modeling_input` 拆为 4 个职责方法与显式 `RefreshPolicy`。
3. 将 `DocumentPanel` 拆出独立的 `KeyformsPanel`、`DrawOrderPanel`、`RelationsPanel`、`SkeletalListPanel`，将 `AnimationPanel` 拆出 `AnimationMotionsPanel`/`AnimationExpressionsPanel` 并接入 `uniform_list`；`MeshGenerationPanel` 改用类型化 `enum MeshField` 描述表并修正报错 i18n 键；简化 `DockWorkspace::toggle` 与 `DeletionDialog` 的懒创建。

**验收。** 分别记录 `PreparedEvaluation::new` 的调用次数和 DrawOrder 构造行的耗时。布局首次就绪后，同一快照上连续重绘两次，布局新增构建数为零。切换呈现帧、选区或折叠分组后，行的顺序、高亮和可见性各自正确。打开 Animation 工作区时不创建 `BrushSelectionBar` 实体。路径约束、IK 创建、对象删除与网格生成的现有 headless UI 用例通过。[DrawOrder 跟随呈现帧用例](../../../crates/zipzi-editor/headless_tests/workspaces.rs#L854)

---

## 第四批：Animation / Timeline、Render 管线与 Tools / Picking 深度重构

### 10. 物理预览共享输入历史、表情冷热缓存对齐与拆解 `AnimationSession`（33 字段）

物理试演按不可变分块共享输入，1,024 次请求均引用同一批输入记录，写端每次最多复制当前块的句柄。测试覆盖跳过中间请求、倒回和再次追赶，并与冷求值对照。同代次表情增删换及非法配方也已覆盖。动画会话现有独立的选区、手动物理模式和帧管线，只保留轻量编辑器状态。Spine 动作测试验证编辑或撤销时，原始预览的播放头留在超出播放时长的导入尾键。[Spine 尾键回归](../../../crates/zipzi-editor-core/tests/cases/timeline/retiming.rs)

**问题 A — 物理预览请求 O(N²) 历史复制**：Properties 手动物理控件与光标物理每次变化都追加到 `PhysicsPreviewSettings.inputs`（每条含拥有所有权的 `String`）。每个 `animation_request()` 克隆整份历史，worker 再比较前缀并二次克隆缓存。[控件入口](../../../crates/zipzi-editor/src/panels/properties/physics/controls.rs#L174) · [输入追加](../../../crates/zipzi-editor-core/src/physics.rs#L174) · [请求构造](../../../crates/zipzi-editor-core/src/animation/playback.rs#L717) · [求值器复用](../../../crates/zipzi-editor-core/src/animation/evaluation.rs#L328)

*已测量*：打开 [pixel-binding.zipzi](../../../fixtures/observe_inspection/projects/pixel-binding.zipzi) 进入手动物理预览，交替写入上下限推进 1,024 次请求，历史长度 1..=1,024 累计复制 **524,800 条记录**；计数分配器在 `animation_request()` 第 32、256、1,024 次分别发生 34、258、1,026 次分配。

**问题 B — 表情求值缓存冷热不一致**：完成帧缓存 `same_pose` 比较完整表情触发序列，但运行中 `MotionPreview` 只在 `preview_generation` 变化时安装新序列。[完成帧判定](../../../crates/zipzi-editor-core/src/animation/provenance.rs#L80) · [运行中预览更新](../../../crates/zipzi-editor-core/src/animation/evaluation.rs#L372)

*已复现*：在空白文档创建表情切到 Result 模式，空序列预热后同代次同时间替换为立即生效触发，热求值器返回 0 个活动表情，冷求值器返回 1 个。[Editor 选取表情](../../../crates/zipzi-editor-core/src/animation/playback.rs#L192)

**问题 C — `AnimationSession` 状态机混杂与 Spine 截断 Bug**：[animation.rs](../../../crates/zipzi-editor-core/src/animation.rs#L62) 的 `AnimationSession`（33 字段）糅合选区、时钟、区间播放、手动/光标物理（直接覆写 `time`/`playing` 并维护第二套 `expressions` 队列）和帧溯源；[animation.rs](../../../crates/zipzi-editor-core/src/animation.rs#L90) 持有整份过时 `DocumentState` 仅为了在 [session.rs](../../../crates/zipzi-editor-core/src/animation/session.rs#L183) diff `hidden_objects()`；[session.rs](../../../crates/zipzi-editor-core/src/animation/session.rs#L261) 的 `reconcile()` 只扫 `clip.tracks` 漏掉 `clip.skeletal`，导致停在 Spine 骨骼尾键时 `edit_time` 被截断；`animation/provenance.rs` 7 个校验函数重复 4 遍相同前置条件。

**改造步骤。**
1. 把物理输入历史改为不可变分块共享结构（每份请求持所属历史与终点索引），求值器同段只消费新增记录、跳帧可追赶，重置/稳定化/分支建新起点（验收同时统计写入端与请求端，避免 `Arc<Vec>` 写入时全量复制）。[重置与稳定化](../../../crates/zipzi-editor-core/src/physics.rs#L101)
2. 运行中 `MotionPreview` 记录实际应用过的表情序列，变化时走 SDK 增量替换接口，无效表情保住上一可用预览。
3. 修复 `reconcile()` 改扫 `clip.all_tracks()`；把 `document_state: DocumentState` 换为轻量 `Arc<EditorState>`；将 `AnimationSession` 拆为 `AnimationSelection` + 互斥 `PlaybackMode::{Timeline(..), ManualPhysics(..)}` 枚举 + `AnimationFramePipeline`（收敛 `provenance.rs` 公共校验）。

**验收。** 1,024 次物理输入不再线性复制旧记录，尾帧、跳帧追赶与回拨重放与冷求值一致；同代次增删换表情冷热求值器一致；Spine 尾键编辑 `reconcile` 不截断时间。[同一时刻连续输入测试](../../../crates/zipzi-editor-core/tests/cases/animation/physics_editing.rs#L818) · [热切换与无效请求测试](../../../crates/zipzi-editor-core/tests/cases/animation/expressions.rs#L5) · [现有冷热对照](../../../crates/zipzi-editor-core/tests/cases/animation/navigation_scrubbing.rs#L135)

---

### 11. 集中管理 `Timeline` 手势状态机与增量 `TimelineProjection` 热路径

指针、数值、表情与列宽调整共用活动交互，标尺定位携带自己的捕获信息。手柄、垂直移动和同时间改值可复用行与未变轨道，正常发布可保留已验证的候选投影。视图按选区版本和标尺文字缓存绘制，展开对象行仍保留可点击的摘要键。回归覆盖两次手柄拖动、表情手势的 Escape 与窗口失焦，以及保存期间释放后继续编辑、拖回原值不增 Undo、外部发布后拒绝旧候选。[时间线候选验收](../../../crates/zipzi-editor-core/tests/cases/timeline/candidates_gestures.rs) · [表情拖动验收](../../../crates/zipzi-editor/headless_tests/ui_performance/animation_pose.rs)

**UI 侧**：[timeline/mod.rs](../../../crates/zipzi-editor/src/panels/timeline/mod.rs#L50)（43 字段）把活动交互分散在 `gesture`、`number_edit`、`expression_edit`、`item_column` 和旁挂 `seek` 中。失焦回调（[mod.rs](../../../crates/zipzi-editor/src/panels/timeline/mod.rs#L219)）仅处理 `Seek`/`Duration`；Escape 与松手判断（[input.rs](../../../crates/zipzi-editor/src/panels/timeline/input.rs#L553)、[L750](../../../crates/zipzi-editor/src/panels/timeline/input.rs#L750)）遗漏 `expression_edit`。[drawing.rs](../../../crates/zipzi-editor/src/panels/timeline/drawing.rs#L980)（1,194 行）每次绘制复制 `TimelineViewState` 中选中的通道、键和事件以构建 `SceneKey` 并重排标尺文字；[curve_settings.rs](../../../crates/zipzi-editor/src/panels/timeline/curve_settings.rs#L122)（1,010 行）硬编码预设索引偏移并混装两套 popover。[片段时长编辑](../../../crates/zipzi-editor/src/panels/timeline/duration.rs) · [播放头定位](../../../crates/zipzi-editor/src/panels/timeline/seek.rs)

**Core 侧**：[timeline/editing.rs](../../../crates/zipzi-editor-core/src/timeline/editing.rs#L1120) 的 `with_value_changes` 漏掉了贝塞尔手柄（`Handle`/`AlignedHandle`）、垂直改值（`MoveKeys` `time_delta == 0`）与同时间 `SetKey`，导致拖拽每帧全量重建 `TimelineProjection`；[curves.rs](../../../crates/zipzi-editor-core/src/timeline/projection/curves.rs#L125) 在轨道循环内重复构造 `TimelineBonePreview::new`；[editing.rs](../../../crates/zipzi-editor-core/src/timeline/editing.rs#L736) 在提交成功或失败且草稿已关闭时清零 `TimelineClipState.generation`，下一次协调会按已发布文档重建投影；[editing.rs](../../../crates/zipzi-editor-core/src/timeline/editing.rs#L98) 每帧用 `format!("{:?}")` 拼字符串比对 target 并无条件克隆整份 `MotionClip`；[timeline/mod.rs](../../../crates/zipzi-editor-core/src/timeline/mod.rs#L471) 以整个文档 `model_generation()` 为键，任意不相关提交都重建时间轴投影；[projection.rs](../../../crates/zipzi-editor-core/src/timeline/projection.rs#L96) 用互斥双 `Option` 混装曲线且 `visible_rows`（[L800](../../../crates/zipzi-editor-core/src/timeline/projection.rs#L800)）对已展开行也重算摘要。

**改造步骤。**
1. UI 侧先由手势声明边缘滚动与失焦策略，再将 4 套活动交互收敛为单一 `Option<TimelineInteraction>` 状态机（结束继续校验捕获 token）；拆出 `CurveSettingsPopover`（预设分组迁到 `MotionEasingPreset::family()`）与 `ExpressionTrackOverlay`；`drawing.rs` 改按轻量 revision 缓存场景与 `ShapedLine`。
2. Core 侧扩展 `with_value_changes` 覆盖贝塞尔手柄、垂直移动与同时间改值，将 `TimelineBonePreview::new` 移出循环；用类型化 `TimelineEditTarget` 与统一 `channel_ids` 表替换 `Debug` 字符串和 3 套 UUID 缓存，加 `clip_mutated` 避免无谓克隆；用 `TimelineTrackData` 枚举统一曲线表示并对齐 `skeletal.rs` 锁检查；拆分 354 行 `prepare_command`（[editing.rs](../../../crates/zipzi-editor-core/src/timeline/editing.rs#L200)）。
3. 提交时保留 SDK 回执的结果。发布成功，且能确认候选的片段内容和投影依赖的文档数据与发布快照一致时，复用候选投影，在 `TimelineClipState` 上记录发布后的 `model_generation()`。拖回原值产生 `Unchanged` 时使用与当前发布快照一致的投影。提交失败且草稿仍活跃时保留候选供继续编辑，草稿已关闭、已取消或来源无法确认时从当前文档恢复投影。[提交分支](../../../crates/zipzi-editor-core/src/timeline/editing.rs#L727) · [无变更回执](../../../crates/zipzi-editor-core/src/timeline_document.rs#L9) · [投影代次](../../../crates/zipzi-editor-core/src/timeline/mod.rs#L471)

**验收。** 保留片段尾部连续移动、播放头边缘滚动、延迟取消用例，失焦与 Escape 同时覆盖 `expression_edit` 和其他手势。贝塞尔手柄连续拖拽两次应逐次更新候选，正常发布后复用符合条件的投影。拖回原值后释放，键值等于基线且 Undo 步数不增。提交失败时分别检查草稿活跃和已关闭两条路径，前者可以继续修改候选，后者从已发布快照读取键值。取消或外部发布后旧候选均不能覆盖更新的投影。[候选与历史](../../../crates/zipzi-editor-core/tests/cases/timeline/candidates_gestures.rs#L213) · [时长拖拽](../../../crates/zipzi-editor/headless_tests/ui_performance/motion_duration.rs) · [标尺定位](../../../crates/zipzi-editor/headless_tests/timeline_navigation.rs) · [延迟取消](../../../crates/zipzi-editor/headless_tests/timeline_regressions.rs)

---

### 12. 画布拾取一次覆盖采样与消除悬停/拖拽热路径分配

候选首选与全量列表共享一次覆盖采样，呈现帧共用网格及离屏查找索引。Modeling 控件复用同一帧求得的骨架，Warp 复用参数表。相同条件下，遮罩样例仍命中 4 个网格并返回 6 个候选，单独采样由 11 次分配降到 10 次，候选查询由 58 次降到 46 次。10,000 顶点网格的一次悬停命中由 10,003 次降到 6 次。

画布右键菜单调用 `CanvasScene::candidates_for`，后者先调 `hit_with_state`（落到网格表面时通过 `selectable_mesh_at` 跑一遍 `mesh_hits`），随后列出重叠候选时再对同一点跑第二遍 `mesh_hits`，每次重算原始 alpha、查找表与遮罩/离屏合成命令。[菜单入口](../../../crates/zipzi-editor/src/viewports/context_menu.rs#L102) · [候选枚举](../../../crates/zipzi-editor-core/src/picking/hit.rs#L532) · [覆盖与合成](../../../crates/zipzi-editor-core/src/picking/alpha.rs#L69)

同时发现两处更高频的热路径浪费：[picking/hit.rs](../../../crates/zipzi-editor-core/src/picking/hit.rs#L279) 在 `distance <= limit` 判距**之前**就构造 `HitTarget::Component` 并 clone `ObjectRef` 的 `String`（密集网格悬停移动每帧上万次堆分配）；[mesh_edit.rs](../../../crates/zipzi-editor-core/src/mesh_edit.rs#L64) 与 [control_edit.rs](../../../crates/zipzi-editor-core/src/control_edit.rs#L892) 拖拽时对每个顶点/控制点做 O(N·M) 线性选区扫描；`CanvasScene::build_from` 重复构造 `parameters` 映射并重复求解 Modeling 骨架姿势。

**可复测的基线。** 打开 [masked-offscreen.zipzi](../../../fixtures/observe_inspection/projects/masked-offscreen.zipzi)，在 512 × 512 的 Modeling 视口呈现首帧。模型坐标 (50, 50) 命中 4 个网格，`Editor::pick_candidates` 返回 6 个候选。单独测 `mesh_hits` 有 11 次分配，完整候选查询有 58 次。

**改造步骤。**
1. 在同一次候选查询内按需生成有序网格命中列表，由首选判定与候选枚举共享（作用域限于同一已呈现帧、同一坐标）；如剩余开销显著，再把 drawable/offscreen ID 查找表共享到不可变帧。
2. 将 `hit_with_state` 的 `add` 改为先检查 `distance <= limit` 再懒构造 `HitTarget`（消除悬停海量 `String` 分配）；在控制点拖拽入口把选中 ID 转为 `HashSet`；在 `CanvasScene::build_from` 中复用已建 `parameter_values`。

**验收。** 普通网格点候选查询最多求一次覆盖；对选中后层网格、透明像素、反相遮罩、隐藏遮罩源和隔离视图逐项对照候选顺序；10,000 顶点网格悬停测试堆分配大幅下降。[重叠选择优先级](../../../crates/zipzi-editor-core/tests/cases/canvas_objects/hit_policy.rs#L6) · [透明与反相遮罩](../../../crates/zipzi-editor-core/tests/cases/canvas_objects/selection.rs#L596) · [隐藏遮罩源](../../../crates/zipzi-editor-core/tests/cases/visibility.rs#L231)

---

### 13. 统一 `zipzi-editor-render` 与预览管线、退场旧 Overlay 并修取消竞态与 Fallback Bug

取走的预览请求仍受取消与文档保留状态约束，平台共用取件、回压、交付与清理循环。三后端共用纹理预备和 LRU，Metal 与 wgpu 关闭文档时保留管线。原生 Overlay 只编译通用图元，GPUI 按图元覆盖组绘制半透明三角形。macOS 的 21 项 Metal Overlay 和 24 项 Editor 原生渲染测试通过，固定像素覆盖 1×、1.5×、2× DPI。2 项 wgpu 读回用例验证切换视口后旧图像像素保持不变。Windows ARM64 下渲染库及测试目标的 Rust 类型检查通过，D3D11 Overlay 与 D3D12 共享纹理的原生运行仍待验收。

本项涵盖渲染与预览链路的 4 类结构问题：
1. **隐藏视口取消与回压重试竞态**：`RequestSender::cancel(viewport)` 只删队列内项；Windows worker 取走请求遇到无可用槽位重新入队时，队列未记录刚取消的视口导致废弃工作继续重排。[隐藏视口](../../../crates/zipzi-editor/src/panel_lifecycle.rs#L121) · [取消与重试规则](../../../crates/zipzi-editor/src/preview.rs#L83) · [Windows 回压处理](../../../crates/zipzi-editor/src/preview/windows.rs#L275)（*已在独立队列实验中复现：发送 → 取走 → 按视口取消 → 回压重入队后仍会取出原请求*）。
2. **三后端场景/纹理缓存与 Worker 漂移 + GPU 瞬态资源抖动**：[metal.rs](../../../crates/zipzi-editor-render/src/metal.rs#L22)、[wgpu.rs](../../../crates/zipzi-editor-render/src/wgpu.rs#L135)、[d3d11_preview.rs](../../../crates/zipzi-editor-render/src/d3d11_preview.rs#L107) 各实现一套纹理缓存与 `ViewportConfig`（仅 Metal 并行预备 mipmap，D3D11 超 128 MiB 清空全部非活跃纹理；[metal.rs](../../../crates/zipzi-editor-render/src/metal.rs#L192) 与 [wgpu.rs](../../../crates/zipzi-editor-render/src/wgpu.rs#L95) 关文档销毁重建整套渲染管线而 [d3d11_preview.rs](../../../crates/zipzi-editor-render/src/d3d11_preview.rs#L62) 仅调 `clear_model()`）；[wgpu_windows.rs](../../../crates/zipzi-editor-render/src/wgpu_windows.rs#L293) 每帧新建 `ID3D12CommandAllocator` + `CommandList`；[wgpu_macos.rs](../../../crates/zipzi-editor-render/src/wgpu_macos.rs#L118) 额外提交空 Metal CommandBuffer 污染 GPU 计时；[preview/metal.rs](../../../crates/zipzi-editor/src/preview/metal.rs#L12) 与 [preview/windows.rs](../../../crates/zipzi-editor/src/preview/windows.rs#L224) 复制整套 Worker 循环，[viewports/painting.rs](../../../crates/zipzi-editor/src/viewports/painting.rs#L4) 两平台封装逻辑漂移，且留有死接口 `preview::init`/`preview::autorelease`。
3. **已无生产调用的旧 Mesh-only Overlay 管线仍在编译**：[overlay.rs](../../../crates/zipzi-editor-render/src/overlay.rs#L13) 与 [overlay_windows.rs](../../../crates/zipzi-editor-render/src/overlay_windows.rs#L14) 仍编译 `edges`/`markers` 管线（Windows 每视口多做 4 次 `D3DCompile` [L93](../../../crates/zipzi-editor-render/src/overlay_windows.rs#L93)，[overlay_data.rs](../../../crates/zipzi-editor-render/src/overlay_data.rs#L6) 112 字节 Uniform 中 80 字节恒为零）；[overlay_windows.rs](../../../crates/zipzi-editor-render/src/overlay_windows.rs#L143) 每次重绘新建/销毁 4x MSAA 纹理、无用 Resolve RTV 与 2 个新 Fence（[L286](../../../crates/zipzi-editor-render/src/overlay_windows.rs#L286)）；`canvas_vertex` 在 Metal/HLSL 间完整重复，图元 tag 用魔法浮点字面量且 `uses_skeletal_shader`（[canvas_overlay.rs](../../../crates/zipzi-editor-render/src/canvas_overlay.rs#L304)）每帧 O(N) 扫描。
4. **GPUI Fallback 真实 Bug 与测试盲区**：[canvas_overlay.rs](../../../crates/zipzi-editor/src/canvas_overlay.rs#L171) 合并 `K::Triangle` 时误比较 `parameters[1]`（第 3 顶点 X 坐标），打碎半透明多边形；[canvas_overlay/tests.rs](../../../crates/zipzi-editor/src/canvas_overlay/tests.rs#L1) 中 7/8 单测测的是已冻结的 [reference.rs](../../../crates/zipzi-editor/src/canvas_overlay/reference.rs#L1) 。原生集成测试仍将旧实现、生产 fallback 和原生绘制结果逐像素比较。迁移时需要保留独立的像素预期。[原生对照](../../../crates/zipzi-editor/tests/native_render/overlay.rs#L823)

   [mesh_edges.rs](../../../crates/zipzi-editor/src/mesh_edges.rs#L1) 约 70% 为历史基准脚手架；[canvas_overlay.rs](../../../crates/zipzi-editor/src/canvas_overlay.rs#L41) 每帧对 `Palette` 做无谓 `RGBA → Hsla → RGBA` 往返。

**改造步骤。**
1. 为 `RequestSender::cancel` 登记队列可识别的视口取消代次，重试时校验拦截已取消的旧请求，保持其他视口 FIFO 与文档关闭纹理回收语义。[队列回归用例](../../../crates/zipzi-editor/src/preview.rs#L237)
2. 在 `zipzi-editor-render` 抽出共享 `scene_cache.rs`（统一三后端 4-worker 并行 mipmap 预备、128 MiB LRU 与 `viewport_config`）；为 `MetalRenderer`/`WgpuRenderer` 补 `clear_model()`；在 `wgpu_windows::Slot` 中等上一笔 GPU 拷贝的 fence 完成且槽位可复用时，再重置并复用 `CommandAllocator`/`CommandList`；令 `SubmittedFrame.command` 可选以移除 `wgpu_macos` 空提交。在 `zipzi-editor` 用共享 `preview.rs` Worker 循环 + 小 `PreviewBackend` trait 收拢两平台循环，统一 `viewports/painting.rs` 视口计算并删死接口 `preview::init`/`autorelease`。
3. 迁移残余 `draw_pass` 测试后退役旧 Mesh-only Overlay 管线与 80 字节死 Uniform；抽出共享 `canvas_vertex.shader` 与类型化 `PrimitiveKind::to_tag()`；在 `WindowsOverlayRenderer` 缓存瞬态 4x MSAA 纹理并去冗余 Resolve RTV。
4. 在修改绘制路径前，用现有三路对照核实半透明图元重叠、控制点边缘和分数 DPI 的预期像素，为正确的合成结果固定采样位置、RGBA 和容差。修复 GPUI fallback 的三角形合批并验证 `IconOutline` 合并后的覆盖顺序，保留 `Palette` 原始 RGBA。让生产 fallback 和原生路径分别对照固定预期，再迁移 `canvas_overlay/tests.rs` 与 `native_render/overlay.rs` 中的旧实现调用，删除 `reference.rs`。把 `mesh_edges.rs` 中仍在用的四边形条带绘制移入 `canvas_overlay`。[现有三路绘制](../../../crates/zipzi-editor/tests/native_render/overlay.rs#L788) · [控制点边缘采样](../../../crates/zipzi-editor/tests/native_render/overlay.rs#L839)

**验收。** 取消与回压交错后不再入队旧视口请求。关闭文档时复用 Metal/wgpu 管线。对半透明套索、骨骼和控制点边缘，在 1×、1.5×、2× DPI 下核对关键像素及容差。macOS 运行 Metal 与 GPUI fallback 原生对照。Windows 分别运行 D3D11 Overlay 和启用 `wgpu-backend` 的共享纹理测试，核对旧帧被持有时像素不变、连续复用槽位不会覆盖已呈现帧、GPU 拷贝进行中关闭预览可正确回收资源。用 wgpu 读回验证跨视口的旧帧像素。[Windows Overlay](../../../crates/zipzi-editor-render/tests/windows_overlay.rs#L59) · [共享纹理复用](../../../crates/zipzi-editor-render/tests/windows_shared_texture.rs#L239) · [在途拷贝与关闭](../../../crates/zipzi-editor-render/tests/windows_shared_texture.rs#L607) · [wgpu 读回](../../../crates/zipzi-editor-render/tests/wgpu_readback.rs#L10) · [UI 性能参考](../../references/ui-performance.md)

---

### 14. 拆解 `Tools`、`ControlEdit`、`ManualMeshSession` 与 `OverlaySnapshot`（含 Warp/Rotation 共享）

视口按统一控制显示规则绘制和拾取，Animation 重复绘制复用悬停结果。Modeling 按当前工具调用骨骼、Glue、选中网格、变形器与画笔的构建步骤。只需显示轮廓的 Warp 直接使用公共轮廓构建器。叠加几何由 `Arc` 持有，绘制缓存只额外检查改变骨骼控件颜色或透明度的反馈。手工网格会话拥有操作工具、来源视图、捕获和视口，单网格和多网格共用拖动、框选与删除路径。控件预览和可编辑性读取共用类型化编辑目标。骨长与 Warp 框架缩放拥有各自的手势类型，画笔、骨骼权重与 Warp 工具分别持有自己的状态。[Modeling 叠加层构建](../../../crates/zipzi-editor-core/src/tools/overlay/modeling.rs)

- **`OverlaySnapshot` 与 `overlay_for_mode`**：[tools/overlay.rs](../../../crates/zipzi-editor-core/src/tools/overlay.rs#L106) 的 `OverlaySnapshot` 含 61 字段混载 GPU 几何、光标状态、DOM 文案和死字段 `rotation_lines`，导致 [CanvasOverlayCache](../../../crates/zipzi-editor-render/src/canvas_overlay.rs#L269) 任何文案/提示变更都触发全量深克隆与重编 DrawList；[overlay_for_mode](../../../crates/zipzi-editor-core/src/tools/overlay.rs#L436) 长达 826 行，在 `BrushSelect`（[L1165](../../../crates/zipzi-editor-core/src/tools/overlay.rs#L1165)）与 `BoneWeights` 中先构造控制柄再事后 `.clear()`；Modeling 与 Animation（[viewport/objects.rs](../../../crates/zipzi-editor-core/src/viewport/objects.rs#L159)）在 Warp/Rotation 轮廓装配上分裂且 Animation 渲染期重跑完整拾取。
- **`ManualMeshSession` `DerefMut` 乒乓**：[manual_mesh/session.rs](../../../crates/zipzi-editor-core/src/tools/manual_mesh/session.rs#L37) 通过 `DerefMut` 伪装成单网格模式，并在 [L350](../../../crates/zipzi-editor-core/src/tools/manual_mesh/session.rs#L350) 与子模式间来回偷取/塞回 `gesture`，单/多网格逻辑重复。
- **`ControlEdit` 与 `ToolController`**：[control_edit.rs](../../../crates/zipzi-editor-core/src/control_edit.rs#L245) 用互斥 `Option`/`bool` 产生 ~15 处 `.unwrap()`/`unreachable!()` 与死代码（[rotation_delta](../../../crates/zipzi-editor-core/src/control_edit.rs#L1047)、[controls.rs](../../../crates/zipzi-editor-core/src/tools/controls.rs#L387) 及 `ControlEdit::preview` 中被绕过的 Mesh 分支）；[describe](../../../crates/zipzi-editor-core/src/control_edit.rs#L338) 与 [prepare](../../../crates/zipzi-editor-core/src/control_edit.rs#L493) 重复实现目标解析并已漂移；[controls.rs](../../../crates/zipzi-editor-core/src/tools/controls.rs#L559) 用 `"BlendShape delta"` 字符串前缀解析目标类型；[tools.rs](../../../crates/zipzi-editor-core/src/tools.rs#L92) 平铺 29 个各工具私有字段。

**改造步骤。**
1. 拆分 `overlay_for_mode` 为模式门控子构建器（消除先建后清），先抽出未选中 Warp 外轮廓再抽出 Rotation 装配供 Modeling 与 Animation 共用（保留各自显示规则与 Modeling 骨形表现），并与 `picking/hit.rs` 共享 `ControlDisplayMode`；随后将 `OverlaySnapshot` 分组为 `Arc<OverlayGeometry>` + `OverlayInteractionFeedback`（让 `CanvasOverlayCache` 凭 `Arc::ptr_eq` 跳过文案变化）并删死字段 `rotation_lines`。
2. 移除 `ManualMeshSession` 的 `Deref`/`DerefMut`，将 `gesture`/`tool`/`source_view`/`edit_viewport` 提升到 Session 层，统一单/多网格拖拽、框选与删除路径。
3. 抽出共享 `resolve_target` 供 `ControlEdit::describe`/`prepare` 共用，用类型化 `enum ControlTarget { Mesh(..), Warp(..), Rotation(..) }` 替代互斥 `Option`/`bool`，删死代码并用类型字段替换 `"BlendShape delta"` 字符串前缀判断；把 `BoneLengthDrag` / `WarpFrameDrag` 从 `ControlGesture`（[controls.rs](../../../crates/zipzi-editor-core/src/tools/controls.rs#L171)）拆为独立手势变体，按工具分组 `ToolController` 字段。

**验收。** 两个工作区核对普通、悬停、选中和隐藏状态的 Warp/Rotation 轮廓、颜色、控制柄与拾取对齐；单/多网格手工编辑、Warp/Rotation/Mesh 拖拽与取消、Undo/Redo 全部通过。[控制轮廓测试](../../../crates/zipzi-editor-core/tests/cases/canvas_objects/overlays_locks.rs) · [绘制顺序测试](../../../crates/zipzi-editor-render/src/canvas_overlay/tests.rs)

---

## 聚焦测试与验收入口

最终 macOS 回归通过 892 项 Editor Core 测试和 886 项 Editor 测试，其中 733 项为 Headless UI。下表命令从仓库根目录运行。原生帧耗时与内存分配使用同一工程和构建配置做前后对照。

| 编号与改动 | 聚焦命令 |
| --- | --- |
| 1. 快照一致与状态索引 | `./tools/test-editor.sh fast r2_external_publication_updates_projection` · `./tools/test-editor.sh fast cancelled_candidates_never_reuse_stale_projection_content` · `./tools/test-editor.sh fast locks::` |
| 2. 文件 I/O 单次结算 | `./tools/test-editor.sh fast runtime::r2_` · `./tools/test-editor.sh fast workspaces::reopen_preserves_dirty_document` |
| 3. 剥离 `ObjectInfo.properties` | `./tools/test-editor.sh fast motion_fields_reuse_the_object_index_through_history` · `./tools/test-editor.sh fast special_content_keeps_typed_forward_reverse` · `./tools/test-editor.sh ui properties::` |
| 4. `CommandId` 穷举与 `benchmark` 隔离 | `./tools/test-editor.sh fast commands::` · `./tools/test-editor.sh ui scene_creation_commands::` · `env -u ZIPZI_DEV_SESSION_DIR cargo check --locked -p zipzi-editor` · `uv run --locked python tools/test_tools.py -p test_parameter_overlay_benchmark.py`。原生报告见表后命令。 |
| 5. 面板刷新与时间线悬停 | `./tools/test-editor.sh ui headless_tests::ui_performance` · `./tools/test-editor.sh ui ui_performance::tree_` · `./tools/test-editor.sh ui headless_tests::timeline::loop_range::` |
| 6. `ParametersPanel` 真虚拟化 | `./tools/test-editor.sh ui parameter_slider_remains_editable_after_scrolling_cached_rows` · `./tools/test-editor.sh ui animation_parameter_slider_presents_each_candidate` |
| 7. `DocumentEffect` 与 `publish_preview` | `./tools/test-editor.sh fast runtime::r6_direct_batches_share_human_refinement_history_and_reject_old_candidates` · `./tools/test-editor.sh fast locks::` · `./tools/test-editor.sh fast visibility::` · `./tools/test-editor.sh ui external_mesh_name_and_motion_key_publish_and_share_undo` · `./tools/test-editor.sh ui animation_hierarchy_visibility_and_locks_update_the_viewport` |
| 8. `PropertyAdapter` 与 Properties 路由 | `./tools/test-editor.sh fast properties::` · `./tools/test-editor.sh ui ui_performance::bone_keyform` · `./tools/test-editor.sh ui object_properties_drag_writes_motion_keys_with_effects_enabled` |
| 9. 收口 UI 业务与拆多合一面板 | `./tools/test-editor.sh ui animation_draw_order_follows_presented_frames_and_only_navigates` · `./tools/test-editor.sh ui ui_performance::constraint_workflow` · `./tools/test-editor.sh ui animation_panels::` · `./tools/test-editor.sh ui mesh_generation::` |
| 10. 物理历史、表情缓存与 `AnimationSession` | `./tools/test-editor.sh fast manual_input` · `./tools/test-editor.sh fast animation::expressions::` · `./tools/test-editor.sh fast completed_pose_cache_does_not_hide_expression_recipe_changes` |
| 11. `Timeline` 手势与增量投影 | `./tools/test-editor.sh fast timeline::` · `./tools/test-editor.sh ui ui_performance::motion_duration` · `./tools/test-editor.sh ui seek_` · `./tools/test-editor.sh ui deferred_deactivation_preserves_a_new_scrub` · `./tools/test-editor.sh ui timeline_expression_drag_previews_and_commits_only_at_zero` |
| 12. 画布拾取与热路径分配 | `./tools/test-editor.sh fast canvas_objects::hit_policy::` · `./tools/test-editor.sh ui overlap_menu_selects_a_candidate` |
| 13. Render 统一、旧管线退场与取消队列 | `./tools/test-editor.sh ui backpressur` · `./tools/test-editor.sh ui switching_dock_tabs_unbinds_hidden_viewports` · `env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-render --lib canvas_overlay`。原生像素和资源生命周期见表后各平台命令。 |
| 14. `Tools`/`ControlEdit`/`OverlaySnapshot` | `./tools/test-editor.sh fast overlay_keeps_control_identity` · `./tools/test-editor.sh fast multi_mesh_edit::` · `env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-render --lib canvas_overlay::tests::ordering_keeps_bones` |

### 第 4 项 · 基准脚本与原生报告

在具备 Metal GPU 的 macOS 上，用默认模型 `models/local/mao/runtime/mao_pro.model3.json` 或通过 `--model` 指定能由参数驱动网格的本地模型。以下命令使用现有脚本约定的 features。每次使用新的输出目录，检查其中的 `run.json`、`results.json` 和每个场景的审计结果。[脚本参数与场景](../../../tools/benchmarks/parameter-overlay-benchmark.py#L138)

```sh
env -u ZIPZI_DEV_SESSION_DIR cargo build --locked --release -p zipzi-editor --features test-support,bench-instrumentation
report_dir=$(mktemp -d target/parameter-overlay-review.XXXXXX)
uv run --locked python tools/benchmarks/parameter-overlay-benchmark.py \
  --binary target/release/zipzi-editor --output "$report_dir" --cases selected --rounds 1
```

### 第 13 项 · 原生像素与 GPU 资源生命周期

以下目标分别有平台或 feature 限制。在指定平台检查实际运行的用例数。wgpu 读回覆盖模型帧像素，Overlay 目标覆盖叠加层绘制与顺序。[macOS 原生入口](../../../crates/zipzi-editor/tests/native_render.rs#L1) · [Windows Overlay 入口](../../../crates/zipzi-editor-render/tests/windows_overlay.rs#L1) · [Windows 共享纹理入口](../../../crates/zipzi-editor-render/tests/windows_shared_texture.rs#L1)

**macOS · Metal 与 GPUI fallback**

```sh
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor --features test-support --test native_render overlay::
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-render --features wgpu-backend --test wgpu_readback
```

**Windows · D3D11 Overlay、D3D12 共享纹理与 wgpu 读回**

```powershell
Remove-Item Env:ZIPZI_DEV_SESSION_DIR -ErrorAction SilentlyContinue
cargo test --locked -p zipzi-editor-render --test windows_overlay
cargo test --locked -p zipzi-editor-render --features wgpu-backend --test windows_shared_texture --test wgpu_readback
```

## 渲染与 SDK 重复实现

以下四项可独立实施。Metal 遮罩和 Core 的两套转发代码适合先合并。SDK 选区需核对调用方的错误与取消语义，多帧纹理准备则需覆盖任务内存与逐帧输出。

### Metal 复用公共遮罩布局

Metal 已调用公共遮罩布局和预算回退算法，沿用 4096 的上限。三项布局策略用例和 macOS Metal/wgpu 像素对照均通过。

`zipzi-render::gpu::MaskViewport` 和 Metal 私有类型中的 `new`、`layout` 两个函数，逐行比较函数体完全相同。公共层还提供空遮罩布局和预算回退循环，wgpu 与 D3D11 已直接使用。Metal 的预算入口少一个设备上限参数，当前策略从 4096 开始。纹理分配、图集和实际字节估算仍由 Metal 后端执行。[公共算法](../../../crates/zipzi-render/src/gpu.rs#L190) · [Metal 副本](../../../crates/zipzi-render-metal/src/native/mask.rs#L85) · [wgpu 入口](../../../crates/zipzi-render-wgpu/src/encoding.rs#L99) · [D3D11 入口](../../../crates/zipzi-render-d3d11/src/renderer.rs#L111)

让 Metal 的编码器直接调用公共预算函数，按现有 4096 上限传参，继续使用后端的预算回调。用公共 `MaskViewport`、`max_dimension()` 和 `EMPTY_MASK_LAYOUT` 替换私有实现。将旋转/剪切后的可见范围、精确密度优先和预算回退三项纯数学测试移到公共层。macOS 另跑 `cargo test --locked -p zipzi-render-wgpu --test parity transparent_filtering_masks_nested_crops_and_all_blends_match_metal`，比较实际像素。[Metal 编码入口](../../../crates/zipzi-render-metal/src/native/encoder.rs#L88) · [已有策略测试](../../../crates/zipzi-render-metal/src/native/mask.rs#L600) · [双后端像素对照](../../../crates/zipzi-render-wgpu/tests/parity.rs#L226)

### Core 的两种文档持有方式共用求值转发

`Arc<T>` 与 `Cow<'_, T>` 的 36 个转发方法已合并。两项 Core 测试确认重定向后的绑定结果一致，且两种持有方式都调用文档的目标索引。

`EvaluationModel` 分别为 `Arc<T>` 和 `Cow<'_, T>` 实现了 36 个方法。两段各 113 行，除 `impl` 声明外逐行相同。动画预览实际将 `Arc<DocumentState>` 传给求值器。其中 BlendShape 绑定查询要委托给底层文档的目标索引，trait 的默认路径会遍历全部绑定。提交 `618721e4` 引入索引时，就曾在两个包装里各补一次相同的转发。[Arc 转发](../../../crates/zipzi-core/src/evaluation/model.rs#L396) · [Cow 转发](../../../crates/zipzi-core/src/evaluation/model.rs#L510) · [文档索引实现](../../../crates/zipzi-core/src/evaluation/model.rs#L295) · [动画预览调用](../../../crates/zipzi-animation/src/motion_preview.rs#L1132)

保留两个公开 trait 实现及其现有泛型约束，在模块内共用一份转发方法。核对已有 36 个方法仍向底层分派，其他方法沿用各自已有的默认行为。用当前的重定向用例对照 Arc 与 Cow 持有的文档，验证绑定从旧目标移到新目标。另用有调用计数的查询确认仍经过目标索引。现有入口为 `cargo test --locked -p zipzi-core --lib blend_binding_index_follows_retargeting_through_evaluation_wrappers`。[重定向回归](../../../crates/zipzi-core/src/state/domain_tests.rs#L283)

### SDK 统一 Mesh/Part 选区，Observe 每次请求只解析一次拓扑目标

SDK 的几何与空间查询共用 Mesh/Part 解析，保留各自的错误和文档顺序。Observe 的真实 GPU 回归确认同一显式选区只解析一次，并用于质量报告和叠加像素，省略与显式空选区也分别通过。调用方取消状态已传入选区、质量和覆盖计算。SDK 135 项与 Observe 40 项单元测试通过。

SDK 的几何查询和空间查询各维护一份 `resolve_mesh_ids_from`。两份都校验目标、沿 Part 父子关系展开、去重，再按文档中的 Mesh 顺序返回，只在错误类型和取消处理上有差异。Observe 带显式拓扑目标、质量报告且绘制拓扑时，同一组选区在渲染入口、质量报告、绘制中各解析一次。质量报告还先为整帧构造逐三角形指标，再丢弃未选网格。这条路径给 SDK 传入的是新的默认取消状态。[几何解析](../../../crates/zipzi-sdk/src/geometry.rs#L211) · [空间解析](../../../crates/zipzi-sdk/src/spatial.rs#L227) · [渲染入口](../../../crates/zipzi-observe/src/gpu.rs#L407) · [质量报告](../../../crates/zipzi-observe/src/quality.rs#L25) · [拓扑绘制](../../../crates/zipzi-observe/src/topology.rs#L408)

先合并 SDK 内部解析，保留公开入口各自的错误码、消息和 Mesh 顺序。Observe 在渲染入口验证并传递同一份选区，以及调用方的取消状态。质量计算保留现有参考拓扑的数据一致性检查，对选中项生成指标。SDK 全帧质量查询继续覆盖全部网格。诊断隔离有独立的 `diagnostics.isolate` 参数，应按它自己的目标解析。[全帧质量计算](../../../crates/zipzi-sdk/src/mesh_quality.rs#L93) · [隔离选区](../../../crates/zipzi-observe/src/diagnostics.rs#L59)

**验收。** 重叠 Mesh/Part、嵌套 Part、空 Part、缺失 ID 和文档顺序分别对照。Observe 区分省略选区（全部）与显式空选区（零个），选一个 Mesh 时仅构造该 Mesh 的指标，连续检查质量结果、叠加像素和取消。记录单次请求解析次数。现有入口为 `cargo test --locked -p zipzi-sdk --lib spatial::tests::` 和 `cargo test --locked -p zipzi-observe --lib selections_union_meshes_and_nested_parts_and_validate_missing_ids`。[空间查询断言](../../../crates/zipzi-sdk/src/spatial.rs#L546) · [Observe 选区断言](../../../crates/zipzi-observe/src/topology.rs#L686)

### Runtime 多帧观察共用已准备的纹理

批量和逐帧观察共用同一纹理准备入口。Runtime 每个任务只准备一次纹理，按帧验证来源和资源描述、生成摘要和 PNG。源 alpha 仅在覆盖报告需要时准备。Observe 41 项与 Runtime 6 项测试通过，覆盖原尺寸、预算缩图、一次准备计数、不同姿势的像素及取消后的预算释放。

`request_observation` 已在任务外按冻结快照规划纹理，任务内也只建一个 GPU Observer。但采样循环每次把一帧装入 `vec![captured]`，用 `max_frames: 1` 进入批量捕获。该调用会核对计划、取资源、按需缩图或提取 alpha，并重新生成纹理报告。Observe 的多输入入口本已用 `Arc` 共享就绪纹理和报告。GPU 上传缓存与这些 CPU 准备步骤有各自的生命周期。[Runtime 逐帧调用](../../../crates/zipzi-runtime/src/runtime/tasks.rs#L507) · [Observe 校验与准备](../../../crates/zipzi-observe/src/lib.rs#L276) · [跨帧共享测试](../../../crates/zipzi-observe/src/preparation/tests.rs#L105)

形变热图（`strain`）需要几何质量指标。Runtime 还用同一个 `needs_quality()` 开启纹理 alpha 提取，而 alpha 仅在请求纹理覆盖报告时参与计算。已有用例覆盖无 alpha 样本的热图计算。准备纹理时按报告需求提取 alpha，按热图或报告需求捕获参考几何。[需求判断](../../../crates/zipzi-observe/src/view.rs#L47) · [覆盖报告](../../../crates/zipzi-observe/src/quality.rs#L41) · [无 alpha 的几何质量测试](../../../crates/zipzi-observe/src/preparation/tests.rs#L202)

从现有批量入口提取一次性的纹理准备步骤，批量调用和 Runtime 逐帧渲染共同使用它。复用范围限定在同一任务的冻结来源、内容、纹理计划与 alpha 需求内。每帧继续独立求值、检查来源与资源描述、计算场景摘要、输出 PNG 后释放帧几何。按已批准的工作区预算持有纹理与当前帧。

**验收。** 扩展现有两帧 Runtime 测试，使用相同纹理和不同姿势，分别覆盖原尺寸和预算缩图。断言每个被引用纹理只准备一次，逐帧核对像素、来源与摘要，首帧输出纹理报告，取消或失败会释放任务持有的资源。当前测试验证首帧报告和结果内存的持有期。准备次数须新增断言。入口为 `cargo test --locked -p zipzi-runtime --features gpu-observation --test observation_estimates observed_texture_plan_matches_render_and_result_retains_its_lease`。[两帧任务与现有断言](../../../crates/zipzi-runtime/tests/observation_estimates.rs#L168)

**2026-12-05 改造前基线。** 在 macOS 的 `20b324fd` 上，Core 包装转发、SDK 空间选区、Observe 选区与共享纹理、无 alpha 的几何质量、Runtime 两帧观察和 Metal/wgpu 像素对照均通过。本次按源码追踪了每帧的纹理准备路径。LLDB 未能暂停测试进程，实际调用次数与耗时仍待插桩记录。
