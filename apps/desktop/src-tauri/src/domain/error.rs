use std::fmt;

#[derive(Debug)]
pub enum DomainError {
    Database {
        context: String,
        source: rusqlite::Error,
    },
    Io {
        context: String,
        source: std::io::Error,
    },
    InvalidState {
        context: String,
    },
    Validation {
        context: String,
    },
}

impl fmt::Display for DomainError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database { context, source } => write!(formatter, "{context}: {source}"),
            Self::Io { context, source } => write!(formatter, "{context}: {source}"),
            Self::InvalidState { context } => formatter.write_str(context),
            Self::Validation { context } => formatter.write_str(context),
        }
    }
}

impl std::error::Error for DomainError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Database { source, .. } => Some(source),
            Self::Io { source, .. } => Some(source),
            Self::InvalidState { .. } | Self::Validation { .. } => None,
        }
    }
}
