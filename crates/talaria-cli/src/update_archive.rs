//! Read only the small USTAR subset written by the release packager.
//! Archive names are compared as data. Only the caller chooses an output path.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use flate2::bufread::GzDecoder;

use super::{Failure, Result, STAGING};

const INVALID: Failure = Failure::operation(
    "Invalid or oversized release archive.",
    "Check the release files on GitHub.",
);
const BLOCK: usize = 512;

pub(super) fn extract(bytes: &[u8], folder: &str, destination: &Path) -> Result<()> {
    let mut gzip = GzDecoder::new(bytes);
    let mut seen = [false; 3];
    let mut block = [0; BLOCK];
    for _ in 0..3 {
        gzip.read_exact(&mut block).map_err(|_| INVALID)?;
        let (name, size) = header(&block)?;
        let index = ["talaria", "LICENSE", "README.md"]
            .iter()
            .position(|file| name == format!("{folder}/{file}"))
            .ok_or(INVALID)?;
        let limit = if index == 0 {
            256 * 1024 * 1024
        } else {
            1024 * 1024
        };
        if seen[index] || size > limit || size == 0 {
            return Err(INVALID);
        }
        seen[index] = true;
        let mut content = gzip.by_ref().take(size);
        let copied = if index == 0 {
            let mut out = File::create_new(destination).map_err(|_| STAGING)?;
            io::copy(&mut content, &mut out).map_err(|_| INVALID)?
        } else {
            io::copy(&mut content, &mut io::sink()).map_err(|_| INVALID)?
        };
        if copied != size {
            return Err(INVALID);
        }
        let padding = (BLOCK - size as usize % BLOCK) % BLOCK;
        gzip.read_exact(&mut block[..padding])
            .map_err(|_| INVALID)?;
        if block[..padding].iter().any(|&byte| byte != 0) {
            return Err(INVALID);
        }
    }

    // Two end blocks and at most one record of zero padding. Read to EOF to
    // validate the gzip trailer, then reject a second stream or trailing data.
    let mut end = Vec::new();
    gzip.by_ref()
        .take((22 * BLOCK) as u64)
        .read_to_end(&mut end)
        .map_err(|_| INVALID)?;
    if end.len() < 2 * BLOCK
        || end.len() >= 22 * BLOCK
        || !end.len().is_multiple_of(BLOCK)
        || end.iter().any(|&byte| byte != 0)
        || !gzip.get_ref().is_empty()
    {
        return Err(INVALID);
    }
    Ok(())
}

fn header(block: &[u8; BLOCK]) -> Result<(String, u64)> {
    let checksum: u64 = block
        .iter()
        .enumerate()
        .map(|(i, &byte)| u64::from(if (148..156).contains(&i) { b' ' } else { byte }))
        .sum();
    if &block[257..263] != b"ustar\0"
        || &block[263..265] != b"00"
        || block[156] != b'0'
        || !field(&block[157..257])?.is_empty()
        || octal(&block[148..156])? != checksum
    {
        return Err(INVALID);
    }
    let name = field(&block[..100])?;
    let prefix = field(&block[345..500])?;
    let full = if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}/{name}")
    };
    Ok((full, octal(&block[124..136])?))
}

fn field(bytes: &[u8]) -> Result<&str> {
    let value = std::str::from_utf8(bytes).map_err(|_| INVALID)?;
    Ok(value.trim_end_matches('\0'))
}

fn octal(bytes: &[u8]) -> Result<u64> {
    let digits = field(bytes)?.trim_end_matches([' ', '\0']);
    if !digits.bytes().all(|d| matches!(d, b'0'..=b'7')) {
        return Err(INVALID);
    }
    u64::from_str_radix(digits, 8).map_err(|_| INVALID)
}
