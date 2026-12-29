# CrustGit 詳細設計書 (Rust + Iced / Codicons 版)

## 1. システム全体構成

本システムは、Windows エクスプローラーに統合される「COM DLL」と、実際の Git 処理および UI 描画を担う「実行ファイル (EXE)」の 2 層構造で構成される。

### 1.1. 配布パッケージおよびコンポーネント

専用インストーラーや Rust 側のレジストリ登録処理は持たず、以下の 5 ファイルを同梱した Zip アーカイブとして配布する。

- Iced のソフトウェアレンダラ（`tiny-skia`）を標準有効化する。
- これにより、ハードウェアアクセラレーション非対応の VM 環境でも外部 DLL（`opengl32.dll` 等）なしで単体動作する。

| ファイル名 | 役割 |
|---|---|
| `crustgit.exe` | 実際の Git コマンド実行と UI 表示（`iced` + `tiny-skia`）を行うスタンドアロンアプリケーション |
| `crustgit_shell.dll` | エクスプローラーのコンテキストメニュー（`IContextMenu`）にフックするインプロセスサーバー |
| `register.bat` | 初回セットアップ用バッチ（`reg.exe` で COM CLSID およびコンテキストメニューのレジストリキーを登録） |
| `unregister.bat` | アンインストール用バッチ（`reg.exe` で該当レジストリキーを削除） |
| `restart_explorer.bat` | エクスプローラー再起動用バッチ（DLL 更新・削除時のロック解除用） |

### 1.2. プロセス間通信 (IPC)

- DLL からの起動および専用 UI からのディスパッチ起動は、統一された**コマンドライン引数**で行う。
- 認証プロンプト・リベース補助・内蔵ビューア起動時は、環境変数または隠し引数を使用する。

| 起動モード | 起動コマンド / 引数 | 環境変数・前提条件 | 役割 |
|---|---|---|---|
| **通常起動 / ディスパッチ** | `crustgit.exe <Action> <WorkingDirectory> [AnchorPath] [--target <Ref>] [--exec]` | — | DLL からの通常起動（例: `crustgit.exe changes "C:\Projects\my-repo" "C:\Projects\my-repo\src\main.rs"`、`crustgit.exe git-config "C:\Projects\my-repo"`）および UI 間ディスパッチ（例: `crustgit.exe switch "C:\Projects\my-repo" --target "feature/login" --exec`） |
| **Askpass 起動** | `crustgit.exe "<prompt>"`（`args.len() == 2`） | `CRUSTGIT_ASKPASS=1` | `--internal-*` および正規サブコマンドに一致しない場合のみ発火。`argv[1]` を文面とする単一認証ダイアログを描画し、入力結果を `stdout` へ出力して終了（`--internal-*` 起動時は誤起動防止のため `CRUSTGIT_ASKPASS` を除去） |
| **ヘッドレス Reword Todo** | `crustgit.exe --internal-reword-todo <todo_file>` | `GIT_SEQUENCE_EDITOR` 経由 | 先頭有効行の `pick ` を `reword ` に置換して即終了（exit 0） |
| **ヘッドレス Msg 適用** | `crustgit.exe --internal-apply-msg <target_msg_file>` | `GIT_EDITOR` 経由 / `CRUSTGIT_EDIT_MSG_FILE` | `CRUSTGIT_EDIT_MSG_FILE` の内容を `COMMIT_EDITMSG`（`<target_msg_file>`）へ上書きコピーして即終了（exit 0） |
| **内蔵 Diff ビュー** | `crustgit.exe --internal-diff <WorkingDirectory> <Path> --left-rev <Rev> --right-rev <Rev> [--old-path <OldPath>] [--left-label <Label>] [--right-label <Label>]` | `std::env::current_exe()` | Changes / Stash Manager / Logs から内蔵簡易 Diff ビューアを別プロセス独立ウィンドウで起動 |
| **内蔵 Merge ビュー** | `crustgit.exe --internal-merge <WorkingDirectory> <Path>` | `std::env::current_exe()` | Changes の `Unmerged` リストから内蔵簡易 Merge ビューアを別プロセス独立ウィンドウで起動 |
| **Submodule Diff 画面** | `crustgit.exe --internal-submodule-diff <WorkingDirectory> <Path> --left-rev <Rev> --right-rev <Rev> [--left-label <Label>] [--right-label <Label>]` | `std::env::current_exe()` | Submodule（gitlink モード `160000`）の Diff をツール設定に関わらず別プロセス独立ウィンドウで起動 |

- **Windows 版 Git (`sh.exe`) 向けパス正規化（ヘッドレス Reword）**:
  - 空白やシングルクォートを含むパスが崩れないよう、一時ファイルパスは環境変数 `CRUSTGIT_EDIT_MSG_FILE` 経由で渡す。
  - `GIT_SEQUENCE_EDITOR` / `GIT_EDITOR` には、`\` を `/` に正規化してシングルクォートで囲んだ実行パスのみを設定する。
  - 設定例:
    - `GIT_SEQUENCE_EDITOR="'C:/Program Files/CrustGit/crustgit.exe' --internal-reword-todo"`
    - `GIT_EDITOR="'C:/Program Files/CrustGit/crustgit.exe' --internal-apply-msg"`

---

## 2. モジュール設計

### 2.1. DLL レイヤー (`crustgit_shell.dll`)

`windows-rs` で実装する。処理を極力軽量に保ち、エクスプローラーの UI スレッドをブロックしない。

#### レジストリ登録構成 (`register.bat` / `unregister.bat` 管理)
DLL 自体は自己登録関数を持たず、バッチファイルから以下のレジストリキーを直接操作する（旧コンテキストメニュー専用）。

| レジストリキー | 用途 |
|---|---|
| `HKCR\CLSID\{<CLSID>}\InprocServer32` | DLL パスおよび `ThreadingModel = Apartment` |
| `HKCR\*\shellex\ContextMenuHandlers\CrustGit` | ファイル右クリック |
| `HKCR\Directory\shellex\ContextMenuHandlers\CrustGit` | ディレクトリ右クリック |
| `HKCR\Directory\Background\shellex\ContextMenuHandlers\CrustGit` | フォルダ背景右クリック |
| `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Approved` | 承認済みシェル拡張の登録 |

- **配置ディレクトリの権限境界（Binary Planting 対策）**:
  - システム全体（`HKCR` / `HKLM`）へ DLL の絶対パスを登録するため、一般ユーザーが書き込み可能なディレクトリへの配置は危険である。
  - 非特権ユーザーや別プロセスによる `crustgit_shell.dll` / `crustgit.exe` の差し替え（管理者権限エクスプローラー等での任意コード実行）を許すリスクがある。
  - 複数ユーザー環境やセキュリティ重視環境では、`C:\Program Files\CrustGit` など**管理者のみ書き込み可能なディレクトリ**への配置を推奨・前提とする。
  - その場合、ログ出力は自動的に `%TEMP%\crustgit\crustgit.log` へフォールバックする。

#### リポジトリ判定・HEAD 取得・状態警告ロジック
- **アンカーパス特定**:
  - 右クリックされた単一のアンカーパスのみを取得する（複数選択時もアンカー以外は無視）。
  - 背景右クリック（`Directory\Background`）時は `IDataObject` を参照しない。
  - 代わりに `IShellExtInit::Initialize` の `pidlFolder` に対し、長パス対応の `SHGetPathFromIDListEx`（32,768 文字バッファ）で必ず解決する。
- **実体 Git ディレクトリ (`git_dir`) の解決**:
  - 上位ディレクトリへ遡り `.git` エントリを探索する。
  - `.git` がディレクトリの場合はそのパスを使用する。
  - `.git` がファイル（`git submodule` / `git worktree`）の場合は先頭行の `gitdir: <path>` を読み取り、絶対パスへ解決する。
- **HEAD 状態の優先取得（`Branch/Tag ... [...]` 表示用）**:
  1. `<git_dir>/HEAD` をパースし、ブランチ名であれば採用する。
  2. ハッシュ（Detached HEAD）の場合、`<git_dir>/refs/tags/` および `<git_dir>/packed-refs`（ワークツリー時は `commondir` 先も含む）と照合し、一致すればタグ名を採用する。
     - Explorer 応答性保護として、`refs/tags` は再帰走査上限（`MAX_TAG_SEARCH_DEPTH = 16` 階層・`MAX_TAG_SEARCH_ENTRIES = 2,000` エントリ、`entry.file_type()` によるシンボリックリンク非追従）を設け、`packed-refs` は `BufReader` 逐次走査上限（`MAX_PACKED_REFS_LINES = 20,000` 行 / `MAX_PACKED_REFS_BYTES = 4MB`）を設ける。
  3. 該当タグがなければショートハッシュを採用する。
- **状態警告の高速判定とメニュー構築**:
  - 右クリックラグ防止のため、Git プロセス（`git status` 等）は絶対に起動しない。
  - `Path::exists()` で `<git_dir>/MERGE_HEAD` 等の特殊ファイル存在を高速判定する。
  - 特殊ファイル存在時は、アンバー色の警告アイコン付き警告項目を最上部に追加し、直下に `MF_SEPARATOR` を挿入する（押下で `Changes` 画面を起動）。
- **条件付きメニュー (`Rename...`)**:
  - アンカーがリポジトリ内の**ファイル**または**サブフォルダ**かつ単一選択の場合のみ `Rename...` を追加する（リポジトリルート・背景右クリックは除外）。
  - クリック時は `rename` アクションで `crustgit.exe` を起動する。

#### メニューアイコン描画と寿命管理（32bit ARGB `HBITMAP`）
- **ビットマップ生成**:
  - システム標準スモールアイコンサイズ（`GetSystemMetrics(SM_CXSMICON)` × `SM_CYSMICON`、最小 `16px`）のトップダウン 32bit DIBSection（`CreateDIBSection`）を生成する。
  - `MENUITEMINFOW` の `MIIM_BITMAP`（`hbmpItem`）経由で設定する。
- **親メニュー項目 (`"CrustGit"`)**:
  - 埋め込み `common/assets/crustgit.ico` から変換した 32bit ARGB `HBITMAP` を割り当てる。
- **サブメニュー各項目**:
  - 共通クレート `crustgit-common` 内に埋め込んだ Microsoft Codicons フォントリソース（`crates/common/assets/codicon.ttf`）を使用する。
  - Direct2D（`ID2D1DCRenderTarget`）＋ DirectWrite（`IDWriteInMemoryFontFileLoader`、`D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE`）で描画する。
  - 描画失敗時はパニックせず、テキストのみでフォールバックする。
- **寿命管理**:
  - 生成した全 `HBITMAP` ハンドルを `CrustGitShellExt.bitmaps` に保持する。
  - `Drop` 時に `DeleteObject` で確実に破棄し、GDI リソースリークを防ぐ。

#### プロセス起動 (`ShellExecuteW`)
- 確定済み作業ディレクトリと単一アンカーパスを渡して、非同期で `crustgit.exe` を起動する。
- 日本語・空白を含むパスはダブルクォートで囲む。
- ドライブ直下（`D:\` 等）の末尾 `\` が `\"` としてエスケープ解釈されないよう、末尾 `\` を `\\` にエスケープする（ルート以外は末尾 `\` をトリム）。

---

### 2.2. EXE レイヤー (`crustgit.exe`)

`clap` による引数解析後、`iced`（ソフトウェアレンダリング優先の `tiny-skia` バックエンド）による Elm アーキテクチャ（TEA: `State` / `Message` / `update` / `view`）GUI ループを起動する。

#### 2.2.1. レンダラー・フォント・IME・ASCII 制限・多言語・永続化
- **レンダリングバックエンド制御（VM 環境最適化）**:
  - ハードウェアアクセラレーション非対応 VM（KVM / SPICE / Hyper-V 等）での CPU 負荷増大と DXGI/GPU エラーを防ぐ。
  - 起動直後に環境変数 `ICED_BACKEND=tiny-skia` を設定（または `Cargo.toml` で `tiny-skia` フィーチャを優先有効化）し、CPU 向け 2D ベクターラスタライザ `tiny-skia` で描画する。
  - Iced の差分描画により、ユーザー操作や非同期完了イベントがないアイドル時は再描画を停止し、CPU 負荷をほぼ 0% に抑える。
- **フォント初期化（Codicons + システムフォントフォールバック）**:
  - **アイコンフォント**:
    - **Microsoft Codicons（`codicon.ttf`、約 150KB、CC-BY-4.0 License）** を共通クレート `crustgit-common` 経由で `include_bytes!` 埋め込みし、`iced::Settings::fonts` で起動時登録する。
    - `crustgit-common::icons` に Unicode コードポイント（`char`）定数を集約する。
    - `crustgit` 側の `fonts.rs` で `ICON_FONT` 定数と `icons` を再エクスポートし、`text(icon).font(ICON_FONT)` で描画する。
  - **日本語・一般テキストフォント**:
    - 配布サイズ削減のため外部フォントは同梱しない。
    - `iced` 内蔵 `cosmic-text` エンジンによる OS システムフォントフォールバックを利用する（Windows 環境は `Meiryo` 優先、未導入時は `Yu Gothic UI` / `Yu Gothic` / `MS Gothic`、および `Segoe UI Emoji` 等）。
    - 環境により絵文字が豆腐化する場合は、Codicons グリフまたは ASCII バッジへフォールバック可能とする。
- **日本語 IME 入力ガード**:
  - `iced`（`cosmic-text` + `winit`）はネイティブの IME プリエディット（変換中文字列表示）をサポートする。
  - 検索ボックスや単一行入力モーダル（Askpass / Rename / Create Tag / Create New Branch / Create Stash 等）では、`text_input::on_submit` と IME 変換確定の `Enter` を区別して処理し、誤送信やフォーカス喪失を防ぐ。
- **ASCII 専用入力フィルタリング・引数インジェクション対策バリデーション**:
  - **即時サニタイズ（`on_input`）**:
    - ブランチ名（Changes の `New Branch` 含む）・タグ名・リモート名・リポジトリ URL・Clone Depth 等が対象。
    - 全角文字・空白・Git Ref 禁止文字（`~ ^ : ? * [ \`）や制御文字を即時除去して `State` に格納する共通ヘルパーを適用する。
    - URL / Clone フォルダ名は `sanitize_url_input` / `sanitize_dir_name_input` で制御文字を除去する。
  - **例外（日本語入力を許可）**:
    - ファイル／フォルダの `Rename...`、コミットメッセージ、Stash メッセージ、検索フィルター、Clone 先ディレクトリ名（ただしパス区切り・制御文字・`-` 始まりは拒否）。
  - **コマンド組み立て・クリップボード読取時のバリデーション**:
    - `git::validate::validate_git_url` / `validate_clone_dir_name` / `validate_git_ref_name` / `validate_remote_name` を使用する。
    - 先頭 `-`・制御文字・空白・不正スキーム（`ext::` / `fd::` / `file://` 等。許可は `http://` / `https://` / `ssh://` / `git://` / `user@host:path` のみ）・ディレクトリ名のパス区切りや `..` を拒否する。
  - **参照衝突ガード・完全修飾参照化**:
    - ブランチ／タグ作成・リネームの全経路で `git::refs::check_ref_name_conflict` を呼び出し、既存ローカルブランチ・タグとの同名／大文字・小文字違い／同一名前空間内の階層衝突を事前ブロックする（エラー文言は `i18n::tr_ref_conflict` で日英表示）。
    - `Switch` / `Merge` / `DeleteRemoteBranch` / `FastForwardPull` / `Logs`（`logs::data::resolve_branch_full_ref`）では完全修飾参照（`refs/heads/...` / `refs/remotes/...` / `refs/tags/...`）を用い、同名タグ・ブランチが併存するリポジトリでも曖昧参照を防ぐ。
- **超軽量多言語モジュール (`i18n.rs`)**:
  - 外部クレートを使わず、`enum Lang { Ja, En }` と `enum TextKey` によるコンパイル時網羅チェック付き関数 `tr(lang: Lang, key: TextKey) -> &'static str` を実装する。
  - 初回起動時は `GetUserDefaultUILanguage()` のプライマリ言語 ID が `LANG_JAPANESE` (`0x11`) なら `Lang::Ja`、それ以外は `Lang::En` を選択する。
  - DLL 側（右クリックメニュー）は英語固定とし、DLL との設定共有は行わない。
  - EXE 側は `i18n.rs` の定義文言（警告バナー・確認ダイアログ・補足説明文・一部ボタン／ラベル等）を `Settings` に応じて切り替える。
- **超軽量テーマカラーモジュール (`theme.rs`)**:
  - 外部クレートを使わず、`ThemePreference { System, Dark, Light }`・`ResolvedTheme { Dark, Light }`・`ColorKey` によるコンパイル時網羅チェック付き関数 `color(theme: ResolvedTheme, key: ColorKey) -> Color` を実装する。
  - `System` 選択時は OS のアプリテーマ設定（Windows はレジストリ `AppsUseLightTheme`）から `Dark` / `Light` を自動判定する。
- **設定の永続化**:
  - アプリ設定（言語、テーマ、Diff / Merge ツール、コミットメッセージ履歴最大 20 件）は `%APPDATA%\CrustGit\settings.json` へ JSON 永続化する（`#[serde(default)]` で後方互換維持）。
  - 各ウィンドウは毎回デフォルトサイズかつ画面中央（`iced::window::Position::Centered`）で起動する。

#### 2.2.2. コアデータ構造・共通選択モデル・共通 UI コンポーネント (Elm アーキテクチャ)

非同期処理中の UI フリーズを防ぐため、各画面の `State` は以下の Enum ベースの管理を行う。

```rust
enum ViewState<T> {
    Idle,                   // 待機中（ユーザー入力待ち）
    Loading,                // Gitコマンド実行中（ローディング表示）
    Finished(Result<T, String>), // 実行完了（結果描画）
}
```

- **共通複数選択モデル (`SelectionState`)**:
  - **対象**: Changes 画面（Unmerged / Staged / Unstaged / Ignored）、Logs 画面（コミット一覧 / 変更ファイル一覧）。
  - **状態フィールド**: `selected: HashSet<usize>`、`last_clicked: Option<usize>`。
  - **操作判定**: `iced::keyboard::Modifiers`（`control()` / `command()`, `shift()`）と行の `mouse_area`（`on_press` / `on_right_press`）を組み合わせて制御する。
  - **左クリック**:
    - 通常: 単一選択
    - `Ctrl+Click`: トグル
    - `Shift+Click`: `last_clicked` からの範囲選択
    - リスト外余白の `mouse_area` クリック: `clear()`
  - **右クリック**:
    - 未選択行: 単一選択へ切替後にコンテキストメニュー表示
    - 選択済み行: 複数選択を維持してコンテキストメニュー表示
- **全幅リスト行描画**:
  - `container(...).width(Length::Fill).height(22.0)` を `mouse_area` でラップし、選択・ホバー背景（`container::Style`）および左右クリックメッセージを処理する。
  - Iced の `text` ウィジェットは標準で非選択テキストであるため、テキスト選択による右クリック阻害は発生しない。
- **共通コンテキストメニューオーバーレイ (`ContextMenuOverlay`) & 固定インデントメニュー (`icon_menu_button`)**:
  - Iced 標準にポップアップメニューがないため、画面ルートを `stack!` で構成する。
  - 最前面に全画面透明 `mouse_area`（左/右クリックで閉じる）と、クリック座標（画面端クランプ付き）へ配置したフローティングメニュー `container` を重ねる。
  - `icon_menu_button` は左端に固定幅 `22.0px` のアイコン枠（`Codicons` グリフを中央配置）を確保し、`4.0px` 間隔（計 `+26.0px`）からラベルを左寄せ描画する。
- **共通警告バッジ**:
  - `container` の `Style` で「背景色塗りつぶし＋白文字 (`Color::WHITE`)＋角丸 `4.0px`（`border::rounded(4.0)`）」を統一適用する。
  - 注意・状態警告: `Color::from_rgb8(150, 75, 0)`
  - エラー・破壊的操作警告: `Color::from_rgb8(150, 40, 40)`
- **共通仮想スクロールリスト (`VirtualList`)**:
  - Iced 標準の `scrollable` は全子要素をレイアウト計算するため、数千行（Logs 1000 件や大量の Ignored）では負荷が高い。
  - `scrollable` の `on_scroll` ビューポート位置と固定行高（`22.0px`）から可視インデックス範囲 `[start..end)` を算出する。
  - 上部に `Space::with_height(start * 22.0)`、下部に `Space::with_height((total - end) * 22.0)` を配置し、可視行のみを構築する。

#### 2.2.3. 非同期ワーカー・アーキテクチャ

- **コンソールレス起動**:
  - すべての `std::process::Command` に `creation_flags(0x08000000)`（`CREATE_NO_WINDOW`）を付与する。
- **`git.exe` 絶対パス解決とキャッシュ (`OnceLock`)**:
  - Binary Planting / Untrusted Search Path リスクを低減するため、`git::command::resolve_git_executable` を使用する。
  - `PATH`（`.`・空要素・相対パスを除外）および標準インストール先（`Program Files\Git\cmd\git.exe` 等）から正規の `git.exe` 絶対パスを初回解決して `OnceLock` に固定する。
  - `get_git_version` や `git gui blame` を含む全 `git` 呼び出しで使用する（未検出時は `"git"` へフォールバックしない）。
  - 同様の対策として、外部ツール検出時の `PATH` 探索でも空要素・相対パスを除外し、`reg.exe`（`settings.rs`）および `taskkill.exe`（`git::stream`）は `SystemRoot\System32\` 配下の絶対パスへ解決して起動する。
- **悪意あるリポジトリに対する信頼境界の前提**:
  - 本アプリは Git CLI ラッパーであるため、信頼できないリポジトリを開くと `.git/config`（`core.fsmonitor` / `core.sshCommand` / 外部ドライバ等）や `.git/hooks` が Git 本体により評価・実行されるリスクがある。
  - そのため `safe.directory`（`dubious ownership`）保護はバイパスせず、信頼できるリポジトリのみを扱う前提とする。
- **既定リモート解決 (`resolve_default_remote`)**:
  - `git remote` 結果に `origin` があれば `Some("origin")`、なければ先頭 1 件、0 件時は `None` を返す（`origin` ハードコード排除）。
- **パス正規化**:
  - `std::fs::canonicalize()` が返す `\\?\` プレフィックスは MSYS2/MinGW 版 `git.exe` でエラーとなるため、実行前に必ず除去する。
- **共通エンコード判定 (`encoding.rs`)**:
  - `encoding_rs` を用い、「BOM チェック → UTF-8 検証 → BOM なし UTF-16LE 判定 → バイナリ判定 → Shift-JIS フォールバック」の順で判定する。
  - `git gui blame` 起動時は `-c gui.encoding=<utf-8|cp932|utf-16le|utf-16be>` を付与する。
- **`safe.directory` (`dubious ownership`) 明示**:
  - `fatal: detected dubious ownership in repository` 時は 0 件扱いせず、エラー内容と `git config --global --add safe.directory ...` の案内を明示する。
- **オプション／引数インジェクション (Argument Injection) 対策**:
  - 位置引数（URL、ディレクトリ名、ファイルパス、ブランチ名、タグ名、リモート名等）を渡す Git サブコマンドでは、オプションと位置引数の間に必ず `--` セパレータを付与する（オプション引数は `--` より前に配置）。
    - 対象例: `clone`, `remote add`, `push`, `switch`, `merge`, `branch`, `tag`, `revert`, `cherry-pick`, `stash`, `ls-remote`, `for-each-ref`, `mv`, `cat-file`, `merge-base`, `gui blame`（コミット未指定時のみ。コミット指定時は `git gui blame` のパーサ不具合回避のため `--` を付与せず `validate_revision_arg`＋`-` 始まりパスの `./` プレフィックスで保護）等。
  - `git reset` や `git rev-parse` のように Git 仕様上 `--` がパススペック区切りとして解釈されるサブコマンドでは `--` を前置せず、`validate_revision_arg` で先頭 `-`・制御文字・空白を拒否する。
- **非同期実行 (`Task::perform` / `Subscription`) と世代管理**:
  - 単発コマンドやスナップショット読み込みは `iced::Task::perform` でバックグラウンド実行し、完了 `Message` を `update` へ返す。
  - ストリーミング出力（コンソール実行画面）は `iced::Subscription`（バックグラウンドスレッドの `BufRead` からチャネル経由でチャンク送信）で行単位に受信する。
  - レースコンディション防止のため単調増加の `request_id: u64` を付与し、最新 ID と一致しない古い結果は `update` で破棄する。

| 環境変数 / CLI 引数 | 設定値 | 適用範囲・目的 |
|---|---|---|
| `LC_ALL` | `C.UTF-8` | 全コマンド共通。日本語 Windows での Git 出力ローカライズによる警告・エラー検知破綻を防止 |
| `GIT_EDITOR` | `:` | 全コマンド共通。マージ等の対話エディタ起動をブロック |
| `GIT_TERMINAL_PROMPT` | `0` | 全コマンド共通。端末プロンプト待機によるハングを防止（通常時はこの設定のみ付与し、Askpass 関連環境変数は付与しない） |
| `GIT_ASKPASS` / `SSH_ASKPASS` | `<current_exe>` | リモート操作（`Clone`, `Fetch`, `Pull`, `Push`, `DeleteRemoteBranch`, `SubmoduleUpdate`, `SparseCheckout` 等）のみ。認証要求を自アプリの Askpass ダイアログへ委譲 |
| `SSH_ASKPASS_REQUIRE` | `force` | リモート操作のみ。SSH 認証時に強制的に Askpass を使用 |
| `CRUSTGIT_ASKPASS` | `1` | リモート操作のみ。Askpass 起動モードの識別フラグ（通常時は誤起動防止のため `env_remove` で除去） |
| `-c core.quotepath=false` | サブコマンド前に強制付与 | 全コマンド共通。非 ASCII パスの 8 進数エスケープ文字化けを防止（パース系は `-z` 併用） |

---

## 3. 画面・機能別 詳細設計

### 3.1. Changes 画面 (変更一覧・競合解決)

#### 状態検知ロジック（更新時および `Ignored` タブ初回選択時に実行）
1. **特殊状態・ロック検知**:
   - `git_dir` 配下の `MERGE_HEAD`, `CHERRY_PICK_HEAD`, `REVERT_HEAD`, `rebase-merge/`, `rebase-apply/`, `index.lock` の存在をチェックする。
2. **デフォルトメッセージの読込・補完（優先順位）**:
   - **優先 1（特殊ステータス時）**:
     - `<git_dir>/MERGE_MSG`（Rebase 時は `rebase-merge/message` または `rebase-apply/final-commit`）を読み込む。
     - マージ中（`MERGE_HEAD` 存在かつ非 Detached HEAD）のみ、1 行目が `"Merge "` で始まり `" into "` を含まない場合に末尾へ ` into <current_branch>` を自動付与する。
     - `# Conflicts:` セクションおよび配下の競合ファイル行（タブ・スペース両インデント対応）は**先頭の `#` を残したまま保持**する。
     - それ以外の案内コメント行のみ除外する（`Merging` / `CherryPicking` / `Reverting` / `Rebasing` に共通適用）。
   - **優先 2（通常状態・`SQUASH_MSG` あり）**:
     - `<git_dir>/SQUASH_MSG` が存在すれば同様に整形して読み込む。
   - **優先 3（通常状態・`commit.template` あり）**:
     - 上記がいずれも存在しない場合、`git config --path --get commit.template` で取得したテンプレートファイルを読み込む。
3. **Stash 一覧取得**:
   - `git stash list -z --format="%gd%x1f%H%x1f%gs%x1f%ci"` を実行・パースする。
4. **変更ファイル取得**:
   - `git status --porcelain -z`（`Ignored` タブ初回選択後＝`ignored_loaded == true` 時のみ `--ignored` 追加）＋ `git ls-files -s` / `git ls-tree` によるモード `160000` 判定を実行する。
   - **リネーム・コピーの 2 パス消費**: `R` / `C` を含むエントリは `XY <new_path>\0<old_path>\0` の 2 トークンを必ず消費する。
   - **Submodule 判定 (`is_submodule: bool`)**: モード `160000`（gitlink）を検知し、`SubmoduleSummary`（`old_commit`, `new_commit`, `has_modified_content`, `has_untracked_content`）を構築する。
   - **Worktree 扱い**:
     - リンクされた Worktree を直接開いた場合は通常作業ツリーとして動作する。
     - 親リポジトリ配下の別 Worktree ディレクトリは未追跡ディレクトリ（`?? dir/`）として扱う。

#### データモデル・ステータス分類
同一パスへの重複状態（`MM`, `AM` 等）を上書きしないよう、Map ではなく `Vec<FileChange>` で保持する。

| セクション | 対象ステータスコード | 備考 |
|---|---|---|
| `Unmerged` | `UU`, `AA`, `DD`, `AU`, `UA`, `DU`, `UD`（全 7 種） | `is_conflicted = true`。1 件以上存在時のみ `Unmerged` タブを表示・自動切替（見出し行なし） |
| `Staged` | 1 文字目が空白・`?`・`!` 以外（`M `, `A ` 等） | `MM` / `AM` は Staged・Unstaged 両方に生成。`Staged/Unstaged` タブ内で描画 |
| `Unstaged` | 2 文字目が空白・`!` 以外（` M`, `??` 等） | `??` は `is_untracked = true`。`Staged/Unstaged` タブ内で描画 |
| `Ignored` | `!!` | `Ignored` タブ初回選択後に遅延取得。`Ignored` タブ内で見出し行なし・フッター非表示で描画 |

#### ファイル・フォルダ操作ハンドラ
- **`Rename...`（DLL 経由起動）**:
  - 移動先の親フォルダがなければ `std::fs::create_dir_all` で自動作成する。
  - 移動先に別の既存ファイルがある場合は上書き確認を表示する（Windows のケースリネーム時はスキップ。未追跡のケースリネームは一時名経由の 2 段階 `fs::rename`）。
  - `git ls-files --error-unmatch <path>` で追跡状態を判定し、追跡済みは `git mv -f <old> <new>`、未追跡は `std::fs::rename` を実行する。
- **`Delete`（Changes 画面）**:
  - 確認ダイアログ後、追跡済みは `git rm -f <paths>`、未追跡または `Ignored` は `fs::remove_file` / `fs::remove_dir_all` を実行する（混在選択時は両方へ振り分け）。
- **`Stage (Force add)`（`Ignored` 右クリック）**:
  - `git add -f <paths>` で強制ステージングする（Unstage で元の `Ignored` へ戻る）。

#### UI 表現・エッジケース・アクション仕様
- **Unborn HEAD 対応**:
  - `git rev-parse --verify HEAD` で `is_unborn` を判定する。
  - Unborn 時は Unstage に `git rm --cached -f -r --` を使用する。
  - Staged Diff の比較元は空バイト列扱いとする。
- **パスコピー (`Copy Full Path` / `Copy Relative Path`)**:
  - 全セクション（`Unmerged` / `Staged` / `Unstaged` / `Ignored`）で単一・複数選択に対応し、選択パスを改行（`\n`）区切りでクリップボードへコピーする。
  - 削除済みファイル（`D`）にも対応するため `fs::canonicalize` は使用しない。
  - `working_dir` から `\\?\` プレフィックス除去・末尾スラッシュトリム・OS 標準セパレータ正規化（Windows は `\`）を行って結合する。
- **ディレクトリ・バイナリ Diff 抑止**:
  - 非 Submodule のディレクトリ（末尾 `/` または `is_dir()`）は Diff 起動を抑止する。
  - 通常ファイルは先頭 8KB でバイナリ判定する（Staged は Index/HEAD、Unstaged は作業ツリー実体）。
    - **内蔵ビューア（`BuiltIn`）選択時のみ** Diff / Merge をスキップし、ダブルクリック時はバイナリ非対応ダイアログを表示する。
    - 外部ツール選択時はバイナリもそのまま外部ツールへ渡す。
- **Submodule 行と専用 Diff**:
  - 状態サマリー表示:
    - ポインタ変化時: `libs/core [Submodule: a1b2c3d → e4f5g6h]`
    - 内部変更時: `tr()` 経由で modified / untracked 表記
  - ダブルクリック／`Diff` 時はツール設定に関わらず `--internal-submodule-diff` を別プロセス起動する。
  - `Revert` 時は `git submodule update --force -- <path>` を実行し、内部 dirty 時は `reset --hard` / `clean -fd` の実行可否も確認ダイアログで選択可能とする。
- **一括コマンドのチャンク分割**:
  - Stage / Unstage / Revert / Delete およびコンフリクト一括解消（`Resolve`: `Ours` / `Theirs` / `Current`）のパス引数は、共通関数 `git::command::build_chunked_git_commands` により安全長（8,192 bytes 単位）でチャンク分割し、Windows のコマンドライン長上限を回避する（Logs 画面の `Restore` でも同様にチャンク分割する）。
- **ヘッダー・セクション見出し・フィルター**:
  - 通常時（非特殊状態・`index.lock` なし）は `Status: Normal` 行を省略し、`Branch:` 行右端に `[↻]` を配置する。
  - ブランチ名のみ青（`rgb(15, 95, 200)`）＋太字で強調する（Logs 画面ヘッダー・Branch / Tag 画面の現在ブランチ表示とも共通）。
  - 見出しは折りたたみ可能な `▼` / `▶`（または Codicons 矢印）トグルボタン＋ Bold 体とする（`Unmerged` / `Staged` / `Unstaged` は既定展開、`Ignored` は既定折りたたみ）。
  - `Unmerged` 横のみクリムゾン背景＋白文字の `Conflict` バッジ（Codicons 警告アイコン付き）を付与する。
  - 全セクションを単一の仮想スクロール（`VirtualList`、固定行高 `22.0px`）で描画する。
  - 各リストはスナップショット読み込み時にパス名昇順（大文字・小文字非区別）でソートし、ステータスコード列は固定幅（`26.0px`）で描画してパス開始位置を揃える。
  - `Filter:` 入力時は選択状態をリセットし、見出しを `"{Section} ({filtered} / {total})"` として一括 `[-]` / `[+]` ボタンを無効化する。
- **Continue / コミット / ディスパッチ**:
  - `is_conflicted` が残る間はコミット無効とする（`Merging` 中は `staged` が空でもコミット可）。
  - 解消後の `[Continue]` 押下時:
    - Merge / Cherry-pick / Revert: タイトル入力必須とし、入力内容で `git commit` を実行する。
    - Rebase: `rebase-merge/message`（または `rebase-apply/final-commit`）へ書き戻し、`GIT_EDITOR=":"` ＋ **`-c commit.cleanup=whitespace`** 付きで `git rebase --continue` を実行して `#` 始まり行を保護する。
  - コミットメッセージ入力欄（スプリッターで高さ調整可能なフッター、初期 `180.0px`・最小 `128.0px`）:
    - 単一行タイトル（`text_input`）＋複数行ボディ（`text_editor`・`height(Length::Fill)` で残余高さを占有・内部スクロール）を上下に分離配置する。
    - 既定メッセージ・`Amend`・履歴適用時は、1 行目をタイトル、2 行目が空行なら 3 行目以降（非空なら 2 行目以降）をボディへ分割して反映する。
    - コミット／`Continue` 時は空行（`\n\n`）で結合して渡す（タイトル未入力時はコミット無効）。
    - フッター最下段の `[メッセージ履歴]`（`Message History`）ボタンからモーダル（`560 x 420` px）を開き、直近 20 件の履歴をプレビュー・選択して上書きできる。
  - コミット成功時（通常コミット・`Commit & Push`・特殊状態 `Continue`）:
    - `AppSettings::record_commit_message` で空白トリム・重複排除（先頭移動）・最大 20 件切り捨てを行い、`settings.json` へ自動保存する。
  - `Amend` ON 時:
    - `git commit --amend` を実行する。
    - 直前メッセージ読込時に既存入力がある場合は `views::message_modal` で上書き確認モーダルを表示する（`Yes` でクリア後に上書き、`No` で既存入力維持）。
  - `New Branch` ON 時:
    - `git switch -c <branch>` 成功後に `git commit` を実行する（`Amend` ON 時および特殊ステータス中は非活性）。
  - `[Commit & Push]`:
    - コミット成功後に `crustgit.exe push <working_dir> --exec` を別プロセス起動する。
- **競合解決アクション**:
  - `Resolve Ours` / `Resolve Theirs`:
    - 通常ファイルは `git checkout --ours/--theirs -- <paths>` ＋ `git add -- <paths>`（採用側に実体がない場合は `git rm -f -- <paths>`）。
    - `Rebasing` 中はメニューラベルに `(Upstream)` / `(Current)` を補足表示する。
    - Submodule の採用側は `git ls-files -u -z` でモード `160000` を確認し、`git update-index --cacheinfo=160000,<hash>,<path>` で解決する（型コンフリクトで通常ファイル側を採用時は `checkout` ＋ `add`）。
  - `Resolve Current`:
    - 通常ファイル（非ディレクトリ・壊れたシンボリックリンク含む）は `git add -- <paths>`、不在時は `git rm -f -- <paths>`。
    - 通常ファイルにコンフリクトマーカー（`<<<<<<<` / `|||||||` / `>>>>>>>`）が残存している場合は確認モーダルを表示する。
    - Submodule は `.git` が存在する初期化済みのみ `add`、不在時は `git rm -f` とし、未初期化ディレクトリのみ存在時はエラー案内を表示する。
  - **Submodule 解決後の同期案内**:
    - 採用側で解決した Submodule の実体 `HEAD` が選択コミットと異なる場合、完了後に `Submodule Update` 実行を提案する案内モーダルを表示する。
  - `Merge`: 内蔵 Merge ビュー（`--internal-merge`）または外部ツールを起動する（起動失敗時はエラーモーダルで通知）。
    - 単一選択かつ作業ツリーに非ディレクトリ実体が存在し、削除競合（`DU` / `UD` / `DD`）・片側追加競合（`AU` / `UA`）・Submodule 競合以外のみ有効（`BuiltIn` 時はバイナリ不可）。
  - **多重実行ガードと失敗時更新**: Git コマンド実行中（`busy == true`）は変更系アクションをガードし、コマンド失敗時もスナップショットを再読込する。
- **Logs 画面起動**:
  - **`[Log]`**: 既存の `MenuLog` と同様に `spawn_sub_exe(&["logs", &wd])` で非ブロッキング独立起動する（常時活性、`--target` 省略により非 Detached HEAD 時はカレントブランチを自動解決）。
- **Stash 連携ハンドラ**:
  - **`[Stash...]`**:
    - 変更 1 件以上・通常状態・競合 0 件のみ有効。
    - `git stash push [-u] [--keep-index] [-m "<message>"]` を非同期実行し、親画面を自動更新する。
  - **`[Stashes (N)]`（独立ウィンドウ `crustgit.exe stash-manager`）**:
    - 上下 2 ペイン構成（上: Stash 一覧 / 下: 変更ファイル一覧）。各ペインとも余白クリックで選択解除。
    - 変更ファイル取得（`request_id` 世代管理付き）:
      - `git stash show -u --name-status -z <stash@{n}>` で変更ファイルを取得する。
      - `git rev-parse --verify -q <stash@{n}>^3` による `^3` 存在確認、および `git diff-tree --raw -z <stash@{n}>^ <stash@{n}>` による gitlink (`160000`) 判定を行う。
      - リネームは `path_dst [← path_src]` 形式で表示する。
    - メニュー・アクション:
      - 上ペイン行の右クリックメニュー: `Apply` / `Pop` / `Create branch...` / `Drop`
      - 下ペイン行の右クリックメニュー（`Diff`）・ダブルクリック: 差分ビューアを起動
      - ヘッダー: `Clear All` / `Refresh`
    - Diff 比較仕様:
      - 追跡変更: `<stash@{n}>^` vs `<stash@{n}>`（リネーム `R` 時は `old_path` も引き継ぎ）
      - `-u` 未追跡ファイル（`^3` 由来）: 空ツリーハッシュ `4b825dc642cb6eb9a060e54bf8d69288fbee4904` vs `<stash@{n}>^3`
      - Submodule はツール設定に関わらず `--internal-submodule-diff` を起動（外部ツール起動時は `launch_external_diff_with` を使用）
    - `Apply` / `Pop` / `Create branch...` は完了後にウィンドウを閉じ、親画面を Refresh する（コンフリクト時は通知ダイアログ後に `Unmerged` へ引き継ぎ）。

---

### 3.2. Logs 画面 (履歴・検索機能)

#### 状態検知・データ取得・パース
- **状態検知**:
  - 特殊ファイル（`MERGE_HEAD` 等）チェックと `git for-each-ref` による `%(upstream:track)` 取得を行う。
  - 特殊状態中は履歴・作業ツリー変更操作を一括ロックする。
- **ログ取得フォーマット**:
  - `git log -z --pretty=format:"%H%x1f%P%x1f%D%x1f%s%x1f%b%x1f%an%x1f%ad" --date=format-local:"%Y/%m/%d %H:%M:%S"`
  - 区切りに `%x1f` と NUL `-z` を使用し、メッセージ内の `|` や改行によるパース崩れを防止する。
- **検索フィルタ**:
  - `SearchKind::Message` / `Author` は `--fixed-strings`（`-i` 併用）を付与し、正規表現メタ文字を含む入力をリテラル部分一致として扱う。
  - `SearchKind::Path` は `:(top,icase)` pathspec を組み立てる（`\` → `/` 正規化、`[`・`]` のリテラルエスケープ、禁則文字・ドライブレター絶対パス・`..` ガード、ワイルドカード未指定時は `*<pattern>*`）。ディレクトリスコープ指定時は `:(top,icase)<escaped_anchor>/<pattern>` として AND 相当に合成する。
- **フルハッシュ保持**:
  - 表示は短縮 7 桁だが、内部データと全 Git コマンド引数には必ず `%H`（40/64 桁）を使用する。
- **Unborn HEAD / 大規模リポジトリ対策**:
  - `does not have any commits yet`（exit 128）は 0 件扱いとする。
  - 初期および条件変更時は日付未指定（期間制限なし）＋初期上限 `-n 1000` で取得する（取得結果の日付を `Date` 欄へ自動設定しない）。
  - `Date` フィルターは ReadOnly 表示枠＋`[CAL]` 日付範囲選択ダイアログ（`Apply` で適用）＋`[x]` 解除ボタンで構成し、指定時のみ `--since="YYYY-MM-DD 00:00:00"` / `--until="YYYY-MM-DD 23:59:59"` を付与する。
  - コミット一覧上部に取得済みの最古〜最新日時と件数サマリーを表示し、上限到達時のみ同ヘッダー行右端に `[さらに読み込む (+1000件)]` を表示する。
  - `+1000件` 追加読み込み時は選択中のコミットとスクロール位置を維持し、条件変更時は上限を `1000` へリセットする。
- **Ref パース (`%D`)**:
  - `git log` に `--decorate=full` を付与して完全修飾形式で取得し、`tag: refs/tags/...` および `refs/remotes/...`（`*/HEAD` 除外）のみを抽出する（`refs/heads/...`・`HEAD` 単体・`HEAD -> ...`・未修飾トークンは除外する）。
- **Hash カラムの進行・分岐可視化**:
  - 対象ブランチごとの追跡リモートを `git rev-parse --symbolic-full-name <target_ref>@{upstream}` で完全修飾参照として取得し、`refs/remotes/`・`refs/heads/` プレフィックスを除去して正規化する。
  - ローカルブランチかつ追跡リモートありの場合は `git log <target> <upstream>` で双方を起点に取得する。
  - `git rev-list <upstream>..<target>`（未 Push＝薄い青）と `git rev-list <target>..<upstream>`（未 Pull / 分岐＝薄い赤）で `Hash` セル背景を塗り分ける。
  - レイアウトは `[コミットタイプバッジ] ハッシュ [先端バッジ]` 形式に統一する:
    - `git rev-list --first-parent` で対象ブランチの第 1 親本線集合を取得する。
    - 短縮ハッシュ（等幅フォント、Windows は `Cascadia Mono`、未導入時は `Consolas`）の**前**に固定幅（`14px`）でコミットタイプバッジを描画する（本流通常: `COMMIT_MAINLINE`、本流マージ: `COMMIT_MERGE_MAINLINE`、本線外通常: `COMMIT_MERGED`、本線外マージ: `COMMIT_MERGE_MERGED`）。
    - 短縮ハッシュの**後ろ**に先端バッジ（ローカル先端 `PIN`（リモート閲覧時は非表示）・追跡リモート先端 `GLOBE`・タグ有無 `TAG` の各 Codicons アイコン）を各最大 1 つ配置する（ホバーで詳細ツールチップ）。

#### 変更ファイル取得・3 ペインレイアウト
- **変更ファイル取得（`request_id` 世代管理）**:
  - 単一・複数選択共通: 最古選択コミットの第 1 親（`<oldest>^1`、初回コミット時は空ツリーハッシュ `4b825dc642cb6eb9a060e54bf8d69288fbee4904`）と最新選択コミット（`<newest>`）の 2 点間比較（`git diff-tree --no-commit-id -r`）で取得する。
  - `Copy Details` 操作:
    - 一度に最大 100 件の上限ガードを設け（超過時は通知モーダルを表示）、`git diff-tree --stdin -r --root -m --first-parent -z --format=tformat:%x1e%H%x1e` を `--name-status` / `--numstat` の 2 プロセス並列で一括取得する。
    - `stdin` 書き込みは並列スレッドで実行し、Windows でのパイプデッドロックを回避する。
    - 実行中（クリップボード書き込み完了 `CopyDetailsFinished` まで）は待機オーバーレイ（`is_copying_details`）およびクローズ保護を維持する。
  - パス名の昇順（`path.to_ascii_lowercase()` 優先、同値時は `path` 昇順）でソートする。
  - **パス名フィルタ（ペイン③上部）**:
    - `Filter:` 入力欄（`x` クリアボタン付き）を配置し、`path` およびリネーム元パス（`old_path`）に対する大文字・小文字非区別部分一致で絞り込む。
    - 変更時は選択状態をクリアし、スクロールを先頭へ戻す。
  - **マージコミット単一選択時の絞り込み**:
    - ペイン③上部に `[ ] マージ時の手動修正のみ表示`（英語: `Show manual merge edits only`、既定: OFF）を表示する。
    - OFF 時: 従来通り第 1 親（`^1`）との比較による全変更ファイルを表示する。
    - ON 時: `git show --remerge-diff --format=`（`--name-status -z` / `--numstat -z` / `--raw -z`）で自動マージ結果と実際のマージ結果の差分があるファイルのみに絞り込む（0 件時は「マージ時の手動修正はありません（自動マージのみ）」を表示）。
    - Diff ビューア起動時（内蔵・外部共通）も `git show --remerge-diff` を用いて自動マージ結果との差分を表示する。
    - 別のコミット選択や複数選択への切替時は自動的に OFF へリセットする。
  - **バイナリ・リネーム扱い**:
    - `--numstat` が `-\t-\t<path>` の場合は `is_binary = true` とし、`Binary` 表記とする。
    - 内蔵ビューア（`BuiltIn`）選択時のみ Diff を抑止し、ダブルクリック時はバイナリ非対応 `Notice` ダイアログを表示する（外部ツール選択時はそのまま外部ツールへ渡す）。
    - `-z` の `R` / `C` は旧パス・新パスの 2 トークンを消費し、`name_dst [← name_src]` で表示する。
- **3 ペイン高さ制御と Fill 設計（Iced `pane_grid` またはカスタム水平スプリッタ）**:
  - 中央領域の 3 ペイン構成（各ペインに独立縦スクロール `scrollable` と固有 `scrollable::Id` を設定）:
    - ①ログリスト: 初期 `260.0px` / 最小 `100.0px`（上部に取得済み期間・件数サマリーと、上限到達時のみ右端 `[さらに読み込む (+1000件)]`）
    - ②詳細プレビュー: 初期 `110.0px` / 最小 `60.0px`
    - ③変更ファイルリスト: 残余高さ `Length::Fill` / 最小 `80.0px`
  - 境界に高さ `6.0px` のドラッグ可能水平セパレータ（`mouse_area` + `Interaction::ResizingVertically`）を配置する。
  - ウィンドウ縮小時は③が最小高さを下回らないよう①②の高さを自動クランプする。
  - ①③の各テーブルは、ドラッグ可能な列幅ハンドル（`mouse_area` + `Interaction::ResizingHorizontally`）付き固定ヘッダー行＋仮想スクロール行リストで構成する。
- **コミット詳細プレビューペイン**:
  - 単一選択時: フルメッセージ・作成者・日時・ハッシュに加え、`Tags:`（`TAG` アイコン付き） / `Remotes:`（`GLOBE` アイコン付き）を省略なしで列挙する。
  - マージコミット（親 2 以上）単一選択時: `git log -z <hash>^1..<hash> --pretty=format:"%H%x1f%ad%x1f%an%x1f%s" --date=format-local:"%Y/%m/%d %H:%M:%S"` で子コミット一覧を取得し、`Merged Commits (N):` として列挙する。
  - 複数選択時: 全選択コミットの情報を列挙する。

#### コンテキスト閲覧・アクション実行・Changes 連携
- **`Show surrounding commits`（単一）**:
  - 検索・日付制限・取得上限・選択コミット・スクロール位置を一時退避し、検索条件コントロール（Target・範囲外チェック・Search・Date）をロックする。
  - `git log <hash>..<target> --reverse -n 50`（祖先にない場合は空）と `git log <hash> -n 51` を連結した最大 101 件を表示し、対象コミットを自動選択・スクロールする。
  - `絞り込み解除` / `Exit Focused View` 時に退避状態を復元する（特殊モードを連続切替した場合も最初の退避内容を維持）。
- **`Show merged commits`（単一・マージのみ）**:
  - 検索・日付制限・取得上限・選択コミット・スクロール位置を一時退避し、検索条件コントロールをロックする。
  - 一覧の先頭に元のマージコミットを表示し、その下に `<hash>^1..<hash>` で取り込まれた子コミット群（本線外アイコン）を並べる。
  - 詳細プレビューペインの `Merged Commits (N):` は従来通り取り込まれた子コミットのみを列挙し、`絞り込み解除` / `Exit Focused View` 時に退避状態を復元する。
- **親コミット移動（単一・親あり）**:
  - 表示項目:
    - 通常コミット: `Move to Parent (<short_hash>)`
    - マージコミット: `Move to Mainline Parent (<short_hash>)`（第 1 親）、`Move to Merged Parent (<short_hash>)`（第 2 親以降）
  - 親コミットが現在のコミット一覧内に存在する場合は単一選択＋中央スクロールで直接移動し、存在しない場合は `Show surrounding commits` へフォールバックする。
- **履歴改変・ファイル操作**:
  - **`Reset`（`--soft` / `--mixed` / `--hard`）**:
    - 有効条件: 単一選択・特殊状態外・`Target` が `HEAD` または現在ブランチ・選択コミットが `HEAD` と第 1 親履歴（本線）上で直線的に繋がっていること（`HEAD` の第 1 親祖先、または分岐なしで `HEAD` を第 1 親祖先に持つ前方コミット）。マージで取り込まれた子コミットや分岐・別ブランチ上のコミットは非活性。
    - 確認ダイアログに現在ブランチと移動先を明記し、過去方向への移動かつ Push 済み時は改変警告を表示する。
    - `--soft` / `--mixed` 完了時は自動起動せず、結果モーダル上の `[Changes を開く]` ボタンから明示的に起動する。
  - **`Cherry-pick`**:
    - 複数選択時は古い順に **`git cherry-pick -x`** を一括実行し、`(cherry picked from commit <hash>)` を自動記録する。
    - 実行結果（単発成功・複数件成功・コンフリクト停止・エラー）はいずれも結果モーダルへ統一して表示する。単発成功時は簡潔な成功モーダル（タイトル・成功バッジ・1 行メッセージ）、複数件実行時やコンフリクト停止（`CHERRY_PICK_HEAD` 存在）・エラー時は `CHERRY_PICK_HEAD` と対象一覧の照合によりコミット別の状態（`Applied` / `Conflict` / `Failed` / `Pending`）と実行コマンド／生出力（折りたたみ可能）を表示する。コンフリクト停止時は Changes 画面を自動起動せず、モーダル上の `[Changes を開く]` ボタンから明示的に起動する。
  - **`Revert`**:
    - 前提条件: `Target` が `HEAD` または現在ブランチ、かつ選択コミットがすべて `HEAD` の祖先（カレント外ブランチ閲覧時や未 Pull のリモート側コミットは非活性）。
    - 通常コミットのみ選択時: 単一・複数ともに有効。複数選択時は新しい順に**1 コミットずつ** `git revert --no-edit <hash>` を実行する。
    - マージコミット選択時: **単一選択時のみ有効**（確認ダイアログにマージ全体の取り消しである旨と適用先ブランチ名を明記し `git revert --no-edit -m 1 <hash>` を実行）。**マージコミットを含む複数選択時は非活性**（個別コミットは `Show merged commits` から実行）。
    - 確認ダイアログに適用先ブランチ（`HEAD` / detached HEAD）を明記する。実行結果はいずれも結果モーダルへ統一して表示し、複数件実行時やコンフリクト停止（`REVERT_HEAD` 存在）・エラー時はコミット別ステータスと詳細出力を表示する（コンフリクト停止時は自動起動せず、モーダル上の `[Changes を開く]` ボタンから明示的に起動する）。
  - **`Edit Message`**:
    - 有効条件: `Target` が `HEAD` または現在ブランチ（カレント外ブランチ閲覧時は非活性）かつ `HEAD` の祖先・非マージ。
    - 空欄時は `[Save]` 非活性、別 Author 時はアンバー注意バッジを表示する。
    - 一時ファイルへ書き出し、`HEAD` は `git commit --amend --only -F <tmp_msg>` を実行する。
    - 過去コミットは未コミット変更なし・範囲内マージなしを検証後、`CRUSTGIT_EDIT_MSG_FILE=<tmp_msg>` ＋ `git rebase -i <hash>^`（初回は `--root`）＋自動 `reword` を実行する（途中失敗で `rebase-merge/` 残留時は自動 `git rebase --abort`）。
  - **`Create new branch...`**:
    - 単一選択・特殊状態外のみ有効（`Detached HEAD` 時も可）。
    - 共通の `Create New Branch` ダイアログを起動する:
      - 「作成後に切り替える」ON: `git switch -c <branch> <hash>` を実行し、`Target` を新ブランチへ切り替えてリフレッシュ（未コミット変更による上書きエラー時は `SwitchOverwriteLocalChanges` 案内を付加）。
      - 「作成後に切り替える」OFF: `git branch <branch> <hash>` を実行してリフレッシュ。
  - **`Delete Tag`**:
    - 1 件は確認ダイアログ、複数件は画面内モーダルオーバーレイ（`stack!`）で選択削除する。
  - **`Export` / `Restore to this commit` / `Diff`**:
    - 複数コミット選択時は `newest` を対象とする（`D` は Export・Restore 非活性）。
    - `Export`:
      - OS ネイティブのフォルダ選択ダイアログで保存先フォルダを選択する（キャンセル時は中断）。
      - `git cat-file --batch` による単一プロセスでの一括エクスポートで、`working_dir` からの相対ディレクトリ構造を維持したまま非同期エクスポートする（単一選択時もフォルダ構造保持）。出力はメモリへ全量展開せずファイルへストリーミング書き出しし、バッチプロトコル保護のため改行文字（`\n` / `\r`）を含むパスは拒否する。
      - 相対パスに `..` や絶対パス要素が含まれる場合はパストラバーサル防止のため拒否する。
      - Windows 環境では `\\?\` 拡張長パスによる `MAX_PATH` 回避、および `MAX_PATH`/予約デバイス名/禁止文字/大文字・小文字衝突/ロック・権限エラー等の詳細ハンドリングを実施する。
      - 完了後にエクスポート先フォルダを OS 標準ファイラで開く。
    - `Restore to this commit`: `git::command::build_chunked_git_commands` でチャンク分割した `git checkout <hash> -- <file>` を実行し、完了時は自動起動せず、結果モーダル上の `[Changes を開く]` ボタンから明示的に起動する。
    - `Blame`: `git::query::launch_git_gui_blame` を shell 版と共用し、削除ファイル `D`・Submodule 以外の単一ファイル選択時に `<newest>` 時点の内容を `git cat-file -p` で取得して文字コード判定のうえ `git gui blame <hash> <file>` を起動する（`git gui blame` のパーサ不具合回避のため `--` なし）。
    - `Diff`: `<oldest>^` vs `<newest>` を起動する（「マージ時の手動修正のみ表示」ON 時はマージ元先端 `<hash>^2` vs マージ結果 `<hash>`、Submodule は `--internal-submodule-diff`）。

---

### 3.3. コンソール付き実行画面 (純粋 GUI パイプ型)

- **初期フェーズ分岐**:
  - `--exec` あり: 設定フェーズをスキップし、起動直後から実行フェーズへ遷移する。
  - `--exec` なし かつ `--target <Ref>` あり: `<Ref>` を読み取り専用（Locked）で表示し、オプションのみ選択させる。
  - いずれもなし: 全入力・オプションが編集可能な設定フェーズを表示する。
- **ロック事前チェック**:
  - 起動前に `<git_dir>/index.lock` の存在を確認し、存在時は確認ダイアログを提示する。
- **プロセス実行・ストリーミング・CP932 フォールバック**:
  - `CREATE_NO_WINDOW` で `git.exe` を起動し、先頭に `-c core.quotepath=false -c color.ui=always` を付与する（`stdin = null`, `stdout/stderr = piped`）。
  - `iced::Subscription` 経由のワーカースレッドで行単位に `std::str::from_utf8` を試行し、失敗時のみ `encoding_rs::SHIFT_JIS` へフォールバックする（フックや Windows OS エラーの CP932 混在対策）。
  - `\r` 検知時はログ末尾行を上書きしてプログレスバーを再現し、同時に `warning:` / `hint:` を検知する。
  - ログは `VecDeque<ConsoleLogLine>` で保持し、`MAX_LOG_LINES = 10,000` 行を超過した場合は古い行から破棄する。
- **ANSI パース・黒背景ログ・クローズ保護**:
  - コンソールログ領域は黒背景 `container::Style` を基調とする。
  - `ConsoleLogLine` にて行追加・更新時に ANSI エスケープシーケンスのパース結果とフォールバック色を事前キャッシュし、描画時に `rich_text!` の `Span` 列へ変換する（ANSI なしの `fatal:` / `error:`（赤）、`warning:`（黄）、`hint:`（シアン）へフォールバック色付け）。
  - `iced::window::close_requests()` を購読し、実行中はウィンドウ終了をブロックする。
  - `[Execute]` は `Configuring` フェーズのみ表示し、完了後は結果バッジと `[Copy Log]` を表示する。
- **Push / Pull 事前検知**:
  - Push 時:
    - `git remote` が空なら URL 入力モードへ遷移し、`remote add` → `push -u <remote> <HEAD|refs/heads/<branch>>` をチェーン実行する。
    - `--target` 解決: `refs/heads/<branch>` はブランチ Push（`-u` 既定 ON、拒否時のカレント Pull 提案は抑止）、`refs/tags/<tag>` またはプレフィックスなしはタグ Push。
    - リモートあり・`@{u}` 未設定時は自動で `-u <remote> HEAD` を付与する。
  - Pull 時:
    - `git status --porcelain`（未コミット変更）と `git rev-list --count @{u}..HEAD`（未プッシュ件数）を取得する。
    - Stash 推奨バナーおよび `--rebase` 推奨バナー（`[Enable --rebase]` 付き）を表示する。

---

### 3.4. Branch / Tag 画面

- **データ取得 (`git for-each-ref`)**:
  - フォーマット: `git for-each-ref --sort=refname --format="%(HEAD)%1f%(refname)%1f%(if)%(*objectname)%(then)%(*objectname:short)%(else)%(objectname:short)%(end)%1f%(if)%(*committerdate)%(then)%(*committerdate:format:%Y/%m/%d %H:%M:%S)%(else)%(committerdate:format:%Y/%m/%d %H:%M:%S)%(end)%1f%(upstream)%1f%(upstream:track)%1f%(symref)"`
  - ソート順:
    - ローカルブランチ: デフォルトブランチ（`<remote>/HEAD` → `init.defaultBranch` → `main` → `master`）を先頭に固定し、それ以外は自然順ソート（Natural Sort）・昇順（大文字・小文字非区別）。
    - リモートブランチ: 自然順ソート・昇順（大文字・小文字非区別）。
    - タグ: 自然順ソート・降順（大文字・小文字非区別）。
  - 注釈付きタグはデリファレンス先（`*`）の対象コミット短縮ハッシュと日時を取得する。
  - `%(upstream)` / `%(symref)` の完全修飾参照から `refs/remotes/`・`refs/heads/` プレフィックスを除去して正規化する。
  - `%(symref)` 非空または末尾 `/HEAD` のリモート Ref は除外する。
  - `refs/heads/` / `refs/remotes/` / `refs/tags/` で 3 リストへ振り分け、`%(upstream:track)` から `ahead` / `behind` / `[gone]` を抽出する。
  - いずれのローカルブランチも `%(HEAD) == "*"` でなければ Detached HEAD と判定し、ヘッダーに `[Create branch here...]` を表示する。
- **ローカル限定（未 Push）タグのサイレント判定**:
  - 画面ロード時はローカル一覧を先行描画しつつ、`resolve_default_remote()` のリモートへ `git ls-remote --tags <remote>` を `Task::perform` で非同期実行する。
  - 完了後に `[local only]` を付与して再描画する。
  - Askpass 誤ポップアップ防止のため、`GIT_ASKPASS` / `SSH_ASKPASS` / `SSH_ASKPASS_REQUIRE` を除去し `GIT_TERMINAL_PROMPT=0` のみで実行する（失敗時はサイレントスキップ）。
- **状態ガード・有効化条件**:
  - 特殊状態中は右クリック操作を一括ロックし、ヘッダーに `[Open Changes]` を表示する（通常時は `Status: Normal` 省略）。
  - ダブルクリックによる `Switch` は行わない。
  - `Merge into '<current_branch>'`: 24 文字超は中央省略。Detached HEAD または自身選択時は非活性。
  - Remote Branch 追跡済み判定: いずれかのローカルの `upstream` と一致 OR 同名ローカルが存在する場合は `Switch (Create local track)` / `Create local branch` を非活性とする。
  - Local `Rename`: `main` / `master` 以外かつ未追跡または `[remote deleted]`（Git 上の `[gone]`）のみ有効。
  - Local `Fast-forward pull`: 非カレント・追跡有効・`ahead == 0 && behind > 0` のみ有効。
- **軽量アクション / ディスパッチ**:
  - `Create new branch...`: `behind > 0` 時は警告バッジ＋リモート最新起点（既定 ON）を提示し、リモート起点または Remote Branch 起点時は必ず `--no-track` を付与する。
  - `Create local branch`: `git branch <branch> <remote>/<branch>`
  - `Fast-forward pull`: `git fetch <remote> <branch>:<branch>`
  - `Rename`: `git branch -m <old> <new>`
  - `Delete Tag`: `git tag -d <tag>`（リモート削除オプション ON 時は `git push <remote> --delete <tag>` 成功後のみ `git tag -d` を実行）
  - `Delete Local Branch`: 確認後に `git branch -d` を実行し、`not fully merged` 失敗時のみ 2 段階目で `-D` 強制削除を確認する。
  - 重い操作（`Switch`, `Pull...`, `Push...`, `Merge`, `Push to remote`, `Fetch`, `Delete Remote Branch`）はコンソール画面へディスパッチする。
  - `Log`（Local / Remote Branch）は `--target <branch>` 指定で Logs 画面へディスパッチする。

---

### 3.5. Settings 画面 / About 画面 / 共通サブダイアログ

- **Settings 画面 (`AppSettings` / `DiffMergeToolKind`)**:
  - `language: Lang`・`tool_kind: DiffMergeToolKind { BuiltIn, VsCode, WinMerge }`・`theme: ThemePreference`・`commit_message_history: Vec<String>`（最大 20 件、`MAX_COMMIT_MESSAGE_HISTORY`）を `%APPDATA%\CrustGit\settings.json` へ永続化する（既定 `BuiltIn`、旧 `"Custom"` 等も `BuiltIn` へフォールバック）。
  - 未検出ツールのラジオボタン（`iced::widget::radio`）は非活性化する。

| ツール | 自動検出パス・レジストリ探索順 | Diff 起動引数 | Merge 起動引数 |
|---|---|---|---|
| **VS Code** (`Code.exe`) | 1. `%LOCALAPPDATA%\Programs\Microsoft VS Code\Code.exe`<br>2. `%ProgramFiles%\Microsoft VS Code\Code.exe`<br>3. `%ProgramFiles(x86)%\Microsoft VS Code\Code.exe`<br>4. `PATH`（`Code.exe` / `code.cmd` / `code`、空要素・相対パス除外、`code.cmd` 時は親階層から `Code.exe` へ解決）<br>5. レジストリ `HKLM`/`HKCU` の `App Paths\Code.exe` `(Default)` | `Code.exe --wait --diff "$LOCAL" "$REMOTE"` | `Code.exe --wait --merge "$REMOTE" "$LOCAL" "$BASE" "$MERGED"` |
| **WinMerge** (`WinMergeU.exe`) | 1. `%ProgramFiles%\WinMerge\WinMergeU.exe`<br>2. `%ProgramFiles(x86)%\WinMerge\WinMergeU.exe`<br>3. `%LOCALAPPDATA%\Programs\WinMerge\WinMergeU.exe`<br>4. `PATH`（`WinMergeU.exe`、空要素・相対パス除外）<br>5. レジストリ `HKLM`/`HKCU` の `App Paths\WinMergeU.exe` `(Default)` | `WinMergeU.exe /e /u [/wl] [/wr] /dl "Left" /dr "Right" "$LOCAL" "$REMOTE"`（編集不可ペインに応じて `/wl`・`/wr` を動的付与） | `WinMergeU.exe /e /u /wl /wm /dl "Ours" /dm "Base" /dr "Theirs" "$LOCAL" "$BASE" "$REMOTE" /o "$MERGED"` |

- **一時ファイルの生成・寿命管理・クリーンアップ (`temp_files.rs`)**:
  - **外部 Diff / Merge 用一時ファイル**:
    - コミット間・Staged・Stash の Diff 時は `%TEMP%\crustgit\diff_tmp\`、3-way 外部 Merge 時は `%TEMP%\crustgit\merge_tmp\` へ一時ファイルを書き出して渡す。
    - 編集対象外のペイン一時ファイルには読み取り専用属性を付与し、削除前（クリーンアップ時）に読み取り専用属性を解除して削除する。
    - 初回・新規・削除時は 0 バイト空ファイルとする。
    - ファイル名は制御文字・パス区切りを無害化し、作業ツリー結合時は `..` や絶対パスを拒否する。
    - WinMerge タブ結合等の即終了対策として終了待ち削除は行わず、次回起動時に 24 時間以上経過したファイルをベストエフォートで削除する。
  - **Reword / Sparse Checkout 用一時ファイル**:
    - `Edit Message` 実行時: `%TEMP%\crustgit\edit_msg_<pid>_<seq>.txt`（完了・エラー時に即削除、強制終了時のみ残存し得る）。
    - `Sparse Checkout` 実行時: `%TEMP%\crustgit_sparse_paths_<pid>.txt`（完了時に即削除）。
  - **手動削除導線**:
    - 一時ファイル（および旧バージョンの `crustgit_export` 残留ファイル）は `%TEMP%` 配下に平文で残存し得る。
    - 機密ファイル等を扱った後に即座に削除できるよう、**`Settings` 画面に `[一時ファイルを削除]` (`Clear Temp Files`) ボタン** を配置する。
    - 運用ログ `%TEMP%\crustgit\crustgit.log` は保護し削除対象外とする。
- **About 画面**:
  - アプリ名・バージョン・ライセンス、`git --version` 結果、使用中ログフォルダを開く `[Open Log Folder]` を配置する。
- **共通サブダイアログ・実行中保護**:
  - 対象: `Create Tag`, `Create New Branch`, `Create Stash`, `Stash Manager`, `Rename`, `Delete` 確認（`-D` 再確認・Submodule Revert 確認含む）, `Delete Tag` 複数選択, `Cherry-pick` 確認, `Edit Message`, エラー表示（`stderr`＋コピー）。
  - 画面内オーバーレイモーダル（`stack!`）として実装する（`Stash Manager` は別プロセス独立ウィンドウ `crustgit.exe stash-manager`、`Rename` は別プロセス独立ウィンドウ `crustgit.exe rename` として起動）。
  - Changes / Logs の確認・エラー・履歴モーダル（`Error` / `ResolveCurrentMarkersConfirm` / `SubmoduleConflictResolved` / `CommitHistory` / `Revert` / `Cherry-pick` / `Restore`）は、`Length::Shrink`＋`max_height` のスクロール領域で構成し、画面外はみ出しと不要な余白を防ぐ。
  - Changes / Logs ともに重い非同期処理中（Changes の `Create Stash` 実行中を含む）は、待機オーバーレイ表示および `WindowCloseRequested` のブロックでクローズ保護を行う。
  - 確定・閉じるボタンは下部固定フッターに右詰め配置し、汎用 `[OK]` を避け目的明確なラベル＋`[Cancel]` を使用する。

---

### 3.6. 内蔵簡易 Diff ビュー / 簡易 Merge ビュー / Submodule Diff 専用画面

#### エンコード 5 種＋改行コード保持・バイナリ判定 (`FileFormat`)

```rust
pub struct FileFormat {
    pub encoding: &'static encoding_rs::Encoding, // UTF_8, SHIFT_JIS, UTF_16LE, UTF_16BE 等
    pub has_bom: bool,
    pub line_ending: LineEnding, // CrLf / Lf / Mixed / None（CRLF・LF混在時は Mixed として検知）
    pub trailing_newline: bool,
    pub is_lossy: bool,            // デコードエラー発生時は true（保存ブロック用）
}
```

| 優先順 | 判定ステップ | 条件・処理 | 確定結果 |
|---|---|---|---|
| 1 | BOM チェック | `[0xEF,0xBB,0xBF]` / `[0xFF,0xFE]` / `[0xFE,0xFF]` | `UTF_8` / `UTF_16LE` / `UTF_16BE`（`has_bom = true`） |
| 2 | 厳密 UTF-8 検証 | `std::str::from_utf8(bytes)` が `Ok` | `UTF_8`（`has_bom = false`） |
| 3 | BOM なし UTF-16LE 判定 | 偶数長 かつ 先頭数 KB で奇数バイト目の `0x00` または日本語範囲（`0x30..=0x9F`, `0xFF` 等）比率高 かつ デコードエラー・制御文字なし | `UTF_16LE`（`has_bom = false`） |
| 4 | バイナリ判定 | 先頭 8KB に `0x00` を含む | バイナリ（内蔵 Diff / Merge 起動スキップ） |
| 5 | Shift-JIS (CP932) 判定 | `SHIFT_JIS.decode_without_bom_handling` が `had_errors == false`（エラー時は `is_lossy = true`） | `SHIFT_JIS` |

- **書き戻し処理**:
  - 元の `line_ending`（`Mixed` 時は多数派、同数時は `LF`）および `trailing_newline` で結合する。
  - `UTF_16LE` / `UTF_16BE` は BOM 付与＋`encode_utf16()`、その他は `self.encoding.encode(&text)` で変換する。
  - `had_unmappable == true` 時は中断してエラー表示する。

#### 簡易 Diff ビュー (`--internal-diff` / 別プロセス独立ウィンドウ / Unified 1 ペイン型)
- **データ取得**:
  - `left_rev` / `right_rev` / `old_path` を受け取り、`git cat-file -p`（または Working Tree 読込）で比較する。
  - 空ツリーハッシュ `4b825dc642cb6eb9a060e54bf8d69288fbee4904` や新規・削除側は空バイト列扱いとする。
- **左右独立判定・誤警告防止・`.gitattributes` 正規化**:
  - Left と Right を独立して `FileFormat` 判定する。
  - 片側が `EMPTY_TREE_HASH` または 0 バイトの場合は比較対象外（`-` 表示）とし誤警告を抑止する。
  - `git check-attr working-tree-encoding -- <path>` が設定されている場合、Git 内部リビジョン側の判定エンコードを指定エンコードへ正規化する。
- **ガードと非同期計算**:
  - バイナリはスキップする。
  - 5MB 超または 1 行 10,000 文字超はスキップして外部ツールへ誘導する。
  - 条件内は `Task::perform` でバックグラウンドスレッドにて `similar` による行ベース差分（`Vec<DiffRow>`）を計算する。
- **描画**:
  - 1 ペイン統合表示（Unified Diff：`[旧行番号 | 新行番号 | +/- | コード本文]`、行番号がない側は `-` 表示、折り返しなし `Wrapping::None`）とし、高コントラスト配色で描画する。
  - 単一の仮想 `scrollable`（`Direction::Both`、水平軸の `Length::Fill` 伝播を回避し `Length::Shrink` で構成）で縦横スクロール描画する。
  - ヘッダー 1 行目: `[icon] Diff | <path>` と変更ハンクジャンプ（`Changes: M / N`, `[▲ Prev]`, `[Next ▼]`、`scrollable::scroll_to` で移動）。
  - ヘッダー 2 行目: `Left` / `Right` 各々の `[リビジョンラベル | エンコード | 改行コード]` セル形式（差異あり＝アンバー帯 `rgb(150, 75, 0)`、Mixed 検知＝クリムゾン帯 `rgb(150, 40, 40)`）。

#### 簡易 Merge ビュー (`--internal-merge` / 別プロセス独立ウィンドウ / 1 ペイン・インライン型)
- **ガード**:
  - 5MB 超はパースをスキップし外部ツールへ誘導する。
  - 閉じマーカー `>>>>>>>` 欠落の破損コンフリクト検知時はクリムゾン警告＋保存無効化する。
- **バイト列ベース分割＋セクション別独立デコード**:
  - ファイル全体を一括デコードせず、生バイト列ベースでコンフリクトマーカーを分割する（標準 `<<<<<<<`/`=======`/`>>>>>>>`、`diff3`/`zdiff3` の `|||||||`、および Theirs 末尾改行欠落による行途中連結 `>>>>>>>`）。
  - `Normal` / `Ours` / `Base` / `Theirs` の各セクションごとに独立してエンコード判定・デコードを行い、ブランチ間の Shift_JIS / UTF-8 混在による文字化けを防ぐ。
  - `Vec<MergeChunk>` を構築し、コード行は折り返しなし（`Wrapping::None`）、コンテナ幅は `Length::Shrink`（水平 `Fill` 伝播回避）として双方向 `scrollable`（`Direction::Both`）で描画する。
- **zdiff3 再読込・ナビゲーション**:
  - `base` なし時のみ `[Reload with Base (zdiff3)]`（`git checkout --conflict=zdiff3 -- <file>`）を表示する（解決・編集済みブロックがある場合は破棄確認ダイアログを挟む）。
  - ヘッダーに `Unresolved: <未解決数> / <全競合数>` と `[▲ Prev]` / `[Next ▼]`（`scrollable::scroll_to` で対象ブロックへジャンプ）を配置する。
- **保存・ステージング**:
  - 書き戻し基準 `FileFormat` は `Normal`（なければ `Ours` 等）から決定する。
  - 未解決 0 件 かつ 全セクション `is_lossy == false` かつ パース破損なしの場合のみ `[Save & Stage]` を有効化する。
  - 元のエンコード・BOM・改行コードを維持して保存＋`git add -- <file>` 後に閉じる（いずれかのセクションが `is_lossy == true` なら警告バナー表示＋保存無効化）。

#### Submodule Diff 専用画面 (`--internal-submodule-diff` / 別プロセス独立ウィンドウ)
- **起動**:
  - Settings の Diff ツール設定に関わらず、Submodule（`160000`）の Diff 起動時に常に起動する。
- **データ取得と表示**:
  - `Task::perform` で左右参照コミット（`git ls-tree` / `git ls-files -s` / `git -C <submod> rev-parse HEAD`）およびコミットメタ情報（`git -C <submod> log -1 --date=format:%Y/%m/%d %H:%M:%S --format=%an%x00%ad%x00%s <hash>`）を取得する。
    - `WORKING_TREE` 参照時は `.git` 存在確認も必須とし、未初期化ディレクトリで親リポジトリの `HEAD` を誤取得しないようにする。
  - ポインタ変更あり時は `From`（赤帯）と `To`（緑帯）でフルハッシュ・日時・更新ユーザー・1 行目の 3 行構成を表示し、変更なし時は `(No pointer change)` を添えて表示する。
  - `right_rev == WORKING_TREE` の場合のみ `git -C <submod> status --porcelain` で件数集計し、状態バッジ（Codicons 警告アイコン付き、例: `Modified: 2 / Untracked: 1`）を表示する（未初期化・不存在時は案内表示、ただし削除された Submodule では抑止）。
- **フッター**:
  - `[Submodule Changes]` / `[Submodule Logs]`（各々別プロセス起動、未初期化時は非活性）＋ `[Close]`。

### 3.7. Sparse Checkout 画面

- **状態判定・CLI 共存ロジック**:
  - `Task::perform` で `git config --bool core.sparseCheckout`、`git config --bool core.sparseCheckoutCone`、`git sparse-checkout list` を実行し、現在の有効状態・モード（Cone / Non-cone）・登録パスを取得する。
  - `git sparse-checkout list` の結果に `*` / `?` / `!` 等の特殊パターンが含まれる場合は `has_custom_patterns = true` とし、UI 上部に警告バナーを表示する。
- **ツリー構築 (`git ls-tree`)**:
  - `git ls-tree -r -t -z --name-only HEAD` を実行してリポジトリ全体のフォルダ・ファイルツリーをメモリ上に構築する（`--filter=blob:none` 環境でも Tree オブジェクトはローカルに存在するため通信は発生しない）。
  - フォルダノードは開閉状態（`expanded`）およびチェック状態（`checked`）を保持する。
- **適用・無効化ディスパッチ**:
  - `[Apply]` 押下時: `git sparse-checkout set [--cone|--no-cone] -- <paths...>` をコンソール付き実行画面（`--exec`）へ別プロセスディスパッチする。
  - `[Disable]` 押下時: `git sparse-checkout disable` を同画面へ別プロセスディスパッチする。
  - いずれも完了後に自動 Refresh する。

### 3.8. Git Config 画面

- **起動・CLI アクション**:
  - `crustgit.exe git-config <WorkingDirectory>` で起動する。
  - 非 Git フォルダ・Git フォルダ（リポジトリルート / サブフォルダ / 背景）の双方から起動可能とし、Git フォルダ時はリポジトリルートをヘッダーに表示する。
- **データ取得とパース (`git config --list --show-origin --show-scope -z`)**:
  - NUL 区切り（`-z`）出力を `decode_git_output`（UTF-8 → CP932 フォールバック）でデコードし、各エントリの `scope`（`worktree` / `local` / `global` / `system`）・`origin`（設定元ファイルパス）・`key`・`value` をパースする。
  - CrustGit 自身が `-c` オプションで内部付与する `command` スコープ（`origin == "command line:"`）はパース時に除外する。
  - `origin` が `file:.git/config` 等の相対パスの場合は、`working_dir` 基準で絶対パスへ解決して保持し、`Open Config File in Explorer` で確実に開けるようにする。
  - 複数行の値（`alias.*` 等）は一覧表示用（`display_value`）では改行を半角スペースへ置換して単一行化し、コピー用（`value`）は元の改行を保持する。
  - 非 Git フォルダ時も同コマンドをそのまま実行し、`local` を除く `system` / `global` 設定を取得する。
- **スコープ解決・タブ**:
  - `Active` タブは優先順（`worktree` / `local` > `global` > `system`）に基づき、同一キー（`key`）で最も優先度の高いスコープのエントリを採用する。
  - `Local` タブは `Local` および `Worktree` スコープの設定を含めて表示する。
  - 同一キーが同じ最優先スコープ内に複数回定義されている場合（`safe.directory`、`remote.*.fetch` 等）は上書きせず複数行のまま保持する。
  - `Loaded` 時にタブ別ソート済みインデックスを事前構築し、フィルタ時はインデックス抽出＋ゼロアロケーション比較で行う。
- **ソート順**:
  - `user.name` を 1 番目、`user.email` を 2 番目に固定する。
  - それ以外のキーはキー名昇順（大文字・小文字非区別）でソートする。
- **URL 認証情報マスキング**:
  - `remote.*.url` や `http.*.proxy` 等、値に含まれる認証情報（`scheme://user:pass@host` / `scheme://token@host`）は `logger::mask_url_credentials` でマスキングし、UI 表示および `Copy Value` / `Copy "key=value"` のクリップボード出力の双方でマスク済みの値を使用する。
- **補助操作・右クリック連携**:
  - 行の右クリックメニューから `Copy Key` / `Copy Value` / `Copy "key=value"` / `Open Config File in Explorer` を提供する。
  - `Open Config File in Explorer` は `--show-origin` で取得した設定元ファイルパスをエクスプローラーで選択して開く。
- **UI 構成・テーマ連携**:
  - `Active` タブの由来バッジは `theme.rs` の既存トークン（`BadgeSuccessBg` / `BadgeWarningBg` / `BadgeNeutralBg` / `BadgeInfoBg`＋白文字 `TextOnBadge`）を使用する。
  - 仮想スクロールテーブルで左右スクロールバー・カラム幅ドラッグ調整（ダブルクリック自動フィット含む）・ソート不可を採用する。

---

## 4. エラーハンドリングとログ

- **出力先**:
  - 基本は EXE 同階層の `crustgit.log` に出力する。
  - `C:\Program Files\CrustGit` 配下など一般ユーザー権限で EXE 同階層へ書き込めないディレクトリに配置した場合は、自動的に `%TEMP%\crustgit\crustgit.log` へフォールバックする（2.1 項の管理者専用ディレクトリ配置推奨と整合）。
  - 実際に出力しているディレクトリは About の `[Open Log Folder]` から参照できる。
- **排他制御**:
  - 複数プロセス同時書き込み防止のためファイルロックを使用する（ロック取得失敗時はエラー無視で続行）。
- **ローテーション**:
  - 起動時に 4MB 超過していれば `crustgit.log.old` へリネーム（旧ファイルは破棄）して新規作成する。
- **記録内容**:
  - プロセス ID（PID）
  - DLL から受け取った起動引数
  - 実行した Git コマンド完全文字列（URL 内の認証情報 `scheme://user:pass@host` / `scheme://token@host` は `scheme://***@host` にマスキング）
  - 終了コード（Exit Code）および標準エラー出力（`stderr`）
  - パニック時のスタックトレース（panic hook 設定）
- **機密情報のマスキング**:
  - `logger::mask_url_credentials` により、`scheme://user:pass@host` や `scheme://token@host` 形式の URL userinfo 部を `scheme://***@host` に置換する。
  - 適用箇所: `crustgit.log` へのログ出力、コンソール画面の表示・`[Copy Log]`・`command_preview`、およびエラーダイアログ出力時（実際に `std::process::Command` へ渡す引数自体はマスキングしない）。
  - `scheme://` を伴わない SSH 形式（`git@github.com:...`）やパス・クエリ内の `@` は誤検知防止のためマスキング対象外とする。
