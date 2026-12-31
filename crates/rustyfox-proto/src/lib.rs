#![forbid(unsafe_code)]

pub mod autoconfig;
pub mod bodystructure;
pub mod idle;
pub mod imap;
pub mod outbox;
pub mod remote_img;
pub mod smtp;
pub mod sync;
pub mod tls;
pub mod unsubscribe;

#[cfg(test)]
mod future_size_tests {
    use std::future::Future;

    fn val<T>() -> T {
        unreachable!()
    }

    fn fut_size<F: Future>(_: impl FnOnce() -> F) -> usize {
        std::mem::size_of::<F>()
    }

    #[test]
    fn proto_async_future_sizes_stay_bounded() {
        use crate::{autoconfig, idle, imap, remote_img, smtp, sync, unsubscribe};
        use async_imap::{Client, Session};
        use tokio::net::TcpStream;

        const MAX_PROTO_FUTURE_BYTES: usize = 8 * 1024;
        assert!(
            std::mem::size_of::<imap::TlsImapStream>() <= 16,
            "TlsImapStream should stay pointer-sized on stack (got {} B)",
            std::mem::size_of::<imap::TlsImapStream>()
        );
        assert!(
            std::mem::size_of::<Client<imap::TlsImapStream>>() <= 256,
            "Client<TlsImapStream> grew unexpectedly ({} B)",
            std::mem::size_of::<Client<imap::TlsImapStream>>()
        );
        assert!(
            std::mem::size_of::<Session<imap::TlsImapStream>>() <= 256,
            "Session<TlsImapStream> grew unexpectedly ({} B)",
            std::mem::size_of::<Session<imap::TlsImapStream>>()
        );

        let rows: Vec<(&str, usize)> = vec![
            ("perform_starttls_on_stream", fut_size(|| imap::perform_starttls_on_stream::<TcpStream>(val()))),
            ("connect_imap_tls", fut_size(|| imap::connect_imap_tls(val()))),
            ("login_and_prepare_session<Tls>", fut_size(|| imap::login_and_prepare_session::<imap::TlsImapStream>(val(), val(), val(), val()))),
            ("probe_imap_tls", fut_size(|| imap::probe_imap_tls(val(), val()))),
            ("imap_set_flags_on_session<Tls>", fut_size(|| imap::imap_set_flags_on_session::<imap::TlsImapStream>(val(), val(), val(), val(), val()))),
            ("imap_set_flags", fut_size(|| imap::imap_set_flags(val(), val(), val(), val(), val(), val()))),
            ("imap_move_messages", fut_size(|| imap::imap_move_messages(val(), val(), val(), val(), val()))),
            ("imap_move_messages_and_resolve_uids", fut_size(|| imap::imap_move_messages_and_resolve_uids(val(), val(), val(), val(), val(), val()))),
            ("imap_delete_permanently", fut_size(|| imap::imap_delete_permanently(val(), val(), val(), val()))),
            ("imap_append_message", fut_size(|| imap::imap_append_message(val(), val(), val(), val(), val()))),
            ("imap_append_message_dedup", fut_size(|| imap::imap_append_message_dedup(val(), val(), val(), val(), val(), val()))),
            ("merge_upload_divergence_cancellable", fut_size(|| imap::merge_upload_divergence_cancellable(val(), val(), val(), val(), val(), val()))),
            ("imap_create_folder", fut_size(|| imap::imap_create_folder(val(), val(), val()))),
            ("imap_rename_folder", fut_size(|| imap::imap_rename_folder(val(), val(), val(), val()))),
            ("imap_delete_folder", fut_size(|| imap::imap_delete_folder(val(), val(), val()))),
            ("flush_pending_imap_ops_cancellable", fut_size(|| imap::flush_pending_imap_ops_cancellable(val(), val(), val(), val()))),
            ("fetch_imap_attachment_section_cancellable", fut_size(|| sync::fetch_imap_attachment_section_cancellable(val(), val(), val(), val(), val(), val(), val()))),
            ("hydrate_message_from_imap_cancellable", fut_size(|| sync::hydrate_message_from_imap_cancellable(val(), val(), val(), val(), val(), val(), val()))),
            ("sync_account_imap", fut_size(|| sync::sync_account_imap(val(), val(), val(), val(), val()))),
            ("sync_account_imap_with_progress_and_cancel", fut_size(|| sync::sync_account_imap_with_progress_and_cancel(val(), val(), val(), val(), val(), val(), val(), val()))),
            ("sync_folders_imap_with_progress_and_cancel", fut_size(|| sync::sync_folders_imap_with_progress_and_cancel(val(), val(), val(), val(), val(), val(), val(), val()))),
            ("sync_folder_older_messages_cancellable", fut_size(|| sync::sync_folder_older_messages_cancellable(val(), val(), val(), val(), val(), val(), val()))),
            ("run_account_idle_loop_with_status", fut_size(|| idle::run_account_idle_loop_with_status(val(), val(), val(), |_| {}, |_, _| {}))),
            ("send_raw_eml_classified", fut_size(|| smtp::send_raw_eml_classified(val(), val(), val(), val(), val()))),
            ("send_email", fut_size(|| smtp::send_email(val(), val(), val()))),
            ("probe_smtp_tls", fut_size(|| smtp::probe_smtp_tls(val(), val()))),
            ("probe_mail_endpoint", fut_size(|| autoconfig::probe_mail_endpoint(val(), val(), val(), val()))),
            ("fetch_remote_image_data_uri", fut_size(|| remote_img::fetch_remote_image_data_uri(val()))),
            ("send_one_click_unsubscribe", fut_size(|| unsubscribe::send_one_click_unsubscribe(val()))),
        ];
        for (name, sz) in &rows {
            assert!(
                *sz < MAX_PROTO_FUTURE_BYTES,
                "rustyfox-proto future `{name}` is {sz} B (limit {MAX_PROTO_FUTURE_BYTES} B)"
            );
        }
    }
}
