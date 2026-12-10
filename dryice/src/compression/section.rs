//! Shared section storage, contracts, and failure lifecycle.

use crate::error::DryIceError;

/// The exact representation stored for one field section.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum SectionFormat {
    #[default]
    Raw = 0,
    Zstd = 1,
    Lz4 = 2,
    Snappy = 3,
}

impl SectionFormat {
    pub(crate) fn from_id(id: u8) -> Result<Self, DryIceError> {
        match id {
            0 => Ok(Self::Raw),
            1 => Ok(Self::Zstd),
            2 => Ok(Self::Lz4),
            3 => Ok(Self::Snappy),
            _ => Err(DryIceError::UnsupportedCompression { format: id }),
        }
    }

    pub(crate) fn id(self) -> u8 {
        match self {
            Self::Raw => 0,
            Self::Zstd => 1,
            Self::Lz4 => 2,
            Self::Snappy => 3,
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
            SectionFormat::Zstd | SectionFormat::Lz4 | SectionFormat::Snappy => &self.compressed,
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
            SectionFormat::Zstd | SectionFormat::Lz4 | SectionFormat::Snappy => &self.encoded,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.stored.clear();
        self.encoded.clear();
        self.logical_len = 0;
    }
}

pub(super) fn check_limit(actual: usize, limit: usize) -> Result<(), DryIceError> {
    if actual > limit {
        return Err(DryIceError::BlockLimitExceeded {
            limit,
            actual: actual as u64,
        });
    }
    Ok(())
}

#[cfg(any(feature = "zstd", feature = "lz4", feature = "snappy"))]
pub(super) trait SectionEncode: Sized {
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

#[cfg(any(feature = "zstd", feature = "lz4", feature = "snappy"))]
pub(super) trait SectionDecode: Sized {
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

#[cfg(any(feature = "zstd", feature = "lz4", feature = "snappy"))]
pub(super) struct SectionEncoder<B: SectionEncode> {
    backend: B,
    limit: usize,
    retired: bool,
}

#[cfg(any(feature = "zstd", feature = "lz4", feature = "snappy"))]
impl<B: SectionEncode> SectionEncoder<B> {
    pub(super) fn new(options: B::Options, limit: usize) -> Result<Self, DryIceError> {
        Ok(Self {
            backend: B::new(options)?,
            limit,
            retired: false,
        })
    }

    pub(super) fn encode(
        &mut self,
        section: &mut SectionBuffers,
    ) -> Result<SectionEncoding, DryIceError> {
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

#[cfg(any(feature = "zstd", feature = "lz4", feature = "snappy"))]
pub(super) struct SectionDecoder<B: SectionDecode> {
    backend: B,
    limit: usize,
    retired: bool,
}

#[cfg(any(feature = "zstd", feature = "lz4", feature = "snappy"))]
impl<B: SectionDecode> SectionDecoder<B> {
    pub(super) fn new(options: B::Options, limit: usize) -> Result<Self, DryIceError> {
        Ok(Self {
            backend: B::new(options)?,
            limit,
            retired: false,
        })
    }

    pub(super) fn decode(&mut self, section: &mut ReadSection) -> Result<(), DryIceError> {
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
