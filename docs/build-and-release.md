# ビルド環境構築・リリース手順

CrustGit は Windows 向けのデスクトップアプリ（`crustgit.exe`）およびエクスプローラー拡張 COM DLL（`crustgit_shell.dll`）で構成されています。  
本ドキュメントでは、**Linux（クロスコンパイル）** および **Windows（ネイティブビルド）** における環境構築から、バージョン更新・パッキング・リリースまでの手順をまとめます。

---

## 1. バージョン管理の仕組み

ルートの `Cargo.toml` に定義された `[workspace.package]` により、ワークスペース内の全クレート（`crustgit` / `crustgit-shell` / `crustgit-common`）のバージョンを一元管理しています。

- `Cargo.toml` の `version` を更新すると、全クレートおよび About 画面の表記（`env!("CARGO_PKG_VERSION")`）が自動的に同期されます。
- 手動編集による更新漏れを防ぐため、後述の `scripts/release.sh` を使用してバージョン更新とタグ付けを行います。

---

## 2. ビルド環境の構築

### 共通要件

- **Rust ツールチェーン**: `rustup` / `cargo`（Rust Edition 2024 対応バージョン）
- **Python 3**: `scripts/gen_licenses.py` によるサードパーティライセンス一覧生成に使用

---

### A. Linux 環境（クロスコンパイル推奨構成）

Linux 上から `cargo-xwin` を用いて Windows (MSVC) 向けバイナリのビルド、アイコンリソース埋め込み、Zip パッキングまで完結できます。

1. **Windows ターゲットの追加**
   ```bash
   rustup target add x86_64-pc-windows-msvc
   ```

2. **`cargo-xwin` のインストール**
   ```bash
   cargo install cargo-xwin
   ```

3. **必要パッケージのインストール（Ubuntu / Debian 系の場合）**
   - `llvm-rc`（`winresource` が `.ico` リソースを埋め込むために使用）
   - `zip`（配布パッケージ圧縮用）
   ```bash
   sudo apt update
   sudo apt install -y llvm zip
   ```

4. **ツール確認**
   ```bash
   cargo xwin --version
   which llvm-rc zip python3
   ```

---

### B. Windows 環境（ネイティブビルド）

Windows 実機上でビルド・テストを行う場合の環境構成です。

1. **Visual Studio Build Tools のインストール**
   - [Visual Studio Build Tools](https://visualstudio.microsoft.com/ja/downloads/) から **「C++ によるデスクトップ開発」** ワークロード（MSVC ツールセットおよび Windows SDK / `rc.exe` を含む）をインストールします。

2. **Rust ツールチェーンの準備**
   ```powershell
   rustup default stable-x86_64-pc-windows-msvc
   ```

3. **シェルスクリプト実行環境（Git Bash 等）**
   - `scripts/release.sh` および `scripts/package.sh` は Bash スクリプトのため、**Git for Windows** に付属する **Git Bash** から実行します。
   - `scripts/package.sh` は `zip` コマンドと `python3` を使用します。Git Bash に `zip` が含まれていない場合は、MSYS2 等で導入するか、生成されたファイルを任意の方法で圧縮してください。

---

## 3. ビルド・リリース手順

### Step 1: バージョン更新・タグ作成・プッシュ

作業ツリーに未コミットの変更がない状態（クリーンな状態）で、`scripts/release.sh` を実行します。  
タグは必ず `vX.X.X` 形式で指定してください。

```bash
./scripts/release.sh v0.1.0
```

このスクリプトは以下を自動実行します。
1. タグ形式（`vX.X.X`）、重複タグの有無、ワーキングツリーのクリーン状態を検証
2. ルート `Cargo.toml` の `[workspace.package]` バージョンを `0.1.0` に更新
3. `cargo check --workspace` を実行して `Cargo.lock` を同期・検証
4. `chore: release v0.1.0` でコミットし、注釈付きタグ `v0.1.0` を作成
5. `origin` へコミットとタグをプッシュ

> **ローカルのみでタグ作成まで行いたい場合**（プッシュを後回しにする場合）:
> ```bash
> ./scripts/release.sh v0.1.0 --no-push
> ```

---

### Step 2: ビルド・パッキング

`scripts/package.sh` を実行すると、Windows 向けリリースビルドとライセンス収集、Zip 圧縮が実行されます。

```bash
./scripts/package.sh
```

出力先を変更したい場合は第 1 引数にディレクトリを指定できます（デフォルトは `dist/`）。

```bash
./scripts/package.sh /path/to/output
```

生成される Zip（例: `dist/CrustGit-v0.1.0-win-x64.zip`）の構成は以下の通りです。

```text
CrustGit/
├── crustgit.exe        # メインアプリケーション本体
├── crustgit_shell.dll  # エクスプローラー統合用 COM DLL (旧コンテキストメニュー専用)
├── install.bat         # 初回セットアップ（レジストリ登録）用バッチ
├── uninstall.bat       # アンインストール（レジストリ解除）用バッチ
└── LICENSE/            # 本体・フォント・サードパーティクレートのライセンス一式
    ├── LICENSE-MIT
    ├── LICENSE-APACHE
    ├── LICENSE-codicon
    └── THIRD_PARTY_LICENSES.txt
```

---

### Step 3: 動作確認と GitHub Release への公開

1. **アイコンリソース埋め込みの確認（Linux 上での簡易チェック）**
   `llvm-readobj` がある環境では、`ICON (ID 3)` が埋め込まれているか確認できます。
   ```bash
   llvm-readobj --coff-resources target/x86_64-pc-windows-msvc/release/crustgit.exe
   llvm-readobj --coff-resources target/x86_64-pc-windows-msvc/release/crustgit_shell.dll
   ```

2. **Windows 実機での動作確認**
   - 生成した Zip を Windows 環境へ展開し、`crustgit.exe` の起動・About 画面のバージョン表記、`install.bat` によるコンテキストメニュー登録とアイコン表示を確認します。

3. **GitHub Release へのアップロード**
   - GitHub リポジトリの **Releases** ページから、プッシュしたタグ（`v0.1.0`）を選択してリリースを作成し、`dist/CrustGit-v0.1.0-win-x64.zip` を添付して公開します。
   - GitHub CLI（`gh`）を使用する場合は以下のコマンドでも公開できます。
     ```bash
     gh release create v0.1.0 dist/CrustGit-v0.1.0-win-x64.zip --generate-notes
     ```

---

## 4. トラブルシューティング

- **`Error: Working tree is not clean.` が表示される**
  - `release.sh` はリリースコミットに無関係な変更が混入するのを防ぐため、未コミットの変更がある場合は中断します。事前に変更をコミットまたは `git stash` してください。
- **Linux ビルド時にアイコンリソースが埋め込まれない**
  - `llvm-rc` にパスが通っているか確認してください（`which llvm-rc`）。`crates/crustgit/build.rs` および `crates/crustgit-shell/build.rs` は `winresource` 経由で `llvm-rc` を呼び出します。
- **手動でリリースビルドだけ試したい場合**
  - Linux: `cargo xwin build --release --workspace --target x86_64-pc-windows-msvc`
  - Windows: `cargo build --release --workspace --target x86_64-pc-windows-msvc`
