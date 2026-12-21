mod sleep_screens;
use crate::author_metadata::{fetch_merged_author_metadata, AuthorSourceSelection};
use ab_glyph::{FontRef, PxScale};
use chrono::Datelike;
use image::codecs::png::PngEncoder;
use image::{ImageBuffer, ImageEncoder, Rgba};
use imageproc::drawing::draw_text_mut;
use lopdf::{Document, Object};
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{Emitter, Manager};
use uuid::Uuid;
use walkdir::WalkDir;
use zip::ZipArchive;

/// Global flag to cancel the enrich operation
static ENRICH_CANCELLED: AtomicBool = AtomicBool::new(false);
static BOL_TOKEN_CACHE: OnceLock<Mutex<Option<BolAccessToken>>> = OnceLock::new();
static METADATA_DEBUG_ENABLED: OnceLock<bool> = OnceLock::new();
const MAX_METADATA_CANDIDATES: usize = 12;
const FOLIO_METADATA_CHANGE_TYPE: &str = "folio_metadata";

mod author_metadata;
mod cover_delivery;
mod domain;
mod folio_metadata_changes;
pub mod parser;

const MIGRATION_SQL: &str =
    include_str!("../../../../packages/core/drizzle/0000_nebulous_mysterio.sql");
const MIGRATION_COVERS_SQL: &str =
    include_str!("../../../../packages/core/drizzle/0001_wandering_young_avengers.sql");
const MIGRATION_PENDING_CHANGES_SQL: &str =
    include_str!("../../../../packages/core/drizzle/0002_pending_changes.sql");
const MIGRATION_TAG_COLORS_SQL: &str =
    include_str!("../../../../packages/core/drizzle/0003_tag_colors.sql");
const MIGRATION_EREADER_SQL: &str =
    include_str!("../../../../packages/core/drizzle/0004_ereader.sql");
const MIGRATION_ORGANIZER_SETTINGS_SQL: &str =
    include_str!("../../../../packages/core/drizzle/0005_organizer_settings.sql");
const MIGRATION_ORGANIZER_LOGS_SQL: &str =
    include_str!("../../../../packages/core/drizzle/0006_organizer_logs.sql");
const MIGRATION_TITLE_CLEANUP_IGNORES_SQL: &str =
    include_str!("../../../../packages/core/drizzle/0007_title_cleanup_ignores.sql");
const MIGRATION_LIBRARY_QUERY_INDEXES_SQL: &str =
    include_str!("../../../../packages/core/drizzle/0008_library_query_indexes.sql");
const MIGRATION_METADATA_LOOKUP_SETTINGS_SQL: &str =
    include_str!("../../../../packages/core/drizzle/0009_metadata_lookup_settings.sql");
const MIGRATION_ITEM_GENRES_SQL: &str = include_str!("../../../../packages/core/drizzle/0010_item_genres.sql");
const MIGRATION_AUTHORS_NORMALIZED_LOOKUP_SQL: &str =
    include_str!("../../../../packages/core/drizzle/0011_authors_normalized_lookup.sql");
const MIGRATION_AUTHOR_METADATA_SQL: &str =
    include_str!("../../../../packages/core/drizzle/0012_author_metadata.sql");

#[derive(Serialize, Clone)]
struct Tag {
    id: String,
    name: String,
    color: Option<String>,
}

#[derive(Serialize)]
struct LibraryItem {
    id: String,
    title: Option<String>,
    published_year: Option<i64>,
    created_at: i64,
    authors: Vec<String>,
    file_count: i64,
    formats: Vec<String>,
    cover_path: Option<String>,
    tags: Vec<Tag>,
    language: Option<String>,
    series: Option<String>,
    series_index: Option<f64>,
    isbn: Option<String>,
    genres: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthorSuggestion {
    id: String,
    name: String,
    book_count: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthorProfile {
    id: String,
    name: String,
    book_count: i64,
    bio: Option<String>,
    photo_url: Option<String>,
    metadata_source: Option<String>,
    metadata_source_id: Option<String>,
    metadata_updated_at: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryItemFacet {
    item_id: String,
    tags: Vec<Tag>,
    isbn: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MissingFileItem {
    file_id: String,
    item_id: String,
    title: String,
    authors: Vec<String>,
    path: String,
    extension: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OrganizerSettings {
    library_root: Option<String>,
    mode: String,
    template: String,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct MetadataSourceSetting {
    id: String,
    label: String,
    enabled: bool,
    source_type: String,
    endpoint: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MetadataLookupSettings {
    sources: Vec<MetadataSourceSetting>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct OrganizerLogEntry {
    action: String,
    from: String,
    to: String,
    timestamp: i64,
    error: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct OrganizerLog {
    id: String,
    created_at: i64,
    processed: usize,
    errors: usize,
    entries: Vec<OrganizerLogEntry>,
}

fn parse_tags(raw: Option<String>) -> Vec<Tag> {
    let raw = match raw {
        Some(value) => value,
        None => return vec![],
    };
    raw.split("||")
        .filter_map(|entry| {
            let mut parts = entry.splitn(3, '|');
            let id = parts.next()?.trim();
            let name = parts.next()?.trim();
            let color = parts.next().unwrap_or("").trim();
            if id.is_empty() || name.is_empty() {
                return None;
            }
            Some(Tag {
                id: id.to_string(),
                name: name.to_string(),
                color: if color.is_empty() {
                    None
                } else {
                    Some(color.to_string())
                },
            })
        })
        .collect()
}

fn parse_csv_values(raw: Option<String>) -> Vec<String> {
    raw.unwrap_or_default()
        .split(',')
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(|value| value.to_string())
        .collect()
}

const STRICT_BOOK_GENRES: [&str; 11] = [
    "Science Fiction",
    "Fantasy",
    "Horror",
    "Mystery & Thriller",
    "Romance",
    "Historical",
    "Young Adult",
    "Children",
    "Poetry",
    "Biography & Memoir",
    "Nonfiction",
];

fn normalize_genre_label(raw: &str) -> Option<String> {
    let normalized = raw.trim().to_lowercase();
    if normalized.is_empty() {
        return None;
    }
    let compact = normalized
        .replace('&', " and ")
        .replace('/', " ")
        .replace('-', " ");
    let mapped = if compact.contains("science fiction")
        || compact.contains("sci fi")
        || compact == "sf"
    {
        "Science Fiction"
    } else if compact.contains("fantasy") {
        "Fantasy"
    } else if compact.contains("horror") {
        "Horror"
    } else if compact.contains("mystery")
        || compact.contains("detective")
        || compact.contains("crime")
        || compact.contains("thriller")
    {
        "Mystery & Thriller"
    } else if compact.contains("romance") {
        "Romance"
    } else if compact.contains("historical") {
        "Historical"
    } else if compact.contains("young adult") || compact == "ya" {
        "Young Adult"
    } else if compact.contains("children") || compact.contains("juvenile") {
        "Children"
    } else if compact.contains("poetry") {
        "Poetry"
    } else if compact.contains("biography") || compact.contains("memoir") {
        "Biography & Memoir"
    } else if compact.contains("essay")
        || compact.contains("reference")
        || compact.contains("nonfiction")
        || compact.contains("non fiction")
    {
        "Nonfiction"
    } else {
        return None;
    };
    if STRICT_BOOK_GENRES.contains(&mapped) {
        Some(mapped.to_string())
    } else {
        None
    }
}

fn normalize_genre_values(values: &[String]) -> Vec<(String, String)> {
    let mut seen: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for raw in values {
        if let Some(genre) = normalize_genre_label(raw) {
            seen.entry(genre).or_insert_with(|| raw.trim().to_string());
        }
    }
    seen.into_iter().collect()
}

#[derive(Serialize)]
struct InboxItem {
    id: String,
    title: String,
    reason: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TitleCleanupIgnore {
    item_id: String,
    title_snapshot: String,
}

#[derive(Serialize)]
struct DuplicateGroup {
    id: String,
    kind: String,
    title: String,
    files: Vec<String>,
    file_ids: Vec<String>,
    file_paths: Vec<String>,
    file_titles: Vec<String>,
    file_authors: Vec<String>,
    file_sizes: Vec<i64>,
}

#[derive(Serialize)]
struct PendingChange {
    id: String,
    file_id: String,
    change_type: String,
    from_path: Option<String>,
    to_path: Option<String>,
    changes_json: Option<String>,
    status: String,
    created_at: i64,
    applied_at: Option<i64>,
    error: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct EReaderDevice {
    id: String,
    name: String,
    mount_path: String,
    device_type: String,
    books_subfolder: String,
    last_connected_at: Option<i64>,
    is_connected: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct EReaderBook {
    path: String,
    filename: String,
    title: Option<String>,
    authors: Vec<String>,
    file_hash: String,
    matched_item_id: Option<String>,
    match_confidence: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ImportCandidate {
    id: String,
    file_path: String,
    filename: String,
    title: Option<String>,
    authors: Vec<String>,
    published_year: Option<i64>,
    language: Option<String>,
    identifiers: Vec<String>,
    hash: String,
    size_bytes: i64,
    extension: String,
    has_cover: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ImportDuplicate {
    id: String,
    file_path: String,
    filename: String,
    title: Option<String>,
    authors: Vec<String>,
    published_year: Option<i64>,
    language: Option<String>,
    identifiers: Vec<String>,
    hash: String,
    size_bytes: i64,
    extension: String,
    has_cover: bool,
    matched_item_id: String,
    matched_item_title: String,
    match_type: String,
    existing_formats: Vec<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ImportScanResult {
    new_books: Vec<ImportCandidate>,
    duplicates: Vec<ImportDuplicate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportRequest {
    mode: String,
    library_root: String,
    template: String,
    new_book_ids: Vec<String>,
    duplicate_actions: std::collections::HashMap<String, String>,
    candidates: Vec<ImportCandidateInput>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportCandidateInput {
    id: String,
    file_path: String,
    filename: String,
    title: Option<String>,
    authors: Vec<String>,
    published_year: Option<i64>,
    language: Option<String>,
    identifiers: Vec<String>,
    hash: String,
    size_bytes: i64,
    extension: String,
    has_cover: bool,
    matched_item_id: Option<String>,
    match_type: Option<String>,
}

#[derive(Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SyncQueueItem {
    id: String,
    device_id: String,
    action: String,
    item_id: Option<String>,
    ereader_path: Option<String>,
    status: String,
    created_at: i64,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SyncResult {
    added: i64,
    removed: i64,
    imported: i64,
    updated: i64,
    errors: Vec<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SyncProgressPayload {
    processed: usize,
    total: usize,
    current: String,
    action: String,
}

#[derive(Clone)]
struct SyncQueueEntry {
    id: String,
    device_id: String,
    action: String,
    item_id: Option<String>,
    ereader_path: Option<String>,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct EpubChangeSet {
    title: Option<String>,
    author: Option<String>,
    isbn: Option<String>,
    description: Option<String>,
    #[serde(default)]
    apply_cover: bool,
}

#[derive(Serialize)]
struct LibraryHealth {
    total: i64,
    missing_isbn: i64,
    duplicates: i64,
    complete: i64,
    missing_cover: i64,
}

#[derive(Serialize)]
struct CoverBlob {
    mime: String,
    bytes: Vec<u8>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PendingCoverPreview {
    from_cover: Option<CoverBlob>,
    to_cover: Option<CoverBlob>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EmbeddedCoverCandidate {
    path: String,
    mime: String,
    bytes: Vec<u8>,
    score: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DescriptionCleanupResult {
    items_updated: i64,
    files_queued: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TitleCleanupBatchResult {
    items_updated: i64,
    titles_cleaned: i64,
    years_inferred: i64,
    authors_inferred: i64,
    isbns_normalized: i64,
    isbns_removed: i64,
    files_queued: i64,
}

#[derive(Serialize, serde::Deserialize, Clone)]
struct EnrichmentCandidate {
    id: String,
    title: Option<String>,
    authors: Vec<String>,
    published_year: Option<i64>,
    language: Option<String>,
    identifiers: Vec<String>,
    cover_url: Option<String>,
    source: String,
    confidence: f64,
    #[serde(default)]
    genres: Vec<String>,
}

#[derive(Clone)]
struct BolAccessToken {
    access_token: String,
    expires_at: i64,
}

#[derive(Serialize, serde::Deserialize)]
struct OrganizeEntry {
    file_id: String,
    source_path: String,
    target_path: String,
    action: String,
}

#[derive(Serialize, serde::Deserialize)]
struct OrganizePlan {
    mode: String,
    library_root: String,
    template: String,
    entries: Vec<OrganizeEntry>,
}

#[derive(Serialize)]
struct ScanStats {
    added: i64,
    updated: i64,
    moved: i64,
    unchanged: i64,
    missing: i64,
}

#[derive(Serialize, Clone)]
struct ScanProgressPayload {
    processed: usize,
    total: usize,
    current: String,
}

/// Unified progress payload for all background operations.
/// All operations should emit events conforming to this shape.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct OperationProgress {
    item_id: String,
    status: String, // "pending", "processing", "done", "skipped", "error"
    message: Option<String>,
    current: usize,
    total: usize,
}

/// Unified stats payload for operation completion.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct OperationStats {
    total: usize,
    processed: usize,
    skipped: usize,
    errors: usize,
}

struct ExtractedMetadata {
    title: Option<String>,
    authors: Vec<String>,
    language: Option<String>,
    published_year: Option<i64>,
    description: Option<String>,
    identifiers: Vec<String>,
    series: Option<String>,
    series_index: Option<f64>,
}

#[derive(Serialize)]
struct FileItem {
    id: String,
    path: String,
    filename: String,
    format: String,
}

#[tauri::command]
fn get_item_files(app: tauri::AppHandle, item_id: String) -> Result<Vec<FileItem>, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn
    .prepare("SELECT id, path, filename, extension FROM files WHERE item_id = ?1 AND status = 'active'")
    .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![item_id], |row| {
            Ok(FileItem {
                id: row.get(0)?,
                path: row.get(1)?,
                filename: row.get(2)?,
                format: row.get::<_, String>(3)?.to_uppercase(),
            })
        })
        .map_err(|err| err.to_string())?;

    let mut files = Vec::new();
    for row in rows {
        files.push(row.map_err(|err| err.to_string())?);
    }
    Ok(files)
}

#[tauri::command]
fn reveal_file(path: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(&path)
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg("/select,")
            .arg(&path)
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        // Simple fallback for linux, opening parent dir
        let parent = std::path::Path::new(&path)
            .parent()
            .unwrap_or(std::path::Path::new("/"));
        std::process::Command::new("xdg-open")
            .arg(parent)
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn get_item_details(app: tauri::AppHandle, item_id: String) -> Result<ItemMetadata, String> {
    let conn = open_db(&app)?;
    get_item_details_from_conn(&conn, &item_id)
}

fn get_item_details_from_conn(conn: &Connection, item_id: &str) -> Result<ItemMetadata, String> {
    let (title, published_year, language, series, series_index, description, isbn, genres_raw) = conn
    .query_row(
      "SELECT title, published_year, language, series, series_index, description, \
        (SELECT value FROM identifiers WHERE item_id = items.id AND type IN ('ISBN10', 'ISBN13', 'OTHER', 'isbn10', 'isbn13', 'other') LIMIT 1) as isbn, \
        (SELECT GROUP_CONCAT(DISTINCT genre) FROM item_genres WHERE item_id = items.id) as genres \
        FROM items WHERE id = ?1",
      params![item_id],
      |row| {
        Ok((
          row.get(0)?,
          row.get(1)?,
          row.get(2)?,
          row.get(3)?,
          row.get(4)?,
          row.get(5)?,
          row.get(6)?,
          row.get(7)?,
        ))
      },
    )
    .map_err(|err| err.to_string())?;

    let mut stmt = conn
        .prepare(
            "SELECT authors.name FROM item_authors \
       JOIN authors ON authors.id = item_authors.author_id \
       WHERE item_authors.item_id = ?1 \
       ORDER BY item_authors.ord",
        )
        .map_err(|err| err.to_string())?;

    let author_rows = stmt
        .query_map(params![item_id], |row| row.get::<_, String>(0))
        .map_err(|err| err.to_string())?;

    let mut authors = Vec::new();
    for row in author_rows {
        authors.push(row.map_err(|err| err.to_string())?);
    }

    Ok(ItemMetadata {
        title,
        authors,
        published_year,
        language,
        isbn,
        series,
        series_index,
        description: normalize_optional_description(description),
        genres: parse_csv_values(genres_raw),
    })
}

#[tauri::command]
fn get_missing_files(app: tauri::AppHandle) -> Result<Vec<MissingFileItem>, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn
        .prepare(
            "SELECT files.id, files.item_id, files.path, files.extension, items.title, \
       GROUP_CONCAT(DISTINCT authors.name) as authors \
       FROM files \
       JOIN items ON items.id = files.item_id \
       LEFT JOIN item_authors ON item_authors.item_id = items.id \
       LEFT JOIN authors ON authors.id = item_authors.author_id \
       WHERE files.status = 'missing' \
       GROUP BY files.id \
       ORDER BY items.title",
        )
        .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![], |row| {
            let authors: Option<String> = row.get(5)?;
            Ok(MissingFileItem {
                file_id: row.get(0)?,
                item_id: row.get(1)?,
                path: row.get(2)?,
                extension: row.get(3)?,
                title: row
                    .get::<_, Option<String>>(4)?
                    .unwrap_or_else(|| "Untitled".to_string()),
                authors: authors
                    .unwrap_or_default()
                    .split(',')
                    .filter(|value| !value.trim().is_empty())
                    .map(|value| value.trim().to_string())
                    .collect(),
            })
        })
        .map_err(|err| err.to_string())?;

    let mut items = Vec::new();
    for row in rows {
        items.push(row.map_err(|err| err.to_string())?);
    }
    Ok(items)
}

#[tauri::command]
fn relink_missing_file(
    app: tauri::AppHandle,
    file_id: String,
    new_path: String,
) -> Result<(), String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let trimmed_path = new_path.trim().to_string();
    if trimmed_path.is_empty() {
        return Err("File path cannot be empty.".to_string());
    }
    let current_path: Option<String> = conn
        .query_row(
            "SELECT path FROM files WHERE id = ?1",
            params![&file_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?;
    let from_path = current_path.ok_or_else(|| "Missing file entry was not found.".to_string())?;
    let existing: Option<String> = conn
        .query_row(
            "SELECT id FROM files WHERE path = ?1 AND id != ?2 LIMIT 1",
            params![&trimmed_path, &file_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?;
    if existing.is_some() {
        return Err("Selected file is already linked to another item.".to_string());
    }
    let metadata = std::fs::metadata(&trimmed_path).map_err(|err| err.to_string())?;
    let size_bytes = metadata.len() as i64;
    let modified_at = metadata
        .modified()
        .ok()
        .and_then(|value| value.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|value| value.as_millis() as i64);
    let filename = std::path::Path::new(&trimmed_path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("file")
        .to_string();
    let extension = std::path::Path::new(&trimmed_path)
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| format!(".{}", value.to_lowercase()))
        .unwrap_or_default();

    let updated = conn
        .execute(
            "UPDATE files SET path = ?1, filename = ?2, extension = ?3, size_bytes = ?4, modified_at = ?5, updated_at = ?6, status = 'active' WHERE id = ?7",
            params![
                &trimmed_path,
                &filename,
                &extension,
                size_bytes,
                modified_at,
                now,
                &file_id
            ],
        )
        .map_err(|err| err.to_string())?;
    if updated == 0 {
        return Err("Missing file entry was not found.".to_string());
    }
    conn.execute(
        "UPDATE issues SET resolved_at = ?1 WHERE file_id = ?2 AND type = 'missing_file' AND resolved_at IS NULL",
        params![now, &file_id],
    )
    .map_err(|err| err.to_string())?;
    queue_pending_change(
        &conn,
        &file_id,
        "relink_missing",
        Some(&from_path),
        Some(&trimmed_path),
        None,
        now,
        true,
    )?;
    Ok(())
}

#[tauri::command]
fn remove_missing_file(app: tauri::AppHandle, file_id: String) -> Result<(), String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let from_path: Option<String> = conn
        .query_row(
            "SELECT path FROM files WHERE id = ?1",
            params![&file_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?;
    let from_path = from_path.ok_or_else(|| "Missing file entry was not found.".to_string())?;
    let changed = conn
        .execute(
            "UPDATE files SET status = 'inactive', updated_at = ?1 WHERE id = ?2 AND status = 'missing'",
            params![now, &file_id],
        )
        .map_err(|err| err.to_string())?;
    if changed == 0 {
        return Err("Missing file entry was not found.".to_string());
    }
    conn.execute(
        "UPDATE issues SET resolved_at = ?1 WHERE file_id = ?2 AND type = 'missing_file' AND resolved_at IS NULL",
        params![now, &file_id],
    )
    .map_err(|err| err.to_string())?;
    queue_pending_change(
        &conn,
        &file_id,
        "deactivate_missing",
        Some(&from_path),
        None,
        None,
        now,
        true,
    )?;
    Ok(())
}

#[tauri::command]
fn remove_all_missing_files(app: tauri::AppHandle) -> Result<i64, String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let mut stmt = conn
        .prepare("SELECT id, path FROM files WHERE status = 'missing'")
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|err| err.to_string())?;
    let mut removed = 0i64;
    for row in rows {
        let (file_id, from_path) = row.map_err(|err| err.to_string())?;
        let changed = conn
            .execute(
                "UPDATE files SET status = 'inactive', updated_at = ?1 WHERE id = ?2 AND status = 'missing'",
                params![now, &file_id],
            )
            .map_err(|err| err.to_string())?;
        if changed == 0 {
            continue;
        }
        conn.execute(
            "UPDATE issues SET resolved_at = ?1 WHERE file_id = ?2 AND type = 'missing_file' AND resolved_at IS NULL",
            params![now, &file_id],
        )
        .map_err(|err| err.to_string())?;
        queue_pending_change(
            &conn,
            &file_id,
            "deactivate_missing",
            Some(&from_path),
            None,
            None,
            now,
            true,
        )?;
        removed += 1;
    }
    Ok(removed)
}

#[tauri::command]
fn get_library_items(app: tauri::AppHandle) -> Result<Vec<LibraryItem>, String> {
    let started = Instant::now();
    let conn = open_db(&app)?;
    let mut stmt = conn
    .prepare(
       "SELECT items.id, items.title, items.published_year, items.created_at, \
        GROUP_CONCAT(DISTINCT authors.name) as authors, \
        COUNT(DISTINCT files.id) as file_count, \
        GROUP_CONCAT(DISTINCT files.extension) as formats, \
        MAX(covers.local_path) as cover_path, \
        tag_map.tags as tags, \
        items.language, items.series, items.series_index, \
        (SELECT value FROM identifiers WHERE item_id = items.id AND type IN ('ISBN10', 'ISBN13', 'OTHER', 'isbn10', 'isbn13', 'other') LIMIT 1) as isbn, \
        (SELECT GROUP_CONCAT(DISTINCT genre) FROM item_genres WHERE item_id = items.id) as genres \
       FROM items \
       LEFT JOIN item_authors ON item_authors.item_id = items.id \
       LEFT JOIN authors ON authors.id = item_authors.author_id \
       LEFT JOIN files ON files.item_id = items.id AND files.status = 'active' \
       LEFT JOIN covers ON covers.item_id = items.id AND covers.source != 'generated' \
       LEFT JOIN ( \
         SELECT item_id, GROUP_CONCAT(tag_entry, '||') as tags \
         FROM ( \
           SELECT DISTINCT item_tags.item_id as item_id, \
             tags.id || '|' || tags.name || '|' || IFNULL(tags.color, '') as tag_entry \
           FROM item_tags \
           JOIN tags ON tags.id = item_tags.tag_id \
         ) \
         GROUP BY item_id \
       ) as tag_map ON tag_map.item_id = items.id \
       WHERE EXISTS (SELECT 1 FROM files WHERE item_id = items.id AND status = 'active') \
       GROUP BY items.id"
    )
    .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![], |row| {
            let authors: Option<String> = row.get(4)?;
            let formats: Option<String> = row.get(6)?;
            let cover_path: Option<String> = row.get(7)?;
            let tags: Option<String> = row.get(8)?;
            Ok(LibraryItem {
                id: row.get(0)?,
                title: row.get(1)?,
                published_year: row.get(2)?,
                created_at: row.get(3)?,
                authors: authors
                    .unwrap_or_default()
                    .split(',')
                    .filter(|value| !value.trim().is_empty())
                    .map(|value| value.trim().to_string())
                    .collect(),
                file_count: row.get(5)?,
                formats: formats
                    .unwrap_or_default()
                    .split(',')
                    .filter(|value| !value.trim().is_empty())
                    .map(|value| value.trim().to_uppercase())
                    .collect(),
                cover_path,
                tags: parse_tags(tags),
                language: row.get(9)?,
                series: row.get(10)?,
                series_index: row.get(11)?,
                isbn: row.get(12)?,
                genres: parse_csv_values(row.get(13)?),
            })
        })
        .map_err(|err| err.to_string())?;

    let mut items = Vec::new();
    for row in rows {
        items.push(row.map_err(|err| err.to_string())?);
    }
    log::info!(
        "perf:get_library_items count={} duration_ms={}",
        items.len(),
        started.elapsed().as_millis()
    );

    Ok(items)
}

#[tauri::command]
async fn search_authors(
    app: tauri::AppHandle,
    query: String,
    limit: Option<i64>,
) -> Result<Vec<AuthorSuggestion>, String> {
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || search_authors_sync(app_handle, query, limit))
        .await
        .map_err(|err| err.to_string())?
}

fn search_authors_sync(
    app: tauri::AppHandle,
    query: String,
    limit: Option<i64>,
) -> Result<Vec<AuthorSuggestion>, String> {
    let conn = open_db(&app)?;
    let trimmed = normalize_ws(&query);
    let normalized = normalize_author_key(&trimmed);
    let name_pattern = format!("%{}%", trimmed);
    let normalized_pattern = format!("%{}%", normalized);
    let capped_limit = limit.unwrap_or(8).clamp(1, 25);

    let mut stmt = conn
        .prepare(
            "SELECT a.id, a.name, COUNT(DISTINCT ia.item_id) as book_count \
             FROM authors a \
             LEFT JOIN item_authors ia ON ia.author_id = a.id \
             WHERE (?1 = '') OR (a.name LIKE ?2 COLLATE NOCASE) OR (a.normalized_name LIKE ?3) \
             GROUP BY a.id, a.name \
             ORDER BY \
               CASE \
                 WHEN lower(a.name) = lower(?1) THEN 0 \
                 WHEN lower(a.name) LIKE lower(?1 || '%') THEN 1 \
                 WHEN a.normalized_name = ?4 THEN 2 \
                 ELSE 3 \
               END, \
               book_count DESC, \
               a.name COLLATE NOCASE ASC \
             LIMIT ?5",
        )
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(
            params![
                trimmed,
                name_pattern,
                normalized_pattern,
                normalized,
                capped_limit
            ],
            |row| {
                Ok(AuthorSuggestion {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    book_count: row.get(2)?,
                })
            },
        )
        .map_err(|err| err.to_string())?;

    let mut suggestions = Vec::new();
    for row in rows {
        suggestions.push(row.map_err(|err| err.to_string())?);
    }
    Ok(suggestions)
}

#[tauri::command]
async fn list_author_profiles(app: tauri::AppHandle) -> Result<Vec<AuthorProfile>, String> {
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || list_author_profiles_sync(app_handle))
        .await
        .map_err(|err| err.to_string())?
}

fn list_author_profiles_sync(app: tauri::AppHandle) -> Result<Vec<AuthorProfile>, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn
        .prepare(
            "SELECT a.id, a.name, a.bio, a.photo_url, a.metadata_source, a.metadata_source_id, a.metadata_updated_at, \
             COUNT(DISTINCT ia.item_id) as book_count \
             FROM authors a \
             LEFT JOIN item_authors ia ON ia.author_id = a.id \
             GROUP BY a.id, a.name, a.bio, a.photo_url, a.metadata_source, a.metadata_source_id, a.metadata_updated_at \
             ORDER BY a.name COLLATE NOCASE ASC",
        )
        .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![], |row| {
            Ok(AuthorProfile {
                id: row.get(0)?,
                name: row.get(1)?,
                bio: row.get::<_, Option<String>>(2)?.and_then(non_empty),
                photo_url: row.get::<_, Option<String>>(3)?.and_then(non_empty),
                metadata_source: row.get::<_, Option<String>>(4)?.and_then(non_empty),
                metadata_source_id: row.get::<_, Option<String>>(5)?.and_then(non_empty),
                metadata_updated_at: row.get(6)?,
                book_count: row.get(7)?,
            })
        })
        .map_err(|err| err.to_string())?;

    let mut profiles = Vec::new();
    for row in rows {
        profiles.push(row.map_err(|err| err.to_string())?);
    }
    Ok(profiles)
}

fn get_author_profile_from_conn(
    conn: &Connection,
    author_name: &str,
) -> Result<Option<AuthorProfile>, String> {
    let trimmed = normalize_ws(author_name);
    if trimmed.is_empty() {
        return Ok(None);
    }
    let normalized = normalize_author_key(&trimmed);
    conn.query_row(
        "SELECT a.id, a.name, a.bio, a.photo_url, a.metadata_source, a.metadata_source_id, a.metadata_updated_at, \
         COUNT(DISTINCT ia.item_id) as book_count \
         FROM authors a \
         LEFT JOIN item_authors ia ON ia.author_id = a.id \
         WHERE lower(a.name) = lower(?1) OR (?2 != '' AND a.normalized_name = ?2) \
         GROUP BY a.id, a.name, a.bio, a.photo_url, a.metadata_source, a.metadata_source_id, a.metadata_updated_at \
         ORDER BY \
           CASE WHEN lower(a.name) = lower(?1) THEN 0 ELSE 1 END, \
           book_count DESC \
         LIMIT 1",
        params![trimmed, normalized],
        |row| {
            Ok(AuthorProfile {
                id: row.get(0)?,
                name: row.get(1)?,
                bio: row.get::<_, Option<String>>(2)?.and_then(non_empty),
                photo_url: row.get::<_, Option<String>>(3)?.and_then(non_empty),
                metadata_source: row.get::<_, Option<String>>(4)?.and_then(non_empty),
                metadata_source_id: row.get::<_, Option<String>>(5)?.and_then(non_empty),
                metadata_updated_at: row.get(6)?,
                book_count: row.get(7)?,
            })
        },
    )
    .optional()
    .map_err(|err| err.to_string())
}

fn get_author_profile_by_id(
    conn: &Connection,
    author_id: &str,
) -> Result<Option<AuthorProfile>, String> {
    conn.query_row(
        "SELECT a.id, a.name, a.bio, a.photo_url, a.metadata_source, a.metadata_source_id, a.metadata_updated_at, \
         COUNT(DISTINCT ia.item_id) as book_count \
         FROM authors a \
         LEFT JOIN item_authors ia ON ia.author_id = a.id \
         WHERE a.id = ?1 \
         GROUP BY a.id, a.name, a.bio, a.photo_url, a.metadata_source, a.metadata_source_id, a.metadata_updated_at \
         LIMIT 1",
        params![author_id],
        |row| {
            Ok(AuthorProfile {
                id: row.get(0)?,
                name: row.get(1)?,
                bio: row.get::<_, Option<String>>(2)?.and_then(non_empty),
                photo_url: row.get::<_, Option<String>>(3)?.and_then(non_empty),
                metadata_source: row.get::<_, Option<String>>(4)?.and_then(non_empty),
                metadata_source_id: row.get::<_, Option<String>>(5)?.and_then(non_empty),
                metadata_updated_at: row.get(6)?,
                book_count: row.get(7)?,
            })
        },
    )
    .optional()
    .map_err(|err| err.to_string())
}

#[tauri::command]
async fn get_author_profile(
    app: tauri::AppHandle,
    author_name: String,
) -> Result<Option<AuthorProfile>, String> {
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || get_author_profile_sync(app_handle, author_name))
        .await
        .map_err(|err| err.to_string())?
}

fn get_author_profile_sync(
    app: tauri::AppHandle,
    author_name: String,
) -> Result<Option<AuthorProfile>, String> {
    let conn = open_db(&app)?;
    get_author_profile_from_conn(&conn, &author_name)
}

#[tauri::command]
async fn enrich_author_metadata(
    app: tauri::AppHandle,
    author_name: String,
) -> Result<Option<AuthorProfile>, String> {
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        enrich_author_metadata_sync(app_handle, author_name)
    })
    .await
    .map_err(|err| err.to_string())?
}

fn enrich_author_metadata_sync(
    app: tauri::AppHandle,
    author_name: String,
) -> Result<Option<AuthorProfile>, String> {
    let conn = open_db(&app)?;
    let Some(profile) = get_author_profile_from_conn(&conn, &author_name)? else {
        return Ok(None);
    };

    let now = chrono::Utc::now().timestamp_millis();
    let lookup_settings = read_metadata_lookup_settings(&conn);
    let enabled_sources = enabled_metadata_source_ids(&lookup_settings);
    let selection = AuthorSourceSelection {
        open_library: enabled_sources.iter().any(|id| id == "open-library"),
        wikidata: enabled_sources.iter().any(|id| id == "wikidata"),
        wikipedia: enabled_sources.iter().any(|id| id == "wikipedia"),
    }
    .with_fallback();
    let metadata = fetch_merged_author_metadata(&profile.name, selection).or_else(|| {
        if profile.name.eq_ignore_ascii_case(author_name.trim()) {
            None
        } else {
            fetch_merged_author_metadata(&author_name, selection)
        }
    });

    if let Some(metadata) = metadata {
        conn.execute(
            "UPDATE authors \
             SET bio = COALESCE(?1, bio), \
                 photo_url = COALESCE(?2, photo_url), \
                 metadata_source = ?3, \
                 metadata_source_id = COALESCE(?4, metadata_source_id), \
                 metadata_updated_at = ?5, \
                 updated_at = ?5 \
             WHERE id = ?6",
            params![
                metadata.bio,
                metadata.photo_url,
                metadata.metadata_source,
                metadata.metadata_source_id,
                now,
                profile.id
            ],
        )
        .map_err(|err| err.to_string())?;
    } else {
        // Mark attempt timestamp so automatic fetch is not retried on every selection.
        conn.execute(
            "UPDATE authors \
             SET metadata_updated_at = ?1, \
                 updated_at = ?1 \
             WHERE id = ?2",
            params![now, profile.id],
        )
        .map_err(|err| err.to_string())?;
    }

    get_author_profile_by_id(&conn, &profile.id)
}

#[tauri::command]
fn get_library_items_light(app: tauri::AppHandle) -> Result<Vec<LibraryItem>, String> {
    let started = Instant::now();
    let conn = open_db(&app)?;
    let items = library_items_light_from_conn(&conn)?;
    log::info!(
        "perf:get_library_items_light count={} duration_ms={}",
        items.len(),
        started.elapsed().as_millis()
    );
    Ok(items)
}

/// The query behind `get_library_items_light`, the first call of a Library
/// load. Split out so `library_bench` can run it against a fixture database.
fn library_items_light_from_conn(conn: &Connection) -> Result<Vec<LibraryItem>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT items.id, items.title, items.published_year, items.created_at, \
        GROUP_CONCAT(DISTINCT authors.name) as authors, \
        COUNT(DISTINCT files.id) as file_count, \
        GROUP_CONCAT(DISTINCT files.extension) as formats, \
        MAX(covers.local_path) as cover_path, \
        items.language, items.series, items.series_index, \
        (SELECT GROUP_CONCAT(DISTINCT genre) FROM item_genres WHERE item_id = items.id) as genres \
       FROM items \
       LEFT JOIN item_authors ON item_authors.item_id = items.id \
       LEFT JOIN authors ON authors.id = item_authors.author_id \
       LEFT JOIN files ON files.item_id = items.id AND files.status = 'active' \
       LEFT JOIN covers ON covers.item_id = items.id AND covers.source != 'generated' \
       WHERE EXISTS (SELECT 1 FROM files WHERE item_id = items.id AND status = 'active') \
       GROUP BY items.id",
        )
        .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![], |row| {
            let authors: Option<String> = row.get(4)?;
            let formats: Option<String> = row.get(6)?;
            let cover_path: Option<String> = row.get(7)?;
            Ok(LibraryItem {
                id: row.get(0)?,
                title: row.get(1)?,
                published_year: row.get(2)?,
                created_at: row.get(3)?,
                authors: authors
                    .unwrap_or_default()
                    .split(',')
                    .filter(|value| !value.trim().is_empty())
                    .map(|value| value.trim().to_string())
                    .collect(),
                file_count: row.get(5)?,
                formats: formats
                    .unwrap_or_default()
                    .split(',')
                    .filter(|value| !value.trim().is_empty())
                    .map(|value| value.trim().to_uppercase())
                    .collect(),
                cover_path,
                tags: vec![],
                language: row.get(8)?,
                series: row.get(9)?,
                series_index: row.get(10)?,
                isbn: None,
                genres: parse_csv_values(row.get(11)?),
            })
        })
        .map_err(|err| err.to_string())?;

    let mut items = Vec::new();
    for row in rows {
        items.push(row.map_err(|err| err.to_string())?);
    }
    Ok(items)
}

#[tauri::command]
fn get_library_item_facets(app: tauri::AppHandle) -> Result<Vec<LibraryItemFacet>, String> {
    let started = Instant::now();
    let conn = open_db(&app)?;
    let facets = library_item_facets_from_conn(&conn)?;
    log::info!(
        "perf:get_library_item_facets count={} duration_ms={}",
        facets.len(),
        started.elapsed().as_millis()
    );
    Ok(facets)
}

/// The query behind `get_library_item_facets` (tags and ISBN, loaded right
/// after the light items). Split out for `library_bench`.
fn library_item_facets_from_conn(conn: &Connection) -> Result<Vec<LibraryItemFacet>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT items.id, \
        tag_map.tags as tags, \
        isbn_map.isbn as isbn \
       FROM items \
       LEFT JOIN ( \
         SELECT item_id, GROUP_CONCAT(tag_entry, '||') as tags \
         FROM ( \
           SELECT DISTINCT item_tags.item_id as item_id, \
             tags.id || '|' || tags.name || '|' || IFNULL(tags.color, '') as tag_entry \
           FROM item_tags \
           JOIN tags ON tags.id = item_tags.tag_id \
         ) \
         GROUP BY item_id \
       ) as tag_map ON tag_map.item_id = items.id \
       LEFT JOIN ( \
         SELECT item_id, MIN(value) as isbn \
         FROM identifiers \
         WHERE type IN ('ISBN10', 'ISBN13', 'OTHER', 'isbn10', 'isbn13', 'other') \
         GROUP BY item_id \
       ) as isbn_map ON isbn_map.item_id = items.id \
       WHERE EXISTS (SELECT 1 FROM files WHERE item_id = items.id AND status = 'active')",
        )
        .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![], |row| {
            let tags: Option<String> = row.get(1)?;
            Ok(LibraryItemFacet {
                item_id: row.get(0)?,
                tags: parse_tags(tags),
                isbn: row.get(2)?,
            })
        })
        .map_err(|err| err.to_string())?;

    let mut facets = Vec::new();
    for row in rows {
        facets.push(row.map_err(|err| err.to_string())?);
    }
    Ok(facets)
}

#[tauri::command]
fn get_inbox_items(app: tauri::AppHandle) -> Result<Vec<InboxItem>, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn
        .prepare(
            "SELECT items.id, COALESCE(items.title, 'Untitled') as title, \
        items.title IS NULL as missing_title, \
        author_counts.author_count as author_count, \
        isbn_counts.isbn_count as isbn_count, \
        cover_counts.cover_count as cover_count \
       FROM items \
       LEFT JOIN files ON files.item_id = items.id AND files.status = 'active' \
       LEFT JOIN ( \
         SELECT item_id, COUNT(*) as author_count \
         FROM item_authors \
         GROUP BY item_id \
       ) as author_counts ON author_counts.item_id = items.id \
       LEFT JOIN ( \
         SELECT item_id, COUNT(*) as isbn_count \
         FROM identifiers \
         WHERE type IN ('ISBN10','ISBN13','OTHER','isbn10','isbn13','other') \
         GROUP BY item_id \
       ) as isbn_counts ON isbn_counts.item_id = items.id \
       LEFT JOIN ( \
         SELECT item_id, COUNT(*) as cover_count \
         FROM covers \
         GROUP BY item_id \
        ) as cover_counts ON cover_counts.item_id = items.id \
       WHERE EXISTS (SELECT 1 FROM files WHERE item_id = items.id AND status = 'active')",
        )
        .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![], |row| {
            let missing_title: bool = row.get(2)?;
            let author_count: Option<i64> = row.get(3)?;
            let isbn_count: Option<i64> = row.get(4)?;
            let cover_count: Option<i64> = row.get(5)?;
            let mut missing = Vec::new();
            if missing_title {
                missing.push("title");
            }
            if author_count.unwrap_or(0) == 0 {
                missing.push("author");
            }
            if cover_count.unwrap_or(0) == 0 {
                missing.push("cover");
            }
            if missing.is_empty() {
                return Ok(None);
            }
            Ok(Some(InboxItem {
                id: row.get(0)?,
                title: row.get(1)?,
                reason: format!("Missing metadata: {}.", missing.join(", ")),
            }))
        })
        .map_err(|err| err.to_string())?;

    let mut items = Vec::new();
    for row in rows {
        if let Some(item) = row.map_err(|err| err.to_string())? {
            items.push(item);
        }
    }
    Ok(items)
}

#[tauri::command]
fn list_tags(app: tauri::AppHandle) -> Result<Vec<Tag>, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn
        .prepare("SELECT id, name, color FROM tags ORDER BY name")
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![], |row| {
            Ok(Tag {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
            })
        })
        .map_err(|err| err.to_string())?;
    let mut tags = Vec::new();
    for row in rows {
        tags.push(row.map_err(|err| err.to_string())?);
    }
    Ok(tags)
}

#[tauri::command]
fn create_tag(app: tauri::AppHandle, name: String, color: Option<String>) -> Result<Tag, String> {
    let conn = open_db(&app)?;
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Tag name cannot be empty".to_string());
    }
    if trimmed.contains('|') {
        return Err("Tag name cannot contain |".to_string());
    }
    if let Some(value) = color.as_deref() {
        let allowed = ["amber", "rose", "sky", "emerald", "violet", "slate"];
        if !allowed.contains(&value) {
            return Err("Unsupported tag color".to_string());
        }
    }
    let normalized = trimmed.to_lowercase();
    if let Some(existing) = conn
        .query_row(
            "SELECT id, name, color FROM tags WHERE normalized = ?1",
            params![normalized],
            |row| {
                Ok(Tag {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    color: row.get(2)?,
                })
            },
        )
        .optional()
        .map_err(|err| err.to_string())?
    {
        return Ok(existing);
    }
    let id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO tags (id, name, normalized, color, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            id,
            trimmed,
            normalized,
            color,
            chrono::Utc::now().timestamp_millis()
        ],
    )
    .map_err(|err| err.to_string())?;
    Ok(Tag {
        id,
        name: trimmed.to_string(),
        color,
    })
}

#[tauri::command]
fn update_tag(
    app: tauri::AppHandle,
    tag_id: String,
    name: String,
    color: Option<String>,
) -> Result<Tag, String> {
    let conn = open_db(&app)?;
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Tag name cannot be empty".to_string());
    }
    if trimmed.contains('|') {
        return Err("Tag name cannot contain |".to_string());
    }
    if let Some(value) = color.as_deref() {
        let allowed = ["amber", "rose", "sky", "emerald", "violet", "slate"];
        if !allowed.contains(&value) {
            return Err("Unsupported tag color".to_string());
        }
    }

    let normalized = trimmed.to_lowercase();
    let conflict: Option<String> = conn
        .query_row(
            "SELECT id FROM tags WHERE normalized = ?1 AND id != ?2 LIMIT 1",
            params![normalized, tag_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?;
    if conflict.is_some() {
        return Err("A tag with this name already exists".to_string());
    }

    let changed = conn
        .execute(
            "UPDATE tags SET name = ?1, normalized = ?2, color = ?3 WHERE id = ?4",
            params![trimmed, normalized, color, tag_id],
        )
        .map_err(|err| err.to_string())?;
    if changed == 0 {
        return Err("Tag not found".to_string());
    }

    Ok(Tag {
        id: tag_id,
        name: trimmed.to_string(),
        color,
    })
}

#[tauri::command]
fn add_tag_to_item(app: tauri::AppHandle, item_id: String, tag_id: String) -> Result<(), String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let changed = conn
        .execute(
            "INSERT OR IGNORE INTO item_tags (item_id, tag_id, source, confidence) VALUES (?1, ?2, 'user', 1)",
            params![&item_id, &tag_id],
        )
        .map_err(|err| err.to_string())?;
    if changed > 0 {
        queue_tag_review_change(&conn, &item_id, &tag_id, true, now)?;
    }
    Ok(())
}

#[tauri::command]
fn remove_tag_from_item(
    app: tauri::AppHandle,
    item_id: String,
    tag_id: String,
) -> Result<(), String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let changed = conn
        .execute(
            "DELETE FROM item_tags WHERE item_id = ?1 AND tag_id = ?2",
            params![&item_id, &tag_id],
        )
        .map_err(|err| err.to_string())?;
    if changed > 0 {
        queue_tag_review_change(&conn, &item_id, &tag_id, false, now)?;
    }
    Ok(())
}

/// Raw IPC response (an `ArrayBuffer` in the webview; empty when there is no
/// cover) instead of a JSON number array. See `cover_delivery`.
#[tauri::command]
async fn get_cover_blob(
    app: tauri::AppHandle,
    item_id: String,
) -> Result<tauri::ipc::Response, String> {
    let blob = tauri::async_runtime::spawn_blocking(move || get_cover_blob_sync(app, item_id))
        .await
        .map_err(|err| err.to_string())??;
    Ok(tauri::ipc::Response::new(cover_delivery::cover_response_body(blob)))
}

fn get_cover_blob_sync(app: tauri::AppHandle, item_id: String) -> Result<Option<CoverBlob>, String> {
    let conn = open_db(&app)?;
    if let Some(path) = latest_cover_path(&conn, &item_id)? {
        if let Some(blob) = cover_blob_from_path(&path).ok().flatten() {
            return Ok(Some(blob));
        }
        log::warn!("stored cover path unreadable for item {}: {}", item_id, path);
    }

    let now = chrono::Utc::now().timestamp_millis();
    if maybe_seed_embedded_cover_for_item(&app, &conn, &item_id, now)? {
        if let Some(path) = latest_cover_path(&conn, &item_id)? {
            if let Some(blob) = cover_blob_from_path(&path).ok().flatten() {
                return Ok(Some(blob));
            }
        }
    }

    Ok(None)
}

#[tauri::command]
async fn get_author_photo_blob(
    app: tauri::AppHandle,
    photo_url: String,
    allow_network: Option<bool>,
) -> Result<Option<CoverBlob>, String> {
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        get_author_photo_blob_sync(&app_handle, &photo_url, allow_network.unwrap_or(true))
    })
    .await
    .map_err(|err| err.to_string())?
}

fn get_author_photo_blob_sync(
    app: &tauri::AppHandle,
    photo_url: &str,
    allow_network: bool,
) -> Result<Option<CoverBlob>, String> {
    let trimmed_url = photo_url.trim();
    if trimmed_url.is_empty() {
        return Ok(None);
    }

    if !trimmed_url.starts_with("http://") && !trimmed_url.starts_with("https://") {
        return cover_blob_from_path(trimmed_url).or(Ok(None));
    }

    let app_dir = app.path().app_data_dir().map_err(|err| err.to_string())?;
    let cache_dir = app_dir.join("author-photos");
    std::fs::create_dir_all(&cache_dir).map_err(|err| err.to_string())?;

    let mut hasher = Sha256::new();
    hasher.update(trimmed_url.as_bytes());
    let digest = hasher.finalize();
    let hash: String = digest
        .iter()
        .map(|byte| format!("{:02x}", byte))
        .collect();

    let known_extensions = ["jpg", "png", "webp", "gif"];
    for extension in known_extensions {
        let cached_path = cache_dir.join(format!("author_{}.{}", hash, extension));
        if !cached_path.exists() {
            continue;
        }
        let cached_path_str = cached_path.to_string_lossy().to_string();
        if let Some(blob) = cover_blob_from_path(&cached_path_str).ok().flatten() {
            return Ok(Some(blob));
        }
        let _ = std::fs::remove_file(&cached_path);
    }

    if !allow_network {
        return Ok(None);
    }

    let client = match build_cover_http_client() {
        Ok(value) => value,
        Err(err) => {
            log::warn!("author photo fetch client init failed: {}", err);
            return Ok(None);
        }
    };
    let Some((bytes, extension)) = download_cover_bytes_with_retry(&client, trimmed_url)? else {
        return Ok(None);
    };

    let cached_path = cache_dir.join(format!("author_{}.{}", hash, extension));
    std::fs::write(&cached_path, &bytes).map_err(|err| err.to_string())?;

    for stale_extension in known_extensions {
        if stale_extension == extension {
            continue;
        }
        let stale_path = cache_dir.join(format!("author_{}.{}", hash, stale_extension));
        if stale_path.exists() {
            let _ = std::fs::remove_file(stale_path);
        }
    }

    let mime = detect_image_mime(&bytes).unwrap_or(mime_from_extension(&extension));
    Ok(Some(CoverBlob {
        mime: mime.to_string(),
        bytes,
    }))
}

fn mime_from_extension(extension: &str) -> &'static str {
    match extension.to_lowercase().as_str() {
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "jpg" | "jpeg" => "image/jpeg",
        _ => "image/jpeg",
    }
}

fn cover_blob_from_path(path: &str) -> Result<Option<CoverBlob>, String> {
    let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let extension = std::path::Path::new(path)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    Ok(Some(CoverBlob {
        mime: mime_from_extension(extension).to_string(),
        bytes,
    }))
}

fn latest_cover_path(conn: &Connection, item_id: &str) -> Result<Option<String>, String> {
    conn
        .query_row(
            "SELECT local_path FROM covers \
             WHERE item_id = ?1 AND source != 'generated' \
             ORDER BY created_at DESC LIMIT 1",
            params![item_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()
        .map(|value| value.flatten())
        .map_err(|err| err.to_string())
}

#[tauri::command]
fn get_pending_cover_preview(
    app: tauri::AppHandle,
    change_id: String,
) -> Result<Option<PendingCoverPreview>, String> {
    let conn = open_db(&app)?;

    let record: Option<(String, String, Option<String>)> = conn
        .query_row(
            "SELECT type, file_id, from_path FROM pending_changes WHERE id = ?1 LIMIT 1",
            params![change_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|err| err.to_string())?;

    let (change_type, file_id, from_path) = match record {
        Some(value) => value,
        None => return Ok(None),
    };

    if change_type != "epub_cover" {
        if change_type != "epub_meta" {
            return Ok(None);
        }
        let changes_json: Option<String> = conn
            .query_row(
                "SELECT changes_json FROM pending_changes WHERE id = ?1 LIMIT 1",
                params![change_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|err| err.to_string())?
            .flatten();
        let Some(changes_json) = changes_json else {
            return Ok(None);
        };
        let changes: EpubChangeSet = serde_json::from_str(&changes_json).map_err(|err| err.to_string())?;
        if !changes.apply_cover {
            return Ok(None);
        }
    }

    let from_cover = if let Some(path) = from_path.as_deref() {
        if let Some((bytes, extension)) =
            extract_epub_cover(std::path::Path::new(path)).ok().flatten()
        {
            Some(CoverBlob {
                mime: mime_from_extension(&extension).to_string(),
                bytes,
            })
        } else {
            None
        }
    } else {
        None
    };

    let item_id: Option<String> = conn
        .query_row(
            "SELECT item_id FROM files WHERE id = ?1 LIMIT 1",
            params![file_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?;

    let to_cover = match item_id {
        Some(item_id) => {
            let path: Option<String> = conn
                .query_row(
                    "SELECT local_path FROM covers \
                     WHERE item_id = ?1 AND source != 'generated' \
                     ORDER BY created_at DESC LIMIT 1",
                    params![item_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|err| err.to_string())?;
            match path {
                Some(path) => cover_blob_from_path(&path).ok().flatten(),
                None => None,
            }
        }
        None => None,
    };

    Ok(Some(PendingCoverPreview {
        from_cover,
        to_cover,
    }))
}

#[tauri::command]
fn get_duplicate_groups(app: tauri::AppHandle) -> Result<Vec<DuplicateGroup>, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn
        .prepare(
            "SELECT files.sha256, COALESCE(items.title, 'Untitled') as title, \
       GROUP_CONCAT(files.filename, '|') as filenames, \
       GROUP_CONCAT(files.id, '|') as file_ids, \
       GROUP_CONCAT(files.path, '|') as file_paths, \
       GROUP_CONCAT(COALESCE(items.title, 'Untitled'), '|') as item_titles, \
       GROUP_CONCAT(COALESCE((SELECT GROUP_CONCAT(a.name, ', ') \
         FROM item_authors ia \
         JOIN authors a ON a.id = ia.author_id \
         WHERE ia.item_id = files.item_id), ''), '|') as item_authors, \
       GROUP_CONCAT(COALESCE(files.size_bytes, 0), '|') as file_sizes \
       FROM (SELECT * FROM files WHERE status = 'active' ORDER BY id) files \
       LEFT JOIN items ON items.id = files.item_id \
       WHERE files.sha256 IS NOT NULL \
       GROUP BY files.sha256 \
       HAVING COUNT(files.id) > 1",
        )
        .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![], |row| {
            let filenames: Option<String> = row.get(2)?;
            let file_ids: Option<String> = row.get(3)?;
            let file_paths: Option<String> = row.get(4)?;
            let item_titles: Option<String> = row.get(5)?;
            let file_authors: Option<String> = row.get(6)?;
            let file_sizes: Option<String> = row.get(7)?;
            Ok(DuplicateGroup {
                id: row.get(0)?,
                kind: "hash".to_string(),
                title: row.get(1)?,
                files: filenames
                    .unwrap_or_default()
                    .split('|')
                    .filter(|value| !value.trim().is_empty())
                    .map(|value| value.trim().to_string())
                    .collect(),
                file_ids: file_ids
                    .unwrap_or_default()
                    .split('|')
                    .filter(|value| !value.trim().is_empty())
                    .map(|value| value.trim().to_string())
                    .collect(),
                file_paths: file_paths
                    .unwrap_or_default()
                    .split('|')
                    .filter(|value| !value.trim().is_empty())
                    .map(|value| value.trim().to_string())
                    .collect(),
                file_titles: item_titles
                    .unwrap_or_default()
                    .split('|')
                    .filter(|value| !value.trim().is_empty())
                    .map(|value| value.trim().to_string())
                    .collect(),
                file_authors: file_authors
                    .unwrap_or_default()
                    .split('|')
                    .map(|value| value.trim().to_string())
                    .collect(),
                file_sizes: file_sizes
                    .unwrap_or_default()
                    .split('|')
                    .filter(|value| !value.trim().is_empty())
                    .map(|value| value.trim().parse::<i64>().unwrap_or(0))
                    .collect(),
            })
        })
        .map_err(|err| err.to_string())?;

    let mut groups = Vec::new();
    for row in rows {
        groups.push(row.map_err(|err| err.to_string())?);
    }
    Ok(groups)
}

#[tauri::command]
fn get_title_duplicate_groups(app: tauri::AppHandle) -> Result<Vec<DuplicateGroup>, String> {
    get_title_like_duplicate_groups(&app, "title")
}

#[tauri::command]
fn get_fuzzy_duplicate_groups(app: tauri::AppHandle) -> Result<Vec<DuplicateGroup>, String> {
    get_title_like_duplicate_groups(&app, "fuzzy")
}

fn get_title_like_duplicate_groups(
    app: &tauri::AppHandle,
    mode: &str,
) -> Result<Vec<DuplicateGroup>, String> {
    let conn = open_db(app)?;
    let mut stmt = conn
        .prepare(
            "SELECT files.id, files.filename, files.path, COALESCE(files.size_bytes, 0), \
       items.title, items.published_year, \
       GROUP_CONCAT(DISTINCT authors.name) as authors \
       FROM files \
       JOIN items ON items.id = files.item_id \
       LEFT JOIN item_authors ON item_authors.item_id = items.id \
       LEFT JOIN authors ON authors.id = item_authors.author_id \
       WHERE files.status = 'active' \
       GROUP BY files.id",
        )
        .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<i64>>(5)?,
                row.get::<_, Option<String>>(6)?,
            ))
        })
        .map_err(|err| err.to_string())?;

    let mut groups: std::collections::HashMap<String, DuplicateGroup> =
        std::collections::HashMap::new();
    for row in rows {
        let (file_id, filename, path, size_bytes, title, published_year, authors) =
            row.map_err(|err| err.to_string())?;
        let title_value = title.unwrap_or_else(|| "Untitled".to_string());
        let normalized_title = normalize_title_for_matching(&title_value);
        if normalized_title.len() < 3 {
            continue;
        }
        let author_value = authors
            .unwrap_or_default()
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        let normalized_author = normalize_author_for_matching(&author_value);
        if normalized_author.is_empty() {
            continue;
        }
        let year = published_year.unwrap_or(0);
        let key = if mode == "fuzzy" {
            format!("fuzzy:{}:{}", normalized_title, normalized_author)
        } else {
            format!("title:{}:{}:{}", normalized_title, normalized_author, year)
        };
        let group = groups.entry(key.clone()).or_insert(DuplicateGroup {
            id: key.clone(),
            kind: mode.to_string(),
            title: title_value.clone(),
            files: Vec::new(),
            file_ids: Vec::new(),
            file_paths: Vec::new(),
            file_titles: Vec::new(),
            file_authors: Vec::new(),
            file_sizes: Vec::new(),
        });
        group.files.push(filename);
        group.file_ids.push(file_id);
        group.file_paths.push(path);
        group.file_titles.push(title_value);
        group.file_authors.push(author_value);
        group.file_sizes.push(size_bytes);
    }

    let mut result = Vec::new();
    for (_, group) in groups {
        if group.file_ids.len() > 1 {
            result.push(group);
        }
    }
    Ok(result)
}

#[tauri::command]
async fn get_pending_changes(
    app: tauri::AppHandle,
    status: Option<String>,
) -> Result<Vec<PendingChange>, String> {
    tauri::async_runtime::spawn_blocking(move || get_pending_changes_sync(&app, status))
        .await
        .map_err(|err| format!("Could not load pending changes: {err}"))?
}

fn get_pending_changes_sync(
    app: &tauri::AppHandle,
    status: Option<String>,
) -> Result<Vec<PendingChange>, String> {
    let conn = open_db(&app)?;
    let status = status.unwrap_or_else(|| "pending".to_string());
    if status == "pending" {
        cleanup_duplicate_pending_cover_changes(&conn)?;
        cleanup_redundant_pending_item_metadata_changes(&conn)?;
    }
    let mut stmt = conn
    .prepare(
      "SELECT id, file_id, type, from_path, to_path, changes_json, status, created_at, applied_at, error \
       FROM pending_changes \
       WHERE status = ?1 \
       ORDER BY created_at DESC",
    )
    .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![status], |row| {
            Ok(PendingChange {
                id: row.get(0)?,
                file_id: row.get(1)?,
                change_type: row.get(2)?,
                from_path: row.get(3)?,
                to_path: row.get(4)?,
                changes_json: row.get(5)?,
                status: row.get(6)?,
                created_at: row.get(7)?,
                applied_at: row.get(8)?,
                error: row.get(9)?,
            })
        })
        .map_err(|err| err.to_string())?;
    let mut changes = Vec::new();
    for row in rows {
        let mut change = row.map_err(|err| err.to_string())?;
        let (change_type, changes_json) = folio_metadata_changes::desktop_representation(
            &change.change_type,
            change.changes_json.take(),
        )
        .map_err(|err| format!("Could not present pending change {}: {err}", change.id))?;
        change.change_type = change_type;
        change.changes_json = changes_json;
        changes.push(change);
    }
    Ok(changes)
}

fn cleanup_redundant_pending_item_metadata_changes(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn
        .prepare(
            "SELECT im.id \
             FROM pending_changes im \
             WHERE im.status = 'pending' \
               AND im.type = 'item_metadata' \
               AND EXISTS ( \
                 SELECT 1 \
                 FROM pending_changes em \
                 WHERE em.status = 'pending' \
                   AND em.type = 'epub_meta' \
                   AND em.file_id = im.file_id \
               )",
        )
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![], |row| row.get::<_, String>(0))
        .map_err(|err| err.to_string())?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(row.map_err(|err| err.to_string())?);
    }
    for id in ids {
        conn.execute("DELETE FROM pending_changes WHERE id = ?1", params![id])
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn cleanup_duplicate_pending_cover_changes(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn
        .prepare(
            "SELECT pc.id, f.item_id \
             FROM pending_changes pc \
             JOIN files f ON f.id = pc.file_id \
             WHERE pc.status = 'pending' AND pc.type = 'epub_cover' AND pc.changes_json IS NULL \
             ORDER BY pc.created_at ASC, pc.id ASC",
        )
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|err| err.to_string())?;

    let mut keep_by_item: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut duplicate_ids: Vec<String> = Vec::new();

    for row in rows {
        let (change_id, item_id) = row.map_err(|err| err.to_string())?;
        match keep_by_item.get(&item_id) {
            Some(_) => duplicate_ids.push(change_id),
            None => {
                keep_by_item.insert(item_id, change_id);
            }
        }
    }

    for change_id in duplicate_ids {
        conn.execute("DELETE FROM pending_changes WHERE id = ?1", params![change_id])
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn apply_pending_changes(app: tauri::AppHandle, ids: Vec<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || apply_pending_changes_sync(&app, ids))
        .await
        .map_err(|err| err.to_string())?
}

fn reset_failed_pending_changes(conn: &Connection, ids: &[String]) -> Result<Vec<String>, String> {
    let mut reset_ids = Vec::new();
    if ids.is_empty() {
        let mut stmt = conn
            .prepare("SELECT id FROM pending_changes WHERE status = 'error'")
            .map_err(|err| err.to_string())?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|err| err.to_string())?;
        for row in rows {
            reset_ids.push(row.map_err(|err| err.to_string())?);
        }
    } else {
        reset_ids.extend(ids.iter().cloned());
    }

    let mut retriable_ids = Vec::new();
    for id in reset_ids {
        let affected = conn
            .execute(
                "UPDATE pending_changes SET status = 'pending', error = NULL \
                 WHERE id = ?1 AND status = 'error'",
                params![id],
            )
            .map_err(|err| err.to_string())?;
        let already_pending = if affected == 0 {
            conn.query_row(
                "SELECT 1 FROM pending_changes \
                 WHERE id = ?1 AND status = 'pending' LIMIT 1",
                params![id],
                |_| Ok(()),
            )
            .optional()
            .map_err(|err| err.to_string())?
            .is_some()
        } else {
            false
        };
        if affected > 0 || already_pending {
            retriable_ids.push(id);
        }
    }
    Ok(retriable_ids)
}

#[tauri::command]
async fn retry_pending_changes(app: tauri::AppHandle, ids: Vec<String>) -> Result<(), String> {
    let db_app = app.clone();
    let retriable_ids = tauri::async_runtime::spawn_blocking(move || {
        let conn = open_db(&db_app)?;
        reset_failed_pending_changes(&conn, &ids)
    })
    .await
    .map_err(|err| err.to_string())??;
    if retriable_ids.is_empty() {
        use tauri::Emitter;
        app.emit(
            "change-complete",
            OperationStats {
                total: 0,
                processed: 0,
                skipped: 0,
                errors: 0,
            },
        )
        .map_err(|err| format!("Failed to notify the app that retry completed: {}", err))?;
        return Ok(());
    }
    apply_pending_changes(app, retriable_ids).await
}

#[tauri::command]
fn remove_pending_changes(app: tauri::AppHandle, ids: Vec<String>) -> Result<i64, String> {
    let conn = open_db(&app)?;
    let mut removed = 0i64;

    if ids.is_empty() {
        // Remove all pending changes
        removed = conn
            .execute(
                "DELETE FROM pending_changes WHERE status = 'pending'",
                [],
            )
            .map_err(|err| err.to_string())? as i64;
    } else {
        // Remove specific changes
        for id in &ids {
            let result = conn
                .execute(
                    "DELETE FROM pending_changes WHERE id = ?1 AND status = 'pending'",
                    params![id],
                )
                .map_err(|err| err.to_string())?;
            removed += result as i64;
        }
    }

    Ok(removed)
}

#[tauri::command]
fn queue_remove_item(app: tauri::AppHandle, item_id: String) -> Result<i64, String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    queue_remove_item_with_conn(&conn, &item_id, now)
}

#[tauri::command]
fn queue_remove_items(app: tauri::AppHandle, item_ids: Vec<String>) -> Result<i64, String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let mut queued = 0i64;
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    for item_id in item_ids {
        let trimmed = item_id.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !seen.insert(trimmed.to_string()) {
            continue;
        }
        queued += queue_remove_item_with_conn(&conn, trimmed, now)?;
    }

    Ok(queued)
}

fn queue_remove_item_with_conn(conn: &Connection, item_id: &str, now: i64) -> Result<i64, String> {
    let mut queued = 0i64;
    let mut stmt = conn
        .prepare("SELECT id, path FROM files WHERE item_id = ?1 AND status = 'active'")
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![item_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|err| err.to_string())?;

    for row in rows {
        let (file_id, path) = row.map_err(|err| err.to_string())?;
        let existing: Option<String> = conn
            .query_row(
                "SELECT id FROM pending_changes WHERE file_id = ?1 AND type = 'delete' AND status = 'pending' LIMIT 1",
                params![file_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|err| err.to_string())?;
        if existing.is_some() {
            conn.execute(
                "UPDATE files SET status = 'inactive', updated_at = ?1 WHERE id = ?2",
                params![now, file_id],
            )
            .map_err(|err| err.to_string())?;
            conn.execute(
                "UPDATE issues SET resolved_at = ?1 \
                 WHERE resolved_at IS NULL \
                   AND (file_id = ?2 OR item_id = (SELECT item_id FROM files WHERE id = ?2 LIMIT 1))",
                params![now, file_id],
            )
            .map_err(|err| err.to_string())?;
            continue;
        }

        let change_id = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO pending_changes (id, file_id, type, from_path, to_path, changes_json, status, created_at) \
             VALUES (?1, ?2, 'delete', ?3, NULL, NULL, 'pending', ?4)",
            params![change_id, file_id, path, now],
        )
        .map_err(|err| err.to_string())?;
        conn.execute(
            "UPDATE files SET status = 'inactive', updated_at = ?1 WHERE id = ?2",
            params![now, file_id],
        )
        .map_err(|err| err.to_string())?;
        conn.execute(
            "UPDATE issues SET resolved_at = ?1 \
             WHERE resolved_at IS NULL \
               AND (file_id = ?2 OR item_id = (SELECT item_id FROM files WHERE id = ?2 LIMIT 1))",
            params![now, file_id],
        )
        .map_err(|err| err.to_string())?;
        queued += 1;
    }

    Ok(queued)
}

fn apply_pending_changes_sync(app: &tauri::AppHandle, ids: Vec<String>) -> Result<(), String> {
    let _execution = CHANGE_EXECUTION.lock().map_err(|err| err.to_string())?;
    let conn = open_db(app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let mut changes: Vec<PendingChange> = Vec::new();

    if ids.is_empty() {
        let mut stmt = conn
      .prepare(
        "SELECT id, file_id, type, from_path, to_path, changes_json, status, created_at, applied_at, error \
         FROM pending_changes WHERE status = 'pending' ORDER BY created_at ASC",
      )
      .map_err(|err| err.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok(PendingChange {
                    id: row.get(0)?,
                    file_id: row.get(1)?,
                    change_type: row.get(2)?,
                    from_path: row.get(3)?,
                    to_path: row.get(4)?,
                    changes_json: row.get(5)?,
                    status: row.get(6)?,
                    created_at: row.get(7)?,
                    applied_at: row.get(8)?,
                    error: row.get(9)?,
                })
            })
            .map_err(|err| err.to_string())?;
        for row in rows {
            changes.push(row.map_err(|err| err.to_string())?);
        }
    } else {
        let mut stmt = conn
      .prepare(
        "SELECT id, file_id, type, from_path, to_path, changes_json, status, created_at, applied_at, error \
         FROM pending_changes WHERE status = 'pending' AND id = ?1",
      )
      .map_err(|err| err.to_string())?;
        for id in ids {
            let row = stmt
                .query_row(params![id], |row| {
                    Ok(PendingChange {
                        id: row.get(0)?,
                        file_id: row.get(1)?,
                        change_type: row.get(2)?,
                        from_path: row.get(3)?,
                        to_path: row.get(4)?,
                        changes_json: row.get(5)?,
                        status: row.get(6)?,
                        created_at: row.get(7)?,
                        applied_at: row.get(8)?,
                        error: row.get(9)?,
                    })
                })
                .optional()
                .map_err(|err| err.to_string())?;
            if let Some(change) = row {
                changes.push(change);
            }
        }
    }

    use tauri::Emitter;
    let mut seen = std::collections::HashSet::new();
    changes.retain(|change| seen.insert(change.id.clone()));
    let total = changes.len();
    let mut stats = OperationStats {
        total,
        processed: 0,
        skipped: 0,
        errors: 0,
    };

    for (index, change) in changes.iter().enumerate() {
        // Emit "processing" event
        app.emit(
            "change-progress",
            OperationProgress {
                item_id: change.id.clone(),
                status: "processing".to_string(),
                message: Some(change.from_path.clone().unwrap_or_default()),
                current: index + 1,
                total,
            },
        )
        .map_err(|err| format!("Failed to report change progress: {}", err))?;

        let result = match change.change_type.as_str() {
            "rename" => apply_rename_change(&conn, change, now),
            "epub_meta" => apply_epub_change(&conn, change, now),
            "epub_cover" => apply_epub_cover_change(&conn, change),
            "delete" => apply_delete_change(&conn, change, now),
            "item_metadata" => apply_item_metadata_change(app, change),
            FOLIO_METADATA_CHANGE_TYPE => match change.changes_json.as_deref() {
                Some(payload) => folio_metadata_changes::apply_proposal(
                    &conn,
                    &change.id,
                    &change.file_id,
                    payload,
                    now,
                ),
                None => Err("Missing Folio metadata payload".to_string()),
            },
            "fix_candidate" => apply_fix_candidate_change(app, change),
            "item_tag_add" => apply_item_tag_change(&conn, change, true),
            "item_tag_remove" => apply_item_tag_change(&conn, change, false),
            "relink_missing" => apply_relink_missing_change(&conn, change, now),
            "deactivate_missing" => apply_deactivate_missing_change(&conn, change, now),
            _ => Err("Unsupported change type".to_string()),
        };

        match result {
            Ok(()) => {
                conn.execute(
          "UPDATE pending_changes SET status = 'applied', applied_at = ?1, error = NULL WHERE id = ?2",
          params![now, change.id],
        )
        .map_err(|err| err.to_string())?;
                log::info!(
                    "applied change {} ({}) for file {}",
                    change.id,
                    change.change_type,
                    change.file_id
                );
                stats.processed += 1;
                // Emit "done" event
                app.emit(
                    "change-progress",
                    OperationProgress {
                        item_id: change.id.clone(),
                        status: "done".to_string(),
                        message: None,
                        current: index + 1,
                        total,
                    },
                )
                .map_err(|err| format!("Failed to report completed change: {}", err))?;
            }
            Err(message) => {
                conn.execute(
                    "UPDATE pending_changes SET status = 'error', error = ?1 WHERE id = ?2",
                    params![message, change.id],
                )
                .map_err(|err| err.to_string())?;
                log::error!(
                    "failed change {} ({}) for file {}: {}",
                    change.id,
                    change.change_type,
                    change.file_id,
                    message
                );
                stats.errors += 1;
                // Emit "error" event
                app.emit(
                    "change-progress",
                    OperationProgress {
                        item_id: change.id.clone(),
                        status: "error".to_string(),
                        message: Some(message),
                        current: index + 1,
                        total,
                    },
                )
                .map_err(|err| format!("Failed to report failed change: {}", err))?;
            }
        }
    }

    // Emit event to notify frontend that changes are complete
    app.emit("change-complete", stats)
        .map_err(|err| format!("Failed to notify the app that changes completed: {}", err))?;

    Ok(())
}

#[tauri::command]
fn resolve_duplicate_group(
    app: tauri::AppHandle,
    group_id: String,
    keep_file_id: String,
) -> Result<(), String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let valid_keep: Option<String> = conn
        .query_row(
            "SELECT id FROM files WHERE sha256 = ?1 AND status = 'active' AND id = ?2 LIMIT 1",
            params![group_id, keep_file_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?;
    let keep_id = match valid_keep {
        Some(value) => value,
        None => return Err("Selected file is not part of this duplicate group.".to_string()),
    };

    let mut stmt = conn
        .prepare("SELECT id, path FROM files WHERE sha256 = ?1 AND status = 'active' AND id != ?2")
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![group_id, keep_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|err| err.to_string())?;
    let mut queued = 0i64;
    for row in rows {
        let (file_id, path) = row.map_err(|err| err.to_string())?;
        let change_id = Uuid::new_v4().to_string();
        conn.execute(
      "INSERT INTO pending_changes (id, file_id, type, from_path, to_path, changes_json, status, created_at) \
       VALUES (?1, ?2, 'delete', ?3, NULL, NULL, 'pending', ?4)",
      params![change_id, file_id, path, now],
    )
    .map_err(|err| err.to_string())?;
        conn.execute(
            "UPDATE files SET status = 'inactive', updated_at = ?1 WHERE id = ?2",
            params![now, file_id],
        )
        .map_err(|err| err.to_string())?;
        conn.execute(
            "UPDATE issues SET resolved_at = ?1 \
             WHERE resolved_at IS NULL \
               AND (file_id = ?2 OR item_id = (SELECT item_id FROM files WHERE id = ?2 LIMIT 1))",
            params![now, file_id],
        )
        .map_err(|err| err.to_string())?;
        queued += 1;
    }
    if queued > 0 {
        log::info!(
            "queued delete changes: {} for duplicate group {}",
            queued,
            group_id
        );
    }

    Ok(())
}

#[tauri::command]
fn resolve_duplicate_group_by_files(
    app: tauri::AppHandle,
    file_ids: Vec<String>,
    keep_file_id: String,
) -> Result<(), String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let mut queued = 0i64;
    for file_id in &file_ids {
        if file_id == &keep_file_id {
            continue;
        }
        let path: Option<String> = conn
            .query_row(
                "SELECT path FROM files WHERE id = ?1 AND status = 'active'",
                params![file_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|err| err.to_string())?;
        if let Some(path) = path {
            let change_id = Uuid::new_v4().to_string();
            conn.execute(
        "INSERT INTO pending_changes (id, file_id, type, from_path, to_path, changes_json, status, created_at) \
         VALUES (?1, ?2, 'delete', ?3, NULL, NULL, 'pending', ?4)",
        params![change_id, file_id, path, now],
      )
      .map_err(|err| err.to_string())?;
            conn.execute(
                "UPDATE files SET status = 'inactive', updated_at = ?1 WHERE id = ?2",
                params![now, file_id],
            )
            .map_err(|err| err.to_string())?;
            conn.execute(
                "UPDATE issues SET resolved_at = ?1 \
                 WHERE resolved_at IS NULL \
                   AND (file_id = ?2 OR item_id = (SELECT item_id FROM files WHERE id = ?2 LIMIT 1))",
                params![now, file_id],
            )
            .map_err(|err| err.to_string())?;
            queued += 1;
        }
    }
    if queued > 0 {
        log::info!("queued delete changes: {} for duplicate files", queued);
    }
    Ok(())
}

fn apply_rename_change(conn: &Connection, change: &PendingChange, now: i64) -> Result<(), String> {
    let from_path = if let Some(value) = change.from_path.as_ref() {
        value.clone()
    } else {
        conn.query_row(
            "SELECT path FROM files WHERE id = ?1",
            params![change.file_id],
            |row| row.get(0),
        )
        .map_err(|err| err.to_string())?
    };
    let to_path = change
        .to_path
        .as_ref()
        .ok_or_else(|| "Missing target path".to_string())?
        .clone();

    let target_dir = std::path::Path::new(&to_path)
        .parent()
        .ok_or_else(|| "Invalid target path".to_string())?;
    std::fs::create_dir_all(target_dir).map_err(|err| err.to_string())?;
    std::fs::rename(&from_path, &to_path).map_err(|err| err.to_string())?;

    let filename = std::path::Path::new(&to_path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("file")
        .to_string();
    let extension = std::path::Path::new(&to_path)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_string();
    conn.execute(
        "UPDATE files SET path = ?1, filename = ?2, extension = ?3, updated_at = ?4 WHERE id = ?5",
        params![to_path, filename, extension, now, change.file_id],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

fn apply_epub_change(conn: &Connection, change: &PendingChange, _now: i64) -> Result<(), String> {
    let path = change
        .from_path
        .as_ref()
        .ok_or_else(|| "Missing EPUB path".to_string())?;
    let changes_json = change
        .changes_json
        .as_ref()
        .ok_or_else(|| "Missing changes".to_string())?;
    let changes: EpubChangeSet =
        serde_json::from_str(changes_json).map_err(|err| err.to_string())?;
    let has_metadata_updates = changes.title.is_some()
        || changes.author.is_some()
        || changes.isbn.is_some()
        || changes.description.is_some();
    let still_active = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM files WHERE id = ?1 AND path = ?2 AND status = 'active')",
            params![change.file_id, path],
            |row| row.get::<_, bool>(0),
        )
        .map_err(|err| err.to_string())?;
    if !still_active {
        return Err("The EPUB is no longer at its queued Library path.".to_string());
    }
    if has_metadata_updates {
        update_epub_metadata(path, &changes)?;
    }
    if changes.apply_cover {
        apply_epub_cover_change(conn, change)?;
    }
    Ok(())
}

fn apply_epub_cover_change(conn: &Connection, change: &PendingChange) -> Result<(), String> {
    let item_id: String = conn
        .query_row(
            "SELECT item_id FROM files WHERE id = ?1",
            params![change.file_id],
            |row| row.get(0),
        )
        .map_err(|err| err.to_string())?;
    if change.changes_json.as_deref() == Some(r#"{"remove":true}"#) {
        let path = change.from_path.as_deref().ok_or("Missing EPUB path")?;
        let active = get_active_epub_file_records(conn, &item_id)?
            .iter()
            .any(|(id, current)| id == &change.file_id && current == path);
        if !active {
            return Err("The EPUB is no longer at its queued Library path.".to_string());
        }
        return parser::epub::remove_epub_cover(std::path::Path::new(path));
    }
    let cover_path: Option<String> = conn
        .query_row(
            "SELECT local_path FROM covers \
             WHERE item_id = ?1 AND source != 'generated' \
             ORDER BY created_at DESC LIMIT 1",
            params![item_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?;
    let cover_path = cover_path.ok_or_else(|| "No cover found for item.".to_string())?;
    let cover_bytes = std::fs::read(&cover_path).map_err(|err| err.to_string())?;
    let extension = std::path::Path::new(&cover_path)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("jpg");

    if change.change_type == "epub_meta" {
        let path = change.from_path.as_deref().ok_or("Missing EPUB path")?;
        return parser::epub::write_epub_cover(std::path::Path::new(path), &cover_bytes, extension);
    }

    let file_records = get_active_epub_file_records(conn, &item_id)?;
    let mut seen_paths: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut target_paths: Vec<String> = file_records
        .into_iter()
        .map(|(_, path)| path)
        .filter(|path| seen_paths.insert(path.clone()))
        .collect();

    if target_paths.is_empty() {
        if let Some(path) = change.from_path.clone() {
            target_paths.push(path);
        }
    }

    if target_paths.is_empty() {
        return Err("No active EPUB files found for cover update.".to_string());
    }

    for target_path in target_paths {
        crate::parser::epub::write_epub_cover(
            std::path::Path::new(&target_path),
            &cover_bytes,
            extension,
        )?;
    }
    Ok(())
}

fn apply_delete_change(conn: &Connection, change: &PendingChange, now: i64) -> Result<(), String> {
    let path = change
        .from_path
        .as_ref()
        .ok_or_else(|| "Missing file path".to_string())?;
    if let Err(err) = std::fs::remove_file(path) {
        if err.kind() != std::io::ErrorKind::NotFound {
            // Keep file visible in the library when delete could not be applied.
            let _ = conn.execute(
                "UPDATE files SET status = 'active', updated_at = ?1 WHERE id = ?2",
                params![now, change.file_id],
            );
            return Err(format!("Could not delete file {}: {}", path, err));
        }
    }
    conn.execute(
        "UPDATE files SET status = 'inactive', updated_at = ?1 WHERE id = ?2",
        params![now, change.file_id],
    )
    .map_err(|err| err.to_string())?;
    conn.execute(
        "UPDATE issues SET resolved_at = ?1 WHERE file_id = ?2 AND type = 'duplicate'",
        params![now, change.file_id],
    )
    .map_err(|err| err.to_string())?;
    conn.execute(
        "UPDATE issues SET resolved_at = ?1 \
         WHERE resolved_at IS NULL \
           AND (file_id = ?2 OR item_id = (SELECT item_id FROM files WHERE id = ?2 LIMIT 1))",
        params![now, change.file_id],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

fn apply_item_metadata_change(app: &tauri::AppHandle, change: &PendingChange) -> Result<(), String> {
    let changes_json = change
        .changes_json
        .as_ref()
        .ok_or_else(|| "Missing metadata payload".to_string())?;
    let _: QueuedItemMetadataChange =
        serde_json::from_str(changes_json).map_err(|err| err.to_string())?;
    let _ = app;
    Ok(())
}

fn apply_fix_candidate_change(app: &tauri::AppHandle, change: &PendingChange) -> Result<(), String> {
    let changes_json = change
        .changes_json
        .as_ref()
        .ok_or_else(|| "Missing fix-candidate payload".to_string())?;
    let payload: QueuedFixCandidateChange =
        serde_json::from_str(changes_json).map_err(|err| err.to_string())?;
    apply_fix_candidate_sync(app.clone(), payload.item_id, payload.candidate)
}

fn apply_item_tag_change(
    conn: &Connection,
    change: &PendingChange,
    add: bool,
) -> Result<(), String> {
    let changes_json = change
        .changes_json
        .as_ref()
        .ok_or_else(|| "Missing tag payload".to_string())?;
    let payload: QueuedItemTagChange =
        serde_json::from_str(changes_json).map_err(|err| err.to_string())?;
    if add {
        conn.execute(
            "INSERT OR IGNORE INTO item_tags (item_id, tag_id, source, confidence) VALUES (?1, ?2, 'user', 1)",
            params![payload.item_id, payload.tag_id],
        )
        .map_err(|err| err.to_string())?;
    } else {
        conn.execute(
            "DELETE FROM item_tags WHERE item_id = ?1 AND tag_id = ?2",
            params![payload.item_id, payload.tag_id],
        )
        .map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn apply_relink_missing_change(
    conn: &Connection,
    change: &PendingChange,
    now: i64,
) -> Result<(), String> {
    let new_path = change
        .to_path
        .as_deref()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "Missing target path".to_string())?;

    let existing: Option<String> = conn
        .query_row(
            "SELECT id FROM files WHERE path = ?1 AND id != ?2 LIMIT 1",
            params![new_path, change.file_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?;
    if existing.is_some() {
        return Err("Selected file is already linked to another item.".to_string());
    }

    let metadata = std::fs::metadata(new_path).map_err(|err| err.to_string())?;
    let size_bytes = metadata.len() as i64;
    let modified_at = metadata
        .modified()
        .ok()
        .and_then(|value| value.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|value| value.as_millis() as i64);
    let filename = std::path::Path::new(new_path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("file")
        .to_string();
    let extension = std::path::Path::new(new_path)
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| format!(".{}", value.to_lowercase()))
        .unwrap_or_default();

    conn.execute(
        "UPDATE files SET path = ?1, filename = ?2, extension = ?3, size_bytes = ?4, modified_at = ?5, updated_at = ?6, status = 'active' WHERE id = ?7",
        params![new_path, filename, extension, size_bytes, modified_at, now, change.file_id],
    )
    .map_err(|err| err.to_string())?;
    conn.execute(
        "UPDATE issues SET resolved_at = ?1 WHERE file_id = ?2 AND type = 'missing_file' AND resolved_at IS NULL",
        params![now, change.file_id],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

fn apply_deactivate_missing_change(
    conn: &Connection,
    change: &PendingChange,
    now: i64,
) -> Result<(), String> {
    conn.execute(
        "UPDATE files SET status = 'inactive', updated_at = ?1 WHERE id = ?2 AND status = 'missing'",
        params![now, change.file_id],
    )
    .map_err(|err| err.to_string())?;
    conn.execute(
        "UPDATE issues SET resolved_at = ?1 WHERE file_id = ?2 AND type = 'missing_file' AND resolved_at IS NULL",
        params![now, change.file_id],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

fn update_epub_metadata(path: &str, changes: &EpubChangeSet) -> Result<(), String> {
    update_epub_metadata_before_publish(path, changes, || Ok(()))
}

fn update_epub_metadata_before_publish(
    path: &str,
    changes: &EpubChangeSet,
    before_publish: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let path = std::path::Path::new(path);
    let source_hash = hash_file(path).map_err(|err| err.to_string())?;
    let file = std::fs::File::open(path).map_err(|err| err.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|err| err.to_string())?;
    let mut container_xml = String::new();
    {
        let mut container = archive
            .by_name("META-INF/container.xml")
            .map_err(|err| err.to_string())?;
        container
            .read_to_string(&mut container_xml)
            .map_err(|err| err.to_string())?;
    }
    let rootfile = extract_rootfile(&container_xml)?;
    let mut opf_file = archive.by_name(&rootfile).map_err(|err| err.to_string())?;
    let mut opf = String::new();
    opf_file
        .read_to_string(&mut opf)
        .map_err(|err| err.to_string())?;

    let updated_opf = rewrite_opf_metadata(&opf, changes)?;
    drop(opf_file);
    if updated_opf == opf {
        return Ok(());
    }
    parser::epub::publish_epub(
        path,
        archive,
        &source_hash,
        &[(rootfile, updated_opf.as_bytes())],
        &[],
        before_publish,
    )
}

fn extract_rootfile(container_xml: &str) -> Result<String, String> {
    let mut reader = quick_xml::Reader::from_str(container_xml);
    reader.trim_text(true);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Empty(ref e))
            | Ok(quick_xml::events::Event::Start(ref e)) => {
                let name = e.name().as_ref().to_vec();
                if name.ends_with(b"rootfile") {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"full-path" {
                            return String::from_utf8(attr.value.to_vec())
                                .map_err(|err| err.to_string());
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(err) => return Err(err.to_string()),
            _ => {}
        }
        buf.clear();
    }
    Err("Missing rootfile".to_string())
}

fn rewrite_opf_metadata(opf: &str, changes: &EpubChangeSet) -> Result<String, String> {
    let mut reader = quick_xml::Reader::from_str(opf);
    reader.trim_text(false);
    let mut writer = quick_xml::Writer::new(std::io::Cursor::new(Vec::new()));
    let mut buf = Vec::new();
    let mut in_metadata = false;
    let mut prefix = "dc".to_string();
    let mut package_identifier = None;
    let mut replaced_title = false;
    let mut replaced_creator = false;
    let mut replaced_identifier = false;
    let mut replaced_description = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(ref e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name.rsplit(':').next() == Some("package") {
                    package_identifier = e
                        .attributes()
                        .flatten()
                        .find(|attribute| attribute.key.as_ref() == b"unique-identifier")
                        .map(|attribute| String::from_utf8_lossy(&attribute.value).into_owned());
                }
                if name.ends_with("metadata") {
                    in_metadata = true;
                } else if in_metadata && name.contains(':') {
                    let parts: Vec<&str> = name.split(':').collect();
                    if parts.len() == 2 {
                        prefix = parts[0].to_string();
                    }
                }

                let local = name.split(':').last().unwrap_or("");
                if in_metadata && local == "title" && changes.title.is_some() && !replaced_title {
                    writer
                        .write_event(quick_xml::events::Event::Start(e.clone()))
                        .map_err(|err| err.to_string())?;
                    writer
                        .write_event(quick_xml::events::Event::Text(
                            quick_xml::events::BytesText::new(changes.title.as_ref().unwrap()),
                        ))
                        .map_err(|err| err.to_string())?;
                    consume_element(&mut reader, &name)?;
                    writer
                        .write_event(quick_xml::events::Event::End(
                            quick_xml::events::BytesEnd::new(name.as_str()),
                        ))
                        .map_err(|err| err.to_string())?;
                    replaced_title = true;
                } else if in_metadata && local == "creator" && changes.author.as_deref() == Some("")
                {
                    consume_element(&mut reader, &name)?;
                    replaced_creator = true;
                } else if in_metadata
                    && local == "creator"
                    && !replaced_creator
                    && changes.author.is_some()
                {
                    let author = changes.author.as_deref().unwrap_or_default();
                    consume_element(&mut reader, &name)?;
                    write_opf_value(&mut writer, e.clone(), &name, author)?;
                    replaced_creator = true;
                } else if in_metadata && local == "identifier" && changes.isbn.is_some() {
                    let value = reader.read_text(e.name()).map_err(|err| err.to_string())?;
                    let unique = package_identifier.as_deref();
                    let id = e
                        .attributes()
                        .flatten()
                        .find(|attribute| attribute.key.as_ref() == b"id")
                        .map(|attribute| String::from_utf8_lossy(&attribute.value).into_owned());
                    let is_isbn = !(id.is_some() && id.as_deref() == unique)
                        && (value.to_ascii_lowercase().starts_with("urn:isbn:")
                            || id.as_deref() == Some("isbn")
                            || normalize_isbn(value.as_ref()).is_some());
                    if is_isbn {
                        let isbn = changes.isbn.as_deref().unwrap_or_default();
                        if !isbn.is_empty() && !replaced_identifier {
                            write_opf_value(&mut writer, e.clone(), &name, isbn)?;
                        }
                        replaced_identifier = true;
                    } else {
                        writer
                            .write_event(quick_xml::events::Event::Start(e.clone()))
                            .map_err(|err| err.to_string())?;
                        writer
                            .write_event(quick_xml::events::Event::Text(
                                quick_xml::events::BytesText::from_escaped(value),
                            ))
                            .map_err(|err| err.to_string())?;
                        writer
                            .write_event(quick_xml::events::Event::End(e.to_end()))
                            .map_err(|err| err.to_string())?;
                    }
                } else if in_metadata
                    && local == "description"
                    && changes.description.is_some()
                    && !replaced_description
                {
                    writer
                        .write_event(quick_xml::events::Event::Start(e.clone()))
                        .map_err(|err| err.to_string())?;
                    writer
                        .write_event(quick_xml::events::Event::Text(
                            quick_xml::events::BytesText::new(
                                changes.description.as_ref().unwrap(),
                            ),
                        ))
                        .map_err(|err| err.to_string())?;
                    consume_element(&mut reader, &name)?;
                    writer
                        .write_event(quick_xml::events::Event::End(
                            quick_xml::events::BytesEnd::new(name.as_str()),
                        ))
                        .map_err(|err| err.to_string())?;
                    replaced_description = true;
                } else {
                    writer
                        .write_event(quick_xml::events::Event::Start(e.clone()))
                        .map_err(|err| err.to_string())?;
                }
            }
            Ok(quick_xml::events::Event::End(ref e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name.ends_with("metadata") {
                    if in_metadata {
                        if changes.title.is_some() && !replaced_title {
                            let tag = format!("{}:title", prefix);
                            writer
                                .write_event(quick_xml::events::Event::Start(
                                    quick_xml::events::BytesStart::new(tag.as_str()),
                                ))
                                .map_err(|err| err.to_string())?;
                            writer
                                .write_event(quick_xml::events::Event::Text(
                                    quick_xml::events::BytesText::new(
                                        changes.title.as_ref().unwrap(),
                                    ),
                                ))
                                .map_err(|err| err.to_string())?;
                            writer
                                .write_event(quick_xml::events::Event::End(
                                    quick_xml::events::BytesEnd::new(tag.as_str()),
                                ))
                                .map_err(|err| err.to_string())?;
                        }
                        if changes
                            .author
                            .as_deref()
                            .is_some_and(|value| !value.is_empty())
                            && !replaced_creator
                        {
                            let tag = format!("{}:creator", prefix);
                            writer
                                .write_event(quick_xml::events::Event::Start(
                                    quick_xml::events::BytesStart::new(tag.as_str()),
                                ))
                                .map_err(|err| err.to_string())?;
                            writer
                                .write_event(quick_xml::events::Event::Text(
                                    quick_xml::events::BytesText::new(
                                        changes.author.as_ref().unwrap(),
                                    ),
                                ))
                                .map_err(|err| err.to_string())?;
                            writer
                                .write_event(quick_xml::events::Event::End(
                                    quick_xml::events::BytesEnd::new(tag.as_str()),
                                ))
                                .map_err(|err| err.to_string())?;
                        }
                        if changes
                            .isbn
                            .as_deref()
                            .is_some_and(|value| !value.is_empty())
                            && !replaced_identifier
                        {
                            let tag = format!("{}:identifier", prefix);
                            writer
                                .write_event(quick_xml::events::Event::Start(
                                    quick_xml::events::BytesStart::new(tag.as_str()),
                                ))
                                .map_err(|err| err.to_string())?;
                            writer
                                .write_event(quick_xml::events::Event::Text(
                                    quick_xml::events::BytesText::new(
                                        changes.isbn.as_ref().unwrap(),
                                    ),
                                ))
                                .map_err(|err| err.to_string())?;
                            writer
                                .write_event(quick_xml::events::Event::End(
                                    quick_xml::events::BytesEnd::new(tag.as_str()),
                                ))
                                .map_err(|err| err.to_string())?;
                        }
                        if changes.description.is_some() && !replaced_description {
                            let tag = format!("{}:description", prefix);
                            writer
                                .write_event(quick_xml::events::Event::Start(
                                    quick_xml::events::BytesStart::new(tag.as_str()),
                                ))
                                .map_err(|err| err.to_string())?;
                            writer
                                .write_event(quick_xml::events::Event::Text(
                                    quick_xml::events::BytesText::new(
                                        changes.description.as_ref().unwrap(),
                                    ),
                                ))
                                .map_err(|err| err.to_string())?;
                            writer
                                .write_event(quick_xml::events::Event::End(
                                    quick_xml::events::BytesEnd::new(tag.as_str()),
                                ))
                                .map_err(|err| err.to_string())?;
                        }
                    }
                    in_metadata = false;
                }
                writer
                    .write_event(quick_xml::events::Event::End(e.clone()))
                    .map_err(|err| err.to_string())?;
            }
            Ok(quick_xml::events::Event::Empty(ref e)) => {
                writer
                    .write_event(quick_xml::events::Event::Empty(e.clone()))
                    .map_err(|err| err.to_string())?;
            }
            Ok(quick_xml::events::Event::Text(e)) => {
                writer
                    .write_event(quick_xml::events::Event::Text(e.clone()))
                    .map_err(|err| err.to_string())?;
            }
            Ok(quick_xml::events::Event::CData(e)) => {
                writer
                    .write_event(quick_xml::events::Event::CData(e.clone()))
                    .map_err(|err| err.to_string())?;
            }
            Ok(quick_xml::events::Event::Comment(e)) => {
                writer
                    .write_event(quick_xml::events::Event::Comment(e.clone()))
                    .map_err(|err| err.to_string())?;
            }
            Ok(quick_xml::events::Event::Decl(e)) => {
                writer
                    .write_event(quick_xml::events::Event::Decl(e.clone()))
                    .map_err(|err| err.to_string())?;
            }
            Ok(quick_xml::events::Event::PI(e)) => {
                writer
                    .write_event(quick_xml::events::Event::PI(e.clone()))
                    .map_err(|err| err.to_string())?;
            }
            Ok(quick_xml::events::Event::DocType(e)) => {
                writer
                    .write_event(quick_xml::events::Event::DocType(e.clone()))
                    .map_err(|err| err.to_string())?;
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(err) => return Err(err.to_string()),
        }
        buf.clear();
    }

    let result = writer.into_inner().into_inner();
    String::from_utf8(result).map_err(|err| err.to_string())
}

fn consume_element(reader: &mut quick_xml::Reader<&[u8]>, name: &str) -> Result<(), String> {
    let mut buf = Vec::new();
    let target = name.as_bytes();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::End(e)) => {
                if e.name().as_ref() == target {
                    break;
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(err) => return Err(err.to_string()),
            _ => {}
        }
        buf.clear();
    }
    Ok(())
}

fn write_opf_value<W: Write>(
    writer: &mut quick_xml::Writer<W>,
    element: quick_xml::events::BytesStart<'_>,
    name: &str,
    value: &str,
) -> Result<(), String> {
    use quick_xml::events::{BytesEnd, BytesText, Event};
    writer
        .write_event(Event::Start(element))
        .map_err(|err| err.to_string())?;
    writer
        .write_event(Event::Text(BytesText::new(value)))
        .map_err(|err| err.to_string())?;
    writer
        .write_event(Event::End(BytesEnd::new(name)))
        .map_err(|err| err.to_string())
}

#[tauri::command]
fn get_library_health(app: tauri::AppHandle) -> Result<LibraryHealth, String> {
    let conn = open_db(&app)?;
    let total: i64 = conn
        .query_row(
            "SELECT COUNT(DISTINCT item_id) FROM files WHERE status = 'active'",
            params![],
            |row| row.get(0),
        )
        .map_err(|err| err.to_string())?;
    let missing_isbn: i64 = conn
    .query_row(
      "SELECT COUNT(*) FROM (
         SELECT DISTINCT item_id FROM files WHERE status = 'active'
       ) active_items
       WHERE item_id NOT IN (
         SELECT item_id FROM identifiers WHERE type IN ('ISBN10','ISBN13','OTHER','isbn10','isbn13','other')
       )",
      params![],
      |row| row.get(0),
    )
    .map_err(|err| err.to_string())?;
    let duplicates: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM (
         SELECT sha256 FROM files
         WHERE sha256 IS NOT NULL AND status = 'active'
         GROUP BY sha256
         HAVING COUNT(*) > 1
       )",
            params![],
            |row| row.get(0),
        )
        .map_err(|err| err.to_string())?;
    let complete: i64 = conn
    .query_row(
      "SELECT COUNT(*) FROM items
       WHERE id IN (SELECT DISTINCT item_id FROM files WHERE status = 'active')
       AND title IS NOT NULL
       AND TRIM(title) != ''
       AND id IN (SELECT item_id FROM item_authors)
       AND id IN (SELECT item_id FROM identifiers WHERE type IN ('ISBN10','ISBN13','OTHER','isbn10','isbn13','other'))
       AND id IN (SELECT item_id FROM covers WHERE source != 'generated')",
      params![],
      |row| row.get(0),
    )
    .map_err(|err| err.to_string())?;
    let missing_cover: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM (
         SELECT DISTINCT item_id FROM files WHERE status = 'active'
       ) active_items
       WHERE item_id NOT IN (SELECT item_id FROM covers WHERE source != 'generated')",
            params![],
            |row| row.get(0),
        )
        .map_err(|err| err.to_string())?;
    Ok(LibraryHealth {
        total,
        missing_isbn,
        duplicates,
        complete,
        missing_cover,
    })
}

/// Clean up a title for search - remove file extensions, special characters, etc.
fn clean_search_title(title: &str) -> String {
    let mut cleaned = title.to_string();

    // Remove common file extensions
    for ext in &[".epub", ".pdf", ".mobi", ".azw", ".azw3", ".fb2", ".djvu"] {
        if cleaned.to_lowercase().ends_with(ext) {
            cleaned = cleaned[..cleaned.len() - ext.len()].to_string();
        }
    }

    // Remove content in brackets that looks like metadata (e.g., "[calibre]", "(z-lib)")
    let bracket_re = Regex::new(
        r"\s*[\[\(][^\]\)]*(?:calibre|z-lib|epub|pdf|lib\.org|libgen|www\.|http)[^\]\)]*[\]\)]",
    )
    .unwrap();
    cleaned = bracket_re.replace_all(&cleaned, "").to_string();

    // Remove trailing numbers that might be edition numbers in parentheses
    let edition_re = Regex::new(r"\s*\(\d+\)\s*$").unwrap();
    cleaned = edition_re.replace_all(&cleaned, "").to_string();

    // Replace underscores and multiple spaces with single space
    cleaned = cleaned.replace('_', " ");
    let multi_space_re = Regex::new(r"\s+").unwrap();
    cleaned = multi_space_re.replace_all(&cleaned, " ").to_string();

    // Remove leading/trailing whitespace and special characters
    cleaned = cleaned
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric() && c != ' ')
        .to_string();

    cleaned
}

/// Clean up author name for search
fn clean_search_author(author: &str) -> Option<String> {
    let cleaned = author.trim();

    // Skip if it looks like garbage (too short, or mostly non-alphabetic)
    if cleaned.len() < 2 {
        return None;
    }

    let alpha_count = cleaned.chars().filter(|c| c.is_alphabetic()).count();
    if alpha_count < cleaned.len() / 2 {
        return None;
    }

    // Skip common garbage patterns
    let lower = cleaned.to_lowercase();
    if lower.contains("unknown") || lower.contains("various") || lower == "author" {
        return None;
    }

    Some(cleaned.to_string())
}

#[tauri::command]
async fn get_fix_candidates(
    app: tauri::AppHandle,
    item_id: String,
) -> Result<Vec<EnrichmentCandidate>, String> {
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || get_fix_candidates_sync(app_handle, item_id))
        .await
        .map_err(|err| err.to_string())?
}

fn get_fix_candidates_sync(
    app: tauri::AppHandle,
    item_id: String,
) -> Result<Vec<EnrichmentCandidate>, String> {
    let conn = open_db(&app)?;
    let metadata_settings = read_metadata_lookup_settings(&conn);
    let enabled_sources = enabled_metadata_source_ids(&metadata_settings);
    let is_source_enabled = |source_id: &str| enabled_sources.iter().any(|id| id == source_id);
    let isfdb_sources: Vec<&MetadataSourceSetting> = metadata_settings
        .sources
        .iter()
        .filter(|source| source.enabled && is_isfdb_source(source))
        .collect();
    let (title, language): (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT title, language FROM items WHERE id = ?1",
            params![item_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map(|value| value.unwrap_or((None, None)))
        .map_err(|err| err.to_string())?;

    let authors: Vec<String> = conn
    .prepare("SELECT authors.name FROM item_authors JOIN authors ON authors.id = item_authors.author_id WHERE item_authors.item_id = ?1")
    .map_err(|err| err.to_string())?
    .query_map(params![item_id], |row| row.get(0))
    .map_err(|err| err.to_string())?
    .collect::<Result<Vec<String>, _>>()
    .map_err(|err| err.to_string())?;

    let isbn: Option<String> = conn
    .query_row(
      "SELECT value FROM identifiers WHERE item_id = ?1 AND type IN ('ISBN13','ISBN10','isbn13','isbn10') ORDER BY type = 'ISBN13' DESC LIMIT 1",
      params![item_id],
      |row| row.get(0),
    )
    .optional()
    .map_err(|err| err.to_string())?;

    let mut candidates: Vec<EnrichmentCandidate> = vec![];

    // Strategy 1: Search by ISBN if available
    if let Some(isbn) = isbn {
        candidates.extend(collect_isbn_candidates_parallel(
            &isbn,
            language.as_deref(),
            is_source_enabled("open-library"),
            is_source_enabled("apple-books"),
            is_source_enabled("google-books"),
            is_source_enabled("openbd"),
            is_source_enabled("internet-archive"),
            &isfdb_sources,
        ));
    }

    // Strategy 2: Search by title (and optionally author)
    if candidates.is_empty() {
        if let Some(title) = &title {
            let clean_title = clean_search_title(title);
            if !clean_title.is_empty() {
                let clean_author = authors.first().and_then(|a| clean_search_author(a));

                // First try: search with title + author
                if clean_author.is_some() {
                    candidates.extend(collect_title_candidates_parallel(
                        &clean_title,
                        clean_author.as_deref(),
                        language.as_deref(),
                        is_source_enabled("open-library"),
                        is_source_enabled("apple-books"),
                        is_source_enabled("google-books"),
                        is_source_enabled("internet-archive"),
                        &isfdb_sources,
                    ));
                }

                // Fallback: if no results with author, try title only
                if candidates.is_empty() {
                    candidates.extend(collect_title_candidates_parallel(
                        &clean_title,
                        None,
                        language.as_deref(),
                        is_source_enabled("open-library"),
                        is_source_enabled("apple-books"),
                        is_source_enabled("google-books"),
                        is_source_enabled("internet-archive"),
                        &isfdb_sources,
                    ));
                }

                candidates = score_candidates(candidates, &clean_title, clean_author.as_deref());
            }
        }
    }

    Ok(candidates)
}

#[tauri::command]
async fn search_candidates(
    app: tauri::AppHandle,
    query: String,
    item_id: Option<String>,
) -> Result<Vec<EnrichmentCandidate>, String> {
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || search_candidates_sync(app_handle, query, item_id))
        .await
        .map_err(|err| err.to_string())?
}

fn search_candidates_sync(
    app: tauri::AppHandle,
    query: String,
    item_id: Option<String>,
) -> Result<Vec<EnrichmentCandidate>, String> {
    let conn = open_db(&app)?;
    let metadata_settings = read_metadata_lookup_settings(&conn);
    let enabled_sources = enabled_metadata_source_ids(&metadata_settings);
    let is_source_enabled = |source_id: &str| enabled_sources.iter().any(|id| id == source_id);
    let isfdb_sources: Vec<&MetadataSourceSetting> = metadata_settings
        .sources
        .iter()
        .filter(|source| source.enabled && is_isfdb_source(source))
        .collect();
    let item_language = item_id
        .as_deref()
        .and_then(|id| get_item_language(&app, id).ok().flatten());
    let item_primary_author = item_id
        .as_deref()
        .and_then(|id| get_item_primary_author(&app, id).ok().flatten())
        .and_then(|author| clean_search_author(&author));
    let trimmed = query.trim();
    if trimmed.is_empty() {
        if let Some(item_id) = item_id {
            return get_fix_candidates_sync(app, item_id);
        }
        return Ok(vec![]);
    }

    // First check if it's an ISBN
    if let Some(isbn) = normalize_isbn(trimmed) {
        let candidates = collect_isbn_candidates_parallel(
            &isbn,
            item_language.as_deref(),
            is_source_enabled("open-library"),
            is_source_enabled("apple-books"),
            is_source_enabled("google-books"),
            is_source_enabled("openbd"),
            is_source_enabled("internet-archive"),
            &isfdb_sources,
        );
        return Ok(limit_candidates_with_source_coverage(
            candidates,
            MAX_METADATA_CANDIDATES,
        ));
    }

    // Clean up the query
    let cleaned_query = clean_search_title(trimmed);
    let (title, parsed_author) = parse_search_query(&cleaned_query);
    let effective_author = parsed_author.clone().or(item_primary_author);

    let mut candidates = collect_title_candidates_parallel(
        &title,
        effective_author.as_deref(),
        item_language.as_deref(),
        is_source_enabled("open-library"),
        is_source_enabled("apple-books"),
        is_source_enabled("google-books"),
        is_source_enabled("internet-archive"),
        &isfdb_sources,
    );

    // If no results and we used an author, try without author
    if candidates.is_empty() && effective_author.is_some() {
        candidates.extend(collect_title_candidates_parallel(
            &title,
            None,
            item_language.as_deref(),
            is_source_enabled("open-library"),
            is_source_enabled("apple-books"),
            is_source_enabled("google-books"),
            is_source_enabled("internet-archive"),
            &isfdb_sources,
        ));
    }

    candidates = score_candidates(candidates, &title, effective_author.as_deref());
    Ok(limit_candidates_with_source_coverage(
        candidates,
        MAX_METADATA_CANDIDATES,
    ))
}

fn get_item_language(app: &tauri::AppHandle, item_id: &str) -> Result<Option<String>, String> {
    let conn = open_db(app)?;
    conn.query_row(
        "SELECT language FROM items WHERE id = ?1",
        params![item_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(|err| err.to_string())
}

fn get_item_primary_author(app: &tauri::AppHandle, item_id: &str) -> Result<Option<String>, String> {
    let conn = open_db(app)?;
    conn.query_row(
        "SELECT authors.name \
         FROM item_authors \
         JOIN authors ON authors.id = item_authors.author_id \
         WHERE item_authors.item_id = ?1 \
         ORDER BY item_authors.id ASC \
         LIMIT 1",
        params![item_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(|err| err.to_string())
}

fn collect_isbn_candidates_parallel(
    isbn: &str,
    language: Option<&str>,
    use_open_library: bool,
    use_apple_books: bool,
    use_google_books: bool,
    use_openbd: bool,
    use_internet_archive: bool,
    isfdb_sources: &[&MetadataSourceSetting],
) -> Vec<EnrichmentCandidate> {
    let isbn_owned = isbn.to_string();
    let language_owned = language.map(|value| value.to_string());
    let isfdb_endpoints: Vec<Option<String>> = isfdb_sources
        .iter()
        .map(|source| source.endpoint.clone())
        .collect();

    std::thread::scope(|scope| {
        let mut handles = Vec::new();

        if use_open_library {
            let isbn_value = isbn_owned.clone();
            handles.push(scope.spawn(move || {
                let mut values = fetch_openlibrary_isbn(&isbn_value);
                if values.is_empty() {
                    values.extend(fetch_bol_isbn(&isbn_value));
                }
                values
            }));
        }

        if use_apple_books {
            let isbn_value = isbn_owned.clone();
            let language_value = language_owned.clone();
            handles.push(scope.spawn(move || {
                fetch_apple_books_isbn(&isbn_value, language_value.as_deref())
            }));
        }

        if use_google_books {
            let isbn_value = isbn_owned.clone();
            handles.push(scope.spawn(move || fetch_google_isbn(&isbn_value)));
        }

        if use_openbd {
            let isbn_value = isbn_owned.clone();
            handles.push(scope.spawn(move || fetch_openbd_isbn(&isbn_value)));
        }

        if use_internet_archive {
            let isbn_value = isbn_owned.clone();
            handles.push(scope.spawn(move || fetch_archive_isbn(&isbn_value)));
        }

        for endpoint in isfdb_endpoints {
            let isbn_value = isbn_owned.clone();
            handles.push(scope.spawn(move || fetch_isfdb_isbn(&isbn_value, endpoint.as_deref())));
        }

        let mut collected = Vec::new();
        for handle in handles {
            if let Ok(mut values) = handle.join() {
                collected.append(&mut values);
            }
        }
        collected
    })
}

fn collect_title_candidates_parallel(
    title: &str,
    author: Option<&str>,
    language: Option<&str>,
    use_open_library: bool,
    use_apple_books: bool,
    use_google_books: bool,
    use_internet_archive: bool,
    isfdb_sources: &[&MetadataSourceSetting],
) -> Vec<EnrichmentCandidate> {
    let title_owned = title.to_string();
    let author_owned = author.map(|value| value.to_string());
    let language_owned = language.map(|value| value.to_string());
    let isfdb_endpoints: Vec<Option<String>> = isfdb_sources
        .iter()
        .map(|source| source.endpoint.clone())
        .collect();

    std::thread::scope(|scope| {
        let mut handles = Vec::new();

        if use_open_library {
            let title_value = title_owned.clone();
            let author_value = author_owned.clone();
            handles.push(scope.spawn(move || {
                fetch_openlibrary_search(&title_value, author_value.as_deref())
            }));
        }

        if use_apple_books {
            let title_value = title_owned.clone();
            let author_value = author_owned.clone();
            let language_value = language_owned.clone();
            handles.push(scope.spawn(move || {
                fetch_apple_books_search(
                    &title_value,
                    author_value.as_deref(),
                    language_value.as_deref(),
                )
            }));
        }

        if use_google_books {
            let title_value = title_owned.clone();
            let author_value = author_owned.clone();
            handles.push(scope.spawn(move || {
                fetch_google_search(&title_value, author_value.as_deref())
            }));
        }

        if use_internet_archive {
            let title_value = title_owned.clone();
            let author_value = author_owned.clone();
            handles.push(scope.spawn(move || {
                fetch_archive_search(&title_value, author_value.as_deref())
            }));
        }

        for endpoint in isfdb_endpoints {
            let title_value = title_owned.clone();
            let author_value = author_owned.clone();
            handles.push(scope.spawn(move || {
                fetch_isfdb_search(&title_value, author_value.as_deref(), endpoint.as_deref())
            }));
        }

        let mut collected = Vec::new();
        for handle in handles {
            if let Ok(mut values) = handle.join() {
                collected.append(&mut values);
            }
        }
        collected
    })
}

// OperationProgress and OperationProgress are replaced by OperationProgress
// defined earlier in the file for consistency across all operations.

#[tauri::command]
fn enrich_all(app: tauri::AppHandle, item_ids: Option<Vec<String>>) -> Result<(), String> {
    // Reset cancellation flag
    ENRICH_CANCELLED.store(false, Ordering::SeqCst);
    let target_item_ids = item_ids.clone();
    // Spawn the enrichment in a background thread so UI stays responsive
    std::thread::spawn(move || {
        if let Err(error) = enrich_all_sync(&app, target_item_ids) {
            log::error!("enrichment failed: {}", error);
            let _ = app.emit("enrich-error", error);
        }
    });
    Ok(())
}

#[tauri::command]
fn cancel_enrich() -> Result<(), String> {
    log::info!("Cancelling enrich operation");
    ENRICH_CANCELLED.store(true, Ordering::SeqCst);
    Ok(())
}

// EnrichStats is replaced by OperationStats for consistency

fn enrich_all_sync(
    app: &tauri::AppHandle,
    item_ids: Option<Vec<String>>,
) -> Result<OperationStats, String> {
    use tauri::Emitter;

    let conn = open_db(app)?;
    let metadata_settings = read_metadata_lookup_settings(&conn);
    let enabled_sources = enabled_metadata_source_ids(&metadata_settings);
    let is_source_enabled = |source_id: &str| enabled_sources.iter().any(|id| id == source_id);
    let isfdb_sources: Vec<&MetadataSourceSetting> = metadata_settings
        .sources
        .iter()
        .filter(|source| source.enabled && is_isfdb_source(source))
        .collect();
    let now = chrono::Utc::now().timestamp_millis();

    // Find all items that need enrichment:
    // - No "real" cover (only generated text covers or no cover at all)
    // - OR missing published_year
    // - OR no authors
    let mut stmt = conn
    .prepare(
      "SELECT DISTINCT items.id, items.title, \
       GROUP_CONCAT(DISTINCT authors.name) as authors, \
       items.language, \
       (SELECT value FROM identifiers WHERE item_id = items.id AND type IN ('ISBN13', 'ISBN10') LIMIT 1) as isbn, \
       (SELECT COUNT(*) FROM covers WHERE item_id = items.id AND source != 'generated') as real_cover_count, \
       (SELECT COUNT(*) FROM item_authors WHERE item_id = items.id) as author_count \
       FROM items \
       LEFT JOIN item_authors ON item_authors.item_id = items.id \
       LEFT JOIN authors ON authors.id = item_authors.author_id \
       LEFT JOIN files ON files.item_id = items.id AND files.status = 'active' \
       WHERE files.id IS NOT NULL \
       GROUP BY items.id \
       HAVING real_cover_count = 0 OR author_count = 0 OR items.published_year IS NULL"
    )
    .map_err(|err| err.to_string())?;

    let mut items: Vec<(
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = stmt
        .query_map(params![], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })
        .map_err(|err| err.to_string())?
        .filter_map(|r| r.ok())
        .collect();

    if let Some(target_ids) = item_ids {
        let allowed: std::collections::HashSet<String> = target_ids.into_iter().collect();
        items.retain(|(item_id, _, _, _, _)| allowed.contains(item_id));
    }

    let total = items.len();
    let mut stats = OperationStats {
        total,
        processed: 0,
        skipped: 0,
        errors: 0,
    };

    log::info!("Starting batch enrichment for {} items", total);

    for (idx, (item_id, title, authors, isbn, language)) in items.into_iter().enumerate() {
        // Check for cancellation
        if ENRICH_CANCELLED.load(Ordering::SeqCst) {
            log::info!("Enrich operation cancelled at item {}/{}", idx + 1, total);
            let _ = app.emit("enrich-cancelled", stats.clone());
            return Ok(stats);
        }

        // Emit progress: searching
        let _ = app.emit(
            "enrich-progress",
            OperationProgress {
                item_id: item_id.clone(),
                status: "processing".to_string(),
                message: Some("Searching...".to_string()),
                current: idx + 1,
                total,
            },
        );

        // Try to find candidates
        let mut candidates: Vec<EnrichmentCandidate> = vec![];

        // First try ISBN if available
        if let Some(ref isbn_val) = isbn {
            if is_source_enabled("open-library") {
                candidates.extend(fetch_openlibrary_isbn(isbn_val));
                if candidates.is_empty() {
                    candidates.extend(fetch_bol_isbn(isbn_val));
                }
            }
            if is_source_enabled("apple-books") {
                candidates.extend(fetch_apple_books_isbn(isbn_val, language.as_deref()));
            }
            if is_source_enabled("google-books") && candidates.is_empty() {
                candidates.extend(fetch_google_isbn(isbn_val));
            }
            if is_source_enabled("openbd") {
                candidates.extend(fetch_openbd_isbn(isbn_val));
            }
            if is_source_enabled("internet-archive") {
                candidates.extend(fetch_archive_isbn(isbn_val));
            }
            for source in &isfdb_sources {
                candidates.extend(fetch_isfdb_isbn(isbn_val, source.endpoint.as_deref()));
            }
        }

        // If no ISBN results, try title search
        if candidates.is_empty() {
            if let Some(ref title_val) = title {
                let author = authors.as_ref().and_then(|a| a.split(',').next());
                if is_source_enabled("open-library") {
                    candidates.extend(fetch_openlibrary_search(title_val, author));
                }
                if is_source_enabled("apple-books") {
                    candidates.extend(fetch_apple_books_search(
                        title_val,
                        author,
                        language.as_deref(),
                    ));
                }
                if is_source_enabled("google-books") && candidates.is_empty() {
                    candidates.extend(fetch_google_search(title_val, author));
                }
                if is_source_enabled("internet-archive") {
                    candidates.extend(fetch_archive_search(title_val, author));
                }
                for source in &isfdb_sources {
                    candidates.extend(fetch_isfdb_search(
                        title_val,
                        author,
                        source.endpoint.as_deref(),
                    ));
                }
            }
        }

        // Score and sort candidates - prefer those with covers
        candidates.sort_by(|a, b| {
            // Prefer candidates with cover URLs
            let a_has_cover = a.cover_url.is_some() as i32;
            let b_has_cover = b.cover_url.is_some() as i32;
            if a_has_cover != b_has_cover {
                return b_has_cover.cmp(&a_has_cover);
            }
            // Then by confidence
            b.confidence
                .partial_cmp(&a.confidence)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // Take the best candidate
        let best = candidates.into_iter().next();

        match best {
            Some(candidate) => {
                // Emit progress: applying
                let _ = app.emit(
                    "enrich-progress",
                    OperationProgress {
                        item_id: item_id.clone(),
                        status: "processing".to_string(),
                        message: candidate.title.clone(),
                        current: idx + 1,
                        total,
                    },
                );

                // Apply the candidate
                match apply_enrichment_for_batch(app, &conn, &item_id, &candidate, now) {
                    Ok(()) => {
                        stats.processed += 1;
                        let _ = app.emit(
                            "enrich-progress",
                            OperationProgress {
                                item_id: item_id.clone(),
                                status: "done".to_string(),
                                message: candidate.title,
                                current: idx + 1,
                                total,
                            },
                        );
                    }
                    Err(err) => {
                        stats.errors += 1;
                        log::warn!("Failed to apply enrichment for {}: {}", item_id, err);
                        let _ = app.emit(
                            "enrich-progress",
                            OperationProgress {
                                item_id: item_id.clone(),
                                status: "error".to_string(),
                                message: Some(err),
                                current: idx + 1,
                                total,
                            },
                        );
                    }
                }
            }
            None => {
                stats.skipped += 1;
                let _ = app.emit(
                    "enrich-progress",
                    OperationProgress {
                        item_id: item_id.clone(),
                        status: "skipped".to_string(),
                        message: Some("No matches found".to_string()),
                        current: idx + 1,
                        total,
                    },
                );
            }
        }

        // Small delay to avoid rate limiting
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    log::info!("Batch enrichment complete: {:?}", stats);
    let _ = app.emit("enrich-complete", stats.clone());
    Ok(stats)
}

fn apply_enrichment_for_batch(
    app: &tauri::AppHandle,
    conn: &Connection,
    item_id: &str,
    candidate: &EnrichmentCandidate,
    now: i64,
) -> Result<(), String> {
    apply_enrichment_candidate(app, conn, item_id, candidate, now)?;
    let base_changes = epub_changes_from_candidate(candidate, false);
    let _ = queue_epub_changes_for_item(conn, item_id, &base_changes, now);

    // Try to fetch cover
    let cover_url = resolve_candidate_cover_url(candidate);
    let mut cover_fetched = false;
    let mut cover_updated = false;
    if let Some(url) = cover_url.as_deref() {
        cover_fetched = fetch_cover_from_url(app, conn, item_id, url, now).unwrap_or(false);
        cover_updated = cover_fetched;
    }
    if !cover_fetched {
        cover_updated = fetch_cover_fallback(app, conn, item_id, now).unwrap_or(false);
    }
    if cover_updated {
        let changes_with_cover = epub_changes_from_candidate(candidate, true);
        let _ = queue_epub_changes_for_item(conn, item_id, &changes_with_cover, now);
    }

    conn.execute(
    "UPDATE issues SET resolved_at = ?1 WHERE item_id = ?2 AND type = 'missing_metadata' AND resolved_at IS NULL",
    params![now, item_id],
  )
  .map_err(|err| err.to_string())?;

    Ok(())
}

/// Progress payload for single-item metadata apply
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ApplyMetadataProgress {
    item_id: String,
    step: String,
    message: String,
    current: usize,
    total: usize,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemMetadata {
    title: Option<String>,
    authors: Vec<String>,
    published_year: Option<i64>,
    language: Option<String>,
    isbn: Option<String>,
    series: Option<String>,
    series_index: Option<f64>,
    description: Option<String>,
    #[serde(default)]
    genres: Vec<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueuedItemMetadataChange {
    item_id: String,
    metadata: ItemMetadata,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueuedItemTagChange {
    item_id: String,
    tag_id: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueuedFixCandidateChange {
    item_id: String,
    candidate: EnrichmentCandidate,
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct BatchMetadataUpdatePayload {
    item_ids: Vec<String>,
    request_id: Option<String>,
    #[serde(default)]
    authors: Option<Vec<String>>,
    #[serde(default)]
    genres: Option<Vec<String>>,
    #[serde(default)]
    author_mode: Option<String>,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    clear_language: bool,
    #[serde(default)]
    series: Option<String>,
    #[serde(default)]
    clear_series: bool,
    #[serde(default)]
    series_index: Option<f64>,
    #[serde(default)]
    clear_series_index: bool,
    #[serde(default)]
    published_year: Option<i64>,
    #[serde(default)]
    clear_published_year: bool,
    #[serde(default)]
    tag_ids: Option<Vec<String>>,
    #[serde(default)]
    tag_mode: Option<String>,
    #[serde(default)]
    clear_tags: bool,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct BatchMetadataUpdateResult {
    books: Vec<BatchBookResult>,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct BatchBookResult {
    item_id: String,
    catalog: &'static str,
    epub_ids: Vec<String>,
    error: Option<String>,
}

fn get_item_reference_file(conn: &Connection, item_id: &str) -> Result<(String, String), String> {
    let record: Option<(String, String)> = conn
        .query_row(
            "SELECT id, path FROM files \
             WHERE item_id = ?1 \
             ORDER BY (status = 'active') DESC, created_at ASC, id ASC \
             LIMIT 1",
            params![item_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|err| err.to_string())?;
    record.ok_or_else(|| "No file record found for item.".to_string())
}

fn queue_pending_change(
    conn: &Connection,
    file_id: &str,
    change_type: &str,
    from_path: Option<&str>,
    to_path: Option<&str>,
    changes_json: Option<&str>,
    now: i64,
    replace_existing: bool,
) -> Result<String, String> {
    if replace_existing {
        conn.execute(
            "DELETE FROM pending_changes WHERE file_id = ?1 AND type = ?2 AND status = 'pending'",
            params![file_id, change_type],
        )
        .map_err(|err| err.to_string())?;
    }
    let id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO pending_changes (id, file_id, type, from_path, to_path, changes_json, status, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7)",
        params![id, file_id, change_type, from_path, to_path, changes_json, now],
    )
    .map_err(|err| err.to_string())?;
    Ok(id)
}

fn queue_tag_review_change(
    conn: &Connection,
    item_id: &str,
    tag_id: &str,
    add: bool,
    now: i64,
) -> Result<(), String> {
    let (file_id, from_path) = get_item_reference_file(conn, item_id)?;
    let payload = QueuedItemTagChange {
        item_id: item_id.to_string(),
        tag_id: tag_id.to_string(),
    };
    let changes_json = serde_json::to_string(&payload).map_err(|err| err.to_string())?;
    let change_type = if add { "item_tag_add" } else { "item_tag_remove" };
    conn.execute(
        "DELETE FROM pending_changes \
         WHERE file_id = ?1 AND type = ?2 AND status = 'pending' AND changes_json = ?3",
        params![&file_id, change_type, &changes_json],
    )
    .map_err(|err| err.to_string())?;
    queue_pending_change(
        conn,
        &file_id,
        change_type,
        Some(&from_path),
        None,
        Some(&changes_json),
        now,
        false,
    )?;
    Ok(())
}

#[tauri::command]
async fn apply_fix_candidate(
    app: tauri::AppHandle,
    item_id: String,
    candidate: EnrichmentCandidate,
) -> Result<(), String> {
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || apply_fix_candidate_sync(app_handle, item_id, candidate))
    .await
    .map_err(|err| err.to_string())?
}

fn apply_fix_candidate_sync(
    app: tauri::AppHandle,
    item_id: String,
    candidate: EnrichmentCandidate,
) -> Result<(), String> {
    use tauri::Emitter;

    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    log::info!(
        "applying fix candidate for item {}: {:?}",
        item_id,
        candidate.title
    );

    // Step 1: Update metadata
    let _ = app.emit(
        "apply-metadata-progress",
        ApplyMetadataProgress {
            item_id: item_id.clone(),
            step: "metadata".to_string(),
            message: "Updating metadata...".to_string(),
            current: 1,
            total: 4,
        },
    );
    apply_enrichment_candidate(&app, &conn, &item_id, &candidate, now)?;

    // Step 2: Queue file changes
    let _ = app.emit(
        "apply-metadata-progress",
        ApplyMetadataProgress {
            item_id: item_id.clone(),
            step: "queue".to_string(),
            message: "Queueing file changes...".to_string(),
            current: 2,
            total: 4,
        },
    );
    let queued = queue_epub_changes(&conn, &item_id, &candidate, now)?;
    log::info!("queued epub changes: {} for item {}", queued, item_id);
    conn.execute(
    "UPDATE issues SET resolved_at = ?1 WHERE item_id = ?2 AND type = 'missing_metadata' AND resolved_at IS NULL",
    params![now, item_id],
  )
  .map_err(|err| err.to_string())?;

    // Step 3: Fetch cover
    let _ = app.emit(
        "apply-metadata-progress",
        ApplyMetadataProgress {
            item_id: item_id.clone(),
            step: "cover".to_string(),
            message: "Fetching cover...".to_string(),
            current: 3,
            total: 4,
        },
    );
    let mut cover_fetched = false;
    let mut cover_updated = false;
    let resolved_cover_url = resolve_candidate_cover_url(&candidate);
    let candidate_had_cover_url = resolved_cover_url.is_some();
    if let Some(url) = resolved_cover_url.as_deref() {
        cover_fetched = fetch_cover_from_url(&app, &conn, &item_id, url, now)?;
        cover_updated = cover_fetched;
    }

    // Step 4: Fallback cover if needed
    if !cover_fetched {
        let _ = app.emit(
            "apply-metadata-progress",
            ApplyMetadataProgress {
                item_id: item_id.clone(),
                step: "cover-fallback".to_string(),
                message: "Trying alternative cover sources...".to_string(),
                current: 4,
                total: 4,
            },
        );
        log::info!("trying cover fallback for item {}", item_id);
        cover_updated = fetch_cover_fallback_with_mode(
            &app,
            &conn,
            &item_id,
            now,
            candidate_had_cover_url,
        )
        .unwrap_or(false);
    }

    if cover_updated {
        let changes_with_cover = epub_changes_from_candidate(&candidate, true);
        let queued_with_cover = queue_epub_changes_for_item(&conn, &item_id, &changes_with_cover, now)?;
        log::info!(
            "queued epub changes with cover for {} files after candidate apply for {}",
            queued_with_cover,
            item_id
        );
    }

    // Done
    let _ = app.emit(
        "apply-metadata-progress",
        ApplyMetadataProgress {
            item_id: item_id.clone(),
            step: "done".to_string(),
            message: "Complete".to_string(),
            current: 4,
            total: 4,
        },
    );

    log::info!("fix candidate applied for item {}", item_id);
    Ok(())
}

#[tauri::command]
async fn save_item_metadata(
    app: tauri::AppHandle,
    item_id: String,
    metadata: ItemMetadata,
) -> Result<(), String> {
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        save_item_metadata_sync(app_handle, item_id, metadata).map(|_| ())
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
async fn apply_batch_metadata_update(
    app: tauri::AppHandle,
    payload: BatchMetadataUpdatePayload,
) -> Result<BatchMetadataUpdateResult, String> {
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        save_batch_metadata(&mut open_db(&app_handle)?, payload)
    })
    .await
    .map_err(|err| err.to_string())?
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct BatchEpubResult {
    id: String,
    status: String,
    error: Option<String>,
}

#[tauri::command]
async fn write_batch_epubs(
    app: tauri::AppHandle,
    ids: Vec<String>,
) -> Result<Vec<BatchEpubResult>, String> {
    tauri::async_runtime::spawn_blocking(move || write_batch_epubs_from_conn(&open_db(&app)?, ids))
        .await
        .map_err(|err| err.to_string())?
}

fn write_batch_epubs_from_conn(
    conn: &Connection,
    ids: Vec<String>,
) -> Result<Vec<BatchEpubResult>, String> {
    let _execution = CHANGE_EXECUTION.lock().map_err(|err| err.to_string())?;
    let now = chrono::Utc::now().timestamp_millis();
    let mut seen = std::collections::HashSet::new();
    let mut results = Vec::new();
    for id in ids {
        if !seen.insert(id.clone()) {
            continue;
        }
        let change = conn
            .query_row(
                "SELECT file_id, from_path, changes_json, status, created_at, applied_at, error
             FROM pending_changes WHERE id = ?1 AND type = 'epub_meta'",
                params![id],
                |row| {
                    Ok(PendingChange {
                        id: id.clone(),
                        file_id: row.get(0)?,
                        change_type: "epub_meta".to_string(),
                        from_path: row.get(1)?,
                        to_path: None,
                        changes_json: row.get(2)?,
                        status: row.get(3)?,
                        created_at: row.get(4)?,
                        applied_at: row.get(5)?,
                        error: row.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(|err| err.to_string())?;
        let (status, error) = match change {
            Some(change) if matches!(change.status.as_str(), "pending" | "error") => {
                let error = apply_epub_change(conn, &change, now).err();
                let status = if error.is_some() { "error" } else { "applied" };
                conn.execute(
                    "UPDATE pending_changes SET status = ?2, error = ?3, applied_at = ?4 WHERE id = ?1",
                    params![id, status, error, error.is_none().then_some(now)],
                ).map_err(|err| err.to_string())?;
                (status.to_string(), error)
            }
            Some(change) => (change.status, change.error),
            None => (
                "missing".to_string(),
                Some("This EPUB update was removed or superseded in Changes.".to_string()),
            ),
        };
        results.push(BatchEpubResult { id, status, error });
    }
    Ok(results)
}

fn save_item_metadata_sync(
    app: tauri::AppHandle,
    item_id: String,
    metadata: ItemMetadata,
) -> Result<i64, String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let description = normalize_optional_description(metadata.description.clone());
    log::info!(
        "saving manual metadata for item {}: {:?}",
        item_id,
        metadata.title
    );

    // Update items table
    conn.execute(
    "UPDATE items SET title = ?1, published_year = ?2, language = ?3, series = ?4, series_index = ?5, description = ?6, updated_at = ?7 WHERE id = ?8",
    params![
      metadata.title,
      metadata.published_year,
      metadata.language,
      metadata.series,
      metadata.series_index,
      description,
      now,
      item_id
    ],
  )
  .map_err(|err| err.to_string())?;

    // Register user-edited fields in item_field_sources
    if metadata.title.is_some() {
        insert_field_source_with_source(&conn, &item_id, "title", "user", 1.0, now)?;
    }
    if metadata.published_year.is_some() {
        insert_field_source_with_source(&conn, &item_id, "published_year", "user", 1.0, now)?;
    }
    if metadata.language.is_some() {
        insert_field_source_with_source(&conn, &item_id, "language", "user", 1.0, now)?;
    }
    if metadata.series.is_some() {
        insert_field_source_with_source(&conn, &item_id, "series", "user", 1.0, now)?;
    }
    if metadata.series_index.is_some() {
        insert_field_source_with_source(&conn, &item_id, "series_index", "user", 1.0, now)?;
    }
    if description.is_some() {
        insert_field_source_with_source(&conn, &item_id, "description", "user", 1.0, now)?;
    }
    replace_item_genres(&conn, &item_id, &metadata.genres, "user", 1.0, now)?;
    insert_field_source_with_source(&conn, &item_id, "genres", "user", 1.0, now)?;

    // Update authors
    if !metadata.authors.is_empty() {
        conn.execute(
            "DELETE FROM item_authors WHERE item_id = ?1",
            params![item_id],
        )
        .map_err(|err| err.to_string())?;

        for author in &metadata.authors {
            let author_id = get_or_create_author(&conn, author, now)?;

            conn.execute(
                "INSERT OR IGNORE INTO item_authors (item_id, author_id) VALUES (?1, ?2)",
                params![item_id, author_id],
            )
            .map_err(|err| err.to_string())?;
        }
    }

    // Update ISBN in identifiers table
    if let Some(isbn) = &metadata.isbn {
        let raw = isbn.trim();
        if !raw.is_empty() {
            let normalized = normalize_isbn(raw);

            // Remove old ISBN-ish identifiers
            conn
        .execute(
          "DELETE FROM identifiers WHERE item_id = ?1 AND type IN ('ISBN10','ISBN13','OTHER','isbn10','isbn13','other')",
          params![item_id],
        )
        .map_err(|err| err.to_string())?;

            // Add new ISBN (or store as OTHER if not valid length)
            let (isbn_type, value) = match normalized {
                Some(value) if value.len() == 13 => ("ISBN13", value),
                Some(value) if value.len() == 10 => ("ISBN10", value),
                Some(value) => ("OTHER", value),
                None => ("OTHER", raw.to_string()),
            };
            let identifier_id = uuid::Uuid::new_v4().to_string();
            conn
        .execute(
          "INSERT INTO identifiers (id, item_id, type, value, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
          params![identifier_id, item_id, isbn_type, value, now],
        )
        .map_err(|err| err.to_string())?;
        }
    }

    let queued_epub_changes = queue_epub_changes_for_item(
        &conn,
        &item_id,
        &EpubChangeSet {
            title: metadata.title.clone(),
            author: metadata.authors.first().cloned(),
            isbn: metadata
                .isbn
                .as_ref()
                .and_then(|raw| normalize_isbn(raw).or_else(|| Some(raw.trim().to_string())))
                .filter(|value| !value.is_empty()),
            description: Some(description.clone().unwrap_or_default()),
            apply_cover: false,
        },
        now,
    )?;
    if queued_epub_changes > 0 {
        log::info!(
            "queued epub metadata changes for {} files after manual save of item {}",
            queued_epub_changes,
            item_id
        );
    }

    let _ = maybe_seed_embedded_cover_for_item(&app, &conn, &item_id, now)?;
    let mut cover_updated = false;
    if let Ok(false) = has_cover(&conn, &item_id) {
        cover_updated = fetch_cover_fallback(&app, &conn, &item_id, now).unwrap_or(false);
    }

    if cover_updated {
        let queued_cover_changes = queue_epub_cover_changes_for_item(&conn, &item_id, now)?;
        if queued_cover_changes > 0 {
            log::info!(
                "queued epub cover changes for {} files after manual save of item {}",
                queued_cover_changes,
                item_id
            );
        }
    }

    let cover_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM covers WHERE item_id = ?1 AND source != 'generated'",
            params![item_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let author_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM item_authors WHERE item_id = ?1",
            params![item_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let isbn_count: i64 = conn
    .query_row(
      "SELECT COUNT(*) FROM identifiers WHERE item_id = ?1 AND type IN ('ISBN10','ISBN13','OTHER','isbn10','isbn13','other')",
      params![item_id],
      |row| row.get(0),
    )
    .unwrap_or(0);
    let title_missing: bool = conn
        .query_row(
            "SELECT title IS NULL FROM items WHERE id = ?1",
            params![item_id],
            |row| row.get(0),
        )
        .unwrap_or(false);
    log::info!(
    "post-save metadata snapshot item {}: title_missing={}, author_count={}, isbn_count={}, cover_count={}",
    item_id,
    title_missing,
    author_count,
    isbn_count,
    cover_count
  );

    // Mark issues as resolved
    conn.execute(
    "UPDATE issues SET resolved_at = ?1 WHERE item_id = ?2 AND type = 'missing_metadata' AND resolved_at IS NULL",
    params![now, item_id],
  )
  .map_err(|err| err.to_string())?;
    log::info!("resolved missing_metadata issues for item {}", item_id);

    Ok(queued_epub_changes)
}

fn normalize_author_values(values: &[String]) -> Vec<String> {
    let mut normalized = Vec::new();
    for value in values {
        let cleaned = normalize_ws(value);
        if cleaned.is_empty() {
            continue;
        }
        if normalized
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(&cleaned))
        {
            continue;
        }
        normalized.push(cleaned);
    }
    normalized
}

// The manual Changes executor and the batch writer share this lock. A pending
// row cannot be selected for execution while batch Save is coalescing it.
static CHANGE_EXECUTION: std::sync::Mutex<()> = std::sync::Mutex::new(());

const BATCH_SAVE_RECEIPTS_SQL: &str = "CREATE TABLE IF NOT EXISTS batch_save_receipts (
        request_id TEXT NOT NULL,
        item_id TEXT NOT NULL,
        intent TEXT NOT NULL,
        changed INTEGER NOT NULL,
        epub_ids TEXT NOT NULL,
        PRIMARY KEY (request_id, item_id)
    );";

fn save_batch_metadata(
    conn: &mut Connection,
    mut payload: BatchMetadataUpdatePayload,
) -> Result<BatchMetadataUpdateResult, String> {
    let _execution = CHANGE_EXECUTION.lock().map_err(|err| err.to_string())?;
    let item_ids = std::mem::take(&mut payload.item_ids);
    if item_ids.is_empty() {
        return Err("Select at least one book.".to_string());
    }
    let request_id = payload
        .request_id
        .take()
        .map(|value| Uuid::parse_str(&value).map(|id| id.to_string()))
        .transpose()
        .map_err(|_| "Invalid batch Save request identity.".to_string())?;
    let intent = serde_json::to_string(&payload).map_err(|err| err.to_string())?;
    let mut seen = std::collections::HashSet::new();
    let mut books = Vec::new();
    for item_id in item_ids {
        if !seen.insert(item_id.clone()) {
            continue;
        }
        let result = (|| {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|err| err.to_string())?;
            if let Some(request_id) = &request_id {
                let prior = tx.query_row(
                    "SELECT intent, changed, epub_ids FROM batch_save_receipts WHERE request_id = ?1 AND item_id = ?2",
                    params![request_id, item_id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?, row.get::<_, String>(2)?)),
                ).optional().map_err(|err| err.to_string())?;
                if let Some((prior_intent, changed, epub_ids)) = prior {
                    if prior_intent != intent {
                        return Err("This Save request already used different field operations."
                            .to_string());
                    }
                    let ids = serde_json::from_str(&epub_ids).map_err(|err| err.to_string())?;
                    return Ok((changed, ids));
                }
            }
            let result = save_batch_book(&tx, &item_id, &payload)?;
            if let Some(request_id) = &request_id {
                let ids = serde_json::to_string(&result.1).map_err(|err| err.to_string())?;
                tx.execute(
                    "INSERT INTO batch_save_receipts (request_id, item_id, intent, changed, epub_ids)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![request_id, item_id, intent, result.0, ids],
                ).map_err(|err| err.to_string())?;
            }
            tx.commit().map_err(|err| err.to_string())?;
            Ok::<_, String>(result)
        })();
        let (catalog, epub_ids, error) = match result {
            Ok((true, ids)) => ("saved", ids, None),
            Ok((false, _)) => ("unchanged", Vec::new(), None),
            Err(error) => ("failed", Vec::new(), Some(error)),
        };
        books.push(BatchBookResult {
            item_id,
            catalog,
            epub_ids,
            error,
        });
    }
    Ok(BatchMetadataUpdateResult { books })
}

fn save_batch_book(
    conn: &Connection,
    item_id: &str,
    payload: &BatchMetadataUpdatePayload,
) -> Result<(bool, Vec<String>), String> {
    let now = chrono::Utc::now().timestamp_millis();
    let author_mode = payload
        .author_mode
        .as_deref()
        .map(|value| value.trim().to_lowercase())
        .unwrap_or_else(|| "replace".to_string());
    if author_mode != "replace" && author_mode != "append" {
        return Err("Author mode must be either 'replace' or 'append'.".to_string());
    }

    let normalized_authors = payload
        .authors
        .as_ref()
        .map(|values| normalize_author_values(values));
    let normalized_genres = payload.genres.as_ref().map(|values| {
        normalize_genre_values(values)
            .into_iter()
            .map(|(genre, _)| genre)
            .collect::<Vec<String>>()
    });
    let normalized_language = payload
        .language
        .as_ref()
        .and_then(|value| normalize_language_code(value));
    let clear_language = payload.clear_language;
    if clear_language && normalized_language.is_some() {
        return Err("Choose either set or clear for language, not both.".to_string());
    }
    let normalized_series = payload.series.as_ref().and_then(|value| {
        let cleaned = normalize_ws(value);
        if cleaned.is_empty() {
            None
        } else {
            Some(cleaned)
        }
    });
    let clear_series = payload.clear_series;
    if clear_series && normalized_series.is_some() {
        return Err("Choose either set or clear for series, not both.".to_string());
    }
    let requested_series_index = payload.series_index;
    let clear_series_index = payload.clear_series_index;
    if clear_series_index && requested_series_index.is_some() {
        return Err("Choose either set or clear for series number, not both.".to_string());
    }
    if let Some(series_index) = requested_series_index {
        if !series_index.is_finite() || series_index <= 0.0 || series_index > 9999.0 {
            return Err("Series number must be between 0 and 9999.".to_string());
        }
    }
    let requested_published_year = payload.published_year;
    let clear_published_year = payload.clear_published_year;
    if clear_published_year && requested_published_year.is_some() {
        return Err("Choose either set or clear for publication year, not both.".to_string());
    }
    if let Some(year) = requested_published_year {
        let max_year = chrono::Utc::now().year() as i64 + 1;
        if !(1400..=max_year).contains(&year) {
            return Err("Publication year must be between 1400 and next year.".to_string());
        }
    }
    let tag_mode = payload
        .tag_mode
        .as_deref()
        .map(|value| value.trim().to_lowercase())
        .unwrap_or_else(|| "append".to_string());
    if tag_mode != "append" && tag_mode != "replace" && tag_mode != "remove" {
        return Err("Tag mode must be append, replace, or remove.".to_string());
    }
    let normalized_tag_ids = payload.tag_ids.as_ref().map(|values| {
        let mut normalized = Vec::new();
        for value in values {
            let cleaned = value.trim().to_string();
            if cleaned.is_empty() {
                continue;
            }
            if normalized
                .iter()
                .any(|existing: &String| existing == &cleaned)
            {
                continue;
            }
            normalized.push(cleaned);
        }
        normalized
    });
    let clear_tags = payload.clear_tags;
    let requested_tag_ids = normalized_tag_ids
        .as_ref()
        .map(|values| !values.is_empty())
        .unwrap_or(false);
    if clear_tags && requested_tag_ids {
        return Err("Choose either tag updates or clear tags, not both.".to_string());
    }
    let resolved_tag_ids = if let Some(tag_ids) = normalized_tag_ids.as_ref() {
        let mut resolved = Vec::new();
        for tag_id in tag_ids {
            let exists: Option<String> = conn
                .query_row(
                    "SELECT id FROM tags WHERE id = ?1 LIMIT 1",
                    params![tag_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|err| err.to_string())?;
            if exists.is_some() {
                resolved.push(tag_id.clone());
            }
        }
        Some(resolved)
    } else {
        None
    };

    let has_tag_request = resolved_tag_ids
        .as_ref()
        .map(|values| !values.is_empty())
        .unwrap_or(false);
    if normalized_authors.is_none()
        && normalized_genres.is_none()
        && !clear_language
        && normalized_language.is_none()
        && !clear_series
        && normalized_series.is_none()
        && !clear_series_index
        && requested_series_index.is_none()
        && !clear_published_year
        && requested_published_year.is_none()
        && !clear_tags
        && !has_tag_request
    {
        return Err("No batch metadata changes were provided.".to_string());
    }

    let current = get_item_details_from_conn(conn, item_id)?;
    let mut touched = false;
    let mut epub_ids = Vec::new();
    if let Some(genres) = normalized_genres.as_ref() {
        let existing_genres = normalize_genre_values(&current.genres)
            .into_iter()
            .map(|(genre, _)| genre)
            .collect::<Vec<String>>();
        if existing_genres != *genres {
            replace_item_genres(conn, item_id, genres, "user", 1.0, now)?;
            insert_field_source_with_source(conn, item_id, "genres", "user", 1.0, now)?;
            touched = true;
        }
    }

    if let Some(request_authors) = normalized_authors.as_ref() {
        let skip_append_empty = author_mode == "append" && request_authors.is_empty();
        if !skip_append_empty {
            let next_authors = if author_mode == "append" {
                let mut merged = normalize_author_values(&current.authors);
                for author in request_authors {
                    if merged
                        .iter()
                        .any(|existing| existing.eq_ignore_ascii_case(author))
                    {
                        continue;
                    }
                    merged.push(author.clone());
                }
                merged
            } else {
                request_authors.clone()
            };
            let existing_authors = normalize_author_values(&current.authors);
            if next_authors != existing_authors {
                conn.execute(
                    "DELETE FROM item_authors WHERE item_id = ?1",
                    params![item_id],
                )
                .map_err(|err| err.to_string())?;
                for (order, author) in next_authors.iter().enumerate() {
                    let author_id = get_or_create_author(conn, author, now)?;
                    conn.execute(
                        "INSERT OR IGNORE INTO item_authors (item_id, author_id, ord) VALUES (?1, ?2, ?3)",
                        params![item_id, author_id, order as i64],
                    )
                    .map_err(|err| err.to_string())?;
                }
                insert_field_source_with_source(conn, item_id, "authors", "user", 1.0, now)?;
                epub_ids = queue_epub_change_ids_for_item(
                    conn,
                    item_id,
                    &EpubChangeSet {
                        title: None,
                        author: Some(next_authors.first().cloned().unwrap_or_default()),
                        isbn: None,
                        description: None,
                        apply_cover: false,
                    },
                    now,
                )?;
                touched = true;
            }
        }
    }
    if clear_language {
        if current.language.is_some() {
            conn.execute(
                "UPDATE items SET language = NULL WHERE id = ?1",
                params![item_id],
            )
            .map_err(|err| err.to_string())?;
            insert_field_source_with_source(conn, item_id, "language", "user", 1.0, now)?;
            touched = true;
        }
    } else if let Some(language) = normalized_language.as_ref() {
        let current_language = current
            .language
            .as_deref()
            .and_then(normalize_language_code);
        if current_language.as_deref() != Some(language.as_str()) {
            conn.execute(
                "UPDATE items SET language = ?1 WHERE id = ?2",
                params![language, item_id],
            )
            .map_err(|err| err.to_string())?;
            insert_field_source_with_source(conn, item_id, "language", "user", 1.0, now)?;
            touched = true;
        }
    }
    if clear_series {
        if current.series.is_some() {
            conn.execute(
                "UPDATE items SET series = NULL WHERE id = ?1",
                params![item_id],
            )
            .map_err(|err| err.to_string())?;
            insert_field_source_with_source(conn, item_id, "series", "user", 1.0, now)?;
            touched = true;
        }
    } else if let Some(series) = normalized_series.as_ref() {
        let current_series = current.series.as_deref().map(normalize_ws);
        if current_series.as_deref() != Some(series.as_str()) {
            conn.execute(
                "UPDATE items SET series = ?1 WHERE id = ?2",
                params![series, item_id],
            )
            .map_err(|err| err.to_string())?;
            insert_field_source_with_source(conn, item_id, "series", "user", 1.0, now)?;
            touched = true;
        }
    }
    if clear_series || clear_series_index {
        if current.series_index.is_some() {
            conn.execute(
                "UPDATE items SET series_index = NULL WHERE id = ?1",
                params![item_id],
            )
            .map_err(|err| err.to_string())?;
            insert_field_source_with_source(conn, item_id, "series_index", "user", 1.0, now)?;
            touched = true;
        }
    } else if let Some(series_index) = requested_series_index {
        let current_series_index = current.series_index;
        let is_different = match current_series_index {
            Some(existing) => (existing - series_index).abs() > 0.000_001,
            None => true,
        };
        if is_different {
            conn.execute(
                "UPDATE items SET series_index = ?1 WHERE id = ?2",
                params![series_index, item_id],
            )
            .map_err(|err| err.to_string())?;
            insert_field_source_with_source(conn, item_id, "series_index", "user", 1.0, now)?;
            touched = true;
        }
    }
    if clear_published_year {
        if current.published_year.is_some() {
            conn.execute(
                "UPDATE items SET published_year = NULL WHERE id = ?1",
                params![item_id],
            )
            .map_err(|err| err.to_string())?;
            insert_field_source_with_source(conn, item_id, "published_year", "user", 1.0, now)?;
            touched = true;
        }
    } else if let Some(year) = requested_published_year {
        if current.published_year != Some(year) {
            conn.execute(
                "UPDATE items SET published_year = ?1 WHERE id = ?2",
                params![year, item_id],
            )
            .map_err(|err| err.to_string())?;
            insert_field_source_with_source(conn, item_id, "published_year", "user", 1.0, now)?;
            touched = true;
        }
    }
    if clear_tags {
        touched |= conn
            .execute("DELETE FROM item_tags WHERE item_id = ?1", params![item_id])
            .map_err(|err| err.to_string())?
            > 0;
    } else if let Some(request_tag_ids) = resolved_tag_ids.as_ref() {
        if !request_tag_ids.is_empty() {
            let mut existing_stmt = conn
                .prepare("SELECT tag_id FROM item_tags WHERE item_id = ?1")
                .map_err(|err| err.to_string())?;
            let existing_rows = existing_stmt
                .query_map(params![item_id], |row| row.get::<_, String>(0))
                .map_err(|err| err.to_string())?;
            let mut existing_set = std::collections::BTreeSet::new();
            for existing_row in existing_rows {
                existing_set.insert(existing_row.map_err(|err| err.to_string())?);
            }

            let request_set: std::collections::BTreeSet<String> =
                request_tag_ids.iter().cloned().collect();
            let next_set: std::collections::BTreeSet<String> = match tag_mode.as_str() {
                "append" => existing_set.union(&request_set).cloned().collect(),
                "remove" => existing_set.difference(&request_set).cloned().collect(),
                "replace" => request_set.clone(),
                _ => existing_set.clone(),
            };
            if next_set != existing_set {
                conn.execute("DELETE FROM item_tags WHERE item_id = ?1", params![item_id])
                    .map_err(|err| err.to_string())?;
                for tag_id in &next_set {
                    conn.execute(
                        "INSERT OR IGNORE INTO item_tags (item_id, tag_id, source, confidence) VALUES (?1, ?2, 'user', 1)",
                        params![item_id, tag_id],
                    )
                    .map_err(|err| err.to_string())?;
                }
                touched = true;
            }
        }
    }

    if touched {
        conn.execute(
            "UPDATE items SET updated_at = ?1 WHERE id = ?2",
            params![now, item_id],
        )
        .map_err(|err| err.to_string())?;
        conn.execute(
            "UPDATE issues SET resolved_at = ?1 WHERE item_id = ?2 AND type = 'missing_metadata' AND resolved_at IS NULL",
            params![now, item_id],
        ).map_err(|err| err.to_string())?;
    }
    Ok((touched, epub_ids))
}

fn normalize_title_snapshot(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_lowercase()
}

#[tauri::command]
fn get_title_cleanup_ignores(app: tauri::AppHandle) -> Result<Vec<TitleCleanupIgnore>, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn
        .prepare("SELECT item_id, title_snapshot FROM title_cleanup_ignores")
        .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map([], |row| {
            Ok(TitleCleanupIgnore {
                item_id: row.get(0)?,
                title_snapshot: row.get(1)?,
            })
        })
        .map_err(|err| err.to_string())?;

    let mut ignores = Vec::new();
    for row in rows {
        ignores.push(row.map_err(|err| err.to_string())?);
    }
    Ok(ignores)
}

#[tauri::command]
fn set_title_cleanup_ignored(
    app: tauri::AppHandle,
    item_id: String,
    title_snapshot: String,
    ignored: bool,
) -> Result<(), String> {
    let conn = open_db(&app)?;
    if ignored {
        let snapshot = normalize_title_snapshot(&title_snapshot);
        if snapshot.is_empty() {
            return Err("Title snapshot is empty".to_string());
        }
        conn
      .execute(
        "INSERT INTO title_cleanup_ignores (item_id, title_snapshot, created_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(item_id) DO UPDATE SET title_snapshot = excluded.title_snapshot, created_at = excluded.created_at",
        params![item_id, snapshot, chrono::Utc::now().timestamp_millis()],
      )
      .map_err(|err| err.to_string())?;
        return Ok(());
    }

    conn.execute(
        "DELETE FROM title_cleanup_ignores WHERE item_id = ?1",
        params![item_id],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

#[tauri::command]
async fn plan_organize(
    app: tauri::AppHandle,
    mode: String,
    library_root: String,
    template: String,
) -> Result<OrganizePlan, String> {
    tauri::async_runtime::spawn_blocking(move || {
        plan_organize_sync(app, mode, library_root, template)
    })
    .await
    .map_err(|err| err.to_string())?
}

fn plan_organize_sync(
    app: tauri::AppHandle,
    mode: String,
    library_root: String,
    template: String,
) -> Result<OrganizePlan, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn
        .prepare(
            "SELECT files.id, files.path, files.extension, items.title, items.published_year, \
       GROUP_CONCAT(DISTINCT authors.name) as authors, \
       MAX(CASE WHEN identifiers.type = 'ISBN13' THEN identifiers.value ELSE NULL END) as isbn13 \
       FROM files \
       JOIN items ON items.id = files.item_id \
       LEFT JOIN item_authors ON item_authors.item_id = items.id \
       LEFT JOIN authors ON authors.id = item_authors.author_id \
       LEFT JOIN identifiers ON identifiers.item_id = items.id \
       WHERE files.status = 'active' \
       GROUP BY files.id",
        )
        .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<i64>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
            ))
        })
        .map_err(|err| err.to_string())?;

    let mut entries = Vec::new();
    for row in rows {
        let (file_id, source_path, extension, title, published_year, authors, isbn13) =
            row.map_err(|err| err.to_string())?;
        let author = authors
            .unwrap_or_default()
            .split(',')
            .next()
            .unwrap_or("Unknown Author")
            .to_string();
        let relative = render_template(
            &template,
            &author,
            title.as_deref().unwrap_or("Untitled"),
            published_year,
            isbn13.as_deref(),
            &extension,
        );
        let proposed_target = std::path::Path::new(&library_root).join(&relative);
        let proposed_target_str = proposed_target.to_string_lossy().to_string();
        let source_canon = std::fs::canonicalize(&source_path).ok();
        let target_canon = std::fs::canonicalize(&proposed_target).ok();
        let source_path_buf = std::path::Path::new(&source_path);
        let library_root_buf = std::path::Path::new(&library_root);
        let expected_parent = proposed_target.parent();
        let source_parent = source_path_buf.parent();
        let expected_stem = proposed_target.file_stem().and_then(|value| value.to_str());
        let source_stem = source_path_buf.file_stem().and_then(|value| value.to_str());
        let source_stem_base = source_stem.and_then(|value| {
            Regex::new(r"^(.*)\s\[(\d+)\]$")
                .ok()
                .and_then(|re| re.captures(value))
                .and_then(|caps| caps.get(1))
                .map(|m| m.as_str().to_string())
        });
        let same_under_root = source_path_buf
            .strip_prefix(library_root_buf)
            .ok()
            .and_then(|rel_path| {
                let expected_rel = std::path::Path::new(&relative);
                let rel_parent = rel_path.parent();
                let expected_parent = expected_rel.parent();
                let rel_stem = rel_path.file_stem().and_then(|value| value.to_str());
                let rel_stem_base = rel_stem.and_then(|value| {
                    Regex::new(r"^(.*)\s\[(\d+)\]$")
                        .ok()
                        .and_then(|re| re.captures(value))
                        .and_then(|caps| caps.get(1))
                        .map(|m| m.as_str().to_string())
                });
                let expected_stem = expected_rel.file_stem().and_then(|value| value.to_str());
                if rel_parent == expected_parent {
                    if rel_stem == expected_stem || rel_stem_base.as_deref() == expected_stem {
                        return Some(true);
                    }
                }
                None
            })
            .unwrap_or(false);
        let mut action = if mode == "reference" {
            "skip"
        } else if mode == "copy" {
            "copy"
        } else {
            "move"
        };
        let same_path = source_path == proposed_target_str
            || (source_canon.is_some() && source_canon == target_canon)
            || (expected_parent.is_some()
                && source_parent.is_some()
                && expected_parent == source_parent
                && expected_stem.is_some()
                && (source_stem == expected_stem || source_stem_base.as_deref() == expected_stem));
        let target = if same_path || same_under_root {
            action = "skip";
            proposed_target_str
        } else {
            resolve_collision(&library_root, &relative)
        };

        entries.push(OrganizeEntry {
            file_id,
            source_path,
            target_path: target,
            action: action.to_string(),
        });
    }

    Ok(OrganizePlan {
        mode,
        library_root,
        template,
        entries,
    })
}

#[tauri::command]
async fn generate_pending_changes_from_organize(
    app: tauri::AppHandle,
    plan: OrganizePlan,
) -> Result<i64, String> {
    tauri::async_runtime::spawn_blocking(move || {
        generate_pending_changes_from_organize_sync(app, plan)
    })
    .await
    .map_err(|err| err.to_string())?
}

fn generate_pending_changes_from_organize_sync(
    app: tauri::AppHandle,
    plan: OrganizePlan,
) -> Result<i64, String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let mut created = 0i64;
    for entry in plan.entries {
        if entry.action == "skip" {
            continue;
        }
        let id = Uuid::new_v4().to_string();
        conn.execute(
      "INSERT INTO pending_changes (id, file_id, type, from_path, to_path, changes_json, status, created_at) \
       VALUES (?1, ?2, 'rename', ?3, ?4, NULL, 'pending', ?5)",
      params![id, entry.file_id, entry.source_path, entry.target_path, now],
    )
    .map_err(|err| err.to_string())?;
        created += 1;
    }
    Ok(created)
}

fn prune_empty_dirs(start: &std::path::Path, root: &std::path::Path) {
    let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut current = start.to_path_buf();

    loop {
        let canonical_current = match current.canonicalize() {
            Ok(value) => value,
            Err(_) => break,
        };
        if canonical_current == canonical_root {
            break;
        }
        if !canonical_current.starts_with(&canonical_root) {
            break;
        }

        let is_empty = std::fs::read_dir(&canonical_current)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);

        if !is_empty {
            break;
        }

        if std::fs::remove_dir(&canonical_current).is_err() {
            break;
        }

        if let Some(parent) = canonical_current.parent() {
            current = parent.to_path_buf();
        } else {
            break;
        }
    }
}

fn prune_empty_dirs_recursive(root: &std::path::Path) {
    let canonical_root = match root.canonicalize() {
        Ok(value) => value,
        Err(_) => return,
    };

    fn walk(dir: &std::path::Path, root: &std::path::Path) {
        let entries = match std::fs::read_dir(dir) {
            Ok(value) => value,
            Err(_) => return,
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, root);
            }
        }

        if dir == root {
            return;
        }

        let is_empty = std::fs::read_dir(dir)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        if is_empty {
            let _ = std::fs::remove_dir(dir);
        }
    }

    walk(&canonical_root, &canonical_root);
}

#[tauri::command]
fn apply_organize(app: tauri::AppHandle, plan: OrganizePlan) -> Result<String, String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let mut log_entries: Vec<OrganizerLogEntry> = vec![];
    let mut errors = 0i64;
    let total = plan
        .entries
        .iter()
        .filter(|entry| entry.action != "skip")
        .count();
    let mut handled = 0usize;
    let mut stats = OperationStats {
        total,
        processed: 0,
        skipped: 0,
        errors: 0,
    };

    for entry in &plan.entries {
        if entry.action == "skip" {
            stats.skipped += 1;
            continue;
        }
        handled += 1;
        let _ = app.emit(
            "organize-progress",
            OperationProgress {
                item_id: entry.file_id.clone(),
                status: "processing".to_string(),
                message: Some(entry.source_path.clone()),
                current: handled,
                total,
            },
        );
        let source_path = std::path::Path::new(&entry.source_path);
        if !source_path.exists() {
            let target_path = std::path::Path::new(&entry.target_path);
            if target_path.exists() {
                let filename = target_path
                    .file_name()
                    .and_then(|value| value.to_str())
                    .unwrap_or("file")
                    .to_string();
                let extension = target_path
                    .extension()
                    .and_then(|value| value.to_str())
                    .map(|value| format!(".{}", value.to_lowercase()))
                    .unwrap_or_default();
                let _ = conn.execute(
          "UPDATE files SET path = ?1, filename = ?2, extension = ?3, updated_at = ?4, status = 'active' WHERE id = ?5",
          params![entry.target_path, filename, extension, now, entry.file_id],
        );
                stats.processed += 1;
                log_entries.push(OrganizerLogEntry {
                    action: entry.action.clone(),
                    from: entry.source_path.clone(),
                    to: entry.target_path.clone(),
                    timestamp: now,
                    error: None,
                });
                let _ = app.emit(
                    "organize-progress",
                    OperationProgress {
                        item_id: entry.file_id.clone(),
                        status: "done".to_string(),
                        message: Some("Already moved".to_string()),
                        current: handled,
                        total,
                    },
                );
                continue;
            }
            errors += 1;
            stats.errors += 1;
            let _ = conn.execute(
                "UPDATE files SET status = 'missing', updated_at = ?1 WHERE id = ?2",
                params![now, entry.file_id],
            );
            log_entries.push(OrganizerLogEntry {
                action: entry.action.clone(),
                from: entry.source_path.clone(),
                to: entry.target_path.clone(),
                timestamp: now,
                error: Some("Source file missing".to_string()),
            });
            let _ = app.emit(
                "organize-progress",
                OperationProgress {
                    item_id: entry.file_id.clone(),
                    status: "error".to_string(),
                    message: Some("Source file missing".to_string()),
                    current: handled,
                    total,
                },
            );
            continue;
        }
        let target_dir = std::path::Path::new(&entry.target_path)
            .parent()
            .ok_or("Invalid target path")?;
        if let Err(err) = std::fs::create_dir_all(target_dir) {
            errors += 1;
            stats.errors += 1;
            log_entries.push(OrganizerLogEntry {
                action: entry.action.clone(),
                from: entry.source_path.clone(),
                to: entry.target_path.clone(),
                timestamp: now,
                error: Some(format!("Failed to create target dir: {}", err)),
            });
            let _ = app.emit(
                "organize-progress",
                OperationProgress {
                    item_id: entry.file_id.clone(),
                    status: "error".to_string(),
                    message: Some("Failed to create target dir".to_string()),
                    current: handled,
                    total,
                },
            );
            continue;
        }

        if entry.action == "copy" {
            if let Err(err) = std::fs::copy(&entry.source_path, &entry.target_path) {
                errors += 1;
                stats.errors += 1;
                log_entries.push(OrganizerLogEntry {
                    action: entry.action.clone(),
                    from: entry.source_path.clone(),
                    to: entry.target_path.clone(),
                    timestamp: now,
                    error: Some(format!("Failed to copy: {}", err)),
                });
                let _ = app.emit(
                    "organize-progress",
                    OperationProgress {
                        item_id: entry.file_id.clone(),
                        status: "error".to_string(),
                        message: Some("Failed to copy".to_string()),
                        current: handled,
                        total,
                    },
                );
                continue;
            }
            let filename = std::path::Path::new(&entry.target_path)
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("file")
                .to_string();
            let extension = std::path::Path::new(&entry.target_path)
                .extension()
                .and_then(|value| value.to_str())
                .map(|value| format!(".{}", value.to_lowercase()))
                .unwrap_or_default();

            let (item_id, size_bytes, sha256, hash_algo, modified_at): (String, Option<i64>, Option<String>, Option<String>, Option<i64>) = conn
        .query_row(
          "SELECT item_id, size_bytes, sha256, hash_algo, modified_at FROM files WHERE id = ?1",
          params![entry.file_id],
          |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .map_err(|err| err.to_string())?;

            let new_id = Uuid::new_v4().to_string();
            conn.execute(
        "INSERT INTO files (id, item_id, path, filename, extension, size_bytes, sha256, hash_algo, modified_at, created_at, updated_at, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, 'active')",
        params![new_id, item_id, entry.target_path, filename, extension, size_bytes, sha256, hash_algo, modified_at, now],
      )
      .map_err(|err| err.to_string())?;
        } else {
            // Move operation: try rename first, fall back to copy+delete for cross-filesystem moves
            let move_result = std::fs::rename(&entry.source_path, &entry.target_path);
            if move_result.is_err() {
                // Fallback: copy then delete original
                if let Err(err) = std::fs::copy(&entry.source_path, &entry.target_path) {
                    errors += 1;
                    stats.errors += 1;
                    log_entries.push(OrganizerLogEntry {
                        action: entry.action.clone(),
                        from: entry.source_path.clone(),
                        to: entry.target_path.clone(),
                        timestamp: now,
                        error: Some(format!("Failed to copy: {}", err)),
                    });
                    let _ = app.emit(
                        "organize-progress",
                        OperationProgress {
                            item_id: entry.file_id.clone(),
                            status: "error".to_string(),
                            message: Some("Failed to copy".to_string()),
                            current: handled,
                            total,
                        },
                    );
                    continue;
                }
                if let Err(err) = std::fs::remove_file(&entry.source_path) {
                    errors += 1;
                    stats.errors += 1;
                    log_entries.push(OrganizerLogEntry {
                        action: entry.action.clone(),
                        from: entry.source_path.clone(),
                        to: entry.target_path.clone(),
                        timestamp: now,
                        error: Some(format!("Failed to remove original: {}", err)),
                    });
                    let _ = app.emit(
                        "organize-progress",
                        OperationProgress {
                            item_id: entry.file_id.clone(),
                            status: "error".to_string(),
                            message: Some("Failed to remove original".to_string()),
                            current: handled,
                            total,
                        },
                    );
                    continue;
                }
            }
            let filename = std::path::Path::new(&entry.target_path)
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("file")
                .to_string();
            let extension = std::path::Path::new(&entry.target_path)
                .extension()
                .and_then(|value| value.to_str())
                .map(|value| format!(".{}", value.to_lowercase()))
                .unwrap_or_default();

            conn.execute(
        "UPDATE files SET path = ?1, filename = ?2, extension = ?3, updated_at = ?4, status = 'active' WHERE id = ?5",
        params![entry.target_path, filename, extension, now, entry.file_id],
      )
      .map_err(|err| err.to_string())?;

            if let Some(parent) = std::path::Path::new(&entry.source_path).parent() {
                prune_empty_dirs(parent, std::path::Path::new(&plan.library_root));
            }
        }

        log_entries.push(OrganizerLogEntry {
            action: entry.action.clone(),
            from: entry.source_path.clone(),
            to: entry.target_path.clone(),
            timestamp: now,
            error: None,
        });
        stats.processed += 1;
        let _ = app.emit(
            "organize-progress",
            OperationProgress {
                item_id: entry.file_id.clone(),
                status: "done".to_string(),
                message: Some(entry.target_path.clone()),
                current: handled,
                total,
            },
        );
    }

    if plan.mode == "move" || plan.mode == "copy" {
        prune_empty_dirs_recursive(std::path::Path::new(&plan.library_root));
    }

    let log_id = Uuid::new_v4().to_string();
    let entries_json = serde_json::to_string(&log_entries).map_err(|err| err.to_string())?;
    conn.execute(
    "INSERT INTO organizer_logs (id, created_at, processed, errors, entries_json) VALUES (?1, ?2, ?3, ?4, ?5)",
    params![log_id, now, stats.processed as i64, stats.errors as i64, entries_json],
  )
  .map_err(|err| err.to_string())?;

    if errors > 0 {
        log::warn!("organize completed with {} errors", errors);
    }
    let _ = app.emit("organize-complete", stats.clone());
    Ok(log_id)
}

#[tauri::command]
fn clear_library(app: tauri::AppHandle) -> Result<(), String> {
    let conn = open_db(&app)?;
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;\n\
     BEGIN IMMEDIATE;\n\
     DELETE FROM scan_entries;\n\
     DELETE FROM scan_sessions;\n\
     DELETE FROM issues;\n\
     DELETE FROM enrichment_results;\n\
     DELETE FROM enrichment_sources;\n\
     DELETE FROM identifiers;\n\
     DELETE FROM item_genres;\n\
     DELETE FROM item_tags;\n\
     DELETE FROM tags;\n\
     DELETE FROM item_authors;\n\
     DELETE FROM authors;\n\
     DELETE FROM files;\n\
     DELETE FROM items;\n\
     COMMIT;\n\
     PRAGMA foreign_keys = ON;",
    )
    .map_err(|err| err.to_string())?;
    conn.execute_batch("VACUUM;")
        .map_err(|err| err.to_string())?;
    Ok(())
}

#[tauri::command]
async fn normalize_item_descriptions(
    app: tauri::AppHandle,
) -> Result<DescriptionCleanupResult, String> {
    tauri::async_runtime::spawn_blocking(move || normalize_item_descriptions_sync(app))
        .await
        .map_err(|err| err.to_string())?
}

fn normalize_item_descriptions_sync(
    app: tauri::AppHandle,
) -> Result<DescriptionCleanupResult, String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let mut stmt = conn
        .prepare("SELECT id, description FROM items WHERE description IS NOT NULL")
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|err| err.to_string())?;

    let mut updates: Vec<(String, Option<String>)> = Vec::new();
    for row in rows {
        let (item_id, description) = row.map_err(|err| err.to_string())?;
        let normalized = normalize_optional_description(Some(description.clone()));
        if normalized.as_deref() != Some(description.as_str()) {
            updates.push((item_id, normalized));
        }
    }

    let mut changed = 0i64;
    let mut queued = 0i64;
    for (item_id, description) in updates {
        conn.execute(
            "UPDATE items SET description = ?1, updated_at = ?2 WHERE id = ?3",
            params![description, now, &item_id],
        )
        .map_err(|err| err.to_string())?;
        if description.is_some() {
            insert_field_source_with_source(&conn, &item_id, "description", "user", 1.0, now)?;
        }
        conn.execute(
            "UPDATE issues SET resolved_at = ?1 WHERE item_id = ?2 AND type = 'missing_metadata' AND resolved_at IS NULL",
            params![now, &item_id],
        )
        .map_err(|err| err.to_string())?;
        queued += queue_epub_changes_for_item(
            &conn,
            &item_id,
            &EpubChangeSet {
                title: None,
                author: None,
                isbn: None,
                description: Some(description.unwrap_or_default()),
                apply_cover: false,
            },
            now,
        )?;
        changed += 1;
    }

    Ok(DescriptionCleanupResult {
        items_updated: changed,
        files_queued: queued,
    })
}

fn normalize_ws(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

fn normalize_author_key(value: &str) -> String {
    let collapsed = normalize_ws(value);
    let mut lowered = String::new();
    for ch in collapsed.chars() {
        if ch.is_alphanumeric() {
            lowered.extend(ch.to_lowercase());
        } else {
            lowered.push(' ');
        }
    }
    normalize_ws(&lowered)
}

fn parse_year_from_title_suffix(title: &str) -> Option<i64> {
    let patterns = [
        r"\((19|20)\d{2}\)\s*$",
        r"(?:\s+|[-:–—]\s*)(19|20)\d{2}\s*$",
    ];
    for pattern in patterns {
        let re = Regex::new(pattern).expect("valid title year regex");
        if let Some(mat) = re.find(title) {
            let year_re = Regex::new(r"(19|20)\d{2}").expect("valid year regex");
            if let Some(year_match) = year_re.find(mat.as_str()) {
                let year = year_match.as_str().parse::<i64>().ok()?;
                let max_year = chrono::Utc::now().year() as i64 + 1;
                if (1400..=max_year).contains(&year) {
                    return Some(year);
                }
            }
        }
    }
    None
}

fn strip_year_noise_from_title(title: &str) -> String {
    let mut cleaned = title.to_string();
    let patterns = [
        r"\s*\((19|20)\d{2}\)\s*$",
        r"\s*[-:–—]\s*(19|20)\d{2}\s*$",
        r"\s+(19|20)\d{2}\s*$",
        r"\s*\(\s*\)\s*$",
    ];
    for pattern in patterns {
        let re = Regex::new(pattern).expect("valid strip year regex");
        cleaned = re.replace(&cleaned, "").to_string();
    }
    normalize_ws(&cleaned)
}

fn strip_unknown_noise_from_title(title: &str) -> String {
    let unknown_re =
        Regex::new(r"(?i)\s*[\(\[\{]\s*unknown\s*[\)\]\}]\s*").expect("valid unknown token regex");
    normalize_ws(&unknown_re.replace_all(title, " ").to_string())
}

fn strip_dangling_separators(title: &str) -> String {
    let start_re = Regex::new(r"^\s*[-:–—|]+\s*").expect("valid separator regex");
    let end_re = Regex::new(r"\s*[-:–—|]+\s*$").expect("valid separator regex");
    let without_start = start_re.replace(title, "").to_string();
    normalize_ws(&end_re.replace(&without_start, "").to_string())
}

fn normalize_for_compare(value: &str) -> String {
    normalize_ws(value).to_lowercase()
}

fn author_matches(candidate: &str, author: &str) -> bool {
    normalize_for_compare(candidate) == normalize_for_compare(author)
}

fn strip_known_author_prefix(mut title: String, authors: &[String]) -> String {
    let split_re =
        Regex::new(r"^\s*(.+?)\s+(?:-|–|—|:)\s+(.+)$").expect("valid author prefix regex");
    loop {
        let captures = match split_re.captures(&title) {
            Some(value) => value,
            None => break,
        };
        let prefix = captures.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        let rest = captures.get(2).map(|m| m.as_str().trim()).unwrap_or("");
        let is_author_prefix = authors.iter().any(|author| author_matches(prefix, author));
        if !is_author_prefix || rest.is_empty() {
            break;
        }
        title = rest.to_string();
    }
    normalize_ws(&title)
}

fn is_plausible_author_prefix(prefix: &str) -> bool {
    let cleaned = normalize_ws(prefix);
    if cleaned.is_empty() || cleaned.chars().any(|ch| ch.is_ascii_digit()) {
        return false;
    }

    let rejected_tokens = [
        "journal",
        "notizbuch",
        "babytagebuch",
        "baby",
        "notebook",
        "notitieboek",
        "boek",
        "druck",
        "druk",
        "jahr",
        "jaar",
    ];
    let lower = cleaned.to_lowercase();
    if rejected_tokens.iter().any(|token| lower.contains(token)) {
        return false;
    }

    let particles = [
        "de", "den", "der", "van", "von", "la", "le", "da", "di", "du", "del",
    ];
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.len() < 2 || words.len() > 5 {
        return false;
    }

    words.iter().all(|word| {
        let token = word.trim_matches(|ch: char| ch == '.' || ch == '\'' || ch == '-');
        if token.is_empty() {
            return false;
        }
        let token_lower = token.to_lowercase();
        if particles.contains(&token_lower.as_str()) {
            return true;
        }
        let mut chars = token.chars();
        let first = match chars.next() {
            Some(ch) => ch,
            None => return false,
        };
        first.is_uppercase()
            && chars.all(|ch| ch.is_alphabetic() || ch == '.' || ch == '\'' || ch == '-')
    })
}

#[tauri::command]
async fn batch_cleanup_titles(app: tauri::AppHandle) -> Result<TitleCleanupBatchResult, String> {
    tauri::async_runtime::spawn_blocking(move || batch_cleanup_titles_sync(app))
        .await
        .map_err(|err| err.to_string())?
}

fn batch_cleanup_titles_sync(app: tauri::AppHandle) -> Result<TitleCleanupBatchResult, String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();

    let mut stmt = conn
        .prepare("SELECT id FROM items")
        .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![], |row| row.get::<_, String>(0))
        .map_err(|err| err.to_string())?;

    let mut items_updated = 0i64;
    let mut titles_cleaned = 0i64;
    let mut years_inferred = 0i64;
    let mut authors_inferred = 0i64;
    let mut isbns_normalized = 0i64;
    let mut isbns_removed = 0i64;
    let mut files_queued = 0i64;

    let split_re =
        Regex::new(r"^\s*(.+?)\s+(?:-|–|—|:)\s+(.+)$").expect("valid author split regex");

    for row in rows {
        let item_id = row.map_err(|err| err.to_string())?;
        let current = match get_item_details_from_conn(&conn, &item_id) {
            Ok(value) => value,
            Err(_) => continue,
        };
        let original_title = normalize_ws(current.title.as_deref().unwrap_or(""));
        let existing_year = current.published_year;
        let existing_authors = normalize_author_values(&current.authors);
        let mut next_metadata = current.clone();

        let mut cleaned_title = original_title.clone();
        if !cleaned_title.is_empty() {
            cleaned_title = strip_known_author_prefix(cleaned_title, &existing_authors);
        }
        let mut inferred_author: Option<String> = None;
        if existing_authors.is_empty() {
            if let Some(captures) = split_re.captures(&cleaned_title) {
                let prefix = captures
                    .get(1)
                    .map(|m| normalize_ws(m.as_str()))
                    .unwrap_or_default();
                let rest = captures
                    .get(2)
                    .map(|m| normalize_ws(m.as_str()))
                    .unwrap_or_default();
                if !rest.is_empty() && is_plausible_author_prefix(&prefix) {
                    inferred_author = Some(prefix);
                    cleaned_title = rest;
                }
            }
        }

        let inferred_year = if cleaned_title.is_empty() {
            existing_year
        } else {
            existing_year.or_else(|| parse_year_from_title_suffix(&cleaned_title))
        };
        if !cleaned_title.is_empty() {
            cleaned_title = strip_year_noise_from_title(&cleaned_title);
            cleaned_title = strip_unknown_noise_from_title(&cleaned_title);
            cleaned_title = strip_dangling_separators(&cleaned_title);
            if cleaned_title.is_empty() {
                cleaned_title = original_title.clone();
            }
        }

        let title_changed = !cleaned_title.is_empty() && cleaned_title != original_title;
        let year_changed = existing_year != inferred_year;
        let author_changed = inferred_author.is_some();

        let mut isbn_normalized = false;
        let mut isbn_removed = false;
        let mut isbn_changed = false;
        if let Some(raw_isbn) = current
            .isbn
            .as_ref()
            .map(|value| normalize_ws(value))
            .filter(|value| !value.is_empty())
        {
            if let Some(normalized) = normalize_isbn(&raw_isbn) {
                if normalized != raw_isbn {
                    isbn_normalized = true;
                    isbn_changed = true;
                }
                next_metadata.isbn = Some(normalized);
            } else {
                isbn_removed = true;
                isbn_changed = true;
                next_metadata.isbn = None;
            }
        }

        if title_changed {
            next_metadata.title = Some(cleaned_title.clone());
        }
        if year_changed {
            next_metadata.published_year = inferred_year;
        }
        if let Some(author_name) = inferred_author.clone() {
            next_metadata.authors = vec![author_name];
        }

        if !title_changed && !year_changed && !author_changed && !isbn_changed {
            continue;
        }

        if title_changed {
            titles_cleaned += 1;
        }
        if year_changed && inferred_year.is_some() {
            years_inferred += 1;
        }
        if author_changed {
            authors_inferred += 1;
        }
        if isbn_normalized {
            isbns_normalized += 1;
        }
        if isbn_removed {
            isbns_removed += 1;
        }

        conn.execute(
            "UPDATE items SET title = ?1, published_year = ?2, updated_at = ?3 WHERE id = ?4",
            params![
                next_metadata.title.clone(),
                next_metadata.published_year,
                now,
                &item_id
            ],
        )
        .map_err(|err| err.to_string())?;
        if title_changed {
            insert_field_source_with_source(&conn, &item_id, "title", "user", 1.0, now)?;
        }
        if year_changed && inferred_year.is_some() {
            insert_field_source_with_source(&conn, &item_id, "published_year", "user", 1.0, now)?;
        }
        if let Some(author_name) = inferred_author.clone() {
            conn.execute(
                "DELETE FROM item_authors WHERE item_id = ?1",
                params![&item_id],
            )
            .map_err(|err| err.to_string())?;
            let author_id = get_or_create_author(&conn, &author_name, now)?;
            conn.execute(
                "INSERT OR IGNORE INTO item_authors (item_id, author_id) VALUES (?1, ?2)",
                params![&item_id, author_id],
            )
            .map_err(|err| err.to_string())?;
            insert_field_source_with_source(&conn, &item_id, "authors", "user", 1.0, now)?;
        }
        if isbn_changed {
            conn.execute(
                "DELETE FROM identifiers WHERE item_id = ?1 AND type IN ('ISBN10','ISBN13','OTHER','isbn10','isbn13','other')",
                params![&item_id],
            )
            .map_err(|err| err.to_string())?;
            if let Some(isbn_value) = next_metadata.isbn.as_ref() {
                let trimmed = isbn_value.trim();
                if !trimmed.is_empty() {
                    let normalized = normalize_isbn(trimmed);
                    let (isbn_type, value) = match normalized {
                        Some(value) if value.len() == 13 => ("ISBN13", value),
                        Some(value) if value.len() == 10 => ("ISBN10", value),
                        Some(value) => ("OTHER", value),
                        None => ("OTHER", trimmed.to_string()),
                    };
                    let identifier_id = uuid::Uuid::new_v4().to_string();
                    conn.execute(
                        "INSERT INTO identifiers (id, item_id, type, value, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![identifier_id, &item_id, isbn_type, value, now],
                    )
                    .map_err(|err| err.to_string())?;
                }
            }
        }
        conn.execute(
            "UPDATE issues SET resolved_at = ?1 WHERE item_id = ?2 AND type = 'missing_metadata' AND resolved_at IS NULL",
            params![now, &item_id],
        )
        .map_err(|err| err.to_string())?;
        files_queued += queue_epub_changes_for_item(
            &conn,
            &item_id,
            &EpubChangeSet {
                title: if title_changed {
                    next_metadata.title.clone()
                } else {
                    None
                },
                author: if author_changed {
                    inferred_author.clone()
                } else {
                    None
                },
                isbn: if isbn_changed {
                    next_metadata.isbn.clone()
                } else {
                    None
                },
                description: None,
                apply_cover: false,
            },
            now,
        )?;

        items_updated += 1;
    }

    Ok(TitleCleanupBatchResult {
        items_updated,
        titles_cleaned,
        years_inferred,
        authors_inferred,
        isbns_normalized,
        isbns_removed,
        files_queued,
    })
}

#[tauri::command]
async fn scan_folder(app: tauri::AppHandle, root: String) -> Result<ScanStats, String> {
    let app_handle = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || scan_folder_sync(app_handle, root))
        .await
        .map_err(|err| err.to_string())?;

    match result {
        Ok(stats) => Ok(stats),
        Err(message) => {
            log::error!("scan failed: {}", message);
            let _ = app.emit("scan-error", &message);
            Err(message)
        }
    }
}

fn scan_folder_sync(app: tauri::AppHandle, root: String) -> Result<ScanStats, String> {
    let conn = open_db(&app)?;
    ensure_covers_table(&conn)?;
    let mut processed = 0usize;
    let mut stats = ScanStats {
        added: 0,
        updated: 0,
        moved: 0,
        unchanged: 0,
        missing: 0,
    };

    let _ = app.emit(
        "scan-progress",
        ScanProgressPayload {
            processed,
            total: 0,
            current: "Preparing scan...".to_string(),
        },
    );

    let total = count_scan_targets(&root) as usize;
    let _ = app.emit(
        "scan-progress",
        ScanProgressPayload {
            processed,
            total,
            current: "Starting scan...".to_string(),
        },
    );

    let now = chrono::Utc::now().timestamp_millis();
    let session_id = Uuid::new_v4().to_string();

    conn.execute(
        "INSERT INTO scan_sessions (id, root_path, started_at, status) VALUES (?1, ?2, ?3, ?4)",
        params![session_id, root, now, "running"],
    )
    .map_err(|err| err.to_string())?;

    let mut seen_paths: std::collections::HashSet<String> = std::collections::HashSet::new();

    for entry in WalkDir::new(&root).into_iter().filter_map(Result::ok) {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("");
        let ext = format!(".{}", ext).to_lowercase();
        if ext != ".epub" && ext != ".pdf" && ext != ".mobi" {
            continue;
        }

        processed += 1;
        let filename = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("file")
            .to_string();
        let _ = app.emit(
            "scan-progress",
            ScanProgressPayload {
                processed,
                total,
                current: filename,
            },
        );

        let path_str = path.to_string_lossy().to_string();
        seen_paths.insert(path_str.clone());
        let metadata = entry.metadata().map_err(|err| err.to_string())?;
        let size_bytes = metadata.len() as i64;
        let modified_at = metadata
            .modified()
            .ok()
            .and_then(|value| value.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|value| value.as_millis() as i64);

        let existing_by_path: Option<(String, Option<i64>, Option<i64>, String)> = conn
      .query_row(
        "SELECT id, modified_at, size_bytes, status FROM files WHERE path = ?1 AND status != 'inactive'",
        params![path_str],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
      )
      .optional()
      .map_err(|err| err.to_string())?;

        if let Some((file_id, existing_mtime, existing_size, existing_status)) =
            existing_by_path.clone()
        {
            if existing_mtime == modified_at && existing_size == Some(size_bytes) {
                if existing_status == "missing" {
                    conn.execute(
                        "UPDATE files SET status = 'active', updated_at = ?1 WHERE id = ?2",
                        params![now, file_id],
                    )
                    .map_err(|err| err.to_string())?;
                }
                stats.unchanged += 1;
                conn.execute(
          "INSERT INTO scan_entries (id, session_id, path, modified_at, size_bytes, action, file_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
          params![Uuid::new_v4().to_string(), session_id, path_str, modified_at, size_bytes, "unchanged", file_id],
        )
        .map_err(|err| err.to_string())?;
                continue;
            }
        }

        let sha256 = hash_file(path).map_err(|err| err.to_string())?;

        let existing_by_hash: Option<(String, String)> = conn
      .query_row(
        "SELECT id, path FROM files \
         WHERE sha256 = ?1 AND hash_algo = 'sha256' AND status != 'inactive' \
         ORDER BY CASE status WHEN 'active' THEN 0 WHEN 'missing' THEN 1 ELSE 2 END, updated_at DESC \
         LIMIT 1",
        params![sha256],
        |row| Ok((row.get(0)?, row.get(1)?)),
      )
      .optional()
      .map_err(|err| err.to_string())?;

        if let Some((file_id, old_path)) = existing_by_hash {
            let old_exists = std::path::Path::new(&old_path).exists();
            if old_exists {
                let duplicate_id = Uuid::new_v4().to_string();
                let filename = path
                    .file_name()
                    .and_then(|value| value.to_str())
                    .unwrap_or("file");
                conn.execute(
          "INSERT INTO files (id, item_id, path, filename, extension, size_bytes, sha256, hash_algo, modified_at, created_at, updated_at, status) \
           SELECT ?1, item_id, ?2, ?3, ?4, ?5, ?6, 'sha256', ?7, ?8, ?8, 'active' FROM files WHERE id = ?9",
          params![
            duplicate_id,
            path_str,
            filename,
            ext,
            size_bytes,
            sha256,
            modified_at,
            now,
            file_id
          ],
        )
        .map_err(|err| err.to_string())?;

                conn.execute(
          "INSERT INTO issues (id, item_id, file_id, type, message, severity, created_at) \
           SELECT ?1, item_id, ?2, 'duplicate', 'Duplicate content detected by hash.', 'warn', ?3 FROM files WHERE id = ?4",
          params![Uuid::new_v4().to_string(), duplicate_id, now, file_id],
        )
        .map_err(|err| err.to_string())?;

                stats.added += 1;
                conn.execute(
          "INSERT INTO scan_entries (id, session_id, path, modified_at, size_bytes, sha256, action, file_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
          params![Uuid::new_v4().to_string(), session_id, path_str, modified_at, size_bytes, sha256, "added", duplicate_id],
        )
        .map_err(|err| err.to_string())?;
                continue;
            }

            stats.moved += 1;
            let filename = path
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("file");
            conn.execute(
        "UPDATE files SET path = ?1, filename = ?2, extension = ?3, size_bytes = ?4, modified_at = ?5, updated_at = ?6, status = 'active' WHERE id = ?7",
        params![path_str, filename, ext, size_bytes, modified_at, now, file_id],
      )
      .map_err(|err| err.to_string())?;

            conn.execute(
        "INSERT INTO scan_entries (id, session_id, path, modified_at, size_bytes, sha256, action, file_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![Uuid::new_v4().to_string(), session_id, path_str, modified_at, size_bytes, sha256, "moved", file_id],
      )
      .map_err(|err| err.to_string())?;
            continue;
        }

        if let Some((file_id, _, _, _)) = existing_by_path {
            stats.updated += 1;
            let filename = path
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("file");
            conn.execute(
        "UPDATE files SET filename = ?1, extension = ?2, size_bytes = ?3, modified_at = ?4, sha256 = ?5, hash_algo = 'sha256', updated_at = ?6, status = 'active' WHERE id = ?7",
        params![filename, ext, size_bytes, modified_at, sha256, now, file_id],
      )
      .map_err(|err| err.to_string())?;

            conn.execute(
        "INSERT INTO scan_entries (id, session_id, path, modified_at, size_bytes, sha256, action, file_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![Uuid::new_v4().to_string(), session_id, path_str, modified_at, size_bytes, sha256, "updated", file_id],
      )
      .map_err(|err| err.to_string())?;
            let item_id: Option<String> = conn
                .query_row(
                    "SELECT item_id FROM files WHERE id = ?1",
                    params![file_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|err| err.to_string())?;
            if let Some(item_id) = item_id {
                if let Ok(metadata) = extract_metadata(path) {
                    apply_metadata(&conn, &item_id, &metadata, now)?;
                }
                if ext == ".epub" {
                    match crate::extract_epub_cover(path) {
                        Ok(Some((bytes, extension))) => {
                            log::info!("epub cover found: {}", path_str);
                            let _ = crate::save_cover(
                                &app, &conn, &item_id, bytes, &extension, now, "embedded", None,
                            );
                        }
                        Ok(None) => {
                            log::info!("epub cover missing: {}", path_str);
                        }
                        Err(error) => {
                            log::warn!("epub cover error {}: {}", path_str, error);
                        }
                    }
                }
                if let Ok(false) = has_cover(&conn, &item_id) {
                    let _ = fetch_cover_fallback(&app, &conn, &item_id, now);
                }
            }
            continue;
        }

        let item_id = Uuid::new_v4().to_string();
        let file_id = Uuid::new_v4().to_string();
        let filename = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("file");
        let title_guess = path
            .file_stem()
            .and_then(|value| value.to_str())
            .map(|value| value.replace('_', " "));

        conn.execute(
            "INSERT INTO items (id, title, created_at, updated_at) VALUES (?1, NULL, ?2, ?2)",
            params![item_id, now],
        )
        .map_err(|err| err.to_string())?;

        conn.execute(
      "INSERT INTO files (id, item_id, path, filename, extension, size_bytes, sha256, hash_algo, modified_at, created_at, updated_at, status) \
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'sha256', ?8, ?9, ?9, 'active')",
      params![file_id, item_id, path_str, filename, ext, size_bytes, sha256, modified_at, now],
    )
    .map_err(|err| err.to_string())?;

        stats.added += 1;
        conn.execute(
      "INSERT INTO scan_entries (id, session_id, path, modified_at, size_bytes, sha256, action, file_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
      params![Uuid::new_v4().to_string(), session_id, path_str, modified_at, size_bytes, sha256, "added", file_id],
    )
    .map_err(|err| err.to_string())?;

        if let Ok(metadata) = extract_metadata(path) {
            apply_metadata(&conn, &item_id, &metadata, now)?;
        }

        // Fallback: if apply_metadata didn't set a title (no embedded metadata), use filename guess
        conn.execute(
            "UPDATE items SET title = ?1 WHERE id = ?2 AND title IS NULL",
            params![title_guess, item_id],
        )
        .map_err(|err| err.to_string())?;

        if ext == ".epub" {
            match crate::extract_epub_cover(path) {
                Ok(Some((bytes, extension))) => {
                    log::info!("epub cover found: {}", path_str);
                    let _ = crate::save_cover(
                        &app, &conn, &item_id, bytes, &extension, now, "embedded", None,
                    );
                }
                Ok(None) => {
                    log::info!("epub cover missing: {}", path_str);
                }
                Err(error) => {
                    log::warn!("epub cover error {}: {}", path_str, error);
                }
            }
        }
        if let Ok(false) = has_cover(&conn, &item_id) {
            let _ = fetch_cover_fallback(&app, &conn, &item_id, now);
        }
    }

    let mut stmt = conn
        .prepare("SELECT id, path FROM files WHERE status = 'active' AND path LIKE ?1")
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![format!("{}%", root)], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|err| err.to_string())?;
    for row in rows {
        let (file_id, path) = row.map_err(|err| err.to_string())?;
        if seen_paths.contains(&path) {
            continue;
        }
        stats.missing += 1;
        conn.execute(
            "UPDATE files SET status = 'missing', updated_at = ?1 WHERE id = ?2",
            params![now, file_id],
        )
        .map_err(|err| err.to_string())?;
        conn.execute(
      "INSERT INTO scan_entries (id, session_id, path, action, file_id) VALUES (?1, ?2, ?3, ?4, ?5)",
      params![Uuid::new_v4().to_string(), session_id, path, "missing", file_id],
    )
    .map_err(|err| err.to_string())?;
    }

    conn.execute(
        "UPDATE scan_sessions SET status = 'success', ended_at = ?1 WHERE id = ?2",
        params![chrono::Utc::now().timestamp_millis(), session_id],
    )
    .map_err(|err| err.to_string())?;

    let _ = app.emit("scan-complete", &stats);

    Ok(stats)
}

// Import scanning functions

#[tauri::command]
async fn scan_for_import(
    app: tauri::AppHandle,
    paths: Vec<String>,
) -> Result<ImportScanResult, String> {
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || scan_for_import_sync(app_handle, paths))
        .await
        .map_err(|err| err.to_string())?
}

fn scan_for_import_sync(
    app: tauri::AppHandle,
    paths: Vec<String>,
) -> Result<ImportScanResult, String> {
    let conn = open_db(&app)?;
    let progress_item_id = "import-scan".to_string();
    let _ = app.emit(
        "import-scan-progress",
        OperationProgress {
            item_id: progress_item_id.clone(),
            status: "pending".to_string(),
            message: Some("Collecting ebook files...".to_string()),
            current: 0,
            total: 0,
        },
    );

    // Collect all supported ebook files from paths
    let mut files_to_scan: Vec<std::path::PathBuf> = Vec::new();
    for path_str in &paths {
        let path = std::path::Path::new(path_str);
        if path.is_file() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            if ext == "epub" || ext == "pdf" || ext == "mobi" {
                files_to_scan.push(path.to_path_buf());
            }
        } else if path.is_dir() {
            for entry in WalkDir::new(path).into_iter().filter_map(|e| e.ok()) {
                if entry.file_type().is_file() {
                    let ext = entry
                        .path()
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_lowercase();
                    if ext == "epub" || ext == "pdf" || ext == "mobi" {
                        files_to_scan.push(entry.path().to_path_buf());
                    }
                }
            }
        }
    }
    let total_files = files_to_scan.len();
    let _ = app.emit(
        "import-scan-progress",
        OperationProgress {
            item_id: progress_item_id.clone(),
            status: "processing".to_string(),
            message: Some(format!("Found {} files. Reading metadata...", total_files)),
            current: 0,
            total: total_files,
        },
    );

    // Query existing file hashes for duplicate detection
    let mut existing_hashes: std::collections::HashMap<String, (String, String)> =
        std::collections::HashMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT f.sha256, i.id, COALESCE(i.title, '') FROM files f \
         JOIN items i ON f.item_id = i.id \
         WHERE f.sha256 IS NOT NULL AND f.status = 'active'",
            )
            .map_err(|err| err.to_string())?;
        let rows = stmt
            .query_map(params![], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|err| err.to_string())?;
        for row in rows {
            let (hash, item_id, title) = row.map_err(|err| err.to_string())?;
            existing_hashes.insert(hash, (item_id, title));
        }
    }

    // Query existing title/author/isbn data for metadata matching.
    let mut existing_isbns: std::collections::HashMap<String, (String, String)> =
        std::collections::HashMap::new();
    let mut existing_titles_exact: std::collections::HashMap<
        String,
        Vec<(String, String, Vec<String>)>,
    > = std::collections::HashMap::new();
    let mut existing_titles_normalized: std::collections::HashMap<
        String,
        Vec<(String, String, Vec<String>)>,
    > = std::collections::HashMap::new();
    let mut existing_filename_titles_normalized: std::collections::HashMap<
        String,
        Vec<(String, String, Vec<String>)>,
    > = std::collections::HashMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT i.id, COALESCE(i.title, ''), \
         COALESCE(GROUP_CONCAT(DISTINCT a.name), ''), \
         COALESCE(GROUP_CONCAT(DISTINCT identifiers.value), '') \
         FROM items i \
         LEFT JOIN item_authors ia ON ia.item_id = i.id \
         LEFT JOIN authors a ON a.id = ia.author_id \
         LEFT JOIN identifiers ON identifiers.item_id = i.id \
         GROUP BY i.id",
            )
            .map_err(|err| err.to_string())?;
        let rows = stmt
            .query_map(params![], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|err| err.to_string())?;
        for row in rows {
            let (item_id, title, authors, identifiers) = row.map_err(|err| err.to_string())?;
            let display_title = title.trim().to_string();
            let title_exact = title.trim().to_lowercase();

            let author_list: Vec<String> = authors
                .split(',')
                .map(|author| author.trim())
                .filter(|author| !author.is_empty())
                .map(|author| author.to_string())
                .collect();

            if !title_exact.is_empty() {
                let entry = (item_id.clone(), display_title.clone(), author_list.clone());
                existing_titles_exact
                    .entry(title_exact)
                    .or_default()
                    .push(entry);
            }

            let title_normalized = normalize_title_for_matching(&title);
            if !title_normalized.is_empty() {
                let entry = (item_id.clone(), display_title.clone(), author_list.clone());
                existing_titles_normalized
                    .entry(title_normalized)
                    .or_default()
                    .push(entry);
            }

            for raw_identifier in identifiers.split(',') {
                if let Some(normalized) = normalize_isbn(raw_identifier.trim()) {
                    existing_isbns.insert(normalized, (item_id.clone(), display_title.clone()));
                }
            }
        }
    }

    // Also index normalized existing file names to catch duplicates with poor embedded metadata.
    {
        let mut stmt = conn
            .prepare(
                "SELECT i.id, COALESCE(i.title, ''), COALESCE(f.path, ''), \
         COALESCE(GROUP_CONCAT(DISTINCT a.name), '') \
         FROM files f \
         JOIN items i ON i.id = f.item_id \
         LEFT JOIN item_authors ia ON ia.item_id = i.id \
         LEFT JOIN authors a ON a.id = ia.author_id \
         WHERE f.status = 'active' \
         GROUP BY f.id",
            )
            .map_err(|err| err.to_string())?;
        let rows = stmt
            .query_map(params![], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|err| err.to_string())?;

        for row in rows {
            let (item_id, item_title, file_path, authors) = row.map_err(|err| err.to_string())?;
            let normalized_filename = normalize_filename_title_for_matching(&file_path);
            if normalized_filename.is_empty() {
                continue;
            }

            let author_list: Vec<String> = authors
                .split(',')
                .map(|author| author.trim())
                .filter(|author| !author.is_empty())
                .map(|author| author.to_string())
                .collect();

            existing_filename_titles_normalized
                .entry(normalized_filename)
                .or_default()
                .push((item_id, item_title, author_list));
        }
    }

    let mut new_books: Vec<ImportCandidate> = Vec::new();
    let mut duplicates: Vec<ImportDuplicate> = Vec::new();

    for (index, file_path) in files_to_scan.into_iter().enumerate() {
        let path_str = file_path.to_string_lossy().to_string();
        let filename = file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let _ = app.emit(
            "import-scan-progress",
            OperationProgress {
                item_id: progress_item_id.clone(),
                status: "processing".to_string(),
                message: Some(filename.clone()),
                current: index + 1,
                total: total_files,
            },
        );
        let extension = file_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();

        // Get file size
        let size_bytes = std::fs::metadata(&file_path)
            .map(|m| m.len() as i64)
            .unwrap_or(0);

        // Compute SHA256 hash
        let hash = match hash_file(&file_path) {
            Ok(h) => h,
            Err(err) => {
                log::warn!("Failed to hash file {}: {}", path_str, err);
                continue;
            }
        };

        // Extract metadata
        let metadata = extract_metadata_for_import(&file_path, &extension);

        // Check if has cover
        let has_cover = check_has_embedded_cover(&file_path, &extension);

        let id = Uuid::new_v4().to_string();

        // Check for hash duplicate first
        if let Some((matched_item_id, matched_title)) = existing_hashes.get(&hash) {
            let existing_formats = get_item_formats(&conn, matched_item_id)?;
            duplicates.push(ImportDuplicate {
                id,
                file_path: path_str,
                filename,
                title: metadata.title,
                authors: metadata.authors,
                published_year: metadata.published_year,
                language: metadata.language,
                identifiers: metadata.identifiers,
                hash,
                size_bytes,
                extension,
                has_cover,
                matched_item_id: matched_item_id.clone(),
                matched_item_title: matched_title.clone(),
                match_type: "hash".to_string(),
                existing_formats,
            });
            continue;
        }

        // Check for ISBN duplicate.
        if let Some((matched_item_id, matched_title)) = metadata
            .identifiers
            .iter()
            .filter_map(|identifier| normalize_isbn(identifier))
            .find_map(|isbn| existing_isbns.get(&isbn))
        {
            let existing_formats = get_item_formats(&conn, matched_item_id)?;
            duplicates.push(ImportDuplicate {
                id,
                file_path: path_str,
                filename,
                title: metadata.title,
                authors: metadata.authors,
                published_year: metadata.published_year,
                language: metadata.language,
                identifiers: metadata.identifiers,
                hash,
                size_bytes,
                extension,
                has_cover,
                matched_item_id: matched_item_id.clone(),
                matched_item_title: matched_title.clone(),
                match_type: "isbn".to_string(),
                existing_formats,
            });
            continue;
        }

        // Check for title+author duplicate (exact + normalized).
        if let Some(title_value) = metadata.title.as_ref() {
            let title_clean = title_value.trim().to_lowercase();
            if !title_clean.is_empty() {
                if let Some(entries) = existing_titles_exact.get(&title_clean) {
                    if let Some((matched_item_id, matched_title, _)) =
                        entries.iter().find(|(_, _, lib_authors)| {
                            authors_match_fuzzy(lib_authors, &metadata.authors)
                        })
                    {
                        let existing_formats = get_item_formats(&conn, matched_item_id)?;
                        duplicates.push(ImportDuplicate {
                            id,
                            file_path: path_str,
                            filename,
                            title: metadata.title,
                            authors: metadata.authors,
                            published_year: metadata.published_year,
                            language: metadata.language,
                            identifiers: metadata.identifiers,
                            hash,
                            size_bytes,
                            extension,
                            has_cover,
                            matched_item_id: matched_item_id.clone(),
                            matched_item_title: matched_title.clone(),
                            match_type: "title_author".to_string(),
                            existing_formats,
                        });
                        continue;
                    }
                }
            }

            let normalized_title = normalize_title_for_matching(title_value);
            if !normalized_title.is_empty() {
                if let Some(entries) = existing_titles_normalized.get(&normalized_title) {
                    if let Some((matched_item_id, matched_title, _)) =
                        entries.iter().find(|(_, _, lib_authors)| {
                            authors_match_fuzzy(lib_authors, &metadata.authors)
                        })
                    {
                        let existing_formats = get_item_formats(&conn, matched_item_id)?;
                        duplicates.push(ImportDuplicate {
                            id,
                            file_path: path_str,
                            filename,
                            title: metadata.title,
                            authors: metadata.authors,
                            published_year: metadata.published_year,
                            language: metadata.language,
                            identifiers: metadata.identifiers,
                            hash,
                            size_bytes,
                            extension,
                            has_cover,
                            matched_item_id: matched_item_id.clone(),
                            matched_item_title: matched_title.clone(),
                            match_type: "title_fuzzy".to_string(),
                            existing_formats,
                        });
                        continue;
                    }
                }
            }
        }

        // Check for filename+author duplicate when metadata title is missing/noisy.
        let normalized_file_title = normalize_filename_title_for_matching(&path_str);
        if !normalized_file_title.is_empty() {
            if let Some(entries) = existing_filename_titles_normalized.get(&normalized_file_title) {
                if let Some((matched_item_id, matched_title, _)) = entries
                    .iter()
                    .find(|(_, _, lib_authors)| authors_match_fuzzy(lib_authors, &metadata.authors))
                {
                    let existing_formats = get_item_formats(&conn, matched_item_id)?;
                    duplicates.push(ImportDuplicate {
                        id,
                        file_path: path_str,
                        filename,
                        title: metadata.title,
                        authors: metadata.authors,
                        published_year: metadata.published_year,
                        language: metadata.language,
                        identifiers: metadata.identifiers,
                        hash,
                        size_bytes,
                        extension,
                        has_cover,
                        matched_item_id: matched_item_id.clone(),
                        matched_item_title: matched_title.clone(),
                        match_type: "filename_author".to_string(),
                        existing_formats,
                    });
                    continue;
                }
            }
        }

        // It's a new book
        new_books.push(ImportCandidate {
            id,
            file_path: path_str,
            filename,
            title: metadata.title,
            authors: metadata.authors,
            published_year: metadata.published_year,
            language: metadata.language,
            identifiers: metadata.identifiers,
            hash,
            size_bytes,
            extension,
            has_cover,
        });
    }
    let _ = app.emit(
        "import-scan-progress",
        OperationProgress {
            item_id: progress_item_id,
            status: "done".to_string(),
            message: Some(format!(
                "Scan complete: {} new, {} duplicates",
                new_books.len(),
                duplicates.len()
            )),
            current: total_files,
            total: total_files,
        },
    );

    Ok(ImportScanResult {
        new_books,
        duplicates,
    })
}

fn get_item_formats(conn: &Connection, item_id: &str) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT DISTINCT UPPER(extension) FROM files WHERE item_id = ?1 AND status = 'active'",
        )
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![item_id], |row| row.get::<_, String>(0))
        .map_err(|err| err.to_string())?;

    let mut formats = Vec::new();
    for row in rows {
        formats.push(row.map_err(|err| err.to_string())?);
    }
    Ok(formats)
}

struct ImportMetadata {
    title: Option<String>,
    authors: Vec<String>,
    published_year: Option<i64>,
    language: Option<String>,
    identifiers: Vec<String>,
}

fn extract_metadata_for_import(path: &std::path::Path, _extension: &str) -> ImportMetadata {
    match extract_metadata(path) {
        Ok(meta) => ImportMetadata {
            title: meta
                .title
                .and_then(|title| {
                    let trimmed = title.trim().to_string();
                    if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed)
                    }
                })
                .or_else(|| infer_title_from_filename(path)),
            authors: meta.authors,
            published_year: meta.published_year,
            language: meta.language,
            identifiers: meta.identifiers,
        },
        Err(_) => ImportMetadata {
            title: infer_title_from_filename(path),
            authors: vec![],
            published_year: None,
            language: None,
            identifiers: vec![],
        },
    }
}

fn infer_title_from_filename(path: &std::path::Path) -> Option<String> {
    let raw = path.file_stem().and_then(|name| name.to_str())?;
    let cleaned = raw
        .trim_end_matches(".kepub")
        .replace('_', " ")
        .replace('-', " ")
        .trim()
        .to_string();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn normalize_filename_title_for_matching(path_or_name: &str) -> String {
    let filename = std::path::Path::new(path_or_name)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path_or_name);
    let stem = std::path::Path::new(filename)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or(filename)
        .trim_end_matches(".kepub");
    let cleaned = stem.replace('_', " ").replace('-', " ");
    normalize_title_for_matching(&cleaned)
}

fn check_has_embedded_cover(path: &std::path::Path, extension: &str) -> bool {
    if extension == "epub" {
        // Try to detect cover by parsing OPF
        if let Ok(meta) = crate::parser::epub::parse_epub(path) {
            return meta.cover_image.is_some();
        }
    }
    // PDFs don't typically have embedded covers we can easily detect
    false
}

#[tauri::command]
async fn import_books(
    app: tauri::AppHandle,
    request: ImportRequest,
) -> Result<OperationStats, String> {
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || import_books_sync(app_handle, request))
        .await
        .map_err(|err| err.to_string())?
}

fn import_books_sync(
    app: tauri::AppHandle,
    request: ImportRequest,
) -> Result<OperationStats, String> {
    let conn = open_db(&app)?;

    // Build lookup of candidates by ID
    let candidates_by_id: std::collections::HashMap<String, &ImportCandidateInput> = request
        .candidates
        .iter()
        .map(|c| (c.id.clone(), c))
        .collect();

    let total = request.new_book_ids.len() + request.duplicate_actions.len();
    let mut stats = OperationStats {
        total,
        processed: 0,
        skipped: 0,
        errors: 0,
    };

    let mut current = 0;

    // Process new books
    for book_id in &request.new_book_ids {
        current += 1;
        if let Some(candidate) = candidates_by_id.get(book_id) {
            let _ = app.emit(
                "import-progress",
                OperationProgress {
                    item_id: book_id.clone(),
                    status: "processing".to_string(),
                    message: Some(candidate.filename.clone()),
                    current,
                    total,
                },
            );

            match import_new_book(&conn, &app, candidate, &request) {
                Ok(_) => {
                    stats.processed += 1;
                    let _ = app.emit(
                        "import-progress",
                        OperationProgress {
                            item_id: book_id.clone(),
                            status: "done".to_string(),
                            message: None,
                            current,
                            total,
                        },
                    );
                }
                Err(err) => {
                    stats.errors += 1;
                    log::error!("Failed to import {}: {}", candidate.filename, err);
                    let _ = app.emit(
                        "import-progress",
                        OperationProgress {
                            item_id: book_id.clone(),
                            status: "error".to_string(),
                            message: Some(err),
                            current,
                            total,
                        },
                    );
                }
            }
        } else {
            stats.skipped += 1;
            let _ = app.emit(
                "import-progress",
                OperationProgress {
                    item_id: book_id.clone(),
                    status: "skipped".to_string(),
                    message: Some("Candidate not found".to_string()),
                    current,
                    total,
                },
            );
        }
    }

    // Process duplicates based on action
    for (dup_id, action) in &request.duplicate_actions {
        current += 1;
        if let Some(candidate) = candidates_by_id.get(dup_id) {
            let item_id = match &candidate.matched_item_id {
                Some(id) => id.clone(),
                None => {
                    stats.skipped += 1;
                    let _ = app.emit(
                        "import-progress",
                        OperationProgress {
                            item_id: dup_id.clone(),
                            status: "skipped".to_string(),
                            message: Some("No matched item ID".to_string()),
                            current,
                            total,
                        },
                    );
                    continue;
                }
            };

            let _ = app.emit(
                "import-progress",
                OperationProgress {
                    item_id: dup_id.clone(),
                    status: "processing".to_string(),
                    message: Some(format!("{}: {}", action, candidate.filename)),
                    current,
                    total,
                },
            );

            let result = match action.as_str() {
                "skip" => {
                    stats.skipped += 1;
                    let _ = app.emit(
                        "import-progress",
                        OperationProgress {
                            item_id: dup_id.clone(),
                            status: "skipped".to_string(),
                            message: None,
                            current,
                            total,
                        },
                    );
                    continue;
                }
                "replace" => replace_file_for_item(&conn, &app, &item_id, candidate, &request),
                "add" | "add-format" => {
                    add_file_to_item(&conn, &app, &item_id, candidate, &request)
                }
                _ => {
                    stats.skipped += 1;
                    let _ = app.emit(
                        "import-progress",
                        OperationProgress {
                            item_id: dup_id.clone(),
                            status: "skipped".to_string(),
                            message: Some(format!("Unknown action: {}", action)),
                            current,
                            total,
                        },
                    );
                    continue;
                }
            };

            match result {
                Ok(_) => {
                    stats.processed += 1;
                    let _ = app.emit(
                        "import-progress",
                        OperationProgress {
                            item_id: dup_id.clone(),
                            status: "done".to_string(),
                            message: None,
                            current,
                            total,
                        },
                    );
                }
                Err(err) => {
                    stats.errors += 1;
                    log::error!(
                        "Failed to process duplicate {}: {}",
                        candidate.filename,
                        err
                    );
                    let _ = app.emit(
                        "import-progress",
                        OperationProgress {
                            item_id: dup_id.clone(),
                            status: "error".to_string(),
                            message: Some(err),
                            current,
                            total,
                        },
                    );
                }
            }
        } else {
            stats.skipped += 1;
            let _ = app.emit(
                "import-progress",
                OperationProgress {
                    item_id: dup_id.clone(),
                    status: "skipped".to_string(),
                    message: Some("Candidate not found".to_string()),
                    current,
                    total,
                },
            );
        }
    }

    let _ = app.emit("import-complete", stats.clone());
    Ok(stats)
}

fn import_new_book(
    conn: &Connection,
    app: &tauri::AppHandle,
    candidate: &ImportCandidateInput,
    request: &ImportRequest,
) -> Result<(), String> {
    let now = chrono::Utc::now().timestamp_millis();
    let item_id = Uuid::new_v4().to_string();
    let file_id = Uuid::new_v4().to_string();

    // Compute target path
    let target_path =
        compute_import_target_path(&request.library_root, &request.template, candidate)?;
    let target_dir = std::path::Path::new(&target_path)
        .parent()
        .ok_or_else(|| "Invalid target path".to_string())?;
    std::fs::create_dir_all(target_dir).map_err(|err| err.to_string())?;

    // Copy or move file
    if request.mode == "move" {
        // Try rename first, fallback to copy+delete for cross-filesystem moves
        if std::fs::rename(&candidate.file_path, &target_path).is_err() {
            std::fs::copy(&candidate.file_path, &target_path).map_err(|err| err.to_string())?;
            std::fs::remove_file(&candidate.file_path).map_err(|err| err.to_string())?;
        }
    } else {
        std::fs::copy(&candidate.file_path, &target_path).map_err(|err| err.to_string())?;
    }

    // Create item record
    let title = candidate.title.clone().unwrap_or_else(|| {
        std::path::Path::new(&candidate.file_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.replace('_', " "))
            .unwrap_or_else(|| "Unknown".to_string())
    });

    conn.execute(
    "INSERT INTO items (id, title, published_year, language, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
    params![item_id, title, candidate.published_year, candidate.language, now],
  )
  .map_err(|err| err.to_string())?;

    // Get file metadata for the new file
    let file_metadata = std::fs::metadata(&target_path).map_err(|err| err.to_string())?;
    let size_bytes = file_metadata.len() as i64;
    let modified_at = file_metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(now);

    let filename = std::path::Path::new(&target_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();

    // Create file record
    conn.execute(
    "INSERT INTO files (id, item_id, path, filename, extension, size_bytes, sha256, hash_algo, modified_at, created_at, updated_at, status) \
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'sha256', ?8, ?9, ?9, 'active')",
    params![file_id, item_id, target_path, filename, candidate.extension, size_bytes, candidate.hash, modified_at, now],
  )
  .map_err(|err| err.to_string())?;

    // Create author records
    for author_name in &candidate.authors {
        let author_id = get_or_create_author(conn, author_name, now)?;
        conn.execute(
            "INSERT OR IGNORE INTO item_authors (item_id, author_id) VALUES (?1, ?2)",
            params![item_id, author_id],
        )
        .map_err(|err| err.to_string())?;
    }

    // Create identifier records
    for identifier in &candidate.identifiers {
        let (id_type, id_value) = parse_identifier(identifier);
        let identifier_id = Uuid::new_v4().to_string();
        conn.execute(
      "INSERT INTO identifiers (id, item_id, type, value, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
      params![identifier_id, item_id, id_type, id_value, now],
    )
    .map_err(|err| err.to_string())?;
    }

    // Seed cover from EPUB when missing (more robust than import-time has_cover flag).
    if candidate.extension.eq_ignore_ascii_case("epub")
        || candidate.extension.eq_ignore_ascii_case(".epub")
    {
        let _ = maybe_seed_embedded_cover_for_item(app, conn, &item_id, now);
    }

    Ok(())
}

fn replace_file_for_item(
    conn: &Connection,
    app: &tauri::AppHandle,
    item_id: &str,
    candidate: &ImportCandidateInput,
    request: &ImportRequest,
) -> Result<(), String> {
    let now = chrono::Utc::now().timestamp_millis();

    // Compute target path using existing item metadata
    let target_path = compute_import_target_path_for_existing(
        conn,
        &request.library_root,
        &request.template,
        item_id,
        candidate,
    )?;
    let target_dir = std::path::Path::new(&target_path)
        .parent()
        .ok_or_else(|| "Invalid target path".to_string())?;
    std::fs::create_dir_all(target_dir).map_err(|err| err.to_string())?;

    // Find existing file with same extension to replace
    let existing_file: Option<(String, String)> = conn
    .query_row(
      "SELECT id, path FROM files WHERE item_id = ?1 AND LOWER(extension) = ?2 AND status = 'active' LIMIT 1",
      params![item_id, candidate.extension.to_lowercase()],
      |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .map_err(|err| err.to_string())?;

    // Copy or move new file to target
    if request.mode == "move" {
        if std::fs::rename(&candidate.file_path, &target_path).is_err() {
            std::fs::copy(&candidate.file_path, &target_path).map_err(|err| err.to_string())?;
            std::fs::remove_file(&candidate.file_path).map_err(|err| err.to_string())?;
        }
    } else {
        std::fs::copy(&candidate.file_path, &target_path).map_err(|err| err.to_string())?;
    }

    // Get file metadata
    let file_metadata = std::fs::metadata(&target_path).map_err(|err| err.to_string())?;
    let size_bytes = file_metadata.len() as i64;
    let modified_at = file_metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(now);

    let filename = std::path::Path::new(&target_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();

    if let Some((existing_file_id, existing_path)) = existing_file {
        // Mark old file as removed and delete it
        conn.execute(
            "UPDATE files SET status = 'removed', updated_at = ?1 WHERE id = ?2",
            params![now, existing_file_id],
        )
        .map_err(|err| err.to_string())?;

        // Try to delete old file (ignore errors - file might be missing)
        let _ = std::fs::remove_file(&existing_path);

        // Create new file record
        let file_id = Uuid::new_v4().to_string();
        conn.execute(
      "INSERT INTO files (id, item_id, path, filename, extension, size_bytes, sha256, hash_algo, modified_at, created_at, updated_at, status) \
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'sha256', ?8, ?9, ?9, 'active')",
      params![file_id, item_id, target_path, filename, candidate.extension, size_bytes, candidate.hash, modified_at, now],
    )
    .map_err(|err| err.to_string())?;
    } else {
        // No existing file with this extension, just add as new file
        let file_id = Uuid::new_v4().to_string();
        conn.execute(
      "INSERT INTO files (id, item_id, path, filename, extension, size_bytes, sha256, hash_algo, modified_at, created_at, updated_at, status) \
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'sha256', ?8, ?9, ?9, 'active')",
      params![file_id, item_id, target_path, filename, candidate.extension, size_bytes, candidate.hash, modified_at, now],
    )
    .map_err(|err| err.to_string())?;
    }

    if candidate.extension.eq_ignore_ascii_case("epub")
        || candidate.extension.eq_ignore_ascii_case(".epub")
    {
        let _ = maybe_seed_embedded_cover_for_item(app, conn, item_id, now);
    }

    Ok(())
}

fn add_file_to_item(
    conn: &Connection,
    app: &tauri::AppHandle,
    item_id: &str,
    candidate: &ImportCandidateInput,
    request: &ImportRequest,
) -> Result<(), String> {
    let now = chrono::Utc::now().timestamp_millis();

    // Compute target path using existing item metadata
    let target_path = compute_import_target_path_for_existing(
        conn,
        &request.library_root,
        &request.template,
        item_id,
        candidate,
    )?;
    let target_dir = std::path::Path::new(&target_path)
        .parent()
        .ok_or_else(|| "Invalid target path".to_string())?;
    std::fs::create_dir_all(target_dir).map_err(|err| err.to_string())?;

    // Copy or move file
    if request.mode == "move" {
        if std::fs::rename(&candidate.file_path, &target_path).is_err() {
            std::fs::copy(&candidate.file_path, &target_path).map_err(|err| err.to_string())?;
            std::fs::remove_file(&candidate.file_path).map_err(|err| err.to_string())?;
        }
    } else {
        std::fs::copy(&candidate.file_path, &target_path).map_err(|err| err.to_string())?;
    }

    // Get file metadata
    let file_metadata = std::fs::metadata(&target_path).map_err(|err| err.to_string())?;
    let size_bytes = file_metadata.len() as i64;
    let modified_at = file_metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(now);

    let filename = std::path::Path::new(&target_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();

    // Create file record
    let file_id = Uuid::new_v4().to_string();
    conn.execute(
    "INSERT INTO files (id, item_id, path, filename, extension, size_bytes, sha256, hash_algo, modified_at, created_at, updated_at, status) \
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'sha256', ?8, ?9, ?9, 'active')",
    params![file_id, item_id, target_path, filename, candidate.extension, size_bytes, candidate.hash, modified_at, now],
  )
  .map_err(|err| err.to_string())?;

    if candidate.extension.eq_ignore_ascii_case("epub")
        || candidate.extension.eq_ignore_ascii_case(".epub")
    {
        let _ = maybe_seed_embedded_cover_for_item(app, conn, item_id, now);
    }

    Ok(())
}

fn compute_import_target_path(
    library_root: &str,
    template: &str,
    candidate: &ImportCandidateInput,
) -> Result<String, String> {
    let author = candidate
        .authors
        .first()
        .map(|a| sanitize_path_component(a))
        .unwrap_or_else(|| "Unknown Author".to_string());

    let title = candidate
        .title
        .as_ref()
        .map(|t| sanitize_path_component(t))
        .unwrap_or_else(|| "Unknown Title".to_string());

    let year = candidate
        .published_year
        .map(|y| y.to_string())
        .unwrap_or_else(|| "Unknown".to_string());

    let isbn = candidate
        .identifiers
        .iter()
        .find(|id| {
            id.starts_with("ISBN")
                || id
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '-' || c == 'X')
        })
        .map(|id| sanitize_path_component(id))
        .unwrap_or_else(|| "".to_string());

    let ext = &candidate.extension;

    // Replace template placeholders
    let relative_path = template
        .replace("{Author}", &author)
        .replace("{Title}", &title)
        .replace("{Year}", &year)
        .replace("{ISBN}", &isbn)
        .replace("{ext}", ext);

    let full_path = std::path::Path::new(library_root).join(&relative_path);
    Ok(full_path.to_string_lossy().to_string())
}

fn compute_import_target_path_for_existing(
    conn: &Connection,
    library_root: &str,
    template: &str,
    item_id: &str,
    candidate: &ImportCandidateInput,
) -> Result<String, String> {
    // Get existing item metadata
    let (title, published_year): (Option<String>, Option<i64>) = conn
        .query_row(
            "SELECT title, published_year FROM items WHERE id = ?1",
            params![item_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|err| err.to_string())?;

    // Get existing authors
    let mut stmt = conn
        .prepare(
            "SELECT a.name FROM authors a \
       JOIN item_authors ia ON ia.author_id = a.id \
       WHERE ia.item_id = ?1",
        )
        .map_err(|err| err.to_string())?;
    let authors: Vec<String> = stmt
        .query_map(params![item_id], |row| row.get(0))
        .map_err(|err| err.to_string())?
        .filter_map(|r| r.ok())
        .collect();

    // Get existing identifiers
    let mut stmt = conn
        .prepare("SELECT type, value FROM identifiers WHERE item_id = ?1")
        .map_err(|err| err.to_string())?;
    let identifiers: Vec<String> = stmt
        .query_map(params![item_id], |row| {
            let id_type: String = row.get(0)?;
            let id_value: String = row.get(1)?;
            Ok(format!("{}:{}", id_type, id_value))
        })
        .map_err(|err| err.to_string())?
        .filter_map(|r| r.ok())
        .collect();

    let author = authors
        .first()
        .map(|a| sanitize_path_component(a))
        .unwrap_or_else(|| "Unknown Author".to_string());

    let title_str = title
        .as_ref()
        .map(|t| sanitize_path_component(t))
        .unwrap_or_else(|| "Unknown Title".to_string());

    let year = published_year
        .map(|y| y.to_string())
        .unwrap_or_else(|| "Unknown".to_string());

    let isbn = identifiers
        .iter()
        .find(|id| id.starts_with("ISBN"))
        .and_then(|id| id.split(':').nth(1))
        .map(|v| sanitize_path_component(v))
        .unwrap_or_else(|| "".to_string());

    let ext = &candidate.extension;

    // Replace template placeholders
    let relative_path = template
        .replace("{Author}", &author)
        .replace("{Title}", &title_str)
        .replace("{Year}", &year)
        .replace("{ISBN}", &isbn)
        .replace("{ext}", ext);

    let full_path = std::path::Path::new(library_root).join(&relative_path);
    Ok(full_path.to_string_lossy().to_string())
}

fn sanitize_path_component(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c == '/'
                || c == '\\'
                || c == ':'
                || c == '*'
                || c == '?'
                || c == '"'
                || c == '<'
                || c == '>'
                || c == '|'
            {
                '_'
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn normalize_and_dedupe_authors(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, created_at \
             FROM authors \
             ORDER BY created_at ASC, name COLLATE NOCASE ASC, id ASC",
        )
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|err| err.to_string())?;

    let mut by_key: std::collections::BTreeMap<String, Vec<(String, String, i64)>> =
        std::collections::BTreeMap::new();
    for row in rows {
        let (id, name, created_at) = row.map_err(|err| err.to_string())?;
        let normalized_name = normalize_author_key(&name);
        if normalized_name.is_empty() {
            continue;
        }
        conn.execute(
            "UPDATE authors SET normalized_name = ?1 WHERE id = ?2 AND (normalized_name IS NULL OR normalized_name != ?1)",
            params![normalized_name, id],
        )
        .map_err(|err| err.to_string())?;
        by_key
            .entry(normalized_name)
            .or_default()
            .push((id, name, created_at));
    }

    let now = chrono::Utc::now().timestamp_millis();
    for (normalized_name, group) in by_key {
        if group.is_empty() {
            continue;
        }

        let mut canonical = &group[0];
        for candidate in group.iter().skip(1) {
            let candidate_name_len = normalize_ws(&candidate.1).len();
            let canonical_name_len = normalize_ws(&canonical.1).len();
            let candidate_better_name = candidate_name_len > canonical_name_len;
            let same_name_quality = candidate_name_len == canonical_name_len;
            let candidate_older = candidate.2 < canonical.2;
            if candidate_better_name || (same_name_quality && candidate_older) {
                canonical = candidate;
            }
        }

        let canonical_id = canonical.0.clone();
        let canonical_name = canonical.1.clone();
        conn.execute(
            "UPDATE authors SET name = ?1, normalized_name = ?2, updated_at = ?3 WHERE id = ?4",
            params![canonical_name, normalized_name, now, canonical_id],
        )
        .map_err(|err| err.to_string())?;

        for duplicate in group {
            let duplicate_id = duplicate.0;
            if duplicate_id == canonical_id {
                continue;
            }
            conn.execute(
                "INSERT OR IGNORE INTO item_authors (item_id, author_id, role, ord) \
                 SELECT item_id, ?1, role, ord FROM item_authors WHERE author_id = ?2",
                params![canonical_id, duplicate_id],
            )
            .map_err(|err| err.to_string())?;
            conn.execute(
                "DELETE FROM item_authors WHERE author_id = ?1",
                params![duplicate_id],
            )
            .map_err(|err| err.to_string())?;
            conn.execute("DELETE FROM authors WHERE id = ?1", params![duplicate_id])
                .map_err(|err| err.to_string())?;
        }
    }

    conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_authors_normalized_name_unique ON authors(normalized_name)",
        params![],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

fn get_or_create_author(conn: &Connection, name: &str, now: i64) -> Result<String, String> {
    let cleaned_name = normalize_ws(name);
    if cleaned_name.is_empty() {
        return Err("Author name cannot be empty.".to_string());
    }
    let normalized_name = normalize_author_key(&cleaned_name);
    let existing_id: Option<String> = if normalized_name.is_empty() {
        conn.query_row(
            "SELECT id FROM authors WHERE name = ?1 LIMIT 1",
            params![cleaned_name],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?
    } else {
        conn.query_row(
            "SELECT id FROM authors WHERE normalized_name = ?1 LIMIT 1",
            params![normalized_name],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?
    };

    match existing_id {
        Some(id) => {
            if !normalized_name.is_empty() {
                conn.execute(
                    "UPDATE authors SET normalized_name = ?1, updated_at = ?2 WHERE id = ?3 AND (normalized_name IS NULL OR normalized_name != ?1)",
                    params![normalized_name, now, id],
                )
                .map_err(|err| err.to_string())?;
            }
            Ok(id)
        }
        None => {
            let new_id = Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO authors (id, name, normalized_name, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![new_id, cleaned_name, normalized_name, now, now],
            )
            .map_err(|err| err.to_string())?;
            Ok(new_id)
        }
    }
}

fn parse_identifier(identifier: &str) -> (String, String) {
    // Check for common identifier formats
    let normalized = normalize_isbn(identifier);

    if let Some(ref value) = normalized {
        if value.len() == 13 {
            return ("ISBN13".to_string(), value.clone());
        } else if value.len() == 10 {
            return ("ISBN10".to_string(), value.clone());
        }
    }

    // Check for URN format (urn:isbn:... or similar)
    if identifier.to_lowercase().starts_with("urn:isbn:") {
        let value = identifier[9..].to_string();
        return if value.len() == 13 {
            ("ISBN13".to_string(), value)
        } else if value.len() == 10 {
            ("ISBN10".to_string(), value)
        } else {
            ("OTHER".to_string(), value)
        };
    }

    // Check for colon-separated format (TYPE:value)
    if let Some(idx) = identifier.find(':') {
        let id_type = identifier[..idx].to_uppercase();
        let value = identifier[idx + 1..].to_string();
        return (id_type, value);
    }

    // Default: store as OTHER
    ("OTHER".to_string(), identifier.to_string())
}

#[tauri::command]
fn close_splashscreen(app: tauri::AppHandle) -> Result<(), String> {
    // Close the splash screen
    if let Some(splash) = app.get_webview_window("splashscreen") {
        let _ = splash.close();
    }

    // Show the main window
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.show();
        let _ = main.set_focus();
    }

    Ok(())
}

#[tauri::command]
fn upload_cover(app: tauri::AppHandle, item_id: String, path: String) -> Result<(), String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let bytes = std::fs::read(&path).map_err(|err| err.to_string())?;
    let extension = std::path::Path::new(&path)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("png")
        .to_string();

    save_cover(
        &app, &conn, &item_id, bytes, &extension, now, "manual", None,
    )?;
    let queued_cover_changes = queue_epub_cover_changes_for_item(&conn, &item_id, now)?;
    log::info!(
        "queued epub cover changes after manual cover upload for {}: {}",
        item_id,
        queued_cover_changes
    );

    Ok(())
}

#[tauri::command]
async fn remove_cover(app: tauri::AppHandle, item_id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || remove_cover_sync(&app, &item_id))
        .await
        .map_err(|err| err.to_string())?
}

fn remove_cover_sync(app: &tauri::AppHandle, item_id: &str) -> Result<(), String> {
    let _execution = CHANGE_EXECUTION.lock().map_err(|err| err.to_string())?;
    let mut conn = open_db(app)?;
    let tx = conn.transaction().map_err(|err| err.to_string())?;
    let cover_paths = {
        let mut stmt = tx
            .prepare("SELECT local_path FROM covers WHERE item_id = ?1 AND local_path IS NOT NULL")
            .map_err(|err| err.to_string())?;
        let rows = stmt
            .query_map(params![item_id], |row| row.get::<_, String>(0))
            .map_err(|err| err.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|err| err.to_string())?
    };

    tx.execute("DELETE FROM covers WHERE item_id = ?1", params![item_id])
        .map_err(|err| err.to_string())?;
    tx.execute(
        "UPDATE pending_changes
         SET changes_json = json_remove(changes_json, '$.apply_cover')
         WHERE file_id IN (SELECT id FROM files WHERE item_id = ?1)
           AND status = 'pending' AND type = 'epub_meta'
           AND json_extract(changes_json, '$.apply_cover') = 1",
        params![item_id],
    )
    .map_err(|err| err.to_string())?;
    let now = chrono::Utc::now().timestamp_millis();
    for (file_id, path) in get_active_epub_file_records(&tx, item_id)? {
        queue_pending_change(
            &tx,
            &file_id,
            "epub_cover",
            Some(&path),
            None,
            Some(r#"{"remove":true}"#),
            now,
            true,
        )?;
    }
    tx.commit().map_err(|err| err.to_string())?;

    for path in cover_paths {
        if path.trim().is_empty() {
            continue;
        }
        if let Err(err) = std::fs::remove_file(&path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                log::warn!("failed to remove cover file {}: {}", path, err);
            }
        }
    }

    Ok(())
}

fn extract_embedded_cover_for_item(
    conn: &Connection,
    item_id: &str,
) -> Result<Option<(Vec<u8>, String)>, String> {
    let mut stmt = conn
    .prepare(
      "SELECT path FROM files WHERE item_id = ?1 AND status = 'active' AND LOWER(extension) IN ('.epub', 'epub') ORDER BY id",
    )
    .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![item_id], |row| row.get::<_, String>(0))
        .map_err(|err| err.to_string())?;

    let mut found_epub = false;
    for row in rows {
        let path = row.map_err(|err| err.to_string())?;
        found_epub = true;
        let candidates = extract_epub_cover_candidates(std::path::Path::new(&path))?;
        if let Some(candidate) = candidates.first() {
            let extension = std::path::Path::new(&candidate.path)
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("jpg")
                .to_string();
            return Ok(Some((candidate.bytes.clone(), extension)));
        }
    }

    if !found_epub {
        return Err("No EPUB file found for this item.".to_string());
    }
    Ok(None)
}

#[tauri::command]
fn use_embedded_cover(app: tauri::AppHandle, item_id: String) -> Result<(), String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let Some((bytes, extension)) = extract_embedded_cover_for_item(&conn, &item_id)? else {
        return Err("No embedded cover found in EPUB files.".to_string());
    };

    save_cover(
        &app, &conn, &item_id, bytes, &extension, now, "embedded", None,
    )?;
    let queued_cover_changes = queue_epub_cover_changes_for_item(&conn, &item_id, now)?;
    log::info!(
        "queued epub cover changes after embedded cover update for {}: {}",
        item_id,
        queued_cover_changes
    );

    Ok(())
}

#[tauri::command]
fn use_embedded_cover_from_bytes(
    app: tauri::AppHandle,
    item_id: String,
    bytes: Vec<u8>,
    mime: String,
) -> Result<(), String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let extension = match mime.to_lowercase().as_str() {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "jpg",
    };
    save_cover(
        &app, &conn, &item_id, bytes, extension, now, "embedded", None,
    )?;
    let queued_cover_changes = queue_epub_cover_changes_for_item(&conn, &item_id, now)?;
    log::info!(
        "queued epub cover changes after embedded cover selection for {}: {}",
        item_id,
        queued_cover_changes
    );
    Ok(())
}

#[tauri::command]
fn get_embedded_cover_preview(
    app: tauri::AppHandle,
    item_id: String,
) -> Result<Option<CoverBlob>, String> {
    let conn = open_db(&app)?;
    let Some((bytes, extension)) = extract_embedded_cover_for_item(&conn, &item_id)? else {
        return Ok(None);
    };
    let mime = match extension.to_lowercase().as_str() {
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => "image/jpeg",
    };
    Ok(Some(CoverBlob {
        mime: mime.to_string(),
        bytes,
    }))
}

#[tauri::command]
fn list_embedded_cover_candidates(
    app: tauri::AppHandle,
    item_id: String,
) -> Result<Vec<EmbeddedCoverCandidate>, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn
    .prepare(
      "SELECT path FROM files WHERE item_id = ?1 AND status = 'active' AND LOWER(extension) IN ('.epub', 'epub') ORDER BY id",
    )
    .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![item_id], |row| row.get::<_, String>(0))
        .map_err(|err| err.to_string())?;

    let mut found_epub = false;
    let mut candidates = Vec::new();
    for row in rows {
        let path = row.map_err(|err| err.to_string())?;
        found_epub = true;
        let mut file_candidates = extract_epub_cover_candidates(std::path::Path::new(&path))?;
        candidates.append(&mut file_candidates);
    }
    if !found_epub {
        return Err("No EPUB file found for this item.".to_string());
    }
    candidates.sort_by(|a, b| b.score.cmp(&a.score));
    Ok(candidates)
}

#[tauri::command]
fn get_organizer_settings(app: tauri::AppHandle) -> Result<OrganizerSettings, String> {
    let conn = open_db(&app)?;
    let row: Option<(Option<String>, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT library_root, mode, template FROM organizer_settings WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|err| err.to_string())?;
    let (library_root, mode, template) = match row {
        Some(value) => value,
        None => (None, None, None),
    };
    Ok(OrganizerSettings {
        library_root,
        mode: mode.unwrap_or_else(|| "copy".to_string()),
        template: template
            .unwrap_or_else(|| "{Author}/{Title} ({Year}) [{ISBN13}].{ext}".to_string()),
    })
}

#[tauri::command]
fn set_organizer_settings(
    app: tauri::AppHandle,
    settings: OrganizerSettings,
) -> Result<(), String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    conn.execute(
    "INSERT INTO organizer_settings (id, library_root, mode, template, updated_at) \
     VALUES (1, ?1, ?2, ?3, ?4) \
     ON CONFLICT(id) DO UPDATE SET library_root = excluded.library_root, mode = excluded.mode, template = excluded.template, updated_at = excluded.updated_at",
    params![settings.library_root, settings.mode, settings.template, now],
  )
  .map_err(|err| err.to_string())?;
    Ok(())
}

fn default_metadata_sources() -> Vec<MetadataSourceSetting> {
    vec![
        MetadataSourceSetting {
            id: "open-library".to_string(),
            label: "Open Library".to_string(),
            enabled: true,
            source_type: "builtin".to_string(),
            endpoint: Some("https://openlibrary.org".to_string()),
        },
        MetadataSourceSetting {
            id: "google-books".to_string(),
            label: "Google Books".to_string(),
            enabled: true,
            source_type: "builtin".to_string(),
            endpoint: Some("https://www.googleapis.com/books/v1".to_string()),
        },
        MetadataSourceSetting {
            id: "apple-books".to_string(),
            label: "Apple Books".to_string(),
            enabled: true,
            source_type: "builtin".to_string(),
            endpoint: Some("https://itunes.apple.com".to_string()),
        },
        MetadataSourceSetting {
            id: "wikidata".to_string(),
            label: "Wikidata".to_string(),
            enabled: true,
            source_type: "builtin".to_string(),
            endpoint: Some("https://www.wikidata.org/w/api.php".to_string()),
        },
        MetadataSourceSetting {
            id: "wikipedia".to_string(),
            label: "Wikipedia".to_string(),
            enabled: true,
            source_type: "builtin".to_string(),
            endpoint: Some("https://en.wikipedia.org/api/rest_v1".to_string()),
        },
        MetadataSourceSetting {
            id: "isfdb".to_string(),
            label: "ISFDB".to_string(),
            enabled: false,
            source_type: "isfdb".to_string(),
            endpoint: Some("https://www.isfdb.org/cgi-bin/se.cgi".to_string()),
        },
        MetadataSourceSetting {
            id: "internet-archive".to_string(),
            label: "Internet Archive".to_string(),
            enabled: false,
            source_type: "builtin".to_string(),
            endpoint: Some("https://archive.org/advancedsearch.php".to_string()),
        },
        MetadataSourceSetting {
            id: "openbd".to_string(),
            label: "OpenBD (Japan)".to_string(),
            enabled: false,
            source_type: "builtin".to_string(),
            endpoint: Some("https://api.openbd.jp/v1/get".to_string()),
        },
    ]
}

fn normalize_metadata_sources(
    raw_sources: Vec<MetadataSourceSetting>,
) -> Vec<MetadataSourceSetting> {
    let mut by_id: std::collections::HashMap<String, MetadataSourceSetting> =
        std::collections::HashMap::new();
    for source in raw_sources {
        let id = source.id.trim().to_string();
        if id.is_empty() {
            continue;
        }
        by_id.insert(id, source);
    }

    let mut merged: Vec<MetadataSourceSetting> = vec![];
    for default_source in default_metadata_sources() {
        if let Some(mut saved) = by_id.remove(&default_source.id) {
            saved.label = if saved.label.trim().is_empty() {
                default_source.label.clone()
            } else {
                saved.label
            };
            saved.source_type = if saved.source_type.trim().is_empty() {
                default_source.source_type.clone()
            } else {
                saved.source_type
            };
            if saved
                .endpoint
                .as_deref()
                .map(|value| value.trim().is_empty())
                .unwrap_or(true)
            {
                saved.endpoint = default_source.endpoint.clone();
            }
            merged.push(saved);
        } else {
            merged.push(default_source);
        }
    }

    merged
}

fn read_metadata_lookup_settings(conn: &Connection) -> MetadataLookupSettings {
    let raw_sources: Option<String> = conn
        .query_row(
            "SELECT sources_json FROM metadata_lookup_settings WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten();

    let parsed_sources = raw_sources
        .as_deref()
        .and_then(|value| serde_json::from_str::<Vec<MetadataSourceSetting>>(value).ok())
        .unwrap_or_default();

    MetadataLookupSettings {
        sources: normalize_metadata_sources(parsed_sources),
    }
}

fn enabled_metadata_source_ids(settings: &MetadataLookupSettings) -> Vec<String> {
    let mut ids = vec![];
    for source in &settings.sources {
        if source.enabled {
            ids.push(source.id.clone());
        }
    }
  ids
}

fn is_isfdb_source(source: &MetadataSourceSetting) -> bool {
  source.id == "isfdb" || source.source_type.eq_ignore_ascii_case("isfdb")
}

#[tauri::command]
fn get_metadata_lookup_settings(app: tauri::AppHandle) -> Result<MetadataLookupSettings, String> {
    let conn = open_db(&app)?;
    Ok(read_metadata_lookup_settings(&conn))
}

#[tauri::command]
fn set_metadata_lookup_settings(
    app: tauri::AppHandle,
    settings: MetadataLookupSettings,
) -> Result<(), String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let normalized_sources = normalize_metadata_sources(settings.sources);
    let serialized = serde_json::to_string(&normalized_sources).map_err(|err| err.to_string())?;
    conn
    .execute(
      "INSERT INTO metadata_lookup_settings (id, sources_json, updated_at) \
       VALUES (1, ?1, ?2) \
       ON CONFLICT(id) DO UPDATE SET sources_json = excluded.sources_json, updated_at = excluded.updated_at",
      params![serialized, now],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

#[tauri::command]
fn get_latest_organizer_log(app: tauri::AppHandle) -> Result<Option<OrganizerLog>, String> {
    let conn = open_db(&app)?;
    let row: Option<(String, i64, i64, i64, String)> = conn
    .query_row(
      "SELECT id, created_at, processed, errors, entries_json FROM organizer_logs ORDER BY created_at DESC LIMIT 1",
      [],
      |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
    )
    .optional()
    .map_err(|err| err.to_string())?;
    let Some((id, created_at, processed, errors, entries_json)) = row else {
        return Ok(None);
    };
    let entries: Vec<OrganizerLogEntry> = serde_json::from_str(&entries_json).unwrap_or_default();
    Ok(Some(OrganizerLog {
        id,
        created_at,
        processed: processed as usize,
        errors: errors as usize,
        entries,
    }))
}

fn open_db(app: &tauri::AppHandle) -> Result<Connection, String> {
    open_db_at(&db_path(app)?)
}

/// Opens the Library database at `db_path` and applies pending migrations.
/// Every command opens its connection this way; `library_bench` uses it to
/// open a fixture database through the same path.
fn open_db_at(db_path: &std::path::Path) -> Result<Connection, String> {
    let conn = Connection::open(db_path).map_err(|err| err.to_string())?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
      id TEXT PRIMARY KEY NOT NULL,
      applied_at INTEGER NOT NULL
    );",
    )
    .map_err(|err| err.to_string())?;

    apply_migration(&conn, "0000_nebulous_mysterio", MIGRATION_SQL)?;
    apply_migration(&conn, "0001_wandering_young_avengers", MIGRATION_COVERS_SQL)?;
    apply_migration(&conn, "0002_pending_changes", MIGRATION_PENDING_CHANGES_SQL)?;
    apply_migration(&conn, "0003_tag_colors", MIGRATION_TAG_COLORS_SQL)?;
    apply_migration(&conn, "0004_ereader", MIGRATION_EREADER_SQL)?;
    apply_migration(
        &conn,
        "0005_organizer_settings",
        MIGRATION_ORGANIZER_SETTINGS_SQL,
    )?;
    apply_migration(&conn, "0006_organizer_logs", MIGRATION_ORGANIZER_LOGS_SQL)?;
    apply_migration(
        &conn,
        "0007_title_cleanup_ignores",
        MIGRATION_TITLE_CLEANUP_IGNORES_SQL,
    )?;
    apply_migration(
        &conn,
        "0008_library_query_indexes",
        MIGRATION_LIBRARY_QUERY_INDEXES_SQL,
    )?;
    apply_migration(
    &conn,
    "0009_metadata_lookup_settings",
    MIGRATION_METADATA_LOOKUP_SETTINGS_SQL,
  )?;
    let applied_item_genres_migration =
        apply_migration(&conn, "0010_item_genres", MIGRATION_ITEM_GENRES_SQL)?;
    let applied_author_lookup_migration = apply_migration(
        &conn,
        "0011_authors_normalized_lookup",
        MIGRATION_AUTHORS_NORMALIZED_LOOKUP_SQL,
    )?;
    apply_migration(&conn, "0012_author_metadata", MIGRATION_AUTHOR_METADATA_SQL)?;
    conn.execute_batch(BATCH_SAVE_RECEIPTS_SQL).map_err(|err| err.to_string())?;

    // Expensive data normalization should only run when its migration was just applied.
    if applied_item_genres_migration {
        normalize_item_genres_to_strict_set(&conn)?;
    }
    if applied_author_lookup_migration {
        normalize_and_dedupe_authors(&conn)?;
    }
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|err| err.to_string())?;
    Ok(conn)
}

fn normalize_item_genres_to_strict_set(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn
        .prepare("SELECT id, item_id, genre, raw_value, source, confidence, created_at FROM item_genres")
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, f64>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })
        .map_err(|err| err.to_string())?;

    let mut updates = 0usize;
    let mut deletes = 0usize;
    let now = chrono::Utc::now().timestamp_millis();

    for row in rows {
        let (id, item_id, genre, raw_value, source, confidence, created_at) =
            row.map_err(|err| err.to_string())?;
        let source_value = raw_value.as_deref().unwrap_or(genre.as_str());
        let normalized = normalize_genre_label(source_value);

        let Some(target_genre) = normalized else {
            conn.execute("DELETE FROM item_genres WHERE id = ?1", params![id])
                .map_err(|err| err.to_string())?;
            deletes += 1;
            continue;
        };

        if target_genre == genre {
            continue;
        }

        conn.execute(
          "INSERT INTO item_genres (id, item_id, genre, raw_value, source, confidence, created_at, updated_at) \
           VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
           ON CONFLICT(item_id, genre, source) DO UPDATE SET \
             confidence = MAX(item_genres.confidence, excluded.confidence), \
             updated_at = excluded.updated_at",
          params![Uuid::new_v4().to_string(), item_id, target_genre, raw_value, source, confidence, created_at, now],
        )
        .map_err(|err| err.to_string())?;
        conn.execute("DELETE FROM item_genres WHERE id = ?1", params![id])
            .map_err(|err| err.to_string())?;
        updates += 1;
    }

    if updates > 0 || deletes > 0 {
        log::info!(
            "normalized item genres to strict set: updated={} deleted={}",
            updates,
            deletes
        );
    }
    Ok(())
}

fn apply_migration(conn: &Connection, id: &str, sql: &str) -> Result<bool, String> {
    let existing: Option<String> = conn
        .query_row(
            "SELECT id FROM schema_migrations WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?;
    if existing.is_some() {
        return Ok(false);
    }
    conn.execute_batch(sql).map_err(|err| err.to_string())?;
    conn.execute(
        "INSERT INTO schema_migrations (id, applied_at) VALUES (?1, ?2)",
        params![id, chrono::Utc::now().timestamp_millis()],
    )
    .map_err(|err| err.to_string())?;
    Ok(true)
}

fn ensure_covers_table(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS covers (
      id TEXT PRIMARY KEY NOT NULL,
      item_id TEXT NOT NULL,
      source TEXT NOT NULL,
      url TEXT,
      local_path TEXT,
      width INTEGER,
      height INTEGER,
      created_at INTEGER NOT NULL,
      FOREIGN KEY (item_id) REFERENCES items(id) ON UPDATE no action ON DELETE no action
    );",
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

fn extract_metadata(path: &std::path::Path) -> Result<ExtractedMetadata, String> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_lowercase();
    if extension == "epub" {
        return extract_epub_metadata(path);
    }
    if extension == "pdf" {
        return extract_pdf_metadata(path);
    }
    Ok(ExtractedMetadata {
        title: None,
        authors: vec![],
        language: None,
        published_year: None,
        description: None,
        identifiers: vec![],
        series: None,
        series_index: None,
    })
}

fn extract_epub_metadata(path: &std::path::Path) -> Result<ExtractedMetadata, String> {
    let file = std::fs::File::open(path).map_err(|err| err.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|err| err.to_string())?;
    let mut container = String::new();
    archive
        .by_name("META-INF/container.xml")
        .map_err(|err| err.to_string())?
        .read_to_string(&mut container)
        .map_err(|err| err.to_string())?;

    let rootfile = find_rootfile(&container).ok_or("Missing rootfile")?;
    let mut opf = String::new();
    archive
        .by_name(&rootfile)
        .map_err(|err| err.to_string())?
        .read_to_string(&mut opf)
        .map_err(|err| err.to_string())?;

    let mut metadata = ExtractedMetadata {
        title: None,
        authors: vec![],
        language: None,
        published_year: None,
        description: None,
        identifiers: vec![],
        series: None,
        series_index: None,
    };

    parse_opf_metadata(&opf, &mut metadata)?;
    Ok(metadata)
}

fn extract_epub_cover_candidates(
    path: &std::path::Path,
) -> Result<Vec<EmbeddedCoverCandidate>, String> {
    log::info!("epub cover check: {}", path.display());
    let file = std::fs::File::open(path).map_err(|err| err.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|err| err.to_string())?;
    let mut container = String::new();
    archive
        .by_name("META-INF/container.xml")
        .map_err(|err| err.to_string())?
        .read_to_string(&mut container)
        .map_err(|err| err.to_string())?;

    let rootfile = find_rootfile(&container).ok_or("Missing rootfile")?;
    let mut opf = String::new();
    archive
        .by_name(&rootfile)
        .map_err(|err| err.to_string())?
        .read_to_string(&mut opf)
        .map_err(|err| err.to_string())?;

    let cover = crate::parse_opf_cover(&opf);
    let opf_dir = std::path::Path::new(&rootfile)
        .parent()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_default();
    let cover_path = cover.as_ref().map(|value| {
        if opf_dir.is_empty() {
            value.href.clone()
        } else {
            format!("{}/{}", opf_dir, value.href)
        }
    });

    let mut candidates: Vec<EmbeddedCoverCandidate> = Vec::new();
    let mut cover_candidates: Vec<String> = Vec::new();
    let mut image_candidates: Vec<String> = Vec::new();

    for index in 0..archive.len() {
        let name = {
            let file = archive.by_index(index).map_err(|err| err.to_string())?;
            file.name().to_string()
        };
        let lower = name.to_lowercase();
        // Skip macOS zip metadata/resource-fork paths that can masquerade as images.
        if lower.starts_with("__macosx/")
            || lower.contains("/__macosx/")
            || lower.starts_with("._")
            || lower.contains("/._")
        {
            continue;
        }
        let is_image = lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".png")
            || lower.ends_with(".webp");
        if !is_image {
            continue;
        }
        if lower.contains("cover") {
            cover_candidates.push(name);
        } else {
            image_candidates.push(name);
        }
    }

    let mut prioritized_paths: Vec<String> = Vec::new();
    if let Some(cover) = cover.as_ref() {
        let normalized = cover.href.replace("\\", "/");
        prioritized_paths.push(normalized.clone());
        prioritized_paths.push(cover.href.trim_start_matches("./").to_string());
        if let Some(explicit) = cover_path.as_ref() {
            prioritized_paths.push(explicit.replace("\\", "/"));
        }
    }
    for entry in cover_candidates {
        if !prioritized_paths.contains(&entry) {
            prioritized_paths.push(entry);
        }
    }
    for entry in image_candidates {
        if !prioritized_paths.contains(&entry) {
            prioritized_paths.push(entry);
        }
    }

    for path_entry in prioritized_paths {
        let normalized = path_entry.replace("\\", "/");
        let mut bytes = Vec::new();
        if let Ok(mut entry) = archive.by_name(&normalized) {
            if entry.read_to_end(&mut bytes).is_ok() && !bytes.is_empty() {
                let lower = normalized.to_lowercase();
                let mut score = bytes.len() as i64;
                if lower.contains("cover") {
                    score += 10_000_000;
                }
                if let Some(cover) = cover.as_ref() {
                    if normalized.ends_with(&cover.href) {
                        score += 15_000_000;
                    }
                }
                let mime = match detect_image_mime(&bytes) {
                    Some(value) => value,
                    None => continue, // Ignore fake/broken "image" candidates.
                };
                candidates.push(EmbeddedCoverCandidate {
                    path: normalized.clone(),
                    mime: mime.to_string(),
                    bytes,
                    score,
                });
            }
        }
    }

    if candidates.is_empty() {
        if let Ok(meta) = crate::parser::epub::parse_epub(path) {
            if let Some(cover_image) = meta.cover_image {
                let mime = detect_image_mime(&cover_image).unwrap_or_else(|| {
                    if meta.cover_mime.unwrap_or_default().contains("png") {
                        "image/png"
                    } else {
                        "image/jpeg"
                    }
                });
                candidates.push(EmbeddedCoverCandidate {
                    path: "opf:cover".to_string(),
                    mime: mime.to_string(),
                    bytes: cover_image,
                    score: 1,
                });
            }
        }
    }

    candidates.sort_by(|a, b| b.score.cmp(&a.score));
    Ok(candidates)
}

fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8
        && bytes[0] == 0x89
        && bytes[1] == b'P'
        && bytes[2] == b'N'
        && bytes[3] == b'G'
        && bytes[4] == b'\r'
        && bytes[5] == b'\n'
        && bytes[6] == 0x1A
        && bytes[7] == b'\n'
    {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("image/jpeg");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.len() >= 6 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        return Some("image/gif");
    }
    None
}

fn extract_epub_cover(path: &std::path::Path) -> Result<Option<(Vec<u8>, String)>, String> {
    let candidates = extract_epub_cover_candidates(path)?;
    if candidates.is_empty() {
        return Ok(None);
    }
    let best = &candidates[0];
    let extension = std::path::Path::new(&best.path)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("jpg")
        .to_string();
    Ok(Some((best.bytes.clone(), extension)))
}

fn extract_pdf_metadata(path: &std::path::Path) -> Result<ExtractedMetadata, String> {
    let doc = Document::load(path).map_err(|err| err.to_string())?;
    let info = doc.trailer.get(b"Info");
    let mut metadata = ExtractedMetadata {
        title: None,
        authors: vec![],
        language: None,
        published_year: None,
        description: None,
        identifiers: vec![],
        series: None,
        series_index: None,
    };

    if let Ok(info) = info {
        if let Ok(info) = info.as_dict() {
            if let Some(title) = dict_string(info, b"Title") {
                metadata.title = Some(title);
            }
            if let Some(author) = dict_string(info, b"Author") {
                metadata.authors.push(author);
            }
            if let Some(subject) = dict_string(info, b"Subject") {
                metadata.description = normalize_optional_description(Some(subject));
            }
            if let Some(keywords) = dict_string(info, b"Keywords") {
                metadata
                    .identifiers
                    .extend(extract_isbn_candidates(&keywords));
            }
            if let Some(created) = dict_string(info, b"CreationDate") {
                metadata.published_year = extract_year(&created);
            }
        }
    }
    // Avoid text extraction here: some PDFs make lopdf text decoding very slow
    // during import scans and can flood logs (Identity-H / StandardEncoding).
    metadata.identifiers.sort();
    metadata.identifiers.dedup();

    Ok(metadata)
}

fn dict_string(dict: &lopdf::Dictionary, key: &[u8]) -> Option<String> {
    let value = dict.get(key).ok()?;
    match value {
        Object::String(data, _) => Some(String::from_utf8_lossy(data).to_string()),
        Object::Name(name) => Some(String::from_utf8_lossy(name).to_string()),
        _ => None,
    }
}

fn normalize_optional_description(value: Option<String>) -> Option<String> {
    let raw = value?;
    let decoded = quick_xml::escape::unescape(&raw)
        .map(|text| text.into_owned())
        .unwrap_or(raw)
        .replace('\u{00a0}', " ");

    let html_tag_re = Regex::new(r"(?is)<\s*/?\s*[a-z][^>]*>").expect("valid html tag regex");
    let mut normalized = if html_tag_re.is_match(&decoded) {
        let break_re = Regex::new(r"(?is)<br\s*/?>").expect("valid break regex");
        let block_end_re =
            Regex::new(r"(?is)</(p|div|li|ul|ol|h[1-6])>").expect("valid block-end regex");
        let block_start_re = Regex::new(r"(?is)<li[^>]*>").expect("valid list-item regex");
        let strip_re = Regex::new(r"(?is)<[^>]+>").expect("valid strip regex");

        let with_breaks = break_re.replace_all(&decoded, "\n");
        let with_block_breaks = block_end_re.replace_all(&with_breaks, "\n");
        let with_list_prefix = block_start_re.replace_all(&with_block_breaks, "- ");
        strip_re.replace_all(&with_list_prefix, "").into_owned()
    } else {
        decoded
    };

    normalized = normalized.replace("\r\n", "\n").replace('\r', "\n");

    let lines: Vec<String> = normalized
        .lines()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .map(|line| line.to_string())
        .collect();

    if lines.is_empty() {
        return None;
    }

    let collapsed = lines.join("\n");
    Some(collapsed)
}

fn apply_metadata(
    conn: &Connection,
    item_id: &str,
    metadata: &ExtractedMetadata,
    now: i64,
) -> Result<(), String> {
    let existing: (Option<String>, Option<String>, Option<i64>, Option<String>, Option<String>, Option<f64>) = conn
    .query_row(
      "SELECT title, language, published_year, description, series, series_index FROM items WHERE id = ?1",
      params![item_id],
      |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
    )
    .map_err(|err| err.to_string())?;

    let title = existing.0.or_else(|| metadata.title.clone());
    let language = existing.1.or_else(|| metadata.language.clone());
    let published_year = existing.2.or(metadata.published_year);
    let description =
        normalize_optional_description(existing.3.or_else(|| metadata.description.clone()));
    let series = existing.4.or_else(|| metadata.series.clone());
    let series_index = existing.5.or(metadata.series_index);

    conn.execute(
    "UPDATE items SET title = ?1, language = ?2, published_year = ?3, description = ?4, series = ?5, series_index = ?6, updated_at = ?7 WHERE id = ?8",
    params![title, language, published_year, description, series, series_index, now, item_id],
  )
  .map_err(|err| err.to_string())?;

    if metadata.title.is_some() {
        insert_field_source(conn, item_id, "title", now)?;
    }
    if metadata.language.is_some() {
        insert_field_source(conn, item_id, "language", now)?;
    }
    if metadata.published_year.is_some() {
        insert_field_source(conn, item_id, "published_year", now)?;
    }
    if metadata.description.is_some() {
        insert_field_source(conn, item_id, "description", now)?;
    }
    if metadata.series.is_some() {
        insert_field_source(conn, item_id, "series", now)?;
    }
    if metadata.series_index.is_some() {
        insert_field_source(conn, item_id, "series_index", now)?;
    }

    for author in &metadata.authors {
        let author_id = get_or_create_author(conn, author, now)?;
        conn.execute(
      "INSERT OR IGNORE INTO item_authors (item_id, author_id, role, ord) VALUES (?1, ?2, 'author', 0)",
      params![item_id, author_id],
    )
    .map_err(|err| err.to_string())?;
    }

    for raw in &metadata.identifiers {
        let normalized = normalize_isbn(raw);
        let value = normalized.unwrap_or_else(|| raw.to_string());
        let id_type = if value.len() == 10 {
            "ISBN10"
        } else if value.len() == 13 {
            "ISBN13"
        } else {
            "OTHER"
        };
        let identifier_id = Uuid::new_v4().to_string();
        conn.execute(
      "INSERT OR IGNORE INTO identifiers (id, item_id, type, value, source, confidence, created_at) VALUES (?1, ?2, ?3, ?4, 'embedded', 0.8, ?5)",
      params![identifier_id, item_id, id_type, value, now],
    )
    .map_err(|err| err.to_string())?;
    }

    let mut missing = vec![];
    if title.is_none() {
        missing.push("title");
    }
    if metadata.authors.is_empty() {
        missing.push("author");
    }
    if !missing.is_empty() {
        conn.execute(
      "INSERT INTO issues (id, item_id, type, message, severity, created_at) VALUES (?1, ?2, 'missing_metadata', ?3, 'info', ?4)",
      params![
        Uuid::new_v4().to_string(),
        item_id,
        format!("Missing metadata: {}.", missing.join(", ")),
        now
      ],
    )
    .map_err(|err| err.to_string())?;
    }

    Ok(())
}

fn insert_field_source(
    conn: &Connection,
    item_id: &str,
    field: &str,
    now: i64,
) -> Result<(), String> {
    conn.execute(
    "INSERT INTO item_field_sources (id, item_id, field, source, confidence, created_at) VALUES (?1, ?2, ?3, 'embedded', 0.8, ?4)",
    params![Uuid::new_v4().to_string(), item_id, field, now],
  )
  .map_err(|err| err.to_string())?;
    Ok(())
}

fn extract_isbn_candidates(text: &str) -> Vec<String> {
    let regex = Regex::new(r"\b(?:97[89][\s-]?)?\d{1,5}[\s-]?\d{1,7}[\s-]?\d{1,7}[\s-]?[\dX]\b")
        .map_err(|_| "regex")
        .unwrap();
    let mut values = vec![];
    for mat in regex.find_iter(text) {
        values.push(mat.as_str().to_string());
    }
    values
}

fn normalize_isbn(value: &str) -> Option<String> {
    let cleaned = value
        .chars()
        .filter(|ch| ch.is_ascii_digit() || *ch == 'X' || *ch == 'x')
        .map(|ch| ch.to_ascii_uppercase())
        .collect::<String>();
    if cleaned.len() == 10 && is_valid_isbn10(&cleaned) {
        return Some(cleaned);
    }
    if cleaned.len() == 13 && is_valid_isbn13(&cleaned) {
        return Some(cleaned);
    }
    None
}

fn is_valid_isbn10(value: &str) -> bool {
    let mut sum = 0;
    for (index, ch) in value.chars().take(9).enumerate() {
        let digit = ch.to_digit(10);
        if digit.is_none() {
            return false;
        }
        sum += digit.unwrap() as i32 * (10 - index as i32);
    }
    let check = value.chars().nth(9).unwrap_or('0');
    let check_val = if check == 'X' {
        10
    } else {
        check.to_digit(10).unwrap_or(0) as i32
    };
    sum += check_val;
    sum % 11 == 0
}

fn is_valid_isbn13(value: &str) -> bool {
    let mut sum = 0;
    for (index, ch) in value.chars().take(12).enumerate() {
        let digit = ch.to_digit(10);
        if digit.is_none() {
            return false;
        }
        let digit = digit.unwrap() as i32;
        sum += if index % 2 == 0 { digit } else { digit * 3 };
    }
    let check = value.chars().nth(12).unwrap_or('0');
    let check_val = check.to_digit(10).unwrap_or(0) as i32;
    (10 - (sum % 10)) % 10 == check_val
}

fn extract_year(text: &str) -> Option<i64> {
    let regex = Regex::new(r"\b(\d{4})\b").ok()?;
    let captures = regex.captures(text)?;
    captures.get(1)?.as_str().parse().ok()
}

/// Normalize a book title for matching purposes
/// - Lowercases
/// - Removes leading articles (The, A, An)
/// - Removes punctuation
/// - Removes subtitle after colon/dash
/// - Collapses whitespace
fn normalize_title_for_matching(title: &str) -> String {
    let mut result = title.to_lowercase();

    // Remove subtitle (everything after : or -)
    if let Some(pos) = result.find(':') {
        result = result[..pos].to_string();
    }
    if let Some(pos) = result.find(" - ") {
        result = result[..pos].to_string();
    }

    // Remove leading articles
    let articles = ["the ", "a ", "an ", "de ", "het ", "een "];
    for article in articles {
        if result.starts_with(article) {
            result = result[article.len()..].to_string();
            break;
        }
    }

    // Remove punctuation and normalize whitespace
    result = result
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c.is_whitespace() {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    result
}

fn normalize_author_for_matching(author: &str) -> String {
    normalize_title_for_matching(author)
}

/// Extract the likely last name from an author string
/// Handles both "First Last" and "Last, First" formats
fn extract_author_last_name(author: &str) -> String {
    let author = author.trim().to_lowercase();

    // Handle "Last, First" format
    if let Some(pos) = author.find(',') {
        return author[..pos].trim().to_string();
    }

    // Handle "First Last" format - take last word
    author
        .split_whitespace()
        .last()
        .unwrap_or(&author)
        .to_string()
}

/// Check if two author lists likely refer to the same author(s)
/// Uses last name matching for better accuracy
fn authors_match_fuzzy(lib_authors: &[String], book_authors: &[String]) -> bool {
    // If either list is empty, consider it a match (no author info)
    if lib_authors.is_empty() || book_authors.is_empty() {
        return true;
    }

    // Extract last names from both lists
    let lib_last_names: Vec<String> = lib_authors
        .iter()
        .map(|a| extract_author_last_name(a))
        .collect();

    let book_last_names: Vec<String> = book_authors
        .iter()
        .map(|a| extract_author_last_name(a))
        .collect();

    // Check if at least one last name matches
    for lib_name in &lib_last_names {
        for book_name in &book_last_names {
            // Exact last name match
            if lib_name == book_name {
                return true;
            }
            // One contains the other (handles partial names)
            if lib_name.contains(book_name.as_str()) || book_name.contains(lib_name.as_str()) {
                return true;
            }
        }
    }

    false
}

fn find_rootfile(container: &str) -> Option<String> {
    let regex = Regex::new(r#"full-path="([^"]+)""#).ok()?;
    let captures = regex.captures(container)?;
    Some(captures.get(1)?.as_str().to_string())
}

fn parse_opf_metadata(opf: &str, metadata: &mut ExtractedMetadata) -> Result<(), String> {
    let mut reader = quick_xml::Reader::from_str(opf);
    reader.trim_text(true);
    let mut buf = Vec::new();
    let mut current_tag = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(event)) => {
                current_tag = String::from_utf8_lossy(event.name().as_ref()).to_string();
                // Also check for meta elements with attributes (for calibre:series)
                if current_tag == "meta" {
                    parse_meta_element(&event, metadata);
                }
            }
            Ok(quick_xml::events::Event::Empty(event)) => {
                // Handle self-closing meta elements like <meta name="calibre:series" content="..."/>
                let tag_name = String::from_utf8_lossy(event.name().as_ref()).to_string();
                if tag_name == "meta" {
                    parse_meta_element(&event, metadata);
                }
            }
            Ok(quick_xml::events::Event::Text(event)) => {
                let text = event.unescape().map_err(|err| err.to_string())?.to_string();
                match current_tag.as_str() {
                    "dc:title" => {
                        if metadata.title.is_none() {
                            metadata.title = Some(text);
                        }
                    }
                    "dc:creator" => {
                        if !text.is_empty() {
                            metadata.authors.push(text);
                        }
                    }
                    "dc:language" => {
                        if metadata.language.is_none() {
                            metadata.language = Some(text);
                        }
                    }
                    "dc:identifier" => {
                        if !text.is_empty() {
                            metadata.identifiers.push(text);
                        }
                    }
                    "dc:date" => {
                        if metadata.published_year.is_none() {
                            metadata.published_year = extract_year(&text);
                        }
                    }
                    "dc:description" => {
                        if metadata.description.is_none() {
                            metadata.description = normalize_optional_description(Some(text));
                        }
                    }
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(err) => return Err(err.to_string()),
            _ => {}
        }
        buf.clear();
    }

    if metadata.identifiers.is_empty() {
        metadata.identifiers = extract_isbn_candidates(opf);
    }

    Ok(())
}

/// Parse a <meta> element for calibre:series and calibre:series_index
fn parse_meta_element(event: &quick_xml::events::BytesStart, metadata: &mut ExtractedMetadata) {
    let mut name = String::new();
    let mut content = String::new();

    for attr in event.attributes().flatten() {
        if attr.key.as_ref() == b"name" {
            name = String::from_utf8_lossy(&attr.value).to_string();
        }
        if attr.key.as_ref() == b"content" {
            content = String::from_utf8_lossy(&attr.value).to_string();
        }
    }

    if name == "calibre:series" && metadata.series.is_none() {
        metadata.series = Some(content);
    } else if name == "calibre:series_index" && metadata.series_index.is_none() {
        metadata.series_index = content.parse::<f64>().ok();
    }
}

struct CoverDescriptor {
    href: String,
    extension: Option<String>,
}

fn parse_opf_cover(opf: &str) -> Option<CoverDescriptor> {
    let mut reader = quick_xml::Reader::from_str(opf);
    reader.trim_text(true);
    let mut buf = Vec::new();
    let mut cover_id: Option<String> = None;
    let mut manifest: std::collections::HashMap<String, (String, Option<String>, Option<String>)> =
        std::collections::HashMap::new();

    let mut handle_meta = |event: &quick_xml::events::BytesStart| {
        let mut name: Option<String> = None;
        let mut content: Option<String> = None;
        for attr in event.attributes().flatten() {
            let key = attr.key.as_ref();
            let value = attr.unescape_value().ok()?.to_string();
            if key == b"name" {
                name = Some(value);
            } else if key == b"content" {
                content = Some(value);
            }
        }
        if let (Some(name), Some(content)) = (name, content) {
            if name == "cover" {
                cover_id = Some(content);
            }
        }
        Some(())
    };

    let mut handle_item = |event: &quick_xml::events::BytesStart| {
        let mut id: Option<String> = None;
        let mut href: Option<String> = None;
        let mut media_type: Option<String> = None;
        let mut properties: Option<String> = None;
        for attr in event.attributes().flatten() {
            let key = attr.key.as_ref();
            let value = attr.unescape_value().ok()?.to_string();
            if key == b"id" {
                id = Some(value);
            } else if key == b"href" {
                href = Some(value);
            } else if key == b"media-type" {
                media_type = Some(value);
            } else if key == b"properties" {
                properties = Some(value);
            }
        }
        if let (Some(id), Some(href)) = (id, href) {
            manifest.insert(id, (href, media_type, properties));
        }
        Some(())
    };

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(event))
            | Ok(quick_xml::events::Event::Empty(event)) => {
                let tag = String::from_utf8_lossy(event.name().as_ref()).to_string();
                if tag == "meta" || tag.ends_with(":meta") {
                    handle_meta(&event)?;
                }
                if tag == "item" || tag.ends_with(":item") {
                    handle_item(&event)?;
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    if let Some(ref id) = cover_id {
        log::info!("epub cover id meta: {}", id);
    }
    let cover_item = cover_id.and_then(|id| manifest.get(&id).cloned());
    let cover_item = cover_item.or_else(|| {
        manifest
            .values()
            .find(|(_, _, properties)| {
                properties
                    .as_ref()
                    .map(|value| value.contains("cover-image"))
                    .unwrap_or(false)
            })
            .cloned()
    });
    let cover_item = cover_item.or_else(|| {
        manifest
            .iter()
            .find(|(id, (href, media_type, _))| {
                let media_ok = media_type
                    .as_ref()
                    .map(|value| value.starts_with("image/"))
                    .unwrap_or(false);
                let name = format!("{} {}", id, href).to_lowercase();
                media_ok && name.contains("cover")
            })
            .map(|(_, value)| value.clone())
    });
    let cover_item = cover_item.or_else(|| {
        manifest
            .values()
            .find(|(_, media_type, _)| {
                media_type
                    .as_ref()
                    .map(|value| value.starts_with("image/"))
                    .unwrap_or(false)
            })
            .cloned()
    });

    if let Some((href, media_type, _)) = cover_item {
        let extension = media_type
            .as_deref()
            .and_then(map_cover_extension)
            .map(|value| value.to_string());
        return Some(CoverDescriptor { href, extension });
    }

    None
}

fn map_cover_extension(mime: &str) -> Option<&'static str> {
    match mime {
        "image/jpeg" => Some("jpg"),
        "image/png" => Some("png"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

/// Generate a cover image from title and author text
/// Returns PNG bytes
pub fn generate_text_cover(title: &str, author: &str) -> Result<Vec<u8>, String> {
    // Cover dimensions (standard ebook cover aspect ratio ~2:3)
    let width: u32 = 400;
    let height: u32 = 600;

    // Create image with a warm beige/cream background
    let bg_color = Rgba([250u8, 245, 235, 255]);
    let mut img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_pixel(width, height, bg_color);

    // Draw a subtle border
    let border_color = Rgba([180u8, 160, 140, 255]);
    let border_width = 8u32;
    for x in 0..width {
        for y in 0..height {
            if x < border_width
                || x >= width - border_width
                || y < border_width
                || y >= height - border_width
            {
                img.put_pixel(x, y, border_color);
            }
        }
    }

    // Draw inner border line
    let line_color = Rgba([160u8, 140, 120, 255]);
    let inner_margin = 20u32;
    for x in inner_margin..(width - inner_margin) {
        img.put_pixel(x, inner_margin, line_color);
        img.put_pixel(x, height - inner_margin - 1, line_color);
    }
    for y in inner_margin..(height - inner_margin) {
        img.put_pixel(inner_margin, y, line_color);
        img.put_pixel(width - inner_margin - 1, y, line_color);
    }

    // Load embedded font (use a simple built-in approach)
    // We'll use the default font from ab_glyph
    let font_data = include_bytes!("../fonts/DejaVuSans.ttf");
    let font = FontRef::try_from_slice(font_data).map_err(|e| format!("Font error: {}", e))?;

    let text_color = Rgba([60u8, 50, 40, 255]);
    let author_color = Rgba([100u8, 90, 80, 255]);

    // Draw author at top
    let author_scale = PxScale::from(22.0);
    let author_display = if author.len() > 35 {
        format!("{}...", &author[..32])
    } else {
        author.to_string()
    };
    draw_text_mut(
        &mut img,
        author_color,
        40,
        50,
        author_scale,
        &font,
        &author_display,
    );

    // Draw title in the middle (wrap long titles)
    let title_scale = PxScale::from(32.0);
    let max_chars_per_line = 18;
    let words: Vec<&str> = title.split_whitespace().collect();
    let mut lines: Vec<String> = Vec::new();
    let mut current_line = String::new();

    for word in words {
        if current_line.is_empty() {
            current_line = word.to_string();
        } else if current_line.len() + 1 + word.len() <= max_chars_per_line {
            current_line.push(' ');
            current_line.push_str(word);
        } else {
            lines.push(current_line);
            current_line = word.to_string();
        }
    }
    if !current_line.is_empty() {
        lines.push(current_line);
    }

    // Limit to 6 lines max
    if lines.len() > 6 {
        lines.truncate(5);
        if let Some(last) = lines.last_mut() {
            if last.len() > 3 {
                last.truncate(last.len() - 3);
                last.push_str("...");
            }
        }
    }

    // Center title vertically
    let line_height = 42i32;
    let total_height = (lines.len() as i32) * line_height;
    let start_y = ((height as i32) - total_height) / 2;

    for (i, line) in lines.iter().enumerate() {
        let y = start_y + (i as i32) * line_height;
        draw_text_mut(&mut img, text_color, 40, y, title_scale, &font, line);
    }

    // Encode to PNG
    let mut png_bytes: Vec<u8> = Vec::new();
    let encoder = PngEncoder::new(&mut png_bytes);
    encoder
        .write_image(&img, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|e| format!("PNG encode error: {}", e))?;

    Ok(png_bytes)
}

fn save_cover(
    app: &tauri::AppHandle,
    conn: &Connection,
    item_id: &str,
    bytes: Vec<u8>,
    extension: &str,
    now: i64,
    source: &str,
    url: Option<&str>,
) -> Result<(), String> {
    let app_dir = app.path().app_data_dir().map_err(|err| err.to_string())?;
    let covers_dir = app_dir.join("covers");
    std::fs::create_dir_all(&covers_dir).map_err(|err| err.to_string())?;
    let filename = format!("cover_{}.{}", item_id, extension);
    let cover_path = covers_dir.join(filename);
    std::fs::write(&cover_path, bytes).map_err(|err| err.to_string())?;
    log::info!("cover saved: {} ({})", cover_path.display(), source);

    conn.execute("DELETE FROM covers WHERE item_id = ?1", params![item_id])
        .map_err(|err| err.to_string())?;
    conn.execute(
    "INSERT INTO covers (id, item_id, source, url, local_path, width, height, created_at) VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, ?6)",
    params![
      Uuid::new_v4().to_string(),
      item_id,
      source,
      url,
      cover_path.to_string_lossy(),
      now,
    ],
  )
  .map_err(|err| err.to_string())?;

    log::info!("cover record inserted for item {}", item_id);

    Ok(())
}

fn has_cover(conn: &Connection, item_id: &str) -> Result<bool, String> {
    let existing: Option<String> = conn
        .query_row(
            "SELECT id FROM covers WHERE item_id = ?1 AND source != 'generated' LIMIT 1",
            params![item_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?;
    Ok(existing.is_some())
}

fn maybe_seed_embedded_cover_for_item(
    app: &tauri::AppHandle,
    conn: &Connection,
    item_id: &str,
    now: i64,
) -> Result<bool, String> {
    if has_cover(conn, item_id)? {
        return Ok(false);
    }

    let embedded = match extract_embedded_cover_for_item(conn, item_id) {
        Ok(value) => value,
        Err(err) => {
            log::debug!(
                "could not extract embedded cover for item {}: {}",
                item_id,
                err
            );
            return Ok(false);
        }
    };

    let Some((bytes, extension)) = embedded else {
        return Ok(false);
    };

    save_cover(app, conn, item_id, bytes, &extension, now, "embedded", None)?;
    log::info!("seeded embedded cover for item {}", item_id);
    Ok(true)
}

fn fetch_cover_from_url(
    app: &tauri::AppHandle,
    conn: &Connection,
    item_id: &str,
    url: &str,
    now: i64,
) -> Result<bool, String> {
    log::info!("fetching cover from url: {} for item {}", url, item_id);
    let client = match build_cover_http_client() {
        Ok(value) => value,
        Err(err) => {
            log::warn!("cover fetch client init failed: {}", err);
            return Ok(false);
        }
    };
    let mut resolved_payload = download_cover_bytes_with_retry(&client, url)?;
    if resolved_payload.is_none() {
        if let Some(volume_id) = extract_google_volume_id_from_cover_url(url) {
            let fallback_urls = fetch_google_cover_urls_by_volume_id(&volume_id);
            for fallback_url in fallback_urls {
                if fallback_url == url {
                    continue;
                }
                log::info!(
                    "trying google cover fallback url for volume {}: {}",
                    volume_id,
                    fallback_url
                );
                if let Some(payload) = download_cover_bytes_with_retry(&client, &fallback_url)? {
                    resolved_payload = Some(payload);
                    break;
                }
            }
        }
    }
    let Some((bytes, extension)) = resolved_payload else {
        return Ok(false);
    };

    save_cover(
        app,
        conn,
        item_id,
        bytes.clone(),
        &extension,
        now,
        "candidate",
        Some(url),
    )?;
    log::info!("cover saved successfully for item {}", item_id);

    Ok(true)
}

fn fetch_cover_fallback(
    app: &tauri::AppHandle,
    conn: &Connection,
    item_id: &str,
    now: i64,
) -> Result<bool, String> {
    fetch_cover_fallback_with_mode(app, conn, item_id, now, false)
}

fn fetch_cover_fallback_with_mode(
    app: &tauri::AppHandle,
    conn: &Connection,
    item_id: &str,
    now: i64,
    replace_existing: bool,
) -> Result<bool, String> {
    let item_has_cover = has_cover(conn, item_id)?;
    if replace_existing && item_has_cover {
        log::info!(
            "cover fallback allowed to replace existing cover for item {}",
            item_id
        );
    }
    if !replace_existing && item_has_cover {
        log::info!(
            "cover fallback skipped (already has cover) for item {}",
            item_id
        );
        return Ok(false);
    }

    let isbn: Option<String> = conn
    .query_row(
      "SELECT value FROM identifiers WHERE item_id = ?1 AND (type = 'ISBN13' OR type = 'ISBN10') ORDER BY type = 'ISBN13' DESC LIMIT 1",
      params![item_id],
      |row| row.get(0),
    )
    .optional()
    .map_err(|err| err.to_string())?;
    let isbn = match isbn {
        Some(value) => value,
        None => {
            log::info!("cover fallback skipped (no isbn) for item {}", item_id);
            return Ok(false);
        }
    };

    let url = format!("https://covers.openlibrary.org/b/isbn/{}-L.jpg", isbn);
    log::info!("fetching cover fallback from Open Library: {}", url);
    let client = match build_cover_http_client() {
        Ok(value) => value,
        Err(err) => {
            log::warn!("cover fallback client init failed: {}", err);
            return Ok(false);
        }
    };
    let Some((bytes, extension)) = download_cover_bytes_with_retry(&client, &url)? else {
        return Ok(false);
    };

    log::info!(
        "cover fetched from Open Library: {} ({} bytes)",
        url,
        bytes.len()
    );
    save_cover(
        app,
        conn,
        item_id,
        bytes.clone(),
        &extension,
        now,
        "openlibrary",
        Some(&url),
    )?;

    Ok(true)
}

fn build_cover_http_client() -> Result<reqwest::blocking::Client, reqwest::Error> {
    reqwest::blocking::Client::builder()
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36")
        .timeout(std::time::Duration::from_secs(20))
        .connect_timeout(std::time::Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::limited(8))
        .build()
}

fn extract_google_volume_id_from_cover_url(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if !host.contains("books.google.") {
        return None;
    }
    parsed
        .query_pairs()
        .find(|(key, _)| key == "id")
        .map(|(_, value)| value.into_owned())
        .filter(|value| !value.trim().is_empty())
}

fn fetch_google_cover_urls_by_volume_id(volume_id: &str) -> Vec<String> {
    let detail_url = format!(
        "https://www.googleapis.com/books/v1/volumes/{}",
        urlencoding::encode(volume_id)
    );
    let data = match fetch_json_with_retry(&detail_url) {
        Some(value) => value,
        None => return Vec::new(),
    };
    let image_links = match data
        .get("volumeInfo")
        .and_then(|value| value.get("imageLinks"))
    {
        Some(value) => value,
        None => return Vec::new(),
    };

    let mut urls: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let priorities = [
        "extraLarge",
        "large",
        "medium",
        "small",
        "thumbnail",
        "smallThumbnail",
    ];

    for key in priorities {
        let Some(raw) = image_links.get(key).and_then(|value| value.as_str()) else {
            continue;
        };
        let normalized = raw
            .replace("&amp;", "&")
            .replace("http://", "https://");
        if seen.insert(normalized.clone()) {
            urls.push(normalized);
        }
    }

    let page_urls = [
        format!(
            "https://books.google.com/books?id={}&source=gbs_api",
            urlencoding::encode(volume_id)
        ),
        format!(
            "https://books.google.nl/books?id={}&source=gbs_api",
            urlencoding::encode(volume_id)
        ),
    ];
    let og_image_regex =
        Regex::new(r#"property=["']og:image["'][^>]*content=["']([^"']+)["']"#).ok();
    let frontcover_regex =
        Regex::new(r#"id=["']summary-frontcover["'][^>]*src=["']([^"']+)["']"#).ok();

    for page_url in page_urls {
        let Ok(html) = fetch_text_with_retry(&page_url) else {
            continue;
        };

        if let Some(regex) = og_image_regex.as_ref() {
            for capture in regex.captures_iter(&html) {
                let Some(raw) = capture.get(1).map(|value| value.as_str()) else {
                    continue;
                };
                let normalized = raw
                    .replace("&amp;", "&")
                    .replace("http://", "https://");
                if seen.insert(normalized.clone()) {
                    urls.push(normalized);
                }
            }
        }

        if let Some(regex) = frontcover_regex.as_ref() {
            for capture in regex.captures_iter(&html) {
                let Some(raw) = capture.get(1).map(|value| value.as_str()) else {
                    continue;
                };
                let normalized = raw
                    .replace("&amp;", "&")
                    .replace("http://", "https://");
                if seen.insert(normalized.clone()) {
                    urls.push(normalized);
                }
            }
        }
    }

    urls
}

fn download_cover_bytes_with_retry(
    client: &reqwest::blocking::Client,
    url: &str,
) -> Result<Option<(Vec<u8>, String)>, String> {
    const MAX_ATTEMPTS: usize = 4;

    for attempt in 1..=MAX_ATTEMPTS {
        let response = match client
            .get(url)
            .header(
                reqwest::header::ACCEPT,
                "image/avif,image/webp,image/apng,image/*,*/*;q=0.8",
            )
            .header(reqwest::header::REFERER, "https://books.google.com/")
            .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
            .send()
        {
            Ok(resp) => resp,
            Err(err) => {
                if attempt == MAX_ATTEMPTS {
                    log::warn!(
                        "cover fetch failed for {} after {} attempts: {}",
                        url,
                        MAX_ATTEMPTS,
                        err
                    );
                    return Ok(None);
                }
                let backoff_ms = 300 * attempt as u64;
                std::thread::sleep(std::time::Duration::from_millis(backoff_ms));
                continue;
            }
        };

        let status = response.status();
        if status.is_success() {
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("image/jpeg")
                .split(';')
                .next()
                .unwrap_or("image/jpeg")
                .trim()
                .to_ascii_lowercase();
            if !content_type.starts_with("image/") {
                log::warn!(
                    "cover fetch returned non-image content-type {} for {}",
                    content_type,
                    url
                );
                return Ok(None);
            }
            let extension = map_cover_extension(&content_type).unwrap_or("jpg").to_string();
            let bytes = response.bytes().map_err(|err| err.to_string())?.to_vec();

            if bytes.len() < 1024 {
                log::info!(
                    "cover too small ({} bytes), likely a placeholder: {}",
                    bytes.len(),
                    url
                );
                return Ok(None);
            }
            if image::load_from_memory(&bytes).is_err() {
                log::warn!(
                    "cover fetch returned undecodable image payload ({} bytes) for {}",
                    bytes.len(),
                    url
                );
                return Ok(None);
            }
            return Ok(Some((bytes, extension)));
        }

        if (status.as_u16() == 429 || status.is_server_error()) && attempt < MAX_ATTEMPTS {
            let retry_after_ms = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
                .map(|value| value * 1000)
                .unwrap_or(350 * attempt as u64);
            std::thread::sleep(std::time::Duration::from_millis(retry_after_ms.min(4_000)));
            continue;
        }

        log::warn!("cover fetch returned status {} for {}", status, url);
        return Ok(None);
    }

    Ok(None)
}

fn fetch_openlibrary_isbn(isbn: &str) -> Vec<EnrichmentCandidate> {
    let url = format!("https://openlibrary.org/isbn/{}.json", isbn);
    let data = match fetch_json_with_retry(&url) {
        Some(value) => value,
        None => return vec![],
    };
    let title = data
        .get("title")
        .and_then(|value| value.as_str())
        .map(|value| value.to_string());
    let published_year = data
        .get("publish_date")
        .and_then(|value| value.as_str())
        .and_then(|value| extract_year(value));
    let mut authors = Vec::new();
    if let Some(author_refs) = data.get("authors").and_then(|value| value.as_array()) {
        for author_ref in author_refs.iter().take(3) {
                if let Some(key) = author_ref.get("key").and_then(|value| value.as_str()) {
                if let Some(author_data) =
                    fetch_json_with_retry(&format!("https://openlibrary.org{}.json", key))
                {
                    if let Some(name) = author_data.get("name").and_then(|value| value.as_str()) {
                        authors.push(name.to_string());
                    }
                }
            }
        }
    }
    let language = extract_openlibrary_language(&data);
    let genres = extract_openlibrary_subjects(&data);

    vec![EnrichmentCandidate {
        id: Uuid::new_v4().to_string(),
        title,
        authors,
        published_year,
        language,
        identifiers: vec![isbn.to_string()],
        cover_url: Some(format!(
            "https://covers.openlibrary.org/b/isbn/{}-M.jpg",
            isbn
        )),
        source: "Open Library".to_string(),
        confidence: 0.9,
        genres,
    }]
}

fn fetch_bol_isbn(isbn: &str) -> Vec<EnrichmentCandidate> {
    let ean = match isbn_to_ean13(isbn) {
        Some(value) => value,
        None => return vec![],
    };

    let token = match get_bol_access_token() {
        Some(value) => value,
        None => return vec![],
    };

    let client = reqwest::blocking::Client::new();
    let url = format!("https://api.bol.com/marketing/catalog/v1/products/{}", ean);
    let response = match client
        .get(url)
        .bearer_auth(token)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
    {
        Ok(value) => value,
        Err(err) => {
            log::warn!("bol isbn request failed for {}: {}", ean, err);
            return vec![];
        }
    };
    if !response.status().is_success() {
        log::warn!(
            "bol isbn request returned {} for {}",
            response.status(),
            ean
        );
        return vec![];
    }

    let data: serde_json::Value = match response.json() {
        Ok(value) => value,
        Err(err) => {
            log::warn!("bol isbn response parse failed for {}: {}", ean, err);
            return vec![];
        }
    };

    let title = json_find_string(&data, "title");
    let authors = json_collect_strings(&data, &["author", "authors"], 3);
    let published_year = json_find_string(&data, "releaseDate")
        .or_else(|| json_find_string(&data, "publicationDate"))
        .and_then(|value| extract_year(&value));
    let language = json_find_string(&data, "language")
        .or_else(|| json_find_string(&data, "languages"))
        .and_then(|value| normalize_language_code(&value));
    let cover_url = json_find_first_image_url(&data);
    let genres = json_collect_strings(&data, &["genre", "genres", "subject"], 12);

    vec![EnrichmentCandidate {
        id: Uuid::new_v4().to_string(),
        title,
        authors,
        published_year,
        language,
        identifiers: vec![ean],
        cover_url,
        source: "Bol.com".to_string(),
        confidence: 0.82,
        genres,
    }]
}

fn fetch_google_isbn(isbn: &str) -> Vec<EnrichmentCandidate> {
    let url = format!(
        "https://www.googleapis.com/books/v1/volumes?q=isbn:{}",
        isbn
    );
    let data = match fetch_json_with_retry(&url) {
        Some(value) => value,
        None => return vec![],
    };
    let items = data
        .get("items")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    items
        .iter()
        .take(5)
        .enumerate()
        .map(|(index, item)| {
            let info = item
                .get("volumeInfo")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            let title = info
                .get("title")
                .and_then(|value| value.as_str())
                .map(|value| value.to_string());
            let authors = info
                .get("authors")
                .and_then(|value| value.as_array())
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let published_year = info
                .get("publishedDate")
                .and_then(|value| value.as_str())
                .and_then(|value| extract_year(value));
            let identifiers = info
                .get("industryIdentifiers")
                .and_then(|value| value.as_array())
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|entry| {
                            entry
                                .get("identifier")
                                .and_then(|value| value.as_str())
                                .map(|s| s.to_string())
                        })
                        .collect()
                })
                .unwrap_or_default();
            let cover_url = info
                .get("imageLinks")
                .and_then(|value| {
                    value
                        .get("thumbnail")
                        .or_else(|| value.get("smallThumbnail"))
                })
                .and_then(|value| value.as_str())
                .map(|value| value.replace("http://", "https://"));

            EnrichmentCandidate {
                id: Uuid::new_v4().to_string(),
                title,
                authors,
                published_year,
                language: extract_google_language(&info),
                identifiers,
                cover_url,
                source: "Google Books".to_string(),
                confidence: if index == 0 { 0.85 } else { 0.7 },
                genres: extract_google_genres(&info),
            }
        })
        .collect()
}

fn fetch_apple_books_isbn(isbn: &str, language: Option<&str>) -> Vec<EnrichmentCandidate> {
    let mut collected: Vec<EnrichmentCandidate> = vec![];
    for (idx, country) in apple_country_candidates(language).into_iter().enumerate() {
        let url = format!(
            "https://itunes.apple.com/lookup?isbn={}&entity=ebook&country={}&limit=5",
            urlencoding::encode(isbn),
            urlencoding::encode(country.trim())
        );
        let data = match fetch_json_with_retry(&url) {
            Some(value) => value,
            None => continue,
        };
        let mut parsed = parse_apple_books_candidates(&data, Some(isbn));
        if idx > 0 {
            for candidate in &mut parsed {
                candidate.confidence = (candidate.confidence - (idx as f64 * 0.02)).max(0.45);
            }
        }
        collected.extend(parsed);
        if collected.len() >= 5 {
            break;
        }
    }
    dedupe_enrichment_candidates(collected, 5)
}

fn fetch_apple_books_search(
    title: &str,
    author: Option<&str>,
    language: Option<&str>,
) -> Vec<EnrichmentCandidate> {
    let term = match author {
        Some(author_val) if !author_val.trim().is_empty() => format!("{} {}", title, author_val),
        _ => title.to_string(),
    };
    let mut collected: Vec<EnrichmentCandidate> = vec![];
    for (idx, country) in apple_country_candidates(language).into_iter().enumerate() {
        let url = format!(
            "https://itunes.apple.com/search?term={}&media=ebook&entity=ebook&country={}&limit=5",
            urlencoding::encode(term.trim()),
            urlencoding::encode(country.trim())
        );
        let data = match fetch_json_with_retry(&url) {
            Some(value) => value,
            None => continue,
        };
        let mut parsed = parse_apple_books_candidates(&data, None);
        if idx > 0 {
            for candidate in &mut parsed {
                candidate.confidence = (candidate.confidence - (idx as f64 * 0.02)).max(0.45);
            }
        }
        collected.extend(parsed);
        if collected.len() >= 5 {
            break;
        }
    }
    dedupe_enrichment_candidates(collected, 5)
}

fn fetch_json_with_retry(url: &str) -> Option<serde_json::Value> {
    const METADATA_HTTP_TIMEOUT_SECS: u64 = 6;
    const METADATA_HTTP_MAX_RETRIES: u64 = 1;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(METADATA_HTTP_TIMEOUT_SECS))
        .build()
        .ok()?;

    for attempt in 0..=METADATA_HTTP_MAX_RETRIES {
        let response = client
            .get(url)
            .header(reqwest::header::ACCEPT, "application/json")
            .send();

        let response = match response {
            Ok(value) => value,
            Err(_) => {
                if attempt < METADATA_HTTP_MAX_RETRIES {
                    std::thread::sleep(Duration::from_millis(350 * (attempt + 1)));
                    continue;
                }
                return None;
            }
        };

        let status = response.status();
        if status.is_success() {
            return response.json::<serde_json::Value>().ok();
        }

        if (status.as_u16() == 429 || status.is_server_error()) && attempt < METADATA_HTTP_MAX_RETRIES {
            let retry_after_ms = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
                .map(|value| value * 1000)
                .unwrap_or(350 * (attempt + 1));
            std::thread::sleep(Duration::from_millis(retry_after_ms.min(4_000)));
            continue;
        }

        return None;
    }

    None
}

fn fetch_text_with_retry(url: &str) -> Result<String, String> {
    const METADATA_HTTP_TIMEOUT_SECS: u64 = 6;
    const METADATA_HTTP_MAX_RETRIES: u64 = 1;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(METADATA_HTTP_TIMEOUT_SECS))
        .build()
        .map_err(|err| err.to_string())?;

    for attempt in 0..=METADATA_HTTP_MAX_RETRIES {
        let response = client.get(url).send();
        let response = match response {
            Ok(value) => value,
            Err(err) => {
                if attempt < METADATA_HTTP_MAX_RETRIES {
                    std::thread::sleep(Duration::from_millis(350 * (attempt + 1)));
                    continue;
                }
                return Err(err.to_string());
            }
        };

        let status = response.status();
        if status.is_success() {
            return response.text().map_err(|err| err.to_string());
        }

        if (status.as_u16() == 429 || status.is_server_error()) && attempt < METADATA_HTTP_MAX_RETRIES {
            let retry_after_ms = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
                .map(|value| value * 1000)
                .unwrap_or(350 * (attempt + 1));
            std::thread::sleep(Duration::from_millis(retry_after_ms.min(4_000)));
            continue;
        }

        return Err(format!("HTTP {}", status));
    }

    Err("Request failed".to_string())
}

fn parse_apple_books_candidates(
    data: &serde_json::Value,
    isbn: Option<&str>,
) -> Vec<EnrichmentCandidate> {
    let items = data
        .get("results")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();

    items
        .iter()
        .filter(|item| {
            item.get("kind")
                .and_then(|value| value.as_str())
                .map(|value| value == "ebook")
                .unwrap_or(true)
        })
        .take(5)
        .enumerate()
        .map(|(index, item)| {
            let title = item
                .get("trackName")
                .and_then(|value| value.as_str())
                .map(|value| value.to_string());
            let authors = item
                .get("artistName")
                .and_then(|value| value.as_str())
                .map(|value| vec![value.to_string()])
                .unwrap_or_default();
            let published_year = item
                .get("releaseDate")
                .and_then(|value| value.as_str())
                .and_then(extract_year);
            let identifiers = isbn
                .map(|value| vec![value.to_string()])
                .unwrap_or_default();
            let cover_url = item
                .get("artworkUrl100")
                .or_else(|| item.get("artworkUrl60"))
                .and_then(|value| value.as_str())
                .map(to_high_res_apple_artwork_url);

            EnrichmentCandidate {
                id: Uuid::new_v4().to_string(),
                title,
                authors,
                published_year,
                language: extract_apple_language(item),
                identifiers,
                cover_url,
                source: "Apple Books".to_string(),
                confidence: if isbn.is_some() {
                    0.93f64 - (index as f64 * 0.03)
                } else {
                    0.78f64 - (index as f64 * 0.04)
                },
                genres: extract_apple_genres(item),
            }
        })
        .collect()
}

fn apple_country_candidates(language: Option<&str>) -> Vec<String> {
    let mut countries: Vec<String> = vec![];

    if let Ok(env_country) = std::env::var("FOLIO_METADATA_COUNTRY") {
        let trimmed = env_country.trim().to_uppercase();
        if trimmed.len() == 2 {
            countries.push(trimmed);
        }
    }

    for country in countries_for_language(language) {
        if !countries.contains(&country) {
            countries.push(country);
        }
    }

    if !countries.contains(&"US".to_string()) {
        countries.push("US".to_string());
    }
    countries
}

fn countries_for_language(language: Option<&str>) -> Vec<String> {
    let lang = language.unwrap_or("").trim().to_lowercase();
    if lang.is_empty() {
        return vec![];
    }
    let primary = lang.split(['-', '_']).next().unwrap_or("").to_string();

    match primary.as_str() {
        "nl" => vec!["NL".to_string(), "BE".to_string()],
        "de" => vec!["DE".to_string(), "AT".to_string(), "CH".to_string()],
        "fr" => vec!["FR".to_string(), "BE".to_string(), "CA".to_string()],
        "es" => vec!["ES".to_string(), "MX".to_string()],
        "it" => vec!["IT".to_string()],
        "pt" => vec!["PT".to_string(), "BR".to_string()],
        "sv" => vec!["SE".to_string()],
        "no" | "nb" | "nn" => vec!["NO".to_string()],
        "da" => vec!["DK".to_string()],
        "fi" => vec!["FI".to_string()],
        "pl" => vec!["PL".to_string()],
        "cs" => vec!["CZ".to_string()],
        "hu" => vec!["HU".to_string()],
        "ro" => vec!["RO".to_string()],
        "tr" => vec!["TR".to_string()],
        "el" => vec!["GR".to_string()],
        "ru" => vec!["RU".to_string()],
        "uk" => vec!["UA".to_string()],
        "ja" => vec!["JP".to_string()],
        "ko" => vec!["KR".to_string()],
        "zh" => vec!["CN".to_string(), "TW".to_string(), "HK".to_string()],
        "en" => vec!["US".to_string(), "GB".to_string()],
        _ => vec![],
    }
}

fn extract_google_language(info: &serde_json::Value) -> Option<String> {
    info.get("language")
        .and_then(|value| value.as_str())
        .and_then(normalize_language_code)
}

fn extract_apple_language(item: &serde_json::Value) -> Option<String> {
    item.get("language")
        .and_then(|value| value.as_str())
        .and_then(normalize_language_code)
}

fn extract_google_genres(info: &serde_json::Value) -> Vec<String> {
    let mut genres = json_collect_strings(info, &["categories"], 12);
    if let Some(main) = info.get("mainCategory").and_then(|value| value.as_str()) {
        let trimmed = main.trim();
        if !trimmed.is_empty() {
            genres.push(trimmed.to_string());
        }
    }
    genres.sort();
    genres.dedup();
    genres
}

fn extract_apple_genres(item: &serde_json::Value) -> Vec<String> {
    let mut genres = json_collect_strings(item, &["genres"], 12);
    if let Some(primary) = item.get("primaryGenreName").and_then(|value| value.as_str()) {
        let trimmed = primary.trim();
        if !trimmed.is_empty() {
            genres.push(trimmed.to_string());
        }
    }
    genres.sort();
    genres.dedup();
    genres
}

fn extract_openlibrary_language(item: &serde_json::Value) -> Option<String> {
    if let Some(value) = item.get("language") {
        if let Some(code) = parse_openlibrary_language_value(value) {
            return Some(code);
        }
    }
    if let Some(value) = item.get("languages") {
        if let Some(code) = parse_openlibrary_language_value(value) {
            return Some(code);
        }
    }
    None
}

fn extract_openlibrary_subjects(item: &serde_json::Value) -> Vec<String> {
    let mut subjects = json_collect_strings(item, &["subject", "subjects"], 12);
    subjects.sort();
    subjects.dedup();
    subjects
}

fn parse_openlibrary_language_value(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => normalize_language_code(text),
        serde_json::Value::Array(values) => {
            values.iter().find_map(parse_openlibrary_language_value)
        }
        serde_json::Value::Object(map) => map
            .get("key")
            .and_then(|key| key.as_str())
            .and_then(normalize_language_code),
        _ => None,
    }
}

fn normalize_language_code(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_lowercase();
    if trimmed.is_empty() {
        return None;
    }

    let tail = trimmed
        .rsplit('/')
        .next()
        .unwrap_or(trimmed.as_str())
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_string();
    if tail.len() == 2 && tail.chars().all(|c| c.is_ascii_alphabetic()) {
        return Some(tail);
    }

    let mapped = match tail.as_str() {
        "eng" => "en",
        "nld" | "dut" => "nl",
        "deu" | "ger" => "de",
        "fra" | "fre" => "fr",
        "spa" => "es",
        "ita" => "it",
        "por" => "pt",
        "pol" => "pl",
        "ces" | "cze" => "cs",
        "hun" => "hu",
        "ron" | "rum" => "ro",
        "ell" | "gre" => "el",
        "tur" => "tr",
        "rus" => "ru",
        "ukr" => "uk",
        "jpn" => "ja",
        "kor" => "ko",
        "zho" | "chi" => "zh",
        "swe" => "sv",
        "nor" => "no",
        "dan" => "da",
        "fin" => "fi",
        _ => return None,
    };
    Some(mapped.to_string())
}

fn dedupe_enrichment_candidates(
    candidates: Vec<EnrichmentCandidate>,
    max_items: usize,
) -> Vec<EnrichmentCandidate> {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut deduped: Vec<EnrichmentCandidate> = vec![];
    for candidate in candidates {
        let key = format!(
            "{}|{}|{}",
            candidate
                .title
                .as_deref()
                .unwrap_or("")
                .trim()
                .to_lowercase(),
            candidate.authors.join(",").trim().to_lowercase(),
            candidate.published_year.unwrap_or_default()
        );
        if seen.insert(key) {
            deduped.push(candidate);
            if deduped.len() >= max_items {
                break;
            }
        }
    }
    deduped
}

fn to_high_res_apple_artwork_url(url: &str) -> String {
    let secure = url.replace("http://", "https://");
    let upgraded = Regex::new(r"/\d+x\d+bb\.(jpg|png)$")
        .ok()
        .map(|re| re.replace(&secure, "/1200x1200bb.$1").to_string())
        .unwrap_or(secure);
    Regex::new(r"/source/\d+x\d+bb\.(jpg|png)$")
        .ok()
        .map(|re| re.replace(&upgraded, "/source/1200x1200bb.$1").to_string())
        .unwrap_or(upgraded)
}

fn get_bol_access_token() -> Option<String> {
    let now = chrono::Utc::now().timestamp_millis();
    let cache = BOL_TOKEN_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some(token) = guard.clone() {
            // Refresh shortly before expiry to avoid edge race during requests.
            if token.expires_at > now + 15_000 {
                return Some(token.access_token);
            }
        }
    }

    let client_id = match std::env::var("BOL_CLIENT_ID") {
        Ok(value) if !value.trim().is_empty() => value,
        _ => return None,
    };
    let client_secret = match std::env::var("BOL_CLIENT_SECRET") {
        Ok(value) if !value.trim().is_empty() => value,
        _ => return None,
    };

    let client = reqwest::blocking::Client::new();
    let response = match client
        .post("https://login.bol.com/token?grant_type=client_credentials")
        .basic_auth(client_id, Some(client_secret))
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
    {
        Ok(value) => value,
        Err(err) => {
            log::warn!("bol token request failed: {}", err);
            return None;
        }
    };
    if !response.status().is_success() {
        log::warn!("bol token request returned {}", response.status());
        return None;
    }

    let data: serde_json::Value = match response.json() {
        Ok(value) => value,
        Err(err) => {
            log::warn!("bol token parse failed: {}", err);
            return None;
        }
    };

    let access_token = match data.get("access_token").and_then(|value| value.as_str()) {
        Some(value) if !value.is_empty() => value.to_string(),
        _ => return None,
    };
    let expires_in = data
        .get("expires_in")
        .and_then(|value| value.as_i64())
        .unwrap_or(299);
    let token = BolAccessToken {
        access_token: access_token.clone(),
        expires_at: now + (expires_in * 1000),
    };

    if let Ok(mut guard) = cache.lock() {
        *guard = Some(token);
    }
    Some(access_token)
}

fn json_find_string(value: &serde_json::Value, key: &str) -> Option<String> {
    match value {
        serde_json::Value::Object(map) => {
            if let Some(found) = map.get(key).and_then(|entry| entry.as_str()) {
                let trimmed = found.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
            for entry in map.values() {
                if let Some(found) = json_find_string(entry, key) {
                    return Some(found);
                }
            }
            None
        }
        serde_json::Value::Array(values) => {
            values.iter().find_map(|entry| json_find_string(entry, key))
        }
        _ => None,
    }
}

fn json_collect_strings(value: &serde_json::Value, keys: &[&str], max_items: usize) -> Vec<String> {
    let mut values: Vec<String> = vec![];
    for key in keys {
        collect_strings_for_key(value, key, &mut values);
    }
    values.dedup();
    values.into_iter().take(max_items).collect()
}

fn collect_strings_for_key(value: &serde_json::Value, key: &str, out: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            if let Some(found) = map.get(key) {
                match found {
                    serde_json::Value::String(item) => {
                        let trimmed = item.trim();
                        if !trimmed.is_empty() {
                            out.push(trimmed.to_string());
                        }
                    }
                    serde_json::Value::Array(items) => {
                        for item in items {
                            if let Some(text) = item.as_str() {
                                let trimmed = text.trim();
                                if !trimmed.is_empty() {
                                    out.push(trimmed.to_string());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            for item in map.values() {
                collect_strings_for_key(item, key, out);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                collect_strings_for_key(item, key, out);
            }
        }
        _ => {}
    }
}

fn json_find_first_image_url(value: &serde_json::Value) -> Option<String> {
    let images = value.get("images").and_then(|entry| entry.as_array())?;
    for image in images {
        if let Some(url) = image.get("url").and_then(|entry| entry.as_str()) {
            if !url.trim().is_empty() {
                return Some(url.to_string());
            }
        }
        if let Some(url) = image.get("s").and_then(|entry| entry.as_str()) {
            if !url.trim().is_empty() {
                return Some(url.to_string());
            }
        }
    }
    None
}

fn isbn_to_ean13(value: &str) -> Option<String> {
    let normalized = normalize_isbn(value)?;
    if normalized.len() == 13 {
        return Some(normalized);
    }
    if normalized.len() != 10 {
        return None;
    }

    let base = format!("978{}", &normalized[..9]);
    let mut sum = 0u32;
    for (index, ch) in base.chars().enumerate() {
        let digit = ch.to_digit(10)?;
        let weight = if index % 2 == 0 { 1 } else { 3 };
        sum += digit * weight;
    }
  let check = (10 - (sum % 10)) % 10;
  Some(format!("{}{}", base, check))
}

fn fetch_archive_isbn(isbn: &str) -> Vec<EnrichmentCandidate> {
    let normalized_target = match normalize_isbn(isbn) {
        Some(value) => value,
        None => return vec![],
    };
    let query = format!("isbn:({}) AND mediatype:(texts)", normalized_target);
    let url = format!(
        "https://archive.org/advancedsearch.php?q={}&fl[]=title&fl[]=creator&fl[]=year&fl[]=isbn&fl[]=subject&rows=20&page=1&output=json",
        urlencoding::encode(&query)
    );
    let data = match fetch_json_with_retry(&url) {
        Some(value) => value,
        None => return vec![],
    };
    let docs = data
        .get("response")
        .and_then(|value| value.get("docs"))
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();

    let mut candidates: Vec<EnrichmentCandidate> = vec![];
    for (index, doc) in docs.iter().enumerate() {
        let mut identifiers = collect_archive_isbns(doc);
        identifiers.retain(|value| normalize_isbn(value).as_deref() == Some(normalized_target.as_str()));
        if identifiers.is_empty() {
            continue;
        }
        candidates.push(EnrichmentCandidate {
            id: Uuid::new_v4().to_string(),
            title: json_find_string(doc, "title"),
            authors: json_collect_strings(doc, &["creator"], 3),
            published_year: json_find_string(doc, "year").and_then(|value| extract_year(&value)),
            language: None,
            identifiers,
            cover_url: None,
            source: "Internet Archive".to_string(),
            confidence: 0.68f64 - (index as f64 * 0.02),
            genres: json_collect_strings(doc, &["subject"], 12),
        });
        if candidates.len() >= MAX_METADATA_CANDIDATES {
            break;
        }
    }
    dedupe_enrichment_candidates(candidates, MAX_METADATA_CANDIDATES)
}

fn fetch_openbd_isbn(isbn: &str) -> Vec<EnrichmentCandidate> {
    let normalized = match normalize_isbn(isbn) {
        Some(value) => value,
        None => return vec![],
    };
    let url = format!(
        "https://api.openbd.jp/v1/get?isbn={}",
        urlencoding::encode(&normalized)
    );
    let response = match fetch_text_with_retry(&url) {
        Ok(value) => value,
        Err(_) => return vec![],
    };
    let rows: Vec<Option<serde_json::Value>> = match serde_json::from_str(&response) {
        Ok(value) => value,
        Err(_) => return vec![],
    };
    let Some(Some(entry)) = rows.into_iter().next() else {
        return vec![];
    };

    let title = entry
        .get("summary")
        .and_then(|value| value.get("title"))
        .and_then(|value| value.as_str())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            entry
                .get("onix")
                .and_then(|value| value.get("DescriptiveDetail"))
                .and_then(|value| value.get("TitleDetail"))
                .and_then(|value| value.get("TitleElement"))
                .and_then(|value| value.get("TitleText"))
                .and_then(|value| value.get("content"))
                .and_then(|value| value.as_str())
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        });
    let authors = parse_openbd_authors(&entry);
    let published_year = entry
        .get("summary")
        .and_then(|value| value.get("pubdate"))
        .and_then(|value| value.as_str())
        .and_then(extract_year);
    let cover_url = entry
        .get("summary")
        .and_then(|value| value.get("cover"))
        .and_then(|value| value.as_str())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());

    vec![EnrichmentCandidate {
        id: Uuid::new_v4().to_string(),
        title,
        authors,
        published_year,
        language: Some("ja".to_string()),
        identifiers: vec![normalized],
        cover_url,
        source: "OpenBD".to_string(),
        confidence: 0.74,
        genres: vec![],
    }]
}

fn parse_openbd_authors(entry: &serde_json::Value) -> Vec<String> {
    let from_summary = entry
        .get("summary")
        .and_then(|value| value.get("author"))
        .and_then(|value| value.as_str())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    if let Some(author) = from_summary {
        return vec![author];
    }

    if let Some(contributors) = entry
        .get("onix")
        .and_then(|value| value.get("DescriptiveDetail"))
        .and_then(|value| value.get("Contributor"))
        .and_then(|value| value.as_array())
    {
        let mut authors: Vec<String> = vec![];
        for contributor in contributors.iter().take(3) {
            let name = contributor
                .get("PersonName")
                .and_then(|value| value.get("content"))
                .and_then(|value| value.as_str())
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty());
            if let Some(name) = name {
                authors.push(name);
            }
        }
        return authors;
    }
    vec![]
}

fn fetch_archive_search(title: &str, author: Option<&str>) -> Vec<EnrichmentCandidate> {
    let mut terms = vec![format!("title:({})", title.trim())];
    if let Some(author_value) = author {
        if !author_value.trim().is_empty() {
            terms.push(format!("creator:({})", author_value.trim()));
        }
    }
    terms.push("mediatype:(texts)".to_string());
    let query = terms.join(" AND ");
    let url = format!(
        "https://archive.org/advancedsearch.php?q={}&fl[]=title&fl[]=creator&fl[]=year&fl[]=isbn&fl[]=subject&rows=10&page=1&output=json",
        urlencoding::encode(&query)
    );
    let data = match fetch_json_with_retry(&url) {
        Some(value) => value,
        None => return vec![],
    };
    let docs = data
        .get("response")
        .and_then(|value| value.get("docs"))
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();

    let mut candidates: Vec<EnrichmentCandidate> = vec![];
    for (index, doc) in docs.iter().enumerate() {
        let title_value = json_find_string(doc, "title");
        if title_value.is_none() {
            continue;
        }
        let identifiers = collect_archive_isbns(doc);
        candidates.push(EnrichmentCandidate {
            id: Uuid::new_v4().to_string(),
            title: title_value,
            authors: json_collect_strings(doc, &["creator"], 3),
            published_year: json_find_string(doc, "year").and_then(|value| extract_year(&value)),
            language: None,
            identifiers,
            cover_url: None,
            source: "Internet Archive".to_string(),
            confidence: 0.58f64 - (index as f64 * 0.02),
            genres: json_collect_strings(doc, &["subject"], 12),
        });
        if candidates.len() >= MAX_METADATA_CANDIDATES {
            break;
        }
    }
    dedupe_enrichment_candidates(candidates, MAX_METADATA_CANDIDATES)
}

fn collect_archive_isbns(value: &serde_json::Value) -> Vec<String> {
    let mut found: Vec<String> = vec![];
    if let Some(entry) = value.get("isbn") {
        match entry {
            serde_json::Value::String(text) => {
                if let Some(normalized) = normalize_isbn(text) {
                    found.push(normalized);
                }
            }
            serde_json::Value::Array(values) => {
                for item in values {
                    if let Some(text) = item.as_str() {
                        if let Some(normalized) = normalize_isbn(text) {
                            found.push(normalized);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    found.sort();
    found.dedup();
    found
}

fn fetch_isfdb_isbn(isbn: &str, endpoint: Option<&str>) -> Vec<EnrichmentCandidate> {
    let base = endpoint
        .unwrap_or("https://www.isfdb.org/cgi-bin/se.cgi")
        .trim();
    if base.is_empty() {
        return vec![];
    }
    if metadata_debug_enabled() {
        log::info!("[metadata-debug] ISFDB ISBN lookup start isbn={} endpoint={}", isbn, base);
    }
    let url = format!("{}?arg={}&type=ISBN", base, urlencoding::encode(isbn),);
    let body = match fetch_text_with_retry(&url) {
        Ok(value) => value,
        Err(_) => return vec![],
    };
    if metadata_debug_enabled() {
        log::info!(
            "[metadata-debug] ISFDB ISBN lookup response bytes={}",
            body.len()
        );
    }
    let candidates = parse_isfdb_publications(&body, isbn);
    if metadata_debug_enabled() {
        log::info!(
            "[metadata-debug] ISFDB ISBN lookup produced {} candidates: {}",
            candidates.len(),
            preview_candidate_titles(&candidates)
        );
    }
    candidates
}

fn fetch_isfdb_search(
    title: &str,
    author: Option<&str>,
    endpoint: Option<&str>,
) -> Vec<EnrichmentCandidate> {
    let base = endpoint
        .unwrap_or("https://www.isfdb.org/cgi-bin/se.cgi")
        .trim();
    if base.is_empty() {
        return vec![];
    }
    let query = match author {
        Some(author_value) if !author_value.trim().is_empty() => {
            format!("{} {}", title.trim(), author_value.trim())
        }
        _ => title.trim().to_string(),
    };
    let url = format!(
        "{}?arg={}&type=Fiction+Titles",
        base,
        urlencoding::encode(&query),
    );
    if metadata_debug_enabled() {
        log::info!(
            "[metadata-debug] ISFDB title lookup start query=\"{}\" endpoint={}",
            query,
            base
        );
    }
    let body = match fetch_text_with_retry(&url) {
        Ok(value) => value,
        Err(_) => return vec![],
    };
    if metadata_debug_enabled() {
        log::info!(
            "[metadata-debug] ISFDB title lookup response bytes={}",
            body.len()
        );
    }
    let candidates = parse_isfdb_titles(&body);
    if metadata_debug_enabled() {
        log::info!(
            "[metadata-debug] ISFDB title lookup produced {} candidates: {}",
            candidates.len(),
            preview_candidate_titles(&candidates)
        );
    }
    candidates
}

fn parse_isfdb_publications(html: &str, fallback_isbn: &str) -> Vec<EnrichmentCandidate> {
    let row_regex = match Regex::new(r#"(?is)<tr[^>]*class="table[01]"[^>]*>(.*?)</tr>"#) {
        Ok(value) => value,
        Err(_) => return vec![],
    };
    let cell_regex = match Regex::new(r#"(?is)<td[^>]*>(.*?)</td>"#) {
        Ok(value) => value,
        Err(_) => return vec![],
    };

    let mut candidates: Vec<EnrichmentCandidate> = vec![];
    let mut total_rows = 0usize;
    let mut invalid_rows = 0usize;
    for (index, row_match) in row_regex.captures_iter(html).enumerate() {
        total_rows += 1;
        let row_html = row_match.get(1).map(|value| value.as_str()).unwrap_or("");
        let mut cells: Vec<String> = vec![];
        for cell_match in cell_regex.captures_iter(row_html) {
            let raw = cell_match.get(1).map(|value| value.as_str()).unwrap_or("");
            cells.push(html_to_text(raw));
        }
        if cells.len() < 5 {
            invalid_rows += 1;
            continue;
        }

        let title = non_empty(cells.first().cloned().unwrap_or_default());
        let published_year = extract_year(cells.get(1).map(|value| value.as_str()).unwrap_or(""));
        let authors = parse_comma_names(cells.get(2).map(|value| value.as_str()).unwrap_or(""));
        let identifiers =
            match normalize_isbn(cells.get(4).map(|value| value.as_str()).unwrap_or("")) {
                Some(normalized) => vec![normalized],
                None => vec![fallback_isbn.to_string()],
            };

        candidates.push(EnrichmentCandidate {
            id: Uuid::new_v4().to_string(),
            title,
            authors,
            published_year,
            language: None,
            identifiers,
            cover_url: None,
            source: "ISFDB".to_string(),
            confidence: 0.72f64 - (index as f64 * 0.03),
            genres: vec![],
        });
        if candidates.len() >= 5 {
            break;
        }
    }
    let deduped = dedupe_enrichment_candidates(candidates, MAX_METADATA_CANDIDATES);
    if metadata_debug_enabled() {
        log::info!(
            "[metadata-debug] ISFDB publications parse rows={} invalid_rows={} deduped={}",
            total_rows,
            invalid_rows,
            deduped.len()
        );
    }
    deduped
}

fn parse_isfdb_titles(html: &str) -> Vec<EnrichmentCandidate> {
    let row_regex = match Regex::new(r#"(?is)<tr[^>]*class="table[12]"[^>]*>(.*?)</tr>"#) {
        Ok(value) => value,
        Err(_) => return vec![],
    };
    let cell_regex = match Regex::new(r#"(?is)<td[^>]*>(.*?)</td>"#) {
        Ok(value) => value,
        Err(_) => return vec![],
    };
    let language_regex = match Regex::new(r#"^[A-Za-z][A-Za-z\s-]+$"#) {
        Ok(value) => value,
        Err(_) => return vec![],
    };

    let mut candidates: Vec<EnrichmentCandidate> = vec![];
    let mut total_rows = 0usize;
    let mut invalid_rows = 0usize;
    let mut skipped_non_book_type = 0usize;
    let mut skipped_type_counts: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    for (index, row_match) in row_regex.captures_iter(html).enumerate() {
        total_rows += 1;
        let row_html = row_match.get(1).map(|value| value.as_str()).unwrap_or("");
        let mut cells: Vec<String> = vec![];
        for cell_match in cell_regex.captures_iter(row_html) {
            let raw = cell_match.get(1).map(|value| value.as_str()).unwrap_or("");
            cells.push(html_to_text(raw));
        }
        if cells.len() < 5 {
            invalid_rows += 1;
            continue;
        }

        let content_type = cells
            .get(1)
            .map(|value| value.to_uppercase())
            .unwrap_or_default();
        if !(content_type.contains("NOVEL")
            || content_type.contains("SHORTFICTION")
            || content_type.contains("NOVELLA")
            || content_type.contains("NOVELETTE")
            || content_type.contains("SHORTSTORY")
            || content_type.contains("SERIAL")
            || content_type.contains("COLLECTION")
            || content_type.contains("ANTHOLOGY")
            || content_type.contains("OMNIBUS")
            || content_type.contains("NONFICTION"))
        {
            skipped_non_book_type += 1;
            *skipped_type_counts.entry(content_type).or_insert(0) += 1;
            continue;
        }

        let title = non_empty(cells.get(3).cloned().unwrap_or_default());
        let authors = parse_comma_names(cells.get(4).map(|value| value.as_str()).unwrap_or(""));
        let published_year = extract_year(cells.first().map(|value| value.as_str()).unwrap_or(""));
        let language = cells
            .get(2)
            .map(|value| value.trim().to_string())
            .filter(|value| language_regex.is_match(value))
            .and_then(|value| normalize_language_name(&value));
        let genres = parse_isfdb_genres(cells.get(5).map(|value| value.as_str()).unwrap_or(""));

        candidates.push(EnrichmentCandidate {
            id: Uuid::new_v4().to_string(),
            title,
            authors,
            published_year,
            language,
            identifiers: vec![],
            cover_url: None,
            source: "ISFDB".to_string(),
            confidence: 0.62f64 - (index as f64 * 0.03),
            genres,
        });
        if candidates.len() >= 5 {
            break;
        }
    }
    let deduped = dedupe_enrichment_candidates(candidates, MAX_METADATA_CANDIDATES);
    if metadata_debug_enabled() {
        let skipped_type_summary = skipped_type_counts
            .iter()
            .map(|(kind, count)| format!("{}={}", kind, count))
            .collect::<Vec<String>>()
            .join(", ");
        log::info!(
            "[metadata-debug] ISFDB titles parse rows={} invalid_rows={} skipped_non_book_type={} skipped_types=[{}] deduped={}",
            total_rows,
            invalid_rows,
            skipped_non_book_type,
            skipped_type_summary,
            deduped.len()
        );
    }
    deduped
}

fn parse_comma_names(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|part| part.trim())
        .filter(|part| !part.is_empty() && *part != "&nbsp;")
        .take(3)
        .map(|part| part.to_string())
        .collect()
}

fn html_to_text(value: &str) -> String {
    let without_tags = Regex::new(r"(?is)<[^>]+>")
        .ok()
        .map(|re| re.replace_all(value, " ").to_string())
        .unwrap_or_else(|| value.to_string());
    decode_html_entities(&without_tags)
        .split_whitespace()
        .collect::<Vec<&str>>()
        .join(" ")
}

fn decode_html_entities(value: &str) -> String {
    let mut decoded = value
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">");

    let numeric_regex = match Regex::new(r"&#(x?[0-9A-Fa-f]+);") {
        Ok(value) => value,
        Err(_) => return decoded,
    };
    decoded = numeric_regex
        .replace_all(&decoded, |captures: &regex::Captures| {
            let raw = captures.get(1).map(|value| value.as_str()).unwrap_or("");
            let parsed = if let Some(hex) = raw.strip_prefix('x').or_else(|| raw.strip_prefix('X'))
            {
                u32::from_str_radix(hex, 16).ok()
            } else {
                raw.parse::<u32>().ok()
            };
            parsed
                .and_then(char::from_u32)
                .map(|ch| ch.to_string())
                .unwrap_or_default()
        })
        .to_string();

    decoded
}

fn normalize_language_name(value: &str) -> Option<String> {
    let lowered = value.trim().to_lowercase();
    match lowered.as_str() {
        "english" => Some("en".to_string()),
        "dutch" => Some("nl".to_string()),
        "german" => Some("de".to_string()),
        "french" => Some("fr".to_string()),
        "spanish" => Some("es".to_string()),
        "italian" => Some("it".to_string()),
        "portuguese" => Some("pt".to_string()),
        "polish" => Some("pl".to_string()),
        "czech" => Some("cs".to_string()),
        "hungarian" => Some("hu".to_string()),
        "romanian" => Some("ro".to_string()),
        "turkish" => Some("tr".to_string()),
        "greek" => Some("el".to_string()),
        "russian" => Some("ru".to_string()),
        "ukrainian" => Some("uk".to_string()),
        "japanese" => Some("ja".to_string()),
        "korean" => Some("ko".to_string()),
        "chinese" => Some("zh".to_string()),
        "swedish" => Some("sv".to_string()),
        "norwegian" => Some("no".to_string()),
        "danish" => Some("da".to_string()),
        "finnish" => Some("fi".to_string()),
        _ => normalize_language_code(&lowered),
    }
}

fn parse_isfdb_genres(value: &str) -> Vec<String> {
    value
        .split(|ch| [',', ';', '|', '/'].contains(&ch))
        .map(|part| part.trim())
        .filter(|part| !part.is_empty() && *part != "&nbsp;")
        .take(12)
        .map(|part| part.to_string())
        .collect()
}

fn non_empty(value: String) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn fetch_openlibrary_search(title: &str, author: Option<&str>) -> Vec<EnrichmentCandidate> {
    let mut url = format!(
        "https://openlibrary.org/search.json?title={}",
        urlencoding::encode(title)
    );
    if let Some(author) = author {
        url.push_str(&format!("&author={}", urlencoding::encode(author)));
    }
    let data = match fetch_json_with_retry(&url) {
        Some(value) => value,
        None => return vec![],
    };
    let docs = data
        .get("docs")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    docs.iter()
        .take(5)
        .enumerate()
        .map(|(index, doc)| {
            let title = doc
                .get("title")
                .and_then(|value| value.as_str())
                .map(|value| value.to_string());
            let authors = doc
                .get("author_name")
                .and_then(|value| value.as_array())
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let published_year = doc
                .get("first_publish_year")
                .and_then(|value| value.as_i64());
            let identifiers = doc
                .get("isbn")
                .and_then(|value| value.as_array())
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let cover_url = doc
                .get("cover_i")
                .and_then(|value| value.as_i64())
                .map(|value| format!("https://covers.openlibrary.org/b/id/{}-M.jpg", value))
                .or_else(|| {
                    doc.get("cover_edition_key")
                        .and_then(|value| value.as_str())
                        .map(|value| {
                            format!("https://covers.openlibrary.org/b/olid/{}-M.jpg", value)
                        })
                });

            EnrichmentCandidate {
                id: Uuid::new_v4().to_string(),
                title,
                authors,
                published_year,
                language: extract_openlibrary_language(doc),
                identifiers,
                cover_url,
                source: "Open Library".to_string(),
                confidence: 0.7 - index as f64 * 0.05,
                genres: extract_openlibrary_subjects(doc),
            }
        })
        .collect()
}

fn parse_search_query(query: &str) -> (String, Option<String>) {
    let lowered = query.to_lowercase();
    if let Some(result) = split_search_query(query, &lowered, " by ") {
        return result;
    }
    if let Some(result) = split_search_query(query, &lowered, " - ") {
        return result;
    }
    (query.to_string(), None)
}

fn split_search_query(
    original: &str,
    lowered: &str,
    needle: &str,
) -> Option<(String, Option<String>)> {
    let index = lowered.find(needle)?;
    let (title_part, author_part) = original.split_at(index);
    let author = author_part.get(needle.len()..).unwrap_or("").trim();
    let title = title_part.trim();
    if title.is_empty() {
        return None;
    }
    let author = if author.is_empty() {
        None
    } else {
        Some(author.to_string())
    };
    Some((title.to_string(), author))
}

fn fetch_google_search(title: &str, author: Option<&str>) -> Vec<EnrichmentCandidate> {
    let mut terms = vec![format!("intitle:{}", title)];
    if let Some(author) = author {
        terms.push(format!("inauthor:{}", author));
    }
    let url = format!(
        "https://www.googleapis.com/books/v1/volumes?q={}",
        urlencoding::encode(&terms.join("+"))
    );
    let data = match fetch_json_with_retry(&url) {
        Some(value) => value,
        None => return vec![],
    };
    let items = data
        .get("items")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    items
        .iter()
        .take(5)
        .enumerate()
        .map(|(index, item)| {
            let info = item
                .get("volumeInfo")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            let title = info
                .get("title")
                .and_then(|value| value.as_str())
                .map(|value| value.to_string());
            let authors = info
                .get("authors")
                .and_then(|value| value.as_array())
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let published_year = info
                .get("publishedDate")
                .and_then(|value| value.as_str())
                .and_then(|value| extract_year(value));
            let identifiers = info
                .get("industryIdentifiers")
                .and_then(|value| value.as_array())
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|entry| {
                            entry
                                .get("identifier")
                                .and_then(|value| value.as_str())
                                .map(|s| s.to_string())
                        })
                        .collect()
                })
                .unwrap_or_default();
            let cover_url = info
                .get("imageLinks")
                .and_then(|value| {
                    value
                        .get("thumbnail")
                        .or_else(|| value.get("smallThumbnail"))
                })
                .and_then(|value| value.as_str())
                .map(|value| value.replace("http://", "https://"));

            EnrichmentCandidate {
                id: Uuid::new_v4().to_string(),
                title,
                authors,
                published_year,
                language: extract_google_language(&info),
                identifiers,
                cover_url,
                source: "Google Books".to_string(),
                confidence: 0.75 - index as f64 * 0.05,
                genres: extract_google_genres(&info),
            }
        })
        .collect()
}

fn score_candidates(
    mut candidates: Vec<EnrichmentCandidate>,
    title: &str,
    author: Option<&str>,
) -> Vec<EnrichmentCandidate> {
    if metadata_debug_enabled() {
        log::info!(
            "[metadata-debug] score start total={} breakdown=[{}] query_title=\"{}\" query_author=\"{}\"",
            candidates.len(),
            source_breakdown(&candidates),
            title,
            author.unwrap_or("")
        );
    }
    let author = author.unwrap_or("");
    candidates.iter_mut().for_each(|candidate| {
        let title_score = similarity(candidate.title.as_deref().unwrap_or(""), title);
        let author_score = if author.is_empty() {
            1.0
        } else {
            similarity(&candidate.authors.join(" "), author)
        };
        let score = (title_score * 0.7) + (author_score * 0.3);
        candidate.confidence = (candidate.confidence * score).min(0.95);
    });
    let mut filtered: Vec<EnrichmentCandidate> = candidates
        .into_iter()
        .filter(|candidate| candidate.confidence >= 0.45)
        .collect();
    filtered.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if metadata_debug_enabled() {
        log::info!(
            "[metadata-debug] score end kept={} breakdown=[{}]",
            filtered.len(),
            source_breakdown(&filtered)
        );
    }
    filtered
}

fn metadata_debug_enabled() -> bool {
    *METADATA_DEBUG_ENABLED.get_or_init(|| {
        std::env::var("FOLIO_METADATA_DEBUG")
            .ok()
            .map(|value| {
                matches!(
                    value.trim().to_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                )
            })
            .unwrap_or(false)
    })
}

fn preview_candidate_titles(candidates: &[EnrichmentCandidate]) -> String {
    candidates
        .iter()
        .take(5)
        .map(|candidate| candidate.title.clone().unwrap_or_else(|| "<untitled>".to_string()))
        .collect::<Vec<String>>()
        .join(" | ")
}

fn source_breakdown(candidates: &[EnrichmentCandidate]) -> String {
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for candidate in candidates {
        *counts.entry(candidate.source.clone()).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .map(|(source, count)| format!("{}={}", source, count))
        .collect::<Vec<String>>()
        .join(", ")
}

fn limit_candidates_with_source_coverage(
    mut candidates: Vec<EnrichmentCandidate>,
    max_items: usize,
) -> Vec<EnrichmentCandidate> {
    if candidates.len() <= max_items {
        return candidates;
    }
    if metadata_debug_enabled() {
        log::info!(
            "[metadata-debug] limiting candidates total={} max={} breakdown_before=[{}]",
            candidates.len(),
            max_items,
            source_breakdown(&candidates)
        );
    }

    candidates.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut selected: Vec<EnrichmentCandidate> = vec![];
    let mut spillover: Vec<EnrichmentCandidate> = vec![];
    let mut seen_sources: std::collections::HashSet<String> = std::collections::HashSet::new();

    for candidate in candidates {
        if seen_sources.insert(candidate.source.clone()) {
            selected.push(candidate);
        } else {
            spillover.push(candidate);
        }
    }

    selected.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    spillover.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    if selected.len() >= max_items {
        selected.truncate(max_items);
        return selected;
    }

    for candidate in spillover {
        if selected.len() >= max_items {
            break;
        }
        selected.push(candidate);
    }
    if metadata_debug_enabled() {
        log::info!(
            "[metadata-debug] limiting complete selected={} breakdown_after=[{}]",
            selected.len(),
            source_breakdown(&selected)
        );
    }
    selected
}

fn similarity(a: &str, b: &str) -> f64 {
    let a_tokens = tokenize(a);
    let b_tokens = tokenize(b);
    if a_tokens.is_empty() || b_tokens.is_empty() {
        return 0.2;
    }
    let intersection = a_tokens
        .iter()
        .filter(|token| b_tokens.contains(*token))
        .count();
    let union = a_tokens.union(&b_tokens).count();
    intersection as f64 / union as f64
}

fn tokenize(value: &str) -> std::collections::HashSet<String> {
    value
        .to_lowercase()
        .replace(
            |ch: char| !ch.is_ascii_alphanumeric() && !ch.is_whitespace(),
            " ",
        )
        .split_whitespace()
        .map(|token| token.to_string())
        .collect()
}

fn apply_enrichment_candidate(
    _app: &tauri::AppHandle,
    conn: &Connection,
    item_id: &str,
    candidate: &EnrichmentCandidate,
    now: i64,
) -> Result<(), String> {
    let existing: (Option<String>, Option<i64>, Option<String>) = conn
        .query_row(
            "SELECT title, published_year, language FROM items WHERE id = ?1",
            params![item_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(|err| err.to_string())?;

    let title = candidate.title.clone().or(existing.0);
    let published_year = candidate.published_year.or(existing.1);
    let language = candidate.language.clone().or(existing.2);
    conn.execute(
    "UPDATE items SET title = ?1, published_year = ?2, language = ?3, updated_at = ?4 WHERE id = ?5",
    params![title, published_year, language, now, item_id],
  )
  .map_err(|err| err.to_string())?;

    if candidate.title.is_some() {
        insert_field_source_with_source(
            conn,
            item_id,
            "title",
            &candidate.source,
            candidate.confidence,
            now,
        )?;
    }
    if candidate.published_year.is_some() {
        insert_field_source_with_source(
            conn,
            item_id,
            "published_year",
            &candidate.source,
            candidate.confidence,
            now,
        )?;
    }
    if candidate.language.is_some() {
        insert_field_source_with_source(
            conn,
            item_id,
            "language",
            &candidate.source,
            candidate.confidence,
            now,
        )?;
    }

    if !candidate.authors.is_empty() {
        conn.execute(
            "DELETE FROM item_authors WHERE item_id = ?1",
            params![item_id],
        )
        .map_err(|err| err.to_string())?;

        for author in &candidate.authors {
            let author_id = get_or_create_author(conn, author, now)?;
            conn.execute(
        "INSERT OR IGNORE INTO item_authors (item_id, author_id, role, ord) VALUES (?1, ?2, 'author', 0)",
        params![item_id, author_id],
      )
      .map_err(|err| err.to_string())?;
        }
    }

    if !candidate.genres.is_empty() {
        replace_item_genres(
            conn,
            item_id,
            &candidate.genres,
            &candidate.source,
            candidate.confidence,
            now,
        )?;
        insert_field_source_with_source(
            conn,
            item_id,
            "genres",
            &candidate.source,
            candidate.confidence,
            now,
        )?;
    }

    for raw in &candidate.identifiers {
        let normalized = normalize_isbn(raw);
        let value = normalized.unwrap_or_else(|| raw.to_string());
        let id_type = if value.len() == 10 {
            "ISBN10"
        } else if value.len() == 13 {
            "ISBN13"
        } else {
            "OTHER"
        };
        let identifier_id = Uuid::new_v4().to_string();
        conn.execute(
      "INSERT OR IGNORE INTO identifiers (id, item_id, type, value, source, confidence, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
      params![identifier_id, item_id, id_type, value, candidate.source, candidate.confidence, now],
    )
    .map_err(|err| err.to_string())?;
    }

    // Cover fetching is handled separately in apply_fix_candidate with proper error handling
    Ok(())
}

fn replace_item_genres(
    conn: &Connection,
    item_id: &str,
    values: &[String],
    source: &str,
    confidence: f64,
    now: i64,
) -> Result<(), String> {
    let normalized = normalize_genre_values(values);
    conn.execute("DELETE FROM item_genres WHERE item_id = ?1", params![item_id])
        .map_err(|err| err.to_string())?;
    for (genre, raw_value) in normalized {
        conn.execute(
      "INSERT INTO item_genres (id, item_id, genre, raw_value, source, confidence, created_at, updated_at) \
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7) \
       ON CONFLICT(item_id, genre, source) DO UPDATE SET \
         raw_value = excluded.raw_value, \
         confidence = excluded.confidence, \
         updated_at = excluded.updated_at",
      params![Uuid::new_v4().to_string(), item_id, genre, raw_value, source, confidence, now],
    )
    .map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn queue_epub_changes(
    conn: &Connection,
    item_id: &str,
    candidate: &EnrichmentCandidate,
    now: i64,
) -> Result<i64, String> {
    let changes = epub_changes_from_candidate(candidate, false);
    queue_epub_changes_for_item(conn, item_id, &changes, now)
}

fn epub_changes_from_candidate(candidate: &EnrichmentCandidate, apply_cover: bool) -> EpubChangeSet {
    let isbn = candidate
        .identifiers
        .iter()
        .filter_map(|raw| normalize_isbn(raw).or_else(|| Some(raw.to_string())))
        .find(|value| value.len() == 10 || value.len() == 13);

    EpubChangeSet {
        title: candidate.title.clone(),
        author: candidate.authors.first().cloned(),
        isbn,
        description: None,
        apply_cover,
    }
}

fn queue_epub_changes_for_item(
    conn: &Connection,
    item_id: &str,
    changes: &EpubChangeSet,
    now: i64,
) -> Result<i64, String> {
    queue_epub_change_ids_for_item(conn, item_id, changes, now).map(|ids| ids.len() as i64)
}

fn queue_epub_change_ids_for_item(
    conn: &Connection,
    item_id: &str,
    changes: &EpubChangeSet,
    now: i64,
) -> Result<Vec<String>, String> {
    let has_changes = changes.title.is_some()
        || changes.author.is_some()
        || changes.isbn.is_some()
        || changes.description.is_some()
        || changes.apply_cover;
    if !has_changes {
        return Ok(Vec::new());
    }

    let mut created = Vec::new();
    for (file_id, path) in get_active_epub_file_records(conn, item_id)? {
        let mut effective = EpubChangeSet {
            title: None,
            author: None,
            isbn: None,
            description: None,
            apply_cover: false,
        };
        let mut pending = conn
            .prepare(
                "SELECT changes_json FROM pending_changes
             WHERE file_id = ?1 AND type = 'epub_meta' AND status IN ('pending', 'error')
             ORDER BY rowid",
            )
            .map_err(|err| err.to_string())?;
        let rows = pending
            .query_map(params![file_id], |row| row.get::<_, String>(0))
            .map_err(|err| err.to_string())?;
        for row in rows {
            let previous: EpubChangeSet =
                serde_json::from_str(&row.map_err(|err| err.to_string())?)
                    .map_err(|err| err.to_string())?;
            merge_epub_changes(&mut effective, &previous);
        }
        merge_epub_changes(&mut effective, changes);
        let changes_json = serde_json::to_string(&effective).map_err(|err| err.to_string())?;
        let change_id = Uuid::new_v4().to_string();
        conn.execute(
      "INSERT INTO pending_changes (id, file_id, type, from_path, to_path, changes_json, status, created_at) \
       VALUES (?1, ?2, 'epub_meta', ?3, NULL, ?4, 'pending', ?5)",
      params![change_id, file_id, path, changes_json, now],
    )
    .map_err(|err| err.to_string())?;
        // A later operation inherits unresolved fields. Keep its predecessors
        // visible to batch receipts, but outside both retry entry points.
        conn.execute(
            "UPDATE pending_changes
             SET status = 'superseded', error = NULL
             WHERE file_id = ?1 AND type = 'epub_meta' AND status IN ('pending', 'error')
               AND rowid < (SELECT rowid FROM pending_changes WHERE id = ?2)",
            params![file_id, change_id],
        )
        .map_err(|err| err.to_string())?;
        created.push(change_id);
    }

    Ok(created)
}

fn merge_epub_changes(effective: &mut EpubChangeSet, changes: &EpubChangeSet) {
    effective.title = changes.title.clone().or(effective.title.take());
    effective.author = changes.author.clone().or(effective.author.take());
    effective.isbn = changes.isbn.clone().or(effective.isbn.take());
    effective.description = changes.description.clone().or(effective.description.take());
    effective.apply_cover |= changes.apply_cover;
}

fn resolve_candidate_cover_url(candidate: &EnrichmentCandidate) -> Option<String> {
    if let Some(url) = candidate.cover_url.as_ref() {
        let trimmed = url.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }

    let isbn = candidate
        .identifiers
        .iter()
        .filter_map(|raw| normalize_isbn(raw))
        .find(|value| value.len() == 10 || value.len() == 13)?;

    Some(format!(
        "https://covers.openlibrary.org/b/isbn/{}-L.jpg",
        isbn
    ))
}

fn queue_epub_cover_changes_for_item(
    conn: &Connection,
    item_id: &str,
    now: i64,
) -> Result<i64, String> {
    if !has_cover(conn, item_id)? {
        return Ok(0);
    }

    let file_records = get_active_epub_file_records(conn, item_id)?;
    if file_records.is_empty() {
        return Ok(0);
    }

    for (file_id, _) in &file_records {
        conn.execute(
            "DELETE FROM pending_changes WHERE file_id = ?1 AND type = 'epub_cover' AND status = 'pending'",
            params![file_id],
        )
        .map_err(|err| err.to_string())?;
    }

    let (reference_file_id, reference_path) = file_records[0].clone();
    let change_id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO pending_changes (id, file_id, type, from_path, to_path, changes_json, status, created_at) \
         VALUES (?1, ?2, 'epub_cover', ?3, NULL, NULL, 'pending', ?4)",
        params![change_id, reference_file_id, reference_path, now],
    )
    .map_err(|err| err.to_string())?;

    Ok(file_records.len() as i64)
}

fn get_active_epub_file_records(
    conn: &Connection,
    item_id: &str,
) -> Result<Vec<(String, String)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, path \
             FROM files \
             WHERE item_id = ?1 \
               AND status = 'active' \
               AND LOWER(extension) IN ('epub', '.epub') \
             ORDER BY created_at ASC, id ASC",
        )
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![item_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|err| err.to_string())?;
    let mut records = Vec::new();
    for row in rows {
        records.push(row.map_err(|err| err.to_string())?);
    }
    Ok(records)
}

fn insert_field_source_with_source(
    conn: &Connection,
    item_id: &str,
    field: &str,
    source: &str,
    confidence: f64,
    now: i64,
) -> Result<(), String> {
    conn.execute(
    "INSERT INTO item_field_sources (id, item_id, field, source, confidence, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    params![Uuid::new_v4().to_string(), item_id, field, source, confidence, now],
  )
  .map_err(|err| err.to_string())?;
    Ok(())
}

fn render_template(
    template: &str,
    author: &str,
    title: &str,
    year: Option<i64>,
    isbn13: Option<&str>,
    extension: &str,
) -> String {
    let author = sanitize(author);
    let title = sanitize(title);
    let year = year
        .map(|value| value.to_string())
        .unwrap_or_else(|| "Unknown".to_string());
    let isbn13 = isbn13.unwrap_or("Unknown");
    let ext = extension.trim_start_matches('.');
    template
        .replace("{Author}", &author)
        .replace("{Title}", &title)
        .replace("{Year}", &year)
        .replace("{ISBN13}", isbn13)
        .replace("{ext}", ext)
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .map(|ch| match ch {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            _ => ch,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<&str>>()
        .join(" ")
        .trim()
        .to_string()
}

fn resolve_collision(library_root: &str, relative: &str) -> String {
    let base = std::path::Path::new(library_root).join(relative);
    if !base.exists() {
        return base.to_string_lossy().to_string();
    }
    let mut index = 1;
    let stem = base
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("file");
    let ext = base
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    loop {
        let filename = if ext.is_empty() {
            format!("{} [{}]", stem, index)
        } else {
            format!("{} [{}].{}", stem, index, ext)
        };
        let candidate = base.with_file_name(filename);
        if !candidate.exists() {
            return candidate.to_string_lossy().to_string();
        }
        index += 1;
    }
}

fn db_path(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    let app_dir = app.path().app_data_dir().map_err(|err| err.to_string())?;
    std::fs::create_dir_all(&app_dir).map_err(|err| err.to_string())?;
    Ok(app_dir.join("folio.db"))
}

fn hash_file(path: &std::path::Path) -> Result<String, std::io::Error> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 1024 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let result = hasher.finalize();
    Ok(result.iter().map(|byte| format!("{:02x}", byte)).collect())
}

fn count_scan_targets(root: &str) -> u64 {
    WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .filter(|entry| {
            let ext = entry
                .path()
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or("")
                .to_lowercase();
            ext == "epub" || ext == "pdf" || ext == "mobi"
        })
        .count() as u64
}

// eReader device management commands

#[tauri::command]
fn add_ereader_device(
    app: tauri::AppHandle,
    name: String,
    mount_path: String,
) -> Result<EReaderDevice, String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let id = Uuid::new_v4().to_string();
    let is_connected = std::path::Path::new(&mount_path).exists();

    conn.execute(
    "INSERT INTO ereader_devices (id, name, mount_path, device_type, books_subfolder, last_connected_at, created_at) VALUES (?1, ?2, ?3, 'generic', '', ?4, ?5)",
    params![id, name, mount_path, if is_connected { Some(now) } else { None }, now],
  ).map_err(|err| err.to_string())?;

    log::info!("added ereader device: {} at {}", name, mount_path);

    Ok(EReaderDevice {
        id,
        name,
        mount_path,
        device_type: "generic".to_string(),
        books_subfolder: String::new(),
        last_connected_at: if is_connected { Some(now) } else { None },
        is_connected,
    })
}

#[tauri::command]
fn list_ereader_devices(app: tauri::AppHandle) -> Result<Vec<EReaderDevice>, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn
    .prepare("SELECT id, name, mount_path, device_type, books_subfolder, last_connected_at FROM ereader_devices ORDER BY name")
    .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![], |row| {
            let mount_path: String = row.get(2)?;
            let path = std::path::Path::new(&mount_path);
            let is_connected = path.exists() && path.is_dir();
            Ok(EReaderDevice {
                id: row.get(0)?,
                name: row.get(1)?,
                mount_path,
                device_type: row.get(3)?,
                books_subfolder: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                last_connected_at: row.get(5)?,
                is_connected,
            })
        })
        .map_err(|err| err.to_string())?;

    let mut devices = Vec::new();
    for row in rows {
        devices.push(row.map_err(|err| err.to_string())?);
    }
    Ok(devices)
}

#[tauri::command]
fn remove_ereader_device(app: tauri::AppHandle, device_id: String) -> Result<(), String> {
    let conn = open_db(&app)?;
    conn.execute(
        "DELETE FROM ereader_sync_queue WHERE device_id = ?1",
        params![device_id],
    )
    .map_err(|err| err.to_string())?;
    conn.execute(
        "DELETE FROM ereader_devices WHERE id = ?1",
        params![device_id],
    )
    .map_err(|err| err.to_string())?;
    log::info!("removed ereader device: {}", device_id);
    Ok(())
}

#[tauri::command]
fn check_device_connected(app: tauri::AppHandle, device_id: String) -> Result<bool, String> {
    let conn = open_db(&app)?;
    let mount_path: Option<String> = conn
        .query_row(
            "SELECT mount_path FROM ereader_devices WHERE id = ?1",
            params![device_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?;

    match mount_path {
        Some(path) => {
            let connected = std::path::Path::new(&path).exists();
            if connected {
                let now = chrono::Utc::now().timestamp_millis();
                conn.execute(
                    "UPDATE ereader_devices SET last_connected_at = ?1 WHERE id = ?2",
                    params![now, device_id],
                )
                .ok();
            }
            Ok(connected)
        }
        None => Err("Device not found".to_string()),
    }
}

#[tauri::command]
async fn scan_ereader(app: tauri::AppHandle, device_id: String) -> Result<Vec<EReaderBook>, String> {
    let app_handle = app.clone();
    let result =
        tauri::async_runtime::spawn_blocking(move || scan_ereader_sync(app_handle, device_id))
            .await
            .map_err(|err| err.to_string())?;

    match result {
        Ok(books) => Ok(books),
        Err(message) => {
            log::error!("ereader scan failed: {}", message);
            Err(message)
        }
    }
}

fn scan_ereader_sync(app: tauri::AppHandle, device_id: String) -> Result<Vec<EReaderBook>, String> {
    let conn = open_db(&app)?;

    // Get device info
    let (mount_path, books_subfolder): (String, String) = conn
        .query_row(
            "SELECT mount_path, COALESCE(books_subfolder, '') FROM ereader_devices WHERE id = ?1",
            params![device_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|err| err.to_string())?;

    let scan_path = if books_subfolder.is_empty() {
        std::path::PathBuf::from(&mount_path)
    } else {
        std::path::PathBuf::from(&mount_path).join(&books_subfolder)
    };

    if !scan_path.exists() {
        return Err("Device folder does not exist".to_string());
    }

    log::info!("scanning ereader at: {}", scan_path.display());

    // Build maps for matching: hash, ISBN, and normalized title
    let mut hash_map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut isbn_map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut title_map: std::collections::HashMap<String, (String, Vec<String>)> =
        std::collections::HashMap::new();
    let mut normalized_title_map: std::collections::HashMap<String, (String, Vec<String>)> =
        std::collections::HashMap::new();

    // Query items with their files, authors, and identifiers (ISBNs)
    let mut stmt = conn
    .prepare("SELECT items.id, items.title, files.sha256, GROUP_CONCAT(DISTINCT authors.name) as authors, GROUP_CONCAT(DISTINCT identifiers.value) as isbns FROM items LEFT JOIN files ON files.item_id = items.id LEFT JOIN item_authors ON item_authors.item_id = items.id LEFT JOIN authors ON authors.id = item_authors.author_id LEFT JOIN identifiers ON identifiers.item_id = items.id WHERE files.sha256 IS NOT NULL GROUP BY items.id")
    .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })
        .map_err(|err| err.to_string())?;

    for row in rows {
        let (item_id, title, hash, authors, isbns) = row.map_err(|err| err.to_string())?;

        // Hash map
        if let Some(h) = hash {
            hash_map.insert(h, item_id.clone());
        }

        // ISBN map - add all ISBNs for this item
        if let Some(isbn_str) = isbns {
            for isbn in isbn_str.split(',') {
                if let Some(normalized) = normalize_isbn(isbn.trim()) {
                    isbn_map.insert(normalized, item_id.clone());
                }
            }
        }

        // Build author list
        let author_list: Vec<String> = authors
            .unwrap_or_default()
            .split(',')
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string())
            .collect();

        // Title maps (exact and normalized)
        if let Some(t) = title {
            title_map.insert(t.to_lowercase(), (item_id.clone(), author_list.clone()));

            // Also add normalized title
            let normalized = normalize_title_for_matching(&t);
            if !normalized.is_empty() {
                normalized_title_map.insert(normalized, (item_id, author_list));
            }
        }
    }

    let scan_targets: Vec<std::path::PathBuf> = WalkDir::new(&scan_path)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .filter(|entry| is_supported_ereader_book_path(entry.path()))
        .map(|entry| entry.into_path())
        .collect();

    let total = scan_targets.len();
    let _ = app.emit(
        "ereader-scan-progress",
        ScanProgressPayload {
            processed: 0,
            total,
            current: if total > 0 {
                "Starting device scan...".to_string()
            } else {
                "No supported files found.".to_string()
            },
        },
    );

    let mut books: Vec<EReaderBook> = Vec::new();

    for (index, path) in scan_targets.into_iter().enumerate() {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();

        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let _ = app.emit(
            "ereader-scan-progress",
            ScanProgressPayload {
                processed: index + 1,
                total,
                current: filename.clone(),
            },
        );
        let path_str = path.to_string_lossy().to_string();

        // Compute hash
        let file_hash = match hash_file(&path) {
            Ok(h) => h,
            Err(_) => continue,
        };

        // Try to extract metadata, fall back to filename
        let filename_title = path.file_stem().and_then(|s| s.to_str()).map(|s| {
            // Remove .kepub suffix if present (Kobo format)
            let cleaned = s.trim_end_matches(".kepub");
            // Clean up common filename patterns
            cleaned.replace('_', " ").replace('-', " ")
        });

        let (title, authors): (Option<String>, Vec<String>) = if ext == "epub" {
            match extract_epub_metadata(&path) {
                Ok(meta) => {
                    // Use metadata if available, otherwise fall back to filename
                    let t = meta.title.or(filename_title);
                    (t, meta.authors)
                }
                Err(e) => {
                    log::debug!(
                        "Could not extract epub metadata from {}: {}",
                        path.display(),
                        e
                    );
                    (filename_title, vec![])
                }
            }
        } else {
            // For PDF, use filename as title
            (filename_title, vec![])
        };

        // Match against library in order of confidence:
        // 1. Hash match (exact file)
        // 2. ISBN match (very reliable)
        // 3. Exact title match + author check
        // 4. Normalized title match + author check

        let (matched_item_id, match_confidence) = if let Some(item_id) = hash_map.get(&file_hash) {
            // 1. Exact hash match
            (Some(item_id.clone()), Some("exact".to_string()))
        } else {
            // Try to extract ISBNs from the ebook for ISBN matching
            let ebook_isbns: Vec<String> = if ext == "epub" {
                extract_epub_metadata(&path)
                    .map(|meta| meta.identifiers)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|id| normalize_isbn(id))
                    .collect()
            } else {
                vec![]
            };

            // 2. ISBN match
            let isbn_match = ebook_isbns.iter().find_map(|isbn| isbn_map.get(isbn));
            if let Some(item_id) = isbn_match {
                (Some(item_id.clone()), Some("isbn".to_string()))
            } else if let Some(t) = &title {
                // 3. Exact title match (case-insensitive)
                let key = t.to_lowercase();
                if let Some((item_id, lib_authors)) = title_map.get(&key) {
                    if authors_match_fuzzy(lib_authors, &authors) {
                        (Some(item_id.clone()), Some("title".to_string()))
                    } else {
                        (None, None)
                    }
                } else {
                    // 4. Normalized title match
                    let normalized_key = normalize_title_for_matching(t);
                    if let Some((item_id, lib_authors)) = normalized_title_map.get(&normalized_key)
                    {
                        if authors_match_fuzzy(lib_authors, &authors) {
                            (Some(item_id.clone()), Some("fuzzy".to_string()))
                        } else {
                            (None, None)
                        }
                    } else {
                        (None, None)
                    }
                }
            } else {
                (None, None)
            }
        };

        books.push(EReaderBook {
            path: path_str,
            filename,
            title,
            authors,
            file_hash,
            matched_item_id,
            match_confidence,
        });
    }

    let _ = app.emit(
        "ereader-scan-progress",
        ScanProgressPayload {
            processed: total,
            total,
            current: "Device scan complete.".to_string(),
        },
    );

    log::info!("scanned {} books from ereader", books.len());

    // Update last connected timestamp
    let now = chrono::Utc::now().timestamp_millis();
    conn.execute(
        "UPDATE ereader_devices SET last_connected_at = ?1 WHERE id = ?2",
        params![now, device_id],
    )
    .ok();

    Ok(books)
}

/// Directories on an eReader volume that hold device or OS data, never user books.
/// Compared case-insensitively because FAT32/exFAT volumes are case-insensitive.
const EREADER_SYSTEM_DIRS: &[&str] = &[
    ".kobo",
    ".kobo-images",
    ".adobe-digital-editions",
    "system volume information",
    ".trashes",
    ".spotlight-v100",
    ".fseventsd",
];

fn is_supported_ereader_book_path(path: &std::path::Path) -> bool {
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("._"))
    {
        return false;
    }

    let in_system_dir = path
        .parent()
        .into_iter()
        .flat_map(|parent| parent.components())
        .filter_map(|component| component.as_os_str().to_str())
        .any(|component| {
            let component = component.to_ascii_lowercase();
            EREADER_SYSTEM_DIRS.contains(&component.as_str())
        });
    if in_system_dir {
        return false;
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    ext == "epub" || ext == "pdf" || ext == "mobi"
}

#[cfg(test)]
mod ereader_scan_tests {
    use super::is_supported_ereader_book_path;
    use std::path::Path;

    #[test]
    fn supported_ereader_book_paths_include_regular_book_files() {
        assert!(is_supported_ereader_book_path(Path::new(
            "/Volumes/KOBOeReader/Peter Watts - Firefall (2014).epub"
        )));
        assert!(is_supported_ereader_book_path(Path::new(
            "/Volumes/KOBOeReader/manual.pdf"
        )));
        assert!(is_supported_ereader_book_path(Path::new(
            "/Volumes/KOBOeReader/archive.mobi"
        )));
    }

    #[test]
    fn supported_ereader_book_paths_exclude_kobo_elabel_files() {
        assert!(!is_supported_ereader_book_path(Path::new(
            "/Volumes/KOBOeReader/.kobo/eLabel/N428B-en_US.epub"
        )));
    }

    #[test]
    fn supported_ereader_book_paths_exclude_macos_sidecar_files() {
        assert!(!is_supported_ereader_book_path(Path::new(
            "/Volumes/KOBOeReader/._Peter Watts - Firefall (2014).epub"
        )));
    }

    #[test]
    fn supported_ereader_book_paths_exclude_all_kobo_system_content() {
        for path in [
            "/Volumes/KOBOeReader/.kobo/kepub/0a1b2c3d.epub",
            "/Volumes/KOBOeReader/.kobo/images/cover.pdf",
            "/Volumes/KOBOeReader/.kobo/dict/manual.pdf",
            "/Volumes/KOBOeReader/.kobo-images/thumb.epub",
            "/Volumes/KOBOeReader/.adobe-digital-editions/cache.epub",
        ] {
            assert!(!is_supported_ereader_book_path(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn supported_ereader_book_paths_exclude_os_volume_folders() {
        for path in [
            "/Volumes/KOBOeReader/.Trashes/501/deleted.epub",
            "/Volumes/KOBOeReader/.Spotlight-V100/Store-V2/x.pdf",
            "/Volumes/KOBOeReader/.fseventsd/x.mobi",
            "/Volumes/KOBOeReader/SYSTEM VOLUME INFORMATION/x.epub",
            "/media/kobo/System Volume Information/x.epub",
        ] {
            assert!(!is_supported_ereader_book_path(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn supported_ereader_book_paths_ignore_case_on_fat_volumes() {
        assert!(!is_supported_ereader_book_path(Path::new(
            "/Volumes/KOBOeReader/.KOBO/ELABEL/N428B-en_US.EPUB"
        )));
        assert!(is_supported_ereader_book_path(Path::new(
            "/Volumes/KOBOeReader/Books/Firefall.EPUB"
        )));
    }

    #[test]
    fn supported_ereader_book_paths_keep_user_folders_named_like_kobo() {
        for path in [
            "/Volumes/KOBOeReader/Kobo Books/Firefall.epub",
            "/Volumes/KOBOeReader/kobo/Firefall.epub",
            "/Volumes/KOBOeReader/My.kobo.backup/Firefall.epub",
            "/Volumes/KOBOeReader/Digital Editions/Firefall.epub",
            "/Volumes/KOBOeReader/Books/.kobo.epub",
            "/Volumes/KOBOeReader/Books/kobo._notes.pdf",
        ] {
            assert!(is_supported_ereader_book_path(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn supported_ereader_book_paths_exclude_unsupported_extensions() {
        assert!(!is_supported_ereader_book_path(Path::new(
            "/Volumes/KOBOeReader/.kobo/KoboReader.sqlite"
        )));
        assert!(!is_supported_ereader_book_path(Path::new(
            "/Volumes/KOBOeReader/Books/notes.txt"
        )));
    }
}

// Sync queue management commands

#[tauri::command]
fn queue_sync_action(
    app: tauri::AppHandle,
    device_id: String,
    action: String,
    item_id: Option<String>,
    ereader_path: Option<String>,
) -> Result<SyncQueueItem, String> {
    let conn = open_db(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let id = Uuid::new_v4().to_string();
    let action = action.trim().to_ascii_lowercase();
    if !matches!(action.as_str(), "add" | "remove" | "import" | "update") {
        return Err(format!("Unsupported sync action: {}", action));
    }
    if matches!(action.as_str(), "add" | "update") && item_id.is_none() {
        return Err("item_id is required for this sync action".to_string());
    }
    if matches!(action.as_str(), "remove" | "import" | "update") && ereader_path.is_none() {
        return Err("ereader_path is required for this sync action".to_string());
    }

    conn.execute(
    "INSERT INTO ereader_sync_queue (id, device_id, item_id, ereader_path, action, status, created_at) VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6)",
    params![id, device_id, item_id, ereader_path, action, now],
  ).map_err(|err| err.to_string())?;

    log::info!("queued sync action: {} for device {}", action, device_id);

    Ok(SyncQueueItem {
        id,
        device_id,
        action,
        item_id,
        ereader_path,
        status: "pending".to_string(),
        created_at: now,
    })
}

#[tauri::command]
fn remove_from_sync_queue(app: tauri::AppHandle, queue_id: String) -> Result<(), String> {
    let conn = open_db(&app)?;
    conn.execute(
        "DELETE FROM ereader_sync_queue WHERE id = ?1",
        params![queue_id],
    )
    .map_err(|err| err.to_string())?;
    log::info!("removed from sync queue: {}", queue_id);
    Ok(())
}

#[tauri::command]
fn get_sync_queue(app: tauri::AppHandle, device_id: String) -> Result<Vec<SyncQueueItem>, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn
    .prepare("SELECT id, device_id, action, item_id, ereader_path, status, created_at FROM ereader_sync_queue WHERE device_id = ?1 ORDER BY created_at")
    .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![device_id], |row| {
            Ok(SyncQueueItem {
                id: row.get(0)?,
                device_id: row.get(1)?,
                action: row.get(2)?,
                item_id: row.get(3)?,
                ereader_path: row.get(4)?,
                status: row.get(5)?,
                created_at: row.get(6)?,
            })
        })
        .map_err(|err| err.to_string())?;

    let mut items = Vec::new();
    for row in rows {
        items.push(row.map_err(|err| err.to_string())?);
    }
    Ok(items)
}

#[tauri::command]
fn clear_sync_queue(app: tauri::AppHandle, device_id: String) -> Result<(), String> {
    let conn = open_db(&app)?;
    conn.execute(
        "DELETE FROM ereader_sync_queue WHERE device_id = ?1",
        params![device_id],
    )
    .map_err(|err| err.to_string())?;
    log::info!("cleared sync queue for device {}", device_id);
    Ok(())
}

fn map_change_status_to_sync_status(status: &str) -> &str {
    match status {
        "applied" => "completed",
        "error" => "error",
        _ => "pending",
    }
}

fn map_sync_status_to_change_status(status: &str) -> &str {
    match status {
        "completed" => "applied",
        "error" => "error",
        _ => "pending",
    }
}

fn map_sync_action_to_change_type(action: &str) -> &str {
    match action {
        "add" => "ereader_add",
        "remove" => "ereader_remove",
        "import" => "ereader_import",
        "update" => "ereader_update",
        _ => "ereader_action",
    }
}

fn get_device_sync_path(conn: &Connection, device_id: &str) -> Result<std::path::PathBuf, String> {
    let (mount_path, books_subfolder): (String, String) = conn
        .query_row(
            "SELECT mount_path, COALESCE(books_subfolder, '') FROM ereader_devices WHERE id = ?1",
            params![device_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|err| err.to_string())?;

    let device_path = if books_subfolder.is_empty() {
        std::path::PathBuf::from(&mount_path)
    } else {
        std::path::PathBuf::from(&mount_path).join(&books_subfolder)
    };
    Ok(device_path)
}

fn build_ereader_import_request(
    app: &tauri::AppHandle,
    conn: &Connection,
    src_path: &str,
) -> Result<ImportRequest, String> {
    let scan_result = scan_for_import_sync(app.clone(), vec![src_path.to_string()])?;
    let organizer_row: Option<(Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT library_root, template FROM organizer_settings WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|err| err.to_string())?;

    let configured_root = organizer_row
        .as_ref()
        .and_then(|(library_root, _)| library_root.clone())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let template = organizer_row
        .as_ref()
        .and_then(|(_, template)| template.clone())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "{Author}/{Title} ({Year}) [{ISBN13}].{ext}".to_string());

    let library_root = match configured_root {
        Some(value) => value,
        None => {
            let app_dir = app.path().app_data_dir().map_err(|err| err.to_string())?;
            app_dir.join("imports").to_string_lossy().to_string()
        }
    };
    std::fs::create_dir_all(&library_root).map_err(|err| err.to_string())?;

    let mut new_book_ids: Vec<String> = Vec::new();
    let mut duplicate_actions: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut candidates: Vec<ImportCandidateInput> = Vec::new();

    for candidate in scan_result.new_books {
        new_book_ids.push(candidate.id.clone());
        candidates.push(ImportCandidateInput {
            id: candidate.id,
            file_path: candidate.file_path,
            filename: candidate.filename,
            title: candidate.title,
            authors: candidate.authors,
            published_year: candidate.published_year,
            language: candidate.language,
            identifiers: candidate.identifiers,
            hash: candidate.hash,
            size_bytes: candidate.size_bytes,
            extension: candidate.extension,
            has_cover: candidate.has_cover,
            matched_item_id: None,
            match_type: None,
        });
    }

    for duplicate in scan_result.duplicates {
        let duplicate_ext = duplicate.extension.trim_start_matches('.').to_uppercase();
        let already_has_format = duplicate
            .existing_formats
            .iter()
            .any(|existing| existing.trim_start_matches('.').eq_ignore_ascii_case(&duplicate_ext));
        let action = if already_has_format {
            "skip"
        } else {
            "add-format"
        };
        duplicate_actions.insert(duplicate.id.clone(), action.to_string());
        candidates.push(ImportCandidateInput {
            id: duplicate.id,
            file_path: duplicate.file_path,
            filename: duplicate.filename,
            title: duplicate.title,
            authors: duplicate.authors,
            published_year: duplicate.published_year,
            language: duplicate.language,
            identifiers: duplicate.identifiers,
            hash: duplicate.hash,
            size_bytes: duplicate.size_bytes,
            extension: duplicate.extension,
            has_cover: duplicate.has_cover,
            matched_item_id: Some(duplicate.matched_item_id),
            match_type: Some(duplicate.match_type),
        });
    }

    Ok(ImportRequest {
        mode: "copy".to_string(),
        library_root,
        template,
        new_book_ids,
        duplicate_actions,
        candidates,
    })
}

fn import_ereader_file_to_library(
    app: &tauri::AppHandle,
    conn: &Connection,
    src_path: &str,
) -> Result<(), String> {
    let request = build_ereader_import_request(app, conn, src_path)?;
    if request.new_book_ids.is_empty() && request.duplicate_actions.is_empty() {
        return Err("No importable ebook found at source path.".to_string());
    }
    let stats = import_books_sync(app.clone(), request)?;
    if stats.errors > 0 {
        return Err(format!(
            "Import completed with {} error(s).",
            stats.errors
        ));
    }
    Ok(())
}

fn run_sync_queue_entries(
    app: &tauri::AppHandle,
    conn: &Connection,
    queue_items: Vec<SyncQueueEntry>,
) -> Result<SyncResult, String> {
    use tauri::Emitter;

    let total = queue_items.len();
    let mut added = 0i64;
    let mut removed = 0i64;
    let mut imported = 0i64;
    let mut updated = 0i64;
    let mut errors: Vec<String> = Vec::new();
    let mut processed = 0usize;
    let mut device_roots: std::collections::HashMap<String, std::path::PathBuf> =
        std::collections::HashMap::new();

    for queue_item in queue_items {
        let queue_id = queue_item.id.clone();
        let action = queue_item.action.clone();
        let item_id = queue_item.item_id.clone();
        let ereader_path = queue_item.ereader_path.clone();
        let device_id = queue_item.device_id.clone();

        let current_name = ereader_path
            .as_deref()
            .or(item_id.as_deref())
            .unwrap_or("item")
            .to_string();
        let _ = app.emit(
            "sync-progress",
            SyncProgressPayload {
                processed,
                total,
                current: current_name,
                action: action.clone(),
            },
        );
        processed += 1;

        let result: Result<(), String> = match action.as_str() {
            "add" => {
                let item_id_value = item_id
                    .as_deref()
                    .ok_or_else(|| "No item_id for add action".to_string())?;
                let file_path: Option<String> = conn
                    .query_row(
                        "SELECT path FROM files WHERE item_id = ?1 AND status = 'active' LIMIT 1",
                        params![item_id_value],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|err| err.to_string())?;
                let src = file_path.ok_or_else(|| "Library file not found".to_string())?;

                let device_path = if let Some(existing) = device_roots.get(&device_id) {
                    existing.clone()
                } else {
                    let resolved = get_device_sync_path(conn, &device_id)?;
                    device_roots.insert(device_id.clone(), resolved.clone());
                    resolved
                };
                if !device_path.exists() {
                    Err("Device is not connected".to_string())
                } else {
                    let src_path = std::path::Path::new(&src);
                    let filename = src_path.file_name().unwrap_or_default();
                    let dest =
                        resolve_sync_collision(&device_path, filename.to_str().unwrap_or("book.epub"));
                    std::fs::copy(&src, &dest)
                        .map_err(|err| format!("Failed to copy: {}", err))?;
                    added += 1;
                    Ok(())
                }
            }
            "remove" => {
                let path = ereader_path
                    .as_deref()
                    .ok_or_else(|| "No path for remove action".to_string())?;
                std::fs::remove_file(path).map_err(|err| format!("Failed to remove: {}", err))?;
                removed += 1;
                Ok(())
            }
            "import" => {
                let path = ereader_path
                    .as_deref()
                    .ok_or_else(|| "No path for import action".to_string())?;
                if !std::path::Path::new(path).exists() {
                    Err("Source file not found".to_string())
                } else {
                    import_ereader_file_to_library(app, conn, path)?;
                    imported += 1;
                    Ok(())
                }
            }
            "update" => {
                let item_id_value = item_id
                    .as_deref()
                    .ok_or_else(|| "No item_id for update action".to_string())?;
                let path = ereader_path
                    .as_deref()
                    .ok_or_else(|| "No path for update action".to_string())?;
                let src: Option<String> = conn
                    .query_row(
                        "SELECT path FROM files WHERE item_id = ?1 AND status = 'active' LIMIT 1",
                        params![item_id_value],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|err| err.to_string())?;
                let src_path = src.ok_or_else(|| "Library file not found".to_string())?;
                if !std::path::Path::new(path).exists() {
                    Err("Device file not found".to_string())
                } else {
                    std::fs::copy(&src_path, path)
                        .map_err(|err| format!("Failed to update device file: {}", err))?;
                    updated += 1;
                    Ok(())
                }
            }
            _ => Err(format!("Unknown action: {}", action)),
        };

        match result {
            Ok(()) => {
                conn.execute(
                    "UPDATE ereader_sync_queue SET status = 'completed' WHERE id = ?1",
                    params![queue_id],
                )
                .ok();
            }
            Err(message) => {
                errors.push(message.clone());
                conn.execute(
                    "UPDATE ereader_sync_queue SET status = 'error' WHERE id = ?1",
                    params![queue_id],
                )
                .ok();
            }
        }
    }

    Ok(SyncResult {
        added,
        removed,
        imported,
        updated,
        errors,
    })
}

#[tauri::command]
fn get_sync_queue_changes(
    app: tauri::AppHandle,
    status: String,
) -> Result<Vec<PendingChange>, String> {
    let conn = open_db(&app)?;
    let sync_status = map_change_status_to_sync_status(&status);
    let mut stmt = conn
    .prepare(
      "SELECT q.id, q.device_id, q.action, q.item_id, q.ereader_path, q.status, q.created_at, \
              d.name, i.title, file_map.path \
       FROM ereader_sync_queue q \
       LEFT JOIN ereader_devices d ON d.id = q.device_id \
       LEFT JOIN items i ON i.id = q.item_id \
       LEFT JOIN (SELECT item_id, MIN(path) as path FROM files WHERE status = 'active' GROUP BY item_id) file_map \
              ON file_map.item_id = q.item_id \
       WHERE q.status = ?1 \
       ORDER BY q.created_at DESC",
    )
    .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map(params![sync_status], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, Option<String>>(9)?,
            ))
        })
        .map_err(|err| err.to_string())?;

    let mut changes: Vec<PendingChange> = Vec::new();
    for row in rows {
        let (
            queue_id,
            device_id,
            action,
            item_id,
            ereader_path,
            queue_status,
            created_at,
            device_name,
            item_title,
            library_path,
        ) = row.map_err(|err| err.to_string())?;

        let from_path = if action == "add" || action == "update" {
            library_path.clone()
        } else {
            ereader_path.clone()
        };
        let to_path = if action == "update" {
            ereader_path.clone()
        } else {
            None
        };
        let change_type = map_sync_action_to_change_type(&action).to_string();
        let details = serde_json::json!({
            "deviceId": device_id.clone(),
            "deviceName": device_name,
            "action": action,
            "itemId": item_id,
            "itemTitle": item_title,
            "ereaderPath": ereader_path,
            "libraryPath": library_path,
        });
        changes.push(PendingChange {
            id: format!("sync:{}", queue_id),
            file_id: format!("sync:{}", device_id),
            change_type,
            from_path,
            to_path,
            changes_json: Some(details.to_string()),
            status: map_sync_status_to_change_status(&queue_status).to_string(),
            created_at,
            applied_at: None,
            error: None,
        });
    }

    Ok(changes)
}

#[tauri::command]
fn remove_sync_queue_changes(app: tauri::AppHandle, ids: Vec<String>) -> Result<i64, String> {
    let conn = open_db(&app)?;
    if ids.is_empty() {
        let affected = conn
            .execute(
                "DELETE FROM ereader_sync_queue WHERE status = 'pending'",
                params![],
            )
            .map_err(|err| err.to_string())?;
        return Ok(affected as i64);
    }

    let mut removed = 0i64;
    for id in ids {
        let affected = conn
            .execute(
                "DELETE FROM ereader_sync_queue WHERE id = ?1 AND status = 'pending'",
                params![id],
            )
            .map_err(|err| err.to_string())?;
        removed += affected as i64;
    }
    Ok(removed)
}

fn reset_failed_sync_changes(conn: &Connection, ids: &[String]) -> Result<Vec<String>, String> {
    let mut reset_ids = Vec::new();
    if ids.is_empty() {
        let mut stmt = conn
            .prepare("SELECT id FROM ereader_sync_queue WHERE status = 'error'")
            .map_err(|err| err.to_string())?;
        let rows = stmt
            .query_map(params![], |row| row.get::<_, String>(0))
            .map_err(|err| err.to_string())?;
        for row in rows {
            reset_ids.push(row.map_err(|err| err.to_string())?);
        }
    } else {
        reset_ids.extend(ids.iter().cloned());
    }

    let mut retriable_ids = Vec::new();
    for id in reset_ids {
        let affected = conn
            .execute(
                "UPDATE ereader_sync_queue SET status = 'pending' WHERE id = ?1 AND status = 'error'",
                params![id],
            )
            .map_err(|err| err.to_string())?;
        let already_pending = if affected == 0 {
            conn.query_row(
                "SELECT 1 FROM ereader_sync_queue WHERE id = ?1 AND status = 'pending' LIMIT 1",
                params![id],
                |_| Ok(()),
            )
            .optional()
            .map_err(|err| err.to_string())?
            .is_some()
        } else {
            false
        };
        if affected > 0 || already_pending {
            retriable_ids.push(id);
        }
    }
    Ok(retriable_ids)
}

#[cfg(test)]
mod changes_retry_tests;

fn apply_sync_queue_changes_sync(
    app: tauri::AppHandle,
    ids: Vec<String>,
) -> Result<SyncResult, String> {
    use tauri::Emitter;

    let conn = open_db(&app)?;
    let mut queue_items: Vec<SyncQueueEntry> = Vec::new();

    if ids.is_empty() {
        let mut stmt = conn
            .prepare(
                "SELECT id, device_id, action, item_id, ereader_path \
                 FROM ereader_sync_queue \
                 WHERE status = 'pending' \
                 ORDER BY created_at ASC",
            )
            .map_err(|err| err.to_string())?;
        let rows = stmt
            .query_map(params![], |row| {
                Ok(SyncQueueEntry {
                    id: row.get(0)?,
                    device_id: row.get(1)?,
                    action: row.get(2)?,
                    item_id: row.get(3)?,
                    ereader_path: row.get(4)?,
                })
            })
            .map_err(|err| err.to_string())?;
        for row in rows {
            queue_items.push(row.map_err(|err| err.to_string())?);
        }
    } else {
        let mut stmt = conn
            .prepare(
                "SELECT id, device_id, action, item_id, ereader_path \
                 FROM ereader_sync_queue \
                 WHERE id = ?1 AND status = 'pending' \
                 LIMIT 1",
            )
            .map_err(|err| err.to_string())?;
        for id in ids {
            let row = stmt
                .query_row(params![id], |row| {
                    Ok(SyncQueueEntry {
                        id: row.get(0)?,
                        device_id: row.get(1)?,
                        action: row.get(2)?,
                        item_id: row.get(3)?,
                        ereader_path: row.get(4)?,
                    })
                })
                .optional()
                .map_err(|err| err.to_string())?;
            if let Some(entry) = row {
                queue_items.push(entry);
            }
        }
    }

    let result = run_sync_queue_entries(&app, &conn, queue_items)?;

    // Keep pending/error items, clear completed queue entries.
    conn.execute(
        "DELETE FROM ereader_sync_queue WHERE status = 'completed'",
        params![],
    )
    .ok();

    let _ = app.emit("sync-complete", &result);
    Ok(result)
}

#[tauri::command]
async fn apply_sync_queue_changes(
    app: tauri::AppHandle,
    ids: Vec<String>,
) -> Result<SyncResult, String> {
    tauri::async_runtime::spawn_blocking(move || apply_sync_queue_changes_sync(app, ids))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
async fn retry_sync_queue_changes(
    app: tauri::AppHandle,
    ids: Vec<String>,
) -> Result<SyncResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let conn = open_db(&app)?;
        let retriable_ids = reset_failed_sync_changes(&conn, &ids)?;
        drop(conn);
        if retriable_ids.is_empty() {
            return Ok(SyncResult {
                added: 0,
                removed: 0,
                imported: 0,
                updated: 0,
                errors: Vec::new(),
            });
        }
        apply_sync_queue_changes_sync(app, retriable_ids)
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
fn execute_sync(app: tauri::AppHandle, device_id: String) -> Result<SyncResult, String> {
    let conn = open_db(&app)?;
    let device_path = get_device_sync_path(&conn, &device_id)?;
    if !device_path.exists() {
        return Err("Device is not connected".to_string());
    }

    let mut stmt = conn
        .prepare(
            "SELECT id, device_id, action, item_id, ereader_path \
             FROM ereader_sync_queue \
             WHERE device_id = ?1 AND status = 'pending' \
             ORDER BY created_at ASC",
        )
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![device_id], |row| {
            Ok(SyncQueueEntry {
                id: row.get(0)?,
                device_id: row.get(1)?,
                action: row.get(2)?,
                item_id: row.get(3)?,
                ereader_path: row.get(4)?,
            })
        })
        .map_err(|err| err.to_string())?;

    let mut queue_items: Vec<SyncQueueEntry> = Vec::new();
    for row in rows {
        queue_items.push(row.map_err(|err| err.to_string())?);
    }

    let result = run_sync_queue_entries(&app, &conn, queue_items)?;

    // Clean up completed items
    conn.execute(
        "DELETE FROM ereader_sync_queue WHERE device_id = ?1 AND status = 'completed'",
        params![device_id],
    )
    .ok();

    log::info!(
        "sync complete: {} added, {} removed, {} imported, {} updated, {} errors",
        result.added,
        result.removed,
        result.imported,
        result.updated,
        result.errors.len()
    );
    use tauri::Emitter;
    let _ = app.emit("sync-complete", &result);
    Ok(result)
}

fn resolve_sync_collision(dir: &std::path::Path, filename: &str) -> std::path::PathBuf {
    let base = dir.join(filename);
    if !base.exists() {
        return base;
    }

    let stem = std::path::Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = std::path::Path::new(filename)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    let mut index = 1;
    loop {
        let new_name = if ext.is_empty() {
            format!("{} ({})", stem, index)
        } else {
            format!("{} ({}).{}", stem, index, ext)
        };
        let candidate = dir.join(new_name);
        if !candidate.exists() {
            return candidate;
        }
        index += 1;
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_menu = |app: &tauri::App| {
        // Folio menu
        let scan_item = MenuItem::with_id(app, "scan_folder", "Scan Folder", true, None::<&str>)?;
        let quit_item = MenuItem::with_id(app, "quit", "Quit Folio", true, None::<&str>)?;
        let folio_menu = Submenu::with_items(app, "Folio", true, &[&scan_item, &quit_item])?;

        // Edit menu with standard shortcuts (Cmd+C, Cmd+V, etc.)
        let edit_menu = Submenu::with_items(
            app,
            "Edit",
            true,
            &[
                &PredefinedMenuItem::undo(app, None)?,
                &PredefinedMenuItem::redo(app, None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::cut(app, None)?,
                &PredefinedMenuItem::copy(app, None)?,
                &PredefinedMenuItem::paste(app, None)?,
                &PredefinedMenuItem::select_all(app, None)?,
            ],
        )?;

        Menu::with_items(app, &[&folio_menu, &edit_menu])
    };

    tauri::Builder::default()
        .setup(move |app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .level_for("lopdf", log::LevelFilter::Warn)
                        .build(),
                )?;
            } else {
                // Only enable updater in release mode to avoid restart errors in dev
                app.handle()
                    .plugin(tauri_plugin_updater::Builder::new().build())?;
            }
            let menu = app_menu(app)?;
            app.set_menu(menu)?;

            // Configure main window (stays hidden until close_splashscreen is called)
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_title("Folio");
                let _ = window.set_size(tauri::Size::Logical(tauri::LogicalSize {
                    width: 1360.0,
                    height: 900.0,
                }));
                let _ = window.set_min_size(Some(tauri::Size::Logical(tauri::LogicalSize {
                    width: 1100.0,
                    height: 720.0,
                })));
                let _ = window.center();
            }
            Ok(())
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .on_menu_event(|app, event| {
            if event.id().as_ref() == "scan_folder" {
                let _ = app.emit("menu-scan-folder", ());
            }
            if event.id().as_ref() == "quit" {
                app.exit(0);
            }
        })
        .invoke_handler(tauri::generate_handler![
            sleep_screens::export_sleep_screen,
            sleep_screens::read_sleep_image,
            get_library_items,
            get_library_items_light,
            search_authors,
            list_author_profiles,
            get_author_profile,
            enrich_author_metadata,
            get_library_item_facets,
            get_inbox_items,
            list_tags,
            create_tag,
            update_tag,
            add_tag_to_item,
            remove_tag_from_item,
            get_cover_blob,
            get_author_photo_blob,
            get_pending_cover_preview,
            get_duplicate_groups,
            get_title_duplicate_groups,
            get_fuzzy_duplicate_groups,
            resolve_duplicate_group_by_files,
            get_pending_changes,
            apply_pending_changes,
            retry_pending_changes,
            remove_pending_changes,
            queue_remove_item,
            queue_remove_items,
            generate_pending_changes_from_organize,
            resolve_duplicate_group,
            get_library_health,
            get_fix_candidates,
            search_candidates,
            apply_fix_candidate,
            save_item_metadata,
            apply_batch_metadata_update,
            write_batch_epubs,
            get_title_cleanup_ignores,
            set_title_cleanup_ignored,
            enrich_all,
            cancel_enrich,
            plan_organize,
            apply_organize,
            clear_library,
            normalize_item_descriptions,
            batch_cleanup_titles,
            scan_folder,
            scan_for_import,
            import_books,
            add_ereader_device,
            list_ereader_devices,
            remove_ereader_device,
            check_device_connected,
            scan_ereader,
            queue_sync_action,
            remove_from_sync_queue,
            get_sync_queue,
            clear_sync_queue,
            get_sync_queue_changes,
            apply_sync_queue_changes,
            retry_sync_queue_changes,
            remove_sync_queue_changes,
            execute_sync,
            get_item_files,
            reveal_file,
            get_item_details,
            get_missing_files,
            relink_missing_file,
            remove_missing_file,
            remove_all_missing_files,
            upload_cover,
            remove_cover,
            get_embedded_cover_preview,
            list_embedded_cover_candidates,
            use_embedded_cover_from_bytes,
            use_embedded_cover,
            get_organizer_settings,
            set_organizer_settings,
            get_metadata_lookup_settings,
            set_metadata_lookup_settings,
            get_latest_organizer_log,
            close_splashscreen
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod batch_write_tests;

#[cfg(test)]
mod library_bench;
