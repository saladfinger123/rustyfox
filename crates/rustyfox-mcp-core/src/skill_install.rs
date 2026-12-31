//! Declarative multi-agent skill installer, conflict detector, auto-updater, and MCP config
//! snippet builder (C5).
//!
//! Security & privacy invariants:
//! - Agent detection checks ONLY whether directories or executables exist; never reads any
//!   third-party agent configuration, history, or credentials.
//! - Never auto-installs on first launch; only targets explicitly installed by the user and
//!   recorded in `<data_dir>/installed_skills.json` are eligible for silent auto-update.
//! - Never overwrites user-modified `SKILL.md` unless `force = true` is explicitly passed.
//! - Uninstall deletes ONLY the `SKILL.md` file installed by RustyFox (and removes the `rustyfox`
//!   directory only if empty).
//! - Rejects symlinks and Windows NTFS junctions/reparse points on every path component from
//!   `home_dir` down to `SKILL.md` so writes can never escape the target directory.

use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::Write,
    path::{Component, Path, PathBuf},
};

use chrono::Utc;
use rustyfox_storage::eml_store::hex_sha256;
use serde::{Deserialize, Serialize};

use crate::skill::{RUSTYFOX_SKILL_NAME, SKILL_MD_CONTENT, bundled_skill_sha256_hex};

/// Official documentation verification date for all paths and MCP config formats below.
pub const AGENT_DOCS_VERIFIED_DATE: &str = "2026-12-31";

const MANIFEST_FILENAME: &str = "installed_skills.json";

/// Static declarative row for one supported AI agent / coding assistant.
/// Adding a new agent requires adding ONLY one row here (plus a target row if it uses a new dir).
#[derive(Debug, Clone, Copy)]
pub struct AgentCatalogEntry {
    pub id: &'static str,
    pub display_name: &'static str,
    /// References `SkillTargetSpec::id`; multiple agents reading the same directory share one target
    /// so `rustyfox/SKILL.md` is installed once and never double-loaded.
    pub target_id: &'static str,
    /// Relative directories under `home_dir` whose existence indicates the agent is present.
    /// Must be agent-specific (never shared directories like `.agents` or bare `.gemini`).
    pub detect_home_dirs: &'static [&'static str],
    /// Relative files under `home_dir` whose existence indicates the agent is present
    /// (checked with `symlink_metadata` only; file contents are NEVER read).
    pub detect_home_files: &'static [&'static str],
    /// Relative directories under `%APPDATA%` whose existence indicates the agent is present.
    pub detect_appdata_dirs: &'static [&'static str],
    /// Executable basenames checked on `PATH` (existence only; never executed).
    pub detect_path_bins: &'static [&'static str],
    /// Official documentation / source URL verifying the user-level skill directory.
    pub skill_doc_url: &'static str,
    /// Date (`YYYY-MM-DD`) when `skill_doc_url` was verified.
    pub verified_date: &'static str,
}

/// Static declarative row for one unique user-level skill installation directory.
#[derive(Debug, Clone, Copy)]
pub struct SkillTargetSpec {
    pub id: &'static str,
    pub title_en: &'static str,
    pub title_zh: &'static str,
    /// Path segments under `home_dir` pointing to the parent `skills` directory
    /// (RustyFox installs into `<home_dir>/<rel_segments...>/rustyfox/SKILL.md`).
    pub rel_segments: &'static [&'static str],
    /// Human-readable display path (e.g. `~/.agents/skills/rustyfox/`).
    pub display_dir: &'static str,
    /// Primary official documentation URL for this directory.
    pub doc_url: &'static str,
    pub verified_date: &'static str,
}

/// Deduplicated user-level skill directories with verified official documentation.
pub const SKILL_TARGETS: &[SkillTargetSpec] = &[
    SkillTargetSpec {
        id: "shared_agents",
        title_en: "Shared Agent Skills Standard",
        title_zh: "通用 Agent Skills 标准目录",
        rel_segments: &[".agents", "skills"],
        display_dir: "~/.agents/skills/rustyfox/",
        doc_url: "https://developers.openai.com/codex/skills",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
    SkillTargetSpec {
        id: "claude_code",
        title_en: "Claude Code",
        title_zh: "Claude Code",
        rel_segments: &[".claude", "skills"],
        display_dir: "~/.claude/skills/rustyfox/",
        doc_url: "https://code.claude.com/docs/en/skills",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
    SkillTargetSpec {
        id: "antigravity",
        title_en: "Google Antigravity",
        title_zh: "Google Antigravity",
        rel_segments: &[".gemini", "config", "skills"],
        display_dir: "~/.gemini/config/skills/rustyfox/",
        doc_url: "https://antigravity.google/docs/skills",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
    SkillTargetSpec {
        id: "windsurf",
        title_en: "Windsurf (Cascade)",
        title_zh: "Windsurf (Cascade)",
        rel_segments: &[".codeium", "windsurf", "skills"],
        display_dir: "~/.codeium/windsurf/skills/rustyfox/",
        doc_url: "https://docs.windsurf.com/windsurf/cascade/skills",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
];

    /// Declarative catalog of supported agents mapped to their deduplicated skill directories.
/// Every entry has an official documentation / repository source verified on `2026-12-31`.
///
/// Cross-directory loading audit (verified 2026-12-31):
/// - VS Code / GitHub Copilot (Local sessions): reads `~/.claude/skills/` AND `~/.agents/skills/`
///   (`https://code.visualstudio.com/docs/agents/reference/agent-skills-reference`). Official docs
///   state that if another supported location contains a skill with the same name, both appear on
///   the Skills page.
/// - Cursor: reads `~/.agents/skills/` AND `~/.claude/skills/` for compatibility
///   (`https://cursor.com/docs/context/skills`). Same-name cross-directory deduplication/precedence
///   is not documented in official docs (unverified).
/// - OpenCode: reads `~/.claude/skills/` AND `~/.agents/skills/` (`https://opencode.ai/docs/skills/`).
///   Deduplicates by skill ID; higher precedence wins (`~/.agents/skills/` overrides `~/.claude/skills/`).
/// - Goose: reads `~/.agents/skills/` AND `~/.claude/skills/` (`crates/goose/src/skills/mod.rs`).
///   Deduplicates by `skill.name` (`seen.insert`, first-found wins: `~/.agents/skills/` before `~/.claude/skills/`).
/// - Claude Code: reads `~/.claude/skills/` only (`https://code.claude.com/docs/en/skills`).
/// - Codex: reads `~/.agents/skills/` only (`https://developers.openai.com/codex/skills`).
/// - Gemini CLI: reads `~/.agents/skills/` and `~/.gemini/skills/` (`~/.agents/skills/` wins within user tier);
///   does not list `~/.claude/skills/` (`https://geminicli.com/docs/cli/skills/`).
/// - Google Antigravity: global discovery is `~/.gemini/config/skills/` only (`agy-customizations`).
/// - Pi: reads `~/.pi/agent/skills/` and `~/.agents/skills/`; collisions keep first discovered + warning;
///   does not list `~/.claude/skills/` (`packages/coding-agent/docs/skills.md`).
/// - Windsurf: newer Windsurf/Devin docs (`https://docs.windsurf.com/windsurf/cascade/skills` ->
///   `https://docs.devin.ai/desktop/devin-local/customizations`) state `~/.agents/skills/` is also read;
///   legacy Windsurf Cascade uses `~/.codeium/windsurf/skills/`. Cross-dir collision behavior is unverified.
pub const AGENT_CATALOG: &[AgentCatalogEntry] = &[
    AgentCatalogEntry {
        id: "claude_code",
        display_name: "Claude Code",
        target_id: "claude_code",
        detect_home_dirs: &[".claude"],
        detect_home_files: &[],
        detect_appdata_dirs: &[],
        detect_path_bins: &["claude"],
        skill_doc_url: "https://code.claude.com/docs/en/skills",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
    AgentCatalogEntry {
        id: "antigravity",
        display_name: "Antigravity",
        target_id: "antigravity",
        detect_home_dirs: &[".gemini/config", ".gemini/antigravity"],
        detect_home_files: &[],
        detect_appdata_dirs: &[],
        detect_path_bins: &["agy", "antigravity"],
        skill_doc_url: "https://antigravity.google/docs/skills",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
    AgentCatalogEntry {
        id: "codex",
        display_name: "Codex",
        target_id: "shared_agents",
        // Strictly Codex-specific markers only (never shared `.agents`, which caused false positives).
        detect_home_dirs: &[".codex"],
        detect_home_files: &[],
        detect_appdata_dirs: &[],
        detect_path_bins: &["codex"],
        skill_doc_url: "https://developers.openai.com/codex/skills",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
    AgentCatalogEntry {
        id: "gemini_cli",
        display_name: "Gemini CLI",
        target_id: "shared_agents",
        // Avoid bare `~/.gemini` because Google Antigravity also creates `~/.gemini/config/`.
        detect_home_dirs: &[".gemini/skills"],
        detect_home_files: &[".gemini/settings.json", ".gemini/GEMINI.md"],
        detect_appdata_dirs: &[],
        detect_path_bins: &["gemini"],
        skill_doc_url: "https://geminicli.com/docs/cli/skills/",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
    AgentCatalogEntry {
        id: "cursor",
        display_name: "Cursor",
        target_id: "shared_agents",
        detect_home_dirs: &[".cursor"],
        detect_home_files: &[],
        detect_appdata_dirs: &["Cursor"],
        detect_path_bins: &["cursor"],
        skill_doc_url: "https://cursor.com/docs/context/skills",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
    AgentCatalogEntry {
        id: "github_copilot",
        display_name: "GitHub Copilot / VS Code",
        target_id: "shared_agents",
        detect_home_dirs: &[".copilot", ".vscode"],
        detect_home_files: &[],
        detect_appdata_dirs: &["Code"],
        detect_path_bins: &["code"],
        skill_doc_url: "https://code.visualstudio.com/docs/agents/reference/agent-skills-reference",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
    AgentCatalogEntry {
        id: "opencode",
        display_name: "OpenCode",
        target_id: "shared_agents",
        detect_home_dirs: &[".config/opencode"],
        detect_home_files: &[],
        detect_appdata_dirs: &[],
        detect_path_bins: &["opencode"],
        skill_doc_url: "https://opencode.ai/docs/skills/",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
    AgentCatalogEntry {
        id: "goose",
        display_name: "Goose",
        target_id: "shared_agents",
        detect_home_dirs: &[".config/goose"],
        detect_home_files: &[],
        detect_appdata_dirs: &["Block/goose"],
        detect_path_bins: &["goose"],
        skill_doc_url: "https://github.com/block/goose/blob/main/documentation/docs/guides/context-engineering/using-skills.md",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
    AgentCatalogEntry {
        id: "pi",
        display_name: "Pi",
        target_id: "shared_agents",
        // Tighten to `~/.pi/agent` (Pi's documented config root) rather than bare `~/.pi`.
        detect_home_dirs: &[".pi/agent"],
        detect_home_files: &[],
        detect_appdata_dirs: &[],
        detect_path_bins: &["pi"],
        skill_doc_url: "https://github.com/badlogic/pi-mono/blob/main/packages/coding-agent/docs/skills.md",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
    AgentCatalogEntry {
        id: "windsurf",
        display_name: "Windsurf",
        target_id: "windsurf",
        detect_home_dirs: &[".codeium/windsurf"],
        detect_home_files: &[],
        detect_appdata_dirs: &["Windsurf"],
        detect_path_bins: &["windsurf"],
        skill_doc_url: "https://docs.windsurf.com/windsurf/cascade/skills",
        verified_date: AGENT_DOCS_VERIFIED_DATE,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum SkillInstallState {
    NotInstalled,
    UpToDate,
    UpdateAvailable,
    UserModified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SkillTargetStatus {
    pub target_id: String,
    pub title_en: String,
    pub title_zh: String,
    pub display_dir: String,
    pub resolved_path: String,
    pub doc_url: String,
    pub verified_date: String,
    pub detected: bool,
    pub detected_agents: Vec<String>,
    pub covered_agents: Vec<String>,
    pub state: SkillInstallState,
    pub installed_version: Option<String>,
    pub bundled_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct McpClientConfigSnippet {
    pub id: String,
    pub label_en: String,
    pub label_zh: String,
    pub target_file: String,
    pub target_file_zh: String,
    pub format: String,
    pub snippet: String,
    pub doc_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SkillInstallOutcome {
    pub target_id: String,
    pub installed_path: String,
    pub state: SkillInstallState,
    pub skipped_conflict: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct InstalledSkillManifest {
    #[serde(default)]
    targets: HashMap<String, InstalledSkillRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct InstalledSkillRecord {
    installed_version: String,
    installed_sha256: String,
    installed_at: i64,
}

#[derive(Debug, Clone, Default)]
pub struct DetectionEnv {
    pub home_dir: PathBuf,
    pub appdata_dir: Option<PathBuf>,
    pub path_var: Option<String>,
}

impl DetectionEnv {
    pub fn from_system() -> Option<Self> {
        let home_dir = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())?;
        let appdata_dir = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty());
        let path_var = std::env::var("PATH").ok();
        Some(Self {
            home_dir,
            appdata_dir,
            path_var,
        })
    }
}

fn manifest_path(data_dir: &Path) -> PathBuf {
    data_dir.join(MANIFEST_FILENAME)
}

fn load_manifest(data_dir: &Path) -> InstalledSkillManifest {
    let path = manifest_path(data_dir);
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_manifest(data_dir: &Path, manifest: &InstalledSkillManifest) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let path = manifest_path(data_dir);
    let tmp = data_dir.join(format!(
        ".{MANIFEST_FILENAME}.{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));
    let text = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    let write_res = (|| -> std::io::Result<()> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    if let Err(e) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}

fn is_symlink_or_reparse(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

/// Validate that NO existing path component under `base_root` along `rel_segments` is a symlink
/// or Windows NTFS junction/reparse point.
fn ensure_no_symlink_or_junction(base_root: &Path, rel_segments: &[&str]) -> Result<PathBuf, String> {
    let base_meta = std::fs::symlink_metadata(base_root)
        .map_err(|e| format!("Base directory not accessible ({}): {e}", base_root.display()))?;
    if is_symlink_or_reparse(&base_meta) || !base_meta.is_dir() {
        return Err(format!(
            "Refusing to operate under symlink/junction or non-directory base: {}",
            base_root.display()
        ));
    }

    let mut cur = base_root.to_path_buf();
    for seg in rel_segments {
        if seg.is_empty()
            || *seg == "."
            || *seg == ".."
            || seg.contains(['/', '\\', ':', '\0'])
        {
            return Err(format!("Unsafe skill path segment: {seg:?}"));
        }
        cur.push(seg);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) {
                    return Err(format!(
                        "Refusing to traverse symlink or NTFS junction at {}",
                        cur.display()
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Failed to inspect {}: {e}", cur.display())),
        }
    }
    Ok(cur)
}

fn verify_contained_after_create(base_root: &Path, target_dir: &Path) -> Result<(), String> {
    let canon_base = std::fs::canonicalize(base_root)
        .map_err(|e| format!("Failed to canonicalize base {}: {e}", base_root.display()))?;
    let canon_target = std::fs::canonicalize(target_dir)
        .map_err(|e| format!("Failed to canonicalize target {}: {e}", target_dir.display()))?;
    if !canon_target.starts_with(&canon_base) {
        return Err(format!(
            "Refusing to write outside target base: {} escapes {}",
            canon_target.display(),
            canon_base.display()
        ));
    }
    Ok(())
}

fn write_skill_md_safely(base_root: &Path, dir_segments: &[&str]) -> Result<PathBuf, String> {
    let skill_dir = ensure_no_symlink_or_junction(base_root, dir_segments)?;
    std::fs::create_dir_all(&skill_dir)
        .map_err(|e| format!("Failed to create {}: {e}", skill_dir.display()))?;
    // Re-check every component after creation to eliminate race / pre-existing junction escapes.
    let mut file_segments = dir_segments.to_vec();
    file_segments.push("SKILL.md");
    let skill_file = ensure_no_symlink_or_junction(base_root, &file_segments)?;
    verify_contained_after_create(base_root, &skill_dir)?;

    if let Ok(meta) = std::fs::symlink_metadata(&skill_file)
        && !meta.is_file()
    {
        return Err(format!(
            "Refusing to overwrite non-file entry at {}",
            skill_file.display()
        ));
    }

    let tmp_path = skill_dir.join(format!(".SKILL.md.{}.tmp", uuid::Uuid::new_v4().simple()));
    let write_res = (|| -> std::io::Result<()> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp_path)?;
        f.write_all(SKILL_MD_CONTENT.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Failed writing temp skill file: {e}"));
    }
    if let Err(e) = std::fs::rename(&tmp_path, &skill_file) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Failed placing {}: {e}", skill_file.display()));
    }
    Ok(skill_file)
}

fn target_spec(target_id: &str) -> Result<&'static SkillTargetSpec, String> {
    SKILL_TARGETS
        .iter()
        .find(|t| t.id == target_id)
        .ok_or_else(|| format!("Unknown skill target: {target_id}"))
}

fn target_skill_dir_segments(spec: &SkillTargetSpec) -> Vec<&'static str> {
    let mut segs = spec.rel_segments.to_vec();
    segs.push(RUSTYFOX_SKILL_NAME);
    segs
}

fn target_skill_file_path(home_dir: &Path, spec: &SkillTargetSpec) -> PathBuf {
    let mut p = home_dir.to_path_buf();
    for seg in spec.rel_segments {
        p.push(seg);
    }
    p.push(RUSTYFOX_SKILL_NAME);
    p.push("SKILL.md");
    p
}

fn path_has_executable(path_var: Option<&str>, bin: &str) -> bool {
    let Some(raw_path) = path_var.filter(|s| !s.trim().is_empty()) else {
        return false;
    };
    let candidates: Vec<String> = if cfg!(target_os = "windows") {
        vec![
            format!("{bin}.exe"),
            format!("{bin}.cmd"),
            format!("{bin}.bat"),
            bin.to_string(),
        ]
    } else {
        vec![bin.to_string()]
    };
    for dir in std::env::split_paths(raw_path) {
        for cand in &candidates {
            if std::fs::symlink_metadata(dir.join(cand))
                .map(|m| m.is_file())
                .unwrap_or(false)
            {
                return true;
            }
        }
    }
    false
}

fn is_agent_detected(entry: &AgentCatalogEntry, env: &DetectionEnv) -> bool {
    for rel in entry.detect_home_dirs {
        let mut p = env.home_dir.clone();
        for seg in rel.split('/') {
            p.push(seg);
        }
        if std::fs::symlink_metadata(&p)
            .map(|m| m.is_dir())
            .unwrap_or(false)
        {
            return true;
        }
    }
    for rel in entry.detect_home_files {
        let mut p = env.home_dir.clone();
        for seg in rel.split('/') {
            p.push(seg);
        }
        if std::fs::symlink_metadata(&p)
            .map(|m| m.is_file())
            .unwrap_or(false)
        {
            return true;
        }
    }
    if let Some(ref appdata) = env.appdata_dir {
        for rel in entry.detect_appdata_dirs {
            let mut p = appdata.clone();
            for seg in rel.split('/') {
                p.push(seg);
            }
            if std::fs::symlink_metadata(&p)
                .map(|m| m.is_dir())
                .unwrap_or(false)
            {
                return true;
            }
        }
    }
    for bin in entry.detect_path_bins {
        if path_has_executable(env.path_var.as_deref(), bin) {
            return true;
        }
    }
    false
}

fn compute_target_state(
    skill_file: &Path,
    record: Option<&InstalledSkillRecord>,
    bundled_sha: &str,
) -> SkillInstallState {
    let Ok(meta) = std::fs::symlink_metadata(skill_file) else {
        return SkillInstallState::NotInstalled;
    };
    if is_symlink_or_reparse(&meta) || !meta.is_file() {
        return SkillInstallState::UserModified;
    }
    let Ok(bytes) = std::fs::read(skill_file) else {
        return SkillInstallState::UserModified;
    };
    let disk_sha = hex_sha256(&bytes);
    if disk_sha == bundled_sha {
        return SkillInstallState::UpToDate;
    }
    if let Some(rec) = record
        && rec.installed_sha256 == disk_sha
    {
        return SkillInstallState::UpdateAvailable;
    }
    SkillInstallState::UserModified
}

/// Inspect all deduplicated skill targets read-only; detected targets sort first.
pub fn list_skill_targets(data_dir: &Path, env: &DetectionEnv) -> Vec<SkillTargetStatus> {
    let manifest = load_manifest(data_dir);
    let bundled_sha = bundled_skill_sha256_hex();
    let bundled_ver = env!("CARGO_PKG_VERSION").to_string();

    let mut out: Vec<SkillTargetStatus> = SKILL_TARGETS
        .iter()
        .map(|spec| {
            let agents: Vec<&AgentCatalogEntry> = AGENT_CATALOG
                .iter()
                .filter(|a| a.target_id == spec.id)
                .collect();
            let covered_agents: Vec<String> = agents
                .iter()
                .map(|a| a.display_name.to_string())
                .collect();
            let detected_agents: Vec<String> = agents
                .iter()
                .filter(|a| is_agent_detected(a, env))
                .map(|a| a.display_name.to_string())
                .collect();
            let skill_file = target_skill_file_path(&env.home_dir, spec);
            let record = manifest.targets.get(spec.id);
            let state = compute_target_state(&skill_file, record, &bundled_sha);
            let detected = !detected_agents.is_empty() || state != SkillInstallState::NotInstalled;

            SkillTargetStatus {
                target_id: spec.id.to_string(),
                title_en: spec.title_en.to_string(),
                title_zh: spec.title_zh.to_string(),
                display_dir: spec.display_dir.to_string(),
                resolved_path: skill_file.parent().unwrap_or(&skill_file).to_string_lossy().to_string(),
                doc_url: spec.doc_url.to_string(),
                verified_date: spec.verified_date.to_string(),
                detected,
                detected_agents,
                covered_agents,
                state,
                installed_version: record.map(|r| r.installed_version.clone()),
                bundled_version: bundled_ver.clone(),
            }
        })
        .collect();

    // Sort detected targets first while preserving stable catalog order within each group.
    out.sort_by_key(|item| !item.detected);
    out
}

/// Install or update RustyFox's bundled `SKILL.md` into one or more chosen target IDs.
/// If a target has been manually modified by the user and `force == false`, skips that target
/// with `skipped_conflict = true` without overwriting user edits.
pub fn install_skill_targets(
    data_dir: &Path,
    home_dir: &Path,
    target_ids: &[String],
    force: bool,
) -> Result<Vec<SkillInstallOutcome>, String> {
    if target_ids.is_empty() {
        return Err("Select at least one target to install".to_string());
    }
    let mut manifest = load_manifest(data_dir);
    let bundled_sha = bundled_skill_sha256_hex();
    let bundled_ver = env!("CARGO_PKG_VERSION").to_string();
    let mut outcomes = Vec::with_capacity(target_ids.len());

    for tid in target_ids {
        let spec = target_spec(tid)?;
        let skill_file = target_skill_file_path(home_dir, spec);
        let cur_state = compute_target_state(&skill_file, manifest.targets.get(spec.id), &bundled_sha);

        if cur_state == SkillInstallState::UserModified && !force {
            outcomes.push(SkillInstallOutcome {
                target_id: spec.id.to_string(),
                installed_path: skill_file.to_string_lossy().to_string(),
                state: SkillInstallState::UserModified,
                skipped_conflict: true,
            });
            continue;
        }

        let dir_segs = target_skill_dir_segments(spec);
        let written = write_skill_md_safely(home_dir, &dir_segs)?;
        manifest.targets.insert(
            spec.id.to_string(),
            InstalledSkillRecord {
                installed_version: bundled_ver.clone(),
                installed_sha256: bundled_sha.clone(),
                installed_at: Utc::now().timestamp(),
            },
        );
        outcomes.push(SkillInstallOutcome {
            target_id: spec.id.to_string(),
            installed_path: written.to_string_lossy().to_string(),
            state: SkillInstallState::UpToDate,
            skipped_conflict: false,
        });
    }

    save_manifest(data_dir, &manifest)?;
    Ok(outcomes)
}

/// Automatically update ONLY previously-installed targets whose on-disk `SKILL.md` is unmodified
/// by the user. Safe to invoke on desktop startup; never installs new targets and never overwrites
/// user-modified files.
pub fn auto_update_installed_skills(data_dir: &Path, home_dir: &Path) -> Vec<String> {
    let mut manifest = load_manifest(data_dir);
    if manifest.targets.is_empty() {
        return Vec::new();
    }
    let bundled_sha = bundled_skill_sha256_hex();
    let bundled_ver = env!("CARGO_PKG_VERSION").to_string();
    let mut updated_ids = Vec::new();
    let mut changed = false;

    let tracked_ids: Vec<String> = manifest.targets.keys().cloned().collect();
    for tid in tracked_ids {
        let Ok(spec) = target_spec(&tid) else {
            continue;
        };
        let skill_file = target_skill_file_path(home_dir, spec);
        let state = compute_target_state(&skill_file, manifest.targets.get(spec.id), &bundled_sha);
        if state == SkillInstallState::UpdateAvailable {
            let dir_segs = target_skill_dir_segments(spec);
            if write_skill_md_safely(home_dir, &dir_segs).is_ok() {
                manifest.targets.insert(
                    spec.id.to_string(),
                    InstalledSkillRecord {
                        installed_version: bundled_ver.clone(),
                        installed_sha256: bundled_sha.clone(),
                        installed_at: Utc::now().timestamp(),
                    },
                );
                updated_ids.push(spec.id.to_string());
                changed = true;
            }
        }
    }

    if changed {
        let _ = save_manifest(data_dir, &manifest);
    }
    updated_ids
}

/// Uninstall ONLY RustyFox's own `SKILL.md` from `target_id` (removes the enclosing `rustyfox`
/// folder only if it is now empty; never touches sibling files or unrelated folders).
pub fn uninstall_skill_target(
    data_dir: &Path,
    home_dir: &Path,
    target_id: &str,
) -> Result<bool, String> {
    let spec = target_spec(target_id)?;
    let mut file_segs = target_skill_dir_segments(spec);
    file_segs.push("SKILL.md");
    let skill_file = ensure_no_symlink_or_junction(home_dir, &file_segs)?;

    let removed = match std::fs::symlink_metadata(&skill_file) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.is_file() {
                return Err(format!(
                    "Refusing to delete symlink or non-file at {}",
                    skill_file.display()
                ));
            }
            if let Some(parent) = skill_file.parent() {
                verify_contained_after_create(home_dir, parent)?;
            }
            std::fs::remove_file(&skill_file).map_err(|e| e.to_string())?;
            if let Some(parent) = skill_file.parent() {
                // `remove_dir` succeeds ONLY if the directory is completely empty, preserving any
                // user-added files inside `rustyfox/`.
                let _ = std::fs::remove_dir(parent);
            }
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e.to_string()),
    };

    let mut manifest = load_manifest(data_dir);
    if manifest.targets.remove(spec.id).is_some() {
        save_manifest(data_dir, &manifest)?;
    }
    Ok(removed)
}

/// Export `rustyfox/SKILL.md` into an arbitrary user-chosen folder for agents not in the built-in
/// catalog. Checks symlink/junction safety and refuses to overwrite modified files unless `force`.
pub fn export_skill_to_folder(dest_parent: &Path, force: bool) -> Result<PathBuf, String> {
    if dest_parent.as_os_str().is_empty()
        || dest_parent
            .components()
            .any(|c| matches!(c, Component::ParentDir))
    {
        return Err("Export directory must be a valid resolved path without `..`".to_string());
    }
    let dir_meta = std::fs::symlink_metadata(dest_parent)
        .map_err(|e| format!("Export folder not accessible ({}): {e}", dest_parent.display()))?;
    if is_symlink_or_reparse(&dir_meta) || !dir_meta.is_dir() {
        return Err(format!(
            "Refusing to export into symlink/junction or non-directory: {}",
            dest_parent.display()
        ));
    }

    let existing_file = dest_parent.join(RUSTYFOX_SKILL_NAME).join("SKILL.md");
    if let Ok(meta) = std::fs::symlink_metadata(&existing_file) {
        if is_symlink_or_reparse(&meta) || !meta.is_file() {
            return Err(format!(
                "Refusing to overwrite symlink or non-file at {}",
                existing_file.display()
            ));
        }
        if !force {
            let disk_sha = std::fs::read(&existing_file)
                .map(|b| hex_sha256(&b))
                .unwrap_or_default();
            if disk_sha != bundled_skill_sha256_hex() {
                return Err(format!(
                    "Existing modified SKILL.md found at {}; choose another folder or confirm overwrite.",
                    existing_file.display()
                ));
            }
        }
    }

    write_skill_md_safely(dest_parent, &[RUSTYFOX_SKILL_NAME])
}

/// Build copy-only MCP client configuration snippets for mainstream agents (never auto-edits
/// external agent configuration files). Every client is listed individually with its own official
/// configuration file path verified on `2026-12-31` (unverified legacy paths point to client docs).
pub fn build_mcp_client_config_snippets(mcp_command: &str) -> Vec<McpClientConfigSnippet> {
    let std_json = serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "rustyfox": {
                "command": mcp_command,
                "args": []
            }
        }
    }))
    .unwrap_or_default();

    let copilot_json = serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "rustyfox": {
                "type": "stdio",
                "command": mcp_command,
                "args": [],
                "tools": ["*"]
            }
        }
    }))
    .unwrap_or_default();

    let escaped_toml = mcp_command.replace('\\', "\\\\").replace('"', "\\\"");
    let codex_toml = format!(
        "[mcp_servers.rustyfox]\ncommand = \"{escaped_toml}\"\nargs = []\n"
    );

    let opencode_json = serde_json::to_string_pretty(&serde_json::json!({
        "mcp": {
            "servers": {
                "rustyfox": {
                    "type": "local",
                    "command": [mcp_command]
                }
            }
        }
    }))
    .unwrap_or_default();

    let escaped_yaml = mcp_command.replace('\\', "\\\\").replace('"', "\\\"");
    let goose_yaml = format!(
        "extensions:\n  rustyfox:\n    name: RustyFox\n    enabled: true\n    type: stdio\n    cmd: \"{escaped_yaml}\"\n    args: []\n"
    );

    vec![
        McpClientConfigSnippet {
            id: "claude_code".into(),
            label_en: "Claude Code".into(),
            label_zh: "Claude Code".into(),
            target_file: "~/.claude.json (project: .mcp.json)".into(),
            target_file_zh: "~/.claude.json（项目级：.mcp.json）".into(),
            format: "json".into(),
            snippet: std_json.clone(),
            doc_url: "https://code.claude.com/docs/en/mcp".into(),
        },
        McpClientConfigSnippet {
            id: "cursor".into(),
            label_en: "Cursor".into(),
            label_zh: "Cursor".into(),
            target_file: "~/.cursor/mcp.json (project: .cursor/mcp.json)".into(),
            target_file_zh: "~/.cursor/mcp.json（项目级：.cursor/mcp.json）".into(),
            format: "json".into(),
            snippet: std_json.clone(),
            doc_url: "https://cursor.com/docs/context/mcp".into(),
        },
        McpClientConfigSnippet {
            id: "gemini_cli".into(),
            label_en: "Gemini CLI".into(),
            label_zh: "Gemini CLI".into(),
            target_file: "~/.gemini/settings.json (project: .gemini/settings.json)".into(),
            target_file_zh: "~/.gemini/settings.json（项目级：.gemini/settings.json）".into(),
            format: "json".into(),
            snippet: std_json.clone(),
            doc_url: "https://geminicli.com/docs/tools/mcp-server/".into(),
        },
        McpClientConfigSnippet {
            id: "antigravity".into(),
            label_en: "Google Antigravity".into(),
            label_zh: "Google Antigravity".into(),
            target_file: "~/.gemini/config/mcp_config.json".into(),
            target_file_zh: "~/.gemini/config/mcp_config.json".into(),
            format: "json".into(),
            snippet: std_json.clone(),
            doc_url: "https://antigravity.google/docs/mcp".into(),
        },
        McpClientConfigSnippet {
            id: "windsurf".into(),
            label_en: "Windsurf / Devin".into(),
            label_zh: "Windsurf / Devin".into(),
            target_file: "~/.config/devin/mcp_config.json (older Windsurf Cascade: see client documentation)".into(),
            target_file_zh: "~/.config/devin/mcp_config.json（旧版 Windsurf Cascade 请见该客户端文档）".into(),
            format: "json".into(),
            snippet: std_json,
            doc_url: "https://docs.windsurf.com/windsurf/cascade/mcp".into(),
        },
        McpClientConfigSnippet {
            id: "vscode_copilot".into(),
            label_en: "VS Code / GitHub Copilot".into(),
            label_zh: "VS Code / GitHub Copilot".into(),
            target_file: "~/.copilot/mcp-config.json (workspace: .mcp.json; legacy Local harness: .vscode/mcp.json)".into(),
            target_file_zh: "~/.copilot/mcp-config.json（工作区：.mcp.json；旧版 Local 模式：.vscode/mcp.json）".into(),
            format: "json".into(),
            snippet: copilot_json,
            doc_url: "https://code.visualstudio.com/docs/agents/reference/mcp-configuration".into(),
        },
        McpClientConfigSnippet {
            id: "codex".into(),
            label_en: "OpenAI Codex".into(),
            label_zh: "OpenAI Codex".into(),
            target_file: "~/.codex/config.toml (project: .codex/config.toml)".into(),
            target_file_zh: "~/.codex/config.toml（项目级：.codex/config.toml）".into(),
            format: "toml".into(),
            snippet: codex_toml,
            doc_url: "https://developers.openai.com/codex/mcp".into(),
        },
        McpClientConfigSnippet {
            id: "opencode".into(),
            label_en: "OpenCode".into(),
            label_zh: "OpenCode".into(),
            target_file: "~/.config/opencode/opencode.json (or opencode.jsonc)".into(),
            target_file_zh: "~/.config/opencode/opencode.json（或 opencode.jsonc）".into(),
            format: "json".into(),
            snippet: opencode_json,
            doc_url: "https://opencode.ai/docs/mcp-servers/".into(),
        },
        McpClientConfigSnippet {
            id: "goose".into(),
            label_en: "Goose".into(),
            label_zh: "Goose".into(),
            target_file: "%APPDATA%\\Block\\goose\\config\\config.yaml (macOS/Linux: ~/.config/goose/config.yaml)".into(),
            target_file_zh: "%APPDATA%\\Block\\goose\\config\\config.yaml（macOS/Linux：~/.config/goose/config.yaml）".into(),
            format: "yaml".into(),
            snippet: goose_yaml,
            doc_url: "https://github.com/block/goose/blob/main/documentation/docs/guides/config-files.md".into(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rustyfox_skill_inst_{tag}_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn catalog_integrity_and_deduplication_sort_detected_first() {
        // Every agent entry must reference a valid target and carry a verified official URL
        for entry in AGENT_CATALOG {
            assert!(
                SKILL_TARGETS.iter().any(|t| t.id == entry.target_id),
                "agent {} points to unknown target {}",
                entry.id,
                entry.target_id
            );
            assert!(entry.skill_doc_url.starts_with("https://"));
            assert_eq!(entry.verified_date, AGENT_DOCS_VERIFIED_DATE);
        }

        let root = temp_dir("detect");
        let data_dir = root.join("data");
        let home_dir = root.join("home");
        std::fs::create_dir_all(home_dir.join(".claude")).unwrap();

        let env = DetectionEnv {
            home_dir: home_dir.clone(),
            appdata_dir: Some(root.join("appdata")),
            path_var: None,
        };
        let list = list_skill_targets(&data_dir, &env);
        assert_eq!(list.len(), SKILL_TARGETS.len());
        assert_eq!(list[0].target_id, "claude_code", "detected target must sort first");
        assert!(list[0].detected);
        assert_eq!(list[0].state, SkillInstallState::NotInstalled);

        let shared = list.iter().find(|t| t.target_id == "shared_agents").unwrap();
        assert!(shared.covered_agents.contains(&"Codex".to_string()));
        assert!(shared.covered_agents.contains(&"Cursor".to_string()));
        assert!(shared.covered_agents.contains(&"Gemini CLI".to_string()));
        assert!(shared.covered_agents.contains(&"GitHub Copilot / VS Code".to_string()));
        assert!(shared.covered_agents.contains(&"OpenCode".to_string()));
        assert!(shared.covered_agents.contains(&"Goose".to_string()));
        assert!(shared.covered_agents.contains(&"Pi".to_string()));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn install_auto_update_user_modified_conflict_and_safe_uninstall_lifecycle() {
        let root = temp_dir("lifecycle");
        let data_dir = root.join("data");
        let home_dir = root.join("home");
        std::fs::create_dir_all(&home_dir).unwrap();
        let env = DetectionEnv {
            home_dir: home_dir.clone(),
            appdata_dir: None,
            path_var: None,
        };

        // 1. Auto-update on fresh system does NOTHING (never installs without user click)
        let auto_fresh = auto_update_installed_skills(&data_dir, &home_dir);
        assert!(auto_fresh.is_empty());
        assert!(!home_dir.join(".claude").exists());

        // 2. Explicit user install into claude_code + shared_agents
        let res = install_skill_targets(
            &data_dir,
            &home_dir,
            &["claude_code".into(), "shared_agents".into()],
            false,
        )
        .unwrap();
        assert_eq!(res.len(), 2);
        assert!(res.iter().all(|r| r.state == SkillInstallState::UpToDate && !r.skipped_conflict));
        let claude_file = home_dir.join(".claude").join("skills").join("rustyfox").join("SKILL.md");
        assert_eq!(std::fs::read_to_string(&claude_file).unwrap(), SKILL_MD_CONTENT);

        // 3. Simulate app upgrade: old installed version & old hash match on-disk file -> UpdateAvailable -> auto-update updates it!
        let old_content = "---\nname: rustyfox\ndescription: old\nversion: \"0.3.1\"\n---\nold body\n";
        std::fs::write(&claude_file, old_content).unwrap();
        let mut mf = load_manifest(&data_dir);
        mf.targets.get_mut("claude_code").unwrap().installed_sha256 =
            hex_sha256(old_content.as_bytes());
        mf.targets.get_mut("claude_code").unwrap().installed_version = "0.3.1".into();
        save_manifest(&data_dir, &mf).unwrap();

        let before = list_skill_targets(&data_dir, &env);
        let claude_before = before.iter().find(|t| t.target_id == "claude_code").unwrap();
        assert_eq!(claude_before.state, SkillInstallState::UpdateAvailable);

        let auto_updated = auto_update_installed_skills(&data_dir, &home_dir);
        assert_eq!(auto_updated, vec!["claude_code"]);
        assert_eq!(std::fs::read_to_string(&claude_file).unwrap(), SKILL_MD_CONTENT);

        // 4. User manually modifies SKILL.md -> UserModified; auto-update & non-force install MUST NOT overwrite!
        let custom_content = "# My custom notes\n";
        std::fs::write(&claude_file, custom_content).unwrap();
        assert!(auto_update_installed_skills(&data_dir, &home_dir).is_empty());
        assert_eq!(std::fs::read_to_string(&claude_file).unwrap(), custom_content);

        let conflict = install_skill_targets(&data_dir, &home_dir, &["claude_code".into()], false).unwrap();
        assert!(conflict[0].skipped_conflict);
        assert_eq!(conflict[0].state, SkillInstallState::UserModified);
        assert_eq!(std::fs::read_to_string(&claude_file).unwrap(), custom_content);

        // 5. Explicit force=true overwrites after user confirms
        let forced = install_skill_targets(&data_dir, &home_dir, &["claude_code".into()], true).unwrap();
        assert!(!forced[0].skipped_conflict);
        assert_eq!(std::fs::read_to_string(&claude_file).unwrap(), SKILL_MD_CONTENT);

        // 6. Uninstall removes ONLY SKILL.md and preserves any user-added sibling file in rustyfox/
        let user_extra = claude_file.parent().unwrap().join("my_notes.txt");
        std::fs::write(&user_extra, b"keep me").unwrap();
        assert!(uninstall_skill_target(&data_dir, &home_dir, "claude_code").unwrap());
        assert!(!claude_file.exists());
        assert!(user_extra.is_file(), "uninstall must NEVER delete user's own files");

        // 7. Export to custom folder
        let export_dir = root.join("custom_export");
        std::fs::create_dir_all(&export_dir).unwrap();
        let exported = export_skill_to_folder(&export_dir, false).unwrap();
        assert_eq!(std::fs::read_to_string(&exported).unwrap(), SKILL_MD_CONTENT);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn mcp_client_config_snippets_list_each_client_individually_with_verified_paths() {
        let snippets = build_mcp_client_config_snippets("C:\\Program Files\\RustyFox\\rustyfox-mcp.exe");
        let ids: Vec<&str> = snippets.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "claude_code",
                "cursor",
                "gemini_cli",
                "antigravity",
                "windsurf",
                "vscode_copilot",
                "codex",
                "opencode",
                "goose",
            ]
        );
        for s in &snippets {
            assert!(!s.target_file.trim().is_empty(), "empty target_file for {}", s.id);
            assert!(!s.target_file_zh.trim().is_empty(), "empty target_file_zh for {}", s.id);
            assert!(s.doc_url.starts_with("https://"), "missing doc_url for {}", s.id);
            if s.format == "json" {
                let _: serde_json::Value =
                    serde_json::from_str(&s.snippet).expect("valid JSON snippet");
            }
        }
        let claude = snippets.iter().find(|s| s.id == "claude_code").unwrap();
        assert!(claude.target_file.contains("~/.claude.json"));
        let cursor = snippets.iter().find(|s| s.id == "cursor").unwrap();
        assert!(cursor.target_file.contains("~/.cursor/mcp.json"));
        let gemini = snippets.iter().find(|s| s.id == "gemini_cli").unwrap();
        assert!(gemini.target_file.contains("~/.gemini/settings.json"));
        let agy = snippets.iter().find(|s| s.id == "antigravity").unwrap();
        assert!(agy.target_file.contains("~/.gemini/config/mcp_config.json"));
        let windsurf = snippets.iter().find(|s| s.id == "windsurf").unwrap();
        assert!(windsurf.target_file_zh.contains("请见该客户端文档"));
        assert!(windsurf.target_file.contains("see client documentation"));
    }

    #[test]
    fn agent_detection_avoids_shared_directory_false_positives() {
        let root = temp_dir("detect_no_fp");
        let data_dir = root.join("data");
        let home_dir = root.join("home");

        // 1. Having ONLY `~/.agents/skills/` must NOT falsely detect Codex.
        // 2. Having ONLY `~/.gemini/config/` (Antigravity) must NOT falsely detect Gemini CLI.
        // 3. Having ONLY bare `~/.pi/` (without `~/.pi/agent`) must NOT falsely detect Pi.
        std::fs::create_dir_all(home_dir.join(".agents").join("skills")).unwrap();
        std::fs::create_dir_all(home_dir.join(".gemini").join("config")).unwrap();
        std::fs::create_dir_all(home_dir.join(".pi")).unwrap();

        let env = DetectionEnv {
            home_dir: home_dir.clone(),
            appdata_dir: None,
            path_var: None,
        };
        let list = list_skill_targets(&data_dir, &env);
        let shared = list.iter().find(|t| t.target_id == "shared_agents").unwrap();
        assert!(
            !shared.detected && shared.detected_agents.is_empty(),
            "shared ~/.agents, Antigravity ~/.gemini/config, or bare ~/.pi must not falsely detect shared_agents: {:?}",
            shared.detected_agents
        );
        let agy = list.iter().find(|t| t.target_id == "antigravity").unwrap();
        assert!(agy.detected);
        assert_eq!(agy.detected_agents, vec!["Antigravity"]);

        // 4. Adding Codex's own `~/.codex` and Gemini CLI's `~/.gemini/settings.json` + `~/.pi/agent`
        // detects those specific agents without reading file contents.
        std::fs::create_dir_all(home_dir.join(".codex")).unwrap();
        std::fs::write(home_dir.join(".gemini").join("settings.json"), b"").unwrap();
        std::fs::create_dir_all(home_dir.join(".pi").join("agent")).unwrap();

        let list2 = list_skill_targets(&data_dir, &env);
        let shared2 = list2.iter().find(|t| t.target_id == "shared_agents").unwrap();
        assert!(shared2.detected);
        assert!(shared2.detected_agents.contains(&"Codex".to_string()));
        assert!(shared2.detected_agents.contains(&"Gemini CLI".to_string()));
        assert!(shared2.detected_agents.contains(&"Pi".to_string()));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn refuses_to_write_through_ntfs_junction_outside_home() {
        let root = temp_dir("junction");
        let data_dir = root.join("data");
        let home_dir = root.join("home");
        let outside_dir = root.join("outside");
        std::fs::create_dir_all(home_dir.join(".claude")).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let junction_path = home_dir.join(".claude").join("skills");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction_path.to_string_lossy(),
                &outside_dir.to_string_lossy(),
            ])
            .status()
            .expect("mklink /J");
        assert!(status.success(), "mklink /J should create NTFS junction without admin");

        let err = install_skill_targets(&data_dir, &home_dir, &["claude_code".into()], true)
            .expect_err("must refuse writing through NTFS junction");
        assert!(err.contains("symlink") || err.contains("junction"), "err={err}");
        assert!(!outside_dir.join("rustyfox").exists());

        // Remove junction safely before cleaning temp dir
        let _ = std::fs::remove_dir(&junction_path);
        let _ = std::fs::remove_dir_all(&root);
    }
}
