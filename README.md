# CrustGit

[🇯🇵 日本語 (Japanese)](README_JP.md)

A lightweight Windows shell extension GUI wrapper that drives your installed `git.exe` directly.

- **Tech stack**:
  - Language and UI: Rust + `iced`
  - Default renderer: `tiny-skia` software renderer
- **Context menu support**: Classic context menu only

## Key Features

- **Git CLI faithful**:
  - Execution engine: Executes `git.exe` directly without intermediate libraries such as `libgit2`
  - Compatibility: Preserves standard Git behavior for hooks, `worktree`, `submodule`, and `sparse-checkout`
- **Lightweight two-layer architecture**:
  - Process separation: Separates the Explorer integration COM DLL (`crustgit_shell.dll`) from the UI and Git execution binary (`crustgit.exe`)
  - Resource efficiency: Uses no icon overlays and no background polling
- **Built-in Diff / Merge / Blame viewer**:
  - Zero-config setup: Works out of the box with no external tools required
  - Encoding support: Supports automatic UTF-8 / UTF-16 / Shift-JIS detection and line-ending preservation
  - External tool option: Allows switching Diff/Merge to **VS Code** or **WinMerge**, and Blame to **`git gui blame`**, in Settings
- **Localization & GUI authentication**:
  - Multi-language UI: Supports English and Japanese (auto-detected from OS display language and switchable in Settings)
  - Context menu language: Fixed to English
  - GUI authentication: Provides password prompt dialogs via `GIT_ASKPASS` / `SSH_ASKPASS`

## Features & Views

- **Context Menu**:
  - Non-Git folders:
    - `Clone here...`
    - `Init repository...`
    - `Git Config`
    - `Settings`
    - `About`
  - Git folders and background:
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
    - Special state behavior: Displays a warning item at the top of the menu
  - Files inside Git repositories:
    - `Log`
    - `Blame`
    - `Rename...`
- **Changes View**:
  - Status groups:
    - `Unmerged`
    - `Staged`
    - `Unstaged`
    - `Ignored`
  - Management features: Conflict resolution and Stash management
  - Commit actions: `Amend` / `New Branch` / `Commit & Push`
- **Logs View**:
  - Layout: 3-pane layout consisting of history, commit details, and changed files
  - Search and filter:
    - Text search: `Message` / `Author` / `Hash` / `Path`
    - Date filter: Date range selection
  - Commit actions:
    - `Reset`
    - `Revert`
    - `Cherry-pick`
    - `Edit Message`
    - Tag operations
    - `Export`
- **Branch / Tag View**:
  - Scope: Manages local branches, remote branches, and tags
  - Actions:
    - `Switch`
    - `Merge`
    - `Fast-forward pull`
    - `Rename`
    - `Delete`
- **Submodules / Sparse Checkout / Git Config Views**:
  - Submodules: Inspects submodule status and runs `Init` / `Update`
  - Sparse Checkout: Provides tree-based configuration for `Cone` and `Non-cone` modes
  - Git Config: Provides read-only viewing for `Active` / `Local` / `Global` / `System` config with search, copy, and open-config-file actions
- **Console Execution View**:
  - Output rendering: Displays ANSI-colored live logs for `Clone`, `Fetch`, `Pull`, `Push`, `Merge`, and `Cleanup`
  - Safety check: Detects lingering `index.lock` files before execution
- **Built-in Viewer**:
  - Unified 1-pane Diff
  - Inline 3-way Merge with `zdiff3` support
  - Dedicated Submodule Diff view
  - Built-in Blame viewer with age heatmap, parent commit / rename traversal, history navigation, text search & `:line` jump, and Diff / Logs integration

## Screenshots

### Explorer Integration, Clone & Settings

<table width="100%">
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/clone01.png" alt="Context menu on a non-Git folder" /><br />
      <sub><b>Context Menu (Non-Git Folder)</b><br />Launches <code>Clone here...</code> or <code>Init repository...</code> directly</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/menu01.png" alt="Context menu inside a Git repository" /><br />
      <sub><b>Context Menu (Git Repository)</b><br />Displays current branch and provides quick access to views and Git commands</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/clone02.png" alt="Clone execution view" /><br />
      <sub><b>Clone View (Console Execution View)</b><br />Auto-fills target directory name from URL and streams real-time <code>git.exe</code> output</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/setting01.png" alt="Settings view" /><br />
      <sub><b>Settings View</b><br />Configures language, theme, external Diff/Merge/Blame tools, and temp file cleanup</sub>
    </td>
  </tr>
</table>

### Commits & History

<table width="100%">
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/changes01.png" alt="Changes view" /><br />
      <sub><b>Changes View</b><br />Manages Staged / Unstaged files, Diff, Amend, and <code>Commit &amp; Push</code></sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/log01.png" alt="Logs view" /><br />
      <sub><b>Logs View (3-Pane Layout)</b><br />Provides history list, commit details, changed files, search, and history actions</sub>
    </td>
  </tr>
</table>

#### Logs View: `Hash` Column Legend

| Category | Indicator | Meaning |
| --- | --- | --- |
| **Commit marker** (left of hash) | `●` (`circle-large-filled`) | Mainline regular commit |
| **Commit marker** (left of hash) | `◯` (`circle-large`) | Mainline merge commit |
| **Commit marker** (left of hash) | `•` (`circle-filled`) | Side-branch regular commit |
| **Commit marker** (left of hash) | `◦` (`circle`) | Side-branch merge commit |
| **Ref icon** (right of hash) | Pin icon | Current `HEAD` |
| **Ref icon** (right of hash) | Cloud icon | Remote-tracking ref |
| **Ref icon** (right of hash) | Tag icon | Git tag |
| **Hash cell highlight** | Light blue background | Unpushed commit |
| **Hash cell highlight** | Light red background | Unpulled or diverged commit |

### Branches & Tags

<table width="100%">
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/branch01.png" alt="Branch / Tag view (Branches tab)" /><br />
      <sub><b>Branch / Tag View (Branches)</b><br />Switches, merges, creates, and deletes local and remote branches</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/branch02.png" alt="Branch / Tag view (Tags tab)" /><br />
      <sub><b>Branch / Tag View (Tags)</b><br />Browses tags, creates branches from tags, and pushes tags to remotes</sub>
    </td>
  </tr>
</table>

## Requirements

- **OS**: Windows 10 / Windows 11 (x64)
- **Git**: Git for Windows **2.36 or later** with `git.exe` on `PATH`
  - Required Git features by minimum version:
    - `switch`: 2.23+
    - `sparse-checkout`: 2.25+
    - `zdiff3`: 2.35+
    - `--remerge-diff`: 2.36+

## Package Contents

The release Zip archive contains the following files and folder:

```text
CrustGit/
├── crustgit.exe        # Main application executable
├── crustgit_shell.dll  # Explorer integration COM DLL (classic context menu only)
├── register.bat          # Initial setup script (registers the shell extension)
├── unregister.bat        # Uninstall script (unregisters the shell extension)
├── restart_explorer.bat  # Helper script to restart Windows Explorer
└── LICENSE/            # Licenses for CrustGit, fonts, and third-party crates
    ├── LICENSE-MIT
    ├── LICENSE-APACHE
    ├── LICENSE-codicon
    └── THIRD_PARTY_LICENSES.txt
```

## Setup

1. Extract the Zip archive to a folder writable only by administrators (recommended: `C:\Program Files\CrustGit`)
   - Folder retention: Do not move or delete the folder until uninstalling, as Windows references `crustgit_shell.dll` from this path
   - Privilege requirement: Extracting into `C:\Program Files\CrustGit` requires administrator privileges
   - Security restriction: Avoid placing files in directories writable by standard users in multi-user environments
2. Right-click **`register.bat`** and select **Run as administrator**
3. Confirm that `CrustGit Shell Extension has been registered.` appears
   - Windows 11 usage: Open the classic context menu via **Show more options** at the bottom of the right-click menu or press `Shift + F10`

## Updating (In-Place Upgrade)

1. Copy the new version's files into the existing folder and **overwrite** the old ones
   - Re-registration: Running `register.bat` again is unnecessary because the path stays the same
   - Privilege requirement: Overwrite with administrator privileges if installed in `C:\Program Files\CrustGit`
2. If `crustgit_shell.dll` is locked, run **`restart_explorer.bat`** or restart **Windows Explorer** from Task Manager before overwriting

## Uninstalling

1. Right-click **`unregister.bat`** and select **Run as administrator**
2. Delete the entire folder after unregistration completes
   - File lock recovery: Run **`restart_explorer.bat`** or restart **Windows Explorer** if the folder cannot be deleted

## Configuration & Logs

- **Settings**: `%APPDATA%\CrustGit\settings.json`
  - Stored preferences: Language, theme, and Diff/Merge/Blame tool settings
- **Logs**: `crustgit.log` next to `crustgit.exe`
  - Fallback path: Automatically switches to `%TEMP%\crustgit\crustgit.log` when the executable directory is not writable
  - Rotation threshold: Automatically rotates at 4 MB
  - Log folder access: Click `[Open Log Folder]` on the About view to open the active log directory
- **Temporary files**: Created under `%TEMP%`
  - Target files:
    - External Diff/Merge tool files (`%TEMP%\crustgit\diff_tmp\` and `merge_tmp\`)
    - Reword and Sparse Checkout operation files
    - Leftover `crustgit_export` files from older versions
  - Cleanup method: Click `[Clear Temp Files]` in the `Settings` view to remove them immediately without deleting log files

## Security Considerations

- **Verifying release archives**:
  - Checksum verification: Compare the downloaded Zip archive's SHA-256 hash against `SHA256SUMS.txt` attached to the release
  - Build provenance verification: Verify GitHub Artifact Attestations using GitHub CLI:
    ```bash
    gh attestation verify CrustGit-v<version>-win-x64.zip -R o-sho/crustgit
    ```
  - Note: GitHub Artifact Attestations proves that the archive was built on GitHub Actions without tampering. It is separate from Windows Authenticode code signing and does not suppress SmartScreen warnings.
- **Install directory permissions (Binary Planting mitigation)**:
  - Mechanism: `register.bat` registers the path to `crustgit_shell.dll` system-wide in the registry (`HKCR\CLSID\...` and `HKLM\...\Shell Extensions\Approved`)
  - Risk: Placing files in a directory writable by standard users allows binary replacement and arbitrary code execution in elevated processes
  - Recommendation: Always install into an administrator-only directory such as `C:\Program Files\CrustGit` in multi-user or security-sensitive environments
    - Standard user compatibility: Logs automatically fall back to `%TEMP%\crustgit\crustgit.log`
- **Opening untrusted repositories**:
  - Context: CrustGit invokes `git.exe` directly as a Git CLI wrapper rather than using `libgit2`
  - Risk: Operating on an untrusted repository can execute repository-defined configurations or scripts
    - Target configurations and scripts: `core.fsmonitor`, `core.sshCommand`, external drivers in `.git/config`, and `.git/hooks`
  - Recommendation: Open only repositories you trust
- **`dubious ownership` (`safe.directory`) protection**:
  - Behavior: CrustGit does not bypass Git's `dubious ownership` error and displays guidance on screen
  - Caution: Register repositories in `safe.directory` only after verifying their safety
- **Pinned `git.exe` lookup path**:
  - Behavior: Resolves and pins the absolute path of a legitimate `git.exe` at startup from:
    - `PATH` (excluding `.` and relative paths)
    - Standard Windows installation directories such as `Program Files\Git\...`
  - Purpose: Reduces the risk of executing a spoofed `git.exe` located inside a repository
- **Leftover temporary files under `%TEMP%`**:
  - Retention policy: Temporary files for external Diff/Merge integration older than 24 hours are cleaned up on the next launch
  - Exception: Temporary files for Reword operations may remain if the process is forcefully terminated
  - Recommendation: Clean up immediately after handling sensitive files using **`[Clear Temp Files]`** in the `Settings` view

## Troubleshooting

- **`dubious ownership` error occurs**:
  1. Follow the on-screen instructions to verify the repository path
  2. Register the repository as a safe directory using the command below:
  ```cmd
  git config --global --add safe.directory "<repository-path>"
  ```
