# CrustGit 要求仕様書・基本設計 (Rust + Iced / Codicons 版)

## 1. プロジェクト概要

- **コンセプト**: OS にインストールされた `git.exe` を直接駆動する、Rust + `iced` 製の軽量 Windows シェル拡張 GUI ラッパー。
- **基本方針**:
  - `libgit2` 等の中間ライブラリを持たず、Git CLI の標準動作に準拠する。
  - 過度な GUI 装飾を避け、コンソール出力による結果確認を重視した開発者向け設計とする。
  - 外部ツール未設定の環境でも導入直後からゼロコンフィグで完結できるよう、内蔵の簡易 Diff / Merge ビューアを備える。
  - ハードウェアアクセラレーションが効かない VM 環境でも高 CPU 負荷を起こさず軽快に動作させるため、以下を標準採用する。
    - Iced の差分描画
    - ソフトウェア 2D レンダラ（`tiny-skia`）

---

## 2. システムアーキテクチャ

エクスプローラーの安定性を担保しつつ高速に動作させるため、COM DLL と EXE の 2 層アーキテクチャを採用する。

### 2.1. Windows 統合レイヤー (COM DLL)

- **登録方式**:
  - `windows-rs` を用いた極小の COM DLL（`IShellExtInit`, `IContextMenu`）として実装する。
  - 静的レジストリ登録（`shell` 直下）は使用せず、以下に一本化する。
    - `shellex\ContextMenuHandlers`（ファイル・ディレクトリ）
    - `Directory\Background\shellex\ContextMenuHandlers`（フォルダ背景）
  - Windows 11 の新しいトップメニュー（MSIX パッケージ）には対応しない。
  - 従来の旧コンテキストメニュー（Win11 では「その他のオプションを表示」）専用とする。
- **役割の分離（判定とルーティング）**:
  - COM DLL 側の責務は以下の軽量処理のみに限定する。
    - Git リポジトリ判定（`.git` ディレクトリ、およびサブモジュール・ワークツリー用の `.git` ファイル解決）
    - アンカーパスの特定（背景右クリック時は `IDataObject` ではなく `pidlFolder` から `SHGetPathFromIDListW` で解決）
    - メニュー項目の動的構築およびアイコン描画（32bit ARGB `HBITMAP`）
    - 確定済み作業ディレクトリおよび単一アンカーパスを渡しての `crustgit.exe` 起動（`ShellExecute` 等）
  - 重い Git 処理や UI 描画はすべて `crustgit.exe` 側へ委譲し、エクスプローラーのクラッシュ・フリーズを防ぐ。
- **メニューアイコン表示**:
  - エクスプローラーのアイコンオーバーレイは、パフォーマンス低下と他ツールとの競合を防ぐため実装しない。
  - 親メニュー項目（`CrustGit`）にはアプリアイコンを付与する。
  - サブメニュー内の各アクション項目（状態警告ヘッダーを含む）には、DLL 内に埋め込んだアイコンフォントリソースを DirectWrite で描画したアイコンを `MENUITEMINFOW.hbmpItem` として付与する。
    - 状態警告ヘッダーにはアンバー色の警告アイコンを付与し、クリックで `Changes` 画面を起動する。
- **HEAD 状態の取得**:
  - メニュー構築時、解決済みの実体 Git ディレクトリ内の `HEAD` を直接テキストパースする。
  - 現在のブランチ名（Detached HEAD 時はタグ名またはハッシュ）を抽出してメニューに表示する。

### 2.2. アプリケーションレイヤー (`crustgit.exe`)

- **DLL 委譲によりオミットされるロジック**:
  - リポジトリ状態（`.git` の有無）の事前チェックおよびエラー UI（DLL 側で検証済みのため不要）。
  - 複雑なパス計算や複数選択時の無効アイテム（非 Git アイテム）の除外処理（DLL 側で単一アンカーに確定済みのため不要）。
- **EXE の責務**:
  - DLL からの起動および専用 UI からのディスパッチ起動を統一 CLI 引数で受け取る。
  - 統一フォーマット: `<Action> <WorkingDirectory> [AnchorPath] [--target <Ref>] [--exec]`
  - 引数に従った Git 処理と UI 表示を行う。
- **技術要素**:
  - **引数解析**: `clap` によるコマンドライン引数ルーティング。
  - **UI 描画**:
    - `iced`（Elm アーキテクチャ: `State` / `Message` / `update` / `view`）＋ `tiny-skia` ソフトウェア 2D レンダラーをデフォルトとする。
    - 各ウィンドウは `window::Position::Centered` を指定し、デフォルトサイズで画面中央に起動する。
  - **フォント構成**:
    - アイコン表示用に **Microsoft Codicons（`crates/common/assets/codicon.ttf`、約 150KB、CC-BY-4.0）を `crustgit-common` クレート経由で埋め込み**、`iced::Settings::fonts` へ登録する。
    - 日本語・一般テキスト表示用には、バイナリサイズ肥大化を防ぐためフォントファイルを同梱しない。
    - 代わりに、`iced` 内蔵 `cosmic-text` エンジンによる Windows システムフォントフォールバックを利用する。
      - 優先順: `Meiryo` 優先（未導入時は `Yu Gothic UI` / `Yu Gothic` / `MS Gothic` へフォールバック） / `Segoe UI Emoji` 等
  - **多言語対応方針**:
    - DLL と EXE 間の設定共有は行わず、DLL 側の右クリックメニュー表記は英語固定とする。
    - EXE 側は初回起動時に Windows API（`GetUserDefaultUILanguage` 等）で OS 表示言語を自動判定する（日本語環境は `日本語`、それ以外は `English`）。
    - `Settings` 画面から手動切り替えが可能で、`%APPDATA%\CrustGit\settings.json` に永続化する。
    - EXE 側の多言語対象文言（警告バナー・確認ダイアログ・補足説明文・一部ボタン／ラベル等）は `i18n.rs` の定義に従って日本語／英語で切り替える。
    - EXE 側の右クリックコンテキストメニューも `i18n.rs` に従い、`Lang::Ja` 時は「Git コマンドを伴う操作は `やりたい操作 (英語コマンド)` 形式（半角括弧）、一般操作・コピー・ファイル操作・画面遷移は自然な日本語（画面名 `Changes` / `Logs` は英語維持）、`Lang::En` 時は英語のみ」の 3 原則で日英切り替えする。ツールバーやフッターの UI ボタンは横幅制約のため Git 固有コマンドボタンを短い英語のまま維持する（詳細は `docs/ui.md` 0.4 節参照）。
  - **非同期ワーカー**:
    - `iced::Task::perform` および `iced::Subscription` を介して別スレッドで `std::process::Command`（`CREATE_NO_WINDOW` フラグ付き）を実行し、標準出力・標準エラーを UI へストリーミングする。
    - 非 ASCII パスの文字化け対策として、全コマンドに `core.quotepath=false` を強制付与する。
    - 機械パース系コマンド（`status --porcelain -z`, `log -z` 等）には `-z` オプションを併用する。
    - オプション／引数インジェクション対策として以下を実施する。
      - 位置引数を渡す各 Git サブコマンドに `--` セパレータを付与する。
      - URL・ディレクトリ名・ブランチ名・タグ名・リモート名等の先頭 `-` や制御文字・不正スキームを拒否する。
    - 参照衝突防止・曖昧参照対策として以下を実施する。
      - ブランチ／タグ作成・リネーム時に、既存ローカルブランチ・タグとの同名／大文字・小文字違い／同一名前空間内の階層衝突を事前ブロックする（自身のケース変更リネームは許可）。
      - `Switch` / `Merge` / `DeleteRemoteBranch` / `FastForwardPull` / `Logs` 参照解決では完全修飾参照（`refs/...`）を用い、同名タグ・ブランチの曖昧参照を防ぐ。

### 2.3. 特殊環境（VM 等）のレンダリング設計と配布仕様

- **ハードウェアアクセラレーション非対応 VM 環境への標準対応（`tiny-skia`）**:
  - 従来の `egui` + `wgpu`（`llvmpipe`）構成では、「毎フレームの全画面テッセレーションとソフトウェア 3D ラスタライズによる高 CPU 負荷」が課題となっていた。
  - この課題を解消するため、Iced の CPU 向け 2D ベクターラスタライザ **`tiny-skia`** を標準レンダラーとして採用する。
  - イベント駆動の差分描画により、操作待ちのアイドル時は再描画を停止し CPU 使用率をほぼ 0% に維持する。
  - `ICED_BACKEND=tiny-skia` を起動時に適用することで、KVM / SPICE / Hyper-V 等の GPU 非搭載 VM でも DXGI エラーや `opengl32.dll`（Mesa3D）の追加配置なしでそのまま軽快に動作する。
- **配布パッケージ構成**:
  - 専用インストーラーや Rust 側のインストール処理は実装しない。
  - 以下の 5 ファイルを同梱した単一の Zip アーカイブとして配布する（セーフモード版の分離配布は不要）。
  - **配置ディレクトリの推奨（Binary Planting 対策）**:
    - `register.bat` はシステム全体（`HKCR` / `HKLM`）へ COM DLL を登録する。
    - そのため、複数ユーザー環境やセキュリティを重視する環境では、一般ユーザーが書き込めない `C:\Program Files\CrustGit` 等の**管理者のみ書き込み可能なディレクトリ**への配置を推奨する。

| 同梱ファイル | 役割 |
|---|---|
| `crustgit.exe` | メインアプリケーション本体（`tiny-skia` 内蔵） |
| `crustgit_shell.dll` | エクスプローラー統合用 COM DLL（旧コンテキストメニュー専用） |
| `register.bat` | `reg.exe` による COM CLSID およびコンテキストメニューのレジストリ登録 |
| `unregister.bat` | `reg.exe` によるレジストリ登録解除 |
| `restart_explorer.bat` | DLL 更新・削除時のエクスプローラー再起動用バッチ |

---

## 3. 選択アイテムと右クリックメニュー仕様

### 3.0. 共通要件

- **操作ログ出力**:
  - 各操作トリガーと結果を `crustgit.exe` 横の `crustgit.log` に記録する（最大 4MB）。
  - `C:\Program Files\CrustGit` 配下への配置時など、権限エラー等で EXE 同階層へ書き込めない場合は `%TEMP%\crustgit\crustgit.log` へフォールバックする。
    - これにより一般ユーザー権限でも支障なく動作する。
  - 複数プロセス同時書き込みに備えて排他制御を行い、ログフォーマットにプロセス ID（PID）を含める。
  - URL に含まれる認証情報（`scheme://user:pass@host` / `scheme://token@host` の userinfo 部）は `scheme://***@host` にマスキングして記録する。
    - `git@github.com:...` のような SSH 形式は対象外とする。
- **メニューアイコン**:
  - コンテキストメニュー内の各アクション項目には、以下のアイコンを付与する。
    - EXE 側: Codicons から描画したアイコン
    - DLL 側: 埋め込みアイコンフォントリソースから描画したアイコン

### 3.1. 複数選択および対象アイテムのスコープ仕様（COM DLL 側の責務）

- **アンカー基準の動作**:
  - 複数アイテム選択時でも、判定・操作対象はマウスポインタ直下で右クリックされた単一アイテム（アンカー）のみとする。
  - アンカー以外のアイテムに対するバッチ処理等は行わない。
- **種別ごとの分岐**:
  - **非 Git ファイル**: メニュー項目自体を表示しない（エクスプローラーのメニューを汚さない）。
  - **非 Git フォルダ**: アンカーのフォルダ（または背景）を対象として 3.2 項を表示する。
  - **Git 管理下**: アンカーが属するリポジトリを対象として 3.3 項・3.4 項を表示する。

### 3.2. 非 Git フォルダの場合

| Codicons アイコン | メニュー項目 | 起動画面 | 動作・オプション |
|---|---|---|---|
| `repo-clone` (`\u{eb3e}`) | `Clone here...` | コンソール付き実行画面 | ・実行前ダイアログを表示し、`git clone --progress ... -- <url> [dir]` で実行する。<br>・URL 自動入力: クリップボードに安全な Git URL（`http` / `https` / `ssh` / `git` / `user@host:path` かつ先頭 `-` や制御文字なし）があれば自動入力する。<br>・オプション:<br>  - フォルダ指定（既定: リポジトリ名）<br>  - ブランチ／タグ指定（既定: 未指定 / ON かつ入力あり時は `--branch <ref> --single-branch` を付与、空欄時は省略）<br>  - Depth 指定（既定: Full）<br>  - サブモジュール取得（既定: No / Depth はメインに合わせ `--shallow-submodules`）<br>  - Sparse checkout（既定: No / ON 時は `--filter=blob:none --sparse` を付与し、完了後に Sparse Checkout 管理画面を起動可能） |
| `repo` (`\u{ea62}`) | `Init repository...` | コンソール付き実行画面 | アンカーディレクトリで `git init` を実行する。 |
| `terminal-git-bash` (`\u{ec71}`) | `Git Config` | 専用 UI | 読み取り専用の Git Config 閲覧画面を開く（`global` / `system` 設定を表示、`Local` タブ非表示）。 |
| `settings-gear` (`\u{eb51}`) | `Settings` | 専用 UI | アプリケーション設定画面を開く。 |
| `info` (`\u{ea74}`) | `About` | 専用 UI | バージョン・システム Git・ログフォルダ案内画面を開く。 |

### 3.3. Git フォルダ（リポジトリルート / サブフォルダ / 背景）の場合

#### 状態警告ヘッダー（クリックで Changes 起動 / アンバー色 WARNING アイコン）
- リポジトリが処理中断などの特殊状態にある場合、メニュー最上部に以下を表示する。
  - クリック可能な警告項目（押下で `Changes` 画面を起動）
  - 区切り線
- パフォーマンス確保のため Git コマンドは実行せず、特定ファイルの存在チェックのみで判定する。

| 検知対象ファイル / ディレクトリ | 表示ラベル |
|---|---|
| `MERGE_HEAD` | `MERGING` |
| `CHERRY_PICK_HEAD` | `CHERRY-PICKING` |
| `REVERT_HEAD` | `REVERTING` |
| `rebase-merge/` または `rebase-apply/` | `REBASING` |

#### メニュー項目一覧

| Codicons アイコン | メニュー項目 | 起動画面 | 表示条件・概要 |
|---|---|---|---|
| `git-branch` (`\u{ec6f}`) | `Branch/Tag ... [<HEAD>]` | 専用 UI | ・現在のブランチ名 / タグ名 / ハッシュを表示する。<br>・ブランチ・タグ管理画面を開く（切替・マージ等もここから実行）。 |
| `repo-fetch` (`\u{ec1d}`) | `Fetch` | コンソール付き実行画面 | オプション: `--all` / `--prune` / `--prune-tags`（`--prune` ON 時のみ選択可・`--prune` 併用） / `--tags` / `--recurse-submodules`（いずれも既定: No）。 |
| `repo-pull` (`\u{eb40}`) | `Pull` | コンソール付き実行画面 | ・オプション: `--ff-only`（既定: Yes）、`--rebase`（既定: No）、`--autostash`（既定: No）、`--recurse-submodules`（既定: No）。<br>・未コミット変更時は Stash を推奨する（`--autostash` ON 時は自動退避・復元およびコンフリクト注意バナーへ切り替え）。<br>・未プッシュコミット（`@{u}..HEAD`）検知時は `--rebase` 推奨バナーを表示する。<br>・実行時にコンフリクトが発生した場合は `[Changes を開く]` ボタンを表示して競合解決画面へ誘導する。 |
| `repo-push` (`\u{eb41}`) | `Push` | コンソール付き実行画面 | ・オプション: `--force-with-lease`（既定: OFF / 実行時警告）、`--tags`（既定: OFF）。<br>・リモート未登録時は URL 入力から `remote add` ＋ `push -u <remote> HEAD` を連続実行する。<br>・upstream 未設定時は自動で `-u <remote> HEAD` を付与する。<br>・リモート進行によるエラー時は `pull --rebase` をサジェストする。 |
| `clear-all` (`\u{eabf}`) | `Cleanup` | コンソール付き実行画面 | 選択パスを対象に「無視ファイル削除 / 全削除 / 全削除＋変更リセット」から選択する。 |
| `git-branch-changes` (`\u{ec6c}`) | `Changes` | 専用 UI | リポジトリ全体の変更一覧画面を開く。 |
| `type-hierarchy-sub` (`\u{ebba}`) | `Submodules` | 専用 UI | サブモジュール一覧・初期化・更新管理画面を開く。 |
| `checklist` (`\u{eab3}`) | `Sparse Checkout` | 専用 UI | Sparse Checkout 対象パス（フォルダ・ファイルツリー）の管理画面を開く。 |
| `layers` (`\u{ebd2}`) | `Logs` | 専用 UI | 選択パスの履歴画面を開く。 |
| `edit` (`\u{ea73}`) | `Rename...` | 専用 UI | ・**サブフォルダ単一選択時のみ表示**（リポジトリルート・背景右クリック時は非表示）。<br>・新パス入力後、移動先既存時は上書き確認を行う（Windows のケースリネーム時はスキップ）。<br>・追跡済みは `git mv -f`、未追跡は `fs::rename` を実行する。 |
| `terminal-git-bash` (`\u{ec71}`) | `Git Config` | 専用 UI | 読み取り専用の Git Config 閲覧画面を開く（`Active` / `Local` / `Global` / `System`）。Git 管理下のファイル単一選択時は表示しない。 |
| `settings-gear` (`\u{eb51}`) | `Settings` | 専用 UI | Diff / Merge ツールおよび言語設定画面を開く。 |
| `info` (`\u{ea74}`) | `About` | 専用 UI | About 画面を開く。 |

### 3.4. Git フォルダ内（ファイル単一選択）の場合

| Codicons アイコン | メニュー項目 | 起動画面 | 動作・詳細 |
|---|---|---|---|
| `layers` (`\u{ebd2}`) | `Log` | 専用 UI | 3.3 項と同じ Logs 画面を対象ファイル単体（`git log -- <file>`）で起動する。 |
| `search-sparkle` (`\u{ec50}`) | `Blame` | 外部ツール連携 | ・対象ファイルの文字コード（UTF-8 / Shift-JIS / UTF-16LE / UTF-16BE）を事前判定する。<br>・`-c gui.encoding=<utf-8\|cp932\|utf-16le\|utf-16be>` を付与して `git gui blame <file>` を起動する（`CREATE_NO_WINDOW` 付与）。 |
| `edit` (`\u{ea73}`) | `Rename...` | 専用 UI | ・単一行入力ダイアログで新しい名前・パスを入力する。<br>・移動先に別ファイルが存在する場合は上書き確認を行う（Windows のケースリネーム時はスキップ）。<br>・追跡済みは `git mv -f`、未追跡は `fs::rename` を実行する。 |

---

## 4. UI 画面詳細仕様 (`iced`)

### 4.0. 共通方針・視覚表現ルール

- **UI 状態の同期方針と省 CPU 設計**:
  - バックグラウンドでの定期ポーリング（自動更新）は行わない。
  - Git 状態の再取得は「Refresh ボタン押下」または「アプリ内での Git アクション完了時」のみトリガーする。
  - 更新処理中は、ヘッダー等に静的なローディング表示（Codicons 砂時計アイコン＋`"Loading..."`）を出す。
    - これにより VM 環境での連続アニメーション再描画を回避する。
    - 完了後に非同期 `Message` を受けて差分再描画する。
- **リスト描画と選択**:
  - 各行は `container` + `mouse_area` により行全体幅（Full-Width）のクリック領域・選択・ホバーハイライトを持つ。
  - Iced の `text` ウィジェットは標準で非選択であり、右クリック阻害は発生しない。
  - リスト外の余白 `mouse_area` クリック時は選択状態を解除する。
- **リネーム表記**: `path_dst [← path_src]` 形式で移動先パスを主役にして表記する。
- **右クリックメニュー**:
  - `stack!` の最前面レイヤーにフローティングメニューをオーバーレイ描画する。
  - Codicons アイコンは左端の固定幅枠（`22.0px`）＋固定インデント（`+26.0px`）で描画する。
- **警告バッジ**: 淡い文字色のみの表示を避け、全画面共通で「背景色＋白文字」の角丸 `container`（`border::rounded(4.0)`）として描画する。
- **サブダイアログ・確認モーダル**:
  - 確認ダイアログや入力モーダルは画面内モーダルオーバーレイ（`stack!`）として中央表示する。
    - Stash Manager のみ別プロセス独立ウィンドウとして起動する。
  - 確定・閉じるボタンは下部固定フッターに右詰めで配置する。
  - 汎用的な `[OK]` は避け、`[Rename]` / `[Create]` / `[Delete]` / `[Save]` / `[Close]` など操作目的が明確な名称に統一する。

### 4.1. コンソール付き実行画面 (純粋 GUI パイプ型 / ディスパッチ先)

- **用途**:
  - `pull`, `push`, `switch`, `merge`, `cleanup`, `clone`, `init`, `fetch`, `submodule-update` の実行画面。
  - 専用 UI から重いアクションがディスパッチされた際の別プロセス実行先としても機能する。
- **基本方式**:
  - OS コンソール窓（`AllocConsole` 等）は生成しない。
  - `git.exe` を `CREATE_NO_WINDOW` で起動し、標準出力・標準エラーをパイプで非同期受信（`iced::Subscription`）する。
- **1. 設定フェーズとディスパッチ時の分岐ルール**:
  - **通常起動（DLL から起動 / `--exec` なし）**:
    - オプション設定・テキスト入力 UI を表示する。
    - `Cleanup` は危険警告＋削除モード選択を表示する。
    - `Push` のリモート未登録時はリモート名・URL 入力を表示する。
  - **対象確定・オプション選択起動（`--target` あり / `--exec` なし）**:
    - 対象ブランチ等を読み取り専用（Locked）で表示し、オプション（`--ff-only` / `--squash` 等）のみ選択させる。
  - **即時実行モード（`--exec` あり）**:
    - 設定フェーズをスキップし、起動直後から実行フェーズへ遷移する。
  - **ロックファイル検知ガード**:
    - 実行前に `.git/index.lock` が存在する場合、自動削除はせず確認ダイアログ（「他の Git 操作が動作していなければ削除して続行しますか？」）を提示する。
- **2. 実行フェーズ**:
  - **クローズ保護**: `iced::window::close_requests()` を購読し、実行中はウィンドウ終了をブロックして `.git/index.lock` 残留を防ぐ。
  - **認証プロンプトの GUI 委譲**:
    - `stdin` は `Stdio::null()` で閉じる。
    - `GIT_ASKPASS` / `SSH_ASKPASS` 経由で認証要求があった場合のみ、自アプリのパスワード入力ダイアログを起動する。
- **3. 確認フェーズ**:
  - **実行コマンド表示**:
    - 上部に実際に実行したコマンド文字列を表示する。
    - URL 内の認証情報（`scheme://user:pass@host` / `scheme://token@host`）は `scheme://***@host` にマスキングして表示する。
    - 実際に `git.exe` へ渡す引数自体はマスキングしない。
  - **出力ログ領域**:
    - コンソールログ領域は黒背景 `container::Style` を基調とする。
    - `color.ui=always` を強制して ANSI カラーコードをパースし、`rich_text!` の `Span` 列へ変換・再現描画する。
    - ANSI 未付与行でも `fatal:` / `error:`（赤）、`warning:`（黄）、`hint:`（シアン）はフォールバック色付けを行う。
    - `\r` を検知した場合はログ末尾行を上書き更新し、プログレスバーを再現する。
    - ストリーミング出力・エラーダイアログ・`[Copy Log]` 対象テキストに含まれる URL 内の認証情報（userinfo 部）も同様に `scheme://***@host` にマスキングする。
  - **ステータスフッター**:
    - 結果要約バッジを背景色＋白文字で表示する。
      - 正常: 緑 `CHECK` + `Success`
      - 警告: アンバー `WARNING` + `Completed with warnings`
      - 失敗: 赤 `X` + `Failed`
    - 出力ログ全文コピー用の `[Copy Log]` ボタンを配置する（`iced::clipboard::write`）。
    - `[Execute]` ボタンは設定フェーズのみ表示して 2 度押しを防止する。

### 4.2. Changes 画面 (専用 UI)

#### ヘッダー領域
- **対象スコープ**: どのサブフォルダから開いた場合も、誤コミット防止のため常にリポジトリ全体の変更を対象とする。
- **ブランチ表示**:
  - 現在のブランチ名のみ青（`rgb(15, 95, 200)`）＋太字で強調する。
  - リモート追跡中は末尾に Codicons `GLOBE` アイコンを付与し、Ahead / Behind 件数を `[↑ 3]` / `[↓ 2]` / `[↑ 1 ↓ 2]` 形式で表示する。
  - Detached HEAD 時は `タグ名 [Detached HEAD]`（タグ未特定時は `Shortハッシュ [Detached HEAD]`）と表示する。
- **通常状態時の省スペース化**:
  - 特殊ステータスおよび `index.lock` 残留がいずれもない通常時は、`Status: Normal` 行を描画せず縦幅を詰める。
  - 特殊ステータス検知時のみ、警告バッジ行と `[Abort]` / `[Continue]` ボタンを表示する。
- **ロックファイル残留検知**:
  - `.git/index.lock` 存在時は、Codicons `WARNING` アイコン付き `index.lock 残留検知` バッジとワンクリック削除用 `[ロック解除]` ボタンを表示する。
- **Stash クイック操作**:
  - 更新・Stash 操作完了時に `git stash list` で件数を非同期取得する。
  - `[Stash...]`: 新規作成モーダルを起動する（変更 0 件・特殊ステータス中・競合未解決時は非活性）。
  - `[Stashes (N)]`: Stash Manager を起動する。
    - 上下 2 ペインで Stash 一覧・変更ファイル一覧を表示する。
    - 各行の右クリックメニューやファイル行ダブルクリックによる差分確認を実行可能（Submodule は専用画面）。
    - `Apply` / `Pop` / `Create branch...` / `Drop` / ヘッダーの `Clear All` を実行可能。
- **Logs 画面起動**:
  - `[Log]`: 現在のブランチ（Detached HEAD 時は `HEAD`）の Logs 画面を独立ウィンドウとして起動する（常時活性）。
- **フィルターと 3 タブ切り替え**:
  - `Filter:` 入力欄（`text_input`）で全リスト（パス・リネーム元パス）を同時インクリメンタル絞り込みし、各タブの件数表示に連動する。
  - ヘッダー最下段に `Unmerged`（コンフリクト時のみ表示・発生時自動切替）／`Staged/Unstaged`（既定・常時表示）／`Ignored`（常時表示・初回選択時に `--ignored` 付きで遅延取得し、以降のリフレッシュでも取得）の 3 タブバーを配置する。

#### リスト領域
- **タブ構成**:
  1. **`Unmerged` タブ**: コンフリクト 7 種（`UU`, `AA`, `DD`, `AU`, `UA`, `DU`, `UD`）が 1 件以上ある場合のみ表示し、0 → 1+ 遷移時に自動選択（解消で 1+ → 0 遷移時に `Staged/Unstaged` タブへ自動復帰）。見出し行なしで直接一覧表示する。
  2. **`Staged/Unstaged` タブ**: `Staged Changes` と `Unstaged Changes` の 2 セクション（折りたたみヘッダー＋ファイル行）を単一仮想スクロールで描画する。
  3. **`Ignored` タブ**: 初回選択時に遅延取得した無視ファイルを見出し行なしで直接一覧表示する。コミット対象外のため下部フッターは非表示とし一覧領域を広く表示する。
  - 各リストはパス名昇順で自動ソートする。
  - `MM` 等の重複状態は `Staged` と `Unstaged` の両方にアイテムを生成する。
  - タブごとにスクロール位置を保持・復元し、タブ切替時に選択状態とコンテキストメニューをクリアする。
  - アクティブタブの変更 0 件時は空状態メッセージを表示し、`[Commit]` ボタンを無効化する。
- **セクション見出し**:
  - `Staged/Unstaged` タブ内の `Staged Changes` / `Unstaged Changes` は、背景帯を使わず `▼` / `▶` 折りたたみトグル＋ Bold 見出しで統一する。
- **フィルター中ガード**:
  - 見出しを `表示件数 / 全件数` 表記とする。
  - 誤操作防止のため一括アンステージ `[-]` / 一括ステージ `[+]` ボタンを非活性化する。
- **一括操作ボタン**:
  - `Staged`（`[-]`）と `Unstaged`（`[+]`）の見出し右端に枠なしフラットボタンを配置する。
- **バイナリ抑止**:
  - 内蔵ビューア（`BuiltIn`）選択時のみ、バイナリ判定されたファイルの Diff / Merge 起動をスキップする。
  - 外部ツール選択時はそのまま外部ツールへ渡す。
- **Submodule と Worktree の扱い**:
  - リンクされた Worktree 内で開いた場合は通常作業ツリーとして扱う。
  - 親リポジトリ配下の別 Worktree ディレクトリは未追跡ディレクトリ（`?? dir/`）として扱う。
  - Submodule（gitlink モード `160000`）はリスト行に状態サマリーを添えて表示する。
    - ポインタ変化時: `[Submodule: a1b2c3d → e4f5g6h]`
    - 内部変更時: 言語設定に応じた `[Submodule: modified content]` / `[Submodule: untracked content]` 等
  - Submodule のダブルクリック／`Diff` 時はツール設定に関わらず常に Submodule Diff 専用画面（`--internal-submodule-diff`）を起動する。

#### Changes 画面 右クリックメニュー・ダブルクリック仕様

| セクション | 操作 | 選択条件 | 実行内容・補足 |
|---|---|---|---|
| **全セクション共通** | `Copy Full Path` / `Copy Relative Path` | 単一 / 複数 | 対象ファイルの完全パス / リポジトリ相対パスをクリップボードへコピー（複数選択時は改行区切り、削除済みファイルも対象）。 |
| **Staged** | `Diff`（ダブルクリック可） | 単一のみ（内蔵ビューア時はバイナリ不可） | Settings 設定の内蔵ビューアまたは外部ツールを起動（Submodule は専用画面）。 |
| **Staged** | `Log` | 単一のみ | 対象ファイルの Logs 画面を起動。 |
| **Staged** | `Open in Explorer` | 単一のみ | エクスプローラーで対象ファイルを選択して開く（削除済みで親フォルダも無い場合は警告ダイアログ）。 |
| **Staged** | `Unstage` | 単一 / 複数 | ・ステージ解除を実行する。<br>・リネーム `R` の場合は移動元 `orig_path` も同時に解除する。<br>・強制ステージした無視ファイルは `Ignored` へ戻る。<br>・Unborn HEAD 時は `git rm --cached -f -r` を実行する。 |
| **Staged** | `Delete` | 単一 / 複数（削除済み `D` のみ選択時は非表示） | 確認ダイアログ後 `git rm -f` を実行（混在選択時は `D` を除外）。 |
| **Unstaged** | `Diff`（ダブルクリック可） | 単一のみ（通常フォルダ不可、内蔵ビューア時はバイナリ不可） | Settings 設定の内蔵ビューアまたは外部ツールを起動（Submodule は専用画面）。 |
| **Unstaged** | `Log` | 単一のみ | 対象ファイルの Logs 画面を起動。 |
| **Unstaged** | `Open in Explorer` | 単一のみ | エクスプローラーで対象ファイルを選択して開く（削除済みで親フォルダも無い場合は警告ダイアログ）。 |
| **Unstaged** | `Revert` | 単一 / 複数（追跡済み対象） | `git checkout -- <paths>`（Submodule は `submodule update --force`、内部 dirty 時は破棄可否も選択）。 |
| **Unstaged** | `Stage` | 単一 / 複数（内部 dirty のみの Submodule 除く） | `git add -- <paths>`（大量パス時は引数長上限を回避して分割実行）。 |
| **Unstaged** | `Delete` | 単一 / 複数 | 確認後、追跡済みは `git rm -f`、未追跡はディスクから削除。 |
| **Unmerged** | `Merge`（ダブルクリック可） | 単一のみ（削除競合 `DU`/`UD`/`DD`・片側追加競合 `AU`/`UA`・Submodule 競合不可、内蔵ビューア時はバイナリ不可） | Settings 設定の内蔵 Merge ビューアまたは外部ツールを起動。 |
| **Unmerged** | `Log` | 単一のみ | 対象ファイルの Logs 画面を起動。 |
| **Unmerged** | `Open in Explorer` | 単一のみ | エクスプローラーで対象ファイルを選択して開く（削除済みで親フォルダも無い場合は警告ダイアログ）。 |
| **Unmerged** | `Resolve Ours` | 単一 / 複数 | `--ours` ＋ `add`（削除側は `git rm -f`、Rebase 中は `(Upstream)` を補足）。Submodule はインデックスのみ更新し、実体 `HEAD` と異なる場合は案内モーダルを表示。 |
| **Unmerged** | `Resolve Theirs` | 単一 / 複数 | `--theirs` ＋ `add`（削除側は `git rm -f`、Rebase 中は `(Current)` を補足）。Submodule はインデックスのみ更新し、実体 `HEAD` と異なる場合は案内モーダルを表示。 |
| **Unmerged** | `Resolve Current` | 単一 / 複数 | `git add`（不在時は `git rm -f`、マーカー残存時は確認モーダル表示。Submodule は初期化済みのみ `add`、未初期化時はエラー案内）。 |
| **Ignored** | `Open in Explorer` | 単一のみ | エクスプローラーで対象ファイル・フォルダを選択して開く（存在しない場合は警告ダイアログ）。 |
| **Ignored** | `Stage (Force add)` | 単一 / 複数 | `git add -f <paths>` で強制ステージングして `Staged` へ移動。 |
| **Ignored** | `Delete` | 単一 / 複数 | 確認ダイアログ後、ディスクから削除。 |

#### アクション領域
- **デフォルトメッセージの自動読み込み（優先順位）**:
  1. **特殊ステータス時**: `<git_dir>/MERGE_MSG`（Rebase 時は `rebase-merge/message` または `rebase-apply/final-commit`）を読み込む。
     - マージ中のみ 1 行目に ` into <current_branch>` を自動補完する。
     - `# Conflicts:` セクションは `#` を除去せず `#` 付きコメントアウト形式のまま保持する（Merge 以外の Cherry-pick / Revert / Rebase にも共通適用）。
  2. **通常状態（`SQUASH_MSG` あり）**: `.git/SQUASH_MSG` が存在すれば同様に読み込む。
  3. **通常状態（`commit.template` あり）**: 上記がいずれも存在しない場合、`git config commit.template` で指定されたテンプレートファイルを読み込む。
- **競合解決後の `[Continue]`**:
  - Merge / Cherry-pick / Revert 時は入力内容で `git commit` を実行する。
  - Rebase 時は `rebase-merge/message`（または `rebase-apply/final-commit`）を上書きし、`-c commit.cleanup=whitespace` 付きで `git rebase --continue` を実行して `#` 始まり行を保護する。
- **コミットオプション**:
  - `Amend (直前コミットの修正)`:
    - ON 時は `git commit --amend` を実行する。
    - 空欄時は直前メッセージを自動補完する。
    - すでにタイトルまたはボディに入力がある場合は上書き確認モーダルを表示し、`Yes` で上書き・`No` で維持する。
    - 特殊ステータス中（Merge / Rebase / Cherry-pick / Revert）は非活性かつ自動 OFF とする。
  - `New Branch`: コミット時に新規ブランチ作成（`Amend` ON 時および特殊ステータス中は非活性）。
  - `Commit` / `Commit & Push`:
    - `Rebasing` 中は誤操作防止のため非活性とし、ヘッダーの `[Continue]` ボタンへ誘導する。
    - `Commit & Push` はコミット成功後にコンソール画面（即時実行モード）で `push` を自動起動する。
  - **コミットメッセージ入力（タイトル／ボディ分離）**:
    - 1 行目のタイトル（単一行 `text_input`）と 3 行目以降のボディ（複数行 `text_editor`・フッター残余高さを埋める `Fill` 要素）に分けて入力できる。
    - コミット時は空行（`\n\n`）を挟んで結合する。
    - 読込時は 2 行目が空行なら 3 行目以降、非空なら 2 行目以降をボディへ振り分ける。
    - フッター上端のスプリッターで高さをドラッグ調整できる。
  - **コミットメッセージ履歴**:
    - コミット成功時にメッセージを自動記録する（重複排除・最大 20 件、`settings.json` 永続化）。
    - フッターの `[メッセージ履歴]`（英語: `[Message History]`）ボタンからモーダルを開き、全文プレビューおよびタイトル／ボディ入力欄への上書き適用ができる。
  - Detached HEAD 時は背景色＋白文字の警告バッジを表示し、新規ブランチ作成を強く促す。

### 4.3. Logs 画面 (専用 UI)

#### ヘッダー・検索コントロール
- **現在状態表示**:
  - 現在のブランチ名（青 `rgb(15, 95, 200)` ＋太字で強調、または Detached HEAD）とリモート差分（`[↑ N]` / `[↓ M]`）を表示する。
  - 通常時は `Status: Normal` を省略し、特殊状態時のみ警告バッジを表示する。
- **検索・フィルタ要素**:
  - 対象フォルダ表示（`Folder: <anchor_path>`。省略表示＋ホバー `tooltip` でフルパス表示）
  - 対象ブランチ切り替え（`Target`、`pick_list`）
  - スコープ切り替え: 「スコープ外（開いているフォルダ外）の変更ファイルも表示する」（既定: OFF）
  - テキスト検索: 種別（`Message` / `Author` / `Hash` / `Path`、既定: `Message`）＋デバウンス検索
    - `Message` / `Author` は固定文字列（大文字・小文字無視）部分一致。
    - `Path` は Windows 準拠ワイルドカード（`*` / `?`、大文字・小文字無視、`\`・`/` 両対応、ワイルドカード未指定時は部分一致）。
  - 日付範囲指定:
    - 既定は未指定（空欄＝期間制限なし）。
    - ReadOnly 表示枠＋ `[CAL]` 日付範囲選択ダイアログ（開始日・終了日を指定して `Apply`）＋ `[x]`（絞り込み解除）に対応する。
    - 指定時のみ `--since="YYYY-MM-DD 00:00:00"` / `--until="YYYY-MM-DD 23:59:59"` を渡す。
- **非同期ロード・上限制御**:
  - 取得中はテーブル中央にローディング表示、0 件時は空状態メッセージを表示する。
  - 初期上限 `1000` 件（`-n 1000`）で日付未指定にて取得する（取得結果の日付を日付フィルターへ自動設定しない）。
  - コミット一覧上部に取得済みの最古〜最新日時と件数サマリーを表示する。
  - 上限到達時のみ同ヘッダー行右端に `[さらに読み込む (+1000件)]` を表示する（条件変更時は `1000` へリセット）。

#### 3 ペイン構成と各ペイン仕様
- **3 ペイン配置**:
  - ①ログリスト → ②コミット詳細プレビューペイン → ③変更ファイル（差分）リストの縦 3 ペイン構成。
  - 各ペインは独立した縦スクロール（`scrollable`）を持つ。
  - ペイン境界にドラッグ調整可能な水平セパレータ（`mouse_area` + `Interaction::ResizingVertically`）を配置する。
  - ウィンドウリサイズ時は①②の高さを維持し、③変更ファイルリストが残余高さを埋める Fill 領域（`Length::Fill`）として伸縮する。
- **①ログリスト（仮想スクロールテーブル）**:
  - 仮想スクロール（`VirtualList`）、4 カラム（`Date`（`yyyy/MM/dd HH:mm:ss`） / `Hash` / `Author` / `Message`）で構成し、全カラム幅をドラッグ調整可能（`mouse_area` ヘッダー境界ハンドル）とする。
  - `origin/HEAD` は除外し、対象ブランチ固有の追跡リモートを解決してローカル・追跡リモート双方を起点に取得する。
  - `Hash` カラムは `[コミットタイプバッジ] ハッシュ [先端バッジ]` 形式で表示する。
    - 短縮ハッシュは等幅フォント（Windows は `Cascadia Mono`、未導入時は `Consolas` へフォールバック）で描画する。
    - 前方に第 1 親本線／本線外と通常／マージを組み合わせた 4 種の Codicons アイコンを表示する。
    - 後方にローカル先端 `PIN`・追跡リモート先端 `GLOBE`・タグ有無 `TAG` の各 Codicons アイコンをコンパクトに表示する。
  - 進行・分岐ハイライト（未 Push＝薄い青、未 Pull / 分岐＝薄い赤）も行う。
  - 差分比較対象:
    - 単一選択時は選択コミットの第 1 親（`<hash>^1`、初回コミット時は空ツリーハッシュ）〜選択コミット（`<hash>`）の差分を表示する。
    - 複数選択時は既定で最古選択コミット〜最新選択コミット（`<oldest> → <newest>`）の純粋な 2 点間差分を表示する。
    - 「直前のコミットからの差分も含める」チェックボックスを ON にした場合のみ `<oldest>^1 → <newest>`（初回コミット時は空ツリーハッシュ）を比較する。
- **②コミット詳細プレビューペイン**:
  - 単一選択時:
    - フルハッシュ、作成者、日時（`yyyy/MM/dd HH:mm:ss`）、フルメッセージ（本文含む）、付与タグ名・リモート参照名一覧を表示する。
    - マージコミット時は取り込まれた子コミット一覧（`Merged Commits (N)`、日時 `yyyy/MM/dd HH:mm:ss`）も列挙する。
  - 複数選択時:
    - 選択件数（`N commits selected`）と現在の比較範囲（`Comparing: <left_label> → <right_label>`）を表示する。
- **③変更ファイルリスト（仮想スクロールテーブル）**:
  - カラム:
    - 変更種別（`A`/`M`/`D`/`R`/`C`/`T`/`U`）
    - ファイル名（リネーム時は `name_dst [← name_src]`）
    - ディレクトリ
    - 変更行（`+N / -M` または `Binary`）
      - 内蔵ビューア選択時のみバイナリは Diff 抑止とし、ダブルクリック時はバイナリ非対応の `Notice` ダイアログを表示する。
  - 一覧は初期状態でパス名の昇順（大文字・小文字を区別しない比較を優先）とする。
  - `File` / `Directory` ヘッダークリックで昇順・降順・解除を切り替えられる。
  - 上部に `Filter:` パス名フィルタ入力欄（クリア用 `x` ボタン付き）を配置する。
    - `path` およびリネーム元パス（`old_path`）に対する大文字・小文字を区別しない部分一致で絞り込む。
    - 変更時は選択状態をクリアし、スクロールを先頭へリセットする。
  - マージコミット単一選択時のみ上部に `[ ] マージ時の手動修正のみ表示`（英語: `Show manual merge edits only`、既定: OFF）チェックボックスを表示する。
    - OFF 時は従来通り第 1 親（`^1`）との比較によるマージ全体の全変更ファイルを表示する。
    - ON 時は `git diff-tree --cc` によるマージコミット作成時の手動修正・コンフリクト解消ファイルのみに絞り込む（0 件時は「マージ時の手動修正はありません（自動マージのみ）」を表示）。
    - 別のコミット選択や複数選択へ切り替わった際は自動的に OFF へリセットする。
  - 複数コミット選択時は同じ位置に `[ ] 直前のコミットからの差分も含める`（英語: `Include diff from previous commit`、既定: OFF、ツールチップ付き）チェックボックスを表示する。
    - OFF 時は純粋な 2 点間（`<oldest> → <newest>`）、ON 時は `<oldest>^1 → <newest>` の比較結果へ切り替える。

#### Logs 画面 ログリスト右クリックメニュー
- 特殊ステータス中は履歴・作業ツリーを変更する操作を一括ロックし、非破壊操作のみ許可する。
- Logs / Changes（`Create Stash` 含む）ともに重い非同期操作中は待機オーバーレイを表示し、ウィンドウ終了をブロックする。
- Git コマンド引数にはすべてフルハッシュを使用する。

| 操作 | 単一 | 複数 | 特殊状態時 | 実行内容・補足 |
|---|---|---|---|---|
| `Show surrounding commits` | ON | OFF | ON | ・検索・日付制限を一時退避・初期化する。<br>・選択コミット前後 50 件（計最大 101 件）を取得して自動選択表示する。<br>・`絞り込み解除` / `Exit Focused View` 時に元の検索・日付条件を復元する。 |
| `Show merged commits` | マージのみ | OFF | ON | ・検索・日付制限を一時退避・初期化する。<br>・選択マージコミットを先頭に、取り込まれた子コミット群（本線外アイコン）をその下に並べた一覧へコミットリストを切り替え表示する。<br>・詳細プレビューペインの `Merged Commits (N)` は従来通り子コミットのみを列挙する。<br>・`絞り込み解除` / `Exit Focused View` 時に元の検索・日付条件を復元する。 |
| `Move to Parent` / `Mainline Parent` / `Merged Parent` | 親ありのみ | OFF | ON | ・通常コミットは `Move to Parent (<hash>)`、マージコミットは `Move to Mainline Parent (<hash>)`（第 1 親）・`Move to Merged Parent (<hash>)`（第 2 親以降）を表示する。<br>・親が現在の一覧内にあれば直接選択＆スクロール移動し、一覧外の場合は `Show surrounding commits` へフォールバックする。 |
| `Revert` | `Target` が `HEAD` または現在ブランチ閲覧時 かつ `HEAD` の祖先のみ | 通常コミットのみ ON（同条件、マージ含む複数選択は OFF） | OFF | ・別ブランチ閲覧時・未 Pull コミットは非活性。<br>・確認モーダルに対象コミット一覧（実行順）を表示する。<br>・通常コミット複数時は新しい順に 1 件ずつ実行する。<br>・マージコミットは単一選択のみ有効（適用先ブランチ名を明記して `-m 1` 実行、個別取り消しは `Show merged commits` から実行）。<br>・実行結果は結果モーダルへ統一して表示し、複数件・コンフリクト・失敗時はコミット別ステータスと詳細出力を表示する（コンフリクト時は自動起動せず、モーダル上の `[Changes を開く]` ボタンから起動）。 |
| `Reset (Soft/Mixed/Hard)` | `Target` が `HEAD` または現在ブランチ閲覧時 かつ `HEAD` と第 1 親履歴（本線）上で直線的に繋がっているコミットのみ（過去方向・分岐していない前方方向の双方可） | OFF | OFF | ・非同期実行後に自動 Refresh し、結果モーダル（詳細出力付き）を表示する。<br>・マージ流入コミットや分岐・本線外のコミットは誤操作防止のため非活性（確認ダイアログに現在ブランチと移動先ハッシュ明記）。<br>・過去方向への移動かつ Push 済み時は改変警告を表示する。<br>・`--soft` / `--mixed` は自動起動せず、結果モーダル上の `[Changes を開く]` ボタンから起動する。 |
| `Create Tag` | ON | OFF | ON | タグ名・注釈・Push 有無ダイアログを表示する（リモート未登録時は Push チェック非活性）。 |
| `Delete Tag` | タグありのみ | OFF | ON | `git tag -d` を実行する（1 件なら確認ダイアログ、複数件ならサブウィンドウまたはモーダルで選択削除）。 |
| `Edit Message` | `Target` が `HEAD` または現在ブランチ閲覧時のみ（かつ `HEAD` の祖先・第 1 親履歴（本線）上・非マージ） | OFF | OFF | ・モーダルで編集する（空欄時 `[Save]` 非活性、別 Author 時は注意バッジ、Push 済み時は改変警告）。<br>・`HEAD` は `commit --amend --only -F` を実行する。<br>・過去コミットは `CRUSTGIT_EDIT_MSG_FILE` ＋自動 `reword` リベースを実行する（途中失敗時は自動 `rebase --abort`）。 |
| `Cherry-pick` | 非マージかつ `HEAD` 非祖先のみ | 非マージかつ `HEAD` 非祖先のみ（`HEAD` 祖先を 1 件でも含む場合は不可） | OFF | ・現在ブランチ（HEAD）へ適用する。<br>・確認モーダルに対象コミット一覧（実行順）を表示する。<br>・マージコミットを含む場合、および閲覧ブランチを問わず `HEAD` の祖先を 1 件でも含む場合は非活性（非表示）とする。<br>・複数選択時は古い順に `git cherry-pick -x` で一括実行し `(cherry picked from commit <hash>)` を自動記録する。<br>・実行結果は結果モーダルへ統一して表示し、複数件・コンフリクト・失敗時はコミット別ステータス（適用済み／コンフリクト／失敗／未実行）と詳細出力を表示する（コンフリクト時は自動起動せず、モーダル上の `[Changes を開く]` ボタンから起動）。 |
| `Create new branch...` | ON | OFF | OFF | ・選択コミット（フルハッシュ）を起点に新規ブランチを作成する（`Detached HEAD` 時も可）。<br>・「作成後に切り替える」ON 時は `git switch -c <branch> <hash>` を実行し、`Target` を新ブランチへ切り替えてリフレッシュする（OFF 時は `git branch <branch> <hash>`）。 |
| `Copy Hash` / `Copy Details` | ON | ON | ON | クリップボードへコピーする（`Copy Details` は Commit / Author / Date / Message / Files を整形してコピーし、複数選択時は `---` で連結。一度に最大 100 件まで（超過時は通知モーダルで案内））。 |

#### Logs 画面 変更ファイルリスト右クリックメニュー

| 操作 | 単一 | 複数 | 制約・実行内容 |
|---|---|---|---|
| `Diff`（ダブルクリック可） | ON | OFF | ・内蔵ビューア時はバイナリ不可（外部ツール時は起動可）。<br>・複数コミット選択時は `<oldest>^` vs `<newest>` を表示する。<br>・「マージ時の手動修正のみ表示」ON 時は、内蔵ビューア・外部ツールともに `git show --remerge-diff` による自動マージ結果とマージ結果 `<hash>` の差分を表示する。<br>・Submodule は専用画面を起動する。 |
| `Export` | ON | ON | ・削除ファイル `D`・Submodule は対象外（不可）。<br>・OS ネイティブのフォルダ選択ダイアログでユーザが保存先フォルダを選択する（キャンセル時は中断）。<br>・最新選択コミット（`<newest>`）時点のファイルを `working_dir` からの相対ディレクトリ構造を維持して非同期でエクスポートする。<br>・`..` や絶対パス要素を含む相対パスはパストラバーサル防止のため拒否する。<br>・Windows では `\\?\` 拡張長パス対応および `MAX_PATH`・予約デバイス名・禁止文字・大文字/小文字衝突・ロック/権限エラーの判別を実施する。<br>・完了後にエクスポート結果（件数・保存先パス・失敗時は詳細）のメッセージダイアログを表示する。 |
| `Restore` | ON | ON | ・削除ファイル `D`・Submodule・特殊状態時は対象外（不可）。<br>・確認モーダルで複数コミット選択時は「複数選択中の最新コミット」が対象である旨を明示する。<br>・`git checkout <newest> -- <file>` を実行し、完了後は結果モーダル（詳細出力・`[Changes を開く]` ボタン付き）を表示する。 |
| `Copy Relative Path` / `Copy Full Path` | ON | ON | クリップボードへコピーする。 |
| `Log` | ON | OFF | 対象ファイル単体の履歴へ絞り込む。 |
| `Blame` | ON | OFF | ・削除ファイル `D`・Submodule は対象外（不可）。<br>・選択コミット（複数コミット選択時は `<newest>`）時点のファイル内容を `git cat-file -p` で取得して文字コード（UTF-8 / Shift-JIS / UTF-16LE / UTF-16BE）を事前判定する。<br>・`-c gui.encoding=<...>` を付与して `git gui blame <hash> <file>` を起動する（`git gui blame` のパーサ不具合回避のため `--` は付与しない）。 |
| `Open in Explorer` | ON | OFF | エクスプローラーで対象ファイルを選択して開く（作業ツリー上に存在しない場合は警告ダイアログを表示）。 |

### 4.4. Branch / Tag 画面 (専用 UI)

- **設計原則**:
  - 誤操作防止のため、ダブルクリックによる即座の `Switch` および共有リポジトリを破壊する `Delete from remote` は実装しない。
  - 操作はすべて右クリックメニューに統一する。
- **ヘッダーコントロール**:
  - インクリメンタル検索ボックス、`[Fetch]`（コンソール即時実行後に自動 Refresh）、`[↻]`（ローカル参照再取得）を配置する。
  - 通常時は `Status: Normal` 行を省略する。
  - 特殊状態時は警告バッジと `[Open Changes]` ボタンを表示し、リスト上の右クリック操作を一括ロックする。
  - Detached HEAD 時は Codicons `WARNING` アイコン付き `Detached HEAD (<tag / hash>)` と `[Create branch here...]` ボタンを表示する。
  - Single-branch クローン設定（`remote.<remote>.fetch` に `refs/heads/*` を含まない個別 `refs/heads/` または `refs/tags/` refspec のみ）を検知した場合は、特殊状態・Detached HEAD バナーとは独立して `Single-branch (<remote>)` バッジ（ホバーツールチップ補足付き）と `[Fetch all branches]` ボタンを表示する。確認承認後に `git config --replace-all remote.<remote>.fetch "+refs/heads/*:refs/remotes/<remote>/*"` を実行し、続けて `fetch --exec` をディスパッチする。
- **リスト領域**:
  - 共通仕様:
    - 2 タブ構成（**Branches タブ** / **Tags タブ**）、仮想スクロール。
    - 自然順ソート（ブランチは昇順＋ローカルはデフォルトブランチ先頭、タグは降順）。
  - タブ構成:
    - **Branches タブ**: 折りたたみ可能な `Local Branches` / `Remote Branches` の 2 セクション（`origin/HEAD` 等のシンボリック Ref は除外）。
    - **Tags タブ**: `Tags` 一覧。
  - マーカー（いずれも Codicons）:
    - 現在ブランチ: `CHECK` ＋青（`rgb(15, 95, 200)`）＋太字
    - リモート: `GLOBE`
    - タグ: `TAG`
  - ローカル限定タグ:
    - ローカル一覧を先行描画し、既定リモートへ `git ls-remote` をサイレント実行（認証ダイアログ抑止）して事後的に `[local only]` バッジを付与する。
  - Local Branch 追跡表示:
    - 追跡中: `GLOBE` アイコン（ホバーで追跡先、別名追跡時は `GLOBE` + `(origin/other)`）
    - 削除済み: `[remote deleted]`
    - 未追跡: 表示なし
    - 差分: `[↑ N]` / `[↓ N]` 表示
  - 参照情報:
    - 右側にショートハッシュとコミット日時（`yyyy/MM/dd HH:mm:ss`）を表示する。
    - 注釈付きタグはデリファレンス先のコミット情報を表示する。
- **アクション連携**:
  - 軽量アクション（作成・ローカル追跡作成・FF pull・リネーム・削除等）は `Task::perform` でバックグラウンド実行後に自動 Refresh する（失敗時は共通エラーダイアログ）。
  - 重い／対話的アクション（`Switch`, `Pull...`, `Push...`, `Merge`, `Push to remote`, `Fetch`）はコンソール付き実行画面へ別プロセスディスパッチする。

#### Branch / Tag 画面 右クリックメニュー（特殊状態中は `Copy Name` / `Copy Commit Info` を除き一括非活性）

| 対象 | 操作 | 有効条件 | 実行内容・補足 |
|---|---|---|---|
| **Local Branch** | `Switch` | 非カレント | コンソール即時実行モードへディスパッチ。 |
| **Local Branch** | `Create new branch...` | 常時 | ・作成後切替チェック付きダイアログを表示する。<br>・`Behind >= 1` 時は警告バッジとリモート最新起点（`--no-track` / 既定 ON）を提示する。 |
| **Local Branch** | `Pull...` | カレント かつ 追跡有効（非 `[remote deleted]`） | コンソール `pull` へディスパッチ。 |
| **Local Branch** | `Fast-forward pull` | 非カレント かつ 追跡有効 かつ `Ahead == 0 && Behind >= 1` | `git fetch <remote> <branch>:<branch>` で切り替えずに最新化。 |
| **Local Branch** | `Push...` | カレント、未追跡、または `[remote deleted]` | コンソール `push` へディスパッチ（非カレント時は `--target refs/heads/<branch>`、`-u` 既定 ON）。 |
| **Local Branch** | `Merge into '<current>'` | 非カレント かつ 非 Detached HEAD | ・長い現在ブランチ名は中央省略する。<br>・コンソール対象固定モードへディスパッチ。 |
| **Local Branch** | `Log` | 常時 | `--target <branch>` 指定で Logs 画面を別プロセス起動。 |
| **Local Branch** | `Copy Name` | 常時（特殊状態ロック中も有効） | ローカルブランチ名をクリップボードへコピー。 |
| **Local Branch** | `Copy Commit Info` | 常時（特殊状態ロック中も有効） | 押下時のみ `git log -1` を非同期実行し、フルハッシュ・日時・コミッター・メッセージ 1 行目をクリップボードへコピー。 |
| **Local Branch** | `Rename` | `main`/`master` 以外 かつ 未追跡または `[remote deleted]` | `git branch -m`。 |
| **Local Branch** | `Delete` | 非カレント | ・確認後に `git branch -d` を実行する。<br>・未マージ失敗時のみ 2 段階目で `-D` 強制削除を確認する。 |
| **Remote Branch** | `Switch (Create local track)` | 未追跡 かつ 同名ローカルなし | コンソール即時実行モードへディスパッチ。 |
| **Remote Branch** | `Create local branch` | 未追跡 かつ 同名ローカルなし | `git branch <branch> <remote>/<branch>` で切り替えずに作成。 |
| **Remote Branch** | `Create new branch...` | 常時 | 必ず `--no-track` 付きで新規ローカルブランチを作成。 |
| **Remote Branch** | `Merge into '<current>'` | 非 Detached HEAD | コンソール対象固定モードへディスパッチ。 |
| **Remote Branch** | `Log` | 常時 | `--target <remote>/<branch>` 指定で Logs 画面を別プロセス起動。 |
| **Remote Branch** | `Copy Name` | 常時（特殊状態ロック中も有効） | リモートブランチ名（`<remote>/<branch>`）をクリップボードへコピー。 |
| **Remote Branch** | `Copy Commit Info` | 常時（特殊状態ロック中も有効） | 押下時のみ `git log -1` を非同期実行し、フルハッシュ・日時・コミッター・メッセージ 1 行目をクリップボードへコピー。 |
| **Remote Branch** | `Delete` | `*/HEAD`・`*/main`・`*/master` 以外 | コンソール画面へディスパッチして `git push <remote> --delete <branch>` を実行（警告バナー表示）。 |
| **Tag** | `Create new branch...` | 常時 | タグ起点で新規ローカルブランチを作成。 |
| **Tag** | `Switch (Detached HEAD)` | 常時 | コンソール即時実行モードへディスパッチ。 |
| **Tag** | `Push to remote` | 未 Push 時のみ | タグ単体をコンソール即時実行モードへディスパッチ。 |
| **Tag** | `Copy Name` | 常時（特殊状態ロック中も有効） | タグ名をクリップボードへコピー。 |
| **Tag** | `Copy Commit Info` | 常時（特殊状態ロック中も有効） | 押下時のみ `git log -1` を非同期実行し、対象コミット（peeled commit）のフルハッシュ・日時・コミッター・メッセージ 1 行目をクリップボードへコピー。 |
| **Tag** | `Delete` | 常時 | ・確認ダイアログを表示する（「リモートからも削除する」チェック付き、Push 済みタグかつリモート設定時のみ活性）。<br>・リモート削除 ON 時は `git push <remote> --delete <tag>` 成功後のみ `git tag -d` を実行する。 |

### 4.5. Stash 機能 (Create Stash / Stash Manager モーダル)

- **Create Stash モーダル（`[Stash...]` より起動）**:
  - 入力項目:
    - `Message`（空欄時は Git 既定の `WIP on <branch>: <hash> <msg>`）
    - `Include untracked files (-u)`（既定 OFF）
    - `Keep staged changes (--keep-index)`（既定 OFF）
  - 実行:
    - `git stash push [-u] [--keep-index] [-m "<message>"]` を非同期実行する。
    - 完了後にモーダルを閉じて Changes 画面を自動更新する。
- **Stash Manager モーダル（`[Stashes (N)]` より起動）**:
  - **上ペイン（Stash 一覧）**:
    - `git stash list -z --format="%gd%x1f%H%x1f%gs%x1f%ci"` を全幅行（単一選択）で表示する。
    - 左に `stash@{n}` バッジとメッセージ、右に日時（`yyyy/MM/dd HH:mm:ss`）を表示する。
  - **下ペイン（変更ファイル一覧）**:
    - `git stash show -u --name-status -z <stash@{n}>` を非同期取得する（リネームは `path_dst [← path_src]`）。
    - ダブルクリックまたは右クリック `Diff` で差分ビューアを起動する。
    - Submodule（gitlink モード `160000`）はツール設定に関わらず Submodule Diff 専用画面を起動する。
  - **右クリックメニュー（Stash 一覧）**:
    - `Apply`: `git stash apply <stash@{n}>`
    - `Pop`: `git stash pop <stash@{n}>`
    - `Create branch...`: ブランチ名入力後に `git stash branch <branch_name> <stash@{n}>`
    - `Drop`: 確認後に `git stash drop <stash@{n}>`
    - `Clear All...`（ヘッダー右上）: 破壊警告付き確認後に `git stash clear`
  - **適用後連携**:
    - `Apply` / `Pop` / `Create branch...` 実行後はモーダルを閉じて親 Changes 画面を自動更新する。
    - コンフリクト発生時はエラーにせず Changes 画面の `Unmerged` へ引き継ぐ。

### 4.6. Settings 画面 / About 画面 (専用 UI)

- **Settings 画面**:
  - `Language`: `(o) 日本語` / `( ) English`（初回は OS 言語自動判定）。
  - `Theme`: `(o) System` / `( ) Dark` / `( ) Light`（既定 `System`。OS のアプリテーマ設定を自動判定）。
  - `Diff / Merge Tool`: ラジオボタン選択（`iced::widget::radio`）。
    - `(o) Built-in (内蔵簡易ビューア)`（既定）
    - `( ) VS Code`（`Code.exe` を自動検出しパス表示。未検出時は選択不可）
    - `( ) WinMerge`（`WinMergeU.exe` を自動検出しパス表示。未検出時は選択不可）
  - 外部ツール選択時は最適な CLI 引数を自動付与して直接起動する。
    - コミット間・Staged・Stash の Diff は `%TEMP%\crustgit\diff_tmp\` へ一時ファイルを書き出して渡す。
    - 3-way Merge は `%TEMP%\crustgit\merge_tmp\` へ一時ファイルを書き出して渡す。
    - Submodule は常に専用画面を起動する。
  - `Temporary Files`: `[一時ファイルを削除]` (`[Clear Temp Files]`) ボタンを配置し、以下を即座に削除できる（運用ログ `crustgit.log` は保持）。
    - 外部 Diff/Merge 用一時ファイル（`diff_tmp` / `merge_tmp`）
    - 強制終了等で残留した Reword / Sparse Checkout 用一時ファイル
    - 旧バージョンの `crustgit_export` 残留ファイル
- **About 画面**:
  - アプリ名・バージョン・ライセンス表記、`git --version` 結果を表示する。
  - 使用中のログフォルダをエクスプローラーで開く `[Open Log Folder]` ボタンを配置する。

### 4.7. 内蔵簡易 Diff ビュー / 簡易 Merge ビュー / Submodule Diff 専用画面 (専用 UI)

- **バイナリ・巨大ファイルガード**:
  - 内蔵ビューア選択時は、バイナリファイルの差分／マージビューを開かず起動前判定でスキップする。
    - ダブルクリック時はバイナリ非対応ダイアログを表示する。
    - 外部ツール選択時はそのまま外部ツールへ渡す。
  - ファイルサイズ上限（5MB）超、または 1 行文字数上限（10,000 文字）超の場合は計算をスキップし外部ツール誘導メッセージを表示する。
- **エンコード 5 種＋改行コード完全保持**:
  - **UTF-8 (BOM なし) / UTF-8 (BOM あり) / UTF-16LE / UTF-16BE / Shift-JIS (CP932)** の自動判定パイプラインを備える。
  - 改行コード（`CRLF` / `LF` / `Mixed`）と末尾改行有無を保持する。
  - Merge ビューの書き戻し時は元のエンコード・BOM・改行コードを破壊せず出力する（判定不能・デコードエラー時は保存を無効化）。
- **簡易 Diff ビュー（`--internal-diff` / 別プロセス独立ウィンドウ / Unified 1 ペイン型 / 閲覧専用）**:
  - `similar` クレートによる行ベース差分を `Task::perform` でバックグラウンド計算する。
  - 1 ペイン統合表示（Unified Diff：`[旧行番号 | 新行番号 | +/- | コード本文]`、行番号がない側は `-` 表示、折り返しなし `Wrapping::None`）で描画する。
  - 仮想スクロール（`scrollable::Direction::Both`、子要素は `Length::Shrink` で水平 `Fill` 伝播を回避）により縦横スクロール描画する。
  - 上部に `[icon] Diff | <path>`・変更箇所ジャンプ（`Changes: M / N`, `[▲ Prev]`, `[Next ▼]`）と `Left` / `Right` 各々の `[リビジョンラベル | エンコード | 改行コード]` バッジを配置する。
  - 差異・混在強調:
    - 両側実体ありで差異がある場合はアンバー帯で強調する。
    - `Mixed` 改行検知時は差異有無に関わらずクリムゾン帯で強調する。
    - 新規追加・削除ファイルの空側は `-` 表示で誤警告を抑止する。
- **簡易 Merge ビュー（`--internal-merge` / 別プロセス独立ウィンドウ / 1 ペイン・インライン型 3 マージ）**:
  - コンフリクトマーカー（標準 / `diff3` / `zdiff3` / 行途中連結 `>>>>>>>`）を生バイト列ベースで分割する。
  - 各セクションごとに独立デコードし、文字コード混在による文字化けを防ぐ。
  - コード行は折り返しなし（`Wrapping::None`）とし、`scrollable::Direction::Both`（子要素は `Length::Shrink` で水平 `Fill` 伝播回避）により縦横スクロールで閲覧可能とする。
  - 競合ブロックごとに `[Ours]` `[Theirs]` `[Both]` `[Manual Edit]` を提供する。
  - 全解決後に元のエンコード・改行コードを維持して保存＋`git add` を一括実行する。
  - `[Reload with Base (zdiff3)]` 押下時、解決済み・編集済みブロックがある場合は破棄確認ダイアログを表示する。
- **Submodule Diff 専用画面（`--internal-submodule-diff` / ツール設定非依存の独立ウィンドウ）**:
  - Submodule（gitlink モード `160000`）の Diff 起動時に常に起動する。
  - ポインタ変更あり時: `From`（赤帯）と `To`（緑帯）で、フルハッシュ・日時（`yyyy/MM/dd HH:mm:ss`）・更新ユーザー・コミット 1 行目の 3 行構成で表示する。
  - ポインタ変更なし時: フルハッシュ・日時・更新ユーザー・コミット 1 行目に加えて、変更なしを明示する。
  - Working Tree 比較時は内部の追跡変更・未追跡ファイル件数を状態バッジのみで表示する。
  - 削除された Submodule（`From` のみ存在・`To` が空）の差分表示時は未初期化警告バナーを抑止する。
  - フッターから `[Submodule Changes]` / `[Submodule Logs]` を別プロセス起動できる。

### 4.8. Submodules 画面 (専用 UI)

- **用途**:
  - リポジトリ内のサブモジュール一覧の確認および選択アイテムに対する初期化・更新を行う専用画面。
  - サブモジュール自身の配下で開いた場合はネストされたサブモジュールのみが対象となるため、通常は 0 件表示。
- **ヘッダー領域**:
  - 対象リポジトリパス表示と `[↻]`（Refresh）ボタンを配置する。
  - `[x] --recursive` チェックボックス（既定: ON）を配置する。
- **サブモジュールリスト（仮想スクロールテーブル）**:
  - `git submodule status` および `.gitmodules`（`submodule.<name>.branch`）から情報を非同期取得し、単一・複数選択可能なテーブルで表示する。
  - カラム構成:
    1. **Status**: 状態バッジ（`Synced` / `Uninitialized (-)` / `Modified (+)` / `Conflict (U)`）
    2. **Path**: サブモジュールの相対パス
    3. **Commit**: 短縮ハッシュ（ホバー `tooltip` でフルハッシュ・日時・作成者・メッセージ等のコミット詳細を表示）
    4. **Branch**: `.gitmodules` に設定された追従ブランチ名（未設定時は `-`）
  - **右クリックメニュー / ダブルクリック**:
    - `Open Changes`（ダブルクリック可・単一選択時）: 対象サブモジュールの Changes 画面を別プロセス起動する（未初期化時は非活性）。
    - `Open Logs`（単一選択時）: 対象サブモジュールの Logs 画面を別プロセス起動する（未初期化時は非活性）。
- **フッターアクション領域**:
  - `[Init]` ボタン:
    - 選択中のサブモジュールに対して `git submodule update --init [--recursive] -- <paths...>` をコンソール画面（即時実行モード）へディスパッチし、終了後に自動 Refresh する（`Pull` / `Switch` 後の同期用途）。
  - `[Update]` ボタン:
    - 選択中のサブモジュールに対して `git submodule update --init [--recursive] --remote -- <paths...>` をコンソール画面（即時実行モード）へディスパッチし、終了後に自動 Refresh する（リモート最新への更新用途）。
  - いずれのボタンも **リストの選択件数が 0 件（またはサブモジュール 0 件）の場合は非活性** とする。

### 4.9. Sparse Checkout 画面 (専用 UI)

- **用途**: リポジトリ内のフォルダ・ファイルツリーを閲覧し、`git sparse-checkout` のチェックアウト対象パスを管理する専用画面。
- **CLI 直接操作との共存（状態判定とガード）**:
  - 起動時および Refresh 時に以下を非同期取得し、現在のリポジトリ状態を自動判定する。
    - `git config --bool core.sparseCheckout`（有効/無効）
    - `git config --bool core.sparseCheckoutCone`（Cone / Non-cone）
    - `git sparse-checkout list`
  - **カスタムパターン検知ガード**:
    - `git sparse-checkout list` の結果にワイルドカード（`*` / `?`）や除外パターン（`!`）等が含まれる場合、上部に警告バナーを表示する。
    - 「このまま適用するとカスタムパターンが上書きされます」と明示し、意図しない設定破壊を防止する。
- **ツリー構築**:
  - `git ls-tree -r -t -z --name-only HEAD` を使用してリポジトリ全体のフォルダ・ファイルツリーを構築する。
    - `--filter=blob:none` 環境でも Tree オブジェクトは取得済みのため通信は発生しない。
  - フォルダの折りたたみ・展開、およびインクリメンタル検索（`Filter:`）に対応する。
- **モード切替・チェックボックス制御**:
  - `Cone mode (フォルダ単位)` と `Non-cone mode (フォルダ＋ファイル単位)` を切り替え可能とする（初期値は現在のリポジトリ設定に追従）。
  - `Cone mode` 時はフォルダのみチェックボックスを表示する（ファイルは読み取り専用表示）。
  - `Non-cone mode` 時はフォルダ・ファイル双方にチェックボックスを表示する。
- **適用・無効化アクション**:
  - `[Apply]` ボタン:
    - 選択されたパス群で `git sparse-checkout set [--cone|--no-cone] -- <paths...>` を**コンソール付き実行画面（即時実行モード `--exec`）**へディスパッチする。
    - `--filter=blob:none` 環境でのオンデマンド Blob ダウンロードや認証プロンプト委譲に対応するため。
  - `[Disable]` ボタン: `git sparse-checkout disable` をコンソール付き実行画面へディスパッチし、全ファイルをチェックアウト状態に戻す。
  - 適用・無効化完了後は自動 Refresh を行う（`pull` のやり直しは不要）。

### 4.10. Git Config 画面 (専用 UI)

- **起動導線・CLI アクション**:
  - COM DLL 右クリックメニュー項目名: `Git Config`（アイコン: Microsoft Codicons `terminal-git-bash` `\u{ec71}`）。
  - 表示対象: 非 Git フォルダ（および背景）・Git フォルダ（リポジトリルート / サブフォルダ / 背景）の両方。配置は `Settings` の直上とする。
  - Git 管理下のファイル単一選択時は表示しない。
  - CLI アクション名: `git-config`（`crustgit.exe git-config <WorkingDirectory>`）。
- **画面の基本方針**:
  - **読み取り専用**（`git config` の閲覧・検索・コピー・設定ファイルを開く操作のみ。画面内での設定変更は行わない）。
  - ウィンドウサイズ: 初期 `760 x 480` px / 最小 `560 x 360` px、ウィンドウタイトル: `CrustGit - Git Config`。
  - 独立ウィンドウのためフッターに `[Close]` ボタンは配置せず、左下に現在の表示件数（例: `Active: 42`）のみ表示する（`Branch / Tag` 画面と統一）。
- **ヘッダー・タブ構成**:
  - **1 行目**:
    - Git フォルダ時: `[icon] Git Config | <repo_root>` と右端に `[↻]`（Refresh）ボタン（読み込み中は非活性）。
    - 非 Git フォルダ時: `<path>` を省略し `[icon] Git Config` と右端に `[↻]`（Refresh）ボタン（読み込み中は非活性）。
  - **2 行目**: `Filter:` 入力欄（クリア用 `x` ボタン付き）。`Key` / `Value`（および必要に応じて設定元パス）を大文字・小文字非区別でインクリメンタル絞り込みする。
  - **3 行目（タブバー）**:
    - Git フォルダ時: `[Active (N)]` | `[Local (N)]` `[Global (N)]` `[System (N)]`（`Local` タブには `Worktree` スコープの設定も含めて表示する）。
    - 非 Git フォルダ時: `Local` タブを非表示とし、`[Active (N)]` | `[Global (N)]` `[System (N)]` の 3 タブとする。
    - 各タブの件数はフィルタ後の表示件数に連動する。
  - **キーボード操作・選択解除**: `F5` キーで再読み込み、`Esc` キーでエラーモーダル／コンテキストメニューを閉じる。リスト余白クリックで選択解除される。
- **テーブル・表示・ソート仕様**:
  - カラム構成: `Key` / `Value` の 2 カラム。
  - Logs 画面の変更ファイル一覧と同様に、**左右スクロールバー付き**・**カラム幅ドラッグ調整可（ダブルクリック自動フィット含む）**・**ソート不可**とする。仮想スクロール対応。
  - 並び順: **`user.name` を最上位（1 番目）、`user.email` を 2 番目に固定**し、それ以外のキーはキー名昇順（大文字・小文字非区別）でソートする。
  - **`Active` タブの由来バッジ**:
    - `Value` セルの先頭に固定幅（等幅フォント・中央揃え）の由来バッジを表示し、全行で値の開始インデントを揃える。
    - 配色は `theme.rs` の既存バッジトークン（白文字 `TextOnBadge` 前提・Dark/Light 両テーマで WCAG AA 4.5:1 以上）を使用する:
      - `L` (Local): `BadgeSuccessBg`（緑）
      - `G` (Global): `BadgeWarningBg`（アンバー／オレンジ）
      - `S` (System): `BadgeNeutralBg`（灰）
      - `W` (Worktree): `BadgeInfoBg`（青）
    - バッジまたは行のホバーツールチップで設定元ファイルパス（`--show-origin` の結果）を表示する。
  - `Local` / `Global` / `System` タブでは由来バッジは表示せず、`Key` と `Value` のみを表示する。
- **データ取得・セキュリティ・補助操作**:
  - 取得コマンド: `git config --list --show-origin --show-scope -z`（非 Git フォルダ時もそのまま実行可能で、`local` を除く `system` / `global` を取得）。
  - `Active` 解決ルール: 優先順（`worktree` / `local` > `global` > `system`）に基づき、同一キーで最も優先度の高いスコープのエントリを採用する。同一キーが同じ最優先スコープ内に複数回定義されている場合（`safe.directory`、`remote.*.fetch` 等）は複数行のまま保持する。
  - URL 認証情報マスク: `remote.*.url` や `http.*.proxy` 等に含まれる認証情報は `logger::mask_url_credentials` でマスキングして表示・コピーする。
  - 行の右クリックメニュー: `Copy Key` / `Copy Value` / `Copy "key=value"` / `Open Config File in Explorer`（`--show-origin` のファイルを選択して開く）。

---

## 5. 高度な Git 内部処理のハンドリング要件

1. **マージ実行時のエディタ起動ブロック**: `pull` や `merge` 実行時は環境変数 `GIT_EDITOR=":"` を付与し、対話エディタ起動を防ぐ。
2. **コミットメッセージ書き換え時のエディタ制御**:
   - Logs 画面の `Edit Message` で過去コミットを書き換える際は、内部自動置換モード（`--internal-reword-todo` / `--internal-apply-msg` ＋ `CRUSTGIT_EDIT_MSG_FILE`）を `GIT_SEQUENCE_EDITOR` / `GIT_EDITOR` に指定してバックグラウンド完結させる。
3. **認証プロンプトの GUI 委譲**:
   - 最小権限の原則に基づき、通常時の `git.exe` 実行では `GIT_TERMINAL_PROMPT=0` のみを付与して Askpass 関連環境変数を設定しない。
   - `git ls-remote` 等のサイレント実行箇所では、継承された Askpass 変数も除去して抑止する。
   - 認証が必要となり得る以下のリモート操作に限定して `GIT_ASKPASS` / `SSH_ASKPASS` に自アプリを指定し、併せて `SSH_ASKPASS_REQUIRE=force`, `CRUSTGIT_ASKPASS=1` を付与する。
     - 対象操作: `Clone`, `Fetch`, `Pull`, `Push`, `DeleteRemoteBranch`, `SubmoduleUpdate`, `SparseCheckout`、タグのリモート作成/削除 Push、Fast-forward pull 等
   - 認証要求時のみ単一パスワード入力ダイアログを起動して標準出力へ返す。
