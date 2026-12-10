# Dragon-Girl 全流程建模与动画实验反馈（Python SDK v4 + Editor）

- **实验日期**：2026-12-09
- **实验目标**：基于编辑器已导入的 `models/local/dragon-girl/character_dragon_spine_idle.psd`（48 个图层，`831×1248`），通过 Python SDK 直连开发版桌面编辑器（`ZIPZI_RUNTIME_PROFILE=dev`），端到端完成自适应网格生成、骨骼搭建、IK 约束、插槽与皮肤、权重蒙皮、截断图层补图外扩、循环 `idle` 动画制作，以及按背景框尺寸导出 60fps MP4。
- **最终产物规模**：1 个 Part（`DragonGirl`）、49 个网格（含新建可形变眼睑帘 `14c_eyelids_curtain`）、140+ 根骨骼（角色躯干/四肢/10 根手指/11 条丝绸发链/6 条裙摆链/2 根眼睑骨/白龙躯干颈首爪雾/13 只 3 骨双翼蝴蝶）、4 组二段 IK 约束、2 个 Slot + 默认 Skin、248 条原生 `spine_bezier` 骨骼/插槽曲线、4 个外扩补图图层，以及 `830×1248 @ 60fps` 无缝循环 H.264 MP4。

---

## 一、正向验证亮点（当前已非常顺手的能力）

1. **事务型 `Draft` + 实时连接编辑器**：批量编辑单步发布、失败自动回滚、`expected` 版本校验清晰；编辑结果即时反映在编辑器视口中，便于“脚本修改 → 编辑器肉眼审片 → 精准微调”的快速迭代。
2. **GPU 离屏观察（`session.observe`）**：`isolate`、`wireframe`、`bones`、`skin_weights` 和自定义 `roi` 覆盖层极其好用，能够高效定位单帧视觉问题（如眨眼隐身、肩部穿帮、头发权重断层、画布边缘截断）。
3. **`SkeletalMotion` 整包提交与原生 Metal 导出**：单次 `CommandPutMotion` 在 ~0.5s 内原子写入 248 条原生三次贝塞尔轨道；`session.render_movie` 走 Metal GPU 约 10s 完成 240 帧 60fps 渲染与 H.264 编码。
4. **离线自省（`zipzi.describe`）**：无需翻阅完整 Rust 源码即可查询大部分命令、结构体与枚举定义。

---

## 二、问题清单与优化建议

### P0（高频阻塞或显著影响制作效率）

#### P0-1：骨骼轨道增量贝塞尔编辑不受支持
- **现象与错误码**：调用 `MotionCurveEditInterpolation` 将骨骼 `ScalarTrack` 设为 `AUTO_SMOOTH` 或 `BEZIER` 时返回 `[UNSUPPORTED_BONE_INTERPOLATION]`；但通过 `CommandCreateMotion` / `CommandPutMotion` 直接写入 `ScalarSegment.spine_bezier` 可完全正常求值与播放。
- **相关代码与计划**：`crates/zipzi-sdk/src/motion_curve/intervals.rs`、`crates/zipzi-sdk/src/motion_curve/skeletal.rs`；关联待实施计划 [bone-bezier-authoring.md](bone-bezier-authoring.md)。
- **本次临时绕行**：放弃增量 `MotionCurveEdit*`，每次调动画均全量重建 240+ 条 `ScalarTrack` 并通过 `CommandPutMotion` 整包覆盖 clip。
- **建议修复**：
  - 按 `bone-bezier-authoring.md` 打通骨骼 `ScalarTrack` 的增量 `BEZIER` 切换、`MotionCurveEditBezierHandle` 与 `MotionCurveEditEasingPreset`。
  - 针对循环动画场景，可考虑增加辅助选项（如循环曲线首尾自动保持 C1 连续切线）。

#### P0-2：`QueryCollection(MESH)` 含完整几何易触发 `RESOURCE_LIMIT`
- **现象与错误码**：对 28 个图层完成自适应网格细分后，执行 `QueryCollection(kind=ObjectKind.MESH, offset=0, limit=64)` 直接失败并报 `[RESOURCE_LIMIT] Response exceeds its result bound`。
- **本次临时绕行**：前期缓存 `scene_dump.json` 中的稳定 ID，后续改为按需 `QueryObjects` 逐个/小批量拉取，或大幅缩减 `limit`。
- **建议修复**：
  - 为 `QueryCollection` 增加轻量摘要/字段裁剪模式（例如 `include_geometry=False` 或专门的 `QueryMeshSummaries`），使“列出图层名称、ID、Part、包围盒、draw_order、enabled”这类高频元信息查询不携带数万个顶点与蒙皮权重。

#### P0-3：复杂立绘缺少“弧长样条权重”与“跨图层权重同步/拷贝”能力
- **现象**：
  - `CommandBindMeshes(MeshBindTargetWeighted)` 默认基于线段距离分配权重，在长发（尤其是 `06d_hair_back_right_mid` 双分叉发束、`15c_hair_bang_center_eye` 双刘海）和丝带上容易出现硬色带或被父骨 `girl_head` 过度抢权，导致摆动偏僵硬。
  - 当两个独立图层在关节处像素重叠时（本次遇到两处典型案例：① `10a_torso_bodice_upper` 与 `12_arm_left_raised` 在抬臂肩腋/上臂处重叠；② `12_arm_left_raised` / `13_arm_right_lower` 与双岛叠层 `17b_hands_grip_overlay` 在手指握柄处重叠），若权重不完全一致，运动时立刻出现平切截面露馅或手指重影。
- **本次临时绕行**：手写投影与高斯弧长权重脚本（对 11 条发链、肩部过渡区、10 根手指分别手算空间权重函数），通过 `CommandSetMeshSkinning` 全量覆盖。
- **建议修复**：
  - 在 `MeshBindTargetWeighted` 中增加面向软体链的权重算法选项（如沿骨骼链弧长的高斯平滑衰减 + 根骨锚定半径）。
  - 新增 `CommandTransferMeshWeights` / 空间权重采样拷贝能力，支持按区域将源网格的骨骼权重同步映射到目标网格（一键解决肩腋重叠、手部握持叠层、多层衣褶同步形变）。

---

### P1（明显增加摩擦、容易引发隐蔽视觉 Bug）

#### P1-1：PSD 导入后默认 `part_id=""` 无法直接建骨
- **现象与错误码**：编辑器直接导入 PSD 后，所有 48 个网格的 `part_id` 为空字符串 `""`，不存在任何 `Part`。直接调用 `CommandCreateBone(part_id=PartId(value=""), ...)` 报 `[MISSING_PART]`。
- **本次临时绕行**：先显式创建 `Part("DragonGirl")`，再分批对全部 48 个网格执行 `CommandPutMesh(replace(m, part_id=part_id))`。
- **建议修复**：PSD 导入时默认创建一个顶层根 `Part`（如以文件名命名）并将导入图层归入其中，或允许根容器直接承载骨架。

#### P1-2：PSD 隐藏图层（`enabled=False`）接入 Slot 后切换“隐身”
- **现象**：`14b_head_face_blink` 在原 PSD 中是关闭可见性的差分图层，导入后 `Mesh.enabled == False`。将其与 `14_head_face_open` 一起映射到 `slot_face` 后，动画切到 `blink` 占位符时整张脸直接消失（露出背后头发），视觉抽检才发现原因。
- **本次临时绕行**：显式执行 `CommandPutMesh(replace(blink_m, enabled=True))`。
- **建议修复**：
  - 当 `RigEditSetSkinMapping` 将 `enabled=False` 的网格加入 Slot 时，给出明确诊断提示，或提供可选参数（如 `enable_mesh=True`）自动启用，因为 Slot 本身已经接管了互斥显隐控制。

#### P1-3：已有轮廓网格二次全量重划分报 `OUTSIDE_TRANSFER_DOMAIN`，且纹理扩图缺乏保留权重的高层流程
- **现象与错误码**：
  - 对已生成的非矩形网格再次调用 `psd_layer_remesh(..., stage="full")` 时，只要新生成的轮廓稍微超出原三角网 UV 覆盖范围，就会报 `[OUTSIDE_TRANSFER_DOMAIN]`；加密网格只能退回原始四边形或改用 `stage="interior"`。
  - 在为 4 个画布边缘截断图层（`02a`、`02b`、`04a`、`11b`）做外扩补图时，必须手动 `replace_image_blob` + 手动根据 `(pad_l, pad_t, pad_r, pad_b)` 换算新世界坐标 `(nx0, ny0)` + `CommandPutMesh` 清空蒙皮 + 重新绑定权重。
- **建议修复**：
  - 梳理并增强 `CommandPadMeshTexture` / `CommandRemesh` 的外扩场景支持：允许传入新像素尺寸与四边 padding 偏移，自动保持原画部分的世界坐标不动、重算 UV、扩展网格轮廓并保留/外推原有骨骼权重。

#### P1-4：半透明雾气/柔边发丝层的自适应网格默认参数易踩坑
- **现象**：对含大量半透明烟雾或细碎渐变边缘的图层（`02b_dragon_coil_lower`、`06d_hair_back_right_mid`、`05_dragon_jaw_lower` 龙口吐息白雾），使用默认 `alpha_threshold=8, wrap=0` 出现两种极端：阈值偏低（3–4）时在噪点微洞上生成 2700–4500 个顶点甚至触发 `[INVALID_MANUAL_MESH] coincident or indistinguishable UV vertices`；阈值偏高（10–28）时直接把龙口吐息白雾和淡烟尾整块裁掉。
- **本次临时绕行**：组合使用极低阈值（`alpha_threshold=1..2`）+ 较大包络关闭半径（`wrap=18..24`）+ `outer_margin=5..8`，才同时实现低顶点（~400 verts）与 100% 保留柔边雾气。
- **建议修复**：
  - 在 `generate_mesh` / 编辑器预设和文档中补充 `soft_alpha` / `mist` 推荐预设，并针对 `coincident or indistinguishable UV vertices` 在生成器内部做兜底去重或平滑收口，避免生成出 SDK 自己拒绝接收的几何。

#### P1-5：循环动画影片导出与奇数画布尺寸衔接
- **现象**：
  - 对 `duration=4.0, fps=30, looping=True` 的 clip 使用 `RenderRangeFullClip(cycles=1)` + `exact_loop=True` 导出 60fps MP4 时，`RenderPlan` 计算为 `source_end_seconds=4.0333s`、`frame_count=242`（包含 30fps 的 1 帧 hold tail），循环播放首尾会有 ~33ms 微停顿；改用 `RenderRangeSeconds(start=0.0, end=4.0)` 时若同时传 `exact_loop=True` 会报 `[INVALID_RENDER_TIME] An exact loop requires a full looping clip`，需传 `exact_loop=False` 才得到严格 240 帧（`4.000s`）。
  - 原 PSD 背景框为奇数宽 `831×1248`，H.264 编码需要偶数尺寸，手动选用 `830×1248` + `RenderFramingCropRoi((-415.5, -624.0, 415.5, 624.0))` 才实现零黑边满屏铺满。
- **建议修复**：
  - 明确区分“带原生尾帧（one-shot / 预览）”与“严格无缝循环单周期 `[0, duration)`（240 帧）”，让 `RenderRangeFullClip` + `exact_loop=True` 直接输出无停顿的严格周期帧数。
  - 在 `plan_render` 中针对奇数尺寸画布提供自动偶数对齐策略或明确建议（如居中 1px `CropRoi`）。

---

### P2（文档、人体工学与周边工具体验）

#### P2-1：骨骼局部坐标轴方向易混淆，缺少世界坐标换算与采样结构示例
- **现象**：垂直骨骼（setup rotation ≈ `+90°`）的局部 `X` 指向世界上方、局部 `Y` 指向世界左侧；在未核对 `world.x_axis` 前直接对 `BoneChannel.Y` 写呼吸曲线导致人物左右横移、蝴蝶沿纵向缩放振翅。此外，`session.samples` 返回的骨骼字典字段名（`world.origin`、`world.x_axis`、`tip` 等）需要实跑打印一次才能确认。
- **建议修复**：
  - 在 Python 客户端文档中给出 `SampleRequest(bones=...)` 返回 JSON 的完整结构样例。
  - 在 `zipzi` 辅助模块/recipes 中提供常用坐标工具（例如从 `Snapshot` 计算所有骨骼世界变换、将世界位移 `(dx, dy)` 投影到父骨局部 `(X, Y)`）。

#### P2-2：个别命令字段名与参数约定容易误猜
- **现象**：
  - `CommandPutBone` 使用 `bone=`（不含 `part_id`），`CommandDissolveBone` 使用 `id=`，`CommandDelete` 不接受 `target=`。
  - `ObservationView.roi` 为 `(min_x, min_y, max_x, max_y)`，但部分开发者/Agent 容易惯性传成 `(x, y, width, height)`。
- **建议修复**：在 `ObservationView.roi` 的 docstring/类型提示中加粗标注 `(min_x, min_y, max_x, max_y)`（或提供具名 `Rect` / `Bounds2D` 类型），进一步降低误传概率。

#### P2-3：`./tools/dev-python` 环境未包含 `Pillow`
- **现象**：`./tools/dev-python` 虚拟环境中没有 `PIL`，而 `uv run --locked python` 环境中有 `PIL`；整个实验期间凡涉及拼图对比、坐标系网格叠加、眼睑贴图裁剪和外扩补图，都必须在两个 Python 入口之间串联执行。
- **建议修复**：在 `dev-python`（或安装 `zipzi[inspection]` 时）默认包含 `Pillow`，让单脚本即可完成“连接编辑器 → 渲染观察图 → 拼图/差分/贴图处理 → 回传编辑”。

---

## 三、校对与修复跟踪清单

- [x] **P0-1** 骨骼 `ScalarTrack` 支持增量切换 `BEZIER` 和编辑手柄。[实施计划](bone-bezier-authoring.md)
- [ ] **P0-1 后续** 骨骼自动平滑和缓动预设，及可选的循环首尾 C1 切线辅助。
- [x] **P0-2** `QueryMeshSummaries` 轻量分页列出图层和基础包围盒。
- [x] **P0-3** `MeshBindTargetWeightedChain` 按链弧长生成高斯权重。使用 `MeshBindingEditTransferWeights` 同步同 Part 内重叠区域的权重。
- [x] **P1-1** PSD 导入创建启用的顶层 `PSD` Part，未分组的图层可在该 Part 内建骨。
- [x] **P1-2** `RigEditSetSkinMapping(enable_mesh=True)` 在建立映射时启用目标网格。
- [x] **P1-3** `CommandRemesh(extend_outline=True)` 可越过旧轮廓重划分。`outpaint_psd_layer` 在同一个 Draft 中重算 UV、替换贴图并保留或外延蒙皮权重。
- [x] **P1-4** Python 和 Editor 提供柔边预设。生成器检查输出 UV 精度并尝试合并无法区分的顶点。
- [x] **P1-5** `exact_loop=True` 按半开周期输出。奇数像素尺寸会收到居中裁切和偶数密度对齐的提示。
- [x] **P2-1 / P2-2 / P2-3** 补全骨骼采样 JSON、坐标换算和 ROI 说明。`dev-python` 安装工作区锁定的 Pillow。
