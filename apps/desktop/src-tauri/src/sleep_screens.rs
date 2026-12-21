//! Standalone image export; never opens the Library or device database.
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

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
    if bytes.len() > 32 * 1024 * 1024 {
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
        let staging = target.join(format!(".folio-sleep-{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&staging)
                .map_err(|_| "write_failed")?;
            file.write_all(bytes)
                .and_then(|_| file.sync_all())
                .map_err(|_| "write_failed")?;
            drop(file);
            if !regular_target() {
                return Err("unavailable");
            }
            fs::rename(&staging, &path).map_err(|_| "write_failed")
        })();
        if staging.exists() {
            fs::remove_file(&staging).map_err(|_| "write_failed")?;
        }
        result?;
    } else {
        // Exclusive creation rejects both existing files and symlinks, including races.
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    "conflict"
                } else {
                    "unavailable"
                }
            })?;
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(|_| "write_failed")?;
    }
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn export_sleep_screen(
    folder: String,
    name: String,
    bytes: Vec<u8>,
    kobo: bool,
    replace: Option<bool>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        export(
            Path::new(&folder),
            &name,
            &bytes,
            kobo,
            replace.unwrap_or(false),
        )
    })
    .await
    .map_err(|_| "unavailable".to_string())?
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
}

#[tauri::command]
pub async fn read_sleep_image(path: String) -> Result<Vec<u8>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let file = std::fs::File::open(path).map_err(|_| "invalid_image")?;
        if file.metadata().map_err(|_| "invalid_image")?.len() > 32 * 1024 * 1024 {
            return Err("invalid_image".into());
        }
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(
            &mut std::io::Read::take(file, 32 * 1024 * 1024 + 1),
            &mut bytes,
        )
        .map_err(|_| "invalid_image")?;
        if bytes.len() > 32 * 1024 * 1024 {
            return Err("invalid_image".into());
        }
        match image::guess_format(&bytes) {
            Ok(image::ImageFormat::Png | image::ImageFormat::Jpeg) => Ok(bytes),
            _ => Err("invalid_image".into()),
        }
    })
    .await
    .map_err(|_| "invalid_image".to_string())?
}
