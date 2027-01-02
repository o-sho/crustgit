# ビルド環境構築・リリース手順

本手順書は、CrustGit のビルド環境構築から正式リリースまでの標準手順を定義します。

CrustGit は以下の 2 つのコンポーネントで構成されています。

* `crustgit.exe`: Windows 向けデスクトップアプリ
* `crustgit_shell.dll`: エクスプローラー拡張 COM DLL

---

## 1. バージョン管理の仕組み

ルートの `Cargo.toml` でワークスペース全体のバージョンと Windows ファイルバージョンを一元管理します。

### 1.1. 管理対象と同期範囲

* **対象クレート:** `crustgit` / `crustgit-shell` / `crustgit-common`
* **管理セクション:**
  * `[workspace.package]` の `version`
  * `[workspace.metadata.crustgit]` の `file_version_build`

`Cargo.toml` の値を更新すると、以下の項目が自動的に同期されます。

* 全クレートのバージョン
* About 画面のバージョン表記
* Windows リソースの `ProductVersion`
* Windows リソースの `FILEVERSION` と `FileVersion`

※ 注意：`FILEVERSION` と `FileVersion` は、`version` の `Major.Minor.Patch` と `file_version_build` を組み合わせて両 `build.rs` が設定します。

### 1.2. `file_version_build` の管理方針

Windows ファイルバージョン 4 桁目となる `file_version_build` は、リリース種別に応じて以下の通り制御します。

| リリース種別 | `version` 形式 | `file_version_build` の挙動 | 変化の例 |
| :--- | :--- | :--- | :--- |
| 開発開始・マイナー昇格 | `X.Y.Z-dev` | `0` にリセット | `1.5.0-dev` / build `0` |
| RC リリース | `X.Y.Z-rc.N` | RC 番号 `N` に更新 | `1.5.0-rc.2` / build `2` |
| 正式リリース（RC 経由） | `X.Y.Z` | 既存の値を据え置き | `1.5.0-rc.2` → `1.5.0` / build `2` |
| 正式リリース（直接パッチ） | `X.Y.Z` | `0` にリセット | `1.4.2` → `1.4.3` / build `0` |

※ 注意：RC 番号 `N` は `1` から `65535` の範囲で指定します。

### 1.3. 専用スクリプトの使い分け

手動編集による更新漏れを防ぐため、必ず以下の専用スクリプトを使用します。

| 用途 | 使用スクリプト |
| :--- | :--- |
| `develop` 開始・マイナー昇格 | `scripts/bump-version.sh` |
| RC リリース | `scripts/rc-release.sh` |
| 正式リリース | `scripts/release.sh` |

---

## 2. ビルド環境の構築

ビルド環境は、Linux でのクロスコンパイル構成を推奨します。

### 2.1. 共通要件

* Rust ツールチェーン: `rustup` および `cargo`
* Rust Edition 2024 に対応したバージョンを使用すること

### 2.2. Linux 環境（クロスコンパイル）

`cargo-xwin` を使うと、Linux 上から Windows 向けバイナリのビルドと Zip 圧縮を一貫して実行できます。

1. Windows ターゲットを追加します。

   ```bash
   rustup target add x86_64-pc-windows-msvc
   ```

2. `cargo-xwin` をインストールします。

   ```bash
   cargo install cargo-xwin
   ```

3. 必要パッケージをインストールします。

   ※ 対象 OS は Ubuntu / Debian 系です。

   * `llvm`: `winresource` が `.ico` リソースを埋め込むための `llvm-rc` を含みます
   * `zip`: 配布パッケージの圧縮に使用します

   ```bash
   sudo apt update
   sudo apt install -y llvm zip
   ```

4. ツールの導入を確認します。

   ```bash
   cargo xwin --version
   which llvm-rc zip
   ```

### 2.3. Windows 環境（ネイティブビルド）

Windows 実機上でビルドおよびテストを行う場合の手順です。

1. Visual Studio Build Tools をインストールします。
   * ワークロードで **「C++ によるデスクトップ開発」** を選択します。
   * MSVC ツールセット、Windows SDK、`rc.exe` が導入されます。
2. Rust ツールチェーンを準備します。

   ```powershell
   rustup default stable-x86_64-pc-windows-msvc
   ```

3. シェルスクリプトの実行環境を準備します。
   * `scripts/*.sh` は Git for Windows 付属の Git Bash から実行します。
   * `zip` コマンドがない場合は、MSYS2 等で追加するか手動で圧縮します。

---

## 3. リリース手順

本章では、`develop` ブランチでの開発開始から正式リリースまでの標準フローを説明します。

### 3.1. `develop` 開始〜正式リリースまでの流れ

1. **`develop` ブランチを作成し、開発バージョンへ更新します。**

   ```bash
   git checkout -b develop
   ./scripts/bump-version.sh 1.5.0-dev
   ```

   * `version` を `1.5.0-dev`、`file_version_build` を `0` に更新してコミットします。
   * タグ作成と push は行いません。
   * 途中でのマイナー昇格にも同じコマンドを使用します。例: `1.4.3-dev` → `1.5.0-dev`

2. **RC リリースを作成します。**

   ```bash
   # 自動インクリメント
   ./scripts/rc-release.sh

   # RC 番号を明示指定
   ./scripts/rc-release.sh 3

   # ローカル作成のみ
   ./scripts/rc-release.sh --no-push
   ```

   * 自動インクリメント時は、`X.Y.Z-dev` から `vX.Y.Z-rc.1`、`X.Y.Z-rc.M` から `vX.Y.Z-rc.(M+1)` へ更新します。
   * `version` と `file_version_build` を更新し、注釈付きタグを作成して push します。
   * GitHub Actions では `--draft --prerelease` 付きでドラフト Release が作成されます。

3. **`main` へ fast-forward マージし、正式リリースを実行します。**

   ```bash
   git checkout main
   git merge --ff-only develop
   ./scripts/release.sh v1.5.0
   ```

   * ベースバージョン `1.5.0` が一致するため、`file_version_build` は RC の値を引き継ぎます。

4. **不要になった RC タグと `develop` ブランチを削除します。**

   ```bash
   # RC タグを削除
   git push origin --delete v1.5.0-rc.1 v1.5.0-rc.2
   git tag -d v1.5.0-rc.1 v1.5.0-rc.2

   # develop ブランチを削除
   git push origin --delete develop
   git branch -d develop
   ```

### 3.2. `release.sh` の単体仕様（正式リリース専用）

`scripts/release.sh` を直接実行する場合の仕様です。

* **実行前提条件:**
  * ワーキングツリーがクリーンであること
  * タグ形式が `vX.X.X` であること

```bash
./scripts/release.sh v0.1.0
```

プッシュを後回しにする場合は、`--no-push` オプションを付けます。

```bash
./scripts/release.sh v0.1.0 --no-push
```

スクリプトは以下を順に実行します。

1. 事前検証を実施します。
   * タグ形式の妥当性
   * 重複タグの有無
   * ワーキングツリーのクリーン状態
2. ルート `Cargo.toml` の `version` を更新します。
   * 更新前とベースバージョンが異なる場合のみ、`file_version_build` を `0` にリセットします。
3. `cargo check --workspace` を実行し、`Cargo.lock` を同期・検証します。
4. `chore: release v0.1.0` でコミットし、注釈付きタグを作成します。
5. `origin` へコミットとタグをプッシュします。

※ 注意：RC タグが指定された場合はエラーとなり、`scripts/rc-release.sh` の使用を案内します。

### 3.3. GitHub Actions による自動ビルド・リリース

`vX.X.X` または `vX.X.X-rc.N` 形式のタグをプッシュすると、`.github/workflows/release.yml` が自動起動します。

| 実行順 | 処理内容 | 実行コマンド / 詳細 |
| :--- | :--- | :--- |
| 1 | バージョン整合性検証 | `Cargo.toml` の `version` とタグ形式・タグ名の一致を検証 |
| 2 | テスト実行 | `cargo test --workspace --target x86_64-pc-windows-msvc --locked` |
| 3 | リリースビルド | `cargo build --release --workspace --target x86_64-pc-windows-msvc --locked` |
| 4 | パッケージ組み立て | 配布ファイルを配置し、`THIRD_PARTY_LICENSES.txt` を生成 |
| 5 | 圧縮・チェックサム生成 | Zip 圧縮および `SHA256SUMS.txt` を生成し、内容をログ出力 |
| 6 | Artifact 保存 | 成果物を `CrustGit-package` としてアップロード |
| 7 | Attest build provenance | 配布 Zip に対する GitHub Artifact Attestations（ビルド来歴証明）を生成 |
| 8 | GitHub Release 作成 | ドラフト Release を作成し、Zip と `SHA256SUMS.txt` を添付 |

**例外条件:**

* 手動実行 `workflow_dispatch` の場合、`Attest build provenance` および GitHub Release 作成はスキップされます。Artifact のみアップロードされます。
* RC タグの場合、Release には `--prerelease` フラグが付与されます。

#### 配布 Zip パッケージのディレクトリ構成

生成されるアーカイブ例: `dist/CrustGit-v0.1.0-win-x64.zip`

```text
CrustGit/
├── crustgit.exe        # メインアプリケーション本体
├── crustgit_shell.dll  # エクスプローラー統合用 COM DLL
├── register.bat          # 初回セットアップ用バッチ
├── unregister.bat        # アンインストール用バッチ
├── restart_explorer.bat  # エクスプローラー再起動用バッチ
└── LICENSE/            # ライセンス一式
    ├── LICENSE-MIT
    ├── LICENSE-APACHE
    ├── LICENSE-codicon
    └── THIRD_PARTY_LICENSES.txt
```

### 3.4. 動作確認とローカル梱包

1. GitHub Release または Artifact から Zip と `SHA256SUMS.txt` を取得します。
2. Windows 実機へ展開し、以下の項目を確認します。
   * `SHA256SUMS.txt` と Zip ファイルのハッシュ値が一致すること
   * `gh attestation verify CrustGit-v<version>-win-x64.zip -R o-sho/crustgit` でビルド来歴検証が通ること
   * `crustgit.exe` が正常に起動すること
   * About 画面のバージョン表記が更新されていること
   * `register.bat` でコンテキストメニューとアイコンが正しく登録されること

手元で差し替え用バイナリを作成する場合は、`scripts/package.sh` を使用します。

```bash
# 標準の出力先へ生成
./scripts/package.sh

# 出力先ディレクトリを指定
./scripts/package.sh /path/to/output
```

※ 注意：ローカル実行時は `THIRD_PARTY_LICENSES.txt` が生成されません。正式配布には必ず GitHub Actions の成果物を使用してください。

Linux 上でアイコンリソースの埋め込みを確認する場合は、以下を実行します。

```bash
llvm-readobj --coff-resources target/x86_64-pc-windows-msvc/release/crustgit.exe
llvm-readobj --coff-resources target/x86_64-pc-windows-msvc/release/crustgit_shell.dll
```

---

## 4. トラブルシューティング

| 事象 / やりたいこと | 原因・仕組み | 対処方法 |
| :--- | :--- | :--- |
| `Error: Working tree is not clean.` が表示される | 無関係な変更の混入防止で処理が中断された | 変更をコミットまたは `git stash` で退避する |
| Linux ビルド時にアイコンリソースが埋め込まれない | `winresource` が `llvm-rc` を呼び出している | `which llvm-rc` でパスを確認する |
| Linux で手動リリースビルドのみ試したい | — | `cargo xwin build --release --workspace --target x86_64-pc-windows-msvc` を実行する |
| Windows で手動リリースビルドのみ試したい | — | `cargo build --release --workspace --target x86_64-pc-windows-msvc` を実行する |
