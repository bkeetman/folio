//! Standalone image export; never opens the Library or device database.
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

pub fn export(folder: &Path, name: &str, bytes: &[u8], kobo: bool) -> Result<String, String> {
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
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn export_sleep_screen(
    folder: String,
    name: String,
    bytes: Vec<u8>,
    kobo: bool,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || export(Path::new(&folder), &name, &bytes, kobo))
        .await
        .map_err(|_| "unavailable".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mock_export_is_non_destructive() {
        let dir = std::env::temp_dir().join(format!("folio-sleep-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let mut missing_png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_luma8(2, 2)
            .write_to(&mut missing_png, image::ImageFormat::Png)
            .unwrap();
        assert_eq!(
            export(&dir, "missing", missing_png.get_ref(), true).unwrap_err(),
            "unavailable"
        );
        fs::create_dir_all(dir.join(".kobo")).unwrap();
        fs::write(dir.join(".kobo/KoboReader.sqlite"), b"untouched").unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_luma8(10, 10)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        assert_eq!(
            export(&dir, "../bad", png.get_ref(), true).unwrap_err(),
            "invalid_name"
        );
        assert_eq!(
            export(&dir, "bad", b"bad", true).unwrap_err(),
            "invalid_image"
        );
        export(&dir, "moon", png.get_ref(), true).unwrap();
        assert_eq!(
            export(&dir, "moon", png.get_ref(), true).unwrap_err(),
            "conflict"
        );
        assert_eq!(
            fs::read(dir.join(".kobo/screensaver/moon.png")).unwrap(),
            *png.get_ref()
        );
        assert_eq!(
            fs::read(dir.join(".kobo/KoboReader.sqlite")).unwrap(),
            b"untouched"
        );
        export(&dir, "manual", png.get_ref(), false).unwrap();
        #[cfg(unix)]
        {
            let alias = dir.join("alias");
            fs::create_dir(&alias).unwrap();
            std::os::unix::fs::symlink(dir.join(".kobo"), alias.join(".kobo")).unwrap();
            assert_eq!(
                export(&alias, "symlink", png.get_ref(), true).unwrap_err(),
                "unavailable"
            );
            std::os::unix::fs::symlink(dir.join("manual.png"), dir.join("linked.png")).unwrap();
            assert_eq!(
                export(&dir, "linked", png.get_ref(), false).unwrap_err(),
                "conflict"
            );
        }
        fs::remove_dir_all(dir).unwrap();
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
