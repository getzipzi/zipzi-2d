# zipzi-rust 播放运行时验收记录

2026-12-26 在 Apple M4、macOS 27.2.1、arm64、Rust 1.100.1 上复验。[开发计划](zipzi-rust-playback.md)的 R0 至 R4 已实施。R5 保留全量帧、共享模型、批处理和隐藏推进，C 接口继续作为嵌入示例。下文区分 Rust 回放、Godot 现有桥接库和独立 C 探针的结果。

## 给引擎 SDK 的复现步骤

1. 用 [tests/data](../../../crates/zipzi-rust/tests/data) 中的四份 `.zzr` 和 [replay.json](../../../fixtures/playback/replay.json)。这些测试只读 CPU 数据，使用 `GameModel::from_bytes`，无需纹理或创作工程。要提交绘制时请用完整的烘焙目录和 `GameModel::load`。
2. 每个 case 创建独立的 `model.timeline()`。若 motion 非空，在 0 秒用 `Activation::immediate` 在第 0 轨调度该名称的动作。按 inputs 的顺序用参数的来源 ID 绑定并写入。时间单位为秒。
3. 按 steps 顺序逐次调用 `advance_to`，保留重复和倒退的时间。按顺序比较本次 `events()` 与顶层 events 字典中的完整记录，包括播放序号、轨道、圈次和原始载荷。首次调度跳过零时刻，SDK 无需补发。重复显示和回退时交付为空。
4. 在同次成功求值上按内部 ID 读取参数，比较模型空间挂点位置、逆时针角度和 `hits_at` 的有序 ID。坐标和角度用绝对误差 0.00001，离散值、事件与顺序精确比较。参考实现是 [portable_engine_replay](../../../crates/zipzi-rust/tests/game.rs)。

`reach` 在 0 秒激活后依次前进到 0.6、0.6、0.2、0.6 秒，新增 tap 次数为 1、0、0、1。两次有效载荷均为 0.5 秒、-3、override。`weighted` 的同刻整数依次为 1、2。`spatial` 的挂点由 (0, 2)、110° 变为 (√2, √2)、65°。`catalog` 在没有动作和可见绘制时仍能写入 0.75，并命中两个空名区域。

## R0 至 R4 的复验结果

| 阶段 | 用例和结果 |
| --- | --- |
| R0 | [inventory](../../../crates/zipzi-rust/examples/inventory.rs) 按动作语义选择参考路径。每个动作取 61 个正序样本，再逆序取关键边界及相邻浮点。矩阵和离散字段精确相等，顶点每轴绝对误差严格小于 0.001。 |
| R1 | 纯游戏构建只依赖工作区的 Contract、Eval 和派生宏。验证了空名称、重名、跨模型和过期绑定。model3 的重复声明按来源顺序指向共享表情资源，原生保存重开和 v2 烘焙回读一致。 |
| R2 | 双轨重复动作、替换、暂停、取消、变速、多圈和零时长用例通过。生命周期与动作事件分别保存，取消求值后旧帧和旧批次仍可读。跳转及恢复不派发历史副作用。 |
| R3 | 加权多边形与 IK 后的 Point、负缩放、换肤、空附件、透明网格、精确三角形、隐藏后重现和实例隔离通过。命中只承诺模型几何，不含像素与遮挡。 |
| R4 | 排队与过渡、事件和附件阈值、表情淡化与释放、部件覆盖及释放通过。0.3 到 0.5 秒的窗口在第 12 帧仍取末键，下一次推进才换圈。共享内核另覆盖手动输入、眨眼、口型、物理及约束。Mao 和宿主 Live2D 源文件均未声明 UserData，本轮未新增模型注释查询。 |

### 参考路径与误差

`demon_slayer_2k` 的 Idle_Master、Idle_Dramatic 原来都在 0 秒的网格 174、顶点 0 出现差异。两项都有嵌套 Function 调用。直接骨骼采样漏掉了子动作对几何的贡献。改为在预览端和包端同刻调度，关闭两端的动作淡化，并保留原容差。完整 SDK 构建还比较工程和包的帧摘要。

| 输入 | 动作数 | 矩阵最大绝对误差 | 已绘制顶点单轴最大绝对误差 |
| --- | ---: | ---: | ---: |
| reach | 1 | 0 | 0 |
| weighted | 2 | 0 | 0 |
| spatial | 1 | 0 | 无绘制，单独断言控制几何 |
| 本地 demon_slayer_2k | 12 | 0 | 0 |

[上轮清单中的旧字段与非法权重](shared-playback-kernel/acceptance.md)仍归入导入失败。此次没有重跑整批历史清单。测试用的本地工程和商业素材均未纳入仓库。

### 导入和格式边界

- 实验性 `model.zzr` 使用 v2，校验版本及记录签名。旧包需由匹配的旧运行时读取。使用 `zipzi-bake` 写入新目录，完整回读并验证纹理后再切换宿主。原生 `.zipzi` 的读写格式未改动。
- `hit_areas()` 的 None 表示未提供，Some([]) 表示明确为空。保留未解析的目标和区域 ID，使用 `hit_issues()` 查询。格式错误、导入不支持和烘焙失败通过导入器或构建错误返回。控制附件和注册网格分开报告能力。
- `expression_registrations()` 保留每次注册的 ID，`asset` 索引 `expressions()`。同名同文件的重复声明按首次声明的序号和原名还原导入时的资源 ID。重命名、另一资源复用旧名、保存重开和重新烘焙均保留原注册顺序。来源记录缺失的旧工程无法还原已合并的次数。原生导入仍拒绝同名指向不同文件的冲突。
- `zipzi-bake` 在烘焙前将导入诊断写入标准错误。model3 引用的动作或物理文件缺失时，逐条输出诊断码与文件名，沿用导入器的非致命处理，继续导出已加载的资源。
- 重新导入 Mao 两次，按 ParamEyeLOpen 重新绑定，均得到空名的 HitAreaHead、HitAreaBody。Spineboy 的 head-bb 初始为空，选择 head 并推进 walk 至 0.6 秒后得到六点多边形和事件。

### 首个宿主

从三份本地源模型生成新包并回读。按每个动作时长的 40% 采样全部 61 个动作。双轨用固定种子 23、各 0.75 权重，在 0.25 秒保存，到 0.6 秒比较连续播放与恢复后隐藏推进再显示的矩阵及顶点，结果相等。

| 包目录 | 格式 | 动作 | 补充验证 |
| --- | --- | ---: | --- |
| rin | Spine | 15 | 战斗角色、攻击与受击 |
| rin-portrait | Live2D | 24 | 14 条表情注册、7 个名称，e_kaixin 名称查找返回歧义，ParamEyeLOpen 写入 0.4 后释放 |
| bastion-portrait | Spine | 22 | 第二个半身像 |

Godot 4.7.2 Mono 在隔离副本中加载重建的原生桥接库，执行 `--headless --quit-after 5 -- --verify-zipzi --verify-preview`。五组取样及倒带均通过。绘制项依次为 45、176、64、46、45，主半身像有两组遮罩。战斗预览检查通过，涵盖 36 张卡牌、8 个场景和 4 个目标。原工程、旧包和使用中的配置均保留。

该桥接库使用 `Instance::sample`。本次验证覆盖现有宿主读取新包和定点显示的能力。时间线事件、参数和空间查询通过 Rust 回放验收。Godot 脚本分发、Unity 接入及 GPU 纹理、提交耗时、显存数据留给各宿主验证。

## R5 性能与接口决策

**本轮保留全量输出。** 以 16 个 rin-portrait 为例，C 调用的求值中位数为 2.668 ms，复制 XY 为 0.019 ms，约占求值耗时的 0.72%。Mao 的时间线平均每批申请约 2 MB 内存。优先排查求值分配，并在宿主侧单独测量上传及绘制，再决定是否需要逐通道变化标记。当前未加入增量提交。

**暂不发布公共 C ABI。** [host.h](../../../crates/zipzi-rust/hosts/host.h) 只验证 CPU 取样和 XY 复制，要求配套构建。句柄由创建线程持有和释放，actor 保留模型，缓冲区地址有效至释放。负返回值分别表示无效句柄、预算或容量不足、非法输入、捕获到 panic。独立 [C 测试](../../../crates/zipzi-rust/hosts/smoke.c) 验证模型版本不匹配、跨线程访问、小缓冲区、重复读取、释放模型后继续采样及重复释放。公共 ABI 版本协商与能力发现需等两个引擎明确共享的调用和数据寿命后再定。

### 测量方法

采用 release 构建、单线程顺序执行，共享一个模型，每个实例选择首个动作。以 60 Hz 依次推进第 1 至 48 帧，预热一轮，再测五轮，共 240 个样本。每轮开头回到第 1 帧。以下耗时为**整批微秒，P50 / P95**。分配为每批平均请求次数 / 字节，不表示常驻内存。Rust 探针含分配计数开销，C 侧另起进程计时。不同探针不可直接相减推算调用开销。

| 模型 | 实例 | Instance | 分配 | Timeline | 分配 |
| --- | ---: | ---: | ---: | ---: | ---: |
| weighted | 1 | 0.25 / 0.25 | 0.0 / 0 | 0.79 / 0.88 | 17.0 / 2,058 |
| weighted | 16 | 2.92 / 3.04 | 0.0 / 0 | 9.92 / 10.08 | 271.7 / 32,935 |
| spineboy | 1 | 3.21 / 3.29 | 0.0 / 0 | 3.92 / 4.96 | 21.9 / 8,096 |
| spineboy | 16 | 54.42 / 63.00 | 0.0 / 0 | 66.21 / 73.25 | 350.7 / 129,535 |
| mao | 1 | 94.88 / 116.71 | 542.0 / 56,488 | 117.79 / 149.67 | 1585.4 / 127,335 |
| mao | 16 | 1614.62 / 2004.46 | 8672.3 / 903,809 | 1982.33 / 2386.29 | 25366.7 / 2,037,367 |
| rin | 1 | 16.83 / 29.29 | 0.0 / 0 | 17.58 / 20.17 | 20.0 / 2,893 |
| rin | 16 | 263.00 / 329.12 | 0.0 / 0 | 266.21 / 298.29 | 319.3 / 46,281 |
| rin-portrait | 1 | 163.46 / 180.96 | 16.0 / 25,840 | 163.58 / 179.08 | 36.0 / 29,888 |
| rin-portrait | 16 | 2758.25 / 3162.33 | 256.0 / 413,440 | 2796.00 / 3220.12 | 575.3 / 478,216 |
| bastion-portrait | 1 | 18.79 / 21.42 | 0.0 / 0 | 19.33 / 23.21 | 20.0 / 6,468 |
| bastion-portrait | 16 | 288.58 / 323.58 | 0.0 / 0 | 300.46 / 323.46 | 319.3 / 103,481 |

姿态快照在最后一帧重复复制并释放。C 测试先推进全批，再逐实例复制到同一块预分配的 8 MiB 缓冲区。最后一列为平均每批输出字节。

| 模型 | 实例 | pose 复制 | 分配 | C 调用求值 | C 复制 XY | XY 字节 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| weighted | 1 | 0.08 / 0.08 | 3.0 / 116 | 0.17 / 0.21 | 0.04 / 0.04 | 24 |
| weighted | 16 | 1.08 / 1.12 | 48.0 / 1,856 | 3.17 / 3.33 | 0.25 / 0.25 | 384 |
| spineboy | 1 | 0.62 / 0.67 | 3.0 / 4,052 | 3.33 / 3.58 | 0.04 / 0.08 | 2,240 |
| spineboy | 16 | 10.21 / 12.71 | 48.0 / 64,832 | 54.42 / 68.88 | 1.08 / 1.17 | 35,840 |
| mao | 1 | 7.71 / 8.33 | 8.0 / 1,360 | 96.54 / 129.83 | 0.58 / 0.71 | 48,096 |
| mao | 16 | 127.33 / 161.12 | 128.0 / 21,760 | 1563.42 / 2331.29 | 17.71 / 42.42 | 769,536 |
| rin | 1 | 1.79 / 1.88 | 3.0 / 9,492 | 17.33 / 38.58 | 0.12 / 0.29 | 7,208 |
| rin | 16 | 29.83 / 37.29 | 48.0 / 151,872 | 267.33 / 596.58 | 2.25 / 5.12 | 115,328 |
| rin-portrait | 1 | 11.58 / 17.08 | 2.0 / 1,204 | 160.96 / 198.29 | 0.62 / 0.75 | 57,302 |
| rin-portrait | 16 | 189.88 / 238.25 | 32.0 / 19,264 | 2668.25 / 3099.71 | 19.12 / 45.46 | 916,837 |
| bastion-portrait | 1 | 3.12 / 3.83 | 3.0 / 14,708 | 19.67 / 23.00 | 0.17 / 0.25 | 14,512 |
| bastion-portrait | 16 | 54.42 / 58.58 | 48.0 / 235,328 | 288.54 / 347.21 | 4.38 / 5.96 | 232,192 |

[隐藏推进对照](../../../crates/zipzi-rust/examples/visibility.rs)对每份模型运行两条相同时间线，共 600 帧。每 15 帧交替调度两轨，隐藏 23 帧后显示一帧。逐帧比较动作事件和生命周期，25 次重现均比较矩阵、顶点、绘制顺序、纹理、UV、索引和外观。

| 模型 | 全程显示 | 隐藏 | 再显示 | 动作事件数 |
| --- | ---: | ---: | ---: | ---: |
| weighted | 2.96 / 3.96 | 2.75 / 3.67 | 3.00 / 3.33 | 38 |
| spineboy | 8.17 / 24.46 | 6.62 / 15.42 | 8.62 / 29.71 | 6 |
| mao | 128.21 / 190.42 | 74.46 / 130.96 | 140.83 / 207.33 | 0 |
| rin | 45.38 / 66.33 | 39.46 / 59.42 | 44.33 / 56.54 | 0 |
| rin-portrait | 175.17 / 237.92 | 39.21 / 59.21 | 179.12 / 218.46 | 0 |
| bastion-portrait | 18.96 / 36.67 | 12.46 / 26.92 | 19.38 / 34.67 | 0 |

## 复验命令

评审修复后，[开发计划中的三条命令](zipzi-rust-playback.md#5-运行时验收)分别通过 28、36、120 项。各组有重合。完整构建包含由 sdk 开关控制的 `physics_timeline_restores_skin_layers_and_pending_delivery_after_cancellation`。默认忽略的 8 项里，下方两项本地测试另跑通过，其余 6 项是独立的鱼模型和锚点示例。

新增的 7 个游戏运行时用例覆盖非整帧启动时的末键和中途事件、1.5 倍速边界及其相邻浮点值、第三圈衔接、交接前后同刻取消和排队期间暂停。新增的 3 个创作端用例覆盖表情重命名后复用原名、不同淡化时长的表情过渡连续性和缺失文件诊断。清单扫描排除 SDK 回放说明文件 `replay.json`，仓库的 10 个模型均完整导入，15 个动作中 11 个有绘制、4 个无绘制。

另通过 Core 176 项、Eval 23 项、Animation 88 项、Render 35 项、Project 64 项、清单工具 3 项和 zipzi-rust 全部示例的编译检查。Project 含原生兼容性 18 项，覆盖 v22、v23、v24、v47、v48 和当前格式。另有 2 项依赖本地 Cubism 官方探针的对照测试默认跳过。

```sh
cargo test --locked -p zipzi-core --lib
cargo test --locked -p zipzi-project --test native_compatibility --test authoring_formats --test model3_tests --test expression_tests --test motion_tests
cargo test --locked -p zipzi-eval --lib
cargo test --locked -p zipzi-animation
cargo test --locked -p zipzi-render --lib
cargo check --locked -p zipzi-rust --all-features --examples
uv run --locked python tools/test_tools.py -p test_playback_inventory.py
cargo build --locked -p zipzi-rust --all-features --example inventory
uv run --locked python crates/zipzi-rust/bench/inventory.py --probe target/debug/examples/inventory --output target/playback-inventory

# 设置 ZIPZI_HOST_PACKAGES 指向上面三份模型目录的父目录
cargo test --locked -p zipzi-rust --no-default-features --test game first_host -- --ignored
# 设置 ZIPZI_MAO_MODEL3 和 ZIPZI_SPINEBOY_JSON 指向本地源文件
cargo test --locked -p zipzi-rust --features authoring --test playback local_spatial -- --ignored

# macOS，在新的临时目录中准备最小带纹理样例
work=$(mktemp -d)
cp fixtures/playback/weighted.json "$work/weighted.json"
cp fixtures/spine_compat/dating/dating.atlas "$work/weighted.atlas"
cp fixtures/spine_compat/dating/tile.png "$work/tile.png"
WEIGHTED="$work/weighted"
cargo run --locked -p zipzi-rust --features authoring --bin zipzi-bake -- "$work/weighted.json" "$WEIGHTED"
cargo run --locked -p zipzi-rust --all-features --example inventory -- "$work/weighted.json"

# Rust 探针接受包目录，C 探针接受包中的 model.zzr 文件
cargo build --locked --release -p zipzi-rust --no-default-features --example host --example playback_cost --example visibility
target/release/examples/playback_cost "$WEIGHTED"
target/release/examples/visibility "$WEIGHTED"
clang -std=c11 -O3 -Wall -Werror crates/zipzi-rust/hosts/cost.c target/release/examples/libhost.dylib -o target/zipzi-cost
target/zipzi-cost "$WEIGHTED/model.zzr"
clang -O2 -Wall -Werror crates/zipzi-rust/hosts/smoke.c target/release/examples/libhost.dylib -o target/zipzi-smoke
target/zipzi-smoke "$WEIGHTED/model.zzr" > target/weighted.xy
```
