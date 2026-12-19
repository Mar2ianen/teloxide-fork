#!/usr/bin/env python3
"""Verify Aeneas inputs are exact production helpers through Git symlinks."""

from __future__ import annotations

import os
import sys
from pathlib import Path


EXPECTED_LINKS = {
    "version_admission_policy.rs": (
        "../../../crates/teloxide-storage/src/version_admission_policy.rs",
        "crates/teloxide-storage/src/version_admission_policy.rs",
    ),
    "url_prefix_policy.rs": (
        "../../../crates/teloxide-url/src/url_prefix_policy.rs",
        "crates/teloxide-url/src/url_prefix_policy.rs",
    ),
    "server_failure_policy.rs": (
        "../../../crates/teloxide-core/src/net/server_failure_policy.rs",
        "crates/teloxide-core/src/net/server_failure_policy.rs",
    ),
    "game_score_policy.rs": (
        "../../../crates/teloxide-core/src/requests/validation/game_score_policy.rs",
        "crates/teloxide-core/src/requests/validation/game_score_policy.rs",
    ),
    "outbox_heartbeat_policy.rs": (
        "../../../crates/teloxide-core/src/outbound/outbox_heartbeat_policy.rs",
        "crates/teloxide-core/src/outbound/outbox_heartbeat_policy.rs",
    ),
    "drafter_timer_deadline_policy.rs": (
        "../../../crates/teloxide/src/drafter/timer_deadline_policy.rs",
        "crates/teloxide/src/drafter/timer_deadline_policy.rs",
    ),
    "command_route_policy.rs": (
        "../../../crates/teloxide-macros/src/command_route_policy.rs",
        "crates/teloxide-macros/src/command_route_policy.rs",
    ),
    "drafter_preview_address_policy.rs": (
        "../../../crates/teloxide/src/drafter/preview_address_policy.rs",
        "crates/teloxide/src/drafter/preview_address_policy.rs",
    ),
    "outbound_scheduler_policy.rs": (
        "../../../crates/teloxide-core/src/outbound/scheduler/policy.rs",
        "crates/teloxide-core/src/outbound/scheduler/policy.rs",
    ),
    "cloudflare_sqlite_cas_policy.rs": (
        "../../../crates/teloxide-storage/src/cloudflare_sqlite_cas_policy.rs",
        "crates/teloxide-storage/src/cloudflare_sqlite_cas_policy.rs",
    ),
    "dispatcher_worker_owner.rs": (
        "../../../crates/teloxide/src/dispatching/workers_owner.rs",
        "crates/teloxide/src/dispatching/workers_owner.rs",
    ),
    "inmem_lease_policy.rs": (
        "../../../crates/teloxide-storage/src/inmem_lease_policy.rs",
        "crates/teloxide-storage/src/inmem_lease_policy.rs",
    ),
    "cache_policy.rs": (
        "../../../crates/teloxide-core/src/adaptors/cache_me/policy.rs",
        "crates/teloxide-core/src/adaptors/cache_me/policy.rs",
    ),
    "inaccessible_message_policy.rs": (
        "../../../crates/teloxide-core/src/types/inaccessible_message_policy.rs",
        "crates/teloxide-core/src/types/inaccessible_message_policy.rs",
    ),
    "polling_subscription.rs": (
        "../../../crates/teloxide/src/update_listeners/polling/subscription.rs",
        "crates/teloxide/src/update_listeners/polling/subscription.rs",
    ),
    "renderer_literal_policy.rs": (
        "../../../crates/teloxide-renderer/src/render/literal_policy.rs",
        "crates/teloxide-renderer/src/render/literal_policy.rs",
    ),
    "chat_permissions_inheritance.rs": (
        "../../../crates/teloxide-core/src/types/chat_permissions_inheritance.rs",
        "crates/teloxide-core/src/types/chat_permissions_inheritance.rs",
    ),
    "star_offset.rs": (
        "../../../crates/teloxide/src/sugar/bot/star_transactions/offset.rs",
        "crates/teloxide/src/sugar/bot/star_transactions/offset.rs",
    ),
    "custom_emoji_policy.rs": (
        "../../../crates/teloxide-renderer/src/render/markdown/custom_emoji_policy.rs",
        "crates/teloxide-renderer/src/render/markdown/custom_emoji_policy.rs",
    ),
    "markdown_separator_policy.rs": (
        "../../../crates/teloxide-renderer/src/markdown/separator_policy.rs",
        "crates/teloxide-renderer/src/markdown/separator_policy.rs",
    ),
    "renderer_tag_order.rs": (
        "../../../crates/teloxide-renderer/src/render/tag_order.rs",
        "crates/teloxide-renderer/src/render/tag_order.rs",
    ),
    "pre_fence.rs": (
        "../../../crates/teloxide-renderer/src/render/markdown/pre_fence.rs",
        "crates/teloxide-renderer/src/render/markdown/pre_fence.rs",
    ),
    "message_link_policy.rs": (
        "../../../crates/teloxide-core/src/types/message_link_policy.rs",
        "crates/teloxide-core/src/types/message_link_policy.rs",
    ),
    "sqlite_path_policy.rs": (
        "../../../crates/teloxide-storage/src/sqlite_path_policy.rs",
        "crates/teloxide-storage/src/sqlite_path_policy.rs",
    ),
    "utf16_offset.rs": (
        "../../../crates/teloxide-core/src/types/utf16_offset.rs",
        "crates/teloxide-core/src/types/utf16_offset.rs",
    ),
    "wire_policy.rs": (
        "../../../crates/teloxide-core/src/types/wire_policy.rs",
        "crates/teloxide-core/src/types/wire_policy.rs",
    ),
    "message_policy.rs": (
        "../../../crates/teloxide-core/src/types/message_policy.rs",
        "crates/teloxide-core/src/types/message_policy.rs",
    ),
    "update_policy.rs": (
        "../../../crates/teloxide-core/src/types/update_policy.rs",
        "crates/teloxide-core/src/types/update_policy.rs",
    ),
    "parse_mode_policy.rs": (
        "../../../crates/teloxide-core/src/adaptors/parse_mode_policy.rs",
        "crates/teloxide-core/src/adaptors/parse_mode_policy.rs",
    ),
    "markdown_link_policy.rs": (
        "../../../crates/teloxide-renderer/src/markdown/link_destination_policy.rs",
        "crates/teloxide-renderer/src/markdown/link_destination_policy.rs",
    ),
    "multipart_policy.rs": (
        "../../../crates/teloxide-core/src/serde_multipart/multipart_policy.rs",
        "crates/teloxide-core/src/serde_multipart/multipart_policy.rs",
    ),
    "ephemeral_address_policy.rs": (
        "../../../crates/teloxide-core/src/types/ephemeral_address_policy.rs",
        "crates/teloxide-core/src/types/ephemeral_address_policy.rs",
    ),
    "command_name.rs": (
        "../../../crates/teloxide-macros/src/command_name.rs",
        "crates/teloxide-macros/src/command_name.rs",
    ),
    "get_or_default.rs": (
        "../../../crates/teloxide/src/dispatching/dialogue/get_or_default.rs",
        "crates/teloxide/src/dispatching/dialogue/get_or_default.rs",
    ),
    "help_username.rs": (
        "../../../crates/teloxide/src/utils/command/help_username.rs",
        "crates/teloxide/src/utils/command/help_username.rs",
    ),
    "percentage_policy.rs": (
        "../../../crates/teloxide-core/src/types/percentage/percentage_policy.rs",
        "crates/teloxide-core/src/types/percentage/percentage_policy.rs",
    ),
}


def fail(message: str) -> None:
    raise SystemExit(f"UTF-16 production-source link: {message}")


def main() -> None:
    if len(sys.argv) != 2:
        fail("usage: check_utf16_source_link.py <repository-root>")

    root = Path(sys.argv[1]).resolve()
    for name, (expected_link, production_path) in EXPECTED_LINKS.items():
        source_link = root / "verification/utf16/src" / name
        production = root / production_path

        if not source_link.is_symlink():
            fail(f"{source_link} is not a symlink")
        target = os.readlink(source_link)
        if target != expected_link:
            fail(f"expected link target {expected_link!r}, found {target!r}")
        if production.is_symlink() or not production.is_file():
            fail(f"canonical production path {production} is not a regular file")
        try:
            resolved_link = source_link.resolve(strict=True)
        except OSError as error:
            fail(f"cannot resolve production source: {error}")
        if resolved_link != production:
            fail(f"{source_link} resolves to {resolved_link}, not canonical path {production}")

        print(f"PASS: {source_link.relative_to(root)} is the exact production-source symlink")

    # This is an integration anchor, not a proof of proc-macro expansion.
    # The kernel proof is over the linked Rust source. Its actual typed
    # arguments/results are checked by the macro's integration tests.
    macro = (root / "crates/teloxide-macros/src/bot_commands.rs").read_text()
    if macro.count('include_str!("command_route_policy.rs")') != 1:
        fail("command macro must emit the exact verified command_route_policy.rs source")
    for clause in (
        "command_route_step(#selected, ::std::option::Option::None)",
        "\n                    #selected = command_route_step(",
        "CommandRoute::Legacy((#command, #args, _)) => (#command, #args)",
        "CommandRoute::LegacyError((#username, _, _)) => return #wrong_bot",
    ):
        if macro.count(clause) != 1:
            fail(f"command-route production bridge must be reviewed: {clause!r}")
    print("PASS: command macro emits the verified selector and retains its two legacy exits")

    # Anchor the Rust adapter, not the general WHATWG parsing algorithm:
    # these first offsets are the inputs to the extracted admission predicate.
    url = (root / "crates/teloxide-url/src/extract.rs").read_text()
    for clause in (
        "let colon = raw.find(':');",
        "let slash = raw.find(['/', '?', '#']).unwrap_or(usize::MAX);",
        "colon.filter(|&c| crate::url_prefix_policy::leading_scheme_colon(c, slash));",
        '|| leading_colon.is_some_and(|colon| raw[colon + 1..].starts_with("//"));',
    ):
        if url.count(clause) != 1:
            fail(f"URL scheme prefix production bridge must be reviewed: {clause!r}")
    print("PASS: URL parser routes the first colon through the verified delimiter boundary")

    # Only the numeric policy is extracted. Anchor the common HTTP adapter
    # and error-only branch; response metadata parsing remains runtime-tested.
    request = (root / "crates/teloxide-core/src/net/request.rs").read_text()
    if request.count("deserialize_http_response(status, text)") != 2:
        fail("normal JSON and multipart must both use the same status-aware response projection")
    for clause in (
        "Ok(response @ TelegramResponse::Err { .. }) => {",
        "super::server_failure_policy::server_failure_code(",
        "let envelope_code = error_envelope_code(&text);",
        "envelope_code.as_ref().copied().unwrap_or(0),",
        "return Err(RequestError::Api(ApiError::ServerFailure(code)));",
        "if let Err(source) = envelope_code {",
    ):
        if request.count(clause) != 1:
            fail(f"server-failure projection bridge must be reviewed: {clause!r}")
    print("PASS: accepted error envelopes use the verified 5xx evidence priority")


    # Anchor identity, provisional origin, and commit evidence at the adapter.
    # This is not a proof of these effects: their lifecycle is checked in the
    # InMem and SQLite native transaction tests.
    versions = (root / "crates/teloxide-storage/src/v2.rs").read_text()
    for clause in (
        "let transaction = transaction.and_then(|tx| tx.marker_for(&key));",
        "let instance_matches = d.instance == instance;",
        "let key_matches = instance_matches && &d.key == key;",
        "let issuer = d.transaction.as_ref();",
        "Arc::ptr_eq(issuer, &tx.committed)",
        "issuer.load(Ordering::Acquire)",
        "admit_version(",
        "Some(transaction) => expected.counter_for_tx(instance_id, key, Some(transaction)),",
        "state.generation += 1;\n            snapshot.versions.mark_committed();",
    ):
        if versions.count(clause) != 1:
            fail(f"storage version admission bridge must be reviewed: {clause!r}")
    sqlite = (root / "crates/teloxide-storage/src/sqlite_v2.rs").read_text()
    if sqlite.count(".counter_for_tx(0, &key_owned, Some(&state.versions))") != 2:
        fail("SQLite CAS replace and remove must use the active transaction's version authority")
    commit = "tx.commit().await.map_err(backend_err)?;\n            state.versions.mark_committed();"
    if sqlite.count(commit) != 1:
        fail("SQLite must publish transaction versions only after acknowledged commit")
    print("PASS: InMem and SQLite CAS route identity, owner and commit facts through the verified policy")


if __name__ == "__main__":
    main()
