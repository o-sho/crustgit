# CrustGit

OSにインストールされた `git.exe` を直接駆動する、Rust + `iced`（`tiny-skia` ソフトウェアレンダラー標準）製の軽量 Windows シェル拡張 GUI ラッパーです。
本ツールは**旧コンテキストメニュー（クラシックコンテキストメニュー）専用**です。

## 主な特徴

- **Git CLI 準拠**: `libgit2` を使わず `git.exe` を直接実行し、フックや `worktree` / `submodule` / `sparse-checkout` 等を標準動作のまま扱います。
- **軽量 2 層構成**: エクスプローラー統合用の COM DLL（`crustgit_shell.dll`）と UI・Git 実行用の EXE（`crustgit.exe`）に分離。アイコンオーバーレイや常駐ポーリングは行いません。
- **内蔵 Diff / Merge ビューア**: 外部ツール不要で導入直後から利用可能（UTF-8 / UTF-16 / Shift-JIS 自動判定、改行コード保持対応）。Settings から **VS Code** / **WinMerge** への切り替えも可能です。
- **多言語・GUI 認証**: EXE 側は日本語 / 英語対応（右クリックメニューは英語固定）。`GIT_ASKPASS` / `SSH_ASKPASS` によるパスワード入力ダイアログを備えています。

## 主な機能・画面

- **右クリックメニュー**:
  - 非 Git フォルダ: `Clone here...` / `Init repository...` / `Settings` / `About`
  - Git フォルダ・背景: `Branch/Tag` / `Fetch` / `Pull` / `Push` / `Cleanup` / `Changes` / `Submodules` / `Sparse Checkout` / `Logs` / `Rename...` / `Settings` / `About`（特殊状態時は最上部に警告表示）
  - Git 内ファイル: `Log` / `Blame`（`git gui blame` 連携） / `Rename...`
- **Changes 画面**: `Unmerged` / `Staged` / `Unstaged` / `Ignored` 管理、競合解決、コミット（`Amend` / `New Branch` / `Commit & Push`）、Stash 管理。
- **Logs 画面**: 3 ペイン構成（履歴・詳細・変更ファイル）、検索・日付フィルタ、`Reset` / `Revert` / `Cherry-pick` / `Edit Message` / タグ操作 / `Export` 等。
- **Branch / Tag 画面**: ローカル・リモート・タグの一覧管理、`Switch` / `Merge` / `Fast-forward pull` / `Rename` / `Delete` 等。
- **Submodules / Sparse Checkout 画面**: サブモジュールの状態確認・`Init` / `Update`、Sparse Checkout（`Cone` / `Non-cone`）のツリー設定。
- **コンソール付き実行画面**: `Clone` / `Fetch` / `Pull` / `Push` / `Merge` / `Cleanup` 等の ANSI カラーログ表示、`index.lock` 検知。
- **内蔵ビューア**: Unified 1 ペイン Diff、インライン 3 マージ（`zdiff3` 対応）、Submodule Diff 専用画面。

## 動作要件

- **OS**: Windows 10 / Windows 11 (x64)
- **Git**: Git for Windows **2.36 以降**（`git.exe` にパスが通っていること）
  - `switch` (2.23+)、`sparse-checkout` (2.25+)、`zdiff3` (2.35+)、`--remerge-diff` (2.36+) などの機能を利用するため、2.36 未満では一部機能が動作しません。

## パッケージ構成

配布 Zip には以下のファイル・フォルダが含まれます。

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

## セットアップ方法

1. Zip を管理者のみ書き込み可能なフォルダ（推奨例: `C:\Program Files\CrustGit`）に展開します（`crustgit_shell.dll` が参照されるため、アンインストールまで移動・削除しないでください）。
   - ※ 複数ユーザー環境やセキュリティを重視する環境では、一般ユーザーが書き込み可能なフォルダ（例: `C:\Tools\CrustGit` やユーザー配下）への配置は避けてください（詳細は「セキュリティ上の注意」を参照）。
   - ※ `C:\Program Files\CrustGit` へ展開する場合は管理者権限が必要です。
2. **`install.bat`** を右クリックし、**「管理者として実行」** を選択します。
3. 「CrustGit Shell Extension registered successfully.」と表示されたら完了です。
   - **Windows 11 の場合**: 右クリックメニュー最下部の **「その他のオプションを表示」**（または `Shift + F10`）から使用します。

## アップデート方法（上書き更新）

1. 新バージョンのファイルを既存フォルダへ**上書きコピー**します（パスが変わらないため `install.bat` の再実行は不要です）。`C:\Program Files\CrustGit` 等に配置している場合は管理者権限で上書きしてください。
2. DLL がロックされて上書きできない場合は、タスクマネージャーから **「エクスプローラー」を再起動** してから上書きしてください。

## アンインストール方法

1. **`uninstall.bat`** を右クリックし、**「管理者として実行」** を選択します。
2. 完了後、フォルダごと削除してください（削除できない場合は「エクスプローラー」を再起動してから削除してください）。

## 設定ファイルとログ

- **設定**: `%APPDATA%\CrustGit\settings.json`（言語・テーマ・Diff/Merge ツール設定）
- **ログ**: `crustgit.exe` と同階層の `crustgit.log`（`C:\Program Files\CrustGit` 配下など書き込み権限がない場合は自動的に `%TEMP%\crustgit\crustgit.log` へフォールバック、4MB で自動ローテーション）。About 画面の `[Open Log Folder]` から現在使用中のログフォルダを開けます。
- **一時ファイル**: 外部 Diff/Merge 連携時（`%TEMP%\crustgit\diff_tmp\` / `merge_tmp\`）、Logs 画面の `Export` 時（`%TEMP%\crustgit_export\`）、Reword / Sparse Checkout 実行時に `%TEMP%` 配下へ一時ファイルを作成します。`Settings` 画面の `[一時ファイルを削除]` から即座に一括削除できます（ログファイルは削除されません）。

## セキュリティ上の注意

- **配置ディレクトリの権限境界（Binary Planting 対策）**:
  `install.bat` はシステム全体のレジストリ（`HKCR\CLSID\...` および `HKLM\...\Shell Extensions\Approved`）へ `crustgit_shell.dll` のパスを登録します。一般ユーザー（非管理者）が書き込み可能なフォルダに配置すると、別ユーザーや非特権プロセスが `crustgit_shell.dll` や `crustgit.exe` を差し替え、管理者権限で動作するエクスプローラー等へ任意のコードを読み込ませられるリスクがあります。複数ユーザー環境やセキュリティを重視する環境では、必ず `C:\Program Files\CrustGit` のような**管理者のみ書き込み可能なディレクトリ**へ配置してください（この場合もログは `%TEMP%\crustgit\crustgit.log` へフォールバックするため一般ユーザー権限のまま利用できます）。

- **信頼できないリポジトリを開く際のリスク**:
  CrustGit は `libgit2` ではなく OS 上の `git.exe` を直接呼び出す **Git CLI ラッパー**です。悪意ある第三者から取得した信頼できないリポジトリを開いたり操作したりした場合、Git 本体の仕様によりリポジトリ内の設定やスクリプト（`.git/config` の `core.fsmonitor`・`core.sshCommand`・外部 diff/merge/filter ドライバ、`.git/hooks` 等）が実行されるリスクがあります。信頼できるリポジトリのみを開いてください。
- **`dubious ownership` (`safe.directory`) 保護**:
  所有者が異なるリポジトリに対して Git が `dubious ownership` エラーを返した場合、CrustGit はこれをバイパスせず画面に案内を表示します。`safe.directory` への登録は内容を確認した安全なリポジトリに対してのみ行ってください。
- **`git.exe` 探索パスの固定**:
  CrustGit は起動時に `PATH`（`.` や相対パスを除外）および Windows 標準インストール先（`Program Files\Git\...` 等）から正規の `git.exe` の絶対パスを解決・固定して実行し、対象リポジトリ内の偽装 `git.exe` が誤って実行されるリスクを低減しています。
- **`%TEMP%` 配下の一時ファイル残存に関する注意**:
  外部 Diff / Merge ツール連携用の一時ファイル（`%TEMP%\crustgit\diff_tmp\`・`merge_tmp\`）は次回起動時に 24 時間経過分を削除する仕様であり、Logs の `Export` 先（`%TEMP%\crustgit_export\`）は自動削除されません（また、Reword 用一時ファイルもプロセス強制終了時は残存し得ます）。機密性の高いファイルを扱った後は、`Settings` 画面の **`[一時ファイルを削除]`**（`Clear Temp Files`）ボタンから即座にクリーンアップすることを推奨します。

## トラブルシューティング

- **`dubious ownership` エラーが出る場合**:
  画面の案内に従い、以下を実行して対象リポジトリを信頼済みディレクトリに登録してください。
  ```cmd
  git config --global --add safe.directory "<リポジトリのパス>"
  ```

