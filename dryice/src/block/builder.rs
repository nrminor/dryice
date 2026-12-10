//! Block assembly from incoming records.
use super::index::RecordIndexEntry;
use crate::{
    block::{
        header::{BlockHeader, ByteRange},
        name::{NameCodec, OmittedNameCodec},
        quality::{OmittedQualityCodec, QualityCodec, validate_presence},
        sequence::{OmittedSequenceCodec, SequenceCodec},
    },
    compression::{BlockCompression, SectionBuffers},
    config::{BlockSizePolicy, DryIceWriterOptions},
    error::DryIceError,
    key::RecordKey,
    record::{QualityPresence, SeqRecordView, ValidationState},
};
use std::marker::PhantomData;

fn to_u32(value: usize, field: &'static str) -> Result<u32, DryIceError> {
    u32::try_from(value).map_err(|_| DryIceError::SectionOverflow { field })
}

pub(crate) struct BlockBuilderConfig {
    pub record_key_width: Option<u16>,
    pub record_key_tag: Option<[u8; 16]>,
    pub options: DryIceWriterOptions,
}

pub(crate) struct BlockBuilder<S: SequenceCodec, Q: QualityCodec, N: NameCodec> {
    index: Vec<RecordIndexEntry>,
    index_bytes: Vec<u8>,
    names: SectionBuffers,
    sequences: SectionBuffers,
    qualities: SectionBuffers,
    keys: Option<Vec<u8>>,
    width: u16,
    tag: [u8; 16],
    options: DryIceWriterOptions,
    compression: BlockCompression,
    _codec: PhantomData<(S, Q, N)>,
}
impl<S: SequenceCodec, Q: QualityCodec, N: NameCodec> BlockBuilder<S, Q, N> {
    pub fn new(config: BlockBuilderConfig) -> Result<Self, DryIceError> {
        config.options.validate()?;
        validate_presence::<Q>()?;
        let compression =
            BlockCompression::new(config.options.compression, config.options.max_block_bytes)?;
        let capacity = match config.options.layout.block_size {
            BlockSizePolicy::TargetRecords(n) => n.min(config.options.max_block_bytes / 24),
            BlockSizePolicy::TargetBytes(_) => 0,
        };
        Ok(Self {
            index: Vec::with_capacity(capacity),
            index_bytes: Vec::new(),
            names: SectionBuffers::default(),
            sequences: SectionBuffers::default(),
            qualities: SectionBuffers::default(),
            keys: config.record_key_width.map(|_| Vec::new()),
            width: config.record_key_width.unwrap_or(0),
            tag: config.record_key_tag.unwrap_or([0; 16]),
            options: config.options,
            compression,
            _codec: PhantomData,
        })
    }
    fn logical_size(&self) -> u64 {
        (self.index.len() as u64)
            .saturating_mul(24)
            .saturating_add(self.names.encoded.len() as u64)
            .saturating_add(self.sequences.encoded.len() as u64)
            .saturating_add(self.qualities.encoded.len() as u64)
            .saturating_add(self.keys.as_ref().map_or(0, |v| v.len() as u64))
    }
    pub fn admit<P: QualityPresence, V: ValidationState>(
        &self,
        record: &SeqRecordView<'_, P, V>,
    ) -> Result<(), DryIceError> {
        if Q::Retention::PRESENT && record.quality_option().is_none() {
            return Err(DryIceError::MissingRequiredField { field: "quality" });
        }
        if self.options.validate_records {
            record.ensure_validated()?;
        }
        Ok(())
    }
    pub fn push_record<P: QualityPresence, V: ValidationState>(
        &mut self,
        record: &SeqRecordView<'_, P, V>,
    ) -> Result<(), DryIceError> {
        debug_assert!(self.keys.is_none());
        self.push(record, |_| {})
    }
    pub fn push_record_with_key<P: QualityPresence, V: ValidationState, K: RecordKey>(
        &mut self,
        record: &SeqRecordView<'_, P, V>,
        key: &K,
    ) -> Result<(), DryIceError> {
        debug_assert_eq!(self.width, K::WIDTH);
        debug_assert_eq!(self.tag, K::TYPE_TAG);
        self.push(record, |bytes| key.encode_into(bytes))
    }
    fn push<P: QualityPresence, V: ValidationState>(
        &mut self,
        record: &SeqRecordView<'_, P, V>,
        encode_key: impl FnOnce(&mut [u8]),
    ) -> Result<(), DryIceError> {
        let lengths = (
            self.names.encoded.len(),
            self.sequences.encoded.len(),
            self.qualities.encoded.len(),
            self.index.len(),
            self.keys.as_ref().map_or(0, Vec::len),
        );
        let result = (|| {
            let name = record.name();
            let seq = record.sequence();
            let qual = record.quality_option().unwrap_or_default();
            if S::TYPE_TAG == OmittedSequenceCodec::TYPE_TAG && !seq.is_empty() {
                return Err(DryIceError::InvalidSequenceInput {
                    message: "omitted sequence requires empty input",
                });
            }
            let entry = RecordIndexEntry {
                name_offset: to_u32(lengths.0, "name section offset")?,
                name_len: to_u32(name.len(), "original name length")?,
                sequence_offset: to_u32(lengths.1, "sequence section offset")?,
                sequence_len: to_u32(seq.len(), "original sequence length")?,
                quality_offset: to_u32(lengths.2, "quality section offset")?,
                quality_len: to_u32(qual.len(), "original quality length")?,
            };
            to_u32(
                lengths
                    .3
                    .checked_add(1)
                    .ok_or(DryIceError::SectionOverflow {
                        field: "record count",
                    })?,
                "record count",
            )?;
            let minimum = self
                .logical_size()
                .saturating_add(24)
                .saturating_add(u64::from(self.width));
            if minimum > self.options.max_block_bytes as u64 {
                return Err(DryIceError::BlockLimitExceeded {
                    limit: self.options.max_block_bytes,
                    actual: minimum,
                });
            }
            N::encode_into(name, &mut self.names.encoded)?;
            S::encode_into(seq, &mut self.sequences.encoded)?;
            Q::encode_into(qual, &mut self.qualities.encoded)?;
            to_u32(self.names.encoded.len(), "name section length")?;
            to_u32(self.sequences.encoded.len(), "sequence section length")?;
            to_u32(self.qualities.encoded.len(), "quality section length")?;
            self.index.push(entry);
            if let Some(dst) = &mut self.keys {
                let end = lengths.4.checked_add(usize::from(self.width)).ok_or(
                    DryIceError::SectionOverflow {
                        field: "record keys",
                    },
                )?;
                dst.resize(end, 0);
                encode_key(&mut dst[lengths.4..end]);
            }
            let actual = self.logical_size();
            if actual > self.options.max_block_bytes as u64 {
                return Err(DryIceError::BlockLimitExceeded {
                    limit: self.options.max_block_bytes,
                    actual,
                });
            }
            Ok(())
        })();
        if result.is_err() {
            self.names.encoded.truncate(lengths.0);
            self.sequences.encoded.truncate(lengths.1);
            self.qualities.encoded.truncate(lengths.2);
            self.index.truncate(lengths.3);
            if let Some(keys) = &mut self.keys {
                keys.truncate(lengths.4);
            }
        }
        result
    }
    pub fn checkpoint(&self) -> (usize, usize, usize, usize, usize) {
        (
            self.names.encoded.len(),
            self.sequences.encoded.len(),
            self.qualities.encoded.len(),
            self.index.len(),
            self.keys.as_ref().map_or(0, Vec::len),
        )
    }
    pub fn rollback(&mut self, p: (usize, usize, usize, usize, usize)) {
        self.names.encoded.truncate(p.0);
        self.sequences.encoded.truncate(p.1);
        self.qualities.encoded.truncate(p.2);
        self.index.truncate(p.3);
        if let Some(keys) = &mut self.keys {
            keys.truncate(p.4);
        }
    }
    pub fn should_flush(&self) -> bool {
        match self.options.layout.block_size {
            BlockSizePolicy::TargetRecords(n) => self.index.len() >= n,
            BlockSizePolicy::TargetBytes(n) => self.logical_size() >= n as u64,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }
    pub fn prepare(&mut self) -> Result<BlockHeader, DryIceError> {
        let encodings = [
            self.compression.encode(&mut self.names)?,
            self.compression.encode(&mut self.sequences)?,
            self.compression.encode(&mut self.qualities)?,
        ];
        self.index_bytes.clear();
        for e in &self.index {
            for v in [
                e.name_offset,
                e.name_len,
                e.sequence_offset,
                e.sequence_len,
                e.quality_offset,
                e.quality_len,
            ] {
                self.index_bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        let index_len = self.index_bytes.len() as u64;
        let names_len = self.names.stored(encodings[0].format).len() as u64;
        let seq_len = self.sequences.stored(encodings[1].format).len() as u64;
        let qual_len = self.qualities.stored(encodings[2].format).len() as u64;
        let key_len = self.keys.as_ref().map_or(0, |v| v.len() as u64);
        let names_offset = index_len;
        let seq_offset = names_offset + names_len;
        let qual_offset = seq_offset + seq_len;
        let key_offset = qual_offset + qual_len;
        let header = BlockHeader {
            record_count: to_u32(self.index.len(), "record count")?,
            sequence_codec_tag: S::TYPE_TAG,
            quality_codec_tag: Q::TYPE_TAG,
            name_codec_tag: N::TYPE_TAG,
            record_key_width: self.width,
            record_key_tag: self.tag,
            index: ByteRange {
                offset: 0,
                len: index_len,
            },
            names: if N::TYPE_TAG == OmittedNameCodec::TYPE_TAG {
                None
            } else {
                Some(ByteRange {
                    offset: names_offset,
                    len: names_len,
                })
            },
            sequences: ByteRange {
                offset: seq_offset,
                len: seq_len,
            },
            qualities: if Q::TYPE_TAG == OmittedQualityCodec::TYPE_TAG {
                None
            } else {
                Some(ByteRange {
                    offset: qual_offset,
                    len: qual_len,
                })
            },
            record_keys: self.keys.as_ref().map(|_| ByteRange {
                offset: key_offset,
                len: key_len,
            }),
            encodings,
        };
        header.validate_layout(self.options.max_block_bytes)?;
        Ok(header)
    }
    pub fn slices<'a>(&'a self, header: &BlockHeader) -> [&'a [u8]; 5] {
        [
            &self.index_bytes,
            self.names.stored(header.encodings[0].format),
            self.sequences.stored(header.encodings[1].format),
            self.qualities.stored(header.encodings[2].format),
            self.keys.as_deref().unwrap_or(&[]),
        ]
    }
    pub fn clear(&mut self) {
        self.index.clear();
        self.index_bytes.clear();
        self.names.clear();
        self.sequences.clear();
        self.qualities.clear();
        if let Some(keys) = &mut self.keys {
            keys.clear();
        }
    }
}
