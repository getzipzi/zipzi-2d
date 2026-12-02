# Cubism 和 Spine 大样本导入导出测试

固定每类 **120 个不同模型**。每个模型从原始文件进入生产导入入口，完成三轮导出和重导。验收要求每条交付路径至少 100 个完整模型通过导入、发布、官方求值及后续轮次漂移检查。官方基线有效的样本，其 Zipzi 导入、发布和往返求值失败均计入通过率。格式级通过需要所有支持范围内的样本通过。

## 样本

| 格式 | 首批候选 | 固定样本的分层 |
| --- | ---: | --- |
| Cubism | `~/web/nizima-crawler/downloads` 中 9,872 个 `.model3.json` | 120 个不同商品目录，覆盖 6 种 MOC3 头部版本编号。按版本、动作、表情、物理、Pose 组合和 MOC3 大小轮取。 |
| Spine | `~/Downloads/*-art` 中 8,526 个 `.skel` | 3.8、4.0、4.1、4.2。按来源库和版本分成 6 层，每层 20 个，兼顾骨骼文件大小。同一原始骨骼字节只计一次。 |

清单生成器只读取源文件。以种子和相对路径稳定排序，记录入口和模型负载的 SHA-256。运行前重新校验这两个指纹。纹理、atlas 和动作等依赖也需要在正式求值批次记录文件指纹。清单分类失败及首批中缺失资源的模型都要留在统计里。补充样本采用同一排序继续抽取并记录加入原因。通过模型数和原固定清单通过率分别报告。

确认原始包在对应官方运行时无法载入或求值后，从同一来源库、运行时主次版本和文件大小分层补选模型。替补源包通过官方基线检查后写入新清单。保留旧清单、替换对应关系、排除理由和运行时提交。替换后的本机清单为 `target/transfer-corpus/manifest-official-baseline-v2.json`。

## 路径与轮次

| 路径 | 生产输入与交付物 | 官方求值 |
| --- | --- | --- |
| Cubism 运行时 | `.model3.json` 及关联文件 → `ProjectImporter::import_model3` → `TransferFormat::Runtime` → 导出的 Model3/MOC3 整包 | 官方 Cubism Core 比较几何。官方 Native Framework 比较动作、表情、Pose、Physics 和模型包注册。 |
| Cubism 可编辑工程 | 同一批 Cubism 输入 → `TransferFormat::Cubism` → CMO3，存在链接场景时同时发布 CAN3 → 通过实际 CMO3/CAN3 入口重导 | Cubism Editor 5.3 的模型实例求值。源端 MOC3 的官方 Core 和 Framework 为基准。现有 Java 探针检查 CMO3 纹理、动作和几何。严格模式与显式允许有损各跑一次，并记录诊断码。 |
| Spine | 原始 `.skel`、atlas、贴图 → `ProjectImporter::import_spine` → `TransferFormat::Spine` → Spine JSON、atlas、PNG 整包 | 原始二进制直接由对应官方 3.8、4.0、4.1、4.2 运行时读取。三代导出按输出文件版本使用固定提交的官方 4.2 或 4.3。每份基线记录各运行时的提交。 |

用 `E0` 表示原始包，`E1`、`E2`、`E3` 分别表示第一、第二、第三轮发布结果。每轮都重新读取上一轮实际落盘的产物，创建新导入器，并通过 `TransferSnapshot` 发布到新目录。记录导入状态、资源完整性、发布状态、诊断和官方载入结果。默认使用 Editor 的保留 Slot 行为。用固定子集另验收合并单 Mesh Slot 的显式导入选项。

比较 `E0→E1` 以识别首次转换误差，每轮再对 `E0` 复核验收上限。比较 `E1→E2`、`E2→E3` 及 `E1→E3` 以约束后续漂移。每对比较使用相同的输入、时间和身份映射。后续轮次的离散状态、资源引用与诊断集合必须稳定。失败时保留最大误差的姿态、对象、组件和参考值，支持用同一源文件重现。

## 官方求值覆盖

### Cubism

- 按参数 runtime ID 设置默认、单参数最小值和最大值、已有关键值及相邻关键值中点。首批至少覆盖每个可驱动的参数一次。补充常见的转头、眨眼、口型组合，以及 BlendShape 驱动与约束参数的共同激活。Probe 记录每次实际设置的 ID 和数值。
- 分别播放 Model3 注册动作和表情。比较开头、结尾、离散键前后、曲线键与键间、循环接缝和一次交叉淡化。使用相同时间步、初始参数和应用顺序运行 Pose、Physics、EyeBlink 和 LipSync。
- 比较网格世界顶点、相对绘制顺序、蒙版成员、可见性、透明度、颜色、混合、Offscreen 合成关系、动作注册和事件。顶点以 ArtMesh runtime ID 和顶点身份配对。在各自纹理变换后比较采样位置和图像内容，覆盖拆图、裁切和 UV 转换。
- 现有 Core 快检用各模型 PPU 把默认姿势顶点换成模型像素。它比较绘制序、拓扑、可见性、蒙版、旧式混合标志、Offscreen 数量、RGB tint 和透明度。两端在该姿势下都隐藏或完全透明时，RGB 差异单独记录。任一端可见且有透明度时检查 RGB 门槛，所有部件都检查可见性和透明度。完整测试还需覆盖源画布偏移与尺寸、新式混合模式、纹理、动态采样和 Framework sidecar 求值。

### Spine

- 同一皮肤和动作按名称配对。检查默认设置姿势和所有单皮肤设置姿势。每个动作至少测默认皮肤以及能激活相关附件或约束的一套命名皮肤。用固定 60 Hz 序列测 Physics、reset 和循环接缝。额外用独立采样序列检查换附件、换序、事件和约束开关键前、上、后三个时刻，避免改变 Physics 运行步序。
- 比较骨骼世界矩阵、当前皮肤附件及其绘制顺序、颜色、裁切、世界顶点、事件和动作时长。附件按皮肤、Slot 和占位符配对。使用区域内 UV、三角连接或稳定重排映射建立顶点身份。图集页名和页 UV 允许因拆图变化，重建后采样位置和图像内容纳入验收。
- 在旧版运行时和 4.3 的语义交界处，用最小手写样例固定求值顺序、坐标和约束行为。Zipzi 内部求值用于定位差异产生于导入、发布还是格式跨版本。

## 暂定验收门槛

| 指标 | 对源包的每轮误差 | 后续轮次间漂移 |
| --- | --- | --- |
| Cubism 模型顶点 | 每模型 P99 ≤ 0.10 px，最大 ≤ 0.50 px | P99 ≤ 0.01 px，最大 ≤ 0.05 px |
| Spine 世界位置 | 每模型 P99 ≤ 0.025% × D，最大 ≤ 0.10% × D | P99 ≤ 0.0025% × D，最大 ≤ 0.01% × D |
| 可见颜色及透明度 | 通道最大误差 ≤ 1/255 | 通道最大误差 ≤ 0.001 |
| UV | 区域还原后最大 ≤ 0.25 个源纹理像素 | 最大 ≤ 0.05 个源纹理像素 |
| 动作或事件时刻 | 最大误差 ≤ 0.1 ms | 最大误差 ≤ 0.01 ms |
| 可见性、蒙版、混合、附件、绘制顺序、事件载荷、皮肤回退 | 逐项相同 | 逐项相同 |

`D` 为源模型设置姿势的可渲染范围对角线，最小取 1 个源模型单位。没有非退化可渲染姿态时，由参考求值报告单独标识。保留源包上所有顶点误差、模型级分位数和最差位置。后续任一轮对源包的误差增长也受漂移门槛约束。

用不对称纹理、裁切、混合和小部件遮挡的固定样例校准容差。用官方渲染器在同一相机、分辨率、背景和采样设置下复核最差帧及数值刚通过的帧。暂定数值用于首批筛查，正式验收前根据这些可视复核固定阈值并重跑原清单。首轮偏差超限、后续漂移超限及预检失败分别记账。显式允许有损仅改变导出选项，产物继续使用同一阈值。

## 批量入口与报告

`tools/validation/transfer_corpus.py` 目前支持固定清单、调用生产导入发布入口、三轮往返和可选的官方 Cubism Core 默认姿势比较。每轮进程独立，超过时限记为失败。默认只保留本地 JSONL 报告。运行目录、原始模型和探针产物均留在本机。

```sh
cargo build --locked -p zipzi-project --example transfer_corpus_case
uv run --locked python tools/validation/transfer_corpus.py catalog \
  --cubism-root "$HOME/web/nizima-crawler/downloads" \
  --spine-root "$HOME/Downloads/azurlane-jp-art" \
  --spine-root "$HOME/Downloads/bluearchive-jp-art" \
  --spine-root "$HOME/Downloads/browndust2-art" \
  --spine-root "$HOME/Downloads/lastorigin-jp-art" \
  --spine-root "$HOME/Downloads/nikke-art" \
  --spine-root "$HOME/Downloads/swy-android-art" \
  --manifest target/transfer-corpus/manifest.json
uv run --locked python tools/validation/transfer_corpus.py run \
  --manifest target/transfer-corpus/manifest.json \
  --output target/transfer-corpus/new-run --rounds 3
```

用 `--cubism-core /absolute/path/to/zipzi_document_official_probe` 加入官方 Core 的默认姿势筛查。可编辑工程使用 `--kind cubism --cubism-format cubism-authoring`，允许有损的尝试需要独立输出目录。用 `--case` 复测指定模型，或用 `--limit-per-kind` 试跑每类的前几个模型。`--keep-artifacts` 保留各轮产物。每次运行记录仓库提交、实际驱动与探针指纹、清单指纹、轮数和损失策略。逐样本日志保留阶段和定位信息，支持按来源库、版本、功能和失败码汇总。

报告中 `completed` 统计完成全部往返的模型，`end_to_end_ok` 统计完成往返且通过本次启用的全部检查的模型。启用 Core 时，各模型分别计入通过、没有产物可比、探针载入失败、数值或离散状态超限、部分轮次通过但未跑完。报告通过率时注明分母是全部样本还是已比较的样本。

接下来接入 Spine 跨版本官方采样，以及 Cubism 的参数、动作和可编辑工程官方求值。正式报告中，每个样本需要有对应运行时版本、实际采样次数、比较覆盖、最大误差、后续漂移和诊断信息。崩溃、超时、基线无法载入和引用缺失各自保留，只有完整覆盖的模型计入验收通过数。
