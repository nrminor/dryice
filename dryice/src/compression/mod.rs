//! Private reusable section-compression state.

#[cfg(feature = "lz4")]
mod lz4;
#[cfg(feature = "lz4")]
mod lz4_frame;
mod section;
#[cfg(feature = "snappy")]
mod snappy;
#[cfg(feature = "snappy")]
mod snappy_frame;
#[cfg(feature = "zstd")]
mod zstd;

use crate::error::DryIceError;

#[cfg(feature = "lz4")]
use lz4::{Lz4DecodeOptions, Lz4Decoder, Lz4EncodeOptions, Lz4Encoder};
use section::check_limit;
pub(crate) use section::{ReadSection, SectionBuffers, SectionEncoding, SectionFormat};
#[cfg(any(feature = "zstd", feature = "lz4", feature = "snappy"))]
use section::{SectionDecode, SectionDecoder, SectionEncoder};
#[cfg(feature = "snappy")]
use snappy::{SnappyDecodeOptions, SnappyDecoder, SnappyEncodeOptions, SnappyEncoder};
#[cfg(feature = "zstd")]
use zstd::{ZstdDecodeOptions, ZstdDecoder, ZstdEncodeOptions, ZstdEncoder};

/// Section compression used by a writer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Compression {
    /// Uncompressed version 1 output.
    #[default]
    None,
    /// Zstandard-compressed version 2 output.
    Zstd,
    /// LZ4 frame-compressed version 2 output.
    Lz4,
    /// Framed Snappy-compressed version 2 output.
    Snappy,
}

/// Runtime dispatch happens once per section, not once per record.
enum CompressionBackend {
    Raw {
        limit: usize,
    },
    #[cfg(feature = "zstd")]
    Zstd(Box<SectionEncoder<ZstdEncoder>>),
    #[cfg(feature = "lz4")]
    Lz4(Box<SectionEncoder<Lz4Encoder>>),
    #[cfg(feature = "snappy")]
    Snappy(Box<SectionEncoder<SnappyEncoder>>),
}

pub(crate) struct BlockCompression {
    backend: CompressionBackend,
}

impl BlockCompression {
    pub(crate) fn new(
        compression: Compression,
        max_block_bytes: usize,
    ) -> Result<Self, DryIceError> {
        let backend = match compression {
            Compression::None => CompressionBackend::Raw {
                limit: max_block_bytes,
            },
            Compression::Zstd => {
                #[cfg(feature = "zstd")]
                {
                    CompressionBackend::Zstd(Box::new(SectionEncoder::new(
                        ZstdEncodeOptions::fast(),
                        max_block_bytes,
                    )?))
                }
                #[cfg(not(feature = "zstd"))]
                {
                    return Err(DryIceError::UnsupportedCompression {
                        format: SectionFormat::Zstd.id(),
                    });
                }
            },
            Compression::Lz4 => {
                #[cfg(feature = "lz4")]
                {
                    CompressionBackend::Lz4(Box::new(SectionEncoder::new(
                        Lz4EncodeOptions::standard(),
                        max_block_bytes,
                    )?))
                }
                #[cfg(not(feature = "lz4"))]
                {
                    return Err(DryIceError::UnsupportedCompression {
                        format: SectionFormat::Lz4.id(),
                    });
                }
            },
            Compression::Snappy => {
                #[cfg(feature = "snappy")]
                {
                    CompressionBackend::Snappy(Box::new(SectionEncoder::new(
                        SnappyEncodeOptions,
                        max_block_bytes,
                    )?))
                }
                #[cfg(not(feature = "snappy"))]
                {
                    return Err(DryIceError::UnsupportedCompression {
                        format: SectionFormat::Snappy.id(),
                    });
                }
            },
        };
        Ok(Self { backend })
    }

    pub(crate) fn encode(
        &mut self,
        section: &mut SectionBuffers,
    ) -> Result<SectionEncoding, DryIceError> {
        match &mut self.backend {
            CompressionBackend::Raw { limit } => {
                section.compressed.clear();
                check_limit(section.encoded.len(), *limit)?;
                Ok(SectionEncoding {
                    format: SectionFormat::Raw,
                    logical_len: section.encoded.len() as u64,
                })
            },
            #[cfg(feature = "zstd")]
            CompressionBackend::Zstd(encoder) => encoder.encode(section),
            #[cfg(feature = "lz4")]
            CompressionBackend::Lz4(encoder) => encoder.encode(section),
            #[cfg(feature = "snappy")]
            CompressionBackend::Snappy(encoder) => encoder.encode(section),
        }
    }
}

pub(crate) struct BlockDecompression {
    limit: usize,
    #[cfg(feature = "zstd")]
    zstd: Option<SectionDecoder<ZstdDecoder>>,
    #[cfg(feature = "lz4")]
    lz4: Option<SectionDecoder<Lz4Decoder>>,
    #[cfg(feature = "snappy")]
    snappy: Option<SectionDecoder<SnappyDecoder>>,
}

impl BlockDecompression {
    pub(crate) fn new(max_block_bytes: usize) -> Self {
        Self {
            limit: max_block_bytes,
            #[cfg(feature = "zstd")]
            zstd: None,
            #[cfg(feature = "lz4")]
            lz4: None,
            #[cfg(feature = "snappy")]
            snappy: None,
        }
    }

    pub(crate) fn decode(
        &mut self,
        format: SectionFormat,
        section: &mut ReadSection,
    ) -> Result<(), DryIceError> {
        section.encoded.clear();
        check_limit(section.logical_len, self.limit)?;
        check_limit(section.stored.len(), self.limit)?;
        match format {
            SectionFormat::Raw => {
                if section.stored.len() != section.logical_len {
                    return Err(DryIceError::CorruptBlockLayout {
                        message: "raw section lengths differ",
                    });
                }
                Ok(())
            },
            SectionFormat::Zstd => {
                #[cfg(feature = "zstd")]
                {
                    debug_assert_eq!(format, ZstdDecoder::FORMAT);
                    if !section.stored.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
                        return Err(DryIceError::CompressionFailure);
                    }
                    if self.zstd.is_none() {
                        self.zstd = Some(SectionDecoder::new(ZstdDecodeOptions, self.limit)?);
                    }
                    self.zstd
                        .as_mut()
                        .ok_or(DryIceError::OperationFailed)?
                        .decode(section)
                }
                #[cfg(not(feature = "zstd"))]
                {
                    Err(DryIceError::UnsupportedCompression {
                        format: format.id(),
                    })
                }
            },
            SectionFormat::Lz4 => {
                #[cfg(feature = "lz4")]
                {
                    debug_assert_eq!(format, Lz4Decoder::FORMAT);
                    if self.lz4.is_none() {
                        self.lz4 = Some(SectionDecoder::new(Lz4DecodeOptions, self.limit)?);
                    }
                    self.lz4
                        .as_mut()
                        .ok_or(DryIceError::OperationFailed)?
                        .decode(section)
                }
                #[cfg(not(feature = "lz4"))]
                {
                    Err(DryIceError::UnsupportedCompression {
                        format: format.id(),
                    })
                }
            },
            SectionFormat::Snappy => {
                #[cfg(feature = "snappy")]
                {
                    debug_assert_eq!(format, SnappyDecoder::FORMAT);
                    if self.snappy.is_none() {
                        self.snappy = Some(SectionDecoder::new(SnappyDecodeOptions, self.limit)?);
                    }
                    self.snappy
                        .as_mut()
                        .ok_or(DryIceError::OperationFailed)?
                        .decode(section)
                }
                #[cfg(not(feature = "snappy"))]
                {
                    Err(DryIceError::UnsupportedCompression {
                        format: format.id(),
                    })
                }
            },
        }
    }
}
