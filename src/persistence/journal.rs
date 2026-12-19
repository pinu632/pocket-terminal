use crate::terminal::Size;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

const MAX_RECORD: usize = 256 * 1024;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Record {
    Output(Vec<u8>),
    Resize(Size),
    FreshShell,
}

/// Length, sequence, CRC32, JSON payload. Incomplete or corrupt tails are never applied.
pub fn append(file: &mut impl Write, sequence: u64, record: &Record) -> Result<()> {
    let bytes = serde_json::to_vec(record)?;
    ensure!(
        bytes.len() <= MAX_RECORD,
        "Output record exceeds journal limit"
    );
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&sequence.to_le_bytes());
    hasher.update(&bytes);
    file.write_all(&(bytes.len() as u32).to_le_bytes())?;
    file.write_all(&sequence.to_le_bytes())?;
    file.write_all(&hasher.finalize().to_le_bytes())?;
    file.write_all(&bytes)?;
    Ok(())
}
pub fn read(
    path: &Path,
    after: u64,
    mut apply: impl FnMut(u64, Record) -> Result<()>,
) -> Result<bool> {
    if !path.exists() {
        return Ok(false);
    }
    let mut file = File::open(path)?;
    let mut previous = None;
    loop {
        let mut header = [0; 16];
        let mut got = 0;
        while got < header.len() {
            let n = file.read(&mut header[got..])?;
            if n == 0 {
                return Ok(got != 0);
            }
            got += n;
        }
        let length = u32::from_le_bytes(header[..4].try_into()?) as usize;
        if length > MAX_RECORD {
            return Ok(true);
        }
        let sequence = u64::from_le_bytes(header[4..12].try_into()?);
        if previous.is_some_and(|p| sequence != p + 1) {
            return Ok(true);
        }
        previous = Some(sequence);
        let checksum = u32::from_le_bytes(header[12..].try_into()?);
        let mut bytes = vec![0; length];
        if file.read_exact(&mut bytes).is_err() {
            return Ok(true);
        }
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&sequence.to_le_bytes());
        hasher.update(&bytes);
        if hasher.finalize() != checksum {
            return Ok(true);
        }
        let Ok(record) = serde_json::from_slice(&bytes) else {
            return Ok(true);
        };
        if sequence > after {
            apply(sequence, record)?;
        }
    }
}
pub fn open(path: &Path) -> Result<File> {
    Ok(OpenOptions::new().create(true).append(true).open(path)?)
}
