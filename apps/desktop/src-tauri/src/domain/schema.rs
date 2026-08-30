use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, TransactionBehavior};
use uuid::Uuid;

use super::{DomainError, LibraryIdentity};

const BASELINE_MIGRATION_ID: &str = "0000_domain_baseline";
const BASELINE_SCHEMA_SQL: &str = include_str!("schema/0000_domain_baseline.sql");

pub fn initialize_domain_schema(
    connection: &mut Connection,
) -> Result<LibraryIdentity, DomainError> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|source| DomainError::Database {
            context: "failed to begin domain schema initialization".to_owned(),
            source,
        })?;

    let migrations_table_exists = transaction
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'domain_migrations')",
            [],
            |row| row.get::<_, bool>(0),
        )
        .map_err(|source| DomainError::Database {
            context: "failed to inspect domain schema tables".to_owned(),
            source,
        })?;

    if !migrations_table_exists {
        transaction
            .execute_batch(BASELINE_SCHEMA_SQL)
            .map_err(|source| DomainError::Database {
                context: "failed to apply domain baseline schema".to_owned(),
                source,
            })?;
        transaction
            .execute(
                "INSERT INTO domain_migrations (id, applied_at_ms) VALUES (?1, ?2)",
                (BASELINE_MIGRATION_ID, current_time_ms()?),
            )
            .map_err(|source| DomainError::Database {
                context: "failed to record domain baseline schema migration".to_owned(),
                source,
            })?;
        transaction
            .execute(
                "INSERT INTO libraries (id, schema_version, created_at_ms) VALUES (?1, 1, ?2)",
                (Uuid::new_v4().to_string(), current_time_ms()?),
            )
            .map_err(|source| DomainError::Database {
                context: "failed to create the domain library identity".to_owned(),
                source,
            })?;
    } else {
        let migration_exists = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM domain_migrations WHERE id = ?1)",
                [BASELINE_MIGRATION_ID],
                |row| row.get::<_, bool>(0),
            )
            .map_err(|source| DomainError::Database {
                context: "failed to inspect domain schema migrations".to_owned(),
                source,
            })?;

        if !migration_exists {
            return Err(DomainError::InvalidState {
                context: "domain migrations exist without the baseline migration".to_owned(),
            });
        }
    }

    let identity = read_library_identity(&transaction)?;
    transaction
        .commit()
        .map_err(|source| DomainError::Database {
            context: "failed to commit domain schema initialization".to_owned(),
            source,
        })?;

    Ok(identity)
}

pub fn read_library_identity(connection: &Connection) -> Result<LibraryIdentity, DomainError> {
    let identities = connection
        .prepare("SELECT id FROM libraries ORDER BY id")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(|source| DomainError::Database {
            context: "failed to read the domain library identity".to_owned(),
            source,
        })?;

    match identities.as_slice() {
        [identity] => Ok(LibraryIdentity(identity.clone())),
        [] => Err(DomainError::InvalidState {
            context: "domain schema has no library identity".to_owned(),
        }),
        _ => Err(DomainError::InvalidState {
            context: "domain schema has more than one library identity".to_owned(),
        }),
    }
}

fn current_time_ms() -> Result<i64, DomainError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| DomainError::InvalidState {
            context: format!("system clock is before the Unix epoch: {error}"),
        })
        .and_then(|duration| {
            i64::try_from(duration.as_millis()).map_err(|_| DomainError::InvalidState {
                context: "system clock is too far after the Unix epoch".to_owned(),
            })
        })
}

#[cfg(test)]
mod tests {
    use rusqlite::{params, Connection};

    use super::{initialize_domain_schema, read_library_identity};

    const REQUIRED_TABLES: &[&str] = &[
        "domain_migrations",
        "libraries",
        "actors",
        "accepted_commands",
        "rebuild_roots",
        "rebuild_file_observations",
    ];

    #[test]
    fn initializes_the_complete_baseline_schema() {
        let mut connection = Connection::open_in_memory().unwrap();

        initialize_domain_schema(&mut connection).unwrap();

        for table in REQUIRED_TABLES {
            let exists = connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)",
                    [table],
                    |row| row.get::<_, bool>(0),
                )
                .unwrap();
            assert!(exists, "missing required table {table}");
        }

        let foreign_key_violations = connection
            .prepare("PRAGMA foreign_key_check")
            .unwrap()
            .query_map([], |_| Ok(()))
            .unwrap()
            .count();
        assert_eq!(foreign_key_violations, 0);

        let library_count = connection
            .query_row("SELECT COUNT(*) FROM libraries", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap();
        assert_eq!(library_count, 1);
    }

    #[test]
    fn reopening_returns_the_existing_library_identity() {
        let mut connection = Connection::open_in_memory().unwrap();

        let created = initialize_domain_schema(&mut connection).unwrap();
        let reopened = initialize_domain_schema(&mut connection).unwrap();

        assert_eq!(reopened, created);
        assert_eq!(read_library_identity(&connection).unwrap(), created);
        assert_eq!(
            connection
                .query_row("SELECT COUNT(*) FROM libraries", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn rejects_multiple_library_identities() {
        let mut connection = Connection::open_in_memory().unwrap();
        initialize_domain_schema(&mut connection).unwrap();
        connection
            .execute(
                "INSERT INTO libraries (id, schema_version, created_at_ms) VALUES ('second-library', 1, 0)",
                [],
            )
            .unwrap();

        let error = read_library_identity(&connection).unwrap_err();

        assert!(matches!(error, super::DomainError::InvalidState { .. }));
    }

    #[test]
    fn baseline_constraints_reject_invalid_rows() {
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();

        let error = connection
            .execute(
                "INSERT INTO libraries (id, schema_version, created_at_ms) VALUES (?1, 2, 0)",
                ["invalid-library"],
            )
            .unwrap_err();
        assert!(error.to_string().contains("CHECK constraint failed"));

        connection
            .execute(
                "INSERT INTO actors (id, installation_id, created_at_ms) VALUES ('actor-1', 'installation-1', 0)",
                [],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO accepted_commands (id, library_id, actor_id, command_kind, idempotency_key, canonical_payload, accepted_at_ms) VALUES ('command-1', ?1, 'actor-1', 'scan', 'request-1', '{}', 0)",
                params![library.0],
            )
            .unwrap();

        assert!(connection
            .execute(
                "INSERT INTO accepted_commands (id, library_id, actor_id, command_kind, idempotency_key, canonical_payload, accepted_at_ms) VALUES ('command-2', ?1, 'actor-1', 'scan', 'request-1', '{}', 0)",
                params![library.0],
            )
            .is_err());
        assert!(connection
            .execute(
                "INSERT INTO rebuild_roots (id, library_id, canonical_path, ordinal, state) VALUES ('root-1', ?1, '/books', 0, 'not-valid')",
                params![library.0],
            )
            .is_err());
    }
}
