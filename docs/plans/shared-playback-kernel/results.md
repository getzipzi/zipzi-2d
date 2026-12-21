# 共享播放内核的实现与验证记录

[返回总览](../shared-playback-kernel.md) · [运行示例](../../../crates/zipzi-rust/README.md) · [验收方法](verification.md)

以下记录来自不同实施批次，保留当时的样本、构建方式与测量范围。总览以 `a45caf90d` 定位后续工作。未标明候选提交的历史数字只作参考，后续按[完成判定](verification.md#完成判定)逐项复核。

## 阶段 2A 复验

候选 `6f1362a5a`。原始代码基线为 `7229bacec`，本地基准程序从只多出计划文档的 `6e557e52d` 构建。上一版取 `a45caf90d` 的源码归档单独编译，排除工作目录旧二进制的影响。运行环境为 macOS arm64、Rust 1.100.1，Spine 输入来自 `b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c`。

- [静态绑定](../../../crates/zipzi-eval/src/model/topology.rs)替代 Core 的槽、成员、皮肤和蒙皮建表。Weighted 两种请求顺序下，完整预览、SDK 编译和两个实例合计构建一次静态布局，共用一份加权网格绑定。测试还覆盖改父链、网格换序、顶点换序、旧实例存活和独立包回读。
- [Slider 回归](../../../crates/zipzi-spine/tests/slider.rs)使用合法导入模型，首骨骼未激活且目标激活。修复前手动输入 0.5 秒时，紧凑播放的目标 X 为 0，完整预览为 15。现在两端共用激活规则，核对手动或骨骼驱动与是否要求皮肤的四种组合，并检查后代矩阵。
- 阶段 7 的[视口用例](../../../crates/zipzi-editor-core/tests/cases/function_playback.rs)确认 `scalar/slider` 与 `properties/turn` 在整模编译时拒绝角色输出，随后使用完整帧。`playback/slider` 编译成功并使用紧凑帧。前两项仍待阶段 6B、7 修复。
- [验证入口](verification.md)中运行了 Eval、Core 骨架与增量、Spine Slider、两种预览、SDK 变形、游戏、Editor Function 和 Project 回放相关测试。223 项通过，两个手动计时或生成录制数据的用例按默认设置跳过。另按下方复测命令扫描 80 份输入，原有 223 条动作的帧摘要一致，回归清单为空。两份源文件改变，导入失败仍为一份 Spine 和两份原生工程。
- [七例配对原始数据](measurements/2a-pairs.json)使用 `paired.py --pairs 7 --count 450` 分别对照两版 Zipzi。计时前检查输出和帧数。相对起点，P50 比值范围 0.807 至 1.008，分段 P95 为 0.813 至 1.040。相对上一版，分别为 0.995 至 1.014 和 0.906 至 1.036，均未触发复测。外部 Spine 运行库另行比较。
- Weighted 的 `sdk_cost` 与上一版交替运行 7 对，每轮预热后测 40 次。下表耗时为各轮候选与基准比值的中位数。冷编译指新 SDK 快照编译，文档可能已有准备结果。数据不含创建草稿和文档验证。

| 操作 | P50 比值 | P95 比值 | 分配次数变化 | 累计字节变化 |
| --- | ---: | ---: | ---: | ---: |
| 冷编译 | 0.726 | 0.685 | 163 → 119 | 16,305 → 12,661 |
| 单键编辑后编译 | 0.975 | 0.984 | 106 → 101 | 10,025 → 9,669 |
| 同一快照重读 | 0.988 | 1.000 | 0 → 0 | 0 → 0 |
| 两层重放 600 步 | 1.001 | 1.053 | 27 → 26 | 2,828 → 2,812 |

## 阶段 2B 标量复验

候选 `b02b5e9f2`，与 2A 同机、同一输入清单。12 组测试通过 188 项，按配置跳过 2 项。80 份输入的原有 223 条动作帧摘要一致，另外两份源变化。测试包含只改一个键、保留旧快照、第一次写入零、首键前无写入、观察开关和筛选轨道。

[七例配对与 SDK 数据](measurements/2b-scalar.json)按 7 对、每例 450 帧测量。相对 `7229bacec`，P50 比值为 0.825 至 1.021，分段 P95 为 0.855 至 1.032。相对 `6f1362a5a`，P50 为 1.001 至 1.049，分段 P95 为 1.003 至 1.083。七例均在复测线内，相对上一步的 P50 普遍略高，后续仍需跟踪。

Weighted SDK 冷编译及单键编辑的首轮 P95 比值分别为 1.103、1.101，触发反序复测。反序后分别为 0.911、1.020。两轮 P50 比值分别为冷编译 1.038、1.026，单键编辑 1.038、1.039。冷编译从 119 次分配降为 116 次，单键编辑从 101 次增至 102 次，增加 112 字节。600 步重放保持 26 次分配、2,812 字节，缓存命中零分配。纳秒级缓存偶有零读数，零分母对不计算比值。

## 已切换的入口

- [Animation](../../../crates/zipzi-animation/src/playback.rs) 冻结工程输入。[SDK Snapshot](../../../crates/zipzi-sdk/src/authoring/snapshot.rs) 和 [游戏加载器](../../../crates/zipzi-rust/src/wire.rs) 均经 [Eval](../../../crates/zipzi-eval/src/model/prepare.rs) 绑定目标、选择布局并生成执行计划。默认游戏依赖树和 Render 的正常依赖均排除 Core。
- [整模导出](../../../crates/zipzi-rust/src/bin/bake.rs) 以目录为单位发布 `model.zzr` 和去重 PNG。导出器打印源数据与回读后的动作、登记、皮肤、网格和贴图数量，另列没有网格或序列引用的素材。原单动作实验包需从源文件重新导出。原生工程格式未改变。
- [单实例](../../../crates/zipzi-eval/src/model/instance.rs) 和 [调度](../../../crates/zipzi-eval/src/model/instance/timeline.rs) 区分局部采样、实时更新、绝对回放和跳转。实例持有积分历史、手动输入和事件交付进度。换代后必须重新解析句柄。
- [紧凑帧](../../../crates/zipzi-eval/src/model/output.rs) 提供已裁切几何、隐藏遮罩源、离屏组和材质。[wgpu](../../../crates/zipzi-render-wgpu/src/geometry.rs) 直接上传切片，按模型代号、网格与序列图片复用静态流。编辑器的 [AnimationSource](../../../crates/zipzi-editor-core/src/animation/evaluation.rs) 保留冻结快照及对应贴图，提供无筛选的局部采样与结果播放。
- SDK 草稿以弱引用查找仍在使用的上一代。命名空间、骨架和有序网格 ID 一致时共享拓扑。几何输入相同时共享网格块，绑定布局相同且动作内容未改时共享该动作。测试包含同时读取旧快照、发布、撤销、旧句柄拒绝及与冷编译逐帧比较。

原游戏端的 `clip`、`rig`、`tracks` 和 `geometry` 模块已移除。Core 的约束物理、曲线、变形器，Animation 的参数物理、事件区间和变形采样，以及 Render 的多边形裁剪都已迁至 [Eval](../../../crates/zipzi-eval/README.md)。完整预览保留编辑筛选、源对象和调用位置的观察数据。游戏和渲染正常依赖树均已单独核对。

## 回归测试

[游戏时间线](../../../crates/zipzi-rust/tests/game.rs)检查同刻追加指令、已结束动作的事件和检查点恢复。[共享内核](../../../crates/zipzi-rust/tests/shared_kernel.rs)对照完整预览、快照及游戏包，覆盖标量混合、淡化、循环尾段、部件透明度、加权形变和外部登记 ID。[视口测试](../../../crates/zipzi-editor-core/tests/cases/function_playback.rs)检查隐藏控件后的求值路径和快照。动作混合模式已写入整模包，旧版实验包需要重新导出。

```sh
cargo test --locked -p zipzi-rust --all-features --test game --test playback --test shared_kernel
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration function_playback
```

## 功能对照

比较起点为 `7229bacec`。使用 Rust 1.100.1、macOS arm64 和外部 Spine 样本版本 `b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c`。基准程序独立保存，候选先烘焙再回读。每条动作取含首尾的 61 个时刻。对照绘制顺序、材质、UV、索引和顶点，骨骼样本另对照世界矩阵。空输出单列，保留默认皮肤。按贴图内容摘要还原原始槽号后，原有 223 条成功动作的逐帧摘要全部相同，包含原有空输出。新增裁剪样本未计入基线。

| 输入 | 模型数 | 全部动作通过 | 零动作 | 导入失败 | 有绘制动作 | 空输出动作 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 仓库样本 | 9 | 9 | 0 | 0 | 11 | 3 |
| Spine 示例 | 44 | 43 | 0 | 1 | 195 | 6 |
| 本地 Spine | 11 | 11 | 0 | 0 | 158 | 3 |
| 本地原生工程 | 16 | 12 | 2 | 2 | 15 | 0 |

一份 Spine 输入的绑定坐标或权重无效。两份原生工程的源摘要在测试期间改变，当前读取器报告未知字段。原基线里一份导入失败，另一份有 12 条动作均未通过编译。二者均未计入通过或等价性证明。本地模型及原始清单保留在本机 `target/`，避免发布受限素材与路径。

独立游戏和导出工具分开构建。Reach 与 Weighted 在独立进程中各导出两次，目录逐字节相同。Reach 与仓库固定包也完全一致。未引用的空素材只出现在排除清单里。必需图片缺失时报告网格、贴图和源素材。带权重样本的两个实例互换 `idle` 与 `motion`，120 帧共提交 240 个三角形。C 与单线程 WASM 宿主在释放模型句柄、交换动作后得到相同的 48 字节 XY 数据，另检查跨线程误用、容量不足及线性内存增长。iOS 真机和模拟器目标已交叉编译，未在模拟器或移动设备运行。

公开数据见[模型清单](measurements/inventory.csv)，包含原文件摘要、整模目录大小、加载峰值和空动作计数。表中使用独立包的默认皮肤。原始报告包含受限样本，仅保存在本机。

## 性能记录

[五条求值路径](measurements/paths.csv)按相同局部采样时刻对照新建完整帧、复用完整帧、骨骼采样加 Core、预采样后仅执行 Core 和紧凑帧。列值为每帧微秒数，排除 5 轮预热，后 30 轮轮换路径取中位数。表中只列可公开的外部样本，基线和迁移期间的候选分别采集。后八列是独立采样的 Core 阶段统计。此表用于分解成本，回归判定采用下方独立配对结果。

七例另与 Spine C++ 核对 340 帧。下表是同机候选与基线耗时之比。[正序](measurements/forward.json)与[反序](measurements/reverse.json)各 7 对，每次 450 轮。逐对算比值后取中位数。两轮均低于 P50 的 1.05 和 P95 的 1.10 复测线。tank-pro 仍有约 3% 增幅。最初 dragon-ess 和 windmill-ess 超线，分别优化了序列图片切换和无参数的颜色动画。

| 样例 | 正序 P50 | 正序 P95 | 反序 P50 | 反序 P95 |
| --- | ---: | ---: | ---: | ---: |
| spineboy-pro | 0.813 | 0.809 | 0.817 | 0.824 |
| spineboy-ess | 0.899 | 0.919 | 0.889 | 0.905 |
| alien-pro | 0.914 | 0.933 | 0.912 | 0.932 |
| raptor-pro | 0.832 | 0.815 | 0.834 | 0.826 |
| tank-pro | 1.028 | 1.024 | 1.029 | 1.026 |
| dragon-ess | 0.914 | 0.904 | 0.894 | 0.907 |
| windmill-ess | 0.986 | 0.977 | 1.006 | 1.008 |

`spineboy-pro/run`、`raptor-pro/walk`、`tank-pro/drive` 的 61 次预热后局部采样均为 0 次堆分配。多边形裁切仍会分配输出，例如 `portal`。角色的全部动作共享一套资源。以 `spineboy-pro` 为例，含 11 条动作的整模目录为 578,926 字节，旧版仅 `run` 的目录为 537,573 字节。旧版不支持其中两条动作。预热后该动作单实例的私有堆分配从 15,244 增至 20,683 字节，需要计入新旧输出双缓冲和可复用求解工作区的成本。

[内存探针](measurements/model-cost.jsonl)固定两骨骼样本的几何和一张 97 字节 PNG 后，按模型动作数统计字节。`model_cost` 记录分配器请求的容量，包含实例数组，排除导入工程和文件缓冲。0、1、2、100 动作各测 1、16、64、256、1,024 个实例。对每种数量预热后轮换动作、采样、释放，检查零分配和释放后回到起始占用。此项使用相同规模的刚性动作。

| 动作 | model.zzr | 加载峰值 | 共享堆 | 每个实例 | 1,024 个实例 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 1,299 | 7,890 | 7,226 | 1,754 | 1,796,096 |
| 1 | 1,601 | 10,608 | 9,836 | 1,754 | 1,796,096 |
| 2 | 1,903 | 13,218 | 12,446 | 1,754 | 1,796,096 |
| 100 | 31,589 | 283,788 | 268,316 | 1,754 | 1,796,096 |

[批量探针](measurements/multi.csv)覆盖 7 个模型、63 种实例数和线程数组合，4 轮各 96 帧。1,024 个实例、4 线程的 CPU 整批 P95 在 `spineboy-pro`、`raptor-pro`、`tank-pro` 上分别为 1.19、2.04、4.33 ms。每个批次使用同一模型的不同相位，排除加载、设备和显示时间。数据用于本机对照，不能外推到其他设备。

## 自动化检查

| 范围 | 本机结果 |
| --- | --- |
| 独立游戏和全部功能的 release 模式 | 默认游戏 6 项，两种构建均通过。全部功能另含 23 项端到端测试 |
| 整模清单反向检查 | 独立修改附件键、删除事件、清空参考顶点，均检测到差异 |
| Eval | 9 项通过，包含多级调用的增量编译与冷编译对照 |
| SDK 函数 | 18 项通过，包含改动共享曲线、调用参数及连接 |
| 原生兼容性 | 27 项通过，保留原有文档格式 |
| 场景规划和后端 | 场景 23 项、原生 Metal 30 项、wgpu 23 项通过 |
| Editor 无窗口交互性能 | 177 项通过，原有 2 项忽略 |
| 动画跟踪报告 | 8 项通过，包含无呈现记录、纹理复用及首次呈现耗时 |

## 复测

[验证命令](verification.md) 覆盖 SDK、预览、整模导出和设备。基线探针应在修改前独立保存。原始结果保留于本地 `target/playback-baseline`、`target/playback-report` 与 `target/final-perf`。受限模型必须使用同一份输入。配对程序检查每个样本的输出与帧数后再开始计时。下列命令中的环境变量指向外部 Spine 仓库、可选本地素材目录和冻结的基准程序目录。

```sh
cargo test --locked --release -p zipzi-rust --all-features --example inventory
cargo build --locked --release -p zipzi-rust --features authoring --example inventory --example compare --example paths
uv run --locked python crates/zipzi-rust/bench/inventory.py --spine-root "$SPINE_ROOT" --local "$LOCAL_MODELS" --output target/playback-check --baseline "$BASE/inventory.jsonl"
uv run --locked python crates/zipzi-rust/bench/paired.py --base "$BASE/compare" --candidate target/release/examples/compare --spine-root "$SPINE_ROOT" --count 450 --pairs 7 --output target/pairs.json
uv run --locked python crates/zipzi-rust/bench/paired.py --base "$BASE/compare" --candidate target/release/examples/compare --spine-root "$SPINE_ROOT" --count 450 --pairs 7 --reverse --output target/reversed.json
target/release/examples/paths "$SPINE_ROOT/examples/spineboy/export/spineboy-pro.json" run "$SPINE_ROOT/examples/alien/export/alien-pro.json" run "$SPINE_ROOT/examples/raptor/export/raptor-pro.json" walk "$SPINE_ROOT/examples/tank/export/tank-pro.json" drive "$SPINE_ROOT/examples/windmill/export/windmill-ess.json" animation
cargo run --locked --release -p zipzi-rust --features authoring --example model_cost
cargo run --locked --release -p zipzi-rust --features sdk --example sdk_cost
```

## SDK 编辑与重放

[单键编辑](measurements/sdk-cost.csv)使用 Weighted 工程，将两条动作设为循环，再改动 idle 的第一个标量键值。每一次都以同一基线快照为起点，和冷编译交替执行，预热一轮后记录 40 轮，计时排除创建草稿与验证文档。所有改动都检查首帧顶点确实变化，逐帧对照冷编译，核对原有拓扑、几何和另一个动作仍被共享。两层混合从初态跳转 10 秒的几何和连续推进 600 步相同。

| 操作 | P50 / P95 | 分配次数 | 累计分配字节 |
| --- | ---: | ---: | ---: |
| 冷编译 | 4.98 / 12.96 µs | 162 | 16,089 |
| 单键编辑后编译 | 3.69 / 13.38 µs | 106 | 10,025 |
| 同一快照再次读取 | 41 / 42 ns | 0 | 0 |
| 两层重放 600 步 | 17.79 / 50.13 µs | 27 | 2,700 |

同一快照命中的读数接近计时精度。此小模型在编辑后减少了分配，P95 未改善。改变绑定位置会重建几何。改变骨长或重新排列网格会重建槽绑定。含空结束槽和 Glue 的裁剪样本在网格换序后仍产生相同绘制次序和顶点。

## 函数、增量编译和渲染

- [有序约束](../../../crates/zipzi-eval/src/model/solver.rs) 在轮到该求解器时读取局部旋转和当前参数，所有输出计算完毕后统一更新矩阵。权重为零、目标未激活或依赖不可用时，跳过对应输出。测试覆盖更改约束顺序、禁用输入、后续世界空间求解器、撤销和原生工程重开。
- 表情共享库调用读取混合前的快照，使用各自的时间和参数。修改单次调用时，另一表情的读取操作全部保留。修改共享曲线时，两处都重绑变化的端口。测试还包含断开、撤销及重开。组合用例同时验证有序约束和表情，独立包与快照逐帧对照几何和参数，并与完整预览对照世界矩阵和参数。
- [多父动作测试](../../../crates/zipzi-eval/src/model/controls/reuse.rs)让两个动作经一层子调用共享曲线，在同一父动作内重复调用并保留一个无关动作。依次改键值、单次调用的时间、连线，再改共享曲线。逐条核对保留的读取操作和冷编译结果，包括反向跳转。已移除的连接不再响应旧曲线的改动。
- wgpu 和原生 Metal 分别比较借用帧和完整帧的像素，覆盖两种极性、隐藏的遮罩源和嵌套离屏组。Metal 连续两次上传中只写一次索引。D3D11 的同类测试和 Editor 提交入口均通过 Windows MSVC 目标编译检查，尚未在设备运行。
- [离屏探针](../../../crates/zipzi-editor-render/examples/playback_frames.rs) 对 Hair、Joy、Slider 和 Strands 分别运行编辑模式和结果模式。每次先走 0 至 60 帧，再回拖到 7 和 0。每种模式抽查 10 帧，逐通道误差上限为 1。有可见像素的样本为 Hair、Joy 和 Strands。只有骨架的 Slider 在两种模式下共对照 80 个骨骼变换。测试修正了编辑模式误用参数物理和零时刻显示改变首次激活的问题。

## 实际提交和呈现

[离屏结果](measurements/offscreen.csv)记录 wgpu 640 × 480 目标的前向第 1 至 60 帧。采样和提交分别计时，设备完成时间从采样开始计算，排除验证读回与反向跳转。上传量是该段所有帧的总字节数。首次上传单独排除，Hair 和 Strands 在后续 60 帧都没有上传索引。

[窗口探针](../../../crates/zipzi-editor-render/examples/macos/playback_window.rs)用 AppKit 和 CAMetalLayer 顺序显示 Hair、Joy 和 Strands，对应[记录](measurements/window.csv)中的模型 0、1、2。每个模型连续取 30 个时刻，每帧切换角色。第二轮重新打开各工程并交换两条提交路径。两轮都在设备完成后释放角色并清空缓存，纹理计数均回到 0 字节。整个探针的峰值常驻内存为 108,199,936 字节。180 次设备提交完成，系统返回 179 个呈现时间戳，首帧未确认，在表内留空。

| 路径 | 采样开始至 CPU 提交 P50 / P95 | 采样开始至设备完成 P50 / P95 |
| --- | ---: | ---: |
| 紧凑帧 | 681 / 1,897 µs | 4,288 / 6,313 µs |
| 完整帧 | 807 / 3,628 µs | 3,979 / 8,501 µs |

每条路径排除每个角色的第 0 帧后统计 87 帧。使用调试构建，最终一轮在工作区编译和 CPU 配对测试结束后单独运行。完整帧保留画布拾取信息，紧凑帧只提供渲染数据。探针使用 Editor 的实际动画请求，窗口由独立程序创建，不含 GPUI 面板、叠加绘制、输入延迟和并发帧排队。两条路径的设备完成时间接近。下文另列 GPUI 实际播放路径的对照。

## GPUI 播放窗口

[动画工作线程](../../../crates/zipzi-editor/src/animation.rs)根据[播放请求](../../../crates/zipzi-editor-core/src/animation/viewport_playback.rs)选择输出。单动作、无筛选、无画布选区、无指针拾取、无隔离或需显示的控件，且绘制顺序面板关闭时，可直接提交紧凑帧。手动输入、编辑候选、表情、姿势、额外偏移通道或需物理观察的结果帧保留完整求值。暂停时重新捕获画布，已提交的纹理与几何由队列持有。整模编译返回 `UNSUPPORTED_PLAYBACK_MODEL` 时，视口继续用完整求值，其他编译或采样错误沿用现有失败处理。游戏导出仍会拒绝不支持的模型。该视口回退是[阶段 7 待移除的分支](integration.md#视口求值与错误处理)。

[按钮测试](../../../crates/zipzi-editor/headless_tests/ui_performance/playback.rs)实际点击播放和暂停，检查连续三次时钟更新和已显示时间。暂停后完整帧恢复拾取。四个工程在两种模式下对照参数、播放位置、事件和诊断。排队帧在后续采样后仍有效。wgpu 另验证销毁原实例后，保留帧中的隐藏遮罩和嵌套离屏组像素不变。

[第一轮 GPUI 原始汇总](measurements/gpui.csv)使用调试构建、Joy 的 Idle 动作、编辑模式和关闭变形器显示的相同视图。五对测试交替顺序。每次启动新进程和独立配置，预热 500 ms 后以 120 Hz 运行约一秒。表内取五次运行各分位数的中位数。所有跟踪记录均无丢失。第 2 对两条路径都发生长帧，共计紧凑 8 次、完整 2 次。

| 输出 | 求值 P50 / P95 | 渲染提交 P50 / P95 | 入队到 UI 接收 P50 / P95 | 呈现频率中位数 |
| --- | ---: | ---: | ---: | ---: |
| 紧凑帧 | 0.118 / 0.135 ms | 0.231 / 0.261 ms | 5.857 / 6.733 ms | 120 Hz |
| 完整帧 | 0.461 / 0.502 ms | 0.249 / 0.279 ms | 5.938 / 6.301 ms | 120 Hz |

[反序复测](measurements/gpui-reverse.csv)重新运行五对，互换各对启动顺序。紧凑帧求值 P50 / P95 为 0.119 / 0.142 ms，完整帧为 0.465 / 0.522 ms。入队至 UI 接收分别为 6.163 / 7.666 ms 和 6.269 / 7.736 ms。两组均为 120 Hz 中位数，跟踪无丢失。紧凑帧在第 2、3 对分别出现 1、7 次长帧，完整帧在第 5 对出现 1 次。两轮都看到求值耗时下降，也都看到紧凑帧长间隔更多。还不能据此认定呈现更平稳。

[加长采样](measurements/gpui-long.csv)将每次运行的目标样本数增至 600，另测五对。紧凑帧、完整帧分别呈现 3,050、3,041 帧，长间隔为 0、9 次。两组从请求入队至该纹理首次呈现的 P50 / P95 分别为 32.734 / 32.753 ms 和 32.744 / 32.763 ms。三个批次的长间隔差异方向不一致，呈现稳定性优劣未判定。该指标不含请求入队前的输入时间。窗口数据取自骨架拓扑跨版本复用改动前的构建。

复现使用[原生窗口命令](../../../tools/benchmarks/README.md#native-timeline-on-macos)。构建时去掉 `--release`，运行 `target/debug/zipzi-editor`。将工程换成 `fixtures/function/playback/joy-v53.zipzi` 的临时副本，不设 Timeline 变体和拖动类型。使用 `ZIPZI_BENCH_EDITING_MOTION=Idle`、`ZIPZI_BENCH_REGULAR_DEFORMERS=off`、`ZIPZI_BENCH_SAMPLES=120`。完整帧对照组加 `ZIPZI_BENCH_CAPTURE_POSE=1`。核对测量阶段所有 `animation_evaluate_end` 的 `compact` 字段，防止两次都测到相同输出。

## 调度、降频与资源

- 时间线的 `frame_events()` 保留最终逻辑步的事件。`events()` 只提供本次可派发的事件，回拖和恢复不会重新派发。回放中止时保留原时钟、帧和两种事件。事件比较保留宿主 f64 精度。测试在事件前一个浮点数取样，并在事件后的分数尾步取消和重试。
- `advance_hidden_to` 推进时钟、事件和有状态计算，保留上次已渲染的几何。恢复可见后可以重建同一时刻的输出。Hair、Strands 和 Joy 的物理测试覆盖分数时刻、复制和恢复。
- `CompiledModel::motion_issues` 按轨道顺序报告虚拟目标。独立包中的未绑定参数和部件透明度诊断与完整预览对照。虚拟参数不阻止其他轨道播放。
- `GameModel::load_with_limits` 预检唯一贴图的最长边和 RGBA8 用量，读取时限制 PNG 总字节数。热更新测试覆盖三种预算不足、同尺寸同标识替换、删除动作和旧句柄拒绝。旧实例销毁后仍能读已排队的帧，最后一个租约释放后旧资源可回收。

## 混合模型与换代

[混合批次](measurements/crowd.csv)使用 Reach、Weighted、Hair、Joy、Strands 五份公开包，覆盖 1、16、64、256 和 1,024 个角色。每个角色在两层之间交替安排六次激活。共推进 144 步，后 120 步计时，包含工作线程通信，排除验证、GPU 和显示。下表取 1,024 个角色，进程峰值常驻 37,978,112 字节。四组都没有超过 16.67 ms 的批次，均派发 2,461 个事件，逐角色核对激活、圈次、事件和共同可见帧的顺序、纹理、索引与顶点。

| 几何更新频率 | 串行 P50 / P95 | 四线程 P50 / P95 | 144 步累计三角形 |
| --- | ---: | ---: | ---: |
| 每步 | 3.148 / 3.583 ms | 1.717 / 2.402 ms | 50,986,928 |
| 错开至每四步，末步全部显示 | 2.526 / 2.935 ms | 1.564 / 1.975 ms | 13,011,448 |

[连续替换](measurements/retirement.csv)对同一组包做 100 轮并发读取、校验与准备，主线程一次替换整组，保留旧帧到新帧就绪。各轮加载 P50 / P95 为 344 / 651 µs，首帧 10.4 / 38.2 µs，释放旧组 23.0 / 60.8 µs。交换向量耗时接近计时精度。计数分配器记录每轮开始和结束均为 268,569 字节，最高 622,964 字节。每轮旧模型及图片的弱引用均失效。排空最后一组后相对预热基线的堆增量为零。上述内存不包含驱动或 GPU 分配，进程峰值常驻 4,538,368 字节。复现见[批量示例](../../../crates/zipzi-rust/README.md#mixed-model-crowd)。

## 仍需验收

- 混合模型支持数值曲线、标量表、嵌套调用、Slider、参数物理、Warp、Glue 与遮罩合成。支持骨骼旋转 Function 和标量表情调用。超出数值端口范围的库调用仍会在编译时被拒绝。完整预览继续负责作者态追踪与诊断。
- 增量编译已覆盖骨骼树、皮肤和槽绑定、几何块、未变动作和按调用路径匹配的数值读取操作。跨代检查点会被拒绝，相关历史从初态重放。未对有状态子调用做局部历史复用。完整帧消费者仍用于选择、命中与观察。
- D3D11 真机像素、长时间运行后的 GPU 资源回收、移动端模拟器和实机运行都未验收。GPUI 的实测限于 macOS 本机，继续使用原生 Metal 后端。
