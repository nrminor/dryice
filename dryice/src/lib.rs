//! High-throughput transient container for read-like genomic records.
//!
//! `dryice` is a block-oriented temporary storage format optimized for
//! workflows where sequencing records need to move to disk and back
//! quickly, especially external sorting, partitioning, and other
//! out-of-core genomics pipelines.
//!
//! The crate is parser-agnostic: any type implementing [`SeqRecordLike`]
//! can be written into a `dryice` file, and records are read back as
//! borrowed slices with no per-record allocation. Sequence, quality, and
//! name encodings are selected via trait-based codec type parameters,
//! and users can implement their own codecs.
//!
//! # Block layout (v2)
//!
//! The current compression-capable format stores field sections independently.
//! Select compression with the writer builder's `.compression(...)` method and
//! [`Compression`]; readers discover it from section metadata.
//!
//! ```text
//! +------------------------------------------------------------------+
//! | FILE HEADER (8 bytes)                                            |
//! |   DRYI | major: 2 (u16 LE) | minor: 0 (u16 LE)                   |
//! |                                                                  |
//! | BLOCK 0                                                          |
//! |   HEADER (200 bytes)                                             |
//! |     Record count, field codec tags, key metadata  72 bytes       |
//! |     Five stored-byte section ranges              80 bytes        |
//! |     Names / sequences / qualities descriptors     48 bytes       |
//! |       Each: representation u8 | reserved [u8; 7]                 |
//! |             logical field-encoded length u64 LE                  |
//! |   PAYLOAD (in this order)                                        |
//! |     Record index          uncompressed; 24 bytes/record          |
//! |     Names                 raw or independently compressed        |
//! |     Sequences             raw or independently compressed        |
//! |     Qualities             raw or independently compressed        |
//! |     Record keys           uncompressed; optional                 |
//! |                                                                  |
//! | BLOCK 1 ... BLOCK N                                              |
//! +------------------------------------------------------------------+
//! ```
//!
//! Field representations: raw `0`, Zstd frame `1`, LZ4 frame `2`, or Snappy
//! framed stream `3`. Empty/omitted fields use raw zero-length descriptors;
//! omitted fields have no payload. Field codecs run before compression.
//!
//! Header ranges address stored payload bytes. Record-index offsets address
//! decompressed, still-field-encoded sections; index lengths describe original
//! field bytes. Keys and the index remain uncompressed. Selected reads avoid
//! unselected decompression, but do not promise skipped disk I/O.
//!
//! Uncompressed writers preserve v1 output; readers support both versions.
//!
//! # Sequence-only records and validation
//!
//! Quality presence and structural validity are independent:
//! `SeqRecord<WithQuality, Unchecked>` (the default),
//! `SeqRecord<WithoutQuality, Unchecked>`, and their [`Checked`] counterparts.
//! Checked records require a nonempty sequence and, when present, matching
//! quality length. These checks do not inspect nucleotide alphabets or Phred ranges.
//!
//! ```
//! use dryice::{Checked, DryIceReader, DryIceWriter, SeqRecord, WithoutQuality};
//!
//! # fn example() -> Result<(), dryice::DryIceError> {
//! let contig = SeqRecord::fasta(b"contig", b"ACGT")?;
//! let read = SeqRecord::fastq(b"read", b"ACGT", b"!!!!")?;
//! let mut writer = DryIceWriter::builder()
//!     .inner(Vec::new())
//!     .omit_quality()
//!     .validate_records(true)
//!     .build()?;
//! writer.write_record(&contig)?;
//! writer.write_record(read.as_view())?; // Explicitly discard quality.
//! let bytes = writer.finish()?;
//!
//! let mut reader = DryIceReader::builder().inner(bytes.as_slice()).omit_quality().build()?;
//! while reader.next_record()? {
//!     let record: SeqRecord<WithoutQuality, Checked> = reader.checked_view()?.to_owned();
//!     assert_eq!(record.sequence(), b"ACGT");
//!     // No quality accessor exists, even after record.into_unchecked().
//! }
//! # Ok(())
//! # }
//! ```
//!
//! [`SeqRecord::new`] and [`SeqRecord::from_slices`] retain their `Result`
//! signatures but do not validate lengths. [`SeqRecord::from_sequence`] represents
//! unchecked absence. Writers default to unchecked admission; use
//! `.validate_records(true)` to check before projection. Codec preconditions and
//! wire safety always apply. A retaining writer rejects absent quality before
//! append, regardless of validation policy.
//!
//! Use `try_into_checked()` on either a record or a view to validate without
//! changing quality presence or copying the fields. A generic helper need only
//! name the guarantees it requires:
//!
//! ```
//! use dryice::{Checked, DryIceError, SeqRecord};
//!
//! fn check<P, V>(record: SeqRecord<P, V>) -> Result<SeqRecord<P, Checked>, DryIceError> {
//!     record.try_into_checked()
//! }
//!
//! let contig = check(SeqRecord::from_sequence(b"id", b"AC"))?;
//! assert_eq!(contig.sequence(), b"AC");
//! # Ok::<(), DryIceError>(())
//! ```
//!
//! To forward a generic `&SeqRecord<P, V>`, pass `record.as_view()` to the
//! writer. The same view can be copied to multiple writers without copying
//! the fields. In contrast, `record.clone()` clones the owned buffers.
//!
//! Borrowing and owned conversion preserve evidence for unchanged fields. Default
//! read-back is unchecked; `checked_view()` establishes missing guarantees once
//! for the current decoded row. Reopened files do not authenticate prior validation.
//! Text FASTA/FASTQ parsing and exporting remain outside this crate.
//!
//! Custom [`QualityCodec`] implementations must declare `type Retention = WithQuality`
//! unless they use the reserved omitted-quality representation. This declaration
//! describes storage shape, not proof of record validity.
//!
//! # Writing records (default codecs)
//!
//! ```
//! use dryice::{DryIceWriter, SeqRecord, SeqRecordLike};
//!
//! # fn example() -> Result<(), dryice::DryIceError> {
//! let mut buf = Vec::new();
//! let mut writer = DryIceWriter::builder()
//!     .inner(&mut buf)
//!     .build()?;
//!
//! let record = SeqRecord::new(
//!     b"read1".to_vec(),
//!     b"ACGTACGT".to_vec(),
//!     b"!!!!!!!!".to_vec(),
//! )?;
//! writer.write_record(&record)?;
//! writer.finish()?;
//! # Ok(())
//! # }
//! ```
//!
//! # Writing with compact codecs
//!
//! ```
//! use dryice::{DryIceWriter, SeqRecord};
//!
//! # fn example() -> Result<(), dryice::DryIceError> {
//! let mut buf = Vec::new();
//! let mut writer = DryIceWriter::builder()
//!     .inner(&mut buf)
//!     .two_bit_exact()
//!     .binned_quality()
//!     .split_names()
//!     .target_block_records(4096)
//!     .build()?;
//!
//! let record = SeqRecord::new(
//!     b"instrument:run:flowcell 1:N:0:ATCACG".to_vec(),
//!     b"ACGTACGT".to_vec(),
//!     b"!!!!!!!!".to_vec(),
//! )?;
//! writer.write_record(&record)?;
//! writer.finish()?;
//! # Ok(())
//! # }
//! ```
//!
//! # Writing with record keys
//!
//! ```
//! use dryice::{Bytes8Key, DryIceWriter, SeqRecord};
//!
//! # fn example() -> Result<(), dryice::DryIceError> {
//! let mut buf = Vec::new();
//! let mut writer = DryIceWriter::builder()
//!     .inner(&mut buf)
//!     .bytes8_key()
//!     .build()?;
//!
//! let record = SeqRecord::new(
//!     b"read1".to_vec(),
//!     b"ACGTACGT".to_vec(),
//!     b"!!!!!!!!".to_vec(),
//! )?;
//! let key = Bytes8Key(*b"sortkey!");
//! writer.write_record_with_key(&record, &key)?;
//! writer.finish()?;
//! # Ok(())
//! # }
//! ```
//!
//! # Writing key-only files with empty payload
//!
//! ```
//! use dryice::{Bytes16Key, DryIceWriter};
//!
//! # fn example() -> Result<(), dryice::DryIceError> {
//! let mut buf = Vec::new();
//! let mut writer = DryIceWriter::builder()
//!     .inner(&mut buf)
//!     .bytes16_key()
//!     .empty_payload()
//!     .build()?;
//!
//! writer.write_key_only(&Bytes16Key(*b"0000000000000001"))?;
//! writer.write_key_only(&Bytes16Key(*b"0000000000000002"))?;
//! writer.finish()?;
//! # Ok(())
//! # }
//! ```
//!
//! # Writing minimizer keys with the builder conveniences
//!
//! ```
//! use dryice::{DefaultMinimizer64, DryIceWriter, SeqRecord};
//!
//! # fn example() -> Result<(), dryice::DryIceError> {
//! let mut buf = Vec::new();
//! let mut writer = DryIceWriter::builder()
//!     .inner(&mut buf)
//!     .minimizers_with_sequences()
//!     .build()?;
//!
//! let record = SeqRecord::new(
//!     b"read1".to_vec(),
//!     b"ACGTGCTCAGAGACTCAGAGGATTACAGTTTACGTGCTCAGAGACTCAGAGGA".to_vec(),
//!     vec![b'!'; 53],
//! )?;
//!
//! if let Some(key) = DefaultMinimizer64::try_from_sequence(record.sequence())? {
//!     writer.write_record_with_key(&record, &key)?;
//! }
//!
//! writer.finish()?;
//! # Ok(())
//! # }
//! ```
//!
//! # Reading records (zero-copy)
//!
//! ```
//! use dryice::{DryIceReader, DryIceWriter, SeqRecord, SeqRecordLike};
//!
//! # fn example() -> Result<(), dryice::DryIceError> {
//! let mut buf = Vec::new();
//! let mut writer = DryIceWriter::builder().inner(&mut buf).build()?;
//! let record = SeqRecord::new(
//!     b"r1".to_vec(), b"ACGT".to_vec(), b"!!!!".to_vec()
//! )?;
//! writer.write_record(&record)?;
//! writer.finish()?;
//!
//! let mut reader = DryIceReader::new(buf.as_slice())?;
//! while reader.next_record()? {
//!     let _name = reader.name();
//!     let _seq = reader.sequence();
//!     let _qual = reader.quality();
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Reading keys directly
//!
//! ```
//! use dryice::{
//!     Bytes16Key, DryIceReader, DryIceWriter, OmittedNameCodec, OmittedQualityCodec,
//!     OmittedSequenceCodec,
//! };
//!
//! # fn example() -> Result<(), dryice::DryIceError> {
//! let mut buf = Vec::new();
//! let mut writer = DryIceWriter::builder()
//!     .inner(&mut buf)
//!     .bytes16_key()
//!     .empty_payload()
//!     .build()?;
//! writer.write_key_only(&Bytes16Key(*b"0000000000000001"))?;
//! writer.finish()?;
//!
//! let mut reader = DryIceReader::builder()
//!     .inner(buf.as_slice())
//!     .sequence_codec::<OmittedSequenceCodec>()
//!     .quality_codec::<OmittedQualityCodec>()
//!     .name_codec::<OmittedNameCodec>()
//!     .record_key::<Bytes16Key>()
//!     .build()?;
//!
//! while let Some(key) = reader.next_key()? {
//!     let _ = key;
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Reading records (convenience iterator)
//!
//! ```
//! use dryice::{DryIceReader, DryIceWriter, SeqRecord};
//!
//! # fn example() -> Result<(), dryice::DryIceError> {
//! let mut buf = Vec::new();
//! let mut writer = DryIceWriter::builder().inner(&mut buf).build()?;
//! let record = SeqRecord::new(
//!     b"r1".to_vec(), b"ACGT".to_vec(), b"!!!!".to_vec()
//! )?;
//! writer.write_record(&record)?;
//! writer.finish()?;
//!
//! let reader = DryIceReader::new(buf.as_slice())?;
//! for record in reader.into_records() {
//!     let record = record?;
//!     println!("{}", record);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Zero-copy reader-to-writer piping
//!
//! ```
//! use dryice::{DryIceReader, DryIceWriter, SeqRecord, SeqRecordLike};
//!
//! # fn example() -> Result<(), dryice::DryIceError> {
//! let mut buf1 = Vec::new();
//! let mut writer1 = DryIceWriter::builder().inner(&mut buf1).build()?;
//! let record = SeqRecord::new(
//!     b"r1".to_vec(), b"ACGT".to_vec(), b"!!!!".to_vec()
//! )?;
//! writer1.write_record(&record)?;
//! writer1.finish()?;
//!
//! let mut buf2 = Vec::new();
//! let mut reader = DryIceReader::new(buf1.as_slice())?;
//! let mut writer2 = DryIceWriter::builder().inner(&mut buf2).build()?;
//! while reader.next_record()? {
//!     writer2.write_record(&reader)?;
//! }
//! writer2.finish()?;
//! # Ok(())
//! # }
//! ```
//!
//! # Temporary file lifecycle
//!
//! For filesystem-backed intermediate data, prefer letting `dryice` create and
//! own the temporary file. [`TempDryIceFile`] composes with the normal
//! stream-oriented reader and writer APIs, but removes the backing file by
//! default when the guard is cleaned up or dropped.
//!
//! ```
//! use std::io::{Seek, SeekFrom};
//!
//! use dryice::{DryIceReader, DryIceWriter, SeqRecord, TempDryIceFile};
//!
//! # fn example() -> Result<(), dryice::DryIceError> {
//! let temp = TempDryIceFile::new()?;
//!
//! let mut file = {
//!     let file = temp.open()?;
//!     let mut writer = DryIceWriter::builder().inner(file).build()?;
//!     let record = SeqRecord::new(b"r1".to_vec(), b"ACGT".to_vec(), b"!!!!".to_vec())?;
//!     writer.write_record(&record)?;
//!     writer.finish()?
//! };
//!
//! file.seek(SeekFrom::Start(0))?;
//! let mut reader = DryIceReader::new(file)?;
//! while reader.next_record()? {
//!     // use the current record
//! }
//!
//! temp.cleanup()?;
//! # Ok(())
//! # }
//! ```
//!
//! # Reading with non-default codecs
//!
//! ```
//! use dryice::{
//!     BinnedQualityCodec, DryIceReader, DryIceWriter, SeqRecord,
//!     SeqRecordLike, SplitNameCodec, TwoBitExactCodec,
//! };
//!
//! # fn example() -> Result<(), dryice::DryIceError> {
//! let mut buf = Vec::new();
//! let mut writer = DryIceWriter::builder()
//!     .inner(&mut buf)
//!     .two_bit_exact()
//!     .binned_quality()
//!     .split_names()
//!     .build()?;
//! let record = SeqRecord::new(
//!     b"instrument:run 1:N:0".to_vec(),
//!     b"ACGT".to_vec(),
//!     b"!!!!".to_vec(),
//! )?;
//! writer.write_record(&record)?;
//! writer.finish()?;
//!
//! let mut reader = DryIceReader::with_codecs::<
//!     TwoBitExactCodec,
//!     BinnedQualityCodec,
//!     SplitNameCodec,
//! >(buf.as_slice())?;
//! while reader.next_record()? {
//!     let _seq = reader.sequence();
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Custom codec implementation
//!
//! ```
//! use dryice::{DryIceError, SequenceCodec};
//!
//! struct UppercaseCodec;
//!
//! impl SequenceCodec for UppercaseCodec {
//!     const TYPE_TAG: [u8; 16] = *b"demo:seq:upper!!";
//!     const LOSSY: bool = true;
//!
//!     fn encode_into(sequence: &[u8], output: &mut Vec<u8>) -> Result<(), DryIceError> {
//!         output.extend(sequence.iter().map(u8::to_ascii_uppercase));
//!         Ok(())
//!     }
//!
//!     fn decode_into(
//!         encoded: &[u8],
//!         _original_len: usize,
//!         output: &mut Vec<u8>,
//!     ) -> Result<(), DryIceError> {
//!         output.extend_from_slice(encoded);
//!         Ok(())
//!     }
//! }
//! ```

#[cfg(feature = "async")]
pub mod async_io;
mod block;
mod compression;
pub use compression::Compression;
pub mod config;
mod error;
pub mod fields;
mod format;
mod io;
pub mod key;
#[cfg(feature = "mmap")]
pub mod mmap_io;
mod record;
pub mod temp;

#[cfg(feature = "async")]
pub use async_io::{AsyncDryIceReader, AsyncDryIceWriter};
pub use block::{
    name::{NameCodec, OmittedNameCodec, RawNameCodec, SplitNameCodec},
    quality::{BinnedQualityCodec, OmittedQualityCodec, QualityCodec, RawQualityCodec},
    sequence::{
        OmittedSequenceCodec, RawAsciiCodec, SequenceCodec, TwoBitExactCodec, TwoBitLossyNCodec,
    },
};
pub use config::{BlockLayoutOptions, BlockSizePolicy, DryIceWriterOptions};
pub use error::DryIceError;
pub use io::{DryIceReader, DryIceRecords, DryIceWriter, SelectedDryIceReader, SelectedRecord};
pub use key::{Bytes8Key, Bytes16Key, KmerKey, Minimizer64, NoRecordKey, PrefixKmer64, RecordKey};
pub type DefaultPrefixKmer64 = PrefixKmer64<31>;
pub type DefaultMinimizer64 = Minimizer64<31, 15>;
#[cfg(feature = "mmap")]
pub use mmap_io::MmapDryIceReader;
pub use record::{
    Checked, EMPTY_RECORD, EmptyRecord, SeqRecord, SeqRecordExt, SeqRecordLike, SeqRecordView,
    Unchecked, WithQuality, WithoutQuality, validated,
};
pub use temp::TempDryIceFile;
