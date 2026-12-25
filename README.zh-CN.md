# Zipzi 2D

[English](README.md) · 简体中文 · [日本語](README.ja.md)

Zipzi 2D 是面向 macOS 和 Windows 的开源 2D 建模与动画编辑器。你和 AI agent 可以通过编辑器和 Python SDK 编辑同一个打开的模型，共用撤销历史。

[下载 Alpha 版](https://github.com/getzipzi/zipzi-2d/releases) · [Python SDK](crates/zipzi-python/README.md) · [Rust SDK](crates/zipzi-sdk/README.md) · [反馈问题](https://github.com/getzipzi/zipzi-2d/issues)

![Zipzi 2D 骨骼动画工作区](docs/editor-screenshot.webp)

https://github.com/user-attachments/assets/ce877505-4378-404c-b9a8-6233b4ee3d47

- **建模与动画**。编辑网格、参数、变形器、BlendShapes 和骨骼绑定，预览动作、表情、姿态与物理效果。
- **文件交换**。支持导入 PSD，导入和导出 Live2D Cubism 运行时资源包，导入 Spine JSON 或二进制骨架并导出 JSON。支持范围取决于格式和版本。[格式与 SDK 能力](crates/zipzi-python/CAPABILITIES.md)

Zipzi 2D 目前处于 Alpha 阶段，API 和工程格式可能变更。可用的平台构建见发布说明。

## Python SDK 快速开始

使用 CPython 3.14 虚拟环境，按需要选一条安装命令。

| 用途 | 安装 | 入口 |
| --- | --- | --- |
| 编辑兼容版本的编辑器中已打开的模型 | `python -m pip install --pre zipzi` | `zipzi.connect()` |
| 通过本地 Runtime 独立运行脚本 | `python -m pip install --pre zipzi-native` | `zipzi.local()` |

可以让 coding agent 查看当前模型的网格，并把重命名合并成一次可撤销的编辑。[安装与入门](crates/zipzi-python/client/python/zipzi/docs/getting-started.md) · [网格命名示例](docs/references/mesh-naming.md)

## 参与贡献

反馈问题时请附上构建版本、平台和复现步骤。[问题跟踪](https://github.com/getzipzi/zipzi-2d/issues)

## 开发

使用 Rust 1.100.1 或更新版本、uv 0.10.7 或更新版本及 CPython 3.14。在仓库根目录运行。

```sh
uv sync --locked
uv run --locked python tools/dev.py editor run
```

[开发环境](AGENTS.md) · [仓库结构](MONOREPO.md) · [文档索引](docs/README.md)

## 测试

选择能覆盖改动的最小测试范围。[常用测试命令](AGENTS.md#choose-focused-tests) · [覆盖范围与 CI](tools/README.md#test-coverage)

## 许可证与第三方权利

SDK 组件使用 [MIT](LICENSE-MIT) 许可证；编辑器组件使用 [GPL-3.0-only](LICENSE-GPL-3.0)。[LICENSING](LICENSING.md) 说明适用范围和共享文件来源；[第三方声明](THIRD_PARTY_NOTICES.md)保留依赖项和基准测试的例外说明。

Live2D、Cubism、Live2D Cubism SDK、Cubism Core、Cubism Native Framework 及相关示例数据由 Live2D Inc. 和／或各自权利人拥有或授权。本项目独立开发，与 Live2D Inc. 无隶属关系，亦未获其授权、认可或赞助。「Live2D」和「Cubism」名称仅用于说明互操作性。

本仓库不分发专有 Cubism Core 二进制文件、Cubism SDK 包或 Live2D 示例模型素材。获取、构建、链接、发布或分发使用 Live2D 材料的软件时，用户须遵守所有适用条款，包括 [Live2D 专有软件许可协议](https://www.live2d.com/eula/live2d-proprietary-software-license-agreement_en.html)、[Live2D 开放软件许可协议](https://www.live2d.com/eula/live2d-open-software-license-agreement_en.html)和适用的[示例数据条款](https://www.live2d.com/eula/live2d-sample-model-terms_en.html)。本仓库的 MIT 许可证不授予任何第三方软件、模型、美术素材、商标或其他材料的权利。
