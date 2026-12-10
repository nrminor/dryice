//! Async writer for the `dryice` format.

use std::marker::PhantomData;

use tokio::io::AsyncWriteExt;

use crate::{
    block::{
        BlockBuilder, BlockBuilderConfig,
        name::{NameCodec, RawNameCodec},
        quality::{QualityCodec, RawQualityCodec},
        sequence::{RawAsciiCodec, SequenceCodec},
    },
    compression::Compression,
    config::DryIceWriterOptions,
    error::DryIceError,
    key::{NoRecordKey, RecordKey},
    record::{EMPTY_RECORD, QualityPresence, SeqRecordView, ValidationState},
};

use super::format as async_format;

/// Async writer for the `dryice` block-oriented format.
///
/// This is the async counterpart of [`DryIceWriter`](crate::DryIceWriter).
/// Block building, codec encoding, and compression run synchronously on the calling task; only the I/O
/// operations (header writes, block flushes) are async.
pub struct AsyncDryIceWriter<
    W,
    S: SequenceCodec = RawAsciiCodec,
    Q: QualityCodec = RawQualityCodec,
    N: NameCodec = RawNameCodec,
    K = NoRecordKey,
> {
    inner: W,
    block_builder: BlockBuilder<S, Q, N>,
    version: u16,
    poisoned: bool,
    header_written: bool,
    _key: PhantomData<K>,
}

impl<W, S: SequenceCodec, Q: QualityCodec, N: NameCodec>
    AsyncDryIceWriter<W, S, Q, N, NoRecordKey>
{
    pub(crate) fn new_unkeyed(inner: W, options: DryIceWriterOptions) -> Result<Self, DryIceError> {
        let version = if options.compression == Compression::None {
            1
        } else {
            2
        };
        let block_builder = BlockBuilder::new(BlockBuilderConfig {
            record_key_width: None,
            record_key_tag: None,
            options,
        })?;
        Ok(Self {
            inner,
            block_builder,
            version,
            poisoned: false,
            header_written: false,
            _key: PhantomData,
        })
    }
}

impl<W, S: SequenceCodec, Q: QualityCodec, N: NameCodec, K: RecordKey>
    AsyncDryIceWriter<W, S, Q, N, K>
{
    pub(crate) fn new_keyed(inner: W, options: DryIceWriterOptions) -> Result<Self, DryIceError> {
        let version = if options.compression == Compression::None {
            1
        } else {
            2
        };
        let block_builder = BlockBuilder::new(BlockBuilderConfig {
            record_key_width: Some(K::WIDTH),
            record_key_tag: Some(K::TYPE_TAG),
            options,
        })?;
        Ok(Self {
            inner,
            block_builder,
            version,
            poisoned: false,
            header_written: false,
            _key: PhantomData,
        })
    }
}

impl<W: AsyncWriteExt + Unpin, S: SequenceCodec, Q: QualityCodec, N: NameCodec>
    AsyncDryIceWriter<W, S, Q, N, NoRecordKey>
{
    /// Write a single sequencing record.
    ///
    /// # Errors
    ///
    /// Returns an error if the record fails validation or if an async
    /// I/O error occurs during a block flush.
    pub async fn write_record<'a, P: QualityPresence, V: ValidationState>(
        &mut self,
        record: impl Into<SeqRecordView<'a, P, V>>,
    ) -> Result<(), DryIceError> {
        if self.poisoned {
            return Err(DryIceError::OperationFailed);
        }
        let record = record.into();
        self.block_builder.admit(&record)?;
        self.ensure_header_written().await?;
        let checkpoint = self.block_builder.checkpoint();
        self.block_builder.push_record(&record)?;
        if self.block_builder.should_flush()
            && let Err(error) = self.flush_block().await
        {
            self.block_builder.rollback(checkpoint);
            return Err(error);
        }
        Ok(())
    }
}

impl<W: AsyncWriteExt + Unpin, S: SequenceCodec, Q: QualityCodec, N: NameCodec, K: RecordKey>
    AsyncDryIceWriter<W, S, Q, N, K>
{
    /// Write a single sequencing record with an accelerator key.
    ///
    /// # Errors
    ///
    /// Returns an error if the record fails validation, if the key
    /// cannot be encoded, or if an async I/O error occurs.
    pub async fn write_record_with_key<'a, P: QualityPresence, V: ValidationState>(
        &mut self,
        record: impl Into<SeqRecordView<'a, P, V>>,
        key: &K,
    ) -> Result<(), DryIceError> {
        if self.poisoned {
            return Err(DryIceError::OperationFailed);
        }
        let record = record.into();
        self.block_builder.admit(&record)?;
        self.write_admitted_with_key(&record, key).await
    }

    async fn write_admitted_with_key<P: QualityPresence, V: ValidationState>(
        &mut self,
        record: &SeqRecordView<'_, P, V>,
        key: &K,
    ) -> Result<(), DryIceError> {
        self.ensure_header_written().await?;
        let checkpoint = self.block_builder.checkpoint();
        self.block_builder.push_record_with_key(record, key)?;
        if self.block_builder.should_flush()
            && let Err(error) = self.flush_block().await
        {
            self.block_builder.rollback(checkpoint);
            return Err(error);
        }
        Ok(())
    }

    /// Write a key-only record with empty payload fields.
    ///
    /// # Errors
    /// Returns an error if encoding or I/O fails.
    pub async fn write_key_only(&mut self, key: &K) -> Result<(), DryIceError> {
        let record = (&EMPTY_RECORD).into();
        self.write_admitted_with_key(&record, key).await
    }
}

impl<W: AsyncWriteExt + Unpin, S: SequenceCodec, Q: QualityCodec, N: NameCodec, K>
    AsyncDryIceWriter<W, S, Q, N, K>
{
    /// Flush remaining records and finalize the file.
    ///
    /// # Errors
    ///
    /// Returns an error if writing the file header or flushing the
    /// final block fails.
    pub async fn finish(mut self) -> Result<W, DryIceError> {
        self.ensure_header_written().await?;
        if !self.block_builder.is_empty() {
            self.flush_block().await?;
        }
        Ok(self.inner)
    }

    async fn ensure_header_written(&mut self) -> Result<(), DryIceError> {
        if self.poisoned {
            return Err(DryIceError::OperationFailed);
        }
        if !self.header_written {
            self.poisoned = true;
            async_format::write_file_header(&mut self.inner, self.version).await?;
            self.header_written = true;
            self.poisoned = false;
        }
        Ok(())
    }

    async fn flush_block(&mut self) -> Result<(), DryIceError> {
        let header = match self.block_builder.prepare() {
            Ok(header) => header,
            Err(e) => {
                if matches!(
                    e,
                    DryIceError::CompressionFailure | DryIceError::OperationFailed
                ) {
                    self.poisoned = true;
                }
                return Err(e);
            },
        };
        self.poisoned = true;
        async_format::write_block_header(&mut self.inner, &header, self.version).await?;
        for bytes in self.block_builder.slices(&header) {
            self.inner.write_all(bytes).await?;
        }
        self.block_builder.clear();
        self.poisoned = false;
        Ok(())
    }
}
