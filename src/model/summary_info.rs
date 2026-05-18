//! 문서 요약 정보 (HWP5 \x05HwpSummaryInformation / HWPX opf:metadata)

/// 사용자가 설정 가능한 문서 요약 메타데이터.
///
/// 빈 문자열 필드는 직렬화 시 빈 값으로 기록된다.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SummaryInfo {
    /// 제목 (PID 2 / opf:title)
    pub title: String,
    /// 주제 (PID 3)
    pub subject: String,
    /// 지은이 (PID 4 / opf:meta creator)
    pub author: String,
    /// 키워드 (PID 5)
    pub keywords: String,
    /// 설명·메모 (PID 6)
    pub comments: String,
    /// 마지막 저장한 사람 (PID 8)
    pub last_saved_by: String,
}
