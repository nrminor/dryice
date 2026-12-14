//! Block decoding and record extraction.

use crate::{
    NameCodec, QualityCodec, SequenceCodec,
    block::header::{BlockHeader, ByteRange},
    compression::{BlockDecompression, ReadSection},
    error::DryIceError,
    fields::SelectionPlan,
    record::{Checked, QualityPresence, SeqRecordView, Unchecked},
};

use super::index::RecordIndexEntry;

#[cfg(feature = "async")]
use tokio::io::{AsyncRead, AsyncReadExt};

/// Size of a serialized [`RecordIndexEntry`] in bytes (6 × u32).
const INDEX_ENTRY_SIZE: usize = 24;

/// Prepared-state for one field of the current record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PreparedFieldState {
    #[default]
    Missing,
    Identity,
    Decoded,
}

/// Decodes records from a single parsed block.
///
/// Holds the block header, parsed index, and raw section bytes.
/// Field preparation is driven by the reader, which knows the selected
/// field set and codec types statically.
pub(crate) struct BlockDecoder {
    header: BlockHeader,
    index: Vec<RecordIndexEntry>,
    name_bytes: ReadSection,
    sequence_bytes: ReadSection,
    quality_bytes: ReadSection,
    index_buf: Vec<u8>,
    decompression: BlockDecompression,
    sections_ready: [bool; 3],
    max_block_bytes: usize,
    record_key_bytes: Option<Vec<u8>>,
    cursor: usize,
    started: bool,
    decoded_name_buf: Vec<u8>,
    decoded_sequence_buf: Vec<u8>,
    decoded_quality_buf: Vec<u8>,
    name_state: PreparedFieldState,
    sequence_state: PreparedFieldState,
    quality_state: PreparedFieldState,
    checked_current: bool,
}

fn section_len(range: Option<ByteRange>) -> Result<usize, DryIceError> {
    let len = range.map_or(0, |r| r.len);
    usize::try_from(len).map_err(|_| DryIceError::CorruptBlockLayout {
        message: "section length exceeds usize range",
    })
}

fn range_len(range: ByteRange) -> Result<usize, DryIceError> {
    usize::try_from(range.len).map_err(|_| DryIceError::CorruptBlockLayout {
        message: "section length exceeds usize range",
    })
}

impl BlockDecoder {
    /// Own reusable section buffers and one decoder context across blocks.
    pub(crate) fn new(header: BlockHeader, max_block_bytes: usize) -> Self {
        Self {
            header,
            index: Vec::new(),
            name_bytes: ReadSection::default(),
            sequence_bytes: ReadSection::default(),
            quality_bytes: ReadSection::default(),
            record_key_bytes: None,
            index_buf: Vec::new(),
            decompression: BlockDecompression::new(max_block_bytes),
            sections_ready: [false; 3],
            max_block_bytes,
            cursor: 0,
            started: false,
            decoded_name_buf: Vec::new(),
            decoded_sequence_buf: Vec::new(),
            decoded_quality_buf: Vec::new(),
            name_state: PreparedFieldState::Missing,
            sequence_state: PreparedFieldState::Missing,
            quality_state: PreparedFieldState::Missing,
            checked_current: false,
        }
    }

    fn prepare_load(&mut self, header: BlockHeader) -> Result<(), DryIceError> {
        header.validate_layout(self.max_block_bytes)?;
        self.clear_prepared_state();
        self.header = header;
        self.cursor = 0;
        self.started = false;
        self.sections_ready = [false; 3];
        self.index.clear();
        self.index_buf.resize(range_len(self.header.index)?, 0);
        let ranges = [
            self.header.names,
            Some(self.header.sequences),
            self.header.qualities,
        ];
        for (i, section) in [
            &mut self.name_bytes,
            &mut self.sequence_bytes,
            &mut self.quality_bytes,
        ]
        .into_iter()
        .enumerate()
        {
            section.clear();
            section.logical_len =
                usize::try_from(self.header.encodings[i].logical_len).map_err(|_| {
                    DryIceError::CorruptBlockLayout {
                        message: "logical section length exceeds addressable memory",
                    }
                })?;
            section.stored.resize(section_len(ranges[i])?, 0);
        }
        if let Some(range) = self.header.record_keys {
            self.record_key_bytes
                .get_or_insert_with(Vec::new)
                .resize(range_len(range)?, 0);
        } else if let Some(keys) = &mut self.record_key_bytes {
            keys.clear();
        }
        Ok(())
    }

    pub(crate) fn load<R: std::io::Read>(
        &mut self,
        header: BlockHeader,
        reader: &mut R,
    ) -> Result<(), DryIceError> {
        self.prepare_load(header)?;
        reader.read_exact(&mut self.index_buf)?;
        self.parse_index()?;
        reader.read_exact(&mut self.name_bytes.stored)?;
        reader.read_exact(&mut self.sequence_bytes.stored)?;
        reader.read_exact(&mut self.quality_bytes.stored)?;
        if let Some(keys) = &mut self.record_key_bytes {
            reader.read_exact(keys)?;
        }
        Ok(())
    }

    #[cfg(feature = "async")]
    pub(crate) async fn load_async<R: AsyncRead + Unpin>(
        &mut self,
        header: BlockHeader,
        reader: &mut R,
    ) -> Result<(), DryIceError> {
        self.prepare_load(header)?;
        reader.read_exact(&mut self.index_buf).await?;
        self.parse_index()?;
        reader.read_exact(&mut self.name_bytes.stored).await?;
        reader.read_exact(&mut self.sequence_bytes.stored).await?;
        reader.read_exact(&mut self.quality_bytes.stored).await?;
        if let Some(keys) = &mut self.record_key_bytes {
            reader.read_exact(keys).await?;
        }
        Ok(())
    }

    fn parse_index(&mut self) -> Result<(), DryIceError> {
        self.index.reserve(self.header.record_count as usize);
        for b in self.index_buf.as_chunks::<INDEX_ENTRY_SIZE>().0 {
            self.index.push(RecordIndexEntry {
                name_offset: u32::from_le_bytes(b[0..4].try_into().expect("fixed index width")),
                name_len: u32::from_le_bytes(b[4..8].try_into().expect("fixed index width")),
                sequence_offset: u32::from_le_bytes(
                    b[8..12].try_into().expect("fixed index width"),
                ),
                sequence_len: u32::from_le_bytes(b[12..16].try_into().expect("fixed index width")),
                quality_offset: u32::from_le_bytes(
                    b[16..20].try_into().expect("fixed index width"),
                ),
                quality_len: u32::from_le_bytes(b[20..24].try_into().expect("fixed index width")),
            });
        }
        let mut previous = [0_u64; 3];
        for (i, entry) in self.index.iter().enumerate() {
            let offsets = [
                entry.name_offset,
                entry.sequence_offset,
                entry.quality_offset,
            ];
            let present = [
                self.header.names.is_some(),
                true,
                self.header.qualities.is_some(),
            ];
            for field in 0..3 {
                if !present[field] {
                    continue;
                }
                let offset = u64::from(offsets[field]);
                if offset < previous[field]
                    || offset > self.header.encodings[field].logical_len
                    || (i == 0 && offset != 0)
                {
                    return Err(DryIceError::CorruptRecordIndex {
                        entry: i,
                        message: "field offsets are not contiguous, monotonic, and in bounds",
                    });
                }
                previous[field] = offset;
            }
        }
        Ok(())
    }

    fn prepare_sections<P: SelectionPlan>(&mut self) -> Result<(), DryIceError> {
        let needed = [P::NEEDS_NAME, P::NEEDS_SEQUENCE, P::NEEDS_QUALITY];
        for (i, section) in [
            &mut self.name_bytes,
            &mut self.sequence_bytes,
            &mut self.quality_bytes,
        ]
        .into_iter()
        .enumerate()
        {
            if needed[i] && !self.sections_ready[i] {
                self.decompression
                    .decode(self.header.encodings[i].format, section)?;
                self.sections_ready[i] = true;
            }
        }
        Ok(())
    }

    /// Advance to the next record in this block and prepare the fields needed by `P`.
    pub(crate) fn advance<S, Q, N, P>(&mut self) -> Result<bool, DryIceError>
    where
        S: SequenceCodec,
        Q: QualityCodec,
        N: NameCodec,
        P: SelectionPlan,
    {
        if self.started {
            self.cursor += 1;
        } else {
            self.started = true;
        }

        if self.cursor >= self.index.len() {
            self.clear_prepared_state();
            return Ok(false);
        }

        self.prepare_current_record::<S, Q, N, P>()?;
        Ok(true)
    }

    fn prepare_current_record<S, Q, N, P>(&mut self) -> Result<(), DryIceError>
    where
        S: SequenceCodec,
        Q: QualityCodec,
        N: NameCodec,
        P: SelectionPlan,
    {
        self.clear_prepared_state();
        self.prepare_sections::<P>()?;

        if P::NEEDS_NAME {
            self.prepare_name::<N>()?;
        }

        if P::NEEDS_SEQUENCE {
            self.prepare_sequence::<S>()?;
        }

        if P::NEEDS_QUALITY {
            self.prepare_quality::<Q>()?;
        }

        Ok(())
    }

    fn clear_prepared_state(&mut self) {
        self.checked_current = false;
        self.decoded_name_buf.clear();
        self.decoded_sequence_buf.clear();
        self.decoded_quality_buf.clear();
        self.name_state = PreparedFieldState::Missing;
        self.sequence_state = PreparedFieldState::Missing;
        self.quality_state = PreparedFieldState::Missing;
    }

    /// Verify codec agreement independently of which fields will be prepared.
    pub(crate) fn verify_codecs<S, Q, N>(header: &BlockHeader) -> Result<(), DryIceError>
    where
        S: SequenceCodec,
        Q: QualityCodec,
        N: NameCodec,
    {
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
        Self::verify_quality_presence::<Q>(header)?;
        if header.name_codec_tag != N::TYPE_TAG {
            return Err(DryIceError::NameCodecMismatch {
                expected: N::TYPE_TAG,
                found: header.name_codec_tag,
            });
        }
        Ok(())
    }

    pub(crate) fn verify_quality_presence<Q: QualityCodec>(
        header: &BlockHeader,
    ) -> Result<(), DryIceError> {
        if header.qualities.is_some() != Q::Retention::PRESENT {
            return Err(DryIceError::CorruptBlockLayout {
                message: "quality section does not match codec presence",
            });
        }
        Ok(())
    }

    pub(crate) fn view<Q: QualityCodec>(&self) -> SeqRecordView<'_, Q::Retention, Unchecked> {
        let name = self.current_name();
        let sequence = self.current_sequence();
        // Even absence must have been prepared; next_key does not prepare a row.
        let quality = self.current_quality();
        SeqRecordView::from_decoded(name, sequence, Q::Retention::PRESENT.then_some(quality))
            .expect("verified quality presence")
            .with_decoded_evidence(self.checked_current)
    }

    pub(crate) fn checked_view<Q: QualityCodec>(
        &mut self,
    ) -> Result<SeqRecordView<'_, Q::Retention, Checked>, DryIceError> {
        if !self.checked_current {
            self.view::<Q>().ensure_validated()?;
            self.checked_current = true;
        }
        self.view::<Q>().ensure_validated()
    }

    fn current_entry(&self) -> &RecordIndexEntry {
        &self.index[self.cursor]
    }

    fn next_entry(&self) -> Option<&RecordIndexEntry> {
        self.index.get(self.cursor + 1)
    }

    fn encoded_name_len(&self, entry: &RecordIndexEntry) -> Result<usize, DryIceError> {
        let start = usize::try_from(entry.name_offset).expect("u32 fits in usize");
        let end = if let Some(next) = self.next_entry() {
            usize::try_from(next.name_offset).expect("u32 fits in usize")
        } else if self.header.names.is_some() {
            self.name_bytes.logical_len
        } else {
            start
        };

        end.checked_sub(start)
            .ok_or(DryIceError::CorruptRecordIndex {
                entry: self.cursor,
                message: "name offsets are not monotonic",
            })
    }

    fn encoded_sequence_len(&self, entry: &RecordIndexEntry) -> Result<usize, DryIceError> {
        let start = usize::try_from(entry.sequence_offset).expect("u32 fits in usize");
        let end = if let Some(next) = self.next_entry() {
            usize::try_from(next.sequence_offset).expect("u32 fits in usize")
        } else {
            self.sequence_bytes.logical_len
        };

        end.checked_sub(start)
            .ok_or(DryIceError::CorruptRecordIndex {
                entry: self.cursor,
                message: "sequence offsets are not monotonic",
            })
    }

    fn encoded_quality_len(&self, entry: &RecordIndexEntry) -> Result<usize, DryIceError> {
        let start = usize::try_from(entry.quality_offset).expect("u32 fits in usize");
        let end = if let Some(next) = self.next_entry() {
            usize::try_from(next.quality_offset).expect("u32 fits in usize")
        } else if self.header.qualities.is_some() {
            self.quality_bytes.logical_len
        } else {
            start
        };

        end.checked_sub(start)
            .ok_or(DryIceError::CorruptRecordIndex {
                entry: self.cursor,
                message: "quality offsets are not monotonic",
            })
    }

    fn original_name_len(&self, entry: &RecordIndexEntry) -> Result<usize, DryIceError> {
        usize::try_from(entry.name_len).map_err(|_| DryIceError::CorruptRecordIndex {
            entry: self.cursor,
            message: "original name length exceeds usize range",
        })
    }

    fn original_sequence_len(&self, entry: &RecordIndexEntry) -> Result<usize, DryIceError> {
        usize::try_from(entry.sequence_len).map_err(|_| DryIceError::CorruptRecordIndex {
            entry: self.cursor,
            message: "original sequence length exceeds usize range",
        })
    }

    fn original_quality_len(&self, entry: &RecordIndexEntry) -> Result<usize, DryIceError> {
        usize::try_from(entry.quality_len).map_err(|_| DryIceError::CorruptRecordIndex {
            entry: self.cursor,
            message: "original quality length exceeds usize range",
        })
    }

    fn encoded_name_bytes(&self, entry: &RecordIndexEntry) -> Result<&[u8], DryIceError> {
        let names = self.name_bytes.bytes(self.header.encodings[0].format);
        let start = usize::try_from(entry.name_offset).expect("u32 fits in usize");
        let len = self.encoded_name_len(entry)?;
        names
            .get(start..start + len)
            .ok_or(DryIceError::CorruptRecordIndex {
                entry: self.cursor,
                message: "name bytes out of range",
            })
    }

    fn encoded_sequence_bytes(&self, entry: &RecordIndexEntry) -> Result<&[u8], DryIceError> {
        let start = usize::try_from(entry.sequence_offset).expect("u32 fits in usize");
        let len = self.encoded_sequence_len(entry)?;
        self.sequence_bytes
            .bytes(self.header.encodings[1].format)
            .get(start..start + len)
            .ok_or(DryIceError::CorruptRecordIndex {
                entry: self.cursor,
                message: "sequence bytes out of range",
            })
    }

    fn encoded_quality_bytes(&self, entry: &RecordIndexEntry) -> Result<&[u8], DryIceError> {
        let qualities = self.quality_bytes.bytes(self.header.encodings[2].format);
        let start = usize::try_from(entry.quality_offset).expect("u32 fits in usize");
        let len = self.encoded_quality_len(entry)?;
        qualities
            .get(start..start + len)
            .ok_or(DryIceError::CorruptRecordIndex {
                entry: self.cursor,
                message: "quality bytes out of range",
            })
    }

    fn prepare_name<N>(&mut self) -> Result<(), DryIceError>
    where
        N: NameCodec,
    {
        if self.header.names.is_none() {
            self.name_state = PreparedFieldState::Decoded;
            return Ok(());
        }

        if N::IS_IDENTITY {
            let entry = self.current_entry();
            if self.encoded_name_bytes(entry)?.len() != self.original_name_len(entry)? {
                return Err(DryIceError::CorruptRecordIndex {
                    entry: self.cursor,
                    message: "identity name length does not match index",
                });
            }
            self.name_state = PreparedFieldState::Identity;
            return Ok(());
        }

        let entry = *self.current_entry();
        let start = usize::try_from(entry.name_offset).expect("u32 fits in usize");
        let original_len = self.original_name_len(&entry)?;
        let end = start + self.encoded_name_len(&entry)?;
        let names = self.name_bytes.bytes(self.header.encodings[0].format);
        let encoded = names
            .get(start..end)
            .ok_or(DryIceError::CorruptRecordIndex {
                entry: self.cursor,
                message: "name bytes out of range",
            })?;
        let output = &mut self.decoded_name_buf;
        output.clear();
        N::decode_to_bytes_into(encoded, original_len, output)?;
        self.name_state = PreparedFieldState::Decoded;
        Ok(())
    }

    fn prepare_sequence<S>(&mut self) -> Result<(), DryIceError>
    where
        S: SequenceCodec,
    {
        if S::IS_IDENTITY {
            let entry = self.current_entry();
            if self.encoded_sequence_bytes(entry)?.len() != self.original_sequence_len(entry)? {
                return Err(DryIceError::CorruptRecordIndex {
                    entry: self.cursor,
                    message: "identity sequence length does not match index",
                });
            }
            self.sequence_state = PreparedFieldState::Identity;
            return Ok(());
        }

        let entry = *self.current_entry();
        let start = usize::try_from(entry.sequence_offset).expect("u32 fits in usize");
        let encoded_len = self.encoded_sequence_len(&entry)?;
        let original_len = self.original_sequence_len(&entry)?;
        let end = start + encoded_len;
        let encoded = self
            .sequence_bytes
            .bytes(self.header.encodings[1].format)
            .get(start..end)
            .ok_or(DryIceError::CorruptRecordIndex {
                entry: self.cursor,
                message: "sequence bytes out of range",
            })?;

        let output = &mut self.decoded_sequence_buf;
        output.clear();
        S::decode_into(encoded, original_len, output)?;
        self.sequence_state = PreparedFieldState::Decoded;
        Ok(())
    }

    fn prepare_quality<Q>(&mut self) -> Result<(), DryIceError>
    where
        Q: QualityCodec,
    {
        if self.header.qualities.is_none() {
            self.quality_state = PreparedFieldState::Decoded;
            return Ok(());
        }

        if Q::IS_IDENTITY {
            let entry = self.current_entry();
            if self.encoded_quality_bytes(entry)?.len() != self.original_quality_len(entry)? {
                return Err(DryIceError::CorruptRecordIndex {
                    entry: self.cursor,
                    message: "identity quality length does not match index",
                });
            }
            self.quality_state = PreparedFieldState::Identity;
            return Ok(());
        }

        let entry = *self.current_entry();
        let start = usize::try_from(entry.quality_offset).expect("u32 fits in usize");
        let encoded_len = self.encoded_quality_len(&entry)?;
        let original_len = self.original_quality_len(&entry)?;
        let end = start + encoded_len;
        let qualities = self.quality_bytes.bytes(self.header.encodings[2].format);
        let encoded = qualities
            .get(start..end)
            .ok_or(DryIceError::CorruptRecordIndex {
                entry: self.cursor,
                message: "quality bytes out of range",
            })?;

        let output = &mut self.decoded_quality_buf;
        output.clear();
        Q::decode_into(encoded, original_len, output)?;
        self.quality_state = PreparedFieldState::Decoded;
        Ok(())
    }

    /// The current record's prepared name bytes.
    pub fn current_name(&self) -> &[u8] {
        match self.name_state {
            PreparedFieldState::Missing => {
                panic!("name() called for a record whose name was not prepared")
            },
            PreparedFieldState::Identity => {
                if self.header.names.is_some() {
                    self.encoded_name_bytes(self.current_entry())
                        .expect("valid identity name slice")
                } else {
                    &[]
                }
            },
            PreparedFieldState::Decoded => &self.decoded_name_buf,
        }
    }

    /// The current record's prepared sequence bytes.
    pub fn current_sequence(&self) -> &[u8] {
        match self.sequence_state {
            PreparedFieldState::Missing => {
                panic!("sequence() called for a record whose sequence was not prepared")
            },
            PreparedFieldState::Identity => self
                .encoded_sequence_bytes(self.current_entry())
                .expect("valid identity sequence slice"),
            PreparedFieldState::Decoded => &self.decoded_sequence_buf,
        }
    }

    /// The current record's prepared quality bytes.
    pub fn current_quality(&self) -> &[u8] {
        match self.quality_state {
            PreparedFieldState::Missing => {
                panic!("quality() called for a record whose quality was not prepared")
            },
            PreparedFieldState::Identity => {
                if self.header.qualities.is_some() {
                    self.encoded_quality_bytes(self.current_entry())
                        .expect("valid identity quality slice")
                } else {
                    &[]
                }
            },
            PreparedFieldState::Decoded => &self.decoded_quality_buf,
        }
    }

    /// Verify that the block's record-key metadata matches the configured key type.
    pub fn verify_record_key<K: crate::key::RecordKey>(&self) -> Result<(), DryIceError> {
        if self.header.record_keys.is_none() {
            return Err(DryIceError::MissingRecordKeySection);
        }
        if self.header.record_key_width != K::WIDTH || self.header.record_key_tag != K::TYPE_TAG {
            return Err(DryIceError::RecordKeyTypeMismatch);
        }
        Ok(())
    }

    /// The current record's encoded key bytes.
    pub fn current_record_key_bytes(&self) -> Result<&[u8], DryIceError> {
        let key_bytes = self
            .record_key_bytes
            .as_ref()
            .ok_or(DryIceError::MissingRecordKeySection)?;
        let width = usize::from(self.header.record_key_width);
        let start = self.cursor * width;
        let end = start + width;
        key_bytes
            .get(start..end)
            .ok_or(DryIceError::CorruptRecordIndex {
                entry: self.cursor,
                message: "record-key bytes out of range",
            })
    }
}
