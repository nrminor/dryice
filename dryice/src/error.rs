//! Error types for the `dryice` crate.

use thiserror::Error;

/// Top-level error type for all `dryice` operations.
///
/// This enum is organized into broad categories: transport/IO errors,
/// configuration errors, input-record validity errors, format identity
/// and version errors, structural corruption errors, unsupported
/// feature errors, and integrity/decode failures.
#[derive(Debug, Error)]
pub enum DryIceError {
    /// A compressed section could not be encoded or decoded.
    #[error("section compression failed")]
    CompressionFailure,
    /// A requested compression backend is unavailable.
    #[error("unsupported compression format: {format}")]
    UnsupportedCompression {
        /// Wire representation identifier.
        format: u8,
    },
    /// A stored or logical block exceeds the configured safety ceiling.
    #[error("block size {actual} exceeds limit {limit}")]
    BlockLimitExceeded {
        /// Configured maximum size in bytes.
        limit: usize,
        /// Size advertised or produced by the block.
        actual: u64,
    },
    /// A previously failed stateful operation cannot be resumed.
    #[error("operation cannot continue after an earlier failure")]
    OperationFailed,
    /// An underlying I/O error occurred.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// The writer configuration is invalid.
    #[error("invalid writer configuration: {0}")]
    InvalidWriterConfiguration(&'static str),

    /// The reader configuration is invalid.
    #[error("invalid reader configuration: {0}")]
    InvalidReaderConfiguration(&'static str),

    /// Sequence and quality lengths do not match.
    #[error("sequence and quality lengths differ: sequence={sequence_len}, quality={quality_len}")]
    MismatchedSequenceAndQualityLengths {
        /// Length of the sequence field.
        sequence_len: usize,
        /// Length of the quality field.
        quality_len: usize,
    },

    /// A required record field is missing or empty.
    #[error("record is missing required field: {field}")]
    MissingRequiredField {
        /// Name of the missing field.
        field: &'static str,
    },

    /// Sequence data is not valid for the selected encoding.
    #[error("invalid sequence encoding input: {message}")]
    InvalidSequenceInput {
        /// Description of the problem.
        message: &'static str,
    },

    /// Quality data is not valid for the selected encoding.
    #[error("invalid quality encoding input: {message}")]
    InvalidQualityInput {
        /// Description of the problem.
        message: &'static str,
    },

    /// The file uses a format version this build does not support.
    #[error("unsupported format version: {version}")]
    UnsupportedFormatVersion {
        /// The version number found in the file header.
        version: u32,
    },

    /// The file does not begin with valid `dryice` magic bytes.
    #[error("invalid file magic bytes")]
    InvalidMagic,

    /// A block header could not be parsed.
    #[error("corrupt block header: {message}")]
    CorruptBlockHeader {
        /// Description of the corruption.
        message: &'static str,
    },

    /// Block layout metadata is inconsistent or unreadable.
    #[error("corrupt block layout: {message}")]
    CorruptBlockLayout {
        /// Description of the corruption.
        message: &'static str,
    },

    /// A record index entry is corrupt or out of range.
    #[error("corrupt record index at entry {entry}: {message}")]
    CorruptRecordIndex {
        /// Zero-based index of the problematic entry.
        entry: usize,
        /// Description of the corruption.
        message: &'static str,
    },

    /// A section that should be present in this block is missing.
    #[error("section `{section}` is missing but required by this block")]
    MissingRequiredSection {
        /// Name of the missing section.
        section: &'static str,
    },

    /// A section is present but should not be for this block configuration.
    #[error("section `{section}` is present but not valid for this block")]
    UnexpectedSection {
        /// Name of the unexpected section.
        section: &'static str,
    },

    /// A block checksum did not match the computed value.
    #[error("block checksum mismatch")]
    ChecksumMismatch,

    /// A record could not be decoded from block data.
    #[error("record {record_index} could not be decoded: {message}")]
    RecordDecode {
        /// Zero-based index of the record within the block.
        record_index: usize,
        /// Description of the decode failure.
        message: &'static str,
    },

    /// Record-key metadata in the block does not match the configured key type.
    #[error("record-key metadata does not match the configured key type")]
    RecordKeyTypeMismatch,

    /// A record-key section is required but missing.
    #[error("record-key section is missing from this block")]
    MissingRecordKeySection,

    /// A record-key encoding or decoding operation failed.
    #[error("invalid record-key encoding: {message}")]
    InvalidRecordKeyEncoding {
        /// Description of the problem.
        message: &'static str,
    },

    /// The block's sequence codec tag does not match the reader's configured codec.
    #[error(
        "sequence codec mismatch: file contains tag {found:?}, but reader expects {expected:?}"
    )]
    SequenceCodecMismatch {
        /// The tag the reader expected.
        expected: [u8; 16],
        /// The tag found in the block header.
        found: [u8; 16],
    },

    /// The block's quality codec tag does not match the reader's configured codec.
    #[error("quality codec mismatch: file contains tag {found:?}, but reader expects {expected:?}")]
    QualityCodecMismatch {
        /// The tag the reader expected.
        expected: [u8; 16],
        /// The tag found in the block header.
        found: [u8; 16],
    },

    /// The block's name codec tag does not match the reader's configured codec.
    #[error("name codec mismatch: file contains tag {found:?}, but reader expects {expected:?}")]
    NameCodecMismatch {
        /// The tag the reader expected.
        expected: [u8; 16],
        /// The tag found in the block header.
        found: [u8; 16],
    },

    /// A value exceeds the maximum representable size for the format.
    #[error("{field} exceeds u32 range")]
    SectionOverflow {
        /// Which field or section overflowed.
        field: &'static str,
    },
}
