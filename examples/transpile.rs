// 방식 B PoC: HWP 문서 → 빌드 스펙(JSON)
// 추출: 문단 텍스트 + 문단/글자 서식 + 표(병합) + 그림 + 각주 + 수식 + 기본 도형.
use base64::Engine;
use rhwp::model::control::Control;
use rhwp::model::shape::ShapeObject;
use rhwp::model::style::{Alignment, UnderlineType};
use std::fs;

fn align_str(a: Alignment) -> &'static str {
    match a {
        Alignment::Left => "left",
        Alignment::Right => "right",
        Alignment::Center => "center",
        Alignment::Distribute => "distribute",
        Alignment::Justify | Alignment::Split => "justify",
    }
}

fn cell_text(cell: &rhwp::model::table::Cell) -> String {
    cell.paragraphs
        .iter()
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

fn main() {
    let input = std::env::args()
        .nth(1)
        .expect("usage: transpile <input.hwp> <out.json>");
    let out = std::env::args()
        .nth(2)
        .expect("usage: transpile <input.hwp> <out.json>");

    let data = fs::read(&input).expect("read");
    let doc = rhwp::parser::parse_hwp(&data).expect("parse");
    let cshapes = &doc.doc_info.char_shapes;
    let pshapes = &doc.doc_info.para_shapes;

    let mut paragraphs: Vec<serde_json::Value> = Vec::new();
    let mut tables: Vec<serde_json::Value> = Vec::new();
    let mut pictures: Vec<serde_json::Value> = Vec::new();
    let mut footnotes: Vec<serde_json::Value> = Vec::new();
    let mut equations: Vec<serde_json::Value> = Vec::new();
    let mut shapes: Vec<serde_json::Value> = Vec::new();
    let mut pic_unresolved = 0usize;
    let mut shape_skipped = 0usize;

    for sec in &doc.sections {
        for p in &sec.paragraphs {
            let para_idx = paragraphs.len();
            let pf = pshapes.get(p.para_shape_id as usize).map(|ps| {
                serde_json::json!({
                    "alignment": align_str(ps.alignment),
                    "marginLeft": ps.margin_left,
                    "marginRight": ps.margin_right,
                    "indent": ps.indent,
                    "spacingBefore": ps.spacing_before,
                    "spacingAfter": ps.spacing_after,
                    "lineSpacing": ps.line_spacing,
                })
            });
            let nchars = p.text.chars().count() as u32;
            let mut runs: Vec<serde_json::Value> = Vec::new();
            for (i, r) in p.char_shapes.iter().enumerate() {
                let start = r.start_pos;
                let end = p
                    .char_shapes
                    .get(i + 1)
                    .map(|n| n.start_pos)
                    .unwrap_or(nchars);
                if start >= end {
                    continue;
                }
                if let Some(cs) = cshapes.get(r.char_shape_id as usize) {
                    runs.push(serde_json::json!({
                        "s": start,
                        "e": end,
                        "cf": {
                            "bold": cs.bold,
                            "italic": cs.italic,
                            "fontSize": cs.base_size,
                            "textColor": cs.text_color,
                            "underline": cs.underline_type != UnderlineType::None,
                        }
                    }));
                }
            }
            paragraphs.push(serde_json::json!({
                "text": p.text,
                "pf": pf,
                "runs": runs,
            }));

            for c in &p.controls {
                match c {
                    Control::Table(t) => {
                        let cells: Vec<serde_json::Value> = t
                            .cells
                            .iter()
                            .map(|cell| {
                                serde_json::json!([cell.row, cell.col, cell_text(cell)])
                            })
                            .collect();
                        let merges: Vec<serde_json::Value> = t
                            .cells
                            .iter()
                            .filter(|c| c.col_span > 1 || c.row_span > 1)
                            .map(|c| {
                                serde_json::json!([
                                    c.row,
                                    c.col,
                                    c.row + c.row_span - 1,
                                    c.col + c.col_span - 1,
                                ])
                            })
                            .collect();
                        tables.push(serde_json::json!({
                            "rows": t.row_count,
                            "cols": t.col_count,
                            "cells": cells,
                            "merges": merges,
                        }));
                    }
                    Control::Picture(pic) => {
                        let bid = pic.image_attr.bin_data_id;
                        match doc.bin_data_content.iter().find(|c| c.id == bid) {
                            Some(bin) => pictures.push(serde_json::json!({
                                "width": pic.common.width,
                                "height": pic.common.height,
                                "ext": bin.extension,
                                "data_b64": base64::engine::general_purpose::STANDARD
                                    .encode(&bin.data),
                            })),
                            None => pic_unresolved += 1,
                        }
                    }
                    Control::Footnote(fne) => {
                        let text = fne
                            .paragraphs
                            .iter()
                            .map(|fp| fp.text.as_str())
                            .collect::<Vec<_>>()
                            .join(" ");
                        footnotes.push(serde_json::json!({
                            "para": para_idx,
                            "text": text,
                        }));
                    }
                    Control::Equation(eq) => {
                        equations.push(serde_json::json!({
                            "para": para_idx,
                            "script": eq.script,
                            "fontSize": eq.font_size,
                            "color": eq.color,
                        }));
                    }
                    Control::Shape(so) => {
                        let info = match &**so {
                            ShapeObject::Rectangle(r) => Some(("rect", &r.common)),
                            ShapeObject::Ellipse(e) => Some(("ellipse", &e.common)),
                            ShapeObject::Line(l) => Some(("line", &l.common)),
                            _ => None,
                        };
                        match info {
                            Some((st, cm)) => shapes.push(serde_json::json!({
                                "para": para_idx,
                                "type": st,
                                "width": cm.width,
                                "height": cm.height,
                                "horzOffset": cm.horizontal_offset,
                                "vertOffset": cm.vertical_offset,
                                "treatAsChar": cm.treat_as_char,
                            })),
                            None => shape_skipped += 1,
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    let spec = serde_json::json!({
        "source": input,
        "paragraphs": paragraphs,
        "tables": tables,
        "pictures": pictures,
        "footnotes": footnotes,
        "equations": equations,
        "shapes": shapes,
        "skipped": {
            "pictures_unresolved": pic_unresolved,
            "shapes_unsupported": shape_skipped,
        },
    });
    fs::write(&out, serde_json::to_string_pretty(&spec).unwrap()).expect("write");
    eprintln!(
        "추출: 문단 {} / 표 {} / 그림 {} / 각주 {} / 수식 {} / 도형 {} (미지원 {}) -> {}",
        paragraphs.len(),
        tables.len(),
        pictures.len(),
        footnotes.len(),
        equations.len(),
        shapes.len(),
        shape_skipped,
        out
    );
}
