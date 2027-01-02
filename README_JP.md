# CrustGit

[🇺🇸 English](README.md)

OS にインストールされた `git.exe` を直接駆動する、軽量な Windows シェル拡張 GUI ラッパーです。

- **技術スタック**:
  - 言語・UI: Rust + `iced`
  - 標準レンダラー: `tiny-skia` ソフトウェアレンダラー
- **対応メニュー**: 旧コンテキストメニュー（クラシックコンテキストメニュー）専用

## 主な特徴

- **Git CLI 準拠**:
  - 実行方式: `libgit2` を使わず `git.exe` を直接実行
  - 互換性: フックや `worktree`・`submodule`・`sparse-checkout` を標準動作のまま処理
- **軽量 2 層構成**:
  - プロセス分離: エクスプローラー統合用 COM DLL（`crustgit_shell.dll`）と UI・Git 実行用 EXE（`crustgit.exe`）に分離
  - 省リソース設計: アイコンオーバーレイおよび常駐ポーリングを非実装
- **内蔵 Diff / Merge / Blame ビューア**:
  - ゼロコンフィグ利用: 外部ツール不要で導入直後から利用可能
  - 文字コード対応: UTF-8 / UTF-16 / Shift-JIS の自動判定と改行コード保持に対応
  - 外部ツール連携: Settings から Diff/Merge は **VS Code** / **WinMerge**、Blame は **`git gui blame`** へ切替可能
- **多言語・GUI 認証**:
  - 表示言語: EXE 側は日本語 / 英語に対応（OS の表示言語から自動判定し、Settings から切替可能）
  - 右クリックメニュー言語: 英語固定
  - GUI 認証: `GIT_ASKPASS` / `SSH_ASKPASS` によるパスワード入力ダイアログを搭載

## 主な機能・画面

- **右クリックメニュー**:
  - 非 Git フォルダ:
    - `Clone here...`
    - `Init repository...`
    - `Git Config`
    - `Settings`
    - `About`
  - Git フォルダ・背景:
    - `Branch/Tag`
    - `Fetch`
    - `Pull`
    - `Push`
    - `Cleanup`
    - `Changes`
    - `Submodules`
    - `Sparse Checkout`
    - `Logs`
    - `Rename...`
    - `Git Config`
    - `Settings`
    - `About`
    - 特殊状態時の表示: メニュー最上部に警告項目を表示
  - Git 内ファイル:
    - `Log`
    - `Blame`
    - `Rename...`
- **Changes 画面**:
  - 状態管理:
    - `Unmerged`
    - `Staged`
    - `Unstaged`
    - `Ignored`
  - 管理機能: 競合解決および Stash 管理
  - コミット操作: `Amend` / `New Branch` / `Commit & Push`
- **Logs 画面**:
  - 画面構成: 履歴・詳細・変更ファイルの 3 ペイン構成
  - 検索・フィルタ:
    - テキスト検索: `Message` / `Author` / `Hash` / `Path`
    - 日付フィルタ: 期間範囲指定
  - 履歴操作:
    - `Reset`
    - `Revert`
    - `Cherry-pick`
    - `Edit Message`
    - タグ操作
    - `Export`
- **Branch / Tag 画面**:
  - 管理対象: ローカルブランチ・リモートブランチ・タグの一覧管理
  - 参照操作:
    - `Switch`
    - `Merge`
    - `Fast-forward pull`
    - `Rename`
    - `Delete`
- **Submodules / Sparse Checkout / Git Config 画面**:
  - Submodules: サブモジュールの状態確認および `Init` / `Update`
  - Sparse Checkout: `Cone` / `Non-cone` のツリー設定
  - Git Config: `Active` / `Local` / `Global` / `System` の読み取り専用閲覧・検索・コピー・設定ファイル表示
- **コンソール付き実行画面**:
  - ログ描画: `Clone` / `Fetch` / `Pull` / `Push` / `Merge` / `Cleanup` の ANSI カラーログ表示
  - 安全確認: 実行前の `index.lock` 残留検知
- **内蔵ビューア**:
  - Unified 1 ペイン Diff
  - インライン 3 マージ（`zdiff3` 対応）
  - Submodule Diff 専用画面
  - 内蔵 Blame ビューア（経過時間ヒートマップ、親コミット遡及・リネーム追従、履歴ナビゲーション、テキスト検索・`:line` ジャンプ、Diff / Logs 連携）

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
      <sub><b>Clone 実行画面（コンソール付き実行画面）</b><br />URL からのディレクトリ名自動補完と <code>git.exe</code> のリアルタイム出力表示</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/setting01.png" alt="Settings 画面" /><br />
      <sub><b>Settings 画面</b><br />言語・テーマ設定、外部 Diff/Merge/Blame ツール設定、一時ファイル削除</sub>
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
| **コミット記号**（ハッシュ左側） | `●`（`circle-large-filled`） | 本流上の通常コミット |
| **コミット記号**（ハッシュ左側） | `◯`（`circle-large`） | 本流上のマージコミット |
| **コミット記号**（ハッシュ左側） | `•`（`circle-filled`） | 本線外の通常コミット |
| **コミット記号**（ハッシュ左側） | `◦`（`circle`） | 本線外のマージコミット |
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
  - 機能別の必要バージョン:
    - `switch`: 2.23+
    - `sparse-checkout`: 2.25+
    - `zdiff3`: 2.35+
    - `--remerge-diff`: 2.36+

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

1. Zip を管理者のみ書き込み可能なフォルダ（推奨: `C:\Program Files\CrustGit`）へ展開
   - フォルダ維持: `crustgit_shell.dll` が参照されるため、アンインストールまで移動・削除を禁止
   - 権限要件: `C:\Program Files\CrustGit` への展開には管理者権限が必要
   - 配置制限: 複数ユーザー環境では一般ユーザーが書き込み可能なフォルダへの配置を回避
2. **`register.bat`** を右クリックし、**「管理者として実行」** を選択
3. `CrustGit Shell Extension has been registered.` と表示されたら完了
   - Windows 11 の利用方法: 右クリックメニュー最下部の **「その他のオプションを表示」** または `Shift + F10` から起動

## アップデート方法（上書き更新）

1. 新バージョンのファイルを既存フォルダへ**上書きコピー**
   - 再登録不要: パスが変わらないため `register.bat` の再実行は不要
   - 権限要件: `C:\Program Files\CrustGit` 等に配置している場合は管理者権限で上書き
2. DLL がロックされて上書きできない場合、**`restart_explorer.bat`** の実行またはタスクマネージャーから **「エクスプローラー」を再起動** 後に上書き

## アンインストール方法

1. **`unregister.bat`** を右クリックし、**「管理者として実行」** を選択
2. 完了後にフォルダごと削除
   - 削除不可時の対処: **`restart_explorer.bat`** の実行または **「エクスプローラー」を再起動** 後に再削除

## 設定ファイルとログ

- **設定**: `%APPDATA%\CrustGit\settings.json`
  - 保存内容: 言語・テーマ・Diff/Merge/Blame ツール設定を保存
- **ログ**: `crustgit.log`（`crustgit.exe` と同階層）
  - フォールバック先: 書き込み権限がない場合は自動的に `%TEMP%\crustgit\crustgit.log` へ切替
  - ローテーション: 4MB 超過時に自動ローテーション
  - フォルダ参照: About 画面の `[Open Log Folder]` から現在使用中のログフォルダをオープン
- **一時ファイル**: `%TEMP%` 配下に作成
  - 対象ファイル:
    - 外部 Diff/Merge 連携用（`%TEMP%\crustgit\diff_tmp\`・`merge_tmp\`）
    - Reword / Sparse Checkout 実行用
    - 旧バージョンの `crustgit_export` 残留分
  - 削除方法: `Settings` 画面の `[一時ファイルを削除]` から即座に一括削除（ログファイルは保護）

## セキュリティ上の注意

- **配布 Zip の検証**:
  - チェックサム検証: リリースに添付された `SHA256SUMS.txt` とダウンロードした Zip の SHA-256 ハッシュ値を照合
  - ビルド来歴検証: GitHub CLI で GitHub Artifact Attestations を検証:
    ```bash
    gh attestation verify CrustGit-v<version>-win-x64.zip -R o-sho/crustgit
    ```
  - ※ 注意：GitHub Artifact Attestations は GitHub Actions 上で改ざんなくビルドされたことを証明します。Windows の Authenticode コード署名とは別物のため、SmartScreen の警告は抑制されません。
- **配置ディレクトリの権限境界（Binary Planting 対策）**:
  - 仕組み: `register.bat` はシステム全体のレジストリ（`HKCR\CLSID\...` および `HKLM\...\Shell Extensions\Approved`）へ `crustgit_shell.dll` のパスを登録
  - リスク: 一般ユーザーが書き込み可能なフォルダに配置すると、バイナリ差し替えにより管理者権限プロセスへ任意コードを読み込ませられる危険性あり
  - 推奨対策: 複数ユーザー環境やセキュリティ重視環境では、必ず `C:\Program Files\CrustGit` 等の**管理者のみ書き込み可能なディレクトリ**へ配置
    - 一般ユーザー利用: ログは `%TEMP%\crustgit\crustgit.log` へ自動フォールバックするため一般ユーザー権限のまま利用可能
- **信頼できないリポジトリを開く際のリスク**:
  - 前提: CrustGit は `libgit2` ではなく OS 上の `git.exe` を直接呼び出す **Git CLI ラッパー**
  - リスク: 信頼できないリポジトリを開いたり操作したりした場合、Git 本体の仕様によりリポジトリ内の設定やスクリプトが実行される危険性あり
    - 実行され得る設定・スクリプト: `.git/config` の `core.fsmonitor`・`core.sshCommand`・外部ドライバ、`.git/hooks` 等
  - 推奨対策: 信頼できるリポジトリのみをオープン
- **`dubious ownership` (`safe.directory`) 保護**:
  - 動作: 所有者が異なるリポジトリに対して Git が `dubious ownership` エラーを返した場合、バイパスせず画面に案内を表示
  - 注意: `safe.directory` への登録は内容を確認した安全なリポジトリに対してのみ実施
- **`git.exe` 探索パスの固定**:
  - 動作: 起動時に以下の場所から正規の `git.exe` の絶対パスを解決・固定して実行
    - `PATH`（`.` や相対パスを除外）
    - Windows 標準インストール先（`Program Files\Git\...` 等）
  - 目的: 対象リポジトリ内の偽装 `git.exe` が誤って実行されるリスクを低減
- **`%TEMP%` 配下の一時ファイル残存に関する注意**:
  - 仕様: 外部 Diff / Merge ツール連携用の一時ファイルは、次回起動時に 24 時間経過分を削除
  - 例外: Reword 用一時ファイルもプロセス強制終了時は残存する可能性あり
  - 推奨対策: 機密性の高いファイルを扱った後は、`Settings` 画面の **`[一時ファイルを削除]`** ボタンから即座にクリーンアップ

## トラブルシューティング

- **`dubious ownership` エラーが出る場合**:
  1. 画面の案内に従い、対象リポジトリのパスを確認
  2. 以下のコマンドを実行して対象リポジトリを信頼済みディレクトリに登録:
  ```cmd
  git config --global --add safe.directory "<リポジトリのパス>"
  ```
