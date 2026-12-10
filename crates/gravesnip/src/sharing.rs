//! File access tokens for launch API callers (SharedStorageAccessManager).

use std::path::Path;
use windows::core::HSTRING;
use windows::ApplicationModel::DataTransfer::SharedStorageAccessManager;
use windows::Storage::StorageFile;

pub fn file_token(p: &Path) -> windows::core::Result<String> {
    let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(p.as_os_str()))?.join()?;
    Ok(SharedStorageAccessManager::AddFile(&f)?.to_string_lossy())
}
