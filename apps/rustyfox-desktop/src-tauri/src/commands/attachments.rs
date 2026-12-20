use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

use base64::Engine;
use rustyfox_core::{
    eml::extract_attachment_bytes,
    mime::{decode_bytes_with_charset, sanitize_windows_filename},
    model::AttachmentMeta,
};
use tauri::State;

use crate::state::{AppState, AttachmentPreviewPayload};

pub(crate) fn write_attachment_safely(dir: &Path, raw_filename: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let safe_name = sanitize_windows_filename(raw_filename);
    let (stem, ext) = match safe_name.rfind('.') {
        Some(idx) if idx > 0 => (&safe_name[..idx], &safe_name[idx..]),
        _ => (safe_name.as_str(), ""),
    };

    for idx in 0..10_000usize {
        let candidate = if idx == 0 {
            safe_name.clone()
        } else {
            format!("{stem} ({idx}){ext}")
        };
        let dest = dir.join(candidate);
        match OpenOptions::new().write(true).create_new(true).open(&dest) {
            Ok(mut file) => {
                file.write_all(bytes).map_err(|e| e.to_string())?;
                #[cfg(target_os = "windows")]
                {
                    let mut ads = dest.as_os_str().to_os_string();
                    ads.push(":Zone.Identifier");
                    let _ = std::fs::write(PathBuf::from(ads), b"[ZoneTransfer]\r\nZoneId=3\r\n");
                }
                return Ok(dest);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Too many colliding attachment filenames in Downloads".to_string())
}

pub(crate) fn write_bytes_with_motw(dest: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(dest, bytes).map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    {
        let mut ads = dest.as_os_str().to_os_string();
        ads.push(":Zone.Identifier");
        let _ = std::fs::write(PathBuf::from(ads), b"[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    Ok(dest.to_path_buf())
}

#[cfg(test)]
pub(crate) fn build_attachment_preview(
    filename: String,
    content_type: String,
    bytes: &[u8],
) -> AttachmentPreviewPayload {
    build_attachment_preview_with_mode(filename, content_type, bytes, false)
}

pub(crate) fn build_attachment_preview_with_mode(
    filename: String,
    content_type: String,
    bytes: &[u8],
    binary_transfer: bool,
) -> AttachmentPreviewPayload {
    const MAX_PREVIEW_BYTES: usize = 5 * 1024 * 1024;
    let size_bytes = bytes.len() as u64;
    if bytes.len() > MAX_PREVIEW_BYTES {
        return AttachmentPreviewPayload {
            filename,
            content_type,
            size_bytes,
            kind: "unsupported",
            data_uri: None,
            text_content: None,
            message: Some("附件超过 5 MB 预览上限，请使用「另存为…」保存后查看".to_string()),
        };
    }

    let ct_lower = content_type.to_lowercase();
    let ext = filename
        .rsplit('.')
        .next()
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    // Block SVG from inline image/data-URI preview to avoid embedded script vectors.
    if ct_lower.contains("svg") || ext == "svg" {
        let txt = std::str::from_utf8(bytes)
            .map(str::to_string)
            .unwrap_or_else(|_| decode_bytes_with_charset(bytes, "gb18030"));
        return AttachmentPreviewPayload {
            filename,
            content_type,
            size_bytes,
            kind: "text",
            data_uri: None,
            text_content: Some(txt),
            message: Some("出于安全考虑，SVG 以纯源码方式预览".to_string()),
        };
    }

    let safe_img_ct = match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "avif" => Some("image/avif"),
        _ if ct_lower.starts_with("image/") && !ct_lower.contains("svg") => {
            Some(content_type.as_str())
        }
        _ => None,
    };
    if let Some(img_ct) = safe_img_ct {
        let data_uri = if binary_transfer {
            None
        } else {
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            Some(format!("data:{img_ct};base64,{b64}"))
        };
        return AttachmentPreviewPayload {
            filename,
            content_type: img_ct.to_string(),
            size_bytes,
            kind: "image",
            data_uri,
            text_content: None,
            message: None,
        };
    }

    if ct_lower.contains("pdf") || ext == "pdf" {
        let data_uri = if binary_transfer {
            None
        } else {
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            Some(format!("data:application/pdf;base64,{b64}"))
        };
        return AttachmentPreviewPayload {
            filename,
            content_type: "application/pdf".to_string(),
            size_bytes,
            kind: "pdf",
            data_uri,
            text_content: None,
            message: None,
        };
    }

    let is_text = ct_lower.starts_with("text/")
        || ct_lower.contains("json")
        || ct_lower.contains("xml")
        || matches!(
            ext.as_str(),
            "txt"
                | "md"
                | "markdown"
                | "csv"
                | "tsv"
                | "json"
                | "log"
                | "xml"
                | "yaml"
                | "yml"
                | "toml"
                | "ini"
                | "conf"
                | "rs"
                | "ts"
                | "tsx"
                | "js"
                | "py"
                | "sql"
                | "sh"
                | "ps1"
                | "vcf"
                | "ics"
        );
    if is_text {
        let text = match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => decode_bytes_with_charset(bytes, "gb18030"),
        };
        return AttachmentPreviewPayload {
            filename,
            content_type,
            size_bytes,
            kind: "text",
            data_uri: None,
            text_content: Some(text),
            message: None,
        };
    }

    AttachmentPreviewPayload {
        filename,
        content_type,
        size_bytes,
        kind: "unsupported",
        data_uri: None,
        text_content: None,
        message: Some("暂不支持在应用内直接预览该格式，请点击「另存为…」保存后用本地应用打开".to_string()),
    }
}

#[tauri::command]
pub(crate) fn extract_attachment_to_downloads(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    filename: String,
) -> Result<String, String> {
    let store = state.open_store()?;
    let detail = store
        .get_message_detail(&message_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "找不到该邮件".to_string())?;
    let raw = state
        .eml_store()?
        .read_eml(&detail.header.eml_rel_path)
        .map_err(|e| format!("读取 .eml 文件失败: {e}"))?;
    let (part_name, bytes) = extract_attachment_bytes(&raw, part_index)
        .ok_or_else(|| format!("未在 .eml 中找到索引为 {part_index} 的附件"))?;

    let downloads = std::env::var("USERPROFILE")
        .map(|u| PathBuf::from(u).join("Downloads"))
        .unwrap_or_else(|_| state.data_dir.join("Downloads"));
    let requested = if filename.trim().is_empty() {
        part_name.as_str()
    } else {
        filename.as_str()
    };
    let dest = write_attachment_safely(&downloads, requested, &bytes)?;
    Ok(dest.to_string_lossy().to_string())
}

#[tauri::command]
pub(crate) fn extract_attachment_to_path(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    dest_path: String,
) -> Result<String, String> {
    let trimmed = dest_path.trim();
    if trimmed.is_empty() {
        return Err("保存路径不能为空".to_string());
    }
    let store = state.open_store()?;
    let detail = store
        .get_message_detail(&message_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "找不到该邮件".to_string())?;
    let raw = state
        .eml_store()?
        .read_eml(&detail.header.eml_rel_path)
        .map_err(|e| format!("读取 .eml 文件失败: {e}"))?;
    let (_, bytes) = extract_attachment_bytes(&raw, part_index)
        .ok_or_else(|| format!("未在 .eml 中找到索引为 {part_index} 的附件"))?;
    let saved = write_bytes_with_motw(Path::new(trimmed), &bytes)?;
    Ok(saved.to_string_lossy().to_string())
}

#[tauri::command]
pub(crate) fn extract_all_attachments_to_dir(
    state: State<'_, AppState>,
    message_id: String,
    dest_dir: String,
) -> Result<Vec<String>, String> {
    let trimmed = dest_dir.trim();
    if trimmed.is_empty() {
        return Err("目标目录不能为空".to_string());
    }
    let store = state.open_store()?;
    let detail = store
        .get_message_detail(&message_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "找不到该邮件".to_string())?;
    let raw = state
        .eml_store()?
        .read_eml(&detail.header.eml_rel_path)
        .map_err(|e| format!("读取 .eml 文件失败: {e}"))?;

    let non_inline: Vec<&AttachmentMeta> = detail
        .attachments
        .iter()
        .filter(|a| a.content_id.is_none())
        .collect();
    let targets: Vec<&AttachmentMeta> = if non_inline.is_empty() {
        detail.attachments.iter().collect()
    } else {
        non_inline
    };
    if targets.is_empty() {
        return Err("该邮件没有可保存的附件".to_string());
    }

    let dir_path = Path::new(trimmed);
    let mut saved = Vec::with_capacity(targets.len());
    for att in targets {
        if let Some((part_name, bytes)) = extract_attachment_bytes(&raw, att.part_index) {
            let name = if att.filename.trim().is_empty() {
                part_name.as_str()
            } else {
                att.filename.as_str()
            };
            let path = write_attachment_safely(dir_path, name, &bytes)?;
            saved.push(path.to_string_lossy().to_string());
        }
    }
    Ok(saved)
}

#[tauri::command]
pub(crate) fn read_attachment_preview(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    binary_transfer: Option<bool>,
) -> Result<AttachmentPreviewPayload, String> {
    let store = state.open_store()?;
    let detail = store
        .get_message_detail(&message_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "找不到该邮件".to_string())?;
    let meta = detail
        .attachments
        .iter()
        .find(|a| a.part_index == part_index);
    let raw = state
        .eml_store()?
        .read_eml(&detail.header.eml_rel_path)
        .map_err(|e| format!("读取 .eml 文件失败: {e}"))?;
    let (part_name, bytes) = extract_attachment_bytes(&raw, part_index)
        .ok_or_else(|| format!("未在 .eml 中找到索引为 {part_index} 的附件"))?;
    let filename = meta
        .map(|m| m.filename.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(part_name);
    let content_type = meta
        .map(|m| m.content_type.clone())
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let payload = build_attachment_preview_with_mode(
        filename,
        content_type,
        &bytes,
        binary_transfer.unwrap_or(false),
    );
    Ok(payload)
}

pub(crate) fn validate_binary_attachment_preview(
    filename: &str,
    content_type: &str,
    byte_len: usize,
) -> Result<(), String> {
    const MAX_PREVIEW_BYTES: usize = 5 * 1024 * 1024;
    let ct_lower = content_type.to_lowercase();
    let ext = filename
        .rsplit('.')
        .next()
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    if ct_lower.contains("svg") || ext == "svg" {
        return Err("SVG 附件禁止二进制内联渲染，仅支持纯文本源码预览".to_string());
    }
    if byte_len > MAX_PREVIEW_BYTES {
        return Err("附件超过 5 MB 预览上限，请使用「另存为…」保存后查看".to_string());
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn read_attachment_binary(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
) -> Result<tauri::ipc::Response, String> {
    let store = state.open_store()?;
    let detail = store
        .get_message_detail(&message_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "找不到该邮件".to_string())?;
    let meta = detail
        .attachments
        .iter()
        .find(|a| a.part_index == part_index);
    let raw = state
        .eml_store()?
        .read_eml(&detail.header.eml_rel_path)
        .map_err(|e| format!("读取 .eml 文件失败: {e}"))?;
    let (part_name, bytes) = extract_attachment_bytes(&raw, part_index)
        .ok_or_else(|| format!("未在 .eml 中找到索引为 {part_index} 的附件"))?;
    let filename = meta
        .map(|m| m.filename.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(part_name);
    let content_type = meta
        .map(|m| m.content_type.clone())
        .unwrap_or_else(|| "application/octet-stream".to_string());
    validate_binary_attachment_preview(&filename, &content_type, bytes.len())?;
    Ok(tauri::ipc::Response::new(bytes))
}
