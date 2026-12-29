//! Logs 画面のパス検索クエリ正規化・Git pathspec 生成・ワイルドカード照合ヘルパー。

/// Windows 準拠のパス検索クエリを正規化・検証します。
///
/// 禁則文字（`<`, `>`, `"`, `|`）、ドライブレター付き絶対パス（`[A-Za-z]:`）、
/// 親ディレクトリ参照（`..`）を含む場合は `None` を返します。
pub(super) fn normalize_windows_path_query(query: &str) -> Option<String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    let cleaned: String = trimmed.chars().filter(|c| !c.is_control()).collect();
    if cleaned.is_empty() {
        return None;
    }
    if cleaned.chars().any(|c| matches!(c, '<' | '>' | '"' | '|')) {
        return None;
    }
    let mut normalized = cleaned.replace('\\', "/");
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return None;
    }
    if normalized.split('/').any(|seg| seg == "..") {
        return None;
    }
    while let Some(rest) = normalized
        .strip_prefix("./")
        .or_else(|| normalized.strip_prefix('/'))
    {
        normalized = rest.to_string();
    }
    if normalized.is_empty() {
        return None;
    }
    Some(normalized)
}

/// Windows 準拠のファイルパス検索クエリから Git pathspec（`:(top,icase)...`）を組み立てます。
pub(super) fn build_path_search_pathspec(
    query: &str,
    scope_anchor: Option<&str>,
) -> Option<String> {
    let normalized = normalize_windows_path_query(query)?;
    let has_wildcard = normalized.contains('*') || normalized.contains('?');
    let escaped = normalized.replace('[', r"\[").replace(']', r"\]");
    let pattern = if has_wildcard {
        escaped
    } else {
        format!("*{escaped}*")
    };

    if let Some(raw_anchor) = scope_anchor {
        let anchor_norm = raw_anchor.replace('\\', "/");
        let anchor_trimmed = anchor_norm.trim_end_matches('/');
        if !anchor_trimmed.is_empty() {
            let escaped_anchor = anchor_trimmed
                .replace('[', r"\[")
                .replace(']', r"\]")
                .replace('*', r"\*")
                .replace('?', r"\?");
            let anchor_segs: Vec<&str> = anchor_trimmed.split('/').collect();
            let norm_segs: Vec<&str> = normalized.split('/').collect();
            if norm_segs.len() >= anchor_segs.len()
                && anchor_segs
                    .iter()
                    .zip(norm_segs.iter())
                    .all(|(a, b)| a.to_lowercase() == b.to_lowercase())
            {
                let rest_segs = &norm_segs[anchor_segs.len()..];
                if rest_segs.is_empty() {
                    return Some(format!(":(top,icase){escaped_anchor}/*"));
                }
                let rest = rest_segs.join("/");
                let escaped_rest = rest.replace('[', r"\[").replace(']', r"\]");
                let rest_has_wildcard = rest.contains('*') || rest.contains('?');
                return if rest_has_wildcard {
                    Some(format!(":(top,icase){escaped_anchor}/{escaped_rest}"))
                } else {
                    Some(format!(":(top,icase){escaped_anchor}/{escaped_rest}*"))
                };
            }
            return Some(format!(":(top,icase){escaped_anchor}/{pattern}"));
        }
    }

    Some(format!(":(top,icase){pattern}"))
}

/// `*`（0文字以上）と `?`（任意の1文字）のみをワイルドカードとして照合します。
pub(super) fn wildcard_match_chars(pattern: &[char], text: &[char]) -> bool {
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti: usize = 0;

    while ti < text.len() {
        if pi < pattern.len() && (pattern[pi] == '?' || pattern[pi] == text[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star_pi = Some(pi);
            pi += 1;
            star_ti = ti;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }

    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
}

/// ファイル単位スコープ時に対象ファイルパス `path` が Windows 仕様の検索クエリに一致するか判定します。
pub(super) fn matches_windows_path_query(path: &str, query: &str) -> bool {
    let Some(norm_query) = normalize_windows_path_query(query) else {
        return false;
    };
    let mut norm_path = path.replace('\\', "/");
    while let Some(rest) = norm_path
        .strip_prefix("./")
        .or_else(|| norm_path.strip_prefix('/'))
    {
        norm_path = rest.to_string();
    }
    let query_lower = norm_query.to_lowercase();
    let path_lower = norm_path.to_lowercase();
    if query_lower.contains('*') || query_lower.contains('?') {
        let p_chars: Vec<char> = query_lower.chars().collect();
        let t_chars: Vec<char> = path_lower.chars().collect();
        wildcard_match_chars(&p_chars, &t_chars)
    } else {
        path_lower.contains(&query_lower)
    }
}
