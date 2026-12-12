#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SqlitePathKind {
    Memory,
    FilePrefix,
    Literal,
}

pub(crate) fn classify_sqlite_path(path: &[u8]) -> SqlitePathKind {
    if path.len() == 8
        && path[0] == b':'
        && path[1] == b'm'
        && path[2] == b'e'
        && path[3] == b'm'
        && path[4] == b'o'
        && path[5] == b'r'
        && path[6] == b'y'
        && path[7] == b':'
    {
        SqlitePathKind::Memory
    } else if path.len() >= 5
        && path[0] == b'f'
        && path[1] == b'i'
        && path[2] == b'l'
        && path[3] == b'e'
        && path[4] == b':'
    {
        SqlitePathKind::FilePrefix
    } else {
        SqlitePathKind::Literal
    }
}

#[cfg(test)]
mod tests {
    use super::{classify_sqlite_path, SqlitePathKind};

    #[test]
    fn exact_memory_token_and_literal_file_prefix_are_distinct() {
        use SqlitePathKind::{FilePrefix, Literal, Memory};

        for (path, expected) in [
            (":memory:", Memory),
            (":memory:x", Literal),
            (":memory", Literal),
            ("file:", FilePrefix),
            ("file:🦀?mode=memory", FilePrefix),
            ("file", Literal),
            ("xfile:", Literal),
            ("File:", Literal),
            ("", Literal),
        ] {
            assert_eq!(classify_sqlite_path(path.as_bytes()), expected, "{path:?}");
        }
    }
}
