# CrustGit 詳細設計書

本設計書は、Rust + Iced + Codicons 版 CrustGit のシステム構成、プロセス間通信、モジュール設計、および各画面の実装詳細を定義します。

---

## 1. システム全体構成

CrustGit は、Windows エクスプローラーに統合される COM DLL と、Git 処理および UI 描画を担う実行ファイル（EXE）の 2 層構造で構成します。

### 1.1. 配布パッケージおよびコンポーネント

専用インストーラーおよび Rust 側の自己レジストリ登録処理は持たず、以下の 5 ファイルを同梱した Zip アーカイブとして配布します。

- **レンダリング標準化**: Iced のソフトウェアレンダラ `tiny-skia` を標準有効化
  - 効果: ハードウェアアクセラレーション非対応の VM 環境でも、`opengl32.dll` 等の外部 DLL なしで単体動作

| ファイル名 | 役割 |
|---|---|
| `crustgit.exe` | Git コマンド実行と UI 表示（`iced` + `tiny-skia`）を行うスタンドアロンアプリ |
| `crustgit_shell.dll` | エクスプローラーのコンテキストメニュー（`IContextMenu`）にフックするインプロセスサーバー |
| `register.bat` | 初回セットアップ用バッチ（`reg.exe` で COM CLSID およびコンテキストメニューのレジストリキーを登録） |
| `unregister.bat` | アンインストール用バッチ（`reg.exe` で該当レジストリキーを削除） |
| `restart_explorer.bat` | エクスプローラー再起動用バッチ（DLL 更新・削除時のロック解除用） |

### 1.2. プロセス間通信 (IPC)

DLL からの起動および専用 UI からのディスパッチ起動には、統一されたコマンドライン引数を使用します。認証プロンプト・リベース補助・内蔵ビューア起動時は、環境変数または隠し引数を使用します。

| 起動モード | 起動コマンド / 引数 | 環境変数・前提条件 | 役割 |
|---|---|---|---|
| **通常起動 / ディスパッチ** | `crustgit.exe <Action> <WorkingDirectory> [AnchorPath] [--target <Ref>] [--exec]` | なし | DLL からの通常起動、および UI 間のディスパッチ起動 |
| **Askpass 起動** | `crustgit.exe "<prompt>"` | `CRUSTGIT_ASKPASS=1` かつ `args.len() == 2` | `argv[1]` を文面とする単一認証ダイアログを表示し、入力結果を `stdout` へ出力して終了 |
| **ヘッドレス Reword Todo** | `crustgit.exe --internal-reword-todo <todo_file>` | `GIT_SEQUENCE_EDITOR` 経由 | 先頭有効行の `pick ` を `reword ` に置換し、終了コード 0 で即終了 |
| **ヘッドレス Msg 適用** | `crustgit.exe --internal-apply-msg <target_msg_file>` | `GIT_EDITOR` 経由 / `CRUSTGIT_EDIT_MSG_FILE` | `CRUSTGIT_EDIT_MSG_FILE` の内容を `<target_msg_file>` へ上書きコピーし、終了コード 0 で即終了 |
| **内蔵 Diff ビュー** | `crustgit.exe --internal-diff <WorkingDirectory> <Path> --left-rev <Rev> --right-rev <Rev> [--old-path <OldPath>] [--left-label <Label>] [--right-label <Label>]` | `std::env::current_exe()` | Changes / Stash Manager / Logs から内蔵簡易 Diff ビューアを別プロセス独立ウィンドウで起動 |
| **内蔵 Merge ビュー** | `crustgit.exe --internal-merge <WorkingDirectory> <Path>` | `std::env::current_exe()` | Changes の `Unmerged` リストから内蔵簡易 Merge ビューアを別プロセス独立ウィンドウで起動 |
| **Submodule Diff 画面** | `crustgit.exe --internal-submodule-diff <WorkingDirectory> <Path> --left-rev <Rev> --right-rev <Rev> [--left-label <Label>] [--right-label <Label>]` | `std::env::current_exe()` | Submodule（gitlink モード `160000`）の Diff をツール設定に関わらず別プロセス独立ウィンドウで起動 |

**通常起動 / ディスパッチの実行例:**
- DLL 起動: `crustgit.exe changes "C:\Projects\my-repo" "C:\Projects\my-repo\src\main.rs"`
- 設定起動: `crustgit.exe git-config "C:\Projects\my-repo"`
- UI ディスパッチ: `crustgit.exe switch "C:\Projects\my-repo" --target "feature/login" --exec`

**例外条件:**
- Askpass 起動: `--internal-*` および正規サブコマンドに一致しない場合のみ発火
- `--internal-*` 起動時: 誤起動防止のため `CRUSTGIT_ASKPASS` 環境変数を除去

#### Windows 版 Git (`sh.exe`) 向けパス正規化

ヘッドレス Reword 処理では、空白やシングルクォートを含むパスによるコマンド崩れを防ぎます。

1. 一時ファイルパスは環境変数 `CRUSTGIT_EDIT_MSG_FILE` 経由で伝達
2. `GIT_SEQUENCE_EDITOR` と `GIT_EDITOR` には、区切り文字 `\` を `/` に正規化してシングルクォートで囲んだ実行パスのみを設定
3. 設定例:
   - `GIT_SEQUENCE_EDITOR="'C:/Program Files/CrustGit/crustgit.exe' --internal-reword-todo"`
   - `GIT_EDITOR="'C:/Program Files/CrustGit/crustgit.exe' --internal-apply-msg"`

---

## 2. モジュール設計

### 2.1. DLL レイヤー (`crustgit_shell.dll`)

`windows-rs` で実装し、処理を軽量に保ってエクスプローラーの UI スレッドをブロックしない設計とします。

#### レジストリ登録構成

DLL 自体は自己登録関数を持たず、`register.bat` と `unregister.bat` から旧コンテキストメニュー用の以下レジストリキーを直接操作します。

| レジストリキー | 用途 |
|---|---|
| `HKCR\CLSID\{<CLSID>}\InprocServer32` | DLL パスおよび `ThreadingModel = Apartment` |
| `HKCR\*\shellex\ContextMenuHandlers\CrustGit` | ファイル右クリック |
| `HKCR\Directory\shellex\ContextMenuHandlers\CrustGit` | ディレクトリ右クリック |
| `HKCR\Directory\Background\shellex\ContextMenuHandlers\CrustGit` | フォルダ背景右クリック |
| `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Approved` | 承認済みシェル拡張の登録 |

**配置ディレクトリの権限境界（Binary Planting 対策）:**
- リスク: システム全体へ DLL の絶対パスを登録するため、一般ユーザーが書き込み可能なディレクトリへの配置はバイナリ差し替えによる任意コード実行の危険性あり
- 推奨配置先: 複数ユーザー環境やセキュリティ重視環境では `C:\Program Files\CrustGit` 等の管理者専用ディレクトリへ配置
- ログフォールバック: 管理者専用ディレクトリ配置時は、ログ出力先が自動的に `%TEMP%\crustgit\crustgit.log` へ切替

#### リポジトリ判定・HEAD 取得・状態警告ロジック

1. **アンカーパスの特定**
   - 選択対象: 右クリックされた単一のアンカーパスのみを取得し、複数選択時の他パスは無視
   - 背景右クリック時: `IDataObject` を参照せず、`IShellExtInit::Initialize` の `pidlFolder` を `SHGetPathFromIDListEx`（バッファ長 32,768 文字）で解決
2. **実体 Git ディレクトリ `git_dir` の解決**
   - 探索方法: 上位ディレクトリへ遡り `.git` エントリを探索

   | `.git` の種別 | 解決方法 |
   |---|---|
   | ディレクトリ | そのパスをそのまま `git_dir` として使用 |
   | ファイル (`submodule` / `worktree`) | 先頭行の `gitdir: <path>` を読み取り、絶対パスへ解決 |

3. **HEAD 状態の優先取得**
   以下の優先順位で取得し、`Branch/Tag ... [...]` の表示名に使用します。
   1. `<git_dir>/HEAD` をパースし、ブランチ名であれば採用
   2. Detached HEAD の場合、`<git_dir>/refs/tags/` および `<git_dir>/packed-refs` と照合して一致すればタグ名を採用
   3. 該当タグがなければショートハッシュを採用

   **例外・保護ルール:**
   - ワークツリー対応: `commondir` 先の参照も照合対象に包含
   - `refs/tags` 走査上限: 深さ `16` 階層・エントリ数 `2,000` 件（`entry.file_type()` でシンボリックリンク非追従）
   - `packed-refs` 走査上限: `BufReader` 逐次走査で `20,000` 行または `4MB` まで
4. **状態警告の高速判定とメニュー構築**
   - 外部プロセス抑止: 右クリックラグ防止のため、`git status` 等の Git プロセスは起動せず `Path::exists()` で `<git_dir>/MERGE_HEAD` 等の特殊ファイル存在を判定
   - 警告項目追加: 特殊ファイル存在時はアンバー色の警告アイコン付き項目を最上部に追加し、直下に `MF_SEPARATOR` を挿入（押下時は `Changes` 画面を起動）
5. **条件付きメニュー (`Rename...`)**
   - 表示条件: アンカーがリポジトリ内のファイルまたはサブフォルダ、かつ単一選択の場合のみ追加（リポジトリルートおよび背景右クリックは除外）
   - 起動アクション: クリック時は `rename` アクションで `crustgit.exe` を起動

#### メニューアイコン描画と寿命管理

32bit ARGB `HBITMAP` を生成し、`MENUITEMINFOW` の `MIIM_BITMAP`（`hbmpItem`）経由でアイコンを設定します。

- **ビットマップ生成**: `GetSystemMetrics(SM_CXSMICON)` × `SM_CYSMICON`（最小 `16px`）のトップダウン 32bit DIBSection を `CreateDIBSection` で生成
- **親メニュー項目 (`"CrustGit"`)**: 埋め込み `common/assets/crustgit.ico` から変換した 32bit ARGB `HBITMAP` を割当
- **サブメニュー各項目**:
  - フォントリソース: 共通クレート `crustgit-common` 内の `crates/common/assets/codicon.ttf` を使用
  - 描画エンジン: Direct2D `ID2D1DCRenderTarget` と DirectWrite `IDWriteInMemoryFontFileLoader`（`D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE`）で描画
  - フォールバック: 描画失敗時はパニックせずテキストのみで表示
- **寿命管理**:
  - 保持先: 生成した全 `HBITMAP` ハンドルを `CrustGitShellExt.bitmaps` に保持
  - 解放処理: `Drop` 時に `DeleteObject` で確実に破棄し、GDI リソースリークを防止

#### プロセス起動 (`ShellExecuteW`)

確定済み作業ディレクトリと単一アンカーパスを渡し、非同期で `crustgit.exe` を起動します。

- クォート処理: 日本語・空白を含むパスはダブルクォートで囲む
- 末尾バックスラッシュ処理: ドライブ直下（`D:\` 等）の末尾 `\` は `\"` としての誤解釈を防ぐため `\\` にエスケープし、ルート以外の末尾 `\` はトリム

---

### 2.2. EXE レイヤー (`crustgit.exe`)

`clap` による引数解析後、`iced` による Elm アーキテクチャ（`State` / `Message` / `update` / `view`）GUI ループを起動します。

#### 2.2.1. レンダラー・フォント・IME・入力検証・多言語・永続化・設定モデル

- **レンダリングバックエンド制御**:
  - 目的: ハードウェアアクセラレーション非対応 VM での CPU 負荷増大と DXGI/GPU エラーを防止
  - 設定方法: 起動直後に環境変数 `ICED_BACKEND=tiny-skia` を設定（または `Cargo.toml` で `tiny-skia` フィーチャを優先有効化）し、CPU 向け 2D ベクターラスタライザで描画
  - アイドル制御: Iced の差分描画により、操作や非同期イベントがないアイドル時は再描画を停止し CPU 負荷をほぼ 0% に抑制
- **フォント初期化**:
  - アイコンフォント:
    - 埋め込み: `codicon.ttf`（約 150KB、CC-BY-4.0）を `crustgit-common` 経由で `include_bytes!` 埋め込みし、`iced::Settings::fonts` で起動時登録
    - 定数管理: Unicode コードポイント定数を `crustgit-common::icons` に集約し、`crustgit` 側の `fonts.rs` で `ICON_FONT` と `icons` を再エクスポート
  - 日本語・一般テキストフォント:
    - フォールバック構成: 配布サイズ削減のため外部フォントは同梱せず、`cosmic-text` のシステムフォントフォールバックを使用
    - Windows 優先順:
      1. `Meiryo`
      2. `Yu Gothic UI`
      3. `Yu Gothic`
      4. `MS Gothic`
    - 絵文字フォント: `Segoe UI Emoji` を使用
- **日本語 IME 入力ガード**:
  - 制御対象:
    - 検索ボックス
    - Askpass
    - Rename
    - Create Tag
    - Create New Branch
    - Create Stash
  - 制御内容: `text_input::on_submit` と IME 変換確定の `Enter` を区別して処理し、誤送信やフォーカス喪失を防止
- **ASCII 入力フィルタリングと引数インジェクション対策**:

| 処理区分 | 対象フィールド | 実施内容 |
|---|---|---|
| **即時サニタイズ (`on_input`)** | ブランチ名、タグ名、リモート名、URL、Clone Depth 等 | 全角文字・空白・Git Ref 禁止文字 `~ ^ : ? * [ \`・制御文字を即時除去 |
| **URL / Clone 名サニタイズ** | URL、Clone フォルダ名 | `sanitize_url_input` / `sanitize_dir_name_input` で制御文字を除去 |
| **例外（日本語入力許可）** | `Rename...`、コミットメッセージ、Stash メッセージ、検索フィルター、Clone 先ディレクトリ名 | 日本語入力を許可（ただしフォルダ名のパス区切り・制御文字・先頭 `-` は拒否） |
| **実行・貼付時バリデーション** | コマンド組み立て、クリップボード読取 | `validate_git_url` / `validate_clone_dir_name` / `validate_git_ref_name` / `validate_remote_name` を実行 |

**拒否する不正値:**
- 先頭 `-`、制御文字、空白、ディレクトリ名のパス区切りおよび `..`
- 不正 URL スキーム: `ext::` / `fd::` / `file://` 等
  - 許可 URL スキーム:
    - `http://`
    - `https://`
    - `ssh://`
    - `git://`
    - `user@host:path`

- **参照衝突ガード・完全修飾参照化**:
  - 衝突検証: ブランチ・タグ作成およびリネームの全経路で `git::refs::check_ref_name_conflict` を呼び出し、既存参照との同名・大文字小文字違い・階層衝突を事前ブロック（エラー文言は `i18n::tr_ref_conflict` で日英表示）
  - 完全修飾参照対象:
    - `Switch`
    - `Merge`
    - `DeleteRemoteBranch`
    - `FastForwardPull`
    - `Logs`（`logs::data::resolve_branch_full_ref`）
- **多言語モジュール (`i18n.rs`)**:
  - 実装方式: 外部クレートを使わず、`enum Lang { Ja, En }` と `enum TextKey` によるコンパイル時網羅チェック付き関数 `tr(lang: Lang, key: TextKey) -> &'static str` で実装
  - 初期言語判定: `GetUserDefaultUILanguage()` のプライマリ言語 ID が `LANG_JAPANESE` (`0x11`) なら `Lang::Ja`、それ以外は `Lang::En` を選択
  - DLL との分離: DLL 側の右クリックメニューは英語固定とし、設定共有は非実施
- **テーマカラーモジュール (`theme.rs`)**:
  - 実装方式: 外部クレートを使わず、`ThemePreference { System, Dark, Light }`・`ResolvedTheme { Dark, Light }`・`ColorKey` による網羅チェック付き関数 `color(theme: ResolvedTheme, key: ColorKey) -> Color` で実装
  - システム連動: `System` 選択時は Windows レジストリ `AppsUseLightTheme` から `Dark` / `Light` を自動判定
- **設定の永続化**:
  - 保存先: `%APPDATA%\CrustGit\settings.json` へ JSON 形式で保存（`#[serde(default)]` で後方互換維持）
  - 保存項目:
    - 言語
    - テーマ
    - Diff / Merge ツール
    - コミットメッセージ履歴（最大 20 件）
  - ウィンドウ起動位置: 毎回デフォルトサイズかつ画面中央（`iced::window::Position::Centered`）で起動
- **Blame ツール設定 (`BlameToolKind`)**:
  - 定義場所: `settings.rs`
  - 選択肢:
    - `BuiltIn`: 内蔵 Blame 画面を起動（`#[default]` および `#[serde(other)]` 指定）
    - `GitGui`: 既存の `git::query::launch_git_gui_blame` を起動
  - 保持フィールド: `AppSettings.blame_tool`
    - 既存 `settings.json` との互換性: フィールド未定義時は `#[serde(default)]` により `BuiltIn` へフォールバック

#### 2.2.2. コアデータ構造・共通選択モデル・共通 UI コンポーネント

非同期処理中の UI フリーズを防ぐため、各画面の `State` は `ViewState<T>` で管理します。

```rust
enum ViewState<T> {
    Idle,                        // 待機中
    Loading,                     // Git コマンド実行中
    Finished(Result<T, String>), // 実行完了
}
```

- **共通複数選択モデル (`SelectionState`)**:
  - 対象画面:
    - Changes 画面の各タブ
    - Logs 画面のコミット一覧
    - Logs 画面の変更ファイル一覧
  - 状態フィールド: `selected: HashSet<usize>`、`last_clicked: Option<usize>`
  - 操作判定: `iced::keyboard::Modifiers` と行の `mouse_area` を組み合わせて制御

| 操作 | 選択挙動 |
|---|---|
| 左クリック（通常） | 単一選択 |
| `Ctrl + Click` | 選択状態をトグル |
| `Shift + Click` | `last_clicked` からの範囲選択 |
| リスト外余白クリック | `clear()` で全選択を解除 |
| 右クリック（未選択行） | 単一選択へ切替後にコンテキストメニュー表示 |
| 右クリック（選択済み行） | 複数選択を維持してコンテキストメニュー表示 |

- **全幅リスト行描画**:
  - 構造: `container(...).width(Length::Fill).height(22.0)` を `mouse_area` でラップし、選択・ホバー背景および左右クリックを処理
  - 選択阻害防止: Iced の `text` ウィジェットは標準で非選択テキストのため、右クリック阻害は非発生
- **コンテキストメニューオーバーレイ (`ContextMenuOverlay`)**:
  - 構造: 画面ルートを `stack!` で構成し、最前面に全画面透明 `mouse_area` と画面端クランプ付きフローティングメニューを重ねて描画
  - アイコン整列: `icon_menu_button` で左端に固定幅 `22.0px` のアイコン枠を確保し、`4.0px` 間隔（計 `+26.0px`）からラベルを左寄せ描画
- **共通警告バッジ**:
  - スタイル: `container::Style` で「背景塗りつぶし＋白文字＋角丸 `4.0px`」を統一適用
  - 注意・状態警告: `Color::from_rgb8(150, 75, 0)`
  - エラー・破壊的操作警告: `Color::from_rgb8(150, 40, 40)`
- **共通仮想スクロールリスト (`VirtualList`)**:
  - 算出方式: `on_scroll` のビューポート位置と固定行高 `22.0px` から可視インデックス範囲 `[start..end)` を算出
  - 配置構造: 上部に `Space::with_height(start * 22.0)`、下部に `Space::with_height((total - end) * 22.0)` を配置し、可視行のみを構築

#### 2.2.3. 非同期ワーカー・アーキテクチャ

- **コンソールレス起動**: すべての `std::process::Command` に `creation_flags(0x08000000)`（`CREATE_NO_WINDOW`）を付与
- **`git.exe` 絶対パス解決とキャッシュ (`OnceLock`)**:
  - 探索ロジック: `git::command::resolve_git_executable` で `PATH`（`.`・空要素・相対パス除外）および標準インストール先から正規パスを初回解決して `OnceLock` に固定
  - フォールバック禁止: 未検出時は `"git"` へフォールバックせず、`reg.exe` と `taskkill.exe` も `SystemRoot\System32\` 配下の絶対パスへ解決
- **信頼境界の前提**:
  - 保護維持: 悪意あるリポジトリの `.git/config` や `.git/hooks` 実行を防ぐため、`safe.directory` 保護はバイパスせず信頼できるリポジトリのみを対象とする前提
  - エラー案内: `fatal: detected dubious ownership in repository` 時は 0 件扱いせず、`git config --global --add safe.directory ...` の案内を表示
- **既定リモート解決 (`resolve_default_remote`)**:
  1. `git remote` 結果に `origin` があれば `Some("origin")` を返却
  2. なければ先頭 1 件を返却
  3. 0 件時は `None` を返却
- **パス正規化**: `std::fs::canonicalize()` が返す `\\?\` プレフィックスは MSYS2/MinGW 版 `git.exe` でエラーとなるため、実行前に必ず除去
- **共通エンコード判定 (`encoding.rs`)**:
  - 判定手順:
    1. BOM チェック
    2. UTF-8 検証
    3. BOM なし UTF-16LE 判定
    4. バイナリ判定
    5. Shift-JIS フォールバック
  - Blame 連携: `GitGui` 選択時の `git gui blame` 起動では `-c gui.encoding=<utf-8|cp932|utf-16le|utf-16be>` を付与
- **引数インジェクション対策**:
  - セパレータ付与: 位置引数を渡すサブコマンドではオプションと位置引数の間に必ず `--` を付与
  - 例外コマンド: `git reset` / `git rev-parse` / コミット指定時の `git gui blame` では `--` を前置せず、`validate_revision_arg` 等で先頭 `-`・制御文字・空白を拒否
- **非同期実行と世代管理**:
  - 単発処理: `iced::Task::perform` でバックグラウンド実行
  - ストリーミング出力: `iced::Subscription`（バックグラウンドスレッドの `BufRead` からチャネル経由送信）で行単位に受信
  - 世代管理: 単調増加の `request_id: u64` を付与し、最新 ID と一致しない古い結果は `update` で破棄

| 環境変数 / CLI 引数 | 設定値 | 適用範囲・目的 |
|---|---|---|
| `LC_ALL` | `C.UTF-8` | 全コマンド共通。出力ローカライズによるエラー検知破綻を防止 |
| `GIT_EDITOR` | `:` | 全コマンド共通。対話エディタ起動をブロック |
| `GIT_TERMINAL_PROMPT` | `0` | 全コマンド共通。端末プロンプト待機によるハングを防止 |
| `-c core.quotepath=false` | サブコマンド前に付与 | 全コマンド共通。非 ASCII パスの 8 進エスケープ文字化けを防止 |
| `GIT_ASKPASS` / `SSH_ASKPASS` | `<current_exe>` | リモート操作のみ。認証要求を自アプリの Askpass ダイアログへ委譲 |
| `SSH_ASKPASS_REQUIRE` | `force` | リモート操作のみ。SSH 認証時に強制的に Askpass を使用 |
| `CRUSTGIT_ASKPASS` | `1` | リモート操作のみ。通常コマンド時は誤起動防止のため `env_remove` で除去 |

---

## 3. 画面・機能別 詳細設計

### 3.1. Changes 画面 (変更一覧・競合解決)

#### 状態検知ロジック

画面更新時および `Ignored` タブ初回選択時に以下の順序で実行します。

1. **特殊状態・ロック検知**: `git_dir` 配下の特殊ファイル・ディレクトリ存在をチェック
   - 検知対象:
     - `MERGE_HEAD`
     - `CHERRY_PICK_HEAD`
     - `REVERT_HEAD`
     - `rebase-merge/`
     - `rebase-apply/`
     - `index.lock`
2. **デフォルトメッセージの読込・補完**: 以下の優先順位で取得

   | 優先度 | 条件 | 読込元・処理 |
   |---|---|---|
   | 1 | 特殊ステータス時 | `<git_dir>/MERGE_MSG`、Rebase 時は `rebase-merge/message` または `rebase-apply/final-commit` |
   | 2 | 通常状態かつ `SQUASH_MSG` あり | `<git_dir>/SQUASH_MSG` |
   | 3 | 通常状態かつ `commit.template` あり | `git config --path --get commit.template` で取得したファイル |

   - マージ中補完: `MERGE_HEAD` 存在かつ非 Detached HEAD のみ、1 行目が `"Merge "` で始まり `" into "` を含まない場合に末尾へ ` into <current_branch>` を付与
   - コメント保持: `# Conflicts:` セクションおよび配下の競合ファイル行は先頭の `#` を残したまま保持し、その他の案内コメント行のみ除外
3. **Stash 一覧取得**: `git stash list -z --format="%gd%x1f%H%x1f%gs%x1f%ci"` を実行・パース
4. **変更ファイル取得**: `git status --porcelain -z`（`ignored_loaded == true` 時のみ `--ignored` 追加）と `git ls-files -s` / `git ls-tree` を実行
   - リネーム・コピー消費: `R` / `C` を含むエントリは `XY <new_path>\0<old_path>\0` の 2 トークンを必ず消費
   - Submodule 判定: モード `160000` を検知し、`SubmoduleSummary` を構築
   - Worktree 扱い: リンクされた Worktree は通常作業ツリーとして動作し、親リポジトリ配下の別 Worktree は未追跡ディレクトリ扱い

#### データモデル・ステータス分類

同一パスへの重複状態を上書きしないよう、Map ではなく `Vec<FileChange>` で保持します。

| セクション | 対象ステータスコード | 備考 |
|---|---|---|
| `Unmerged` | `UU`, `AA`, `DD`, `AU`, `UA`, `DU`, `UD` | `is_conflicted = true`。1 件以上存在時のみタブ表示・自動切替 |
| `Staged` | 1 文字目が空白・`?`・`!` 以外 | `MM` / `AM` は Staged・Unstaged 両方に生成 |
| `Unstaged` | 2 文字目が空白・`!` 以外 | `??` は `is_untracked = true` |
| `Ignored` | `!!` | タブ初回選択後に遅延取得。見出し行なし・フッター非表示 |

#### ファイル・フォルダ操作とアクション仕様

| 操作 | 対象 / 条件 | 実行コマンド / 挙動 |
|---|---|---|
| **`Rename...`** | 追跡済みファイル / フォルダ | 移動先親フォルダを自動作成後、`git mv -f <old> <new>` を実行 |
| **`Rename...`** | 未追跡ファイル / フォルダ | `std::fs::rename` を実行（Windows のケースリネーム時は 2 段階リネーム） |
| **`Delete`** | 追跡済み / 未追跡・Ignored | 確認後、追跡済みは `git rm -f`、未追跡・Ignored は `fs::remove_file` / `remove_dir_all` |
| **`Stage (Force add)`** | `Ignored` 右クリック時 | `git add -f <paths>` で強制ステージング（Unstage で元の `Ignored` へ復帰） |
| **`[Continue]`** | Merge / Cherry-pick / Revert | タイトル入力必須とし、入力内容で `git commit` を実行 |
| **`[Continue]`** | Rebase | メッセージ書き戻し後、`GIT_EDITOR=":"` ＋ `-c commit.cleanup=whitespace` 付きで `git rebase --continue` |
| **`Resolve Ours / Theirs`** | 通常ファイル | `git checkout --ours/--theirs -- <paths>` ＋ `git add`（採用側不在時は `git rm -f`） |
| **`Resolve Ours / Theirs`** | Submodule | `git ls-files -u -z` でモード `160000` 確認後、`git update-index --cacheinfo=160000,<hash>,<path>` |
| **`Resolve Current`** | 通常ファイル / Submodule | 作業ツリー実体を `git add`（不在時は `git rm -f`、マーカー残存時は確認モーダル表示） |
| **`Merge`** | 単一選択（非バイナリ・実体あり） | 内蔵 Merge ビューまたは外部マージツールを起動（`DU`/`UD`/`DD`/`AU`/`UA`/Submodule 競合は除外） |

**その他エッジケース・画面連携仕様:**
- **Unborn HEAD 対応**: `git rev-parse --verify HEAD` で判定し、Unborn 時は Unstage に `git rm --cached -f -r --` を使用
- **パスコピー**: 削除済みファイルにも対応するため `fs::canonicalize` は使わず、`working_dir` の `\\?\` 除去・末尾スラッシュトリム・セパレータ正規化で結合
- **バイナリ・Submodule Diff**:
  - 非 Submodule ディレクトリ: Diff 起動を抑止
  - 先頭 8KB バイナリ判定: `BuiltIn` 選択時のみ Diff / Merge をスキップ
  - Submodule 差分: ツール設定に関わらず `--internal-submodule-diff` を別プロセス起動（`Revert` は `git submodule update --force`）
- **一括コマンドのチャンク分割**: `git::command::build_chunked_git_commands` により安全長 8,192 bytes 単位でパス引数を分割
- **コミット・履歴・Stash 連携**:
  - メッセージ入力欄: 初期高さ `180.0px`・最小 `128.0px` でタイトルとボディを分離し、結合時は `

` で連結
  - コミット履歴保存: コミット成功時に `AppSettings::record_commit_message` で最大 20 件を `settings.json` へ自動保存
  - `Amend` 実行: `git commit --amend` を実行（既存入力あり時は `views::message_modal` で上書き確認）
  - `[Commit & Push]`: 成功後に `crustgit.exe push <working_dir> --exec` を別プロセス起動
  - `[Stashes (N)]`: 独立ウィンドウ `crustgit.exe stash-manager` を起動し、`-u` 未追跡 Diff は空ツリーハッシュ `4b825dc642cb6eb9a060e54bf8d69288fbee4904` vs `<stash@{n}>^3` を比較

---

### 3.2. Logs 画面 (履歴・検索機能)

#### 状態検知・データ取得・3 ペインレイアウト

- **状態検知**: 特殊ファイルチェックと `git for-each-ref` による `%(upstream:track)` 取得を行い、特殊状態中は変更操作を一括ロック
- **ログ取得フォーマット**: `git log -z --pretty=format:"%H%x1f%P%x1f%D%x1f%s%x1f%b%x1f%an%x1f%ad" --date=format-local:"%Y/%m/%d %H:%M:%S"`
- **検索フィルタ**:
  - `Message` / `Author`: `--fixed-strings` と `-i` を併用したリテラル部分一致
  - `Path`: `:(top,icase)` pathspec を組み立て、ワイルドカード未指定時は `*<pattern>*` を適用
- **大規模リポジトリ・Ref パース・進行可視化**:
  - 初期条件: 日付未指定・上限 `-n 1000` とし、上限到達時のみ `[さらに読み込む (+1000件)]` を表示
  - Ref 抽出: `--decorate=full` で `tag: refs/tags/...` と `refs/remotes/...`（`*/HEAD` 除外）を抽出
  - 進行背景色: `git rev-list <upstream>..<target>`（未 Push＝薄い青）と `<target>..<upstream>`（未 Pull / 分岐＝薄い赤）で Hash セル背景を塗り分け
- **変更ファイル取得とマージ差分絞り込み**:
  - 比較対象: 単一・複数共通で `<oldest>^1`（初回コミット時は空ツリーハッシュ）と `<newest>` を比較
  - `Copy Details`: 最大 100 件上限で `git diff-tree --stdin` を `--name-status` / `--numstat` の 2 プロセス並列実行
  - マージ差分絞り込み: マージコミット単一選択時の「マージ時の手動修正のみ表示」ON 時は `git show --remerge-diff --format=` で自動マージ結果との差分のみ絞り込み

| ペイン | 初期高さ | 最小高さ | 備考 |
|---|---|---|---|
| ① ログリスト | `260.0px` | `100.0px` | 上部に期間・件数サマリーと追加読込ボタン |
| ② 詳細プレビュー | `110.0px` | `60.0px` | 単一 / 複数 / マージ子コミット情報 |
| ③ 変更ファイルリスト | `Length::Fill` | `80.0px` | パス名フィルタ入力欄、残余高さを占有 |

#### コンテキスト操作・履歴改変アクション仕様

| 操作 | 有効条件 | 実行処理・備考 |
|---|---|---|
| **`Show surrounding commits`** | 単一選択 | 条件を退避し、前後 50 件の計最大 101 件を表示（解除時に退避状態を復元） |
| **`Show merged commits`** | マージ単一選択 | 条件を退避し、先頭にマージコミット、下に `<hash>^1..<hash>` の子コミット群を表示 |
| **`Reset` (`--soft`/`--mixed`/`--hard`)** | 単一選択・特殊状態外・Target が現在ブランチ・本線上で直線接続 | 実行後、結果モーダル上の `[Changes を開く]` から遷移可能 |
| **`Cherry-pick`** | 非マージかつ `HEAD` 非祖先 | 古い順に `git cherry-pick -x` を一括実行し、結果モーダルにコミット別状態を表示 |
| **`Revert`** | Target が現在ブランチ・全選択が `HEAD` の祖先 | 通常コミットは新しい順に 1 件ずつ `git revert --no-edit`、マージは単一のみ `-m 1` |
| **`Edit Message`** | Target が現在ブランチ・`HEAD` の祖先・非マージ | `HEAD` は `commit --amend`、過去コミットは `git rebase -i` で自動 `reword`（失敗時自動 `abort`） |
| **`Create new branch...`** | 単一選択・特殊状態外 | 切替 ON 時は `git switch -c`、OFF 時は `git branch` を実行 |
| **`Export`** | 削除・Submodule 以外 | `git cat-file --batch` で相対構造を維持してストリーミング書き出し後、ファイラで開く |
| **`Restore to this commit`** | 削除・Submodule・特殊状態以外 | チャンク分割した `git checkout <hash> -- <file>` を実行 |
| **`Blame`** | 削除・Submodule 以外の単一選択 | `AppSettings.blame_tool` に応じて内蔵 Blame 画面または `git gui blame` を起動 |

---

### 3.3. コンソール付き実行画面

外部コンソール窓を開かず、GUI 内にリアルタイムログを表示してコマンドを実行します。

| `--exec` | `--target <Ref>` | 初期画面フェーズ |
|---|---|---|
| あり | 任意 | 設定スキップ。起動直後から実行フェーズへ遷移 |
| なし | あり | `<Ref>` を読み取り専用表示し、オプションのみ選択可能 |
| なし | なし | 全入力・オプションが編集可能な設定フェーズ |

- **事前チェック・ストリーミング・保護制御**:
  - ロック確認: 起動前に `<git_dir>/index.lock` を確認し、存在時は確認ダイアログを提示
  - デコード処理: 行単位に `from_utf8` を試行し、失敗時のみ `encoding_rs::SHIFT_JIS` へフォールバック
  - 進捗とバッファ: `\r` 検知時は末尾行を上書きし、ログ保持上限 `10,000` 行超過時は古い行から破棄
  - クローズ保護: 実行中は `iced::window::close_requests()` を購読してウィンドウ終了をブロック
- **Push / Pull 事前検知**:
  - Push 時: `git remote` が空なら URL 入力モードへ遷移して `remote add` → `push -u` をチェーン実行、`@{u}` 未設定時は自動で `-u <remote> HEAD` を付与
  - Pull 時: `git status --porcelain` と `git rev-list --count @{u}..HEAD` を取得し、Stash 推奨バナーと `--rebase` 推奨バナーを表示

---

### 3.4. Branch / Tag 画面

ローカルブランチ、リモートブランチ、タグの一覧管理とディスパッチを行います。

- **データ取得とソート順 (`git for-each-ref`)**:
  - ローカルブランチ:
    - 先頭固定順:
      1. `<remote>/HEAD`
      2. `init.defaultBranch`
      3. `main`
      4. `master`
    - その他: 自然順・昇順（大文字小文字非区別）
  - リモートブランチ: 自然順・昇順（大文字小文字非区別）
  - タグ: 自然順・降順（大文字小文字非区別、注釈付きタグはデリファレンス先のコミット情報を取得）
- **ローカル限定タグ判定**:
  1. 一覧を先行描画
  2. `git ls-remote --tags <remote>` をバックグラウンド実行（Askpass 系環境変数を除去し `GIT_TERMINAL_PROMPT=0` のみで実行）
  3. リモート未存在タグへ `[local only]` を付与
- **状態ガードと有効化条件**:
  - 特殊状態ロック: 右クリック操作を一括ロックし、ヘッダーに `[Open Changes]` を表示
  - ダブルクリック禁止: ダブルクリックによる `Switch` は非実装
  - `Local Rename`: `main` / `master` 以外かつ未追跡または `[remote deleted]` のみ有効
  - `Local Fast-forward pull`: 非カレント・追跡有効・`ahead == 0 && behind > 0` のみ有効

---

### 3.5. Settings 画面 / About 画面 / 共通サブダイアログ

- **Settings 画面 (`AppSettings`)**:
  - 保存先: `%APPDATA%\CrustGit\settings.json`
  - 保存項目:
    - `language`
    - `tool_kind`（既定 `BuiltIn`）
    - `theme`
    - `commit_message_history`（最大 20 件）
  - UI 制御: 未検出ツールのラジオボタン（`iced::widget::radio`）は非活性

| ツール | 自動検出パス・レジストリ探索順 | Diff 起動引数 | Merge 起動引数 |
|---|---|---|---|
| **VS Code** (`Code.exe`) | 1. `%LOCALAPPDATA%\Programs\Microsoft VS Code\Code.exe`<br>2. `%ProgramFiles%\Microsoft VS Code\Code.exe`<br>3. `%ProgramFiles(x86)%\Microsoft VS Code\Code.exe`<br>4. `PATH`（空要素・相対パス除外）<br>5. レジストリ `App Paths\Code.exe` | `Code.exe --wait --diff "$LOCAL" "$REMOTE"` | `Code.exe --wait --merge "$REMOTE" "$LOCAL" "$BASE" "$MERGED"` |
| **WinMerge** (`WinMergeU.exe`) | 1. `%ProgramFiles%\WinMerge\WinMergeU.exe`<br>2. `%ProgramFiles(x86)%\WinMerge\WinMergeU.exe`<br>3. `%LOCALAPPDATA%\Programs\WinMerge\WinMergeU.exe`<br>4. `PATH`（空要素・相対パス除外）<br>5. レジストリ `App Paths\WinMergeU.exe` | `WinMergeU.exe /e /u [/wl] [/wr] /dl "Left" /dr "Right" "$LOCAL" "$REMOTE"` | `WinMergeU.exe /e /u /wl /wm /dl "Ours" /dm "Base" /dr "Theirs" "$LOCAL" "$BASE" "$REMOTE" /o "$MERGED"` |

- **一時ファイル管理 (`temp_files.rs`)**:
  - 生成パス: Diff 用は `%TEMP%\crustgit\diff_tmp\`、Merge 用は `%TEMP%\crustgit\merge_tmp\`
  - 属性と寿命: 編集対象外ペインには読み取り専用属性を付与し、終了待ち削除は行わず次回起動時に 24 時間以上経過したファイルを削除
  - 即時削除対象: Reword 用（`edit_msg_<pid>_<seq>.txt`）と Sparse Checkout 用（`crustgit_sparse_paths_<pid>.txt`）は完了時に即削除
  - 手動削除導線: `Settings` 画面に `[一時ファイルを削除]` ボタンを配置（運用ログ `crustgit.log` は保護）
- **共通サブダイアログ・実行中保護**:
  - 実装方式: 画面内オーバーレイモーダル（`stack!`）で実装（`Stash Manager` と `Rename` は別プロセス独立ウィンドウ）
  - クローズ保護: 重い非同期処理中は待機オーバーレイ表示と `WindowCloseRequested` ブロックを実施

---

### 3.6. 内蔵簡易 Diff ビュー / 簡易 Merge ビュー / Submodule Diff 専用画面

#### エンコード・改行コード・バイナリ判定 (`FileFormat`)

```rust
pub struct FileFormat {
    pub encoding: &'static encoding_rs::Encoding,
    pub has_bom: bool,
    pub line_ending: LineEnding, // CrLf / Lf / Mixed / None
    pub trailing_newline: bool,
    pub is_lossy: bool,
}
```

| 優先順 | 判定ステップ | 条件・処理 | 確定結果 |
|---|---|---|---|
| 1 | BOM チェック | `[0xEF,0xBB,0xBF]` / `[0xFF,0xFE]` / `[0xFE,0xFF]` | `UTF_8` / `UTF_16LE` / `UTF_16BE`（`has_bom = true`） |
| 2 | 厳密 UTF-8 検証 | `std::str::from_utf8(bytes)` が `Ok` | `UTF_8`（`has_bom = false`） |
| 3 | BOM なし UTF-16LE 判定 | 偶数長かつ先頭数 KB で `0x00` や日本語範囲比率高、エラー・制御文字なし | `UTF_16LE`（`has_bom = false`） |
| 4 | バイナリ判定 | 先頭 8KB に `0x00` を含む | バイナリ（内蔵 Diff / Merge 起動スキップ） |
| 5 | Shift-JIS 判定 | `SHIFT_JIS.decode_without_bom_handling` | `SHIFT_JIS`（デコードエラー時は `is_lossy = true`） |

#### 各ビューアの実装仕様

| ビューア | 起動上限・ガード | 処理・描画仕様 |
|---|---|---|
| **簡易 Diff ビュー** (`--internal-diff`) | バイナリ・5MB 超・1 行 10,000 文字超はスキップ | `similar` でバックグラウンド差分計算。Unified 1 ペイン双方向スクロール描画。`working-tree-encoding` 正規化対応 |
| **簡易 Merge ビュー** (`--internal-merge`) | 5MB 超はスキップ。`>>>>>>>` 欠落時は保存無効 | 生バイト列ベースで分割し、`Normal`/`Ours`/`Base`/`Theirs` を独立デコード。未解決 0 件・文字化けなし・構文正常時のみ `[Save & Stage]` 有効 |
| **Submodule Diff 画面** (`--internal-submodule-diff`) | ツール設定に関わらず常に起動 | `From`（赤帯）と `To`（緑帯）でフルハッシュ・日時・作成者・1 行目を表示。`WORKING_TREE` 時のみ内部変更件数バッジを表示 |

---

### 3.7. Sparse Checkout 画面

- **状態判定**: `Task::perform` で `core.sparseCheckout`、`core.sparseCheckoutCone`、`git sparse-checkout list` を非同期取得
- **カスタムパターン検知**: `*` / `?` / `!` を含む場合は `has_custom_patterns = true` とし、警告バナーを表示
- **ツリー構築**: `git ls-tree -r -t -z --name-only HEAD` でメモリ上にディレクトリツリーを構築
- **ディスパッチ**: `[Apply]` と `[Disable]` はコンソール付き実行画面（`--exec`）へディスパッチし、完了後に自動更新

---

### 3.8. Git Config 画面

- **起動とパース**: `crustgit.exe git-config <WorkingDirectory>` で起動し、`git config --list --show-origin --show-scope -z` を `decode_git_output` でデコード
- **除外とパス解決**: 内部付与の `command` スコープ（`origin == "command line:"`）は除外し、相対パスは `working_dir` 基準で絶対パスへ解決
- **優先解決とソート**:
  - スコープ優先順位:
    1. `worktree` / `local`
    2. `global`
    3. `system`
  - キーソート順:
    1. `user.name`
    2. `user.email`
    3. その他のキー（キー名昇順・大文字小文字非区別）
- **セキュリティと補助操作**: URL 認証情報は `logger::mask_url_credentials` でマスクし、右クリックからコピーおよび `Open Config File in Explorer` を提供

### 3.9. 内蔵 Blame 画面 (`views/blame/`)

`git blame --porcelain` の生出力を非同期で解析し、既存の仮想スクロールおよび文字コード判定基盤を再利用して描画するモジュールです。

- **モジュール構成**:
  - `views/blame/mod.rs`: 画面状態、起動エントリポイント、履歴スタック管理
  - `views/blame/data.rs`: `git blame --porcelain` 実行、パース、エンコードデコード、年代ヒートマップ算出
  - `views/blame/update.rs`: 非同期読み込み、履歴遷移、検索・行ジャンプ、右クリックアクション制御
  - `views/blame/view.rs`: 仮想スクロール一覧、ツールバー、検索バー、フッター、コンテキストメニュー描画
  - `views/blame/tests.rs`: ポーセリンパーサ、エンコード、検索、リネーム追従の単体テスト
- **起動引数**:
  - 作業ツリー基準: `crustgit.exe blame <WorkingDirectory> <AnchorPath>`
  - 指定コミット基準: `crustgit.exe blame <WorkingDirectory> <AnchorPath> --target <Rev>`
- **ツール選択による起動分岐**:
  - 判定箇所:
    - `main.rs`（`Action::Blame`）: `AppSettings::load().blame_tool` を参照
    - `views/logs/update.rs`（`Message::BlameSelectedFile`）: `AppSettings::load().blame_tool` を参照
  - `BlameToolKind::BuiltIn` 選択時:
    - `main.rs`: `views::blame::run` を直接起動
    - `Logs` 画面: `process::spawn_self_detached` で `crustgit.exe blame <WorkingDirectory> <FilePath> --target <FullHash>` を起動
  - `BlameToolKind::GitGui` 選択時:
    - 既存の `GitRepo::launch_blame` を呼び出し
- **データ取得およびパース手順**:
  1. 入力検証: `temp_files::validate_safe_rel_path` で相対パスを検証
     - リビジョン指定ありの場合: `git::validate::validate_revision_arg` で対象リビジョンを検証
  2. 事前サイズ・エンコード判定: 対象バイト列を取得し `encoding::detect_and_decode` で `FileFormat` を確定
     - 取得元: リビジョン未指定はディスク実ファイル、指定時は `git cat-file -p <rev>:<path>`
     - 上限超過またはバイナリ判定時: `git blame` を実行せずスキップ状態へ遷移
  3. Blame 実行: `git blame --porcelain` をバックグラウンドスレッドで実行
     - 作業ツリー基準: `git blame --porcelain -- <rel_path>`
     - 指定コミット基準: `git blame --porcelain <rev> -- <rel_path>`
  4. ポーセリン解析: ヘッダ行と `\t` 始まりの本文行を走査して行データとコミットメタ情報のマップを構築
     - 本文行のデコード: 手順 2 で確定した `FileFormat.encoding` を用いて生バイト列をデコード
     - タブ・制御文字の無害化: `diff_view` と同様にタブを展開し制御文字を可視化
     - リネーム追従情報: `previous <parent_hash> <prev_path>` ヘッダを保持
  5. 年代ヒートマップ算出: 全コミットの `author-time` 最小値・最大値から 5 段階の年代バケットを算出
- **主要データ構造**:

| 構造体 | 役割 |
|---|---|
| `BlameCommitMeta` | ハッシュ、作成者、`author-time`、要約、`previous` 親ハッシュと旧パスを保持 |
| `BlameLine` | 最終行番号、元行番号、所属ハッシュ、デコード済み本文テキストを保持 |
| `BlameHistoryEntry` | 履歴スタック 1 件分のリビジョン、対象パス、スクロール位置を保持 |
| `BlameFindState` | 検索クエリ、一致行インデックス一覧、現在カーソル位置を保持 |

- **履歴スタックと親コミット遷移**:
  - 遷移先解決: 選択行の `BlameCommitMeta.previous` を参照して親ハッシュと変更前パスを取得
  - 履歴管理: 遷移前のリビジョン・相対パス・スクロール位置を `back_stack` へ積み、`forward_stack` をクリア
  - リクエスト競合防止: `req_id: u64` を単調増加させ、古い非同期結果を破棄
- **軽量検索とジャンプ実装**:
  - 検索実行: `find_query` 変更時に全 `BlameLine` と紐づく `BlameCommitMeta` を走査して `match_lines: Vec<usize>` を再構築
    - 検索対象: 本文テキスト / 短縮ハッシュ / 作成者名（画面上は非表示のメタ情報を含む）
  - 行番号ジャンプ: `:` で始まる正の整数入力を検知し、1 始まりの行番号を 0 始まりインデックスへ変換してスクロール
  - スクロール制御: `components::virtual_scroll::compute_fixed_virtual_window` の固定行高計算と `scrollable::scroll_to` で対象行を画面中央付近へ移動
- **ハッシュ列ツールチップ描画**:
  - 既存踏襲: 既存の `branch_tag` 画面におけるコミット情報ツールチップ表示ロジックおよび共通コンポーネント（`components/tooltip.rs` 等）を踏襲
  - ホバー判定: 同一コミットの省略行でも行ごとのハッシュ参照を保持しているため、ハッシュ列セル全体でホバー判定を実施
  - 未コミット行: ハッシュ `0000000` の行は `Not Committed Yet` を表示
- **外部画面ディスパッチ**:
  - `View Commit Diff`: Settings の Diff ツール設定に従い内蔵 Diff または外部 Diff ツールを起動（`views::diff_view::launch_diff` 共通ディスパッチャ経由）
    - 比較対象: `<previous_hash>` 対 `<hash>`
    - `previous` 欠如時: 左側へ `empty_tree_hash_for(&meta.hash)` を指定
  - `Open Commit in Logs`: `process::spawn_self_detached` で `logs <WorkingDirectory> --target <hash>` を起動
- **既存モジュールの維持**:
  - `git::query::launch_git_gui_blame` および `git::query::build_git_gui_blame_args` は `BlameToolKind::GitGui` 用として存置

---

## 4. エラーハンドリングとログ

- **出力先とフォールバック**:
  - 基本出力先: EXE 同階層の `crustgit.log`
  - フォールバック: 書き込み不可ディレクトリでは `%TEMP%\crustgit\crustgit.log` へ自動切替
- **排他制御とローテーション**:
  - 排他制御: ファイルロックで同時書き込みを防止（ロック取得失敗時はエラー無視で続行）
  - ローテーション: 起動時に 4MB 超過していれば `crustgit.log.old` へリネームして新規作成
- **記録内容とマスキング**:
  - 記録項目:
    - プロセス ID（PID）
    - DLL 起動引数
    - 実行 Git コマンド完全文字列
    - 終了コード
    - `stderr`
    - パニック時スタックトレース
  - 機密マスキング: `logger::mask_url_credentials` で URL userinfo 部を `scheme://***@host` に置換（ログ、コンソール表示、`[Copy Log]`、`command_preview`、エラーダイアログに適用し、実行引数自体や SSH 形式は対象外）
