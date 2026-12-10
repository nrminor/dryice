//! Memory-mapped reader for the `dryice` format.
//!
//! This module is available behind the `mmap` feature flag and provides
//! a reader that maps a `dryice` file into memory via `memmap2`,
//! loading sections from the mapped region into reusable block-owned buffers.

use std::{fs::File, marker::PhantomData};

use memmap2::Mmap;

use crate::{
    block::{
        BlockDecoder,
        name::{NameCodec, RawNameCodec},
        quality::{QualityCodec, RawQualityCodec},
        sequence::{RawAsciiCodec, SequenceCodec},
    },
    config::DEFAULT_MAX_BLOCK_BYTES,
    error::DryIceError,
    fields::{AllFields, Key, SelectionPlan},
    format::{self, FILE_HEADER_SIZE},
    key::{NoRecordKey, RecordKey},
    record::{Checked, SeqRecord, SeqRecordLike, SeqRecordView, Unchecked, WithQuality},
};

/// A memory-mapped reader for the `dryice` format.
///
/// Maps the entire file into the process address space and parses
/// blocks from the mapped region. Stored sections are copied into reusable
/// block-owned buffers; selected compressed fields are decompressed on demand.
///
/// The reader implements [`SeqRecordLike`] for the current record,
/// providing zero-copy access just like the sync and async readers.
pub struct MmapDryIceReader<
    S: SequenceCodec = RawAsciiCodec,
    Q: QualityCodec = RawQualityCodec,
    N: NameCodec = RawNameCodec,
    K = NoRecordKey,
> {
    mmap: Mmap,
    cursor: usize,
    current_block: Option<BlockDecoder>,
    version: u16,
    max_block_bytes: usize,
    failed: bool,
    finished: bool,
    _codec: PhantomData<S>,
    _quality: PhantomData<Q>,
    _name: PhantomData<N>,
    _key: PhantomData<K>,
}

impl MmapDryIceReader<RawAsciiCodec, RawQualityCodec, RawNameCodec, NoRecordKey> {
    /// Open a `dryice` file for memory-mapped reading with default codecs.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be mapped, or if the file
    /// header is missing, corrupt, or uses an unsupported version.
    ///
    /// # Safety
    ///
    /// Memory mapping a file that is concurrently modified by another
    /// process is undefined behavior. The caller must ensure the file
    /// is not modified while the reader exists.
    pub fn open(file: &File) -> Result<Self, DryIceError> {
        let mmap = unsafe { Mmap::map(file) }.map_err(DryIceError::Io)?;
        Self::from_mmap(mmap)
    }
}

impl<S: SequenceCodec, Q: QualityCodec, N: NameCodec, K> MmapDryIceReader<S, Q, N, K> {
    /// Open a memory-mapped reader with specific codec and key types.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be mapped, or if the file
    /// header is missing, corrupt, or uses an unsupported version.
    ///
    /// # Safety
    ///
    /// Memory mapping a file that is concurrently modified by another
    /// process is undefined behavior. The caller must ensure the file
    /// is not modified while the reader exists.
    pub fn open_with_codecs(file: &File) -> Result<Self, DryIceError> {
        let mmap = unsafe { Mmap::map(file) }.map_err(DryIceError::Io)?;
        Self::from_mmap(mmap)
    }

    fn from_mmap(mmap: Mmap) -> Result<Self, DryIceError> {
        let (version, _) = format::read_file_header(&mut &mmap[..])?;

        Ok(Self {
            mmap,
            cursor: FILE_HEADER_SIZE,
            current_block: None,
            version,
            max_block_bytes: DEFAULT_MAX_BLOCK_BYTES,
            failed: false,
            finished: false,
            _codec: PhantomData,
            _quality: PhantomData,
            _name: PhantomData,
            _key: PhantomData,
        })
    }

    /// Advance to the next record in the file.
    ///
    /// After this returns `true`, the reader implements
    /// [`SeqRecordLike`] for the current record.
    ///
    /// # Errors
    ///
    /// Returns an error if a block header or payload is corrupt, or
    /// if codec tags don't match.
    pub fn next_record(&mut self) -> Result<bool, DryIceError> {
        self.next_record_prepared::<AllFields>()
    }

    /// Set the stored/logical block payload ceiling before the first read.
    ///
    /// Defaults to 1 GiB, excluding headers, capacity slack, backend workspace,
    /// and field-codec expansion.
    ///
    /// # Errors
    /// Returns an error for zero or after reading has started.
    pub fn with_max_block_bytes(mut self, limit: usize) -> Result<Self, DryIceError> {
        if limit == 0 || self.cursor != FILE_HEADER_SIZE || self.failed || self.finished {
            return Err(DryIceError::InvalidReaderConfiguration(
                "set a nonzero block byte limit before reading",
            ));
        }
        self.max_block_bytes = limit;
        Ok(self)
    }

    fn next_record_prepared<P: SelectionPlan>(&mut self) -> Result<bool, DryIceError> {
        if self.failed {
            return Err(DryIceError::OperationFailed);
        }
        if self.finished {
            return Ok(false);
        }
        self.failed = true;
        let result = self.advance_prepared::<P>();
        match &result {
            Ok(has_record) => {
                self.failed = false;
                self.finished = !has_record;
            },
            Err(_) => self.current_block = None,
        }
        result
    }

    fn advance_prepared<P: SelectionPlan>(&mut self) -> Result<bool, DryIceError> {
        if let Some(block) = &mut self.current_block
            && block.advance::<S, Q, N, P>()?
        {
            return Ok(true);
        }
        loop {
            if self.cursor == self.mmap.len() {
                self.current_block = None;
                return Ok(false);
            }
            let header_size = format::block_header_size(self.version);
            if header_size > self.mmap.len() - self.cursor {
                return Err(DryIceError::CorruptBlockHeader {
                    message: "truncated block header in mapped file",
                });
            }
            let header = format::parse_block_header(
                &self.mmap[self.cursor..self.cursor + header_size],
                self.version,
            )?;
            self.cursor += header_size;
            if header.sequence_codec_tag != S::TYPE_TAG {
                return Err(DryIceError::SequenceCodecMismatch {
                    expected: S::TYPE_TAG,
                    found: header.sequence_codec_tag,
                });
            }
            if header.quality_codec_tag != Q::TYPE_TAG {
                return Err(DryIceError::QualityCodecMismatch {
                    expected: Q::TYPE_TAG,
                    found: header.quality_codec_tag,
                });
            }
            BlockDecoder::verify_quality_presence::<Q>(&header)?;
            if header.name_codec_tag != N::TYPE_TAG {
                return Err(DryIceError::NameCodecMismatch {
                    expected: N::TYPE_TAG,
                    found: header.name_codec_tag,
                });
            }
            let payload_size = header.validate_layout(self.max_block_bytes)?;
            if payload_size > self.mmap.len() - self.cursor {
                return Err(DryIceError::CorruptBlockLayout {
                    message: "block payload extends beyond mapped file",
                });
            }
            let mut payload = &self.mmap[self.cursor..self.cursor + payload_size];
            self.cursor += payload_size;
            let block = self
                .current_block
                .get_or_insert_with(|| BlockDecoder::new(header.clone(), self.max_block_bytes));
            block.load(header, &mut payload)?;
            if block.advance::<S, Q, N, P>()? {
                return Ok(true);
            }
        }
    }

    /// Borrow the fully prepared current record without asserting structural validity.
    ///
    /// # Panics
    /// Panics if no current record has the required fields prepared.
    #[must_use]
    pub fn view(&self) -> SeqRecordView<'_, Q::Retention, Unchecked> {
        self.current_block
            .as_ref()
            .expect("view() called with no current record")
            .view::<Q>()
    }

    /// Validate the current record, caching evidence until advancement.
    ///
    /// # Errors
    /// Returns an error if the current record is structurally invalid.
    ///
    /// # Panics
    /// Panics if no fully prepared current record is available.
    pub fn checked_view(
        &mut self,
    ) -> Result<SeqRecordView<'_, Q::Retention, Checked>, DryIceError> {
        self.current_block
            .as_mut()
            .expect("checked_view() called with no current record")
            .checked_view::<Q>()
    }

    /// Copy the fully prepared current record, preserving quality presence.
    ///
    /// # Errors
    /// The signature retains compatibility with the legacy owned conversion.
    ///
    /// # Panics
    /// Panics if no fully prepared current record is available.
    pub fn to_seq_record(&self) -> Result<SeqRecord<Q::Retention>, DryIceError> {
        Ok(self.view().to_owned())
    }

    /// Borrow the current record's name.
    ///
    /// # Panics
    /// Panics if no current record has the required fields prepared.
    #[must_use]
    pub fn name(&self) -> &[u8] {
        self.current_block
            .as_ref()
            .expect("name() called with no current record")
            .current_name()
    }

    /// Borrow the current record's sequence.
    ///
    /// # Panics
    /// Panics if no current record has the required fields prepared.
    #[must_use]
    pub fn sequence(&self) -> &[u8] {
        self.current_block
            .as_ref()
            .expect("sequence() called with no current record")
            .current_sequence()
    }

    /// Collect all remaining records into a vector (allocates per record).
    ///
    /// # Errors
    ///
    /// Returns an error if a block cannot be parsed or decoded.
    pub fn into_records(mut self) -> Result<Vec<SeqRecord<Q::Retention>>, DryIceError> {
        let mut records = Vec::new();
        while self.next_record()? {
            records.push(self.view().to_owned());
        }
        Ok(records)
    }
}

impl<S: SequenceCodec, Q: QualityCodec, N: NameCodec, K: RecordKey> MmapDryIceReader<S, Q, N, K> {
    /// Decode the current record's accelerator key.
    ///
    /// # Errors
    ///
    /// Returns an error if no record key is present, if the key type
    /// doesn't match, or if decoding fails.
    pub fn record_key(&self) -> Result<K, DryIceError> {
        let block = self
            .current_block
            .as_ref()
            .ok_or(DryIceError::MissingRecordKeySection)?;
        block.verify_record_key::<K>()?;
        K::decode_from(block.current_record_key_bytes()?)
    }

    /// Advance to the next record and return only its key.
    ///
    /// # Errors
    ///
    /// Returns an error if advancing to the next record fails or if the key
    /// section is missing or incompatible with `K`.
    pub fn next_key(&mut self) -> Result<Option<K>, DryIceError> {
        if self.next_record_prepared::<Key>()? {
            Ok(Some(self.record_key()?))
        } else {
            Ok(None)
        }
    }
}

impl<S: SequenceCodec, Q: QualityCodec<Retention = WithQuality>, N: NameCodec, K>
    MmapDryIceReader<S, Q, N, K>
{
    /// Borrow the current record's quality.
    ///
    /// # Panics
    /// Panics if no current record has the required fields prepared.
    #[must_use]
    pub fn quality(&self) -> &[u8] {
        self.current_block
            .as_ref()
            .expect("quality() called with no current record")
            .current_quality()
    }
}

impl<S: SequenceCodec, Q: QualityCodec<Retention = WithQuality>, N: NameCodec, K> SeqRecordLike
    for MmapDryIceReader<S, Q, N, K>
{
    fn name(&self) -> &[u8] {
        self.name()
    }
    fn sequence(&self) -> &[u8] {
        self.sequence()
    }
    fn quality(&self) -> &[u8] {
        self.quality()
    }
    fn as_view(&self) -> SeqRecordView<'_, WithQuality, Unchecked> {
        self.view()
    }
}
