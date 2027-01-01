# CrustGit

[🇯🇵 日本語 (Japanese)](README_JP.md)

A lightweight Windows shell extension GUI wrapper that drives your installed `git.exe` directly.

* **Tech stack**: Rust + `iced` with `tiny-skia` software renderer
* **Context menu support**: Classic context menu only

## Key Features

* **Git CLI faithful**:
  * Executes `git.exe` directly instead of using `libgit2`
  * Preserves standard Git behavior for hooks, `worktree`, `submodule`, and `sparse-checkout`
* **Lightweight two-layer architecture**:
  * Explorer integration COM DLL: `crustgit_shell.dll`
  * UI and Git execution binary: `crustgit.exe`
  * Performance protections: No icon overlays and no background polling
* **Built-in Diff / Merge viewer**:
  * Zero-config usage: Works out of the box with no external tools required
  * Encoding & line-ending support: Automatic UTF-8 / UTF-16 / Shift-JIS detection and line-ending preservation
  * External tool integration: Switchable to **VS Code** or **WinMerge** in Settings
* **Localization & GUI authentication**:
  * Supported languages: English and Japanese
    * Auto-detected from OS display language on first launch
    * Switchable in Settings
    * Context menu remains in English
  * Password prompt dialogs: Handled via `GIT_ASKPASS` and `SSH_ASKPASS`

## Features & Views

* **Context Menu**:
  * Non-Git folders: `Clone here...` / `Init repository...` / `Git Config` / `Settings` / `About`
  * Git folders and background: `Branch/Tag` / `Fetch` / `Pull` / `Push` / `Cleanup` / `Changes` / `Submodules` / `Sparse Checkout` / `Logs` / `Rename...` / `Git Config` / `Settings` / `About`
    * Special repository states: Displays a warning item at the top of the menu
  * Files inside Git repositories: `Log` / `Blame` / `Rename...`
* **Changes View**:
  * Status groups: `Unmerged` / `Staged` / `Unstaged` / `Ignored`
  * Conflict resolution and Stash management
  * Commit actions: `Amend` / `New Branch` / `Commit & Push`
* **Logs View**:
  * 3-pane layout: History list, commit details, and changed files
  * Search & filtering: `Message` / `Author` / `Hash` / `Path` search and date range filtering
  * Commit actions: `Reset` / `Revert` / `Cherry-pick` / `Edit Message` / tag operations / `Export`
* **Branch / Tag View**:
  * Manage local branches, remote branches, and tags
  * Actions: `Switch` / `Merge` / `Fast-forward pull` / `Rename` / `Delete`
* **Submodules / Sparse Checkout / Git Config Views**:
  * Submodules: Inspect submodule status and run `Init` / `Update`
  * Sparse Checkout: Tree-based configuration for `Cone` and `Non-cone` modes
  * Git Config: Read-only viewer for `Active` / `Local` / `Global` / `System` config with search, copy, and open-config-file actions
* **Console Execution View**:
  * Live logs: ANSI-colored streaming output for `Clone` / `Fetch` / `Pull` / `Push` / `Merge` / `Cleanup`
  * Lock detection: Checks for `index.lock` before execution
* **Built-in Viewer**:
  * Unified 1-pane Diff
  * Inline 3-way Merge with `zdiff3` support
  * Dedicated Submodule Diff view

## Screenshots

### Explorer Integration, Clone & Settings

<table width="100%">
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/clone01.png" alt="Context menu on a non-Git folder" /><br />
      <sub><b>Context Menu (Non-Git Folder)</b><br />Launch <code>Clone here...</code> or <code>Init repository...</code> directly</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/menu01.png" alt="Context menu inside a Git repository" /><br />
      <sub><b>Context Menu (Git Repository)</b><br />Displays the current branch and provides quick access to views and Git commands</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/clone02.png" alt="Clone execution view" /><br />
      <sub><b>Clone View (Console Execution View)</b><br />Auto-fills the target directory name from the URL and streams real-time <code>git.exe</code> output</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/setting01.png" alt="Settings view" /><br />
      <sub><b>Settings View</b><br />Switch English / Japanese, configure theme, auto-detect external Diff/Merge tools, and clear temp files</sub>
    </td>
  </tr>
</table>

### Commits & History

<table width="100%">
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/changes01.png" alt="Changes view" /><br />
      <sub><b>Changes View</b><br />Manage Staged / Unstaged files, Diff, Amend, and <code>Commit &amp; Push</code></sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/log01.png" alt="Logs view" /><br />
      <sub><b>Logs View (3-Pane Layout)</b><br />History list, commit details, changed files, search, Revert / Cherry-pick / Edit Message</sub>
    </td>
  </tr>
</table>

#### Logs View: `Hash` Column Legend

| Category | Indicator | Meaning |
| :--- | :--- | :--- |
| **Commit marker** (left of hash) | `●` (`circle-large-filled`) | Mainline regular commit |
| **Commit marker** (left of hash) | `◯` (`circle-large`) | Mainline merge commit |
| **Commit marker** (left of hash) | `•` (`circle-filled`) | Merged side-branch regular commit |
| **Commit marker** (left of hash) | `◦` (`circle`) | Merged side-branch merge commit |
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
      <sub><b>Branch / Tag View (Branches)</b><br />Switch, Merge, create, and delete local and remote branches</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/images/branch02.png" alt="Branch / Tag view (Tags tab)" /><br />
      <sub><b>Branch / Tag View (Tags)</b><br />Browse tags, create branches from tags, and push tags to remotes</sub>
    </td>
  </tr>
</table>

## Requirements

* **OS**: Windows 10 / Windows 11 (x64)
* **Git**: Git for Windows **2.36 or later**
  * Requirement: `git.exe` must be registered on `PATH`
  * Required features in 2.36+:
    * `switch`: 2.23+
    * `sparse-checkout`: 2.25+
    * `zdiff3`: 2.35+
    * `--remerge-diff`: 2.36+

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

1. Extract the Zip archive to a folder writable only by administrators.
   * Recommended path: `C:\Program Files\CrustGit`
   * Privileges: Extracting into `C:\Program Files\CrustGit` requires administrator privileges
   * Path persistence: Do not move or delete the folder until uninstalling, as Windows references `crustgit_shell.dll` from this path
   * Security restriction: Avoid placing files in directories writable by standard users such as `C:\Tools\CrustGit` or user profiles
2. Right-click **`register.bat`** and select **Run as administrator**.
3. Setup completes when `CrustGit Shell Extension has been registered.` appears.
   * Windows 11 usage: Open the classic context menu via **Show more options** or press `Shift + F10`

## Updating (In-Place Upgrade)

1. Copy the new version's files into the existing folder, **overwriting** the old ones.
   * Re-registration: Not required as long as the folder path remains unchanged
   * Administrator privileges: Required when overwriting files inside `C:\Program Files\CrustGit`
2. If `crustgit_shell.dll` is locked, run **`restart_explorer.bat`** or restart **Windows Explorer** from Task Manager before overwriting.

## Uninstalling

1. Right-click **`unregister.bat`** and select **Run as administrator**.
2. Delete the entire folder once unregistration finishes.
   * File lock workaround: Run **`restart_explorer.bat`** or restart **Windows Explorer** if deletion fails

## Configuration & Logs

* **Settings**: `%APPDATA%\CrustGit\settings.json`
  * Stored items: Language, theme, Diff/Merge tool preferences, and commit message history
* **Logs**: `crustgit.log` next to `crustgit.exe`
  * Fallback path: Automatically switches to `%TEMP%\crustgit\crustgit.log` if the executable directory is not writable
  * Rotation: Automatically rotates at 4 MB
  * Log folder access: Click `[Open Log Folder]` on the About view
* **Temporary files**: Created under `%TEMP%`
  * Target files:
    * External Diff/Merge tool files under `%TEMP%\crustgit\diff_tmp\` and `merge_tmp\`
    * Temporary files for Reword and Sparse Checkout operations
    * Leftover `crustgit_export` files from older versions
  * Cleanup: Click `[Clear Temp Files]` in the `Settings` view to remove them immediately without deleting log files

## Security Considerations

* **Install directory permissions (Binary Planting mitigation)**:

  * Mechanism: `register.bat` registers `crustgit_shell.dll` system-wide in `HKCR\CLSID\...` and `HKLM\...\Shell Extensions\Approved`
  * Risk: Placing files in a directory writable by standard users allows unprivileged processes to replace binaries and execute arbitrary code in elevated processes
  * Recommendation: Always install into a directory writable only by administrators, such as `C:\Program Files\CrustGit`
    * Standard users can still run CrustGit normally because logs automatically fall back to `%TEMP%\crustgit\crustgit.log`

* **Opening untrusted repositories**:

  * Context: CrustGit invokes `git.exe` directly as a Git CLI wrapper
  * Risk: Opening untrusted repositories can execute repository-defined configurations or scripts
    * Examples: `core.fsmonitor`, `core.sshCommand`, external drivers in `.git/config`, and `.git/hooks`
  * Recommendation: Only open repositories you trust

* **`dubious ownership` (`safe.directory`) protection**:

  * Behavior: Displays on-screen guidance without bypassing Git's `dubious ownership` protection
  * Caution: Only add repositories to `safe.directory` after verifying their safety

* **`git.exe` lookup path pinning**:

  * Behavior: Resolves and pins the absolute path of a legitimate `git.exe` at startup
    * Search targets: `PATH` excluding `.` and relative paths, and standard Windows installation directories
  * Purpose: Prevents accidental execution of a spoofed `git.exe` located inside a repository

* **Leftover temporary files under `%TEMP%`**:

  * Retention policy: External Diff/Merge temporary files older than 24 hours are cleaned up on the next launch
  * Exception: Temporary files for Reword operations may remain if the process is forcefully terminated
  * Recommendation: Use **`[Clear Temp Files]`** in the `Settings` view immediately after handling sensitive files

## Troubleshooting

* **Resolving `dubious ownership` errors**:
  * Register the repository as a safe directory following the on-screen instructions:

  ```cmd
  git config --global --add safe.directory "<repository-path>"
  ```
