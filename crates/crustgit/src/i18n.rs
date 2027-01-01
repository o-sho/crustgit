//! 超軽量多言語対応（i18n）モジュール。
//!
//! 外部クレートを使用せず、`Lang` と `TextKey` によるコンパイル時網羅チェック付きの
//! 翻訳関数 `tr` および OS UI 言語の自動判定を提供します。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lang {
    Ja,
    En,
}

impl Default for Lang {
    fn default() -> Self {
        detect_os_language()
    }
}

/// 初回起動時の OS 言語自動判定。
/// Windows では `GetUserDefaultUILanguage()` のプライマリ言語IDが `LANG_JAPANESE` (0x11) なら `Ja`、それ以外は `En`。
pub fn detect_os_language() -> Lang {
    #[cfg(target_os = "windows")]
    {
        // crustgit 本体に windows / windows-sys 依存を増やさずビルド時間と依存グラフを軽量に保つため、
        // シグネチャが不変の Win32 API のみを直接 FFI 宣言している。
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        let primary_lang = lang_id & 0x03FF;
        if primary_lang == 0x11 {
            return Lang::Ja;
        }
        Lang::En
    }
    #[cfg(not(target_os = "windows"))]
    {
        Lang::En
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKey {
    SpecialStatusLocked,
    SwitchAfterCreate,
    SwitchOverwriteLocalChanges,
    ForceDeleteButton,
    FastForwardPull,
    CreateLocalBranchNoSwitch,
    SwitchDetachedPreview,
    // 9.1 共通
    ConfirmIndexLock,
    // 9.2 コンソール
    CleanupWarning,
    CleanupIgnoredOnly,
    CleanupAllUntracked,
    CleanupHardReset,
    PushNoRemoteWarning,
    PushTagsLabel,
    PushSetUpstreamLabel,
    PushForceWarning,
    PullUncommittedBanner,
    PullAutostashBanner,
    // 9.3 Changes
    UnlockButton,
    NoChanges,
    AmendLabel,
    SectionStagedChanges,
    SectionUnstagedChanges,
    // Settings
    SettingsBuiltInViewer,
    // Changes 追加
    ConfirmDeleteTitle,
    ConfirmRevertTitle,
    ConfirmRevertMessage,
    ConfirmAbortTitle,
    AbortButton,
    RevertParentOnlyButton,
    RevertDiscardBothButton,
    ExternalToolNotConfigured,
    VsCodeNotDetected,
    WinMergeNotDetected,
    ConfirmOverwritePrompt,
    ConfirmAmendOverwriteTitle,
    ConfirmAmendOverwriteMessage,
    YesButton,
    NoButton,
    // Console 追加
    InitRepoDesc,
    FetchAllLabel,
    FetchPruneLabel,
    FetchPruneTagsLabel,
    FetchTagsLabel,
    FetchRecurseSubmodulesLabel,
    DeleteRemoteBranchWarning,
    CloneUrlRequired,
    CloneUrlInvalid,
    CloneDirNameInvalid,
    CloneDepthInvalid,
    CloneDepthMin,
    PushRemoteNameRequired,
    PushRemoteUrlRequired,
    PushRemoteUrlInvalid,
    InvalidRefName,
    InvalidRemoteName,
    ConfirmIndexLockTitle,
    ConfirmIndexLockExists,
    ConfirmForcePushTitle,
    RunPullRebaseButton,
    RunPullButton,
    CloneSubmodulesLabel,
    CloneSparseCheckoutLabel,
    FfOnlyLabel,
    PullRebaseLabel,
    PullAutostashLabel,
    PullRecurseSubmodulesLabel,
    PushForceWithLeaseLabel,
    MergeNoCommitLabel,
    MergeSquashLabel,
    // Stash 機能
    StashIncludeUntracked,
    StashKeepIndex,
    StashManagerEmpty,
    StashFilesEmpty,
    StashSelectPrompt,
    StashConflictBanner,
    StashDropConfirm,
    StashClearAllWarning,
    StashClearAllConfirm,
    StashBranchNameLabel,
    StashNoChangesToSave,
    // Ignored ファイル強制ステージング
    StageForceAddLabel,
    // 内蔵 Diff ビューア
    LargeFileSkipMessage,
    BinaryFileSkipMessage,
    // 内蔵 Merge ビューア
    LossyDecodeWarning,
    MalformedConflictWarning,
    ReloadWithZdiff3,
    ReloadZdiff3Tooltip,
    SaveAndStage,
    ReloadZdiff3Confirm,
    // Submodule
    SubmoduleModifiedContent,
    SubmoduleUntrackedContent,
    ConfirmRevertSubmoduleDiscard,
    SubmoduleNoPointerChange,
    SubmoduleNotInitialized,
    NoSubmodules,
    SubmoduleStatusSynced,
    SubmoduleStatusUninitialized,
    SubmoduleStatusModified,
    SubmoduleStatusConflict,
    SubmoduleInitTooltip,
    SubmoduleUpdateTooltip,
    SubmoduleRecursiveLabel,
    SubmoduleConflictResolvedTitle,
    SubmoduleConflictResolvedHint,
    SubmoduleUpdateRunButton,
    KeepAsIsButton,
    // Sparse Checkout 画面
    SparseCustomPatternsWarning,
    SparseConeModeLabel,
    SparseNonConeModeLabel,
    SparseEmptyTree,
    // Logs 画面
    ShowOutOfScope,
    ExitFocusedView,
    NoCommitsFound,
    LoadMoreCommits,
    DateRangeDialogTitle,
    DateRangeApply,
    DateRangePlaceholder,
    RewriteHistoryWarning,
    EditMessageUncommittedBlocked,
    EditMessageMergeCommitBlocked,
    EditMessageOtherAuthorWarning,
    SelectTagToDeleteTitle,
    ConfirmDeleteTag,
    DeleteTagAlsoRemote,
    ExportSelectFolderTitle,
    MergeResolutionOnly,
    NoMergeResolutionChanges,
    IncludeDiffFromPrevCommit,
    IncludeDiffFromPrevCommitTooltip,
    LogPathSearchTooltip,
    CommitHistoryEmpty,
    CopyLogButton,
    MessageHistoryButton,
    // 共通ボタン・ラベル
    YesLabel,
    NoLabel,
    ExecuteButton,
    RunningLabel,
    CompletedWithWarningsLabel,
    SuccessLabel,
    FailedLabel,
    CloseButton,
    CopyButton,
    CopiedLabel,
    ErrorLabel,
    NoticeTitle,
    LoadingLabel,
    CancelButton,
    SaveButton,
    DeleteButton,
    RefreshButton,
    ApplyButton,
    OpenLogFolderButton,
    AuthenticateButton,
    OverwriteButton,
    RenameButton,
    RenamePathTooltip,
    SettingsLanguageLabel,
    SettingsThemeLabel,
    SettingsThemeSystem,
    SettingsThemeDark,
    SettingsThemeLight,
    SettingsDiffMergeToolLabel,
    SettingsBlameToolLabel,
    SettingsBlameGitGui,
    SettingsNotDetected,
    SettingsTempFilesLabel,
    SettingsClearTempFilesButton,
    SettingsClearTempFilesNote,
    SettingsTempFilesNone,
    FilterFilesPlaceholder,
    CreateButton,
    DisableButton,
    DropButton,
    ClearAllButton,
    InitButton,
    UpdateButton,
    OpenChangesButton,
    OpenLogsButton,
    // Submodule Diff
    SubmoduleChangesButton,
    SubmoduleLogsButton,
    // Stash
    CreateStashTitle,
    StashMessageLabel,
    CreateBranchFromStashTitle,
    DropStashTitle,
    ClearAllStashesTitle,
    // Branch & Tag
    CreateNewBranchTitle,
    BranchNameLabel,
    NewNameLabel,
    RenameBranchTitle,
    DeleteBranchTitle,
    ForceDeleteBranchTitle,
    DeleteTagTitle,
    SingleBranchTooltip,
    FetchAllBranchesTitle,
    FetchAllBranchesConfirmButton,
    // Logs Actions
    RevertCommitsTitle,
    RevertButton,
    ResetHardWarning,
    ResetSoftOption,
    ResetMixedOption,
    ResetHardOption,
    CherryPickCommitsTitle,
    CherryPickButton,
    RestoreFilesTitle,
    RestoreButton,
    RestoreOverwriteWarning,
    TagNamePlaceholder,
    TagAnnotationPlaceholder,
    CreateTagPushNoRemote,
    CommitTitlePlaceholder,
    CommitMessagePlaceholder,
    BranchNamePlaceholder,
    // バリデーション・通知・空状態・エラー見出し
    CommitMessageEmptyError,
    UnresolvedConflictsCommitError,
    NoStagedFilesCommitError,
    BranchNameEmptyError,
    RevertMergeMainlineNote,
    NoCommitSelected,
    NoMatchingItems,
    RenameTargetOutsideRepo,
    OperationFailedTitle,
    ConfirmResolveCurrentMarkersTitle,
    ConfirmResolveCurrentMarkersMessage,
    ResolveAnywayButton,
    MergeTargetFileNotFound,
    UninitializedSubmoduleResolveCurrentError,
    // Logs Action Results
    ResultStatusSuccess,
    ResultStatusApplied,
    ResultStatusConflict,
    ResultStatusPartial,
    ResultStatusFailed,
    ResultStatusPending,
    ResultStatusInfo,
    ResultShowDetails,
    ResultHideDetails,
    CherryPickResultTitle,
    RevertResultTitle,
    ResetResultTitle,
    CreateBranchResultTitle,
    CreateTagResultTitle,
    DeleteTagResultTitle,
    RestoreFilesResultTitle,
    EditMessageResultTitle,
    ExportResultTitle,
    StepCreateLocalTag,
    StepPushTagToRemote,
    // Git Config
    GitConfigFilterPlaceholder,
    GitConfigEmpty,
    GitConfigNotGitRepo,
    GitConfigFileNotFound,
    // Blame ビューア
    BlameFindLabel,
    BlameSearchPlaceholder,
    BlameSelectedLabel,
    BlameParentButton,
    BlameViewDiffButton,
    BlameOpenInLogsButton,
    BlameMenuPreviousCommit,
    BlameMenuViewCommitDiff,
    BlameMenuOpenCommitInLogs,
    BlameMenuCopyCommitHash,
    BlameMenuCopyLine,
    BlameNotCommittedYet,
    BlameLineTooLongSkipMessage,
    BlameBackTooltip,
    BlameForwardTooltip,
    BlameReloadTooltip,
    // Context Menu 共通
    MenuDiff,
    MenuLog,
    MenuBlame,
    MenuStage,
    MenuUnstage,
    MenuMerge,
    MenuRevertChanges,
    MenuRevertCommit,
    MenuReset,
    MenuCherryPick,
    MenuSwitch,
    MenuPull,
    MenuPush,
    MenuApply,
    MenuPop,
    MenuDrop,
    MenuResolveOurs,
    MenuResolveTheirs,
    MenuResolveOursUpstream,
    MenuResolveTheirsCurrent,
    MenuResolveCurrent,
    MenuOpenInExplorer,
    MenuCopyFullPath,
    MenuCopyRelativePath,
    MenuCreateNewBranch,
    MenuEditMessage,
    MenuCreateTag,
    MenuDeleteTag,
    MenuShowSurroundingCommits,
    MenuShowMergedCommits,
    MenuCopyHash,
    MenuCopyDetails,
    MenuExport,
    MenuMergeIntoCurrent,
    MenuSwitchCreateLocalTrack,
    MenuPushToRemote,
    MenuCopyName,
    MenuCopyCommitInfo,
    MenuRename,
    MenuCreateBranchFromStash,
    MenuCopyKey,
    MenuCopyValue,
    MenuCopyKeyValue,
    MenuOpenConfigFileInExplorer,
}

pub fn tr(lang: Lang, key: TextKey) -> &'static str {
    match (lang, key) {
        (Lang::Ja, TextKey::CancelButton) => "キャンセル",
        (Lang::En, TextKey::CancelButton) => "Cancel",
        (Lang::Ja, TextKey::YesLabel) => "はい",
        (Lang::En, TextKey::YesLabel) => "Yes",
        (Lang::Ja, TextKey::NoLabel) => "いいえ",
        (Lang::En, TextKey::NoLabel) => "No",
        (Lang::Ja, TextKey::SaveButton) => "保存",
        (Lang::En, TextKey::SaveButton) => "Save",
        (Lang::Ja, TextKey::DeleteButton) => "削除",
        (Lang::En, TextKey::DeleteButton) => "Delete",
        (Lang::Ja, TextKey::RefreshButton) => "更新",
        (Lang::En, TextKey::RefreshButton) => "Refresh",
        (Lang::Ja, TextKey::ApplyButton) => "適用",
        (Lang::En, TextKey::ApplyButton) => "Apply",
        (Lang::Ja, TextKey::OpenLogFolderButton) => "ログフォルダを開く",
        (Lang::En, TextKey::OpenLogFolderButton) => "Open Log Folder",
        (Lang::Ja, TextKey::AuthenticateButton) => "認証",
        (Lang::En, TextKey::AuthenticateButton) => "Authenticate",
        (Lang::Ja, TextKey::OverwriteButton) => "上書き",
        (Lang::En, TextKey::OverwriteButton) => "Overwrite",
        (Lang::Ja, TextKey::RenameButton) => "リネーム",
        (Lang::En, TextKey::RenameButton) => "Rename",
        (Lang::Ja, TextKey::RenamePathTooltip) => {
            "リポジトリルートからの相対パスを入力してください。\n（例: 別フォルダへ移動する場合は \"src/new_name.txt\"）"
        }
        (Lang::En, TextKey::RenamePathTooltip) => {
            "Enter a path relative to the repository root.\n(e.g., \"src/new_name.txt\" to move to another folder)"
        }
        (Lang::Ja, TextKey::SettingsLanguageLabel) => "言語:",
        (Lang::En, TextKey::SettingsLanguageLabel) => "Language:",
        (Lang::Ja, TextKey::SettingsThemeLabel) => "テーマ:",
        (Lang::En, TextKey::SettingsThemeLabel) => "Theme:",
        (Lang::Ja, TextKey::SettingsThemeSystem) => "システム依存",
        (Lang::En, TextKey::SettingsThemeSystem) => "System",
        (Lang::Ja, TextKey::SettingsThemeDark) => "ダーク",
        (Lang::En, TextKey::SettingsThemeDark) => "Dark",
        (Lang::Ja, TextKey::SettingsThemeLight) => "ライト",
        (Lang::En, TextKey::SettingsThemeLight) => "Light",
        (Lang::Ja, TextKey::SettingsDiffMergeToolLabel) => "Diff / Merge ツール:",
        (Lang::En, TextKey::SettingsDiffMergeToolLabel) => "Diff / Merge Tool:",
        (Lang::Ja, TextKey::SettingsNotDetected) => "[未検出]",
        (Lang::En, TextKey::SettingsNotDetected) => "[Not Detected]",
        (Lang::Ja, TextKey::SettingsTempFilesLabel) => "一時ファイル:",
        (Lang::En, TextKey::SettingsTempFilesLabel) => "Temporary Files:",
        (Lang::Ja, TextKey::SettingsClearTempFilesButton) => "一時ファイルを削除",
        (Lang::En, TextKey::SettingsClearTempFilesButton) => "Clear Temp Files",
        (Lang::Ja, TextKey::SettingsClearTempFilesNote) => {
            "外部 Diff / Merge 等で %TEMP% に作成された一時ファイルを削除します（ログは保持）。"
        }
        (Lang::En, TextKey::SettingsClearTempFilesNote) => {
            "Deletes temporary files in %TEMP% created by external Diff/Merge, etc. (logs are kept)."
        }
        (Lang::Ja, TextKey::SettingsTempFilesNone) => "削除対象の一時ファイルはありません。",
        (Lang::En, TextKey::SettingsTempFilesNone) => "No temporary files to delete.",
        (Lang::Ja, TextKey::FilterFilesPlaceholder) => "ファイルを絞り込み...",
        (Lang::En, TextKey::FilterFilesPlaceholder) => "Filter files...",
        (Lang::Ja, TextKey::CreateButton) => "作成",
        (Lang::En, TextKey::CreateButton) => "Create",
        (Lang::Ja, TextKey::DisableButton) => "無効化",
        (Lang::En, TextKey::DisableButton) => "Disable",
        (Lang::Ja, TextKey::DropButton) => "破棄",
        (Lang::En, TextKey::DropButton) => "Drop",
        (Lang::Ja, TextKey::ClearAllButton) => "すべて削除",
        (Lang::En, TextKey::ClearAllButton) => "Clear All",
        (Lang::Ja, TextKey::InitButton) => "初期化",
        (Lang::En, TextKey::InitButton) => "Init",
        (Lang::Ja, TextKey::UpdateButton) => "更新",
        (Lang::En, TextKey::UpdateButton) => "Update",
        (Lang::Ja, TextKey::OpenChangesButton) => "Changes を開く",
        (Lang::En, TextKey::OpenChangesButton) => "Open Changes",
        (Lang::Ja, TextKey::OpenLogsButton) => "Logs を開く",
        (Lang::En, TextKey::OpenLogsButton) => "Open Logs",
        (Lang::Ja, TextKey::ExecuteButton) => "実行",
        (Lang::En, TextKey::ExecuteButton) => "Execute",
        (Lang::Ja, TextKey::RunningLabel) => "実行中...",
        (Lang::En, TextKey::RunningLabel) => "Running...",
        (Lang::Ja, TextKey::CompletedWithWarningsLabel) => "COMPLETED (警告あり)",
        (Lang::En, TextKey::CompletedWithWarningsLabel) => "COMPLETED (Warnings)",
        (Lang::Ja, TextKey::SuccessLabel) => "SUCCESS",
        (Lang::En, TextKey::SuccessLabel) => "SUCCESS",
        (Lang::Ja, TextKey::FailedLabel) => "FAILED",
        (Lang::En, TextKey::FailedLabel) => "FAILED",
        (Lang::Ja, TextKey::CopyLogButton) => "ログをコピー",
        (Lang::En, TextKey::CopyLogButton) => "Copy Log",
        (Lang::Ja, TextKey::CloseButton) => "閉じる",
        (Lang::En, TextKey::CloseButton) => "Close",
        (Lang::Ja, TextKey::CopyButton) => "コピー",
        (Lang::En, TextKey::CopyButton) => "Copy",
        (Lang::Ja, TextKey::CopiedLabel) => "コピーしました",
        (Lang::En, TextKey::CopiedLabel) => "Copied",
        (Lang::Ja, TextKey::ErrorLabel) => "エラー",
        (Lang::En, TextKey::ErrorLabel) => "Error",
        (Lang::Ja, TextKey::NoticeTitle) => "お知らせ",
        (Lang::En, TextKey::NoticeTitle) => "Notice",
        (Lang::Ja, TextKey::LoadingLabel) => "読み込み中...",
        (Lang::En, TextKey::LoadingLabel) => "Loading...",
        (Lang::Ja, TextKey::MessageHistoryButton) => "履歴",
        (Lang::En, TextKey::MessageHistoryButton) => "Message History",
        (Lang::Ja, TextKey::SpecialStatusLocked) => {
            "特殊状態中のため操作できません。Changes 画面で解決または中止してください"
        }
        (Lang::Ja, TextKey::CommitHistoryEmpty) => "記録されたコミットメッセージはありません。",
        (Lang::En, TextKey::CommitHistoryEmpty) => "No recorded commit messages.",
        (Lang::En, TextKey::SpecialStatusLocked) => {
            "Disabled during an ongoing operation. Resolve or abort in Changes."
        }
        (Lang::Ja, TextKey::SwitchAfterCreate) => "作成後に切り替える (Switch)",
        (Lang::En, TextKey::SwitchAfterCreate) => "Switch to new branch after creation",
        (Lang::Ja, TextKey::SwitchOverwriteLocalChanges) => {
            "未コミットの変更がブランチ切り替えにより上書きされるため中断されました。先に Commit または Stash してください。"
        }
        (Lang::En, TextKey::SwitchOverwriteLocalChanges) => {
            "Local changes would be overwritten by switching branches. Please commit or stash your changes first."
        }
        (Lang::Ja, TextKey::ForceDeleteButton) => "強制削除 (-D)",
        (Lang::En, TextKey::ForceDeleteButton) => "Force Delete (-D)",
        (Lang::Ja, TextKey::FastForwardPull) => "プル (Fast-forward)",
        (Lang::En, TextKey::FastForwardPull) => "Fast-forward pull",
        (Lang::Ja, TextKey::CreateLocalBranchNoSwitch) => "ローカルブランチを作成 (切り替えなし)",
        (Lang::En, TextKey::CreateLocalBranchNoSwitch) => "Create local branch",
        (Lang::Ja, TextKey::SwitchDetachedPreview) => "Detached HEAD で切り替え",
        (Lang::En, TextKey::SwitchDetachedPreview) => "Switch (Detached HEAD)",
        // 9.1 共通
        (Lang::Ja, TextKey::ConfirmIndexLock) => {
            "index.lock が存在します。他のGit操作が動作していなければ削除して続行しますか？"
        }
        (Lang::En, TextKey::ConfirmIndexLock) => {
            "index.lock exists. If no other Git process is running, delete it and continue?"
        }
        // 9.2 コンソール
        (Lang::Ja, TextKey::CleanupWarning) => "警告: 削除されたファイルは復元できません",
        (Lang::En, TextKey::CleanupWarning) => "Warning: Deleted files cannot be recovered.",
        (Lang::Ja, TextKey::CleanupIgnoredOnly) => "無視ファイルのみ削除 (git clean -fdX)",
        (Lang::En, TextKey::CleanupIgnoredOnly) => "Delete ignored files only (git clean -fdX)",
        (Lang::Ja, TextKey::CleanupAllUntracked) => "未追跡ファイルをすべて削除 (git clean -fdx)",
        (Lang::En, TextKey::CleanupAllUntracked) => "Delete all untracked files (git clean -fdx)",
        (Lang::Ja, TextKey::CleanupHardReset) => {
            "全削除 ＋ 変更を完全リセット (checkout HEAD & clean)"
        }
        (Lang::En, TextKey::CleanupHardReset) => {
            "Delete all & hard reset changes (checkout HEAD & clean)"
        }
        (Lang::Ja, TextKey::PushNoRemoteWarning) => "リモートリポジトリが登録されていません",
        (Lang::En, TextKey::PushNoRemoteWarning) => "No remote repository is configured.",
        (Lang::Ja, TextKey::PushTagsLabel) => "--tags (タグも含めてPushする)",
        (Lang::En, TextKey::PushTagsLabel) => "--tags (Include tags when pushing)",
        (Lang::Ja, TextKey::PushSetUpstreamLabel) => "--set-upstream (追跡ブランチを設定する)",
        (Lang::En, TextKey::PushSetUpstreamLabel) => {
            "--set-upstream (Set upstream tracking branch)"
        }
        (Lang::Ja, TextKey::PushForceWarning) => {
            "強制Pushはリモートの履歴を上書きします。続行しますか？"
        }
        (Lang::En, TextKey::PushForceWarning) => {
            "Force push will overwrite remote history. Continue?"
        }
        (Lang::Ja, TextKey::PullUncommittedBanner) => {
            "未コミットの変更があります。Pull前にStashすることを推奨します"
        }
        (Lang::En, TextKey::PullUncommittedBanner) => {
            "You have uncommitted changes. Consider stashing before pull."
        }
        (Lang::Ja, TextKey::PullAutostashBanner) => {
            "--autostash 有効: 変更を自動退避し Pull 後に復元します（復元時にコンフリクトが発生する場合があります）"
        }
        (Lang::En, TextKey::PullAutostashBanner) => {
            "--autostash enabled: changes will be stashed and popped automatically (conflicts may occur on pop)"
        }
        // 9.3 Changes
        (Lang::Ja, TextKey::UnlockButton) => "ロック解除",
        (Lang::En, TextKey::UnlockButton) => "Unlock",
        (Lang::Ja, TextKey::NoChanges) => "変更はありません",
        (Lang::En, TextKey::NoChanges) => "Working tree clean (No changes)",
        (Lang::Ja, TextKey::AmendLabel) => "Amend (直前コミットの修正)",
        (Lang::En, TextKey::AmendLabel) => "Amend (Modify previous commit)",
        (Lang::Ja, TextKey::SectionStagedChanges) => "ステージ済みの変更",
        (Lang::En, TextKey::SectionStagedChanges) => "Staged Changes",
        (Lang::Ja, TextKey::SectionUnstagedChanges) => "変更",
        (Lang::En, TextKey::SectionUnstagedChanges) => "Unstaged Changes",
        // Settings
        (Lang::Ja, TextKey::SettingsBuiltInViewer) => "Built-in (内蔵簡易ビューア)",
        (Lang::En, TextKey::SettingsBuiltInViewer) => "Built-in (Built-in viewer)",
        // Changes 追加
        (Lang::Ja, TextKey::ConfirmDeleteTitle) => "削除の確認",
        (Lang::En, TextKey::ConfirmDeleteTitle) => "Confirm Delete",
        (Lang::Ja, TextKey::ConfirmRevertTitle) => "変更を元に戻す確認",
        (Lang::En, TextKey::ConfirmRevertTitle) => "Confirm Revert",
        (Lang::Ja, TextKey::ConfirmRevertMessage) => {
            "選択したファイルの作業ツリーの変更を破棄して元に戻しますか？この操作は取り消せません。"
        }
        (Lang::En, TextKey::ConfirmRevertMessage) => {
            "Discard working tree changes for the selected file(s)? This cannot be undone."
        }
        (Lang::Ja, TextKey::ConfirmAbortTitle) => "操作の中止確認",
        (Lang::En, TextKey::ConfirmAbortTitle) => "Confirm Abort",
        (Lang::Ja, TextKey::ConfirmAmendOverwriteTitle) => "メッセージ上書き確認",
        (Lang::En, TextKey::ConfirmAmendOverwriteTitle) => "Confirm Overwrite",
        (Lang::Ja, TextKey::ConfirmAmendOverwriteMessage) => {
            "すでに入力されているコミットメッセージを直前のコミットメッセージで上書きしますか？"
        }
        (Lang::En, TextKey::ConfirmAmendOverwriteMessage) => {
            "Overwrite the existing commit message with the previous commit message?"
        }
        (Lang::Ja, TextKey::YesButton) => "はい (Yes)",
        (Lang::En, TextKey::YesButton) => "Yes",
        (Lang::Ja, TextKey::NoButton) => "いいえ (No)",
        (Lang::En, TextKey::NoButton) => "No",
        (Lang::Ja, TextKey::AbortButton) => "中止 (Abort)",
        (Lang::En, TextKey::AbortButton) => "Abort",
        (Lang::Ja, TextKey::RevertParentOnlyButton) => "親のみ戻す (Parent Only)",
        (Lang::En, TextKey::RevertParentOnlyButton) => "Parent Only",
        (Lang::Ja, TextKey::RevertDiscardBothButton) => "両方破棄 (Discard Both)",
        (Lang::En, TextKey::RevertDiscardBothButton) => "Discard Both",
        (Lang::Ja, TextKey::VsCodeNotDetected) => {
            "VS Code が検出されませんでした。Settings を確認してください"
        }
        (Lang::En, TextKey::VsCodeNotDetected) => {
            "VS Code was not detected. Please check Settings."
        }
        (Lang::Ja, TextKey::WinMergeNotDetected) => {
            "WinMerge が検出されませんでした。Settings を確認してください"
        }
        (Lang::En, TextKey::WinMergeNotDetected) => {
            "WinMerge was not detected. Please check Settings."
        }
        (Lang::Ja, TextKey::ConfirmOverwritePrompt) => {
            "移動先に既にファイルが存在します:\n{path}\n\n上書きしますか？"
        }
        (Lang::En, TextKey::ConfirmOverwritePrompt) => {
            "Destination already exists:\n{path}\n\nOverwrite it?"
        }
        (Lang::Ja, TextKey::ExternalToolNotConfigured) => {
            "外部 Diff/Merge ツールが設定されていません。Settings 画面で設定してください。"
        }
        (Lang::En, TextKey::ExternalToolNotConfigured) => {
            "External Diff/Merge tool is not configured. Please configure it in Settings."
        }
        // Console 追加
        (Lang::Ja, TextKey::InitRepoDesc) => "空の Git リポジトリを初期化します (git init)",
        (Lang::En, TextKey::InitRepoDesc) => "Initialize an empty Git repository (git init).",
        (Lang::Ja, TextKey::FetchAllLabel) => "--all (すべてのリモートから取得する)",
        (Lang::En, TextKey::FetchAllLabel) => "--all (fetch all remotes)",
        (Lang::Ja, TextKey::FetchPruneLabel) => "--prune (リモートで削除済みの追跡参照を掃除する)",
        (Lang::En, TextKey::FetchPruneLabel) => {
            "--prune (remove obsolete remote-tracking references)"
        }
        (Lang::Ja, TextKey::FetchPruneTagsLabel) => {
            "--prune-tags (リモートに存在しないローカルタグを削除する)"
        }
        (Lang::En, TextKey::FetchPruneTagsLabel) => {
            "--prune-tags (remove local tags absent on the remote)"
        }
        (Lang::Ja, TextKey::FetchTagsLabel) => "--tags (リモートからすべてのタグを取得する)",
        (Lang::En, TextKey::FetchTagsLabel) => "--tags (fetch all tags from the remote)",
        (Lang::Ja, TextKey::FetchRecurseSubmodulesLabel) => {
            "--recurse-submodules (サブモジュールも取得する)"
        }
        (Lang::En, TextKey::FetchRecurseSubmodulesLabel) => {
            "--recurse-submodules (Fetch submodules)"
        }
        (Lang::Ja, TextKey::DeleteRemoteBranchWarning) => {
            "警告: リモートリポジトリ上のブランチが削除されます"
        }
        (Lang::En, TextKey::DeleteRemoteBranchWarning) => {
            "Warning: This will delete the branch from the remote repository."
        }
        (Lang::Ja, TextKey::CloneUrlRequired) => "リポジトリ URL を入力してください。",
        (Lang::En, TextKey::CloneUrlRequired) => "Please enter a repository URL.",
        (Lang::Ja, TextKey::CloneUrlInvalid) => {
            "無効なリポジトリ URL です（http/https/ssh/git@ のみ対応、'-' 始まり・空白・制御文字は不可）。"
        }
        (Lang::En, TextKey::CloneUrlInvalid) => {
            "Invalid repository URL (only http/https/ssh/git@ allowed; leading '-', spaces, and control characters are rejected)."
        }
        (Lang::Ja, TextKey::CloneDirNameInvalid) => {
            "無効なフォルダ名です（'-' 始まり・パス区切り・'.' / '..'・制御文字は不可）。"
        }
        (Lang::En, TextKey::CloneDirNameInvalid) => {
            "Invalid directory name (leading '-', path separators, '.' / '..', and control characters are rejected)."
        }
        (Lang::Ja, TextKey::CloneDepthInvalid) => "Depth には正の整数を入力してください。",
        (Lang::En, TextKey::CloneDepthInvalid) => "Depth must be a positive integer.",
        (Lang::Ja, TextKey::CloneDepthMin) => "Depth は 1 以上を指定してください。",
        (Lang::En, TextKey::CloneDepthMin) => "Depth must be 1 or greater.",
        (Lang::Ja, TextKey::PushRemoteNameRequired) => "リモート名を入力してください。",
        (Lang::En, TextKey::PushRemoteNameRequired) => "Please enter a remote name.",
        (Lang::Ja, TextKey::PushRemoteUrlRequired) => "リモート URL を入力してください。",
        (Lang::En, TextKey::PushRemoteUrlRequired) => "Please enter a remote URL.",
        (Lang::Ja, TextKey::PushRemoteUrlInvalid) => {
            "無効なリモート URL です（http/https/ssh/git@ のみ対応、'-' 始まり・空白・制御文字は不可）。"
        }
        (Lang::En, TextKey::PushRemoteUrlInvalid) => {
            "Invalid remote URL (only http/https/ssh/git@ allowed; leading '-', spaces, and control characters are rejected)."
        }
        (Lang::Ja, TextKey::InvalidRefName) => {
            "無効なブランチ名／タグ名です（'-' 始まりや不正な文字は使用できません）。"
        }
        (Lang::En, TextKey::InvalidRefName) => {
            "Invalid branch or tag name (leading '-' and forbidden characters are not allowed)."
        }
        (Lang::Ja, TextKey::InvalidRemoteName) => {
            "無効なリモート名です（'-' 始まりや空白・'/' は使用できません）。"
        }
        (Lang::En, TextKey::InvalidRemoteName) => {
            "Invalid remote name (leading '-', whitespace, and '/' are not allowed)."
        }
        (Lang::Ja, TextKey::ConfirmIndexLockTitle) => "ロックファイル検知",
        (Lang::En, TextKey::ConfirmIndexLockTitle) => "Lock File Detected",
        (Lang::Ja, TextKey::ConfirmIndexLockExists) => "index.lock が存在します:",
        (Lang::En, TextKey::ConfirmIndexLockExists) => "index.lock exists:",
        (Lang::Ja, TextKey::ConfirmForcePushTitle) => "強制 Push の確認",
        (Lang::En, TextKey::ConfirmForcePushTitle) => "Confirm Force Push",
        (Lang::Ja, TextKey::RunPullRebaseButton) => "Pull --rebase を実行",
        (Lang::En, TextKey::RunPullRebaseButton) => "Run Pull --rebase",
        (Lang::Ja, TextKey::RunPullButton) => "Pull を実行",
        (Lang::En, TextKey::RunPullButton) => "Run Pull",
        (Lang::Ja, TextKey::CloneSubmodulesLabel) => {
            "--recurse-submodules (サブモジュールもクローン)"
        }
        (Lang::En, TextKey::CloneSubmodulesLabel) => "--recurse-submodules (Clone submodules)",
        (Lang::Ja, TextKey::CloneSparseCheckoutLabel) => {
            "--sparse (必要なフォルダだけを取得 / Sparse checkout)"
        }
        (Lang::En, TextKey::CloneSparseCheckoutLabel) => {
            "--sparse (Sparse checkout, fetch only needed folders)"
        }
        (Lang::Ja, TextKey::FfOnlyLabel) => "--ff-only (履歴を分岐させず直列に取り込む)",
        (Lang::En, TextKey::FfOnlyLabel) => "--ff-only (Fast-forward only, no merge commit)",
        (Lang::Ja, TextKey::PullRebaseLabel) => "--rebase (自分の変更を最新の上に積み直す)",
        (Lang::En, TextKey::PullRebaseLabel) => "--rebase (Replay local commits on top)",
        (Lang::Ja, TextKey::PullAutostashLabel) => {
            "--autostash (未コミットの変更を自動で退避・復元する)"
        }
        (Lang::En, TextKey::PullAutostashLabel) => {
            "--autostash (Automatically stash and pop local changes)"
        }
        (Lang::Ja, TextKey::PullRecurseSubmodulesLabel) => {
            "--recurse-submodules (サブモジュールも更新する)"
        }
        (Lang::En, TextKey::PullRecurseSubmodulesLabel) => {
            "--recurse-submodules (Update submodules)"
        }
        (Lang::Ja, TextKey::PushForceWithLeaseLabel) => "--force-with-lease (強制Push)",
        (Lang::En, TextKey::PushForceWithLeaseLabel) => "--force-with-lease (Force push)",
        (Lang::Ja, TextKey::MergeNoCommitLabel) => "--no-commit (取り込み後、コミットせず確認する)",
        (Lang::En, TextKey::MergeNoCommitLabel) => "--no-commit (Stage changes without committing)",
        (Lang::Ja, TextKey::MergeSquashLabel) => "--squash (相手の変更を1つにまとめて取り込む)",
        (Lang::En, TextKey::MergeSquashLabel) => "--squash (Combine commits into one)",
        // Stash 機能
        (Lang::Ja, TextKey::StashIncludeUntracked) => "-u (未追跡ファイルも含める)",
        (Lang::En, TextKey::StashIncludeUntracked) => "-u (Include untracked files)",
        (Lang::Ja, TextKey::StashKeepIndex) => "--keep-index (ステージ済みの変更を残す)",
        (Lang::En, TextKey::StashKeepIndex) => "--keep-index (Keep staged changes)",
        (Lang::Ja, TextKey::StashManagerEmpty) => "保存されている Stash はありません",
        (Lang::En, TextKey::StashManagerEmpty) => "No stashes found.",
        (Lang::Ja, TextKey::StashFilesEmpty) => "変更ファイルはありません",
        (Lang::En, TextKey::StashFilesEmpty) => "No changed files.",
        (Lang::Ja, TextKey::StashSelectPrompt) => "上のリストから Stash を選択してください",
        (Lang::En, TextKey::StashSelectPrompt) => "Select a stash from the list above.",
        (Lang::Ja, TextKey::StashConflictBanner) => {
            "コンフリクトが発生しました。Changes 画面で解決してください"
        }
        (Lang::En, TextKey::StashConflictBanner) => {
            "Conflicts occurred while applying stash. Please resolve them in Changes."
        }
        (Lang::Ja, TextKey::StashDropConfirm) => "選択した Stash を削除してもよろしいですか？",
        (Lang::En, TextKey::StashDropConfirm) => "Are you sure you want to drop this stash?",
        (Lang::Ja, TextKey::StashClearAllWarning) => {
            "警告: すべての Stash が完全に削除され、復元できません"
        }
        (Lang::En, TextKey::StashClearAllWarning) => {
            "Warning: All stashes will be permanently deleted and cannot be recovered."
        }
        (Lang::Ja, TextKey::StashClearAllConfirm) => {
            "すべての Stash を削除してもよろしいですか？ (git stash clear)"
        }
        (Lang::En, TextKey::StashClearAllConfirm) => {
            "Are you sure you want to clear all stashes? (git stash clear)"
        }
        (Lang::Ja, TextKey::StashBranchNameLabel) => "新しいブランチ名:",
        (Lang::En, TextKey::StashBranchNameLabel) => "New Branch Name:",
        (Lang::Ja, TextKey::StashNoChangesToSave) => {
            "保存する変更がありません（未追跡ファイルのみの場合は -u を有効にしてください）"
        }
        (Lang::En, TextKey::StashNoChangesToSave) => {
            "No local changes to save (enable -u to include untracked files)."
        }
        // Ignored ファイル強制ステージング
        (Lang::Ja, TextKey::StageForceAddLabel) => "変更を強制ステージ",
        (Lang::En, TextKey::StageForceAddLabel) => "Stage (Force add)",
        // 内蔵 Diff ビューア
        (Lang::Ja, TextKey::LargeFileSkipMessage) => {
            "ファイルサイズまたは1行の文字数が上限 (5MB / 10,000文字) を超えているため、外部ツールで確認してください"
        }
        (Lang::En, TextKey::LargeFileSkipMessage) => {
            "File exceeds size or line-length limit (5MB / 10,000 chars). Please use an external tool."
        }
        (Lang::Ja, TextKey::BinaryFileSkipMessage) => {
            "バイナリファイルの差分表示は内蔵ビューアではサポートされていません"
        }
        (Lang::En, TextKey::BinaryFileSkipMessage) => {
            "Binary file diff is not supported in the built-in viewer."
        }
        // 内蔵 Merge ビューア
        (Lang::Ja, TextKey::MalformedConflictWarning) => {
            "破損したコンフリクトマーカー（'>>>>>>>' 欠落）が検知されたため、保存は無効化されています"
        }
        (Lang::En, TextKey::MalformedConflictWarning) => {
            "Malformed conflict marker detected (missing '>>>>>>>'). Saving is disabled."
        }
        (Lang::Ja, TextKey::LossyDecodeWarning) => {
            "文字コードのデコードに失敗した箇所があるため、文字化け防止のため保存は無効化されています"
        }
        (Lang::En, TextKey::LossyDecodeWarning) => {
            "Lossy decode detected. Saving is disabled to prevent data corruption."
        }
        (Lang::Ja, TextKey::ReloadWithZdiff3) => "Base 付きでやり直す",
        (Lang::En, TextKey::ReloadWithZdiff3) => "Reload with Base (zdiff3)",
        (Lang::Ja, TextKey::ReloadZdiff3Tooltip) => {
            "作業ツリーのファイルを zdiff3 形式で再生成し、\n変更前の Base を表示します。\n※現在の未保存の編集内容は上書きされます。"
        }
        (Lang::En, TextKey::ReloadZdiff3Tooltip) => {
            "Recreates the working tree file in zdiff3 format\nto show the Base section.\n* Unsaved edits will be overwritten."
        }
        (Lang::Ja, TextKey::SaveAndStage) => "Save & Stage",
        (Lang::En, TextKey::SaveAndStage) => "Save & Stage",
        (Lang::Ja, TextKey::ReloadZdiff3Confirm) => {
            "現在の編集内容を破棄し、Base (zdiff3) 付きでコンフリクトを再読み込みしますか？"
        }
        (Lang::En, TextKey::ReloadZdiff3Confirm) => {
            "Discard current edits and reload conflicts with Base (zdiff3)?"
        }
        // Submodule
        (Lang::Ja, TextKey::SubmoduleModifiedContent) => "サブモジュール: 変更あり",
        (Lang::En, TextKey::SubmoduleModifiedContent) => "Submodule: modified content",
        (Lang::Ja, TextKey::NoSubmodules) => "このリポジトリにサブモジュールはありません。",
        (Lang::En, TextKey::NoSubmodules) => "No submodules found in this repository.",
        (Lang::Ja, TextKey::SubmoduleStatusSynced) => "同期済み",
        (Lang::En, TextKey::SubmoduleStatusSynced) => "Synced",
        (Lang::Ja, TextKey::SubmoduleStatusUninitialized) => "未初期化",
        (Lang::En, TextKey::SubmoduleStatusUninitialized) => "Uninitialized",
        (Lang::Ja, TextKey::SubmoduleStatusModified) => "変更あり",
        (Lang::En, TextKey::SubmoduleStatusModified) => "Modified",
        (Lang::Ja, TextKey::SubmoduleStatusConflict) => "競合",
        (Lang::En, TextKey::SubmoduleStatusConflict) => "Conflict",
        (Lang::Ja, TextKey::SubmoduleInitTooltip) => {
            "親リポジトリに記録されたコミットで初期化・同期します。"
        }
        (Lang::En, TextKey::SubmoduleInitTooltip) => {
            "Initialize and checkout the commit recorded in the parent repository."
        }
        (Lang::Ja, TextKey::SubmoduleUpdateTooltip) => {
            "各サブモジュールのリモート追跡ブランチの最新コミットへ更新します (--remote)。"
        }
        (Lang::En, TextKey::SubmoduleUpdateTooltip) => {
            "Fetch and checkout the latest commit from each submodule's remote branch (--remote)."
        }
        (Lang::Ja, TextKey::SubmoduleRecursiveLabel) => {
            "--recursive (入れ子のサブモジュールも対象にする)"
        }
        (Lang::En, TextKey::SubmoduleRecursiveLabel) => "--recursive (Include nested submodules)",
        (Lang::Ja, TextKey::SparseCustomPatternsWarning) => {
            "カスタムパターン (*, ?, ! 等) が検出されました。このまま適用すると既存パターンが上書きされます。"
        }
        (Lang::En, TextKey::SparseCustomPatternsWarning) => {
            "Custom patterns (*, ?, !, etc.) detected; applying will overwrite them."
        }
        (Lang::Ja, TextKey::SparseConeModeLabel) => "Cone (フォルダ単位)",
        (Lang::En, TextKey::SparseConeModeLabel) => "Cone (Folders only)",
        (Lang::Ja, TextKey::SparseNonConeModeLabel) => "Non-cone (フォルダ＋ファイル)",
        (Lang::En, TextKey::SparseNonConeModeLabel) => "Non-cone (Folders & Files)",
        (Lang::Ja, TextKey::SparseEmptyTree) => "リポジトリにファイルまたはコミットがありません。",
        (Lang::En, TextKey::SparseEmptyTree) => "No files or commits found in this repository.",
        (Lang::Ja, TextKey::SubmoduleUntrackedContent) => "サブモジュール: 未追跡ファイルあり",
        (Lang::En, TextKey::SubmoduleUntrackedContent) => "Submodule: untracked content",
        (Lang::Ja, TextKey::ConfirmRevertSubmoduleDiscard) => {
            "サブモジュール '{path}' 内に未コミットの変更があります。サブモジュール内部の変更も破棄しますか？"
        }
        (Lang::En, TextKey::ConfirmRevertSubmoduleDiscard) => {
            "Submodule '{path}' has uncommitted changes. Discard local changes inside the submodule as well?"
        }
        (Lang::Ja, TextKey::SubmoduleNoPointerChange) => "(参照コミットの変更なし)",
        (Lang::En, TextKey::SubmoduleNoPointerChange) => "(No pointer change)",
        (Lang::Ja, TextKey::SubmoduleNotInitialized) => {
            "サブモジュールが未初期化、またはディレクトリが存在しません"
        }
        (Lang::En, TextKey::SubmoduleNotInitialized) => {
            "Submodule is not initialized or directory does not exist."
        }
        // Logs 画面
        (Lang::Ja, TextKey::ShowOutOfScope) => {
            "スコープ外（開いているフォルダ外）の変更ファイルも表示する"
        }
        (Lang::En, TextKey::ShowOutOfScope) => "Show files outside current folder",
        (Lang::Ja, TextKey::ExitFocusedView) => "絞り込み解除",
        (Lang::En, TextKey::ExitFocusedView) => "Exit Focused View",
        (Lang::Ja, TextKey::NoCommitsFound) => "該当するコミットが見つかりません",
        (Lang::En, TextKey::NoCommitsFound) => "No matching commits found.",
        (Lang::Ja, TextKey::MergeResolutionOnly) => "マージ時の手動修正のみ表示",
        (Lang::En, TextKey::MergeResolutionOnly) => "Show manual merge edits only",
        (Lang::Ja, TextKey::NoMergeResolutionChanges) => {
            "マージ時の手動修正はありません（自動マージのみ）"
        }
        (Lang::En, TextKey::NoMergeResolutionChanges) => {
            "No manual edits in this merge commit (clean merge)."
        }
        (Lang::Ja, TextKey::IncludeDiffFromPrevCommit) => "直前のコミットからの差分も含める",
        (Lang::En, TextKey::IncludeDiffFromPrevCommit) => "Include diff from previous commit",
        (Lang::Ja, TextKey::IncludeDiffFromPrevCommitTooltip) => {
            "OFFの場合は2点間の差分が表示されます"
        }
        (Lang::En, TextKey::IncludeDiffFromPrevCommitTooltip) => {
            "When unchecked, shows the diff directly between the two commits."
        }
        (Lang::Ja, TextKey::LogPathSearchTooltip) => {
            "パス検索: *（任意の文字列）・?（任意の1文字）を使用可能。\nワイルドカード未指定時は部分一致。大文字・小文字を区別せず、\\ と / の両方に対応します。"
        }
        (Lang::En, TextKey::LogPathSearchTooltip) => {
            "Path search: supports * (any chars) and ? (single char).\nWithout wildcards, matches substrings. Case-insensitive; both \\ and / are accepted."
        }
        (Lang::Ja, TextKey::LoadMoreCommits) => "さらに読み込む (+1000件)",
        (Lang::En, TextKey::LoadMoreCommits) => "Load more (+1000)",
        (Lang::Ja, TextKey::DateRangeDialogTitle) => "日付範囲の選択",
        (Lang::En, TextKey::DateRangeDialogTitle) => "Select Date Range",
        (Lang::Ja, TextKey::DateRangeApply) => "適用",
        (Lang::En, TextKey::DateRangeApply) => "Apply",
        (Lang::Ja, TextKey::DateRangePlaceholder) => "yyyy/MM/dd (指定なし)",
        (Lang::En, TextKey::DateRangePlaceholder) => "yyyy/MM/dd (No limit)",
        (Lang::Ja, TextKey::RewriteHistoryWarning) => {
            "対象のコミットは既にリモートへプッシュ済みです。履歴を改変するとハッシュが変わり、次回Push時に --force-with-lease が必要になります。続行しますか？"
        }
        (Lang::En, TextKey::RewriteHistoryWarning) => {
            "Selected commit(s) are already pushed to remote. Rewriting history will change commit hashes and require --force-with-lease on push. Continue?"
        }
        (Lang::Ja, TextKey::EditMessageUncommittedBlocked) => {
            "未コミットの変更があるため過去のコミットメッセージを編集できません。先に Commit または Stash してください"
        }
        (Lang::En, TextKey::EditMessageUncommittedBlocked) => {
            "Cannot edit a past commit message while you have uncommitted changes. Please commit or stash first."
        }
        (Lang::Ja, TextKey::EditMessageMergeCommitBlocked) => {
            "対象範囲にマージコミットが含まれているため、過去のコミットメッセージを編集できません"
        }
        (Lang::En, TextKey::EditMessageMergeCommitBlocked) => {
            "Cannot edit a past commit message across a merge commit."
        }
        (Lang::Ja, TextKey::EditMessageOtherAuthorWarning) => {
            "作成者 ({author}) が現在の Git ユーザーと異なります"
        }
        (Lang::En, TextKey::EditMessageOtherAuthorWarning) => {
            "Author ({author}) differs from current Git user."
        }
        (Lang::Ja, TextKey::SelectTagToDeleteTitle) => "削除するタグの選択",
        (Lang::En, TextKey::SelectTagToDeleteTitle) => "Select Tag to Delete",
        (Lang::Ja, TextKey::ConfirmDeleteTag) => "タグ '{name}' を削除してもよろしいですか？",
        (Lang::En, TextKey::ConfirmDeleteTag) => "Are you sure you want to delete tag '{name}'?",
        (Lang::Ja, TextKey::DeleteTagAlsoRemote) => "リモートからも削除する ({remote})",
        (Lang::En, TextKey::DeleteTagAlsoRemote) => "Also delete from remote ({remote})",
        (Lang::Ja, TextKey::ExportSelectFolderTitle) => "エクスポート先フォルダを選択",
        (Lang::En, TextKey::ExportSelectFolderTitle) => "Select Export Destination Folder",
        // Submodule Diff
        (Lang::Ja, TextKey::SubmoduleChangesButton) => "Submodule 変更",
        (Lang::En, TextKey::SubmoduleChangesButton) => "Submodule Changes",
        (Lang::Ja, TextKey::SubmoduleLogsButton) => "Submodule ログ",
        (Lang::En, TextKey::SubmoduleLogsButton) => "Submodule Logs",
        (Lang::Ja, TextKey::SubmoduleConflictResolvedTitle) => "サブモジュールの競合を解消",
        (Lang::En, TextKey::SubmoduleConflictResolvedTitle) => "Submodule Conflict Resolved",
        (Lang::Ja, TextKey::SubmoduleConflictResolvedHint) => {
            "インデックス上のサブモジュール参照を更新しました。サブモジュール実体（作業ツリー）は以前のコミットを指しているため、Unstaged に変更が残ります。\nサブモジュール実体も同期（git submodule update）しますか？"
        }
        (Lang::En, TextKey::SubmoduleConflictResolvedHint) => {
            "Updated the submodule reference in the index. The submodule working tree still points to the previous commit and remains as an unstaged change.\nDo you want to synchronize the submodule working tree (git submodule update)?"
        }
        (Lang::Ja, TextKey::SubmoduleUpdateRunButton) => "Submodule Update を実行",
        (Lang::En, TextKey::SubmoduleUpdateRunButton) => "Run Submodule Update",
        (Lang::Ja, TextKey::KeepAsIsButton) => "そのままにする",
        (Lang::En, TextKey::KeepAsIsButton) => "Keep As Is",
        // Stash
        (Lang::Ja, TextKey::CreateStashTitle) => "Stash の作成",
        (Lang::En, TextKey::CreateStashTitle) => "Create Stash",
        (Lang::Ja, TextKey::StashMessageLabel) => "メッセージ:",
        (Lang::En, TextKey::StashMessageLabel) => "Message:",
        (Lang::Ja, TextKey::CreateBranchFromStashTitle) => "Stash からブランチ作成",
        (Lang::En, TextKey::CreateBranchFromStashTitle) => "Create Branch from Stash",
        (Lang::Ja, TextKey::DropStashTitle) => "Stash の削除",
        (Lang::En, TextKey::DropStashTitle) => "Drop Stash",
        (Lang::Ja, TextKey::ClearAllStashesTitle) => "すべての Stash を削除",
        (Lang::En, TextKey::ClearAllStashesTitle) => "Clear All Stashes",
        // Branch & Tag
        (Lang::Ja, TextKey::CreateNewBranchTitle) => "新規ブランチ作成",
        (Lang::En, TextKey::CreateNewBranchTitle) => "Create New Branch",
        (Lang::Ja, TextKey::BranchNameLabel) => "ブランチ名:",
        (Lang::En, TextKey::BranchNameLabel) => "Branch Name:",
        (Lang::Ja, TextKey::NewNameLabel) => "新しい名前:",
        (Lang::En, TextKey::NewNameLabel) => "New Name:",
        (Lang::Ja, TextKey::RenameBranchTitle) => "ブランチ名の変更",
        (Lang::En, TextKey::RenameBranchTitle) => "Rename Branch",
        (Lang::Ja, TextKey::DeleteBranchTitle) => "ブランチの削除",
        (Lang::En, TextKey::DeleteBranchTitle) => "Delete Branch",
        (Lang::Ja, TextKey::ForceDeleteBranchTitle) => "ブランチの強制削除",
        (Lang::En, TextKey::ForceDeleteBranchTitle) => "Force Delete Branch",
        (Lang::Ja, TextKey::DeleteTagTitle) => "タグの削除",
        (Lang::En, TextKey::DeleteTagTitle) => "Delete Tag",
        (Lang::Ja, TextKey::SingleBranchTooltip) => {
            "指定ブランチ／タグのみ取得する設定のため、他のリモートブランチは表示されません"
        }
        (Lang::En, TextKey::SingleBranchTooltip) => {
            "Configured to fetch a single branch/tag only; other remote branches are hidden."
        }
        (Lang::Ja, TextKey::FetchAllBranchesTitle) => "全リモートブランチの取得",
        (Lang::En, TextKey::FetchAllBranchesTitle) => "Fetch All Branches",
        (Lang::Ja, TextKey::FetchAllBranchesConfirmButton) => "解除して Fetch",
        (Lang::En, TextKey::FetchAllBranchesConfirmButton) => "Reset & Fetch",
        // Logs Actions
        (Lang::Ja, TextKey::RevertCommitsTitle) => "コミットを取り消す (Revert)",
        (Lang::En, TextKey::RevertCommitsTitle) => "Revert Commits",
        (Lang::Ja, TextKey::RevertButton) => "取り消す (Revert)",
        (Lang::En, TextKey::RevertButton) => "Revert",
        (Lang::Ja, TextKey::ResetHardWarning) => {
            "警告: Hard リセットは未コミットの変更をすべて破棄します！"
        }
        (Lang::En, TextKey::ResetHardWarning) => {
            "Warning: Hard reset will discard all uncommitted changes!"
        }
        (Lang::Ja, TextKey::ResetSoftOption) => "Soft (--soft: ステージングと作業ツリーを保持)",
        (Lang::En, TextKey::ResetSoftOption) => "Soft (--soft: keep staged & working tree)",
        (Lang::Ja, TextKey::ResetMixedOption) => {
            "Mixed (--mixed: ステージング解除、作業ツリーは保持)"
        }
        (Lang::En, TextKey::ResetMixedOption) => {
            "Mixed (--mixed: unstage changes, keep working tree)"
        }
        (Lang::Ja, TextKey::ResetHardOption) => "Hard (--hard: すべての変更を破棄)",
        (Lang::En, TextKey::ResetHardOption) => "Hard (--hard: discard all changes)",
        (Lang::Ja, TextKey::CherryPickCommitsTitle) => "コミットをチェリーピック",
        (Lang::En, TextKey::CherryPickCommitsTitle) => "Cherry-pick Commits",
        (Lang::Ja, TextKey::CherryPickButton) => "チェリーピック",
        (Lang::En, TextKey::CherryPickButton) => "Cherry-pick",
        (Lang::Ja, TextKey::RestoreFilesTitle) => "このコミットの状態へ復元",
        (Lang::En, TextKey::RestoreFilesTitle) => "Restore to this commit",
        (Lang::Ja, TextKey::RestoreButton) => "復元",
        (Lang::En, TextKey::RestoreButton) => "Restore",
        (Lang::Ja, TextKey::RestoreOverwriteWarning) => {
            "注意: 作業ツリーに未コミットの変更がある場合、選択コミットの内容で上書きされステージングされます。"
        }
        (Lang::En, TextKey::RestoreOverwriteWarning) => {
            "Warning: Uncommitted changes in the working tree will be overwritten and staged."
        }
        (Lang::Ja, TextKey::TagNamePlaceholder) => "タグ名 (ASCII)...",
        (Lang::En, TextKey::TagNamePlaceholder) => "Tag name (ASCII)...",
        (Lang::Ja, TextKey::TagAnnotationPlaceholder) => "注釈メッセージ (任意)...",
        (Lang::En, TextKey::TagAnnotationPlaceholder) => "Annotation message (optional)...",
        (Lang::Ja, TextKey::CreateTagPushNoRemote) => {
            "作成後にリモートへ Push する (リモート未登録)"
        }
        (Lang::En, TextKey::CreateTagPushNoRemote) => "Create & Push to remote (no remote)",
        (Lang::Ja, TextKey::CommitTitlePlaceholder) => "コミットタイトル...",
        (Lang::En, TextKey::CommitTitlePlaceholder) => "Commit title...",
        (Lang::Ja, TextKey::CommitMessagePlaceholder) => "コミットメッセージ...",
        (Lang::En, TextKey::CommitMessagePlaceholder) => "Commit message...",
        (Lang::Ja, TextKey::BranchNamePlaceholder) => "ブランチ名 (ASCII)...",
        (Lang::En, TextKey::BranchNamePlaceholder) => "Branch name (ASCII)...",
        // バリデーション・通知・空状態・エラー見出し
        (Lang::Ja, TextKey::CommitMessageEmptyError) => "コミットメッセージを入力してください。",
        (Lang::En, TextKey::CommitMessageEmptyError) => "Commit message cannot be empty.",
        (Lang::Ja, TextKey::UnresolvedConflictsCommitError) => {
            "コミットする前にすべてのコンフリクトを解決してください。"
        }
        (Lang::En, TextKey::UnresolvedConflictsCommitError) => {
            "Resolve all conflicts before committing."
        }
        (Lang::Ja, TextKey::NoStagedFilesCommitError) => {
            "コミット対象のステージ済みファイルがありません。"
        }
        (Lang::En, TextKey::NoStagedFilesCommitError) => "No staged files to commit.",
        (Lang::Ja, TextKey::BranchNameEmptyError) => "ブランチ名を入力してください。",
        (Lang::En, TextKey::BranchNameEmptyError) => "Branch name cannot be empty.",
        (Lang::Ja, TextKey::RevertMergeMainlineNote) => {
            "注意: マージコミットは主親 (parent 1, -m 1) を基準に取り消します。"
        }
        (Lang::En, TextKey::RevertMergeMainlineNote) => {
            "Note: Merge commit(s) will use mainline parent 1 (-m 1)."
        }
        (Lang::Ja, TextKey::NoCommitSelected) => "コミットが選択されていません",
        (Lang::En, TextKey::NoCommitSelected) => "No commit selected",
        (Lang::Ja, TextKey::NoMatchingItems) => "一致する項目がありません。",
        (Lang::En, TextKey::NoMatchingItems) => "No matching items.",
        (Lang::Ja, TextKey::RenameTargetOutsideRepo) => {
            "移動先のパスはリポジトリ内に指定してください。"
        }
        (Lang::En, TextKey::RenameTargetOutsideRepo) => {
            "Target path must stay within the repository."
        }
        (Lang::Ja, TextKey::OperationFailedTitle) => "操作に失敗しました",
        (Lang::En, TextKey::OperationFailedTitle) => "Operation Failed",
        // Logs Action Results
        (Lang::Ja, TextKey::ResultStatusSuccess) => "成功",
        (Lang::En, TextKey::ResultStatusSuccess) => "Success",
        (Lang::Ja, TextKey::ResultStatusApplied) => "適用済み",
        (Lang::En, TextKey::ResultStatusApplied) => "Applied",
        (Lang::Ja, TextKey::ResultStatusConflict) => "コンフリクト",
        (Lang::En, TextKey::ResultStatusConflict) => "Conflict",
        (Lang::Ja, TextKey::ResultStatusPartial) => "一部完了",
        (Lang::En, TextKey::ResultStatusPartial) => "Partial",
        (Lang::Ja, TextKey::ResultStatusFailed) => "失敗",
        (Lang::En, TextKey::ResultStatusFailed) => "Failed",
        (Lang::Ja, TextKey::ResultStatusPending) => "未実行",
        (Lang::En, TextKey::ResultStatusPending) => "Pending",
        (Lang::Ja, TextKey::ResultStatusInfo) => "情報",
        (Lang::En, TextKey::ResultStatusInfo) => "Info",
        (Lang::Ja, TextKey::ResultShowDetails) => "詳細出力を表示",
        (Lang::En, TextKey::ResultShowDetails) => "Show Details",
        (Lang::Ja, TextKey::ResultHideDetails) => "詳細出力を隠す",
        (Lang::En, TextKey::ResultHideDetails) => "Hide Details",
        (Lang::Ja, TextKey::CherryPickResultTitle) => "チェリーピック結果",
        (Lang::En, TextKey::CherryPickResultTitle) => "Cherry-pick Result",
        (Lang::Ja, TextKey::RevertResultTitle) => "Revert 結果",
        (Lang::En, TextKey::RevertResultTitle) => "Revert Result",
        (Lang::Ja, TextKey::ResetResultTitle) => "Reset 結果",
        (Lang::En, TextKey::ResetResultTitle) => "Reset Result",
        (Lang::Ja, TextKey::CreateBranchResultTitle) => "ブランチ作成結果",
        (Lang::En, TextKey::CreateBranchResultTitle) => "Create Branch Result",
        (Lang::Ja, TextKey::CreateTagResultTitle) => "タグ作成結果",
        (Lang::En, TextKey::CreateTagResultTitle) => "Create Tag Result",
        (Lang::Ja, TextKey::DeleteTagResultTitle) => "タグ削除結果",
        (Lang::En, TextKey::DeleteTagResultTitle) => "Delete Tag Result",
        (Lang::Ja, TextKey::RestoreFilesResultTitle) => "ファイル復元結果",
        (Lang::En, TextKey::RestoreFilesResultTitle) => "Restore Files Result",
        (Lang::Ja, TextKey::EditMessageResultTitle) => "メッセージ編集結果",
        (Lang::En, TextKey::EditMessageResultTitle) => "Edit Message Result",
        (Lang::Ja, TextKey::ExportResultTitle) => "エクスポート結果",
        (Lang::En, TextKey::ExportResultTitle) => "Export Result",
        (Lang::Ja, TextKey::StepCreateLocalTag) => "ローカルタグ作成",
        (Lang::En, TextKey::StepCreateLocalTag) => "Create local tag",
        (Lang::Ja, TextKey::StepPushTagToRemote) => "リモートへ Push",
        (Lang::En, TextKey::StepPushTagToRemote) => "Push to remote",
        (Lang::Ja, TextKey::ConfirmResolveCurrentMarkersTitle) => {
            "コンフリクトマーカーが残っています"
        }
        (Lang::En, TextKey::ConfirmResolveCurrentMarkersTitle) => "Conflict Markers Remaining",
        (Lang::Ja, TextKey::ConfirmResolveCurrentMarkersMessage) => {
            "以下のファイルにコンフリクトマーカー（<<<<<<< / ======= / >>>>>>>）が残っています。このまま解決済みとしてステージングしますか？"
        }
        (Lang::En, TextKey::ConfirmResolveCurrentMarkersMessage) => {
            "The following file(s) still contain conflict markers (<<<<<<< / ======= / >>>>>>>). Stage them as resolved anyway?"
        }
        (Lang::Ja, TextKey::ResolveAnywayButton) => "このまま解決",
        (Lang::En, TextKey::ResolveAnywayButton) => "Resolve Anyway",
        (Lang::Ja, TextKey::MergeTargetFileNotFound) => {
            "マージ対象のファイルが作業ツリーに存在しません。Resolve Ours / Theirs / Current で解決してください。"
        }
        (Lang::En, TextKey::MergeTargetFileNotFound) => {
            "Target file does not exist in the working tree. Use Resolve Ours / Theirs / Current instead."
        }
        (Lang::Ja, TextKey::UninitializedSubmoduleResolveCurrentError) => {
            "未初期化のサブモジュール（ディレクトリのみ存在）は Resolve Current で解決できません。Resolve Ours または Resolve Theirs を使用してください。"
        }
        (Lang::En, TextKey::UninitializedSubmoduleResolveCurrentError) => {
            "Uninitialized submodule(s) cannot be resolved with Resolve Current. Use Resolve Ours or Resolve Theirs instead."
        }
        // Git Config
        (Lang::Ja, TextKey::GitConfigFilterPlaceholder) => "キーまたは値で絞り込み...",
        (Lang::En, TextKey::GitConfigFilterPlaceholder) => "Filter by key or value...",
        (Lang::Ja, TextKey::GitConfigEmpty) => "このスコープに設定項目はありません。",
        (Lang::En, TextKey::GitConfigEmpty) => "No configuration entries in this scope.",
        (Lang::Ja, TextKey::GitConfigNotGitRepo) => {
            "このフォルダは Git リポジトリではないため、Local 設定はありません。"
        }
        (Lang::En, TextKey::GitConfigNotGitRepo) => {
            "Not a Git repository. Local configuration is unavailable."
        }
        (Lang::Ja, TextKey::GitConfigFileNotFound) => "設定ファイルが見つかりません。",
        (Lang::En, TextKey::GitConfigFileNotFound) => "Configuration file not found.",
        // Context Menu 共通
        (Lang::Ja, TextKey::MenuDiff) => "差分を表示",
        (Lang::En, TextKey::MenuDiff) => "Diff",
        (Lang::Ja, TextKey::MenuLog) => "履歴を表示",
        (Lang::En, TextKey::MenuLog) => "Log",
        (Lang::Ja, TextKey::MenuBlame) => "Blame を表示",
        (Lang::En, TextKey::MenuBlame) => "Blame",
        (Lang::Ja, TextKey::MenuStage) => "変更をステージ",
        (Lang::En, TextKey::MenuStage) => "Stage",
        (Lang::Ja, TextKey::MenuUnstage) => "ステージを解除",
        (Lang::En, TextKey::MenuUnstage) => "Unstage",
        (Lang::Ja, TextKey::MenuMerge) => "マージで解決",
        (Lang::En, TextKey::MenuMerge) => "Merge",
        (Lang::Ja, TextKey::MenuRevertChanges) => "変更を破棄",
        (Lang::En, TextKey::MenuRevertChanges) => "Revert",
        (Lang::Ja, TextKey::MenuRevertCommit) => "コミットを打ち消す (Revert)",
        (Lang::En, TextKey::MenuRevertCommit) => "Revert",
        (Lang::Ja, TextKey::MenuReset) => "このコミットにリセット",
        (Lang::En, TextKey::MenuReset) => "Reset",
        (Lang::Ja, TextKey::MenuCherryPick) => "チェリーピック",
        (Lang::En, TextKey::MenuCherryPick) => "Cherry-pick",
        (Lang::Ja, TextKey::MenuSwitch) => "ブランチを切り替え",
        (Lang::En, TextKey::MenuSwitch) => "Switch",
        (Lang::Ja, TextKey::MenuPull) => "プル...",
        (Lang::En, TextKey::MenuPull) => "Pull...",
        (Lang::Ja, TextKey::MenuPush) => "プッシュ...",
        (Lang::En, TextKey::MenuPush) => "Push...",
        (Lang::Ja, TextKey::MenuApply) => "スタッシュを適用",
        (Lang::En, TextKey::MenuApply) => "Apply",
        (Lang::Ja, TextKey::MenuPop) => "スタッシュをポップ",
        (Lang::En, TextKey::MenuPop) => "Pop",
        (Lang::Ja, TextKey::MenuDrop) => "スタッシュを削除",
        (Lang::En, TextKey::MenuDrop) => "Drop",
        (Lang::Ja, TextKey::MenuResolveOurs) => "Ours で解決",
        (Lang::En, TextKey::MenuResolveOurs) => "Resolve Ours",
        (Lang::Ja, TextKey::MenuResolveTheirs) => "Theirs で解決",
        (Lang::En, TextKey::MenuResolveTheirs) => "Resolve Theirs",
        (Lang::Ja, TextKey::MenuResolveOursUpstream) => "Ours (Upstream) で解決",
        (Lang::En, TextKey::MenuResolveOursUpstream) => "Resolve Ours (Upstream)",
        (Lang::Ja, TextKey::MenuResolveTheirsCurrent) => "Theirs (Current) で解決",
        (Lang::En, TextKey::MenuResolveTheirsCurrent) => "Resolve Theirs (Current)",
        (Lang::Ja, TextKey::MenuResolveCurrent) => "解決済みとしてマーク",
        (Lang::En, TextKey::MenuResolveCurrent) => "Resolve Current",
        (Lang::Ja, TextKey::MenuOpenInExplorer) => "エクスプローラーで表示",
        (Lang::En, TextKey::MenuOpenInExplorer) => "Open in Explorer",
        (Lang::Ja, TextKey::MenuCopyFullPath) => "フルパスをコピー",
        (Lang::En, TextKey::MenuCopyFullPath) => "Copy Full Path",
        (Lang::Ja, TextKey::MenuCopyRelativePath) => "相対パスをコピー",
        (Lang::En, TextKey::MenuCopyRelativePath) => "Copy Relative Path",
        (Lang::Ja, TextKey::MenuCreateNewBranch) => "新規ブランチを作成...",
        (Lang::En, TextKey::MenuCreateNewBranch) => "Create new branch...",
        (Lang::Ja, TextKey::MenuEditMessage) => "メッセージを編集",
        (Lang::En, TextKey::MenuEditMessage) => "Edit Message",
        (Lang::Ja, TextKey::MenuCreateTag) => "タグを作成",
        (Lang::En, TextKey::MenuCreateTag) => "Create Tag",
        (Lang::Ja, TextKey::MenuDeleteTag) => "タグを削除",
        (Lang::En, TextKey::MenuDeleteTag) => "Delete Tag",
        (Lang::Ja, TextKey::MenuShowSurroundingCommits) => "前後のコミットを表示",
        (Lang::En, TextKey::MenuShowSurroundingCommits) => "Show surrounding commits",
        (Lang::Ja, TextKey::MenuShowMergedCommits) => "マージされたコミットを表示",
        (Lang::En, TextKey::MenuShowMergedCommits) => "Show merged commits",
        (Lang::Ja, TextKey::MenuCopyHash) => "コミットハッシュをコピー",
        (Lang::En, TextKey::MenuCopyHash) => "Copy Hash",
        (Lang::Ja, TextKey::MenuCopyDetails) => "コミット詳細をコピー",
        (Lang::En, TextKey::MenuCopyDetails) => "Copy Details",
        (Lang::Ja, TextKey::MenuExport) => "エクスポート...",
        (Lang::En, TextKey::MenuExport) => "Export...",
        (Lang::Ja, TextKey::MenuMergeIntoCurrent) => "現在のブランチにマージ",
        (Lang::En, TextKey::MenuMergeIntoCurrent) => "Merge into current",
        (Lang::Ja, TextKey::MenuSwitchCreateLocalTrack) => "ローカルブランチを作成して切り替え",
        (Lang::En, TextKey::MenuSwitchCreateLocalTrack) => "Switch (Create local track)",
        (Lang::Ja, TextKey::MenuPushToRemote) => "リモートにプッシュ",
        (Lang::En, TextKey::MenuPushToRemote) => "Push to remote",
        (Lang::Ja, TextKey::MenuCopyName) => "名前をコピー",
        (Lang::En, TextKey::MenuCopyName) => "Copy Name",
        (Lang::Ja, TextKey::MenuCopyCommitInfo) => "コミット情報をコピー",
        (Lang::En, TextKey::MenuCopyCommitInfo) => "Copy Commit Info",
        (Lang::Ja, TextKey::MenuRename) => "名前の変更",
        (Lang::En, TextKey::MenuRename) => "Rename",
        (Lang::Ja, TextKey::MenuCreateBranchFromStash) => "ブランチを作成...",
        (Lang::En, TextKey::MenuCreateBranchFromStash) => "Create branch...",
        (Lang::Ja, TextKey::MenuCopyKey) => "キーをコピー",
        (Lang::En, TextKey::MenuCopyKey) => "Copy Key",
        (Lang::Ja, TextKey::MenuCopyValue) => "値をコピー",
        (Lang::En, TextKey::MenuCopyValue) => "Copy Value",
        (Lang::Ja, TextKey::MenuCopyKeyValue) => "キー=値をコピー",
        (Lang::En, TextKey::MenuCopyKeyValue) => "Copy \"key=value\"",
        (Lang::Ja, TextKey::MenuOpenConfigFileInExplorer) => "エクスプローラーで設定ファイルを表示",
        (Lang::En, TextKey::MenuOpenConfigFileInExplorer) => "Open Config File in Explorer",
        // Settings: Blame Tool
        (Lang::Ja, TextKey::SettingsBlameToolLabel) => "Blame ツール:",
        (Lang::En, TextKey::SettingsBlameToolLabel) => "Blame Tool:",
        (Lang::Ja, TextKey::SettingsBlameGitGui) => "Git GUI (git gui blame)",
        (Lang::En, TextKey::SettingsBlameGitGui) => "Git GUI (git gui blame)",
        // Blame ビューア
        (Lang::Ja, TextKey::BlameFindLabel) => "検索:",
        (Lang::En, TextKey::BlameFindLabel) => "Find:",
        (Lang::Ja, TextKey::BlameSearchPlaceholder) => "テキスト検索 または :行番号",
        (Lang::En, TextKey::BlameSearchPlaceholder) => "search text or :line",
        (Lang::Ja, TextKey::BlameSelectedLabel) => "選択中:",
        (Lang::En, TextKey::BlameSelectedLabel) => "Selected:",
        (Lang::Ja, TextKey::BlameParentButton) => "親コミットを Blame",
        (Lang::En, TextKey::BlameParentButton) => "Blame Parent",
        (Lang::Ja, TextKey::BlameViewDiffButton) => "差分を表示",
        (Lang::En, TextKey::BlameViewDiffButton) => "View Diff",
        (Lang::Ja, TextKey::BlameOpenInLogsButton) => "Logs で開く",
        (Lang::En, TextKey::BlameOpenInLogsButton) => "Open in Logs",
        (Lang::Ja, TextKey::BlameMenuPreviousCommit) => "前のコミットを Blame",
        (Lang::En, TextKey::BlameMenuPreviousCommit) => "Blame Previous Commit",
        (Lang::Ja, TextKey::BlameMenuViewCommitDiff) => "コミットの差分を表示",
        (Lang::En, TextKey::BlameMenuViewCommitDiff) => "View Commit Diff",
        (Lang::Ja, TextKey::BlameMenuOpenCommitInLogs) => "Logs でコミットを開く",
        (Lang::En, TextKey::BlameMenuOpenCommitInLogs) => "Open Commit in Logs",
        (Lang::Ja, TextKey::BlameMenuCopyCommitHash) => "コミットハッシュをコピー",
        (Lang::En, TextKey::BlameMenuCopyCommitHash) => "Copy Commit Hash",
        (Lang::Ja, TextKey::BlameMenuCopyLine) => "行をコピー",
        (Lang::En, TextKey::BlameMenuCopyLine) => "Copy Line",
        (Lang::Ja, TextKey::BlameNotCommittedYet) => "未コミット",
        (Lang::En, TextKey::BlameNotCommittedYet) => "Not Committed Yet",
        (Lang::Ja, TextKey::BlameLineTooLongSkipMessage) => {
            "1行の文字数が上限 (10,000文字) を超えているため、内蔵 Blame ビューアでの表示をスキップしました。"
        }
        (Lang::En, TextKey::BlameLineTooLongSkipMessage) => {
            "Display in the built-in Blame viewer was skipped because a line exceeds the limit (10,000 characters)."
        }
        (Lang::Ja, TextKey::BlameBackTooltip) => "戻る",
        (Lang::En, TextKey::BlameBackTooltip) => "Back",
        (Lang::Ja, TextKey::BlameForwardTooltip) => "進む",
        (Lang::En, TextKey::BlameForwardTooltip) => "Forward",
        (Lang::Ja, TextKey::BlameReloadTooltip) => "再読み込み",
        (Lang::En, TextKey::BlameReloadTooltip) => "Reload",
    }
}

pub fn tr_push_no_upstream(lang: Lang, remote: &str, refspec: &str) -> String {
    match lang {
        Lang::Ja => format!("追跡ブランチが未設定のため '-u {remote} {refspec}' で Push します"),
        Lang::En => {
            format!("No upstream branch configured. Will push with '-u {remote} {refspec}'.")
        }
    }
}

pub fn tr_pull_unpushed_banner(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Ja => format!("未プッシュのコミットが {n} 件あります。--rebase の使用を推奨します"),
        Lang::En => format!("You have {n} unpushed commit(s). Using --rebase is recommended."),
    }
}

pub fn tr_dubious_ownership_hint(lang: Lang, path: &str) -> String {
    match lang {
        Lang::Ja => format!(
            "安全でないリポジトリパスとして検知されました。次のコマンドで許可してください: git config --global --add safe.directory \"{path}\""
        ),
        Lang::En => format!(
            "Untrusted repository path. Run: git config --global --add safe.directory \"{path}\""
        ),
    }
}

pub fn tr_behind_warning(lang: Lang, branch: &str, n: u32) -> String {
    match lang {
        Lang::Ja => format!("派生元 '{branch}' はリモートより {n} 件遅れています"),
        Lang::En => format!("'{branch}' is {n} commit(s) behind remote."),
    }
}

pub fn tr_use_upstream_latest(lang: Lang, upstream: &str) -> String {
    match lang {
        Lang::Ja => format!("リモート ({upstream}) の最新状態から作成する"),
        Lang::En => format!("Create from latest remote ({upstream})"),
    }
}

pub fn tr_delete_branch_confirm(lang: Lang, branch: &str) -> String {
    match lang {
        Lang::Ja => format!("ローカルブランチ '{branch}' を削除しますか？"),
        Lang::En => format!("Delete local branch '{branch}'?"),
    }
}

pub fn tr_force_delete_branch_confirm(lang: Lang, branch: &str) -> String {
    match lang {
        Lang::Ja => {
            format!("未マージの変更が含まれています。強制削除 (-D) しますか？ ({branch})")
        }
        Lang::En => format!("Branch '{branch}' is not fully merged. Force delete (-D)?"),
    }
}

pub fn tr_failed_remove_index_lock(lang: Lang, err: &str) -> String {
    match lang {
        Lang::Ja => format!("index.lock の削除に失敗しました: {err}"),
        Lang::En => format!("Failed to remove index.lock: {err}"),
    }
}

pub fn tr_selected_count(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Ja => format!("{n} 件選択中"),
        Lang::En => format!("{n} selected"),
    }
}

pub fn tr_path_not_found(lang: Lang, path: &str) -> String {
    match lang {
        Lang::Ja => format!("ファイルまたはフォルダが見つかりません:\n{path}"),
        Lang::En => format!("File or folder not found:\n{path}"),
    }
}

pub fn tr_push_tag_to_remote(lang: Lang, remote: &str) -> String {
    match lang {
        Lang::Ja => format!("リモート '{remote}' にもタグを Push する"),
        Lang::En => format!("Push tag to remote '{remote}'"),
    }
}

pub fn tr_export_completed(lang: Lang, count: usize, path: &str) -> String {
    match lang {
        Lang::Ja => format!("{count} 件のファイルを {path} にエクスポートしました"),
        Lang::En => format!("Exported {count} file(s) to {path}"),
    }
}

pub fn tr_export_partial_failure(
    lang: Lang,
    exported: usize,
    path: &str,
    failed: usize,
    first_error: &str,
) -> String {
    match lang {
        Lang::Ja => format!(
            "{exported} 件のファイルを {path} にエクスポートしました。\n失敗: {failed} 件\n最初のエラー: {first_error}"
        ),
        Lang::En => format!(
            "Exported {exported} file(s) to {path}.\nFailed: {failed} file(s).\nFirst error: {first_error}"
        ),
    }
}

pub fn tr_rename_dest_is_dir(lang: Lang, target: &str) -> String {
    match lang {
        Lang::Ja => format!("移動先に同名のディレクトリが既に存在します: {target}"),
        Lang::En => format!("Destination is an existing directory: {target}"),
    }
}

pub fn tr_copy_details_limit_exceeded(lang: Lang, selected: usize, limit: usize) -> String {
    match lang {
        Lang::Ja => format!(
            "詳細コピー（Copy Details）は一度に {limit} 件を超えるコミットには使用できません（現在 {selected} 件選択中）。\n選択数を {limit} 件以下にするか、ハッシュのみ必要な場合は Copy Hash を使用してください。"
        ),
        Lang::En => format!(
            "Copy Details supports up to {limit} commits at once ({selected} selected).\nSelect {limit} or fewer commits, or use Copy Hash if you only need commit hashes."
        ),
    }
}

pub fn tr_confirm_abort_special_status(
    lang: Lang,
    status: crate::git::status::SpecialStatus,
) -> String {
    use crate::git::status::SpecialStatus;
    let (ja_op, en_op, cmd) = match status {
        SpecialStatus::Merging => ("マージ", "merge", "git merge --abort"),
        SpecialStatus::CherryPicking => {
            ("チェリーピック", "cherry-pick", "git cherry-pick --abort")
        }
        SpecialStatus::Reverting => ("リバート", "revert", "git revert --abort"),
        SpecialStatus::Rebasing => ("リベース", "rebase", "git rebase --abort"),
    };
    match lang {
        Lang::Ja => format!(
            "進行中の{ja_op}を中止しますか？（{cmd}）\n未コミットの変更や競合解決の内容が破棄される場合があります。"
        ),
        Lang::En => format!(
            "Abort the ongoing {en_op}? ({cmd})\nUncommitted changes or conflict resolutions may be discarded."
        ),
    }
}

pub fn tr_temp_files_cleared(lang: Lang, count: usize) -> String {
    match lang {
        Lang::Ja => format!("{count} 件の一時ファイルを削除しました。"),
        Lang::En => format!("Deleted {count} temporary file(s)."),
    }
}

pub fn tr_fetch_all_branches_confirm(lang: Lang, remote: &str) -> String {
    match lang {
        Lang::Ja => format!(
            "リモート '{remote}' の single-branch 制限を解除し（+refs/heads/*:refs/remotes/{remote}/*）、全リモートブランチを取得（Fetch）しますか？"
        ),
        Lang::En => format!(
            "Reset the single-branch fetch refspec for remote '{remote}' (+refs/heads/*:refs/remotes/{remote}/*) and fetch all remote branches?"
        ),
    }
}

pub fn tr_ref_conflict(lang: Lang, conflict: &crate::git::refs::RefConflictKind) -> String {
    use crate::git::refs::RefConflictKind;
    match (lang, conflict) {
        (Lang::Ja, RefConflictKind::ExistingBranch(name)) => format!(
            "既存のブランチ '{name}' と名前が競合しています（大文字・小文字の違いや階層重複を含む）。"
        ),
        (Lang::En, RefConflictKind::ExistingBranch(name)) => format!(
            "Name conflicts with existing branch '{name}' (including case-insensitive or hierarchical conflict)."
        ),
        (Lang::Ja, RefConflictKind::ExistingTag(name)) => format!(
            "既存のタグ '{name}' と名前が競合しています（大文字・小文字の違いや階層重複を含む）。"
        ),
        (Lang::En, RefConflictKind::ExistingTag(name)) => format!(
            "Name conflicts with existing tag '{name}' (including case-insensitive or hierarchical conflict)."
        ),
    }
}

pub fn tr_revert_commits_desc(lang: Lang, branch: &str, count: usize) -> String {
    match lang {
        Lang::Ja => {
            format!("'{branch}' 上に次の {count} 件のコミットの Revert コミットを作成します:")
        }
        Lang::En => {
            format!("Create revert commit(s) on '{branch}' for the following {count} commit(s):")
        }
    }
}

pub fn tr_reset_branch_title(lang: Lang, branch: &str) -> String {
    match lang {
        Lang::Ja => format!("'{branch}' のリセット先: "),
        Lang::En => format!("Reset '{branch}' to "),
    }
}

pub fn tr_cherry_pick_desc(lang: Lang, count: usize, branch: &str) -> String {
    match lang {
        Lang::Ja => format!("{count} 件のコミットを '{branch}' へチェリーピックしますか？"),
        Lang::En => format!("Apply {count} commit(s) onto '{branch}'?"),
    }
}

pub fn tr_delete_local_tag_confirm(lang: Lang, tag_name: &str) -> String {
    match lang {
        Lang::Ja => format!("ローカルタグ '{tag_name}' を削除しますか？"),
        Lang::En => format!("Delete local tag '{tag_name}'?"),
    }
}

pub fn tr_restore_files_desc(
    lang: Lang,
    count: usize,
    is_multi_commit: bool,
) -> (&'static str, String) {
    match (lang, is_multi_commit) {
        (Lang::Ja, false) => (
            "コミット ",
            format!(" から {count} 件のファイルを作業ツリーへ復元しますか？"),
        ),
        (Lang::En, false) => (
            "Restore from commit ",
            format!(" ({count} file(s)) into working tree?"),
        ),
        (Lang::Ja, true) => (
            "複数選択中の最新コミット ",
            format!(" から {count} 件のファイルを作業ツリーへ復元しますか？"),
        ),
        (Lang::En, true) => (
            "Restore from the newest selected commit ",
            format!(" ({count} file(s)) into working tree?"),
        ),
    }
}

pub fn tr_restore_more_files(lang: Lang, count: usize) -> String {
    match lang {
        Lang::Ja => format!("  ... 他 {count} 件"),
        Lang::En => format!("  ... and {count} more"),
    }
}

pub fn tr_cherry_pick_success(lang: Lang, count: usize) -> String {
    match lang {
        Lang::Ja => format!("{count} 件のコミットをチェリーピックしました。"),
        Lang::En => format!("Cherry-picked {count} commit(s)."),
    }
}

pub fn tr_cherry_pick_conflict(lang: Lang, applied: usize, total: usize, pending: usize) -> String {
    match lang {
        Lang::Ja => format!(
            "コンフリクトが発生し中断しました（適用済み: {applied}/{total}、未実行: {pending}）。Changes 画面で競合を解決してください。"
        ),
        Lang::En => format!(
            "Stopped due to conflict (applied: {applied}/{total}, pending: {pending}). Resolve conflicts in Changes."
        ),
    }
}

pub fn tr_cherry_pick_failed(lang: Lang, applied: usize, total: usize, pending: usize) -> String {
    match lang {
        Lang::Ja => format!(
            "チェリーピックに失敗しました（適用済み: {applied}/{total}、未実行: {pending}）。"
        ),
        Lang::En => format!("Cherry-pick failed (applied: {applied}/{total}, pending: {pending})."),
    }
}

pub fn tr_revert_success(lang: Lang, count: usize) -> String {
    match lang {
        Lang::Ja => format!("{count} 件のコミットを Revert しました。"),
        Lang::En => format!("Reverted {count} commit(s)."),
    }
}

pub fn tr_revert_conflict(lang: Lang, applied: usize, total: usize, pending: usize) -> String {
    match lang {
        Lang::Ja => format!(
            "コンフリクトが発生し中断しました（適用済み: {applied}/{total}、未実行: {pending}）。Changes 画面で競合を解決してください。"
        ),
        Lang::En => format!(
            "Stopped due to conflict (applied: {applied}/{total}, pending: {pending}). Resolve conflicts in Changes."
        ),
    }
}

pub fn tr_revert_failed(lang: Lang, applied: usize, total: usize, pending: usize) -> String {
    match lang {
        Lang::Ja => {
            format!("Revert に失敗しました（適用済み: {applied}/{total}、未実行: {pending}）。")
        }
        Lang::En => format!("Revert failed (applied: {applied}/{total}, pending: {pending})."),
    }
}

pub fn tr_tag_created(lang: Lang, tag_name: &str, pushed_remote: Option<&str>) -> String {
    match (lang, pushed_remote) {
        (Lang::Ja, Some(remote)) => {
            format!("タグ '{tag_name}' を作成し '{remote}' へ Push しました。")
        }
        (Lang::En, Some(remote)) => format!("Created tag '{tag_name}' and pushed to '{remote}'."),
        (Lang::Ja, None) => format!("ローカルタグ '{tag_name}' を作成しました。"),
        (Lang::En, None) => format!("Created local tag '{tag_name}'."),
    }
}

pub fn tr_tag_created_push_failed(lang: Lang, tag_name: &str, remote: &str) -> String {
    match lang {
        Lang::Ja => format!(
            "ローカルタグ '{tag_name}' は作成されましたが、'{remote}' への Push に失敗しました。"
        ),
        Lang::En => format!("Created local tag '{tag_name}', but pushing to '{remote}' failed."),
    }
}

pub fn tr_move_to_parent(lang: Lang, short: &str) -> String {
    match lang {
        Lang::Ja => format!("親コミットへ移動 ({short})"),
        Lang::En => format!("Move to Parent ({short})"),
    }
}

pub fn tr_move_to_mainline_parent(lang: Lang, short: &str) -> String {
    match lang {
        Lang::Ja => format!("本流の親へ移動 ({short})"),
        Lang::En => format!("Move to Mainline Parent ({short})"),
    }
}

pub fn tr_move_to_merged_parent(lang: Lang, short: &str) -> String {
    match lang {
        Lang::Ja => format!("マージ元の親へ移動 ({short})"),
        Lang::En => format!("Move to Merged Parent ({short})"),
    }
}

pub fn tr_move_to_merged_parent_idx(lang: Lang, idx: usize, short: &str) -> String {
    match lang {
        Lang::Ja => format!("マージ元の親 {idx} へ移動 ({short})"),
        Lang::En => format!("Move to Merged Parent {idx} ({short})"),
    }
}

pub fn tr_merge_into_branch(lang: Lang, branch: &str) -> String {
    match lang {
        Lang::Ja => format!("'{branch}' にマージ"),
        Lang::En => format!("Merge into '{branch}'"),
    }
}
pub fn tr_tag_deleted(lang: Lang, tag_name: &str) -> String {
    match lang {
        Lang::Ja => format!("ローカルタグ '{tag_name}' を削除しました。"),
        Lang::En => format!("Deleted local tag '{tag_name}'."),
    }
}

pub fn tr_branch_created(lang: Lang, branch_name: &str, switched: bool) -> String {
    match (lang, switched) {
        (Lang::Ja, true) => format!("ブランチ '{branch_name}' を作成して切り替えました。"),
        (Lang::En, true) => format!("Created and switched to branch '{branch_name}'."),
        (Lang::Ja, false) => format!("ブランチ '{branch_name}' を作成しました。"),
        (Lang::En, false) => format!("Created branch '{branch_name}'."),
    }
}

pub fn tr_reset_completed(lang: Lang, mode_flag: &str, short_hash: &str) -> String {
    match lang {
        Lang::Ja => format!("Reset ({mode_flag}) を {short_hash} へ実行しました。"),
        Lang::En => format!("Reset ({mode_flag}) to {short_hash} completed."),
    }
}

pub fn tr_edit_message_completed(lang: Lang, short_hash: &str) -> String {
    match lang {
        Lang::Ja => format!("コミットメッセージを更新しました ({short_hash})。"),
        Lang::En => format!("Updated commit message ({short_hash})."),
    }
}

pub fn tr_restore_completed(lang: Lang, count: usize, short_hash: &str) -> String {
    match lang {
        Lang::Ja => format!("{short_hash} から {count} 件のファイルを復元しました。"),
        Lang::En => format!("Restored {count} file(s) from {short_hash}."),
    }
}
