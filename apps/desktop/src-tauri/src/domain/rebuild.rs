use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    initialize_domain_schema, open_domain_connection, read_library_identity,
    DomainConnectionOptions, DomainError,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutoverPaths {
    pub marker_path: PathBuf,
    pub legacy_database: PathBuf,
    pub backup_database: PathBuf,
    pub temporary_domain_database: PathBuf,
    pub canonical_database: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CutoverPhase {
    PreflightComplete,
    LegacyCheckpointed,
    BackupCreated,
    DomainDatabaseValidated,
    DomainDatabasePublished,
    CacheBackupPending,
    Complete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryDecision {
    KeepLegacyCanonical,
    PublishValidatedDomainDatabase,
    KeepPublishedDomainDatabase,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebuildMarker {
    pub cutover_id: String,
    pub phase: CutoverPhase,
    pub legacy_database: PathBuf,
    pub backup_database: PathBuf,
    pub temporary_domain_database: PathBuf,
    pub canonical_database: PathBuf,
    pub confirmed_roots: Vec<PathBuf>,
    pub updated_at_ms: i64,
}

pub struct RebuildCoordinator {
    paths: CutoverPaths,
}

impl RebuildCoordinator {
    pub fn new(paths: CutoverPaths) -> Self {
        Self { paths }
    }

    pub fn preflight_confirmed_roots(
        &self,
        confirmed_roots: &[PathBuf],
    ) -> Result<Vec<PathBuf>, DomainError> {
        if confirmed_roots.is_empty() {
            return Err(DomainError::Validation {
                context: "a Library rebuild requires at least one confirmed root".to_owned(),
            });
        }

        let mut canonical_roots = confirmed_roots
            .iter()
            .map(|root| {
                let canonical = fs::canonicalize(root).map_err(|source| DomainError::Io {
                    context: format!("failed to access confirmed rebuild root {}", root.display()),
                    source,
                })?;
                let metadata = fs::metadata(&canonical).map_err(|source| DomainError::Io {
                    context: format!(
                        "failed to inspect confirmed rebuild root {}",
                        canonical.display()
                    ),
                    source,
                })?;
                if !metadata.is_dir() {
                    return Err(DomainError::Validation {
                        context: format!(
                            "confirmed rebuild root is not a directory: {}",
                            canonical.display()
                        ),
                    });
                }
                fs::read_dir(&canonical).map_err(|source| DomainError::Io {
                    context: format!(
                        "failed to read confirmed rebuild root {}",
                        canonical.display()
                    ),
                    source,
                })?;
                Ok(canonical)
            })
            .collect::<Result<Vec<_>, DomainError>>()?;

        canonical_roots.sort_by(|left, right| {
            left.components()
                .count()
                .cmp(&right.components().count())
                .then_with(|| left.cmp(right))
        });

        let mut deduplicated = Vec::<PathBuf>::new();
        for root in canonical_roots {
            if !deduplicated.iter().any(|parent| root.starts_with(parent)) {
                deduplicated.push(root);
            }
        }
        Ok(deduplicated)
    }

    /// Runs a new cutover while retaining the guard returned by
    /// `acquire_exclusive_lock` through database publication.
    pub fn rebuild<G, L>(
        &self,
        confirmed_roots: &[PathBuf],
        acquire_exclusive_lock: L,
    ) -> Result<RebuildMarker, DomainError>
    where
        L: FnOnce() -> Result<G, DomainError>,
    {
        let confirmed_roots = self.preflight_confirmed_roots(confirmed_roots)?;
        self.validate_cutover_paths()?;

        let mut marker = RebuildMarker {
            cutover_id: Uuid::new_v4().to_string(),
            phase: CutoverPhase::PreflightComplete,
            legacy_database: self.paths.legacy_database.clone(),
            backup_database: self.paths.backup_database.clone(),
            temporary_domain_database: self.paths.temporary_domain_database.clone(),
            canonical_database: self.paths.canonical_database.clone(),
            confirmed_roots,
            updated_at_ms: current_time_ms()?,
        };
        {
            // The caller owns host locking; retaining its returned guard keeps
            // exclusive ownership through the complete publication section.
            let _exclusive_lock = acquire_exclusive_lock()?;
            self.persist_marker(&marker)?;

            checkpoint_legacy_database(&self.paths.legacy_database)?;
            marker.phase = CutoverPhase::LegacyCheckpointed;
            self.persist_marker(&marker)?;

            copy_and_verify_database(&self.paths.legacy_database, &self.paths.backup_database)?;
            marker.phase = CutoverPhase::BackupCreated;
            self.persist_marker(&marker)?;

            create_and_validate_domain_database(&self.paths.temporary_domain_database)?;
            marker.phase = CutoverPhase::DomainDatabaseValidated;
            self.persist_marker(&marker)?;

            atomic_replace(
                &self.paths.temporary_domain_database,
                &self.paths.canonical_database,
            )?;
            sync_parent(&self.paths.canonical_database)?;
            marker.phase = CutoverPhase::DomainDatabasePublished;
            self.persist_marker(&marker)?;
        }

        marker.phase = CutoverPhase::CacheBackupPending;
        self.persist_marker(&marker)?;
        self.read_marker()
    }

    /// Recovers a durable cutover marker during exclusively owned Domain-host
    /// startup. The caller must already own the host lock while this runs.
    pub fn recover(&self) -> Result<RecoveryDecision, DomainError> {
        let mut marker = self.read_marker()?;
        self.ensure_marker_matches_paths(&marker)?;

        match marker.phase {
            CutoverPhase::PreflightComplete
            | CutoverPhase::LegacyCheckpointed
            | CutoverPhase::BackupCreated => {
                ensure_file_exists(&marker.canonical_database, "legacy canonical database")?;
                Ok(RecoveryDecision::KeepLegacyCanonical)
            }
            CutoverPhase::DomainDatabaseValidated => {
                if marker.temporary_domain_database.exists() {
                    validate_domain_database(&marker.temporary_domain_database)?;
                    atomic_replace(
                        &marker.temporary_domain_database,
                        &marker.canonical_database,
                    )?;
                    sync_parent(&marker.canonical_database)?;
                    marker.phase = CutoverPhase::DomainDatabasePublished;
                    self.persist_marker(&marker)?;
                    Ok(RecoveryDecision::PublishValidatedDomainDatabase)
                } else {
                    validate_domain_database(&marker.canonical_database)?;
                    marker.phase = CutoverPhase::DomainDatabasePublished;
                    self.persist_marker(&marker)?;
                    Ok(RecoveryDecision::KeepPublishedDomainDatabase)
                }
            }
            CutoverPhase::DomainDatabasePublished => {
                validate_domain_database(&marker.canonical_database)?;
                marker.phase = CutoverPhase::CacheBackupPending;
                self.persist_marker(&marker)?;
                Ok(RecoveryDecision::KeepPublishedDomainDatabase)
            }
            CutoverPhase::CacheBackupPending | CutoverPhase::Complete => {
                validate_domain_database(&marker.canonical_database)?;
                Ok(RecoveryDecision::KeepPublishedDomainDatabase)
            }
        }
    }

    pub fn persist_marker(&self, marker: &RebuildMarker) -> Result<(), DomainError> {
        self.ensure_marker_matches_paths(marker)?;
        let marker_parent = parent_directory(&self.paths.marker_path, "rebuild marker")?;
        let temporary_marker = marker_parent.join(format!(
            ".{}.{}.tmp",
            self.paths
                .marker_path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("rebuild-marker"),
            Uuid::new_v4()
        ));
        let mut durable_marker = marker.clone();
        durable_marker.updated_at_ms = current_time_ms()?;
        let serialized =
            serde_json::to_vec(&durable_marker).map_err(|error| DomainError::InvalidState {
                context: format!("failed to serialize rebuild marker: {error}"),
            })?;

        let write_result = (|| {
            let mut file = File::create(&temporary_marker).map_err(|source| DomainError::Io {
                context: format!(
                    "failed to create temporary rebuild marker {}",
                    temporary_marker.display()
                ),
                source,
            })?;
            file.write_all(&serialized)
                .and_then(|()| file.sync_all())
                .map_err(|source| DomainError::Io {
                    context: format!(
                        "failed to durably write temporary rebuild marker {}",
                        temporary_marker.display()
                    ),
                    source,
                })?;
            drop(file);
            atomic_replace(&temporary_marker, &self.paths.marker_path)?;
            sync_parent(&self.paths.marker_path)
        })();

        if write_result.is_err() && temporary_marker.exists() {
            let _ = fs::remove_file(&temporary_marker);
        }
        write_result
    }

    pub fn read_marker(&self) -> Result<RebuildMarker, DomainError> {
        let serialized = fs::read(&self.paths.marker_path).map_err(|source| DomainError::Io {
            context: format!(
                "failed to read rebuild marker {}",
                self.paths.marker_path.display()
            ),
            source,
        })?;
        serde_json::from_slice(&serialized).map_err(|error| DomainError::InvalidState {
            context: format!(
                "failed to decode rebuild marker {}: {error}",
                self.paths.marker_path.display()
            ),
        })
    }

    fn validate_cutover_paths(&self) -> Result<(), DomainError> {
        ensure_file_exists(&self.paths.legacy_database, "legacy database")?;
        let legacy =
            fs::canonicalize(&self.paths.legacy_database).map_err(|source| DomainError::Io {
                context: format!(
                    "failed to canonicalize legacy database {}",
                    self.paths.legacy_database.display()
                ),
                source,
            })?;
        let canonical =
            fs::canonicalize(&self.paths.canonical_database).map_err(|source| DomainError::Io {
                context: format!(
                    "failed to canonicalize canonical database {}",
                    self.paths.canonical_database.display()
                ),
                source,
            })?;
        if legacy != canonical {
            return Err(DomainError::Validation {
                context: "the legacy and canonical database paths must identify the same file"
                    .to_owned(),
            });
        }

        let temporary_parent = canonical_parent(&self.paths.temporary_domain_database)?;
        let canonical_database_parent = canonical_parent(&self.paths.canonical_database)?;
        if temporary_parent != canonical_database_parent {
            return Err(DomainError::Validation {
                context: "temporary and canonical databases must be in the same directory for atomic publication"
                    .to_owned(),
            });
        }

        for (left_name, left, right_name, right) in [
            (
                "backup database",
                &self.paths.backup_database,
                "canonical database",
                &self.paths.canonical_database,
            ),
            (
                "temporary database",
                &self.paths.temporary_domain_database,
                "canonical database",
                &self.paths.canonical_database,
            ),
            (
                "rebuild marker",
                &self.paths.marker_path,
                "canonical database",
                &self.paths.canonical_database,
            ),
        ] {
            if left == right {
                return Err(DomainError::Validation {
                    context: format!("{left_name} and {right_name} paths must be distinct"),
                });
            }
        }
        canonical_parent(&self.paths.backup_database)?;
        canonical_parent(&self.paths.marker_path)?;
        Ok(())
    }

    fn ensure_marker_matches_paths(&self, marker: &RebuildMarker) -> Result<(), DomainError> {
        if marker.legacy_database != self.paths.legacy_database
            || marker.backup_database != self.paths.backup_database
            || marker.temporary_domain_database != self.paths.temporary_domain_database
            || marker.canonical_database != self.paths.canonical_database
        {
            return Err(DomainError::InvalidState {
                context: "rebuild marker paths do not match the configured cutover paths"
                    .to_owned(),
            });
        }
        Ok(())
    }
}

fn checkpoint_legacy_database(path: &Path) -> Result<(), DomainError> {
    {
        let connection = Connection::open(path).map_err(|source| DomainError::Database {
            context: format!("failed to open legacy database {}", path.display()),
            source,
        })?;
        let busy = connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(|source| DomainError::Database {
                context: format!("failed to checkpoint legacy database {}", path.display()),
                source,
            })?;
        if busy != 0 {
            return Err(DomainError::InvalidState {
                context: format!(
                    "legacy database checkpoint remained busy at {}",
                    path.display()
                ),
            });
        }
    }

    File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|source| DomainError::Io {
            context: format!(
                "failed to sync checkpointed legacy database {}",
                path.display()
            ),
            source,
        })?;
    sync_parent(path)
}

fn copy_and_verify_database(source: &Path, backup: &Path) -> Result<(), DomainError> {
    fs::copy(source, backup).map_err(|source_error| DomainError::Io {
        context: format!(
            "failed to copy legacy database {} to backup {}",
            source.display(),
            backup.display()
        ),
        source: source_error,
    })?;
    File::open(backup)
        .and_then(|file| file.sync_all())
        .map_err(|source_error| DomainError::Io {
            context: format!("failed to sync database backup {}", backup.display()),
            source: source_error,
        })?;
    sync_parent(backup)?;

    let source_size = file_size(source)?;
    let backup_size = file_size(backup)?;
    if source_size != backup_size {
        return Err(DomainError::InvalidState {
            context: format!(
                "database backup size mismatch: source has {source_size} bytes and backup has {backup_size} bytes"
            ),
        });
    }

    let source_hash = sha256_file(source)?;
    let backup_hash = sha256_file(backup)?;
    if source_hash != backup_hash {
        return Err(DomainError::InvalidState {
            context: format!("database backup hash mismatch at {}", backup.display()),
        });
    }
    Ok(())
}

fn create_and_validate_domain_database(path: &Path) -> Result<(), DomainError> {
    remove_temporary_database_files(path)?;
    {
        let mut connection = open_domain_connection(path, DomainConnectionOptions::default())?;
        initialize_domain_schema(&mut connection)?;
        validate_connection(&connection, path)?;
        let busy = connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(|source| DomainError::Database {
                context: format!(
                    "failed to checkpoint temporary domain database {}",
                    path.display()
                ),
                source,
            })?;
        if busy != 0 {
            return Err(DomainError::InvalidState {
                context: format!(
                    "temporary domain database checkpoint remained busy at {}",
                    path.display()
                ),
            });
        }
    }
    File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|source| DomainError::Io {
            context: format!("failed to sync domain database {}", path.display()),
            source,
        })?;
    sync_parent(path)?;
    validate_domain_database(path)
}

fn validate_domain_database(path: &Path) -> Result<(), DomainError> {
    ensure_file_exists(path, "domain database")?;
    let connection = Connection::open(path).map_err(|source| DomainError::Database {
        context: format!(
            "failed to open domain database for validation at {}",
            path.display()
        ),
        source,
    })?;
    validate_connection(&connection, path)
}

fn validate_connection(connection: &Connection, path: &Path) -> Result<(), DomainError> {
    let integrity = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))
        .map_err(|source| DomainError::Database {
            context: format!("failed to run integrity check for {}", path.display()),
            source,
        })?;
    if integrity != "ok" {
        return Err(DomainError::InvalidState {
            context: format!(
                "domain database integrity check failed for {}: {integrity}",
                path.display()
            ),
        });
    }

    let foreign_key_violations = connection
        .prepare("PRAGMA foreign_key_check")
        .and_then(|mut statement| {
            let mut rows = statement.query([])?;
            Ok(rows.next()?.is_some())
        })
        .map_err(|source| DomainError::Database {
            context: format!("failed to run foreign-key check for {}", path.display()),
            source,
        })?;
    if foreign_key_violations {
        return Err(DomainError::InvalidState {
            context: format!(
                "domain database foreign-key check failed for {}",
                path.display()
            ),
        });
    }
    read_library_identity(connection)?;
    Ok(())
}

fn remove_temporary_database_files(path: &Path) -> Result<(), DomainError> {
    let mut paths = vec![path.to_path_buf()];
    let mut wal_path = path.as_os_str().to_os_string();
    wal_path.push("-wal");
    paths.push(PathBuf::from(wal_path));
    let mut shm_path = path.as_os_str().to_os_string();
    shm_path.push("-shm");
    paths.push(PathBuf::from(shm_path));
    for temporary in paths {
        if temporary.exists() {
            fs::remove_file(&temporary).map_err(|source| DomainError::Io {
                context: format!(
                    "failed to remove stale temporary database file {}",
                    temporary.display()
                ),
                source,
            })?;
        }
    }
    sync_parent(path)
}

fn file_size(path: &Path) -> Result<u64, DomainError> {
    fs::metadata(path)
        .map(|metadata| metadata.len())
        .map_err(|source| DomainError::Io {
            context: format!("failed to inspect database file {}", path.display()),
            source,
        })
}

fn sha256_file(path: &Path) -> Result<[u8; 32], DomainError> {
    let file = File::open(path).map_err(|source| DomainError::Io {
        context: format!(
            "failed to open database file for hashing at {}",
            path.display()
        ),
        source,
    })?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = reader.read(&mut buffer).map_err(|source| DomainError::Io {
            context: format!("failed to hash database file {}", path.display()),
            source,
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().into())
}

fn ensure_file_exists(path: &Path, label: &str) -> Result<(), DomainError> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(()),
        Ok(_) => Err(DomainError::Validation {
            context: format!("{label} is not a file: {}", path.display()),
        }),
        Err(source) => Err(DomainError::Io {
            context: format!("failed to access {label} at {}", path.display()),
            source,
        }),
    }
}

fn canonical_parent(path: &Path) -> Result<PathBuf, DomainError> {
    let parent = parent_directory(path, "cutover path")?;
    fs::canonicalize(parent).map_err(|source| DomainError::Io {
        context: format!("failed to access cutover directory {}", parent.display()),
        source,
    })
}

fn parent_directory<'a>(path: &'a Path, label: &str) -> Result<&'a Path, DomainError> {
    path.parent().ok_or_else(|| DomainError::Validation {
        context: format!("{label} has no parent directory: {}", path.display()),
    })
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

#[cfg(unix)]
fn sync_parent(path: &Path) -> Result<(), DomainError> {
    let parent = parent_directory(path, "durable file")?;
    File::open(parent)
        .and_then(|directory| directory.sync_all())
        .map_err(|source| DomainError::Io {
            context: format!(
                "failed to sync parent directory {} after updating {}",
                parent.display(),
                path.display()
            ),
            source,
        })
}

#[cfg(not(unix))]
fn sync_parent(_path: &Path) -> Result<(), DomainError> {
    Ok(())
}

#[cfg(unix)]
fn atomic_replace(source: &Path, destination: &Path) -> Result<(), DomainError> {
    ensure_same_directory(source, destination)?;
    fs::rename(source, destination).map_err(|source_error| DomainError::Io {
        context: format!(
            "failed to atomically replace {} with {}",
            destination.display(),
            source.display()
        ),
        source: source_error,
    })
}

#[cfg(windows)]
fn atomic_replace(source: &Path, destination: &Path) -> Result<(), DomainError> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    use windows_sys::Win32::Storage::FileSystem::{ReplaceFileW, REPLACEFILE_WRITE_THROUGH};

    ensure_same_directory(source, destination)?;
    if !destination.exists() {
        return fs::rename(source, destination).map_err(|source_error| DomainError::Io {
            context: format!(
                "failed to atomically publish {} as {}",
                source.display(),
                destination.display()
            ),
            source: source_error,
        });
    }

    let source_wide = source
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let destination_wide = destination
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let replaced = unsafe {
        ReplaceFileW(
            destination_wide.as_ptr(),
            source_wide.as_ptr(),
            ptr::null(),
            REPLACEFILE_WRITE_THROUGH,
            ptr::null(),
            ptr::null(),
        )
    };
    if replaced == 0 {
        return Err(DomainError::Io {
            context: format!(
                "failed to atomically replace {} with {}",
                destination.display(),
                source.display()
            ),
            source: std::io::Error::last_os_error(),
        });
    }
    Ok(())
}

fn ensure_same_directory(source: &Path, destination: &Path) -> Result<(), DomainError> {
    let source_parent = canonical_parent(source)?;
    let destination_parent = canonical_parent(destination)?;
    if source_parent != destination_parent {
        return Err(DomainError::Validation {
            context: format!(
                "atomic replacement requires the same directory: {} and {}",
                source.display(),
                destination.display()
            ),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    use rusqlite::Connection;
    use uuid::Uuid;

    use super::{CutoverPaths, CutoverPhase, RebuildCoordinator, RebuildMarker, RecoveryDecision};
    use crate::domain::{initialize_domain_schema, read_library_identity};

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "folio-{name}-{}-{}",
                std::process::id(),
                Uuid::new_v4()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn paths(directory: &TestDirectory) -> CutoverPaths {
        CutoverPaths {
            marker_path: directory.path().join("rebuild.json"),
            legacy_database: directory.path().join("folio.db"),
            backup_database: directory.path().join("folio-pre-domain-1700000000000.db"),
            temporary_domain_database: directory.path().join("folio.domain.tmp.db"),
            canonical_database: directory.path().join("folio.db"),
        }
    }

    fn create_legacy_database(path: &Path) {
        let connection = Connection::open(path).unwrap();
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE legacy_books (id INTEGER PRIMARY KEY, title TEXT NOT NULL);
                 INSERT INTO legacy_books (title) VALUES ('The Left Hand of Darkness');",
            )
            .unwrap();
    }

    fn create_domain_database(path: &Path) {
        let mut connection = Connection::open(path).unwrap();
        initialize_domain_schema(&mut connection).unwrap();
    }

    fn marker(paths: &CutoverPaths, roots: Vec<PathBuf>, phase: CutoverPhase) -> RebuildMarker {
        RebuildMarker {
            cutover_id: "cutover-test".to_owned(),
            phase,
            legacy_database: paths.legacy_database.clone(),
            backup_database: paths.backup_database.clone(),
            temporary_domain_database: paths.temporary_domain_database.clone(),
            canonical_database: paths.canonical_database.clone(),
            confirmed_roots: roots,
            updated_at_ms: 1_700_000_000_000,
        }
    }

    #[test]
    fn recovers_every_durable_cutover_phase_without_ambiguous_canonical_state() {
        let cases = [
            (
                CutoverPhase::PreflightComplete,
                RecoveryDecision::KeepLegacyCanonical,
            ),
            (
                CutoverPhase::LegacyCheckpointed,
                RecoveryDecision::KeepLegacyCanonical,
            ),
            (
                CutoverPhase::BackupCreated,
                RecoveryDecision::KeepLegacyCanonical,
            ),
            (
                CutoverPhase::DomainDatabaseValidated,
                RecoveryDecision::PublishValidatedDomainDatabase,
            ),
            (
                CutoverPhase::DomainDatabasePublished,
                RecoveryDecision::KeepPublishedDomainDatabase,
            ),
            (
                CutoverPhase::CacheBackupPending,
                RecoveryDecision::KeepPublishedDomainDatabase,
            ),
            (
                CutoverPhase::Complete,
                RecoveryDecision::KeepPublishedDomainDatabase,
            ),
        ];

        for (phase, expected) in cases {
            let directory = TestDirectory::new("phase-recovery");
            let paths = paths(&directory);
            let root = directory.path().join("books");
            fs::create_dir(&root).unwrap();

            match phase {
                CutoverPhase::PreflightComplete
                | CutoverPhase::LegacyCheckpointed
                | CutoverPhase::BackupCreated => create_legacy_database(&paths.canonical_database),
                CutoverPhase::DomainDatabaseValidated => {
                    create_legacy_database(&paths.canonical_database);
                    create_domain_database(&paths.temporary_domain_database);
                }
                CutoverPhase::DomainDatabasePublished
                | CutoverPhase::CacheBackupPending
                | CutoverPhase::Complete => create_domain_database(&paths.canonical_database),
            }

            let coordinator = RebuildCoordinator::new(paths.clone());
            coordinator
                .persist_marker(&marker(&paths, vec![root], phase))
                .unwrap();

            assert_eq!(coordinator.recover().unwrap(), expected);

            let canonical = Connection::open(&paths.canonical_database).unwrap();
            match expected {
                RecoveryDecision::KeepLegacyCanonical => {
                    let title: String = canonical
                        .query_row("SELECT title FROM legacy_books", [], |row| row.get(0))
                        .unwrap();
                    assert_eq!(title, "The Left Hand of Darkness");
                }
                RecoveryDecision::PublishValidatedDomainDatabase
                | RecoveryDecision::KeepPublishedDomainDatabase => {
                    read_library_identity(&canonical).unwrap();
                }
            }
        }
    }

    #[test]
    fn recovery_finishes_marker_advancement_after_publication_crash() {
        let directory = TestDirectory::new("publication-crash");
        let paths = paths(&directory);
        let root = directory.path().join("books");
        fs::create_dir(&root).unwrap();
        create_domain_database(&paths.canonical_database);
        let coordinator = RebuildCoordinator::new(paths.clone());
        coordinator
            .persist_marker(&marker(
                &paths,
                vec![root],
                CutoverPhase::DomainDatabaseValidated,
            ))
            .unwrap();

        assert_eq!(
            coordinator.recover().unwrap(),
            RecoveryDecision::KeepPublishedDomainDatabase
        );
        assert_eq!(
            coordinator.read_marker().unwrap().phase,
            CutoverPhase::DomainDatabasePublished
        );
    }

    #[test]
    fn preflight_rejects_an_empty_root_set() {
        let directory = TestDirectory::new("empty-roots");
        let coordinator = RebuildCoordinator::new(paths(&directory));

        let error = coordinator.preflight_confirmed_roots(&[]).unwrap_err();

        assert!(error.to_string().contains("at least one"));
    }

    #[test]
    fn preflight_canonicalizes_and_overlap_deduplicates_roots() {
        let directory = TestDirectory::new("root-deduplication");
        let parent = directory.path().join("library");
        let nested = parent.join("fiction");
        fs::create_dir_all(&nested).unwrap();
        let coordinator = RebuildCoordinator::new(paths(&directory));

        let roots = coordinator
            .preflight_confirmed_roots(&[nested, parent.join("."), parent.clone()])
            .unwrap();

        assert_eq!(roots, vec![fs::canonicalize(parent).unwrap()]);
    }

    #[test]
    fn inaccessible_root_fails_before_lock_or_backup() {
        let directory = TestDirectory::new("inaccessible-root");
        let paths = paths(&directory);
        create_legacy_database(&paths.legacy_database);
        let coordinator = RebuildCoordinator::new(paths.clone());
        let lock_acquired = Cell::new(false);

        let result = coordinator.rebuild(&[directory.path().join("missing")], || {
            lock_acquired.set(true);
            Ok(())
        });

        assert!(result.is_err());
        assert!(!lock_acquired.get());
        assert!(!paths.backup_database.exists());
    }

    #[test]
    fn lock_failure_leaves_no_cutover_marker_or_backup() {
        let directory = TestDirectory::new("lock-failure");
        let paths = paths(&directory);
        create_legacy_database(&paths.legacy_database);
        let root = directory.path().join("books");
        fs::create_dir(&root).unwrap();
        let coordinator = RebuildCoordinator::new(paths.clone());

        let result = coordinator.rebuild::<(), _>(&[root], || {
            Err(crate::domain::DomainError::InvalidState {
                context: "domain host lock is already held".to_owned(),
            })
        });

        assert!(result.is_err());
        assert!(!paths.marker_path.exists());
        assert!(!paths.backup_database.exists());
    }

    #[test]
    fn rebuild_preserves_book_files_and_publishes_a_valid_domain_database() {
        let directory = TestDirectory::new("complete-rebuild");
        let paths = paths(&directory);
        create_legacy_database(&paths.legacy_database);
        let root = directory.path().join("books");
        fs::create_dir(&root).unwrap();
        let book = root.join("book.epub");
        let original = b"book bytes that must never change";
        fs::write(&book, original).unwrap();
        let lock_live = Rc::new(Cell::new(false));

        struct LockGuard(Rc<Cell<bool>>);
        impl Drop for LockGuard {
            fn drop(&mut self) {
                self.0.set(false);
            }
        }

        let coordinator = RebuildCoordinator::new(paths.clone());
        let lock_state = Rc::clone(&lock_live);
        let completed = coordinator
            .rebuild(&[root], move || {
                lock_state.set(true);
                Ok(LockGuard(lock_state))
            })
            .unwrap();

        assert_eq!(completed.phase, CutoverPhase::CacheBackupPending);
        assert!(
            !lock_live.get(),
            "database publication lock must be released"
        );
        assert_eq!(fs::read(book).unwrap(), original);
        assert!(paths.backup_database.exists());
        let backup = Connection::open(&paths.backup_database).unwrap();
        assert_eq!(
            backup
                .query_row("SELECT COUNT(*) FROM legacy_books", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        let canonical = Connection::open(&paths.canonical_database).unwrap();
        read_library_identity(&canonical).unwrap();
    }

    #[test]
    fn atomic_replace_publishes_over_an_existing_destination() {
        let directory = TestDirectory::new("atomic-replace");
        let source = directory.path().join("replacement.db");
        let destination = directory.path().join("canonical.db");
        fs::write(&source, b"validated domain bytes").unwrap();
        fs::write(&destination, b"legacy bytes").unwrap();

        super::atomic_replace(&source, &destination).unwrap();

        assert_eq!(fs::read(&destination).unwrap(), b"validated domain bytes");
        assert!(!source.exists());
    }
}
