# Sender Authentication (`Authentication-Results`) Provider Sampling Log

This document records the live RFC 8601 `Authentication-Results` header sampling status for mainstream IMAP providers used by RustyFox's remote-image trust gate (`crates/rustyfox-core/src/auth_results.rs`).

## Policy

- A provider is added to `SAMPLED_PROVIDER_AUTH_RULES` **only** after real-account sampling confirms:
  1. The exact `authserv-id` token(s) written by the provider's receiving MTA.
  2. The trusted internal `Received:` hop domain suffix(es) so scanning stops at the provider boundary.
  3. Whether the provider strips or renames incoming spoofed `Authentication-Results` headers carrying its own `authserv-id`.
  4. Whether IMAP `BODY.PEEK[HEADER]` returns the complete `Authentication-Results` header without truncation.
- Any unsampled provider — or any provider that does not reliably strip spoofed incoming headers matching its `authserv-id` — remains **unlisted** and strictly evaluates to `unverifiable`.
- All `LocalArchive` accounts and imported `mbox`/`.eml` files have no trusted receiving server and always evaluate to `unverifiable`.
- Per Decision 1 in `docs/plans/2026-12-27-mailcraft-learnings-roadmap.md`, trusted senders with `unverifiable` or `fail` status never auto-load remote images; users can still manually load images per message.

## Required Sampling Matrix (Per Provider)

Before enabling a provider in `SAMPLED_PROVIDER_AUTH_RULES`, capture and sanitize (remove real addresses, IPs, Message-IDs, and subjects) at least 4 samples:

1. Normal external message (DMARC/DKIM pass).
2. Internal same-provider message.
3. Forwarded or mailing-list message.
4. Self-to-self test message injected with a spoofed `Authentication-Results` header matching the provider's `authserv-id`.

## Current Provider Status

| Provider | `imap_host` | Sampling Status | Enabled in `SAMPLED_PROVIDER_AUTH_RULES` | Notes |
|---|---|---|---|---|
| QQ Mail | `imap.qq.com` | **Unsampled** | No (`unverifiable`) | Pending live 4-case header sampling |
| NetEase 163 | `imap.163.com` | **Unsampled** | No (`unverifiable`) | Pending live 4-case header sampling |
| NetEase 126 | `imap.126.com` | **Unsampled** | No (`unverifiable`) | Pending live 4-case header sampling |
| Gmail | `imap.gmail.com` | **Unsampled** | No (`unverifiable`) | Pending live 4-case header sampling |
| Alibaba Mail | `imap.aliyun.com` | **Unsampled** | No (`unverifiable`) | Pending live 4-case header sampling |
| LocalArchive / mbox / eml | *(none)* | N/A | Never (`unverifiable`) | No trusted receiving server |
