#![forbid(unsafe_code)]

use std::path::PathBuf;

use chrono::Utc;
use clap::{Parser, Subcommand};
use rustyfox_core::{
    eml::{ParseEmlParams, parse_eml_bytes},
    model::{Account, AccountKind, FolderRole, TlsMode},
    presets::lookup_preset_by_email,
};
use rustyfox_proto::{
    smtp::{OutgoingEmail, send_email},
    sync::sync_account_imap,
};
use rustyfox_storage::{
    EmlStore, ImportOptions, SecretStore, StorageStore, WindowsCredentialStore, export_mbox_folder,
    import_eml_dir, import_mbox_path, rebuild_index,
};
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(name = "rustyfox-cli", about = "RustyFox headless CLI & archive/SMTP tool")]
struct Cli {
    /// Data root directory (contains rustyfox.db and Mail/ .eml tree)
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,

    #[command(subcommand)]
    cmd: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Add or update an online IMAP + SMTP account (uses presets when hosts omitted)
    AddAccount {
        #[arg(long)]
        id: String,
        #[arg(long)]
        email: String,
        #[arg(long, default_value = "")]
        display_name: String,
        #[arg(long)]
        imap_host: Option<String>,
        #[arg(long)]
        imap_port: Option<u16>,
        #[arg(long)]
        smtp_host: Option<String>,
        #[arg(long)]
        smtp_port: Option<u16>,
    },
    /// List configured accounts (IMAP + LocalArchive)
    ListAccounts,
    /// Search local SQLite + CJK FTS5 index
    Search {
        query: String,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Stream-import a Thunderbird mbox file or Mail profile directory (.sbd hierarchy preserved)
    ImportMbox {
        source: PathBuf,
        #[arg(long, default_value = "Thunderbird归档")]
        archive_name: String,
        #[arg(long)]
        merge_account: Option<String>,
        #[arg(long, default_value_t = 500)]
        batch_size: usize,
    },
    /// Import standard RFC 5322 .eml files from a folder tree
    ImportEml {
        source: PathBuf,
        #[arg(long, default_value = "EML归档")]
        archive_name: String,
        #[arg(long)]
        merge_account: Option<String>,
        #[arg(long, default_value_t = 500)]
        batch_size: usize,
    },
    /// Export a folder to standard mboxrd format
    ExportMbox {
        #[arg(long)]
        folder_id: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Rebuild SQLite + FTS5 index purely from the SSOT Mail/ .eml directory tree
    RebuildIndex {
        #[arg(long, default_value_t = 500)]
        batch_size: usize,
    },
    /// Send an email via SMTP (honors SMTP_HOST/SMTP_PORT for rust-anything --effects smtp)
    Send {
        #[arg(long)]
        account_id: String,
        #[arg(long)]
        to: Vec<String>,
        #[arg(long)]
        cc: Vec<String>,
        #[arg(long)]
        subject: String,
        #[arg(long)]
        body: String,
        #[arg(long)]
        html: Option<String>,
        /// Optional password override for headless test runs (default: Windows Credential Manager)
        #[arg(long)]
        password: Option<String>,
    },
    /// Trigger incremental IMAP UID sync for an online account
    Sync {
        #[arg(long)]
        account_id: String,
        #[arg(long, default_value_t = 200)]
        max_per_folder: usize,
        #[arg(long)]
        password: Option<String>,
    },
}

fn default_data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("RUSTYFOX_DATA_DIR")
        && !custom.trim().is_empty()
    {
        return PathBuf::from(custom);
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local).join("RustyFox");
    }
    PathBuf::from(".rustyfox-data")
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let data_dir = cli.data_dir.unwrap_or_else(default_data_dir);
    let db_path = data_dir.join("rustyfox.db");
    let eml_store = EmlStore::new(&data_dir)?;
    let store = StorageStore::open_file(&db_path)?;

    match cli.cmd {
        Commands::AddAccount {
            id,
            email,
            display_name,
            imap_host,
            imap_port,
            smtp_host,
            smtp_port,
        } => {
            let preset = lookup_preset_by_email(&email);
            let acct = Account {
                id,
                kind: AccountKind::Imap,
                display_name: if display_name.is_empty() {
                    email.clone()
                } else {
                    display_name
                },
                imap_host: imap_host
                    .or_else(|| preset.map(|p| p.imap_host.to_string()))
                    .unwrap_or_else(|| "imap.example.com".to_string()),
                imap_port: imap_port.or_else(|| preset.map(|p| p.imap_port)).unwrap_or(993),
                imap_tls: preset.map(|p| p.imap_tls).unwrap_or(TlsMode::ImplicitTls),
                smtp_host: smtp_host
                    .or_else(|| preset.map(|p| p.smtp_host.to_string()))
                    .unwrap_or_else(|| "smtp.example.com".to_string()),
                smtp_port: smtp_port.or_else(|| preset.map(|p| p.smtp_port)).unwrap_or(465),
                smtp_tls: preset.map(|p| p.smtp_tls).unwrap_or(TlsMode::ImplicitTls),
                username: email.clone(),
                email,
                send_imap_id: preset.map(|p| p.send_imap_id).unwrap_or(false),
                auto_append_sent: preset.map(|p| p.auto_append_sent).unwrap_or(true),
            };
            store.upsert_account(&acct)?;
            println!("{}", serde_json::to_string_pretty(&acct)?);
        }
        Commands::ListAccounts => {
            let accts = store.list_accounts()?;
            println!("{}", serde_json::to_string_pretty(&accts)?);
        }
        Commands::Search { query, limit } => {
            let hits = store.search_messages(&query, limit)?;
            println!("{}", serde_json::to_string_pretty(&hits)?);
        }
        Commands::ImportMbox {
            source,
            archive_name,
            merge_account,
            batch_size,
        } => {
            let stats = import_mbox_path(
                &store,
                &eml_store,
                &source,
                &ImportOptions {
                    merge_account_id: merge_account,
                    archive_name,
                    batch_size,
                    ..ImportOptions::default()
                },
            )?;
            println!("{}", serde_json::to_string_pretty(&stats)?);
        }
        Commands::ImportEml {
            source,
            archive_name,
            merge_account,
            batch_size,
        } => {
            let stats = import_eml_dir(
                &store,
                &eml_store,
                &source,
                &ImportOptions {
                    merge_account_id: merge_account,
                    archive_name,
                    batch_size,
                    ..ImportOptions::default()
                },
            )?;
            println!("{}", serde_json::to_string_pretty(&stats)?);
        }
        Commands::ExportMbox { folder_id, out } => {
            let count = export_mbox_folder(&store, &eml_store, &folder_id, &out)?;
            println!("{}", serde_json::json!({ "exported": count, "out": out }));
        }
        Commands::RebuildIndex { batch_size } => {
            let stats = rebuild_index(&store, &eml_store, batch_size)?;
            println!("{}", serde_json::to_string_pretty(&stats)?);
        }
        Commands::Send {
            account_id,
            to,
            cc,
            subject,
            body,
            html,
            password,
        } => {
            let acct = store
                .get_account(&account_id)?
                .ok_or_else(|| format!("account not found: {account_id}"))?;
            let secret = match password {
                Some(p) => p,
                None => WindowsCredentialStore
                    .get(&format!("account:{}", acct.id))
                    .unwrap_or_default(),
            };
            let from_header = if acct.display_name.is_empty() || acct.display_name == acct.email {
                acct.email.clone()
            } else {
                format!("{} <{}>", acct.display_name, acct.email)
            };
            let outgoing = OutgoingEmail {
                from: from_header,
                to,
                cc,
                subject,
                text_body: body,
                html_body: html,
                ..OutgoingEmail::default()
            };
            let raw_mime = send_email(&acct, &secret, &outgoing).await?;

            // Persist sent copy to local SSOT .eml tree + Sent folder
            let sent_folder = match store.find_folder_by_role(&acct.id, FolderRole::Sent)? {
                Some(f) => f,
                None => store.get_or_create_folder(&acct.id, "Sent", FolderRole::Sent)?,
            };
            let msg_id = format!("msg_{}", Uuid::new_v4().simple());
            let now_ts = Utc::now().timestamp();
            let sent_folder_seg = if !sent_folder.display_name.trim().is_empty() {
                sent_folder.display_name.as_str()
            } else {
                sent_folder.imap_name.as_str()
            };
            let (eml_rel_path, content_sha256) =
                eml_store.write_eml(&acct.id, sent_folder_seg, now_ts, &msg_id, &raw_mime)?;
            let mut detail = parse_eml_bytes(
                &raw_mime,
                ParseEmlParams {
                    id: msg_id.clone(),
                    account_id: &acct.id,
                    folder_id: &sent_folder.id,
                    imap_uid: None,
                    eml_rel_path,
                    content_sha256,
                    is_read: true,
                    is_starred: false,
                },
            );
            if detail.header.date_ts == 0 {
                detail.header.date_ts = now_ts;
            }
            store.insert_message(&detail)?;
            println!(
                "{}",
                serde_json::json!({
                    "status": "sent",
                    "message_id": detail.header.id,
                    "eml_rel_path": detail.header.eml_rel_path
                })
            );
        }
        Commands::Sync {
            account_id,
            max_per_folder,
            password,
        } => {
            let acct = store
                .get_account(&account_id)?
                .ok_or_else(|| format!("account not found: {account_id}"))?;
            let secret = match password {
                Some(p) => p,
                None => WindowsCredentialStore.get(&format!("account:{}", acct.id))?,
            };
            let summary = sync_account_imap(&store, &eml_store, &acct, &secret, max_per_folder).await?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
    }

    Ok(())
}
