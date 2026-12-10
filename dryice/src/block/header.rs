//! Block header and layout metadata.

use crate::{
    compression::{SectionEncoding, SectionFormat},
    error::DryIceError,
};

/// A byte range within a serialized block, identified by offset and length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ByteRange {
    /// Byte offset from the start of the block payload area.
    pub offset: u64,
    /// Length in bytes.
    pub len: u64,
}

/// Header for a single block in a `dryice` file.
///
/// Contains both the semantic metadata (codec tags, record count) and
/// the layout metadata (byte ranges for each section within the block).
/// This is a private type — users interact with blocks through the
/// reader and writer APIs.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(crate) struct BlockHeader {
    /// Number of records in this block.
    pub record_count: u32,

    /// Stable type tag identifying the sequence codec.
    pub sequence_codec_tag: [u8; 16],

    /// Stable type tag identifying the quality codec.
    pub quality_codec_tag: [u8; 16],

    /// Stable type tag identifying the name codec.
    pub name_codec_tag: [u8; 16],

    /// Width in bytes of the record-key section entries, or zero if absent.
    pub record_key_width: u16,

    /// Stable type tag identifying the record-key type, or all zeros if absent.
    pub record_key_tag: [u8; 16],

    /// Byte range of the record index section.
    pub index: ByteRange,

    /// Byte range of the names section, if present.
    pub names: Option<ByteRange>,

    /// Byte range of the sequences section.
    pub sequences: ByteRange,

    /// Byte range of the qualities section, if present.
    pub qualities: Option<ByteRange>,

    /// Byte range of the record-key section, if present.
    pub record_keys: Option<ByteRange>,

    /// Field representations and logical lengths, in names, sequences, qualities order.
    pub encodings: [SectionEncoding; 3],
}

impl BlockHeader {
    /// Validate stored and logical payload accounting before allocating or reading.
    pub(crate) fn validate_layout(&self, limit: usize) -> Result<usize, DryIceError> {
        let corrupt = || DryIceError::CorruptBlockLayout {
            message: "invalid block section layout or size",
        };
        if self.index.len != u64::from(self.record_count) * 24 {
            return Err(corrupt());
        }
        match self.record_keys {
            Some(keys)
                if keys.len == u64::from(self.record_count) * u64::from(self.record_key_width) => {
            },
            None if self.record_key_width == 0 && self.record_key_tag == [0; 16] => {},
            _ => return Err(corrupt()),
        }
        let sections = [self.names, Some(self.sequences), self.qualities];
        let mut logical = self
            .index
            .len
            .checked_add(self.record_keys.map_or(0, |r| r.len))
            .ok_or_else(corrupt)?;
        for (range, encoding) in sections.into_iter().zip(self.encodings) {
            match range {
                None if encoding.format == SectionFormat::Raw && encoding.logical_len == 0 => {},
                None => return Err(corrupt()),
                Some(range) => {
                    match encoding.format {
                        SectionFormat::Raw if range.len != encoding.logical_len => {
                            return Err(corrupt());
                        },
                        SectionFormat::Zstd | SectionFormat::Lz4 | SectionFormat::Snappy
                            if range.len == 0 || encoding.logical_len == 0 =>
                        {
                            return Err(corrupt());
                        },
                        _ => {},
                    }
                    logical = logical
                        .checked_add(encoding.logical_len)
                        .ok_or_else(corrupt)?;
                },
            }
        }
        let mut end = 0u64;
        for range in [
            Some(self.index),
            self.names,
            Some(self.sequences),
            self.qualities,
            self.record_keys,
        ]
        .into_iter()
        .flatten()
        {
            if range.offset != end {
                return Err(corrupt());
            }
            end = end.checked_add(range.len).ok_or_else(corrupt)?;
        }
        let limit_u64 = u64::try_from(limit).unwrap_or(u64::MAX);
        if end > limit_u64 {
            return Err(DryIceError::BlockLimitExceeded { limit, actual: end });
        }
        if logical > limit_u64 {
            return Err(DryIceError::BlockLimitExceeded {
                limit,
                actual: logical,
            });
        }
        usize::try_from(end).map_err(|_| corrupt())
    }
}
