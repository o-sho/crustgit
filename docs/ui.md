# CrustGit UI画面レイアウト仕様書

## 0. 共通レイアウト・ウィンドウサイズ・スクロール規定

全画面で一貫した操作性と視認性を保つための基本寸法、レイアウト構造、および視覚表現を定義します。

### 0.1. 基本サイズ規定およびウィンドウタイトル表記

- **起動位置・サイズ優先順位**:
  - 初期サイズ: 各画面規定のサイズで起動（個別指定がある場合は個別指定を優先）
  - 配置位置: プライマリモニター中央（`iced::window::Position::Centered`）に配置
- **ウィンドウタイトル表記ルール**:
  - トップレベルウィンドウ: `CrustGit - <画面名>` 形式に統一
    - 対象パスを付記する場合:
      - `CrustGit - Diff (<path>)`
      - `CrustGit - Merge (<path>)`
      - `CrustGit - Submodule Diff (<path>)`
  - 小モーダル・確認ダイアログ・認証ダイアログ: プレフィックスなしの `<ダイアログ名>` のみで表記
  - ハッシュ付記形式: `(<short_hash>)` に統一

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
| 日付範囲モーダル（Logs 内） | Select Date Range | 幅 `412` px | 固定 |
| 複数選択ダイアログ | Delete Tag 選択 | `400 x 220` | 固定 |
| エラー・通知ダイアログ | Operation Failed / Notice | `480 x 220`（Logs 内 Notice は幅 `420` px 固定） | `400 x 180` |
| 操作結果モーダル（Logs 内） | Cherry-pick / Revert / Create Tag / Export 等 | 幅 `552` px | 固定 |

### 0.2. 3 層パネル固定とスクロール領域の統一ルール

- **基本構造**:
  - ヘッダーや確定ボタンがスクロールに巻き込まれないよう、全画面を `column!` による 3 層構造で構築
  - ポップアップメニューやモーダルを重ねる場合は、外側を `stack!` でラップ
- **各層の仕様**:
  1. **上部固定 (`header_container`: `Length::Shrink`)**: ブランチ情報・ステータスバッジ・検索バー・Refresh ボタンを配置（スクロール不可）
  2. **中央可変 (`central_scrollable`: `Length::Fill`)**: 残余全領域を使用し、内部のリストやログ領域のみ `scrollable`（大量行は仮想スクロール `VirtualList`）で描画
  3. **下部固定 (`footer_container`: `Length::Shrink`)**: 確定・閉じるボタン群を右詰めで配置
- **ボタン・モーダル操作ルール**:
  - ボタンラベル: 汎用的な `[OK]` を避け、`[Rename]` / `[Create]` / `[Save]` / `[Delete]` / `[Stash]` / `[Overwrite]` / `[Authenticate]` / `[Close]` など目的明確な名称に統一（キャンセル併用時は右詰めで `[Action] [Cancel]` 順）
  - モーダル配置: 確認ダイアログや小モーダルは親ウィンドウ中央にオーバーレイ表示（`Stash Manager` と `Rename` のみ別プロセス独立ウィンドウで起動）
  - 背面イベント遮断: モーダル表示中は `modal_backdrop` / `ModalBlocker` で背面へのマウス・キーボード貫通を遮断
  - Logs 画面での `Esc` 閉鎖順序:
    1. 通知ダイアログ
    2. 結果モーダル
    3. アクションモーダル
    4. カレンダーピッカー
    5. 日付範囲ダイアログ
    6. 右クリックメニュー

### 0.3. リストの複数選択・全幅行・右クリック操作の統一ルール

- **対象画面**:
  - Changes 画面
  - Branch / Tag 画面
  - Logs 画面
  - Stash Manager 画面
- **行全体幅描画**:
  - レイアウト: 各行を `button` / `container` と `mouse_area` でラップし、選択・ホバー・ゼブラ背景を描画（行高 `24.0px`、他画面従来リストは `22.0px`）
  - リネーム表記: `path_dst [← path_src]` 形式で移動先パスを主役に表記
- **クリック操作仕様**:
  - 左クリック: 単一選択（リスト外余白クリック時は全選択を解除）
  - `Ctrl` + 左クリック: クリック行の選択状態をトグル
  - `Shift` + 左クリック: 直前クリック行からクリック行まで連続範囲選択
  - 右クリック（未選択行）: 単一選択へ切替後にコンテキストメニューを表示
  - 右クリック（選択済み行）: 現在の複数選択を維持してコンテキストメニューを表示
- **右クリックメニューオーバーレイ**:
  - 描画位置: 画面最前面レイヤーにクリック座標基準（画面端クランプ付き）でフローティング描画
  - 整列寸法: 左端の固定幅アイコン枠（`22.0px`）＋固定インデント（`+26.0px`）でラベル開始位置を統一

### 0.4. UI 表示言語・入力制限・警告バッジの統一規定

- **表示言語**:
  - DLL 側メニュー: 英語固定（設定共有なし）
  - EXE 側: `Settings` の言語設定（`日本語` / `English`、初回は OS 言語自動判定）に応じて切替
  - 日本語選択時の翻訳方針:
    - コンテキストメニュー: 定着したカタカナ語（`チェリーピック`、`エクスポート...`、`プル...`、`プッシュ...` 等）と短い動詞を優先
    - 最小限の補足括弧: 混同しやすい操作の区別のみ許容（例: `コミットを打ち消す (Revert)`、`プル (Fast-forward)`、`ローカルブランチを作成 (切り替えなし)`）
    - 英語維持対象:
      - 画面名 `Changes` / `Logs`
      - ツールバー・フッターの Git 固有コマンドボタン（`Commit`, `Stash...`, `Log`, `Abort`, `Continue` 等）
- **ASCII 専用入力欄と IME ガード**:
  - ASCII 制限対象:
    - ブランチ名
    - タグ名
    - リモート名
    - リポジトリ URL
    - Clone Depth
  - 日本語許可対象:
    - ファイル・フォルダの `Rename...`
    - コミットメッセージ
    - Stash メッセージ
    - 検索フィルター
  - IME 入力ガード: `iced` ネイティブの IME プリエディット処理を使用し、変換確定の `Enter` による誤送信を防止
- **ワーニングバッジ配色統一**:

| 警告種別 | 背景 RGB (`Color::from_rgb8`) | 文字色 | 角丸 |
|---|---|---|---|
| 注意・状態警告（アンバー系） | `Color::from_rgb8(150, 75, 0)` | `Color::WHITE` | `4.0px` |
| エラー・破壊的警告・競合（クリムゾン系） | `Color::from_rgb8(150, 40, 40)` | `Color::WHITE` | `4.0px` |

### 0.5. コンテキストメニューのアイコン・インデント統一規定

共通ヘルパー `icon_menu_button` を使用し、左端 `22.0px` の固定アイコン枠と `4.0px` のスペーシング（`+26.0px` 位置）からラベルを描画します。アイコンフォントは埋め込み済みの Microsoft Codicons（`codicon.ttf`）を使用します。

| Codicons 名 | Unicode (`char`) | 対応操作 | 適用画面 |
|---|---|---|---|
| `git-compare` | `\u{eafd}` | Diff（差分表示） | 全画面共通 |
| `git-merge` | `\u{eafe}` | Merge（マージ・統合） | 全画面共通 |
| `layers` | `\u{ebd2}` | Log（履歴表示） | 全画面共通 |
| `add` | `\u{ea60}` | Stage（ステージング） | Changes |
| `remove` | `\u{eb3b}` | Unstage（ステージ解除） | Changes |
| `git-branch-changes` | `\u{ec6c}` | Changes（変更一覧） | DLL / Changes |
| `repo-clone` | `\u{eb3e}` | Clone（クローン） | Console / DLL |
| `repo` | `\u{ea62}` | Init（リポジトリ初期化） | Console / DLL |
| `clear-all` | `\u{eabf}` | Cleanup（クリーンアップ） | Console / DLL |
| `git-stash` | `\u{ec26}` | Stash（退避・Stash 管理） | Stash 等 |
| `git-stash-apply` | `\u{ec27}` | Stash Apply（適用） | Stash 等 |
| `git-stash-pop` | `\u{ec28}` | Stash Pop（適用して削除） | Stash 等 |
| `repo-fetch` | `\u{ec1d}` | Fetch（リモート取得） | 全画面共通 |
| `repo-pull` | `\u{eb40}` | Pull / Fast-forward pull | 全画面共通 |
| `repo-push` | `\u{eb41}` | Push / Push to remote | 全画面共通 |
| `discard` | `\u{eae2}` | Revert（変更取消・打ち消し） | 全画面共通 |
| `trash` | `\u{ea81}` | Delete / Drop（削除・破棄） | 全画面共通 |
| `git-branch` | `\u{ec6f}` | Create new branch / Branch | 全画面共通 |
| `arrow-swap` | `\u{ebcb}` | Switch（ブランチ・Ref 切替） | 全画面共通 |
| `pass` | `\u{eba4}` | Resolve Current | Changes |
| `arrow-circle-left` / `arrow-circle-right` | `\u{ebfd}` / `\u{ebfe}` | Resolve Ours / Resolve Theirs | Changes |
| `edit` | `\u{ea73}` | Rename / Edit Message | Changes / Branch & Tag / Logs |
| `tag` | `\u{ea66}` | Create Tag / Delete Tag | Logs / Branch & Tag |
| `git-commit` | `\u{eafc}` | Cherry-pick | Logs |
| `debug-restart` | `\u{ead2}` | Reset | Logs |
| `copy` | `\u{ebcc}` | Copy | Changes / Logs |
| `share` | `\u{ec25}` | Export | Logs |
| `folder-opened` | `\u{eaf7}` | Open / Open in Explorer | Changes / Logs |
| `search-sparkle` | `\u{ec50}` | Blame | DLL / Logs |
| `warning` | `\u{ea6c}` | Warning / Conflict バッジ | 全画面共通 |
| `cloud` | `\u{ebaa}` | Remote 追跡・参照バッジ | 全画面共通 |
| `location` | `\u{eb1a}` | Local HEAD 先端バッジ | Logs |
| `refresh` | `\u{eb37}` | Refresh ボタン | 全画面共通 |
| `history` | `\u{ea82}` | Message History ボタン | Changes |
| `checklist` | `\u{eab3}` | Sparse Checkout | DLL / Sparse Checkout |
| `type-hierarchy-sub` | `\u{ebba}` | Submodules | DLL / Submodules |
| `terminal-git-bash` | `\u{ec71}` | Git Config | DLL / Git Config |
| `settings-gear` | `\u{eb51}` | Settings | DLL / Settings |
| `info` | `\u{ea74}` | Info ツールチップ・About | 全画面共通 |
| `circle-large-filled` | `\u{ebb4}` | 本流通常コミット | Logs |
| `circle-large` | `\u{ebb5}` | 本流マージコミット | Logs |
| `circle-filled` | `\u{ea71}` | 本線外通常コミット | Logs |
| `circle` | `\u{eabc}` | 本線外マージコミット | Logs |

### 0.6. UI・フォントサイズ・スペーシング基本設計

- **フォントサイズ階層 (`px`)**:
  - 大見出し (`20.0`): About 画面のアプリ名等
  - 画面ヘッダータイトル (`15.0` 〜 `16.0`): 各画面種別タイトル（アイコン＋タイトル）
  - セクション見出し (`13.0` Bold): `Unmerged` / `Staged Changes` / `Local Branches` 等
  - 標準 UI テキスト (`13.0`): ラベル、入力欄、チェックボックス、リスト行内テキスト、標準フッターボタン
  - 補助・コンパクト UI (`12.0`): ヘッダー内コンパクトボタン（`[Stash...]`, `[Log]`, `[Abort]`, `[Continue]`, `[Unlock]`）、バッジ内テキスト
  - 極小記号 (`11.0`): 折りたたみトグル矢印（`▼` / `▶`）
- **余白・スペーシング・コントロール寸法**:
  - 画面外側余白: `padding(12)`、3 層パネル間スペーシング: `spacing(10)`
  - 要素間スペーシング:
    - ヘッダー内行間: `8.0`（コンソール設定パネルは `6.0`）
    - フッター内行間: `6.0`
    - 横並び要素間: `6.0` 〜 `8.0`
    - アイコン＋テキスト間: `4.0`
  - ボタンパディング: 標準ボタン `padding([5, 12])` 〜 `padding([6, 14])`、コンパクトボタン `padding([2, 6])` 〜 `padding([3, 8])`
  - 単一行入力欄パディング: `padding([3.0, 6.0])`
  - リスト行高さ:
    - `Changes` / `Branch & Tag`: データ行 `24.0`、先頭セクション見出し `28.0`、2 つ目以降のセクション見出し `38.0`
    - その他画面の仮想リスト: `22.0`
  - チェックボックス寸法: `size(15)` + `text_size(13)`
  - 複数行メッセージ入力欄: ダイアログ等は固定高さ `96.0`、`Changes` 画面フッターはスプリッター可変（初期 `180.0`）
- **メイン UI 共通ヘッダー 1 行目**:
  - 配置形式: `[icon] <画面名> | <path>`（区切り線は引かず余白で分離）
  - サイズ・色: アイコン・画面名は `16.0px`（アイコン色 `rgb(110, 180, 255)`）、区切り `|` と `<path>` は `14.0px`

### 0.7. テーマ・カラーパレット仕様 (`theme.rs`)

外部クレートを使用せず、`ColorKey` と `ResolvedTheme::{Dark, Light}` による網羅チェック付き色解決を行います。`System` 選択時は Windows レジストリ `AppsUseLightTheme`（`0` = `Dark`、`1` = `Light`、失敗時は `Dark`）を参照します。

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

## 1. コンソール付き実行画面

- **基本サイズ**: 初期 `720 x 520` px / 最小 `500 x 360` px
- **レイアウト・制御**:
  - 領域構成: 上部設定パネルと最下部ステータスフッターを固定し、中央ログ領域のみ黒背景の `scrollable`（新着ログ自動追従付き）で描画
  - 状態制御: `[Execute]` ボタンは設定フェーズのみ表示し、実行中・完了後は上部オプションを無効化
  - 結果バッジ: `CHECK` + `Success` / `WARNING` + `Completed with warnings` / `X` + `Failed` を背景色＋白文字で表示

### 1.1. Clone 実行画面

```text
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

### 1.2. Push / Pull / Merge 実行画面 (ディスパッチ・対象固定時)

`--exec` 指定時は設定エリアをスキップし、起動直後から実行ログ領域へ遷移します。

```text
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

### 1.3. Cleanup 実行画面

```text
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

### 1.4. 初回 Push 実行画面 (リモート未登録時)

```text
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

### 1.5. Fetch 実行画面

- `--prune-tags` の制約: `--prune` が ON の場合のみ選択可能とし、`--prune` を OFF にすると自動解除（実行時は必ず `--prune` を併用）

```text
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

### 1.6. Pull 実行画面

- 排他制御: `--ff-only`（既定 ON）と `--rebase`（既定 OFF）は排他選択
- 事前警告バナー: 未コミット変更時は Stash 推奨バナー（`--autostash` ON 時はコンフリクト注意バナーへ切替）、未プッシュコミット検知時は `--rebase` 推奨バナーを表示
- コンフリクト発生時: 下部パネルに `[Changes を開く]` ボタンを表示

```text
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

## 2. Changes 画面

- **基本サイズ**: 初期 `900 x 650` px / 最小 `640 x 450` px
- **ヘッダー・タブ・リスト・フッター構成**:
  - ヘッダー:
    1. 1 行目にタイトルとリポジトリパスを配置
    2. 2 行目に現在ブランチ（青太字）と追跡情報・Stash/Log/Refresh ボタンを配置
    3. 3 行目に特殊ステータス・ロック検知バナーを配置（通常時は非表示）
    4. 4 行目にフィルタ入力欄を配置
    5. 5 行目に 3 タブバー（`Unmerged` / `Staged/Unstaged` / `Ignored`）を配置
  - リスト領域: 単一の仮想スクロール（`VirtualList`）で描画し、行背景は「選択中 ＞ ホバー ＞ 偶数行 ＞ 奇数行」の優先順で着色（ファイル名を優先して残し親ディレクトリを中央省略）
  - フッター領域: スプリッターで高さ調整可能（初期 `180.0px`）。タイトル入力欄、ボディ入力欄、`[Message History]`、`Amend` / `New Branch`、`[Commit]` / `[Commit & Push]` を配置（`Ignored` タブ選択時は非表示）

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

## 3. Logs 画面

- **基本サイズ**: 初期 `800 x 660` px / 最小 `780 x 460` px
- **3 ペイン構成**:
  1. コミット一覧（初期 `190px`）: 上部に取得範囲・件数サマリーと `[さらに読み込む (+1000件)]` ボタン、4 カラム（`Date` / `Hash` / `Author` / `Message`）の仮想スクロールテーブル
  2. 詳細プレビュー（初期 `145px`）: フルハッシュ、作成者、日時、全文メッセージ、タグ・リモート一覧、マージ子コミット一覧
  3. 変更ファイル一覧（残余高さ `Length::Fill`）: パス名フィルタ、比較ハッシュ範囲表示 `[hash ~ hash]`、絞り込みチェックボックス、4 カラム（`St` / `File` / `Directory` / `Changes`）の仮想スクロールテーブル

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

**Select Date Range ダイアログ（Logs 内モーダル）:**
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
- **レイアウト構成**:
  - 上部固定ヘッダー: タイトル、検索ボックス、`[Fetch]`、`[↻]`、状態バナー（特殊状態・Detached HEAD・Single-branch クローン時のみ）、`Branches` / `Tags` タブバー
  - 中央可変リスト: 単一の仮想スクロールリスト（`Branches` タブは `Local Branches` と `Remote Branches` の 2 セクション構成）
  - 下部固定フッター: 独立ウィンドウのため閉じるボタンは置かず、参照件数サマリーのみ表示

```text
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

---

## 5. Settings / About / 認証ダイアログ

### 5.1. Settings 画面

- **基本サイズ**: 初期 `500 x 380` px（サイズ固定）

```text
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

- **基本サイズ**: 初期 `460 x 260` px（サイズ固定、左上アプリアイコン `64 x 64` px）

```text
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

- **基本サイズ**: 初期 `440 x 160` px（サイズ固定、パスワードマスク入力）

```text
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

### 6.1. Create Tag ダイアログ

- **基本サイズ**: 初期 `440 x 210` px（サイズ固定、リモート未登録時は Push チェック非活性）

```text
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

### 6.2. Create New Branch ダイアログ

- **基本サイズ**: 初期 `440 x 220` px（サイズ固定、派生元ローカルブランチに遅れがある場合のみ警告バッジとリモート起点チェックを表示）

```text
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

- **基本サイズ**: 初期 `440 x 140` px（独立ウィンドウ起動時は初期 `480 x 180` px / 最小 `380 x 180` px）

```text
+---------------------------------------------+
| Rename Branch                           [X] |
+---------------------------------------------+
| New Name: [ feature/login-v2              ] |
|                                             |
|                           [Rename] [Cancel] |
+---------------------------------------------+
```

### 6.4. エラーダイアログ / 削除確認ダイアログ

- **基本サイズ**: 初期 `480 x 220` px / 最小 `400 x 180` px（エラー文面は `scrollable` 表示）

```text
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

### 6.5. Create Stash モーダル

- **基本サイズ**: 初期 `440 x 210` px（サイズ固定）

```text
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

### 6.6. Edit Message モーダル

- **基本サイズ**: 初期 `520 x 300` px / 最小 `400 x 240` px（Author 不一致時はアンバー警告バッジを表示）

```text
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

### 6.7. Stash Manager 画面 (独立ウィンドウ)

- **基本サイズ**: 初期 `780 x 520` px / 最小 `520 x 360` px（上ペイン `45%` / 下ペイン `55%` の 2 ペイン構成）

```text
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

### 7.1. 内蔵簡易 Diff ビュー (`--internal-diff`)

- **基本サイズ**: 初期 `900 x 720` px / 最小 `640 x 480` px
- **配色表**:

| 行種別 | 背景 (`Color::from_rgb8`) | 文字 (`Color::from_rgb8`) |
|---|---|---|
| 追加行 (`+` / To) | `Color::from_rgb8(218, 245, 224)` | `Color::from_rgb8(10, 95, 30)` |
| 削除行 (`-` / From) | `Color::from_rgb8(252, 224, 224)` | `Color::from_rgb8(140, 20, 20)` |

```text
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

### 7.2. 内蔵簡易 Merge ビュー (`--internal-merge`)

- **基本サイズ**: 初期 `900 x 720` px / 最小 `640 x 480` px

```text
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

### 7.3. Submodule Diff 専用画面 (`--internal-submodule-diff`)

- **基本サイズ**: 初期 `560 x 320` px / 最小 `460 x 280` px

```text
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

## 8. Submodules / Sparse Checkout / Git Config 画面

### 8.1. Submodules 画面

- **基本サイズ**: 初期 `760 x 460` px / 最小 `560 x 360` px

```text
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

### 8.2. Sparse Checkout 画面

- **基本サイズ**: 初期 `760 x 560` px / 最小 `560 x 400` px

```text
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

### 8.3. Git Config 画面

- **基本サイズ**: 初期 `760 x 480` px / 最小 `560 x 360` px（独立ウィンドウのため閉じるボタンは置かず、表示件数のみ配置）

#### `Active` タブ由来バッジ配色表

| バッジ | スコープ | `theme.rs` トークン | 色系 |
|---|---|---|---|
| `L` | Local | `BadgeSuccessBg` | 緑 |
| `G` | Global | `BadgeWarningBg` | アンバー／オレンジ |
| `S` | System | `BadgeNeutralBg` | 灰 |
| `W` | Worktree | `BadgeInfoBg` | 青 |

```text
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

- **DLL 側（エクスプローラー右クリックメニュー）**: 英語固定（本体アプリとの設定共有なし）
- **EXE 側**: `Settings` の言語設定（`Lang::En` / `Lang::Ja`、初回は OS 言語自動判定）に応じて切替
- **文言定義の正本**: 個別の表示文言一覧は本仕様書には重複記載せず、`crates/crustgit/src/i18n.rs` を唯一の正として管理
