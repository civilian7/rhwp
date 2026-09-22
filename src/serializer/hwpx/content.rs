//! Contents/content.hpf — OPF 패키지 매니페스트
//!
//! `parser::hwpx::content`의 역방향. 한컴 호환을 위해 14개 네임스페이스와
//! 기본 metadata를 선언한다.

use std::io::Cursor;

use quick_xml::Writer;

use super::utils::{empty_tag, end_tag, start_tag_attrs, text, write_xml_decl};
use super::SerializeError;

/// BinData 엔트리 (manifest 등록용)
#[derive(Debug, Clone)]
pub struct BinDataEntry {
    pub id: String,
    pub href: String,
    pub media_type: String,
}

/// content.hpf XML 생성
pub fn write_content_hpf(
    section_hrefs: &[String],
    bin_data: &[BinDataEntry],
    summary: Option<&crate::model::summary_info::SummaryInfo>,
) -> Result<Vec<u8>, SerializeError> {
    let buf = Cursor::new(Vec::new());
    let mut w = Writer::new(buf);

    write_xml_decl(&mut w)?;

    // 한컴 HWPX 2011/2016 네임스페이스 + 표준 스키마
    start_tag_attrs(
        &mut w,
        "opf:package",
        &[
            ("xmlns:ha", "http://www.hancom.co.kr/hwpml/2011/app"),
            ("xmlns:hp", "http://www.hancom.co.kr/hwpml/2011/paragraph"),
            ("xmlns:hp10", "http://www.hancom.co.kr/hwpml/2016/paragraph"),
            ("xmlns:hs", "http://www.hancom.co.kr/hwpml/2011/section"),
            ("xmlns:hc", "http://www.hancom.co.kr/hwpml/2011/core"),
            ("xmlns:hh", "http://www.hancom.co.kr/hwpml/2011/head"),
            ("xmlns:hhs", "http://www.hancom.co.kr/hwpml/2011/history"),
            ("xmlns:hm", "http://www.hancom.co.kr/hwpml/2011/master-page"),
            ("xmlns:hpf", "http://www.hancom.co.kr/schema/2011/hpf"),
            ("xmlns:dc", "http://purl.org/dc/elements/1.1/"),
            ("xmlns:opf", "http://www.idpf.org/2007/opf/"),
            ("xmlns:ooxmlchart", "http://www.hancom.co.kr/hwpml/2016/ooxmlchart"),
            ("xmlns:epub", "http://www.idpf.org/2007/ops"),
            ("xmlns:config", "urn:oasis:names:tc:opendocument:xmlns:config:1.0"),
            ("version", ""),
            ("unique-identifier", ""),
            ("id", ""),
        ],
    )?;

    // <opf:metadata>
    start_tag_attrs(&mut w, "opf:metadata", &[])?;
    let title = summary.map(|s| s.title.as_str()).unwrap_or("");
    if title.is_empty() {
        empty_tag(&mut w, "opf:title", &[])?;
    } else {
        start_tag_attrs(&mut w, "opf:title", &[])?;
        text(&mut w, title)?;
        end_tag(&mut w, "opf:title")?;
    }
    start_tag_attrs(&mut w, "opf:language", &[])?;
    text(&mut w, "ko")?;
    end_tag(&mut w, "opf:language")?;
    let creator = summary
        .map(|s| s.author.as_str())
        .filter(|a| !a.is_empty())
        .unwrap_or("rhwp");
    start_tag_attrs(&mut w, "opf:meta", &[("name", "creator"), ("content", "text")])?;
    text(&mut w, creator)?;
    end_tag(&mut w, "opf:meta")?;
    if let Some(s) = summary {
        if !s.subject.is_empty() {
            start_tag_attrs(&mut w, "opf:meta", &[("name", "subject"), ("content", "text")])?;
            text(&mut w, &s.subject)?;
            end_tag(&mut w, "opf:meta")?;
        }
        if !s.keywords.is_empty() {
            start_tag_attrs(&mut w, "opf:meta", &[("name", "keyword"), ("content", "text")])?;
            text(&mut w, &s.keywords)?;
            end_tag(&mut w, "opf:meta")?;
        }
        if !s.comments.is_empty() {
            start_tag_attrs(&mut w, "opf:meta", &[("name", "description"), ("content", "text")])?;
            text(&mut w, &s.comments)?;
            end_tag(&mut w, "opf:meta")?;
        }
    }
    empty_tag(&mut w, "opf:meta", &[("name", "CreatedDate"), ("content", "text")])?;
    empty_tag(&mut w, "opf:meta", &[("name", "ModifiedDate"), ("content", "text")])?;
    end_tag(&mut w, "opf:metadata")?;

    // <opf:manifest>
    start_tag_attrs(&mut w, "opf:manifest", &[])?;

    empty_tag(
        &mut w,
        "opf:item",
        &[
            ("id", "header"),
            ("href", "Contents/header.xml"),
            ("media-type", "application/xml"),
        ],
    )?;

    for (i, href) in section_hrefs.iter().enumerate() {
        let id = format!("section{}", i);
        empty_tag(
            &mut w,
            "opf:item",
            &[
                ("id", id.as_str()),
                ("href", href.as_str()),
                ("media-type", "application/xml"),
            ],
        )?;
    }

    // settings.xml 등록
    empty_tag(
        &mut w,
        "opf:item",
        &[
            ("id", "settings"),
            ("href", "settings.xml"),
            ("media-type", "application/xml"),
        ],
    )?;

    for entry in bin_data {
        // `isEmbeded="1"` must not be omitted. Without it Hangul treats the item as an
        // *external* link, fails to find the file on disk and draws a broken-image icon in
        // its place -- even though the bytes sit in BinData/ unchanged (measured 2026-09-22
        // against Hancom Office Hangul 11).
        // NOTE the spelling: Hancom writes `isEmbeded`, not `isEmbedded`.
        empty_tag(
            &mut w,
            "opf:item",
            &[
                ("id", entry.id.as_str()),
                ("href", entry.href.as_str()),
                ("media-type", entry.media_type.as_str()),
                ("isEmbeded", "1"),
            ],
        )?;
    }

    end_tag(&mut w, "opf:manifest")?;

    // <opf:spine>
    start_tag_attrs(&mut w, "opf:spine", &[])?;
    empty_tag(&mut w, "opf:itemref", &[("idref", "header")])?;
    for i in 0..section_hrefs.len() {
        let id = format!("section{}", i);
        empty_tag(&mut w, "opf:itemref", &[("idref", id.as_str())])?;
    }
    end_tag(&mut w, "opf:spine")?;

    end_tag(&mut w, "opf:package")?;

    Ok(w.into_inner().into_inner())
}
