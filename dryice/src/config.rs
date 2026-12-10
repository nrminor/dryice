//! Writer and reader configuration types.
//!
//! This module defines the configuration objects that control how a
//! `dryice` file is written. The primary user-facing construction path
//! is the builder on [`DryIceWriter`](crate::DryIceWriter). Sequence,
//! quality, and name codecs are selected via type parameters on the
//! builder, not through this config.

use crate::{Compression, DryIceError};

pub(crate) const DEFAULT_MAX_BLOCK_BYTES: usize = 1 << 30;

/// Top-level configuration for a [`DryIceWriter`](crate::DryIceWriter).
///
/// This struct carries block layout policy. Sequence, quality, and name
/// codecs are selected via type parameters on the writer builder, not
/// through this struct.
#[derive(Debug, Clone)]
pub struct DryIceWriterOptions {
    /// Block layout and sizing policy.
    pub layout: BlockLayoutOptions,
    /// Optional independent field-section compression.
    pub compression: Compression,
    /// Ceiling applied separately to stored and logical block payload bytes.
    pub max_block_bytes: usize,
    /// Validate record structure before projecting or encoding fields.
    pub validate_records: bool,
}

impl Default for DryIceWriterOptions {
    fn default() -> Self {
        Self {
            layout: BlockLayoutOptions::default(),
            compression: Compression::None,
            max_block_bytes: DEFAULT_MAX_BLOCK_BYTES,
            validate_records: false,
        }
    }
}

impl DryIceWriterOptions {
    /// Check block sizing and safety limits.
    ///
    /// # Errors
    /// Returns an error if the block target or maximum is zero.
    pub fn validate(&self) -> Result<(), DryIceError> {
        if self.max_block_bytes == 0 {
            return Err(DryIceError::InvalidWriterConfiguration(
                "max block bytes must be nonzero",
            ));
        }
        let (BlockSizePolicy::TargetRecords(target) | BlockSizePolicy::TargetBytes(target)) =
            self.layout.block_size;
        if target == 0 {
            return Err(DryIceError::InvalidWriterConfiguration(
                "block target must be nonzero",
            ));
        }
        Ok(())
    }
}

/// Block size policy for the writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockSizePolicy {
    /// Target a specific number of records per block.
    TargetRecords(usize),

    /// Soft target for index, key, and field-encoded bytes before compression.
    /// A whole record is appended before a reached or crossed target flushes.
    /// This does not limit allocated capacity or total process memory.
    TargetBytes(usize),
}

/// Block layout and sizing policy.
#[derive(Debug, Clone)]
pub struct BlockLayoutOptions {
    /// How the writer decides when to flush a block.
    pub block_size: BlockSizePolicy,
}

impl Default for BlockLayoutOptions {
    fn default() -> Self {
        Self {
            block_size: BlockSizePolicy::TargetRecords(8192),
        }
    }
}
