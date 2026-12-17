# Function v5 样例

## 从 SmileResponse 提取 Soften

[soften-v53.zipzi](soften-v53.zipzi) 只移动 `eyeRatio`，保留父级的 `narrow` 和 `cheek`。用下列命令生成到新文件。重新生成时以图和求值结果作比较，归档元数据可能变化。

```sh
mkdir -p target/python/scratch
cargo run --locked -p zipzi-sdk --example function_roundtrip -- fixtures/function_v4/smile-v53.zipzi target/python/scratch/soften-v53.zipzi soften
shasum -a 256 fixtures/function_v5/soften-v53.zipzi
```

提交文件的 SHA-256 为 `f774730baf353b80276d6f1aac8183410dbb7e91d22a79be9dbc41c0234d8068`。

- 输入 `gain = 1.4`、`strength = 0.5` 时，Soften 返回 1.2。
- 输入 `smile = 1`、`strength = 0.5` 时，SmileResponse 返回 0.75 和 0.5。
- 角色输入 Joy 为 1、EyeOpen 为 0.5、Smile 为 0 时，Smile 到达 0.8，EyeOpen 与 Cheek 都到达 0.4。生成命令中 EyeOpen 的起始值为 1，所以终值为 0.8。

[SDK 样例 A 对照](../../crates/zipzi-sdk/tests/function_v4.rs)同时覆盖精确选区和包含上游。[两次保存重开测试](../../crates/zipzi-project/tests/function_native/stages.rs)检查图、资源和宿主记录。
