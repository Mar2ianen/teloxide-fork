/// The source category of a Telegram input file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InputFileSourceKind {
    /// A file read from an asynchronous reader.
    Reader,
    /// A file read from a local path.
    Path,
    /// Bytes held in memory.
    Memory,
    /// A URL that Telegram fetches.
    Url,
    /// A file already stored by Telegram.
    FileId,
}

impl InputFileSourceKind {
    /// Whether this source is uploaded as a separate multipart field.
    pub(crate) const fn needs_attach(self) -> bool {
        matches!(self, Self::Reader | Self::Path | Self::Memory)
    }
}
