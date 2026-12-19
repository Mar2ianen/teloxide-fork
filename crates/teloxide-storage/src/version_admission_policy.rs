/// Admit the token's counter for CAS only after the backend has determined
/// its key/instance identity and, for provisional tokens, its transaction
/// authority. Actual identity, locking, commit acknowledgement and counter
/// equality remain obligations of the caller.
pub(crate) const fn admit_version(
    instance_matches: bool,
    key_matches: bool,
    provisional: bool,
    owner_matches: bool,
    commit_acknowledged: bool,
) -> bool {
    instance_matches && key_matches && (!provisional || owner_matches || commit_acknowledged)
}
