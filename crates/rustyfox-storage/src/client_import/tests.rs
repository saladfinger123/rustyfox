use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use rusqlite::Connection;
use rustyfox_core::model::{Account, AccountKind, Contact, TlsMode};
use uuid::Uuid;

use super::{
    ClientImportSelection, ClientKind, DiscoveredSecurityMode, DiscoveryEnvironment,
    SourceAccountKind, StorageFormatKind, check_disk_space_for_selection, discover_clients,
    execute_client_import, inspect_manual_profile_dir,
    mozilla::{extract_mork_folder_name, parse_prefs_js},
    stable_archive_account_id,
};
use crate::{
    EmlStore, StorageStore,
    eml_store::hex_sha256,
    mbox::{DedupScope, FolderImportTarget, ImportOptions, import_folder_targets_controlled},
};

struct TestSandbox {
    root: PathBuf,
}

impl TestSandbox {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("rustyfox-ci-test-{tag}-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&root).expect("create sandbox");
        Self { root }
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for TestSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn make_mbox_entry(msg_id: &str, subject: &str, body: &str, moz_status: &str) -> String {
    format!(
        "From sender@example.com Mon Jan 01 10:00:00 2026\r\n\
         From: Sender <sender@example.com>\r\n\
         To: User <user@example.com>\r\n\
         Subject: {subject}\r\n\
         Date: Mon, 01 Jan 2026 10:00:00 +0000\r\n\
         Message-ID: <{msg_id}@example.com>\r\n\
         X-Mozilla-Status: {moz_status}\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         \r\n\
         {body}\r\n\r\n"
    )
}

fn make_raw_eml(msg_id: &str, subject: &str, body: &str) -> String {
    format!(
        "From: Sender <sender@example.com>\r\n\
         To: User <user@example.com>\r\n\
         Subject: {subject}\r\n\
         Date: Tue, 02 Jan 2026 11:00:00 +0000\r\n\
         Message-ID: <{msg_id}@example.com>\r\n\
         X-Mozilla-Status: 0001\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         \r\n\
         {body}\r\n"
    )
}

fn snapshot_tree_hashes(root: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .expect("read_dir")
            .filter_map(Result::ok)
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let p = entry.path();
            let meta = fs::symlink_metadata(&p).expect("meta");
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                walk(base, &p, out);
            } else if meta.is_file() {
                let rel = p
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes = fs::read(&p).expect("read file");
                out.insert(rel, hex_sha256(&bytes));
            }
        }
    }
    let mut map = BTreeMap::new();
    walk(root, root, &mut map);
    map
}

fn create_sqlite_abook(path: &Path, wal_mode: bool, rows: &[(&str, &str, &str)]) {
    let conn = Connection::open(path).expect("open abook sqlite");
    if wal_mode {
        conn.pragma_update(None, "journal_mode", "WAL")
            .expect("enable wal");
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS cards (uid TEXT PRIMARY KEY);
         CREATE TABLE IF NOT EXISTS properties (card TEXT, name TEXT, value TEXT);",
    )
    .expect("create schema");
    for (card, name, val) in rows {
        conn.execute(
            "INSERT INTO properties (card, name, value) VALUES (?1, ?2, ?3)",
            rusqlite::params![card, name, val],
        )
        .expect("insert prop");
    }
}

fn count_eml_files_on_disk(mail_root: &Path) -> usize {
    fn walk(dir: &Path, acc: &mut usize) {
        let Ok(rd) = fs::read_dir(dir) else {
            return;
        };
        for entry in rd.filter_map(Result::ok) {
            let p = entry.path();
            if p.is_dir() {
                walk(&p, acc);
            } else if p.extension().and_then(|e| e.to_str()) == Some("eml") {
                *acc += 1;
            }
        }
    }
    let mut count = 0;
    walk(mail_root, &mut count);
    count
}

#[test]
fn discovers_multi_profile_relative_absolute_betterbird_and_seamonkey() {
    let sb = TestSandbox::new("multi-profile");
    let appdata = sb.path().join("AppData");
    let tb_root = appdata.join("Thunderbird");
    let rel_prof = tb_root.join("Profiles").join("abcd1234.default-release");
    let abs_prof = sb.path().join("ExternalProfiles").join("work-betterbird");
    let sm_root = appdata.join("Mozilla").join("SeaMonkey");
    let sm_prof = sm_root.join("Profiles").join("sm01.default");

    fs::create_dir_all(rel_prof.join("Mail").join("Local Folders")).unwrap();
    fs::create_dir_all(abs_prof.join("Mail").join("Local Folders")).unwrap();
    fs::create_dir_all(sm_prof.join("Mail").join("Local Folders")).unwrap();

    fs::write(
        rel_prof.join("Mail").join("Local Folders").join("Inbox"),
        make_mbox_entry("tb1", "Thunderbird Rel", "Hello rel", "0001"),
    )
    .unwrap();
    fs::write(
        abs_prof.join("Mail").join("Local Folders").join("Inbox"),
        make_mbox_entry("bb1", "Betterbird Abs", "Hello abs", "0001"),
    )
    .unwrap();
    fs::write(
        abs_prof.join("compatibility.ini"),
        "[Compatibility]\nLastVersion=128.0\nLastAppDir=C:\\Program Files\\Betterbird\n",
    )
    .unwrap();
    fs::write(
        sm_prof.join("Mail").join("Local Folders").join("Inbox"),
        make_mbox_entry("sm1", "SeaMonkey Msg", "Hello sm", "0001"),
    )
    .unwrap();

    fs::write(
        tb_root.join("profiles.ini"),
        format!(
            "[Profile0]\nName=default-release\nIsRelative=1\nPath=Profiles/abcd1234.default-release\nDefault=1\n\n\
             [Profile1]\nName=Work\nIsRelative=0\nPath={}\n\n\
             [Profile2]\nName=Escaped\nIsRelative=1\nPath=../../outside\n",
            abs_prof.to_string_lossy()
        ),
    )
    .unwrap();
    fs::write(
        sm_root.join("profiles.ini"),
        "[Profile0]\nName=sm-default\nIsRelative=1\nPath=Profiles/sm01.default\nDefault=1\n",
    )
    .unwrap();

    let env = DiscoveryEnvironment::with_roots(appdata);
    let profiles = discover_clients(&env, &HashSet::new());
    assert_eq!(profiles.len(), 3, "should discover TB rel, BB abs, and SeaMonkey (skipping escaped)");

    assert!(profiles.iter().any(|p| {
        p.summary.client_kind == ClientKind::Thunderbird
            && p.summary.profile_name == "default-release"
            && p.summary.is_default
    }));
    assert!(profiles.iter().any(|p| {
        p.summary.client_kind == ClientKind::Betterbird && p.summary.profile_name == "Work"
    }));
    assert!(profiles.iter().any(|p| {
        p.summary.client_kind == ClientKind::SeaMonkey && p.summary.profile_name == "sm-default"
    }));
}

#[test]
fn parses_corrupted_prefs_js_unicode_and_escapes_without_executing() {
    let raw = r#"
// Comment line with fake code: require('child_process').exec('calc')
/* block comment */
user_pref("mail.identity.id1.fullName", "Alice \u5F20\u4E09 \uD83D\uDE00");
user_pref("mail.identity.id1.htmlSigText", "Best regards,\nAlice \"Team\" \\ Dept");
user_pref("broken.unterminated", "oops no closing quote
user_pref("mail.server.server1.port", 993);
user_pref("mail.server.server1.socketType", 3);
not_a_pref_call("evil", 1);
user_pref("mail.identity.id1.htmlSigFormat", false);
garbage {{{ line ;
user_pref("mail.server.server1.hostname", "imap.example.com");
"#;
    let prefs = parse_prefs_js(raw);
    assert_eq!(
        prefs.get_str("mail.identity.id1.fullName"),
        Some("Alice 张三 😀")
    );
    assert_eq!(
        prefs.get_str("mail.identity.id1.htmlSigText"),
        Some("Best regards,\nAlice \"Team\" \\ Dept")
    );
    assert_eq!(prefs.get_int("mail.server.server1.port"), Some(993));
    assert_eq!(prefs.get_int("mail.server.server1.socketType"), Some(3));
    assert_eq!(prefs.get_bool("mail.identity.id1.htmlSigFormat"), Some(false));
    assert_eq!(
        prefs.get_str("mail.server.server1.hostname"),
        Some("imap.example.com")
    );
    assert!(prefs.get_str("broken.unterminated").is_none());
}

#[test]
fn restores_chinese_hashed_mutf7_and_nested_sbd_folder_names() {
    let sb = TestSandbox::new("folder-names");
    let prof = sb.path().join("prof");
    let lf = prof.join("Mail").join("Local Folders");
    let nested_sbd = lf.join("a1b2c3d4.sbd");
    fs::create_dir_all(&nested_sbd).unwrap();

    // 1. Hashed parent folder restored via folderCache.json -> "工作项目"
    fs::write(
        lf.join("a1b2c3d4"),
        make_mbox_entry("f1", "Parent Msg", "parent body", "0001"),
    )
    .unwrap();
    // 2. Hashed child folder restored via .msf Mork hex UTF-8 -> "2026合同"
    fs::write(
        nested_sbd.join("e5f60708"),
        make_mbox_entry("f2", "Child Msg", "child body", "0001"),
    )
    .unwrap();
    // UTF-8 bytes of "2026合同": 32 30 32 36 E5 90 88 E5 90 8C
    let mork_msf = "// <!-- <mdb:mork:z v=\"1.4\"/> -->\n\
        <(a=c) (80=folderName)>\n\
        <(8A=2026$E5$90$88$E5$90$8C)>\n\
        {1:^80 {(k^80:c)(s=9)} [1(^80^8A)]}\n";
    assert_eq!(
        extract_mork_folder_name(mork_msf.as_bytes()).as_deref(),
        Some("2026合同")
    );
    fs::write(nested_sbd.join("e5f60708.msf"), mork_msf).unwrap();

    // 3. IMAP MUTF-7 disk name "&XfJT0ZAB-" -> "已发送"
    fs::write(
        lf.join("&XfJT0ZAB-"),
        make_mbox_entry("f3", "MUTF7 Msg", "mutf7 body", "0001"),
    )
    .unwrap();

    // 4. Unresolvable hashed name -> kept as disk name, never dropped
    fs::write(
        lf.join("deadbeef"),
        make_mbox_entry("f4", "Raw Fallback", "raw body", "0001"),
    )
    .unwrap();

    fs::write(
        prof.join("folderCache.json"),
        r#"{
          "C:\\OldUser\\AppData\\Roaming\\Thunderbird\\Profiles\\x\\Mail\\Local Folders\\a1b2c3d4.msf": {
            "folderName": "工作项目"
          }
        }"#,
    )
    .unwrap();

    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"));
    let found = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    assert_eq!(found.len(), 1);
    let targets = &found[0].accounts[0].folder_targets;
    let folder_names: Vec<&str> = targets.iter().map(|t| t.folder_path.as_str()).collect();
    assert!(folder_names.contains(&"工作项目"), "got: {folder_names:?}");
    assert!(
        folder_names.contains(&"工作项目/2026合同"),
        "got: {folder_names:?}"
    );
    assert!(folder_names.contains(&"已发送"), "got: {folder_names:?}");
    assert!(folder_names.contains(&"deadbeef"), "got: {folder_names:?}");
}

#[test]
fn handles_local_pop3_imap_per_folder_dedup_repeat_import_and_source_immutability() {
    let sb = TestSandbox::new("three-kinds");
    let prof = sb.path().join("tb-prof");
    let lf_dir = prof.join("Mail").join("Local Folders");
    let pop_dir = prof.join("Mail").join("pop.example.com");
    let imap_dir = prof.join("ImapMail").join("imap.example.com");
    fs::create_dir_all(&lf_dir).unwrap();
    fs::create_dir_all(&pop_dir).unwrap();
    fs::create_dir_all(&imap_dir).unwrap();

    // Same Message-ID in two different folders of Local Folders!
    let shared_msg = make_mbox_entry("dup-shared-1", "Shared Copy", "body", "0001");
    let expunged_msg = make_mbox_entry("ghost-1", "Deleted Ghost", "ghost", "0009");
    fs::write(lf_dir.join("Inbox"), format!("{shared_msg}{expunged_msg}")).unwrap();
    fs::write(lf_dir.join("Projects"), &shared_msg).unwrap();

    fs::write(
        pop_dir.join("Inbox"),
        make_mbox_entry("pop-1", "POP3 Mail", "from pop3", "0001"),
    )
    .unwrap();
    fs::write(
        imap_dir.join("INBOX"),
        make_mbox_entry("imap-cache-1", "IMAP Cached", "offline copy", "0001"),
    )
    .unwrap();

    // Place credential files in the profile — must NEVER be read or modified!
    fs::write(prof.join("logins.json"), b"{\"logins\":[{\"secret\":\"DO_NOT_READ\"}]}").unwrap();
    fs::write(prof.join("key4.db"), b"NOT_A_VALID_DB_DO_NOT_OPEN").unwrap();

    let sig_file = prof.join("my_sig.txt");
    fs::write(&sig_file, "Cheers,\nAlice Example").unwrap();

    fs::write(
        prof.join("prefs.js"),
        r#"
user_pref("mail.accountmanager.accounts", "account1,account2,account3,account4,account5");
user_pref("mail.accountmanager.localfoldersserver", "server1");
user_pref("mail.account.account1.server", "server1");
user_pref("mail.account.account2.server", "server2");
user_pref("mail.account.account2.identities", "id_pop");
user_pref("mail.account.account3.server", "server3");
user_pref("mail.account.account3.identities", "id_imap");
user_pref("mail.account.account4.server", "server4");
user_pref("mail.account.account4.identities", "id_ms");
user_pref("mail.account.account5.server", "server5");
user_pref("mail.account.account5.identities", "id_plain");

user_pref("mail.server.server1.type", "none");
user_pref("mail.server.server1.name", "Local Folders");
user_pref("mail.server.server1.directory-rel", "[ProfD]Mail/Local Folders");

user_pref("mail.server.server2.type", "pop3");
user_pref("mail.server.server2.name", "Old POP3");
user_pref("mail.server.server2.hostname", "pop.example.com");
user_pref("mail.server.server2.directory-rel", "[ProfD]Mail/pop.example.com");

user_pref("mail.server.server3.type", "imap");
user_pref("mail.server.server3.name", "Work Mail");
user_pref("mail.server.server3.hostname", "imap.example.com");
user_pref("mail.server.server3.port", 993);
user_pref("mail.server.server3.socketType", 3);
user_pref("mail.server.server3.userName", "alice_login");
user_pref("mail.server.server3.directory-rel", "[ProfD]ImapMail/imap.example.com");

user_pref("mail.server.server4.type", "imap");
user_pref("mail.server.server4.hostname", "outlook.office365.com");
user_pref("mail.server.server4.port", 993);
user_pref("mail.server.server4.socketType", 3);
user_pref("mail.server.server4.authMethod", 10);

user_pref("mail.server.server5.type", "imap");
user_pref("mail.server.server5.hostname", "legacy.example.com");
user_pref("mail.server.server5.port", 143);
user_pref("mail.server.server5.socketType", 0);

user_pref("mail.identity.id_pop.useremail", "oldpop@example.com");
user_pref("mail.identity.id_imap.useremail", "alice@example.com");
user_pref("mail.identity.id_imap.fullName", "Alice Example");
user_pref("mail.identity.id_imap.smtpServer", "smtp1");
user_pref("mail.identity.id_imap.attach_signature", true);
user_pref("mail.identity.id_imap.sig_file-rel", "[ProfD]my_sig.txt");

user_pref("mail.identity.id_ms.useremail", "msuser@outlook.com");
user_pref("mail.identity.id_ms.fullName", "MS User");
user_pref("mail.identity.id_ms.smtpServer", "smtp_ms");

user_pref("mail.identity.id_plain.useremail", "plain@example.com");
user_pref("mail.identity.id_plain.smtpServer", "smtp_plain");

user_pref("mail.smtpserver.smtp1.hostname", "smtp.example.com");
user_pref("mail.smtpserver.smtp1.port", 465);
user_pref("mail.smtpserver.smtp1.try_ssl", 3);

user_pref("mail.smtpserver.smtp_ms.hostname", "smtp-mail.outlook.com");
user_pref("mail.smtpserver.smtp_ms.port", 587);
user_pref("mail.smtpserver.smtp_ms.try_ssl", 2);

user_pref("mail.smtpserver.smtp_plain.hostname", "smtp.legacy.example.com");
user_pref("mail.smtpserver.smtp_plain.port", 25);
user_pref("mail.smtpserver.smtp_plain.try_ssl", 0);
"#,
    )
    .unwrap();

    // Address book in WAL mode
    create_sqlite_abook(
        &prof.join("abook.sqlite"),
        true,
        &[
            ("c1", "PrimaryEmail", "bob@example.com"),
            ("c1", "DisplayName", "Bob From TB"),
            ("c1", "Notes", "TB note"),
            ("c2", "PrimaryEmail", "carol@example.com"),
            ("c2", "FirstName", "Carol"),
            ("c2", "LastName", "Lin"),
        ],
    );
    create_sqlite_abook(
        &prof.join("history.sqlite"),
        false,
        &[
            ("h1", "PrimaryEmail", "bob@example.com"),
            ("h1", "DisplayName", "bob"),
            ("h2", "PrimaryEmail", "dave@example.com"),
            ("h2", "DisplayName", "Dave Collected"),
        ],
    );

    let before_hashes = snapshot_tree_hashes(&prof);

    let data_dir = sb.path().join("rustyfox-data");
    let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let eml_store = EmlStore::new(&data_dir).unwrap();

    // Pre-populate a user-edited contact in RustyFox that MUST NOT be overwritten
    store
        .upsert_contact(&Contact {
            id: String::new(),
            display_name: "Bob (My Custom Name)".to_string(),
            email: "bob@example.com".to_string(),
            group_name: "VIP".to_string(),
            notes: "".to_string(),
            frequency: 5,
            last_used_at: 100,
            created_at: 50,
        })
        .unwrap();

    // Pre-populate an existing IMAP account to verify "already added" exclusion
    let existing_imap = Account {
        id: "acc_existing".to_string(),
        kind: AccountKind::Imap,
        email: "existing@example.com".to_string(),
        display_name: "Existing".to_string(),
        imap_host: "imap.example.com".to_string(),
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.example.com".to_string(),
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        username: "existing@example.com".to_string(),
        send_imap_id: false,
        auto_append_sent: true,
    };
    store.upsert_account(&existing_imap).unwrap();

    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"))
        .with_available_disk_bytes(50 * 1024 * 1024 * 1024);
    let existing_emails = super::collect_existing_imap_emails(&store).unwrap();
    let found = inspect_manual_profile_dir(&prof, &env, &existing_emails);
    assert_eq!(found.len(), 1);
    let disc = &found[0];

    // Check defaults: Local Folders & POP3 default checked; IMAP unchecked by default!
    let lf = disc
        .accounts
        .iter()
        .find(|a| a.summary.source_kind == SourceAccountKind::LocalFolders)
        .unwrap();
    let pop = disc
        .accounts
        .iter()
        .find(|a| a.summary.source_kind == SourceAccountKind::Pop3)
        .unwrap();
    let work_imap = disc
        .accounts
        .iter()
        .find(|a| a.summary.email.as_deref() == Some("alice@example.com"))
        .unwrap();
    let ms_imap = disc
        .accounts
        .iter()
        .find(|a| a.summary.email.as_deref() == Some("msuser@outlook.com"))
        .unwrap();
    let plain_imap = disc
        .accounts
        .iter()
        .find(|a| a.summary.email.as_deref() == Some("plain@example.com"))
        .unwrap();

    assert!(lf.summary.default_import_mail);
    assert!(pop.summary.default_import_mail);
    assert!(!work_imap.summary.default_import_mail);
    assert!(work_imap.summary.has_local_mail);
    assert_eq!(
        work_imap.summary.imap_settings.as_ref().unwrap().username,
        "alice_login"
    );
    assert_eq!(
        work_imap
            .summary
            .imap_settings
            .as_ref()
            .unwrap()
            .signature_text,
        "Cheers,\nAlice Example"
    );
    assert!(
        ms_imap
            .summary
            .imap_settings
            .as_ref()
            .unwrap()
            .requires_oauth_unsupported
    );
    let plain_cfg = plain_imap.summary.imap_settings.as_ref().unwrap();
    assert_eq!(plain_cfg.imap_security, DiscoveredSecurityMode::Plaintext);
    assert!(plain_cfg.needs_tls_choice);

    // Import Local Folders + POP3 + explicitly opted-in IMAP offline copy + contacts + IMAP settings
    let selection = ClientImportSelection {
        profile_id: disc.summary.id.clone(),
        import_mail_account_ids: vec![
            lf.summary.id.clone(),
            pop.summary.id.clone(),
            work_imap.summary.id.clone(),
        ],
        import_contacts: true,
        extract_imap_account_ids: vec![
            work_imap.summary.id.clone(),
            ms_imap.summary.id.clone(),
            plain_imap.summary.id.clone(),
        ],
    };

    let res1 = execute_client_import(&store, &eml_store, disc, &selection, &env, true, None, |_| {})
        .expect("import 1");
    // 2 copies of shared_msg in 2 folders + 1 POP3 + 1 IMAP offline copy = 4 messages; 1 expunged skipped
    assert_eq!(res1.imported_messages, 4);
    assert_eq!(res1.skipped_expunged, 1);
    assert_eq!(res1.skipped_duplicates, 0);
    // Microsoft OAuth account is excluded from actionable pending_accounts and listed separately
    assert_eq!(res1.pending_accounts.len(), 2);
    assert_eq!(res1.unsupported_oauth_emails.len(), 1);
    assert_eq!(res1.contacts_added, 2); // carol + dave
    assert_eq!(res1.contacts_merged, 1); // bob had empty notes filled, custom display_name + group preserved!

    // Verify contacts merge preserved user edits in RustyFox
    let contacts = store.list_contacts(None, None).unwrap();
    let bob = contacts.iter().find(|c| c.email == "bob@example.com").unwrap();
    assert_eq!(bob.display_name, "Bob (My Custom Name)");
    assert_eq!(bob.group_name, "VIP");
    assert_eq!(bob.notes, "TB note");

    // Verify NO POP3 or pending IMAP account was written to DB! Only existing IMAP + 3 LocalArchives.
    let db_accts = store.list_accounts().unwrap();
    assert_eq!(
        db_accts.iter().filter(|a| a.kind == AccountKind::Imap).count(),
        1,
        "pending IMAP accounts must NOT be written to DB before user verifies & saves"
    );
    assert_eq!(
        db_accts
            .iter()
            .filter(|a| a.kind == AccountKind::LocalArchive)
            .count(),
        3,
        "Local Folders, POP3, and opted-in IMAP offline copy each become isolated LocalArchive"
    );

    // Repeat import -> 0 new messages, all 4 skipped as duplicates, same 3 LocalArchives!
    let res2 = execute_client_import(&store, &eml_store, disc, &selection, &env, true, None, |_| {})
        .expect("import 2");
    assert_eq!(res2.imported_messages, 0);
    assert_eq!(res2.skipped_duplicates, 4);
    assert_eq!(
        store
            .list_accounts()
            .unwrap()
            .iter()
            .filter(|a| a.kind == AccountKind::LocalArchive)
            .count(),
        3
    );

    // Verify EVERY SINGLE byte in the source profile is unchanged (read-only guarantee + credential files untouched)
    let after_hashes = snapshot_tree_hashes(&prof);
    assert_eq!(before_hashes, after_hashes);
}

#[test]
fn same_name_archives_across_profiles_do_not_collide_and_repeat_matches() {
    let id_p1_a = stable_archive_account_id(
        ClientKind::Thunderbird,
        "c:\\profiles\\p1",
        "server1",
    );
    let id_p1_repeat = stable_archive_account_id(
        ClientKind::Thunderbird,
        "c:\\profiles\\p1",
        "server1",
    );
    let id_p2 = stable_archive_account_id(
        ClientKind::Thunderbird,
        "c:\\profiles\\p2",
        "server1",
    );
    let id_p1_b = stable_archive_account_id(
        ClientKind::Thunderbird,
        "c:\\profiles\\p1",
        "server2",
    );
    assert_eq!(id_p1_a, id_p1_repeat);
    assert_ne!(id_p1_a, id_p2);
    assert_ne!(id_p1_a, id_p1_b);
}

#[test]
fn single_folder_failure_continues_and_lists_failed_item() {
    let sb = TestSandbox::new("folder-err");
    let good_mbox = sb.path().join("GoodFolder");
    let missing_mbox = sb.path().join("MissingFolder");
    fs::write(
        &good_mbox,
        make_mbox_entry("ok-1", "Good Mail", "body", "0001"),
    )
    .unwrap();

    let data_dir = sb.path().join("data");
    let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let eml_store = EmlStore::new(&data_dir).unwrap();

    let targets = vec![
        FolderImportTarget {
            path: missing_mbox,
            folder_path: "BrokenFolder".to_string(),
            is_maildir: false,
            corrupted_reason: None,
        },
        FolderImportTarget {
            path: good_mbox,
            folder_path: "GoodFolder".to_string(),
            is_maildir: false,
            corrupted_reason: None,
        },
    ];
    let opts = ImportOptions {
        archive_account_id: Some("archive_test_err".to_string()),
        archive_name: "Test".to_string(),
        dedup_scope: DedupScope::Folder,
        continue_on_folder_error: true,
        ..ImportOptions::default()
    };

    let outcome = import_folder_targets_controlled(&store, &eml_store, &targets, &opts, None, |_| {})
        .expect("should continue past single source folder error");
    assert!(!outcome.cancelled);
    assert_eq!(outcome.stats.imported, 1);
    assert_eq!(outcome.failed_folders.len(), 1);
    assert_eq!(outcome.failed_folders[0].folder_name, "BrokenFolder");
}

#[test]
fn cancel_preserves_committed_leaves_zero_orphan_emls_and_resumes_cleanly() {
    let sb = TestSandbox::new("cancel-resume");
    let mbox_path = sb.path().join("BigFolder");
    let mut content = String::new();
    for idx in 0..20 {
        content.push_str(&make_mbox_entry(
            &format!("cancel-msg-{idx}"),
            &format!("Subject {idx}"),
            "body text",
            "0001",
        ));
    }
    fs::write(&mbox_path, content).unwrap();

    let data_dir = sb.path().join("data");
    let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let eml_store = EmlStore::new(&data_dir).unwrap();

    let targets = vec![FolderImportTarget {
        path: mbox_path,
        folder_path: "Inbox".to_string(),
        is_maildir: false,
        corrupted_reason: None,
    }];
    let opts = ImportOptions {
        archive_account_id: Some("archive_cancel_test".to_string()),
        archive_name: "Cancel Test".to_string(),
        dedup_scope: DedupScope::Folder,
        continue_on_folder_error: true,
        batch_size: 3,
        ..ImportOptions::default()
    };

    let cancel = AtomicBool::new(false);
    let outcome1 =
        import_folder_targets_controlled(&store, &eml_store, &targets, &opts, Some(&cancel), |p| {
            if p.imported >= 6 {
                cancel.store(true, Ordering::Relaxed);
            }
        })
        .expect("cancelled cleanly");

    assert!(outcome1.cancelled);
    assert!(outcome1.stats.imported >= 6 && outcome1.stats.imported < 20);

    // Verify zero orphan `.eml` files: disk count == DB message count!
    let disk_count_after_cancel = count_eml_files_on_disk(&eml_store.mail_root());
    let db_count_after_cancel = store.search_messages("", 100).unwrap().len();
    assert_eq!(
        disk_count_after_cancel, db_count_after_cancel,
        "must not leave uncommitted orphan .eml files on disk after cancel"
    );

    // Resume without cancel: previously committed messages are skipped, remainder imported!
    let outcome2 =
        import_folder_targets_controlled(&store, &eml_store, &targets, &opts, None, |_| {})
            .expect("resume");
    assert!(!outcome2.cancelled);
    assert_eq!(outcome2.stats.skipped_duplicates, db_count_after_cancel);
    assert_eq!(
        outcome2.stats.imported + db_count_after_cancel,
        20
    );
    assert_eq!(count_eml_files_on_disk(&eml_store.mail_root()), 20);
}

#[test]
fn insufficient_disk_space_blocks_import_with_shortfall() {
    let sb = TestSandbox::new("disk-space");
    let prof = sb.path().join("prof");
    let lf = prof.join("Mail").join("Local Folders");
    fs::create_dir_all(&lf).unwrap();
    fs::write(
        lf.join("Inbox"),
        make_mbox_entry("ds1", "Disk Test", &"x".repeat(4096), "0001"),
    )
    .unwrap();

    let data_dir = sb.path().join("data");
    let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let eml_store = EmlStore::new(&data_dir).unwrap();

    // Only 1 MiB free, while required includes 32 MiB cushion -> must fail!
    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"))
        .with_available_disk_bytes(1024 * 1024);
    let found = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    let disc = &found[0];
    let acct_id = disc.accounts[0].summary.id.clone();

    let check =
        check_disk_space_for_selection(disc, std::slice::from_ref(&acct_id), &data_dir, &env)
            .unwrap();
    assert!(!check.sufficient);
    assert!(check.shortfall_bytes > 0);

    let sel = ClientImportSelection {
        profile_id: disc.summary.id.clone(),
        import_mail_account_ids: vec![acct_id],
        import_contacts: false,
        extract_imap_account_ids: Vec::new(),
    };
    let err = execute_client_import(&store, &eml_store, disc, &sel, &env, true, None, |_| {})
        .expect_err("must block import when disk space is insufficient");
    assert!(err.to_string().contains("insufficient_disk_space"));
}

#[test]
fn detects_running_client_via_exclusive_parent_lock_and_process_list() {
    let sb = TestSandbox::new("running");
    let appdata = sb.path().join("AppData");
    let tb_root = appdata.join("Thunderbird");
    let prof = tb_root.join("Profiles").join("run.default");
    let lf = prof.join("Mail").join("Local Folders");
    fs::create_dir_all(&lf).unwrap();
    fs::write(lf.join("Inbox"), make_mbox_entry("r1", "Run", "b", "0001")).unwrap();
    fs::write(
        tb_root.join("profiles.ini"),
        "[Profile0]\nName=default\nIsRelative=1\nPath=Profiles/run.default\nDefault=1\n",
    )
    .unwrap();

    // 1. Process-based detection
    let env_proc = DiscoveryEnvironment::with_roots(appdata.clone())
        .with_running_processes(vec!["thunderbird.exe".to_string()]);
    let found_proc = discover_clients(&env_proc, &HashSet::new());
    assert_eq!(found_proc.len(), 1);
    assert!(found_proc[0].summary.client_running);
    assert_eq!(
        found_proc[0].summary.running_reason.as_deref(),
        Some("process")
    );

    // 2. Exclusive `parent.lock` file lock detection (Windows CreateFileW dwShareMode = 0)
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let lock_path = prof.join("parent.lock");
        let _held = OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&lock_path)
            .expect("open exclusive parent.lock");

        let env_lock = DiscoveryEnvironment::with_roots(appdata);
        let found_lock = discover_clients(&env_lock, &HashSet::new());
        assert_eq!(found_lock.len(), 1);
        assert!(found_lock[0].summary.client_running);
        assert_eq!(
            found_lock[0].summary.running_reason.as_deref(),
            Some("lock_file")
        );

        let data_dir = sb.path().join("data");
        let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&data_dir).unwrap();
        let sel = ClientImportSelection {
            profile_id: found_lock[0].summary.id.clone(),
            import_mail_account_ids: vec![found_lock[0].accounts[0].summary.id.clone()],
            import_contacts: false,
            extract_imap_account_ids: Vec::new(),
        };
        let err = execute_client_import(&store, &eml_store, &found_lock[0], &sel, &env_lock, true, None, |_| {})
            .expect_err("must block import while source client is running");
        assert!(err.to_string().contains("source_client_running"));
    }
}

#[test]
fn rejects_path_escape_and_directory_junctions_in_prefs() {
    let sb = TestSandbox::new("security-jail");
    let outside = sb.path().join("OutsideSecret");
    fs::create_dir_all(&outside).unwrap();
    fs::write(
        outside.join("Inbox"),
        make_mbox_entry("sec1", "Secret", "never read", "0001"),
    )
    .unwrap();
    fs::write(outside.join("secret_sig.txt"), "LEAKED_SECRET").unwrap();

    let prof = sb.path().join("prof");
    fs::create_dir_all(prof.join("Mail")).unwrap();

    // Create a Windows NTFS junction (or symlink on Unix) inside profile pointing outside!
    let junction_dir = prof.join("Mail").join("JunctionEscape");
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction_dir.to_string_lossy(),
                &outside.to_string_lossy(),
            ])
            .output()
            .expect("mklink /J");
        assert!(status.status.success(), "mklink /J should succeed without admin");
    }

    fs::write(
        prof.join("prefs.js"),
        format!(
            r#"
user_pref("mail.accountmanager.accounts", "account1,account2,account3");
user_pref("mail.account.account1.server", "server1");
user_pref("mail.account.account2.server", "server2");
user_pref("mail.account.account3.server", "server3");
user_pref("mail.account.account3.identities", "id3");

user_pref("mail.server.server1.type", "none");
user_pref("mail.server.server1.name", "Traversal");
user_pref("mail.server.server1.directory-rel", "[ProfD]../OutsideSecret");

user_pref("mail.server.server2.type", "pop3");
user_pref("mail.server.server2.name", "Junction");
user_pref("mail.server.server2.directory-rel", "[ProfD]Mail/JunctionEscape");

user_pref("mail.server.server3.type", "imap");
user_pref("mail.server.server3.hostname", "imap.example.com");
user_pref("mail.server.server3.socketType", 3);
user_pref("mail.server.server3.directory", "{}");
user_pref("mail.identity.id3.useremail", "u@example.com");
user_pref("mail.identity.id3.attach_signature", true);
user_pref("mail.identity.id3.sig_file", "{}");
"#,
            outside.to_string_lossy().replace('\\', "\\\\"),
            outside.join("secret_sig.txt").to_string_lossy().replace('\\', "\\\\")
        ),
    )
    .unwrap();

    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"));
    let found = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    assert_eq!(found.len(), 1);
    for acct in &found[0].accounts {
        assert_eq!(
            acct.folder_targets.len(),
            0,
            "escaped or junction-backed storage must yield 0 targets"
        );
        if let Some(ref imap) = acct.summary.imap_settings {
            assert!(
                imap.signature_text.is_empty(),
                "outside sig_file must never be read"
            );
        }
    }
}

#[test]
fn supports_maildir_cur_and_flags_unsupported_storage_format() {
    let sb = TestSandbox::new("maildir-unsupported");
    let prof = sb.path().join("prof");
    let md_cur = prof
        .join("Mail")
        .join("MaildirLocal")
        .join("Inbox")
        .join("cur");
    let md_tmp = prof
        .join("Mail")
        .join("MaildirLocal")
        .join("Inbox")
        .join("tmp");
    fs::create_dir_all(&md_cur).unwrap();
    fs::create_dir_all(&md_tmp).unwrap();
    fs::write(
        md_cur.join("1700000000001"),
        make_raw_eml("md-1", "Maildir Message", "Hello from maildir"),
    )
    .unwrap();
    fs::write(
        md_tmp.join("partial_tmp"),
        make_raw_eml("md-tmp", "Partial Tmp", "Must be skipped"),
    )
    .unwrap();

    fs::write(
        prof.join("prefs.js"),
        r#"
user_pref("mail.accountmanager.accounts", "account1,account2");
user_pref("mail.account.account1.server", "server1");
user_pref("mail.account.account2.server", "server2");

user_pref("mail.server.server1.type", "none");
user_pref("mail.server.server1.name", "Maildir Archive");
user_pref("mail.server.server1.storeContractID", "@mozilla.org/msgstore/maildirstore;1");
user_pref("mail.server.server1.directory-rel", "[ProfD]Mail/MaildirLocal");

user_pref("mail.server.server2.type", "pop3");
user_pref("mail.server.server2.name", "Future Store");
user_pref("mail.server.server2.storeContractID", "@mozilla.org/msgstore/sqlitestore;1");
"#,
    )
    .unwrap();

    let data_dir = sb.path().join("data");
    let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let eml_store = EmlStore::new(&data_dir).unwrap();
    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"))
        .with_available_disk_bytes(50 * 1024 * 1024 * 1024);

    let found = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    assert_eq!(found.len(), 1);

    let md_acct = found[0]
        .accounts
        .iter()
        .find(|a| a.summary.display_name == "Maildir Archive")
        .unwrap();
    assert_eq!(md_acct.summary.storage_format, StorageFormatKind::Maildir);
    assert!(md_acct.summary.default_import_mail);

    let unsup_acct = found[0]
        .accounts
        .iter()
        .find(|a| a.summary.display_name == "Future Store")
        .unwrap();
    assert_eq!(
        unsup_acct.summary.storage_format,
        StorageFormatKind::Unsupported
    );
    assert!(!unsup_acct.summary.default_import_mail);
    assert!(unsup_acct.summary.unsupported_format_label.is_some());

    let sel = ClientImportSelection {
        profile_id: found[0].summary.id.clone(),
        import_mail_account_ids: vec![md_acct.summary.id.clone()],
        import_contacts: false,
        extract_imap_account_ids: Vec::new(),
    };
    let res = execute_client_import(&store, &eml_store, &found[0], &sel, &env, true, None, |_| {})
        .expect("import maildir");
    assert_eq!(res.imported_messages, 1);
}

// ---------------------------------------------------------------------------
// Rework Regression Tests (Items 1-12 + Polish)
// ---------------------------------------------------------------------------

#[test]
fn item1_prefs_js_parser_never_panics_on_multibyte_escapes_and_truncation() {
    let tricky_inputs = [
        // `\x` followed by 3-byte UTF-8 Chinese char (previously sliced mid-char & panicked)
        "user_pref(\"a\", \"\\x中文\");",
        // `\u` followed by multi-byte chars (previously sliced mid-char & panicked)
        "user_pref(\"b\", \"\\u中文测试\");",
        // backslash followed by multi-byte char (previously advanced 1 byte & panicked on next char)
        "user_pref(\"c\", \"\\中文\");",
        // truncated escapes at EOF
        "user_pref(\"d\", \"abc\\",
        "user_pref(\"e\", \"\\x4",
        "user_pref(\"f\", \"\\u12",
        "user_pref(\"g\", \"\\uD83D",
        "user_pref(\"h\", \"\\uD83D\\u中\");",
        // valid entry after broken multi-byte entries must still parse
        "user_pref(\"bad1\", \"\\x中文\");\nuser_pref(\"bad2\", \"\\中\");\nuser_pref(\"ok\", \"\\u4E2D\\u6587\");",
    ];
    for input in tricky_inputs {
        let _ = super::mozilla::parse_prefs_js(input);
    }
    let map = super::mozilla::parse_prefs_js(tricky_inputs[8]);
    assert_eq!(map.get_str("ok"), Some("中文"));
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]
    #[test]
    fn item1_prop_parse_prefs_js_never_panics_on_arbitrary_unicode(s in ".*") {
        let wrapped = format!("user_pref(\"k\", \"{s}\");\n{s}");
        let _ = super::mozilla::parse_prefs_js(&wrapped);
    }
}

#[test]
fn item2_external_storage_account_retained_and_explicit_authorization_works() {
    let sb = TestSandbox::new("item2-ext-storage");
    let outside = sb.path().join("ExternalDriveMail");
    fs::create_dir_all(&outside).unwrap();
    fs::write(
        outside.join("Inbox"),
        make_mbox_entry("ext-1", "External Mail", "body on D drive", "0001"),
    )
    .unwrap();
    fs::write(outside.join("ext_sig.html"), "<p>Outside Sig</p>").unwrap();

    let prof = sb.path().join("prof");
    fs::create_dir_all(&prof).unwrap();
    fs::write(
        prof.join("prefs.js"),
        format!(
            r#"
user_pref("mail.accountmanager.accounts", "account1,account2");
user_pref("mail.account.account1.server", "server1");
user_pref("mail.account.account2.server", "server2");
user_pref("mail.account.account2.identities", "id2");

user_pref("mail.server.server1.type", "none");
user_pref("mail.server.server1.name", "Moved Local Folders");
user_pref("mail.server.server1.directory", "{}");

user_pref("mail.server.server2.type", "imap");
user_pref("mail.server.server2.hostname", "imap.example.com");
user_pref("mail.server.server2.socketType", 3);
user_pref("mail.identity.id2.useremail", "ext@example.com");
user_pref("mail.identity.id2.attach_signature", true);
user_pref("mail.identity.id2.sig_file", "{}");
"#,
            outside.to_string_lossy().replace('\\', "\\\\"),
            outside.join("ext_sig.html").to_string_lossy().replace('\\', "\\\\")
        ),
    )
    .unwrap();

    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"))
        .with_available_disk_bytes(50 * 1024 * 1024 * 1024);
    let mut found = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    assert_eq!(found.len(), 1);
    let prof_disc = &mut found[0];

    // Warnings surfaced
    assert!(prof_disc.summary.warnings.iter().any(|w| w == "blocked_unsafe_storage_path"));
    assert!(prof_disc.summary.warnings.iter().any(|w| w == "blocked_unsafe_signature_path"));

    // Local Folders account with external storage is NOT dropped, reads 0 files automatically
    let lf = prof_disc
        .accounts
        .iter()
        .find(|a| a.summary.display_name == "Moved Local Folders")
        .expect("external local folders account must still be listed");
    assert!(lf.summary.external_storage_required);
    assert!(!lf.summary.external_storage_authorized);
    assert!(!lf.summary.has_local_mail);
    assert_eq!(lf.folder_targets.len(), 0);
    let lf_id = lf.summary.id.clone();

    // IMAP external signature skipped flag set
    let imap = prof_disc
        .accounts
        .iter()
        .find(|a| a.summary.source_kind == SourceAccountKind::Imap)
        .unwrap();
    assert!(imap.summary.imap_settings.as_ref().unwrap().external_signature_skipped);

    // Reject symlink/junction as authorized external directory
    #[cfg(windows)]
    {
        let junction = sb.path().join("ExternalJunction");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction.to_string_lossy(),
                &outside.to_string_lossy(),
            ])
            .output()
            .expect("mklink /J");
        assert!(status.status.success());
        let rej = super::authorize_external_account_dir(prof_disc, &lf_id, &junction);
        assert!(rej.is_err(), "symlink/junction must be rejected for external dir");
    }

    // Authorize real external directory for that account only
    let updated = super::authorize_external_account_dir(prof_disc, &lf_id, &outside)
        .expect("authorized external dir");
    let lf_after = updated.accounts.iter().find(|a| a.id == lf_id).unwrap();
    assert!(lf_after.external_storage_required);
    assert!(lf_after.external_storage_authorized);
    assert!(lf_after.has_local_mail);
    assert!(lf_after.default_import_mail);
    assert_eq!(lf_after.folder_count, 1);
    assert!(lf_after.estimated_bytes > 0);

    // Now import succeeds from authorized external folder
    let data_dir = sb.path().join("data");
    let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let eml_store = EmlStore::new(&data_dir).unwrap();
    let sel = ClientImportSelection {
        profile_id: prof_disc.summary.id.clone(),
        import_mail_account_ids: vec![lf_id],
        import_contacts: false,
        extract_imap_account_ids: Vec::new(),
    };
    let res = execute_client_import(&store, &eml_store, prof_disc, &sel, &env, true, None, |_| {})
        .expect("import authorized external folder");
    assert_eq!(res.imported_messages, 1);
}

#[test]
fn item3_extension_named_folders_imported_and_corrupted_msf_folder_reported() {
    let sb = TestSandbox::new("item3-ext-folders");
    let prof = sb.path().join("prof");
    let lf = prof.join("Mail").join("Local Folders");
    fs::create_dir_all(&lf).unwrap();

    // Folders whose names look like common file extensions
    fs::write(
        lf.join("合同.db"),
        make_mbox_entry("ext-db-1", "Contract DB Folder", "body", "0001"),
    )
    .unwrap();
    fs::write(lf.join("合同.db.msf"), "// mork").unwrap();
    fs::write(
        lf.join("Project.log"),
        make_mbox_entry("ext-log-1", "Project Log Folder", "body", "0001"),
    )
    .unwrap();
    fs::write(
        lf.join("v1.txt"),
        make_mbox_entry("ext-txt-1", "V1 Txt Folder", "body", "0001"),
    )
    .unwrap();

    // Non-empty file WITH sibling `.msf` that does NOT start with `From ` -> must fail, not skip!
    fs::write(lf.join("CorruptedBox"), b"NOT AN MBOX HEADER AT ALL\r\n").unwrap();
    fs::write(lf.join("CorruptedBox.msf"), "// mork").unwrap();

    // Forbidden credential file even if someone drops a fake `.msf` beside it -> NEVER opened!
    fs::write(lf.join("logins.json"), b"{\"logins\":[]}").unwrap();
    fs::write(lf.join("logins.json.msf"), "// mork").unwrap();

    // Regular non-mbox file without `.msf` -> ignored
    fs::write(lf.join("random_notes.txt"), "just a plain note").unwrap();

    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"))
        .with_available_disk_bytes(50 * 1024 * 1024 * 1024);
    let found = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    assert_eq!(found.len(), 1);
    let acct = &found[0].accounts[0];

    let folder_names: Vec<&str> = acct
        .folder_targets
        .iter()
        .map(|t| t.folder_path.as_str())
        .collect();
    assert!(folder_names.contains(&"合同.db"), "got {folder_names:?}");
    assert!(folder_names.contains(&"Project.log"), "got {folder_names:?}");
    assert!(folder_names.contains(&"v1.txt"), "got {folder_names:?}");
    assert!(folder_names.contains(&"CorruptedBox"), "got {folder_names:?}");
    assert!(!folder_names.contains(&"logins.json"));
    assert!(!folder_names.contains(&"random_notes.txt"));

    let data_dir = sb.path().join("data");
    let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let eml_store = EmlStore::new(&data_dir).unwrap();
    let sel = ClientImportSelection {
        profile_id: found[0].summary.id.clone(),
        import_mail_account_ids: vec![acct.summary.id.clone()],
        import_contacts: false,
        extract_imap_account_ids: Vec::new(),
    };
    let res = execute_client_import(&store, &eml_store, &found[0], &sel, &env, true, None, |_| {})
        .expect("import");
    assert_eq!(res.imported_messages, 3);
    assert_eq!(res.failed_folders.len(), 1);
    assert_eq!(res.failed_folders[0].folder_name, "CorruptedBox");
    assert_eq!(res.failed_folders[0].reason, "invalid_mbox_header");
}

#[test]
fn item4_failed_single_messages_separated_from_failed_folders() {
    let sb = TestSandbox::new("item4-failed-msgs");
    let mbox = sb.path().join("MixedFolder");
    let mut raw = String::new();
    raw.push_str(&make_mbox_entry("ok-m1", "Small OK", "short", "0001"));
    raw.push_str(&make_mbox_entry(
        "too-big-m2",
        "Huge Message",
        &format!("{}\r\n", "X".repeat(100)).repeat(30),
        "0001",
    ));
    raw.push_str(&make_mbox_entry("ok-m3", "Small OK 2", "short2", "0001"));
    fs::write(&mbox, raw).unwrap();

    let data_dir = sb.path().join("data");
    let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let eml_store = EmlStore::new(&data_dir).unwrap();
    let targets = vec![FolderImportTarget {
        path: mbox,
        folder_path: "ArchiveBox".to_string(),
        is_maildir: false,
        corrupted_reason: None,
    }];
    let opts = ImportOptions {
        archive_account_id: Some("archive_item4".to_string()),
        archive_name: "Item4".to_string(),
        dedup_scope: DedupScope::Folder,
        continue_on_folder_error: true,
        max_message_bytes: 2048,
        ..ImportOptions::default()
    };

    let mut progress_seen_failed_msgs = 0usize;
    let mut progress_seen_failed_folders = 0usize;
    let outcome = import_folder_targets_controlled(&store, &eml_store, &targets, &opts, None, |p| {
        progress_seen_failed_msgs = progress_seen_failed_msgs.max(p.failed_messages);
        progress_seen_failed_folders = progress_seen_failed_folders.max(p.failed_folders);
    })
    .unwrap();

    assert_eq!(outcome.stats.imported, 2);
    assert_eq!(outcome.failed_folders.len(), 0);
    assert_eq!(outcome.failed_messages_count, 1);
    assert_eq!(outcome.failed_messages.len(), 1);
    assert_eq!(outcome.failed_messages[0].folder_name, "ArchiveBox");
    assert_eq!(outcome.failed_messages[0].reason, "message_too_large");
    assert_eq!(outcome.failed_messages[0].count, 1);
    assert_eq!(progress_seen_failed_msgs, 1);
    assert_eq!(progress_seen_failed_folders, 0);
}

#[test]
fn item6_per_folder_dedup_keeps_distinct_same_second_messages_and_dedups_repeat() {
    let sb = TestSandbox::new("item6-dedup");
    let mbox = sb.path().join("Alerts");
    // Two distinct notifications with identical Subject and identical Date (same second)
    // but DIFFERENT Message-IDs -> BOTH must be imported!
    let m1 = "From alerts@example.com Fri Dec 20 08:00:00 2026\n\
From: alerts@example.com\r\n\
To: user@example.com\r\n\
Subject: System Alert\r\n\
Date: Fri, 20 Dec 2026 08:00:00 +0000\r\n\
Message-ID: <alert-001@example.com>\r\n\
\r\n\
Alert body #1\r\n\n";
    let m2 = "From alerts@example.com Fri Dec 20 08:00:00 2026\n\
From: alerts@example.com\r\n\
To: user@example.com\r\n\
Subject: System Alert\r\n\
Date: Fri, 20 Dec 2026 08:00:00 +0000\r\n\
Message-ID: <alert-002@example.com>\r\n\
\r\n\
Alert body #2\r\n\n";
    // Two messages WITHOUT Message-ID, same subject & timestamp, DIFFERENT body/sender -> BOTH imported!
    let m3 = "From a@example.com Fri Dec 20 08:00:00 2026\n\
From: a@example.com\r\n\
To: user@example.com\r\n\
Subject: No ID Notice\r\n\
Date: Fri, 20 Dec 2026 08:00:00 +0000\r\n\
\r\n\
First no-id content\r\n\n";
    let m4 = "From b@example.com Fri Dec 20 08:00:00 2026\n\
From: b@example.com\r\n\
To: user@example.com\r\n\
Subject: No ID Notice\r\n\
Date: Fri, 20 Dec 2026 08:00:00 +0000\r\n\
\r\n\
Second no-id content\r\n\n";

    fs::write(&mbox, format!("{m1}{m2}{m3}{m4}")).unwrap();

    let data_dir = sb.path().join("data");
    let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let eml_store = EmlStore::new(&data_dir).unwrap();
    let targets = vec![FolderImportTarget {
        path: mbox,
        folder_path: "Alerts".to_string(),
        is_maildir: false,
        corrupted_reason: None,
    }];
    let opts = ImportOptions {
        archive_account_id: Some("archive_item6".to_string()),
        archive_name: "Item6".to_string(),
        dedup_scope: DedupScope::Folder,
        continue_on_folder_error: true,
        ..ImportOptions::default()
    };

    let first =
        import_folder_targets_controlled(&store, &eml_store, &targets, &opts, None, |_| {}).unwrap();
    assert_eq!(first.stats.imported, 4, "all 4 distinct messages must be kept");
    assert_eq!(first.stats.skipped_duplicates, 0);

    // Repeat import -> 0 new, all 4 skipped as duplicates!
    let second =
        import_folder_targets_controlled(&store, &eml_store, &targets, &opts, None, |_| {}).unwrap();
    assert_eq!(second.stats.imported, 0);
    assert_eq!(second.stats.skipped_duplicates, 4);
}

#[test]
fn item7_tb102_vcard_property_imports_third_email_phones_title_and_notes() {
    let sb = TestSandbox::new("item7-vcard");
    let prof = sb.path().join("prof");
    fs::create_dir_all(&prof).unwrap();
    let ab_path = prof.join("abook.sqlite");
    let conn = Connection::open(&ab_path).unwrap();
    conn.execute(
        "CREATE TABLE properties (card TEXT, name TEXT, value TEXT)",
        [],
    )
    .unwrap();
    // TB 102+ card where 3rd email, TEL, TITLE, and NOTE exist ONLY inside `_vCard`
    let vcard = "BEGIN:VCARD\r\n\
VERSION:4.0\r\n\
FN:Alice Zhang\r\n\
ORG:Acme Corp\r\n\
TITLE:Principal Engineer\r\n\
TEL;TYPE=cell:+86-138-0000-1111\r\n\
EMAIL;TYPE=work:alice.work@example.com\r\n\
EMAIL;TYPE=home:alice.home@example.com\r\n\
EMAIL;TYPE=other:alice.third@example.com\r\n\
NOTE:Only stored in vCard\r\n\
END:VCARD\r\n";
    conn.execute(
        "INSERT INTO properties (card, name, value) VALUES ('c1', 'DisplayName', 'Alice Zhang')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO properties (card, name, value) VALUES ('c1', 'PrimaryEmail', 'alice.work@example.com')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO properties (card, name, value) VALUES ('c1', '_vCard', ?1)",
        [vcard],
    )
    .unwrap();
    drop(conn);

    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"));
    let found = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    assert_eq!(found.len(), 1);
    let contacts = &found[0].parsed_contacts;
    let emails: Vec<&str> = contacts.iter().map(|c| c.email.as_str()).collect();
    assert_eq!(emails.len(), 3, "must import 1st, 2nd, and 3rd email: {emails:?}");
    assert!(emails.contains(&"alice.work@example.com"));
    assert!(emails.contains(&"alice.home@example.com"));
    assert!(emails.contains(&"alice.third@example.com"));
    for c in contacts {
        assert_eq!(c.display_name, "Alice Zhang");
        assert!(c.notes.contains("+86-138-0000-1111"), "missing phone: {}", c.notes);
        assert!(c.notes.contains("Principal Engineer"), "missing title: {}", c.notes);
        assert!(c.notes.contains("Only stored in vCard"), "missing note: {}", c.notes);
    }
}

#[test]
fn item10_and_polish2_archive_id_stable_across_rename_and_locale_switch() {
    let sb = TestSandbox::new("item10-stable-id");
    let prof = sb.path().join("prof");
    let imap_dir = prof.join("ImapMail").join("imap.example.com");
    fs::create_dir_all(&imap_dir).unwrap();
    fs::write(
        imap_dir.join("INBOX"),
        make_mbox_entry("st-1", "Stable Msg", "body", "0001"),
    )
    .unwrap();
    fs::write(
        prof.join("prefs.js"),
        r#"
user_pref("mail.accountmanager.accounts", "account1");
user_pref("mail.account.account1.server", "server1");
user_pref("mail.account.account1.identities", "id1");
user_pref("mail.server.server1.type", "imap");
user_pref("mail.server.server1.name", "Old Account Name");
user_pref("mail.server.server1.hostname", "imap.example.com");
user_pref("mail.server.server1.socketType", 3);
user_pref("mail.server.server1.directory-rel", "[ProfD]ImapMail/imap.example.com");
user_pref("mail.identity.id1.useremail", "u@example.com");
"#,
    )
    .unwrap();

    let data_dir = sb.path().join("data");
    let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let eml_store = EmlStore::new(&data_dir).unwrap();
    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"))
        .with_available_disk_bytes(50 * 1024 * 1024 * 1024);

    // Run 1 (Chinese locale, "Old Account Name")
    let found1 = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    let sel1 = ClientImportSelection {
        profile_id: found1[0].summary.id.clone(),
        import_mail_account_ids: vec![found1[0].accounts[0].summary.id.clone()],
        import_contacts: false,
        extract_imap_account_ids: Vec::new(),
    };
    let res1 = execute_client_import(&store, &eml_store, &found1[0], &sel1, &env, true, None, |_| {})
        .unwrap();
    assert_eq!(res1.imported_messages, 1);
    assert!(res1.archives[0].archive_name.contains("(离线归档)"));

    // Rename account in prefs.js AND switch UI locale to English
    fs::write(
        prof.join("prefs.js"),
        r#"
user_pref("mail.accountmanager.accounts", "account1");
user_pref("mail.account.account1.server", "server1");
user_pref("mail.account.account1.identities", "id1");
user_pref("mail.server.server1.type", "imap");
user_pref("mail.server.server1.name", "Renamed Account Name");
user_pref("mail.server.server1.hostname", "imap.example.com");
user_pref("mail.server.server1.socketType", 3);
user_pref("mail.server.server1.directory-rel", "[ProfD]ImapMail/imap.example.com");
user_pref("mail.identity.id1.useremail", "u@example.com");
"#,
    )
    .unwrap();
    let found2 = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    let sel2 = ClientImportSelection {
        profile_id: found2[0].summary.id.clone(),
        import_mail_account_ids: vec![found2[0].accounts[0].summary.id.clone()],
        import_contacts: false,
        extract_imap_account_ids: Vec::new(),
    };
    let res2 = execute_client_import(&store, &eml_store, &found2[0], &sel2, &env, false, None, |_| {})
        .unwrap();
    assert_eq!(
        res1.archives[0].archive_account_id,
        res2.archives[0].archive_account_id,
        "archive ID must not change when account is renamed or locale switches"
    );
    assert_eq!(res2.imported_messages, 0);
    assert_eq!(res2.skipped_duplicates, 1);
    assert!(res2.archives[0].archive_name.contains("(Offline Archive)"));
}

#[test]
fn item12_signature_sanitization_and_distinct_smtp_username() {
    let sb = TestSandbox::new("item12-sig-smtp");
    let prof = sb.path().join("prof");
    fs::create_dir_all(&prof).unwrap();
    fs::write(
        prof.join("prefs.js"),
        r#"
user_pref("mail.accountmanager.accounts", "account1");
user_pref("mail.account.account1.server", "server1");
user_pref("mail.account.account1.identities", "id1");

user_pref("mail.server.server1.type", "imap");
user_pref("mail.server.server1.hostname", "imap.example.com");
user_pref("mail.server.server1.port", 993);
user_pref("mail.server.server1.socketType", 3);
user_pref("mail.server.server1.userName", "imap-user");

user_pref("mail.identity.id1.useremail", "u@example.com");
user_pref("mail.identity.id1.smtpServer", "smtp1");
user_pref("mail.identity.id1.htmlSigFormat", true);
user_pref("mail.identity.id1.htmlSigText", "<div onclick=\"alert(1)\"><script>evil()</script><p>Regards, <b>Team</b></p><img src=\"https://tracker.example.com/px.gif\"><img src=\"file:///C:/secret.png\"></div>");

user_pref("mail.smtpserver.smtp1.hostname", "smtp.example.com");
user_pref("mail.smtpserver.smtp1.port", 465);
user_pref("mail.smtpserver.smtp1.try_ssl", 3);
user_pref("mail.smtpserver.smtp1.username", "smtp-relay-user");
"#,
    )
    .unwrap();

    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"));
    let found = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    let imap = found[0].accounts[0].summary.imap_settings.as_ref().unwrap();
    assert_eq!(imap.username, "imap-user");
    assert_eq!(imap.smtp_username.as_deref(), Some("smtp-relay-user"));
    let html = imap.signature_html.as_deref().unwrap();
    assert!(html.contains("Regards,"));
    assert!(!html.contains("<script"));
    assert!(!html.contains("onclick"));
    assert!(!html.contains("tracker.example.com"));
    assert!(!html.contains("file:///"));
    assert!(!html.contains("src=\"http"));
    assert!(!html.contains("src=\"file"));
    assert_eq!(
        rustyfox_core::signature::count_missing_signature_images(html),
        2,
        "remote and out-of-profile file:// images should become missing-image placeholders: {html}"
    );
}

#[test]
fn mozilla_import_preserves_rich_signature_and_inlines_only_in_profile_images() {
    let sb = TestSandbox::new("rich-sig-import");
    let prof = sb.path().join("prof");
    let sig_dir = prof.join("signatures");
    fs::create_dir_all(&sig_dir).unwrap();

    // Minimal valid 120x40 PNG
    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&120u32.to_be_bytes());
    png.extend_from_slice(&40u32.to_be_bytes());
    png.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
    png.extend_from_slice(&0u32.to_be_bytes());
    png.extend_from_slice(b"IEND");
    png.extend_from_slice(&[0xAE, 0x42, 0x60, 0x82]);

    fs::write(sig_dir.join("logo.png"), &png).unwrap();
    // Outside-profile file that traversal must never read
    fs::write(sb.path().join("outside.png"), &png).unwrap();

    let sig_html = r##"<div class="moz-signature"><table cellpadding="0" cellspacing="0" border="0"><tr><td valign="top"><img src="logo.png" width="120" height="40" alt="Northstar"></td><td style="padding-left:12px; color:#112233;"><b>Lin Chen</b><br><img src="../../outside.png" width="32" height="32" alt="Escape"><img src="https://cdn.example.com/banner.png" width="100" height="20" alt="Remote"></td></tr></table></div>"##;
    fs::write(sig_dir.join("business.html"), sig_html).unwrap();

    fs::write(
        prof.join("prefs.js"),
        r#"
user_pref("mail.accountmanager.accounts", "account1");
user_pref("mail.account.account1.server", "server1");
user_pref("mail.account.account1.identities", "id1");
user_pref("mail.server.server1.type", "imap");
user_pref("mail.server.server1.hostname", "imap.example.com");
user_pref("mail.server.server1.port", 993);
user_pref("mail.server.server1.socketType", 3);
user_pref("mail.identity.id1.useremail", "lin@northstar.example.com");
user_pref("mail.identity.id1.attach_signature", true);
user_pref("mail.identity.id1.sig_file-rel", "[ProfD]signatures/business.html");
"#,
    )
    .unwrap();

    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"));
    let found = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    let imap = found[0].accounts[0].summary.imap_settings.as_ref().unwrap();
    let html = imap.signature_html.as_deref().expect("rich signature html");
    assert!(html.contains("data:image/png;base64,"), "in-profile logo must be embedded");
    assert!(html.contains(r#"width="120""#));
    assert!(html.contains(r#"height="40""#));
    assert!(html.contains("padding-left:12px") || html.contains("padding-left: 12px"));
    assert!(!html.contains("moz-signature"));
    assert!(!html.contains("outside.png"));
    assert!(!html.contains("cdn.example.com"));
    assert_eq!(rustyfox_core::signature::count_missing_signature_images(html), 2);
    assert!(imap.signature_text.contains("Lin Chen"));
}

#[test]
fn mozilla_import_handles_chinese_signature_paths_word_styles_and_tel_without_panic() {
    let sb = TestSandbox::new("rich-sig-cn");
    let prof = sb.path().join("prof");
    let sig_dir = prof.join("signatures");
    let assets_dir = sig_dir.join("签名.files");
    fs::create_dir_all(&assets_dir).unwrap();

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&80u32.to_be_bytes());
    png.extend_from_slice(&28u32.to_be_bytes());
    png.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
    png.extend_from_slice(&0u32.to_be_bytes());
    png.extend_from_slice(b"IEND");
    png.extend_from_slice(&[0xAE, 0x42, 0x60, 0x82]);

    fs::write(assets_dir.join("图片1.png"), &png).unwrap();

    let sig_html = r##"<!doctype html><html><head><style><!--
p.MsoNormal { margin: 0cm; font-size: 10pt; color: #1f4e79; }
--></style></head><body><p class="MsoNormal"><b>张三</b></p><img src="签名.files/图片1.png" width="80" height="28" alt="徽标"><a href="tel:+86 10-5550-0142">电话</a></body></html>"##;
    fs::write(sig_dir.join("中文签名.html"), sig_html).unwrap();

    fs::write(
        prof.join("prefs.js"),
        r#"
user_pref("mail.accountmanager.accounts", "account1");
user_pref("mail.account.account1.server", "server1");
user_pref("mail.account.account1.identities", "id1");
user_pref("mail.server.server1.type", "imap");
user_pref("mail.server.server1.hostname", "imap.example.com");
user_pref("mail.server.server1.port", 993);
user_pref("mail.server.server1.socketType", 3);
user_pref("mail.identity.id1.useremail", "zhang@northstar.example.com");
user_pref("mail.identity.id1.attach_signature", true);
user_pref("mail.identity.id1.sig_file-rel", "[ProfD]signatures/中文签名.html");
"#,
    )
    .unwrap();

    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"));
    let found = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    let imap = found[0].accounts[0].summary.imap_settings.as_ref().unwrap();
    let html = imap.signature_html.as_deref().expect("chinese rich signature html");
    assert!(html.contains("<b>张三</b>"), "single-letter tag + CJK preserved: {html}");
    assert!(html.contains("margin:0cm") && html.contains("font-size:10pt"), "Word style inlined: {html}");
    assert!(html.contains("data:image/png;base64,"), "Chinese relative image path embedded: {html}");
    assert!(html.contains(r#"href="tel:+86 10-5550-0142""#), "tel link preserved: {html}");
    assert_eq!(rustyfox_core::signature::count_missing_signature_images(html), 0);
}

#[test]
fn item9_mid_import_fatal_error_preserves_committed_count_and_pending_accounts() {
    let sb = TestSandbox::new("item9-fatal-mid");
    let prof = sb.path().join("prof");
    let lf = prof.join("Mail").join("Local Folders");
    fs::create_dir_all(&lf).unwrap();
    fs::write(
        lf.join("01_First"),
        make_mbox_entry("f1", "First Good", "body1", "0001"),
    )
    .unwrap();
    fs::write(
        lf.join("02_Second"),
        make_mbox_entry("f2", "Second Triggers Fatal", "body2", "0001"),
    )
    .unwrap();
    fs::write(
        prof.join("prefs.js"),
        r#"
user_pref("mail.accountmanager.accounts", "account1,account2");
user_pref("mail.account.account1.server", "server1");
user_pref("mail.account.account2.server", "server2");
user_pref("mail.account.account2.identities", "id2");

user_pref("mail.server.server1.type", "none");
user_pref("mail.server.server1.name", "Local Folders");
user_pref("mail.server.server1.directory-rel", "[ProfD]Mail/Local Folders");

user_pref("mail.server.server2.type", "imap");
user_pref("mail.server.server2.hostname", "imap.example.com");
user_pref("mail.server.server2.socketType", 3);
user_pref("mail.identity.id2.useremail", "keep@example.com");
"#,
    )
    .unwrap();

    let data_dir = sb.path().join("data");
    let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let eml_store = EmlStore::new(&data_dir).unwrap();
    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"))
        .with_available_disk_bytes(50 * 1024 * 1024 * 1024);

    let found = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    let lf_acct = found[0]
        .accounts
        .iter()
        .find(|a| a.summary.source_kind == SourceAccountKind::LocalFolders)
        .unwrap();
    let imap_acct = found[0]
        .accounts
        .iter()
        .find(|a| a.summary.source_kind == SourceAccountKind::Imap)
        .unwrap();

    // Place a regular file blocking creation of the `02_Second` Mail subdirectory so folder 1
    // commits cleanly and folder 2 hits a fatal target write I/O error!
    let archive_id = stable_archive_account_id(
        found[0].summary.client_kind,
        &found[0].profile_identity,
        &lf_acct.stable_key,
    );
    let blocker_parent = eml_store.mail_root().join(&archive_id);
    fs::create_dir_all(&blocker_parent).unwrap();
    fs::write(blocker_parent.join("02_Second"), b"blocker file").unwrap();

    let sel = ClientImportSelection {
        profile_id: found[0].summary.id.clone(),
        import_mail_account_ids: vec![lf_acct.summary.id.clone()],
        import_contacts: false,
        extract_imap_account_ids: vec![imap_acct.summary.id.clone()],
    };
    let res = execute_client_import(&store, &eml_store, &found[0], &sel, &env, true, None, |_| {})
        .expect("fatal mid-import error must return partial ClientImportResult");

    assert!(res.fatal_error.is_some(), "expected fatal_error to be set");
    assert_eq!(res.imported_messages, 1, "committed message from folder 1 must be preserved");
    assert_eq!(res.pending_accounts.len(), 1, "pending accounts must still be returned");
    assert_eq!(res.pending_accounts[0].email, "keep@example.com");
    assert_eq!(store.search_messages("", 20).unwrap().len(), 1);
    assert_eq!(count_eml_files_on_disk(&eml_store.mail_root()), 1);
}

#[test]
fn discovery_and_import_share_relaxed_first_line_mbox_rule() {
    let sb = TestSandbox::new("relaxed-discovery");
    let prof = sb.path().join("prof");
    let lf = prof.join("Mail").join("Local Folders");
    fs::create_dir_all(&lf).unwrap();

    // Bare `From \r\n` folder with `.msf` must be accepted (NOT flagged as corrupted!)
    fs::write(
        lf.join("BareFrom"),
        "From \r\nFrom: a@example.com\r\nSubject: Bare One\r\nMessage-ID: <bf1@example.com>\r\n\r\nHi 1\r\n\r\n\
         From \r\nFrom: b@example.com\r\nSubject: Bare Two\r\nMessage-ID: <bf2@example.com>\r\n\r\nHi 2\r\n",
    )
    .unwrap();
    fs::write(lf.join("BareFrom.msf"), "// mork").unwrap();

    // Non-standard date `From - 2024` folder with `.msf` must also be accepted
    fs::write(
        lf.join("NonStdDate"),
        "From - 2024-01-01\nFrom: c@example.com\nSubject: NonStd\nMessage-ID: <ns1@example.com>\n\nHi 3\n",
    )
    .unwrap();
    fs::write(lf.join("NonStdDate.msf"), "// mork").unwrap();

    // Non-`From ` file with `.msf` must still be flagged as corrupted
    fs::write(lf.join("StillBad"), b"NOT MBOX CONTENT\r\n").unwrap();
    fs::write(lf.join("StillBad.msf"), "// mork").unwrap();

    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"))
        .with_available_disk_bytes(50 * 1024 * 1024 * 1024);
    let found = inspect_manual_profile_dir(&prof, &env, &HashSet::new());
    assert_eq!(found.len(), 1);
    let acct = &found[0].accounts[0];

    let data_dir = sb.path().join("data");
    let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let eml_store = EmlStore::new(&data_dir).unwrap();
    let sel = ClientImportSelection {
        profile_id: found[0].summary.id.clone(),
        import_mail_account_ids: vec![acct.summary.id.clone()],
        import_contacts: false,
        extract_imap_account_ids: Vec::new(),
    };
    let res = execute_client_import(&store, &eml_store, &found[0], &sel, &env, true, None, |_| {})
        .expect("import relaxed mbox folders");
    assert_eq!(res.imported_messages, 3);
    assert_eq!(res.failed_folders.len(), 1);
    assert_eq!(res.failed_folders[0].folder_name, "StillBad");
    assert_eq!(res.failed_folders[0].reason, "invalid_mbox_header");
}

#[test]
fn mork_folder_name_parser_handles_truncated_delimiters_without_panic() {
    let malformed_cases: &[&[u8]] = &[
        b"<",
        b"abc<",
        b"<<",
        b"<(a=c)(80=folderName)",
        b"<\\",
        b"(",
        b"(\\",
        b"<(a=c)(80=folderName)>(^80=OK)<",
    ];
    for case in malformed_cases {
        let _ = extract_mork_folder_name(case);
    }
    assert_eq!(
        extract_mork_folder_name(b"<(a=c)(80=folderName)>(^80=OK)<").as_deref(),
        Some("OK")
    );
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(256))]
    #[test]
    fn prop_extract_mork_folder_name_never_panics_on_arbitrary_bytes(
        raw in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..512)
    ) {
        let _ = extract_mork_folder_name(&raw);
    }
}

#[test]
fn manual_profiles_ini_stays_within_selected_dir_while_auto_discovery_allows_local_absolute_only() {
    let sb = TestSandbox::new("profiles-ini-boundaries");
    let outside_prof = sb.path().join("outside_prof");
    let outside_lf = outside_prof.join("Mail").join("Local Folders");
    fs::create_dir_all(&outside_lf).unwrap();
    fs::write(
        outside_lf.join("Inbox"),
        make_mbox_entry("out-1", "Outside Secret", "must not escape", "0001"),
    )
    .unwrap();
    fs::write(outside_prof.join("prefs.js"), "").unwrap();

    // Case A: Manual selection (`inspect_manual_profile_dir`) with `profiles.ini`
    let picked = sb.path().join("picked_root");
    let inside_prof = picked.join("Profiles").join("inside.default");
    let inside_lf = inside_prof.join("Mail").join("Local Folders");
    fs::create_dir_all(&inside_lf).unwrap();
    fs::write(
        inside_lf.join("Inbox"),
        make_mbox_entry("in-1", "Inside Mail", "allowed inside picked dir", "0001"),
    )
    .unwrap();
    fs::write(inside_prof.join("prefs.js"), "").unwrap();

    fs::write(
        picked.join("profiles.ini"),
        format!(
            "[Profile0]\nName=Escaped\nIsRelative=0\nPath={}\n\n\
             [Profile1]\nName=ContainedAbs\nIsRelative=0\nPath={}\n",
            outside_prof.to_string_lossy(),
            inside_prof.to_string_lossy()
        ),
    )
    .unwrap();

    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"));
    let manual_found = inspect_manual_profile_dir(&picked, &env, &HashSet::new());
    assert!(
        !manual_found.iter().any(|p| p.summary.profile_name == "Escaped"),
        "manual inspect_directory must reject IsRelative=0 outside selected directory"
    );
    assert!(
        manual_found
            .iter()
            .any(|p| p.summary.profile_name == "ContainedAbs"),
        "manual inspect_directory should still accept IsRelative=0 contained inside selected directory"
    );

    // Case B: Auto-discovery (`discover_clients`) preserves local absolute paths (`IsRelative=0`),
    // while rejecting UNC and device paths in `profiles.ini`.
    let appdata = sb.path().join("appdata");
    let tb_root = appdata.join("Thunderbird");
    fs::create_dir_all(&tb_root).unwrap();
    let local_abs_prof = sb.path().join("custom_local_profile");
    let local_abs_lf = local_abs_prof.join("Mail").join("Local Folders");
    fs::create_dir_all(&local_abs_lf).unwrap();
    fs::write(
        local_abs_lf.join("Inbox"),
        make_mbox_entry("abs-1", "Custom Local", "local absolute ok", "0001"),
    )
    .unwrap();
    fs::write(local_abs_prof.join("prefs.js"), "").unwrap();

    let local_abs_str = local_abs_prof.to_string_lossy();
    let unc_loopback = local_abs_str
        .strip_prefix("C:\\")
        .or_else(|| local_abs_str.strip_prefix("c:\\"))
        .map(|rest| format!(r"\\127.0.0.1\C$\{rest}"))
        .unwrap_or_else(|| r"\\127.0.0.1\C$\nonexistent".to_string());

    fs::write(
        tb_root.join("profiles.ini"),
        format!(
            "[Profile0]\nName=LocalAbs\nIsRelative=0\nPath={}\n\n\
             [Profile1]\nName=UncPath\nIsRelative=0\nPath={}\n\n\
             [Profile2]\nName=DevicePath\nIsRelative=0\nPath=\\\\.\\{}\n",
            local_abs_prof.to_string_lossy(),
            unc_loopback,
            local_abs_prof.to_string_lossy()
        ),
    )
    .unwrap();

    let auto_env = DiscoveryEnvironment::with_roots(appdata);
    let auto_found = discover_clients(&auto_env, &HashSet::new());
    assert!(
        auto_found.iter().any(|p| p.summary.profile_name == "LocalAbs"),
        "auto-discovery must preserve normal local IsRelative=0 absolute paths"
    );
    assert!(
        !auto_found.iter().any(|p| p.summary.profile_name == "UncPath"),
        "auto-discovery must reject UNC paths from profiles.ini"
    );
    assert!(
        !auto_found.iter().any(|p| p.summary.profile_name == "DevicePath"),
        "auto-discovery must reject Windows device paths from profiles.ini"
    );
}

#[test]
fn verify_profile_dir_rejects_unc_and_device_paths_while_manual_share_picker_stays_compatible() {
    let sb = TestSandbox::new("unc-and-device-guard");
    let prof = sb.path().join("share_prof");
    let lf = prof.join("Mail").join("Local Folders");
    fs::create_dir_all(&lf).unwrap();
    fs::write(
        lf.join("Inbox"),
        make_mbox_entry("unc-1", "Share Mail", "from loopback share", "0001"),
    )
    .unwrap();
    fs::write(prof.join("prefs.js"), "").unwrap();

    let unc_candidates = [
        r"\\127.0.0.1\C$\Windows",
        r"\\?\UNC\127.0.0.1\C$\Windows",
        "//127.0.0.1/C$/Windows",
        r"\\.\C:\Windows",
        r"\\?\GlobalRoot\Device\HarddiskVolume1",
    ];
    for candidate in unc_candidates {
        let res = super::verify_profile_dir_not_symlink(Path::new(candidate));
        assert!(
            res.is_err(),
            "verify_profile_dir_not_symlink must reject UNC/device path: {candidate}"
        );
    }

    // If loopback admin share `\\127.0.0.1\C$\...` is reachable on this machine, verify that a
    // user-selected network share in manual inspection still works cleanly.
    #[cfg(windows)]
    {
        let prof_str = prof.to_string_lossy();
        if let Some(rest) = prof_str
            .strip_prefix("C:\\")
            .or_else(|| prof_str.strip_prefix("c:\\"))
        {
            let loopback_share = PathBuf::from(format!(r"\\127.0.0.1\C$\{rest}"));
            if fs::metadata(&loopback_share).is_ok() {
                let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"));
                let found = inspect_manual_profile_dir(&loopback_share, &env, &HashSet::new());
                assert_eq!(
                    found.len(),
                    1,
                    "user-selected UNC network share should remain importable via manual picker"
                );
            } else {
                eprintln!("skipping live loopback share check: admin share unavailable");
            }
        }
    }
}

#[cfg(windows)]
fn query_windows_short_path(path: &Path) -> Option<PathBuf> {
    use std::os::windows::process::CommandExt;

    // Query the Windows 8.3 short path via `cmd.exe`'s `%~sI` (backed by `GetShortPathNameW`)
    // without requiring `unsafe` (`rustyfox-storage` enforces `#![forbid(unsafe_code)]`).
    // Use `raw_arg` so Rust does not double-quote the `for %I in (...)` command line.
    let output = std::process::Command::new("cmd")
        .env("RF_SHORT_TARGET", path.as_os_str())
        .raw_arg(r#"/C for %I in ("%RF_SHORT_TARGET%") do @echo %~sI"#)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(PathBuf::from(text))
    }
}

#[cfg(windows)]
#[test]
fn resolve_jailed_path_handles_windows_8dot3_short_paths_inside_and_outside() {
    let sb = TestSandbox::new("jailed-8dot3-shortpath-boundaries");
    let picked = sb.path().join("long_selected_root_for_shortpath_test");
    let inside_prof = picked
        .join("long_profiles_container_dir")
        .join("long_inside_profile_default");
    let inside_lf = inside_prof.join("Mail").join("Local Folders");
    fs::create_dir_all(&inside_lf).unwrap();
    fs::write(
        inside_lf.join("Inbox"),
        make_mbox_entry("sp-in-1", "Short Inside", "inside via 8.3", "0001"),
    )
    .unwrap();
    fs::write(inside_prof.join("prefs.js"), "").unwrap();

    let outside_prof = sb.path().join("long_outside_secret_for_shortpath_test");
    let outside_lf = outside_prof.join("Mail").join("Local Folders");
    fs::create_dir_all(&outside_lf).unwrap();
    fs::write(
        outside_lf.join("Inbox"),
        make_mbox_entry("sp-out-1", "Short Outside", "outside via 8.3", "0001"),
    )
    .unwrap();
    fs::write(outside_prof.join("prefs.js"), "").unwrap();

    let short_inside = query_windows_short_path(&inside_prof);
    let short_outside = query_windows_short_path(&outside_prof);
    let (Some(short_inside), Some(short_outside)) = (short_inside, short_outside) else {
        eprintln!(
            "SKIPPED: GetShortPathNameW unavailable on this volume for {}",
            inside_prof.display()
        );
        return;
    };

    let has_8dot3 = short_inside.to_string_lossy().contains('~')
        && short_outside.to_string_lossy().contains('~')
        && !short_inside
            .to_string_lossy()
            .eq_ignore_ascii_case(&inside_prof.to_string_lossy())
        && !short_outside
            .to_string_lossy()
            .eq_ignore_ascii_case(&outside_prof.to_string_lossy());
    if !has_8dot3 {
        eprintln!(
            "SKIPPED: volume has Windows 8.3 short names disabled (long={}, short={})",
            inside_prof.display(),
            short_inside.display()
        );
        return;
    }

    let canon_picked = fs::canonicalize(&picked).unwrap();
    let canon_inside = fs::canonicalize(&inside_prof).unwrap();

    // 1. Short-name absolute path inside selected directory -> accepted.
    let resolved = super::resolve_jailed_path(&canon_picked, &short_inside)
        .expect("8.3 short path inside jail_root must be accepted");
    assert_eq!(resolved, canon_inside);

    // 2. Short-name absolute path outside selected directory -> rejected.
    let err_out = super::resolve_jailed_path(&canon_picked, &short_outside)
        .expect_err("8.3 short path outside jail_root must be rejected");
    assert!(
        err_out.contains("outside"),
        "expected outside boundary error, got: {err_out}"
    );

    // 3. Non-existent target under short-name inside vs outside.
    let err_inside_missing = super::resolve_jailed_path(
        &canon_picked,
        &short_inside.join("future_subdir").join("missing.txt"),
    )
    .expect_err("non-existent inside target must report missing");
    assert!(
        err_inside_missing.contains("missing"),
        "expected missing error for in-jail non-existent target, got: {err_inside_missing}"
    );

    let err_outside_missing = super::resolve_jailed_path(
        &canon_picked,
        &short_outside.join("future_subdir").join("missing.txt"),
    )
    .expect_err("non-existent outside target must report outside");
    assert!(
        err_outside_missing.contains("outside"),
        "expected outside boundary error for out-of-jail non-existent target, got: {err_outside_missing}"
    );

    // 4. End-to-end manual profiles.ini with IsRelative=0 short paths.
    fs::write(
        picked.join("profiles.ini"),
        format!(
            "[Profile0]\nName=ShortOutside\nIsRelative=0\nPath={}\n\n\
             [Profile1]\nName=ShortInside\nIsRelative=0\nPath={}\n",
            short_outside.to_string_lossy(),
            short_inside.to_string_lossy()
        ),
    )
    .unwrap();
    let env = DiscoveryEnvironment::with_roots(sb.path().join("unused"));
    let found = inspect_manual_profile_dir(&picked, &env, &HashSet::new());
    assert!(
        found.iter().any(|p| p.summary.profile_name == "ShortInside"),
        "manual inspect_directory must accept IsRelative=0 8.3 short path inside selected dir"
    );
    assert!(
        !found.iter().any(|p| p.summary.profile_name == "ShortOutside"),
        "manual inspect_directory must reject IsRelative=0 8.3 short path outside selected dir"
    );
}

#[test]
fn resolve_jailed_path_guards_case_nonexistent_sibling_junction_and_non_network_unc() {
    let sb = TestSandbox::new("jailed-path-security-matrix");
    let picked = sb.path().join("picked_root");
    let inside_prof = picked.join("Profiles").join("Inside.Default");
    fs::create_dir_all(&inside_prof).unwrap();
    let inside_file = inside_prof.join("prefs.js");
    fs::write(&inside_file, "").unwrap();

    // Sibling with identical string prefix (`picked_root2` starts with `picked_root`).
    let sibling = sb.path().join("picked_root2");
    let sibling_prof = sibling.join("Profiles").join("Sneaky.Default");
    fs::create_dir_all(&sibling_prof).unwrap();
    fs::write(sibling_prof.join("prefs.js"), "").unwrap();

    let outside = sb.path().join("outside_secret");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "top-secret").unwrap();

    let canon_picked = fs::canonicalize(&picked).unwrap();
    let canon_inside_file = fs::canonicalize(&inside_file).unwrap();

    // 1. Different case on Windows (drive letter + directory + filename).
    #[cfg(windows)]
    {
        let mixed_case_str = inside_file
            .to_string_lossy()
            .replace("C:\\", "c:\\")
            .replace("picked_root", "PICKED_ROOT")
            .replace("Profiles", "pRoFiLeS")
            .replace("Inside.Default", "inside.default")
            .replace("prefs.js", "PREFS.JS");
        let resolved = super::resolve_jailed_path(&canon_picked, Path::new(&mixed_case_str))
            .expect("case-different Windows path inside jail must be accepted");
        assert_eq!(resolved, canon_inside_file);
    }

    // 2. Same-name prefix sibling (`picked_root2`) must be rejected (existing & non-existent).
    let err_sib = super::resolve_jailed_path(&canon_picked, &sibling_prof)
        .expect_err("sibling prefix dir must be rejected");
    assert!(err_sib.contains("outside"), "got: {err_sib}");

    let err_sib_missing = super::resolve_jailed_path(&canon_picked, &sibling.join("nonexistent"))
        .expect_err("non-existent path under sibling prefix must be rejected as outside");
    assert!(err_sib_missing.contains("outside"), "got: {err_sib_missing}");

    // 3. Non-existent target inside vs outside vs `..` in missing tail.
    let err_in_missing = super::resolve_jailed_path(
        &canon_picked,
        &picked.join("Profiles").join("does_not_exist").join("leaf.txt"),
    )
    .expect_err("non-existent inside target must report missing");
    assert!(err_in_missing.contains("missing"), "got: {err_in_missing}");

    let err_out_missing = super::resolve_jailed_path(
        &canon_picked,
        &outside.join("does_not_exist").join("leaf.txt"),
    )
    .expect_err("non-existent outside target must report outside");
    assert!(err_out_missing.contains("outside"), "got: {err_out_missing}");

    let err_missing_dotdot = super::resolve_jailed_path(
        &canon_picked,
        &picked.join("missing_a").join("..").join("..").join("outside_secret"),
    )
    .expect_err("non-existent path with `..` must be rejected");
    assert!(err_missing_dotdot.contains("escapes"), "got: {err_missing_dotdot}");

    #[cfg(windows)]
    {
        // Verbatim path with `..` (where std::path treats `..` as Normal).
        let verbatim_dotdot = format!(r"{}\missing_a\..\..\outside_secret", canon_picked.display());
        let err_vdd = super::resolve_jailed_path(&canon_picked, Path::new(&verbatim_dotdot))
            .expect_err("verbatim path containing `..` must be rejected");
        assert!(err_vdd.contains("escapes"), "got: {err_vdd}");

        // 4. NTFS junctions pointing outside AND pointing inside must both be rejected.
        let junc_out = picked.join("junc_outside");
        let st_out = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junc_out.to_string_lossy(),
                &outside.to_string_lossy(),
            ])
            .output()
            .expect("mklink /J outside");
        assert!(st_out.status.success(), "mklink /J outside failed");

        assert!(
            super::resolve_jailed_path(&canon_picked, &junc_out).is_err(),
            "junction pointing outside must be rejected"
        );
        assert!(
            super::resolve_jailed_path(&canon_picked, &junc_out.join("secret.txt")).is_err(),
            "file through outside junction must be rejected"
        );
        assert!(
            super::resolve_jailed_path(&canon_picked, &junc_out.join("missing.txt")).is_err(),
            "missing file through outside junction must be rejected"
        );

        let junc_in = picked.join("junc_inside");
        let st_in = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junc_in.to_string_lossy(),
                &inside_prof.to_string_lossy(),
            ])
            .output()
            .expect("mklink /J inside");
        assert!(st_in.status.success(), "mklink /J inside failed");

        assert!(
            super::resolve_jailed_path(&canon_picked, &junc_in).is_err(),
            "junction pointing inside must still be rejected"
        );
        assert!(
            super::resolve_jailed_path(&canon_picked, &junc_in.join("prefs.js")).is_err(),
            "file through inside junction must still be rejected"
        );

        // 5. UNC, \\?\UNC\, device paths, file: remote URIs, unexpected drive, drive-relative,
        //    and root-relative must all fail lexically BEFORE touching filesystem/network.
        //    Uses RFC 5737 unroutable TEST-NET-1 IP (192.0.2.1): any real SMB probe would block
        //    for seconds, so asserting < 500ms verifies pre-FS lexical rejection.
        let picked_drive = picked
            .to_string_lossy()
            .chars()
            .next()
            .unwrap_or('C')
            .to_ascii_uppercase();
        let other_drive = if picked_drive == 'Z' { 'Y' } else { 'Z' };
        let other_drive_path = format!(r"{other_drive}:\Windows\System32");
        let drive_rel_path = format!(r"{picked_drive}:relative\sub");

        let blocked_targets = [
            r"\\192.0.2.1\share\secret",
            "//192.0.2.1/share/secret",
            r"\\?\UNC\192.0.2.1\share\secret",
            "//?/UNC/192.0.2.1/share/secret",
            r"\\.\UNC\192.0.2.1\share\secret",
            r"\\.\C:\Windows\System32",
            "//./C:/Windows/System32",
            r"\\?\GlobalRoot\Device\HarddiskVolume1\Windows",
            r"\\?\PIPE\lsarpc",
            "file://192.0.2.1/share/secret",
            "FILE:///C:/Windows/System32",
            "  file://192.0.2.1/share/secret",
            other_drive_path.as_str(),
            drive_rel_path.as_str(),
            r"\Windows\System32",
        ];

        let t0 = std::time::Instant::now();
        for raw in blocked_targets {
            let err = super::resolve_jailed_path(&canon_picked, Path::new(raw))
                .expect_err(&format!("must reject unsafe target without FS/network I/O: {raw}"));
            assert!(
                err.contains("outside") || err.contains("refusing") || err.contains("escapes"),
                "unexpected error for {raw}: {err}"
            );
        }
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(500),
            "UNC/device/file: rejection took {:?}; must fail lexically before any network I/O",
            t0.elapsed()
        );
    }
}

#[test]
fn resolve_jailed_path_blocks_unicode_case_collisions_ads_inaccessible_and_junction_traversal() {
    let sb = TestSandbox::new("jailed-unicode-ads-topdown-guards");

    // 1. Unicode case-folding collisions must NEVER escape to sibling directories:
    //    `uni_k` vs `uni_K` (U+212A Kelvin sign), `ß` vs `ẞ`, `Å` vs `å`, `Ω` vs `ω`.
    let collision_pairs: [(&str, &str); 4] = [
        ("uni_k", "uni_\u{212A}"),
        ("dir_\u{00DF}", "dir_\u{1E9E}"),
        ("dir_\u{00C5}", "dir_\u{00E5}"),
        ("dir_\u{03A9}", "dir_\u{03C9}"),
    ];
    for (jailed_name, sibling_name) in collision_pairs {
        let jailed_dir = sb.path().join(jailed_name);
        fs::create_dir_all(&jailed_dir).unwrap();
        let jailed_file = jailed_dir.join("ok.txt");
        fs::write(&jailed_file, "inside").unwrap();

        let canon_jailed = fs::canonicalize(&jailed_dir).unwrap();
        let resolved_ok = super::resolve_jailed_path(&canon_jailed, &jailed_file)
            .expect("exact non-ASCII jailed directory path must be accepted");
        assert_eq!(resolved_ok, fs::canonicalize(&jailed_file).unwrap());

        // Create sibling directory when the filesystem distinguishes the two names (e.g. NTFS
        // distinguishes `uni_k` vs `uni_\u{212A}` and `ß` vs `ẞ`); even when the OS treats the
        // two names as the same directory, the lexical path with the different Unicode case
        // spelling must still be rejected as `outside`.
        let sibling_dir = sb.path().join(sibling_name);
        let _ = fs::create_dir_all(&sibling_dir);
        let sibling_target = sibling_dir.join("secret.txt");
        let _ = fs::write(&sibling_target, "sibling");

        let err = super::resolve_jailed_path(&canon_jailed, &sibling_target).expect_err(&format!(
            "Unicode case variant {sibling_name} must not match jailed dir {jailed_name}"
        ));
        assert!(
            err.contains("outside"),
            "expected outside error for {sibling_name} vs {jailed_name}, got: {err}"
        );
    }

    // 2. Legitimate non-ASCII directory names inside and around `jail_root`.
    let non_ascii_root = sb.path().join("中文配置根目录").join("档案_日本語");
    let non_ascii_sub = non_ascii_root.join("子目录_数据").join("prefs.js");
    fs::create_dir_all(non_ascii_sub.parent().unwrap()).unwrap();
    fs::write(&non_ascii_sub, "// ok").unwrap();
    let canon_non_ascii_root = fs::canonicalize(&non_ascii_root).unwrap();
    assert_eq!(
        super::resolve_jailed_path(&canon_non_ascii_root, &non_ascii_sub)
            .expect("legitimate non-ASCII directory path must be accepted"),
        fs::canonicalize(&non_ascii_sub).unwrap()
    );
    assert_eq!(
        super::resolve_jailed_path(&canon_non_ascii_root, Path::new("子目录_数据\\prefs.js"))
            .expect("relative non-ASCII path inside jail must be accepted"),
        fs::canonicalize(&non_ascii_sub).unwrap()
    );

    // 3. Credential protection & NTFS ADS / trailing dot / trailing space / short-name bypasses.
    let prof = sb.path().join("cred_guard_profile");
    fs::create_dir_all(&prof).unwrap();
    let logins = prof.join("logins.json");
    fs::write(&logins, r#"{"logins":["secret"]}"#).unwrap();
    let normal = prof.join("normal.txt");
    fs::write(&normal, "visible-data").unwrap();

    let canon_prof = fs::canonicalize(&prof).unwrap();
    assert_eq!(
        super::read_bounded_jailed_file(&canon_prof, &normal, 4096).unwrap(),
        b"visible-data"
    );

    #[cfg(windows)]
    {
        // Write a real NTFS Alternate Data Stream on `normal.txt:hidden` when supported.
        let _ = fs::write(format!("{}:hidden", normal.display()), "hidden-stream");

        let bypass_paths = [
            format!("{}::$DATA", logins.display()),
            format!("{}.", logins.display()),
            format!("{} ", logins.display()),
            format!("{}:hidden", normal.display()),
            "logins.json::$DATA".to_string(),
            "logins.json.".to_string(),
            "logins.json ".to_string(),
            "normal.txt:hidden".to_string(),
        ];
        for raw in &bypass_paths {
            assert!(
                super::read_bounded_jailed_file(&canon_prof, Path::new(raw), 4096).is_err(),
                "read_bounded_jailed_file must refuse bypass path: {raw}"
            );
            assert!(
                super::resolve_jailed_path(&canon_prof, Path::new(raw)).is_err(),
                "resolve_jailed_path must refuse ADS/trailing-dot/trailing-space path: {raw}"
            );
        }

        // Forward slash after `\\?\` verbatim prefix must be rejected lexically.
        let verbatim_fwd = format!("{}/normal.txt", canon_prof.display());
        let err_vf = super::resolve_jailed_path(&canon_prof, Path::new(&verbatim_fwd))
            .expect_err("forward slash after \\\\?\\ must be rejected");
        assert!(err_vf.contains("outside"), "got: {err_vf}");

        // 8.3 short name for `logins.json` (`LOGINS~1.JSO`) must be blocked by canonical name check.
        if let Some(short_logins) = query_windows_short_path(&logins)
            && short_logins
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains('~') && !n.eq_ignore_ascii_case("logins.json"))
        {
            let err_short_cred =
                super::read_bounded_jailed_file(&canon_prof, &short_logins, 4096)
                    .expect_err("read_bounded_jailed_file must block 8.3 short name of logins.json");
            assert!(
                err_short_cred.contains("credential"),
                "expected credential denial for 8.3 logins.json, got: {err_short_cred}"
            );
        } else {
            eprintln!(
                "SKIPPED: volume did not generate an 8.3 short filename for {}",
                logins.display()
            );
        }

        // 4. Out-of-bounds inaccessible system path & drive root must return `outside` BEFORE FS.
        let drive = prof
            .to_string_lossy()
            .chars()
            .next()
            .unwrap_or('C')
            .to_ascii_uppercase();
        let sys_vol_info = format!(r"{drive}:\System Volume Information\secret");
        let err_svi = super::resolve_jailed_path(&canon_prof, Path::new(&sys_vol_info))
            .expect_err("out-of-bounds inaccessible path must be rejected");
        assert!(
            err_svi.contains("outside"),
            "System Volume Information outside jail must report outside, got: {err_svi}"
        );

        let drive_root = format!(r"{drive}:\");
        let err_root = super::resolve_jailed_path(&canon_prof, Path::new(&drive_root))
            .expect_err("drive root must be rejected");
        assert!(err_root.contains("outside"), "got: {err_root}");

        // 5. Short-name ancestor directory (parent of `jail_root` in 8.3 form, `jail_root` in long form).
        let long_parent = sb.path().join("long_ancestor_directory_for_short_parent_test");
        let child_jail = long_parent.join("jail");
        let child_file = child_jail.join("prefs.js");
        fs::create_dir_all(&child_jail).unwrap();
        fs::write(&child_file, "// parent short ok").unwrap();
        if let Some(short_parent) = query_windows_short_path(&long_parent)
            && short_parent.to_string_lossy().contains('~')
            && !short_parent
                .to_string_lossy()
                .eq_ignore_ascii_case(&long_parent.to_string_lossy())
        {
            let canon_child_jail = fs::canonicalize(&child_jail).unwrap();
            let target_via_short_parent = short_parent.join("jail").join("prefs.js");
            let resolved =
                super::resolve_jailed_path(&canon_child_jail, &target_via_short_parent)
                    .expect("8.3 short ancestor directory must align with canon_root");
            assert_eq!(resolved, fs::canonicalize(&child_file).unwrap());
        } else {
            eprintln!(
                "SKIPPED: volume did not generate 8.3 short name for ancestor {}",
                long_parent.display()
            );
        }

        // 6. Top-down junction check: subpath under a junction must be refused BEFORE traversing
        //    the junction (even when pointing to an unroutable remote share or outside directory).
        let outside_dir = sb.path().join("outside_for_topdown_junction");
        fs::create_dir_all(outside_dir.join("deep")).unwrap();
        fs::write(outside_dir.join("deep").join("secret.txt"), "nope").unwrap();

        let junc_local = prof.join("junc_topdown");
        let st = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junc_local.to_string_lossy(),
                &outside_dir.to_string_lossy(),
            ])
            .output()
            .expect("mklink /J");
        assert!(st.status.success(), "mklink /J failed");

        let err_junc_sub = super::resolve_jailed_path(
            &canon_prof,
            &junc_local.join("deep").join("secret.txt"),
        )
        .expect_err("subpath under junction must be rejected before traversal");
        assert!(
            err_junc_sub.contains("symlink") || err_junc_sub.contains("junction"),
            "expected symlink/junction error before traversal, got: {err_junc_sub}"
        );

        let err_junc_missing = super::resolve_jailed_path(
            &canon_prof,
            &junc_local.join("never_touched_sub").join("missing.txt"),
        )
        .expect_err("non-existent subpath under junction must be rejected at junction top-down");
        assert!(
            err_junc_missing.contains("symlink") || err_junc_missing.contains("junction"),
            "expected symlink/junction error before probing child, got: {err_junc_missing}"
        );

        // 7. Valid user-selected UNC share: swapping server OR swapping share must be rejected
        //    lexically as `outside` without network I/O. First assert anchor discrimination
        //    directly (works even when admin share C$ is disabled), then test live loopback share
        //    when reachable.
        let a_same_1 = super::parse_target_lexical_kind(Path::new(r"\\server-a\share-a\prof\a.txt"))
            .expect("UNC path parses lexically");
        let a_same_2 =
            super::parse_target_lexical_kind(Path::new(r"\\?\UNC\SERVER-A\SHARE-A\prof\a.txt"))
                .expect("verbatim UNC path parses lexically");
        let a_diff_srv =
            super::parse_target_lexical_kind(Path::new(r"\\server-b\share-a\prof\a.txt"))
                .expect("swapped-server UNC parses lexically");
        let a_diff_sh =
            super::parse_target_lexical_kind(Path::new(r"\\server-a\share-b\prof\a.txt"))
                .expect("swapped-share UNC parses lexically");
        assert_eq!(a_same_1, a_same_2);
        assert_ne!(a_same_1, a_diff_srv);
        assert_ne!(a_same_1, a_diff_sh);

        let prof_str = prof.to_string_lossy();
        if let Some(rest) = prof_str
            .strip_prefix("C:\\")
            .or_else(|| prof_str.strip_prefix("c:\\"))
        {
            let loopback_share = PathBuf::from(format!(r"\\127.0.0.1\C$\{rest}"));
            if fs::metadata(&loopback_share).is_ok() {
                let canon_share = super::verify_user_selected_profile_dir(&loopback_share)
                    .expect("loopback share should verify");
                assert!(
                    super::resolve_jailed_path(&canon_share, &loopback_share.join("normal.txt"))
                        .is_ok(),
                    "file inside same user-selected UNC share must be accepted"
                );
                let t_unc = std::time::Instant::now();
                let swapped_server = format!(r"\\192.0.2.1\C$\{rest}\normal.txt");
                let err_srv = super::resolve_jailed_path(&canon_share, Path::new(&swapped_server))
                    .expect_err("UNC target with different server must be rejected");
                assert!(err_srv.contains("outside"), "got: {err_srv}");

                let swapped_share = format!(r"\\127.0.0.1\OTHER$\{rest}\normal.txt");
                let err_sh = super::resolve_jailed_path(&canon_share, Path::new(&swapped_share))
                    .expect_err("UNC target with different share must be rejected");
                assert!(err_sh.contains("outside"), "got: {err_sh}");

                assert!(
                    t_unc.elapsed() < std::time::Duration::from_millis(500),
                    "UNC server/share swap rejection took {:?}",
                    t_unc.elapsed()
                );
            } else {
                eprintln!("SKIPPED: loopback admin share unavailable for UNC swap test");
            }
        }
    }
}
