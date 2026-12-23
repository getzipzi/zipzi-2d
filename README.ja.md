# Zipzi 2D

[English](README.md) · [简体中文](README.zh-CN.md) · 日本語

Zipzi 2D は macOS と Windows 向けのオープンソースの 2D モデリング・アニメーションエディターです。エディターと Python SDK を通じて AI エージェントと同じモデルを編集し、取り消し履歴を共有できます。

[Alpha 版をダウンロード](https://github.com/getzipzi/zipzi-2d/releases) · [Python SDK](crates/zipzi-python/README.md) · [Rust SDK](crates/zipzi-sdk/README.md) · [問題を報告](https://github.com/getzipzi/zipzi-2d/issues)

![Zipzi 2D のボーンアニメーションワークスペース](docs/editor-screenshot.webp)

https://github.com/user-attachments/assets/ce877505-4378-404c-b9a8-6233b4ee3d47

- **モデリングとアニメーション**。メッシュ、パラメーター、デフォーマ、BlendShapes、ボーンリグを編集し、モーション、表情、ポーズ、物理演算をプレビューできます。
- **ファイルの入出力**。PSD の読み込み、Live2D Cubism ランタイムパッケージの入出力、Spine の JSON・バイナリ骨格の読み込みと JSON の書き出しに対応します。対応範囲は形式とバージョンによって異なります。[対応形式と SDK の機能](crates/zipzi-python/CAPABILITIES.md)

現在は Alpha 版です。API やプロジェクト形式は変更される場合があります。提供ビルドはリリースノートをご覧ください。

## Python SDK クイックスタート

CPython 3.14 の仮想環境で、用途に合ったコマンドを実行します。

| 用途 | インストール | 開始方法 |
| --- | --- | --- |
| 対応エディターで開いているモデルを編集 | `python -m pip install --pre zipzi` | `zipzi.connect()` |
| ローカル Runtime でスクリプトを実行 | `python -m pip install --pre zipzi-native` | `zipzi.local()` |

AI エージェントに、開いているモデルのメッシュを調べ、名前の変更を一度に取り消せるように適用するよう頼めます。[セットアップと最初のスクリプト](crates/zipzi-python/client/python/zipzi/docs/getting-started.md) · [メッシュ命名の例](docs/references/mesh-naming.md)

## 開発への参加

問題を報告するときは、ビルドのバージョン、プラットフォーム、再現手順を添えてください。[Issue 一覧](https://github.com/getzipzi/zipzi-2d/issues)

## 開発

Rust 1.100.1 以降、uv 0.10.7 以降、CPython 3.14 が必要です。リポジトリのルートで実行します。

```sh
uv sync --locked
uv run --locked python tools/dev.py editor run
```

[開発環境](AGENTS.md) · [リポジトリ構成](MONOREPO.md) · [ドキュメント一覧](docs/README.md)

## テスト

変更をカバーする最小限のテストを選びます。[テストコマンド](AGENTS.md#choose-focused-tests) · [対象範囲と CI](tools/README.md#test-coverage)

## ライセンスと第三者の権利

SDK コンポーネントは [MIT](LICENSE-MIT)、エディターコンポーネントは [GPL-3.0-only](LICENSE-GPL-3.0) で提供されます。[LICENSING](LICENSING.md) に適用範囲と共有ファイルの出典を記載し、[第三者に関する通知](THIRD_PARTY_NOTICES.md)に依存ライブラリとベンチマークの例外事項を記載しています。

Live2D、Cubism、Live2D Cubism SDK、Cubism Core、Cubism Native Framework、および関連するサンプルデータは、Live2D Inc. および／または各権利者が所有、またはライセンスを提供しています。本プロジェクトは独立しており、Live2D Inc. との提携関係はなく、同社の許可、承認、支援を受けたものではありません。「Live2D」「Cubism」の名称は相互運用性の説明にのみ使用しています。

本リポジトリは、プロプライエタリな Cubism Core バイナリ、Cubism SDK パッケージ、Live2D のサンプルモデル素材を配布しません。Live2D の素材を使用するソフトウェアを取得、ビルド、リンク、公開、配布する場合、利用者は [Live2D Proprietary Software License Agreement](https://www.live2d.com/eula/live2d-proprietary-software-license-agreement_en.html)、[Live2D Open Software License Agreement](https://www.live2d.com/eula/live2d-open-software-license-agreement_en.html)、適用される[サンプルデータの利用条件](https://www.live2d.com/eula/live2d-sample-model-terms_en.html)など、すべての適用条件を遵守する責任があります。本リポジトリの MIT ライセンスは、第三者のソフトウェア、モデル、アートワーク、商標、その他の素材に関する権利を付与しません。
