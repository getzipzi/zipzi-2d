# Bone 统一复验记录

## 第 0 批 · 改造前基线

基准提交为 `6549b174c`。采集时的 `1d44ac547` 与它在 Core、Eval、MOC3、Project、Rust 播放和渲染的生产代码上相同。平台为 macOS arm64，Rust 1.100.1。私有模型与参考帧只保存在本机。仓库记录[文件摘要](../../crates/zipzi-moc3/tests/bone_reference/sources.sha256)、[逐帧比较](../../crates/zipzi-moc3/tests/bone_reference.rs)和[图像比较](../../crates/zipzi-observe/tests/capture.rs)。

- 13 个裸 MOC3 中有 12 个含 Rotation。596 个节点中 120 个直接位于 Warp 下，508 个有 Warp 祖先，88 个可先求解，7 个无 Part。546 个有参数绑定，其中 115 个为多轴。保留每个节点的文档 ID、runtime ID、父级、Part、轴序及键值。
- 固定 432 帧共 4,138,236 个顶点。另将每条轴的键及区间中点去重，其他轴取默认值，合计 4,401 帧。记录请求值、支点、晶格、隐藏和可见顶点、外观、启用、显隐、绘制与渲染顺序。Haru 的 `B_CORE_09` 在 `ParamBodyUpper = 5` 时与端点均值相差 0.538501。
- Metal 通过 Model3 读入 Haru、Mao、Ren 的贴图和配套文件，各取默认帧及从默认值到最大值的 37.5% 处。冻结各模型同一视口，512 × 512 RGBA8 逐像素比较。改造前重复运行 6 帧差异均为 0。这是 Zipzi 自身的对照，独立 Cubism Core 另计。
- 无本机模型时仍可跑 `transform_tests` 中的跨 Part、镜像、负缩放、零缩放和混合父级用例，以及 `native_compatibility` 中的旧几何层级、`authoring mesh_deform_motion` 中的加权 Warp 局部形变和绑定参考系。

[成本探针](../../crates/zipzi-rust/examples/bone_cost.rs)使用 release 构建。冷帧包含首次预览准备，排除导入和模型构造。内存为分配器记录的额外请求字节，非进程 RSS。热帧经过 30 帧预热，连续改变根骨角度，共 600 帧。单次记录用于同机复测，不作为跨设备阈值。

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

[几何拓扑](../../crates/zipzi-eval/src/hierarchy.rs)按有类型的父级构造稳定深度优先顺序。前段只遍历普通骨，局部姿势与世界姿势直接按全局索引写入，省去每帧回拷。用最近 Warp 的索引判定能力。验证乱序交错层级、空前段、反序两万级骨链、类型不匹配、环、未启用的约束与 Skin、间接 Function 输入和零权重引用。首批接入现有骨架。混合文档的接入随第 3 批一起切换。

- `cargo test --locked -p zipzi-eval --lib` 通过 28 项。
- `cargo test --locked -p zipzi-core --test skeletal_rig --test transform_tests` 通过 33 项，默认忽略 1 项。
- `cargo test --locked -p zipzi-rust --features sdk --test game --test shared_kernel --test playback` 通过 110 项，默认忽略 8 项。
