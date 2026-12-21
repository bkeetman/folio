//! Cover delivery to the webview (issue #22).
//!
//! `get_cover_blob` used to return a serialized `CoverBlob`, so every cover
//! crossed IPC as a JSON array of numbers (about 3.5 bytes of JSON per image
//! byte) and the webview rebuilt it into a `Uint8Array`. The command now
//! answers with a raw `tauri::ipc::Response`: the webview receives the image
//! bytes as an `ArrayBuffer`, and an empty body means "no cover". The MIME
//! type is sniffed from the bytes on the frontend (`cover-payload.ts`).
//!
//! The asset protocol was not used: covers are resolved from `covers.local_path`
//! rows that may point anywhere, so it would need a wider `assetProtocol.scope`
//! than the app-data directory. See docs/performance-library-scale.md.

use crate::CoverBlob;

/// Body of the raw IPC response for one cover: the untouched image bytes,
/// or an empty body when the item has no readable cover.
pub(crate) fn cover_response_body(blob: Option<CoverBlob>) -> Vec<u8> {
    blob.map(|cover| cover.bytes).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::cover_response_body;
    use crate::{cover_blob_from_path, CoverBlob};

    const PNG_HEADER: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'];

    fn temp_cover(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "folio-cover-delivery-{}-{}",
            std::process::id(),
            name
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(name);
        std::fs::write(&path, bytes).expect("write temp cover");
        path
    }

    #[test]
    fn response_body_is_the_raw_cover_bytes() {
        let mut bytes = PNG_HEADER.to_vec();
        bytes.extend((0..=255u8).cycle().take(4096));
        let body = cover_response_body(Some(CoverBlob {
            mime: "image/png".to_string(),
            bytes: bytes.clone(),
        }));
        assert_eq!(body, bytes);
    }

    #[test]
    fn response_body_is_empty_without_a_cover() {
        assert!(cover_response_body(None).is_empty());
    }

    #[test]
    fn raw_body_is_much_smaller_than_the_legacy_json_number_array() {
        let bytes: Vec<u8> = (0..=255u8).cycle().take(64 * 1024).collect();
        let blob = CoverBlob {
            mime: "image/jpeg".to_string(),
            bytes: bytes.clone(),
        };
        let legacy_json = serde_json::to_vec(&blob).expect("legacy encoding");
        let raw = cover_response_body(Some(blob));
        assert_eq!(raw.len(), bytes.len());
        assert!(
            legacy_json.len() > raw.len() * 3,
            "legacy JSON {} bytes vs raw {} bytes",
            legacy_json.len(),
            raw.len()
        );
    }

    #[test]
    fn stored_cover_file_round_trips_through_the_response_body() {
        let mut bytes = PNG_HEADER.to_vec();
        bytes.extend([1, 2, 3, 4, 5]);
        let path = temp_cover("cover.png", &bytes);
        let blob = cover_blob_from_path(path.to_str().expect("utf-8 path"))
            .expect("readable cover")
            .expect("non-empty cover");
        assert_eq!(blob.mime, "image/png");
        assert_eq!(cover_response_body(Some(blob)), bytes);
        let _ = std::fs::remove_dir_all(path.parent().expect("temp dir"));
    }

    #[test]
    fn empty_cover_file_yields_an_empty_body() {
        let path = temp_cover("empty.jpg", &[]);
        let blob = cover_blob_from_path(path.to_str().expect("utf-8 path")).expect("readable");
        assert!(blob.is_none());
        assert!(cover_response_body(blob).is_empty());
        let _ = std::fs::remove_dir_all(path.parent().expect("temp dir"));
    }
}
