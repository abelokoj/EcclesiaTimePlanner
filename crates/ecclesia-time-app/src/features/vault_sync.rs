//! Zero-Knowledge Vault Identity, App Lock, 3-Tier Notification Privacy,
//! Encrypted BYOS Multi-Backend Sync (ECSP v1), Network & Crypto Inspector,
//! and Horological Theme Selector.

use ecclesia_calinterop::{DeepLinkAction, build_deep_link};
use ecclesia_crypto::{RecoveryMnemonic, VaultKeyring, WordCount};
use ecclesia_storage::{BACKUP_FILE_EXTENSION, DB_FILE_NAME, ShardKind};
use ecclesia_sync::{
    BackendKind, MemoryBackend, PublicHardeningPolicy, SecurityHandling, SyncEngine,
    audit_public_payload,
};
use ecclesia_time_platform::{
    AppIconGroup, AppIconId, NotificationPrivacy, VaultLockState, apply_app_icon, should_redact,
};
use nsh_base::button;
use nsh_core::prelude::*;

use crate::state::AppStore;
use crate::ui::{
    controls::{BadgeTone, ButtonTone, ec_badge, ec_button, ec_card, ec_pill_tab, ec_theme_chip},
    icons::{IconKind, icon},
    theme::{ThemeId, radius},
};

/// Maximum number of lines retained in the in-memory Network & Crypto Inspector log.
const MAX_AUDIT_LINES: usize = 24;

/// Formats a 64-character hex [`ecclesia_crypto::VaultId`] safely as `abcd1234…ef5678`.
fn format_short_vault_id(full_hex: &str) -> String {
    let prefix = full_hex.get(..8).unwrap_or(full_hex);
    let suffix_start = full_hex.len().saturating_sub(6);
    let suffix = full_hex.get(suffix_start..).unwrap_or(full_hex);
    format!("{prefix}…{suffix}")
}

/// Formats a blinded ECSP v1 remote path cleanly for tabular inspector display.
fn abbreviate_blinded_path(path: &str) -> String {
    if path.len() <= 28 {
        return path.to_owned();
    }
    let head = path.get(..14).unwrap_or(path);
    let tail_start = path.len().saturating_sub(11);
    let tail = path.get(tail_start..).unwrap_or(path);
    format!("{head}…{tail}")
}

/// Appends one or more zero-plaintext lines to `store.sync_audit_lines`, trimming oldest entries.
fn append_audit_lines(store: AppStore, lines: impl IntoIterator<Item = String>) {
    store.sync_audit_lines.update(|log| {
        log.extend(lines);
        if log.len() > MAX_AUDIT_LINES {
            let excess = log.len() - MAX_AUDIT_LINES;
            log.drain(0..excess);
        }
    });
}

/// Generates a fresh 24-word BIP-39 recovery phrase via the OS CSPRNG and derives a
/// domain-separated [`VaultKeyring`] (`ecclesiatimeplanner-v1`).
fn regenerate_vault_identity(store: AppStore) {
    let generated = RecoveryMnemonic::generate(WordCount::Words24).and_then(|mnemonic| {
        let keyring = VaultKeyring::from_mnemonic(&mnemonic, None)?;
        let phrase = mnemonic.phrase().to_owned();
        let short_id = format_short_vault_id(&keyring.vault_id().to_hex());
        Ok((phrase, short_id))
    });

    match generated {
        Ok((phrase, short_id)) => {
            store.recovery_phrase_preview.set(phrase);
            store.vault_id_short.set(short_id.clone());
            append_audit_lines(
                store,
                [format!(
                    "KEYGEN · BIP-39 24w · HKDF-SHA256 derived Vault ID {short_id}"
                )],
            );
        }
        Err(err) => {
            append_audit_lines(
                store,
                [format!(
                    "KEYGEN ERR · Unable to derive fresh vault identity ({err})"
                )],
            );
        }
    }
}

/// Executes a real in-memory ECSP v1 encrypted sync cycle across all attached BYOS backends,
/// verifying blinded paths, PADMÉ >= 4 KiB padding, CBOR AAD, Ed25519 signatures, and
/// Public-Repo Hardening commit quantization.
fn run_encrypted_sync_cycle(store: AppStore) {
    if store.strict_offline_mode.get_untracked() {
        append_audit_lines(
            store,
            [
                "SYNC BLOCKED · Strict Offline Mode active (AGENTS.md D9) · Disable in Settings -> Privacy & Security to sync"
                    .to_owned(),
            ],
        );
        return;
    }

    let attached_kinds: Vec<BackendKind> = store.sync_targets.with(|targets| {
        targets
            .iter()
            .filter(|t| t.attached)
            .map(|t| t.kind)
            .collect()
    });

    if attached_kinds.is_empty() {
        append_audit_lines(
            store,
            [
                "SYNC SKIP · 0 BYOS targets attached · Local-only encrypted vault intact"
                    .to_owned(),
            ],
        );
        return;
    }

    let phrase = store.recovery_phrase_preview.get();
    let keyring_res = RecoveryMnemonic::parse(&phrase)
        .or_else(|_| RecoveryMnemonic::generate(WordCount::Words24))
        .and_then(|mnemonic| VaultKeyring::from_mnemonic(&mnemonic, None));

    let keyring = match keyring_res {
        Ok(kr) => kr,
        Err(err) => {
            append_audit_lines(
                store,
                [format!("SYNC ERR · Keyring derivation failed ({err})")],
            );
            return;
        }
    };

    let now_ms = store.clock_now.get().utc_ms();
    let now_secs = now_ms.div_euclid(1_000);
    let task_count = store.task_graph.with(|g| g.task_count());

    let mut engine = SyncEngine::new(&keyring, "ecclesia-local-device", 1);
    let mut primary_mirror: Option<MemoryBackend> = None;

    for kind in &attached_kinds {
        let backend = MemoryBackend::new(*kind);
        if primary_mirror.is_none() || kind.is_public_git() {
            primary_mirror = Some(backend.clone_handle());
        }
        engine.attach_backend(Box::new(backend));
    }

    engine.upsert_record(
        "workspace/state",
        format!("tasks={task_count};epoch=1").into_bytes(),
        now_ms,
    );
    engine.update_running_anchor("focus-primary", b"anchor-v1".to_vec(), now_ms);

    match engine.sync_once(&keyring, now_secs, SecurityHandling::StrictFail) {
        Ok(report) => {
            let hardened = PublicHardeningPolicy::new().harden_commit(now_secs);
            let mut new_lines = Vec::new();
            new_lines.push(format!(
                "SYNC OK · {} backends · {} ECSP v1 objects · 0 plaintext · commit={}",
                report.backends_synced, report.objects_pushed, hardened.timestamp_iso8601
            ));

            if let Some(mirror) = primary_mirror {
                for (path, wire) in mirror.snapshot_objects().iter().take(3) {
                    match audit_public_payload(path, wire) {
                        Ok(audit) => {
                            let sig_label = if audit.is_signed {
                                "Ed25519 verified"
                            } else {
                                "AAD bound"
                            };
                            new_lines.push(format!(
                                "PUT {} · {} B (PADMÉ {} B) · {}",
                                abbreviate_blinded_path(audit.path.as_str()),
                                audit.wire_bytes,
                                audit.padded_bucket_bytes,
                                sig_label
                            ));
                        }
                        Err(err) => {
                            new_lines.push(format!("AUDIT FAIL · {err}"));
                        }
                    }
                }
            }

            store.sync_targets.update(|targets| {
                for target in targets.iter_mut() {
                    if target.attached {
                        target.synced_cycles = target.synced_cycles.saturating_add(1);
                    }
                }
            });
            let deep_link = build_deep_link(&DeepLinkAction::OpenTask { task_id: 1 })
                .unwrap_or_else(|_| "ecclesia-time://task/1".to_owned());
            let shard_summary = format!(
                "STORAGE · {DB_FILE_NAME} + .{BACKUP_FILE_EXTENSION} · shards [{}, {}, {}, {}] · Suite URI {deep_link}",
                ShardKind::Catalog.shard_id(),
                ShardKind::ActiveTasks.shard_id(),
                ShardKind::ClocksLive.shard_id(),
                ShardKind::Habits.shard_id(),
            );
            new_lines.push(shard_summary);
            append_audit_lines(store, new_lines);
        }
        Err(err) => {
            append_audit_lines(
                store,
                [format!(
                    "SYNC REJECTED · StrictFail guard triggered ({err})"
                )],
            );
        }
    }
}

/// Returns human-readable explanation for each [`NotificationPrivacy`] tier.
const fn privacy_description(tier: NotificationPrivacy) -> &'static str {
    match tier {
        NotificationPrivacy::Full => "Full task and alarm titles are shown in OS notifications.",
        NotificationPrivacy::RedactedWhenLocked => {
            "Generic non-sensitive alerts whenever the vault is locked; full titles when unlocked."
        }
        NotificationPrivacy::AlwaysPrivate => {
            "Task and alarm titles never leave the vault to any OS notification daemon."
        }
    }
}

/// Zero-Knowledge Vault, BYOS Encrypted Sync, Inspector, and Theme Settings screen.
pub(crate) fn vault_sync_view(store: AppStore) -> impl IntoElement {
    let phrase_revealed = signal(false);

    view()
        .w_full()
        .gap(px(24.0))
        .child(header_row(store))
        .child(identity_lock_card(store, phrase_revealed))
        .child(sync_targets_card(store))
        .child(inspector_and_theme_card(store))
        .child(app_icon_card(store))
}

fn header_row(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .child(
            view()
                .gap(px(4.0))
                .child(
                    text("Vault & Sync")
                        .text_size(crate::ui::fpx(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text("Self-custody zero-knowledge identity, ECSP v1 BYOS sync, and themes")
                        .text_size(crate::ui::fpx(14.0))
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(dynamic(move || {
                    let locked = store.vault_locked.get();
                    ec_badge(
                        theme,
                        if locked {
                            BadgeTone::Danger
                        } else {
                            BadgeTone::Success
                        },
                        if locked {
                            "Vault Locked"
                        } else {
                            "Vault Unlocked"
                        },
                    )
                }))
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    if store.strict_offline_mode.get() {
                        "Strict Offline Mode"
                    } else {
                        "ECSP v1 · Zero-Knowledge"
                    }
                }))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Open Settings",
                    move || {
                        store.open_settings();
                    },
                )),
        )
}

fn identity_lock_card(store: AppStore, phrase_revealed: Signal<bool>) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .gap(px(16.0))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(icon(IconKind::Shield, 18.0, move || {
                            theme.get().palette().accent
                        }))
                        .child(
                            text("Zero-Knowledge Identity & App Lock")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, "BIP-39 · HKDF-SHA256")),
        )
        .child(
            view()
                .p(px(14.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            text("Vault ID (Ed25519 Fingerprint)")
                                .text_size(crate::ui::fpx(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .child(
                            text(move || store.vault_id_short.get())
                                .text_size(crate::ui::fpx(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .font_family("JetBrains Mono, Consolas, monospace")
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(
                    view()
                        .p(px(12.0))
                        .rounded(px(radius::CONTROL))
                        .bg(move || theme.get().palette().card)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .child(
                            text(move || {
                                if phrase_revealed.get() {
                                    store.recovery_phrase_preview.get()
                                } else {
                                    "•••• •••• •••• •••• •••• ••••  (24-word recovery phrase hidden)"
                                        .to_owned()
                                }
                            })
                            .text_size(crate::ui::fpx(12.5))
                            .font_family("JetBrains Mono, Consolas, monospace")
                            .tabular_nums()
                            .text_color(move || {
                                let p = theme.get().palette();
                                if phrase_revealed.get() { p.ink } else { p.ink_55 }
                            }),
                        ),
                ),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    "Generate Fresh 24-Word Phrase",
                    move || regenerate_vault_identity(store),
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    move || {
                        if phrase_revealed.get() {
                            "Hide Phrase"
                        } else {
                            "Reveal Phrase"
                        }
                    },
                    move || phrase_revealed.update(|shown| *shown = !*shown),
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Danger,
                    "Lock Vault Now",
                    move || {
                        phrase_revealed.set(false);
                        store.vault_locked.set(true);
                    },
                )),
        )
        .child(notification_privacy_strip(store))
}

fn notification_privacy_strip(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    view()
        .pt(px(8.0))
        .border_t_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(10.0))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    text("Notification Lock-Screen Privacy")
                        .text_size(crate::ui::fpx(14.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    let lock_state = if store.vault_locked.get() {
                        VaultLockState::Locked
                    } else {
                        VaultLockState::Unlocked
                    };
                    if should_redact(store.notification_privacy.get(), lock_state) {
                        "OS Alerts: Redacted"
                    } else {
                        "OS Alerts: Full Title"
                    }
                })),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(ec_pill_tab(
                    theme,
                    "Full",
                    move || store.notification_privacy.get() == NotificationPrivacy::Full,
                    move || {
                        store.notification_privacy.set(NotificationPrivacy::Full);
                        store.persist_settings();
                    },
                ))
                .child(ec_pill_tab(
                    theme,
                    "Redacted When Locked",
                    move || {
                        store.notification_privacy.get() == NotificationPrivacy::RedactedWhenLocked
                    },
                    move || {
                        store
                            .notification_privacy
                            .set(NotificationPrivacy::RedactedWhenLocked);
                        store.persist_settings();
                    },
                ))
                .child(ec_pill_tab(
                    theme,
                    "Always Private",
                    move || store.notification_privacy.get() == NotificationPrivacy::AlwaysPrivate,
                    move || {
                        store
                            .notification_privacy
                            .set(NotificationPrivacy::AlwaysPrivate);
                        store.persist_settings();
                    },
                )),
        )
        .child(
            text(move || privacy_description(store.notification_privacy.get()))
                .text_size(crate::ui::fpx(12.5))
                .text_color(move || theme.get().palette().ink_55),
        )
}

fn sync_targets_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .gap(px(16.0))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .gap(px(3.0))
                        .child(
                            text("Encrypted BYOS Sync Targets")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text("Simultaneous multi-backend replication with PADMÉ >= 4 KiB & Ed25519 heads")
                                .text_size(crate::ui::fpx(12.5))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(ec_badge(theme, BadgeTone::Accent, move || {
                            let (attached, total) = store.sync_targets.with(|list| {
                                let count = list.iter().filter(|t| t.attached).count();
                                (count, list.len())
                            });
                            format!("{attached} / {total} attached")
                        }))
                        .child(ec_button(
                            theme,
                            ButtonTone::Primary,
                            "Run Encrypted Sync Cycle",
                            move || run_encrypted_sync_cycle(store),
                        )),
                ),
        )
        .child(dynamic(move || {
            let targets = store.sync_targets.get();
            view()
                .gap(px(10.0))
                .children(targets.into_iter().map(move |target| {
                    let kind = target.kind;
                    let is_attached = target.attached;
                    let toggle_label = if is_attached {
                        format!("Detach {}", target.title)
                    } else {
                        format!("Attach {}", target.title)
                    };

                    view()
                        .px(px(14.0))
                        .py(px(12.0))
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(240.0))
                                .gap(px(3.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            text(target.title)
                                                .text_size(crate::ui::fpx(14.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || theme.get().palette().ink),
                                        )
                                        .child(ec_badge(
                                            theme,
                                            if is_attached {
                                                BadgeTone::Success
                                            } else {
                                                BadgeTone::Neutral
                                            },
                                            if is_attached { "Attached" } else { "Detached" },
                                        )),
                                )
                                .child(
                                    text(target.subtitle)
                                        .text_size(crate::ui::fpx(12.0))
                                        .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(ec_badge(
                                    theme,
                                    BadgeTone::Neutral,
                                    format!("{} cycles", target.synced_cycles),
                                ))
                                .child(
                                    button()
                                        .accessibility_label(toggle_label)
                                        .selected(is_attached)
                                        .on_press(move || {
                                            store.sync_targets.update(|list| {
                                                if let Some(item) =
                                                    list.iter_mut().find(|entry| entry.kind == kind)
                                                {
                                                    item.attached = !item.attached;
                                                }
                                            });
                                        })
                                        .h(px(34.0))
                                        .px(px(12.0))
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(radius::CONTROL))
                                        .border_1()
                                        .border_color(move || {
                                            let p = theme.get().palette();
                                            if is_attached { p.accent } else { p.line }
                                        })
                                        .bg(move || {
                                            let p = theme.get().palette();
                                            if is_attached { p.accent_soft } else { p.card }
                                        })
                                        .active(|s| s.opacity(0.82))
                                        .focus_visible(move |s| {
                                            s.outline(px(2.0))
                                                .outline_color(move || theme.get().palette().accent)
                                        })
                                        .child(
                                            text(if is_attached { "Attached" } else { "Detached" })
                                                .text_size(crate::ui::fpx(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(move || {
                                                    let p = theme.get().palette();
                                                    if is_attached { p.accent } else { p.ink }
                                                }),
                                        ),
                                ),
                        )
                }))
        }))
}

fn inspector_and_theme_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .gap(px(18.0))
        .child(
            view()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(icon(IconKind::Lock, 16.0, move || {
                                    theme.get().palette().success
                                }))
                                .child(
                                    text("Network & Crypto Inspector")
                                        .text_size(crate::ui::fpx(17.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || theme.get().palette().ink),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(ec_badge(
                                    theme,
                                    BadgeTone::Success,
                                    "0 Plaintext Bytes Egress",
                                ))
                                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                                    format!("{} events", store.sync_audit_lines.with(Vec::len))
                                })),
                        ),
                )
                .child(
                    view()
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .overflow_hidden()
                        .child(
                            scroll()
                                .h(px(164.0))
                                .child(view().p(px(14.0)).gap(px(6.0)).child(dynamic(move || {
                                    let lines = store.sync_audit_lines.get();
                                    view().gap(px(6.0)).children(lines.into_iter().map(
                                        move |line| {
                                            text(line)
                                                .text_size(crate::ui::fpx(12.0))
                                                .font_family("JetBrains Mono, Consolas, monospace")
                                                .tabular_nums()
                                                .text_color(move || theme.get().palette().ink)
                                        },
                                    ))
                                }))),
                        ),
                ),
        )
        .child(
            view()
                .pt(px(12.0))
                .border_t_1()
                .border_color(move || theme.get().palette().line)
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            text("Horological Themes")
                                .text_size(crate::ui::fpx(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(ec_badge(theme, BadgeTone::Accent, move || {
                            format!("Active: {}", theme.get().label())
                        })),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .children(
                            ThemeId::all()
                                .into_iter()
                                .map(move |candidate| ec_theme_chip(theme, candidate)),
                        ),
                ),
        )
}

fn app_icon_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .gap(px(16.0))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .gap(px(3.0))
                        .child(
                            text("App Icon")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text("Choose from 7 bundled horological icons (saved locally on this device; updates live window & shortcuts)")
                                .text_size(crate::ui::fpx(12.5))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    format!("Active: {}", store.app_icon.get().label())
                })),
        )
        .child(icon_group_section(
            store,
            "Swiss Chronometers (5)",
            AppIconGroup::Chronometer,
        ))
        .child(icon_group_section(
            store,
            "Hourglass Editions (2)",
            AppIconGroup::Hourglass,
        ))
        .child(dynamic(move || {
            let status_text = store.app_icon_status.get().unwrap_or_else(|| {
                "Default: Braun Swiss Chronometer (Warm Paper, Cobalt & Vermilion). Changing icon updates running windows immediately and refreshes Start Menu / Desktop / Dock launcher icons.".to_owned()
            });
            view()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .child(
                    text(status_text)
                        .text_size(crate::ui::fpx(12.0))
                        .text_color(move || theme.get().palette().ink_70),
                )
        }))
}

fn icon_group_section(
    store: AppStore,
    heading: &'static str,
    group: AppIconGroup,
) -> impl IntoElement {
    let theme = store.theme;
    let items: Vec<AppIconId> = AppIconId::all()
        .into_iter()
        .filter(|id| id.group() == group)
        .collect();

    view()
        .gap(px(10.0))
        .child(
            text(heading)
                .text_size(crate::ui::fpx(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink_70),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(10.0))
                .children(items.into_iter().map(move |preset| {
                    button()
                        .accessibility_label(format!("App Icon {}", preset.label()))
                        .selected(move || store.app_icon.get() == preset)
                        .on_press(move || {
                            store.app_icon.set(preset);
                            match apply_app_icon(preset) {
                                Ok(report) => {
                                    store.app_icon_status.set(Some(format!(
                                        "{}: {}",
                                        preset.label(),
                                        report.note.message()
                                    )));
                                    append_audit_lines(
                                        store,
                                        [format!(
                                            "ICON · Switched to {} ({}) · {}",
                                            preset.label(),
                                            preset.slug(),
                                            report.platform
                                        )],
                                    );
                                }
                                Err(err) => {
                                    store.app_icon_status.set(Some(format!(
                                        "Saved {} locally; OS update note: {err}",
                                        preset.label()
                                    )));
                                }
                            }
                        })
                        .w(px(164.0))
                        .p(px(12.0))
                        .gap(px(8.0))
                        .items_center()
                        .rounded(px(radius::WELL))
                        .border_1()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if store.app_icon.get() == preset {
                                p.accent
                            } else {
                                p.line
                            }
                        })
                        .bg(move || {
                            let p = theme.get().palette();
                            if store.app_icon.get() == preset {
                                p.accent_soft
                            } else {
                                p.well
                            }
                        })
                        .active(|s| s.opacity(0.84))
                        .focus_visible(move |s| {
                            s.outline(px(2.0))
                                .outline_color(move || theme.get().palette().accent)
                        })
                        .child(
                            image(preset.tile_data_uri())
                                .size(px(56.0))
                                .rounded(px(12.0)),
                        )
                        .child(
                            view()
                                .items_center()
                                .gap(px(2.0))
                                .child(
                                    text(preset.label())
                                        .text_size(crate::ui::fpx(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || {
                                            let p = theme.get().palette();
                                            if store.app_icon.get() == preset {
                                                p.accent
                                            } else {
                                                p.ink
                                            }
                                        }),
                                )
                                .child(
                                    text(preset.subtitle())
                                        .text_size(crate::ui::fpx(10.5))
                                        .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                })),
        )
}
