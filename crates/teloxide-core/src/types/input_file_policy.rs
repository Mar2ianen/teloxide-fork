/// The source category of an a Telegram input file.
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
    /// Whether a multipart form must add a separate part for this source.
    pub(crate) const fn needs_attach(self) -> bool {
        match self {
            Self::Reader | Self::Path | Self::Memory => true,
            Self::Url | Self::FileId => false,
        }
    }
}
