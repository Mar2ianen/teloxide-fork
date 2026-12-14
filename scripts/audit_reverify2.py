#!/usr/bin/env python3
"""Single-SHA re-verification probes, set 2 (remaining candidates). Read-only."""
import os
os.chdir(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

def read(p):
    try:
        return open(p, encoding='utf-8', errors='replace').read()
    except FileNotFoundError:
        return None

def has(p, s):
    t = read(p)
    return None if t is None else (s in t)

def count(p, s):
    t = read(p)
    return None if t is None else t.count(s)

checks = [
 ('B1-D02', 'rich_message plain Value dispatch', lambda: has('crates/teloxide-core/src/types/rich_message.rs', 'serde_json::Value')),
 ('B1-D04', 'Percentage range enforced (0..=100)', lambda: has('crates/teloxide-core/src/types/percentage/percentage.rs', '0..=100') or has('crates/teloxide-core/src/types/percentage.rs', '0..=100')),
 ('B1-D09/B4-D02', 'no MAX cap in serde_multipart', lambda: has('crates/teloxide-core/src/serde_multipart/mod.rs', 'MAX')),
 ('B2-D03', 'cache_me InvalidateMeRequest wiring count', lambda: count('crates/teloxide-core/src/adaptors/cache_me.rs', 'InvalidateMeRequest')),
 ('B2-D06', 'erased.rs Send bound present?', lambda: has('crates/teloxide-core/src/adaptors/erased.rs', 'ErasableRequester: Send')),
 ('B3-D02', 'FIFO-inversion pinning test exists', lambda: has('crates/teloxide-core/src/outbound/scheduler.rs', 'bounded_model_reservation_succession_inverts_fifo')),
 ('B6-D03', 'DefaultBodyLimit explicit?', lambda: has('crates/teloxide/src/update_listeners/webhooks/axum.rs', 'DefaultBodyLimit')),
 ('B7-D05', 'sqlite_path_policy classify fn', lambda: has('crates/teloxide-storage/src/sqlite_path_policy.rs', 'fn classify')),
 ('B8-D01', 'OIDC size caps present (MAX const)', lambda: has('crates/teloxide-auth/src/oidc.rs', 'MAX')),
 ('B8-D36', 'FEATURES_V1 consulted in reputation load (count>1)', lambda: count('crates/teloxide-statistics/src/reputation.rs', 'FEATURES_V1')),
 ('B4-D03', 'dedup in append_attachments?', lambda: has('crates/teloxide-core/src/serde_multipart/mod.rs', 'dedup')),
 ('B9-D08', 'hardcoded axiom audit list', lambda: has('crates/teloxide-core/lean/Proofs/AxiomAudit.lean', 'utf16AuditSourceModules')),
 ('B1-D11', 'MessageEntityKind Unknown variant', lambda: has('crates/teloxide-core/src/types/message_entity.rs', 'Unknown')),
 ('B5-D11', 'sqlite conditional recovery fn', lambda: has('crates/teloxide-storage/src/sqlite_storage.rs', 'recover')),
 ('B3-D07', 'OutboundRequestError source() impl?', lambda: has('crates/teloxide-core/src/outbound/adaptor.rs', 'fn source')),
 ('B2-D09', 'throttle retry unbounded doc', lambda: has('crates/teloxide-core/src/adaptors/throttle/settings.rs', 'retry')),
]
for cid, desc, fn in checks:
    try:
        print(f"{cid:14s} {desc:55s} -> {fn()}")
    except Exception as e:
        print(f"{cid:14s} {desc:55s} -> ERROR {e}")
