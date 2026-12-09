//! Private reusable section-compression state.

use crate::error::DryIceError;

/// Section compression used by a writer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Compression {
    /// Uncompressed version 1 output.
    #[default]
    None,
    /// Zstandard-compressed version 2 output.
    Zstd,
}

/// The exact representation stored for one field section.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum SectionFormat {
    #[default]
    Raw = 0,
    Zstd = 1,
}

impl SectionFormat {
    pub(crate) fn from_id(id: u8) -> Result<Self, DryIceError> {
        match id {
            0 => Ok(Self::Raw),
            1 => Ok(Self::Zstd),
            _ => Err(DryIceError::UnsupportedCompression { format: id }),
        }
    }

    pub(crate) fn id(self) -> u8 {
        match self {
            Self::Raw => 0,
            Self::Zstd => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SectionEncoding {
    pub format: SectionFormat,
    pub logical_len: u64,
}

#[derive(Default)]
pub(crate) struct SectionBuffers {
    pub encoded: Vec<u8>,
    pub compressed: Vec<u8>,
}

impl SectionBuffers {
    pub(crate) fn stored(&self, format: SectionFormat) -> &[u8] {
        match format {
            SectionFormat::Raw => &self.encoded,
            SectionFormat::Zstd => &self.compressed,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.encoded.clear();
        self.compressed.clear();
    }
}

#[derive(Default)]
pub(crate) struct ReadSection {
    pub stored: Vec<u8>,
    pub encoded: Vec<u8>,
    pub logical_len: usize,
}

impl ReadSection {
    pub(crate) fn bytes(&self, format: SectionFormat) -> &[u8] {
        match format {
            SectionFormat::Raw => &self.stored,
            SectionFormat::Zstd => &self.encoded,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.stored.clear();
        self.encoded.clear();
        self.logical_len = 0;
    }
}

fn check_limit(actual: usize, limit: usize) -> Result<(), DryIceError> {
    if actual > limit {
        return Err(DryIceError::BlockLimitExceeded {
            limit,
            actual: actual as u64,
        });
    }
    Ok(())
}

#[cfg(feature = "zstd")]
trait SectionEncode: Sized {
    type Options;
    type Context;
    const FORMAT: SectionFormat;

    fn create_context(options: Self::Options) -> Result<Self::Context, DryIceError>;
    fn from_context(context: Self::Context) -> Self;
    fn encode(&mut self, section: &mut SectionBuffers) -> Result<(), DryIceError>;

    fn new(options: Self::Options) -> Result<Self, DryIceError> {
        Self::create_context(options).map(Self::from_context)
    }
}

#[cfg(feature = "zstd")]
trait SectionDecode: Sized {
    type Options;
    type Context;
    const FORMAT: SectionFormat;

    fn create_context(options: Self::Options) -> Result<Self::Context, DryIceError>;
    fn from_context(context: Self::Context) -> Self;
    fn decode(&mut self, section: &mut ReadSection) -> Result<(), DryIceError>;

    fn new(options: Self::Options) -> Result<Self, DryIceError> {
        Self::create_context(options).map(Self::from_context)
    }
}

#[cfg(feature = "zstd")]
struct SectionEncoder<B: SectionEncode> {
    backend: B,
    limit: usize,
    retired: bool,
}

#[cfg(feature = "zstd")]
impl<B: SectionEncode> SectionEncoder<B> {
    fn new(options: B::Options, limit: usize) -> Result<Self, DryIceError> {
        Ok(Self {
            backend: B::new(options)?,
            limit,
            retired: false,
        })
    }

    fn encode(&mut self, section: &mut SectionBuffers) -> Result<SectionEncoding, DryIceError> {
        section.compressed.clear();
        check_limit(section.encoded.len(), self.limit)?;
        if self.retired {
            return Err(DryIceError::OperationFailed);
        }
        let logical_len = section.encoded.len() as u64;
        if logical_len == 0 {
            return Ok(SectionEncoding::default());
        }
        if let Err(error) = self.backend.encode(section) {
            section.compressed.clear();
            self.retired = true;
            return Err(error);
        }
        if let Err(error) = check_limit(section.compressed.len(), self.limit) {
            section.compressed.clear();
            return Err(error);
        }
        Ok(SectionEncoding {
            format: B::FORMAT,
            logical_len,
        })
    }
}

#[cfg(feature = "zstd")]
struct SectionDecoder<B: SectionDecode> {
    backend: B,
    limit: usize,
    retired: bool,
}

#[cfg(feature = "zstd")]
impl<B: SectionDecode> SectionDecoder<B> {
    fn new(options: B::Options, limit: usize) -> Result<Self, DryIceError> {
        Ok(Self {
            backend: B::new(options)?,
            limit,
            retired: false,
        })
    }

    fn decode(&mut self, section: &mut ReadSection) -> Result<(), DryIceError> {
        section.encoded.clear();
        check_limit(section.logical_len, self.limit)?;
        check_limit(section.stored.len(), self.limit)?;
        if self.retired {
            return Err(DryIceError::OperationFailed);
        }
        if let Err(error) = self.backend.decode(section) {
            section.encoded.clear();
            self.retired = true;
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(feature = "zstd")]
struct ZstdEncodeOptions(zstd_rs::CompressionConfig);

#[cfg(feature = "zstd")]
impl ZstdEncodeOptions {
    fn fast() -> Self {
        Self(zstd_rs::CompressionConfig::FAST)
    }

    fn create_context(self) -> Result<ZstdEncodeContext, DryIceError> {
        zstd_rs::Compressor::new(self.0)
            .map(ZstdEncodeContext)
            .map_err(|_| DryIceError::CompressionFailure)
    }
}

#[cfg(feature = "zstd")]
struct ZstdEncodeContext(zstd_rs::Compressor);
#[cfg(feature = "zstd")]
struct ZstdEncoder(Option<ZstdEncodeContext>);

#[cfg(feature = "zstd")]
impl SectionEncode for ZstdEncoder {
    type Options = ZstdEncodeOptions;
    type Context = ZstdEncodeContext;
    const FORMAT: SectionFormat = SectionFormat::Zstd;

    fn create_context(options: Self::Options) -> Result<Self::Context, DryIceError> {
        options.create_context()
    }

    fn from_context(context: Self::Context) -> Self {
        Self(Some(context))
    }

    fn encode(&mut self, section: &mut SectionBuffers) -> Result<(), DryIceError> {
        let context = self.0.as_mut().ok_or(DryIceError::OperationFailed)?;
        if context
            .0
            .compress(&section.encoded, None, &mut section.compressed)
            .is_err()
        {
            section.compressed.clear();
            self.0 = None;
            return Err(DryIceError::CompressionFailure);
        }
        Ok(())
    }
}

#[cfg(feature = "zstd")]
struct ZstdDecodeOptions;

#[cfg(feature = "zstd")]
impl ZstdDecodeContext {
    fn new() -> Self {
        Self(zstd_rs::Decompressor::new())
    }
}

#[cfg(feature = "zstd")]
struct ZstdDecodeContext(zstd_rs::Decompressor);
#[cfg(feature = "zstd")]
struct ZstdDecoder(Option<ZstdDecodeContext>);

#[cfg(feature = "zstd")]
impl SectionDecode for ZstdDecoder {
    type Options = ZstdDecodeOptions;
    type Context = ZstdDecodeContext;
    const FORMAT: SectionFormat = SectionFormat::Zstd;

    fn create_context(_: Self::Options) -> Result<Self::Context, DryIceError> {
        Ok(ZstdDecodeContext::new())
    }

    fn from_context(context: Self::Context) -> Self {
        Self(Some(context))
    }

    fn decode(&mut self, section: &mut ReadSection) -> Result<(), DryIceError> {
        let context = self.0.as_mut().ok_or(DryIceError::OperationFailed)?;
        let result = context.0.decompress_frame(
            &section.stored,
            None,
            section.logical_len,
            &mut section.encoded,
        );
        if !matches!(result, Ok(n) if n == section.stored.len())
            || section.encoded.len() != section.logical_len
        {
            section.encoded.clear();
            self.0 = None;
            return Err(DryIceError::CompressionFailure);
        }
        Ok(())
    }
}

/// Runtime dispatch happens once per section, not once per record.
enum CompressionBackend {
    Raw {
        limit: usize,
    },
    #[cfg(feature = "zstd")]
    Zstd(Box<SectionEncoder<ZstdEncoder>>),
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
        }
    }
}

pub(crate) struct BlockDecompression {
    limit: usize,
    #[cfg(feature = "zstd")]
    zstd: Option<SectionDecoder<ZstdDecoder>>,
}

impl BlockDecompression {
    pub(crate) fn new(max_block_bytes: usize) -> Self {
        Self {
            limit: max_block_bytes,
            #[cfg(feature = "zstd")]
            zstd: None,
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
        }
    }
}
