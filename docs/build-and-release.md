# ビルド環境構築・リリース手順

CrustGit は以下のコンポーネントで構成されています。

- Windows 向けデスクトップアプリ（`crustgit.exe`）
- エクスプローラー拡張 COM DLL（`crustgit_shell.dll`）

本ドキュメントでは、**Linux（クロスコンパイル）** および **Windows（ネイティブビルド）** における以下の手順をまとめます。

- ビルド環境の構築
- バージョン更新・パッキング
- リリースまでの手順

---

## 1. バージョン管理の仕組み

ルートの `Cargo.toml` に定義された `[workspace.package]` で、ワークスペース内の全クレートのバージョンを一元管理しています。

- **対象クレート**: `crustgit` / `crustgit-shell` / `crustgit-common`
- **自動同期**: `Cargo.toml` の `version` を更新すると、以下が自動的に同期されます。
  - 全クレートのバージョン
  - About 画面の表記（`env!("CARGO_PKG_VERSION")`）
- **運用ルール**: 手動編集による更新漏れを防ぐため、バージョン更新とタグ付けには後述の `scripts/release.sh` を使用します。

---

## 2. ビルド環境の構築

### 共通要件

- **Rust ツールチェーン**: `rustup` / `cargo`（Rust Edition 2024 対応バージョン）

---

### A. Linux 環境（クロスコンパイル推奨構成）

Linux 上から `cargo-xwin` を用いて、以下の作業を一貫して完結できます。

- Windows (MSVC) 向けバイナリのビルド
- アイコンリソース埋め込み
- Zip パッキング

1. **Windows ターゲットの追加**
   ```bash
   rustup target add x86_64-pc-windows-msvc
   ```

2. **`cargo-xwin` のインストール**
   ```bash
   cargo install cargo-xwin
   ```

3. **必要パッケージのインストール（Ubuntu / Debian 系の場合）**
   - `llvm-rc`: `winresource` が `.ico` リソースを埋め込むために使用
   - `zip`: 配布パッケージ圧縮用
   ```bash
   sudo apt update
   sudo apt install -y llvm zip
   ```

4. **ツール確認**
   ```bash
   cargo xwin --version
   which llvm-rc zip
   ```

---

### B. Windows 環境（ネイティブビルド）

Windows 実機上でビルド・テストを行う場合の環境構成です。

1. **Visual Studio Build Tools のインストール**
   - [Visual Studio Build Tools](https://visualstudio.microsoft.com/ja/downloads/) をインストールします。
   - インストール時に **「C++ によるデスクトップ開発」** ワークロードを選択します（以下が含まれます）。
     - MSVC ツールセット
     - Windows SDK / `rc.exe`

2. **Rust ツールチェーンの準備**
   ```powershell
   rustup default stable-x86_64-pc-windows-msvc
   ```

3. **シェルスクリプト実行環境（Git Bash 等）**
   - `scripts/release.sh` および `scripts/package.sh` は Bash スクリプトです。**Git for Windows** に付属する **Git Bash** から実行してください。
   - `scripts/package.sh` は `zip` コマンドを使用します。
     - Git Bash に `zip` が含まれていない場合は、以下のいずれかで対応してください。
       - MSYS2 等で `zip` を導入する
       - 生成されたファイルを任意の方法で圧縮する

---

## 3. ビルド・リリース手順

### Step 1: バージョン更新・タグ作成・プッシュ

- **実行条件**: 作業ツリーに未コミットの変更がないこと（クリーンな状態）
- **タグ形式**: 必ず `vX.X.X` 形式で指定すること

```bash
./scripts/release.sh v0.1.0
```

このスクリプトは以下を自動実行します。

1. 以下を検証する
   - タグ形式（`vX.X.X`）
   - 重複タグの有無
   - ワーキングツリーのクリーン状態
2. ルート `Cargo.toml` の `[workspace.package]` バージョンを `0.1.0` に更新する
3. `cargo check --workspace` を実行し、`Cargo.lock` を同期・検証する
4. `chore: release v0.1.0` でコミットし、注釈付きタグ `v0.1.0` を作成する
5. `origin` へコミットとタグをプッシュする

> **ローカルのみでタグ作成まで行いたい場合**（プッシュを後回しにする場合）:
> ```bash
> ./scripts/release.sh v0.1.0 --no-push
> ```

---

### Step 2: GitHub Actions による自動ビルド・リリース

`vX.X.X` 形式のタグ（例: `v0.1.0`）がプッシュされると、`.github/workflows/release.yml` が自動実行されます。

ワークフローでは以下が順に実行されます。

1. `Cargo.toml` の `version` とタグ形式（`vX.X.X`）・タグ名の一致を検証する
2. Windows ターゲット向けにテストを実行する（`cargo test --workspace --target x86_64-pc-windows-msvc --locked`）
3. リリースビルドを実行する（`cargo build --release --workspace --target x86_64-pc-windows-msvc --locked`）
4. パッケージを組み立て、サードパーティライセンス一覧（`THIRD_PARTY_LICENSES.txt`）を生成する
5. Zip 圧縮とチェックサム（`SHA256SUMS.txt`）を生成し、中身をログ出力する
6. 成果物を GitHub Actions Artifact（`CrustGit-package`）へアップロードする
7. タグプッシュ時は GitHub Release を自動作成し、Zip と `SHA256SUMS.txt` を添付して公開する（`generate_release_notes: true`）

> **Release を作成せずパッケージ生成のみ試したい場合**:
> GitHub リポジトリの **Actions** タブから `Release` ワークフローを手動実行（`workflow_dispatch`）できます。この場合、GitHub Release は作成されず、Artifact のみアップロードされます。

配布される Zip（例: `dist/CrustGit-v0.1.0-win-x64.zip`）の構成は以下の通りです。

```text
CrustGit/
├── crustgit.exe        # メインアプリケーション本体
├── crustgit_shell.dll  # エクスプローラー統合用 COM DLL (旧コンテキストメニュー専用)
├── register.bat          # 初回セットアップ（レジストリ登録）用バッチ
├── unregister.bat        # アンインストール（レジストリ解除）用バッチ
├── restart_explorer.bat  # エクスプローラー再起動用バッチ
└── LICENSE/            # 本体・フォント・サードパーティクレートのライセンス一式
    ├── LICENSE-MIT
    ├── LICENSE-APACHE
    ├── LICENSE-codicon
    └── THIRD_PARTY_LICENSES.txt
```

GitHub Release および Artifact には、上記 Zip とあわせて `SHA256SUMS.txt` が添付されます。

---

### Step 3: 動作確認

1. **GitHub Release / Artifact の取得と Windows 実機確認**
   - 生成された Zip を Windows 環境へ展開し、以下を確認します。
     - `SHA256SUMS.txt` と Zip のハッシュ値が一致すること
     - `crustgit.exe` の起動
     - About 画面のバージョン表記
     - `register.bat` によるコンテキストメニュー登録とアイコン表示

2. **ローカルでの差し替え用バイナリ作成（必要な場合）**
   - 手元で `crustgit.exe` / `crustgit_shell.dll` の差し替えモジュールを作成したい場合は、`scripts/package.sh` を使用できます。
   - **注意**: ローカルの `scripts/package.sh` では `THIRD_PARTY_LICENSES.txt` は生成されません（正式配布パッケージは GitHub Actions で生成したものを使用してください）。
   ```bash
   ./scripts/package.sh
   ```
   - 出力先を変更したい場合は第 1 引数にディレクトリを指定します。
   ```bash
   ./scripts/package.sh /path/to/output
   ```
   - Linux 上でアイコンリソース埋め込みを簡易チェックしたい場合:
   ```bash
   llvm-readobj --coff-resources target/x86_64-pc-windows-msvc/release/crustgit.exe
   llvm-readobj --coff-resources target/x86_64-pc-windows-msvc/release/crustgit_shell.dll
   ```

---

## 4. トラブルシューティング

- **`Error: Working tree is not clean.` が表示される**
  - **原因**: `release.sh` はリリースコミットに無関係な変更が混入するのを防ぐため、未コミットの変更がある場合は処理を中断します。
  - **対処**: 事前に変更をコミットするか、`git stash` で退避してください。
- **Linux ビルド時にアイコンリソースが埋め込まれない**
  - **仕組み**: `crates/crustgit/build.rs` および `crates/crustgit-shell/build.rs` は、`winresource` 経由で `llvm-rc` を呼び出します。
  - **対処**: `llvm-rc` にパスが通っているか確認してください（`which llvm-rc`）。
- **手動でリリースビルドだけ試したい場合**
  - Linux: `cargo xwin build --release --workspace --target x86_64-pc-windows-msvc`
  - Windows: `cargo build --release --workspace --target x86_64-pc-windows-msvc`
