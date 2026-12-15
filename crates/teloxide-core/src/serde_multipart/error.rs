use std::{fmt, sync::Arc};

use serde::ser;

use crate::RequestError;

#[derive(Debug, derive_more::From)]
pub(crate) enum Error {
    Custom(String),
    /// A payload shape that multipart serialization does not support
    /// (e.g. a tuple or map as a field value, or a non-string map key).
    /// Returned instead of panicking so custom `Payload`/`MultipartPayload`
    /// implementations fail before any transport call.
    UnsupportedShape(&'static str),
    /// The current Fetch transport cannot take this attachment source.
    #[allow(dead_code)] // Constructed only by the WASM transport and tests.
    UnsupportedAttachmentSource,
    TopLevelNotStruct,
    Fmt(std::fmt::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
}

impl ser::Error for Error {
    fn custom<T>(msg: T) -> Self
    where
        T: fmt::Display,
    {
        Self::Custom(msg.to_string())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Custom(s) => write!(f, "Custom serde error: {s}"),
            Self::UnsupportedShape(shape) => {
                write!(f, "unsupported payload shape for multipart serialization: {shape}")
            }
            Self::UnsupportedAttachmentSource => f.write_str(
                "the WebAssembly Fetch transport requires InputFile::memory for uploads",
            ),
            Self::TopLevelNotStruct => write!(f, "Multipart supports only structs at top level"),
            Self::Fmt(inner) => write!(f, "Formatting error: {inner}"),
            Self::Io(inner) => write!(f, "Io error: {inner}"),
            Self::Json(inner) => write!(f, "Json (de)serialization error: {inner}"),
        }
    }
}

impl std::error::Error for Error {}

impl RequestError {
    /// Returns whether this error was caused while serializing a multipart
    /// request.
    #[must_use]
    pub fn is_multipart_serialization_error(&self) -> bool {
        matches!(
            self,
            Self::Io(error)
                if error.get_ref().is_some_and(|source| source.is::<Error>())
        )
    }
}

impl From<Error> for RequestError {
    fn from(err: Error) -> Self {
        match err {
            Error::Io(ioerr) => RequestError::Io(Arc::new(ioerr)),
            error @ Error::UnsupportedAttachmentSource => RequestError::Io(Arc::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported, error),
            )),

            error => RequestError::Io(Arc::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                error,
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_attachment_is_classified_without_changing_io_kind() {
        let error = RequestError::from(Error::UnsupportedAttachmentSource);
        assert!(error.is_multipart_serialization_error());
        assert!(
            matches!(error, RequestError::Io(io) if io.kind() == std::io::ErrorKind::Unsupported)
        );
    }

    #[test]
    fn serialization_errors_are_distinguished_from_file_io() {
        let serialization_error: RequestError = Error::TopLevelNotStruct.into();
        assert!(matches!(serialization_error, RequestError::Io(_)));
        assert!(serialization_error.is_multipart_serialization_error());

        let io_error: RequestError = Error::Io(std::io::Error::other("read failed")).into();
        assert!(matches!(io_error, RequestError::Io(_)));
        assert!(!io_error.is_multipart_serialization_error());
    }
}
