use async_imap::imap_proto::types::{
    BodyParams, BodyStructure, ContentEncoding, MessageSection, SectionPath,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rustyfox_core::{
    mime::{decode_rfc2047_header, sanitize_windows_filename},
    model::is_image_attachment,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MimePartSpec {
    pub section: String,
    pub section_path: Vec<u32>,
    pub content_type: String,
    pub charset: String,
    pub encoding: String,
    pub octets: u64,
    pub content_id: Option<String>,
    pub filename: String,
    pub is_inline: bool,
}

pub const MAX_BODYSTRUCTURE_DEPTH: usize = 32;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedBodyStructure {
    pub text_plain: Option<MimePartSpec>,
    pub text_html: Option<MimePartSpec>,
    pub inline_cids: Vec<MimePartSpec>,
    pub attachments: Vec<MimePartSpec>,
    pub depth_limit_exceeded: bool,
}

fn find_param(params: &BodyParams<'_>, key: &str) -> Option<String> {
    params.as_ref()?.iter().find_map(|(k, v)| {
        k.eq_ignore_ascii_case(key)
            .then(|| v.trim().to_string())
            .filter(|s| !s.is_empty())
    })
}

fn encoding_name(enc: &ContentEncoding<'_>) -> String {
    match enc {
        ContentEncoding::SevenBit => "7bit".to_string(),
        ContentEncoding::EightBit => "8bit".to_string(),
        ContentEncoding::Binary => "binary".to_string(),
        ContentEncoding::Base64 => "base64".to_string(),
        ContentEncoding::QuotedPrintable => "quoted-printable".to_string(),
        ContentEncoding::Other(s) => s.trim().to_ascii_lowercase(),
    }
}

fn estimated_decoded_size(octets: u32, encoding: &str) -> u64 {
    let raw = u64::from(octets);
    if encoding.eq_ignore_ascii_case("base64") {
        (raw * 3) / 4
    } else {
        raw
    }
}

fn section_string(path: &[u32]) -> String {
    path.iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

pub fn section_str_to_path(section: &str) -> Option<SectionPath> {
    let parts: Option<Vec<u32>> = section
        .split('.')
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().parse::<u32>().ok().filter(|&n| n > 0))
        .collect();
    let vec = parts?;
    if vec.is_empty() {
        None
    } else {
        Some(SectionPath::Part(vec, None))
    }
}

pub fn section_str_to_mime_path(section: &str) -> Option<SectionPath> {
    match section_str_to_path(section)? {
        SectionPath::Part(vec, _) => Some(SectionPath::Part(vec, Some(MessageSection::Mime))),
        _ => None,
    }
}

pub fn decode_transfer_encoding(raw: &[u8], encoding: &str) -> Vec<u8> {
    let lower = encoding.trim().to_ascii_lowercase();
    if lower == "base64" {
        let compact: Vec<u8> = raw
            .iter()
            .copied()
            .filter(|b| !b.is_ascii_whitespace())
            .collect();
        if let Ok(decoded) = STANDARD.decode(&compact) {
            return decoded;
        }
        return base64::engine::general_purpose::STANDARD_NO_PAD
            .decode(compact.trim_ascii_end())
            .unwrap_or_else(|_| raw.to_vec());
    }
    if lower == "quoted-printable" {
        return decode_quoted_printable_bytes(raw);
    }
    raw.to_vec()
}

fn decode_quoted_printable_bytes(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0usize;
    while i < input.len() {
        if input[i] == b'=' {
            if i + 2 < input.len() && input[i + 1] == b'\r' && input[i + 2] == b'\n' {
                i += 3;
                continue;
            }
            if i + 1 < input.len() && input[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            if i + 2 < input.len()
                && let (Some(h), Some(l)) = (
                    (input[i + 1] as char).to_digit(16),
                    (input[i + 2] as char).to_digit(16),
                )
            {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(input[i]);
        i += 1;
    }
    out
}

pub fn parse_bodystructure(bs: &BodyStructure<'_>) -> ParsedBodyStructure {
    let mut out = ParsedBodyStructure::default();
    let mut attach_counter = 0usize;
    walk_bodystructure(bs, &mut attach_counter, &mut out);
    out
}

fn walk_bodystructure(
    root: &BodyStructure<'_>,
    attach_counter: &mut usize,
    out: &mut ParsedBodyStructure,
) {
    // Iterative heap-backed traversal with an explicit nesting cap avoids call-stack
    // exhaustion on deeply nested multipart trees and signals callers to degrade gracefully.
    let mut stack: Vec<(&BodyStructure<'_>, Vec<u32>, bool, usize)> =
        vec![(root, Vec::new(), false, 0)];

    while let Some((node, prefix, in_related, depth)) = stack.pop() {
        match node {
            BodyStructure::Multipart { common, bodies, .. } => {
                if depth >= MAX_BODYSTRUCTURE_DEPTH {
                    out.depth_limit_exceeded = true;
                    continue;
                }
                let child_related =
                    in_related || common.ty.subtype.eq_ignore_ascii_case("related");
                for (idx, child) in bodies.iter().enumerate().rev() {
                    let mut child_path = prefix.clone();
                    child_path.push((idx + 1) as u32);
                    stack.push((child, child_path, child_related, depth + 1));
                }
            }
            BodyStructure::Text { common, other, .. } => {
                let section_path = if prefix.is_empty() {
                    vec![1]
                } else {
                    prefix
                };
                let section = section_string(&section_path);
                let ty = common.ty.ty.to_ascii_lowercase();
                let sub = common.ty.subtype.to_ascii_lowercase();
                let content_type = format!("{ty}/{sub}");
                let charset = find_param(&common.ty.params, "charset")
                    .unwrap_or_else(|| "utf-8".to_string());
                let encoding = encoding_name(&other.transfer_encoding);
                let octets = estimated_decoded_size(other.octets, &encoding);
                let disp_ty = common
                    .disposition
                    .as_ref()
                    .map(|d| d.ty.to_ascii_lowercase())
                    .unwrap_or_default();
                let disp_name = common
                    .disposition
                    .as_ref()
                    .and_then(|d| find_param(&d.params, "filename"));
                let type_name = find_param(&common.ty.params, "name");
                let raw_filename = disp_name.or(type_name);
                let content_id = other
                    .id
                    .as_deref()
                    .map(|s| s.trim().trim_matches(['<', '>']).trim().to_string())
                    .filter(|s| !s.is_empty());

                let is_explicit_attachment = disp_ty == "attachment"
                    || (raw_filename.is_some() && sub != "plain" && sub != "html");

                if !is_explicit_attachment && ty == "text" && sub == "plain" && out.text_plain.is_none() {
                    out.text_plain = Some(MimePartSpec {
                        section,
                        section_path,
                        content_type,
                        charset,
                        encoding,
                        octets,
                        content_id,
                        filename: String::new(),
                        is_inline: false,
                    });
                    continue;
                }
                if !is_explicit_attachment && ty == "text" && sub == "html" && out.text_html.is_none() {
                    out.text_html = Some(MimePartSpec {
                        section,
                        section_path,
                        content_type,
                        charset,
                        encoding,
                        octets,
                        content_id,
                        filename: String::new(),
                        is_inline: false,
                    });
                    continue;
                }
                if is_explicit_attachment || raw_filename.is_some() || sub == "calendar" || sub == "csv" {
                    let idx = *attach_counter;
                    *attach_counter += 1;
                    let fname = sanitize_windows_filename(
                        &raw_filename
                            .map(|n| decode_rfc2047_header(&n))
                            .unwrap_or_else(|| format!("attachment_{idx}.{sub}")),
                    );
                    out.attachments.push(MimePartSpec {
                        section,
                        section_path,
                        content_type,
                        charset,
                        encoding,
                        octets,
                        content_id,
                        filename: fname,
                        is_inline: false,
                    });
                }
            }
            BodyStructure::Basic { common, other, .. } => {
                let section_path = if prefix.is_empty() {
                    vec![1]
                } else {
                    prefix
                };
                let section = section_string(&section_path);
                let ty = common.ty.ty.to_ascii_lowercase();
                let sub = common.ty.subtype.to_ascii_lowercase();
                let content_type = format!("{ty}/{sub}");
                let charset = find_param(&common.ty.params, "charset")
                    .unwrap_or_else(|| "utf-8".to_string());
                let encoding = encoding_name(&other.transfer_encoding);
                let octets = estimated_decoded_size(other.octets, &encoding);
                let disp_ty = common
                    .disposition
                    .as_ref()
                    .map(|d| d.ty.to_ascii_lowercase())
                    .unwrap_or_default();
                let disp_is_attachment = disp_ty == "attachment";
                let disp_name = common
                    .disposition
                    .as_ref()
                    .and_then(|d| find_param(&d.params, "filename"));
                let type_name = find_param(&common.ty.params, "name");
                let content_id = other
                    .id
                    .as_deref()
                    .map(|s| s.trim().trim_matches(['<', '>']).trim().to_string())
                    .filter(|s| !s.is_empty());

                let idx = *attach_counter;
                *attach_counter += 1;
                let raw_name = disp_name
                    .or(type_name)
                    .map(|n| decode_rfc2047_header(&n))
                    .unwrap_or_else(|| format!("attachment_{idx}"));
                let filename = sanitize_windows_filename(&raw_name);
                let is_img = is_image_attachment(&content_type, &filename);
                let is_inline = is_img
                    && ((in_related && (!disp_is_attachment || content_id.is_some()))
                        || (content_id.is_some() && !disp_is_attachment));
                let spec = MimePartSpec {
                    section,
                    section_path,
                    content_type,
                    charset,
                    encoding,
                    octets,
                    content_id: content_id.clone(),
                    filename,
                    is_inline,
                };
                if content_id.is_some() && is_img {
                    out.inline_cids.push(spec.clone());
                }
                out.attachments.push(spec);
            }
            BodyStructure::Message {
                common,
                other,
                envelope,
                ..
            } => {
                let section_path = if prefix.is_empty() {
                    vec![1]
                } else {
                    prefix
                };
                let section = section_string(&section_path);
                let encoding = encoding_name(&other.transfer_encoding);
                let octets = estimated_decoded_size(other.octets, &encoding);
                let disp_name = common
                    .disposition
                    .as_ref()
                    .and_then(|d| find_param(&d.params, "filename"));
                let type_name = find_param(&common.ty.params, "name");
                let idx = *attach_counter;
                *attach_counter += 1;
                let subj_fallback = envelope
                    .subject
                    .as_deref()
                    .and_then(|b| std::str::from_utf8(b).ok())
                    .map(decode_rfc2047_header)
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| format!("{s}.eml"));
                let raw_name = disp_name
                    .or(type_name)
                    .map(|n| decode_rfc2047_header(&n))
                    .or(subj_fallback)
                    .unwrap_or_else(|| format!("message_{idx}.eml"));
                let filename = sanitize_windows_filename(&raw_name);
                out.attachments.push(MimePartSpec {
                    section,
                    section_path,
                    content_type: "message/rfc822".to_string(),
                    charset: "utf-8".to_string(),
                    encoding,
                    octets,
                    content_id: None,
                    filename,
                    is_inline: false,
                });
            }
        }
    }
}

pub fn find_encoding_for_section(bs: &BodyStructure<'_>, target_section: &str) -> Option<String> {
    let parsed = parse_bodystructure(bs);
    if let Some(p) = parsed.text_plain.filter(|p| p.section == target_section) {
        return Some(p.encoding);
    }
    if let Some(p) = parsed.text_html.filter(|p| p.section == target_section) {
        return Some(p.encoding);
    }
    parsed
        .attachments
        .into_iter()
        .chain(parsed.inline_cids)
        .find(|p| p.section == target_section)
        .map(|p| p.encoding)
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_imap::imap_proto::types::{
        BodyContentCommon, BodyContentSinglePart, ContentDisposition, ContentType,
    };
    use std::borrow::Cow;

    #[test]
    fn decodes_base64_and_quoted_printable_bytes() {
        let b64 = b"5Lit\r\n5paH\n";
        assert_eq!(
            String::from_utf8(decode_transfer_encoding(b64, "base64")).unwrap(),
            "中文"
        );
        let qp = b"=E4=B8=AD=\r\n=E6=96=87!";
        assert_eq!(
            String::from_utf8(decode_transfer_encoding(qp, "quoted-printable")).unwrap(),
            "中文!"
        );
        assert_eq!(section_str_to_path("1.2"), Some(SectionPath::Part(vec![1, 2], None)));
    }

    #[test]
    fn parses_nested_multipart_mixed_related_alternative_sections() {
        let text_plain = BodyStructure::Text {
            common: BodyContentCommon {
                ty: ContentType {
                    ty: Cow::Borrowed("TEXT"),
                    subtype: Cow::Borrowed("PLAIN"),
                    params: Some(vec![(Cow::Borrowed("CHARSET"), Cow::Borrowed("utf-8"))]),
                },
                disposition: None,
                language: None,
                location: None,
            },
            other: BodyContentSinglePart {
                id: None,
                md5: None,
                description: None,
                transfer_encoding: ContentEncoding::QuotedPrintable,
                octets: 128,
            },
            lines: 3,
            extension: None,
        };
        let text_html = BodyStructure::Text {
            common: BodyContentCommon {
                ty: ContentType {
                    ty: Cow::Borrowed("TEXT"),
                    subtype: Cow::Borrowed("HTML"),
                    params: Some(vec![(Cow::Borrowed("CHARSET"), Cow::Borrowed("utf-8"))]),
                },
                disposition: None,
                language: None,
                location: None,
            },
            other: BodyContentSinglePart {
                id: None,
                md5: None,
                description: None,
                transfer_encoding: ContentEncoding::Base64,
                octets: 400,
            },
            lines: 10,
            extension: None,
        };
        let inline_png = BodyStructure::Basic {
            common: BodyContentCommon {
                ty: ContentType {
                    ty: Cow::Borrowed("IMAGE"),
                    subtype: Cow::Borrowed("PNG"),
                    params: Some(vec![(Cow::Borrowed("NAME"), Cow::Borrowed("logo.png"))]),
                },
                disposition: Some(ContentDisposition {
                    ty: Cow::Borrowed("INLINE"),
                    params: Some(vec![(Cow::Borrowed("FILENAME"), Cow::Borrowed("logo.png"))]),
                }),
                language: None,
                location: None,
            },
            other: BodyContentSinglePart {
                id: Some(Cow::Borrowed("<logo@cid>")),
                md5: None,
                description: None,
                transfer_encoding: ContentEncoding::Base64,
                octets: 800,
            },
            extension: None,
        };
        let pdf_att = BodyStructure::Basic {
            common: BodyContentCommon {
                ty: ContentType {
                    ty: Cow::Borrowed("APPLICATION"),
                    subtype: Cow::Borrowed("PDF"),
                    params: None,
                },
                disposition: Some(ContentDisposition {
                    ty: Cow::Borrowed("ATTACHMENT"),
                    params: Some(vec![(
                        Cow::Borrowed("FILENAME"),
                        Cow::Borrowed("=?UTF-8?B?5oql5Lu3LnBkZg==?="),
                    )]),
                }),
                language: None,
                location: None,
            },
            other: BodyContentSinglePart {
                id: None,
                md5: None,
                description: None,
                transfer_encoding: ContentEncoding::Base64,
                octets: 4000,
            },
            extension: None,
        };

        let related = BodyStructure::Multipart {
            common: BodyContentCommon {
                ty: ContentType {
                    ty: Cow::Borrowed("MULTIPART"),
                    subtype: Cow::Borrowed("RELATED"),
                    params: None,
                },
                disposition: None,
                language: None,
                location: None,
            },
            bodies: vec![
                BodyStructure::Multipart {
                    common: BodyContentCommon {
                        ty: ContentType {
                            ty: Cow::Borrowed("MULTIPART"),
                            subtype: Cow::Borrowed("ALTERNATIVE"),
                            params: None,
                        },
                        disposition: None,
                        language: None,
                        location: None,
                    },
                    bodies: vec![text_plain, text_html],
                    extension: None,
                },
                inline_png,
            ],
            extension: None,
        };
        let root = BodyStructure::Multipart {
            common: BodyContentCommon {
                ty: ContentType {
                    ty: Cow::Borrowed("MULTIPART"),
                    subtype: Cow::Borrowed("MIXED"),
                    params: None,
                },
                disposition: None,
                language: None,
                location: None,
            },
            bodies: vec![related, pdf_att],
            extension: None,
        };

        let parsed = parse_bodystructure(&root);
        assert_eq!(parsed.text_plain.as_ref().unwrap().section, "1.1.1");
        assert_eq!(parsed.text_html.as_ref().unwrap().section, "1.1.2");
        assert_eq!(parsed.inline_cids.len(), 1);
        assert_eq!(parsed.inline_cids[0].section, "1.2");
        assert_eq!(parsed.inline_cids[0].content_id.as_deref(), Some("logo@cid"));
        assert_eq!(parsed.attachments.len(), 2);
        assert!(parsed.attachments[0].is_inline);
        assert!(!parsed.attachments[1].is_inline);
        assert_eq!(parsed.attachments[1].section, "2");
        assert_eq!(parsed.attachments[1].filename, "报价.pdf");
        assert_eq!(parsed.attachments[1].octets, 3000);
    }

    #[test]
    fn marks_related_and_cid_images_inline_but_keeps_mixed_image_attachments() {
        let related_no_cid = BodyStructure::Basic {
            common: BodyContentCommon {
                ty: ContentType {
                    ty: Cow::Borrowed("IMAGE"),
                    subtype: Cow::Borrowed("PNG"),
                    params: Some(vec![(Cow::Borrowed("NAME"), Cow::Borrowed("image.png"))]),
                },
                disposition: None,
                language: None,
                location: None,
            },
            other: BodyContentSinglePart {
                id: None,
                md5: None,
                description: None,
                transfer_encoding: ContentEncoding::Base64,
                octets: 500,
            },
            extension: None,
        };
        let related_att_disp_cid = BodyStructure::Basic {
            common: BodyContentCommon {
                ty: ContentType {
                    ty: Cow::Borrowed("IMAGE"),
                    subtype: Cow::Borrowed("PNG"),
                    params: None,
                },
                disposition: Some(ContentDisposition {
                    ty: Cow::Borrowed("ATTACHMENT"),
                    params: Some(vec![(Cow::Borrowed("FILENAME"), Cow::Borrowed("image001.png"))]),
                }),
                language: None,
                location: None,
            },
            other: BodyContentSinglePart {
                id: Some(Cow::Borrowed("<image001.png@01DC>")),
                md5: None,
                description: None,
                transfer_encoding: ContentEncoding::Base64,
                octets: 1200,
            },
            extension: None,
        };
        let mixed_photo = BodyStructure::Basic {
            common: BodyContentCommon {
                ty: ContentType {
                    ty: Cow::Borrowed("IMAGE"),
                    subtype: Cow::Borrowed("JPEG"),
                    params: None,
                },
                disposition: Some(ContentDisposition {
                    ty: Cow::Borrowed("ATTACHMENT"),
                    params: Some(vec![(Cow::Borrowed("FILENAME"), Cow::Borrowed("photo.jpg"))]),
                }),
                language: None,
                location: None,
            },
            other: BodyContentSinglePart {
                id: None,
                md5: None,
                description: None,
                transfer_encoding: ContentEncoding::Base64,
                octets: 8000,
            },
            extension: None,
        };
        let related = BodyStructure::Multipart {
            common: BodyContentCommon {
                ty: ContentType {
                    ty: Cow::Borrowed("MULTIPART"),
                    subtype: Cow::Borrowed("RELATED"),
                    params: None,
                },
                disposition: None,
                language: None,
                location: None,
            },
            bodies: vec![related_no_cid, related_att_disp_cid],
            extension: None,
        };
        let root = BodyStructure::Multipart {
            common: BodyContentCommon {
                ty: ContentType {
                    ty: Cow::Borrowed("MULTIPART"),
                    subtype: Cow::Borrowed("MIXED"),
                    params: None,
                },
                disposition: None,
                language: None,
                location: None,
            },
            bodies: vec![related, mixed_photo],
            extension: None,
        };
        let parsed = parse_bodystructure(&root);
        assert_eq!(parsed.attachments.len(), 3);
        assert!(parsed.attachments[0].is_inline);
        assert!(parsed.attachments[1].is_inline);
        assert!(!parsed.attachments[2].is_inline);
    }

    #[test]
    fn parse_bodystructure_enforces_depth_limit_on_constrained_stack() {
        let mut node = BodyStructure::Text {
            common: BodyContentCommon {
                ty: ContentType {
                    ty: Cow::Borrowed("TEXT"),
                    subtype: Cow::Borrowed("PLAIN"),
                    params: Some(vec![(Cow::Borrowed("CHARSET"), Cow::Borrowed("utf-8"))]),
                },
                disposition: None,
                language: None,
                location: None,
            },
            other: BodyContentSinglePart {
                id: None,
                md5: None,
                description: None,
                transfer_encoding: ContentEncoding::SevenBit,
                octets: 32,
            },
            lines: 1,
            extension: None,
        };
        for _ in 0..40 {
            node = BodyStructure::Multipart {
                common: BodyContentCommon {
                    ty: ContentType {
                        ty: Cow::Borrowed("MULTIPART"),
                        subtype: Cow::Borrowed("MIXED"),
                        params: None,
                    },
                    disposition: None,
                    language: None,
                    location: None,
                },
                bodies: vec![node],
                extension: None,
            };
        }

        let parsed = std::thread::scope(|s| {
            std::thread::Builder::new()
                .name("bs-depth-test".into())
                .stack_size(128 * 1024)
                .spawn_scoped(s, || parse_bodystructure(&node))
                .expect("spawn constrained-stack thread")
                .join()
                .expect("thread must not panic or overflow")
        });
        assert!(
            parsed.depth_limit_exceeded,
            "exceeding MAX_BODYSTRUCTURE_DEPTH must set depth_limit_exceeded: {parsed:?}"
        );
        assert!(
            parsed.text_plain.is_none(),
            "leaf past max nesting depth must not be walked: {parsed:?}"
        );
    }
}
