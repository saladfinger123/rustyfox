use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

use base64::Engine;
use rustyfox_core::{
    calendar::{
        MAX_ICS_BYTES, extract_calendar_part_bytes_from_eml, is_calendar_attachment_meta,
        normalize_calendar_open_filename, parse_ics_bytes,
    },
    eml::extract_attachment_bytes,
    mime::{decode_bytes_with_charset, sanitize_windows_filename},
    model::{AccountKind, AttachmentMeta, MessageSyncState},
    tnef::{
        TnefExtractedFile, TnefListing, extract_tnef_file_by_index, has_tnef_signature,
        is_tnef_attachment, list_tnef_attachments as parse_tnef_listing,
    },
};
use rustyfox_proto::sync::fetch_imap_attachment_section_cancellable;
use rustyfox_storage::{EmlStore, WindowsCredentialStore, eml_store::safe_id_dir_segment};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::state::{AppState, AttachmentPreviewPayload, CalendarInviteCardState};

#[cfg(target_os = "windows")]
fn write_motw_ads(dest: &Path) {
    let mut ads = dest.as_os_str().to_os_string();
    ads.push(":Zone.Identifier");
    let content = b"[ZoneTransfer]\r\nZoneId=3\r\n";
    if std::fs::write(PathBuf::from(&ads), content).is_ok() {
        return;
    }
    if let (Some(parent), Some(file_name)) = (dest.parent(), dest.file_name())
        && let Ok(canon_parent) = std::fs::canonicalize(parent)
    {
        let mut ext_ads = canon_parent.join(file_name).as_os_str().to_os_string();
        ext_ads.push(":Zone.Identifier");
        if let Err(err) = std::fs::write(PathBuf::from(ext_ads), content) {
            eprintln!("[motw] warning: failed to write Zone.Identifier for {:?}: {err}", dest);
        }
    }
}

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
                write_motw_ads(&dest);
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
    write_motw_ads(dest);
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

#[cfg(test)]
pub(crate) fn build_attachment_preview_with_mode(
    filename: String,
    content_type: String,
    bytes: &[u8],
    binary_transfer: bool,
) -> AttachmentPreviewPayload {
    build_attachment_preview_with_locale(filename, content_type, bytes, binary_transfer, true)
}

pub(crate) fn build_attachment_preview_with_locale(
    filename: String,
    content_type: String,
    bytes: &[u8],
    binary_transfer: bool,
    is_zh: bool,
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
            message: Some(
                if is_zh {
                    "附件超过 5 MB 预览上限，请使用「另存为…」保存后查看"
                } else {
                    "Attachment exceeds the 5 MB preview limit; use Save As to open it locally."
                }
                .to_string(),
            ),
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
            message: Some(
                if is_zh {
                    "出于安全考虑，SVG 以纯源码方式预览"
                } else {
                    "For security reasons, SVG files are previewed as plain source text."
                }
                .to_string(),
            ),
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
        message: Some(
            if is_zh {
                "暂不支持在应用内直接预览该格式，请点击「另存为…」保存后用本地应用打开"
            } else {
                "In-app preview is not supported for this file format; use Save As to open it locally."
            }
            .to_string(),
        ),
    }
}

#[tauri::command]
pub(crate) async fn pick_dialog_path(
    app: AppHandle,
    state: State<'_, AppState>,
    kind: String,
    title: Option<String>,
    default_name: Option<String>,
) -> Result<Option<String>, String> {
    let kind_owned = kind.trim().to_string();
    let title_owned = title.filter(|s| !s.trim().is_empty());
    let default_owned = default_name.filter(|s| !s.trim().is_empty());
    let app_for_dialog = app.clone();
    let is_zh = state.is_zh();

    let picked_path: Option<PathBuf> = tokio::task::spawn_blocking(move || -> Result<Option<PathBuf>, String> {
        let dialog = app_for_dialog.dialog();
        let file_path = match kind_owned.as_str() {
            "save-attachment" => {
                let mut builder = dialog
                    .file()
                    .set_title(title_owned.as_deref().unwrap_or(if is_zh { "附件另存为" } else { "Save Attachment As" }));
                if let Some(ref name) = default_owned {
                    builder = builder.set_file_name(name);
                }
                builder.blocking_save_file()
            }
            "save-eml" => {
                let def = default_owned.as_deref().unwrap_or("message.eml");
                let fname = if def.ends_with(".eml") {
                    def.to_string()
                } else {
                    format!("{def}.eml")
                };
                dialog
                    .file()
                    .set_title(title_owned.as_deref().unwrap_or(if is_zh { "导出邮件为 .eml" } else { "Export Message as .eml" }))
                    .set_file_name(&fname)
                    .add_filter(if is_zh { "EML 邮件文件" } else { "EML Message" }, &["eml"])
                    .blocking_save_file()
            }
            "save-mbox" => dialog
                .file()
                .set_title(title_owned.as_deref().unwrap_or(if is_zh { "选择导出 mbox 保存路径" } else { "Export MBOX Destination" }))
                .set_file_name(default_owned.as_deref().unwrap_or("export.mbox"))
                .add_filter(if is_zh { "MBOX 归档" } else { "MBOX Archive" }, &["mbox"])
                .blocking_save_file(),
            "save-vcf" => dialog
                .file()
                .set_title(title_owned.as_deref().unwrap_or(if is_zh { "导出通讯录为 vCard (.vcf)" } else { "Export Contacts as vCard (.vcf)" }))
                .set_file_name(default_owned.as_deref().unwrap_or("rustyfox-contacts.vcf"))
                .add_filter(if is_zh { "vCard 联系人" } else { "vCard Contacts" }, &["vcf"])
                .blocking_save_file(),
            "save-dir" => dialog
                .file()
                .set_title(title_owned.as_deref().unwrap_or(if is_zh { "选择保存目录" } else { "Select Destination Folder" }))
                .blocking_pick_folder(),
            "vcf-file" => dialog
                .file()
                .set_title(title_owned.as_deref().unwrap_or(if is_zh { "选择 vCard (.vcf) 联系人文件" } else { "Select vCard (.vcf) Contacts File" }))
                .add_filter(if is_zh { "vCard 联系人" } else { "vCard Contacts" }, &["vcf"])
                .blocking_pick_file(),
            "html-file" => dialog
                .file()
                .set_title(title_owned.as_deref().unwrap_or(if is_zh { "选择 HTML 签名文件" } else { "Select HTML Signature File" }))
                .add_filter(if is_zh { "HTML 签名文件" } else { "HTML Signature" }, &["html", "htm"])
                .blocking_pick_file(),
            "mbox-file" => dialog
                .file()
                .set_title(title_owned.as_deref().unwrap_or(if is_zh { "选择 mbox 邮件归档文件" } else { "Select MBOX Archive File" }))
                .blocking_pick_file(),
            "folder" | "read-folder" => dialog
                .file()
                .set_title(title_owned.as_deref().unwrap_or(if is_zh { "选择文件夹" } else { "Select Folder" }))
                .blocking_pick_folder(),
            other => {
                return Err(format!(
                    "{}: {other}",
                    if is_zh { "不支持的文件选择器类型" } else { "Unsupported file picker kind" }
                ));
            }
        };
        match file_path {
            Some(fp) => fp
                .into_path()
                .map(Some)
                .map_err(|e| format!("{}: {e}", if is_zh { "无法解析所选路径" } else { "Failed to resolve selected path" })),
            None => Ok(None),
        }
    })
    .await
    .map_err(|e| e.to_string())??;

    let Some(path) = picked_path else {
        return Ok(None);
    };
    let approved = match kind.trim() {
        "save-attachment" | "save-eml" | "save-mbox" | "save-vcf" | "save-dir" => {
            state.approve_write_path(&path)?
        }
        _ => state.approve_read_path(&path)?,
    };
    Ok(Some(approved.to_string_lossy().to_string()))
}

pub(crate) async fn resolve_attachment_bytes(
    state: &AppState,
    message_id: &str,
    part_index: usize,
) -> Result<(String, String, Vec<u8>), String> {
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    let mid = message_id.to_string();
    let is_zh = state.is_zh();
    enum LocalResolution {
        Ready(String, String, Vec<u8>),
        FetchSection {
            acct: rustyfox_core::model::Account,
            folder_imap: String,
            uid_validity: Option<u32>,
            uid: u32,
            section: String,
            filename: String,
            content_type: String,
        },
        NeedsFullHydrate,
    }

    let step = tokio::task::spawn_blocking(move || -> Result<LocalResolution, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let detail = store
            .get_message_detail(&mid)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| if is_zh { "找不到该邮件" } else { "Message not found" }.to_string())?;
        let meta = detail.attachments.iter().find(|a| a.part_index == part_index);
        if !detail.header.eml_rel_path.is_empty()
            && let Ok(eml_store) = rustyfox_storage::EmlStore::new(&data_dir)
            && let Ok(raw) = eml_store.read_eml(&detail.header.eml_rel_path)
            && let Some((part_name, bytes)) = extract_attachment_bytes(&raw, part_index)
        {
            let fname = meta
                .map(|m| m.filename.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(part_name);
            let ct = meta
                .map(|m| m.content_type.clone())
                .unwrap_or_else(|| "application/octet-stream".to_string());
            return Ok(LocalResolution::Ready(fname, ct, bytes));
        }

        if let Some(m) = meta
            && let Some(ref sec) = m.imap_section
            && !sec.trim().is_empty()
            && let Some(acct) = store.get_account(&detail.header.account_id).map_err(|e| e.to_string())?
            && acct.kind == AccountKind::Imap
        {
            let origin = if let Some(uid) = detail.header.imap_uid {
                store
                    .get_folder(&detail.header.folder_id)
                    .map_err(|e| e.to_string())?
                    .map(|f| (f.imap_name, f.uid_validity, uid))
            } else {
                store
                    .get_pending_move_origin(&detail.header.id)
                    .map_err(|e| e.to_string())?
                    .map(|(_, src_imap, uid)| {
                        let uv = store
                            .list_folders(&acct.id)
                            .ok()
                            .and_then(|fs| {
                                fs.into_iter()
                                    .find(|f| f.imap_name == src_imap)
                                    .and_then(|f| f.uid_validity)
                            });
                        (src_imap, uv, uid)
                    })
            };
            if let Some((folder_imap, uid_validity, uid)) = origin {
                return Ok(LocalResolution::FetchSection {
                    acct,
                    folder_imap,
                    uid_validity,
                    uid,
                    section: sec.clone(),
                    filename: m.filename.clone(),
                    content_type: m.content_type.clone(),
                });
            }
        }

        Ok(LocalResolution::NeedsFullHydrate)
    })
    .await
    .map_err(|e| e.to_string())??;

    match step {
        LocalResolution::Ready(fname, ct, bytes) => Ok((fname, ct, bytes)),
        LocalResolution::FetchSection {
            acct,
            folder_imap,
            uid_validity,
            uid,
            section,
            filename,
            content_type,
        } => {
            if state.demo_mode {
                return Err(state
                    .tr(
                        "演示模式未连接真实邮件服务器，无法从云端拉取该演示附件",
                        "Demo mode is offline and cannot fetch uncached attachments from a mail server",
                    )
                    .to_string());
            }
            let password = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .map_err(|e| {
                    format!(
                        "{}: {e}",
                        state.tr("未找到 IMAP 授权码", "IMAP password not found in Credential Manager")
                    )
                })?;
            let cancel_rx = state.subscribe_sync_cancel(&acct.id);
            if cancel_rx.is_cancelled() {
                return Err(state.tr("操作已取消", "Operation cancelled").to_string());
            }
            let _global_guard = state.global_storage_lock.read().await;
            let _sync_guard = state.account_sync_lock(&acct.id).lock_owned().await;
            if cancel_rx.is_cancelled() {
                return Err(state.tr("操作已取消", "Operation cancelled").to_string());
            }
            let bytes = fetch_imap_attachment_section_cancellable(
                &acct,
                &password,
                &folder_imap,
                uid_validity,
                uid,
                &section,
                cancel_rx,
            )
            .await
            .map_err(|e| e.to_string())?;
            Ok((filename, content_type, bytes))
        }
        LocalResolution::NeedsFullHydrate => {
            let (detail, raw) =
                crate::commands::messages::ensure_full_eml_for_message(state, message_id).await?;
            let meta = detail.attachments.iter().find(|a| a.part_index == part_index);
            let (part_name, bytes) = extract_attachment_bytes(&raw, part_index).ok_or_else(|| {
                if is_zh {
                    format!("未在 .eml 中找到索引为 {part_index} 的附件")
                } else {
                    format!("Attachment part #{part_index} not found in .eml")
                }
            })?;
            let fname = meta
                .map(|m| m.filename.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(part_name);
            let ct = meta
                .map(|m| m.content_type.clone())
                .unwrap_or_else(|| "application/octet-stream".to_string());
            Ok((fname, ct, bytes))
        }
    }
}

pub(crate) fn is_blocked_executable_attachment(filename: &str) -> bool {
    let clean = sanitize_windows_filename(filename);
    let ext = clean
        .rsplit_once('.')
        .map(|(_, e)| e.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if ext.is_empty() {
        return false;
    }
    matches!(
        ext.as_str(),
        // Executables, installers, scripts, shortcuts & Windows handlers
        "exe"
            | "bat"
            | "cmd"
            | "com"
            | "msi"
            | "msp"
            | "mst"
            | "msix"
            | "appx"
            | "application"
            | "appinstaller"
            | "diagcab"
            | "ps1"
            | "psm1"
            | "psd1"
            | "vbs"
            | "vbe"
            | "js"
            | "jse"
            | "ws"
            | "wsf"
            | "wsh"
            | "sct"
            | "scr"
            | "pif"
            | "hta"
            | "reg"
            | "lnk"
            | "scf"
            | "cpl"
            | "msc"
            | "rdp"
            | "jar"
            | "jnlp"
            | "dll"
            | "ocx"
            | "sys"
            | "drv"
            | "inf"
            | "url"
            | "appref-ms"
            | "py"
            | "pyw"
            | "rb"
            | "sh"
            | "settingcontent-ms"
            | "library-ms"
            | "search-ms"
            | "searchconnector-ms"
            // Active web / vector / markup documents that execute scripts in browsers
            | "html"
            | "htm"
            | "xhtml"
            | "shtml"
            | "mht"
            | "mhtml"
            | "svg"
            | "svgz"
            | "xml"
            | "xsl"
            | "xslt"
            // Disk & container images (bypass MOTW when mounted on Windows)
            | "iso"
            | "img"
            | "vhd"
            | "vhdx"
            | "vmdk"
            | "cab"
            | "wim"
            // Compiled help & macro/exploit-prone Office documents
            | "chm"
            | "hlp"
            | "rtf"
            | "docm"
            | "dotm"
            | "xlsm"
            | "xltm"
            | "xlam"
            | "xll"
            | "pptm"
            | "potm"
            | "ppam"
            | "ppsm"
            | "sldm"
            | "iqy"
            | "slk"
            | "one"
    )
}

/// Remove stale extracted attachment cache folders older than `max_age_secs`.
pub(crate) fn cleanup_attachment_cache(data_dir: &Path, max_age_secs: u64) -> usize {
    let cache_root = data_dir.join("AttachmentCache");
    let Ok(entries) = std::fs::read_dir(&cache_root) else {
        return 0;
    };
    let now = std::time::SystemTime::now();
    let max_age = std::time::Duration::from_secs(max_age_secs);
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let age = meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .unwrap_or(max_age);
        if age >= max_age {
            let ok = if path.is_dir() {
                std::fs::remove_dir_all(&path).is_ok()
            } else {
                std::fs::remove_file(&path).is_ok()
            };
            if ok {
                removed += 1;
            }
        }
    }
    removed
}

#[tauri::command]
pub(crate) async fn extract_attachment_to_downloads(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    filename: String,
) -> Result<String, String> {
    let data_dir = state.data_dir.clone();
    let (part_name, _ct, bytes) = resolve_attachment_bytes(&state, &message_id, part_index).await?;
    tokio::task::spawn_blocking(move || {
        let downloads = std::env::var("USERPROFILE")
            .map(|u| PathBuf::from(u).join("Downloads"))
            .unwrap_or_else(|_| data_dir.join("Downloads"));
        let requested = if filename.trim().is_empty() {
            part_name.as_str()
        } else {
            filename.as_str()
        };
        let dest = write_attachment_safely(&downloads, requested, &bytes)?;
        Ok(dest.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn extract_attachment_to_path(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    dest_path: String,
) -> Result<String, String> {
    let approved_dest = state.take_approved_write_path(&dest_path)?;
    let (_fname, _ct, bytes) = resolve_attachment_bytes(&state, &message_id, part_index).await?;
    tokio::task::spawn_blocking(move || {
        let saved = write_bytes_with_motw(&approved_dest, &bytes)?;
        Ok(saved.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn extract_all_attachments_to_dir(
    state: State<'_, AppState>,
    message_id: String,
    dest_dir: String,
) -> Result<Vec<String>, String> {
    let approved_dir = state.take_approved_write_path(&dest_dir)?;
    let is_zh = state.is_zh();
    let (detail, raw) =
        crate::commands::messages::ensure_full_eml_for_message(&state, &message_id).await?;
    tokio::task::spawn_blocking(move || {
        let targets: Vec<&AttachmentMeta> = detail
            .attachments
            .iter()
            .filter(|a| !a.is_hidden_inline(detail.html_body.as_deref(), detail.header.sync_state))
            .collect();
        if targets.is_empty() {
            return Err(if is_zh {
                "该邮件没有可保存的附件"
            } else {
                "This message has no attachments to save"
            }
            .to_string());
        }

        let mut saved = Vec::with_capacity(targets.len());
        for att in targets {
            if let Some((part_name, bytes)) = extract_attachment_bytes(&raw, att.part_index) {
                let name = if att.filename.trim().is_empty() {
                    part_name.as_str()
                } else {
                    att.filename.as_str()
                };
                let path = write_attachment_safely(&approved_dir, name, &bytes)?;
                saved.push(path.to_string_lossy().to_string());
            }
        }
        Ok(saved)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn open_attachment_with_system_app(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    filename: String,
) -> Result<String, String> {
    let is_zh = state.is_zh();
    let (resolved_name, _ct, bytes) =
        resolve_attachment_bytes(&state, &message_id, part_index).await?;
    let target_name = if filename.trim().is_empty() {
        resolved_name
    } else {
        filename
    };
    if is_blocked_executable_attachment(&target_name) {
        return Err(if is_zh {
            format!(
                "处于安全考虑，禁止直接双击运行可执行或脚本类附件（{target_name}），请使用「另存为…」保存后再手动检查"
            )
        } else {
            format!(
                "For security, executable or script attachments ({target_name}) cannot be opened directly; use Save As instead."
            )
        });
    }

    let safe_name = sanitize_windows_filename(&target_name);
    let cache_dir = state
        .data_dir
        .join("AttachmentCache")
        .join(safe_id_dir_segment(&message_id))
        .join(format!("p{part_index}"));
    let dest_path = cache_dir.join(&safe_name);
    let written = tokio::task::spawn_blocking(move || write_bytes_with_motw(&dest_path, &bytes))
        .await
        .map_err(|e| e.to_string())??;
    let written_str = written.to_string_lossy().to_string();
    app.opener()
        .open_path(&written_str, None::<&str>)
        .map_err(|e| {
            format!(
                "{}: {e}",
                if is_zh {
                    "无法调用系统默认应用打开附件"
                } else {
                    "Failed to open attachment with system default app"
                }
            )
        })?;
    Ok(written_str)
}

#[tauri::command]
pub(crate) async fn read_attachment_preview(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    binary_transfer: Option<bool>,
) -> Result<AttachmentPreviewPayload, String> {
    let is_zh = state.is_zh();
    let (filename, content_type, bytes) =
        resolve_attachment_bytes(&state, &message_id, part_index).await?;
    Ok(build_attachment_preview_with_locale(
        filename,
        content_type,
        &bytes,
        binary_transfer.unwrap_or(false),
        is_zh,
    ))
}

#[cfg(test)]
pub(crate) fn validate_binary_attachment_preview(
    filename: &str,
    content_type: &str,
    byte_len: usize,
) -> Result<(), String> {
    validate_binary_attachment_preview_with_locale(filename, content_type, byte_len, true)
}

pub(crate) fn validate_binary_attachment_preview_with_locale(
    filename: &str,
    content_type: &str,
    byte_len: usize,
    is_zh: bool,
) -> Result<(), String> {
    const MAX_PREVIEW_BYTES: usize = 5 * 1024 * 1024;
    let ct_lower = content_type.to_lowercase();
    let ext = filename
        .rsplit('.')
        .next()
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    if ct_lower.contains("svg") || ext == "svg" {
        return Err(
            if is_zh {
                "SVG 附件禁止二进制内联渲染，仅支持纯文本源码预览"
            } else {
                "SVG binary inline rendering is blocked; only plain-text source preview is allowed."
            }
            .to_string(),
        );
    }
    if byte_len > MAX_PREVIEW_BYTES {
        return Err(
            if is_zh {
                "附件超过 5 MB 预览上限，请使用「另存为…」保存后查看"
            } else {
                "Attachment exceeds the 5 MB preview limit; use Save As to open it locally."
            }
            .to_string(),
        );
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn read_attachment_binary(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
) -> Result<tauri::ipc::Response, String> {
    let is_zh = state.is_zh();
    let (filename, content_type, bytes) =
        resolve_attachment_bytes(&state, &message_id, part_index).await?;
    validate_binary_attachment_preview_with_locale(&filename, &content_type, bytes.len(), is_zh)?;
    Ok(tauri::ipc::Response::new(bytes))
}

async fn resolve_tnef_inner_file(
    state: &AppState,
    message_id: &str,
    part_index: usize,
    tnef_index: usize,
) -> Result<TnefExtractedFile, String> {
    let is_zh = state.is_zh();
    let (filename, content_type, bytes) =
        resolve_attachment_bytes(state, message_id, part_index).await?;
    tokio::task::spawn_blocking(move || {
        if !is_tnef_attachment(&filename, &content_type) || !has_tnef_signature(&bytes) {
            return Err(if is_zh {
                "该附件不是有效的 winmail.dat (TNEF) 容器".to_string()
            } else {
                "Attachment is not a valid winmail.dat (TNEF) container".to_string()
            });
        }
        extract_tnef_file_by_index(&bytes, tnef_index)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| {
                if is_zh {
                    format!("未在 winmail.dat 中找到第 {} 个文件", tnef_index + 1)
                } else {
                    format!("Inner TNEF file #{} not found", tnef_index + 1)
                }
            })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_tnef_attachments(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
) -> Result<TnefListing, String> {
    let is_zh = state.is_zh();
    let (filename, content_type, bytes) =
        resolve_attachment_bytes(&state, &message_id, part_index).await?;
    tokio::task::spawn_blocking(move || {
        if !is_tnef_attachment(&filename, &content_type) || !has_tnef_signature(&bytes) {
            return Err(if is_zh {
                "该附件不是有效的 winmail.dat (TNEF) 容器".to_string()
            } else {
                "Attachment is not a valid winmail.dat (TNEF) container".to_string()
            });
        }
        parse_tnef_listing(&bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn extract_tnef_attachment_to_downloads(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    tnef_index: usize,
) -> Result<String, String> {
    let data_dir = state.data_dir.clone();
    let inner = resolve_tnef_inner_file(&state, &message_id, part_index, tnef_index).await?;
    tokio::task::spawn_blocking(move || {
        let downloads = std::env::var("USERPROFILE")
            .map(|u| PathBuf::from(u).join("Downloads"))
            .unwrap_or_else(|_| data_dir.join("Downloads"));
        let dest = write_attachment_safely(&downloads, &inner.info.filename, &inner.bytes)?;
        Ok(dest.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn extract_tnef_attachment_to_path(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    tnef_index: usize,
    dest_path: String,
) -> Result<String, String> {
    let approved_dest = state.take_approved_write_path(&dest_path)?;
    let inner = resolve_tnef_inner_file(&state, &message_id, part_index, tnef_index).await?;
    tokio::task::spawn_blocking(move || {
        let saved = write_bytes_with_motw(&approved_dest, &inner.bytes)?;
        Ok(saved.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn open_tnef_attachment_with_system_app(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    tnef_index: usize,
) -> Result<String, String> {
    let is_zh = state.is_zh();
    let inner = resolve_tnef_inner_file(&state, &message_id, part_index, tnef_index).await?;
    let target_name = inner.info.filename;
    if is_blocked_executable_attachment(&target_name) {
        return Err(if is_zh {
            format!(
                "处于安全考虑，禁止直接双击运行可执行或脚本类附件（{target_name}），请使用「另存为…」保存后再手动检查"
            )
        } else {
            format!(
                "For security, executable or script attachments ({target_name}) cannot be opened directly; use Save As instead."
            )
        });
    }
    let safe_name = sanitize_windows_filename(&target_name);
    let cache_dir = state
        .data_dir
        .join("AttachmentCache")
        .join(safe_id_dir_segment(&message_id))
        .join(format!("p{part_index}_t{tnef_index}"));
    let dest_path = cache_dir.join(&safe_name);
    let bytes = inner.bytes;
    let written = tokio::task::spawn_blocking(move || write_bytes_with_motw(&dest_path, &bytes))
        .await
        .map_err(|e| e.to_string())??;
    let written_str = written.to_string_lossy().to_string();
    app.opener()
        .open_path(&written_str, None::<&str>)
        .map_err(|e| {
            format!(
                "{}: {e}",
                if is_zh {
                    "无法调用系统默认应用打开附件"
                } else {
                    "Failed to open attachment with system default app"
                }
            )
        })?;
    Ok(written_str)
}

#[tauri::command]
pub(crate) async fn read_tnef_attachment_preview(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    tnef_index: usize,
    binary_transfer: Option<bool>,
) -> Result<AttachmentPreviewPayload, String> {
    let is_zh = state.is_zh();
    let inner = resolve_tnef_inner_file(&state, &message_id, part_index, tnef_index).await?;
    Ok(build_attachment_preview_with_locale(
        inner.info.filename,
        inner.info.content_type,
        &inner.bytes,
        binary_transfer.unwrap_or(false),
        is_zh,
    ))
}

#[tauri::command]
pub(crate) async fn read_tnef_attachment_binary(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
    tnef_index: usize,
) -> Result<tauri::ipc::Response, String> {
    let is_zh = state.is_zh();
    let inner = resolve_tnef_inner_file(&state, &message_id, part_index, tnef_index).await?;
    validate_binary_attachment_preview_with_locale(
        &inner.info.filename,
        &inner.info.content_type,
        inner.bytes.len(),
        is_zh,
    )?;
    Ok(tauri::ipc::Response::new(inner.bytes))
}

/// On-demand fetch & parse of an uncached calendar part (`.ics` / `text/calendar`) for a
/// `body_only` message. Never blocks the message body; caches fetched `.ics` bytes with MOTW
/// so subsequent opens and system calendar launch stay local.
#[tauri::command]
pub(crate) async fn fetch_message_calendar_invite(
    state: State<'_, AppState>,
    message_id: String,
    part_index: usize,
) -> Result<Option<CalendarInviteCardState>, String> {
    let (resolved_name, _ct, bytes) =
        resolve_attachment_bytes(&state, &message_id, part_index).await?;
    if bytes.len() > MAX_ICS_BYTES {
        return Ok(None);
    }
    let safe_name = normalize_calendar_open_filename(Some(&resolved_name));
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    let mid = message_id.clone();

    tokio::task::spawn_blocking(move || -> Result<Option<CalendarInviteCardState>, String> {
        let cache_dir = data_dir
            .join("AttachmentCache")
            .join(safe_id_dir_segment(&mid))
            .join(format!("cal_p{part_index}"));
        let dest_path = cache_dir.join(&safe_name);
        let _ = write_bytes_with_motw(&dest_path, &bytes);

        let Some(event) = parse_ics_bytes(&bytes, None, None, Some(&safe_name), Some(part_index))
        else {
            return Ok(None);
        };
        let store = pool.get().map_err(|e| e.to_string())?;
        let Some(detail) = store.get_message_detail(&mid).map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        if detail.header.sync_state == MessageSyncState::HeadersOnly {
            return Ok(None);
        }
        Ok(Some(
            crate::commands::messages::build_ready_calendar_state(&store, &detail.header, event),
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Open a message's calendar invite (either an `.ics` attachment or an unnamed
/// `multipart/alternative` `text/calendar` part) in the system default calendar application.
/// Reuses MOTW (`:Zone.Identifier`) marking and refuses auth-failed or junk-folder messages.
#[tauri::command]
pub(crate) async fn open_calendar_invite_with_system_app(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: String,
) -> Result<String, String> {
    let is_zh = state.is_zh();
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    let mid = message_id.clone();

    enum CalOpenSource {
        LocalBytes(String, Vec<u8>),
        FetchAttachment(usize, String),
    }

    let source = tokio::task::spawn_blocking(move || -> Result<CalOpenSource, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let detail = store
            .get_message_detail(&mid)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| if is_zh { "找不到该邮件" } else { "Message not found" }.to_string())?;

        if detail.header.sync_state == MessageSyncState::HeadersOnly {
            return Err(if is_zh {
                "该邮件仅同步了邮件头，无法打开日程"
            } else {
                "Message only synced headers; calendar invite is unavailable"
            }
            .to_string());
        }

        let (blocked_auth, blocked_junk) =
            crate::commands::messages::calendar_action_blocks(&store, &detail.header);
        if blocked_auth || blocked_junk {
            return Err(if is_zh {
                "出于安全考虑，认证失败或位于垃圾邮件中的日程不能直接用系统日历打开"
            } else {
                "For security, calendar invites from unauthenticated senders or the Junk folder cannot be opened directly"
            }
            .to_string());
        }

        if !detail.header.eml_rel_path.is_empty()
            && let Ok(eml_store) = EmlStore::new(&data_dir)
            && let Ok(raw) = eml_store.read_eml(&detail.header.eml_rel_path)
            && let Some((open_name, bytes)) = extract_calendar_part_bytes_from_eml(&raw)
        {
            return Ok(CalOpenSource::LocalBytes(open_name, bytes));
        }

        if let Some(cal_att) = detail
            .attachments
            .iter()
            .find(|a| is_calendar_attachment_meta(a))
        {
            let open_name = normalize_calendar_open_filename(Some(&cal_att.filename));
            let cached_path = data_dir
                .join("AttachmentCache")
                .join(safe_id_dir_segment(&mid))
                .join(format!("cal_p{}", cal_att.part_index))
                .join(&open_name);
            if let Ok(bytes) = std::fs::read(&cached_path)
                && !bytes.is_empty()
                && bytes.len() <= MAX_ICS_BYTES
            {
                return Ok(CalOpenSource::LocalBytes(open_name, bytes));
            }
            return Ok(CalOpenSource::FetchAttachment(cal_att.part_index, open_name));
        }

        Err(if is_zh {
            "未在该邮件中找到有效的日程文件"
        } else {
            "No valid calendar invite found in this message"
        }
        .to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

    let (open_name, bytes) = match source {
        CalOpenSource::LocalBytes(name, bytes) => (name, bytes),
        CalOpenSource::FetchAttachment(part_index, fallback_name) => {
            let (resolved_name, _ct, bytes) =
                resolve_attachment_bytes(&state, &message_id, part_index).await?;
            let chosen = if resolved_name.trim().is_empty() {
                fallback_name
            } else {
                normalize_calendar_open_filename(Some(&resolved_name))
            };
            (chosen, bytes)
        }
    };

    if bytes.is_empty() || bytes.len() > MAX_ICS_BYTES {
        return Err(if is_zh {
            "日程文件为空或超过 256 KiB 安全上限"
        } else {
            "Calendar file is empty or exceeds the 256 KiB safety limit"
        }
        .to_string());
    }

    let safe_name = normalize_calendar_open_filename(Some(&open_name));
    if is_blocked_executable_attachment(&safe_name) {
        return Err(if is_zh {
            format!("禁止直接打开不安全的日程文件名（{safe_name}）")
        } else {
            format!("Blocked unsafe calendar filename ({safe_name})")
        });
    }

    let cache_dir = state
        .data_dir
        .join("AttachmentCache")
        .join(safe_id_dir_segment(&message_id))
        .join("cal");
    let dest_path = cache_dir.join(&safe_name);
    let written = tokio::task::spawn_blocking(move || write_bytes_with_motw(&dest_path, &bytes))
        .await
        .map_err(|e| e.to_string())??;
    let written_str = written.to_string_lossy().to_string();
    app.opener()
        .open_path(&written_str, None::<&str>)
        .map_err(|e| {
            format!(
                "{}: {e}",
                if is_zh {
                    "无法调用系统日历打开日程"
                } else {
                    "Failed to open calendar invite with system default app"
                }
            )
        })?;
    Ok(written_str)
}
