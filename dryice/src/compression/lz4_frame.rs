//! Structural preflight: the upstream reader accepts EOF without an end marker.

use crate::error::DryIceError;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    block_size: u8,
    independent: bool,
}

pub(super) fn validate(bytes: &[u8], logical_len: usize) -> Result<Layout, DryIceError> {
    fn invalid() -> DryIceError {
        DryIceError::CompressionFailure
    }
    if bytes.len() < 7 || bytes[..4] != [0x04, 0x22, 0x4d, 0x18] {
        return Err(invalid());
    }
    let flg = bytes[4];
    let bd = bytes[5];
    if flg & 0xc0 != 0x40 || flg & 0x03 != 0 || bd & 0x8f != 0 {
        return Err(invalid());
    }
    let block_size = (bd >> 4) & 7;
    if !(4..=7).contains(&block_size) {
        return Err(invalid());
    }
    let mut pos = 6usize;
    if flg & 0x08 != 0 {
        let size: [u8; 8] = bytes
            .get(pos..pos + 8)
            .ok_or_else(invalid)?
            .try_into()
            .map_err(|_| invalid())?;
        if u64::from_le_bytes(size) != logical_len as u64 {
            return Err(invalid());
        }
        pos += 8;
    }
    // Header checksum is verified by the upstream decoder.
    pos += 1;
    loop {
        let end = pos.checked_add(4).ok_or_else(invalid)?;
        let word: [u8; 4] = bytes
            .get(pos..end)
            .ok_or_else(invalid)?
            .try_into()
            .map_err(|_| invalid())?;
        let block = u32::from_le_bytes(word);
        pos = end;
        if block == 0 {
            if flg & 0x04 != 0 {
                pos = pos.checked_add(4).ok_or_else(invalid)?;
            }
            if pos != bytes.len() {
                return Err(invalid());
            }
            return Ok(Layout {
                block_size,
                independent: flg & 0x20 != 0,
            });
        }
        let size = (block & 0x7fff_ffff) as usize;
        let max = 1usize << (8 + 2 * block_size as usize);
        if size > max {
            return Err(invalid());
        }
        pos = pos.checked_add(size).ok_or_else(invalid)?;
        if flg & 0x10 != 0 {
            pos = pos.checked_add(4).ok_or_else(invalid)?;
        }
        if pos > bytes.len() {
            return Err(invalid());
        }
    }
}
