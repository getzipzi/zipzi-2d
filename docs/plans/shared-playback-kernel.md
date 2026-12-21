# Editor、SDK 与游戏共享的高性能播放内核

**状态**　整模包、混合播放和三个渲染后端已接入。Editor 已在无需拾取和额外观察的播放请求中接入紧凑帧。跨代历史采用重放。部分平台缺少实机验收。基线为 `codex/zipzi-rust` 的 `7229bacec`。详见[实现与验证记录](shared-playback-kernel/results.md)。下文保留各阶段的完整验收条件。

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

[阶段 0 至 4](shared-playback-kernel/migration.md) 完成首次整模交付。[阶段 5 至 8](shared-playback-kernel/integration.md) 扩展复杂播放、编辑器和宿主接入。点击阶段编号可直接查看任务和退出条件。

| 阶段 | 交付内容 | 验收重点 |
| --- | --- | --- |
| [0](shared-playback-kernel/migration.md#阶段-0-固定基线和整模阻塞清单) | 固定基线和整模阻塞清单 | 每个已有成功动作都能追溯到所属模型及回放参考 |
| [1](shared-playback-kernel/migration.md#阶段-1-确定共享接口和时间语义) | 确定共享接口和时间语义 | 先确定整模输入、四类身份、时钟和借用帧接口 |
| [2](shared-playback-kernel/migration.md#阶段-2-迁移骨架准备与变形) | 迁移骨架准备与变形 | 下移已有准备逻辑，保住无变形路径的速度 |
| [3](shared-playback-kernel/migration.md#阶段-3-验证整模播放和裁剪) | 验证整模播放和裁剪 | 在内存中验证全部动作、皮肤、独立实例及 Spine 裁剪 |
| [4](shared-playback-kernel/migration.md#阶段-4-切换整模文件和游戏入口) | 切换整模文件和游戏入口 | 一次切换工具、加载器、调用方和样本，完成首次交付 |
| [5](shared-playback-kernel/integration.md#阶段-5-混合输入和物理步进) | 混合输入和物理步进 | 按相同策略验证事件、打断、快照恢复与回滚 |
| [6](shared-playback-kernel/integration.md#阶段-6-混合模型和合成) | 混合模型和合成 | 分批接入控制、Function、形变、遮罩和离屏合成 |
| [7](shared-playback-kernel/integration.md#阶段-7-接入-sdk-和-editor) | 接入 SDK 和 Editor | 打通增量编译、资源生命周期和实际 UI 验收 |
| [8](shared-playback-kernel/integration.md#阶段-8-批量播放和跨平台嵌入) | 批量播放和跨平台嵌入 | 测多模型负载、设备提交和平台适配 |

**阶段 4 的交付目标**是将包含 `idle` 和 `motion` 的完整角色一次导出为一份 `.zzr`。游戏加载一次，两个实例分别播放纯骨骼和带权重变形的动作，再互换动作。两条动作都与 SDK 快照直接编译的结果及迁移前的完整求值逐帧对照。原有七个骨骼样例同时通过性能检查。[整模阻塞清单](shared-playback-kernel/parity.md#整模阻塞清单)中已有成功动作不能因切换包格式而丢失。

## 验收与回退

- [功能一致性验收](shared-playback-kernel/parity.md) 核对迁移前参考、快照和游戏加载结果，按模型跟踪每一条已有动作。
- [性能回归判定](shared-playback-kernel/performance.md) 给出起点测量、同机复测线、每实例内存、复杂度及真实负载。
- [测试入口、合并与回退](shared-playback-kernel/verification.md) 列出各阶段要提交的证据、当前可用命令和回退范围。
