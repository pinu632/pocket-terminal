//! Logical file-byte accounting, without traversing linked paths outside the data directory.
use anyhow::{Result, ensure};
use pocket_terminal_protocol::StorageUsage;
use std::{fs, path::Path};
fn linked(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    metadata.file_type().is_symlink()
}
pub(super) fn ensure_tree(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        !linked(&metadata),
        "Maintenance refuses linked paths: {}",
        path.display()
    );
    if metadata.is_dir() {
        for entry in fs::read_dir(path)? {
            ensure_tree(&entry?.path())?;
        }
    }
    Ok(())
}
fn scan(path: &Path, skipped: &mut u64) -> Result<u64> {
    let metadata = fs::symlink_metadata(path)?;
    if linked(&metadata) {
        *skipped += 1;
        return Ok(0);
    }
    if metadata.is_file() {
        return Ok(metadata.len());
    }
    let mut bytes = 0u64;
    for entry in fs::read_dir(path)? {
        bytes = bytes.saturating_add(scan(&entry?.path(), skipped)?);
    }
    Ok(bytes)
}
pub(super) fn directory_bytes(path: &Path) -> Result<u64> {
    scan(path, &mut 0)
}
pub(super) fn usage(root: &Path) -> Result<StorageUsage> {
    let mut usage = StorageUsage::default();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let bytes = scan(&entry.path(), &mut usage.skipped_links)?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        match name.as_ref() {
            "sessions" => usage.sessions_bytes += bytes,
            "archives" => usage.archives_bytes += bytes,
            name if name == "pocket-terminal.db" || name.starts_with("pocket-terminal.db-") => {
                usage.database_bytes += bytes
            }
            _ => usage.other_bytes += bytes,
        }
    }
    usage.total_bytes = usage
        .sessions_bytes
        .saturating_add(usage.archives_bytes)
        .saturating_add(usage.database_bytes)
        .saturating_add(usage.other_bytes);
    Ok(usage)
}
