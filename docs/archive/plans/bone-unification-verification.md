# Bone 统一复验记录

[完整方案](bone-unification.md) · [改造前的调研](live2d-rotation-bones.md) · [验收矩阵](bone-unification.md#验收矩阵)

## 最终结果

第 0–4 批均已提交。13 份固定样本中有 12 份包含旋转变形器，596 个节点全部导入为零长度 Bone。88 根普通骨进入前段骨架，508 根待 Warp 求值后发布世界姿势。Bone 的 16 个属性和 Warp 的 8 个属性可分组、独立采样和重新成组。旧版旋转手柄的长度、参考缩放和角度偏移只在历史文件解码时读取并丢弃。

| 批次 | 提交 | 主要复验 |
| --- | --- | --- |
| 0 | `2dc9943b5` | 冻结输入、层级、可见及隐藏几何与 Metal 像素 |
| 1 | `e91bd3334` | 混合树、能力判定、前段骨架和下游依赖 |
| 2 | `c5a84dad8` | 精确支点、方向继承、类型化输出列 |
| 3 | `99f4cf1e8` | 文档、文件、求值、编辑器、播放与 SDK 同步切换 |
| 4 | `3cc615100` 至 `b9a539b9d` | 共享编辑、换父、驱动、蒙皮、文件往返、交互、性能与宿主 |

### 最后一轮回归

以下汇总只统计表中指定的运行。后文的阶段测试、重跑和额外样本不重复累加。

| Rust 入口 | 通过 | 默认忽略 |
| --- | ---: | ---: |
| Core、Eval、Animation、MOC3、Project、Spine 的单元和集成测试 | 908 | 18 |
| SDK、Observe、Runtime 的单元和集成测试 | 1,026 | 28 |
| Editor Core 与 Editor Render 的单元和集成测试 | 1,153 | 5 |
| Editor 的 `test-support` 界面与单元测试 | 1,113 | 5 |
| Contract | 29 | 0 |
| 独立 Rust 的 `game`、`shared_kernel`、`playback` | 109 | 8 |
| 合计 | 4,338 | 64 |

- 上表没有失败。按完整用例名核对各批的单独运行记录，64 项默认忽略用例均至少通过一次，未重复计入上表。另测 wgpu 后端 26 项、编辑器 wgpu 读回 2 项、Metal 黑角剪贴层 1 项，均通过。
- Python `./tools/test-sdk.sh python` 三组分别通过 315、1、18 项，另测 GPU 观察 30 项。安装版连接测试 172 项、启动与发现 16 项、正式 Editor 宿主 140 项均通过。
- 原生 IPC 和编辑交接通过。Mao、Shirousagi、黑角三份实际模型通过动画验收。Mao 还通过了时间线、SDK 同输入对照和工程往返。
- 在临时副本上用 Python SDK 打开仓库跟踪的全部 25 份 `.zipzi`，其中 v22 有 4 份、v48 有 3 份、v53 有 18 份。逐份另存为 v53 并确认写入持久化，重开后默认输入的完整几何采样无差异。六个支持版本另由[原生兼容测试](../../../crates/zipzi-project/tests/native_compatibility.rs)覆盖。
- 工作区通过 `cargo check --locked --workspace --all-targets`，编辑器另含 `test-support,bench-instrumentation`。包域检查覆盖 23 个 SDK 包和 3 个编辑器包。帧耗时报告 24 项、Python 生成器 18 项通过。
- `git diff --check` 和本次涉及的 544 个 Rust 文件的 `rustfmt --check` 通过。`cargo fmt --all -- --check` 仍报告 18 个未改动文件，已逐文件对照 `1d44ac547`，内容相同。

### 对照范围与限制

- **对改造前的 Zipzi**，4,401 帧求值、6 张 Metal 图像及新旧回导文件在官方 Core 的 468 帧均无差异。原始 MOC3 和经 Zipzi 回导的文件之间仍有最大 0.197420 模型单位的位置差，且两份 Mao 的重复遮罩索引会合并。见[三种独立对照](#三种独立对照)。
- **文件边界**覆盖发布过的 v22、v23、v24、v47、v48 与当前 v53。未发布的旧 v53 布局和旧实验播放包（`.zzr`）需要用原始源文件重建。未改写本机原件。大肥鱼的双链历史原件缺失，复验使用重建双链，详见第 4 批 R。
- **环境**为 macOS arm64。未跑 Windows。屏幕锁定期间无法测原生窗口的输入到显示延迟。实际跑了 Metal 和 wgpu 渲染、无窗口输入及绘制，结果见[交互计时](#交互计时)。统一切换时的成本见[同机性能复测](#同机性能复测)，后续优化见[普通骨链性能优化复测](#普通骨链性能优化复测)。

## 第 0 批 · 改造前基线

基准提交为 `6549b174c`。采集时的 `1d44ac547` 与它在 Core、Eval、MOC3、Project、Rust 播放和渲染的生产代码上相同。平台为 macOS arm64，Rust 1.100.1。私有模型与参考帧只保存在本机。仓库记录[文件摘要](../../../crates/zipzi-moc3/tests/bone_reference/sources.sha256)、[逐帧比较](../../../crates/zipzi-moc3/tests/bone_reference.rs)和[图像比较](../../../crates/zipzi-observe/tests/capture.rs)。

- 13 个裸 MOC3 中有 12 个含 Rotation。596 个节点中 120 个直接位于 Warp 下，508 个有 Warp 祖先，88 个可先求解，7 个无 Part。546 个有参数绑定，其中 115 个为多轴。保留每个节点的文档 ID、runtime ID、父级、Part、轴序及键值。
- 固定 432 帧共 4,138,236 个顶点。另将每条轴的键及区间中点去重，其他轴取默认值，合计 4,401 帧。记录请求值、支点、晶格、隐藏和可见顶点、外观、启用、显隐、绘制与渲染顺序。Haru 的 `B_CORE_09` 在 `ParamBodyUpper = 5` 时与端点均值相差 0.538501。
- Metal 通过 Model3 读入 Haru、Mao、Ren 的贴图和配套文件，各取默认帧及从默认值到最大值的 37.5% 处。冻结各模型同一视口，512 × 512 RGBA8 逐像素比较。改造前重复运行 6 帧差异均为 0。这是 Zipzi 自身的对照，独立 Cubism Core 另计。
- 无本机模型时仍可跑 `transform_tests` 中的跨 Part、镜像、负缩放、零缩放和混合父级用例，以及 `native_compatibility` 中的旧几何层级、`authoring mesh_deform_motion` 中的加权 Warp 局部形变和绑定参考系。

[成本探针](../../../crates/zipzi-rust/examples/bone_cost.rs)使用 release 构建。冷帧包含首次预览准备，排除导入和模型构造。内存为分配器记录的额外请求字节，非进程 RSS。热帧经过 30 帧预热，连续改变根骨角度，共 600 帧。单次记录用于同机复测，不作为跨设备阈值。

| 输入 | 冷帧 μs | 峰值 B | 留存 B | 热帧 P50 ns | P95 ns | 600 帧分配次数 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 128 根普通骨 | 172 | 115786 | 115786 | 1667 | 3833 | 2400 |
| Spine weighted | 46 | 14236 | 14236 | 500 | 542 | 4200 |
| 128 根骨与 33 × 33 点蒙皮 Warp | 183 | 228374 | 209754 | 6375 | 14209 | 2400 |

### 重跑

采集时在第 0 批提交的检出目录运行下列命令，先准备清单中的本地样本。参考目录必须尚未创建。切换代码后复用同一绝对路径，省略两个写入开关。比较时读取同一目录中的映射和逐帧文件，不依赖旧版求值器。

```sh
export ZIPZI_BONE_REFERENCE="$PWD/target/bone-unification-reference"
ZIPZI_RECORD_BONE_REFERENCE=1 cargo test --locked -p zipzi-moc3 --test bone_reference -- --ignored --nocapture
ZIPZI_RECORD_BONE_REFERENCE=1 cargo test --locked -p zipzi-observe --test capture mixed_hierarchy_pixels -- --ignored --nocapture
cargo test --locked -p zipzi-moc3 --test bone_reference -- --ignored --nocapture
cargo test --locked -p zipzi-observe --test capture mixed_hierarchy_pixels -- --ignored --nocapture
cargo run --locked --release -p zipzi-rust --features authoring --example bone_cost
```

## 第 1 批 · 依赖与能力

[几何拓扑](../../../crates/zipzi-eval/src/hierarchy.rs)按有类型的父级构造稳定深度优先顺序。前段只遍历普通骨，局部姿势与世界姿势直接按全局索引写入，省去每帧回拷。用最近 Warp 的索引判定能力。验证乱序交错层级、空前段、反序两万级骨链、类型不匹配、环、未启用的约束与 Skin、间接 Function 输入和零权重引用。首批接入现有骨架。混合文档的接入随第 3 批一起切换。

- `cargo test --locked -p zipzi-eval --lib` 通过 28 项。
- `cargo test --locked -p zipzi-core --test skeletal_rig --test transform_tests` 通过 33 项，默认忽略 1 项。
- `cargo test --locked -p zipzi-rust --features sdk --test game --test shared_kernel --test playback` 通过 110 项，默认忽略 8 项。

## 第 2 批 · 属性列与姿势

[属性列](../../../crates/zipzi-contract/src/function/shape.rs)按实际连接分配。坐标用双精度，镜像取选中序列的首样本，晶格和可选控制器共用几何样本。骨的基准角、镜像、方向继承、缩放单位和 Part 启用策略在求值时生效。第 3 批负责切换文档接线、文件边界和混合层级。

- [采样测试](../../../crates/zipzi-eval/src/shape.rs)覆盖 16 个骨属性、8 个 Warp 属性、五参数三表 21 格、缺列、共享等比缩放、拆列后的键间和范围外、局部外观、增量相消及限幅。
- [表编辑测试](../../../crates/zipzi-core/src/function/shape.rs)检查单列写入复用其他列、3 × 3 插点到 4 × 4、控制器缺失与不兼容的处理、坐标往返和保留原调用的有效域。
- [方向测试](../../../crates/zipzi-eval/src/direction.rs)检查父级镜像、负值与零缩放、非等比、剪切、Warp 局部支点和退化探测。[参考系测试](../../../crates/zipzi-eval/src/skinning.rs)分别走静态、紧凑播放和局部形变路径，核对冻结平面的逆变换与实时父级各应用一次。
- Spine 回归发现版本标签参与了骨架内容哈希。哈希现在按实际编码的版本生成，再写入用户指定的标签。独立播放的四个开发夹具按新逻辑记录从各自输入重新导出。

本批复验通过 Core 单元 179 项、Eval 单元 36 项、Spine 47 项、Project 五个目标 110 项、SDK authoring 582 项、Editor Core 单元和集成 1,096 项、Rust 播放与共享内核 111 项。仅计实际通过的用例，各入口默认忽略的用例未计入。

## 第 3 批 · 文档与求值统一

Bone、Warp、Mesh 都用有类型的几何父级。当前文档的 Deformer 集合只含 Warp。导入的 596 个旋转支点全部成为零长度 Bone。新建骨骼按编辑器默认骨长或用户画出的线段创建。已移除旋转手柄长度、参考缩放、显示偏移的存储和交互，历史值仅由旧版读取器接收。

### 三种独立对照

| 对照 | 输入 | 实测 |
| --- | --- | --- |
| Zipzi 完整求值与第 0 批 | 12 个含旋转支点的文件，固定 432 帧加各轴键和中点，共 4,401 帧 | 支点、Warp 格点、顶点和外观最大差均为 0，启用、显隐、绘制顺序和渲染计划一致 |
| Zipzi Metal 与第 0 批 | Haru、Mao、Ren 各 2 帧，含原贴图、遮罩和颜色 | 6 张 RGBA8 逐字节一致 |
| 官方 Core 与旧导出结果 | 13 份 Model3 各 36 帧，含零骨模型。改造前后都先保存重开原生工程再导出 MOC3 | Core `0x06000001` 比较 468 帧、4,172,364 个顶点。位置、外观最大差为 0。绘制、渲染、显隐、遮罩索引、几何索引和离屏记录一致 |

官方 Core 另测原始 MOC3 与回导文件，量化原有往返误差。这组包含单位换算和坐标轴规范化。最大距离为 0.197420 模型单位，位于 `v3a9_315702_nxss` 所有参数取最大值时的隐藏对象 `heye2_suizhu20` 第 2 号顶点。两份 Mao 的 `ArtMesh174` 第 15 号顶点在同一输入下相差 0.138053。外观最大差为 5.37 × 10⁻⁷。两份 Mao 的 `ArtMesh202` 原始遮罩列表中索引 9 出现两次，现有导入器去重后保留一次。对 `1d44ac547` 运行同一导出流程，逐帧复现了这些差异。

[往返测试](../../../crates/zipzi-moc3/tests/bone_reference.rs)逐项核对裸文件与配套 Model3、原生重开、回导再导入的外部 ID、父级、Part 和参数轴。下列命令将额外的回导文件与输入写到本地构建目录，供[官方 Core 对照](../../../tools/validation/compare_bone_exports.py)使用。已有一份旧导出目录时，可给最后一条命令追加 `--previous <旧导出目录>`，超过阈值时返回非零状态。

```sh
out="$PWD/target/bone-unification"
ZIPZI_BONE_CORE_INPUT="$out/core-input" cargo test --locked -p zipzi-moc3 --test bone_reference model3_native_and_moc3_roundtrip -- --ignored
cmake -S tools/validation/probes -B "$out/probes" -DCMAKE_BUILD_TYPE=Release -DZIPZI_CUBISM_ROOT="$PWD/third_party/CubismSdkForNative-5-r.5"
cmake --build "$out/probes" --target zipzi_document_official_probe
uv run --locked python tools/validation/compare_bone_exports.py "$out/probes/zipzi_document_official_probe" "$out/core-input"
```

### 格式和宿主

- [原生兼容测试](../../../crates/zipzi-project/tests/native_compatibility.rs)覆盖 v22、v23、v24、v47、v48 及当前 v53 的读取、当前格式另存和重开。v47/v48 混合样本验证显示设置缺失、默认和自定义三种情况，已有骨长、导入后的手动骨长、七列姿势和有效域都在重开后核对。当前格式只保留一份布局。
- [播放包](../../../crates/zipzi-rust/README.md)沿用实验包按 schema 校验、从可编辑源重新生成的约定。四个开发包重新生成，变更不复用旧签名。共享内核 42 项通过，覆盖直接骨轨、嵌套动作时钟、限幅、独立表面锚定与绑定平面。SDK 单元 143 项、创作 578 项通过。
- 工作区所有目标检查通过。编辑器界面测试通过 1,104 项，默认忽略 5 项。Editor Core 创作内核 6 项通过，Metal 叠加层 22 项、原生渲染 24 项通过。检查了三种语言下的 Warp 子骨和原形操作。平台为 macOS arm64，未运行 Windows 专用渲染。
- Python Local/Connected 合同测试 311 项，生成器测试 18 项，GPU 观察测试 30 项通过。安装版 Connected 运行两组共 186 项通过。零权重的应用保留来源和诊断，同时不修改姿势。

### 改造前已失败的额外回归项

在单独检出的 `1d44ac547` 与本批使用相同的 debug 测试入口复现。下列六项未计入第 3 批通过数。第 4 批 M 修复三项运行时分配，S 修正另外三项的测试输入和预期，最终均通过。

- `zipzi-project --test function_bindings` 的 `bad_domains_and_dangling_connections_are_rejected_before_sampling` 对未使用曲线等时键的预期与现有稀疏键规则冲突。
- `zipzi-project --test function_costs` 的 `joy`、`smile` 和 `grid_scalar_playback_reuses_the_workspace` 在播放回滚快照和物理状态复制时记录到分配。最后一项新旧均为 45 次、4,024 字节。
- `zipzi-runtime --test attached_upload` 的最大网格测试传入非规范 UV。`--test collections` 的网格摘要响应超出用例设置的 360 字节上限。

## 第 4 批 A · 属性采样与编辑

- 添加联合采样时可直接选择 Bone 和 Warp 的列。属性、时间线和画布用应用、端口和轴样本定位写入。普通成组列可一起插点，画布预览列出受影响的列与格数变化。跨应用共享的布局需要确认，共用一个输出的等比缩放需要明确编辑全部使用者或先拆出一个轴。
- [属性表回归](../../../crates/zipzi-project/tests/function_native/shape_columns.rs)覆盖空白建表、独立扩轴、对齐后重组、移出最后一列、嵌套调用、复制和删除。重开保留晶格、控制器和样本引用。共享布局变更保留有效域，布局或映射不一致时拒绝重组。
- 编辑器核心单元测试 131 项、集成测试 943 项通过，默认忽略 2 项。界面通过 1,106 项，默认忽略 5 项。真实输入覆盖拆列后连续拖动、预览、释放、取消和撤销。Core Function 单元测试 47 项、原生 Function 集成测试 80 项、SDK 单元测试 143 项与创作测试 578 项通过，SDK 默认忽略 24 项。独立 Rust 共享内核 43 项通过。
- Python Local/Connected 313 项、附加检查 1 项、生成器 18 项通过。Python 从函数来源读取绑定标识，按属性写值、拆列、重组和断开均走同一份契约。

## 第 4 批 B · 保持编辑姿势与直接动作

- 骨骼换父命令和属性面板将编辑参数传入统一换父规划。原生骨架保留绑定姿势校验。混合链按支点反解目标 Warp，逐骨核对方向和世界位置，换父后重新求值整个子树。非线性目标只保证冻结的参数输入。折叠、不可逆或直接位移轨需要换单位时拒绝操作，报告目标和冲突轨道。
- [混合换父与 FK 回归](../../../crates/zipzi-sdk/tests/deformer_grouping/bone_parent.rs)覆盖同一晶格两侧的不同切向、按参数移入与移出、角度多圈与镜像、直接轨冲突、连续撤销、带动作位移的晶格和子骨先传的批量写入。反解失败时整批回滚，仍可直接写父空间 UV。受限骨仍不可参与求解器和蒙皮。
- Core 单元测试 175 项、骨架集成 29 项、变换集成 4 项通过，默认忽略 1 项。Spine 骨架 19 项通过、忽略 3 项。SDK 单元 143 项和创作 584 项通过、忽略 24 项。编辑器核心 131 项和集成 943 项通过、忽略 2 项。Python Local/Connected 315 项、附加检查 1 项、生成器 18 项通过。共享列错误校验另有回归，非法值和未经确认的共享写入分别报告。

## 第 4 批 C · 创建与连续反解

- 组织树和变形树下选中 Warp 新建骨骼时，视口中心按当前参数反解为 UV。选择整个 Part 时保留原骨架父级。禁用的骨骼从画布拾取与叠加层移除，局部值仍可查询。
- 反解以按下时的位置计算总位移，使用上次有效 UV 作为下一次迭代的起点。按呈现帧缓存晶格可逆性，覆盖双线性、三角划分、整体镜像与外推区域。反解失败保留上次预览并提示，返回有效位置继续同一草稿，在无效位置释放则取消。
- [真实画布输入](../../../crates/zipzi-editor/headless_tests/ui_performance/bone_keyform.rs)核对候选列、呈现支点、属性控件与刷新次数。创建、骨骼关键形、权重、约束和蒙皮等 117 项界面测试通过。编辑器核心单元 131 项、集成 945 项通过，默认忽略 2 项。Core 单元 177 项、骨架 29 项、变换 4 项通过，默认忽略 1 项。

## 第 4 批 D · 原形记录和恢复

- [原形命令](../../../crates/zipzi-contract/src/document/scene_content.rs)按绑定 ID 记录各组自己的轴样本 ID。在参数页，所有几何列都需命中实际格点。更新和恢复会保留样本之外的键、外观以及已有采样覆盖的 setup 字段。单独给外观打键不触发几何原形的首次自动记录。
- [SDK 用例](../../../crates/zipzi-sdk/tests/scene_content/deformer_original.rs)涵盖不同轴上的高精度 X、Y 和镜像、未采样的角度、外观处于键间的晶格、原形网格密度转换、锁定、缺失和多余地址、撤销和重做。首次集成测试发现工作区阻止在参数页更新原形。改用相同的属性写入权限后，参数页和 Setup 两处均通过。
- SDK 单元 143 项和创作 586 项通过，默认忽略 24 项。Core 单元 177 项、骨架 29 项和变换 4 项通过，默认忽略 1 项。编辑器核心单元 131 项、集成 945 项通过，默认忽略 2 项。界面按 `original` 筛选的 10 项通过。Python Local/Connected 315 项、附加检查 1 项和生成器 18 项通过。

## 第 4 批 E · 父空间与配权

- 首次蒙皮在绑定姿势冻结 Bone 或 Warp 的六分量参考系，保留原几何父级、局部形状和绘制关系。刚性跟随支持跨 Part，也可选受限骨。配权只列出能参与前段求解的骨骼，并提示父级与影响骨可能带来重复运动。
- [混合绑定回归](../../../crates/zipzi-sdk/tests/mesh_deform_motion/bone_parent.rs)从参数 0.25 开始绑定。父骨平移 11，Warp 影响骨平移 7，下游受限骨的子 Mesh 又受另一根骨骼平移 13。四个输入下，晶格增量系数为 18，Mesh 为 31，原生重开保持相同结果。自动、手绘与显式零权重引入受限骨均报告完整路径并保持历史。
- 编辑器真实配权输入 46 项通过，包括仅有受限骨时的工具栏、移出 Warp、撤销和已有刚性父级的绑定提示。编辑器核心单元 131 项、集成 945 项通过，默认忽略 2 项。SDK 单元 143 项、创作 588 项通过，默认忽略 24 项。Python Local/Connected 315 项、附加检查 1 项和生成器 18 项通过。

## 第 4 批 F · 受限提示、约束入口和表面锚点

- 树和属性面板标出最近的 Warp。建链、IK 目标、函数约束、Slider 和插槽选择读取同一骨骼能力。受限骨保留局部姿势编辑和刚性跟随，无法作为求解器输入或输出。
- 独立根骨可以选择 Bone 局部 XY 或 Warp UV 表面，候选沿混合父链排除自引用、求解结果和蒙皮。没有启用表面锚点时收起坐标和方向字段，使受限提示和支点输入可同时显示。
- Eval 单元 37 项、编辑器核心单元 131 项和集成 946 项通过。新增限制提示后，连续拖动测试发现 X 输入框超出属性面板。调整字段显示后，真实界面全组 1,109 项通过。编辑器核心与界面分别默认忽略 2 项和 5 项。

## 第 4 批 G · 反向依赖与间接求解输出

- Picker 对整个移动分支最多执行一次移入 Warp 的依赖检查，覆盖外部插槽与权重。换父命令、完整骨架准备和独立播放包也检查 Slider 的直接轨与函数映射。表面锚点同时排除这些输出骨及其后代。
- [Slider 回归](../../../crates/zipzi-sdk/tests/function_timeline.rs)用零 Mix 和空的显式骨列表，分别让直接轨和嵌套函数写子骨。先建约束再移动祖先、先移动再建约束均拒绝，错误包含约束、动作、输出、骨和 Warp。编辑器覆盖孙骨挂载插槽，祖先改父失败时历史保持不变。
- Eval 37 项、Core 单元 177 项和集成 33 项、SDK 单元 143 项和创作 589 项、编辑器核心单元 131 项和集成 947 项、Spine 骨架 19 项通过。各套件默认忽略合计 30 项。

## 第 4 批 H · 骨骼树与混合复制

- 骨骼树显示连接骨骼的 Warp 路径。没有子骨的 Warp 不占骨骼树行，Slot 附件保持原归属。选中路径中的 Warp 与另外两棵树使用同一套 UV 新建逻辑。投影按共享祖先一次检查环。
- [编辑器复制回归](../../../crates/zipzi-editor-core/tests/cases/object_clipboard.rs)覆盖连续交错的 Bone、Warp 与 Mesh。重叠选择只复制一次。复制骨链包含中间 Warp，不复制附件和无骨分支。复制变形子树包括经过的骨和下游图形。检查复制前后路径、另存重开、撤销与重做。
- 编辑器核心单元 131 项、集成 948 项通过，忽略 2 项。真实界面 1,109 项通过，忽略 5 项。SDK 排序与显示定向回归 13 项通过。

## 第 4 批 I · 混合骨链的编辑命令

- SDK 与编辑器共用骨链复制范围，复制连接骨的 Warp、采样表和内部引用，保留外部影响骨。跨 Part 移动按实际归属处理混合后代，共用的晶格保留原归属。
- 解散中间骨会提升直接子骨、Warp 和 Mesh，并检查直接轨与函数映射。共同祖先仅有平移时可保留相对几何。中间骨有独立运动时，拒绝不能保真的操作并指出受影响的驱动。
- [混合骨链测试](../../../crates/zipzi-sdk/tests/mesh_deform_motion/bone_parent.rs)检查复制后的采样与开放引用、移动和解散前后的几何。Core 单元 177 项和集成 33 项、SDK 单元 143 项和创作 592 项、编辑器核心单元 131 项和集成 948 项、Python 315 项、扩展切换 1 项及生成检查 18 项通过。

## 第 4 批 J · 函数输入与参数关联

- 编辑器以采样表的应用 ID 跟踪转发输出。提取函数后，每张表的采样点只登记一次。拆成两组后，同一坐标有两个来源，选中一行只高亮这行使用的轴和样本。向导也按联合采样函数处理单轴 Bone 和 Warp 表。
- 重新连接函数的参数输入时，同步该调用下普通表的参数映射，保留列、样本、应用及其顺序。[原生往返测试](../../../crates/zipzi-project/tests/function_native/shape_columns.rs)逐项检查两组目标、两张表与参与换接的两个参数的锁定状态，并验证重开后的键间姿势和有效域。
- 原生函数 81 项、编辑器核心单元 132 项和集成 948 项、SDK 单元 143 项和创作 592 项、编辑器界面 1,109 项通过。各套件默认忽略合计 31 项。

## 第 4 批 K · 表面锚点的依赖查询

- SDK、Python 和编辑器的引用图标明表面锚点。参数路径只从源链的普通几何表进入锚点，单独的透明度和增量不会驱动锚点。换父影响报告继续追踪锚定根骨的后代。
- [袖子回归](../../../crates/zipzi-editor-core/tests/cases/timeline/bone_authoring.rs)在 Warp 下增加受限骨，根骨用它的局部坐标锚定并参与蒙皮。另存重开后，SDK 和编辑器均能沿 Warp 和支点找到依赖项，并排除同一个支点的独立透明度轴。
- 编辑器核心单元 132 项和集成 949 项、SDK 单元 143 项和创作 592 项、契约 29 项、Python 315 项、扩展切换 1 项及生成检查 18 项通过。

## 第 4 批 L · 呈现与拾取

- 画布使用建模预览或动画传入的同帧骨架。移除根据参数重新运行整帧求值的分支。仅供渲染的快照缺少相应姿势时不生成编辑手柄。
- [拾取回归](../../../crates/zipzi-editor-core/src/picking/tests.rs)核对 Warp 子骨的呈现支点、反解使用的父晶格和只读帧。拾取 6 项、编辑器核心单元 133 项和集成 949 项通过，默认忽略 2 项。

## 第 4 批 M · 播放事务与热帧

- 解决第 3 批记录的三项既有播放分配失败。复用回滚缓冲区、物理缓存和角色输出，保留被其它读者持有的检查点。预留物理输入数组的容量，覆盖第一个物理子步晚于第一次显示的情况。
- [成本检查](../../../crates/zipzi-project/tests/function_costs.rs)把标量表的零分配断言扩展到连续 120 帧。debug 和 release 均通过 12 项。release 下标量表播放推进的中位数 1.541 μs、P95 1.625 μs，排除绘制。Joy、Smile 连接前后的稳定帧开销一致，均为零次堆分配。
- [回滚检查](../../../crates/zipzi-animation/src/motion_preview.rs)在预热后注入绘制失败。对比参数、物理快照、操作、缓存及两次追踪，再验证继续播放和回跳到缓存的结果。Animation 89 项、Eval 37 项通过。

## 第 4 批 N · 跨宿主属性与动作

- [共享内核回归](../../../crates/zipzi-rust/tests/shared_kernel/property_tables.rs)将普通骨 16 列、Warp 8 列、受限骨 16 列全部拆出，逐帧比较 Core、SDK 快照和解码后的独立包。覆盖双精度格点支点、键间插值、缩放过零、镜像、多圈角度、颜色和范围外禁用。
- 分别替换骨支点和 Warp 透明度的输入轴，叠加位移、旋转、缩放和镜像动作。根据独立期望检查实际输出，防止属性列和骨轨重复应用。共享内核 45 项、独立游戏端 28 项、创作播放 36 项通过，默认忽略共 8 项。
- 在同一台机器运行第 0 批探针时发现普通骨链 P50 上升到 19,375 ns，带权 Spine 为 1,167 ns，带权 Warp 为 21,584 ns。分配次数未增加。第 4 批 P 记录了定位、优化和复测结果。

## 第 4 批 O · 蒙皮与锚点样例

- [样例生成器](../../../crates/zipzi-sdk/examples/post_skin_warp.rs)复用同一个有类型的父级来创建网格与挂点。修复 M4 和 A2 中的骨骼被当成 Warp 查找的问题。新增的样例测试实际创建、保存、重开并播放两份工程。
- 分别运行默认、`--grid`、`--combined` 和 `--anchors`，54 份工程均走通。设置 `ZIPZI_ANCHOR_EXAMPLES` 指向最后一组，运行忽略项 `surface_example_physics_replay`，验证两种父级下的支点和切线锚定。SDK、独立播放和编辑预览的顶点与骨姿势一致，回跳复播通过。

## 第 4 批 P · 骨链热帧对照

- 采样栈中开销最大的部分是逐帧按字符串查找骨骼所属 Part。在准备阶段解析 Part 和有效域的选择槽，播放时只读当前帧的显隐与格点选择。仅在进入 Warp 时取父骨的等比缩放，锚点、预览和独立包使用相同的继承规则。
- [工作区回归](../../../crates/zipzi-core/tests/evaluation_workspace_tests.rs)在同一预览中切换范围内外、临时排除普通表、取消范围限制、隐藏 Part、解除父子关系并回到旧快照。对照完整帧，检查父骨、子骨及下游 Mesh。Core 4 个目标 48 项、Eval 37 项、共享内核 45 项、锚点回放 1 项及分配检查 12 项通过。
- 与第 0 批使用同一个 release 探针。连续 5 次取各指标中位数，包含同时编译测试的负载。普通骨 P50 从本批 N 的 19,375 ns 降到 3,375 ns。与改造前的 1,667 ns 相比仍多 1,708 ns。当前帧还会发布每根骨的 ID、支点、两条轴、显隐和合成外观。热帧分配次数与第 0 批相同，峰值与留存内存增加。

| 输入 | 冷帧 μs | 峰值 B | 留存 B | 热帧 P50 ns | P95 ns | 600 帧分配次数 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 128 根普通骨 | 97 | 194906 | 194906 | 3375 | 3500 | 2400 |
| Spine weighted | 34 | 16124 | 16124 | 542 | 584 | 4200 |
| 128 根骨与 33 × 33 点蒙皮 Warp | 161 | 288882 | 288882 | 7750 | 8792 | 2400 |

## 第 4 批 Q · 原生支点精度

- 旧版原生骨用单精度保存 X、Y，Rotation 支点用双精度。用大肥鱼中的小数验证时发现，直接把旧原生骨的 JSON 数字读成双精度会改变实际支点。v47 和 v48 现在先还原原生骨的单精度值，再拓宽到当前坐标列。当前版和原有双精度支点保留原精度。
- [混合工程回归](../../../crates/zipzi-project/tests/native_compatibility.rs)在 setup 和七列关键形中加入非整数坐标，给方向骨加入高精度支点。旧输入 `-7.83` 按原值 `-7.829999923706055` 读入。比较首尾、键间、显示设置和保存重开后的属性列。原生兼容 19 项及 Project 单元 94 项通过。
- 补跑 Core 的 release 编辑计时。图标和 setup 各 200 次编辑，包含下一帧的 P50 为 3.542、4.625 μs，P95 为 15.833、11.541 μs。此项记录 Core 开销，窗口合成另计。

## 第 4 批 R · 大肥鱼

- 实际 v22 原件 `0730b3b0bdec8a7cd990960491d3bd9e805fa7bbf626efbccc56d07e7ad6e6b9` 打开、保存和重开，99 根方向骨、723 个 Warp、715 个 Mesh。原文件未改动。
- [历史记录](fish-rig-regression.md)中的双链原件 `11a6…fd04` 不在本机。本次使用单链样本 `856e72dd0ad3bcbebaf632f21cbac9d6396e21132569975b8ed7b2365802df38`。从改造前的测试生成器导出历史骨架、几何与关键形，另存原来的 10 份 Warp 权重，在本地生成当前测试工程。双链对照按 16 个中性参考系重建 61 根形变骨和 44 个局部传递约束。以上操作只用于本地夹具，产品不读取另一套开发中 v53 布局。
- [单链生成器](../../../tools/fixtures/fish_single_chain.py)只接受本次重建双链的 SHA-256 `5e00f799ea41d4ffc361079c12b48611b440f32fc0ca37588fc7a9a18b58fe6b`。用有类型父级和普通属性列生成单链，保留 74 根原生骨、99 根零长方向骨及 44 个物理约束。修正驱动时沿用采样轴、样本 ID 和呼吸、倾斜的中性值。
- [实际回放](../../../crates/zipzi-rust/tests/shared_kernel/fish.rs)的 5 项忽略测试通过。每个工程覆盖转头、综合动作和耳朵三组 60 Hz 输入，合计 273 帧、128 个 Mesh、3,908,814 个顶点样本。SDK、编辑预览和独立包逐点一致，光标驱动、回跳和重放通过。
- 单链对改造前单链的最大偏差为 0.00105009，位于 mix 第 33 帧 ArtMesh733 的 25 号顶点。修正驱动后对改造前修正版的最大偏差为 0.00122680，位于 mix 第 23 帧同网格的 102 号顶点。均低于 0.01。两处共同的父链从网格到根依次为 Warp698、Rotation88、Warp697、Rotation87、Warp694、Rotation86、Warp695、Rotation85、Warp696、Rotation84、Rotation89、Rotation90、Rotation22、Rotation92、Warp277、Warp622、Warp338、Warp286、Warp669。名称保留原文件的 runtime ID。
- 当前单链与重建双链逐帧 CSV 完全相同，修正后的单链与双链也完全相同。两次生成的单链与独立从单链样本生成的当前工程逐点一致。复测时令 `ZIPZI_FISH_PROJECT` 指向上述重建双链，按历史记录的命令生成另三份工程，设置四个文件变量后运行 `cargo test --locked --release -p zipzi-rust --features sdk --test shared_kernel fish -- --ignored --test-threads=1`。

## 第 4 批 S · 播放宿主与资源边界

- 本机重新从三份源文件烘焙宿主包。Rin、Rin 立绘和 Bastion 立绘分别有 15、24、22 个动作，资源诊断均为零。[宿主测试](../../../crates/zipzi-rust/tests/game.rs)采样 61 个动作，双轨播放、隐藏推进和恢复结果一致。[空间查询](../../../crates/zipzi-rust/tests/playback.rs)从 Mao 两次导入后重新绑定参数，核对命中区，并验证 Spineboy 的挂件切换、六点命中多边形和事件。
- 第 3 批六处已有失败中，三处播放分配问题在 M 解决。其余三处在本次更新测试输入与预期，生产校验和默认资源上限保持不变。
- 最大矩形网格先检查错误 UV 会被拒绝，再用左上角为原点的贴图 UV 测试 65,536 个顶点的上传、回读和发布。摘要页在 360 字节下可读取一项，两项包含序列字段和有类型贴图引用后会超限。按实际序列化字节数验证双项恰好通过、减少 1 字节后拒绝、同限额完整记录超限。Runtime 两个目标共 9 项通过。
- 函数绑定 17 项通过。补充未调用曲线的边界测试，验证允许同刻的稀疏线性键，拒绝倒序键和零间隔自动平滑键，继续核对共享域及悬空端口。

## 第 4 批 T · Spine 的混合父级和轨道预检

- [严格导出](../../../crates/zipzi-spine/src/export/inspect.rs)沿 Mesh、Bone 和表面锚点回溯 Warp 祖先，覆盖没有直接 Mesh 的参数表。带权 Mesh 的蒙皮后 Bone 父变换在 Spine 中没有对应步骤，预检返回 Mesh、父骨及显式烘焙建议。一个动作中多条镜像、外观和 Warp 轨道分别报告动作、轨道 ID、目标和属性。
- [回归](../../../crates/zipzi-spine/tests/bones.rs)将带权手肘挂到移动的前臂下，显式选择最终姿势烘焙，重新导入后逐一核对 31 帧的 3 个顶点。对照使用无父级 Mesh 的原生播放结果，在模型空间另算父变换。原生播放在第一个更新步激活动作，1 秒处前臂角为 88.5°。Spine 默认测试 49 项通过，5 项需外部样本或运行时。

## 第 4 批 U · MOC3 独立表的联合轴

- [两种父级顺序](../../../crates/zipzi-moc3/tests/moc3_tests.rs)都将 Bone 的 X、X 镜像和 Warp 透明度独立出来，改接第二个参数，改写一个镜像样本，再保存重开原生工程。回导时每个目标合成 3 × 3 表，原文档仍保留各表。用 50 组格点与键间输入校验 Purism 和再导入结果。额外轴收窄有效域时拒绝导出。两个各 300 格的独立列与原始域合并将产生 90,000 格，预检在展开前拒绝。
- [预检](../../../crates/zipzi-core/src/cubism.rs)分别报告非等比、X 剪切与 Y 剪切。不同格点出错时，每种属性指出第一个冲突的参数及取值，避免只报告第一个失败格点。模型导出专项测试 12 项通过。

## 第 4 批 V · 工具、脚本与随机编辑

- [生产规模基准](../../../crates/zipzi-core/benches/production_scale_benchmark.rs)按实际类型保存第 3 层 Bone 父级。实际执行 Core 两个、Project 和 MOC3 各一个 release 基准。五层模型包含 80 个 Mesh、8,000 个顶点和 12,960 个三角形。本轮同时有其他进程在编译，耗时仅作运行检查。
- [随机序列](../../../crates/zipzi-project/tests/sequence_tests.rs)从有普通属性表的 Bone → Warp 开始，父级从整条混合层级抽取。加入骨骼换父、提升子级和非有限属性写入，三个固定种子共 450 步通过。每步检查文件保存重开、引用、求值与回导。
- 修正普通关键形命令的对象列表和多表寻址说明。重新生成 Python 契约与参考文档，生成检查通过。SDK 单元及创作测试 735 项、Editor Core 参数和函数集成 68 项通过。

## 第 4 批 W · 保持子级位置的画布手势

- 设置模式下按住 ⌘（Windows 为 Ctrl）拖已选 Bone 的变换手柄，按整次手势的起始状态补偿子级。修改骨长、点击手柄外和参数关键形编辑沿用原操作。命令在按下时检查静态祖先和锁定状态，再用每次移动的候选姿势验证实际转换。
- [真实输入](../../../crates/zipzi-editor/headless_tests/ui_performance/bone_keyform.rs)连续平移父骨，逐次核对子骨的局部补偿、世界坐标、控件、预览复用及通知范围，单独检查释放、撤销和取消。[混合层级](../../../crates/zipzi-editor-core/tests/cases/canvas_objects/warp_preservation.rs)用旋转环转动父骨 90°，核对 Warp 和 Mesh 位置，锁定 Warp 后按下即拒绝。
- Editor Core 与 Editor Render 共 1,153 项、界面 1,110 项通过。另跑 Metal 叠加层 22 项和原生渲染 24 项通过。

## 第 4 批 X · 保姿操作中的参考系和动作

- [换父和保持子级位置](../../../crates/zipzi-core/src/model_validation/conversion/reparent.rs)共用 Mesh 空间校验。子 Mesh 已有蒙皮参考系、序列帧位置或附件形变时拒绝改写，首次从模型空间绑定仍可建立参考系。需要改变局部轴或从非线性 Warp 烘焙时，逐一核对 Mesh 与 Warp 的动作位移。错误指出对象、动作、属性和轨道。平移保留原位移键。
- [保持子级位置](../../../crates/zipzi-core/src/model_validation/conversion/reparent/keep_children.rs)追溯父链，拒绝会改动基底的直接骨轨和 Warp 位移。父级的直接平移和外观轨道不影响局部轴。新增简中、日文、英文提示。
- 在修复前重现了带权子级通过预检、局部位移在换轴后失真、父级旋转轨道漏检。修复后 [SDK 混合层级专项](../../../crates/zipzi-sdk/tests/mesh_deform_motion/bone_parent.rs) 9 项通过，覆盖拒绝后历史不变、可保留的平移在动作中仍等价、祖先 Warp 位移。Core 与 Project 659 项、编辑器骨骼手势和本地化 16 项通过。

## 第 4 批 Y · 独立动作文件与别名

- 官方 Framework 测试在改造前和第 4 批 X 都重现了同一问题。独立导入一个已有的 `motion3`，当 Part 与参数共用 runtime ID 且文件同时写入两者时，首次导入被创作侧的冲突检查拒绝。Model3 整包导入允许这种源文件。
- [文件导入](../../../crates/zipzi-project/src/motion.rs)保留原曲线顺序，替换时保留原注册 ID，执行与编辑相同的锁校验并清理被移除的编辑对象。交互新增冲突写入仍报 `BINDING_CONFLICT`。对照新建、重导入、锁定拒绝、原生往返和曲线顺序。
- Core 单元 177 项、动作文件 24 项、Model3 和创作格式 20 项通过。另用 `cmake --build target/bone-unification/probes --target zipzi_framework_animation_cpu_probe` 构建本地官方探针，将可执行文件绝对路径传给 `ZIPZI_FRAMEWORK_ANIMATION_PROBE`，运行 `cargo test --locked -p zipzi-project --test motion_tests -- --ignored`。同名参数、重复曲线、真实与虚拟 Part 控制、动作过渡两项通过。

## 第 4 批 Z · 本地模型和官方运行时

- Spine 4.3 的 C# 加载、TypeScript 播放和角色蒙皮等 5 项通过。本机使用 .NET SDK 10.0.401、Node 24.12.0 和仓库配套的 Spine 运行时。SDK `spine_fk::` 的 22 项本地对照通过。风帆角色在旧代码和当前代码上都暴露了测试预期重复翻转 V 坐标的问题。按图集左上角原点和旋转后的矩形重新核算，`qz01` 左下顶点为 (454, 439) / 512。
- [Spine 工程测试](../../../crates/zipzi-project/tests/spine_workflows.rs)的 5 项本地对照包括角色合并顺序、星灯宝的多边界网格、约束和附件播放。另有一份含 436 根骨、230 个 Mesh、21 个约束和 12 段动作的开发工程。改造前版本用原件测试通过。当前用 `ZIPZI_DEMON_SLAYER_PROJECT` 指向按新布局准备的测试副本，核对烘焙、发布和再导入。原件为未发布的旧 v53，摘要 `c1ac6a39692af300a37014c687dc176354955384b1ff02d6da1357335e1c9c43`，不计作历史版本兼容。没有写入用户原件或添加过渡解码器。
- [Mao 循环转换](../../../crates/zipzi-editor-core/tests/cases/transfer_roundtrip/mod.rs)各跑 5 轮。仅原生工程 5 步、仅 Model3 回导 5 步、先 Model3 再原生 10 步。10 个原生步骤均精确重开，相邻步骤行为差异为零，三条路径相对原始输入的最大顶点距离均为 0 px。Model3 回导在资产、函数图、模型设置和场景数据上有字段差异，不能据此声称文档级无损。输入原有 16 项诊断，复验后源文件摘要不变。
- [Metal 画布](../../../crates/zipzi-editor-render/src/metal.rs)直接读取同一份 Mao Model3。两档分辨率分别测 1、16、20、24、32 倍缩放，50 次提交。每次平移返回后的像素完全一致，热帧复用遮罩。按纹理内容及尺寸去重后，260 个资产引用产生 171 次上传，全程没有重复上传。
- 另测大肥鱼 Model3 以默认预算保存重开、角色约束旋转与拾取、黑角 PSD 的 176 个图层和 30 个剪贴层、Mao 属性回访、GPU 动画导出取消重试和分块边界，均通过。

## 换父时列出全部受限引用

- [依赖校验](../../../crates/zipzi-eval/src/hierarchy.rs)按拟议父级重算能力，汇总骨架、未启用的约束和皮肤、间接 Slider 输出、路径控制点、Warp 与 Mesh 蒙皮的受限引用。逐条列出用途、对象 ID、间接动作与输出、骨链和最近的 Warp。同一绑定多次引用一根骨只报一次。多条长链的公共尾部首次完整列出，后续标明汇合骨与阻塞 Warp。
- [SDK 换父测试](../../../crates/zipzi-sdk/tests/mesh_deform_motion/bone_parent.rs)移动共同祖先，两根后代骨分别影响目标 Warp 与下游 Mesh。面板预检和实际操作报告相同的两条路径，文档及历史不变。该组 10 项和 Eval 39 项通过，包含 2,000 根受限骨、未选皮肤和重复 Slider 输出。

## 换父提示中的引用路径

- 编辑器以前将动作坐标冲突替换为通用的翻译提示。现在 Bone、Warp、Mesh 共用从动作到轨道再到目标属性的路径。对受限骨和动作坐标冲突，界面用当前语言显示操作建议，再列出原始路径。直接报错和预检错误保留同样的定位信息。
- [换父界面回归](../../../crates/zipzi-editor/src/panels/sorting/reparent/tests.rs)在同一骨上创建两个插槽，验证两条引用及阻塞 Warp 均保留，失败不增加历史。另测直接和包装后的动作错误。三种语言的目录检查和界面专项共 7 项、SDK 换父与保持子级专项 16 项通过。

## 绑定对象的属性与跨进程编辑

- [属性面板](../../../crates/zipzi-editor/src/properties/editing.rs)分别检查对象和采样目标。绑定 Mesh、Bone、Warp 后仍能在 Setup 下编辑名称、骨长等对象字段。参数页只允许编辑命中且有写权限的形态字段。Warp 控制器还要检查几何列，记录或恢复原形要检查所有相关几何来源。
- [界面测试](../../../crates/zipzi-editor/headless_tests/properties.rs)在参数页和 Setup 之间切换，分别修改网格名称、骨长和 Warp 名称，核对历史只增加一步、全部绑定及样本未变、撤销后原值恢复。
- [原生 IPC](../../../crates/zipzi-editor/acceptance/runtime_ipc.rs)显式进入 Setup。已安装的 Python 客户端在 Warp 下创建 Bone，编辑器检查几何父级、UV 支点、方向继承与求解限制。[交接验收](../../../crates/zipzi-editor/acceptance/runtime_handoff.rs)覆盖外部批量编辑、Metal 图像变化、人工改名、撤销重做、时间线拖动、另一个进程继续编辑、保存重开和播放包导出。两项均通过。
- [观察夹具](../../../fixtures/observe_inspection/build_fixtures.py)保留三份 v22 文件，使用当前 SDK 重建副本。检查 6 个文件摘要，核对新旧两侧的零长支点和 5 组完整几何采样，包含旧文件 UV 原点转换。首次生成、覆盖临时副本和 `--verify` 都通过。

```sh
./tools/dev-python fixtures/observe_inspection/build_fixtures.py --verify
./tools/test-editor.sh ui setup_edits_bound_objects
./tools/test-sdk.sh python-connected
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_CLIENT_PYTHON="$PWD/target/python/connected/venv/bin/python" \
  cargo test --locked -p zipzi-editor --features test-support \
  --test runtime_ipc_acceptance --test runtime_handoff_acceptance
```

## 单独运行的测试

常规回归中默认忽略的 64 项用例按入口核对，下面只统计各用例首次通过的结果。需要的模型、厂商运行时和基线文件留在本机。

| 入口 | 数量 | 验证范围 |
| --- | ---: | --- |
| Eval、Core、Project、MOC3、Spine | 18 | 两条曲线计时、图标与姿势编辑、播放夹具、MOC3 语料与往返、Framework 动作、C# 与 TypeScript/Spine 一致性 |
| SDK、Observe、Runtime | 28 | 22 项 Spine 对照、动作库规划、物理字段、256 骨采集、Metal 对照、分块导出和大型模型保存 |
| Editor Core、Editor Render | 5 | Mao 多轮格式转换、黑角 PSD、角色拾取与旋转、Mao 遮罩缓存 |
| Editor | 5 | 两项 Mao 属性回访、两项导出任务取消与恢复、画布平移计时 |
| Rust 播放 | 8 | 多动作宿主、空间查询、表面锚点和五项大肥鱼回放 |

[函数夹具生成器](../../../crates/zipzi-project/tests/function_playback/record.rs)在新的临时目录输出 615 行。发梢、编辑后发梢和 Joy 共 611 行与仓库逐字节相同。Slider 的 4 行只差 Spine 导入时分配的 5 个 ID，按一一对应关系替换后完全相同。仓库中的期望值未被本次复测覆盖。

[画布计时](../../../crates/zipzi-editor/headless_tests/canvas/pan_gestures.rs)先进入 Setup，提交并接受一帧真实 Metal 图像和几何。静止与平移各预热 10 帧、测量 100 帧，计时结束后核对最终平移与指针输入一致。Mao 的 release 单轮计时中，静止绘制 P50/P95 为 0.275/0.304 ms，平移至绘制为 1.295/1.511 ms，平移事件派发为 0.010/0.017 ms。

```sh
cargo test --locked --release -p zipzi-eval --test curve_semantics -- --ignored --nocapture --test-threads=1
cargo test --locked --release -p zipzi-observe --lib measure_default_capture_on_256_bones -- --ignored --nocapture
cargo test --locked --release -p zipzi-sdk --test authoring -- --ignored \
  library_planning_shares_curves_in_a_large_library physics_field_patch_benchmark --test-threads=1 --nocapture
ZIPZI_RECORD_FUNCTION="$(mktemp -d)/recordings" cargo test --locked -p zipzi-project \
  --test function_playback record_function_fixtures -- --ignored
for workload in idle pan; do
  env -u ZIPZI_DEV_SESSION_DIR ZIPZI_BENCH_MODEL="$PWD/models/local/mao/runtime/mao_pro.model3.json" \
    ZIPZI_BENCH_WORKLOAD="$workload" cargo test --locked --release -p zipzi-editor --features test-support \
    --lib canvas_ui_cpu_benchmark -- --ignored --nocapture
done
```

## 同机性能复测

在同一台 Apple M4、16 GiB、macOS 27.2.1、Rust 1.100.1 上分别构建 `1d44ac547` 和本批的 release 版本。编译完毕后，交替变更新旧版本的执行顺序。下表取各版本 5 轮对应指标的中位数，箭头左为改造前，右为统一后。相同数值只列一次。旧版只加测量代码，产品逻辑保持原样。

### 首帧和热帧

[求值探针](../../../crates/zipzi-rust/examples/bone_cost.rs)的冷帧含准备，热帧预热 30 次后测 600 帧。峰值和留存按额外分配的字节数计算。

| 输入 | 冷帧 μs | 峰值 B | 留存 B | 热帧 P50 ns | 热帧 P95 ns | 600 帧分配次数 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 普通骨链 128 根 | 62 → 70 | 115786 → 194906 | 115786 → 194906 | 1583 → 3375 | 1625 → 3459 | 2400 |
| Spine 加权网格 | 16 → 20 | 14236 → 16124 | 14236 → 16124 | 500 → 583 | 542 → 625 | 4200 |
| 128 根骨与 33 × 33 点蒙皮 Warp | 116 → 149 | 228374 → 288882 | 209754 → 288882 | 6084 → 7541 | 6292 → 8334 | 2400 |

这三组输入的热帧分配次数都与改造前相同。128 根普通骨仍只执行一次前向求解，每帧还要发布全局姿势、显隐与合成外观。该组热帧中位数增加 1.792 μs，留存增加 79,120 B。带蒙皮的 Warp 热帧中位数增加 1.457 μs。分配次数相同不代表每次分配的字节数或求值成本相同。

### 共享播放

按[共享内核的基准](shared-playback-kernel/verification.md#渲染与基准)，用同一份 weighted Spine 输入运行 [model_cost](../../../crates/zipzi-rust/examples/model_cost.rs) 和 [sdk_cost](../../../crates/zipzi-rust/examples/sdk_cost.rs)。每轮测试 0、1、2、100 个动作和 1、16、64、256、1,024 个实例的全部组合。每组预热后切换并采样 60 帧，热帧分配均为零。变更动作目录大小时，已选动作的实例私有字节数不变。释放后分配器计数回到创建实例之前。

| 动作数 | 实例数 | 共享 B | 实例合计 B | 切换并采样 ns/实例 |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 1 | 13292 → 14300 | 5762 → 6394 | 168 → 180 |
| 1 | 1024 | 13292 → 14300 | 5900288 → 6547456 | 181 → 191 |
| 100 | 1 | 299402 → 300410 | 5762 → 6394 | 181 → 195 |
| 100 | 1024 | 299402 → 300410 | 5900288 → 6547456 | 182 → 191 |

1,024 个实例共享 100 个动作时，每个实例多占用 632 B，切换并采样的中位数增加 9 ns。

SDK 每轮预热后改 40 次曲线，先取轮内中位数。每次编辑都检查拓扑、几何和未改动作的复用，对照缓存命中与重新编译、增量与冷编译、双轨跳转与逐帧播放的结果。分配次数的中位数可含半次。缓存命中读数为 0 时，耗时低于计时器分辨率。

| 操作 | μs | 分配次数 | 请求 B |
| --- | ---: | ---: | ---: |
| 冷编译 | 4.208 → 4.354 | 130.5 → 131.5 | 15891 → 16467 |
| 单动作增量编译 | 4.000 → 4.125 | 112.5 → 113.5 | 12567 → 13143 |
| 缓存命中 | 0.041 → 0.000 | 0.0 | 0 |
| 双轨跳转 600 帧 | 314.459 → 317.417 | 6944.0 → 6946.0 | 367668 → 367884 |

```sh
cargo run --locked --release -p zipzi-rust --features authoring --example bone_cost
cargo run --locked --release -p zipzi-rust --features authoring --example model_cost
cargo run --locked --release -p zipzi-rust --features sdk --example sdk_cost
cargo test --locked --release -p zipzi-core --test skeletal_rig measure_bone_display_and_setup_edits -- --ignored --nocapture
```

## 交互计时

[Core 编辑](../../../crates/zipzi-core/tests/skeletal_rig.rs)按每轮预热 20 次、计时 200 次，检查单次仅写入一条 Bone 记录。换图标沿用布局，修改 setup 坐标使布局失效。下表的下一帧包含写入和冻结时间。

| 操作 | 冻结 P50 μs | 冻结 P95 μs | 至下一帧 P50 μs | 至下一帧 P95 μs |
| --- | ---: | ---: | ---: | ---: |
| 换图标 | 1.875 → 1.959 | 1.917 → 2.083 | 3.250 → 3.334 | 3.334 → 3.458 |
| 改局部 X | 3.667 → 3.792 | 3.792 → 4.125 | 4.375 → 4.500 | 4.541 → 4.917 |

[画布拖动](../../../crates/zipzi-editor/headless_tests/ui_performance/bone_keyform.rs)从真实指针入口发出 6 次预热和 120 次移动。每次核对候选、显示位置和属性输入。连续移动期间，EditorView 和属性面板通知、属性投影及下拉选项重建、状态栏重绘的增量均为 0。手势开始、释放、撤销和取消另有断言。输入派发计至界面任务队列排空，绘制还包含投递建模预览和一次无窗口绘制。逐次结果断言在计时区间外。

| 操作 | 派发 P50 μs | 派发 P95 μs | 至绘制 P50 ms | 至绘制 P95 ms |
| --- | ---: | ---: | ---: | ---: |
| 普通骨关键形 | 38.209 → 63.917 | 98.292 → 112.166 | 1.466 → 1.494 | 6.384 → 6.284 |
| Warp 下的 Bone | 51.125 | 107.083 | 1.431 | 5.901 |
| 支点 X、Y 分表 | 157.583 | 284.708 | 1.657 | 5.069 |
| 移动父骨并保持子级 | 109.250 | 171.917 | 1.666 | 4.720 |

仅第一行复用改造前的同一交互。其余三行只报新版数值。[双视口](../../../crates/zipzi-editor/acceptance/runtime_interaction.rs)使用 Mao，每次交替选择一个视口用中键平移画布，检查两个原生 Metal 表面。每轮预热 10 次、测量 60 次。保留当前文档历史，分别测量另一会话空闲和批量提交时的延迟。计时到两个表面都收到当前结果，不包含像素读回和系统窗口合成。

| 操作 | 派发 P50 ms | 派发 P95 ms | 至 Metal 绘制 P50 ms | 至 Metal 绘制 P95 ms |
| --- | ---: | ---: | ---: | ---: |
| 交替平移 | 0.662 → 0.575 | 0.877 → 0.732 | 1.012 → 0.924 | 4.201 → 4.038 |
| 另一会话同时提交 | 0.664 → 0.579 | 0.831 → 0.733 | 1.000 → 0.919 | 4.192 → 4.036 |

普通骨输入派发的中位数增加 25.708 μs，至绘制的中位数增加 0.028 ms。四条路径从派发到绘制的 P95 为 4.720–6.284 ms。双视口的两组中位数均略降。上述结果受任务调度和 GPU 负载影响，只用于同机对照。测试时屏幕锁定，未测系统输入派发和窗口合成后的实际显示延迟。

```sh
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_BONE_DRAG_TIMING=1 \
  cargo test --locked --release -p zipzi-editor --features test-support --lib -- \
  modeling_bone_keyform_moves_keep_owner warp_child_keeps_its_table \
  split_pivot_tables_drag_both primary_setup_drag_preserves_children --test-threads=1 --nocapture
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_TIMELINE_MODEL="$PWD/models/local/mao/runtime/mao_pro.model3.json" \
  ZIPZI_RUNTIME_INTERACTION_SAMPLES=60 ZIPZI_RUNTIME_INTERACTION_OUTPUT="$PWD/target/bone-interaction" \
  cargo test --locked --release -p zipzi-editor --features test-support --test runtime_interaction_acceptance
```

### 实际模型的动画与时间线

另用两个版本各跑一轮 release 验收。Mao、Shirousagi、黑角均通过[动画工作流](../../../crates/zipzi-editor/acceptance/animation.rs)。只有 Mao 带动作，两个版本都对它发出 60 次播放请求，各观测到 59 帧，最大滞后约 33.3 ms。

Mao 的[时间线验收](../../../crates/zipzi-editor/acceptance/timeline.rs)使用 134 条轨，分别测试 779 个键的动作和 34,438 个键的密集版本。每组拖动和跳转各测 32 次。输入到当前 Metal 画面绘制的 P50 如下。两个版本均确认取消后像素恢复、一次拖动一次撤销、SDK 快照与几何一致、保存重开没有变化。

| 动作 | 拖动 ms | 跳转 ms |
| --- | ---: | ---: |
| 原动作 | 8.815 → 8.949 | 16.367 → 16.759 |
| 密集版本 | 9.619 → 9.398 | 17.556 → 17.469 |

```sh
model="$PWD/models/local/mao/runtime/mao_pro.model3.json"
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_ANIMATION_REQUIRE_ASSET=1 ZIPZI_ANIMATION_SAMPLES=60 \
  cargo test --locked --release -p zipzi-editor --features test-support --test animation_acceptance -- \
  "$model" "$PWD/models/local/Shirousagi/Shirousagi.model3.json" "$PWD/models/local/heijiao/heijiao.model3.json"
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_TIMELINE_REQUIRE_ASSET=1 ZIPZI_TIMELINE_MODEL="$model" ZIPZI_TIMELINE_SAMPLES=12 \
  cargo test --locked --release -p zipzi-editor --features test-support --test timeline_acceptance
```

## 普通骨链性能优化复测

### 求值路径

- `0c85c6e35` 让冻结文档与求值器共享只读骨架。没有约束的骨架也共用绑定姿势矩阵。修改局部姿势时仍会刷新相关缓存。
- `140be413c`、`e3b9ac49c` 复用姿势、约束结果和活动标记的缓冲区。所有消费者读完世界矩阵后再交换缓冲区。对无 Warp、全部启用且不依赖 Part 或有效域显隐的骨架，逐帧检查局部外观。只有外观中性时才跳过混合层级遍历，仍向调用方发布完整骨数据。
- `c6804267d`、`31b022f6b` 保留有限值检查和双精度坐标。普通继承且局部基向量未变时复用预计算结果。深度优先遍历中，紧跟父骨的普通子骨直接使用上一次算出的世界矩阵。遇到兄弟、其他根或特殊继承方式时按索引求值。
- `9feca2562`、`560374ae7` 将原始形状、独立运动空间和表面挂点改为有值时才分配。Rust 的 `Bone` 三个可选字段改用 `Arc`，快照共享数据，编辑时按需复制。原生文件格式与 Python 值接口保持不变。`ba944bf29` 用最近 Warp 祖先判定求解阶段，删掉反向索引。纯骨架省去 Warp 祖先表。`3a25740be` 让前向求解与约束直接读取几何图中的父骨索引。

### 同机三版对照

在[同机性能复测](#同机性能复测)的机器上，用同一套 release [求值探针](../../../crates/zipzi-rust/examples/bone_cost.rs)测量改造前 `1d44ac547`、骨骼统一后 `b97dc8568`、本轮优化后 `3a25740be`。旧版沿用各自的建模接口，使用相同的计时和分配计数代码。三版的 6 种执行顺序各跑 3 遍，每版 18 轮。每轮先测冷帧，再预热 30 帧，连续改变根骨角度 600 帧。各列取 18 轮对应指标的中位数。计时包含输入更新、求值、姿势捕获和帧发布，不含导入、建模或绘制。

在仓库根目录复测当前版本可运行 `cargo run --locked --release -p zipzi-rust --features authoring --example bone_cost`。

#### 128 根普通骨

只改变根骨角度时，热帧 P50 比改造前低 15.8%，计入文档与输入的预热后总量少 926 B。连续 600 帧的堆分配从每帧 4 次降到零。

| 指标 | 改造前 | 统一后 | 优化后 | 相对改造前 | 相对统一后 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 冷帧 μs | 60.5 | 72 | 53.5 | −11.6% | −25.7% |
| 热帧 P50 ns | 1,583 | 3,375 | 1,333 | −15.8% | −60.5% |
| 热帧 P95 ns | 1,667 | 3,500 | 1,417 | −15.0% | −59.5% |
| 首帧额外峰值 B | 115,786 | 194,906 | 81,116 | −29.9% | −58.4% |
| 首帧结束留存 B | 115,786 | 194,906 | 81,116 | −29.9% | −58.4% |
| 预热后求值与输出留存 B | 115,802 | 213,866 | 107,244 | −7.4% | −49.9% |
| 文档 B | 141,733 | 194,909 | 143,733 | +1.4% | −26.3% |
| 输入姿势 B | 3,584 | 9,216 | 9,216 | +157.1% | 0.0% |
| 三项合计 B | 261,119 | 417,991 | 260,193 | −0.4% | −37.8% |
| 600 帧堆分配次数 | 2,400 | 2,400 | 0 | −100.0% | −100.0% |
| 600 帧累计申请 B | 6,067,200 | 10,060,800 | 0 | −100.0% | −100.0% |

首帧只填充一侧输出缓冲区。预热后两侧均已填充，600 帧结束时留存量不变。三项合计为合成文档的净分配量、调用方局部姿势数组的容量字节和预热后求值与输出的额外留存。内存按分配器请求的有效字节计，不含栈、分配器开销和进程其他资源。累计申请量单独统计。

在本机上，单个 `Bone` 大小依次为 208、416、216 B。`BoneLocal` 仍为 72 B，保留双精度坐标、反射和外观，改造前为 28 B。每根骨多出的 44 B 使 128 根骨的输入增加 5,632 B。

#### 其他输入

下表依次列出改造前、统一后、优化后。另两组普通骨实验使用相同的计时边界。全骨旋转时，第 `j` 根骨在第 `i` 帧的角度为 `(i + j) % 90` 度。分叉树中第 `i > 0` 根骨的父索引为 `(i - 1) / 2` 向下取整，只改变根骨角度。

| 输入 | 热帧 P50 ns | 热帧 P95 ns | 预热后求值与输出留存 B | 600 帧堆分配次数 |
| --- | ---: | ---: | ---: | ---: |
| 128 根骨全部旋转 | 1,916.5 → 3,625 → 2,292 | 1,959 → 3,750 → 2,375 | 115,802 → 213,866 → 107,244 | 2,400 → 2,400 → 0 |
| 128 根骨分叉树 | 1,292 → 3,042 → 1,375 | 1,458 → 3,229.5 → 1,459 | 115,802 → 213,866 → 107,244 | 2,400 → 2,400 → 0 |
| 带权 Spine | 500 → 542 → 417 | 542 → 584 → 459 | 15,696 → 18,104 → 15,252 | 4,200 → 4,200 → 600 |
| 33 × 33 点蒙皮 Warp | 6,333.5 → 7,520.5 → 6,521 | 6,583.5 → 8,333.5 → 7,021 | 218,870 → 316,942 → 217,488 | 2,400 → 2,400 → 0 |

全骨旋转时需要逐根重算局部基向量。分叉树也有更多子骨无法直接使用上一根骨的世界矩阵。两组的 P50 较统一后分别下降 36.8% 和 54.8%，较改造前仍高 19.6% 和 6.4%。蒙皮 Warp 的 P50 仍高 3.0%。这些结果只代表本机固定输入下的 CPU 求值成本。

### 本轮回归

- 工作区全目标检查和包归属检查通过。最终选定的 Rust 测试通过 1,229 项，默认忽略 38 项。覆盖求值与快照、Spine、SDK 编辑、原生文件兼容、编辑器时间线、动画与播放。Haru、Mao、Ren 各两帧的渲染对照均为零差异。
- 另行启用的两项 [MOC3 对照](../../../crates/zipzi-moc3/tests/bone_reference.rs)通过，覆盖固定样本 4,401 帧以及 Model3、原生项目、MOC3 往返。
- Python 代码生成检查与 18 项生成测试通过。Python 内核测试首轮 315 项中有 1 项 Connected 大网格 PSD 扩图请求超时。使用相同构建产物单独复跑该项通过，Local 同例与原生扩展发布测试也通过。
