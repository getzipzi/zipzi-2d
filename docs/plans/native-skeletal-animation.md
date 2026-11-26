# Zipzi 原生骨骼动画与 Spine 数据导入

Zipzi 通过 Rust SDK 和 Editor 直接读取 Spine 3.5–3.8、4.0–4.3 的 JSON 或 .skel，以及配套 atlas，能按时间查询世界姿势，并把结果交给 Zipzi 原有的帧求值和绘制流程。正确性的判据是同一动作在同一时刻的骨骼矩阵、当前附件、绘制顺序和世界顶点。约束、网格变形和有状态物理分别验收，避免几种误差在整角色画面里相互抵消。

## 数据关系

| 对象 | 持有什么 | 求值时如何使用 |
| --- | --- | --- |
| Rig | 所属 Zipzi Part、骨骼、插槽、皮肤及附件的稳定 ID | 一个文档的第一版支持一个 rig，姿势和当前皮肤属于一次求值 |
| Bone | 父骨 ID、setup 平移、旋转、缩放、剪切、继承模式 | 编译父子顺序，在模型空间求二维仿射矩阵 |
| Slot | 一个骨 ID、setup 附件键、颜色、在 slots 中的位置 | 每次求值选择至多一个附件，空槽仍占一个绘制顺序位置 |
| Skin | 从 (slot, placeholder) 到 attachment 的映射 | 查选中皮肤，再回退到默认皮肤。离散轨道可显式清空槽 |
| Region / Mesh | 引用 atlas 页的原生 Mesh，刚性局部顶点或逐顶点骨权重 | 刚性附件使用槽骨矩阵，加权附件使用每个 influence 自己的绑定点 |
| Clip | 连续骨骼通道、离散附件键和事件 | 首键前沿用 setup，关键时刻归属新键，末键后保持。事件按时间区间单独读取 |

骨骼父子关系表达空间继承。slot 的数组位置表达默认叠放顺序，同一骨的多个 slot 可以与其他骨的 slot 交错。编辑器树里用于选择的文件夹和图标属于显示层。Zipzi 的预览沿用原生 Mesh 与 Part 的启用状态，附件轨道还会进一步限制哪些网格参与绘制。

## 求值与导入

1. `zipzi-spine` 识别源版本，读取 JSON 或带版本头的二进制，把约束、皮肤、曲线和变形通道归一化，再将名字和源顶点编号解析成原生 ID。导入和播放都由 Rust 实现。SpineSkeletonConverter 用于生成对照样本。
2. Atlas 页名解析到已有图像资产，并核对尺寸。区域旋转影响页 UV，裁边影响未裁切矩形中的位置。一个附件的图像路径、占位键和显示名允许不同。
3. 每次采样从 setup 出发。平移、旋转、剪切应用偏移，缩放应用因子并保留符号。连续通道支持线性、阶梯、逐分量 Bézier。导入时按十段线性折线编译 Spine 的 Bézier 采样，再交给 Zipzi 数值曲线求值。
4. Core 更新骨骼世界矩阵。FK 要覆盖镜像父骨、非均匀缩放、剪切以及五种继承模式。局部坐标、世界基向量和模型原点分别断言。每个加权顶点计算所有 influence 的加权世界点之和，保留源权重和每项绑定点。
5. 把选中附件、顺序、颜色和世界位置写入现有 DrawableFrame，再计算 Glue 与渲染顺序。未选中附件保留网格身份与顶点编号，清空索引以排除绘制、遮罩和 Glue 贡献。求值失败时保留上一帧。
6. 约束按数据中的顺序绑定到骨或目标槽。约束可能读取或写入世界矩阵，目标骨的写入会影响随后的后代和约束。需分别验证局部 / 世界、绝对 / 相对、镜像、负 mix、路径长度及蒙皮路径。物理另有上一帧状态，需要定义 reset、固定步长、顺播和跳转规则。

## 实施与验收

| 阶段 | 交付与判据 |
| --- | --- |
| 0 · 基线 | 可提交的合成小例始终运行。本机素材按需启用，保留源版本和归一化版本两套参考姿势，以模型单位比较世界坐标 |
| 1 · FK | 从 SDK 批量导入真实 JSON、atlas 和图像，采样单条动作。逐骨比矩阵，逐槽比附件与可见性，按四角对应关系比 Region 世界顶点。覆盖逆序查询、首末键和离散事件 |
| 2 · 蒙皮与附件动画 | 确认刚性和加权 mesh、旋转裁边 UV、超过四个 influence，接着实现 deform、linked mesh、换层、sequence 与皮肤依赖激活。分别比 UV、索引、世界顶点和 draw order |
| 3 · 约束 | 先单骨与双骨 IK，再 transform 和 path。用隔离案例检验约束顺序，再于完整角色中逐骨比矩阵 |
| 4 · 状态与创作 | 定义物理跳转和混合。增加原生持久化与 Editor 编辑、选择和预览。新格式须覆盖 v22 起的旧文档打开、保存为新版、重新打开，以及新 rig 与 clip 的往返 |

阶段 5 在统一原生创作模型方案中实施。v35 直接保存骨、槽、皮肤、附件和有序约束，独立骨链可共存于同一个 Part。[阶段 5 迁移和验收](unified-native-document.md#阶段-5-移除文档一级-rig)

本机样本位于 `models/local/spine-evaluation/`，相对路径、版本、动作、采样时间及工具版本都在 `manifest.json`。其中 `fk/fengfan_S` 的 `attack_left` 覆盖根骨镜像、四门炮的缩放曲线和旗帜换图。`weights` 及 `character/char000202` 用于逐顶点求值；完整角色还涉及约束与 deform。其余样本按 `two-bone-ik`、`path`、`deform-40`、`draw-order`、`sequence`、`skin`、`physics`、`stress` 分别验收。可选参考实现保存在 `third_party/spine-runtimes`，本机蒙皮对照测试使用该源码，保存的整角色基线由同版本参考实现生成。

## 使用与求值规则

- Editor 从文件菜单的 **Spine (.json, .skel)…** 选择原始 JSON 或二进制文件，也支持将骨架 JSON 或 .skel 拖入窗口。拖入 JSON 时通过顶层 skeleton.spine 和 bones 识别 Spine，通过 FileReferences.Moc 识别 Cubism 模型。导入器匹配同名 atlas，目录中只有一个 atlas 时也能识别。多页纹理随文档保存。被整体缩放的游戏纹理使用 atlas 声明的打包尺寸计算归一化 UV。
- 在 Animation 工作区的动作库选中动作，可播放、拖动时间或切换编辑和结果预览。面板支持选骨、编辑 setup TRS 和剪切，以及增删皮肤层。后加入的皮肤优先。骨骼设置和皮肤层通过原生 Draft 提交，可撤销、重做和保存。Mesh 和 Part 的模型启用状态影响动画输出，Modeling 的编辑器眼睛沿用工作区自己的显示规则。
- 文件级 Rust 入口是 `ProjectImporter::import_spine(path)`。向现有文档的 Part 导入时，在 SDK Draft 内调用 `Commands::import_spine(part, data, atlas, pages)`。参数 data 接受 JSON 文本或原始字节。一次工程导入处理一套 Spine 骨架。骨骼进入文档后按原生对象 ID 创作。
- `SkeletalClip::bind(document, name)` 可直接绑定重开的文档。`sample(t)` 返回局部骨姿势、槽选择和动画通道。`prepared_rig.pose_worlds(sample.pose(skin))` 查询约束后的矩阵。`evaluate_on` 在当前快照上生成 DrawableFrame。`events_between(previous, current)` 使用左开右闭区间，传入 None 时包含零时刻。
- Rust 的 `clip.player().advance_to(t, skin)` 保存弹簧历史。每步最多 1/60 秒，各物理约束按自己的 fps 积分。连续调用会落在指定检查点，换皮或向后跳转从头重放。单次查询从零开始。Editor 结果预览通过原生 MotionPreview 队列及其检查点播放，先按淡入淡出的权重混合局部姿势和连续通道，再做有序约束、物理和蒙皮。旋转按最短弧混合，离散附件、序列帧和绘制顺序在权重 0.5 切换。
- v25 首次持久化骨骼数据。v35 将骨骼数据写为原生对象，每个导入动作及其轨道归原生 Motion 库。v22–v34 均可打开并保存为 v35。SDK 和 Editor 的产物只依赖 Zipzi 自身实现。

## 从一个 JSON 字段跟到一帧

以 `animations.<clip>.bones.<bone>.rotate` 为例，导入器把骨名解析成原生 ID，将关键帧的时间、值、插值方式写进 RigClip。采样器按秒查找相邻键，再把角度加到 setup rotation。Core 先求 FK，再按约束顺序更新依赖骨，最后用得到的世界矩阵变换刚性顶点或每项蒙皮绑定点。动画求值与建模共用 DrawableFrame，附件选择、颜色和顺序会体现在同一帧里。

| 对照内容 | 源码 |
| --- | --- |
| 原生 rig、slot、skin、attachment 关系 | [骨架数据](../../crates/zipzi-contract/src/skeleton.rs) |
| Spine setup 与轨道的名字如何变成 ID | [附件导入](../../crates/zipzi-spine/src/regions.rs)、[动画导入](../../crates/zipzi-spine/src/clips.rs) |
| 时间、曲线、皮肤切换与混合 | [原生采样器](../../crates/zipzi-animation/src/skeletal.rs) |
| 世界矩阵、约束执行、蒙皮 | [FK](../../crates/zipzi-core/src/skeleton.rs)、[约束](../../crates/zipzi-core/src/skeleton/constraints.rs)、[帧求值](../../crates/zipzi-core/src/skeleton/rig.rs) |
| 如何读参考轨迹与定位第一处偏差 | [动作对照测试](../../crates/zipzi-sdk/tests/spine_fk.rs) |

## 验收结果

| 测试对象 | 已验证的结果 |
| --- | --- |
| FK 与网格 | 镜像和五种继承模式、刚性和加权顶点、裁边与旋转 UV、离散换图及显隐 |
| 附件与轨道 | 非单调 Bézier 手柄、相同时间的键、加权 deform、层叠皮肤、linked mesh、sequence 的纹理帧及绘制顺序 |
| 约束 | 单骨与双骨 IK、transform、路径和物理的顺序。合成案例把加权路径、transform、IK 和弹簧串联，在 reset 和倒带处断言世界矩阵 |
| 完整角色 | 11 个筛选样本。每个本机整角色对照验证归一化后的动作；通用对照器先保存和重开，再比活跃骨、世界矩阵、槽附件及世界顶点。皮肤样本覆盖两组组合 |
| 创作入口 | 原生动作队列交叉淡化及倒带。Editor 文件导入、选动作、半秒拖动、修改骨骼、换肤和撤销，断言实际呈现给视口的顶点 |

在本机归一化 4.3 参考轨迹上，`character/char000202` 最大顶点距离约 0.000383，`physics` 约 0.000523，`stress` 约 0.000362，单位均为模型单位。顶点绝对误差门限为 0.001。压力样本有世界坐标约 9563 万的控制骨；其最大矩阵分量绝对差为 115.603，约为该坐标的 1.21 ppm。该样本逐分量使用 `0.001 + 2e-6 × abs(reference)` 的矩阵门限，其余样本使用 0.001 的绝对门限。测试比较 CPU 几何和帧状态，未做 GPU 逐像素比较。

### 原始导出兼容性

3.5–3.7 的皮肤字典、3.x 的单条归一化 Bézier 和最短路径旋转、旧版分组约束、linked mesh 和 deform 都在导入时转换。二进制读取器按版本处理字符串表、权重、序列帧、约束索引和紧凑标志，保留文件里的浮点精度。4.3 同时识别官方编辑器的统一约束布局和转换器写出的分组布局。原生 4.3 JSON 保留变换约束中属性的书写顺序。

自动测试使用 `fixtures/spine_compat/source-3.7.json` 的自制小骨架。各 `reach-X.Y.skel` 由 SpineSkeletonDataConverter 的 `-v X.Y.0` 选项生成，`reach-editor-4.3.skel` 按官方 4.3 的布局构造。测试通过 SDK 校验半程姿势、换图和事件。官方样例 goblins、stretchyman、vine 另做 4.3 JSON 与二进制逐顶点对照。可选本机测试把 11 个原始导出导入后保存、重开并与**源版本**参考轨迹比对。region 的四角按版本对应。原始样本的最大顶点距离为 character 0.00211、sequence 0.00402、physics 0.02395，其余均小于 0.001 个模型单位。三者的回归上限分别为 0.003、0.005、0.025。stress 的矩阵分量门限为 `0.001 + 2.1e-6 × abs(reference)`。这些门限与上面的归一化 4.3 对照分别维护。

Spine 编辑器工程和向已有骨骼的文档导入另一套 Spine 骨架属于其他交付范围。剪裁附件、使用非黑暗色的双色槽和 slider 约束会返回明确的导入错误。双色槽的暗色在 setup、动画键及其 Bézier 控制点上始终为黑时，导入器保留亮色曲线。

### Brown Dust 2 文件导入回归

首次排查使用 25 个 Spine 4.2.43 骨架。修复后，导入成功数从 16 增至 23，这 23 个骨架的 1883 个动作均在起点和半程生成了帧。两个失败样本分别在动画和设置姿势中使用了非黑暗色。

日常回归使用[仓库内的三个精简样本](../../fixtures/spine_compat/dating)。每个样本都有可读的 JSON 和对应的 4.2.43 二进制，共用一份 atlas 和一张 2×2 测试纹理。两种格式都通过 `ProjectImporter::import_spine` 读取。

| 样本 | 取自原始案例的特征 | 测试断言 |
| --- | --- | --- |
| `neutral-tint` | `illust_dating6` 的中性暗色和亮色透明度曲线、`illust_dating10` 的未绑定换图键、`illust_dating21` 的负骨长 | 保留 −122.18 的骨长，曲线中点透明度约 0.625，换到未绑定附件时隐藏，切回时恢复 |
| `animated-dark` | `illust_dating3` 的动画键使用暗色 `6a4949` | 导入错误指出动作、槽和 `rgba2` 轨道 |
| `setup-dark` | `illust_dating17` 的槽 `BG2` 在设置姿势中使用白色暗色 | 导入错误指出槽 `BG2` |

样本的二进制由相邻 JSON 通过 SpineSkeletonDataConverter 的 `-v 4.2.43` 生成。`setup-dark.skel` 的槽暗色字段按 4.2 布局写为 `00 ff ff ff`（白色），转换器输出的 `ff ff ff ff` 在该格式中表示无暗色。

### 复现

```sh
cargo test --locked -p zipzi-core --test skeletal_rig
cargo test --locked -p zipzi-project --test native_compatibility --test spine_bones
cargo test --locked -p zipzi-spine
cargo test --locked -p zipzi-sdk --test authoring spine_fk::
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration skeletal_motion_import_edit_skin_and_undo
# 本机整角色基线
cargo test --locked -p zipzi-sdk --test authoring spine_fk:: -- --include-ignored --nocapture
# 仓库内的 Spine 4.2.43 文件导入回归
cargo test --locked -p zipzi-project --test spine_dating
# 逐网格运行参考实现，另需 Node 24+ 与本机参考源码
cargo test --locked -p zipzi-spine -- --ignored --nocapture
```
