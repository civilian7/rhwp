//! 페이지 입력 항목(누름틀 + 양식 개체) 열거 API.
//!
//! 웹 폼 필러가 입력 위젯을 배치할 수 있도록, 한 페이지의 모든 입력 항목을
//! 화면 좌표(bbox)와 함께 JSON 배열로 반환한다.

use crate::renderer::render_tree::BoundingBox;

/// 한 TextRun의 화면 사각형 + 문단 내 문자 범위.
///
/// `char_start`는 문단 내 시작 오프셋, `char_xs`는 런 텍스트의 각 문자 경계
/// 누적 x오프셋(`compute_char_positions` 결과, 길이 = 문자수 + 1).
#[derive(Debug, Clone)]
pub(crate) struct RunRect {
    pub bbox: BoundingBox,
    pub char_start: usize,
    pub char_count: usize,
    pub char_xs: Vec<f64>,
}

/// 필드 문자 범위 `[field_start, field_end)`에 걸치는 런들의 사각형 합집합을 구한다.
///
/// 범위에 걸치는 런이 하나도 없으면 `None`.
/// 빈 필드(`field_start == field_end`)는 시작 지점의 0폭 사각형을 반환한다.
pub(crate) fn field_bbox_from_runs(
    runs: &[RunRect],
    field_start: usize,
    field_end: usize,
) -> Option<BoundingBox> {
    let mut acc: Option<BoundingBox> = None;
    for run in runs {
        let run_end = run.char_start + run.char_count;
        // 빈 필드: 시작 지점이 런 범위 안(끝 포함)이면 0폭 박스
        let overlaps = if field_start == field_end {
            field_start >= run.char_start && field_start <= run_end
        } else {
            field_start < run_end && field_end > run.char_start
        };
        if !overlaps {
            continue;
        }
        let local_start = field_start.saturating_sub(run.char_start);
        let local_end = (field_end.min(run_end)).saturating_sub(run.char_start);
        let xs = &run.char_xs;
        if xs.is_empty() {
            continue;
        }
        let x0 = run.bbox.x + xs[local_start.min(xs.len() - 1)];
        let x1 = run.bbox.x + xs[local_end.min(xs.len() - 1)];
        let seg = BoundingBox {
            x: x0.min(x1),
            y: run.bbox.y,
            width: (x1 - x0).abs(),
            height: run.bbox.height,
        };
        acc = Some(match acc {
            None => seg,
            Some(a) => union_box(&a, &seg),
        });
    }
    acc
}

/// 두 박스를 포함하는 최소 박스.
fn union_box(a: &BoundingBox, b: &BoundingBox) -> BoundingBox {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    let right = (a.x + a.width).max(b.x + b.width);
    let bottom = (a.y + a.height).max(b.y + b.height);
    BoundingBox { x, y, width: right - x, height: bottom - y }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(char_start: usize, n: usize, x: f64, y: f64, char_w: f64) -> RunRect {
        let char_xs: Vec<f64> = (0..=n).map(|i| i as f64 * char_w).collect();
        RunRect {
            bbox: BoundingBox { x, y, width: n as f64 * char_w, height: 16.0 },
            char_start,
            char_count: n,
            char_xs,
        }
    }

    #[test]
    fn field_within_single_run() {
        // 런: 문자 0..10 @ x=100, 폭 8/문자
        let runs = vec![run(0, 10, 100.0, 50.0, 8.0)];
        // 필드: 문자 2..5
        let b = field_bbox_from_runs(&runs, 2, 5).unwrap();
        assert!((b.x - 116.0).abs() < 0.01);   // 100 + 2*8
        assert!((b.width - 24.0).abs() < 0.01); // (5-2)*8
        assert!((b.y - 50.0).abs() < 0.01);
        assert!((b.height - 16.0).abs() < 0.01);
    }

    #[test]
    fn field_spanning_two_runs() {
        // 런A 문자 0..5 @x=100, 런B 문자 5..10 @x=200(다른 줄, y=70)
        let runs = vec![
            run(0, 5, 100.0, 50.0, 8.0),
            run(5, 5, 200.0, 70.0, 8.0),
        ];
        // 필드 3..8 → 런A의 3..5 + 런B의 5..8
        let b = field_bbox_from_runs(&runs, 3, 8).unwrap();
        // x: min(100+24, 200+0)=124, right: max(100+40, 200+24)=224
        assert!((b.x - 124.0).abs() < 0.01);
        assert!((b.width - 100.0).abs() < 0.01);
        // y: min(50,70)=50, bottom: max(66,86)=86
        assert!((b.y - 50.0).abs() < 0.01);
        assert!((b.height - 36.0).abs() < 0.01);
    }

    #[test]
    fn empty_field_zero_width() {
        let runs = vec![run(0, 10, 100.0, 50.0, 8.0)];
        let b = field_bbox_from_runs(&runs, 4, 4).unwrap();
        assert!((b.x - 132.0).abs() < 0.01); // 100 + 4*8
        assert!((b.width - 0.0).abs() < 0.01);
    }

    #[test]
    fn no_overlap_returns_none() {
        let runs = vec![run(0, 5, 100.0, 50.0, 8.0)];
        assert!(field_bbox_from_runs(&runs, 10, 12).is_none());
    }
}
