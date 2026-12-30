# CrustGit

[🇺🇸 English](README.md)

OS にインストールされた `git.exe` を直接駆動する、軽量な Windows シェル拡張 GUI ラッパーです。

- **技術スタック**: Rust + `iced`（`tiny-skia` ソフトウェアレンダラー標準）
- **対応メニュー**: **旧コンテキストメニュー（クラシックコンテキストメニュー）専用**

## 主な特徴

- **Git CLI 準拠**:
  - `libgit2` を使わず `git.exe` を直接実行します。
  - フックや `worktree` / `submodule` / `sparse-checkout` 等を標準動作のまま扱えます。
- **軽量 2 層構成**:
  - エクスプローラー統合用の COM DLL（`crustgit_shell.dll`）と、UI・Git 実行用の EXE（`crustgit.exe`）に分離しています。
  - アイコンオーバーレイや常駐ポーリングは行いません。
- **内蔵 Diff / Merge ビューア**:
  - 外部ツール不要で導入直後から利用できます。
  - UTF-8 / UTF-16 / Shift-JIS の自動判定と、改行コード保持に対応しています。
  - Settings から **VS Code** / **WinMerge** への切り替えも可能です。
- **多言語・GUI 認証**:
  - EXE 側は日本語 / 英語に対応しています。（OS の表示言語から自動判定し、Settings から切り替え可能）
  - `GIT_ASKPASS` / `SSH_ASKPASS` によるパスワード入力ダイアログを備えています。

## 主な機能・画面

- **右クリックメニュー**:
  - 非 Git フォルダ: `Clone here...` / `Init repository...` / `Git Config` / `Settings` / `About`
  - Git フォルダ・背景: `Branch/Tag` / `Fetch` / `Pull` / `Push` / `Cleanup` / `Changes` / `Submodules` / `Sparse Checkout` / `Logs` / `Rename...` / `Git Config` / `Settings` / `About`
    - ※ 特殊状態時は最上部に警告を表示します。
  - Git 内ファイル: `Log` / `Blame`（`git gui blame` 連携） / `Rename...`
- **Changes 画面**:
  - 状態管理: `Unmerged` / `Staged` / `Unstaged` / `Ignored`
  - 競合解決、Stash 管理
  - コミット操作: `Amend` / `New Branch` / `Commit & Push`
- **Logs 画面**:
  - 3 ペイン構成（履歴・詳細・変更ファイル）
  - 検索（`Message` / `Author` / `Hash` / `Path`）・日付フィルタ
  - 操作: `Reset` / `Revert` / `Cherry-pick` / `Edit Message` / タグ操作 / `Export` 等
- **Branch / Tag 画面**:
  - ローカル・リモート・タグの一覧管理
  - 操作: `Switch` / `Merge` / `Fast-forward pull` / `Rename` / `Delete` 等
- **Submodules / Sparse Checkout / Git Config 画面**:
  - Submodules: サブモジュールの状態確認、`Init` / `Update`
  - Sparse Checkout: `Cone` / `Non-cone` のツリー設定
  - Git Config: 読み取り専用の `Active` / `Local` / `Global` / `System` 設定閲覧・検索・コピー・設定ファイルを開く操作
- **コンソール付き実行画面**:
  - `Clone` / `Fetch` / `Pull` / `Push` / `Merge` / `Cleanup` 等の ANSI カラーログ表示
  - `index.lock` 検知
- **内蔵ビューア**:
  - Unified 1 ペイン Diff
  - インライン 3 マージ（`zdiff3` 対応）
  - Submodule Diff 専用画面

## スクリーンショット

### エクスプローラー統合・Clone・設定

<table width="100%">
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/clone01.png" alt="非 Git フォルダの右クリックメニュー" /><br />
      <sub><b>非 Git フォルダの右クリックメニュー</b><br /><code>Clone here...</code> や <code>Init repository...</code> を直接起動</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/menu01.png" alt="Git リポジトリ内の右クリックメニュー" /><br />
      <sub><b>Git リポジトリ内の右クリックメニュー</b><br />現在のブランチ名表示と各画面・Git 操作へのクイックアクセス</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/clone02.png" alt="Clone 実行画面" /><br />
      <sub><b>Clone 実行画面（コンソール付き実行画面）</b><br />URL からのディレクトリ名自動補完と、<code>git.exe</code> のリアルタイム出力表示</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/setting01.png" alt="Settings 画面" /><br />
      <sub><b>Settings 画面</b><br />日本語 / English 切替、テーマ設定、外部 Diff/Merge ツール自動検出、一時ファイル削除</sub>
    </td>
  </tr>
</table>

### コミット・履歴閲覧

<table width="100%">
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/changes01.png" alt="Changes 画面" /><br />
      <sub><b>Changes 画面</b><br />Staged / Unstaged の状態管理、Diff、Amend、<code>Commit &amp; Push</code></sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/log01.png" alt="Logs 画面" /><br />
      <sub><b>Logs 画面（3 ペイン構成）</b><br />履歴一覧・詳細・変更ファイル、検索、Revert / Cherry-pick / Edit Message</sub>
    </td>
  </tr>
</table>

#### Logs 画面：`Hash` 列の記号・アイコン凡例

| 種別 | 記号 / 表示 | 意味 |
| --- | --- | --- |
| **コミット記号**（ハッシュ左側） | `●`（大きな塗りつぶし丸 / `circle-large-filled`） | 本流（`--first-parent`）上の通常コミット |
| **コミット記号**（ハッシュ左側） | `◯`（大きな白抜き丸 / `circle-large`） | 本流（`--first-parent`）上のマージコミット |
| **コミット記号**（ハッシュ左側） | `•`（小さな塗りつぶし丸 / `circle-filled`） | 本線外（マージで取り込まれた側）の通常コミット |
| **コミット記号**（ハッシュ左側） | `◦`（小さな白抜き丸 / `circle`） | 本線外（マージで取り込まれた側）のマージコミット |
| **参照アイコン**（ハッシュ右側） | ピンアイコン | 現在の `HEAD` |
| **参照アイコン**（ハッシュ右側） | 雲アイコン | リモート参照 |
| **参照アイコン**（ハッシュ右側） | タグアイコン | Git タグ |
| **Hash セル背景ハイライト** | 水色背景 | 未 Push コミット |
| **Hash セル背景ハイライト** | 薄赤背景 | 未 Pull または分岐コミット |

### ブランチ・タグ管理

<table width="100%">
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/branch01.png" alt="Branch / Tag 画面（Branches タブ）" /><br />
      <sub><b>Branch / Tag 画面（Branches）</b><br />ローカル・リモートブランチの Switch / Merge / 新規作成・削除</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/branch02.png" alt="Branch / Tag 画面（Tags タブ）" /><br />
      <sub><b>Branch / Tag 画面（Tags）</b><br />タグ一覧の確認、タグ起点のブランチ作成、リモートへの Push</sub>
    </td>
  </tr>
</table>

## 動作要件

- **OS**: Windows 10 / Windows 11 (x64)
- **Git**: Git for Windows **2.36 以降**（`git.exe` にパスが通っていること）
  - 2.36 未満では一部機能が動作しません。以下の機能を利用するため 2.36 以降が必要です。
    - `switch`（2.23+）
    - `sparse-checkout`（2.25+）
    - `zdiff3`（2.35+）
    - `--remerge-diff`（2.36+）

## パッケージ構成

配布 Zip には以下のファイル・フォルダが含まれます。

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

## セットアップ方法

1. Zip を管理者のみ書き込み可能なフォルダ（推奨例: `C:\Program Files\CrustGit`）に展開します。
   - `crustgit_shell.dll` が参照されるため、アンインストールまで移動・削除しないでください。
   - ※ `C:\Program Files\CrustGit` へ展開する場合は管理者権限が必要です。
   - ※ 複数ユーザー環境やセキュリティを重視する環境では、一般ユーザーが書き込み可能なフォルダ（例: `C:\Tools\CrustGit` やユーザー配下）への配置は避けてください（詳細は「セキュリティ上の注意」を参照）。
2. **`register.bat`** を右クリックし、**「管理者として実行」** を選択します。
3. 「CrustGit Shell Extension has been registered.」と表示されたら完了です。
   - **Windows 11 の場合**: 右クリックメニュー最下部の **「その他のオプションを表示」**（または `Shift + F10`）から使用します。

## アップデート方法（上書き更新）

1. 新バージョンのファイルを既存フォルダへ**上書きコピー**します。
   - パスが変わらないため、`register.bat` の再実行は不要です。
   - `C:\Program Files\CrustGit` 等に配置している場合は、管理者権限で上書きしてください。
2. DLL がロックされて上書きできない場合は、**`restart_explorer.bat`** を実行するかタスクマネージャーから **「エクスプローラー」を再起動** してから上書きしてください。

## アンインストール方法

1. **`unregister.bat`** を右クリックし、**「管理者として実行」** を選択します。
2. 完了後、フォルダごと削除してください。
   - 削除できない場合は、**`restart_explorer.bat`** を実行するか **「エクスプローラー」を再起動** してから削除してください。

## 設定ファイルとログ

- **設定**: `%APPDATA%\CrustGit\settings.json`
  - 言語・テーマ・Diff/Merge ツール設定を保存します。
- **ログ**: `crustgit.exe` と同階層の `crustgit.log`
  - `C:\Program Files\CrustGit` 配下など書き込み権限がない場合は、自動的に `%TEMP%\crustgit\crustgit.log` へフォールバックします。
  - 4MB で自動ローテーションします。
  - About 画面の `[Open Log Folder]` から現在使用中のログフォルダを開けます。
- **一時ファイル**: `%TEMP%` 配下に作成
  - 対象:
    - 外部 Diff/Merge 連携時（`%TEMP%\crustgit\diff_tmp\` / `merge_tmp\`）
    - Reword / Sparse Checkout 実行時
    - 旧バージョンの `crustgit_export` 残留分も含む
  - 削除方法: `Settings` 画面の `[一時ファイルを削除]` から即座に一括削除できます（ログファイルは削除されません）。

## セキュリティ上の注意

- **配置ディレクトリの権限境界（Binary Planting 対策）**:
  - **仕組み**: `register.bat` はシステム全体のレジストリ（`HKCR\CLSID\...` および `HKLM\...\Shell Extensions\Approved`）へ `crustgit_shell.dll` のパスを登録します。
  - **リスク**: 一般ユーザー（非管理者）が書き込み可能なフォルダに配置すると、別ユーザーや非特権プロセスが `crustgit_shell.dll` や `crustgit.exe` を差し替え、管理者権限で動作するエクスプローラー等へ任意のコードを読み込ませられるリスクがあります。
  - **推奨対策**: 複数ユーザー環境やセキュリティを重視する環境では、必ず `C:\Program Files\CrustGit` のような**管理者のみ書き込み可能なディレクトリ**へ配置してください。
    - この場合もログは `%TEMP%\crustgit\crustgit.log` へフォールバックするため、一般ユーザー権限のまま利用できます。

- **信頼できないリポジトリを開く際のリスク**:
  - **前提**: CrustGit は `libgit2` ではなく、OS 上の `git.exe` を直接呼び出す **Git CLI ラッパー**です。
  - **リスク**: 悪意ある第三者から取得した信頼できないリポジトリを開いたり操作したりした場合、Git 本体の仕様によりリポジトリ内の設定やスクリプトが実行されるリスクがあります。
    - 例: `.git/config` の `core.fsmonitor`・`core.sshCommand`・外部 diff/merge/filter ドライバ、`.git/hooks` 等
  - **推奨対策**: 信頼できるリポジトリのみを開いてください。

- **`dubious ownership` (`safe.directory`) 保護**:
  - **動作**: 所有者が異なるリポジトリに対して Git が `dubious ownership` エラーを返した場合、CrustGit はこれをバイパスせず画面に案内を表示します。
  - **注意**: `safe.directory` への登録は、内容を確認した安全なリポジトリに対してのみ行ってください。

- **`git.exe` 探索パスの固定**:
  - **動作**: CrustGit は起動時に以下の場所から正規の `git.exe` の絶対パスを解決・固定して実行します。
    - `PATH`（`.` や相対パスを除外）
    - Windows 標準インストール先（`Program Files\Git\...` 等）
  - **目的**: 対象リポジトリ内の偽装 `git.exe` が誤って実行されるリスクを低減します。

- **`%TEMP%` 配下の一時ファイル残存に関する注意**:
  - **仕様**: 外部 Diff / Merge ツール連携用の一時ファイル（`%TEMP%\crustgit\diff_tmp\`・`merge_tmp\`）は、次回起動時に 24 時間経過分を削除します。
  - **例外**: Reword 用一時ファイルも、プロセス強制終了時は残存し得ます。
  - **推奨対策**: 機密性の高いファイルを扱った後は、`Settings` 画面の **`[一時ファイルを削除]`**（`Clear Temp Files`）ボタンから即座にクリーンアップすることを推奨します。

## トラブルシューティング

- **`dubious ownership` エラーが出る場合**:
  - 画面の案内に従い、以下を実行して対象リポジトリを信頼済みディレクトリに登録してください。
  ```cmd
  git config --global --add safe.directory "<リポジトリのパス>"
  ```

