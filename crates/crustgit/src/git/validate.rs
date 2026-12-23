//! Git コマンド引数（URL・ディレクトリ名・Ref 名・リモート名・リビジョン）のサニタイズと検証モジュール。

/// URL 入力文字列から制御文字を除去してサニタイズします。
pub fn sanitize_url_input(input: &str) -> String {
    input.chars().filter(|c| !c.is_control()).collect()
}

/// Clone 先ディレクトリ名入力から制御文字を除去してサニタイズします。
pub fn sanitize_dir_name_input(input: &str) -> String {
    input.chars().filter(|c| !c.is_control()).collect()
}

/// Git URL（`http://`, `https://`, `ssh://`, `git://`, または SCP 形式 `user@host:path`）を検証します。
///
/// オプションインジェクションやコマンドインジェクションを防ぐため、以下を拒否します：
/// - 空文字列
/// - `-` で始まる文字列
/// - 制御文字や空白文字を含む文字列
/// - `ext::` / `fd::` / `file://` など許可スキーム以外の形式
pub fn validate_git_url(raw: &str) -> Result<(), &'static str> {
    if raw.chars().any(|c| c.is_control()) {
        return Err("URL contains invalid control characters");
    }
    let url = raw.trim();
    if url.is_empty() {
        return Err("URL is empty");
    }
    if url.starts_with('-') {
        return Err("URL must not start with '-'");
    }
    if url.chars().any(|c| c.is_whitespace()) {
        return Err("URL contains whitespace characters");
    }

    for scheme in ["http://", "https://", "ssh://", "git://"] {
        if let Some(rest) = url.strip_prefix(scheme) {
            let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
            let host_part = authority.rsplit('@').next().unwrap_or("");
            let host = host_part.split(':').next().unwrap_or("");
            if host.is_empty() || host.starts_with('-') {
                return Err("URL host is missing or invalid");
            }
            return Ok(());
        }
    }

    // 他のスキーム（file://, ext::, fd::, javascript: 等）を拒否し、SCP 形式 user@host:path のみ許可する
    if url.contains("://") {
        return Err("Unsupported URL scheme");
    }
    if let Some((user_host, path)) = url.split_once(':')
        && let Some((user, host)) = user_host.split_once('@')
        && !user.is_empty()
        && !user.starts_with('-')
        && !user.contains('/')
        && !user.contains('\\')
        && !host.is_empty()
        && !host.starts_with('-')
        && !host.contains('/')
        && !host.contains('\\')
        && !path.is_empty()
    {
        return Ok(());
    }

    Err("Invalid Git URL format or unsupported scheme")
}

/// `git clone` の出力先ディレクトリ名を検証します。
///
/// `-` 始まり、制御文字、パス区切り文字（`/` / `\`）、`.` / `..` を拒否します。
pub fn validate_clone_dir_name(raw: &str) -> Result<(), &'static str> {
    if raw.chars().any(|c| c.is_control()) {
        return Err("Directory name contains control characters");
    }
    let d = raw.trim();
    if d.is_empty() {
        return Err("Directory name is empty");
    }
    if d.starts_with('-') {
        return Err("Directory name must not start with '-'");
    }
    if d.contains('/') || d.contains('\\') || d == "." || d == ".." {
        return Err("Directory name must be a single folder name");
    }
    Ok(())
}

/// ブランチ名・タグ名等の Git Ref 名を検証します。
///
/// `-` 始まり、制御文字・空白、`git check-ref-format` 相当の禁止パターンを拒否します。
pub fn validate_git_ref_name(raw: &str) -> Result<(), &'static str> {
    if raw.chars().any(|c| c.is_control()) {
        return Err("Ref name contains control characters");
    }
    let name = raw.trim();
    if name.is_empty() {
        return Err("Ref name is empty");
    }
    if name.starts_with('-') {
        return Err("Ref name must not start with '-'");
    }
    if name.chars().any(|c| c.is_whitespace()) {
        return Err("Ref name contains whitespace characters");
    }
    if name.starts_with('/')
        || name.ends_with('/')
        || name.ends_with('.')
        || name.contains("..")
        || name.contains("//")
        || name.contains("@{")
        || name == "@"
    {
        return Err("Invalid Git ref format");
    }
    if name
        .chars()
        .any(|c| matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\'))
    {
        return Err("Ref name contains forbidden Git characters");
    }
    if name
        .split('/')
        .any(|seg| seg.is_empty() || seg.starts_with('.') || seg.ends_with(".lock"))
    {
        return Err("Invalid Git ref segment");
    }
    Ok(())
}

/// リモート名（`origin` 等）を検証します。
pub fn validate_remote_name(raw: &str) -> Result<(), &'static str> {
    if raw.chars().any(|c| c.is_control()) {
        return Err("Remote name contains control characters");
    }
    let name = raw.trim();
    if name.is_empty() {
        return Err("Remote name is empty");
    }
    if name.starts_with('-') {
        return Err("Remote name must not start with '-'");
    }
    if name.chars().any(|c| c.is_whitespace()) {
        return Err("Remote name contains whitespace characters");
    }
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err("Invalid remote name");
    }
    Ok(())
}

/// `--` を前置できないサブコマンド（`reset`, `rev-parse` 等）に渡すリビジョン引数を検証します。
pub fn validate_revision_arg(raw: &str) -> Result<(), &'static str> {
    if raw.chars().any(|c| c.is_control()) {
        return Err("Revision contains control characters");
    }
    let rev = raw.trim();
    if rev.is_empty() {
        return Err("Revision is empty");
    }
    if rev.starts_with('-') {
        return Err("Revision must not start with '-'");
    }
    if rev.chars().any(|c| c.is_whitespace()) {
        return Err("Revision contains whitespace characters");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_git_url_accepts_safe_urls_and_rejects_injection() {
        assert!(validate_git_url("https://github.com/user/repo.git").is_ok());
        assert!(validate_git_url("http://localhost:8080/org/repo.git").is_ok());
        assert!(validate_git_url("ssh://git@example.com:2222/org/repo.git").is_ok());
        assert!(validate_git_url("git://example.com/repo.git").is_ok());
        assert!(validate_git_url("git@github.com:user/repo.git").is_ok());

        // 引数インジェクション（先頭 '-'）・制御文字・空白・不正スキームを拒否
        assert!(validate_git_url("").is_err());
        assert!(validate_git_url("--upload-pack=evil").is_err());
        assert!(validate_git_url("-oProxyCommand=evil").is_err());
        assert!(validate_git_url("https://github.com/user/repo.git\n--upload-pack=evil").is_err());
        assert!(validate_git_url("https://github.com/user/repo.git\x07").is_err());
        assert!(validate_git_url("https://github.com/user/repo with spaces.git").is_err());
        assert!(validate_git_url("ext::sh -c evil").is_err());
        assert!(validate_git_url("fd::17/repo").is_err());
        assert!(validate_git_url("file:///etc/passwd").is_err());
        assert!(validate_git_url("https://").is_err());
        assert!(validate_git_url("git@-evil.com:repo.git").is_err());
        assert!(validate_git_url("-user@github.com:repo.git").is_err());
    }

    #[test]
    fn test_validate_clone_dir_name() {
        assert!(validate_clone_dir_name("crustgit").is_ok());
        assert!(validate_clone_dir_name("my repo").is_ok());
        assert!(validate_clone_dir_name("").is_err());
        assert!(validate_clone_dir_name("-evil").is_err());
        assert!(validate_clone_dir_name("--upload-pack=evil").is_err());
        assert!(validate_clone_dir_name(".").is_err());
        assert!(validate_clone_dir_name("..").is_err());
        assert!(validate_clone_dir_name("a/b").is_err());
        assert!(validate_clone_dir_name(r"a\b").is_err());
        assert!(validate_clone_dir_name("dir\x00name").is_err());
    }

    #[test]
    fn test_validate_git_ref_name_and_remote_name() {
        assert!(validate_git_ref_name("main").is_ok());
        assert!(validate_git_ref_name("feature/my-branch_1").is_ok());
        assert!(validate_git_ref_name("v1.0.0").is_ok());

        assert!(validate_git_ref_name("").is_err());
        assert!(validate_git_ref_name("-bad").is_err());
        assert!(validate_git_ref_name("--delete").is_err());
        assert!(validate_git_ref_name("feat..main").is_err());
        assert!(validate_git_ref_name("feat@{0}").is_err());
        assert!(validate_git_ref_name("feat~1").is_err());
        assert!(validate_git_ref_name("feat name").is_err());
        assert!(validate_git_ref_name("feat\n").is_err());
        assert!(validate_git_ref_name("feat.lock").is_err());

        assert!(validate_remote_name("origin").is_ok());
        assert!(validate_remote_name("upstream-2").is_ok());
        assert!(validate_remote_name("").is_err());
        assert!(validate_remote_name("-origin").is_err());
        assert!(validate_remote_name("origin/main").is_err());
        assert!(validate_remote_name("origin\x00").is_err());
    }

    #[test]
    fn test_sanitize_url_and_dir_name_input() {
        assert_eq!(
            sanitize_url_input("https://example.com/repo.git\r\n\x07"),
            "https://example.com/repo.git"
        );
        assert_eq!(
            sanitize_dir_name_input("my-repo\t\n\x1b"),
            "my-repo"
        );
    }
}
