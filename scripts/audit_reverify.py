#!/usr/bin/env python3
"""Single-SHA re-verification probes for audit candidates (read-only)."""
import os, subprocess, sys

os.chdir(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

def read(p):
    try:
        return open(p, encoding='utf-8', errors='replace').read()
    except FileNotFoundError:
        return None

def gitgrep(pattern, paths):
    r = subprocess.run(['git', 'grep', '-l', '-e', pattern, '--'] + paths,
                       capture_output=True, text=True)
    return r.stdout.strip().splitlines() if r.stdout.strip() else []

CHECKS = []
def chk(cid, desc, fn):
    CHECKS.append((cid, desc, fn))

def has(p, s):
    t = read(p)
    return None if t is None else (s in t)

chk('B3-D01', 'BLOCKED_FOREVER_DELAY=365d present', lambda: has('crates/teloxide-core/src/outbound/scheduler.rs', '365 * 24 * 3600'))
chk('B3-D01b', 'promote one-head-per-tick comment', lambda: has('crates/teloxide-core/src/outbound/scheduler.rs', 'exactly the head of each'))
chk('B3-D05', '10s sleep on 5xx (request.rs)', lambda: has('crates/teloxide-core/src/net/request.rs', 'from_secs(10)'))
chk('B3-D06', '17s total timeout default', lambda: has('crates/teloxide-core/src/net.rs', 'from_secs(17)'))
chk('B3-D07', 'OutboundRequestError type exists', lambda: has('crates/teloxide-core/src/outbound/adaptor.rs', 'OutboundRequestError'))
chk('B6-D01', 'webhook secret None-pass compare', lambda: has('crates/teloxide/src/update_listeners/webhooks/axum.rs', 'secret_header.0.as_deref() != secret.as_deref()'))
chk('B6-D02', 'constant-time FIXME still present', lambda: has('crates/teloxide/src/update_listeners/webhooks/axum.rs', 'FIXME: use constant time'))
chk('B6-D08', 'shutdown re-dispatch panic text', lambda: has('crates/teloxide/src/utils/shutdown_token.rs', 'Dispatching is already running'))
chk('B1-D01', 'tagged enum files vs Unknown files', lambda: (len(gitgrep('serde(tag', ['crates/teloxide-core/src/types/'])), len(gitgrep('Unknown', ['crates/teloxide-core/src/types/']))))
chk('B1-D05', 'tme_url unwrap', lambda: has('crates/teloxide-core/src/types/user.rs', 'parse().unwrap()'))
chk('B1-D17', 'timestump typo', lambda: has('crates/teloxide-core/src/types.rs', 'timestump'))
chk('B2-D01a', 'ReplaceSticker=MultipartRequest', lambda: has('crates/teloxide-core/src/bot/api.rs', 'ReplaceStickerInSet = MultipartRequest'))
chk('B2-D01b', 'EditEphemeral=JsonRequest', lambda: has('crates/teloxide-core/src/bot/api.rs', 'EditEphemeralMessageMedia = JsonRequest'))
chk('B2-D02', 'parse_mode send_ref clone', lambda: has('crates/teloxide-core/src/adaptors/parse_mode.rs', 'self.clone().send()'))
chk('B2-D05', 'validation depth param absent (expect False)', lambda: has('crates/teloxide-core/src/requests/validation.rs', 'depth'))
chk('B5-D01', 'for_each_concurrent(None) unbounded', lambda: has('crates/teloxide/src/dispatching/dispatcher.rs', 'for_each_concurrent(None)'))
chk('B5-D17', 'backoff jitter absent', lambda: has('crates/teloxide/src/backoff.rs', 'jitter'))
chk('B7-D01', 'raw BEGIN IMMEDIATE in sqlite_v2', lambda: has('crates/teloxide-storage/src/sqlite_v2.rs', 'BEGIN IMMEDIATE'))
chk('B7-D02', 'Instant::now()+ttl unchecked', lambda: has('crates/teloxide-storage/src/sqlite_v2.rs', 'Instant::now() + ttl'))
chk('B8-D28', 'html escape handles quote?', lambda: has('crates/teloxide-renderer/src/html.rs', '&quot;'))
chk('B8-D30', 'ilog10 unguarded', lambda: has('crates/teloxide-renderer/src/render/tag.rs', 'ilog10'))
chk('B8-D20', 'TargetRef pub variants', lambda: has('crates/teloxide-moderation/src/lib.rs', 'pub enum TargetRef'))
chk('B4-D01', 'unserializers module declared?', lambda: has('crates/teloxide-core/src/serde_multipart/mod.rs', 'mod unserializers'))
chk('B4-D01b', 'unserializers files exist', lambda: os.path.exists('crates/teloxide-core/src/serde_multipart/unserializers.rs'))
chk('B4-D08', 'CODEGEN_WRITE presence check', lambda: has('crates/teloxide-core/src/codegen.rs', 'var_os("TELOXIDE_CODEGEN_WRITE").is_some()'))
chk('B9-D07', 'MSRV downgrade no-op exit 0', lambda: has('.github/workflows/ci.yml', 'exit 0'))
chk('B9-D02', 'ci-pass needs', lambda: has('.github/workflows/ci.yml', 'ci-pass'))
chk('DOC-01', 'missing_docs commented out', lambda: has('crates/teloxide-core/src/lib.rs', '//#![deny(missing_docs)]'))

for cid, desc, fn in CHECKS:
    try:
        print(f"{cid:10s} {desc:55s} -> {fn()}")
    except Exception as e:
        print(f"{cid:10s} {desc:55s} -> ERROR {e}")
