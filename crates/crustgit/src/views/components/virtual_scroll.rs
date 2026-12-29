//! 仮想スクロールの描画範囲算出ユーティリティ群。

/// 固定行高リスト向けの仮想スクロール描画範囲 `(start, end, top_spacer, bottom_spacer)` を算出します。
pub fn compute_fixed_virtual_window(
    total_items: usize,
    row_height: f32,
    scroll_offset: f32,
    viewport_height: f32,
    overscan: usize,
) -> (usize, usize, f32, f32) {
    if total_items == 0 || row_height <= 0.0 {
        return (0, 0, 0.0, 0.0);
    }
    let first_visible = (scroll_offset.max(0.0) / row_height).floor() as usize;
    let visible_count = (viewport_height.max(0.0) / row_height).ceil() as usize + 1;
    let start = first_visible.saturating_sub(overscan).min(total_items);
    let end = (first_visible + visible_count + overscan).min(total_items);
    let top_spacer = start as f32 * row_height;
    let bottom_spacer = (total_items - end) as f32 * row_height;
    (start, end, top_spacer, bottom_spacer)
}

/// 可変行高さに対応した仮想スクロールの描画範囲 `(start, end, top_spacer, bottom_spacer)` を算出します。
#[cfg(test)]
pub fn compute_virtual_window_variable<F>(
    row_count: usize,
    scroll_offset_y: f32,
    viewport_height: f32,
    overscan: usize,
    row_height: F,
) -> (usize, usize, f32, f32)
where
    F: Fn(usize) -> f32,
{
    if row_count == 0 {
        return (0, 0, 0.0, 0.0);
    }
    let vp_h = viewport_height.max(1.0);
    let offset = scroll_offset_y.max(0.0);
    let view_bottom = offset + vp_h;

    let mut y = 0.0_f32;
    let mut first_visible = row_count;
    let mut last_visible = row_count;

    for i in 0..row_count {
        let h = row_height(i);
        let next_y = y + h;
        if first_visible == row_count && next_y > offset {
            first_visible = i;
        }
        if next_y >= view_bottom {
            last_visible = i + 1;
            break;
        }
        y = next_y;
    }

    if first_visible == row_count {
        first_visible = row_count.saturating_sub(1);
    }
    let start = first_visible.saturating_sub(overscan);
    let end = (last_visible + overscan).min(row_count);

    let top_spacer: f32 = (0..start).map(&row_height).sum();
    let bottom_spacer: f32 = (end..row_count).map(&row_height).sum();

    (start, end, top_spacer, bottom_spacer)
}

/// 事前計算済みの累積 Y 座標配列 `row_offsets`（長さ `row_count + 1`、`row_offsets[0] == 0.0`）から
/// 仮想スクロールの描画範囲 `(start, end, top_spacer, bottom_spacer)` を `O(log N)` で算出します。
pub fn compute_virtual_window_from_offsets(
    row_offsets: &[f32],
    scroll_offset_y: f32,
    viewport_height: f32,
    overscan: usize,
) -> (usize, usize, f32, f32) {
    let row_count = row_offsets.len().saturating_sub(1);
    if row_count == 0 {
        return (0, 0, 0.0, 0.0);
    }
    let vp_h = viewport_height.max(1.0);
    let offset = scroll_offset_y.max(0.0);
    let view_bottom = offset + vp_h;

    let next_ys = &row_offsets[1..];
    let first_visible = next_ys
        .partition_point(|&next_y| next_y <= offset)
        .min(row_count - 1);
    let last_visible = (next_ys.partition_point(|&next_y| next_y < view_bottom) + 1).min(row_count);

    let start = first_visible.saturating_sub(overscan);
    let end = (last_visible + overscan).min(row_count);

    let total_height = row_offsets[row_count];
    let top_spacer = row_offsets[start];
    let bottom_spacer = (total_height - row_offsets[end]).max(0.0);

    (start, end, top_spacer, bottom_spacer)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 固定行高の仮想スクロールウィンドウ計算について、基本動作と境界値（件数0・行高0）を検証する。
    #[test]
    fn test_compute_fixed_virtual_window_basic_and_edges() {
        // 境界値: 行数 0 または行高 0 のときは空範囲
        assert_eq!(
            compute_fixed_virtual_window(0, 26.0, 0.0, 200.0, 3),
            (0, 0, 0.0, 0.0)
        );
        assert_eq!(
            compute_fixed_virtual_window(10, 0.0, 0.0, 200.0, 3),
            (0, 0, 0.0, 0.0)
        );

        // 100 items, row_height = 20, scroll = 0, vp = 100 (visible=6), overscan = 2 -> (0, 8)
        let (s0, e0, top0, bot0) = compute_fixed_virtual_window(100, 20.0, 0.0, 100.0, 2);
        assert_eq!((s0, e0), (0, 8));
        assert!((top0 - 0.0).abs() < 1e-4);
        assert!((bot0 - 92.0 * 20.0).abs() < 1e-4);

        // scroll = 200 (first_visible = 10), vp = 100 (visible=6), overscan = 2 -> (8, 18)
        let (s1, e1, top1, bot1) = compute_fixed_virtual_window(100, 20.0, 200.0, 100.0, 2);
        assert_eq!((s1, e1), (8, 18));
        assert!((top1 - 8.0 * 20.0).abs() < 1e-4);
        assert!((bot1 - 82.0 * 20.0).abs() < 1e-4);
    }

    /// 可変行高（ヘッダー行と通常行の混在）における仮想スクロールウィンドウとスペーサー高の計算を検証する。
    #[test]
    fn test_compute_virtual_window_variable_mixed_heights() {
        // 0: header(28), 1..=3: item(24*3=72), 4: header(28), 5..=7: item(24*3=72) -> total=200
        let heights = [28.0, 24.0, 24.0, 24.0, 28.0, 24.0, 24.0, 24.0];
        let (s0, e0, top0, bot0) =
            compute_virtual_window_variable(heights.len(), 0.0, 60.0, 1, |i| heights[i]);
        assert_eq!(s0, 0);
        assert_eq!(e0, 4); // visible 0..3 (28+24+24=76 >= 60), + overscan 1 => 4
        assert_eq!(top0, 0.0);
        assert_eq!(bot0, 28.0 + 24.0 * 3.0);

        // offset = 40.0 (inside row 1: 28..52), vp = 60.0 (bottom = 100.0 => row 3 ends at 100.0)
        let (s1, e1, top1, bot1) =
            compute_virtual_window_variable(heights.len(), 40.0, 60.0, 1, |i| heights[i]);
        assert_eq!(s1, 0); // first_visible=1, -1 => 0
        assert_eq!(e1, 5); // last_visible=4, +1 => 5
        assert_eq!(top1, 0.0);
        assert_eq!(bot1, 24.0 * 3.0);

        // offset = 100.0 (starts right at row 4 header), vp = 50.0 (bottom = 150.0)
        // y=100: row4(128), row5(152 >= 150) => last_visible = 6, overscan=0 => e2=6
        let (s2, e2, top2, bot2) =
            compute_virtual_window_variable(heights.len(), 100.0, 50.0, 0, |i| heights[i]);
        assert_eq!(s2, 4);
        assert_eq!(top2, 100.0);
        assert_eq!(e2, 6);
        assert_eq!(bot2, 48.0);
    }

    /// 累積オフセット配列版が、逐次計算版と全パターン（スクロール位置・ビューポート高・オーバースキャン）で一致することを検証する。
    #[test]
    fn test_compute_virtual_window_from_offsets_matches_variable() {
        // 空配列 / 1要素配列（row_count == 0）
        assert_eq!(
            compute_virtual_window_from_offsets(&[], 0.0, 100.0, 2),
            compute_virtual_window_variable(0, 0.0, 100.0, 2, |_| 24.0)
        );
        assert_eq!(
            compute_virtual_window_from_offsets(&[0.0], 20.0, 100.0, 2),
            compute_virtual_window_variable(0, 20.0, 100.0, 2, |_| 24.0)
        );

        // 混在高さ
        let heights = [28.0, 24.0, 24.0, 32.0, 28.0, 24.0, 18.0, 24.0, 28.0, 24.0];
        let mut offsets = Vec::with_capacity(heights.len() + 1);
        let mut acc = 0.0_f32;
        offsets.push(acc);
        for &h in &heights {
            acc += h;
            offsets.push(acc);
        }

        let scroll_offsets = [-10.0, 0.0, 27.5, 28.0, 40.0, 100.0, 150.0, 240.0, 500.0];
        let viewports = [0.0, 1.0, 20.0, 50.0, 60.0, 120.0, 400.0];
        let overscans = [0, 1, 3, 20];

        for &scroll_y in &scroll_offsets {
            for &vp_h in &viewports {
                for &overscan in &overscans {
                    let expected = compute_virtual_window_variable(
                        heights.len(),
                        scroll_y,
                        vp_h,
                        overscan,
                        |i| heights[i],
                    );
                    let actual =
                        compute_virtual_window_from_offsets(&offsets, scroll_y, vp_h, overscan);
                    assert_eq!(
                        actual.0, expected.0,
                        "start mismatch: scroll={scroll_y}, vp={vp_h}, overscan={overscan}"
                    );
                    assert_eq!(
                        actual.1, expected.1,
                        "end mismatch: scroll={scroll_y}, vp={vp_h}, overscan={overscan}"
                    );
                    assert!(
                        (actual.2 - expected.2).abs() < 1e-4,
                        "top_spacer mismatch: actual={}, expected={}",
                        actual.2,
                        expected.2
                    );
                    assert!(
                        (actual.3 - expected.3).abs() < 1e-4,
                        "bottom_spacer mismatch: actual={}, expected={}",
                        actual.3,
                        expected.3
                    );
                }
            }
        }
    }
}
