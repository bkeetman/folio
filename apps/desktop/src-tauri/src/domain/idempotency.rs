use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, ErrorCode, OptionalExtension, Transaction, TransactionBehavior};
use uuid::Uuid;

use super::{ActorIdentity, CommandIdentity, DomainError, LibraryIdentity};

#[derive(Debug, Clone, Copy)]
pub struct AcceptCommand<'a> {
    pub library: &'a LibraryIdentity,
    pub actor: &'a ActorIdentity,
    pub command_kind: &'a str,
    pub idempotency_key: &'a str,
    pub canonical_payload: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcceptResult {
    Accepted {
        command: CommandIdentity,
    },
    Replay {
        command: CommandIdentity,
        result_json: Option<String>,
    },
}

pub struct AcceptedCommandRepository<'connection> {
    connection: &'connection mut Connection,
}

impl<'connection> AcceptedCommandRepository<'connection> {
    pub fn new(connection: &'connection mut Connection) -> Self {
        Self { connection }
    }

    pub fn accept(&mut self, command: AcceptCommand<'_>) -> Result<AcceptResult, DomainError> {
        validate_command(command)?;
        self.accept_validated(command)
    }

    pub fn accept_after_validation<F>(
        &mut self,
        command: AcceptCommand<'_>,
        validate: F,
    ) -> Result<AcceptResult, DomainError>
    where
        F: FnOnce(&AcceptCommand<'_>) -> Result<(), DomainError>,
    {
        validate(&command)?;
        self.accept(command)
    }

    fn accept_validated(
        &mut self,
        command: AcceptCommand<'_>,
    ) -> Result<AcceptResult, DomainError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|source| DomainError::Database {
                context: "failed to begin accepted-command transaction".to_owned(),
                source,
            })?;

        ensure_actor(&transaction, command.actor)?;

        if let Some(existing) = find_accepted_command(&transaction, command)? {
            let result = replay_or_conflict(existing, command)?;
            commit(transaction)?;
            return Ok(result);
        }

        let command_identity = CommandIdentity(Uuid::new_v4().to_string());
        let accepted_at_ms = current_time_ms()?;
        match transaction.execute(
            "INSERT INTO accepted_commands \
             (id, library_id, actor_id, command_kind, idempotency_key, canonical_payload, accepted_at_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            (
                &command_identity.0,
                &command.library.0,
                &command.actor.0,
                command.command_kind,
                command.idempotency_key,
                command.canonical_payload,
                accepted_at_ms,
            ),
        ) {
            Ok(_) => {
                commit(transaction)?;
                Ok(AcceptResult::Accepted {
                    command: command_identity,
                })
            }
            Err(source) if is_constraint_violation(&source) => {
                let Some(existing) = find_accepted_command(&transaction, command)? else {
                    return Err(DomainError::Database {
                        context: "accepted-command insert violated a constraint without a replay candidate"
                            .to_owned(),
                        source,
                    });
                };
                let result = replay_or_conflict(existing, command)?;
                commit(transaction)?;
                Ok(result)
            }
            Err(source) => Err(DomainError::Database {
                context: "failed to persist accepted command".to_owned(),
                source,
            }),
        }
    }
}

struct ExistingCommand {
    command: CommandIdentity,
    canonical_payload: String,
    result_json: Option<String>,
}

fn validate_command(command: AcceptCommand<'_>) -> Result<(), DomainError> {
    for (name, value) in [
        ("library identity", command.library.0.as_str()),
        ("actor identity", command.actor.0.as_str()),
        ("command kind", command.command_kind),
        ("idempotency key", command.idempotency_key),
        ("canonical payload", command.canonical_payload),
    ] {
        if value.is_empty() {
            return Err(DomainError::Validation {
                context: format!("{name} must not be empty"),
            });
        }
    }
    Ok(())
}

fn ensure_actor(transaction: &Transaction<'_>, actor: &ActorIdentity) -> Result<(), DomainError> {
    transaction
        .execute(
            "INSERT INTO actors (id, installation_id, created_at_ms) VALUES (?1, ?2, ?3) \
             ON CONFLICT(id) DO NOTHING",
            (&actor.0, &actor.0, current_time_ms()?),
        )
        .map_err(|source| DomainError::Database {
            context: "failed to persist command actor".to_owned(),
            source,
        })?;
    Ok(())
}

fn find_accepted_command(
    transaction: &Transaction<'_>,
    command: AcceptCommand<'_>,
) -> Result<Option<ExistingCommand>, DomainError> {
    transaction
        .query_row(
            "SELECT id, canonical_payload, result_json FROM accepted_commands \
             WHERE library_id = ?1 AND actor_id = ?2 AND command_kind = ?3 AND idempotency_key = ?4",
            (
                &command.library.0,
                &command.actor.0,
                command.command_kind,
                command.idempotency_key,
            ),
            |row| {
                Ok(ExistingCommand {
                    command: CommandIdentity(row.get(0)?),
                    canonical_payload: row.get(1)?,
                    result_json: row.get(2)?,
                })
            },
        )
        .optional()
        .map_err(|source| DomainError::Database {
            context: "failed to read accepted command".to_owned(),
            source,
        })
}

fn replay_or_conflict(
    existing: ExistingCommand,
    command: AcceptCommand<'_>,
) -> Result<AcceptResult, DomainError> {
    if existing.canonical_payload.as_bytes() != command.canonical_payload.as_bytes() {
        return Err(DomainError::Validation {
            context: "idempotency key was already accepted with different canonical intent"
                .to_owned(),
        });
    }
    Ok(AcceptResult::Replay {
        command: existing.command,
        result_json: existing.result_json,
    })
}

fn commit(transaction: Transaction<'_>) -> Result<(), DomainError> {
    transaction
        .commit()
        .map_err(|source| DomainError::Database {
            context: "failed to commit accepted-command transaction".to_owned(),
            source,
        })
}

fn is_constraint_violation(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(sqlite_error, _) if sqlite_error.code == ErrorCode::ConstraintViolation
    )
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
    use std::path::PathBuf;
    use std::sync::{Arc, Barrier};
    use std::thread;

    use rusqlite::Connection;

    use super::super::{
        initialize_domain_schema, open_domain_connection, AcceptCommand, AcceptResult,
        AcceptedCommandRepository, ActorIdentity, CommandIdentity, DomainConnectionOptions,
        DomainError, LibraryIdentity,
    };

    struct TemporaryDatabase {
        path: PathBuf,
    }

    impl TemporaryDatabase {
        fn new() -> Self {
            let name = format!(
                "folio-idempotency-{}-{}.sqlite",
                std::process::id(),
                uuid::Uuid::new_v4()
            );
            Self {
                path: std::env::temp_dir().join(name),
            }
        }
    }

    impl Drop for TemporaryDatabase {
        fn drop(&mut self) {
            for suffix in ["", "-shm", "-wal"] {
                let candidate = format!("{}{}", self.path.display(), suffix);
                let _ = std::fs::remove_file(candidate);
            }
        }
    }

    fn command<'a>(
        library: &'a LibraryIdentity,
        actor: &'a ActorIdentity,
        idempotency_key: &'a str,
        canonical_payload: &'a str,
    ) -> AcceptCommand<'a> {
        AcceptCommand {
            library,
            actor,
            command_kind: "save_metadata",
            idempotency_key,
            canonical_payload,
        }
    }

    #[test]
    fn accepts_and_replays_identical_canonical_intent() {
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let actor = ActorIdentity("installation-1".to_owned());
        let first = command(&library, &actor, "request-1", r#"{"title":"Dune"}"#);
        let mut repo = AcceptedCommandRepository::new(&mut connection);

        let accepted = repo.accept(first.clone()).unwrap();
        let replay = repo.accept(first).unwrap();

        let AcceptResult::Accepted {
            command: accepted_command,
        } = accepted
        else {
            panic!("first acceptance must create a durable command");
        };
        let AcceptResult::Replay {
            command: replayed_command,
            result_json,
        } = replay
        else {
            panic!("identical intent must replay the accepted command");
        };
        assert_eq!(replayed_command, accepted_command);
        assert_eq!(result_json, None);
        assert_eq!(
            connection
                .query_row("SELECT COUNT(*) FROM actors", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn rejects_a_reused_key_with_a_different_canonical_payload() {
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let actor = ActorIdentity("installation-1".to_owned());
        let first = command(&library, &actor, "request-1", r#"{"title":"Dune"}"#);
        let changed_payload = command(&library, &actor, "request-1", r#"{"title":"Dune Messiah"}"#);
        let mut repo = AcceptedCommandRepository::new(&mut connection);

        assert!(matches!(
            repo.accept(first.clone()).unwrap(),
            AcceptResult::Accepted { .. }
        ));
        assert!(matches!(
            repo.accept(first).unwrap(),
            AcceptResult::Replay { .. }
        ));
        assert!(matches!(
            repo.accept(changed_payload).unwrap_err(),
            DomainError::Validation { .. }
        ));
    }

    #[test]
    fn rejected_validation_does_not_claim_the_idempotency_key() {
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let actor = ActorIdentity("installation-1".to_owned());
        let request = command(&library, &actor, "request-1", r#"{"title":"Dune"}"#);
        let mut repo = AcceptedCommandRepository::new(&mut connection);

        let error = repo
            .accept_after_validation(request, |_| {
                Err(DomainError::Validation {
                    context: "review is stale".to_owned(),
                })
            })
            .unwrap_err();

        assert!(matches!(error, DomainError::Validation { .. }));
        drop(repo);
        assert_eq!(
            connection
                .query_row("SELECT COUNT(*) FROM accepted_commands", [], |row| {
                    row.get::<_, i64>(0)
                })
                .unwrap(),
            0
        );
        let mut repo = AcceptedCommandRepository::new(&mut connection);
        assert!(matches!(
            repo.accept_after_validation(request, |_| Ok(())).unwrap(),
            AcceptResult::Accepted { .. }
        ));
    }

    #[test]
    fn concurrent_identical_commands_share_one_durable_command_identity() {
        let database = TemporaryDatabase::new();
        let mut initializer =
            open_domain_connection(&database.path, DomainConnectionOptions::default()).unwrap();
        let library = initialize_domain_schema(&mut initializer).unwrap();
        drop(initializer);

        let first_connection =
            open_domain_connection(&database.path, DomainConnectionOptions::default()).unwrap();
        let second_connection =
            open_domain_connection(&database.path, DomainConnectionOptions::default()).unwrap();
        let actor = ActorIdentity("installation-1".to_owned());
        let barrier = Arc::new(Barrier::new(2));

        let first = thread::spawn({
            let barrier = Arc::clone(&barrier);
            let library = library.clone();
            let actor = actor.clone();
            move || {
                barrier.wait();
                let mut connection = first_connection;
                let mut repo = AcceptedCommandRepository::new(&mut connection);
                repo.accept(command(
                    &library,
                    &actor,
                    "request-1",
                    r#"{"title":"Dune"}"#,
                ))
                .unwrap()
            }
        });
        let second = thread::spawn({
            let barrier = Arc::clone(&barrier);
            let library = library.clone();
            let actor = actor.clone();
            move || {
                barrier.wait();
                let mut connection = second_connection;
                let mut repo = AcceptedCommandRepository::new(&mut connection);
                repo.accept(command(
                    &library,
                    &actor,
                    "request-1",
                    r#"{"title":"Dune"}"#,
                ))
                .unwrap()
            }
        });

        let first_result = first.join().unwrap();
        let second_result = second.join().unwrap();
        let first_command = command_identity(first_result);
        let second_command = command_identity(second_result);

        assert_eq!(first_command, second_command);
        let connection =
            open_domain_connection(&database.path, DomainConnectionOptions::default()).unwrap();
        assert_eq!(
            connection
                .query_row("SELECT COUNT(*) FROM accepted_commands", [], |row| {
                    row.get::<_, i64>(0)
                })
                .unwrap(),
            1
        );
    }

    fn command_identity(result: AcceptResult) -> CommandIdentity {
        match result {
            AcceptResult::Accepted { command } | AcceptResult::Replay { command, .. } => command,
        }
    }
}
