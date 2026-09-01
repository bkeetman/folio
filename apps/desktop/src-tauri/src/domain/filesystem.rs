use std::fs::{File, Metadata};
use std::path::Path;

use super::DomainError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilesystemIdentity {
    #[cfg(unix)]
    Unix { device: u64, inode: u64 },
    #[cfg(windows)]
    Windows {
        volume_serial_number: u32,
        file_index: u64,
    },
}

impl FilesystemIdentity {
    pub(crate) fn persistent_key(self) -> String {
        match self {
            #[cfg(unix)]
            Self::Unix { device, inode } => format!("unix:{device}:{inode}"),
            #[cfg(windows)]
            Self::Windows {
                volume_serial_number,
                file_index,
            } => format!("windows:{volume_serial_number}:{file_index}"),
        }
    }
}

#[cfg(unix)]
pub(crate) fn filesystem_identity(
    _file: &File,
    metadata: &Metadata,
    _path: &Path,
) -> Result<FilesystemIdentity, DomainError> {
    use std::os::unix::fs::MetadataExt;

    Ok(FilesystemIdentity::Unix {
        device: metadata.dev(),
        inode: metadata.ino(),
    })
}

#[cfg(windows)]
pub(crate) fn filesystem_identity(
    file: &File,
    _metadata: &Metadata,
    path: &Path,
) -> Result<FilesystemIdentity, DomainError> {
    use std::mem::MaybeUninit;
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };

    let mut information = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::zeroed();
    // The borrowed std::fs::File owns the HANDLE for the entire call. Windows
    // writes the structure only when this function reports success, so it is
    // initialized only after checking the return value.
    let succeeded =
        unsafe { GetFileInformationByHandle(file.as_raw_handle(), information.as_mut_ptr()) };
    if succeeded == 0 {
        return Err(DomainError::Io {
            context: format!(
                "failed to read stable Windows filesystem identity for {}",
                path.display()
            ),
            source: std::io::Error::last_os_error(),
        });
    }
    let information = unsafe { information.assume_init() };
    let file_index =
        (u64::from(information.nFileIndexHigh) << 32) | u64::from(information.nFileIndexLow);
    Ok(FilesystemIdentity::Windows {
        volume_serial_number: information.dwVolumeSerialNumber,
        file_index,
    })
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn filesystem_identity(
    _file: &File,
    _metadata: &Metadata,
    path: &Path,
) -> Result<FilesystemIdentity, DomainError> {
    Err(DomainError::InvalidState {
        context: format!(
            "stable filesystem identity is unsupported on this platform for {}",
            path.display()
        ),
    })
}
