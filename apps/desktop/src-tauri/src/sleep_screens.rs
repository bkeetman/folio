//! Standalone image export; never opens the Library or device database.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use tauri::ipc::{InvokeBody, Request, Response};

const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// Largest import accepted before decoding: at most 10,000 pixels per side and
/// 40 megapixels in total. A 40 MP RGBA decode needs about 160 MB, which is the
/// most we allow a single import to claim; the largest Kobo screen is far
/// smaller (about 1680 x 1264), so this still leaves ample room for cropping.
/// Keep in sync with `MAX_IMPORT_SIDE`/`MAX_IMPORT_PIXELS` in
/// `apps/desktop/src/features/ereader/sleep-screen-model.ts`.
pub const MAX_IMPORT_SIDE: u32 = 10_000;
pub const MAX_IMPORT_PIXELS: u64 = 40_000_000;

pub fn import_dimensions_allowed(width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && width <= MAX_IMPORT_SIDE
        && height <= MAX_IMPORT_SIDE
        && u64::from(width) * u64::from(height) <= MAX_IMPORT_PIXELS
}

pub fn export(
    folder: &Path,
    name: &str,
    bytes: &[u8],
    kobo: bool,
    replace: bool,
) -> Result<String, String> {
    if name.is_empty()
        || name.len() > 80
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Err("invalid_name".into());
    }
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err("invalid_image".into());
    }
    let (width, height) =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png)
            .into_dimensions()
            .map_err(|_| "invalid_image")?;
    if width == 0 || height == 0 || width > 3000 || height > 3000 {
        return Err("invalid_image".into());
    }
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|_| "invalid_image")?;
    let root = folder.canonicalize().map_err(|_| "unavailable")?;
    let target = if kobo {
        let metadata = root.join(".kobo");
        if fs::symlink_metadata(&metadata)
            .map_err(|_| "unavailable")?
            .file_type()
            .is_symlink()
            || !metadata.is_dir()
        {
            return Err("unavailable".into());
        }
        let screens = metadata.join("screensaver");
        if !screens.exists() {
            fs::create_dir(&screens).map_err(|_| "unavailable")?;
        }
        if fs::symlink_metadata(&screens)
            .map_err(|_| "unavailable")?
            .file_type()
            .is_symlink()
            || !screens.is_dir()
        {
            return Err("unavailable".into());
        }
        screens
    } else {
        root
    };
    let path = target.join(format!("{name}.png"));
    if replace {
        let regular_target = || {
            fs::symlink_metadata(&path)
                .map(|m| m.file_type().is_file())
                .unwrap_or(false)
        };
        if !regular_target() {
            return Err("unavailable".into());
        }
        let staging = write_staging(&target, |file| file.write_all(bytes))?;
        let result = if regular_target() {
            fs::rename(&staging, &path).map_err(|_| "write_failed")
        } else {
            Err("unavailable")
        };
        remove_staging(&staging)?;
        result?;
    } else {
        publish_new(&target, &path, |file| file.write_all(bytes))?;
    }
    Ok(path.to_string_lossy().into_owned())
}

/// Writes and flushes a uniquely named staging file next to the target, so a
/// failed write never leaves partial bytes under the published name. The
/// staging file is removed again when writing fails.
fn write_staging(
    dir: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<PathBuf, &'static str> {
    let staging = dir.join(format!(".folio-sleep-{}.tmp", uuid::Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staging)
        .map_err(|_| "unavailable")?;
    let written = write(&mut file).and_then(|_| file.sync_all());
    drop(file);
    if written.is_err() {
        // Cleanup failure is reported through the same write_failed result,
        // whose message asks the user to inspect the destination.
        let _ = fs::remove_file(&staging);
        return Err("write_failed");
    }
    Ok(staging)
}

fn remove_staging(staging: &Path) -> Result<(), &'static str> {
    match fs::remove_file(staging) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("write_failed"),
    }
}

/// Publishes a new file without ever replacing an existing one (or a symlink):
/// the bytes go to a staging file first and only complete files become visible
/// under `path`. The staging file is removed on every path.
fn publish_new(
    dir: &Path,
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<(), &'static str> {
    let staging = write_staging(dir, write)?;
    let published = publish_no_replace(&staging, path);
    let cleaned = remove_staging(&staging);
    published?;
    cleaned
}

/// Tries, in order:
/// 1. `hard_link(staging, path)`: atomic and fails when `path` exists.
/// 2. An exclusive no-replace rename (`renamex_np(RENAME_EXCL)` on macOS,
///    `renameat2(RENAME_NOREPLACE)` on Linux/glibc) for file systems without
///    hard links, such as FAT/exFAT on a Kobo.
/// 3. Reserve-then-rename (see `reserve_and_rename`).
fn publish_no_replace(staging: &Path, path: &Path) -> Result<(), &'static str> {
    match fs::hard_link(staging, path) {
        Ok(()) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err("conflict"),
        Err(_) => {}
    }
    match rename_no_replace(staging, path) {
        Ok(true) => return Ok(()),
        Ok(false) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err("conflict"),
        Err(_) => return Err("write_failed"),
    }
    reserve_and_rename(staging, path)
}

/// Last resort where neither hard links nor an exclusive rename exist: the name
/// is reserved with exclusive creation (so an existing file or symlink is never
/// touched), then the complete staging file is renamed over that empty
/// reservation. Residual risks: a crash between the two steps leaves an empty
/// `<name>.png`, and another process that replaces our reservation in that
/// short window would have its file replaced by the export.
fn reserve_and_rename(staging: &Path, path: &Path) -> Result<(), &'static str> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                "conflict"
            } else {
                "unavailable"
            }
        })?;
    if fs::rename(staging, path).is_ok() {
        return Ok(());
    }
    let still_our_reservation = fs::symlink_metadata(path)
        .map(|m| m.file_type().is_file() && m.len() == 0)
        .unwrap_or(false);
    if still_our_reservation {
        let _ = fs::remove_file(path);
    }
    Err("write_failed")
}

/// `Ok(false)` means the platform or file system has no exclusive rename.
#[cfg(target_os = "macos")]
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<bool> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both arguments are valid NUL-terminated paths for the call's duration.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } == 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ENOTSUP | libc::EINVAL | libc::ENOSYS) => Ok(false),
        _ => Err(error),
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<bool> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both arguments are valid NUL-terminated paths for the call's duration.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::EINVAL | libc::ENOSYS | libc::ENOTSUP) => Ok(false),
        _ => Err(error),
    }
}

#[cfg(not(any(target_os = "macos", all(target_os = "linux", target_env = "gnu"))))]
fn rename_no_replace(_from: &Path, _to: &Path) -> io::Result<bool> {
    Ok(false)
}

fn header(request: &Request<'_>, key: &str) -> Option<String> {
    let value = request.headers().get(key)?.to_str().ok()?;
    urlencoding::decode(value).ok().map(|v| v.into_owned())
}

/// Raw IPC body: the PNG bytes travel as an `ArrayBuffer`, and the destination
/// metadata travels in percent-encoded `x-folio-*` headers (see
/// `sleepExportHeaders` in `sleep-screen-model.ts`).
#[tauri::command]
pub async fn export_sleep_screen(request: Request<'_>) -> Result<String, String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("invalid_image".into());
    };
    let bytes = bytes.clone();
    let folder = header(&request, "x-folio-folder").ok_or("unavailable")?;
    let name = header(&request, "x-folio-name").ok_or("invalid_name")?;
    let kobo = header(&request, "x-folio-kobo").as_deref() == Some("1");
    let replace = header(&request, "x-folio-replace").as_deref() == Some("1");
    tauri::async_runtime::spawn_blocking(move || {
        export(Path::new(&folder), &name, &bytes, kobo, replace)
    })
    .await
    .map_err(|_| "unavailable".to_string())?
}

/// Reads a dropped PNG/JPEG, rejecting oversized files and images whose header
/// dimensions exceed the import limits, all before any pixel decoding.
pub fn read_import(path: &Path) -> Result<Vec<u8>, &'static str> {
    let file = File::open(path).map_err(|_| "invalid_image")?;
    if file.metadata().map_err(|_| "invalid_image")?.len() > MAX_FILE_BYTES {
        return Err("invalid_image");
    }
    let mut bytes = Vec::new();
    io::Read::read_to_end(&mut io::Read::take(file, MAX_FILE_BYTES + 1), &mut bytes)
        .map_err(|_| "invalid_image")?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err("invalid_image");
    }
    if !matches!(
        image::guess_format(&bytes),
        Ok(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) {
        return Err("invalid_image");
    }
    let (width, height) = image::ImageReader::new(io::Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|_| "invalid_image")?
        .into_dimensions()
        .map_err(|_| "invalid_image")?;
    if !import_dimensions_allowed(width, height) {
        return Err("too_large");
    }
    Ok(bytes)
}

/// Raw IPC response: the webview receives an `ArrayBuffer`, not a JSON number array.
#[tauri::command]
pub async fn read_sleep_image(path: String) -> Result<Response, String> {
    let bytes = tauri::async_runtime::spawn_blocking(move || read_import(Path::new(&path)))
        .await
        .map_err(|_| "invalid_image".to_string())??;
    Ok(Response::new(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("folio-sleep-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(root.join(".kobo/screensaver")).unwrap();
            Self(root)
        }
        fn png(value: u8) -> Vec<u8> {
            let mut out = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(
                10,
                10,
                image::Luma([value]),
            ))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
            out.into_inner()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    #[test]
    fn export_validation() {
        let f = Fixture::new();
        let png = Fixture::png(0);
        assert_eq!(
            export(&f.0, "../bad", &png, true, false).unwrap_err(),
            "invalid_name"
        );
        assert_eq!(
            export(&f.0, "bad", b"bad", true, false).unwrap_err(),
            "invalid_image"
        );
        let missing = f.0.join("missing");
        fs::create_dir(&missing).unwrap();
        assert_eq!(
            export(&missing, "image", &png, true, false).unwrap_err(),
            "unavailable"
        );
    }
    #[test]
    fn same_name_without_confirmation_preserves_bytes() {
        let f = Fixture::new();
        let original = Fixture::png(0);
        export(&f.0, "moon", &original, true, false).unwrap();
        assert_eq!(
            export(&f.0, "moon", &Fixture::png(255), true, false).unwrap_err(),
            "conflict"
        );
        assert_eq!(
            fs::read(f.0.join(".kobo/screensaver/moon.png")).unwrap(),
            original
        );
    }
    #[test]
    fn confirmed_replace_changes_only_the_target() {
        let f = Fixture::new();
        let replacement = Fixture::png(255);
        fs::write(f.0.join(".kobo/KoboReader.sqlite"), b"database").unwrap();
        fs::write(f.0.join(".kobo/screensaver/other.png"), b"other").unwrap();
        export(&f.0, "moon", &Fixture::png(0), true, false).unwrap();
        export(&f.0, "moon", &replacement, true, true).unwrap();
        assert_eq!(
            fs::read(f.0.join(".kobo/screensaver/moon.png")).unwrap(),
            replacement
        );
        assert_eq!(
            fs::read(f.0.join(".kobo/KoboReader.sqlite")).unwrap(),
            b"database"
        );
        assert_eq!(
            fs::read(f.0.join(".kobo/screensaver/other.png")).unwrap(),
            b"other"
        );
        assert_eq!(
            fs::read_dir(f.0.join(".kobo/screensaver")).unwrap().count(),
            2
        );
    }
    #[test]
    fn manual_export() {
        let f = Fixture::new();
        let png = Fixture::png(0);
        export(&f.0, "manual", &png, false, false).unwrap();
        assert_eq!(fs::read(f.0.join("manual.png")).unwrap(), png);
    }
    #[cfg(unix)]
    #[test]
    fn symlinks_and_non_regular_targets_are_refused() {
        use std::os::unix::fs::symlink;
        let f = Fixture::new();
        let png = Fixture::png(0);
        let alias = f.0.join("alias");
        fs::create_dir(&alias).unwrap();
        symlink(f.0.join(".kobo"), alias.join(".kobo")).unwrap();
        symlink(f.0.join(".kobo"), alias.join("outside.png")).unwrap();
        fs::create_dir(alias.join("directory.png")).unwrap();
        for replace in [false, true] {
            assert!(export(&alias, "moon", &png, true, replace).is_err());
            assert!(export(&alias, "outside", &png, false, replace).is_err());
            assert!(export(&alias, "directory", &png, false, replace).is_err());
        }
        fs::remove_dir(f.0.join(".kobo/screensaver")).unwrap();
        symlink(&alias, f.0.join(".kobo/screensaver")).unwrap();
        for replace in [false, true] {
            assert!(export(&f.0, "moon", &png, true, replace).is_err());
        }
    }
    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
    #[test]
    fn failed_new_write_leaves_no_partial_target_or_staging() {
        let f = Fixture::new();
        let dir = f.0.join(".kobo/screensaver");
        let png = Fixture::png(0);
        let target = dir.join("moon.png");
        let result = publish_new(&dir, &target, |file| {
            file.write_all(&png[..png.len() / 2])?;
            Err(io::Error::other("simulated full disk"))
        });
        assert_eq!(result.unwrap_err(), "write_failed");
        assert!(fs::symlink_metadata(&target).is_err());
        assert!(entries(&dir).is_empty(), "{:?}", entries(&dir));
    }
    #[test]
    fn conflicting_new_write_cleans_staging_and_keeps_original() {
        let f = Fixture::new();
        let dir = f.0.join(".kobo/screensaver");
        fs::write(dir.join("moon.png"), b"original").unwrap();
        assert_eq!(
            publish_new(&dir, &dir.join("moon.png"), |file| file.write_all(b"new")).unwrap_err(),
            "conflict"
        );
        assert_eq!(fs::read(dir.join("moon.png")).unwrap(), b"original");
        assert_eq!(entries(&dir), vec!["moon.png".to_string()]);
    }
    #[test]
    fn every_publish_fallback_refuses_existing_targets() {
        let f = Fixture::new();
        let dir = f.0.join(".kobo/screensaver");
        type Strategy = fn(&Path, &Path) -> Result<(), &'static str>;
        let exclusive_rename: Strategy = |from, to| match rename_no_replace(from, to) {
            Ok(true) => Ok(()),
            Ok(false) => reserve_and_rename(from, to),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err("conflict"),
            Err(_) => Err("write_failed"),
        };
        for (label, publish) in [
            ("exclusive rename", exclusive_rename),
            ("reserve and rename", reserve_and_rename as Strategy),
        ] {
            let staging = write_staging(&dir, |file| file.write_all(b"new")).unwrap();
            fs::write(dir.join("taken.png"), b"original").unwrap();
            assert_eq!(
                publish(&staging, &dir.join("taken.png")),
                Err("conflict"),
                "{label}"
            );
            assert_eq!(
                fs::read(dir.join("taken.png")).unwrap(),
                b"original",
                "{label}"
            );
            publish(&staging, &dir.join("free.png")).unwrap();
            assert_eq!(fs::read(dir.join("free.png")).unwrap(), b"new", "{label}");
            remove_staging(&staging).unwrap();
            assert_eq!(
                entries(&dir),
                vec!["free.png".to_string(), "taken.png".to_string()]
            );
            fs::remove_file(dir.join("free.png")).unwrap();
            fs::remove_file(dir.join("taken.png")).unwrap();
        }
    }
    fn write_png(path: &Path, width: u32, height: u32) {
        image::GrayImage::from_pixel(width, height, image::Luma([0]))
            .save_with_format(path, image::ImageFormat::Png)
            .unwrap();
    }
    #[test]
    fn imports_over_the_dimension_limit_are_rejected_before_decoding() {
        let f = Fixture::new();
        let ok = f.0.join("ok.png");
        write_png(&ok, 20, 10);
        assert_eq!(read_import(&ok).unwrap(), fs::read(&ok).unwrap());
        let wide = f.0.join("wide.png");
        write_png(&wide, MAX_IMPORT_SIDE + 1, 1);
        assert_eq!(read_import(&wide).unwrap_err(), "too_large");
        let text = f.0.join("text.png");
        fs::write(&text, b"not an image").unwrap();
        assert_eq!(read_import(&text).unwrap_err(), "invalid_image");
        assert!(import_dimensions_allowed(MAX_IMPORT_SIDE, 4_000));
        assert!(!import_dimensions_allowed(MAX_IMPORT_SIDE, 4_001));
        assert!(!import_dimensions_allowed(0, 10));
    }
}
