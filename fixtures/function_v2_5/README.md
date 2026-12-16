# Function v2.5 · Joy 驱动小猫

[joy-v55.zipzi](joy-v55.zipzi) 从 [blink-v54.zipzi](../function_v2/blink-v54.zipzi) 的副本制作，保留 Happy、Idle 和共用的 Blink。新增 Joy 输入和两个具名组合函数。先保存读取 Smile 的调用，再保存写入 Smile 的调用，用来检查依赖顺序。

## 在建模里试用

1. 打开工程，拖动 Joy。右侧可编辑框保留输入值，参数名称旁的箭头显示联动结果。
2. 双击 Smile 的名称，在下方面板查看两条贡献。HappyFace 将 `0.8 × Joy` 加到 Smile。NarrowEyes 再将 EyeOpen 乘以 `1 − 0.5 × Smile`。每次混合后按参数范围归一化。
3. 将 Joy 设为 1，保持 Smile 的输入为 0。将 EyeOpen 手动拉到 0.5，箭头应显示 0.3。拉到 0 时眼睛仍会完全闭合。
4. 双击 Joy，在 Smile 的加法行将源键从 0.8 改为 0.4。EyeOpen 输入为 1 时，结果从 0.6 变为 0.8。撤销一次恢复。改应用权重只影响本次应用。
5. 在 Smile 横轴断开 EyeOpen 的乘法应用，原有六个眼部网格恢复直接读取 EyeOpen。撤销后重新跟随。

| Joy | Smile 输入 | EyeOpen 输入 | Smile 结果 | EyeOpen 结果 |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 0 | 1 | 0 | 1 |
| 0.5 | 0 | 1 | 0.4 | 0.8 |
| 1 | 0 | 1 | 0.8 | 0.6 |
| 1 | 0 | 0.5 | 0.8 | 0.3 |
| 1 | 0.4 | 1 | 1 | 0.5 |

## 验证存储与回退

从仓库根目录运行。示例只写新文件。保留 v54 原件供旧构建打开。

```sh
work=$(mktemp -d)
cargo run --locked -p zipzi-sdk --example function_roundtrip -- fixtures/function_v2_5/joy-v55.zipzi "$work/edited.zipzi" edit-joy
cargo run --locked -p zipzi-sdk --example function_roundtrip -- "$work/edited.zipzi" "$work/reopened.zipzi"
```

两次都应读到 Smile 0.4 和 EyeOpen 0.8。交叉验证还使用过单独保留的 Rust 示例构建和重新编译的本地 Python SDK。前者将源键改为 0.4，后者验证结果再改回 0.8，撤销、重做、另存。前者重新读取后，EyeOpen 为 0.6，Happy 和 Idle 保留原有 Blink 采样。

[原生工程测试](../../crates/zipzi-project/tests/function_native/controls.rs)还检查第七个网格、局部传值、同一调用的骨骼输出、循环、权重、首键、Repeat 和两次重开。[SDK 测试](../../crates/zipzi-python/tests/test_kernel.py)用 `QueryFunctionControls` 与纯采样对照。[原生窗口测试](../../crates/zipzi-editor/acceptance/screenshots/function_scene.rs)捕获 Joy 两端的实际画布。
