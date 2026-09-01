pub mod db;
pub mod error;
pub mod rebuild;
pub mod rebuild_scan;

mod filesystem;
mod idempotency;
mod identity;
mod schema;

pub use db::{open_domain_connection, DomainConnectionOptions};
pub use error::DomainError;
pub use idempotency::{AcceptCommand, AcceptResult, AcceptedCommandRepository};
pub use identity::{ActorIdentity, CommandIdentity, LibraryIdentity};
pub use rebuild::{
    CutoverPaths, CutoverPhase, RebuildCoordinator, RebuildMarker, RecoveryDecision,
};
pub use rebuild_scan::{
    observe_stable_file, ObservationError, RebuildRootProgress, RebuildScanRepository,
    RootScanState, StableFileObservation,
};
pub use schema::{initialize_domain_schema, read_library_identity};

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::{initialize_domain_schema, read_library_identity};

    #[test]
    fn exposes_schema_initialization_through_the_domain_module() {
        let mut connection = Connection::open_in_memory().unwrap();

        let identity = initialize_domain_schema(&mut connection).unwrap();

        assert_eq!(read_library_identity(&connection).unwrap(), identity);
    }
}
