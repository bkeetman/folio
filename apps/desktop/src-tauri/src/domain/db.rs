use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;

use super::error::DomainError;

#[derive(Debug, Clone, Copy)]
pub struct DomainConnectionOptions {
    pub busy_timeout_ms: u64,
}

impl Default for DomainConnectionOptions {
    fn default() -> Self {
        Self {
            busy_timeout_ms: 5_000,
        }
    }
}

pub fn open_domain_connection(
    path: &Path,
    options: DomainConnectionOptions,
) -> Result<Connection, DomainError> {
    let path_context = || format!("failed to open domain database at {}", path.display());
    let connection = Connection::open(path).map_err(|source| DomainError::Database {
        context: path_context(),
        source,
    })?;

    connection
        .busy_timeout(Duration::from_millis(options.busy_timeout_ms))
        .map_err(|source| DomainError::Database {
            context: format!("failed to configure domain database at {}", path.display()),
            source,
        })?;
    connection
        .execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;",
        )
        .map_err(|source| DomainError::Database {
            context: format!("failed to configure domain database at {}", path.display()),
            source,
        })?;

    Ok(connection)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tempfile_path(name: &str) -> PathBuf {
        let unique = format!("{}-{}-{}", name, std::process::id(), uuid::Uuid::new_v4());
        std::env::temp_dir().join(unique)
    }

    #[test]
    fn opens_with_required_sqlite_pragmas() {
        let db = tempfile_path("pragmas.sqlite");
        let conn = open_domain_connection(&db, DomainConnectionOptions::default()).unwrap();

        assert_eq!(conn.query_row("PRAGMA foreign_keys", [], |row| row.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0)).unwrap(), "wal");
        assert_eq!(conn.query_row("PRAGMA busy_timeout", [], |row| row.get::<_, i64>(0)).unwrap(), 5_000);
        drop(conn);
        std::fs::remove_file(db).unwrap();
    }

    #[test]
    fn reports_the_database_path_in_open_errors() {
        let parent_file = tempfile_path("parent-file");
        std::fs::write(&parent_file, b"not a directory").unwrap();
        let db = parent_file.join("domain.sqlite");
        let result = open_domain_connection(&db, DomainConnectionOptions::default());
        let message = result.unwrap_err().to_string();
        assert!(message.contains("domain.sqlite"));
        std::fs::remove_file(parent_file).unwrap();
    }
}
