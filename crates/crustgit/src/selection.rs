//! リスト選択状態管理モジュール。
//!
//! UI リスト（変更ファイル一覧等）における単一選択、Ctrl 組み合わせ選択、Shift 範囲選択、右クリック選択の挙動を管理します。

use std::collections::HashSet;

/// UI リストの複数選択状態を管理する構造体。
#[derive(Debug, Clone, Default)]
pub struct SelectionState {
    pub selected: HashSet<usize>,
    pub last_clicked: Option<usize>,
}

impl SelectionState {
    /// 選択状態をクリアします。
    pub fn clear(&mut self) {
        self.selected.clear();
        self.last_clicked = None;
    }

    /// 指定されたインデックスが選択中かを返します。
    pub fn is_selected(&self, idx: usize) -> bool {
        self.selected.contains(&idx)
    }

    /// 左クリックイベント（Ctrl / Shift 修飾キー対応）を処理します。
    pub fn handle_left_click(&mut self, idx: usize, ctrl: bool, shift: bool) {
        if shift {
            if let Some(anchor) = self.last_clicked {
                if !ctrl {
                    self.selected.clear();
                }
                let (start, end) = if anchor <= idx {
                    (anchor, idx)
                } else {
                    (idx, anchor)
                };
                for i in start..=end {
                    self.selected.insert(i);
                }
                return;
            }
        }

        if ctrl {
            if self.selected.contains(&idx) {
                self.selected.remove(&idx);
            } else {
                self.selected.insert(idx);
            }
            self.last_clicked = Some(idx);
        } else {
            self.selected.clear();
            self.selected.insert(idx);
            self.last_clicked = Some(idx);
        }
    }

    /// 右クリックイベントを処理します（既に選択済みのアイテム群に対する右クリック時は選択状態を維持）。
    pub fn handle_right_click(&mut self, idx: usize) {
        if !self.selected.contains(&idx) {
            self.selected.clear();
            self.selected.insert(idx);
            self.last_clicked = Some(idx);
        }
    }

    /// 選択インデックスを昇順ソートした Vec として返します。
    pub fn sorted_indices(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.selected.iter().copied().collect();
        v.sort_unstable();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_selection_behaviors() {
        let mut sel = SelectionState::default();
        sel.handle_left_click(1, false, false);
        assert_eq!(sel.sorted_indices(), vec![1]);

        sel.handle_left_click(4, false, true);
        assert_eq!(sel.sorted_indices(), vec![1, 2, 3, 4]);

        sel.handle_left_click(2, true, false);
        assert_eq!(sel.sorted_indices(), vec![1, 3, 4]);

        // 既に選択済みの行を右クリック -> 複数選択を維持
        sel.handle_right_click(3);
        assert_eq!(sel.sorted_indices(), vec![1, 3, 4]);

        // 未選択の行を右クリック -> 単一選択にリセット
        sel.handle_right_click(0);
        assert_eq!(sel.sorted_indices(), vec![0]);
    }
}
