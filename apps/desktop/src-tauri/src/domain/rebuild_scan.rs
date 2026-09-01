use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, TransactionBehavior};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::filesystem::filesystem_identity;
use super::{DomainError, LibraryIdentity};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StableFileObservation {
    pub canonical_path: PathBuf,
    pub filesystem_identity: Option<String>,
    pub size_bytes: u64,
    pub modified_at_ms: i64,
    pub sha256: String,
}

#[derive(Debug)]
pub enum ObservationError {
    ChangedDuringRead,
    Domain(DomainError),
}

impl std::fmt::Display for ObservationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ChangedDuringRead => formatter.write_str("file changed while it was observed"),
            Self::Domain(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for ObservationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ChangedDuringRead => None,
            Self::Domain(error) => Some(error),
        }
    }
}

pub fn observe_stable_file<T>(
    path: &Path,
    extract: impl FnOnce(&[u8]) -> Result<T, DomainError>,
) -> Result<(StableFileObservation, T), ObservationError> {
    match observe_file_once(path, None, extract)? {
        FileObservationAttempt::Stable(observation, extracted) => {
            Ok((observation.into_stable(), extracted))
        }
        FileObservationAttempt::ChangedDuringRead(_) => Err(ObservationError::ChangedDuringRead),
    }
}

enum FileObservationAttempt<T> {
    Stable(FileObservationData, T),
    ChangedDuringRead(FileObservationData),
}

#[derive(Debug, Clone)]
struct FileObservationData {
    canonical_path: PathBuf,
    filesystem_identity: Option<String>,
    size_bytes: u64,
    modified_at_ms: i64,
    sha256: String,
}

impl FileObservationData {
    fn into_stable(self) -> StableFileObservation {
        StableFileObservation {
            canonical_path: self.canonical_path,
            filesystem_identity: self.filesystem_identity,
            size_bytes: self.size_bytes,
            modified_at_ms: self.modified_at_ms,
            sha256: self.sha256,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MetadataSnapshot {
    size_bytes: u64,
    modified_at: SystemTime,
    filesystem_identity: Option<String>,
}

fn observe_file_once<T>(
    path: &Path,
    confirmed_root: Option<&Path>,
    extract: impl FnOnce(&[u8]) -> Result<T, DomainError>,
) -> Result<FileObservationAttempt<T>, ObservationError> {
    let canonical_path = canonicalize_rebuild_file(path)?;
    ensure_utf8_path(&canonical_path, "rebuild file").map_err(ObservationError::Domain)?;
    if let Some(root) = confirmed_root {
        ensure_path_is_within_current_root(path, root)?;
    }
    let mut file = File::open(&canonical_path).map_err(|source| {
        ObservationError::Domain(DomainError::Io {
            context: format!("failed to open rebuild file {}", canonical_path.display()),
            source,
        })
    })?;
    let before_metadata = file.metadata().map_err(|source| {
        ObservationError::Domain(DomainError::Io {
            context: format!(
                "failed to inspect rebuild file {} before extraction",
                path.display()
            ),
            source,
        })
    })?;
    let before = metadata_snapshot(&file, &canonical_path, &before_metadata)?;
    let current_before_read = current_file_snapshot(path, confirmed_root)?;
    if current_before_read.canonical_path != canonical_path
        || metadata_changed_during_read(&before, &current_before_read.metadata)
    {
        return Err(ObservationError::Domain(DomainError::Validation {
            context: format!(
                "rebuild file changed before it could be safely observed: {}",
                path.display()
            ),
        }));
    }

    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|source| {
        ObservationError::Domain(DomainError::Io {
            context: format!("failed to read rebuild file {}", path.display()),
            source,
        })
    })?;
    let sha256 = format!("{:x}", Sha256::digest(&bytes));
    let extracted = extract(&bytes).map_err(ObservationError::Domain)?;
    let after_handle_metadata = file.metadata().map_err(|source| {
        ObservationError::Domain(DomainError::Io {
            context: format!(
                "failed to inspect bound rebuild file {} after extraction",
                canonical_path.display()
            ),
            source,
        })
    })?;
    let after_handle = metadata_snapshot(&file, &canonical_path, &after_handle_metadata)?;
    let observation = FileObservationData {
        canonical_path,
        filesystem_identity: before.filesystem_identity.clone(),
        size_bytes: before.size_bytes,
        modified_at_ms: modified_at_ms(before.modified_at)?,
        sha256,
    };
    let current_bound = current_metadata_snapshot(&observation.canonical_path);
    let current_requested = current_file_snapshot(path, confirmed_root);
    if metadata_changed_during_read(&before, &after_handle)
        || current_bound.as_ref().map_or(true, |current| {
            metadata_changed_during_read(&before, current)
        })
        || current_requested.as_ref().map_or(true, |current| {
            current.canonical_path != observation.canonical_path
                || metadata_changed_during_read(&before, &current.metadata)
        })
    {
        Ok(FileObservationAttempt::ChangedDuringRead(observation))
    } else {
        Ok(FileObservationAttempt::Stable(observation, extracted))
    }
}

struct CurrentFileSnapshot {
    canonical_path: PathBuf,
    metadata: MetadataSnapshot,
}

fn canonicalize_rebuild_file(path: &Path) -> Result<PathBuf, ObservationError> {
    fs::canonicalize(path).map_err(|source| {
        ObservationError::Domain(DomainError::Io {
            context: format!("failed to canonicalize rebuild file {}", path.display()),
            source,
        })
    })
}

fn current_file_snapshot(
    path: &Path,
    confirmed_root: Option<&Path>,
) -> Result<CurrentFileSnapshot, ObservationError> {
    if let Some(root) = confirmed_root {
        ensure_current_confirmed_root(root).map_err(ObservationError::Domain)?;
    }
    let canonical_path = canonicalize_rebuild_file(path)?;
    if let Some(root) = confirmed_root {
        if !canonical_path.starts_with(root) {
            return Err(ObservationError::Domain(DomainError::Validation {
                context: format!(
                    "rebuild file resolves outside its confirmed root: {}",
                    path.display()
                ),
            }));
        }
    }
    let file = File::open(&canonical_path).map_err(|source| {
        ObservationError::Domain(DomainError::Io {
            context: format!(
                "failed to open current rebuild file {}",
                canonical_path.display()
            ),
            source,
        })
    })?;
    let metadata = file.metadata().map_err(|source| {
        ObservationError::Domain(DomainError::Io {
            context: format!(
                "failed to inspect current rebuild file {}",
                canonical_path.display()
            ),
            source,
        })
    })?;
    Ok(CurrentFileSnapshot {
        metadata: metadata_snapshot(&file, &canonical_path, &metadata)?,
        canonical_path,
    })
}

fn ensure_path_is_within_current_root(path: &Path, root: &Path) -> Result<(), ObservationError> {
    let current = current_file_snapshot(path, Some(root))?;
    if current.canonical_path.starts_with(root) {
        Ok(())
    } else {
        Err(ObservationError::Domain(DomainError::Validation {
            context: format!(
                "rebuild file resolves outside its confirmed root: {}",
                path.display()
            ),
        }))
    }
}

fn metadata_snapshot(
    file: &File,
    path: &Path,
    metadata: &fs::Metadata,
) -> Result<MetadataSnapshot, ObservationError> {
    Ok(MetadataSnapshot {
        size_bytes: metadata.len(),
        modified_at: metadata.modified().map_err(|source| {
            ObservationError::Domain(DomainError::Io {
                context: format!(
                    "failed to read rebuild file modification time for {}",
                    path.display()
                ),
                source,
            })
        })?,
        filesystem_identity: Some(
            filesystem_identity(file, metadata, path)
                .map_err(ObservationError::Domain)?
                .persistent_key(),
        ),
    })
}

fn current_metadata_snapshot(path: &Path) -> Result<MetadataSnapshot, ObservationError> {
    let file = File::open(path).map_err(|source| {
        ObservationError::Domain(DomainError::Io {
            context: format!("failed to open current rebuild file {}", path.display()),
            source,
        })
    })?;
    let metadata = file.metadata().map_err(|source| {
        ObservationError::Domain(DomainError::Io {
            context: format!("failed to inspect current rebuild file {}", path.display()),
            source,
        })
    })?;
    metadata_snapshot(&file, path, &metadata)
}

fn metadata_changed_during_read(before: &MetadataSnapshot, after: &MetadataSnapshot) -> bool {
    before.size_bytes != after.size_bytes
        || before.modified_at != after.modified_at
        || before.filesystem_identity != after.filesystem_identity
}

fn modified_at_ms(modified_at: SystemTime) -> Result<i64, ObservationError> {
    match modified_at.duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_millis()).map_err(|_| {
            ObservationError::Domain(DomainError::InvalidState {
                context: "rebuild file modification time is too far after the Unix epoch"
                    .to_owned(),
            })
        }),
        Err(error) => {
            let duration = error.duration();
            let has_submillisecond_fraction = duration.subsec_nanos() % 1_000_000 != 0;
            let magnitude = duration
                .as_millis()
                .checked_add(u128::from(has_submillisecond_fraction))
                .ok_or_else(|| {
                    ObservationError::Domain(DomainError::InvalidState {
                        context: "rebuild file modification time is too far before the Unix epoch"
                            .to_owned(),
                    })
                })?;
            let signed = i128::try_from(magnitude)
                .ok()
                .and_then(|magnitude| magnitude.checked_neg())
                .and_then(|milliseconds| i64::try_from(milliseconds).ok())
                .ok_or_else(|| {
                    ObservationError::Domain(DomainError::InvalidState {
                        context: "rebuild file modification time is too far before the Unix epoch"
                            .to_owned(),
                    })
                })?;
            Ok(signed)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootScanState {
    Pending,
    Running,
    NeedsAttention,
    Complete,
    Removed,
}

impl RootScanState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::NeedsAttention => "needs_attention",
            Self::Complete => "complete",
            Self::Removed => "removed",
        }
    }

    fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "pending" => Ok(Self::Pending),
            "running" => Ok(Self::Running),
            "needs_attention" => Ok(Self::NeedsAttention),
            "complete" => Ok(Self::Complete),
            "removed" => Ok(Self::Removed),
            _ => Err(DomainError::InvalidState {
                context: format!("rebuild root has an unknown scan state {value:?}"),
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebuildRootProgress {
    pub canonical_path: PathBuf,
    pub state: RootScanState,
    pub cursor: Option<PathBuf>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileObservationState {
    Stable,
    Deferred,
    Problem,
}

impl FileObservationState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Deferred => "deferred",
            Self::Problem => "problem",
        }
    }

    fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "stable" => Ok(Self::Stable),
            "deferred" => Ok(Self::Deferred),
            "problem" => Ok(Self::Problem),
            _ => Err(DomainError::InvalidState {
                context: format!("rebuild file observation has an unknown state {value:?}"),
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebuildFileObservation {
    pub root_path: PathBuf,
    pub observation: StableFileObservation,
    pub state: FileObservationState,
}

pub struct RebuildScanRepository<'connection> {
    connection: &'connection mut Connection,
    library: LibraryIdentity,
}

impl<'connection> RebuildScanRepository<'connection> {
    pub fn new(connection: &'connection mut Connection, library: &LibraryIdentity) -> Self {
        Self {
            connection,
            library: library.clone(),
        }
    }

    pub fn register_confirmed_roots(
        &mut self,
        confirmed_roots: &[PathBuf],
    ) -> Result<(), DomainError> {
        let registrations = canonical_confirmed_roots(confirmed_roots)?
            .into_iter()
            .map(|canonical_path| RootRegistration {
                canonical_path,
                state: RootScanState::Pending,
                error: None,
            })
            .collect();
        self.register_roots(registrations)
    }

    /// Persists the canonical root set already confirmed in a durable rebuild
    /// marker. A root that became unavailable after cutover preflight remains
    /// registered as actionable work instead of blocking reachable roots.
    pub fn register_marker_roots(&mut self, marker_roots: &[PathBuf]) -> Result<(), DomainError> {
        if marker_roots.is_empty() {
            return Err(DomainError::Validation {
                context: "a rebuild marker must contain at least one confirmed root".to_owned(),
            });
        }
        let registrations = marker_roots
            .iter()
            .map(|root| marker_root_registration(root))
            .collect::<Result<Vec<_>, DomainError>>()?;
        self.register_roots(registrations)
    }

    fn register_roots(&mut self, registrations: Vec<RootRegistration>) -> Result<(), DomainError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|source| DomainError::Database {
                context: "failed to begin confirmed rebuild-root registration".to_owned(),
                source,
            })?;
        for (ordinal, registration) in registrations.iter().enumerate() {
            let ordinal = i64::try_from(ordinal).map_err(|_| DomainError::InvalidState {
                context: "too many confirmed rebuild roots".to_owned(),
            })?;
            transaction
                .execute(
                    "INSERT INTO rebuild_roots \
                     (id, library_id, canonical_path, ordinal, state, error_json) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                     ON CONFLICT(library_id, canonical_path) DO NOTHING",
                    params![
                        Uuid::new_v4().to_string(),
                        self.library.0,
                        ensure_utf8_path(&registration.canonical_path, "confirmed rebuild root")?,
                        ordinal,
                        registration.state.as_str(),
                        registration.error.as_deref().map(json_string),
                    ],
                )
                .map_err(|source| DomainError::Database {
                    context: "failed to register confirmed rebuild root".to_owned(),
                    source,
                })?;
        }
        transaction
            .commit()
            .map_err(|source| DomainError::Database {
                context: "failed to commit confirmed rebuild-root registration".to_owned(),
                source,
            })?;
        Ok(())
    }

    /// Extracts only bytes from stable file observations. The callback must not
    /// mutate Library state; this primitive persists observations, not books.
    pub fn scan_pending_roots<F>(&mut self, mut extract: F) -> Result<(), DomainError>
    where
        F: FnMut(&Path, &[u8]) -> Result<(), DomainError>,
    {
        for root in self.roots_needing_scan()? {
            self.scan_root(&root, &mut extract)?;
        }
        Ok(())
    }

    pub fn retry_root(&mut self, root: &Path) -> Result<(), DomainError> {
        self.update_root_state(root, RootScanState::Pending, None)
    }

    pub fn remove_root(&mut self, root: &Path) -> Result<(), DomainError> {
        self.update_root_state(root, RootScanState::Removed, None)
    }

    pub fn root_states(&self) -> Result<Vec<RebuildRootProgress>, DomainError> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT canonical_path, state, cursor_json, error_json FROM rebuild_roots \
             WHERE library_id = ?1 ORDER BY ordinal",
            )
            .map_err(|source| DomainError::Database {
                context: "failed to prepare rebuild root state query".to_owned(),
                source,
            })?;
        let rows = statement
            .query_map([&self.library.0], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(|source| DomainError::Database {
                context: "failed to query rebuild root states".to_owned(),
                source,
            })?;
        let progress = rows
            .map(|row| {
                let (canonical_path, state, cursor_json, error_json) =
                    row.map_err(|source| DomainError::Database {
                        context: "failed to read rebuild root state".to_owned(),
                        source,
                    })?;
                Ok(RebuildRootProgress {
                    canonical_path: PathBuf::from(canonical_path),
                    state: RootScanState::parse(&state)?,
                    cursor: parse_cursor(cursor_json)?,
                    error: parse_error(error_json)?,
                })
            })
            .collect();
        progress
    }

    pub fn observations(&self) -> Result<Vec<RebuildFileObservation>, DomainError> {
        let mut statement = self.connection.prepare(
            "SELECT roots.canonical_path, observations.canonical_path, observations.filesystem_identity, \
                    observations.size_bytes, observations.modified_at_ms, observations.sha256, observations.state \
             FROM rebuild_file_observations observations \
             JOIN rebuild_roots roots ON roots.id = observations.rebuild_root_id \
             WHERE roots.library_id = ?1 ORDER BY roots.ordinal, observations.canonical_path",
        ).map_err(|source| DomainError::Database {
            context: "failed to prepare rebuild observation query".to_owned(), source,
        })?;
        let rows = statement
            .query_map([&self.library.0], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                ))
            })
            .map_err(|source| DomainError::Database {
                context: "failed to query rebuild observations".to_owned(),
                source,
            })?;
        let observations = rows
            .map(|row| {
                let (
                    root_path,
                    canonical_path,
                    filesystem_identity,
                    size_bytes,
                    modified_at_ms,
                    sha256,
                    state,
                ) = row.map_err(|source| DomainError::Database {
                    context: "failed to read rebuild observation".to_owned(),
                    source,
                })?;
                Ok(RebuildFileObservation {
                    root_path: PathBuf::from(root_path),
                    observation: StableFileObservation {
                        canonical_path: PathBuf::from(canonical_path),
                        filesystem_identity,
                        size_bytes: u64::try_from(size_bytes).map_err(|_| {
                            DomainError::InvalidState {
                                context: "rebuild observation has a negative size".to_owned(),
                            }
                        })?,
                        modified_at_ms,
                        sha256,
                    },
                    state: FileObservationState::parse(&state)?,
                })
            })
            .collect();
        observations
    }

    fn roots_needing_scan(&self) -> Result<Vec<StoredRoot>, DomainError> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, canonical_path, cursor_json FROM rebuild_roots \
             WHERE library_id = ?1 AND state IN ('pending', 'running') ORDER BY ordinal",
            )
            .map_err(|source| DomainError::Database {
                context: "failed to prepare pending rebuild root query".to_owned(),
                source,
            })?;
        let rows = statement
            .query_map([&self.library.0], |row| {
                Ok(StoredRoot {
                    id: row.get(0)?,
                    canonical_path: PathBuf::from(row.get::<_, String>(1)?),
                    cursor: row.get(2)?,
                })
            })
            .map_err(|source| DomainError::Database {
                context: "failed to query pending rebuild roots".to_owned(),
                source,
            })?;
        let roots = rows
            .map(|row| {
                row.map_err(|source| DomainError::Database {
                    context: "failed to read pending rebuild root".to_owned(),
                    source,
                })
            })
            .collect();
        roots
    }

    fn scan_root<F>(&mut self, root: &StoredRoot, extract: &mut F) -> Result<(), DomainError>
    where
        F: FnMut(&Path, &[u8]) -> Result<(), DomainError>,
    {
        let cursor = parse_cursor(root.cursor.clone())?;
        self.update_root_by_id(&root.id, RootScanState::Running, cursor.as_deref(), None)?;
        let files = match files_under_root(&root.canonical_path) {
            Ok(files) => files,
            Err(error) => {
                self.update_root_by_id(
                    &root.id,
                    RootScanState::NeedsAttention,
                    cursor.as_deref(),
                    Some(&error.to_string()),
                )?;
                return Ok(());
            }
        };
        let mut last_cursor = cursor.clone();
        for path in files {
            if cursor.as_ref().is_some_and(|saved| path <= *saved) {
                continue;
            }
            match observe_file_once(&path, Some(&root.canonical_path), |bytes| {
                extract(&path, bytes)
            }) {
                Ok(FileObservationAttempt::Stable(observation, _)) => {
                    self.persist_attempt(&root.id, &observation, FileObservationState::Stable)?;
                }
                Ok(FileObservationAttempt::ChangedDuringRead(observation)) => {
                    self.persist_attempt(&root.id, &observation, FileObservationState::Deferred)?;
                }
                Err(error) => {
                    self.update_root_by_id(
                        &root.id,
                        RootScanState::NeedsAttention,
                        last_cursor.as_deref(),
                        Some(&error.to_string()),
                    )?;
                    return Ok(());
                }
            }
            self.update_root_by_id(&root.id, RootScanState::Running, Some(&path), None)?;
            last_cursor = Some(path);
        }
        if !self.retry_deferred_files(root, last_cursor.as_deref(), extract)? {
            return Ok(());
        }
        self.update_root_by_id(&root.id, RootScanState::Complete, None, None)
    }

    fn retry_deferred_files<F>(
        &mut self,
        root: &StoredRoot,
        completed_cursor: Option<&Path>,
        extract: &mut F,
    ) -> Result<bool, DomainError>
    where
        F: FnMut(&Path, &[u8]) -> Result<(), DomainError>,
    {
        for path in self.deferred_observation_paths(&root.id)? {
            match observe_file_once(&path, Some(&root.canonical_path), |bytes| {
                extract(&path, bytes)
            }) {
                Ok(FileObservationAttempt::Stable(observation, _)) => {
                    self.persist_attempt(&root.id, &observation, FileObservationState::Stable)?;
                }
                Ok(FileObservationAttempt::ChangedDuringRead(observation)) => {
                    self.persist_attempt(&root.id, &observation, FileObservationState::Problem)?;
                }
                Err(error) => {
                    self.update_root_by_id(
                        &root.id,
                        RootScanState::NeedsAttention,
                        completed_cursor,
                        Some(&error.to_string()),
                    )?;
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    fn persist_attempt(
        &mut self,
        root_id: &str,
        observation: &FileObservationData,
        state: FileObservationState,
    ) -> Result<(), DomainError> {
        if self.observation_identity_exists(root_id, observation)? {
            self.remove_observation(root_id, &observation.canonical_path)
        } else {
            self.persist_observation(root_id, observation, state)
        }
    }

    fn update_root_state(
        &mut self,
        root: &Path,
        state: RootScanState,
        error: Option<&str>,
    ) -> Result<(), DomainError> {
        let root_text = ensure_utf8_path(root, "rebuild root")?;
        let mut changed = self.connection.execute(
            "UPDATE rebuild_roots SET state = ?1, error_json = ?2 WHERE library_id = ?3 AND canonical_path = ?4",
            params![state.as_str(), error.map(json_string), self.library.0, root_text],
        ).map_err(|source| DomainError::Database {
            context: "failed to update rebuild root state".to_owned(), source,
        })?;
        if changed == 0 {
            if let Ok(canonical_root) = fs::canonicalize(root) {
                if canonical_root != root {
                    let canonical_root_text = ensure_utf8_path(&canonical_root, "rebuild root")?;
                    changed = self.connection.execute(
                        "UPDATE rebuild_roots SET state = ?1, error_json = ?2 WHERE library_id = ?3 AND canonical_path = ?4",
                        params![
                            state.as_str(),
                            error.map(json_string),
                            self.library.0,
                            canonical_root_text
                        ],
                    ).map_err(|source| DomainError::Database {
                        context: "failed to update rebuild root state".to_owned(), source,
                    })?;
                }
            }
        }
        if changed == 0 {
            return Err(DomainError::Validation {
                context: format!("rebuild root is not registered: {}", root.display()),
            });
        }
        Ok(())
    }

    fn update_root_by_id(
        &mut self,
        root_id: &str,
        state: RootScanState,
        cursor: Option<&Path>,
        error: Option<&str>,
    ) -> Result<(), DomainError> {
        let cursor = cursor.map(cursor_json).transpose()?;
        self.connection.execute(
            "UPDATE rebuild_roots SET state = ?1, cursor_json = ?2, error_json = ?3 WHERE id = ?4",
            params![state.as_str(), cursor, error.map(json_string), root_id],
        ).map_err(|source| DomainError::Database {
            context: "failed to persist rebuild root progress".to_owned(), source,
        })?;
        Ok(())
    }

    fn observation_identity_exists(
        &self,
        root_id: &str,
        observation: &FileObservationData,
    ) -> Result<bool, DomainError> {
        let Some(identity) = observation.filesystem_identity.as_deref() else {
            return Ok(false);
        };
        self.connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM rebuild_file_observations observations \
             JOIN rebuild_roots roots ON roots.id = observations.rebuild_root_id \
             WHERE roots.library_id = ?1 AND observations.filesystem_identity = ?2 \
             AND NOT (observations.rebuild_root_id = ?3 AND observations.canonical_path = ?4))",
                params![
                    self.library.0,
                    identity,
                    root_id,
                    ensure_utf8_path(&observation.canonical_path, "rebuild file")?
                ],
                |row| row.get(0),
            )
            .map_err(|source| DomainError::Database {
                context: "failed to look up rebuild filesystem identity".to_owned(),
                source,
            })
    }

    fn deferred_observation_paths(&self, root_id: &str) -> Result<Vec<PathBuf>, DomainError> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT canonical_path FROM rebuild_file_observations \
                 WHERE rebuild_root_id = ?1 AND state = 'deferred' ORDER BY canonical_path",
            )
            .map_err(|source| DomainError::Database {
                context: "failed to prepare deferred rebuild observation query".to_owned(),
                source,
            })?;
        let rows = statement
            .query_map([root_id], |row| row.get::<_, String>(0))
            .map_err(|source| DomainError::Database {
                context: "failed to query deferred rebuild observations".to_owned(),
                source,
            })?;
        rows.map(|row| {
            row.map(PathBuf::from)
                .map_err(|source| DomainError::Database {
                    context: "failed to read deferred rebuild observation".to_owned(),
                    source,
                })
        })
        .collect()
    }

    fn remove_observation(
        &mut self,
        root_id: &str,
        canonical_path: &Path,
    ) -> Result<(), DomainError> {
        let canonical_path = ensure_utf8_path(canonical_path, "rebuild file")?;
        self.connection
            .execute(
                "DELETE FROM rebuild_file_observations WHERE rebuild_root_id = ?1 AND canonical_path = ?2",
                params![root_id, canonical_path],
            )
            .map_err(|source| DomainError::Database {
                context: "failed to resolve duplicate rebuild file observation".to_owned(),
                source,
            })?;
        Ok(())
    }

    fn persist_observation(
        &mut self,
        root_id: &str,
        observation: &FileObservationData,
        state: FileObservationState,
    ) -> Result<(), DomainError> {
        let size_bytes =
            i64::try_from(observation.size_bytes).map_err(|_| DomainError::Validation {
                context: format!(
                    "rebuild file is too large to record: {}",
                    observation.canonical_path.display()
                ),
            })?;
        let canonical_path = ensure_utf8_path(&observation.canonical_path, "rebuild file")?;
        self.connection.execute(
            "INSERT INTO rebuild_file_observations \
             (id, rebuild_root_id, canonical_path, filesystem_identity, size_bytes, modified_at_ms, sha256, state) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
             ON CONFLICT(rebuild_root_id, canonical_path) DO UPDATE SET \
             filesystem_identity = excluded.filesystem_identity, size_bytes = excluded.size_bytes, \
             modified_at_ms = excluded.modified_at_ms, sha256 = excluded.sha256, state = excluded.state",
            params![Uuid::new_v4().to_string(), root_id, canonical_path, observation.filesystem_identity, size_bytes, observation.modified_at_ms, observation.sha256, state.as_str()],
        ).map_err(|source| DomainError::Database {
            context: "failed to persist rebuild file observation".to_owned(), source,
        })?;
        Ok(())
    }
}

struct StoredRoot {
    id: String,
    canonical_path: PathBuf,
    cursor: Option<String>,
}

struct RootRegistration {
    canonical_path: PathBuf,
    state: RootScanState,
    error: Option<String>,
}

fn marker_root_registration(root: &Path) -> Result<RootRegistration, DomainError> {
    if !root.is_absolute() {
        return Err(DomainError::Validation {
            context: format!(
                "confirmed marker rebuild roots must be absolute: {}",
                root.display()
            ),
        });
    }
    ensure_utf8_path(root, "confirmed rebuild root")?;

    let current = match fs::canonicalize(root) {
        Ok(current) => current,
        Err(source) => {
            return Ok(marker_root_needs_attention(
                root,
                format!("it is currently unavailable ({source})"),
            ));
        }
    };
    if current != root {
        return Ok(marker_root_needs_attention(
            root,
            format!("it now resolves to {}", current.display()),
        ));
    }
    let metadata = match fs::metadata(root) {
        Ok(metadata) => metadata,
        Err(source) => {
            return Ok(marker_root_needs_attention(
                root,
                format!("it cannot be inspected ({source})"),
            ));
        }
    };
    if !metadata.is_dir() {
        return Ok(marker_root_needs_attention(
            root,
            "it is no longer a directory".to_owned(),
        ));
    }
    if let Err(source) = fs::read_dir(root) {
        return Ok(marker_root_needs_attention(
            root,
            format!("it cannot be read ({source})"),
        ));
    }

    Ok(RootRegistration {
        canonical_path: root.to_path_buf(),
        state: RootScanState::Pending,
        error: None,
    })
}

fn marker_root_needs_attention(root: &Path, reason: String) -> RootRegistration {
    RootRegistration {
        canonical_path: root.to_path_buf(),
        state: RootScanState::NeedsAttention,
        error: Some(format!(
            "confirmed rebuild root needs attention at {}: {reason}; restore the confirmed root and Retry, or remove it from this rebuild",
            root.display()
        )),
    }
}

fn canonical_confirmed_roots(confirmed_roots: &[PathBuf]) -> Result<Vec<PathBuf>, DomainError> {
    let mut canonical_roots = confirmed_roots
        .iter()
        .map(|root| {
            let canonical_path = fs::canonicalize(root).map_err(|source| DomainError::Io {
                context: format!("failed to access confirmed rebuild root {}", root.display()),
                source,
            })?;
            let metadata = fs::metadata(&canonical_path).map_err(|source| DomainError::Io {
                context: format!(
                    "failed to inspect confirmed rebuild root {}",
                    canonical_path.display()
                ),
                source,
            })?;
            if !metadata.is_dir() {
                return Err(DomainError::Validation {
                    context: format!(
                        "confirmed rebuild root is not a directory: {}",
                        canonical_path.display()
                    ),
                });
            }
            Ok(canonical_path)
        })
        .collect::<Result<Vec<_>, DomainError>>()?;
    canonical_roots.sort_by(|left, right| {
        left.components()
            .count()
            .cmp(&right.components().count())
            .then_with(|| left.cmp(right))
    });
    canonical_roots.dedup_by(|left, right| left == right);
    Ok(canonical_roots
        .into_iter()
        .fold(Vec::new(), |mut roots, root| {
            if !roots.iter().any(|parent| root.starts_with(parent)) {
                roots.push(root);
            }
            roots
        }))
}

fn files_under_root(root: &Path) -> Result<Vec<PathBuf>, DomainError> {
    ensure_utf8_path(root, "confirmed rebuild root")?;
    ensure_current_confirmed_root(root)?;
    let mut files = Vec::new();
    let mut visited_directories = Vec::new();
    collect_files(root, root, &mut visited_directories, &mut files)?;
    files.sort();
    Ok(files)
}

fn ensure_current_confirmed_root(root: &Path) -> Result<(), DomainError> {
    let current = fs::canonicalize(root).map_err(|source| DomainError::Io {
        context: format!("failed to access confirmed rebuild root {}", root.display()),
        source,
    })?;
    if current != root {
        return Err(DomainError::Validation {
            context: format!(
                "confirmed rebuild root no longer resolves to its stored path: {}",
                root.display()
            ),
        });
    }
    let metadata = fs::metadata(&current).map_err(|source| DomainError::Io {
        context: format!(
            "failed to inspect confirmed rebuild root {}",
            root.display()
        ),
        source,
    })?;
    if !metadata.is_dir() {
        return Err(DomainError::Validation {
            context: format!(
                "confirmed rebuild root is no longer a directory: {}",
                root.display()
            ),
        });
    }
    Ok(())
}

fn collect_files(
    directory: &Path,
    canonical_root: &Path,
    visited_directories: &mut Vec<PathBuf>,
    files: &mut Vec<PathBuf>,
) -> Result<(), DomainError> {
    let canonical_directory = fs::canonicalize(directory).map_err(|source| DomainError::Io {
        context: format!(
            "failed to access rebuild root directory {}",
            directory.display()
        ),
        source,
    })?;
    if !canonical_directory.starts_with(canonical_root) {
        return Ok(());
    }
    if visited_directories.contains(&canonical_directory) {
        return Ok(());
    }
    visited_directories.push(canonical_directory);
    let entries = fs::read_dir(directory).map_err(|source| DomainError::Io {
        context: format!(
            "failed to read rebuild root directory {}",
            directory.display()
        ),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| DomainError::Io {
            context: format!(
                "failed to read a rebuild root entry in {}",
                directory.display()
            ),
            source,
        })?;
        let path = entry.path();
        let canonical_entry = fs::canonicalize(&path).map_err(|source| DomainError::Io {
            context: format!("failed to resolve rebuild root entry {}", path.display()),
            source,
        })?;
        if !canonical_entry.starts_with(canonical_root) {
            continue;
        }
        ensure_utf8_path(&canonical_entry, "rebuild file")?;
        let metadata = fs::metadata(&canonical_entry).map_err(|source| DomainError::Io {
            context: format!("failed to inspect rebuild root entry {}", path.display()),
            source,
        })?;
        if metadata.is_dir() {
            collect_files(&canonical_entry, canonical_root, visited_directories, files)?;
        } else if metadata.is_file() {
            files.push(canonical_entry);
        }
    }
    Ok(())
}

fn ensure_utf8_path<'a>(path: &'a Path, label: &str) -> Result<&'a str, DomainError> {
    path.to_str().ok_or_else(|| DomainError::Validation {
        context: format!("{label} path is not valid UTF-8: {}", path.display()),
    })
}

fn cursor_json(path: &Path) -> Result<String, DomainError> {
    let path = ensure_utf8_path(path, "rebuild cursor")?;
    serde_json::to_string(path).map_err(|source| DomainError::InvalidState {
        context: format!("failed to encode rebuild cursor: {source}"),
    })
}

fn parse_cursor(cursor_json: Option<String>) -> Result<Option<PathBuf>, DomainError> {
    cursor_json
        .map(|cursor| {
            serde_json::from_str::<String>(&cursor)
                .map(PathBuf::from)
                .map_err(|error| DomainError::InvalidState {
                    context: format!("failed to decode rebuild root cursor: {error}"),
                })
        })
        .transpose()
}

fn parse_error(error_json: Option<String>) -> Result<Option<String>, DomainError> {
    error_json
        .map(|error| {
            serde_json::from_str(&error).map_err(|source| DomainError::InvalidState {
                context: format!("failed to decode rebuild root error: {source}"),
            })
        })
        .transpose()
}

fn json_string(value: &str) -> String {
    serde_json::to_string(value).expect("a string serializes to JSON")
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, UNIX_EPOCH};

    use rusqlite::Connection;

    use super::{
        ensure_utf8_path, metadata_changed_during_read, modified_at_ms, observe_stable_file,
        FileObservationState, MetadataSnapshot, RebuildScanRepository, RootScanState,
    };
    use crate::domain::{initialize_domain_schema, CutoverPaths, DomainError, RebuildCoordinator};

    struct TestDirectory {
        path: PathBuf,
    }

    impl TestDirectory {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "folio-rebuild-scan-{name}-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn unavailable_roots_need_attention_while_completed_roots_stay_complete() {
        let directory = TestDirectory::new("independent-roots");
        let unavailable_root = directory.path().join("a-unavailable");
        let complete_root = directory.path().join("z-complete");
        fs::create_dir(&complete_root).unwrap();
        fs::create_dir(&unavailable_root).unwrap();
        fs::write(complete_root.join("book.epub"), b"complete bytes").unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository
            .register_confirmed_roots(&[unavailable_root.clone(), complete_root.clone()])
            .unwrap();
        fs::remove_dir_all(&unavailable_root).unwrap();

        repository.scan_pending_roots(|_, _| Ok(())).unwrap();

        let states = repository.root_states().unwrap();
        assert_eq!(states[0].state, RootScanState::NeedsAttention);
        assert_eq!(states[1].state, RootScanState::Complete);
        assert!(states[0]
            .error
            .as_deref()
            .is_some_and(|error| error.contains("failed to access confirmed rebuild root")));
        assert_eq!(repository.observations().unwrap().len(), 1);
    }

    #[test]
    fn root_registration_deduplicates_canonical_overlaps_before_persisting() {
        let directory = TestDirectory::new("deduplicate-root-registration");
        let root = directory.path().join("books");
        let nested_root = root.join("nested");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&nested_root).unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);

        repository
            .register_confirmed_roots(&[nested_root, root.clone(), root.clone()])
            .unwrap();

        let roots = repository.root_states().unwrap();
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].canonical_path, fs::canonicalize(root).unwrap());
    }

    #[test]
    fn invalid_later_root_does_not_partially_register_the_earlier_root() {
        let directory = TestDirectory::new("atomic-root-registration");
        let valid_root = directory.path().join("books");
        let invalid_root = directory.path().join("not-a-directory");
        fs::create_dir(&valid_root).unwrap();
        fs::write(&invalid_root, b"not a root").unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);

        assert!(repository
            .register_confirmed_roots(&[valid_root, invalid_root])
            .is_err());
        assert!(repository.root_states().unwrap().is_empty());
    }

    #[test]
    fn marker_root_handoff_persists_unavailable_roots_while_reachable_roots_scan() {
        let directory = TestDirectory::new("marker-root-handoff");
        let unavailable_root = directory.path().join("a-unavailable");
        let reachable_root = directory.path().join("z-reachable");
        fs::create_dir(&unavailable_root).unwrap();
        fs::create_dir(&reachable_root).unwrap();
        fs::write(reachable_root.join("book.epub"), b"reachable bytes").unwrap();
        let coordinator = RebuildCoordinator::new(CutoverPaths {
            marker_path: directory.path().join("rebuild.json"),
            legacy_database: directory.path().join("legacy.db"),
            backup_database: directory.path().join("backup.db"),
            temporary_domain_database: directory.path().join("domain.tmp.db"),
            canonical_database: directory.path().join("folio.db"),
        });
        let marker_roots = coordinator
            .preflight_confirmed_roots(&[unavailable_root.clone(), reachable_root.clone()])
            .unwrap();
        fs::remove_dir_all(&unavailable_root).unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);

        repository.register_marker_roots(&marker_roots).unwrap();

        let registered = repository.root_states().unwrap();
        assert_eq!(registered.len(), 2);
        assert_eq!(registered[0].canonical_path, marker_roots[0]);
        assert_eq!(registered[0].state, RootScanState::NeedsAttention);
        assert!(registered[0]
            .error
            .as_deref()
            .is_some_and(|error| error.contains("Retry") && error.contains("remove")));
        assert_eq!(registered[1].canonical_path, marker_roots[1]);
        assert_eq!(registered[1].state, RootScanState::Pending);

        repository.scan_pending_roots(|_, _| Ok(())).unwrap();

        let scanned = repository.root_states().unwrap();
        assert_eq!(scanned[0].state, RootScanState::NeedsAttention);
        assert_eq!(scanned[1].state, RootScanState::Complete);
        assert_eq!(repository.observations().unwrap().len(), 1);
    }

    #[test]
    fn retry_resumes_from_the_stored_cursor() {
        let directory = TestDirectory::new("resume-cursor");
        let root = directory.path().join("books");
        fs::create_dir(&root).unwrap();
        let first = root.join("a.epub");
        let second = root.join("b.epub");
        fs::write(&first, b"first").unwrap();
        fs::write(&second, b"second").unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository
            .register_confirmed_roots(&[root.clone()])
            .unwrap();
        let mut initial_visits = Vec::new();
        repository
            .scan_pending_roots(|path, _| {
                initial_visits.push(path.file_name().unwrap().to_string_lossy().into_owned());
                if path.file_name().is_some_and(|name| name == "b.epub") {
                    return Err(DomainError::Validation {
                        context: "pause this root".to_owned(),
                    });
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(initial_visits, ["a.epub", "b.epub"]);
        let paused = repository.root_states().unwrap();
        let canonical_first = fs::canonicalize(&first).unwrap();
        assert_eq!(paused[0].state, RootScanState::NeedsAttention);
        assert_eq!(paused[0].cursor.as_deref(), Some(canonical_first.as_path()));

        repository.retry_root(&root).unwrap();
        let mut retry_visits = Vec::new();
        repository
            .scan_pending_roots(|path, _| {
                retry_visits.push(path.file_name().unwrap().to_string_lossy().into_owned());
                Ok(())
            })
            .unwrap();
        assert_eq!(retry_visits, ["b.epub"]);
        assert_eq!(
            repository.root_states().unwrap()[0].state,
            RootScanState::Complete
        );
        assert_eq!(repository.observations().unwrap().len(), 2);
    }

    #[test]
    fn removing_a_root_retains_its_committed_observations() {
        let directory = TestDirectory::new("remove-root");
        let root = directory.path().join("books");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("book.epub"), b"book bytes").unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository
            .register_confirmed_roots(&[root.clone()])
            .unwrap();
        repository.scan_pending_roots(|_, _| Ok(())).unwrap();
        repository.remove_root(&root).unwrap();

        assert_eq!(
            repository.root_states().unwrap()[0].state,
            RootScanState::Removed
        );
        assert_eq!(repository.observations().unwrap().len(), 1);
    }

    #[test]
    fn unstable_files_are_automatically_retried_to_a_stable_observation() {
        let directory = TestDirectory::new("unstable-file");
        let root = directory.path().join("books");
        let file = root.join("book.epub");
        fs::create_dir(&root).unwrap();
        fs::write(&file, b"book bytes").unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository
            .register_confirmed_roots(&[root.clone()])
            .unwrap();
        let extraction_count = Cell::new(0);
        repository
            .scan_pending_roots(|_, _| {
                if extraction_count.get() == 0 {
                    fs::write(&file, b"book bytes changed once").unwrap();
                }
                extraction_count.set(extraction_count.get() + 1);
                Ok(())
            })
            .unwrap();
        assert_eq!(
            repository.observations().unwrap()[0].state,
            FileObservationState::Stable
        );
        assert_eq!(extraction_count.get(), 2);
    }

    #[test]
    fn twice_unstable_files_become_problems_after_the_automatic_retry() {
        let directory = TestDirectory::new("twice-unstable-file");
        let root = directory.path().join("books");
        let file = root.join("book.epub");
        fs::create_dir(&root).unwrap();
        fs::write(&file, b"book bytes").unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository.register_confirmed_roots(&[root]).unwrap();
        let extraction_count = Cell::new(0);
        repository
            .scan_pending_roots(|_, _| {
                let next_count = extraction_count.get() + 1;
                fs::write(&file, format!("book bytes changed {next_count}")).unwrap();
                extraction_count.set(next_count);
                Ok(())
            })
            .unwrap();
        assert_eq!(
            repository.observations().unwrap()[0].state,
            FileObservationState::Problem
        );
        assert_eq!(extraction_count.get(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn deferred_retry_resolves_an_identity_collision_without_leaving_a_deferred_row() {
        let directory = TestDirectory::new("deferred-identity-collision");
        let root = directory.path().join("books");
        let stable = root.join("a.epub");
        let deferred = root.join("b.epub");
        fs::create_dir(&root).unwrap();
        fs::write(&stable, b"stable").unwrap();
        fs::write(&deferred, b"deferred").unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository.register_confirmed_roots(&[root]).unwrap();
        let replaced = Cell::new(false);

        repository
            .scan_pending_roots(|path, _| {
                if path.file_name().is_some_and(|name| name == "b.epub") && !replaced.get() {
                    fs::remove_file(&deferred).unwrap();
                    fs::hard_link(&stable, &deferred).unwrap();
                    replaced.set(true);
                }
                Ok(())
            })
            .unwrap();

        let observations = repository.observations().unwrap();
        assert_eq!(observations.len(), 1);
        assert_ne!(observations[0].state, FileObservationState::Deferred);
    }

    #[test]
    fn deferred_retry_failures_retain_the_completed_cursor_for_manual_retry() {
        let directory = TestDirectory::new("deferred-retry-cursor");
        let root = directory.path().join("books");
        let first = root.join("a.epub");
        let deferred = root.join("b.epub");
        fs::create_dir(&root).unwrap();
        fs::write(&first, b"first").unwrap();
        fs::write(&deferred, b"deferred").unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository
            .register_confirmed_roots(&[root.clone()])
            .unwrap();
        let b_visits = Cell::new(0);
        repository
            .scan_pending_roots(|path, _| {
                if path.file_name().is_some_and(|name| name == "b.epub") {
                    if b_visits.get() == 0 {
                        fs::write(&deferred, b"deferred changed").unwrap();
                    } else {
                        return Err(DomainError::Validation {
                            context: "retry extractor unavailable".to_owned(),
                        });
                    }
                    b_visits.set(b_visits.get() + 1);
                }
                Ok(())
            })
            .unwrap();
        let paused = repository.root_states().unwrap();
        let canonical_deferred = fs::canonicalize(&deferred).unwrap();
        assert_eq!(paused[0].state, RootScanState::NeedsAttention);
        assert_eq!(
            paused[0].cursor.as_deref(),
            Some(canonical_deferred.as_path())
        );

        repository.retry_root(&root).unwrap();
        let mut retry_visits = Vec::new();
        repository
            .scan_pending_roots(|path, _| {
                retry_visits.push(path.file_name().unwrap().to_string_lossy().into_owned());
                Ok(())
            })
            .unwrap();
        assert_eq!(retry_visits, ["b.epub"]);
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_files_pause_only_their_root_and_preserve_later_root_progress() {
        use std::os::unix::ffi::OsStringExt;

        let directory = TestDirectory::new("non-utf8-file");
        let blocked_root = directory.path().join("a-blocked");
        let complete_root = directory.path().join("z-complete");
        fs::create_dir(&blocked_root).unwrap();
        fs::create_dir(&complete_root).unwrap();
        let non_utf8_file =
            blocked_root.join(std::ffi::OsString::from_vec(b"bad-\x80.epub".to_vec()));
        if fs::write(&non_utf8_file, b"blocked").is_err() {
            // Some filesystems reject raw non-UTF-8 path components. The
            // boundary check is still deterministic there; filesystems that
            // accept the component exercise the scan continuation below.
            assert!(ensure_utf8_path(&non_utf8_file, "rebuild file").is_err());
            return;
        }
        fs::write(complete_root.join("book.epub"), b"complete").unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository
            .register_confirmed_roots(&[blocked_root, complete_root])
            .unwrap();
        let mut visits = Vec::new();

        repository
            .scan_pending_roots(|path, _| {
                visits.push(path.file_name().unwrap().to_string_lossy().into_owned());
                Ok(())
            })
            .unwrap();

        let states = repository.root_states().unwrap();
        assert_eq!(states[0].state, RootScanState::NeedsAttention);
        assert!(states[0]
            .error
            .as_deref()
            .is_some_and(|error| error.contains("not valid UTF-8")));
        assert_eq!(states[1].state, RootScanState::Complete);
        assert_eq!(visits, ["book.epub"]);
    }

    #[test]
    fn stable_observation_hashes_the_exact_bytes_given_to_extraction() {
        let directory = TestDirectory::new("single-read");
        let file = directory.path().join("book.epub");
        fs::write(&file, b"original bytes").unwrap();
        let (observation, extracted) = observe_stable_file(&file, |bytes| {
            assert_eq!(bytes, b"original bytes");
            Ok(bytes.len())
        })
        .unwrap();

        assert_eq!(extracted, 14);
        assert_eq!(
            observation.sha256,
            "52c3935626c104b2cbc9031291a1c4d56614c38f52072a361d658a58a9c48698"
        );
    }

    #[test]
    fn detects_same_size_modification_time_changes_below_one_millisecond() {
        let before = UNIX_EPOCH + Duration::from_nanos(1_000_001);
        let after = UNIX_EPOCH + Duration::from_nanos(1_999_999);

        assert!(metadata_changed_during_read(
            &MetadataSnapshot {
                size_bytes: 42,
                modified_at: before,
                filesystem_identity: Some("unix:1:2".to_owned()),
            },
            &MetadataSnapshot {
                size_bytes: 42,
                modified_at: after,
                filesystem_identity: Some("unix:1:2".to_owned()),
            },
        ));
    }

    #[test]
    fn pre_unix_epoch_modification_times_have_signed_millisecond_values() {
        assert_eq!(
            modified_at_ms(UNIX_EPOCH - Duration::from_millis(1_500)).unwrap(),
            -1_500
        );
        assert_eq!(
            modified_at_ms(UNIX_EPOCH - Duration::from_nanos(1)).unwrap(),
            -1
        );
    }

    #[test]
    fn detects_same_path_filesystem_identity_replacement() {
        let modified_at = UNIX_EPOCH + Duration::from_secs(1);

        assert!(metadata_changed_during_read(
            &MetadataSnapshot {
                size_bytes: 42,
                modified_at,
                filesystem_identity: Some("unix:1:2".to_owned()),
            },
            &MetadataSnapshot {
                size_bytes: 42,
                modified_at,
                filesystem_identity: Some("unix:1:3".to_owned()),
            },
        ));
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn filesystem_aliases_commit_one_observation() {
        let directory = TestDirectory::new("aliases");
        let root = directory.path().join("books");
        let original = root.join("book.epub");
        let alias = root.join("book-alias.epub");
        fs::create_dir(&root).unwrap();
        fs::write(&original, b"same physical file").unwrap();
        fs::hard_link(&original, &alias).unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository.register_confirmed_roots(&[root]).unwrap();
        repository.scan_pending_roots(|_, _| Ok(())).unwrap();

        assert_eq!(repository.observations().unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn external_file_symlinks_are_not_scanned() {
        use std::os::unix::fs::symlink;

        let directory = TestDirectory::new("external-file-symlink");
        let root = directory.path().join("books");
        let external_file = directory.path().join("outside.epub");
        fs::create_dir(&root).unwrap();
        fs::write(&external_file, b"outside").unwrap();
        symlink(&external_file, root.join("outside-link.epub")).unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository.register_confirmed_roots(&[root]).unwrap();
        let mut visits = Vec::new();

        repository
            .scan_pending_roots(|path, _| {
                visits.push(path.to_path_buf());
                Ok(())
            })
            .unwrap();

        assert!(visits.is_empty());
        assert!(repository.observations().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn external_directory_symlinks_are_not_scanned() {
        use std::os::unix::fs::symlink;

        let directory = TestDirectory::new("external-directory-symlink");
        let root = directory.path().join("books");
        let external_directory = directory.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&external_directory).unwrap();
        fs::write(external_directory.join("outside.epub"), b"outside").unwrap();
        symlink(&external_directory, root.join("outside-link")).unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository.register_confirmed_roots(&[root]).unwrap();
        let mut visits = Vec::new();

        repository
            .scan_pending_roots(|path, _| {
                visits.push(path.to_path_buf());
                Ok(())
            })
            .unwrap();

        assert!(visits.is_empty());
        assert!(repository.observations().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn retargeted_file_after_enumeration_never_exposes_external_bytes() {
        use std::os::unix::fs::symlink;

        let directory = TestDirectory::new("post-enumeration-retarget");
        let root = directory.path().join("books");
        let first = root.join("a.epub");
        let second = root.join("b.epub");
        let external = directory.path().join("outside.epub");
        fs::create_dir(&root).unwrap();
        fs::write(&first, b"first").unwrap();
        fs::write(&second, b"inside second").unwrap();
        fs::write(&external, b"external bytes must not be extracted").unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository
            .register_confirmed_roots(&[root.clone()])
            .unwrap();
        let mut extracted = Vec::new();

        repository
            .scan_pending_roots(|path, bytes| {
                extracted.push((path.file_name().unwrap().to_owned(), bytes.to_vec()));
                if path.file_name().is_some_and(|name| name == "a.epub") {
                    fs::remove_file(&second).unwrap();
                    symlink(&external, &second).unwrap();
                }
                Ok(())
            })
            .unwrap();

        assert_eq!(
            extracted,
            vec![(std::ffi::OsString::from("a.epub"), b"first".to_vec())]
        );
        let state = repository.root_states().unwrap().remove(0);
        assert_eq!(state.state, RootScanState::NeedsAttention);
        assert!(state
            .error
            .as_deref()
            .is_some_and(|error| error.contains("outside its confirmed root")));
        let observations = repository.observations().unwrap();
        assert_eq!(observations.len(), 1);
        assert_eq!(
            observations[0].observation.canonical_path,
            fs::canonicalize(first).unwrap()
        );
    }

    #[cfg(unix)]
    #[test]
    fn root_replaced_by_an_outward_symlink_can_be_retried_and_removed() {
        use std::os::unix::fs::symlink;

        let directory = TestDirectory::new("replaced-root-symlink");
        let root = directory.path().join("books");
        let external = directory.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&external).unwrap();
        fs::write(root.join("inside.epub"), b"inside").unwrap();
        fs::write(external.join("outside.epub"), b"outside").unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository
            .register_confirmed_roots(&[root.clone()])
            .unwrap();
        let stored_root = repository.root_states().unwrap()[0].canonical_path.clone();
        repository.scan_pending_roots(|_, _| Ok(())).unwrap();
        repository.retry_root(&root).unwrap();
        fs::remove_dir_all(&root).unwrap();
        symlink(&external, &root).unwrap();

        repository.scan_pending_roots(|_, _| Ok(())).unwrap();

        let state = repository.root_states().unwrap().remove(0);
        assert_eq!(state.state, RootScanState::NeedsAttention);
        assert!(state
            .error
            .as_deref()
            .is_some_and(|error| error.contains("no longer resolves to its stored path")));
        assert_eq!(repository.observations().unwrap().len(), 1);

        repository.retry_root(&stored_root).unwrap();
        assert_eq!(
            repository.root_states().unwrap()[0].state,
            RootScanState::Pending
        );
        repository.remove_root(&stored_root).unwrap();

        assert_eq!(
            repository.root_states().unwrap()[0].state,
            RootScanState::Removed
        );
        assert_eq!(repository.observations().unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_retarget_during_extraction_is_unstable() {
        use std::os::unix::fs::symlink;

        let directory = TestDirectory::new("symlink-retarget");
        let first = directory.path().join("first.epub");
        let second = directory.path().join("second.epub");
        let link = directory.path().join("book.epub");
        fs::write(&first, b"first").unwrap();
        fs::write(&second, b"second").unwrap();
        symlink(&first, &link).unwrap();

        let result = observe_stable_file(&link, |_| {
            fs::remove_file(&link).unwrap();
            symlink(&second, &link).unwrap();
            Ok(())
        });

        assert!(matches!(
            result,
            Err(super::ObservationError::ChangedDuringRead)
        ));
    }

    #[test]
    fn equal_hashes_at_distinct_filesystem_identities_stay_distinct() {
        let directory = TestDirectory::new("distinct-copies");
        let root = directory.path().join("books");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("first.epub"), b"identical bytes").unwrap();
        fs::write(root.join("second.epub"), b"identical bytes").unwrap();
        let mut connection = Connection::open_in_memory().unwrap();
        let library = initialize_domain_schema(&mut connection).unwrap();
        let mut repository = RebuildScanRepository::new(&mut connection, &library);
        repository.register_confirmed_roots(&[root]).unwrap();
        repository.scan_pending_roots(|_, _| Ok(())).unwrap();

        let observations = repository.observations().unwrap();
        assert_eq!(observations.len(), 2);
        assert_eq!(
            observations[0].observation.sha256,
            observations[1].observation.sha256
        );
        assert_ne!(
            observations[0].observation.filesystem_identity,
            observations[1].observation.filesystem_identity
        );
    }
}
