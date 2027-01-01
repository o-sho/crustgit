# ビルド環境構築・リリース手順

本手順書は、CrustGit のビルド環境構築、バージョン更新、パッキング、およびリリース作業の標準手順を定義します。

CrustGit は以下の 2 つのコンポーネントで構成されています。

* Windows 向けデスクトップアプリ: `crustgit.exe`
* エクスプローラー拡張 COM DLL: `crustgit_shell.dll`

---

## 1. バージョン管理の仕組み

ルートの `Cargo.toml` に定義された `[workspace.package]` で、ワークスペース全体のバージョンを一元管理します。

* **対象クレート:** `crustgit` / `crustgit-shell` / `crustgit-common`
* **自動同期の範囲**
  * `Cargo.toml` の `version` を更新すると、以下が自動的に同期されます。
    * 全クレートのバージョン
    * About 画面の表記（`env!("CARGO_PKG_VERSION")`）
* **運用ルール**
  * 手動編集による更新漏れを防ぐため、バージョン更新とタグ付けには必ず `scripts/release.sh` を使用します。

---

## 2. ビルド環境の構築

### 2.1. 共通要件

* **Rust ツールチェーン:** `rustup` および `cargo`（Rust Edition 2024 対応バージョン）

### 2.2. Linux 環境（クロスコンパイル推奨構成）

Linux 上から `cargo-xwin` を使用して、Windows (MSVC) 向けバイナリのビルド、アイコン埋め込み、Zip パッキングを一貫して実行できます。

1. **Windows ターゲットの追加**

   ```bash
   rustup target add x86_64-pc-windows-msvc
   ```

2. **`cargo-xwin` のインストール**

   ```bash
   cargo install cargo-xwin
   ```

3. **必要パッケージのインストール**

   * 対象 OS: Ubuntu / Debian 系
   * `llvm-rc`: `winresource` が `.ico` リソースを埋め込むために使用
   * `zip`: 配布パッケージの圧縮用

   ```bash
   sudo apt update
   sudo apt install -y llvm zip
   ```

4. **ツールの導入確認**

   ```bash
   cargo xwin --version
   which llvm-rc zip
   ```

### 2.3. Windows 環境（ネイティブビルド）

Windows 実機上でビルドおよびテストを行う場合の環境構成です。

1. **Visual Studio Build Tools のインストール**

   * [Visual Studio Build Tools](https://visualstudio.microsoft.com/ja/downloads/) をインストールします。
   * ワークロードで **「C++ によるデスクトップ開発」** を選択します。
     * MSVC ツールセットが含まれます。
     * Windows SDK および `rc.exe` が含まれます。

2. **Rust ツールチェーンの準備**

   ```powershell
   rustup default stable-x86_64-pc-windows-msvc
   ```

3. **シェルスクリプト実行環境の準備**

   * `scripts/release.sh` と `scripts/package.sh` は Bash スクリプトのため、**Git for Windows** 付属の **Git Bash** から実行します。
   * Git Bash に `zip` コマンドが含まれていない場合は、以下のいずれかで対応します。
     * MSYS2 等で `zip` を追加導入する
     * 生成されたファイルを任意の方法で手動圧縮する

---

## 3. ビルド・リリース手順

### Step 1: バージョン更新・タグ作成・プッシュ

以下の実行条件を満たした状態で、`scripts/release.sh` を実行します。

* **実行前提条件**
  * 作業ツリーに未コミットの変更がない（クリーンな状態である）
  * タグ形式を `vX.X.X` 形式で指定する

```bash
./scripts/release.sh v0.1.0
```

スクリプトを実行すると、以下の処理が順に自動実行されます。

1. 事前検証を実施する
   * タグ形式（`vX.X.X`）の妥当性
   * 重複タグの有無
   * ワーキングツリーのクリーン状態
2. ルート `Cargo.toml` の `[workspace.package]` バージョンを `0.1.0` に更新する
3. `cargo check --workspace` を実行し、`Cargo.lock` を同期・検証する
4. `chore: release v0.1.0` でコミットし、注釈付きタグ `v0.1.0` を作成する
5. `origin` へコミットとタグをプッシュする

* **ローカルのみでタグ作成まで行う場合**
  * プッシュを後回しにしたい場合は、`--no-push` オプションを付与します。

  ```bash
  ./scripts/release.sh v0.1.0 --no-push
  ```

### Step 2: GitHub Actions による自動ビルド・リリース

`vX.X.X` 形式のタグがプッシュされると、`.github/workflows/release.yml` が自動起動します。

| 実行順 | 処理内容 | 実行コマンド / 詳細 |
| :--- | :--- | :--- |
| 1 | バージョン整合性検証 | `Cargo.toml` の `version` とタグ形式・タグ名の一致を検証 |
| 2 | テスト実行 | `cargo test --workspace --target x86_64-pc-windows-msvc --locked` |
| 3 | リリースビルド | `cargo build --release --workspace --target x86_64-pc-windows-msvc --locked` |
| 4 | パッケージ組み立て | 配布ファイルを配置し、`THIRD_PARTY_LICENSES.txt` を生成 |
| 5 | 圧縮・チェックサム生成 | Zip 圧縮および `SHA256SUMS.txt` を生成し、内容をログ出力 |
| 6 | Artifact 保存 | 成果物を `CrustGit-package` としてアップロード |
| 7 | GitHub Release（ドラフト）作成 | タグプッシュ時のみドラフト Release を自動作成し、Zip と `SHA256SUMS.txt` を添付 |

* **GitHub Release を作成せずパッケージ生成のみ試す場合**
  * GitHub リポジトリの **Actions** タブから `Release` ワークフローを手動実行します。
  * 手動実行（`workflow_dispatch`）時は Release は作成されず、Artifact のみアップロードされます。

#### 配布 Zip パッケージのディレクトリ構成

生成される Zip アーカイブ（例: `dist/CrustGit-v0.1.0-win-x64.zip`）の内部構成は以下の通りです。

```text
CrustGit/
├── crustgit.exe        # メインアプリケーション本体
├── crustgit_shell.dll  # エクスプローラー統合用 COM DLL (旧コンテキストメニュー専用)
├── register.bat          # 初回セットアップ用バッチ (レジストリ登録)
├── unregister.bat        # アンインストール用バッチ (レジストリ解除)
├── restart_explorer.bat  # エクスプローラー再起動用バッチ
└── LICENSE/            # 本体・フォント・サードパーティクレートのライセンス一式
    ├── LICENSE-MIT
    ├── LICENSE-APACHE
    ├── LICENSE-codicon
    └── THIRD_PARTY_LICENSES.txt
```

### Step 3: 動作確認

1. **配布パッケージの取得と Windows 実機確認**

   * GitHub Release または Artifact から Zip と `SHA256SUMS.txt` を取得します。
   * Windows 環境へ展開し、以下の 4 項目を確認します。
     * `SHA256SUMS.txt` と Zip ファイルのハッシュ値が一致すること
     * `crustgit.exe` が正常に起動すること
     * About 画面のバージョン表記が更新されていること
     * `register.bat` でコンテキストメニューとアイコンが正しく登録されること

2. **ローカルでの差し替え用バイナリ作成（任意）**

   * 手元で `crustgit.exe` や `crustgit_shell.dll` の差し替えモジュールを作成する場合は、`scripts/package.sh` を使用します。
   * ローカル実行時は `THIRD_PARTY_LICENSES.txt` が生成されないため、正式配布には必ず GitHub Actions の成果物を使用します。

   ```bash
   # 標準の出力先へ生成する場合
   ./scripts/package.sh
   
   # 出力先ディレクトリを指定する場合
   ./scripts/package.sh /path/to/output
   ```

   * Linux 上でアイコンリソースの埋め込み状態を簡易確認する場合は、以下を実行します。

   ```bash
   llvm-readobj --coff-resources target/x86_64-pc-windows-msvc/release/crustgit.exe
   llvm-readobj --coff-resources target/x86_64-pc-windows-msvc/release/crustgit_shell.dll
   ```

---

## 4. トラブルシューティング

| 事象 / やりたいこと | 原因・仕組み | 対処方法 |
| :--- | :--- | :--- |
| **`Error: Working tree is not clean.` が表示される** | リリースコミットへの無関係な変更混入を防ぐため、`release.sh` が処理を中断している | 事前に変更をコミットするか、`git stash` で退避してから再実行する |
| **Linux ビルド時にアイコンリソースが埋め込まれない** | `build.rs` が `winresource` 経由で `llvm-rc` を呼び出している | `which llvm-rc` を実行し、`llvm-rc` にパスが通っているか確認する |
| **Linux で手動リリースビルドのみ試したい** | — | `cargo xwin build --release --workspace --target x86_64-pc-windows-msvc` を実行する |
| **Windows で手動リリースビルドのみ試したい** | — | `cargo build --release --workspace --target x86_64-pc-windows-msvc` を実行する |
