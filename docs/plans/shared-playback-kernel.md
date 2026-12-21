# Editor、SDK 与游戏共享的高性能播放内核

**已完成本计划规定的实现与验收，平台范围见下。** `codex/zipzi-rust` 的运行时代码为 `99de43088`，`b5722fe58` 增加显隐测试。[逐项验收](shared-playback-kernel/acceptance.md)记录阶段 0 至 8 的调用路径、删除的重复实现、独立参考、性能回退与修复。原有 223 条动作的帧摘要全部一致，当前可回放的 391 条动作均完成快照、整模包和参考求值对照。3 份输入导入失败，单列原因。

阶段 8 在 macOS arm64 验证了 Rust、C、Wasm、wgpu、Metal 和真实 Editor 窗口。Windows D3D11 和 iOS 只验证了目标构建，设备运行与回收仍未验证。详见[宿主支持范围](shared-playback-kernel/acceptance.md#宿主支持范围)。

保留 `7229bacec` 作为迁移前的功能与性能基线。`a45caf90d` 是调整计划时的整模交付版本。[分批记录](shared-playback-kernel/results.md)保留各阶段的独立反例、迁移位置和当时结果。

## 现状与目标

目标是让同一份模型在 Editor 播放、SDK 采样和游戏中使用同一套执行规则。SDK 从冻结快照取得播放计划，游戏从离线包加载等价计划。简单骨骼动作继续只做曲线采样、求解和可见网格输出。复杂角色按依赖增加变形、混合、物理和合成。每迁移一项能力，就同时更换现有调用方并删除该项重复实现。

**维护原则**　每种能力共用一份目标绑定、运行时语义校验和求值实现。直接迁移 Core 和 Animation 已有的准备逻辑。游戏端只负责加载、接入和资源映射，默认构建无需编辑器或渲染后端。

## 设计文档

| 专题 | 主要决策 |
| --- | --- |
| [共享内核的职责和依赖](shared-playback-kernel/architecture.md) | 现有结构的去向、模块职责、依赖方向、共享数据和每帧工作量 |
| [完整模型包与运行时内存](shared-playback-kernel/model-package.md) | `.zzr` 的整模范围、文件与内存分离、稳定 ID、诊断和资源热更新 |
| [时间、输入顺序与实例状态](shared-playback-kernel/playback.md) | 实时与规范推进、事件、操作失败、控制优先级、实例复制和恢复 |
| [借用帧、渲染与游戏嵌入](shared-playback-kernel/rendering.md) | `RenderFrameView`、裁剪、遮罩、资源生命周期、C ABI、WASM 和移动端 |

## 分阶段迁移

阶段编号沿用原计划。下表按原分工记录迁移结果和复验范围。点击阶段编号查看完整任务与退出条件。

| 阶段 | 已有工作 | 验收重点 |
| --- | --- | --- |
| [0](shared-playback-kernel/migration.md#阶段-0-固定基线和整模阻塞清单) | 已有模型清单、参考摘要和反向测试 | 保留原有 223 条成功动作的分母，按源摘要核对输入，单列导入失败、源变化和缺测 |
| [1](shared-playback-kernel/migration.md#阶段-1-确定共享接口和时间语义) | 已有整模接口、句柄和四种时间操作 | 对照全部时间边界和失败语义，核对编辑与正式播放各自的输入策略 |
| [2](shared-playback-kernel/migration.md#阶段-2-迁移骨架准备与变形) | 已切换静态布局、标量与几何目标、离散选择、有序约束、控制点和网格变形 | [2E 复验](shared-playback-kernel/results.md#阶段-2e-变形与颜色复验)已覆盖分配和七例性能，随混合、Function 迁移复核调用与跟踪 |
| [3](shared-playback-kernel/migration.md#阶段-3-验证整模播放和裁剪) | 已接入多实例、换装和几何裁切 | 每次更换布局后重测非默认皮肤、链接网格、隐藏路径和原始顶点身份 |
| [4](shared-playback-kernel/migration.md#阶段-4-切换整模文件和游戏入口) | 已切换工具、整模包和游戏入口 | 复核最终交付包的独立加载、动作互换、稳定身份、资源预算和七例性能 |
| [5](shared-playback-kernel/integration.md#阶段-5-混合输入和物理步进) | 已共享混合、淡化、打断及事件与重置区间，验证换皮、取消和恢复 | 随 Function 迁移复核写入顺序、混合负载和长距离回拖 |
| [6](shared-playback-kernel/integration.md#阶段-6-混合模型和合成) | 已统一控制曲线、子动作端口、阶梯键、变形、模型效果与有序约束 | 同一子动作的两个时钟、按需观察、嵌套场景、遮罩与真实像素 |
| [7](shared-playback-kernel/integration.md#阶段-7-接入-sdk-和-editor) | 已按动作编译，删除失败后重试完整预览的分支，验证 UI 播放和暂停拾取 | [编辑失效与资源租约](shared-playback-kernel/acceptance.md#编辑失效与资源租约)、连续手势与呈现 |
| [8](shared-playback-kernel/integration.md#阶段-8-批量播放和跨平台嵌入) | 已测 CPU 批量、macOS 窗口、C 与 WASM | 63 组 CPU 批量、100 轮资源替换、20 轮 Metal 回收和 5 对 GPUI 窗口。D3D11 与移动运行环境单列缺测 |

**阶段 4 的交付目标**是将包含 `idle` 和 `motion` 的完整角色一次导出为一份 `.zzr`。游戏加载一次，两个实例分别播放纯骨骼和带权重变形的动作，再互换动作。两条动作都与 SDK 快照直接编译的结果及迁移前的完整求值逐帧对照。原有七个骨骼样例同时通过性能检查。[整模阻塞清单](shared-playback-kernel/parity.md#整模阻塞清单)中已有成功动作不能因切换包格式而丢失。

## 迁移与复验顺序

1. **先固定可复现的对照。** 在更换实现前保留独立参考轨迹，先做阶段 2 的手动 Slider 用例和阶段 7 的视口路径检查。记录现状和期望，差异需单独裁定。不得将当前两条路径之一自动指定为正确答案。
2. **按能力迁移。** 顺序见[阶段 2 的五批改动](shared-playback-kernel/migration.md#阶段-2-迁移骨架准备与变形)。每批一起修改 Eval、完整预览和紧凑播放的调用方，并复跑受影响的阶段 0 至 4 检查。移除旧规则后再进入下一批。
3. **补齐混合与编辑。** 阶段 5 和 6 复用同一动作计划与执行顺序。阶段 7 的缓存、观察和交互测试随每批更新。先补齐使合法工程无法编译的能力，再移除异常回退，保留正常的编辑和拾取。
4. **复验交付。** 用同一候选版本完成阶段 8 和[逐项验收](shared-playback-kernel/verification.md#完成判定)。记录代码缺口、验证缺口与平台限制。任一阶段仍有计划内实现缺口时保持实施中。

## 验收与回退

- [功能一致性验收](shared-playback-kernel/parity.md) 核对迁移前参考、快照和游戏加载结果，按模型跟踪每一条已有动作。
- [性能回归判定](shared-playback-kernel/performance.md) 给出起点测量、同机复测线、每实例内存、复杂度及真实负载。
- [测试入口、合并与回退](shared-playback-kernel/verification.md) 列出各阶段要提交的证据、当前可用命令和回退范围。
