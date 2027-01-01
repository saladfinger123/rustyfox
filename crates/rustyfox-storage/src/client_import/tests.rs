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

    let res1 = execute_client_import(&store, &eml_store, disc, &selection, &env, None, |_| {})
        .expect("import 1");
    // 2 copies of shared_msg in 2 folders + 1 POP3 + 1 IMAP offline copy = 4 messages; 1 expunged skipped
    assert_eq!(res1.imported_messages, 4);
    assert_eq!(res1.skipped_expunged, 1);
    assert_eq!(res1.skipped_duplicates, 0);
    assert_eq!(res1.pending_accounts.len(), 3);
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
    let res2 = execute_client_import(&store, &eml_store, disc, &selection, &env, None, |_| {})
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
        "server1:mail/local folders",
        "Local Folders",
    );
    let id_p1_repeat = stable_archive_account_id(
        ClientKind::Thunderbird,
        "c:\\profiles\\p1",
        "server1:mail/local folders",
        "Local Folders",
    );
    let id_p2 = stable_archive_account_id(
        ClientKind::Thunderbird,
        "c:\\profiles\\p2",
        "server1:mail/local folders",
        "Local Folders",
    );
    let id_p1_b = stable_archive_account_id(
        ClientKind::Thunderbird,
        "c:\\profiles\\p1",
        "server2:mail/pop.example.com",
        "Local Folders",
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
        },
        FolderImportTarget {
            path: good_mbox,
            folder_path: "GoodFolder".to_string(),
            is_maildir: false,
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
    let err = execute_client_import(&store, &eml_store, disc, &sel, &env, None, |_| {})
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
        let err = execute_client_import(&store, &eml_store, &found_lock[0], &sel, &env_lock, None, |_| {})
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
    let res = execute_client_import(&store, &eml_store, &found[0], &sel, &env, None, |_| {})
        .expect("import maildir");
    assert_eq!(res.imported_messages, 1);
}
