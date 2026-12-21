//! Library scale fixtures and backend measurements (issue #23).
//!
//! Builds a deterministic synthetic Library (SQLite database plus synthetic
//! cover files) in a temp directory and measures the backend half of a
//! Library load and of cover delivery through the same functions the Tauri
//! commands call:
//!
//! - `open_db_at`: what every command does first (open plus migration check).
//! - `library_items_light_from_conn` and `library_item_facets_from_conn`: the
//!   two queries behind the first paint (`get_library_items_light`, then
//!   `get_library_item_facets`), plus `serde_json` serialization, which is
//!   what Tauri does to the returned `Vec` before IPC.
//! - The stored-cover path of `get_cover_blob_sync`: open, `latest_cover_path`,
//!   `cover_blob_from_path`, `cover_response_body`.
//! - Process RSS after each load.
//!
//! The fixtures contain no personal data. Nothing is written outside the temp
//! directory, which is removed on drop.
//!
//! The measurement is an ignored test so `cargo test` stays fast:
//!
//! ```sh
//! FOLIO_BENCH_SIZES=1000,5000,20000 FOLIO_BENCH_ITERATIONS=20 \
//!   cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml \
//!   library_bench::measure_library_scale -- --ignored --nocapture
//! ```
//!
//! It prints one `FOLIO_BENCH_RESULT {json}` line that `pnpm bench:check`
//! parses. Set `FOLIO_BENCH_FIXTURE_DIR` to a new, empty directory to keep
//! the fixtures (`library-<size>/folio.db` plus covers) for measuring the
//! running app by hand. See docs/performance-library-scale.md.

use super::*;

const WORDS: [&str; 20] = [
    "north", "shadow", "river", "glass", "winter", "empire", "garden", "silent", "iron", "dune",
    "harbor", "ember", "atlas", "night", "crown", "orchard", "storm", "paper", "silver", "echo",
];
const FIRST: [&str; 10] = [
    "Alice", "Bob", "Clara", "Daan", "Eva", "Frank", "Greta", "Hugo", "Iris", "Jan",
];
const LAST: [&str; 8] = [
    "Herbert", "Austen", "de Vries", "Le Guin", "Tolkien", "Mann", "Eco", "Woolf",
];
const GENRES: [&str; 6] = [
    "fantasy",
    "history",
    "science-fiction",
    "poetry",
    "biography",
    "mystery",
];
const EXTENSIONS: [&str; 6] = ["epub", "epub", "epub", "pdf", "pdf", "mobi"];
const LANGUAGES: [&str; 4] = ["en", "en", "nl", "de"];
const TAG_COUNT: usize = 12;
/// Distinct synthetic cover files; items share them round-robin so a 20k
/// fixture does not write gigabytes.
const COVER_POOL: usize = 200;
/// Covers per simulated viewport (matches the frontend scroll simulation).
const VIEWPORT_COVERS: usize = 60;

/// mulberry32, the same generator `bench-library.ts` uses.
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let mut value = (self.0 ^ (self.0 >> 15)).wrapping_mul(1 | self.0);
        value = (value.wrapping_add((value ^ (value >> 7)).wrapping_mul(61 | value))) ^ value;
        f64::from(value ^ (value >> 14)) / 4_294_967_296.0
    }

    fn below(&mut self, bound: usize) -> usize {
        ((self.next() * bound as f64) as usize).min(bound - 1)
    }

    fn pick<'a>(&mut self, values: &[&'a str]) -> &'a str {
        values[self.below(values.len())]
    }
}

pub(crate) struct Fixture {
    pub dir: std::path::PathBuf,
    pub db: std::path::PathBuf,
    pub item_ids: Vec<String>,
    /// Kept fixtures (`FOLIO_BENCH_FIXTURE_DIR`) survive the run for manual
    /// measurement in the app; temp fixtures are removed on drop.
    keep: bool,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

/// Deterministic JPEG-like bytes: a valid SOI marker and a pseudo-random body.
fn synthetic_cover(rng: &mut Rng, size: usize) -> Vec<u8> {
    let mut bytes: Vec<u8> = (0..size).map(|_| (rng.next() * 256.0) as u8).collect();
    bytes[..4].copy_from_slice(&[0xff, 0xd8, 0xff, 0xe0]);
    bytes
}

/// Generates a Library of `size` books (one active file each, 5% with a
/// second format) with authors, tags, genres, ISBNs and covers.
pub(crate) fn build_fixture(size: usize, seed: u32) -> Result<Fixture, String> {
    let temp =
        std::env::temp_dir().join(format!("folio-library-bench-{}-{}", size, Uuid::new_v4()));
    build_fixture_in(temp, size, seed, false)
}

/// Builds the fixture in `dir`, which must not exist yet. With `keep`, the
/// directory is left in place after the run.
fn build_fixture_in(
    dir: std::path::PathBuf,
    size: usize,
    seed: u32,
    keep: bool,
) -> Result<Fixture, String> {
    if dir.exists() {
        return Err(format!(
            "fixture directory {} already exists",
            dir.display()
        ));
    }
    std::fs::create_dir_all(dir.join("covers")).map_err(|err| err.to_string())?;
    let db = dir.join("folio.db");
    let mut fixture = Fixture {
        dir,
        db,
        item_ids: Vec::with_capacity(size),
        keep,
    };
    let mut rng = Rng(seed.wrapping_add(size as u32));

    let pool = COVER_POOL.min(size.max(1));
    let mut cover_paths = Vec::with_capacity(pool);
    for index in 0..pool {
        let cover_size = 30 * 1024 + rng.below(90 * 1024);
        let bytes = synthetic_cover(&mut rng, cover_size);
        let path = fixture
            .dir
            .join("covers")
            .join(format!("cover-{index}.jpg"));
        std::fs::write(&path, bytes).map_err(|err| err.to_string())?;
        cover_paths.push(path.to_string_lossy().to_string());
    }

    let mut conn = open_db_at(&fixture.db)?;
    let tx = conn.transaction().map_err(|err| err.to_string())?;
    let now = 1_700_000_000_000_i64;
    {
        let author_count = (size / 8).max(50);
        let mut insert_author = tx
            .prepare("INSERT INTO authors (id, name, normalized_name, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)")
            .map_err(|err| err.to_string())?;
        for index in 0..author_count {
            let name = format!("{} {} {}", rng.pick(&FIRST), rng.pick(&LAST), index);
            insert_author
                .execute(params![
                    format!("author-{index}"),
                    name,
                    name.to_lowercase(),
                    now
                ])
                .map_err(|err| err.to_string())?;
        }
        let mut insert_tag = tx
            .prepare("INSERT INTO tags (id, name, normalized, color, created_at) VALUES (?1, ?2, ?3, ?4, ?5)")
            .map_err(|err| err.to_string())?;
        for index in 0..TAG_COUNT {
            let color = if index % 3 == 0 { Some("blue") } else { None };
            insert_tag
                .execute(params![
                    format!("tag-{index}"),
                    format!("Tag {index}"),
                    format!("tag {index}"),
                    color,
                    now
                ])
                .map_err(|err| err.to_string())?;
        }

        let mut insert_item = tx
            .prepare("INSERT INTO items (id, title, language, published_year, series, series_index, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)")
            .map_err(|err| err.to_string())?;
        let mut insert_file = tx
            .prepare("INSERT INTO files (id, item_id, path, filename, extension, size_bytes, status, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'active', ?7, ?7)")
            .map_err(|err| err.to_string())?;
        let mut insert_item_author = tx
            .prepare("INSERT OR IGNORE INTO item_authors (item_id, author_id, role, ord) VALUES (?1, ?2, 'author', ?3)")
            .map_err(|err| err.to_string())?;
        let mut insert_item_tag = tx
            .prepare("INSERT INTO item_tags (item_id, tag_id, source) VALUES (?1, ?2, 'user')")
            .map_err(|err| err.to_string())?;
        let mut insert_identifier = tx
            .prepare("INSERT INTO identifiers (id, item_id, type, value, source, created_at) VALUES (?1, ?2, 'ISBN13', ?3, 'file', ?4)")
            .map_err(|err| err.to_string())?;
        let mut insert_genre = tx
            .prepare("INSERT INTO item_genres (id, item_id, genre, raw_value, source, confidence, created_at, updated_at) VALUES (?1, ?2, ?3, ?3, 'file', 1, ?4, ?4)")
            .map_err(|err| err.to_string())?;
        let mut insert_cover = tx
            .prepare("INSERT INTO covers (id, item_id, source, local_path, created_at) VALUES (?1, ?2, ?3, ?4, ?5)")
            .map_err(|err| err.to_string())?;

        let series_count = (size / 25).max(20);
        for index in 0..size {
            let id = format!("book-{index}");
            let created_at = now + index as i64 * 1000;
            let title = format!("{} {} {}", rng.pick(&WORDS), rng.pick(&WORDS), index);
            let year = (rng.next() < 0.9).then(|| 1900 + rng.below(125) as i64);
            let (series, series_index) = if rng.next() < 0.35 {
                (
                    Some(format!(
                        "{} cycle {}",
                        rng.pick(&WORDS),
                        rng.below(series_count)
                    )),
                    Some((rng.below(12) + 1) as f64),
                )
            } else {
                (None, None)
            };
            insert_item
                .execute(params![
                    id,
                    title,
                    rng.pick(&LANGUAGES),
                    year,
                    series,
                    series_index,
                    created_at
                ])
                .map_err(|err| err.to_string())?;

            let extension = rng.pick(&EXTENSIONS);
            let file_count = if rng.next() < 0.05 { 2 } else { 1 };
            for file_index in 0..file_count {
                let ext = if file_index == 0 { extension } else { "pdf" };
                let filename = format!("{title}.{ext}");
                insert_file
                    .execute(params![
                        format!("{id}-file-{file_index}"),
                        id,
                        format!("/fixture/library/{filename}"),
                        filename,
                        ext,
                        500_000 + rng.below(4_000_000) as i64,
                        created_at
                    ])
                    .map_err(|err| err.to_string())?;
            }

            let author_total = if rng.next() < 0.1 { 2 } else { 1 };
            for ord in 0..author_total {
                insert_item_author
                    .execute(params![
                        id,
                        format!("author-{}", rng.below(author_count)),
                        ord
                    ])
                    .map_err(|err| err.to_string())?;
            }
            for tag in 0..TAG_COUNT {
                if rng.next() < 0.12 {
                    insert_item_tag
                        .execute(params![id, format!("tag-{tag}")])
                        .map_err(|err| err.to_string())?;
                }
            }
            if rng.next() < 0.7 {
                insert_identifier
                    .execute(params![
                        format!("{id}-isbn"),
                        id,
                        format!("978{:010}", index),
                        created_at
                    ])
                    .map_err(|err| err.to_string())?;
            }
            if rng.next() < 0.6 {
                insert_genre
                    .execute(params![
                        format!("{id}-genre"),
                        id,
                        rng.pick(&GENRES),
                        created_at
                    ])
                    .map_err(|err| err.to_string())?;
            }
            if rng.next() < 0.9 {
                let source = if rng.next() < 0.5 {
                    "embedded"
                } else {
                    "openlibrary"
                };
                insert_cover
                    .execute(params![
                        format!("{id}-cover"),
                        id,
                        source,
                        cover_paths[index % pool],
                        created_at
                    ])
                    .map_err(|err| err.to_string())?;
            }
            fixture.item_ids.push(id);
        }
    }
    tx.commit().map_err(|err| err.to_string())?;
    Ok(fixture)
}

/// The stored-cover branch of `get_cover_blob_sync`, which is what a grid
/// cell hits once covers are cached on disk.
fn load_cover_body(db: &std::path::Path, item_id: &str) -> Result<Vec<u8>, String> {
    let conn = open_db_at(db)?;
    let blob = match latest_cover_path(&conn, item_id)? {
        Some(path) => cover_blob_from_path(&path).ok().flatten(),
        None => None,
    };
    Ok(cover_delivery::cover_response_body(blob))
}

#[derive(Serialize)]
struct Stats {
    median: f64,
    p95: f64,
    max: f64,
}

fn stats(mut samples: Vec<f64>) -> Stats {
    samples.sort_by(|left, right| left.total_cmp(right));
    let at = |quantile: f64| {
        samples[((quantile * samples.len() as f64) as usize).min(samples.len() - 1)]
    };
    Stats {
        median: at(0.5),
        p95: at(0.95),
        max: samples[samples.len() - 1],
    }
}

fn time_ms<T>(run: impl FnOnce() -> Result<T, String>) -> Result<(f64, T), String> {
    let started = Instant::now();
    let value = run()?;
    Ok((started.elapsed().as_secs_f64() * 1000.0, value))
}

fn measure<T>(
    iterations: usize,
    mut run: impl FnMut() -> Result<T, String>,
) -> Result<Stats, String> {
    for _ in 0..3 {
        run()?;
    }
    let mut samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        samples.push(time_ms(&mut run)?.0);
    }
    Ok(stats(samples))
}

/// Resident set size of this process in bytes, via `ps` (macOS and Linux).
fn rss_bytes() -> Option<u64> {
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    let kib: u64 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .ok()?;
    Some(kib * 1024)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SizeResult {
    size: usize,
    fixture_build_ms: f64,
    db_bytes: u64,
    open_db: Stats,
    items_query: Stats,
    facets_query: Stats,
    /// open + both queries + JSON serialization: the backend half of startup.
    library_load: Stats,
    items_payload_bytes: usize,
    facets_payload_bytes: usize,
    /// One cover through the stored-cover path, per request.
    cover_request: Stats,
    /// One 60-cover viewport, served sequentially (the frontend runs 4 in flight).
    cover_viewport: Stats,
    rss_after_load_bytes: Option<u64>,
}

fn measure_size(size: usize, iterations: usize) -> Result<SizeResult, String> {
    let (fixture_build_ms, fixture) =
        time_ms(|| match std::env::var_os("FOLIO_BENCH_FIXTURE_DIR") {
            Some(root) => build_fixture_in(
                std::path::PathBuf::from(root).join(format!("library-{size}")),
                size,
                23,
                true,
            ),
            None => build_fixture(size, 23),
        })?;
    let db_bytes = std::fs::metadata(&fixture.db)
        .map_err(|err| err.to_string())?
        .len();
    let db = fixture.db.clone();

    let open_db = measure(iterations, || open_db_at(&db))?;
    let conn = open_db_at(&db)?;
    let items_query = measure(iterations, || library_items_light_from_conn(&conn))?;
    let facets_query = measure(iterations, || library_item_facets_from_conn(&conn))?;
    drop(conn);
    let library_load = measure(iterations, || {
        let conn = open_db_at(&db)?;
        let items = serde_json::to_vec(&library_items_light_from_conn(&conn)?)
            .map_err(|err| err.to_string())?;
        let facets = serde_json::to_vec(&library_item_facets_from_conn(&conn)?)
            .map_err(|err| err.to_string())?;
        Ok((items, facets))
    })?;

    let conn = open_db_at(&db)?;
    let items = library_items_light_from_conn(&conn)?;
    let facets = library_item_facets_from_conn(&conn)?;
    if items.len() != size || facets.len() != size {
        return Err(format!(
            "fixture returned {} items / {} facets, expected {size}",
            items.len(),
            facets.len()
        ));
    }
    let items_payload_bytes = serde_json::to_vec(&items)
        .map_err(|err| err.to_string())?
        .len();
    let facets_payload_bytes = serde_json::to_vec(&facets)
        .map_err(|err| err.to_string())?
        .len();
    let rss_after_load_bytes = rss_bytes();
    drop((items, facets, conn));

    // Viewports spread evenly over the library, so covers come from
    // different parts of the table and from different pool files.
    let stride = (size / (iterations * VIEWPORT_COVERS)).max(1);
    let viewport = |start: usize| -> Vec<&str> {
        (0..VIEWPORT_COVERS)
            .map(|offset| fixture.item_ids[(start + offset * stride) % size].as_str())
            .collect()
    };
    let mut per_cover = Vec::new();
    let mut per_viewport = Vec::new();
    for warmup in 0..2 {
        for id in viewport(warmup) {
            load_cover_body(&db, id)?;
        }
    }
    for iteration in 0..iterations {
        let ids = viewport(iteration * VIEWPORT_COVERS * stride + iteration);
        let started = Instant::now();
        for id in ids {
            let (elapsed, _body) = time_ms(|| load_cover_body(&db, id))?;
            per_cover.push(elapsed);
        }
        per_viewport.push(started.elapsed().as_secs_f64() * 1000.0);
    }

    Ok(SizeResult {
        size,
        fixture_build_ms,
        db_bytes,
        open_db,
        items_query,
        facets_query,
        library_load,
        items_payload_bytes,
        facets_payload_bytes,
        cover_request: stats(per_cover),
        cover_viewport: stats(per_viewport),
        rss_after_load_bytes,
    })
}

fn env_sizes() -> Result<Vec<usize>, String> {
    let raw = std::env::var("FOLIO_BENCH_SIZES").unwrap_or_else(|_| "1000,5000,20000".to_string());
    raw.split(',')
        .map(|value| {
            value
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|size| *size > 0)
                .ok_or_else(|| format!("FOLIO_BENCH_SIZES expects positive integers, got {raw:?}"))
        })
        .collect()
}

#[test]
#[ignore = "benchmark; run through `pnpm bench:check` or with --ignored"]
fn measure_library_scale() {
    let sizes = env_sizes().expect("sizes");
    let iterations: usize = std::env::var("FOLIO_BENCH_ITERATIONS")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|value| *value > 0)
        .unwrap_or(20);
    let results: Vec<SizeResult> = sizes
        .iter()
        .map(|size| measure_size(*size, iterations).expect("measure size"))
        .collect();
    let report = serde_json::json!({
        "profile": if cfg!(debug_assertions) { "test (debug)" } else { "release" },
        "iterations": iterations,
        "results": results,
    });
    println!("FOLIO_BENCH_RESULT {}", report);
}

#[test]
fn fixture_is_deterministic_and_loads_through_the_command_queries() {
    let first = build_fixture(120, 23).expect("fixture");
    let second = build_fixture(120, 23).expect("fixture");
    let load = |fixture: &Fixture| {
        let conn = open_db_at(&fixture.db).expect("open");
        let items =
            serde_json::to_string(&library_items_light_from_conn(&conn).expect("items")).unwrap();
        let facets =
            serde_json::to_string(&library_item_facets_from_conn(&conn).expect("facets")).unwrap();
        (items, facets)
    };
    let (items, facets) = load(&first);
    let paths = |json: &str| json.replace(&first.dir.to_string_lossy().to_string(), "<dir>");
    let (items_again, facets_again) = load(&second);
    assert_eq!(
        paths(&items),
        items_again.replace(&second.dir.to_string_lossy().to_string(), "<dir>")
    );
    assert_eq!(facets, facets_again);

    let parsed: Vec<serde_json::Value> = serde_json::from_str(&items).unwrap();
    assert_eq!(parsed.len(), 120);
    assert!(parsed
        .iter()
        .all(|item| !item["formats"].as_array().unwrap().is_empty()));
    let with_cover = first
        .item_ids
        .iter()
        .filter(|id| !load_cover_body(&first.db, id).expect("cover").is_empty())
        .count();
    assert!(
        with_cover > 90 && with_cover < 120,
        "covers on {with_cover} of 120 books"
    );

    let dir = first.dir.clone();
    drop(first);
    assert!(!dir.exists(), "fixture directory is removed on drop");
}
