//! 페이지 입력 항목(누름틀 + 양식 개체) 열거 API.
//!
//! 웹 폼 필러가 입력 위젯을 배치할 수 있도록, 한 페이지의 모든 입력 항목을
//! 화면 좌표(bbox)와 함께 JSON 배열로 반환한다.

use std::fmt::Write;

use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::FormType;
use crate::renderer::render_tree::{BoundingBox, FormObjectNode, RenderNode, RenderNodeType};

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

impl DocumentCore {
    /// 한 페이지의 모든 입력 항목(누름틀 + 양식 개체)을 bbox와 함께
    /// JSON 배열로 반환한다.
    ///
    /// 각 항목: `{kind, name, type, page, bbox, value, options, locator}`.
    /// `kind`는 `"form"` 또는 `"field"`. `bbox`는 산출 실패 시 `null`.
    pub fn get_page_input_fields_native(&self, page_num: u32) -> Result<String, HwpError> {
        let tree = self.build_page_tree_cached(page_num)?;

        // 1. 양식 개체 노드 수집
        let mut form_nodes: Vec<(&FormObjectNode, BoundingBox)> = Vec::new();
        collect_form_nodes(&tree.root, &mut form_nodes);

        let mut entries: Vec<String> = Vec::new();
        for (form, bbox) in &form_nodes {
            // PushButton 은 입력 항목이 아니므로 제외
            if form.form_type == FormType::PushButton {
                continue;
            }
            entries.push(self.form_entry_json(form, bbox, page_num));
        }

        // 2. 누름틀(ClickHere) 필드
        //  2a. 페이지에 등장하는 TextRun 을 (구역,문단) 키별로 수집
        use std::collections::HashMap;
        let mut runs_by_para: HashMap<(usize, usize), Vec<RunRect>> = HashMap::new();
        collect_text_runs(&tree.root, &mut runs_by_para);

        //  2b. 해당 문단들의 ClickHere field_ranges 에 대해 bbox 산출
        for ((sec, para), runs) in &runs_by_para {
            let p = match self.document.sections.get(*sec)
                .and_then(|s| s.paragraphs.get(*para))
            {
                Some(p) => p,
                None => continue,
            };
            let chars: Vec<char> = p.text.chars().collect();
            for fr in &p.field_ranges {
                let field = match p.controls.get(fr.control_idx) {
                    Some(crate::model::control::Control::Field(f))
                        if f.field_type == crate::model::control::FieldType::ClickHere => f,
                    _ => continue,
                };
                let bbox = field_bbox_from_runs(runs, fr.start_char_idx, fr.end_char_idx);
                let value: String = if fr.start_char_idx < fr.end_char_idx
                    && fr.end_char_idx <= chars.len()
                {
                    chars[fr.start_char_idx..fr.end_char_idx].iter().collect()
                } else {
                    String::new()
                };
                entries.push(field_entry_json(field, &value, bbox.as_ref(), page_num));
            }
        }

        Ok(format!("[{}]", entries.join(",")))
    }

    /// 양식 개체 1개를 JSON 객체 문자열로 직렬화한다.
    fn form_entry_json(
        &self,
        form: &FormObjectNode,
        bbox: &BoundingBox,
        page_num: u32,
    ) -> String {
        let type_str = match form.form_type {
            FormType::Edit => "text",
            FormType::CheckBox => "checkbox",
            FormType::ComboBox => "combo",
            FormType::RadioButton => "radio",
            FormType::PushButton => "button",
        };
        // 값: CheckBox/RadioButton 은 정수 value, Edit/ComboBox 는 text
        let value_json = match form.form_type {
            FormType::CheckBox | FormType::RadioButton => form.value.to_string(),
            _ => json_str(&form.text),
        };
        // 콤보 항목
        let options_json = if form.form_type == FormType::ComboBox {
            let items = super::form_query::extract_combobox_items_from_script(
                &self.document.extra_streams,
                &form.name,
            );
            let arr: Vec<String> = items.iter().map(|s| json_str(s)).collect();
            format!("[{}]", arr.join(","))
        } else {
            "[]".to_string()
        };
        // locator: setFormValue / setFormValueInCell 호출용 좌표
        let locator = if let Some((tpi, tci, cidx, cpi)) = form.cell_location {
            format!(
                r#"{{"kind":"cellForm","sec":{},"tablePara":{},"tableCi":{},"cellIdx":{},"cellPara":{},"formCi":{}}}"#,
                form.section_index, tpi, tci, cidx, cpi, form.control_index,
            )
        } else {
            format!(
                r#"{{"kind":"form","sec":{},"para":{},"ci":{}}}"#,
                form.section_index, form.para_index, form.control_index,
            )
        };
        let mut s = String::new();
        let _ = write!(
            s,
            r#"{{"kind":"form","name":{},"type":"{}","page":{},"bbox":{{"x":{:.1},"y":{:.1},"w":{:.1},"h":{:.1}}},"value":{},"options":{},"locator":{}}}"#,
            json_str(&form.name), type_str, page_num,
            bbox.x, bbox.y, bbox.width, bbox.height,
            value_json, options_json, locator,
        );
        s
    }
}

/// 렌더 트리를 재귀 순회하여 모든 FormObject 노드를 수집한다.
fn collect_form_nodes<'a>(
    node: &'a RenderNode,
    out: &mut Vec<(&'a FormObjectNode, BoundingBox)>,
) {
    if let RenderNodeType::FormObject(ref form) = node.node_type {
        out.push((form, node.bbox));
    }
    for child in &node.children {
        collect_form_nodes(child, out);
    }
}

use crate::renderer::render_tree::TextRunNode;
use crate::renderer::layout::compute_char_positions;
use crate::model::control::Field;

/// 렌더 트리를 순회하여 본문(셀 밖) TextRun 을 (구역,문단) 키로 수집한다.
///
/// 셀/글상자 내부 TextRun(`cell_context.is_some()`)은 이번 범위에서 제외한다
/// — 누름틀의 셀 내부 위치 해소는 후속 작업.
fn collect_text_runs(
    node: &RenderNode,
    out: &mut std::collections::HashMap<(usize, usize), Vec<RunRect>>,
) {
    if let RenderNodeType::TextRun(ref tr) = node.node_type {
        if tr.cell_context.is_none() {
            if let (Some(sec), Some(para), Some(cs)) =
                (tr.section_index, tr.para_index, tr.char_start)
            {
                let char_xs = compute_char_positions(&tr.text, &tr.style);
                let char_count = tr.text.chars().count();
                out.entry((sec, para)).or_default().push(RunRect {
                    bbox: node.bbox,
                    char_start: cs,
                    char_count,
                    char_xs,
                });
            }
        }
    }
    for child in &node.children {
        collect_text_runs(child, out);
    }
}

/// 누름틀 필드 1개를 JSON 객체 문자열로 직렬화한다.
fn field_entry_json(
    field: &Field,
    value: &str,
    bbox: Option<&BoundingBox>,
    page_num: u32,
) -> String {
    let name = field.field_name().unwrap_or("");
    let bbox_json = match bbox {
        Some(b) => format!(
            r#"{{"x":{:.1},"y":{:.1},"w":{:.1},"h":{:.1}}}"#,
            b.x, b.y, b.width, b.height,
        ),
        None => "null".to_string(),
    };
    format!(
        r#"{{"kind":"field","name":{},"type":"text","page":{},"bbox":{},"value":{},"options":[],"locator":{{"kind":"field","fieldId":{}}}}}"#,
        json_str(name), page_num, bbox_json, json_str(value), field.field_id,
    )
}

/// 문자열을 JSON 문자열 리터럴(따옴표 포함)로 직렬화한다.
fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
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

    #[test]
    fn get_page_input_fields_returns_valid_json() {
        use crate::wasm_api::HwpDocument;
        let bytes = std::fs::read("samples/hwpx/form-002.hwpx")
            .expect("form-002.hwpx 읽기 실패");
        let doc = HwpDocument::from_bytes(&bytes).expect("파싱 실패");
        let json = doc.get_page_input_fields_native(0).expect("쿼리 실패");
        // 유효한 JSON 배열로 파싱 가능해야 한다
        let parsed: serde_json::Value =
            serde_json::from_str(&json).expect("유효한 JSON 아님");
        assert!(parsed.is_array());
        // 각 항목은 kind/name/type/locator/bbox 키를 모두 가진다
        for item in parsed.as_array().unwrap() {
            assert!(item.get("kind").is_some());
            assert!(item.get("name").is_some());
            assert!(item.get("type").is_some());
            assert!(item.get("locator").is_some());
            assert!(item.get("bbox").is_some()); // 값 또는 null
        }
    }

    #[test]
    fn form_002_lists_form_objects() {
        use crate::wasm_api::HwpDocument;
        let bytes = std::fs::read("samples/hwpx/form-002.hwpx")
            .expect("form-002.hwpx 읽기 실패");
        let doc = HwpDocument::from_bytes(&bytes).expect("파싱 실패");
        let json = doc.get_page_input_fields_native(0).expect("쿼리 실패");
        // 유효한 JSON 배열이며, 양식 개체가 1개 이상
        assert!(json.starts_with('['), "배열이 아님: {}", json);
        assert!(json.contains("\"kind\":\"form\""), "form 항목 없음: {}", json);
        // 각 form 항목은 type 키를 가진다
        assert!(json.contains("\"type\":"));
    }
}
