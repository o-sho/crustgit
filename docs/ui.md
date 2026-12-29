# CrustGit UI画面レイアウト仕様書 (Wireframes - Rust + Iced / Codicons 版)

## 0. 共通レイアウト・ウィンドウサイズ・スクロール規定

### 0.1. 基本サイズ規定 (初期サイズ / 最小サイズ) およびウィンドウタイトル表記規定

- **起動位置・サイズ優先順位**:
  - すべての専用 UI は、各画面規定の初期サイズで起動する。
  - 起動時の配置は `iced::window::Position::Centered`（プライマリモニター中央配置）とする。
  - 各画面セクションに個別指定がある場合は、そちらを優先する。
- **ウィンドウタイトル表記統一ルール**:
  - **専用 UI・コンソール付き実行画面（トップレベルウィンドウ）**: `CrustGit - <画面名>` 形式に統一する。
    - 対象パスを付記する場合は、`CrustGit - Diff (<path>)` / `CrustGit - Merge (<path>)` / `CrustGit - Submodule Diff (<path>)` 形式とする。
  - **小モーダル・確認ダイアログ・認証ダイアログ**: 簡潔な `<ダイアログ名>` のみとする（`CrustGit - ` プレフィックスなし）。
  - **ハッシュ付記**: `(<short_hash>)` 形式に統一する（例: `Create Tag (e4f5g6h)`, `Edit Message (e4f5g6h)`）。

| 画面種別 | 対象画面 | 初期サイズ (px) | 最小サイズ (px) |
|---|---|---|---|
| メイン作業画面 | Changes | `900 x 650` | `640 x 450` |
| メイン作業画面 | Branch & Tag | `640 x 480` | `600 x 420` |
| 履歴画面 | Logs | `800 x 660` | `780 x 460` |
| 内蔵ビューア | Built-in Diff / Built-in Merge | `900 x 720` | `640 x 480` |
| コンソール付き実行画面 | Clone / Push / Pull / Merge / Cleanup | `720 x 520` | `500 x 360` |
| 専用ダイアログ（標準） | — | `560 x 400` | `420 x 260` |
| 専用ダイアログ（個別） | Submodules | `760 x 460` | `560 x 360` |
| 専用ダイアログ（個別） | Sparse Checkout | `760 x 560` | `560 x 400` |
| 専用ダイアログ（個別） | Git Config | `760 x 480` | `560 x 360` |
| 専用ダイアログ（個別） | Stash Manager | `780 x 520` | `520 x 360` |
| 専用ダイアログ（個別） | Edit Message | `520 x 300` | `400 x 240` |
| 専用ダイアログ（個別） | Settings | `500 x 380` | 固定 |
| 専用ダイアログ（個別） | Rename（独立ウィンドウ） | `480 x 180` | `380 x 180` |
| 専用ダイアログ（個別） | Submodule Diff | `560 x 320` | `460 x 280` |
| 専用ダイアログ（個別） | About | `460 x 260` | 固定 |
| 認証・単一行入力・確認モーダル | Askpass / Create Tag / Create New Branch / Create Stash / Rename / Delete | `440 x 140` 〜 `440 x 220` | 固定または横幅のみ可変 |
| 日付範囲モーダル（Logs 内） | Select Date Range | 幅 `412` px（内容 `380` px + 左右余白） | 固定 |
| 複数選択ダイアログ | Delete Tag 選択 | `400 x 220` | 固定 |
| エラー・通知ダイアログ | Operation Failed / Notice | `480 x 220`（Logs 内 Notice は幅 `420` px 固定） | `400 x 180` |
| 操作結果モーダル（Logs 内） | Cherry-pick / Revert / Create Tag / Export 等 | 幅 `552` px（内容 `520` px + 左右余白 `16` px × 2） | 固定 |

### 0.2. 3 層パネル固定とスクロール領域の統一ルール (`iced::widget::column!`)

- **基本構造**:
  - ヘッダー情報や確定ボタンがスクロールに巻き込まれるのを防ぐため、全画面を `column!` による 3 層構造で構築する。
  - ポップアップメニューやモーダルを重ねる場合は、外側を `stack!` でラップする。
- **各層の仕様**:
  1. **上部固定 (`header_container`: `Length::Shrink`)**:
     - ブランチ情報・ステータスバッジ・検索バー・Refresh ボタン等を配置する（スクロール不可）。
  2. **中央可変 (`central_scrollable`: `Length::Fill`)**:
     - 残余全領域を使用する。
     - 内部のリストやログ領域のみを `scrollable`（大量行は仮想スクロール `VirtualList`）でスクロールさせる。
  3. **下部固定 (`footer_container`: `Length::Shrink`)**:
     - 全画面および小ダイアログの確定・閉じるボタン群を、`row![horizontal_space(), ...]` により**右詰め**で配置する。
     - ボタンラベルは汎用的な `[OK]` を避け、目的が明確な名称（`[Rename]` / `[Create]` / `[Save]` / `[Delete]` / `[Stash]` / `[Overwrite]` / `[Authenticate]` / `[Close]` 等）を使用する。
     - キャンセルを伴う場合は、右詰めで `[Action] [Cancel]` の順に揃える。
     - 確認ダイアログや小モーダルは、画面内オーバーレイモーダル（`stack!`）として親ウィンドウ中央に表示する。
       - 例外: `Stash Manager` のみ別プロセス独立ウィンドウとして起動する。
       - Logs 画面では、`Esc` キー押下で最前面のオーバーレイ（通知 → 結果モーダル → アクションモーダル → カレンダーピッカー → 日付範囲ダイアログ → 右クリックメニュー）を 1 段階ずつ閉じ、モーダル表示中は背面のショートカット（`F5` / 上下矢印 / `Ctrl+A`）を抑止する。
  - 確認・結果・通知モーダルは `views::components::modal` の `modal_backdrop` / `ModalBlocker` を通じて背面 Logs 画面へのマウス／タッチイベント貫通を完全に遮断する。
    - `Revert` / `Cherry-pick` 確認モーダル: 対象コミット一覧を実行順の縦積みで表示（スクロール＋高さ上限あり）。
    - `Restore` 確認モーダル: 複数コミット選択時は最新コミット対象である旨を明示し、一覧に高さ上限＋スクロールを設ける。

### 0.3. リストの複数選択・全幅行・右クリック操作の統一ルール

- **対象画面**:
  - Changes 画面の各ファイルリスト
  - Branch / Tag 画面の参照リスト
  - Logs 画面のコミット一覧・変更ファイル一覧
  - Stash Manager の一覧
- **行全体幅 (Full-Width) 描画**:
  - 各行は `button` / `container` を `mouse_area` でラップし、選択状態・ホバー状態・ゼブラ背景に応じたスタイルを描画する。
    - 行サイズ: `width(Length::Fill).height(24.0)`（他画面の従来リストは `22.0`）。
  - Iced の `text` ウィジェットは標準で非選択であるため、I ビームカーソル化や右クリック阻害は発生しない。
- **リネーム表記統一**:
  - `path_dst [← path_src]` 形式で移動先パスを主役にして表示する。
- **クリック操作 (`mouse_area` + `keyboard::Modifiers`)**:
  - **左クリック**: 単一選択を行う（既存選択を解除）。
    - リスト外の余白 `mouse_area` クリック時は選択を解除する。
  - **Ctrl + 左クリック**: クリック行の選択状態をトグルする。
  - **Shift + 左クリック**: アンカー行（直前クリック行）からクリック行まで連続範囲選択する。
  - **右クリック (`on_right_press`)**:
    - 未選択行の場合: 単一選択へ切替後にコンテキストメニュー座標をセットする。
    - 選択済み行の場合: 複数選択を維持してコンテキストメニューを表示する。
- **右クリックメニューオーバーレイ (`stack!`)**:
  - 画面最前面のオーバーレイ層に、クリック座標配置のフローティングメニュー `container` を描画する。
  - 固定幅アイコン枠（`22.0px`）＋固定インデント（`+26.0px`）でラベル開始位置を揃える。

### 0.4. UI 表示言語・入力制限・警告バッジの統一規定

- **表示言語**:
  - **DLL（エクスプローラー右クリックメニュー）**: 英語固定とする。
  - **EXE 側**: 多言語対象文言（警告・確認ダイアログ・補足説明文・一部ボタン／ラベル・コンテキストメニュー等）を `Settings` の `Language`（`日本語` / `English`、初回は OS 言語自動判定）および `i18n.rs` に応じて切り替える（第 9 章参照）。
  - **EXE 側コンテキストメニューの翻訳方針（`Lang::Ja` 時）**:
    1. 定着したカタカナ語（例: `チェリーピック`、`エクスポート...`、`プル...`、`プッシュ...`、`スタッシュを適用`、`Blame を表示`）と短い動詞を優先する。
    2. **混同しやすい操作の最小限の補足のみ括弧書きを許容**する（例: Changes の `変更を破棄` と Logs の `コミットを打ち消す (Revert)` の区別、`プル (Fast-forward)`、`Detached HEAD で切り替え`、`ローカルブランチを作成 (切り替えなし)`）。
    3. **一般操作・コピー・ファイル操作・画面遷移**は自然な日本語とする（画面名 `Changes` / `Logs` はウィンドウタイトルに合わせて英語維持）。
    4. **`Lang::En` 時**は英語のみ表記とする。
  - **UI ボタンとの棲み分け**:
    - ツールバーやフッターの UI ボタンは横幅制約があるため、一般操作ボタンは日本語、Git 固有コマンドボタン（`Commit`, `Stash...`, `Log`, `Abort`, `Continue` 等）は短い英語のまま維持する。
- **ASCII 専用入力欄**:
  - **対象**: ブランチ名（Create New Branch / Rename Branch / Stash からの Create branch / Changes の New Branch / Clone の Branch/Tag）、タグ名（Create Tag）、リモート名、リポジトリ URL、Clone Depth。
  - **制御**: `text_input` の `on_input` ハンドラで、全角文字・空白・Git Ref 禁止文字（`~ ^ : ? * [ \`）を即時除去する共通ヘルパーを使用する。
  - **例外（日本語許可）**: ファイル／フォルダの `Rename...`、コミットメッセージ、Stash メッセージ、検索フィルター。
- **日本語 IME 入力ガード**:
  - `iced`（`cosmic-text` + `winit`）のネイティブ IME プリエディット処理を使用し、変換確定の `Enter` による誤送信・フォーカス喪失を防ぐ。
- **ワーニングバッジ配色統一**:
  - 淡い文字色のみの表示を廃止する。
  - `container::Style` による「背景色塗りつぶし＋白文字 (`Color::WHITE`)＋角丸 `4.0px`（`border::rounded(4.0)`）」で統一する。

| 警告種別 | 背景 RGB (`Color::from_rgb8`) | 文字色 | 角丸 |
|---|---|---|---|
| 注意・状態警告（アンバー系） | `Color::from_rgb8(150, 75, 0)` | `Color::WHITE` | `4.0px` |
| エラー・破壊的警告・競合（クリムゾン系） | `Color::from_rgb8(150, 40, 40)` | `Color::WHITE` | `4.0px` |

### 0.5. コンテキストメニューのアイコン・インデント統一規定 (Codicons マッピング)

- **配置・共通ヘルパー**:
  - 共通ヘルパー（`icon_menu_button`）を使用する。
  - 左端に `22.0px` の固定アイコン枠（`container(text(icon).font(ICON_FONT)).width(22.0).center_x(22.0)`）を確保する。
  - `4.0px` のスペーシング（`+26.0px` 位置）からラベルを左寄せ描画する。
- **アイコンフォント**:
  - 埋め込み済みの **Microsoft Codicons（`codicon.ttf`）** を使用する（`crustgit-common::icons` に集約）。

| Codicons 名 | Unicode (`char`) | 対応操作 | 適用画面 |
|---|---|---|---|
| `git-compare` | `\u{eafd}` | Diff（差分表示） | 全画面共通 |
| `git-merge` | `\u{eafe}` | Merge（マージ・統合） | 全画面共通 |
| `layers` | `\u{ebd2}` | Log（履歴表示） | 全画面共通 |
| `add` | `\u{ea60}` | Stage（ステージング） | Changes |
| `remove` | `\u{eb3b}` | Unstage（ステージ解除） | Changes |
| `git-branch-changes` | `\u{ec6c}` | Changes（変更一覧） | DLL コンテキストメニュー / Changes |
| `repo-clone` | `\u{eb3e}` | Clone（クローン） | Console / DLL |
| `repo` | `\u{ea62}` | Init（リポジトリ初期化） | Console / DLL |
| `clear-all` | `\u{eabf}` | Cleanup（クリーンアップ） | Console / DLL |
| `git-stash` | `\u{ec26}` | Stash（退避・Stash 管理） | Stash 等 |
| `git-stash-apply` | `\u{ec27}` | Stash Apply（適用） | Stash 等 |
| `git-stash-pop` | `\u{ec28}` | Stash Pop（適用して削除） | Stash 等 |
| `repo-fetch` | `\u{ec1d}` | Fetch（リモート取得） | 全画面共通 |
| `repo-pull` | `\u{eb40}` | Pull / Fast-forward pull（取得＋統合） | 全画面共通 |
| `repo-push` | `\u{eb41}` | Push / Push to remote（リモート送信） | 全画面共通 |
| `discard` | `\u{eae2}` | Revert（変更取消・打ち消しコミット） | 全画面共通 |
| `trash` | `\u{ea81}` | Delete / Drop（削除・破棄系） | 全画面共通 |
| `git-branch` | `\u{ec6f}` | Create new branch / Branch（ブランチ操作系） | 全画面共通 |
| `arrow-swap` | `\u{ebcb}` | Switch（ブランチ・Ref 切替系） | 全画面共通 |
| `pass` | `\u{eba4}` | Resolve Current（確定系） | Changes |
| `arrow-circle-left` / `arrow-circle-right` | `\u{ebfd}` / `\u{ebfe}` | Resolve Ours / Resolve Theirs（方向指定の競合解決） | Changes |
| `edit` | `\u{ea73}` | Rename / Edit Message（名称・文面編集系） | Changes / Branch & Tag / Logs |
| `tag` | `\u{ea66}` | Create Tag / Delete Tag（タグ操作系） | Logs / Branch & Tag |
| `git-commit` | `\u{eafc}` | Cherry-pick | Logs 固有操作 |
| `debug-restart` | `\u{ead2}` | Reset | Logs 固有操作 |
| `copy` | `\u{ebcc}` | Copy | Changes / Logs |
| `share` | `\u{ec25}` | Export | Logs 固有操作 |
| `folder-opened` | `\u{eaf7}` | Open / Open in Explorer | Changes / Logs |
| `search-sparkle` | `\u{ec50}` | Blame | DLL コンテキストメニュー / Logs |
| `warning` | `\u{ea6c}` | Warning / Conflict バッジ | 全画面共通 |
| `cloud` | `\u{ebaa}` | Remote 追跡・リモート参照バッジ | 全画面共通 |
| `location` | `\u{eb1a}` | Local HEAD 先端バッジ | Logs |
| `refresh` | `\u{eb37}` | Refresh ボタン | 全画面共通 |
| `history` | `\u{ea82}` | Message History ボタン | Changes |
| `checklist` | `\u{eab3}` | Sparse Checkout | Shell / Sparse Checkout |
| `type-hierarchy-sub` | `\u{ebba}` | Submodules | Shell / Submodules |
| `terminal-git-bash` | `\u{ec71}` | Git Config（設定閲覧） | Shell / Git Config |
| `settings-gear` | `\u{eb51}` | Settings（設定） | Shell / Settings |
| `info` | `\u{ea74}` | Info ツールチップ・About | 全画面共通 |
| `circle-large-filled` | `\u{ebb4}` | 本流通常コミット | Logs |
| `circle-large` | `\u{ebb5}` | 本流マージコミット | Logs |
| `circle-filled` | `\u{ea71}` | 本線外通常コミット | Logs |
| `circle` | `\u{eabc}` | 本線外マージコミット | Logs |

### 0.6. UI・フォントサイズ・スペーシング基本設計

プロジェクト全体で一貫した視認性・操作性を保つため、フォントサイズおよび余白・コントロール寸法を以下の基準に統一する。

- **フォントサイズ階層 (`px`)**:
  - **大見出し (`20.0`)**: About 画面のアプリ名等。
  - **画面ヘッダータイトル (`15.0` 〜 `16.0`)**: `views::console` 等の画面種別タイトル（アイコン＋タイトル）。
  - **セクション見出し (`13.0` Bold)**: `Unmerged` / `Staged Changes` / `Local Branches` 等。
  - **標準 UI テキスト (`13.0`)**:
    - ラベル、`text_input`、`text_editor`、チェックボックス (`text_size(13)`)
    - リスト／表領域内のテキスト要素（ファイル名、ステータスコード、リネーム元パス・Submodule 補足、親ディレクトリ列、ブランチ名、タグ名、短縮ハッシュ、日時）
    - 標準フッターボタン（`[Commit]`, `[Close]` 等）
  - **補助・コンパクト UI (`12.0`)**: ヘッダー内のコンパクトボタン（`[Stash...]`, `[Log]`, `[Abort]`, `[Continue]`, `[Unlock]`）、バッジ内テキスト。
  - **極小記号 (`11.0`)**: 折りたたみトグル矢印（`▼` / `▶`）。
- **余白・スペーシング・コントロール寸法**:
  - **ウィンドウ／パネル外側余白**:
    - 画面全体の外側を `padding(12)` で囲む。
    - 3 層パネル（ヘッダー・中央・フッター）間は `spacing(10)` で配置する（`views::console` 準拠）。
  - **要素間スペーシング**:
    - ヘッダー内行間: `8.0`（`views::console` の上部設定パネルは `6.0`）
    - フッター内行間: `6.0`
    - 横並び要素間: `6.0` 〜 `8.0`
    - アイコン＋テキスト間: `4.0`
  - **標準ボタンパディング**: `padding([5, 12])` 〜 `padding([6, 14])`（フッター確定・閉じるボタン等）。
  - **コンパクトボタンパディング**: `padding([2, 6])` 〜 `padding([3, 8])`（ヘッダー行内アクションボタン等）。
  - **コンパクト単一行入力欄パディング**: `padding([3.0, 6.0])`（`views::TEXT_INPUT_PADDING`、`views::console` / `views::logs` 等）。
  - **リスト行高さ**:
    - `Changes` / `Branch & Tag`: データ行 `24.0` (`ROW_HEIGHT`)、セクション見出し行 `28.0` (`HEADER_ROW_HEIGHT`、本体 `22px` ＋下マージン `6px` 込み)。2 つ目以降のセクション見出しは上マージン `10.0` (`HEADER_TOP_MARGIN`) を加えて合計 `38.0`。
    - その他画面の仮想スクロール・選択リスト: `22.0`。
  - **チェックボックス寸法**: `size(15)` + `text_size(13)`。
  - **複数行メッセージ入力欄**:
    - ダイアログ等: `height(96.0)`（`text_editor` 固定高さ）。
    - `Changes` 画面フッター: タイトル欄（`text_input`）＋ボディ欄（`text_editor`・`height(Length::Fill)`）構成とし、スプリッターによりフッター全体高さを可変とする（初期 `180.0`）。
- **メイン UI 共通ヘッダー 1 行目**:
  - **対象**: Changes / Logs / Branch & Tag / Stash / Console / Built-in Diff / Built-in Merge 等（小モーダル等の子画面は除外）。
  - **配置形式**: `[icon] <画面名> | <path>` の形式で配置する。
  - **区切り**: 区切り線（`horizontal_rule`）は引かず、余白（マージン / `spacing(8)`）で本体領域と区切る。
  - **フォントサイズ・色**:
    - アイコン・画面名: `16.0px`（アイコン色 `rgb(110, 180, 255)`）。
    - 区切り `|` と `<path>`: `14.0px`。


### 0.7. テーマ・カラーパレット仕様 (`theme.rs`)

- **設計方針**:
  - 外部クレートを使用しない。
  - `theme.rs` にセマンティックカラートークン（`ColorKey`）と解決済みテーマ（`ResolvedTheme::{Dark, Light}`）を定義する。
  - `color(theme, key) -> Color` でコンパイル時網羅チェック付きの色解決を行う。
- **3 種テーマ設定 (`ThemePreference`)**:
  - **`System`（既定）**: OS のアプリテーマ設定を自動判定する。
    - Windows は `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize` の `AppsUseLightTheme` を参照する。
    - 値のマッピング: `0` = `Dark`、`1` = `Light`、取得失敗時は `Dark` フォールバック。
  - **`Dark`**: ダークテーマ固定。
  - **`Light`**: ライトテーマ固定。
- **代表カラートークン（Dark / Light 対照）**:

| カテゴリ | `ColorKey` | Dark (`rgb8` / `rgba8`) | Light (`rgb8` / `rgba8`) |
|---|---|---|---|
| テキスト | `TextPrimary` / `TextSecondary` / `TextMuted` | `(234,237,242)` / `(188,193,204)` / `(158,164,176)` | `(26,30,38)` / `(70,77,90)` / `(94,102,114)` |
| サーフェス | `SurfacePanelBg` / `SurfacePanelBorder` | `(28,31,37)` / `(65,68,76)` | `(245,247,250)` / `(208,214,224)` |
| カード・メニュー | `SurfaceCardBg` / `MenuBg` / `MenuHoverBg` | `(36,40,48)` / `(36,40,48)` / `(48,78,120)` | `(255,255,255)` / `(255,255,255)` / `(218,233,252)` |
| 選択・タブ | `RowSelectedBg` / `TabActiveBg` / `TabInactiveBg` | `(34,58,92)` / `(34,58,92)` / `(33,36,44)` | `(216,232,252)` / `(216,232,252)` / `(236,240,246)` |
| ヘッダー | `HeaderIcon` / `BranchCurrent` | `(120,188,255)` / `(130,195,255)` | `(18,95,188)` / `(14,88,185)` |
| バッジ背景 | `BadgeWarningBg` / `BadgeErrorBg` / `BadgeSuccessBg` | `(155,78,0)` / `(160,40,40)` / `(30,115,52)` | `(162,80,0)` / `(175,38,38)` / `(26,118,50)` |
| Git 状態文字 | `GitModified` / `GitAdded` / `GitDeleted` | `(235,195,95)` / `(115,218,138)` / `(255,134,134)` | `(140,88,0)` / `(16,118,38)` / `(178,28,28)` |
| Diff 行 | `DiffAddBg` / `DiffAddText` | `(42,165,72,0.25)` / `(162,244,182)` | `(220,246,226)` / `(10,92,28)` |
| Diff 行 | `DiffDelBg` / `DiffDelText` | `(210,52,52,0.26)` / `(255,172,172)` | `(252,226,226)` / `(138,18,18)` |
| Logs 同期背景 | `LogUnpushedBg` / `LogUnpulledBg` | `DiffAddBg` / `DiffDelBg` と共通 | `DiffAddBg` / `DiffDelBg` と共通 |
| Console | `ConsoleBg` / `ConsoleDefaultText` | `(16,18,22)` / `(218,222,228)` | `(16,18,22)` / `(218,222,228)` |

---

## 1. コンソール付き実行画面 (純粋 GUI パイプ型)

- **基本サイズ**: 初期 `720 x 520` px / 最小 `500 x 360` px
- **配色**:
  - コンソールログ領域は黒背景 `container::Style` を基調として描画する。
  - `fatal:` / `error:` / `warning:` / `hint:` 等の行は、ANSI カラー未付与時も自動で色付け（`rich_text!` の `Span`）を行う。
- **フッター・ボタン制御**:
  - `[Execute]` ボタンは設定フェーズのみ表示し、2 度押しを防止する。
  - 上部パネルのオプションコントロールは、実行中・実行完了後（`Running` / `Finished`）は無効化する。
  - 結果要約（`CHECK` + `Success` / `WARNING` + `Completed with warnings` / `X` + `Failed`）は、背景色付き＋白文字バッジで表示する。
- **スクロール領域**:
  - 上部設定フェーズと最下部ステータスフッターを固定する。
  - 中央ログ領域のみ `scrollable`（新着ログ追従オートスクロール `scrollable::snap_to` 付き）とする。

### 1.1. Clone 実行画面 (設定フェーズ ＋ 実行・確認フェーズ)

```
+-------------------------------------------------+
| CrustGit - Clone                      [_][ ][X] |
+-------------------------------------------------+
| [icon] Clone | <path>                           |
| ----------------------------------------------- |
| URL:    [ https://github.com/user/repo.git    ] |
| ----------------------------------------------- |
| [x] DirName: [ repo                           ] |
| [ ] Branch/Tag: [ main / v1.0.0               ] |
| [ ] Depth:   [ 1      ]                         |
| [ ] --recurse-submodules (サブモジュールもクローン) |
| [ ] --sparse (必要なフォルダだけを取得 / Sparse checkout)|
|-------------------------------------------------|
| > git clone --progress https://... repo         |
| Cloning into 'repo'...                          |
| Receiving objects:  45% (450/1000)              |
| (scrollable)                                    |
|-------------------------------------------------|
| [OK] Success [Configure Sparse] [Copy] [Close]  |
+-------------------------------------------------+
```

### 1.2. Push / Pull / Merge 実行画面 (ディスパッチ・対象固定時の例)

※ `--exec` 指定時は設定エリアをスキップし、即座に実行ログ領域へ遷移する。

```
+-------------------------------------------------+
| CrustGit - Merge                      [_][ ][X] |
+-------------------------------------------------+
| [icon] Merge | <path>                           |
| ----------------------------------------------- |
| Target Ref: [ feature/login          ] (Locked) |
| ----------------------------------------------- |
| [x] --ff-only (履歴を分岐させず直列に取り込む)  |
| [ ] --no-commit (取り込み後、コミットせず確認する)|
| [ ] --squash (相手の変更を1つにまとめて取り込む)  |
|-------------------------------------------------|
| > git merge --ff-only feature/login             |
| Updating a1b2c3d..e4f5g6h                       |
| Fast-forward                                    |
|  src/auth.rs | 24 ++++++++++++++++++++++++      |
|-------------------------------------------------|
| [OK] Success            [Copy Log]       [Close] |
+-------------------------------------------------+
```

### 1.3. Cleanup 実行画面 (設定フェーズ)

```
+-------------------------------------------------+
| CrustGit - Cleanup                    [_][ ][X] |
+-------------------------------------------------+
| [icon] Cleanup | <path>                         |
| ----------------------------------------------------- |
| [! 警告: 削除されたファイルは復元できません]    |
| ----------------------------------------------- |
| (o) 無視ファイルのみ削除 (git clean -fdX)       |
| ( ) 未追跡ファイルをすべて削除 (git clean -fdx) |
| ( ) 全削除 ＋ 変更を完全リセット (checkout HEAD & clean) |
|-------------------------------------------------|
| (実行ログ領域 - scrollable)                     |
|-------------------------------------------------|
| Ready                   [Copy Log]     [Execute] |
+-------------------------------------------------+
```

### 1.4. 初回 Push 実行画面 (リモート未登録時の設定フェーズ)

```
+-------------------------------------------------+
| CrustGit - Push                       [_][ ][X] |
+-------------------------------------------------+
| [icon] Push | <path>                            |
| ----------------------------------------------------- |
| [! リモートリポジトリが登録されていません]      |
| Remote Name: [ origin                         ] |
| Remote URL:  [ https://github.com/u/repo.git  ] |
| [ ] --tags (タグも含めてPushする)               |
|-------------------------------------------------|
| (実行ログ領域 - scrollable)                     |
|-------------------------------------------------|
| Ready                   [Copy Log]     [Execute] |
+-------------------------------------------------+
```

### 1.5. Fetch 実行画面 (設定フェーズ)

- `--prune-tags` は `--prune` の従属オプションとする（`--prune` が ON のときのみ選択可能、`--prune` を OFF にすると自動解除）。
- 実行時、`--prune-tags` を付与する場合は必ず `--prune` を併用する。

```
+-------------------------------------------------+
| CrustGit - Fetch                      [_][ ][X] |
+-------------------------------------------------+
| [icon] Fetch | <path>                           |
| ----------------------------------------------- |
| [ ] --all (すべてのリモートから取得する)        |
| [ ] --prune (リモートで削除済みの追跡参照を掃除する) |
|     [ ] --prune-tags (リモートに存在しないローカルタグを削除する) |
| [ ] --tags (リモートからすべてのタグを取得する) |
| [ ] --recurse-submodules (サブモジュールも取得する) |
|-------------------------------------------------|
| (実行ログ領域 - scrollable)                     |
|-------------------------------------------------|
| Ready                   [Copy Log]     [Execute] |
+-------------------------------------------------+
```

### 1.6. Pull 実行画面 (設定フェーズ)

- `--ff-only`（既定: ON）と `--rebase`（既定: OFF）は排他制御とする。
- `--autostash`（既定: OFF）および `--recurse-submodules`（既定: OFF）は独立して選択できる。
- 未コミット変更時は Stash 推奨バナーを表示し、`--autostash` を ON にすると自動退避・復元およびコンフリクト注意バナーへ切り替える（OFF に戻すと再表示）。
- 未プッシュコミット検知時は `--rebase` 推奨バナーを表示する。
- Pull 実行時にコンフリクトが発生した場合は、下部パネルに `[Changes を開く]` ボタンを表示して競合解決へ誘導する。

```
+-------------------------------------------------+
| CrustGit - Pull                       [_][ ][X] |
+-------------------------------------------------+
| [icon] Pull | <path>                            |
| ----------------------------------------------- |
| [x] --ff-only (履歴を分岐させず直列に取り込む)  |
| [ ] --rebase (自分の変更を最新の上に積み直す)   |
| [ ] --autostash (未コミットの変更を自動で退避・復元する) |
| [ ] --recurse-submodules (サブモジュールも更新する) |
|-------------------------------------------------|
| (実行ログ領域 - scrollable)                     |
|-------------------------------------------------|
| Ready                   [Copy Log]     [Execute] |
+-------------------------------------------------+
```

---

## 2. Changes 画面 (変更一覧・競合解決)

- **基本サイズ**: 初期 `900 x 650` px / 最小 `640 x 450` px
- **スクロール領域・フッター**:
  - 上部ヘッダーと下部アクション領域を固定し、中央ファイルリスト領域全体を 1 つの仮想 `scrollable`（`VirtualList`）とする。
  - 下部アクション領域は、水平スプリッターで高さ調整可能なフッター（初期 `180.0px`）とする。
    - 内部に単一行タイトル `text_input`、残余領域を埋める `Length::Fill` の複数行ボディ `text_editor`、確定ボタン群を配置する。
- **ヘッダー構成**:
  - どのサブフォルダから開いた場合も、常にリポジトリ全体の変更を表示する（サブモジュールフォルダではサブモジュールルート）。
  - **1 行目**: `[icon] Changes | <working_dir>` を表示する。
    - アイコンは `git-branch-changes`（`\u{ec6c}`）を使用する。
    - 読み込み中・処理中は右端に `Loading...` を表示する。
  - **2 行目**:
    - `Branch:` ラベルは通常色のまま、現在ブランチ名のみ青（`rgb(15, 95, 200)`）＋太字で強調する。
    - `GLOBE` アイコン（ホバーで `Upstream: <upstream>` ツールチップ）および差分あり時のみ共通の `[↑ N ↓ M]` バッジ（`ahead_behind_badge` 準拠）を表示する。
    - Detached HEAD 時は `DETACHED HEAD` バッジを表示する。
    - 右端に `[Stash...]` `[Stashes (N)]` `[Log]` `[↻]` を配置する。
  - **3 行目**:
    - 特殊ステータス検知時（`[! MERGING] [Abort] [Continue]`）および `index.lock` 残留検知時（`[! index.lock] [ロック解除]`）のみ表示し、通常時は行ごと非表示にする。
    - `[Abort]` 押下時は誤操作防止のため確認モーダルを表示する。
  - **4 行目**:
    - フィルタ入力欄（プレースホルダー `Filter files...` / `ファイルを絞り込み...`、`Filter:` ラベルなし、クリア用 `x` ボタン付き）を幅いっぱいに配置する。
  - **5 行目（タブバー）**:
    - `views::branch_tag` と同様のスタイル（`TabActiveBg` / `TabActiveBorder` / `TabInactiveBg` / `TabHoverBg`、`spacing(6)`）でタブバーを配置する。各件数はフィルタ後の表示件数に連動する。
    - 1. `Unmerged (N)`: コンフリクト（`unmerged`）が 1 件以上存在するときのみ左端に表示し、発生時に自動でこのタブへ切り替える（コンフリクト解消で 0 件になった場合は自動で `Staged/Unstaged` タブへ戻る）。アイコンは `GIT_BRANCH_CONFLICTS`。
    - 2. `Staged/Unstaged (N)`: 常時表示（既定アクティブ）。件数は Staged＋Unstaged の合計。アイコンは `GIT_BRANCH_STAGED_CHANGES`。
    - 3. `Ignored (-)` / `Ignored (...)` / `Ignored (N)`: 常時表示。未取得時は `Ignored (-)`、初回選択時の読み込み中は `Ignored (...)` を表示する。初回選択時に `ignored_loaded = true` として `--ignored` 付きスナップショットを遅延取得し、取得完了後は `ignored_fetched = true` となって `Ignored (N)` 表記となる。アイコンは `DIFF_IGNORED`。
- **セクション見出し・リスト行**:
  - リストコンテナ全体を `SurfacePanelBg` ＋ `1px` 枠線（`SurfacePanelBorder`、角丸 `4.0px`）で囲む。
  - タブごとの一覧構成:
    - **`Unmerged` タブ**: 折りたたみ見出し行を持たず、`Unmerged` ファイルを直接一覧表示する。
    - **`Staged/Unstaged` タブ**: `Staged Changes` / `Unstaged Changes` の 2 セクション（折りたたみヘッダー＋ファイル行）を表示する。
      - 見出しスタイルは帯なし・色強調なし・下線なしの `▼` / `▶` 折りたたみトグル＋ `TextPrimary` Bold (`13.0`) 見出し（高さ `22.0px`）＋下マージン `6px`（先頭見出し行高さ `28.0px`、2 つ目以降のセクション見出しは上マージン `10px` を加えて `38.0px`）で統一する。
      - 右端に枠なしフラットボタン（`[-]` / `[+]`）を配置する。
    - **`Ignored` タブ**: 折りたたみ見出し行を持たず、`Ignored` ファイルを直接一覧表示する。コミット対象外のためフッター（コミットメッセージ入力欄・コミットボタン群）を非表示とし、一覧領域を広く表示する。
  - タブごとにスクロール位置を保持・復元し、タブ切替時に選択状態およびコンテキストメニューをクリアする。
  - **リスト行描画**:
    - 全行 Full-Width 描画（行高さ `24.0px`、余白クリックで選択解除）とする。
    - 背景色の優先順位: 「選択中 (`RowSelectedBg`) ＞ ホバー (`TableRowHoverBg`) ＞ 偶数インデックス行 (`TableRowAltBg`) ＞ 奇数インデックス行 (`Transparent`)」。
    - 行内のテキスト要素は `13.0` に統一する。
    - 固定幅（`28.0px`）ステータスコードに続けて、左から連続した相対パス表示を行う。
      - 親ディレクトリ部分は `TextMuted`、ファイル名部分は `TextPrimary` とする。
      - ウィンドウ幅を超える場合は、ファイル名を優先して残し親ディレクトリ部分を中央省略する。
    - 相対パスの右側に、リネーム元 `[← old_path]`（`TextMuted`）＋ Submodule 補足（`GitRenamed`）を並べる。
    - 各リストはパス名昇順で自動ソートする。
    - 全セクションを単一の仮想スクロール（`VirtualList`）で描画する。
  - **Submodule 行**:
    - `[Submodule: a1b2c3d → e4f5g6h]` を添える。
    - ダブルクリック／`Diff` 時は、ツール設定に関わらず `--internal-submodule-diff` を起動する。
  - **フィルタ動作**:
    - `Filter:` 入力中は `path` およびリネーム元パス（`orig_path`）を大文字・小文字非区別で部分一致照合する。
    - 見出しを `表示件数 / 全件数` 表記とし、一括 `[+]` / `[-]` ボタンを非活性化する。
    - フィルタ変更・クリア時は選択状態をクリアする。
  - **空状態・各種ボタンの活性制御**:
    - 変更 0 件時は「変更はありません」を表示し、`[Commit]` / `[Commit & Push]` を無効化する。
    - コミットメッセージ未入力時および `REBASING` 中も同様に `[Commit]` / `[Commit & Push]` を無効化する（`REBASING` 中はヘッダーの `[Continue]` ボタンを使用する）。
    - 特殊ステータス中（`MERGING` / `REBASING` / `CHERRY-PICKING` / `REVERTING`）は、誤操作防止のため `[ ] Amend`（自動 OFF）および `[ ] New Branch` を非活性化する。
  - **バイナリファイルの Diff / Merge ガード**:
    - 内蔵ビューア（`BuiltIn`）選択時のみ、バイナリファイルの Diff / Merge 起動をスキップする。
    - ダブルクリック時はバイナリ非対応ダイアログを表示する。
    - 外部ツール選択時はそのまま外部ツールへ渡す。
- **デフォルトメッセージ自動読込・ディスパッチ**:
  - **読込優先順位**: `MERGE_MSG` 等 ＞ `SQUASH_MSG` ＞ `commit.template`
    - 特殊ステータス時は `<git_dir>/MERGE_MSG`（Rebase 時は `rebase-merge/message` / `rebase-apply/final-commit`）を読み込む。
      - マージ中は 1 行目に ` into <current_branch>` を自動補完する。
      - `# Conflicts:` ブロックは `#` を除去せず `#` 付きコメントアウト形式のまま保持する（Merge 以外の特殊状態にも共通適用）。
    - 通常状態時は `.git/SQUASH_MSG` が存在すれば同様に読み込む。
    - それも存在しない場合に限り、`git config commit.template` のテンプレートファイルを読み込む。
  - **メッセージ分割・結合仕様**:
    - `Amend` ON 時（空欄時）や履歴選択、デフォルトメッセージ読込時は、まずタイトル・ボディをクリアしたうえで以下のように分割して反映する。
      - 1 行目をタイトル欄へ反映する。
      - 2 行目が空行なら 3 行目以降を、2 行目が非空なら 2 行目以降をボディ欄へ反映する。
    - コミット実行時は、タイトル＋空行（`\n\n`）＋ボディへ結合して Git に渡す。
    - `Commit` / `Commit & Push` 完了後はタイトル・ボディをクリアする。
    - `Amend` ON 時にすでにタイトルまたはボディに入力がある場合は、確認モーダル（「メッセージを上書きしますか？ / Yes・No」）を表示し、`Yes` 選択時のみ直前コミットメッセージで上書きする。
  - **Commit & Push / 履歴**:
    - `[Commit & Push]` はコミット完了後に `crustgit.exe push <working_dir> --exec` を自動起動する。
    - フッター最下段左端の `[メッセージ履歴]`（`[Message History]`）アイコンボタンから直近 20 件のコミットメッセージ履歴モーダルを開き、選択してタイトル／ボディ入力欄を上書きできる。

```text
（通常時のヘッダー構成）
+-----------------------------------------------------------------+
| CrustGit - Changes                                    [_][ ][X] |
+-----------------------------------------------------------------+
| [icon] Changes | <working_dir>                                  |
| Branch: main (GLOBE) [↑ 2 ↓ 1]  [Stash...] [Stashes (2)] [Log] [↻] |
| [ Filter files...                                         ] [x] |
| [ Staged/Unstaged (5) ] [ Ignored (-) ]                         |

（特殊ステータス・index.lock 検知時の全体構成 - Staged/Unstaged タブ）
+-----------------------------------------------------------------+
| CrustGit - Changes                                    [_][ ][X] |
+-----------------------------------------------------------------+
| [icon] Changes | <working_dir>                                  |
| Branch: main (GLOBE) [↑ 2 ↓ 1]  [Stash...] [Stashes (2)] [Log] [↻] |
| Status: [! MERGING] [Abort] [Continue] [! index.lock] [Unlock]  |
| [ Filter files...                                         ] [x] |
| [ Unmerged (1) ] [ Staged/Unstaged (5) ] [ Ignored (1) ]        |
| ▼ Staged Changes (2)                                       [-] |
|   M   src/main.rs                                               |
|   R   src/utils_v2.rs  [← src/utils.rs]                        |
| ▼ Unstaged Changes (3)                                     [+] |
|   M   src/main.rs                                               |
|   M   libs/core  [Submodule: a1b2c3d → e4f5g6h]                |
|   ??  notes.txt                                                 |
| +-------------------------------------------------------------+ |
| | Commit title... (ウォーターマーク)                          | |
| | Merge branch 'feature/login' into main                      | |
| +-------------------------------------------------------------+ |
| | (Commit message... (ウォーターマーク))                      | |
| | # Conflicts:                                                | |
| | #   src/config.rs                                           | |
| +-------------------------------------------------------------+ |
| [Message History] | [ ] Amend  [ ] New Branch: [   ]   [Commit] [Commit & Push] |
+-----------------------------------------------------------------+

（Unmerged タブ画面）
| [ Unmerged (1) ] [ Staged/Unstaged (5) ] [ Ignored (1) ]        |
|   UU  src/config.rs                                             |

（Ignored タブ画面 ※フッター非表示）
| [ Unmerged (1) ] [ Staged/Unstaged (5) ] [ Ignored (1) ]        |
|   !!  target/                                                   |
```

---

## 3. Logs 画面 (履歴・検索機能)

- **基本サイズ**: 初期 `800 x 660` px / 最小 `780 x 460` px
- **3 ペイン構成とサイズ調整**:
  - 上部検索コントロールを固定し、中央に以下の 3 ペインを配置する。
    1. コミット一覧（初期 `190px`）
    2. 詳細プレビュー（初期 `145px`）
    3. 変更ファイル一覧（残余高さ `Length::Fill`）
  - 各ペインは独立した縦スクロール（`scrollable`）を持つ。
  - ペイン境界にドラッグ可能な水平セパレータ（`mouse_area` + `Interaction::ResizingVertically`）を配置する。
- **ヘッダー・ステータス・基本挙動**:
  - ヘッダーに基準フォルダ（`Folder: <anchor_path>`）を表示する。
  - `Branch:` ラベルは通常色のまま、現在ブランチ名のみ青（`rgb(15, 95, 200)`）＋太字で強調する（Detached HEAD 時は背景色＋白文字バッジ）。
  - 現在ブランチに上流追跡ブランチが設定されている場合は、ブランチ名の直後に追跡アイコン（`GLOBE`）を表示する（ホバーで `Upstream: <upstream>` ツールチップ）。差分あり時は共通の `[↑ N ↓ M]` バッジを表示する。
  - 通常時は `Status: Normal` を表示しない。
  - 特殊ステータス時のみ警告バッジを描画し、変更操作（`Reset`, `Revert`, `Cherry-pick`, `Edit Message`, `復元`）を一括ロックする。
  - ロード中は中央にローディング表示、0 件時は「該当するコミットが見つかりません」を表示する。
  - 重い非同期操作中（Logs の各種操作や Changes の `Create Stash` を含む）は待機オーバーレイを表示し、ウィンドウ終了をブロックする。
- **検索・日付フィルタ・追加読み込み**:
  - 検索種別プルダウンは `Message` / `Author` / `Hash` / `Path`（既定: `Message`）で構成し、`Message` / `Author` は固定文字列部分一致（大文字・小文字無視）、`Hash` は前方一致、`Path` は Windows 準拠ワイルドカード（`*` / `?`、大文字・小文字無視、`\`・`/` 両対応、未指定時は部分一致）で検索する。
    - `Path` 検索選択時は、検索バー右端の `ⓘ` アイコンのツールチップでワイルドカード・検索仕様を確認できる。
  - 初期表示・条件リセット時は日付未指定（空欄＝期間制限なし）＋初期上限 `1000` 件（`-n 1000`）で取得する（取得結果の日付を `Date` 欄へ自動設定しない）。
  - `Date:` 欄は ReadOnly 表示枠とし、右横の `[CAL]` ボタンで開く日付範囲選択ダイアログ（開始日・終了日を指定して `[Apply]`）からのみ設定可能とする。
    - `[x]`（クリア）ボタン押下で日付絞り込みを解除する。
    - 日付範囲選択ダイアログは背景（画面外）クリックでは閉じず、`[Cancel]` ボタンまたは `Esc` キーで閉じる。
  - コミット一覧テーブルの上部（ヘッダー行）に、取得済みコミットの範囲と件数（`yyyy/MM/dd HH:mm:ss ~ yyyy/MM/dd HH:mm:ss (N 件)`）を ReadOnly 表示する。
  - 取得件数が上限（`1000` 件単位）に達している場合のみ、同サマリー行の右端に `[さらに読み込む (+1000件)]` ボタンを配置する。
    - `[さらに読み込む (+1000件)]` 実行時は、選択していたコミットとスクロール位置を維持する。
    - 検索・Target 等の条件変更時は、上限を `1000` へリセットする。
- **コミット一覧テーブル**:
  - 4 カラム（`Date`（`yyyy/MM/dd HH:mm:ss`） / `Hash` / `Author` / `Message`）すべてヘッダードラッグで幅調整可能とする。
  - `origin/HEAD` は除外する。対象ブランチ固有の追跡リモートを解決し、双方を起点に取得する。
  - **`Hash` カラム**:
    - セル背景を未 Push＝薄い青、未 Pull / 分岐＝薄い赤で塗り分ける。
    - 短縮ハッシュは等幅フォント（Windows は `Cascadia Mono`、未導入時は `Consolas` へフォールバック）で表示する（全画面のハッシュ表示にも同様に等幅フォントを適用）。
    - ハッシュの前に、第 1 親本線（`git rev-list --first-parent`）か否か・マージコミットか否かに応じた 4 種のコミットタイプ記号を表示する。
      - 本流通常: `circle-large-filled` (`COMMIT_MAINLINE`)
      - 本流マージ: `circle-large` (`COMMIT_MERGE_MAINLINE`)
      - 本線外通常: `circle-filled` (`COMMIT_MERGED`)
      - 本線外マージ: `circle` (`COMMIT_MERGE_MERGED`)
    - 全体の構成は `[アイコン] ハッシュ [PIN / GLOBE / TAG]`（各最大 1 つ詰め、Codicons）とし、ホバーで詳細を表示する。
- **詳細プレビューペイン**:
  - 単一選択時はタグ名・リモート名を省略なしで列挙する。
  - マージコミット時は `Merged Commits (N)` も列挙する。
  - 複数選択時は `N commits selected` を表示する。
- **右クリック操作・特殊表示モード**:
  - 右クリックから以下を実行できる。
    - `Show surrounding commits`（前後 50 件）
    - マージ時: `Show merged commits`（マージ内子コミット一覧）
    - 親コミット移動:
      - 通常: `Move to Parent (<hash>)`
      - マージ: `Move to Mainline Parent (<hash>)` / `Move to Merged Parent (<hash>)`
      - 一覧内に無い場合は `Show surrounding commits` へフォールバックする。
  - 特殊表示モード中は、`Target`・`スコープ外も表示`・`Search`・`Date` の各検索条件コントロールを操作不可（ロック）とする。
  - ヘッダー右上の `絞り込み解除`（英語: `Exit Focused View`）押下時は、突入前に退避した検索条件・取得上限・選択コミット・スクロール位置を復元する。
    - 元のコミットが履歴から消えて見つからない場合のみ、先頭選択・スクロール先頭へフォールバックする。
- **変更ファイル一覧**:
  - ファイル一覧の取得中（ロード中）は、コミット一覧と同様に中央へローディング表示（`Loading files...`）を重ね、ファイル一覧・フィルタ・オプションの操作をブロックする。
  - 初期状態はパス名の昇順（大文字・小文字を区別しない比較を優先）で表示する。
  - `File` / `Directory` ヘッダークリックでソートを切り替えられる（昇順 → 降順 → 解除）。
    - フィルタ・Shift 範囲選択は表示順に従って動作する。
  - リネームは `name_dst [← name_src]` で表記する。
  - バイナリは `Binary` 表記とし、内蔵ビューア選択時のみ Diff を抑止する。
    - ダブルクリック時はバイナリ非対応の `Notice` ダイアログを表示する。
    - 外部ツール選択時は起動可とする。
  - **上部コントロール**:
    - `Filter:` パス名フィルタ入力欄（クリア用 `x` ボタン付き）を配置し、`path` およびリネーム元パス（`old_path`）に対する大文字・小文字を区別しない部分一致で絞り込む（変更時は選択クリア・スクロールリセット）。
    - `Filter:` 入力欄および `x` ボタンの直後には、現在の比較対象ハッシュ範囲を示す READONLY 表示 `[<hash> ~ <hash>]`（等幅フォント）を常時配置する。
      - 選択あり時: `[parent7 ~ hash7]` / `[(Empty) ~ hash7]` / `[oldest7 ~ newest7]` 等。
      - 未選択時: `[- ~ -]`。
    - **マージコミット単一選択時のみ**: `[ ] マージ時の手動修正のみ表示`（既定: OFF、別コミット選択・複数選択切替時は自動 OFF リセット）を表示する。
      - OFF 時: 第 1 親（`^1`）との全変更ファイルを表示する。
      - ON 時: `git show --remerge-diff` による自動マージ結果とマージ結果 `<hash>` に差分がある手動修正・コンフリクト解消ファイルのみに絞り込む。
      - 0 件時は「マージ時の手動修正はありません（自動マージのみ）」を表示する。
      - Diff ビューア起動時は、内蔵・外部ツールともに `git show --remerge-diff` により自動マージ結果 vs `<hash>` を表示する。
    - **複数コミット選択時のみ**: 同じ位置に `[ ] 直前のコミットからの差分も含める`（英語: `Include diff from previous commit`、既定: OFF、ツールチップ付き）を表示する。
      - OFF 時: 純粋な 2 点間（`<oldest> → <newest>`）を比較する。
      - ON 時: 最古選択コミットの第 1 親（`<oldest>^1 → <newest>`、初回コミット時は空ツリー）を比較基準とする。

```text
+------------------------------------------------------------------------+
| CrustGit - Logs                                              [_][ ][X] |
+------------------------------------------------------------------------+
| [icon] Logs | <path>                                                   |
| Branch: main (GLOBE) [↑ 2]                                       [↻] |
| Target: [ main v ]  [ ] スコープ外も表示                               |
| Search: [ Message v ] [      ][x]  [ 2026-11-04 ~ 2026-11-18 ] [CAL][x]|
+------------------------------------------------------------------------+
| 2026/11/15 10:20:30 ~ 2026/11/18 14:30:12 (4 件)       [さらに読み込む]|
| Date                | Hash          | Author | Message                 |
|---------------------+---------------+--------+-------------------------|
| 2026/11/18 14:30:12 | ● e4f5g6h [P] | Taro   | feat: auth UI          |
| 2026/11/18 12:15:00 | ○ c7d8e9f [G] | Taro   | Merge branch wip       |
| 2026/11/17 09:15:40 | ● a1b2c3d [T] | Taro   | fix: lock bug          |
| 2026/11/15 10:20:30 | ● 9f8e7d6     | Hanako | init project           |
+==================== (Drag Splitter) ===================================+
| Hash: e4f5g6h7890abcdef1234567890abcdef1234 (2026/11/18 14:30:12)      |
| Author: Taro Yamada <taro@example.com>                                 |
| Tags: [TAG] v1.1.0                                                     |
| feat: auth UI (Independent scrollable)                                 |
+==================== (Drag Splitter) ===================================+
| Filter: [              ] [x] [c7d8e9f ~ e4f5g6h] [ ] マージ時の手動修正のみ|
| St | File          | Directory  (Fill)     | Changes                   |
|----+---------------+-----------------------+---------------------------|
| M  | main.rs       | src/                  | +45 / -12                 |
| A  | askpass.rs    | src/ui/               | +88 / -0                  |
+------------------------------------------------------------------------+
```

Select Date Range画面
```text
+-------------------------------------------------+
| Select Date Range                               |
| From: [ yyyy/MM/dd ] [CAL] [x]                  |
| To:   [ yyyy/MM/dd ] [CAL] [x]                  |
|                                [Apply] [Cancel] |
+-------------------------------------------------+
```

---

## 4. Branch / Tag 画面

- **基本サイズ**: 初期 `640 x 480` px / 最小 `600 x 420` px
- **タブ構成・スクロール領域**:
  - **上部固定ヘッダー**:
    - `[icon] Branch / Tag | <path>`
    - 検索バー（`Filter branches / tags...`、クリア用 `x` ボタン付き）
    - `[Fetch]` ボタン、`[↻]`（Refresh）ボタン
    - 状態バナー（特殊状態時・Detached HEAD 時・Single-branch クローン時のみ）
    - タブ切り替えバー（`Branches (N)` / `Tags (N)`、各件数はフィルタ後の表示件数に連動）
  - **中央可変領域**:
    - `SurfacePanelBg` ＋ `1px` 枠線（`SurfacePanelBorder`、角丸 `4.0px`）で囲まれた単一の仮想 `scrollable`（`VirtualList`、データ行 `ROW_HEIGHT = 24.0` / 先頭見出し行 `HEADER_ROW_HEIGHT = 28.0` / 2 つ目の見出し行 `HEADER_ROW_HEIGHT + HEADER_TOP_MARGIN = 38.0`）。
    - 該当 0 件時は `"No matching items."` を中央表示し、余白クリックで選択を解除する。
    - **Branches タブ**: `Local Branches (N)` および `Remote Branches (N)` の折りたたみ可能なセクションヘッダー＋リストを表示する。
      - セクションヘッダーは帯なし・色強調なし・下線なしの `▼` / `▶` ＋ `TextPrimary` Bold `13.0`（高さ `22.0px`）＋下マージン `6px`（2 つ目の見出し `Remote Branches` はさらに上マージン `10px`）とする。
    - **Tags タブ**: `Tags` 一覧のみを仮想リストで表示する。
  - **下部固定フッター**:
    - 独立ウィンドウのため `[Close]` ボタンは配置しない。
    - ステータス表示（ロード中は `Loading...`、通常時は `Local: N / Remote: M` または `Tags: N`）のみを左寄せで配置する。
- **参照情報・日時フォーマット**:
  - **行描画**:
    - 各行 Full-Width 描画（クリックで選択、右クリックでコンテキストメニュー表示、行内の個別アクションボタンは配置しない）。
    - 背景色の優先順位: 「選択中 (`RowSelectedBg`) ＞ ホバー (`TableRowHoverBg`) ＞ 偶数インデックス行 (`TableRowAltBg`) ＞ 奇数インデックス行 (`Transparent`)」。
    - 行内テキストは `13.0` に統一する。
    - 長い参照名は中央省略（`head...tail`）で表示する。
  - **現在ブランチ・日時**:
    - 現在ブランチは `CHECK` アイコン＋青系強調色で表示する。
    - 右端に短縮ハッシュとコミット日時（`yyyy/MM/dd HH:mm:ss`、固定幅 `155.0px` 右寄せで全行の縦ラインを揃える）を表示する。
  - **Local Branch 追跡表示**:
    - 追跡中: `GLOBE` アイコン（ホバーで `Upstream: <upstream>` ツールチップ）および `[↑ N ↓ M]` バッジ（差分あり時のみ）。
    - 追跡先削除済み: `[remote deleted]` バッジ（アンバー系）。
    - 未追跡: 非表示。
  - **Tag 行**:
    - リモートに存在しないローカル限定タグには `[local only]` バッジ（ニュートラル系）を表示する（`git ls-remote --tags` でバックグラウンド判定）。
    - 注釈付きタグはデリファレンス先（`*`）の対象コミットのハッシュ・日時を表示する。
    - タグ名横の `INFO` アイコンホバー時のツールチップに注釈内容（Tagger・日時・メッセージ）を表示する。
- **操作・状態ガード**:
  - ダブルクリックによる `Switch` は行わず、右クリックメニューへ統一する。
  - 通常時（非特殊状態・非 Detached HEAD）はステータス行を省略する。
  - **特殊状態時（`MERGING` / `REBASING` / `CHERRY-PICKING` / `REVERTING`）**:
    - 警告バッジ、`[Open Changes]`、ロック案内文言を表示する。
    - 右クリックメニュー上部にロック通知を表示し、全項目を非活性化する（`[Fetch]` も非活性）。
  - **Detached HEAD 時**:
    - Codicons `WARNING` アイコン付き `Detached HEAD (<short_hash>)` と `[Create branch here...]` を表示する。
    - `Merge into ...` は非活性とする。
  - **Single-branch クローン時（`remote.<remote>.fetch` が `refs/heads/*` を含まず個別ブランチ／タグのみの場合）**:
    - 特殊状態・Detached HEAD バナーとは独立して併設し、Codicons `INFO` アイコン付き `Single-branch (<remote>)` バッジ（ホバー `tooltip` で「指定ブランチのみ取得設定のため他ブランチは非表示」の補足を表示）と `[Fetch all branches]` ボタンを配置する。
    - `[Fetch all branches]` 押下時は確認モーダル承認後に `git config --replace-all remote.<remote>.fetch "+refs/heads/*:refs/remotes/<remote>/*"` を実行し、続けてコンソール画面で `fetch --exec` を起動する。
- **大量データ対策・仮想スクロール**:
  - 件数制限なしで全件を軽快にスクロール閲覧できる。
  - 検索入力時は、ブランチ名・タグ名を対象にメモリ上の全件からインクリメンタル検索する（フィルタ結果をキャッシュしてスクロール時の再計算を回避）。

```
+------------------------------------------------------------+
| CrustGit - Branch / Tag                          [_][ ][X] |
+------------------------------------------------------------+
| [icon] Branch / Tag | <path>                               |
| [Filter branches / tags...        ] [x] [Fetch] [↻]        |
| (※特殊状態時のみ: [! MERGING] [Open Changes] 操作ロック)   |
| (※Detached時のみ: [! Detached HEAD (e4f5g6h)] [Create branch here...]) |
| (※single-branch時のみ: [! Single-branch (origin)] [Fetch all branches]) |
| [ Branches (131) ]  [ Tags (340) ]                         |
+------------------------------------------------------------+
| ▼ Local Branches (3)                                       |
|   [CHECK] main [G] [↑ 2 ↓ 1]  e4f5g6h 2026/11/18 14:30:12  |
|     feature/login [G]         a1b2c3d 2026/11/17 09:15:40  |
|     feature/wip               9f8e7d6 2026/11/16 18:05:03  |
| ▼ Remote Branches (128)                                    |
|   [G] origin/main             c0ffee1 2026/11/16 12:00:00  |
|   [G] origin/develop          bada552 2026/11/15 10:20:30  |
+------------------------------------------------------------+
| Local: 3 / Remote: 128                                     |
+------------------------------------------------------------+
```

- **右クリックメニュー**:
  - **Local Branch**:
    - `Switch`
    - `Create new branch...`
    - `Pull...`（現在ブランチかつ追跡あり時のみ）
    - `Fast-forward pull`（非現在・追跡あり・`ahead == 0 && behind >= 1` 時のみ）
    - `Push...`（現在ブランチ、未追跡、または `[remote deleted]` 時のみ。非カレント時は `--target refs/heads/<branch>` でディスパッチし、`-u` 既定 ON）
    - `Merge into '<current>'`
    - `Log`（`--target <branch>` で Logs 画面を起動）
    - `Copy Name`（特殊状態ロック中も有効）
    - `Copy Commit Info`（特殊状態ロック中も有効。押下時に `git log -1` を非同期実行してコミット詳細をコピー）
    - `Rename`（`main`・`master` 以外かつ未追跡または `[remote deleted]` 時のみ）
    - `Delete`（非現在ブランチ時のみ、未マージ時は 2 段階強制削除確認）
  - **Remote Branch**:
    - `Switch (Create local track)`
    - `Create local branch`（切替なし、同名・同追跡のローカル未存在時のみ）
    - `Create new branch...`
    - `Merge into '<current>'`
    - `Log`（`--target <remote>/<branch>` で Logs 画面を起動）
    - `Copy Name`（特殊状態ロック中も有効）
    - `Copy Commit Info`（特殊状態ロック中も有効。押下時に `git log -1` を非同期実行してコミット詳細をコピー）
    - `Delete`（`*/HEAD`・`*/main`・`*/master`・`init.defaultBranch`・`refs/remotes/*/HEAD` の指す保護ブランチは非活性）
  - **Tag**:
    - `Create new branch...`
    - `Switch (Detached HEAD)`
    - `Push to remote`（未プッシュタグ時のみ活性）
    - `Copy Name`（特殊状態ロック中も有効）
    - `Copy Commit Info`（特殊状態ロック中も有効。押下時に `git log -1` を非同期実行してコミット詳細をコピー）
    - `Delete`（リモート存在かつプッシュ済み時は確認ダイアログに「リモートからも削除する」チェック付き）

---

## 5. Settings / About / 認証ダイアログ

### 5.1. Settings 画面

- **基本サイズ**: 初期 `500 x 380` px
- **挙動仕様**: 以下の設定を保存する。
  - **言語設定**: `日本語` / `English`（初回は OS 言語自動判定）。
  - **テーマ設定**: `System` / `Dark` / `Light`（既定 `System`）。
  - **Diff / Merge ツール設定**: VS Code / WinMerge は自動検出し、未検出時は `radio` ウィジェットを無効化する。

```
+-------------------------------------------------------+
| CrustGit - Settings                         [_][ ][X] |
+-------------------------------------------------------+
| [icon] Settings                                       |
| ----------------------------------------------------- |
| Language:  (o) 日本語   ( ) English                   |
| Theme:     (o) System   ( ) Dark      ( ) Light       |
| ----------------------------------------------------- |
| Diff / Merge Tool:                                    |
| (o) Built-in (内蔵簡易ビューア)                       |
| ( ) VS Code   [Detected: C:\Users\...\Code.exe]       |
| ( ) WinMerge  [Not Detected]                          |
|                                                       |
|                                        [Save] [Cancel]|
+-------------------------------------------------------+
```

### 5.2. About 画面

- **基本サイズ**: 初期 `460 x 260` px
- **挙動仕様**: 画面左上にアプリアイコン（`64 x 64` px）を表示する。

```
+-------------------------------------------------------+
| CrustGit - About                            [_][ ][X] |
+-------------------------------------------------------+
| +-+ CrustGit v0.10.0                                  |
| +-+ Lightweight Windows Shell Extension Git Wrapper   |
|                                                       |
| System Git: git version 2.47.0.windows.1              |
|                                                       |
|                           [Open Log Folder]   [Close] |
+-------------------------------------------------------+
```

### 5.3. Askpass 認証ダイアログ (`CRUSTGIT_ASKPASS=1`)

- **基本サイズ**: 初期 `440 x 160` px（サイズ固定、`text_input::secure(true)`）

```
+---------------------------------------------+
| Authentication Required                 [X] |
+---------------------------------------------+
| Password for 'https://user@example.com':    |
| [ *************************************** ] |
|                                             |
|                     [Authenticate] [Cancel] |
+---------------------------------------------+
```

---

## 6. 共通サブダイアログ・Stash モーダル群

### 6.1. Create Tag ダイアログ (Logs 画面より起動)

- **基本サイズ**: 初期 `440 x 210` px（サイズ固定）
- **挙動仕様**: リモート未登録時（`resolve_default_remote()` が `None`）は `[ ] Create & Push to remote` を非活性化する。

```
+---------------------------------------------+
| Create Tag (e4f5g6h)                    [X] |
+---------------------------------------------+
| Tag Name: [ v1.2.1                        ] |
| Message:  [ Release v1.2.1 (Optional)     ] |
| [ ] Create & Push to remote                 |
|                                             |
|                             [Create] [Cancel] |
+---------------------------------------------+
```

### 6.2. Create New Branch ダイアログ (Branch / Tag・Logs 画面より起動)

- **基本サイズ**: 初期 `440 x 220` px（サイズ固定）
- **挙動仕様**:
  - `Base: <branch or hash>` の `INFO` アイコン（および行ラベル）ホバー時に、派生元コミットのツールチップを表示する。
    - 表示内容: Author / ハッシュ / 日時 `yyyy/MM/dd HH:mm:ss` / コミットメッセージ 1 行目（長文省略）。
  - Branch / Tag 画面から起動し、派生元ローカルブランチに未 Pull（`Behind >= 1`）がある場合のみ、遅れ警告バッジとリモート最新起点チェックボックス（既定 ON）を表示する。

```
+---------------------------------------------+
| Create New Branch                       [X] |
+---------------------------------------------+
| Base: main [i]                              |
| Branch Name: [ feature/new-task           ] |
| [x] 作成後に切り替える (Switch)             |
| [! 派生元 'main' はリモートより 3 件遅れています] |
| [x] リモート (origin/main) の最新状態から作成 |
|                                             |
|                             [Create] [Cancel] |
+---------------------------------------------+
```

### 6.3. 単一行入力ダイアログ (Rename)

- **基本サイズ**: 初期 `440 x 140` px（サイズ固定）

```
+---------------------------------------------+
| Rename Branch                           [X] |
+---------------------------------------------+
| New Name: [ feature/login-v2              ] |
|                                             |
|                           [Rename] [Cancel] |
+---------------------------------------------+
```

### 6.4. 軽量アクション失敗時エラーダイアログ / 削除確認ダイアログ

- **基本サイズ**: 初期 `480 x 220` px / 最小 `400 x 180` px（エラー文面は `scrollable` 内表示）
- **補足**:
  - ローカルブランチ削除（`git branch -d`）が未マージ失敗した場合は、2 段階確認ダイアログ（`[Force Delete (-D)]` / `[Cancel]`）を表示する。
  - Logs 画面で複数タグ付与コミットの `Delete Tag` 実行時は、画面内モーダル（初期 `400 x 220` px）で削除対象タグを選択させる。

```
+---------------------------------------------+
| Operation Failed                        [X] |
+---------------------------------------------+
| error: The branch 'feature/x' is not fully  |
| merged. If you are sure you want to delete  |
| it, run 'git branch -D feature/x'.          |
| (scrollable)                                |
|                      [Copy Error]  [Close] |
+---------------------------------------------+
```

### 6.5. Create Stash モーダル (Changes 画面 `[Stash...]` より起動)

- **基本サイズ**: 初期 `440 x 210` px（サイズ固定）
- **挙動仕様**: メッセージ空欄時は Git 標準の `WIP on <branch>: <hash> <msg>` で作成する。

```
+---------------------------------------------+
| Create Stash                            [X] |
+---------------------------------------------+
| Message: [ WIP: auth refactor (Optional)  ] |
| [ ] -u (Include untracked files)            |
| [ ] --keep-index (Keep staged changes)      |
|                                             |
|                            [Stash] [Cancel] |
+---------------------------------------------+
```

### 6.6. Edit Message モーダル (Logs 画面より起動)

- **基本サイズ**: 初期 `520 x 300` px / 最小 `400 x 240` px
- **挙動仕様**:
  - 元のフルメッセージを初期表示する。
  - 空または空白のみの場合は `[Save]` を非活性化する。
  - `[Save]` 押下時、一時ファイルへ書き出し、対象に応じて以下を実行する。
    - `HEAD`: `git commit --amend --only -F <tmp_msg>`
    - 過去コミット: `CRUSTGIT_EDIT_MSG_FILE=<tmp_msg>` ＋自動 `reword` リベース
  - 対象コミットの Author が現在の `git config user.email`（未設定時は `user.name`）と不一致の場合は、モーダル上部にアンバー背景（`Color::from_rgb8(150, 75, 0)`）＋白文字の注意バッジを表示する。

```
+-------------------------------------------------------+
| Edit Message (e4f5g6h)                            [X] |
+-------------------------------------------------------+
| [! Author (Other User <other@ex.com>) != current user]|
| +---------------------------------------------------+ |
| | feat: auth UI                                     | |
| |                                                   | |
| | - Added login dialog and askpass handler          | |
| +---------------------------------------------------+ |
|                                       [Save] [Cancel] |
+-------------------------------------------------------+
```

### 6.7. Stash Manager 画面 (Changes 画面 `[Stashes (N)]` より独立ウィンドウ起動)

- **基本サイズ**: 初期 `780 x 520` px / 最小 `520 x 360` px
  - 別プロセス独立ウィンドウとして起動し、終了時・フォーカス復帰時に Changes 画面を自動リフレッシュする。
- **スクロール領域・ボタン配置**:
  - 上部共通ヘッダー（`[icon] Stash | <path>`、右端に `[Clear All] [Refresh]`）を固定する。
  - 中央を上下 2 ペイン（上: Stash 一覧 `45%` / 下: 変更ファイル一覧 `55%`）で個別 `scrollable` させる。
  - 独立ウィンドウのため `[Close]` ボタンおよび `[Diff]` ボタンは配置しない。
  - `Apply` / `Pop` / `Create branch...` / `Drop` は Stash 行の右クリックメニューから実行する。
- **操作仕様**:
  - **上ペイン**:
    - Full-Width 描画とする。
    - `stash@{n}` バッジ、メッセージ（1 行クリップ表示）、右端に日時（`yyyy/MM/dd HH:mm:ss`）を表示する。
    - 余白クリックで選択解除し、右クリックメニューから `Apply` / `Pop` / `Create branch...` / `Drop` を実行可能とする。
  - **下ペイン**:
    - 選択中 Stash の変更ファイル一覧を表示する（リネームは `path_dst [← path_src]` 表記）。
    - 余白クリックで選択解除する。
    - ダブルクリック・右クリックメニュー（`Diff`）で差分ビューアを起動する（Submodule はツール設定に関わらず `--internal-submodule-diff` を起動）。

```
+-------------------------------------------------------+
| CrustGit - Stash Manager                    [_][ ][X] |
+-------------------------------------------------------+
| [icon] Stash | <path>           [Clear All] [Refresh] |
|                                                       |
| stash@{0}  WIP: auth refactor     2026/11/18 15:10:00 |
| stash@{1}  WIP on main            2026/11/17 11:45:12 |
| (Top: Stash List - Right-click for Apply/Pop/Branch/Drop) |
+-------------------------------------------------------+
|   M   src/auth.rs                                     |
|   R   src/session_v2.rs  [← src/session.rs]           |
| (Bottom: Changed Files - Double-click / Right-click Diff) |
+-------------------------------------------------------+
```

---

## 7. 内蔵簡易 Diff ビュー / 簡易 Merge ビュー / Submodule Diff 専用画面

### 7.1. 内蔵簡易 Diff ビュー (`--internal-diff` / 別プロセス独立ウィンドウ / Unified 1 ペイン型)

- **基本サイズ**: 初期 `900 x 720` px / 最小 `640 x 480` px
- **起動方式**: `crustgit.exe --internal-diff ...` の独立別プロセス（複数ファイル同時比較・最大化対応）。
- **レイアウト・ヘッダー**:
  - **1 行目**:
    - `[icon] Diff | <path>`（アイコンは `git-compare` `\u{eafd}`）を配置する。
    - 右詰めで変更箇所（ハンク）ジャンプ用の `Changes: M / N` バッジおよび `[▲ Prev]` `[Next ▼]` ボタンを配置する。
  - **2 行目**:
    - 比較元（`Left`）・比較先（`Right`）それぞれの `[リビジョンラベル | エンコード | 改行コード]` バッジを並べて配置する（通常文字色で描画）。
    - 片側が `EMPTY_TREE_HASH` または 0 バイト（新規・削除）の場合は `-` 表示で比較対象外とし、誤警告を抑止する。
    - 両側実体ありで `.gitattributes` の `working-tree-encoding` 考慮後に差異がある場合は、アンバー帯（`Color::from_rgb8(150, 75, 0)`＋白文字）で強調する。
    - `Mixed` 改行検知時は、差異有無に関わらずクリムゾン帯（`Color::from_rgb8(150, 40, 40)`＋白文字）で強調する。
- **ガード・スクロール**:
  - バイナリはスキップ案内を表示する。
  - 5MB 超または 1 行 10,000 文字超はスキップして外部ツールへ誘導する。
  - **1 ペイン統合表示（Unified Diff）**:
    - 各行を `[旧行番号(5桁) | 新行番号(5桁) | +/- マーカー | コード本文]` の 1 行構成とする。
    - 行番号が存在しない側は `-` を右寄せ表示し、折り返しなし（`Wrapping::None`）とする。
    - 単一の仮想スクロール（`scrollable::Direction::Both`、子要素は `Length::Shrink` で水平 `Fill` 伝播を回避）で縦横スクロール描画する。
  - Submodule は 7.3 項へルーティングする。

#### Diff / Submodule Diff 高コントラスト配色表

| 行種別 | 背景 (`Color::from_rgb8`) | 文字 (`Color::from_rgb8`) |
|---|---|---|
| 追加行 (`+` / To) | `Color::from_rgb8(218, 245, 224)` | `Color::from_rgb8(10, 95, 30)` |
| 削除行 (`-` / From) | `Color::from_rgb8(252, 224, 224)` | `Color::from_rgb8(140, 20, 20)` |

```
+---------------------------------------------------------------+
| CrustGit - Diff (src/main.rs)                       [_][ ][X] |
+---------------------------------------------------------------+
| [icon] Diff | src/main.rs  Changes: 1 / 2  [▲ Prev] [Next ▼]  |
| Left:  Index (:0) | SJIS | CRLF |Right: Working | UTF-8 |LF   |
+---------------------------------------------------------------+
|    1     1   fn main() {                                      |
|    2     - -     let x = 1;                                   |
|    -     2 +     let x = 2;                                   |
|    3     3       println!("{}", x);                           |
|    -     4 +     println!("done");                            |
| (Single VirtualList with Direction::Both / Wrapping::None)    |
+---------------------------------------------------------------+
|                                                       [Close] |
+---------------------------------------------------------------+
```

### 7.2. 内蔵簡易 Merge ビュー (`--internal-merge` / 別プロセス独立ウィンドウ / 1 ペイン・インライン型 3 マージ)

- **基本サイズ**: 初期 `900 x 720` px / 最小 `640 x 480` px
- **起動方式**: `crustgit.exe --internal-merge <WorkingDirectory> <Path>` の独立別プロセス。
- **ガード仕様**:
  - 5MB 超はパースをスキップして外部ツールへ誘導する。
  - 閉じマーカー（`>>>>>>>`）欠落などの破損コンフリクト検知時は、クリムゾン警告バッジ表示＋保存非活性とする。
- **スクロール領域・レイアウト**:
  - **上部ナビゲーションバー（固定）**:
    - `[icon] Merge | <path>`（アイコンは `git-merge` `\u{eafe}`）
    - `[エンコード | 改行コード]` バッジ（`Mixed` 改行検知時はクリムゾン帯 `Color::from_rgb8(150, 40, 40)`＋白文字で強調）
    - `Unresolved: M / N`、`[▲ Prev]`、`[Next ▼]`、条件付き `[Reload with Base (zdiff3)]`
  - **下部フッター（固定）**: `[Save & Stage]` `[Cancel]`
  - **中央チャンク一覧**:
    - 双方向 `scrollable`（`scrollable::Direction::Both`）で描画する。
    - 1 ペイン構成のためコード行は折り返しなし（`Wrapping::None`）とする。
    - `scrollable` 内のコンテナ幅に `Length::Fill` を使わず `Length::Shrink` とすることで、横スクロールとインデント維持を両立する。
- **挙動仕様**:
  - 生バイト列ベースでコンフリクトマーカー（行途中連結 `>>>>>>>` 含む）を分割し、`Normal` / `Ours` / `Base` / `Theirs` 各セクションごとに独立デコードして文字コード混在による文字化けを防ぐ。
  - 未解決 0 件 かつ `is_lossy == false` かつ パース破損なしの場合のみ `[Save & Stage]` を有効化し、元のエンコード・BOM・改行コードを維持して保存＋`git add` 後に閉じる。
  - `[Reload with Base (zdiff3)]` 押下時、解決済み・編集済みブロックがある場合は破棄確認ダイアログを表示する。

```
+-------------------------------------------------------+
| CrustGit - Merge (src/config.rs)            [_][ ][X] |
+-------------------------------------------------------+
| [UTF-8 (BOM) | CRLF]  Unresolved: 1 / 2  [◀Prev][Next▶]|
+-------------------------------------------------------+
|  10 | pub struct Config {                             |
| +---------------------------------------------------+ |
| | Conflict #1: [Ours] [Theirs] [Both] [Manual Edit] | |
| | <<<<<<< HEAD (Ours)                               | |
| |     pub timeout: u64,                             | |
| | =======                                           | |
| |     pub timeout_ms: u64,                          | |
| | >>>>>>> feature/login (Theirs)                    | |
| +---------------------------------------------------+ |
|  18 | }                                               |
+-------------------------------------------------------+
|                           [Save & Stage]     [Cancel] |
+-------------------------------------------------------+
```

### 7.3. Submodule Diff 専用画面 (`--internal-submodule-diff` / 別プロセス独立ウィンドウ)

- **基本サイズ**: 初期 `560 x 320` px / 最小 `460 x 280` px
- **起動方式**: Diff ツール設定に関わらず、Submodule（`160000`）の Diff 起動時に独立ウィンドウで起動する。
- **表示・操作仕様**:
  - **ポインタ変更あり時**: `From`（赤帯）と `To`（緑帯）の全幅フレームで、以下の 3 行構成を描画する（配色は 7.1 項の表に準拠）。
    - 1 行目: フルハッシュ
    - 2 行目: 日時 (`yyyy/MM/dd HH:mm:ss`)＋更新ユーザー
    - 3 行目: コミット 1 行目
  - **ポインタ変更なし時**: `Commit: <full_hash> (No pointer change)` の下に日時＋更新ユーザー、コミット 1 行目を表示する。
  - **`Working` 比較時**: 内部が Dirty な場合は状態バッジ（Codicons `WARNING` アイコン付き、例: `Modified: 2 / Untracked: 1`）のみ表示し、個別ファイル一覧は出さない。
  - **下部フッター**: `[Submodule Changes]`、`[Submodule Logs]`、`[Close]` を配置する（未初期化時は起動ボタン非活性）。

```
+-------------------------------------------------------+
| CrustGit - Submodule Diff (libs/core)       [_][ ][X] |
+-------------------------------------------------------+
| Submodule: libs/core                                  |
+-------------------------------------------------------+
| From (Index :0):                                      |
| [赤帯] - a1b2c3d4e5f60000000000000000000000000000     |
| [赤帯]   2026/12/01 10:15:30  Alice                   |
| [赤帯]   feat: initial api client                     |
|                                                       |
| To (Working):                                         |
| [緑帯] + e4f5g6h7i8j90000000000000000000000000000     |
| [緑帯]   2026/12/07 14:30:05  Bob                     |
| [緑帯]   fix: timeout handling                        |
|                                                       |
| Working Tree:  [! Modified: 2 / Untracked: 1]         |
+-------------------------------------------------------+
| [Submodule Changes] [Submodule Logs]          [Close] |
+-------------------------------------------------------+
```

---

## 8. Submodules 画面 (専用 UI)

- **基本サイズ**: 初期 `760 x 460` px / 最小 `560 x 360` px
- **3 層パネル構成**:
  1. **上部固定 (`Length::Shrink`)**:
     - 対象リポジトリパス
     - `[x] --recursive` チェックボックス（既定: ON）
     - `[↻]`（Refresh）ボタン
  2. **中央可変 (`Length::Fill`)**:
     - 仮想スクロールテーブルによるサブモジュール一覧（単一・複数選択可、余白クリックで選択解除）。
     - 0 件時は「サブモジュールはありません」を表示する。
     - **カラム構成**:
       - `Status`: `Synced` / `Uninitialized (-)` / `Modified (+)` / `Conflict (U)`
       - `Path`
       - `Commit`: 短縮ハッシュ（ホバー `tooltip` でコミット詳細表示）
       - `Branch`: `.gitmodules` の追従ブランチ（未設定時は `-`）
     - **右クリックメニュー / ダブルクリック**:
       - `Open Changes`（ダブルクリック可・単一選択時）
       - `Open Logs`（単一選択時）
       - 未初期化時は非活性とする。
  3. **下部固定 (`Length::Shrink`)**:
     - 選択件数表示
     - `[Init]` / `[Update]` ボタン（選択 0 件時は非活性）

```
+---------------------------------------------------------------+
| CrustGit - Submodules                               [_][ ][X] |
+---------------------------------------------------------------+
| [icon] Submodules | <path>                                    |
| ------------------------------------------------------------- |
| [x] --recursive (入れ子のサブモジュールも対象にする)     [↻] |
+---------------------------------------------------------------+
| Status            | Path          | Commit  | Branch          |
|-------------------+---------------+---------+-----------------|
| Synced            | libs/core     | a1b2c3d | main            |
| Uninitialized (-) | libs/ui       | e4f5g6h | -               |
| Modified (+)      | vendor/sdk    | 9i8h7g6 | release/v2      |
+---------------------------------------------------------------+
| 1 selected                        [Init]  [Update]  [Close]   |
+---------------------------------------------------------------+
```

## 8.2. Sparse Checkout 画面 (専用 UI)

- **基本サイズ**: 初期 `760 x 560` px / 最小 `560 x 400` px
- **3 層パネル構成**:
  1. **上部固定 (`Length::Shrink`)**:
     - 対象リポジトリパス
     - 現在の状態バッジ（`Enabled (Cone)` / `Enabled (Non-cone)` / `Disabled`）
     - モード切替ラジオボタン（`Cone (フォルダ単位)` / `Non-cone (フォルダ＋ファイル)`）
     - `Filter:` 検索ボックス、`[↻]`（Refresh）ボタン
     - カスタムパターン（`*` / `?` / `!`）検知時は警告バナーを表示する。
  2. **中央可変 (`Length::Fill`)**:
     - 折りたたみ可能なフォルダ・ファイルツリー（`scrollable` / 仮想リスト）。
     - `Cone` モード時: フォルダのみチェックボックスを表示し、ファイルは読み取り専用表示とする。
     - `Non-cone` モード時: フォルダ・ファイル双方にチェックボックスを表示する。
  3. **下部固定 (`Length::Shrink`)**:
     - 選択件数表示
     - `[Disable]` / `[Apply]` / `[Close]` ボタン

```
+---------------------------------------------------------------+
| CrustGit - Sparse Checkout                          [_][ ][X] |
+---------------------------------------------------------------+
| [icon] Sparse Checkout | <path>                               |
| ------------------------------------------------------------- |
| Status: [Enabled (Cone)]                                 [↻] |
| Mode: (o) Cone (Folders only)  ( ) Non-cone (Folders & Files) |
| Filter: [                                                   ] |
| [!] Custom patterns detected; applying will overwrite them.   |
+---------------------------------------------------------------+
| v [x] src/                                                    |
|     v [x] core/                                               |
|         main.rs                                               |
|         lib.rs                                                |
|     > [ ] ui/                                                 |
| > [ ] docs/                                                   |
| > [ ] tests/                                                  |
| (scrollable)                                                  |
+---------------------------------------------------------------+
| 2 paths selected            [Disable]   [Apply]     [Close]   |
+---------------------------------------------------------------+
```

## 8.3. Git Config 画面 (専用 UI)

- **ウィンドウタイトル**: `CrustGit - Git Config`
- **基本サイズ**: 初期 `760 x 480` px / 最小 `560 x 360` px
- **基本方針**: 読み取り専用（閲覧・検索・コピー・設定ファイルを開く操作のみ。画面内での設定変更は行わない）。
- **3 層パネル構成**:
  1. **上部固定 (`Length::Shrink`)**:
     - **1 行目**:
       - Git フォルダ時: `[icon] Git Config | <repo_root>` と右端に `[↻]`（Refresh）ボタン（読み込み中は非活性）。
       - 非 Git フォルダ時: `<path>` を省略し `[icon] Git Config` と右端に `[↻]`（Refresh）ボタン（読み込み中は非活性）。
     - **2 行目**: `Filter:` 入力欄（クリア用 `x` ボタン付き）。`Key` / `Value`（および必要に応じて設定元パス）を大文字・小文字非区別でインクリメンタル絞り込み。
     - **3 行目（タブバー）**:
       - Git フォルダ時: `[Active (N)]` | `[Local (N)]` `[Global (N)]` `[System (N)]`（`Local` タブには `Worktree` スコープの設定も含める）。
       - 非 Git フォルダ時: `Local` タブを非表示とし、`[Active (N)]` | `[Global (N)]` `[System (N)]` の 3 タブ。
       - 各タブの件数はフィルタ後の表示件数に連動する。
     - **キーボード操作・選択解除**: `F5` キーで再読み込み、`Esc` キーでエラーモーダル／コンテキストメニューを閉じる。リスト余白クリックで選択解除される。
  2. **中央可変 (`Length::Fill`)**:
     - 仮想スクロールテーブル（`Key` / `Value` の 2 カラム）。
     - Logs 画面の変更ファイル一覧と同様に、**左右スクロールバー付き**・**カラム幅ドラッグ調整可（ダブルクリック自動フィット含む）**・**ソート不可**とする。
     - 並び順: `user.name` を 1 番目、`user.email` を 2 番目に固定し、その他はキー名昇順（大文字・小文字非区別）。
     - **`Active` タブの由来バッジ**: `Value` セル先頭に固定幅（等幅フォント・中央揃え）の由来バッジを表示し、全行で値の開始インデントを揃える。バッジまたは行のホバーツールチップで設定元ファイルパスを表示する。
     - `Local` / `Global` / `System` タブでは由来バッジは表示せず、`Key` と `Value` のみを表示する。
     - 行の右クリックメニュー: `Copy Key` / `Copy Value` / `Copy "key=value"` / `Open Config File in Explorer`。
  3. **下部固定 (`Length::Shrink`)**:
     - 独立ウィンドウのため `[Close]` ボタンは配置せず、左下に現在の表示件数（例: `Active: 42`）のみ表示する（`Branch / Tag` 画面と統一）。

#### `Active` タブ由来バッジ配色表（`theme.rs` 既存トークン / 白文字 `TextOnBadge`）

| バッジ | スコープ | `theme.rs` トークン | 色系 |
|---|---|---|---|
| `L` | Local | `BadgeSuccessBg` | 緑 |
| `G` | Global | `BadgeWarningBg` | アンバー／オレンジ |
| `S` | System | `BadgeNeutralBg` | 灰 |
| `W` | Worktree | `BadgeInfoBg` | 青 |

```
+-----------------------------------------------------------------+
| CrustGit - Git Config                                 [_][ ][X] |
+-----------------------------------------------------------------+
| [icon] Git Config | C:\Projects\crustgit                   [↻] |
| [ Filter keys / values...                                 ] [x] |
| [ Active (42) ]  |  [ Local (8) ] [ Global (18) ] [ System (16) ]
+-----------------------------------------------------------------+
| Key                 | Value                                     |
|---------------------+-------------------------------------------|
| user.name           | [G] hoge                                  |
| user.email          | [L] foo@example.com                       |
| core.autocrlf       | [S] true                                  |
| core.editor         | [G] code --wait                           |
| (左右スクロールバー・カラム幅ドラッグ可・仮想スクロール)        |
+-----------------------------------------------------------------+
| Active: 42                                                      |
+-----------------------------------------------------------------+
```

---

## 9. UI 表示文言定義（多言語対応 / i18n）

- **DLL 側（エクスプローラー右クリックメニュー）**:
  - 英語固定とする（DLL との設定共有なし）。
- **EXE 側**:
  - `Settings` の `Language` 設定（`Lang::En` / `Lang::Ja`、初回起動時は OS 言語自動判定）に応じて切り替える。
- **文言定義の正本（Single Source of Truth）**:
  - 個別の表示文言（英語 / 日本語）の一覧は本仕様書には重複記載しない。
  - [`crates/crustgit/src/i18n.rs`](../crates/crustgit/src/i18n.rs)（`Lang`、`TextKey`、`tr()`、および `tr_*()` 系ヘルパー関数）を唯一の正として管理する。
