# Zipzi 2D

[English](README.md) · [简体中文](README.zh-CN.md) · 日本語

**AI と一緒に制作する、オープンソースの 2D モデリング・アニメーションツール。**

あなたの創作を、AI エージェントがモデリング作業でサポートします。Zipzi はデスクトップエディターと Python API をつなぎ、あなたとエージェントが同じモデルを確認・編集し、取り消し履歴を共有しながら作業を引き継げるようにします。

Zipzi 2D は Live2D Cubism のパラメーターベースのモデリングと Spine のボーンアニメーションに対応し、それぞれの制作手順に合わせたワークスペースレイアウトを備えています。エディターは Rust と GPUI で開発され、名前は広東語の「摺紙」（*zip3 zi2*、折り紙の意味）に由来します。

[**Alpha をダウンロード**](https://github.com/getzipzi/zipzi-2d/releases) · [Python SDK](crates/zipzi-python/README.md) · [問題を報告](https://github.com/getzipzi/zipzi-2d/issues) · [開発への参加](#開発への参加)

![Zipzi 2D エディターのモデリングワークスペース](docs/editor-screenshot.png)

> **開発初期段階：**安定版はまだありません。API やファイル形式は変更される可能性があります。エディターは macOS と Windows に対応しています。

- **オープンソースで商用利用にも対応** — オープンソースのエディターと MIT ライセンスの SDK で、モデルを制作・調整し、商用プロジェクトに利用できます。
- **ネイティブで高性能** — Rust と GPUI で構築。メモリ使用量を抑えながら、複雑なモデルや高密度のメッシュも快適に編集できます。
- **AI エージェントに対応** — ゼロからの制作、AI との共同モデリング、既存モデルの読み込みと調整ができます。

https://github.com/user-attachments/assets/ce877505-4378-404c-b9a8-6233b4ee3d47

## あなたのエディターと AI エージェントで、ひとつのモデルを。

AI コーディングエージェントに、やりたいことを伝えてください。エージェントは Python SDK でモデルを調べ、レンダリング画像を見て編集します。変更はエディターで確認でき、取り消すこともできます。同じドキュメントと取り消し履歴を共有して作業できます。

### Python SDK クイックスタート

**CPython 3.14** の仮想環境を有効にし、用途に応じてどちらかのコマンドを実行してください。環境の作成方法と最初のスクリプトは[入門ガイド](crates/zipzi-python/client/python/zipzi/docs/getting-started.md)で確認できます。

**エディターなしで実行する場合**は、`zipzi.local()` でプロジェクトを作成・処理できます。対応する Python クライアントも一緒にインストールされます。

```sh
python -m pip install --pre zipzi-native
```

**エディターに接続する場合**は、`zipzi.connect()` で互換性のあるエディターで開いたモデルを操作できます。必要なのは Python クライアントだけです。

```sh
python -m pip install --pre zipzi
```

Python を実行できるコーディングエージェントなら、Zipzi 専用の MCP サーバーやスキルを追加せずに SDK を使えます。エディターなしで試す場合は、次のように依頼できます。

> Zipzi Python SDK でプロジェクトを作り、範囲が −30 から 30 の Angle パラメーターを追加してください。新しいファイルに保存し、開き直して範囲を確認してください。

パッケージには[ワークフローガイド](crates/zipzi-python/client/python/zipzi/docs/guide.md)と[実行可能なレシピ](crates/zipzi-python/client/python/zipzi/docs/recipes.py)が含まれています。`zipzi.describe("Session.query").format()` でインストール済みの API を確認できます。

### 最初のコード：AI にすべてのメッシュをわかりやすく命名してもらう

**あなたが依頼し、AI エージェントがコードを書いて実行します。**以下の例は AI コーディングエージェントが生成し、起動中のエディターに接続して検証したものです。エージェントが Python SDK をどう使うかを示しています。自分でスクリプトを書く必要はありません。希望を伝え、エディターで結果を確認するだけです。

エージェントへの依頼：**「各メッシュを見て、わかりやすい名前を付けて。」**

[Python クライアント](crates/zipzi-python/client/python/zipzi/docs/getting-started.md)をインストールし（CPython 3.14 が必要）、GPU 観察機能に対応したエディターを起動してモデルをひとつ開きます。画像を読み取れるコーディングエージェントが、次の 2 段階を実行できます。

**1. エージェントが各メッシュを観察します。**生成したスクリプトが、テクスチャ付きモデル上で対象メッシュのワイヤーフレームを強調した画像と、命名用の JSON 一覧を出力します。`observe` が画像を提供し、エージェントが意味を読み取ります。

```python
import json
from pathlib import Path
from uuid import uuid4

import zipzi
from zipzi import values as v
from zipzi.docs.recipes import observation_packets, read_all

output = Path("mesh-review-" + uuid4().hex[:8]).resolve()
output.mkdir()

with zipzi.connect() as runtime:
    sessions = runtime.sessions.list()
    if len(sessions) != 1:
        raise RuntimeError("Open exactly one model for this example.")
    session = runtime.sessions.attach(sessions[0]["session"])

    # Follow every page at one frozen source: a single query may not return all meshes.
    version = session.version
    source = v.QuerySourcePublished(value=version)
    meshes, offset = [], 0
    while True:
        page = session.query(
            v.QueryMeshSummaries(offset=offset, limit=32),
            source=source,
        )
        meshes.extend((record["value"]["id"], record["value"]["name"])
                      for record in page.value["records"])
        offset = page.value["next_offset"]
        if offset is None:
            break

    pose = v.SampleInputParameters(values=({},))
    rows = []
    for index, (mesh_id, name) in enumerate(meshes):
        # Use this mesh's bounds to frame it, including hidden geometry.
        # {} evaluates default parameter values, not the editor's current pose.
        query = v.SpatialQueryBounds(
            targets=(v.ObjectTargetMesh(value=mesh_id),), include_hidden=True,
        )
        with session.samples(
            v.SampleRequest(input=pose, queries=(query,)), source=source,
        ) as job:
            job.wait()
            with job.blob() as blob:
                bounds = json.loads(read_all(blob))["frames"][0]["spatial"][0]["value"]["model_bounds"]
        row = dict(id=mesh_id, old_name=name, new_name=name, image=None)
        if bounds is not None:
            x0, y0, x1, y1 = bounds
            margin = max(x1 - x0, y1 - y0, 1.0) * 0.15
            view = v.ObservationView(
                width=768, height=768,
                roi=(x0 - margin, y0 - margin, x1 + margin, y1 + margin),
                topology=v.TopologyOverlay(
                    targets=(v.ObjectTargetMesh(value=mesh_id),),
                    wireframe=True, include_hidden=True,
                ),
            )
            # Freeze all observations to the inventory's source. If the model
            # changes, the SDK refuses stale reads; rerun instead of mixing them.
            with session.observe(pose, view, source=source) as job:
                job.wait()
                with job.blob() as blob:
                    (_, png), = observation_packets(read_all(blob))
            image_path = output / f"mesh-{index:04d}.png"
            image_path.write_bytes(png)
            row["image"] = str(image_path)
        rows.append(row)

    worksheet = output / "names.json"
    worksheet.write_text(json.dumps(
        dict(session_id=session.id, version=version.to_wire(), meshes=rows),
        indent=2, ensure_ascii=False,
    ), encoding="utf-8")
    print(worksheet)
```

エージェントに**出力された PNG を 1 枚ずつ開かせ**、周囲の画像も参考に強調されたメッシュを特定して、`names.json` の `new_name` だけを編集させます。ID と `old_name` は変更しません。オーバーレイは診断用の形状を選択するもので、絵そのものを切り抜く機能ではありません。周囲のテクスチャも表示されるため、非表示や遮蔽された部分は判別できないことがあります。不確かな項目や画像のない項目は元の名前を残すか、別のポーズを観察してから命名します。

**2. エージェントが名前をまとめて適用します。**提案された名前を確認したら、エージェントが以下のスクリプトを作成し、`names.json` のパスを渡して実行します。コードのコピーやターミナル操作は不要です。観察から適用まで、同じモデルを開いたまま変更せずにおいてください。

```python
import json
import sys
from pathlib import Path

import zipzi
from zipzi import values as v

review = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
rows = review["meshes"]
if len({row["id"] for row in rows}) != len(rows):
    raise ValueError("Duplicate mesh IDs in the worksheet.")
if any(not isinstance(row["new_name"], str) or not row["new_name"].strip()
       for row in rows):
    raise ValueError("Every mesh needs a nonempty name.")

with zipzi.connect() as runtime:
    session = runtime.sessions.attach(review["session_id"])
    expected = v.Version.from_wire(review["version"])
    commands = [
        v.CommandRename(
            target=v.ObjectAddress(kind=v.ObjectKind.MESH, id=row["id"]),
            name=row["new_name"],
        )
        for row in rows
        if row["new_name"] != row["old_name"]
    ]
    # All renames commit together as one undo step. Passing expected= rejects
    # the Draft if the model changed since inspection.
    with session.draft("AI: semantic mesh names", expected=expected) as draft:
        for start in range(0, len(commands), 64):
            draft.apply(*commands[start : start + 64])
    print("Review the names in the editor. Undo to revert, or save to keep them.")
```

プロジェクトは自動保存されません。観察後にモデルが変更されると、`expected=` に渡したバージョンが一致せず、SDK は `STALE_SOURCE` を返します。手順 1 からやり直してください。その他のワークフローは[機能ガイド](crates/zipzi-python/CAPABILITIES.md)を参照してください。

## 手作業での制作にも

メッシュ、パラメーター、デフォーマ、BlendShapes でモデルを作り、アニメーションワークスペースで動きを付けられます。メッシュの自動生成も、手作業での調整も可能です。Mesh Edit では変形後のモデル上で編集でき、元画像の表示にも切り替えられます。形状の変更に合わせて、保存されたシェイプを再サンプリングします。

Python スクリプトはローカル Runtime でも単独実行でき、エディター外の自動化にも使えます。モデリング、アニメーション編集、プレビュー、検査については [Python SDK](crates/zipzi-python/README.md)をご覧ください。

## Zipzi 2D を試す

- **エディターを使う：**[GitHub Releases](https://github.com/getzipzi/zipzi-2d/releases) から Alpha 版をダウンロードできます。提供プラットフォームと動作要件はリリースノートを確認してください。
- **Python で自動化する：**[インストール・接続ガイド](crates/zipzi-python/client/python/zipzi/docs/getting-started.md)を参照してください。SDK は現在 CPython 3.14 を必要とします。
- **独自のツールを作る：**[Rust SDK](crates/zipzi-sdk/README.md) でモデルをプログラムから編集できます。

### 現在の機能

| 分野 | 対応内容 |
| --- | --- |
| モデリング | メッシュ、パラメーター、キーフォーム、パーツ、デフォーマ、BlendShapes、Glue、ボーン、スロット、スキン |
| アニメーション | ボーンアニメーション、モーション、表情、物理演算、ポーズの編集とプレビュー |
| プロジェクト入出力 | PSD のインポート。Live2D Cubism のプロジェクトとランタイム用データの入出力。Spine スケルトン（JSON・バイナリ）のインポートと、アトラスやテクスチャを含む Spine JSON のエクスポート。対応範囲は形式、バージョン、入出力の方向によって異なります。 |
| 自動化 | Python セッション、一括編集、取り消し／やり直し履歴の共有、プロジェクト操作、モデル検査 |
| プラットフォーム | macOS、Windows |

詳細は [SDK 機能ガイド](crates/zipzi-python/CAPABILITIES.md)を参照してください。GPU 検査には対応ホストと利用可能な GPU が必要です。形式への対応は、すべてのモデルを情報損失なく往復変換できることを意味しません。

## 開発への参加

Alpha 版を試し、[困った点を教えてください](https://github.com/getzipzi/zipzi-2d/issues)。不具合報告にはビルドのバージョン、プラットフォーム、再現手順を添えてください。モデル素材は、共有する権利がある場合にのみ提供してください。

コードの貢献は、[リポジトリ構成](MONOREPO.md)、[エディターガイド](crates/zipzi-editor/README.md)、[Python SDK ガイド](crates/zipzi-python/README.md)から始められます。詳しい資料は[ドキュメント一覧](docs/README.md)にあります。開発コマンドと変更箇所に応じたテストは以下のとおりです。

## 開発

Rust 1.100.1 以降、uv 0.10.7 以降、CPython 3.14 が必要です。macOS エディターには Xcode Command Line Tools と Metal 対応 GPU が必要です。[Windows エディター](crates/zipzi-editor/README.md)には MSVC、Windows SDK、利用可能な GPU が必要です。リポジトリのルートで実行してください。

```sh
uv sync --locked
python3 tools/workspace/cargo_domain.py --check

# 対象を絞った SDK 開発
cargo test --locked -p zipzi-sdk --test integration physics_editing::

# ネイティブエディター（macOS）
cargo run --locked -p zipzi-editor
./tools/test-editor.sh fast timeline::

# リポジトリのツールテスト。ネイティブアプリのビルドは不要。
uv run --locked python tools/test_tools.py
```

Python SDK の `./tools/test-sdk.sh python` はネイティブアダプターを更新し、Local／Connected の動作と静的型を検証します。`python-connected` は pure Python wheel をインストールして、実際の子プロセスでホスト検出とセッション接続を検証します。現在のデスクトップホストを指定するには `--editor-host /absolute/path/to/zipzi-editor` を追加してください。ルートの `pyproject.toml` と `uv.lock` が開発ツールを管理します。

## テスト

<details>
<summary>変更箇所に応じたテストコマンドとカバレッジ</summary>

まず変更をカバーする最小限のテストを選び、必要に応じて範囲を広げてください。コマンドはリポジトリのルートで実行します。利用可能なモードは `./tools/test-sdk.sh --help`、`./tools/test-editor.sh --help`、`uv run --locked python tools/test_tools.py --help` で確認できます。

| 変更箇所 | 最初に実行するコマンド |
| --- | --- |
| 単一の Rust crate／モジュール | `cargo test --locked -p <crate> --lib <filter>`; 必要に応じて統合テストのターゲットを追加 |
| Runtime の所有権／ジョブ／イベント | `./tools/test-sdk.sh runtime` |
| ローカルプロトコル／インストール済み Python クライアント | `./tools/test-sdk.sh python-connected` |
| SDK の編集動作 | `./tools/test-sdk.sh fast <filter>` |
| エディターの適応型メッシュ生成 | `./tools/test-editor.sh fast adaptive_mesh::`; `./tools/test-editor.sh fast mesh_generation::` |
| SDK のアルファ値に基づくメッシュ生成 | `./tools/test-sdk.sh mesh` |
| wgpu バックエンド／ローカル GPU の一致性 | `cargo test --locked -p zipzi-render-wgpu --tests`; [ホストの選択](crates/zipzi-render-wgpu/README.md#application-routes-on-macos) |
| エディターの連携処理 | `./tools/test-editor.sh fast <filter>` |
| エディター UI（macOS／Metal） | `./tools/test-editor.sh ui <filter>` |
| Runtime Python SDK（`zipzi-python`）、Local／Connected と型 | `./tools/test-sdk.sh python` ([対象範囲](crates/zipzi-python/README.md)) |
| 共有編集契約／独立した Python 生成 | `cargo test --locked -p zipzi-contract`; `uv run --locked python tools/test_tools.py -p test_python_codegen.py` |
| Runtime GPU 観察／検査（利用可能な GPU が必要） | `./tools/test-sdk.sh python --observation` |
| Python の呼び出し復旧、Edit 状態、Job タイムアウト | `./tools/test-sdk.sh python --recovery` （任意：`P3ARecovery.test_name`） |
| Python コレクションのページング、Session の切断／終了、オフラインカタログ | `./tools/test-sdk.sh python --discovery` |
| 新クライアントのインストール、ホスト検出、セッション接続 | `./tools/test-sdk.sh python-connected` （任意：`--editor-host /absolute/path/to/zipzi-editor`） |
| リポジトリのツール | `uv run --locked python tools/test_tools.py -p test_<tool>.py` |

フィルターとファイル名はプレースホルダーです。省略すると選択したテスト範囲全体を実行します。各 crate の統合テストは、その README と `tests/` を参照するか、`cargo test --locked -p <crate> --test <target> -- --list` で一覧を確認してください。Editor のシェル経由のテストは `ZIPZI_DEV_SESSION_DIR` を解除します。Editor の Cargo テストを直接実行する場合は手動で解除してください。

回帰、ストレス、ネイティブ受け入れ、パッケージ化された wheel のテストについては、[全体のカバレッジ、前提条件、CI](tools/README.md#test-coverage)を参照してください。両ドメインのシェルスクリプトは、モード未指定だと実行コストの高い **full** テストが既定です。単に `cargo test` を実行すると、`zipzi-core`、`zipzi-project`、`zipzi-sdk` のみが選択されます。ツールのテストは `tools/tests/`、crate のテストは各 crate 内、共有データは [`fixtures/`](fixtures/README.md) に置きます。

プロジェクトが管理する crate は、ルートの Cargo workspace とロックファイルを共有します。ローカルモデルは `models/local/` に置いてください。[モデル一覧](models/README.md)も参照してください。ソースアーカイブ、Python wheel、macOS アプリバンドルには、それぞれ[配布物の検証](tools/README.md#local-distribution-artifacts)があります。

</details>

## ライセンスと第三者の権利

SDK コンポーネントは [MIT](LICENSE-MIT)、エディターコンポーネントは [GPL-3.0-only](LICENSE-GPL-3.0) で提供されます。[LICENSING](LICENSING.md) に適用範囲と共有ファイルの出典を記載し、[第三者に関する通知](THIRD_PARTY_NOTICES.md)に依存ライブラリとベンチマークの例外事項を記載しています。

Live2D、Cubism、Live2D Cubism SDK、Cubism Core、Cubism Native Framework、および関連するサンプルデータは、Live2D Inc. および／または各権利者が所有、またはライセンスを提供しています。本プロジェクトは独立しており、Live2D Inc. との提携関係はなく、同社の許可、承認、支援を受けたものではありません。「Live2D」「Cubism」の名称は相互運用性の説明にのみ使用しています。

本リポジトリは、プロプライエタリな Cubism Core バイナリ、Cubism SDK パッケージ、Live2D のサンプルモデル素材を配布しません。Live2D の素材を使用するソフトウェアを取得、ビルド、リンク、公開、配布する場合、利用者は [Live2D Proprietary Software License Agreement](https://www.live2d.com/eula/live2d-proprietary-software-license-agreement_en.html)、[Live2D Open Software License Agreement](https://www.live2d.com/eula/live2d-open-software-license-agreement_en.html)、適用される[サンプルデータの利用条件](https://www.live2d.com/eula/live2d-sample-model-terms_en.html)など、すべての適用条件を遵守する責任があります。本リポジトリの MIT ライセンスは、第三者のソフトウェア、モデル、アートワーク、商標、その他の素材に関する権利を付与しません。
