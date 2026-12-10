//! Async reader for the `dryice` format.

use std::marker::PhantomData;

use tokio::io::AsyncReadExt;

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
    key::{NoRecordKey, RecordKey},
    record::{Checked, SeqRecord, SeqRecordLike, SeqRecordView, Unchecked, WithQuality},
};

use super::format as async_format;

/// Async reader for the `dryice` format.
///
/// This is the async counterpart of [`DryIceReader`](crate::DryIceReader).
/// Block loading is async; decompression and field decoding run synchronously
/// on the calling task. Cancelling a read retires the reader because bytes may
/// already have been consumed.
///
/// The reader implements [`SeqRecordLike`] for the current record,
/// providing zero-copy access to block-owned buffers just like the
/// sync reader.
pub struct AsyncDryIceReader<
    R,
    S: SequenceCodec = RawAsciiCodec,
    Q: QualityCodec = RawQualityCodec,
    N: NameCodec = RawNameCodec,
    K = NoRecordKey,
> {
    inner: R,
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

impl<R: AsyncReadExt + Unpin>
    AsyncDryIceReader<R, RawAsciiCodec, RawQualityCodec, RawNameCodec, NoRecordKey>
{
    /// Open a `dryice` file for async reading with default codecs.
    ///
    /// # Errors
    ///
    /// Returns an error if the file header is missing, corrupt, or
    /// uses an unsupported format version.
    pub async fn new(mut inner: R) -> Result<Self, DryIceError> {
        let (version, _) = async_format::read_file_header(&mut inner).await?;
        Ok(Self {
            inner,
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
}

impl<R: AsyncReadExt + Unpin, S: SequenceCodec, Q: QualityCodec, N: NameCodec, K: RecordKey>
    AsyncDryIceReader<R, S, Q, N, K>
{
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
    pub async fn next_key(&mut self) -> Result<Option<K>, DryIceError> {
        if self.next_record_prepared::<Key>().await? {
            Ok(Some(self.record_key()?))
        } else {
            Ok(None)
        }
    }
}

impl<R: AsyncReadExt + Unpin, S: SequenceCodec, Q: QualityCodec, N: NameCodec, K>
    AsyncDryIceReader<R, S, Q, N, K>
{
    /// Open a reader with specific codec and key types.
    ///
    /// # Errors
    ///
    /// Returns an error if the file header is missing, corrupt, or
    /// uses an unsupported format version.
    pub async fn with_codecs(mut inner: R) -> Result<Self, DryIceError> {
        let (version, _) = async_format::read_file_header(&mut inner).await?;
        Ok(Self {
            inner,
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
    /// Returns an error if a block cannot be loaded or decoded, or
    /// if codec tags don't match.
    pub async fn next_record(&mut self) -> Result<bool, DryIceError> {
        self.next_record_prepared::<AllFields>().await
    }

    /// Set the stored/logical block payload ceiling before the first read.
    ///
    /// Defaults to 1 GiB. This does not bound capacity slack, compressor
    /// workspace, or field-codec expansion.
    ///
    /// # Errors
    /// Returns an error for zero or after reading has started.
    pub fn with_max_block_bytes(mut self, limit: usize) -> Result<Self, DryIceError> {
        if limit == 0 || self.current_block.is_some() || self.failed || self.finished {
            return Err(DryIceError::InvalidReaderConfiguration(
                "set a nonzero block byte limit before reading",
            ));
        }
        self.max_block_bytes = limit;
        Ok(self)
    }

    async fn next_record_prepared<P: SelectionPlan>(&mut self) -> Result<bool, DryIceError> {
        if self.failed {
            return Err(DryIceError::OperationFailed);
        }
        if self.finished {
            return Ok(false);
        }
        // A cancelled I/O future may already have consumed bytes. Never retry it.
        self.failed = true;
        let result = self.advance_prepared::<P>().await;
        match &result {
            Ok(has_record) => {
                self.failed = false;
                self.finished = !has_record;
            },
            Err(_) => self.current_block = None,
        }
        result
    }

    async fn advance_prepared<P: SelectionPlan>(&mut self) -> Result<bool, DryIceError> {
        if let Some(block) = &mut self.current_block
            && block.advance::<S, Q, N, P>()?
        {
            return Ok(true);
        }
        loop {
            let Some(header) =
                async_format::read_block_header(&mut self.inner, self.version).await?
            else {
                self.current_block = None;
                return Ok(false);
            };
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
            let block = self
                .current_block
                .get_or_insert_with(|| BlockDecoder::new(header.clone(), self.max_block_bytes));
            block.load_async(header, &mut self.inner).await?;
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
    /// Returns an error if a block cannot be loaded or decoded.
    pub async fn into_records(mut self) -> Result<Vec<SeqRecord<Q::Retention>>, DryIceError> {
        let mut records = Vec::new();
        while self.next_record().await? {
            records.push(self.view().to_owned());
        }
        Ok(records)
    }
}

impl<
    R: AsyncReadExt + Unpin,
    S: SequenceCodec,
    Q: QualityCodec<Retention = WithQuality>,
    N: NameCodec,
    K,
> AsyncDryIceReader<R, S, Q, N, K>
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

impl<
    R: AsyncReadExt + Unpin,
    S: SequenceCodec,
    Q: QualityCodec<Retention = WithQuality>,
    N: NameCodec,
    K,
> SeqRecordLike for AsyncDryIceReader<R, S, Q, N, K>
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
