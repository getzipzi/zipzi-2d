# 函数属性与求解样例

## 从 SmileResponse 提取 Soften

[soften-v53.zipzi](soften-v53.zipzi) 只移动 `eyeRatio`，保留父级的 `narrow` 和 `cheek`。用下列命令生成到新文件。重新生成时以图和求值结果作比较，归档元数据可能变化。

```sh
mkdir -p target/python/scratch
cargo run --locked -p zipzi-sdk --example function_roundtrip -- fixtures/function/scalar/smile-v53.zipzi target/python/scratch/soften-v53.zipzi soften
shasum -a 256 fixtures/function/properties/soften-v53.zipzi
```

提交文件的 SHA-256 为 `81e659bec8642423a8ce6be33814a23aa65dcf4fef00cc606ab9356aee30f3e5`。

- 输入 `gain = 1.4`、`strength = 0.5` 时，Soften 返回 1.2。
- 输入 `smile = 1`、`strength = 0.5` 时，SmileResponse 返回 0.75 和 0.5。
- 角色输入 Joy 为 1、EyeOpen 为 0.5、Smile 为 0 时，Smile 到达 0.8，EyeOpen 与 Cheek 都到达 0.4。生成命令中 EyeOpen 的起始值为 1，所以终值为 0.8。

[SDK 样例 A 对照](../../../crates/zipzi-sdk/tests/function_properties.rs)同时覆盖精确选区和包含上游。[两次保存重开测试](../../../crates/zipzi-project/tests/function_native/stages.rs)检查图、资源和宿主记录。

## 一次调用驱动参数与局部旋转

[turn-v53.zipzi](turn-v53.zipzi) 由 Joy 工程生成。HeadTurn 的 x 为 0.5 时，amount 覆盖 Amount 到 0.5，turn 输出 10°。Head 的局部基础角为 10°，应用权重为 0.5，得到 15°。断开旋转后 Amount 不变。对照[二维权重表](../scalar/grid-v53.zipzi)可验证样例 B 的 EyeOpen 为 0.92。

```sh
cargo run --locked -p zipzi-sdk --example function_roundtrip -- fixtures/function/playback/joy-v53.zipzi target/python/scratch/turn-v53.zipzi turn
shasum -a 256 fixtures/function/properties/turn-v53.zipzi
```

提交文件的 SHA-256 为 `505a6e78c787e7970ed5545d8786a2810ee3f29e74908a99f321fd0478b555d5`。[双目标集成测试](../../../crates/zipzi-sdk/tests/function_properties.rs)对比直接采样、播放、追踪和重开。

## 表情按激活时间调用共享函数

[happy-v53.zipzi](happy-v53.zipzi) 保留 SmileResponse，解除角色直连的眼睛与脸颊应用。Happy smile 和 Happy reprise 各持有一处 face 调用，读取进入表情队列时的 Smile。将 Smile 设为 0.8，EyeOpen 设为 1，Cheek 设为 0。在 0、0.5、1 秒，眼睛和脸颊分别为 (1, 0)、(0.8, 0.4)、(0.6, 0.8)。[调度测试](../../../crates/zipzi-animation/tests/motion_preview/expression_schedules.rs)覆盖重复激活与回拖。

```sh
cargo run --locked -p zipzi-sdk --example function_roundtrip -- fixtures/function/scalar/smile-v53.zipzi target/python/scratch/happy-v53.zipzi happy
shasum -a 256 fixtures/function/properties/happy-v53.zipzi
```

提交文件的 SHA-256 为 `5aca96c61ec253a9bed37d3c2a09951ec5f10545d188d90495a6672f46902a4f`。

## 在 IK 与世界空间约束之间调用 LookAt

[look-at-v53.zipzi](look-at-v53.zipzi) 从 Joy 工程增加一个部件和三步求解。Head IK 把局部角度从 0° 变为 15°。LookAt 先加 5°，再乘 0.5，得到 Eye 的 10°。Lid 取 Eye 增量的一半。最后的 Copy eye 在世界空间读取更新后的 Eye，Observer 得到 10°。把 LookAt 拖至列表首行，Eye、Lid 与 Observer 依次变为 2.5°、1.25° 和 2.5°。撤销恢复原结果。

```sh
cargo run --locked -p zipzi-sdk --example function_roundtrip -- fixtures/function/playback/joy-v53.zipzi target/python/scratch/look-at-v53.zipzi look
shasum -a 256 fixtures/function/properties/look-at-v53.zipzi
```

提交文件的 SHA-256 为 `6e057e4bafab2ad32649f650e5b1d400b7499303ed32adda55de09bb39ea4cb2`。[SDK 测试](../../../crates/zipzi-sdk/tests/function_properties.rs)同时检查前置步骤、跨部件引用、镜像父骨、非活动读数与追踪一致性。
