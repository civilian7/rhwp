//! HWP5 \x05HwpSummaryInformation OLE PropertySet 직렬화.
//!
//! 표준 OLE PropertySet 구조. FMTID는 한컴 전용 GUID.
//! 문자열은 모두 VT_LPWSTR(UTF-16LE, 글자수+null 길이 접두).

use crate::model::summary_info::SummaryInfo;

/// 한컴 HwpSummaryInformation FMTID (LE 바이트, CLSID로도 동일 사용)
const HWP_SUMMARY_FMTID: [u8; 16] = [
    0x60, 0xb6, 0xa2, 0x9f, 0x61, 0x10, 0xd4, 0x11,
    0xb4, 0xc6, 0x00, 0x60, 0x97, 0xc0, 0x9d, 0x8c,
];

/// VT_LPWSTR variant type tag
const VT_LPWSTR: u32 = 31;

/// PropertySet 섹션 시작 오프셋
/// = ByteOrder(2) + Version(2) + SystemIdentifier(4) + CLSID(16) + NumPropertySets(4) + FMTID(16)
const SECTION_OFFSET: u32 = 48;

/// VT_LPWSTR 값 1개를 바이트로 직렬화 (4바이트 경계 패딩 포함)
fn lpwstr(text: &str) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&VT_LPWSTR.to_le_bytes());
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let char_count = (utf16.len() + 1) as u32; // null 포함
    v.extend_from_slice(&char_count.to_le_bytes());
    for u in &utf16 {
        v.extend_from_slice(&u.to_le_bytes());
    }
    v.extend_from_slice(&[0, 0]); // null 종단
    while v.len() % 4 != 0 {
        v.push(0);
    }
    v
}

/// SummaryInfo → \x05HwpSummaryInformation 스트림 바이트
pub fn build_hwp_summary_stream(info: &SummaryInfo) -> Vec<u8> {
    // (PID, 값) — 표준 SummaryInformation PID
    let props: [(u32, &str); 6] = [
        (2, &info.title),
        (3, &info.subject),
        (4, &info.author),
        (5, &info.keywords),
        (6, &info.comments),
        (8, &info.last_saved_by),
    ];

    let n = props.len() as u32;
    let pairs_size = 8 * props.len();
    let header_in_section = 8 + pairs_size; // size(4) + numprops(4) + pairs

    let mut pairs = Vec::new();
    let mut values = Vec::new();
    let mut offset = header_in_section;
    for (pid, text) in &props {
        let val = lpwstr(text);
        pairs.extend_from_slice(&pid.to_le_bytes());
        pairs.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += val.len();
        values.extend_from_slice(&val);
    }
    let section_size = (header_in_section + values.len()) as u32;

    let mut section = Vec::new();
    section.extend_from_slice(&section_size.to_le_bytes());
    section.extend_from_slice(&n.to_le_bytes());
    section.extend_from_slice(&pairs);
    section.extend_from_slice(&values);

    let mut out = Vec::new();
    out.extend_from_slice(&0xFFFEu16.to_le_bytes());     // ByteOrder
    out.extend_from_slice(&0u16.to_le_bytes());          // Version
    out.extend_from_slice(&0x0002_0602u32.to_le_bytes()); // SystemIdentifier (템플릿 동일값)
    out.extend_from_slice(&HWP_SUMMARY_FMTID);           // CLSID
    out.extend_from_slice(&1u32.to_le_bytes());          // NumPropertySets
    out.extend_from_slice(&HWP_SUMMARY_FMTID);           // FMTID
    out.extend_from_slice(&SECTION_OFFSET.to_le_bytes());  // Section offset
    out.extend_from_slice(&section);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_well_formed_property_set() {
        let info = SummaryInfo {
            title: "테스트 제목".to_string(),
            author: "홍길동".to_string(),
            ..Default::default()
        };
        let bytes = build_hwp_summary_stream(&info);

        // 헤더: ByteOrder
        assert_eq!(&bytes[0..2], &0xFFFEu16.to_le_bytes());
        // NumPropertySets == 1
        assert_eq!(&bytes[24..28], &1u32.to_le_bytes());
        // Section offset == 48
        assert_eq!(&bytes[44..48], &48u32.to_le_bytes());
        // NumProperties == 6 (offset 48 + 4)
        assert_eq!(&bytes[52..56], &6u32.to_le_bytes());
        // SectionSize == 전체 길이 - 48
        let section_size = u32::from_le_bytes(bytes[48..52].try_into().unwrap());
        assert_eq!(section_size as usize, bytes.len() - 48);
        // 4바이트 경계 정렬
        assert_eq!(bytes.len() % 4, 0);
    }

    #[test]
    fn empty_info_still_valid() {
        let bytes = build_hwp_summary_stream(&SummaryInfo::default());
        assert_eq!(&bytes[44..48], &48u32.to_le_bytes());
        assert_eq!(bytes.len() % 4, 0);
    }
}
