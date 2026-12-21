use super::*;

#[test]
fn batch_queue_failure_rolls_back_the_book_and_leaves_other_books_saveable() {
    let mut conn = Connection::open_in_memory().unwrap();
    for migration in [
        MIGRATION_SQL,
        MIGRATION_COVERS_SQL,
        MIGRATION_PENDING_CHANGES_SQL,
        MIGRATION_TAG_COLORS_SQL,
        MIGRATION_ITEM_GENRES_SQL,
        MIGRATION_AUTHORS_NORMALIZED_LOOKUP_SQL,
        BATCH_SAVE_RECEIPTS_SQL,
    ] {
        conn.execute_batch(migration).unwrap();
    }
    conn.execute_batch(
        "INSERT INTO items (id, title, created_at, updated_at) VALUES
            ('one', 'One', 1, 1), ('two', 'Two', 1, 1);
         INSERT INTO files (id, item_id, path, filename, extension, status, created_at, updated_at)
            VALUES ('one', 'one', 'one.epub', 'one.epub', 'epub', 'active', 1, 1),
                   ('two', 'two', 'two.epub', 'two.epub', 'epub', 'active', 1, 1);
         CREATE TRIGGER reject_one BEFORE INSERT ON pending_changes WHEN NEW.file_id = 'one'
            BEGIN SELECT RAISE(ABORT, 'queue failed'); END;",
    )
    .unwrap();
    let payload: BatchMetadataUpdatePayload = serde_json::from_value(serde_json::json!({
        "itemIds": ["one", "two"], "authors": ["New Author"], "requestId": "c1b2feab-6107-4546-95e3-7acb04b2b1ad"
    })).unwrap();
    let result = save_batch_metadata(&mut conn, payload.clone()).unwrap();
    assert_eq!(result.books.len(), 2);
    assert_eq!(result.books[0].catalog, "failed");
    assert_eq!(result.books[1].catalog, "saved");
    assert!(get_item_details_from_conn(&conn, "one")
        .unwrap()
        .authors
        .is_empty());
    assert_eq!(
        get_item_details_from_conn(&conn, "two").unwrap().authors,
        ["New Author"]
    );
    assert_eq!(result.books[1].epub_ids.len(), 1);
    let replay = save_batch_metadata(&mut conn, payload).unwrap();
    assert_eq!(replay.books[1].catalog, "saved");
    assert_eq!(replay.books[1].epub_ids, result.books[1].epub_ids);
}

struct EpubFixture(std::path::PathBuf);

impl EpubFixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("folio-batch-test-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn book(&self, name: &str) -> std::path::PathBuf {
        self.book_with_opf(name, r#"<package xmlns:dc="http://purl.org/dc/elements/1.1/" unique-identifier="uuid"><metadata><dc:title>Original</dc:title><dc:identifier id="uuid">urn:uuid:keep-me</dc:identifier><dc:identifier id="isbn">9780441172719</dc:identifier><dc:creator>Old Author</dc:creator><meta name="cover" content="art"/></metadata><manifest><item id="art" href="cover.jpg" properties="cover-image" media-type="image/jpeg"/><item id="text" href="chapter.xhtml"/></manifest><guide><reference type="cover" href="cover.jpg"/></guide><spine><itemref idref="text"/></spine></package>"#)
    }

    fn book_with_opf(&self, name: &str, opf: &str) -> std::path::PathBuf {
        let path = self.0.join(name);
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for (name, bytes) in [
            ("mimetype", "application/epub+zip"),
            (
                "META-INF/container.xml",
                r#"<container><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>"#,
            ),
            ("OPS/book.opf", opf),
            ("OPS/chapter.xhtml", "<p>Other content</p>"),
            ("OPS/cover.jpg", "fake cover data"),
        ] {
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(bytes.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
        path
    }
}

impl Drop for EpubFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read_epub_text(path: &std::path::Path, name: &str) -> Option<String> {
    let mut zip = ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut entry = zip.by_name(name).ok()?;
    let mut text = String::new();
    entry.read_to_string(&mut text).unwrap();
    Some(text)
}

#[test]
fn clearing_author_and_isbn_preserves_epub_identity_and_other_content() {
    let fixture = EpubFixture::new();
    let path = fixture.book("clear.epub");
    let changes = EpubChangeSet {
        title: None,
        author: Some(String::new()),
        isbn: Some(String::new()),
        description: None,
        apply_cover: false,
    };
    update_epub_metadata(path.to_str().unwrap(), &changes).unwrap();
    let opf = read_epub_text(&path, "OPS/book.opf").unwrap();
    assert!(opf.contains("urn:uuid:keep-me"));
    assert!(!opf.contains("9780441172719"));
    assert!(!opf.contains("dc:creator"));
    assert_eq!(
        read_epub_text(&path, "OPS/chapter.xhtml").as_deref(),
        Some("<p>Other content</p>")
    );
    let mut zip = ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let first = zip.by_index(0).unwrap();
    assert_eq!(first.name(), "mimetype");
    assert_eq!(first.compression(), zip::CompressionMethod::Stored);
}

#[test]
fn interrupted_epub_publication_preserves_original_and_retry_is_idempotent() {
    let fixture = EpubFixture::new();
    let path = fixture.book("interrupt.epub");
    let original = std::fs::read(&path).unwrap();
    let changes = EpubChangeSet {
        title: Some("New title".to_string()),
        author: None,
        isbn: None,
        description: None,
        apply_cover: false,
    };
    let failed = update_epub_metadata_before_publish(path.to_str().unwrap(), &changes, || {
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(std::fs::read_dir(&fixture.0).unwrap().count() > 1);
        Err("interrupted before rename".into())
    });
    assert_eq!(failed.unwrap_err(), "interrupted before rename");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(std::fs::read_dir(&fixture.0).unwrap().count(), 1);
    update_epub_metadata(path.to_str().unwrap(), &changes).unwrap();
    assert!(read_epub_text(&path, "OPS/book.opf")
        .unwrap()
        .contains("New title"));
    update_epub_metadata_before_publish(path.to_str().unwrap(), &changes, || {
        panic!("An already written EPUB must never be republished");
    })
    .unwrap();
}

#[test]
fn cover_removal_clears_all_package_references_and_bytes() {
    let fixture = EpubFixture::new();
    let path = fixture.book("cover.epub");
    parser::epub::remove_epub_cover(&path).unwrap();
    let opf = read_epub_text(&path, "OPS/book.opf").unwrap();
    assert!(!opf.contains("cover.jpg"));
    assert!(!opf.contains("cover-image"));
    assert!(!opf.contains("content=\"art\""));
    assert!(read_epub_text(&path, "OPS/cover.jpg").is_none());
    assert_eq!(
        read_epub_text(&path, "OPS/chapter.xhtml").as_deref(),
        Some("<p>Other content</p>")
    );
}

fn queue_fixture(conn: &Connection, fixture: &EpubFixture) {
    conn.execute_batch(
        "CREATE TABLE files (id TEXT PRIMARY KEY, item_id TEXT, path TEXT, extension TEXT, status TEXT, created_at INTEGER);
         CREATE TABLE pending_changes (
           id TEXT PRIMARY KEY, file_id TEXT, type TEXT, from_path TEXT, to_path TEXT, changes_json TEXT,
           status TEXT, created_at INTEGER, applied_at INTEGER, error TEXT
         );"
    ).unwrap();
    for (id, name) in [("one", "one.epub"), ("two", "two.epub")] {
        conn.execute(
            "INSERT INTO files VALUES (?1, 'batch-book', ?2, 'epub', 'active', 1)",
            params![id, fixture.0.join(name).to_str().unwrap()],
        )
        .unwrap();
    }
}

fn author_change() -> EpubChangeSet {
    EpubChangeSet {
        title: None,
        author: Some("New Author".to_string()),
        isbn: None,
        description: None,
        apply_cover: false,
    }
}

#[test]
fn coalescing_retains_started_work_and_merges_pending_fields() {
    let conn = Connection::open_in_memory().unwrap();
    let fixture = EpubFixture::new();
    queue_fixture(&conn, &fixture);
    let path = fixture.book("one.epub");
    let title_change = EpubChangeSet {
        title: Some("Queued title".to_string()),
        ..author_change()
    };
    let json = serde_json::to_string(&title_change).unwrap();
    for (id, status) in [("started", "running"), ("older", "pending")] {
        conn.execute(
            "INSERT INTO pending_changes (id, file_id, type, from_path, changes_json, status, created_at)
             VALUES (?1, 'one', 'epub_meta', ?2, ?3, ?4, 1)",
            params![id, path.to_str().unwrap(), json, status],
        ).unwrap();
    }
    let ids = queue_epub_change_ids_for_item(&conn, "batch-book", &author_change(), 2).unwrap();
    let statuses = write_batch_epubs_from_conn(&conn, ids).unwrap();
    assert!(statuses.iter().any(|result| result.status == "applied"));
    let opf = read_epub_text(&path, "OPS/book.opf").unwrap();
    assert!(opf.contains("Queued title"));
    assert!(opf.contains("New Author"));
    let running: String = conn
        .query_row(
            "SELECT status FROM pending_changes WHERE id = 'started'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(running, "running");
}

#[test]
fn retry_writes_the_missing_epub_without_reapplying_the_completed_sibling() {
    let conn = Connection::open_in_memory().unwrap();
    let fixture = EpubFixture::new();
    queue_fixture(&conn, &fixture);
    let first = fixture.book("one.epub");
    let ids = queue_epub_change_ids_for_item(&conn, "batch-book", &author_change(), 2).unwrap();
    let first_attempt = write_batch_epubs_from_conn(&conn, ids.clone()).unwrap();
    assert_eq!(
        first_attempt
            .iter()
            .filter(|result| result.status == "applied")
            .count(),
        1
    );
    assert_eq!(
        first_attempt
            .iter()
            .filter(|result| result.status == "error")
            .count(),
        1
    );
    let written = std::fs::read(&first).unwrap();
    std::fs::rename(&first, fixture.0.join("saved-copy.epub")).unwrap();
    let second = fixture.book("two.epub");
    let mut repeated_ids = ids.clone();
    repeated_ids.extend(ids);
    let retry = write_batch_epubs_from_conn(&conn, repeated_ids).unwrap();
    assert_eq!(retry.len(), 2);
    assert!(retry.iter().all(|result| result.status == "applied"));
    assert_eq!(
        std::fs::read(fixture.0.join("saved-copy.epub")).unwrap(),
        written
    );
    assert!(!first.exists());
    assert!(read_epub_text(&second, "OPS/book.opf")
        .unwrap()
        .contains("New Author"));
}

#[test]
fn concurrent_executors_share_one_completed_epub_operation() {
    let fixture = EpubFixture::new();
    let first = fixture.book("one.epub");
    let db = fixture.0.join("library.sqlite");
    let conn = Connection::open(&db).unwrap();
    queue_fixture(&conn, &fixture);
    let id = queue_epub_change_ids_for_item(&conn, "batch-book", &author_change(), 2)
        .unwrap()
        .into_iter()
        .find(|id| {
            conn.query_row(
                "SELECT file_id FROM pending_changes WHERE id = ?1",
                params![id],
                |row| row.get::<_, String>(0),
            )
            .unwrap()
                == "one"
        })
        .unwrap();
    conn.execute_batch(
        "CREATE TABLE publications (id TEXT);
         CREATE TRIGGER count_publication AFTER UPDATE OF status ON pending_changes WHEN NEW.status = 'applied'
           BEGIN INSERT INTO publications VALUES (NEW.id); END;",
    ).unwrap();
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                let worker = Connection::open(&db).unwrap();
                barrier.wait();
                assert_eq!(
                    write_batch_epubs_from_conn(&worker, vec![id.clone()]).unwrap()[0].status,
                    "applied"
                );
            });
        }
    });
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM publications", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
    assert!(read_epub_text(&first, "OPS/book.opf")
        .unwrap()
        .contains("New Author"));
}

#[test]
fn retrying_an_older_failed_batch_cannot_overwrite_a_newer_epub() {
    let fixture = EpubFixture::new();
    let mut conn = Connection::open_in_memory().unwrap();
    for migration in [
        MIGRATION_SQL,
        MIGRATION_COVERS_SQL,
        MIGRATION_PENDING_CHANGES_SQL,
        MIGRATION_TAG_COLORS_SQL,
        MIGRATION_ITEM_GENRES_SQL,
        MIGRATION_AUTHORS_NORMALIZED_LOOKUP_SQL,
        BATCH_SAVE_RECEIPTS_SQL,
    ] {
        conn.execute_batch(migration).unwrap();
    }
    conn.execute(
        "INSERT INTO items (id, title, created_at, updated_at) VALUES ('book', 'Queued title', 1, 1)",
        [],
    )
    .unwrap();
    let path = fixture.0.join("book.epub");
    conn.execute(
        "INSERT INTO files (id, item_id, path, filename, extension, status, created_at, updated_at)
         VALUES ('file', 'book', ?1, 'book.epub', 'epub', 'active', 1, 1)",
        params![path.to_str().unwrap()],
    )
    .unwrap();
    queue_epub_change_ids_for_item(
        &conn,
        "book",
        &EpubChangeSet {
            title: Some("Queued title".into()),
            author: None,
            ..author_change()
        },
        1,
    )
    .unwrap();

    let save = |conn: &mut Connection, author: &str, request_id: &str| {
        let payload = serde_json::from_value(serde_json::json!({
            "requestId": request_id, "itemIds": ["book"], "authors": [author]
        }))
        .unwrap();
        save_batch_metadata(conn, payload).unwrap().books.remove(0)
    };
    let first = save(
        &mut conn,
        "First author",
        "c1b2feab-6107-4546-95e3-7acb04b2b1ad",
    );
    assert_eq!(first.catalog, "saved");
    assert_eq!(
        write_batch_epubs_from_conn(&conn, first.epub_ids.clone()).unwrap()[0].status,
        "error"
    );
    fixture.book("book.epub");
    let second = save(
        &mut conn,
        "Latest author",
        "a1b2feab-6107-4546-95e3-7acb04b2b1ad",
    );
    assert_eq!(second.catalog, "saved");
    assert_eq!(
        write_batch_epubs_from_conn(&conn, second.epub_ids.clone()).unwrap()[0].status,
        "applied"
    );
    let bytes_after_second = std::fs::read(&path).unwrap();

    let retried = write_batch_epubs_from_conn(&conn, first.epub_ids.clone()).unwrap();
    assert!(
        std::fs::read(&path).unwrap() == bytes_after_second,
        "retry changed the latest EPUB"
    );
    assert_eq!(retried[0].status, "superseded");
    assert!(reset_failed_pending_changes(&conn, &first.epub_ids)
        .unwrap()
        .is_empty());
    assert!(reset_failed_pending_changes(&conn, &[]).unwrap().is_empty());
    assert_eq!(
        get_item_details_from_conn(&conn, "book").unwrap().authors,
        ["Latest author"]
    );
    assert_eq!(
        write_batch_epubs_from_conn(&conn, second.epub_ids).unwrap()[0].status,
        "applied"
    );
    let opf = read_epub_text(&path, "OPS/book.opf").unwrap();
    assert!(opf.contains("Latest author"));
    assert!(opf.contains("Queued title"));
}

#[test]
fn cover_removal_preserves_an_xhtml_page_referenced_by_legacy_cover_metadata() {
    let fixture = EpubFixture::new();
    let path = fixture.book_with_opf(
        "legacy-cover.epub",
        r#"<package>
          <metadata><meta name="cover" content="text"/></metadata>
          <manifest>
            <item id="text" href="chapter.xhtml" media-type="application/xhtml+xml"/>
            <item id="art" href="cover.jpg" media-type="image/jpeg" properties="cover-image"/>
          </manifest>
          <spine><itemref idref="text"/></spine>
        </package>"#,
    );
    parser::epub::remove_epub_cover(&path).unwrap();
    let opf = read_epub_text(&path, "OPS/book.opf").unwrap();
    assert!(opf
        .contains(r#"<item id="text" href="chapter.xhtml" media-type="application/xhtml+xml"/>"#));
    assert!(opf.contains(r#"<itemref idref="text"/>"#));
    assert!(!opf.contains("cover.jpg"));
    assert!(read_epub_text(&path, "OPS/cover.jpg").is_none());
    assert_eq!(
        read_epub_text(&path, "OPS/chapter.xhtml").as_deref(),
        Some("<p>Other content</p>")
    );
}
