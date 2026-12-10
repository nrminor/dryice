//! Node.js/TypeScript bindings for the `dryice` high-throughput genomic record container.

use std::{
    fs::File,
    io::{Cursor, Read, Seek, SeekFrom, Write},
};

use napi::bindgen_prelude::*;
use napi_derive::napi;

use dryice::{
    BinnedQualityCodec, Compression, DefaultMinimizer64, DefaultPrefixKmer64, OmittedNameCodec,
    OmittedQualityCodec, OmittedSequenceCodec, RawAsciiCodec, RawNameCodec, RawQualityCodec,
    SelectedDryIceReader as RustSelectedReader, SplitNameCodec, TwoBitExactCodec,
    TwoBitLossyNCodec,
    fields::{Key as SelectKey, Name as SelectName, Quality as SelectQuality},
    fields::{Sequence as SelectSequence, SequenceKey as SelectSequenceKey},
};
use dryice::{
    Bytes8Key, DryIceError, DryIceReader as RustReader, DryIceWriter as RustWriter, NoRecordKey,
    QualityPresence, SeqRecordView, TempDryIceFile, ValidationState,
};

fn to_napi_err(e: DryIceError) -> napi::Error {
    napi::Error::from_reason(e.to_string())
}

type BufferReader = Cursor<Vec<u8>>;

macro_rules! dispatch_all_writers {
    ($self:expr, $method:ident ( $($arg:expr),* )) => {
        match $self {
            WriterInner::RawNoQuality(w) => w.$method($($arg),*).map_err(to_napi_err),
            WriterInner::RawNoQualityB8(w) => w.$method($($arg),*).map_err(to_napi_err),
            WriterInner::RawRawRaw(w) => w.$method($($arg),*).map_err(to_napi_err),
            WriterInner::TwoBitRawRaw(w) => w.$method($($arg),*).map_err(to_napi_err),
            WriterInner::TwoBitBinnedSplit(w) => w.$method($($arg),*).map_err(to_napi_err),
            WriterInner::LossyBinnedSplit(w) => w.$method($($arg),*).map_err(to_napi_err),
            WriterInner::RawRawRawB8(w) => w.$method($($arg),*).map_err(to_napi_err),
            WriterInner::RawOmitOmitB8(w) => w.$method($($arg),*).map_err(to_napi_err),
            WriterInner::RawSeqOnlyB8(w) => w.$method($($arg),*).map_err(to_napi_err),
            WriterInner::RawNameOnlyB8(w) => w.$method($($arg),*).map_err(to_napi_err),
            WriterInner::TwoBitBinnedSplitB8(w) => w.$method($($arg),*).map_err(to_napi_err),
        }
    };
}

macro_rules! dispatch_all_readers {
    ($self:expr, $method:ident ( $($arg:expr),* )) => {
        match $self {
            ReaderInner::RawNoQuality(r) => r.$method($($arg),*),
            ReaderInner::RawNoQualityB8(r) => r.$method($($arg),*),
            ReaderInner::RawRawRaw(r) => r.$method($($arg),*),
            ReaderInner::TwoBitRawRaw(r) => r.$method($($arg),*),
            ReaderInner::TwoBitBinnedSplit(r) => r.$method($($arg),*),
            ReaderInner::LossyBinnedSplit(r) => r.$method($($arg),*),
            ReaderInner::RawRawRawB8(r) => r.$method($($arg),*),
            ReaderInner::RawOmitOmitB8(r) => r.$method($($arg),*),
            ReaderInner::RawSeqOnlyB8(r) => r.$method($($arg),*),
            ReaderInner::RawNameOnlyB8(r) => r.$method($($arg),*),
            ReaderInner::TwoBitBinnedSplitB8(r) => r.$method($($arg),*),
        }
    };
}

enum WriterInner<W> {
    RawNoQuality(RustWriter<W, RawAsciiCodec, OmittedQualityCodec, RawNameCodec, NoRecordKey>),
    RawNoQualityB8(RustWriter<W, RawAsciiCodec, OmittedQualityCodec, RawNameCodec, Bytes8Key>),
    RawRawRaw(RustWriter<W, RawAsciiCodec, RawQualityCodec, RawNameCodec, NoRecordKey>),
    TwoBitRawRaw(RustWriter<W, TwoBitExactCodec, RawQualityCodec, RawNameCodec, NoRecordKey>),
    TwoBitBinnedSplit(
        RustWriter<W, TwoBitExactCodec, BinnedQualityCodec, SplitNameCodec, NoRecordKey>,
    ),
    LossyBinnedSplit(
        RustWriter<W, TwoBitLossyNCodec, BinnedQualityCodec, SplitNameCodec, NoRecordKey>,
    ),
    RawRawRawB8(RustWriter<W, RawAsciiCodec, RawQualityCodec, RawNameCodec, Bytes8Key>),
    RawOmitOmitB8(
        RustWriter<W, OmittedSequenceCodec, OmittedQualityCodec, OmittedNameCodec, Bytes8Key>,
    ),
    RawSeqOnlyB8(RustWriter<W, RawAsciiCodec, OmittedQualityCodec, OmittedNameCodec, Bytes8Key>),
    RawNameOnlyB8(
        RustWriter<W, OmittedSequenceCodec, OmittedQualityCodec, RawNameCodec, Bytes8Key>,
    ),
    TwoBitBinnedSplitB8(
        RustWriter<W, TwoBitExactCodec, BinnedQualityCodec, SplitNameCodec, Bytes8Key>,
    ),
}

impl<W: Write> WriterInner<W> {
    fn write_record<'a, P: QualityPresence, V: ValidationState>(
        &mut self,
        record: SeqRecordView<'a, P, V>,
    ) -> Result<()> {
        match self {
            Self::RawNoQuality(w) => w.write_record(record).map_err(to_napi_err),
            Self::RawRawRaw(w) => w.write_record(record).map_err(to_napi_err),
            Self::TwoBitRawRaw(w) => w.write_record(record).map_err(to_napi_err),
            Self::TwoBitBinnedSplit(w) => w.write_record(record).map_err(to_napi_err),
            Self::LossyBinnedSplit(w) => w.write_record(record).map_err(to_napi_err),
            Self::RawNoQualityB8(_)
            | Self::RawRawRawB8(_)
            | Self::RawOmitOmitB8(_)
            | Self::RawSeqOnlyB8(_)
            | Self::RawNameOnlyB8(_)
            | Self::TwoBitBinnedSplitB8(_) => Err(napi::Error::from_reason(
                "use writeRecordWithKey for keyed writers",
            )),
        }
    }

    fn write_record_with_key<'a, P: QualityPresence, V: ValidationState>(
        &mut self,
        record: SeqRecordView<'a, P, V>,
        key: &[u8],
    ) -> Result<()> {
        match self {
            Self::RawNoQualityB8(w) => {
                let k = Bytes8Key(
                    key.try_into()
                        .map_err(|_| napi::Error::from_reason("key must be exactly 8 bytes"))?,
                );
                w.write_record_with_key(record, &k).map_err(to_napi_err)
            },
            Self::RawRawRawB8(w) => {
                let k = Bytes8Key(
                    key.try_into()
                        .map_err(|_| napi::Error::from_reason("key must be exactly 8 bytes"))?,
                );
                w.write_record_with_key(record, &k).map_err(to_napi_err)
            },
            Self::RawOmitOmitB8(w) => {
                let k = Bytes8Key(
                    key.try_into()
                        .map_err(|_| napi::Error::from_reason("key must be exactly 8 bytes"))?,
                );
                w.write_record_with_key(record, &k).map_err(to_napi_err)
            },
            Self::RawSeqOnlyB8(w) => {
                let k = Bytes8Key(
                    key.try_into()
                        .map_err(|_| napi::Error::from_reason("key must be exactly 8 bytes"))?,
                );
                w.write_record_with_key(record, &k).map_err(to_napi_err)
            },
            Self::RawNameOnlyB8(w) => {
                let k = Bytes8Key(
                    key.try_into()
                        .map_err(|_| napi::Error::from_reason("key must be exactly 8 bytes"))?,
                );
                w.write_record_with_key(record, &k).map_err(to_napi_err)
            },
            Self::TwoBitBinnedSplitB8(w) => {
                let k = Bytes8Key(
                    key.try_into()
                        .map_err(|_| napi::Error::from_reason("key must be exactly 8 bytes"))?,
                );
                w.write_record_with_key(record, &k).map_err(to_napi_err)
            },
            _ => Err(napi::Error::from_reason(
                "writeRecordWithKey requires a keyed writer",
            )),
        }
    }

    fn finish(self) -> Result<W> {
        dispatch_all_writers!(self, finish())
    }
}

enum ReaderInner<R> {
    RawNoQuality(RustReader<R, RawAsciiCodec, OmittedQualityCodec, RawNameCodec, NoRecordKey>),
    RawNoQualityB8(RustReader<R, RawAsciiCodec, OmittedQualityCodec, RawNameCodec, Bytes8Key>),
    RawRawRaw(RustReader<R, RawAsciiCodec, RawQualityCodec, RawNameCodec, NoRecordKey>),
    TwoBitRawRaw(RustReader<R, TwoBitExactCodec, RawQualityCodec, RawNameCodec, NoRecordKey>),
    TwoBitBinnedSplit(
        RustReader<R, TwoBitExactCodec, BinnedQualityCodec, SplitNameCodec, NoRecordKey>,
    ),
    LossyBinnedSplit(
        RustReader<R, TwoBitLossyNCodec, BinnedQualityCodec, SplitNameCodec, NoRecordKey>,
    ),
    RawRawRawB8(RustReader<R, RawAsciiCodec, RawQualityCodec, RawNameCodec, Bytes8Key>),
    RawOmitOmitB8(
        RustReader<R, OmittedSequenceCodec, OmittedQualityCodec, OmittedNameCodec, Bytes8Key>,
    ),
    RawSeqOnlyB8(RustReader<R, RawAsciiCodec, OmittedQualityCodec, OmittedNameCodec, Bytes8Key>),
    RawNameOnlyB8(
        RustReader<R, OmittedSequenceCodec, OmittedQualityCodec, RawNameCodec, Bytes8Key>,
    ),
    TwoBitBinnedSplitB8(
        RustReader<R, TwoBitExactCodec, BinnedQualityCodec, SplitNameCodec, Bytes8Key>,
    ),
}

impl<R: Read> ReaderInner<R> {
    fn next_record(&mut self) -> Result<bool> {
        dispatch_all_readers!(self, next_record()).map_err(to_napi_err)
    }

    fn validate_current(&mut self) -> Result<()> {
        match self {
            Self::RawNoQuality(r) => r.checked_view().map(|_| ()).map_err(to_napi_err),
            Self::RawNoQualityB8(r) => r.checked_view().map(|_| ()).map_err(to_napi_err),
            Self::RawRawRaw(r) => r.checked_view().map(|_| ()).map_err(to_napi_err),
            Self::TwoBitRawRaw(r) => r.checked_view().map(|_| ()).map_err(to_napi_err),
            Self::TwoBitBinnedSplit(r) => r.checked_view().map(|_| ()).map_err(to_napi_err),
            Self::LossyBinnedSplit(r) => r.checked_view().map(|_| ()).map_err(to_napi_err),
            Self::RawRawRawB8(r) => r.checked_view().map(|_| ()).map_err(to_napi_err),
            Self::RawOmitOmitB8(r) => r.checked_view().map(|_| ()).map_err(to_napi_err),
            Self::RawSeqOnlyB8(r) => r.checked_view().map(|_| ()).map_err(to_napi_err),
            Self::RawNameOnlyB8(r) => r.checked_view().map(|_| ()).map_err(to_napi_err),
            Self::TwoBitBinnedSplitB8(r) => r.checked_view().map(|_| ()).map_err(to_napi_err),
        }
    }

    fn name(&self) -> &[u8] {
        dispatch_all_readers!(self, name())
    }

    fn sequence(&self) -> &[u8] {
        dispatch_all_readers!(self, sequence())
    }

    fn quality(&self) -> Option<&[u8]> {
        match self {
            Self::RawRawRaw(r) => Some(r.quality()),
            Self::TwoBitRawRaw(r) => Some(r.quality()),
            Self::TwoBitBinnedSplit(r) => Some(r.quality()),
            Self::LossyBinnedSplit(r) => Some(r.quality()),
            Self::RawRawRawB8(r) => Some(r.quality()),
            Self::TwoBitBinnedSplitB8(r) => Some(r.quality()),
            _ => None,
        }
    }

    fn record_key(&self) -> Result<Option<Vec<u8>>> {
        match self {
            Self::RawNoQualityB8(r) => {
                let k = r.record_key().map_err(to_napi_err)?;
                Ok(Some(k.0.to_vec()))
            },
            Self::RawRawRawB8(r) => {
                let k = r.record_key().map_err(to_napi_err)?;
                Ok(Some(k.0.to_vec()))
            },
            Self::RawOmitOmitB8(r) => {
                let k = r.record_key().map_err(to_napi_err)?;
                Ok(Some(k.0.to_vec()))
            },
            Self::RawSeqOnlyB8(r) => {
                let k = r.record_key().map_err(to_napi_err)?;
                Ok(Some(k.0.to_vec()))
            },
            Self::RawNameOnlyB8(r) => {
                let k = r.record_key().map_err(to_napi_err)?;
                Ok(Some(k.0.to_vec()))
            },
            Self::TwoBitBinnedSplitB8(r) => {
                let k = r.record_key().map_err(to_napi_err)?;
                Ok(Some(k.0.to_vec()))
            },
            _ => Ok(None),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Projection {
    All,
    Name,
    Sequence,
    Quality,
    Key,
    SequenceKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SequenceCodecKind {
    Raw,
    Omitted,
    TwoBitExact,
    TwoBitLossyN,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QualityCodecKind {
    Raw,
    Omitted,
    Binned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NameCodecKind {
    Raw,
    Omitted,
    Split,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyKind {
    None,
    Bytes8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CodecProfile {
    Raw,
    RawNoQuality,
    RawNoQualityBytes8,
    TwoBitExactRaw,
    TwoBitExactBinnedSplit,
    TwoBitLossyBinnedSplit,
    RawBytes8,
    RawOmitOmitBytes8,
    RawSeqOnlyBytes8,
    RawNameOnlyBytes8,
    TwoBitExactBinnedSplitBytes8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReaderRequest {
    profile: CodecProfile,
    projection: Projection,
}

fn parse_sequence_codec(value: &str) -> Result<SequenceCodecKind> {
    match value {
        "raw" => Ok(SequenceCodecKind::Raw),
        "omitted" => Ok(SequenceCodecKind::Omitted),
        "two_bit_exact" => Ok(SequenceCodecKind::TwoBitExact),
        "two_bit_lossy_n" => Ok(SequenceCodecKind::TwoBitLossyN),
        _ => Err(napi::Error::from_reason(format!(
            "unknown sequence codec: {value}",
        ))),
    }
}

fn parse_quality_codec(value: &str) -> Result<QualityCodecKind> {
    match value {
        "raw" => Ok(QualityCodecKind::Raw),
        "omitted" => Ok(QualityCodecKind::Omitted),
        "binned" => Ok(QualityCodecKind::Binned),
        _ => Err(napi::Error::from_reason(format!(
            "unknown quality codec: {value}",
        ))),
    }
}

fn parse_name_codec(value: &str) -> Result<NameCodecKind> {
    match value {
        "raw" => Ok(NameCodecKind::Raw),
        "omitted" => Ok(NameCodecKind::Omitted),
        "split" => Ok(NameCodecKind::Split),
        _ => Err(napi::Error::from_reason(format!(
            "unknown name codec: {value}",
        ))),
    }
}

fn parse_key_kind(value: &str) -> Result<KeyKind> {
    match value {
        "none" => Ok(KeyKind::None),
        "bytes8" => Ok(KeyKind::Bytes8),
        _ => Err(napi::Error::from_reason(format!(
            "unknown key kind: {value}",
        ))),
    }
}

fn normalize_profile(
    sequence: SequenceCodecKind,
    quality: QualityCodecKind,
    name: NameCodecKind,
    key: KeyKind,
) -> Result<CodecProfile> {
    match (sequence, quality, name, key) {
        (SequenceCodecKind::Raw, QualityCodecKind::Omitted, NameCodecKind::Raw, KeyKind::None) => {
            Ok(CodecProfile::RawNoQuality)
        },
        (
            SequenceCodecKind::Raw,
            QualityCodecKind::Omitted,
            NameCodecKind::Raw,
            KeyKind::Bytes8,
        ) => Ok(CodecProfile::RawNoQualityBytes8),
        (SequenceCodecKind::Raw, QualityCodecKind::Raw, NameCodecKind::Raw, KeyKind::None) => {
            Ok(CodecProfile::Raw)
        },
        (
            SequenceCodecKind::TwoBitExact,
            QualityCodecKind::Raw,
            NameCodecKind::Raw,
            KeyKind::None,
        ) => Ok(CodecProfile::TwoBitExactRaw),
        (
            SequenceCodecKind::TwoBitExact,
            QualityCodecKind::Binned,
            NameCodecKind::Split,
            KeyKind::None,
        ) => Ok(CodecProfile::TwoBitExactBinnedSplit),
        (
            SequenceCodecKind::TwoBitLossyN,
            QualityCodecKind::Binned,
            NameCodecKind::Split,
            KeyKind::None,
        ) => Ok(CodecProfile::TwoBitLossyBinnedSplit),
        (SequenceCodecKind::Raw, QualityCodecKind::Raw, NameCodecKind::Raw, KeyKind::Bytes8) => {
            Ok(CodecProfile::RawBytes8)
        },
        (
            SequenceCodecKind::Omitted,
            QualityCodecKind::Omitted,
            NameCodecKind::Omitted,
            KeyKind::Bytes8,
        ) => Ok(CodecProfile::RawOmitOmitBytes8),
        (
            SequenceCodecKind::Raw,
            QualityCodecKind::Omitted,
            NameCodecKind::Omitted,
            KeyKind::Bytes8,
        ) => Ok(CodecProfile::RawSeqOnlyBytes8),
        (
            SequenceCodecKind::Omitted,
            QualityCodecKind::Omitted,
            NameCodecKind::Raw,
            KeyKind::Bytes8,
        ) => Ok(CodecProfile::RawNameOnlyBytes8),
        (
            SequenceCodecKind::TwoBitExact,
            QualityCodecKind::Binned,
            NameCodecKind::Split,
            KeyKind::Bytes8,
        ) => Ok(CodecProfile::TwoBitExactBinnedSplitBytes8),
        _ => Err(napi::Error::from_reason(
            "unsupported codec combination for the Node wrapper",
        )),
    }
}

impl ReaderRequest {
    fn from_builder(
        sequence_codec: &str,
        quality_codec: &str,
        name_codec: &str,
        record_key: &str,
        selected_fields: &[String],
    ) -> Result<Self> {
        let sequence = parse_sequence_codec(sequence_codec)?;
        let quality = parse_quality_codec(quality_codec)?;
        let name = parse_name_codec(name_codec)?;
        let key = parse_key_kind(record_key)?;
        let projection = parse_projection(selected_fields, key)?;
        let profile = normalize_profile(sequence, quality, name, key)?;
        Ok(Self {
            profile,
            projection,
        })
    }
}

enum SelectedReaderInner<R> {
    RawNoQualityName(
        RustSelectedReader<
            R,
            RawAsciiCodec,
            OmittedQualityCodec,
            RawNameCodec,
            NoRecordKey,
            SelectName,
        >,
    ),
    RawNoQualitySequence(
        RustSelectedReader<
            R,
            RawAsciiCodec,
            OmittedQualityCodec,
            RawNameCodec,
            NoRecordKey,
            SelectSequence,
        >,
    ),
    RawNoQualityB8Key(
        RustSelectedReader<
            R,
            RawAsciiCodec,
            OmittedQualityCodec,
            RawNameCodec,
            Bytes8Key,
            SelectKey,
        >,
    ),
    RawNoQualityB8SequenceKey(
        RustSelectedReader<
            R,
            RawAsciiCodec,
            OmittedQualityCodec,
            RawNameCodec,
            Bytes8Key,
            SelectSequenceKey,
        >,
    ),
    RawRawRawName(
        RustSelectedReader<
            R,
            RawAsciiCodec,
            RawQualityCodec,
            RawNameCodec,
            NoRecordKey,
            SelectName,
        >,
    ),
    RawRawRawSequence(
        RustSelectedReader<
            R,
            RawAsciiCodec,
            RawQualityCodec,
            RawNameCodec,
            NoRecordKey,
            SelectSequence,
        >,
    ),
    RawRawRawQuality(
        RustSelectedReader<
            R,
            RawAsciiCodec,
            RawQualityCodec,
            RawNameCodec,
            NoRecordKey,
            SelectQuality,
        >,
    ),
    TwoBitRawRawName(
        RustSelectedReader<
            R,
            TwoBitExactCodec,
            RawQualityCodec,
            RawNameCodec,
            NoRecordKey,
            SelectName,
        >,
    ),
    TwoBitRawRawSequence(
        RustSelectedReader<
            R,
            TwoBitExactCodec,
            RawQualityCodec,
            RawNameCodec,
            NoRecordKey,
            SelectSequence,
        >,
    ),
    TwoBitRawRawQuality(
        RustSelectedReader<
            R,
            TwoBitExactCodec,
            RawQualityCodec,
            RawNameCodec,
            NoRecordKey,
            SelectQuality,
        >,
    ),
    TwoBitBinnedSplitName(
        RustSelectedReader<
            R,
            TwoBitExactCodec,
            BinnedQualityCodec,
            SplitNameCodec,
            NoRecordKey,
            SelectName,
        >,
    ),
    TwoBitBinnedSplitSequence(
        RustSelectedReader<
            R,
            TwoBitExactCodec,
            BinnedQualityCodec,
            SplitNameCodec,
            NoRecordKey,
            SelectSequence,
        >,
    ),
    TwoBitBinnedSplitQuality(
        RustSelectedReader<
            R,
            TwoBitExactCodec,
            BinnedQualityCodec,
            SplitNameCodec,
            NoRecordKey,
            SelectQuality,
        >,
    ),
    LossyBinnedSplitName(
        RustSelectedReader<
            R,
            TwoBitLossyNCodec,
            BinnedQualityCodec,
            SplitNameCodec,
            NoRecordKey,
            SelectName,
        >,
    ),
    LossyBinnedSplitSequence(
        RustSelectedReader<
            R,
            TwoBitLossyNCodec,
            BinnedQualityCodec,
            SplitNameCodec,
            NoRecordKey,
            SelectSequence,
        >,
    ),
    LossyBinnedSplitQuality(
        RustSelectedReader<
            R,
            TwoBitLossyNCodec,
            BinnedQualityCodec,
            SplitNameCodec,
            NoRecordKey,
            SelectQuality,
        >,
    ),
    RawRawRawB8Key(
        RustSelectedReader<R, RawAsciiCodec, RawQualityCodec, RawNameCodec, Bytes8Key, SelectKey>,
    ),
    RawRawRawB8SequenceKey(
        RustSelectedReader<
            R,
            RawAsciiCodec,
            RawQualityCodec,
            RawNameCodec,
            Bytes8Key,
            SelectSequenceKey,
        >,
    ),
    TwoBitBinnedSplitB8Key(
        RustSelectedReader<
            R,
            TwoBitExactCodec,
            BinnedQualityCodec,
            SplitNameCodec,
            Bytes8Key,
            SelectKey,
        >,
    ),
    TwoBitBinnedSplitB8SequenceKey(
        RustSelectedReader<
            R,
            TwoBitExactCodec,
            BinnedQualityCodec,
            SplitNameCodec,
            Bytes8Key,
            SelectSequenceKey,
        >,
    ),
}

enum ReaderKind {
    Buffer(ReaderKindInner<BufferReader>),
    File(ReaderKindInner<File>),
}

enum ReaderKindInner<R> {
    Full(ReaderInner<R>),
    Selected(SelectedReaderInner<R>),
}

#[napi(object)]
pub struct Record {
    pub name: Option<Buffer>,
    pub sequence: Option<Buffer>,
    pub quality: Option<Buffer>,
    pub key: Option<Buffer>,
}

impl Record {
    fn full(name: &[u8], sequence: &[u8], quality: Option<&[u8]>, key: Option<Vec<u8>>) -> Self {
        Self {
            name: Some(Buffer::from(name)),
            sequence: Some(Buffer::from(sequence)),
            quality: quality.map(Buffer::from),
            key: key.map(Buffer::from),
        }
    }

    fn name_only(name: &[u8]) -> Self {
        Self {
            name: Some(Buffer::from(name)),
            sequence: None,
            quality: None,
            key: None,
        }
    }

    fn sequence_only(sequence: &[u8]) -> Self {
        Self {
            name: None,
            sequence: Some(Buffer::from(sequence)),
            quality: None,
            key: None,
        }
    }

    fn quality_only(quality: &[u8]) -> Self {
        Self {
            name: None,
            sequence: None,
            quality: Some(Buffer::from(quality)),
            key: None,
        }
    }

    fn key_only(key: Vec<u8>) -> Self {
        Self {
            name: None,
            sequence: None,
            quality: None,
            key: Some(Buffer::from(key)),
        }
    }

    fn sequence_and_key(sequence: &[u8], key: Vec<u8>) -> Self {
        Self {
            name: None,
            sequence: Some(Buffer::from(sequence)),
            quality: None,
            key: Some(Buffer::from(key)),
        }
    }
}

macro_rules! dispatch_selected_readers {
    ($self:expr, { $( $variant:ident => $handler:ident ),* $(,)? }) => {
        match $self {
            $( Self::$variant(reader) => $handler(reader), )*
        }
    };
}

fn next_name_record<R, S, Q, N, K>(
    reader: &mut RustSelectedReader<R, S, Q, N, K, SelectName>,
) -> Result<Option<Record>>
where
    R: Read,
    S: dryice::SequenceCodec,
    Q: dryice::QualityCodec,
    N: dryice::NameCodec,
{
    Ok(reader
        .next_record()
        .map_err(to_napi_err)?
        .map(|record| Record::name_only(record.name())))
}

fn next_sequence_record<R, S, Q, N, K>(
    reader: &mut RustSelectedReader<R, S, Q, N, K, SelectSequence>,
) -> Result<Option<Record>>
where
    R: Read,
    S: dryice::SequenceCodec,
    Q: dryice::QualityCodec,
    N: dryice::NameCodec,
{
    Ok(reader
        .next_record()
        .map_err(to_napi_err)?
        .map(|record| Record::sequence_only(record.sequence())))
}

fn next_quality_record<R, S, Q, N, K>(
    reader: &mut RustSelectedReader<R, S, Q, N, K, SelectQuality>,
) -> Result<Option<Record>>
where
    R: Read,
    S: dryice::SequenceCodec,
    Q: dryice::QualityCodec<Retention = dryice::WithQuality>,
    N: dryice::NameCodec,
{
    Ok(reader
        .next_record()
        .map_err(to_napi_err)?
        .map(|record| Record::quality_only(record.quality())))
}

fn next_key_record<R, S, Q, N>(
    reader: &mut RustSelectedReader<R, S, Q, N, Bytes8Key, SelectKey>,
) -> Result<Option<Record>>
where
    R: Read,
    S: dryice::SequenceCodec,
    Q: dryice::QualityCodec,
    N: dryice::NameCodec,
{
    if let Some(record) = reader.next_record().map_err(to_napi_err)? {
        Ok(Some(Record::key_only(
            record.record_key().map_err(to_napi_err)?.0.to_vec(),
        )))
    } else {
        Ok(None)
    }
}

fn next_sequence_key_record<R, S, Q, N>(
    reader: &mut RustSelectedReader<R, S, Q, N, Bytes8Key, SelectSequenceKey>,
) -> Result<Option<Record>>
where
    R: Read,
    S: dryice::SequenceCodec,
    Q: dryice::QualityCodec,
    N: dryice::NameCodec,
{
    if let Some(record) = reader.next_record().map_err(to_napi_err)? {
        Ok(Some(Record::sequence_and_key(
            record.sequence(),
            record.record_key().map_err(to_napi_err)?.0.to_vec(),
        )))
    } else {
        Ok(None)
    }
}

impl<R: Read> SelectedReaderInner<R> {
    fn next_record(&mut self) -> Result<Option<Record>> {
        dispatch_selected_readers!(self, {
            RawNoQualityName => next_name_record,
            RawRawRawName => next_name_record,
            TwoBitRawRawName => next_name_record,
            TwoBitBinnedSplitName => next_name_record,
            LossyBinnedSplitName => next_name_record,
            RawNoQualitySequence => next_sequence_record,
            RawRawRawSequence => next_sequence_record,
            TwoBitRawRawSequence => next_sequence_record,
            TwoBitBinnedSplitSequence => next_sequence_record,
            LossyBinnedSplitSequence => next_sequence_record,
            RawRawRawQuality => next_quality_record,
            TwoBitRawRawQuality => next_quality_record,
            TwoBitBinnedSplitQuality => next_quality_record,
            LossyBinnedSplitQuality => next_quality_record,
            RawNoQualityB8Key => next_key_record,
            RawRawRawB8Key => next_key_record,
            TwoBitBinnedSplitB8Key => next_key_record,
            RawNoQualityB8SequenceKey => next_sequence_key_record,
            RawRawRawB8SequenceKey => next_sequence_key_record,
            TwoBitBinnedSplitB8SequenceKey => next_sequence_key_record,
        })
    }
}

fn build_writer_inner<W: Write>(inner: W, options: &WriterBuilder) -> Result<WriterInner<W>> {
    let seq = options.sequence_codec.as_str();
    let qual = options.quality_codec.as_str();
    let name = options.name_codec.as_str();
    let key = options.record_key.as_str();
    let n = options.target_block_records as usize;
    let builder = RustWriter::builder()
        .compression(options.compression)
        .validate_records(options.validate_records);
    match (seq, qual, name, key) {
        ("raw", "omitted", "raw", "none") => Ok(WriterInner::RawNoQuality(
            builder
                .inner(inner)
                .omit_quality()
                .target_block_records(n)
                .build()
                .map_err(to_napi_err)?,
        )),
        ("raw", "omitted", "raw", "bytes8") => Ok(WriterInner::RawNoQualityB8(
            builder
                .inner(inner)
                .omit_quality()
                .bytes8_key()
                .target_block_records(n)
                .build()
                .map_err(to_napi_err)?,
        )),
        ("raw", "raw", "raw", "none") => Ok(WriterInner::RawRawRaw(
            builder
                .inner(inner)
                .target_block_records(n)
                .build()
                .map_err(to_napi_err)?,
        )),
        ("two_bit_exact", "raw", "raw", "none") => Ok(WriterInner::TwoBitRawRaw(
            builder
                .inner(inner)
                .two_bit_exact()
                .target_block_records(n)
                .build()
                .map_err(to_napi_err)?,
        )),
        ("two_bit_exact", "binned", "split", "none") => Ok(WriterInner::TwoBitBinnedSplit(
            builder
                .inner(inner)
                .two_bit_exact()
                .binned_quality()
                .split_names()
                .target_block_records(n)
                .build()
                .map_err(to_napi_err)?,
        )),
        ("two_bit_lossy_n", "binned", "split", "none") => Ok(WriterInner::LossyBinnedSplit(
            builder
                .inner(inner)
                .two_bit_lossy_n()
                .binned_quality()
                .split_names()
                .target_block_records(n)
                .build()
                .map_err(to_napi_err)?,
        )),
        ("raw", "raw", "raw", "bytes8") => Ok(WriterInner::RawRawRawB8(
            builder
                .inner(inner)
                .bytes8_key()
                .target_block_records(n)
                .build()
                .map_err(to_napi_err)?,
        )),
        ("omitted", "omitted", "omitted", "bytes8") => Ok(WriterInner::RawOmitOmitB8(
            builder
                .inner(inner)
                .omit_sequence()
                .omit_quality()
                .omit_names()
                .bytes8_key()
                .target_block_records(n)
                .build()
                .map_err(to_napi_err)?,
        )),
        ("raw", "omitted", "omitted", "bytes8") => Ok(WriterInner::RawSeqOnlyB8(
            builder
                .inner(inner)
                .omit_quality()
                .omit_names()
                .bytes8_key()
                .target_block_records(n)
                .build()
                .map_err(to_napi_err)?,
        )),
        ("omitted", "omitted", "raw", "bytes8") => Ok(WriterInner::RawNameOnlyB8(
            builder
                .inner(inner)
                .omit_sequence()
                .omit_quality()
                .bytes8_key()
                .target_block_records(n)
                .build()
                .map_err(to_napi_err)?,
        )),
        ("two_bit_exact", "binned", "split", "bytes8") => Ok(WriterInner::TwoBitBinnedSplitB8(
            builder
                .inner(inner)
                .two_bit_exact()
                .binned_quality()
                .split_names()
                .bytes8_key()
                .target_block_records(n)
                .build()
                .map_err(to_napi_err)?,
        )),
        _ => Err(napi::Error::from_reason(format!(
            "unsupported codec combination: seq={seq}, qual={qual}, name={name}, key={key}"
        ))),
    }
}

fn build_full_reader<R: Read>(reader: R, profile: CodecProfile) -> Result<ReaderInner<R>> {
    match profile {
        CodecProfile::RawNoQuality => Ok(ReaderInner::RawNoQuality(
            RustReader::builder()
                .inner(reader)
                .omit_quality()
                .build()
                .map_err(to_napi_err)?,
        )),
        CodecProfile::RawNoQualityBytes8 => Ok(ReaderInner::RawNoQualityB8(
            RustReader::builder()
                .inner(reader)
                .omit_quality()
                .bytes8_key()
                .build()
                .map_err(to_napi_err)?,
        )),
        CodecProfile::Raw => Ok(ReaderInner::RawRawRaw(
            RustReader::new(reader).map_err(to_napi_err)?,
        )),
        CodecProfile::TwoBitExactRaw => Ok(ReaderInner::TwoBitRawRaw(
            RustReader::with_two_bit_exact(reader).map_err(to_napi_err)?,
        )),
        CodecProfile::TwoBitExactBinnedSplit => Ok(ReaderInner::TwoBitBinnedSplit(
            RustReader::with_codecs::<TwoBitExactCodec, BinnedQualityCodec, SplitNameCodec>(reader)
                .map_err(to_napi_err)?,
        )),
        CodecProfile::TwoBitLossyBinnedSplit => Ok(ReaderInner::LossyBinnedSplit(
            RustReader::with_codecs::<TwoBitLossyNCodec, BinnedQualityCodec, SplitNameCodec>(
                reader,
            )
            .map_err(to_napi_err)?,
        )),
        CodecProfile::RawBytes8 => Ok(ReaderInner::RawRawRawB8(
            RustReader::with_bytes8_key(reader).map_err(to_napi_err)?,
        )),
        CodecProfile::RawOmitOmitBytes8 => Ok(ReaderInner::RawOmitOmitB8(
            RustReader::builder()
                .inner(reader)
                .omit_sequence()
                .omit_quality()
                .omit_names()
                .bytes8_key()
                .build()
                .map_err(to_napi_err)?,
        )),
        CodecProfile::RawSeqOnlyBytes8 => Ok(ReaderInner::RawSeqOnlyB8(
            RustReader::builder()
                .inner(reader)
                .omit_quality()
                .omit_names()
                .bytes8_key()
                .build()
                .map_err(to_napi_err)?,
        )),
        CodecProfile::RawNameOnlyBytes8 => Ok(ReaderInner::RawNameOnlyB8(
            RustReader::builder()
                .inner(reader)
                .omit_sequence()
                .omit_quality()
                .bytes8_key()
                .build()
                .map_err(to_napi_err)?,
        )),
        CodecProfile::TwoBitExactBinnedSplitBytes8 => Ok(ReaderInner::TwoBitBinnedSplitB8(
            RustReader::builder()
                .inner(reader)
                .two_bit_exact()
                .quality_codec::<BinnedQualityCodec>()
                .name_codec::<SplitNameCodec>()
                .bytes8_key()
                .build()
                .map_err(to_napi_err)?,
        )),
    }
}

fn validate_selected_fields(fields: &[String]) -> Result<()> {
    for field in fields {
        match field.as_str() {
            "name" | "sequence" | "quality" | "key" => {},
            _ => {
                return Err(napi::Error::from_reason(format!(
                    "unknown selected field: {field}",
                )));
            },
        }
    }
    Ok(())
}

fn parse_projection(fields: &[String], key_kind: KeyKind) -> Result<Projection> {
    validate_selected_fields(fields)?;

    if fields.is_empty() {
        return Ok(Projection::All);
    }

    let mut name = false;
    let mut sequence = false;
    let mut quality = false;
    let mut key = false;

    for field in fields {
        match field.as_str() {
            "name" => name = true,
            "sequence" => sequence = true,
            "quality" => quality = true,
            "key" => key = true,
            _ => unreachable!("field names are pre-validated"),
        }
    }

    if key && key_kind == KeyKind::None {
        return Err(napi::Error::from_reason(
            "key projection requires a keyed reader",
        ));
    }

    match (name, sequence, quality, key) {
        (true, true, true, false) => Ok(Projection::All),
        (true, false, false, false) => Ok(Projection::Name),
        (false, true, false, false) => Ok(Projection::Sequence),
        (false, false, true, false) => Ok(Projection::Quality),
        (false, false, false, true) => Ok(Projection::Key),
        (false, true, false, true) => Ok(Projection::SequenceKey),
        _ => Err(napi::Error::from_reason(
            "unsupported projection; supported projections are name, sequence, quality, key, sequence+key, or full row selection",
        )),
    }
}

fn build_selected_reader<R: Read>(
    reader: R,
    profile: CodecProfile,
    projection: Projection,
) -> Result<SelectedReaderInner<R>> {
    match (profile, projection) {
        (CodecProfile::RawNoQuality, Projection::Name) => {
            Ok(SelectedReaderInner::RawNoQualityName(
                RustReader::builder()
                    .inner(reader)
                    .omit_quality()
                    .select(SelectName)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::RawNoQuality, Projection::Sequence) => {
            Ok(SelectedReaderInner::RawNoQualitySequence(
                RustReader::builder()
                    .inner(reader)
                    .omit_quality()
                    .select(SelectSequence)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::RawNoQualityBytes8, Projection::Key) => {
            Ok(SelectedReaderInner::RawNoQualityB8Key(
                RustReader::builder()
                    .inner(reader)
                    .omit_quality()
                    .bytes8_key()
                    .select(SelectKey)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::RawNoQualityBytes8, Projection::SequenceKey) => {
            Ok(SelectedReaderInner::RawNoQualityB8SequenceKey(
                RustReader::builder()
                    .inner(reader)
                    .omit_quality()
                    .bytes8_key()
                    .select(SelectSequenceKey)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::Raw, Projection::Name) => Ok(SelectedReaderInner::RawRawRawName(
            RustReader::builder()
                .inner(reader)
                .select(SelectName)
                .build()
                .map_err(to_napi_err)?,
        )),
        (CodecProfile::Raw, Projection::Sequence) => Ok(SelectedReaderInner::RawRawRawSequence(
            RustReader::builder()
                .inner(reader)
                .select(SelectSequence)
                .build()
                .map_err(to_napi_err)?,
        )),
        (CodecProfile::Raw, Projection::Quality) => Ok(SelectedReaderInner::RawRawRawQuality(
            RustReader::builder()
                .inner(reader)
                .select(SelectQuality)
                .build()
                .map_err(to_napi_err)?,
        )),
        (CodecProfile::TwoBitExactRaw, Projection::Name) => {
            Ok(SelectedReaderInner::TwoBitRawRawName(
                RustReader::builder()
                    .inner(reader)
                    .two_bit_exact()
                    .select(SelectName)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::TwoBitExactRaw, Projection::Sequence) => {
            Ok(SelectedReaderInner::TwoBitRawRawSequence(
                RustReader::builder()
                    .inner(reader)
                    .two_bit_exact()
                    .select(SelectSequence)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::TwoBitExactRaw, Projection::Quality) => {
            Ok(SelectedReaderInner::TwoBitRawRawQuality(
                RustReader::builder()
                    .inner(reader)
                    .two_bit_exact()
                    .select(SelectQuality)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::TwoBitExactBinnedSplit, Projection::Name) => {
            Ok(SelectedReaderInner::TwoBitBinnedSplitName(
                RustReader::builder()
                    .inner(reader)
                    .two_bit_exact()
                    .quality_codec::<BinnedQualityCodec>()
                    .name_codec::<SplitNameCodec>()
                    .select(SelectName)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::TwoBitExactBinnedSplit, Projection::Sequence) => {
            Ok(SelectedReaderInner::TwoBitBinnedSplitSequence(
                RustReader::builder()
                    .inner(reader)
                    .two_bit_exact()
                    .quality_codec::<BinnedQualityCodec>()
                    .name_codec::<SplitNameCodec>()
                    .select(SelectSequence)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::TwoBitExactBinnedSplit, Projection::Quality) => {
            Ok(SelectedReaderInner::TwoBitBinnedSplitQuality(
                RustReader::builder()
                    .inner(reader)
                    .two_bit_exact()
                    .quality_codec::<BinnedQualityCodec>()
                    .name_codec::<SplitNameCodec>()
                    .select(SelectQuality)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::TwoBitLossyBinnedSplit, Projection::Name) => {
            Ok(SelectedReaderInner::LossyBinnedSplitName(
                RustReader::builder()
                    .inner(reader)
                    .sequence_codec::<TwoBitLossyNCodec>()
                    .quality_codec::<BinnedQualityCodec>()
                    .name_codec::<SplitNameCodec>()
                    .select(SelectName)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::TwoBitLossyBinnedSplit, Projection::Sequence) => {
            Ok(SelectedReaderInner::LossyBinnedSplitSequence(
                RustReader::builder()
                    .inner(reader)
                    .sequence_codec::<TwoBitLossyNCodec>()
                    .quality_codec::<BinnedQualityCodec>()
                    .name_codec::<SplitNameCodec>()
                    .select(SelectSequence)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::TwoBitLossyBinnedSplit, Projection::Quality) => {
            Ok(SelectedReaderInner::LossyBinnedSplitQuality(
                RustReader::builder()
                    .inner(reader)
                    .sequence_codec::<TwoBitLossyNCodec>()
                    .quality_codec::<BinnedQualityCodec>()
                    .name_codec::<SplitNameCodec>()
                    .select(SelectQuality)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::RawBytes8, Projection::Key) => Ok(SelectedReaderInner::RawRawRawB8Key(
            RustReader::builder()
                .inner(reader)
                .bytes8_key()
                .select(SelectKey)
                .build()
                .map_err(to_napi_err)?,
        )),
        (CodecProfile::RawBytes8, Projection::SequenceKey) => {
            Ok(SelectedReaderInner::RawRawRawB8SequenceKey(
                RustReader::builder()
                    .inner(reader)
                    .bytes8_key()
                    .select(SelectSequenceKey)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::TwoBitExactBinnedSplitBytes8, Projection::Key) => {
            Ok(SelectedReaderInner::TwoBitBinnedSplitB8Key(
                RustReader::builder()
                    .inner(reader)
                    .two_bit_exact()
                    .quality_codec::<BinnedQualityCodec>()
                    .name_codec::<SplitNameCodec>()
                    .bytes8_key()
                    .select(SelectKey)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (CodecProfile::TwoBitExactBinnedSplitBytes8, Projection::SequenceKey) => {
            Ok(SelectedReaderInner::TwoBitBinnedSplitB8SequenceKey(
                RustReader::builder()
                    .inner(reader)
                    .two_bit_exact()
                    .quality_codec::<BinnedQualityCodec>()
                    .name_codec::<SplitNameCodec>()
                    .bytes8_key()
                    .select(SelectSequenceKey)
                    .build()
                    .map_err(to_napi_err)?,
            ))
        },
        (profile, projection) => Err(napi::Error::from_reason(format!(
            "unsupported projection {projection:?} for codec profile {profile:?}",
        ))),
    }
}

#[napi]
pub struct TempFile {
    inner: Option<TempDryIceFile>,
}

impl TempFile {
    fn temp_file(&self) -> Result<&TempDryIceFile> {
        self.inner
            .as_ref()
            .ok_or_else(|| napi::Error::from_reason("temporary file already cleaned up"))
    }

    fn open_file(&self) -> Result<File> {
        self.temp_file()?.open().map_err(to_napi_err)
    }
}

#[napi]
impl TempFile {
    #[napi(constructor)]
    pub fn new() -> Result<Self> {
        Ok(Self {
            inner: Some(TempDryIceFile::new().map_err(to_napi_err)?),
        })
    }

    #[napi(getter)]
    pub fn path(&self) -> Result<String> {
        Ok(self.temp_file()?.path().to_string_lossy().into_owned())
    }

    #[napi]
    pub fn cleanup(&mut self) -> Result<()> {
        if let Some(temp_file) = self.inner.take() {
            temp_file.cleanup().map_err(to_napi_err)?;
        }
        Ok(())
    }

    #[napi]
    pub fn persist(&mut self, path: String) -> Result<String> {
        let persisted = self
            .inner
            .as_mut()
            .ok_or_else(|| napi::Error::from_reason("temporary file already cleaned up"))?
            .persist(path)
            .map_err(to_napi_err)?;
        Ok(persisted.to_string_lossy().into_owned())
    }
}

#[napi]
pub struct WriterBuilder {
    sequence_codec: String,
    quality_codec: String,
    name_codec: String,
    record_key: String,
    target_block_records: u32,
    compression: Compression,
    validate_records: bool,
}

impl Default for WriterBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl WriterBuilder {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            sequence_codec: "raw".to_string(),
            quality_codec: "raw".to_string(),
            name_codec: "raw".to_string(),
            record_key: "none".to_string(),
            target_block_records: 8192,
            compression: Compression::None,
            validate_records: false,
        }
    }

    #[napi]
    pub fn two_bit_exact(&mut self) -> &Self {
        self.sequence_codec = "two_bit_exact".to_string();
        self
    }

    #[napi]
    pub fn two_bit_lossy_n(&mut self) -> &Self {
        self.sequence_codec = "two_bit_lossy_n".to_string();
        self
    }

    #[napi]
    pub fn binned_quality(&mut self) -> &Self {
        self.quality_codec = "binned".to_string();
        self
    }

    #[napi]
    pub fn omit_quality(&mut self) -> &Self {
        self.quality_codec = "omitted".to_string();
        self
    }

    #[napi]
    pub fn validate_records(&mut self, validate: bool) -> &Self {
        self.validate_records = validate;
        self
    }

    #[napi]
    pub fn split_names(&mut self) -> &Self {
        self.name_codec = "split".to_string();
        self
    }

    #[napi]
    pub fn bytes8_key(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self
    }

    #[napi]
    pub fn prefix_kmers(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self.sequence_codec = "omitted".to_string();
        self.quality_codec = "omitted".to_string();
        self.name_codec = "omitted".to_string();
        self
    }

    #[napi]
    pub fn prefix_kmers_with_sequences(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self.sequence_codec = "raw".to_string();
        self.quality_codec = "omitted".to_string();
        self.name_codec = "omitted".to_string();
        self
    }

    #[napi]
    pub fn prefix_kmers_with_names(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self.sequence_codec = "omitted".to_string();
        self.quality_codec = "omitted".to_string();
        self.name_codec = "raw".to_string();
        self
    }

    #[napi]
    pub fn minimizers(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self.sequence_codec = "omitted".to_string();
        self.quality_codec = "omitted".to_string();
        self.name_codec = "omitted".to_string();
        self
    }

    #[napi]
    pub fn minimizers_with_sequences(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self.sequence_codec = "raw".to_string();
        self.quality_codec = "omitted".to_string();
        self.name_codec = "omitted".to_string();
        self
    }

    #[napi]
    pub fn minimizers_with_names(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self.sequence_codec = "omitted".to_string();
        self.quality_codec = "omitted".to_string();
        self.name_codec = "raw".to_string();
        self
    }

    #[napi]
    pub fn compression(
        &mut self,
        #[napi(ts_arg_type = "'none' | 'zstd' | 'lz4' | 'snappy'")] algorithm: String,
    ) -> Result<&Self> {
        self.compression = match algorithm.as_str() {
            "none" => Compression::None,
            "zstd" => Compression::Zstd,
            "lz4" => Compression::Lz4,
            "snappy" => Compression::Snappy,
            _ => {
                return Err(napi::Error::new(
                    Status::InvalidArg,
                    format!("unknown compression: {algorithm}"),
                ));
            },
        };
        Ok(self)
    }

    #[napi]
    pub fn target_block_records(&mut self, n: u32) -> &Self {
        self.target_block_records = n;
        self
    }

    #[napi]
    pub fn build(&self) -> Result<Writer> {
        let inner = build_writer_inner(Vec::new(), self)?;
        Ok(Writer { inner: Some(inner) })
    }

    #[napi]
    pub fn build_temp(&self, temp_file: &TempFile) -> Result<TempWriter> {
        let mut file = temp_file.open_file()?;
        file.set_len(0)
            .map_err(DryIceError::from)
            .map_err(to_napi_err)?;
        file.seek(SeekFrom::Start(0))
            .map_err(DryIceError::from)
            .map_err(to_napi_err)?;
        let inner = build_writer_inner(file, self)?;
        Ok(TempWriter { inner: Some(inner) })
    }
}

#[napi]
pub struct Writer {
    inner: Option<WriterInner<Vec<u8>>>,
}

#[napi]
impl Writer {
    #[napi]
    pub fn write_record(
        &mut self,
        name: Buffer,
        sequence: Buffer,
        quality: Option<Buffer>,
    ) -> Result<()> {
        let inner = self
            .inner
            .as_mut()
            .ok_or_else(|| napi::Error::from_reason("writer already finished"))?;
        match quality.as_deref() {
            Some(quality) => {
                inner.write_record(SeqRecordView::from_slices(&name, &sequence, quality))
            },
            None => inner.write_record(SeqRecordView::from_sequence(&name, &sequence)),
        }
    }

    #[napi]
    pub fn write_record_with_key(
        &mut self,
        name: Buffer,
        sequence: Buffer,
        quality: Option<Buffer>,
        key: Buffer,
    ) -> Result<()> {
        let inner = self
            .inner
            .as_mut()
            .ok_or_else(|| napi::Error::from_reason("writer already finished"))?;
        match quality.as_deref() {
            Some(quality) => inner
                .write_record_with_key(SeqRecordView::from_slices(&name, &sequence, quality), &key),
            None => {
                inner.write_record_with_key(SeqRecordView::from_sequence(&name, &sequence), &key)
            },
        }
    }

    #[napi]
    pub fn finish(&mut self) -> Result<Buffer> {
        let data = self
            .inner
            .take()
            .ok_or_else(|| napi::Error::from_reason("writer already finished"))?
            .finish()?;
        Ok(data.into())
    }
}

#[napi]
pub struct TempWriter {
    inner: Option<WriterInner<File>>,
}

#[napi]
impl TempWriter {
    #[napi]
    pub fn write_record(
        &mut self,
        name: Buffer,
        sequence: Buffer,
        quality: Option<Buffer>,
    ) -> Result<()> {
        let inner = self
            .inner
            .as_mut()
            .ok_or_else(|| napi::Error::from_reason("writer already finished"))?;
        match quality.as_deref() {
            Some(quality) => {
                inner.write_record(SeqRecordView::from_slices(&name, &sequence, quality))
            },
            None => inner.write_record(SeqRecordView::from_sequence(&name, &sequence)),
        }
    }

    #[napi]
    pub fn write_record_with_key(
        &mut self,
        name: Buffer,
        sequence: Buffer,
        quality: Option<Buffer>,
        key: Buffer,
    ) -> Result<()> {
        let inner = self
            .inner
            .as_mut()
            .ok_or_else(|| napi::Error::from_reason("writer already finished"))?;
        match quality.as_deref() {
            Some(quality) => inner
                .write_record_with_key(SeqRecordView::from_slices(&name, &sequence, quality), &key),
            None => {
                inner.write_record_with_key(SeqRecordView::from_sequence(&name, &sequence), &key)
            },
        }
    }

    #[napi]
    pub fn finish(&mut self) -> Result<()> {
        self.inner
            .take()
            .ok_or_else(|| napi::Error::from_reason("writer already finished"))?
            .finish()?;
        Ok(())
    }
}

#[napi]
pub struct ReaderBuilder {
    sequence_codec: String,
    quality_codec: String,
    name_codec: String,
    record_key: String,
    selected_fields: Vec<String>,
    validate_records: bool,
}

impl Default for ReaderBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl ReaderBuilder {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            sequence_codec: "raw".to_string(),
            quality_codec: "raw".to_string(),
            name_codec: "raw".to_string(),
            record_key: "none".to_string(),
            selected_fields: Vec::new(),
            validate_records: false,
        }
    }

    #[napi]
    pub fn two_bit_exact(&mut self) -> &Self {
        self.sequence_codec = "two_bit_exact".to_string();
        self
    }

    #[napi]
    pub fn two_bit_lossy_n(&mut self) -> &Self {
        self.sequence_codec = "two_bit_lossy_n".to_string();
        self
    }

    #[napi]
    pub fn binned_quality(&mut self) -> &Self {
        self.quality_codec = "binned".to_string();
        self
    }

    #[napi]
    pub fn omit_quality(&mut self) -> &Self {
        self.quality_codec = "omitted".to_string();
        self
    }

    #[napi]
    pub fn validate_records(&mut self, validate: bool) -> &Self {
        self.validate_records = validate;
        self
    }

    #[napi]
    pub fn split_names(&mut self) -> &Self {
        self.name_codec = "split".to_string();
        self
    }

    #[napi]
    pub fn bytes8_key(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self
    }

    #[napi]
    pub fn prefix_kmers(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self.sequence_codec = "omitted".to_string();
        self.quality_codec = "omitted".to_string();
        self.name_codec = "omitted".to_string();
        self
    }

    #[napi]
    pub fn prefix_kmers_with_sequences(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self.sequence_codec = "raw".to_string();
        self.quality_codec = "omitted".to_string();
        self.name_codec = "omitted".to_string();
        self
    }

    #[napi]
    pub fn prefix_kmers_with_names(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self.sequence_codec = "omitted".to_string();
        self.quality_codec = "omitted".to_string();
        self.name_codec = "raw".to_string();
        self
    }

    #[napi]
    pub fn minimizers(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self.sequence_codec = "omitted".to_string();
        self.quality_codec = "omitted".to_string();
        self.name_codec = "omitted".to_string();
        self
    }

    #[napi]
    pub fn minimizers_with_sequences(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self.sequence_codec = "raw".to_string();
        self.quality_codec = "omitted".to_string();
        self.name_codec = "omitted".to_string();
        self
    }

    #[napi]
    pub fn minimizers_with_names(&mut self) -> &Self {
        self.record_key = "bytes8".to_string();
        self.sequence_codec = "omitted".to_string();
        self.quality_codec = "omitted".to_string();
        self.name_codec = "raw".to_string();
        self
    }

    #[napi]
    pub fn select(&mut self, fields: Vec<String>) -> Result<&Self> {
        validate_selected_fields(&fields)?;
        self.selected_fields = fields;
        Ok(self)
    }

    #[napi]
    pub fn build(&self, data: Buffer) -> Result<Reader> {
        let request = ReaderRequest::from_builder(
            &self.sequence_codec,
            &self.quality_codec,
            &self.name_codec,
            &self.record_key,
            &self.selected_fields,
        )?;

        if self.validate_records && request.projection != Projection::All {
            return Err(napi::Error::from_reason(
                "validateRecords requires a full-row reader",
            ));
        }
        let reader = Cursor::new(data.to_vec());
        let inner = match request.projection {
            Projection::All => ReaderKindInner::Full(build_full_reader(reader, request.profile)?),
            projection => ReaderKindInner::Selected(build_selected_reader(
                reader,
                request.profile,
                projection,
            )?),
        };
        Ok(Reader {
            inner: ReaderKind::Buffer(inner),
            validate_records: self.validate_records,
        })
    }

    #[napi]
    pub fn build_temp(&self, temp_file: &TempFile) -> Result<Reader> {
        let request = ReaderRequest::from_builder(
            &self.sequence_codec,
            &self.quality_codec,
            &self.name_codec,
            &self.record_key,
            &self.selected_fields,
        )?;

        if self.validate_records && request.projection != Projection::All {
            return Err(napi::Error::from_reason(
                "validateRecords requires a full-row reader",
            ));
        }
        let mut file = temp_file.open_file()?;
        file.seek(SeekFrom::Start(0))
            .map_err(DryIceError::from)
            .map_err(to_napi_err)?;
        let inner = match request.projection {
            Projection::All => ReaderKindInner::Full(build_full_reader(file, request.profile)?),
            projection => {
                ReaderKindInner::Selected(build_selected_reader(file, request.profile, projection)?)
            },
        };
        Ok(Reader {
            inner: ReaderKind::File(inner),
            validate_records: self.validate_records,
        })
    }
}

#[napi]
pub struct Reader {
    inner: ReaderKind,
    validate_records: bool,
}

#[napi]
impl Reader {
    #[napi(factory)]
    pub fn open(data: Buffer) -> Result<Reader> {
        let inner = ReaderKindInner::Full(build_full_reader(
            Cursor::new(data.to_vec()),
            CodecProfile::Raw,
        )?);
        Ok(Reader {
            inner: ReaderKind::Buffer(inner),
            validate_records: false,
        })
    }

    #[napi]
    pub fn next_record(&mut self) -> Result<Option<Record>> {
        match &mut self.inner {
            ReaderKind::Buffer(inner) => next_reader_record(inner, self.validate_records),
            ReaderKind::File(inner) => next_reader_record(inner, self.validate_records),
        }
    }

    #[napi]
    pub fn records(&mut self) -> Result<Vec<Record>> {
        let mut records = Vec::new();
        while let Some(record) = self.next_record()? {
            records.push(record);
        }
        Ok(records)
    }
}

fn next_reader_record<R: Read>(
    inner: &mut ReaderKindInner<R>,
    validate_records: bool,
) -> Result<Option<Record>> {
    match inner {
        ReaderKindInner::Full(inner) => {
            let has_record = inner.next_record()?;
            if !has_record {
                return Ok(None);
            }

            if validate_records {
                inner.validate_current()?;
            }
            let name = inner.name();
            let sequence = inner.sequence();
            let quality = inner.quality();
            let key = inner.record_key()?;

            Ok(Some(Record::full(name, sequence, quality, key)))
        },
        ReaderKindInner::Selected(inner) => inner.next_record(),
    }
}

#[napi]
pub fn temp_file() -> Result<TempFile> {
    TempFile::new()
}

#[napi]
pub fn default_prefix_kmer_key(sequence: Buffer) -> Result<Option<Buffer>> {
    Ok(DefaultPrefixKmer64::try_from_sequence(&sequence)
        .map_err(to_napi_err)?
        .map(|key| Buffer::from(key.0.to_le_bytes().to_vec())))
}

#[napi]
pub fn default_minimizer_key(sequence: Buffer) -> Result<Option<Buffer>> {
    Ok(DefaultMinimizer64::try_from_sequence(&sequence)
        .map_err(to_napi_err)?
        .map(|key| Buffer::from(key.0.to_le_bytes().to_vec())))
}
