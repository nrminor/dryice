//! Dryice accepts one identifier followed only by complete Snappy data chunks.

use crate::error::DryIceError;

pub(super) const IDENTIFIER: &[u8; 10] = b"\xff\x06\x00\x00sNaPpY";

pub(super) fn validate(bytes: &[u8], logical_len: usize) -> Result<(), DryIceError> {
    let invalid = || DryIceError::CompressionFailure;
    if !bytes.starts_with(IDENTIFIER) {
        return Err(invalid());
    }
    let mut pos = IDENTIFIER.len();
    let mut decoded = 0usize;
    while pos < bytes.len() {
        let header_end = pos.checked_add(4).ok_or_else(invalid)?;
        let header = bytes.get(pos..header_end).ok_or_else(invalid)?;
        let len =
            usize::from(header[1]) | (usize::from(header[2]) << 8) | (usize::from(header[3]) << 16);
        if len < 4 || !matches!(header[0], 0 | 1) {
            return Err(invalid());
        }
        let end = header_end.checked_add(len).ok_or_else(invalid)?;
        let chunk = bytes.get(header_end..end).ok_or_else(invalid)?;
        let chunk_len = if header[0] == 0 {
            snap::raw::decompress_len(&chunk[4..]).map_err(|_| invalid())?
        } else {
            len - 4
        };
        if chunk_len > 65_536 {
            return Err(invalid());
        }
        decoded = decoded.checked_add(chunk_len).ok_or_else(invalid)?;
        if decoded > logical_len {
            return Err(invalid());
        }
        pos = end;
    }
    if decoded != logical_len || decoded == 0 {
        return Err(invalid());
    }
    Ok(())
}
