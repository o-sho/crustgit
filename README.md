# CrustGit

[🇯🇵 日本語 (Japanese)](README_JP.md)

A lightweight Windows shell extension GUI wrapper that drives your installed `git.exe` directly.

- **Tech stack**: Rust + `iced` (uses the `tiny-skia` software renderer by default)
- **Context menu support**: **Classic context menu only**

## Key Features

- **Git CLI faithful**:
  - Executes `git.exe` directly instead of using `libgit2`.
  - Preserves standard Git behavior for hooks, `worktree`, `submodule`, `sparse-checkout`, and more.
- **Lightweight two-layer architecture**:
  - Separates the Explorer integration COM DLL (`crustgit_shell.dll`) from the UI and Git execution binary (`crustgit.exe`).
  - No icon overlays and no background polling.
- **Built-in Diff / Merge viewer**:
  - Works out of the box with no external tools required.
  - Supports automatic UTF-8 / UTF-16 / Shift-JIS detection and line-ending preservation.
  - You can also switch to **VS Code** or **WinMerge** in Settings.
- **Localization & GUI authentication**:
  - Supports English and Japanese (auto-detected from OS display language, switchable in Settings; context menu is always in English).
  - Includes password prompt dialogs via `GIT_ASKPASS` / `SSH_ASKPASS`.

## Features & Views

- **Context Menu**:
  - Non-Git folders: `Clone here...` / `Init repository...` / `Git Config` / `Settings` / `About`
  - Git folders / background: `Branch/Tag` / `Fetch` / `Pull` / `Push` / `Cleanup` / `Changes` / `Submodules` / `Sparse Checkout` / `Logs` / `Rename...` / `Git Config` / `Settings` / `About`
    - *When the repository is in a special state, a warning is shown at the top.*
  - Files inside Git repositories: `Log` / `Blame` (via `git gui blame`) / `Rename...`
- **Changes View**:
  - Status groups: `Unmerged` / `Staged` / `Unstaged` / `Ignored`
  - Conflict resolution and Stash management
  - Commit actions: `Amend` / `New Branch` / `Commit & Push`
- **Logs View**:
  - 3-pane layout (history, commit details, changed files)
  - Search (`Message` / `Author` / `Hash` / `Path`) and date filtering
  - Actions: `Reset` / `Revert` / `Cherry-pick` / `Edit Message` / tag operations / `Export`, etc.
- **Branch / Tag View**:
  - Manage local branches, remote branches, and tags
  - Actions: `Switch` / `Merge` / `Fast-forward pull` / `Rename` / `Delete`, etc.
- **Submodules / Sparse Checkout / Git Config Views**:
  - Submodules: inspect submodule status, `Init` / `Update`
  - Sparse Checkout: tree-based configuration for `Cone` / `Non-cone` modes
  - Git Config: read-only viewer for `Active` / `Local` / `Global` / `System` config with search, copy, and open-config-file actions
- **Console Execution View**:
  - ANSI-colored live logs for `Clone` / `Fetch` / `Pull` / `Push` / `Merge` / `Cleanup`, etc.
  - `index.lock` detection
- **Built-in Viewer**:
  - Unified 1-pane Diff
  - Inline 3-way Merge (supports `zdiff3`)
  - Dedicated Submodule Diff view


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
| --- | --- | --- |
| **Commit marker** (left of hash) | `●` (large filled circle / `circle-large-filled`) | Mainline (`--first-parent`) regular commit |
| **Commit marker** (left of hash) | `◯` (large hollow circle / `circle-large`) | Mainline (`--first-parent`) merge commit |
| **Commit marker** (left of hash) | `•` (small filled circle / `circle-filled`) | Merged side-branch regular commit |
| **Commit marker** (left of hash) | `◦` (small hollow circle / `circle`) | Merged side-branch merge commit |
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

## Requirements

- **OS**: Windows 10 / Windows 11 (x64)
- **Git**: Git for Windows **2.36 or later** (`git.exe` must be on `PATH`)
  - Some features do not work on versions earlier than 2.36. Git 2.36+ is required for:
    - `switch` (2.23+)
    - `sparse-checkout` (2.25+)
    - `zdiff3` (2.35+)
    - `--remerge-diff` (2.36+)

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

1. Extract the Zip archive to a folder writable only by administrators (recommended: `C:\Program Files\CrustGit`).
   - Do not move or delete the folder until uninstalling, as Windows references `crustgit_shell.dll` from this location.
   - Extracting into `C:\Program Files\CrustGit` requires administrator privileges.
   - In multi-user or security-sensitive environments, avoid placing the files in a directory writable by standard users (such as `C:\Tools\CrustGit` or inside a user profile). See **Security Considerations** below.
2. Right-click **`register.bat`** and select **Run as administrator**.
3. Setup is complete when `CrustGit Shell Extension has been registered.` appears.
   - **On Windows 11**: Open the classic context menu via **Show more options** at the bottom of the right-click menu (or press `Shift + F10`).

## Updating (In-Place Upgrade)

1. Copy the new version's files into the existing folder, **overwriting** the old ones.
   - Because the path stays the same, you do not need to run `register.bat` again.
   - If installed in `C:\Program Files\CrustGit`, overwrite the files with administrator privileges.
2. If `crustgit_shell.dll` is locked and cannot be overwritten, run **`restart_explorer.bat`** (or restart **Windows Explorer** from Task Manager) and then overwrite the files.

## Uninstalling

1. Right-click **`unregister.bat`** and select **Run as administrator**.
2. Once finished, delete the entire folder.
   - If the folder cannot be deleted because a file is in use, run **`restart_explorer.bat`** (or restart **Windows Explorer**) and delete it again.

## Configuration & Logs

- **Settings**: `%APPDATA%\CrustGit\settings.json`
  - Stores language, theme, and Diff/Merge tool preferences.
- **Logs**: `crustgit.log` next to `crustgit.exe`
  - If the executable directory is not writable (e.g., `C:\Program Files\CrustGit`), logging automatically falls back to `%TEMP%\crustgit\crustgit.log`.
  - Automatically rotates at 4 MB.
  - Click `[Open Log Folder]` on the About view to open the active log directory.
- **Temporary files**: created under `%TEMP%`
  - Includes:
    - Files created for external Diff/Merge tools (`%TEMP%\crustgit\diff_tmp\` / `merge_tmp\`)
    - Files created during Reword / Sparse Checkout operations
    - Leftover `crustgit_export` files from older versions
  - Cleanup: click `[Clear Temp Files]` in the `Settings` view to remove them immediately (log files are not deleted).

</table>


## Security Considerations

- **Install directory permissions (Binary Planting mitigation)**:
  - **How it works**: `register.bat` registers the path to `crustgit_shell.dll` system-wide in the registry (`HKCR\CLSID\...` and `HKLM\...\Shell Extensions\Approved`).
  - **Risk**: If placed in a directory writable by standard (non-admin) users, another user or unprivileged process could replace `crustgit_shell.dll` or `crustgit.exe` and load arbitrary code into Explorer or other processes running with elevated privileges.
  - **Recommendation**: In multi-user or security-sensitive environments, always install into a directory **writable only by administrators**, such as `C:\Program Files\CrustGit`.
    - Logs automatically fall back to `%TEMP%\crustgit\crustgit.log`, so standard users can still run CrustGit normally.

- **Opening untrusted repositories**:
  - **Context**: CrustGit is a **Git CLI wrapper** that invokes `git.exe` directly rather than using `libgit2`.
  - **Risk**: Opening or operating on an untrusted repository from an unknown source can execute repository-defined configuration or scripts according to Git's own behavior.
    - Examples: `core.fsmonitor`, `core.sshCommand`, external diff/merge/filter drivers in `.git/config`, and `.git/hooks`.
  - **Recommendation**: Only open repositories you trust.

- **`dubious ownership` (`safe.directory`) protection**:
  - **Behavior**: When Git returns a `dubious ownership` error for a repository owned by another user, CrustGit does not bypass it and displays guidance on screen.
  - **Caution**: Only add repositories to `safe.directory` after verifying that they are safe.

- **Pinned `git.exe` lookup path**:
  - **Behavior**: At startup, CrustGit resolves and pins the absolute path of a legitimate `git.exe` from:
    - `PATH` (excluding `.` and relative paths)
    - Standard Windows installation directories (e.g., `Program Files\Git\...`)
  - **Purpose**: Reduces the risk of accidentally executing a spoofed `git.exe` located inside a repository.

- **Leftover temporary files under `%TEMP%`**:
  - **Behavior**: Temporary files for external Diff/Merge integration (`%TEMP%\crustgit\diff_tmp\` and `merge_tmp\`) older than 24 hours are cleaned up on the next launch.
  - **Exception**: Temporary files used for Reword operations may also remain if the process is forcefully terminated.
  - **Recommendation**: After working with sensitive files, clean them up immediately using the **`[Clear Temp Files]`** button in the `Settings` view.

## Troubleshooting

- **If you encounter a `dubious ownership` error**:
  - Follow the on-screen instructions and register the repository as a safe directory:
  ```cmd
  git config --global --add safe.directory "<repository-path>"
  ```
