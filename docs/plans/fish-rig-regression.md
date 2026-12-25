# 第三阶段 · 大肥鱼双链回归

[返回实施方案](warp-skinning.md) · [真实工程测试](../../crates/zipzi-rust/tests/shared_kernel/fish.rs)

以美术已验收的双链工程作为后续单链转换的基准。保留原始工程，测试只读打开，工作目录和独立播放包均为临时数据。真实模型及逐顶点数据只留在本地。

审阅光标跟随请打开 [大肥鱼-单链-驱动修正.zipzi](../../target/fish-regression/大肥鱼-单链-驱动修正.zipzi)。[驱动修正](#光标跟随与驱动修正)保留旧单链作为逐帧基准。

## 如何复验

本次使用 `大肥鱼-physics-constraint.zipzi`，文件 SHA-256 为 `11a6fc8b6bffc2c724dec5984efa32c0c78ab3d253666f150acc41f8af1efd04`。可通过环境变量指定任意绝对路径。

```sh
export ZIPZI_FISH_PROJECT="$HOME/大肥鱼-physics-constraint.zipzi"
cargo test --locked -p zipzi-rust --features sdk --test shared_kernel fish_dual_chain -- --ignored --nocapture
```

要保留逐帧几何，在命令前设置 `ZIPZI_FISH_CAPTURE` 为新的绝对 CSV 路径。先创建父目录，测试拒绝覆盖已存在的文件。只使用通过全部断言的输出。按动作、帧号、Mesh ID、顶点 ID 联合定位，最后两列为最终模型坐标 X、Y。比较时按 ID 对应，允许绘制顺序改变。当前验收数据位于本地 `target/fish-regression/dual.zip`，包含 `dual.csv` 和位移统计 `peaks.csv`。清理 target 前请单独保留基准。

没有模型时以下用例也能独立运行，覆盖隐藏父 Warp、嵌套 Warp、Glue 和遮罩。

```sh
cargo test --locked -p zipzi-rust --features sdk --test shared_kernel hidden_warp_ancestors_supply_glue_and_mask_geometry
```

## 回归范围

原工程有 135 根骨骼、44 个骨骼物理约束、44 个局部传递约束。目标覆盖 63 个逐顶点蒙皮 Mesh 和 10 个蒙皮 Warp 下的 65 个子 Mesh。每帧比较 128 个 Mesh、14,318 个顶点，三组共 3,908,814 个顶点样本。包含只供依赖读取的几何。

工程未附本测试所需的动作。每组新建播放器，按 60 Hz 输入 0 至 90 帧。第 0–9 帧静止，10–19 帧升至正峰，20–34 帧保持，35–46 帧反向，47–59 帧保持，60–69 帧回中，70–90 帧观察余摆。综合动作包含角度、身体、位移、倾斜、呼吸和双眉。下表给出所有目标点相对同动作首帧的最大移动距离，单位为模型单位。

| 动作 | 观察重点 | 峰值帧 | 最大位移 |
| --- | --- | ---: | ---: |
| turn | AngleX 急停、反向、发梢惯性 | 58 | 982.223736 |
| mix | 多项叠加、尾部与发束 | 74 | 1054.551411 |
| ear | 左右眉反向驱动耳朵 | 60 | 274.068374 |

测试额外固定以上三个停帧的最大位移，容差 0.01。用 turn 第 15 帧的 ParamAngleX（13.912818）和 ear 第 30 帧的 LControl（0.99328744）检查参数物理。跨执行路径的同帧坐标逐点精确比较。独立包检查 44 个弹簧偏移。连续播放后回跳到第 28 帧，再在两条 Timeline 中从头回放到同一帧。

### 播放历史

- 以 MotionPreview 的绝对时钟与 SDK、独立包的 Timeline 为三方基准。按同一时间表提交参数，比较参数、预览骨架、可见几何和包含隐藏对象的观察结果。
- 直接向 Instance 写参数的路径也运行相同动作，在 SDK 与解码后的包之间对照。Instance 初始化时积分零时刻，Timeline 会隔离显示用的零时刻采样。两者历史不同，不混用两套输出。前期方案评审的单链原型用过 Instance，正式单链转换仍须重新对照本基准。
- 本轮验证 CPU 几何与物理。未比较 GPU 像素、手工编辑过程或性能。大肥鱼同时采用两种蒙皮方式，尚未覆盖同一顶点经两层蒙皮的 X1、X2 专项场景。

## 修复说明

原工程包含 38 条 Glue。SDK 首帧会在隐藏 Warp 的空晶格上取点。播放计划在需要 Glue 时保留隐藏网格，遮罩也要读取隐藏源。准备场景时沿相关网格的父链标记必须求值的变形器，按原可见性规则输出画面。没有 Glue 时只额外保留遮罩源所需的父级。该修复不改变工程格式或骨骼求解。

## 第五阶段 · 单链复验

```sh
mkdir -p target/fish-regression
export ZIPZI_FISH_SINGLE_PROJECT="$PWD/target/fish-regression/大肥鱼-单链.zipzi"
uv run --locked python tools/fixtures/fish_single_chain.py "$ZIPZI_FISH_PROJECT" "$ZIPZI_FISH_SINGLE_PROJECT"
ZIPZI_FISH_CAPTURE="$PWD/target/fish-regression/single.csv" cargo test --locked -p zipzi-rust --features sdk --test shared_kernel fish_single_chain -- --ignored --nocapture
cmp target/fish-regression/dual.csv target/fish-regression/single.csv
```

转换器仅接受上面已人工审阅的原件哈希。其他工程、另存或改过的版本均拒绝转换。输出使用新路径。保留 74 根骨和 44 个 PhysicsConstraint，移除 61 根形变骨和 44 个传递约束及对应函数。以原形变根位置减去物理根的局部位置，分别校准 16 个链根。保留 63 个 Mesh、10 个 Warp 的局部绑定点和权重。左右耳各自保留控制骨。

回归实测覆盖 128 个 Mesh。三段 60 Hz 输入共 273 帧，3,908,814 条顶点记录与第三阶段 CSV 逐字节相同。跳转与重放均通过。时间取 Apple M4 上调试构建的 SDK timeline.advance_to 均值，含观察字段，排除写盘、加载和回放。双链 15.67 ms，单链 19.69 ms。测试与编译并行，仅供定位耗时，不代表发布帧率。

在骨骼属性中对驱动骨下方的链根打开「父级运动仅用于物理」，取当前设置姿势的父矩阵。转换工程已经写入校准值，关闭再打开会重新取值，检查时请用撤销恢复。骨骼工具保留物理姿势。权重工具选择已绑定的 Mesh 或 Warp，沿影响骨按 16 段投影到当前目标的父空间，检查曲线与权重范围。拖点反解沿用同一蒙皮姿势。

## 光标跟随与驱动修正

旧工程的头部驱动骨同时读取原始追踪量和参数物理输出。光标横移还会同时改变 AngleX、AngleZ、PositionX、PositionZ，叠加后的偏差随姿势变化，不能用统一减半来校准。

- 保留光标映射和参数物理。头部只读取一次 ParamAngleZ，前发、后发和耳朵分别在同级骨上读取 ParamAngleX/Y。以两轴各 −30、0、30 的九个组合采样父 Warp，按三束刘海、两侧外层后发、两耳的平均根部位移设置关键形。两耳的 LControl、RControl 仍分别生效。
- 去掉头部和尾部的直接 Position 输入。身体转动、胸腔和髋部位移按各自的父级变形校准。保留呼吸、倾斜和尾巴独立的 AngleX 响应。
- ParamBodyAngleRX、ParamBodyAngleX2、HipAngleX2 属于 BlendShape，骨骼网格只接受普通参数。原有三个物理节点各增加一个以 Bone 开头的普通输出，沿用同一节点的方向、倍率和权重。单独手调 BlendShape 滑块时，这些输出不会同步复制滑块值。骨骼物理仍为 44 个约束，16 个中性蒙皮参考系与权重保持不变。

### 如何审阅

用本分支的 Editor 打开驱动修正版，开启光标跟随。先从中央水平移到最右，停住后反向，再走四个对角。看前后发根能否分别跟随头部、发梢能否在急停后回摆。单独拖动双眉检查左右耳，再单独拖 PositionY 检查尾根。

下表为 60 Hz、第 10–19 帧从零匀速升至目标并保持到第 30 帧的实测值。距离取物理骨根与同一蒙皮根点经绑定参考系逆变换和父 Warp 变形后的位置之差，单位为模型单位。每格从旧单链到修正版。直骨中段和发梢仍可能偏离非线性曲面。

| 输入 | 中间刘海 | 右外层后发 | 尾根 |
| --- | ---: | ---: | ---: |
| AngleX = 30 | 306.7 → 6.6 | 538.2 → 16.2 | 43.5 → 43.3 |
| 光标 (1, 0) | 1005.2 → 24.8 | 1213.3 → 40.3 | 282.9 → 44.0 |
| 光标 (1, −1) | 1179.0 → 21.2 | 1411.7 → 45.5 | 471.3 → 41.5 |
| 光标 (−1, −1) | 1181.6 → 27.3 | 1330.6 → 15.6 | 474.7 → 41.6 |

五个光标方向的测试检查中间刘海、两侧外层后发、两耳和尾根，第 30 帧容差 70。修正后惯性减弱。以光标 (1, 0) 为例，中间刘海末骨在蒙皮空间相对初始方向的角度在第 20、30、60 帧分别为 −8.88°、1.60°、−0.07°。摆幅仍待美术审阅。

### 生成和复验

不传 `--correct-drivers` 仍生成第五阶段基准。下列命令使用新的输出路径，双链对照只用于检查驱动相同的两套工程是否产生一致几何。

```sh
mkdir -p target/fish-regression
export ZIPZI_FISH_PROJECT="$HOME/大肥鱼-physics-constraint.zipzi"
export ZIPZI_FISH_CORRECTED_PROJECT="$PWD/target/fish-regression/大肥鱼-单链-驱动修正.zipzi"
export ZIPZI_FISH_DUAL_REFERENCE="$PWD/target/fish-regression/大肥鱼-双链-驱动对照.zipzi"
uv run --locked python tools/fixtures/fish_single_chain.py --correct-drivers --dual-reference "$ZIPZI_FISH_DUAL_REFERENCE" "$ZIPZI_FISH_PROJECT" "$ZIPZI_FISH_CORRECTED_PROJECT"
cargo test --locked -p zipzi-rust --features sdk --test shared_kernel fish_corrected_cursor -- --ignored
ZIPZI_FISH_CAPTURE="$PWD/target/fish-regression/corrected.csv" cargo test --locked -p zipzi-rust --features sdk --test shared_kernel fish_corrected_drivers -- --ignored
ZIPZI_FISH_CAPTURE="$PWD/target/fish-regression/dual-corrected.csv" cargo test --locked -p zipzi-rust --features sdk --test shared_kernel fish_driver_reference -- --ignored
cmp target/fish-regression/corrected.csv target/fish-regression/dual-corrected.csv
```

修正版沿用三段动作的检查帧。turn 第 58 帧的最大位移为 380.035622，mix 第 74 帧为 392.483363，ear 第 60 帧为 274.068388。与旧单链相比，三个首帧的全部目标顶点坐标保持一致。使用相同驱动的修正版单链和双链对照共 273 帧、3,908,814 条顶点记录，两个 CSV 逐字节一致。
