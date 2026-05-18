//! C ABI entry points for language bindings.
//!
//! The API mirrors the CLI `export-text` and `export-markdown` commands and
//! returns a UTF-8 JSON result string. Call `rhwp_string_free` for every string
//! returned from this module.

use std::ffi::{CStr, CString};
use std::fs;
use std::os::raw::c_char;
use std::path::{Path, PathBuf};

use rhwp_core::wasm_api::HwpDocument;

const ALL_PAGES: i32 = -1;

#[no_mangle]
pub extern "C" fn rhwp_export_text(
    input_path: *const c_char,
    output_dir: *const c_char,
    page: i32,
) -> *mut c_char {
    ffi_result(|| {
        let input_path = read_utf8(input_path, "input_path")?;
        let output_dir = read_utf8(output_dir, "output_dir")?;
        export_text_to_dir(
            Path::new(&input_path),
            Path::new(&output_dir),
            normalize_page(page)?,
        )
    })
}

#[no_mangle]
pub extern "C" fn rhwp_export_markdown(
    input_path: *const c_char,
    output_dir: *const c_char,
    page: i32,
) -> *mut c_char {
    ffi_result(|| {
        let input_path = read_utf8(input_path, "input_path")?;
        let output_dir = read_utf8(output_dir, "output_dir")?;
        export_markdown_to_dir(
            Path::new(&input_path),
            Path::new(&output_dir),
            normalize_page(page)?,
        )
    })
}

#[no_mangle]
pub extern "C" fn rhwp_read_text(input_path: *const c_char, page: i32) -> *mut c_char {
    ffi_result(|| {
        let input_path = read_utf8(input_path, "input_path")?;
        read_text(Path::new(&input_path), normalize_page(page)?)
    })
}

/// 이 모듈이 돌려준 문자열을 해제한다.
///
/// # Safety
///
/// `ptr` 은 이 모듈의 `rhwp_export_text`·`rhwp_export_markdown`·`rhwp_read_text` 가
/// 돌려준 포인터이거나 널이어야 한다. 다른 할당자에서 온 포인터를 넘기거나 같은
/// 포인터를 두 번 넘기면 정의되지 않은 동작이다.
///
/// C ABI 심볼은 바뀌지 않으므로 C#·Swift 등 호출 측 선언은 그대로 쓸 수 있다.
#[no_mangle]
pub unsafe extern "C" fn rhwp_string_free(ptr: *mut c_char) {
    if ptr.is_null() {
        return;
    }

    unsafe {
        drop(CString::from_raw(ptr));
    }
}

fn export_text_to_dir(
    input_path: &Path,
    output_dir: &Path,
    target_page: Option<u32>,
) -> Result<String, String> {
    let data = fs::read(input_path)
        .map_err(|e| format!("파일을 읽을 수 없습니다 - {}: {}", input_path.display(), e))?;
    let doc = HwpDocument::from_bytes(&data).map_err(|e| format!("HWP 파싱 실패 - {}", e))?;
    let page_count = doc.page_count();
    let pages = select_pages(page_count, target_page)?;
    fs::create_dir_all(output_dir).map_err(|e| {
        format!(
            "출력 폴더를 생성할 수 없습니다 - {}: {}",
            output_dir.display(),
            e
        )
    })?;

    let file_stem = file_stem(input_path);
    let mut written = Vec::new();

    for page_num in pages {
        let mut text = doc
            .extract_page_text_native(page_num)
            .map_err(|e| format!("페이지 {} 텍스트 추출 실패 - {:?}", page_num, e))?;
        ensure_trailing_newline(&mut text);

        let output_path = output_dir.join(page_file_name(&file_stem, "txt", page_count, page_num));
        fs::write(&output_path, text.as_bytes())
            .map_err(|e| format!("TXT 저장 실패 - {}: {}", output_path.display(), e))?;
        written.push(output_path);
    }

    Ok(success_json(page_count, &written, None))
}

fn read_text(input_path: &Path, target_page: Option<u32>) -> Result<String, String> {
    let data = fs::read(input_path)
        .map_err(|e| format!("파일을 읽을 수 없습니다 - {}: {}", input_path.display(), e))?;
    let doc = HwpDocument::from_bytes(&data).map_err(|e| format!("HWP 파싱 실패 - {}", e))?;
    let page_count = doc.page_count();
    let pages = select_pages(page_count, target_page)?;

    let mut extracted = Vec::new();
    for page_num in pages {
        let mut text = doc
            .extract_page_text_native(page_num)
            .map_err(|e| format!("페이지 {} 텍스트 추출 실패 - {:?}", page_num, e))?;
        ensure_trailing_newline(&mut text);
        extracted.push((page_num, text));
    }

    Ok(text_json(page_count, &extracted))
}

fn export_markdown_to_dir(
    input_path: &Path,
    output_dir: &Path,
    target_page: Option<u32>,
) -> Result<String, String> {
    let data = fs::read(input_path)
        .map_err(|e| format!("파일을 읽을 수 없습니다 - {}: {}", input_path.display(), e))?;
    let doc = HwpDocument::from_bytes(&data).map_err(|e| format!("HWP 파싱 실패 - {}", e))?;
    let page_count = doc.page_count();
    let pages = select_pages(page_count, target_page)?;
    fs::create_dir_all(output_dir).map_err(|e| {
        format!(
            "출력 폴더를 생성할 수 없습니다 - {}: {}",
            output_dir.display(),
            e
        )
    })?;

    let file_stem = file_stem(input_path);
    let assets_dir_name = format!("{}_assets", file_stem);
    let assets_dir_path = output_dir.join(&assets_dir_name);
    let mut written = Vec::new();
    let mut written_image_count = 0usize;

    for page_num in pages {
        let (mut markdown, image_refs) = doc
            .extract_page_markdown_with_images_native(page_num)
            .map_err(|e| format!("페이지 {} Markdown 생성 실패 - {:?}", page_num, e))?;

        for (img_idx, (sec_idx, para_idx, control_idx, bin_data_id)) in
            image_refs.iter().enumerate()
        {
            let token = format!("[[RHWP_IMAGE:{}]]", img_idx + 1);
            let Some((mime, image_data)) =
                extract_image_data(&doc, *sec_idx, *para_idx, *control_idx, *bin_data_id)?
            else {
                markdown = markdown.replace(&token, "");
                continue;
            };

            fs::create_dir_all(&assets_dir_path).map_err(|e| {
                format!(
                    "이미지 출력 폴더 생성 실패 - {}: {}",
                    assets_dir_path.display(),
                    e
                )
            })?;

            let image_filename = format!(
                "{}_p{:03}_img{:03}.{}",
                file_stem,
                page_num + 1,
                img_idx + 1,
                mime_to_ext(&mime),
            );
            let image_path = assets_dir_path.join(&image_filename);
            fs::write(&image_path, &image_data)
                .map_err(|e| format!("이미지 저장 실패 - {}: {}", image_path.display(), e))?;

            let image_link = format!(
                "![image {}]({}/{})",
                img_idx + 1,
                assets_dir_name,
                image_filename
            );
            markdown = markdown.replace(&token, &image_link);
            written_image_count += 1;
        }

        ensure_trailing_newline(&mut markdown);
        let output_path = output_dir.join(page_file_name(&file_stem, "md", page_count, page_num));
        fs::write(&output_path, markdown.as_bytes())
            .map_err(|e| format!("Markdown 저장 실패 - {}: {}", output_path.display(), e))?;
        written.push(output_path);
    }

    Ok(success_json(
        page_count,
        &written,
        Some(written_image_count),
    ))
}

fn extract_image_data(
    doc: &HwpDocument,
    sec_idx: Option<usize>,
    para_idx: Option<usize>,
    control_idx: Option<usize>,
    bin_data_id: u16,
) -> Result<Option<(String, Vec<u8>)>, String> {
    if let (Some(si), Some(pi), Some(ci)) = (sec_idx, para_idx, control_idx) {
        // [#1161] cell_path 가 비면 본문 문단. FFI 표면은 셀/글상자 안 컨트롤을
        // 아직 지정할 수 없으므로 본문으로 고정한다 — `src/main.rs` 의 CLI 경로와 같다.
        const BODY_PARA: &[(usize, usize, usize)] = &[];
        if let (Ok(mime), Ok(data)) = (
            doc.get_control_image_mime_native(si, pi, BODY_PARA, ci),
            doc.get_control_image_data_native(si, pi, BODY_PARA, ci),
        ) {
            return Ok(Some((mime, data)));
        }
    }

    if bin_data_id == 0 {
        return Ok(None);
    }

    let mime = doc
        .get_bin_data_image_mime_native(bin_data_id)
        .map_err(|e| format!("이미지 MIME fallback 실패 (bin={}): {:?}", bin_data_id, e))?;
    let data = doc
        .get_bin_data_image_data_native(bin_data_id)
        .map_err(|e| format!("이미지 데이터 fallback 실패 (bin={}): {:?}", bin_data_id, e))?;
    Ok(Some((mime, data)))
}

fn select_pages(page_count: u32, target_page: Option<u32>) -> Result<Vec<u32>, String> {
    if page_count == 0 {
        return Err("문서에 페이지가 없습니다.".to_string());
    }

    match target_page {
        Some(page) if page >= page_count => Err(format!(
            "페이지 번호가 범위를 벗어났습니다 (0~{})",
            page_count - 1
        )),
        Some(page) => Ok(vec![page]),
        None => Ok((0..page_count).collect()),
    }
}

fn normalize_page(page: i32) -> Result<Option<u32>, String> {
    if page == ALL_PAGES {
        Ok(None)
    } else if page < 0 {
        Err("page는 -1(전체) 또는 0 이상의 페이지 번호여야 합니다.".to_string())
    } else {
        Ok(Some(page as u32))
    }
}

fn read_utf8(ptr: *const c_char, name: &str) -> Result<String, String> {
    if ptr.is_null() {
        return Err(format!("{}가 null입니다.", name));
    }

    unsafe {
        CStr::from_ptr(ptr)
            .to_str()
            .map(|s| s.to_string())
            .map_err(|e| format!("{}는 유효한 UTF-8 문자열이어야 합니다: {}", name, e))
    }
}

fn ffi_result<F>(f: F) -> *mut c_char
where
    F: FnOnce() -> Result<String, String>,
{
    // HwpDocument 핸들(*mut)은 내부 RefCell 때문에 UnwindSafe 가 아니다.
    // FFI 경계에서 panic 은 항상 잡아 에러 JSON 으로 변환하므로 unwind 안전을 단언한다.
    let json = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(Ok(json)) => json,
        Ok(Err(error)) => error_json(&error),
        Err(_) => error_json("FFI 호출 중 panic이 발생했습니다."),
    };

    CString::new(json)
        .unwrap_or_else(|_| {
            CString::new(error_json("결과 문자열에 NUL 문자가 포함되었습니다.")).unwrap()
        })
        .into_raw()
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("page")
        .to_string()
}

fn page_file_name(file_stem: &str, ext: &str, page_count: u32, page_num: u32) -> String {
    if page_count == 1 {
        format!("{}.{}", file_stem, ext)
    } else {
        format!("{}_{:03}.{}", file_stem, page_num + 1, ext)
    }
}

fn ensure_trailing_newline(s: &mut String) {
    if !s.ends_with('\n') {
        s.push('\n');
    }
}

fn mime_to_ext(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/webp" => "webp",
        _ => "bin",
    }
}

fn success_json(page_count: u32, files: &[PathBuf], image_count: Option<usize>) -> String {
    let files_json = files
        .iter()
        .map(|p| format!("\"{}\"", json_escape(&p.display().to_string())))
        .collect::<Vec<_>>()
        .join(",");
    let image_json = image_count
        .map(|count| format!(",\"imageCount\":{}", count))
        .unwrap_or_default();

    format!(
        "{{\"ok\":true,\"pageCount\":{},\"files\":[{}]{}}}",
        page_count, files_json, image_json
    )
}

fn error_json(error: &str) -> String {
    format!("{{\"ok\":false,\"error\":\"{}\"}}", json_escape(error))
}

fn text_json(page_count: u32, pages: &[(u32, String)]) -> String {
    let pages_json = pages
        .iter()
        .map(|(index, text)| format!("{{\"index\":{},\"text\":\"{}\"}}", index, json_escape(text)))
        .collect::<Vec<_>>()
        .join(",");

    format!(
        "{{\"ok\":true,\"pageCount\":{},\"pages\":[{}]}}",
        page_count, pages_json
    )
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < '\u{20}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

// ──────────────────────────────────────────────────────────────────────────
// 문서 생성 (handle 기반)
//
// `rhwp_doc_create_*` 로 문서 핸들(`*mut HwpDocument`)을 얻고, 편집 함수로
// 내용을 채운 뒤 `rhwp_doc_save_*`(파일 저장) 또는 `rhwp_doc_export_*`(메모리
// 버퍼 반환)로 저장한다.
//
// 메모리 규약:
// - 문서 핸들은 `rhwp_doc_free` 로 해제한다.
// - `rhwp_doc_export_*` 가 채운 버퍼는 `rhwp_buffer_free` 로 해제한다.
// - JSON 결과 문자열은 `rhwp_string_free` 로 해제한다.
//
// 하나의 핸들은 하나의 스레드에서만 사용해야 한다 (HwpDocument 는 단일 스레드 모델).
// ──────────────────────────────────────────────────────────────────────────

/// 빈 문서를 생성하고 핸들을 반환한다. 실패 시 null.
#[no_mangle]
pub extern "C" fn rhwp_doc_create_empty() -> *mut HwpDocument {
    match std::panic::catch_unwind(HwpDocument::create_empty) {
        Ok(doc) => Box::into_raw(Box::new(doc)),
        Err(_) => std::ptr::null_mut(),
    }
}

/// 내장 템플릿(blank2010.hwp)에서 빈 문서를 생성하고 핸들을 반환한다. 실패 시 null.
#[no_mangle]
pub extern "C" fn rhwp_doc_create_blank() -> *mut HwpDocument {
    let result = std::panic::catch_unwind(|| {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().map(|_| doc)
    });

    match result {
        Ok(Ok(doc)) => Box::into_raw(Box::new(doc)),
        _ => std::ptr::null_mut(),
    }
}

/// HWP/HWPX 파일을 열어 편집용 문서 핸들을 반환한다. 실패 시 null.
#[no_mangle]
pub extern "C" fn rhwp_doc_open(path: *const c_char) -> *mut HwpDocument {
    let result = std::panic::catch_unwind(|| -> Result<HwpDocument, String> {
        let path = read_utf8(path, "path")?;
        let data = fs::read(&path)
            .map_err(|e| format!("파일을 읽을 수 없습니다 - {}: {}", path, e))?;
        HwpDocument::from_bytes(&data).map_err(|e| format!("HWP 파싱 실패 - {}", e))
    });

    match result {
        Ok(Ok(doc)) => Box::into_raw(Box::new(doc)),
        _ => std::ptr::null_mut(),
    }
}

/// 문서 핸들을 해제한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_free(doc: *mut HwpDocument) {
    if doc.is_null() {
        return;
    }

    unsafe {
        drop(Box::from_raw(doc));
    }
}

/// 총 페이지 수를 반환한다. 핸들이 null이거나 오류 시 -1.
#[no_mangle]
pub extern "C" fn rhwp_doc_page_count(doc: *mut HwpDocument) -> i32 {
    if doc.is_null() {
        return -1;
    }

    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        (*doc).page_count() as i32
    }))
    .unwrap_or(-1)
}

/// 문서의 특정 위치에 텍스트를 삽입한다. 결과 JSON 문자열을 반환한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_insert_text(
    doc: *mut HwpDocument,
    section: u32,
    para: u32,
    char_offset: u32,
    text: *const c_char,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let text = read_utf8(text, "text")?;
        doc.insert_text_native(
            section as usize,
            para as usize,
            char_offset as usize,
            &text,
        )
        .map_err(|e| format!("텍스트 삽입 실패 - {}", e))
    })
}

/// 문단을 지정 위치에서 둘로 나눈다 (새 문단 생성). 결과 JSON 문자열을 반환한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_split_paragraph(
    doc: *mut HwpDocument,
    section: u32,
    para: u32,
    char_offset: u32,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        doc.split_paragraph_native(section as usize, para as usize, char_offset as usize)
            .map_err(|e| format!("문단 분리 실패 - {}", e))
    })
}

/// 문서를 HWP 5.0 파일로 저장한다. 결과 JSON 문자열을 반환한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_save_hwp(
    doc: *mut HwpDocument,
    output_path: *const c_char,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let output_path = read_utf8(output_path, "output_path")?;
        let bytes = doc
            .export_hwp_with_adapter()
            .map_err(|e| format!("HWP 직렬화 실패 - {}", e))?;
        fs::write(&output_path, &bytes)
            .map_err(|e| format!("HWP 저장 실패 - {}: {}", output_path, e))?;
        Ok(format!(
            "{{\"ok\":true,\"path\":\"{}\",\"bytesLen\":{}}}",
            json_escape(&output_path),
            bytes.len()
        ))
    })
}

/// 문서를 HWPX 파일로 저장한다. 결과 JSON 문자열을 반환한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_save_hwpx(
    doc: *mut HwpDocument,
    output_path: *const c_char,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_ref(doc)?;
        let output_path = read_utf8(output_path, "output_path")?;
        let bytes = doc
            .export_hwpx_native()
            .map_err(|e| format!("HWPX 직렬화 실패 - {}", e))?;
        fs::write(&output_path, &bytes)
            .map_err(|e| format!("HWPX 저장 실패 - {}: {}", output_path, e))?;
        Ok(format!(
            "{{\"ok\":true,\"path\":\"{}\",\"bytesLen\":{}}}",
            json_escape(&output_path),
            bytes.len()
        ))
    })
}

/// 문서를 HWP 5.0 바이너리로 직렬화하여 메모리 버퍼로 반환한다.
///
/// 성공 시 `out_ptr`/`out_len` 에 버퍼 포인터와 길이를 기록하고 JSON
/// `{"ok":true,"bytesLen":N}` 를 반환한다. 버퍼는 `rhwp_buffer_free` 로 해제한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_export_hwp(
    doc: *mut HwpDocument,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let bytes = doc
            .export_hwp_with_adapter()
            .map_err(|e| format!("HWP 직렬화 실패 - {}", e))?;
        let len = bytes.len();
        write_buffer(bytes, out_ptr, out_len)?;
        Ok(format!("{{\"ok\":true,\"bytesLen\":{}}}", len))
    })
}

/// 문서를 HWPX 바이너리로 직렬화하여 메모리 버퍼로 반환한다.
///
/// 성공 시 `out_ptr`/`out_len` 에 버퍼 포인터와 길이를 기록한다.
/// 버퍼는 `rhwp_buffer_free` 로 해제한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_export_hwpx(
    doc: *mut HwpDocument,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_ref(doc)?;
        let bytes = doc
            .export_hwpx_native()
            .map_err(|e| format!("HWPX 직렬화 실패 - {}", e))?;
        let len = bytes.len();
        write_buffer(bytes, out_ptr, out_len)?;
        Ok(format!("{{\"ok\":true,\"bytesLen\":{}}}", len))
    })
}

/// 문서 요약 정보를 설정한다. `json`은 title/subject/author/keywords/
/// comments/lastSavedBy 키를 가진 JSON 객체. 결과 JSON 문자열을 반환한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_set_summary_info(
    doc: *mut HwpDocument,
    json: *const c_char,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let json = read_utf8(json, "json")?;
        doc.set_summary_info_native(&json)
    })
}

/// 문서를 PDF로 렌더링하여 메모리 버퍼로 반환한다.
///
/// 모든 페이지를 SVG로 렌더 후 svg2pdf로 단일 PDF를 생성한다.
/// 성공 시 `out_ptr`/`out_len`에 버퍼를 기록하고 JSON
/// `{"ok":true,"bytesLen":N}`를 반환한다. 버퍼는 `rhwp_buffer_free`로 해제한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_export_pdf(
    doc: *mut HwpDocument,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_ref(doc)?;
        let page_count = doc.page_count();
        let mut svg_pages: Vec<String> = Vec::with_capacity(page_count as usize);
        for page in 0..page_count {
            let svg = doc
                .render_page_svg_native(page)
                .map_err(|e| format!("페이지 {} SVG 렌더링 실패 - {:?}", page, e))?;
            svg_pages.push(svg);
        }
        let bytes = rhwp_core::renderer::pdf::svgs_to_pdf(&svg_pages)
            .map_err(|e| format!("PDF 변환 실패 - {}", e))?;
        let len = bytes.len();
        write_buffer(bytes, out_ptr, out_len)?;
        Ok(format!("{{\"ok\":true,\"bytesLen\":{}}}", len))
    })
}

/// 문서의 특정 위치에 표를 삽입한다. 모든 열은 동일 너비로 생성된다.
#[no_mangle]
pub extern "C" fn rhwp_doc_create_table(
    doc: *mut HwpDocument,
    section: u32,
    para: u32,
    char_offset: u32,
    rows: u16,
    cols: u16,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        doc.create_table_native(
            section as usize,
            para as usize,
            char_offset as usize,
            rows,
            cols,
        )
        .map_err(|e| format!("표 생성 실패 - {}", e))
    })
}

/// 표에 행을 추가한다. `below`가 0이 아니면 기준 행 아래, 0이면 위에 삽입한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_insert_table_row(
    doc: *mut HwpDocument,
    section: u32,
    parent_para: u32,
    control_idx: u32,
    row_idx: u16,
    below: u8,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        doc.insert_table_row_native(
            section as usize,
            parent_para as usize,
            control_idx as usize,
            row_idx,
            below != 0,
        )
        .map_err(|e| format!("표 행 추가 실패 - {}", e))
    })
}

/// 표에 열을 추가한다. `right`가 0이 아니면 기준 열 오른쪽, 0이면 왼쪽에 삽입한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_insert_table_column(
    doc: *mut HwpDocument,
    section: u32,
    parent_para: u32,
    control_idx: u32,
    col_idx: u16,
    right: u8,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        doc.insert_table_column_native(
            section as usize,
            parent_para as usize,
            control_idx as usize,
            col_idx,
            right != 0,
        )
        .map_err(|e| format!("표 열 추가 실패 - {}", e))
    })
}

/// 표 셀 안의 문단에 텍스트를 삽입한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_insert_text_in_cell(
    doc: *mut HwpDocument,
    section: u32,
    parent_para: u32,
    control_idx: u32,
    cell_idx: u32,
    cell_para_idx: u32,
    char_offset: u32,
    text: *const c_char,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let text = read_utf8(text, "text")?;
        doc.insert_text_in_cell_native(
            section as usize,
            parent_para as usize,
            control_idx as usize,
            cell_idx as usize,
            cell_para_idx as usize,
            char_offset as usize,
            &text,
        )
        .map_err(|e| format!("셀 텍스트 삽입 실패 - {}", e))
    })
}

/// 표의 셀 범위를 하나로 병합한다. 결과 JSON 문자열을 반환한다.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rhwp_doc_merge_table_cells(
    doc: *mut HwpDocument,
    section: u32,
    parent_para: u32,
    control_idx: u32,
    start_row: u16,
    start_col: u16,
    end_row: u16,
    end_col: u16,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        doc.merge_table_cells_native(
            section as usize,
            parent_para as usize,
            control_idx as usize,
            start_row,
            start_col,
            end_row,
            end_col,
        )
        .map_err(|e| format!("셀 병합 실패 - {}", e))
    })
}

/// 글자 서식을 적용한다.
///
/// `props_json`은 `{"fontSize":1200,"bold":true,"textColor":16711680,...}` 형태의
/// JSON 객체. 지원 키: fontSize, bold, italic, underline, strikethrough, textColor,
/// shadeColor, emphasisDot, superscript/subscript, fontId, kerning 등.
#[no_mangle]
pub extern "C" fn rhwp_doc_apply_char_format(
    doc: *mut HwpDocument,
    section: u32,
    para: u32,
    start_offset: u32,
    end_offset: u32,
    props_json: *const c_char,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let props = read_utf8(props_json, "props_json")?;
        doc.apply_char_format_native(
            section as usize,
            para as usize,
            start_offset as usize,
            end_offset as usize,
            &props,
        )
        .map_err(|e| format!("글자 서식 적용 실패 - {}", e))
    })
}

/// 문단 서식을 적용한다.
///
/// `props_json` 지원 키: alignment, marginLeft, marginRight, indent, lineSpacing,
/// lineSpacingType, spacingBefore, spacingAfter, headType, paraLevel 등.
#[no_mangle]
pub extern "C" fn rhwp_doc_apply_para_format(
    doc: *mut HwpDocument,
    section: u32,
    para: u32,
    props_json: *const c_char,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let props = read_utf8(props_json, "props_json")?;
        doc.apply_para_format_native(section as usize, para as usize, &props)
            .map_err(|e| format!("문단 서식 적용 실패 - {}", e))
    })
}

/// 그림을 삽입한다.
///
/// `image_data`/`image_len`은 PNG/JPEG 등 원본 이미지 바이트, `width`/`height`는
/// HWPUNIT 단위 표시 크기, `natural_*_px`는 원본 픽셀 크기, `extension`은 "png"/"jpg" 등.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rhwp_doc_insert_picture(
    doc: *mut HwpDocument,
    section: u32,
    para: u32,
    char_offset: u32,
    image_data: *const u8,
    image_len: usize,
    width: u32,
    height: u32,
    natural_width_px: u32,
    natural_height_px: u32,
    extension: *const c_char,
    description: *const c_char,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let bytes = read_bytes(image_data, image_len, "image_data")?;
        let extension = read_utf8(extension, "extension")?;
        let description = read_utf8(description, "description")?;
        doc.insert_picture_native(
            section as usize,
            para as usize,
            char_offset as usize,
            bytes,
            width,
            height,
            natural_width_px,
            natural_height_px,
            &extension,
            &description,
        )
        .map_err(|e| format!("그림 삽입 실패 - {}", e))
    })
}

/// 각주를 삽입한다. 결과 JSON 에 paraIdx/controlIdx/footnoteNumber 를 담아 반환한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_insert_footnote(
    doc: *mut HwpDocument,
    section: u32,
    para: u32,
    char_offset: u32,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        doc.insert_footnote_native(section as usize, para as usize, char_offset as usize)
            .map_err(|e| format!("각주 삽입 실패 - {}", e))
    })
}

/// 각주 안의 문단에 텍스트를 삽입한다.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rhwp_doc_insert_text_in_footnote(
    doc: *mut HwpDocument,
    section: u32,
    para: u32,
    control_idx: u32,
    fn_para: u32,
    char_offset: u32,
    text: *const c_char,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let text = read_utf8(text, "text")?;
        doc.insert_text_in_footnote_native(
            section as usize,
            para as usize,
            control_idx as usize,
            fn_para as usize,
            char_offset as usize,
            &text,
        )
        .map_err(|e| format!("각주 텍스트 삽입 실패 - {}", e))
    })
}

/// 수식을 삽입한다. `script`는 HWP 수식 스크립트.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rhwp_doc_insert_equation(
    doc: *mut HwpDocument,
    section: u32,
    para: u32,
    char_offset: u32,
    script: *const c_char,
    font_size: u32,
    color: u32,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let script = read_utf8(script, "script")?;
        doc.insert_equation_native(
            section as usize,
            para as usize,
            char_offset as usize,
            &script,
            font_size,
            color,
        )
        .map_err(|e| format!("수식 삽입 실패 - {}", e))
    })
}

/// 기본 도형(`textbox`/`rect`/`ellipse`/`line`)을 삽입한다.
///
/// `text_wrap`: Square/Tight/Through/TopAndBottom/BehindText/InFrontOfText.
/// 다각형/곡선 등 점 배열이 필요한 도형은 지원하지 않는다 (빈 점 배열로 처리).
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rhwp_doc_create_shape(
    doc: *mut HwpDocument,
    section: u32,
    para: u32,
    char_offset: u32,
    width: u32,
    height: u32,
    horz_offset: u32,
    vert_offset: u32,
    treat_as_char: u8,
    text_wrap: *const c_char,
    shape_type: *const c_char,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let text_wrap = read_utf8(text_wrap, "text_wrap")?;
        let shape_type = read_utf8(shape_type, "shape_type")?;
        doc.create_shape_control_native(
            section as usize,
            para as usize,
            char_offset as usize,
            width,
            height,
            horz_offset,
            vert_offset,
            treat_as_char != 0,
            &text_wrap,
            &shape_type,
            false,
            false,
            &[],
        )
        .map_err(|e| format!("도형 생성 실패 - {}", e))
    })
}

/// 도형의 상세 속성을 설정한다 (`rhwp_doc_create_shape` 후 호출).
///
/// `props_json` 키:
/// - 테두리: borderColor, borderWidth, lineType, lineEndShape,
///   arrowStart, arrowEnd, arrowStartSize, arrowEndSize
/// - 채우기: fillType("solid"/"gradient"/"image"/"none"), fillBgColor,
///   fillPatColor, fillPatType, fillAlpha
/// - 그라데이션: gradientType, gradientAngle, gradientCenterX,
///   gradientCenterY, gradientBlur
/// - 기하: width, height, rotationAngle, horzFlip, vertFlip
#[no_mangle]
pub extern "C" fn rhwp_doc_set_shape_properties(
    doc: *mut HwpDocument,
    section: u32,
    para: u32,
    control_idx: u32,
    props_json: *const c_char,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let props = read_utf8(props_json, "props_json")?;
        doc.set_shape_properties_native(
            section as usize,
            para as usize,
            control_idx as usize,
            &props,
        )
        .map_err(|e| format!("도형 속성 설정 실패 - {}", e))
    })
}

/// 용지 크기·여백 등 페이지 정의를 설정한다.
///
/// `json` 키: width, height, landscape, binding, marginLeft, marginRight,
/// marginTop, marginBottom, marginHeader, marginFooter, marginGutter.
#[no_mangle]
pub extern "C" fn rhwp_doc_set_page_def(
    doc: *mut HwpDocument,
    section: u32,
    json: *const c_char,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let json = read_utf8(json, "json")?;
        doc.set_page_def_native(section as usize, &json)
            .map_err(|e| format!("페이지 정의 설정 실패 - {}", e))
    })
}

/// 구역 정의를 설정한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_set_section_def(
    doc: *mut HwpDocument,
    section: u32,
    json: *const c_char,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        let json = read_utf8(json, "json")?;
        doc.set_section_def_native(section as usize, &json)
            .map_err(|e| format!("구역 정의 설정 실패 - {}", e))
    })
}

/// 쪽 나누기를 삽입한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_insert_page_break(
    doc: *mut HwpDocument,
    section: u32,
    para: u32,
    char_offset: u32,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        doc.insert_page_break_native(section as usize, para as usize, char_offset as usize)
            .map_err(|e| format!("쪽 나누기 삽입 실패 - {}", e))
    })
}

/// 단 나누기를 삽입한다.
#[no_mangle]
pub extern "C" fn rhwp_doc_insert_column_break(
    doc: *mut HwpDocument,
    section: u32,
    para: u32,
    char_offset: u32,
) -> *mut c_char {
    ffi_result(|| {
        let doc = doc_handle_mut(doc)?;
        doc.insert_column_break_native(section as usize, para as usize, char_offset as usize)
            .map_err(|e| format!("단 나누기 삽입 실패 - {}", e))
    })
}

/// `rhwp_doc_export_*` 가 반환한 버퍼를 해제한다.
#[no_mangle]
pub extern "C" fn rhwp_buffer_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }

    unsafe {
        drop(Box::from_raw(std::slice::from_raw_parts_mut(ptr, len)));
    }
}

fn doc_handle_ref<'a>(doc: *mut HwpDocument) -> Result<&'a HwpDocument, String> {
    if doc.is_null() {
        return Err("문서 핸들이 null입니다.".to_string());
    }

    Ok(unsafe { &*doc })
}

fn doc_handle_mut<'a>(doc: *mut HwpDocument) -> Result<&'a mut HwpDocument, String> {
    if doc.is_null() {
        return Err("문서 핸들이 null입니다.".to_string());
    }

    Ok(unsafe { &mut *doc })
}

fn read_bytes<'a>(ptr: *const u8, len: usize, name: &str) -> Result<&'a [u8], String> {
    if ptr.is_null() {
        if len == 0 {
            return Ok(&[]);
        }

        return Err(format!("{}가 null입니다.", name));
    }

    Ok(unsafe { std::slice::from_raw_parts(ptr, len) })
}

fn write_buffer(bytes: Vec<u8>, out_ptr: *mut *mut u8, out_len: *mut usize) -> Result<(), String> {
    if out_ptr.is_null() || out_len.is_null() {
        return Err("out_ptr 또는 out_len이 null입니다.".to_string());
    }

    let len = bytes.len();
    let mut boxed = bytes.into_boxed_slice();
    let ptr = boxed.as_mut_ptr();
    std::mem::forget(boxed);

    unsafe {
        *out_ptr = ptr;
        *out_len = len;
    }

    Ok(())
}
