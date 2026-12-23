//! ブランチ・タグ等の Git 参照名衝突検査モジュール。

use std::path::Path;

use super::command::new_git_command;

/// 作成・リネーム対象の参照種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefTargetKind {
    Branch,
    Tag,
}

/// 既存のローカルブランチ・タグとの参照名衝突種別。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefConflictKind {
    /// 既存のローカルブランチと衝突（完全一致・大文字小文字違い・階層衝突）。
    ExistingBranch(String),
    /// 既存のタグと衝突（完全一致・大文字小文字違い・階層衝突）。
    ExistingTag(String),
}

/// 大文字・小文字非区別（ASCII）で `/` 境界の階層衝突があるかを判定します。
fn has_ref_hierarchy_conflict_ci(cand: &str, existing: &str) -> bool {
    let cand_lower = cand.to_ascii_lowercase();
    let existing_lower = existing.to_ascii_lowercase();
    cand_lower
        .strip_prefix(&existing_lower)
        .is_some_and(|rest| rest.starts_with('/'))
        || existing_lower
            .strip_prefix(&cand_lower)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// `git for-each-ref --format=%(refname) refs/heads refs/tags` の出力から、
/// 候補名が既存のローカルブランチ・タグと衝突しないか検査します。
pub fn find_ref_name_conflict(
    for_each_ref_output: &str,
    candidate: &str,
    target_kind: RefTargetKind,
    ignore_local_branch: Option<&str>,
) -> Result<(), RefConflictKind> {
    let cand = candidate.trim();
    if cand.is_empty() {
        return Ok(());
    }

    // 1. 既存ローカルブランチとの衝突検査（優先）
    for line in for_each_ref_output.lines() {
        let Some(existing) = line.trim().strip_prefix("refs/heads/") else {
            continue;
        };
        if ignore_local_branch == Some(existing) {
            continue;
        }
        if existing.eq_ignore_ascii_case(cand)
            || (target_kind == RefTargetKind::Branch
                && has_ref_hierarchy_conflict_ci(cand, existing))
        {
            return Err(RefConflictKind::ExistingBranch(existing.to_string()));
        }
    }

    // 2. 既存タグとの衝突検査
    for line in for_each_ref_output.lines() {
        let Some(existing) = line.trim().strip_prefix("refs/tags/") else {
            continue;
        };
        if existing.eq_ignore_ascii_case(cand)
            || (target_kind == RefTargetKind::Tag && has_ref_hierarchy_conflict_ci(cand, existing))
        {
            return Err(RefConflictKind::ExistingTag(existing.to_string()));
        }
    }

    Ok(())
}

/// リポジトリ内の既存ローカルブランチ・タグと候補名の衝突を検査します。
///
/// `git for-each-ref` の実行自体が失敗した場合は `Ok(())` を返し、Git 本体のエラー処理に委ねます。
pub fn check_ref_name_conflict(
    working_dir: &Path,
    candidate: &str,
    target_kind: RefTargetKind,
    ignore_local_branch: Option<&str>,
) -> Result<(), RefConflictKind> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args([
        "for-each-ref",
        "--format=%(refname)",
        "refs/heads",
        "refs/tags",
    ]);
    let Ok(output) = cmd.output() else {
        return Ok(());
    };
    if !output.status.success() {
        return Ok(());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    find_ref_name_conflict(&stdout, candidate, target_kind, ignore_local_branch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_find_ref_name_conflict() {
        let refs = concat!(
            "refs/heads/main\n",
            "refs/heads/feature/foo\n",
            "refs/heads/release\n",
            "refs/tags/v1.0.0\n",
            "refs/tags/release/v1\n",
        );

        // 完全一致・大文字小文字違い（ローカルブランチ）
        assert_eq!(
            find_ref_name_conflict(refs, "feature/foo", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingBranch("feature/foo".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(refs, "Feature/Foo", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingBranch("feature/foo".to_string()))
        );

        // 完全一致・大文字小文字違い（ブランチ⇔タグ間）
        assert_eq!(
            find_ref_name_conflict(refs, "V1.0.0", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingTag("v1.0.0".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(refs, "Main", RefTargetKind::Tag, None),
            Err(RefConflictKind::ExistingBranch("main".to_string()))
        );

        // 同一名前空間内の階層衝突（子→親・親→子・大文字小文字違い）
        assert_eq!(
            find_ref_name_conflict(refs, "feature", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingBranch("feature/foo".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(refs, "Feature/foo/sub", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingBranch("feature/foo".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(refs, "Release", RefTargetKind::Tag, None),
            Err(RefConflictKind::ExistingBranch("release".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(refs, "RELEASE/V1/hotfix", RefTargetKind::Tag, None),
            Err(RefConflictKind::ExistingTag("release/v1".to_string()))
        );

        // ブランチ⇔タグ間の階層重複は衝突扱いにならない
        assert_eq!(
            find_ref_name_conflict(refs, "release/v2", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingBranch("release".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(refs, "feature/foo/sub", RefTargetKind::Tag, None),
            Ok(())
        );
        assert_eq!(
            find_ref_name_conflict(refs, "release/v1", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingBranch("release".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(
                "refs/tags/release/v1\n",
                "release/v1",
                RefTargetKind::Branch,
                None
            ),
            Err(RefConflictKind::ExistingTag("release/v1".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(
                "refs/heads/release\n",
                "release/v1",
                RefTargetKind::Tag,
                None
            ),
            Ok(())
        );
        assert_eq!(
            find_ref_name_conflict(
                "refs/tags/release/v1\n",
                "release",
                RefTargetKind::Branch,
                None
            ),
            Ok(())
        );

        // ignore_local_branch 指定時は自身のケース変更リネームを許可する
        assert_eq!(
            find_ref_name_conflict(
                refs,
                "feature/Foo",
                RefTargetKind::Branch,
                Some("feature/foo")
            ),
            Ok(())
        );
        // 他のブランチ・タグとの衝突は引き続き検出する
        assert_eq!(
            find_ref_name_conflict(refs, "Main", RefTargetKind::Branch, Some("feature/foo")),
            Err(RefConflictKind::ExistingBranch("main".to_string()))
        );

        // 非衝突時は Ok(()) を返す
        assert_eq!(
            find_ref_name_conflict(refs, "feature/bar", RefTargetKind::Branch, None),
            Ok(())
        );
        assert_eq!(
            find_ref_name_conflict(refs, "feature/foobar", RefTargetKind::Branch, None),
            Ok(())
        );
        assert_eq!(
            find_ref_name_conflict(refs, "v2.0.0", RefTargetKind::Tag, None),
            Ok(())
        );
        assert_eq!(
            find_ref_name_conflict(refs, "   ", RefTargetKind::Branch, None),
            Ok(())
        );
    }
}
