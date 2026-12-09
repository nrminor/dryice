//! Reusable pure-Rust Zstd contexts for independent section frames.

use super::section::{ReadSection, SectionBuffers, SectionDecode, SectionEncode, SectionFormat};
use crate::error::DryIceError;

pub(super) struct ZstdEncodeOptions(zstd_rs::CompressionConfig);

impl ZstdEncodeOptions {
    pub(super) fn fast() -> Self {
        Self(zstd_rs::CompressionConfig::FAST)
    }

    fn create_context(self) -> Result<ZstdEncodeContext, DryIceError> {
        zstd_rs::Compressor::new(self.0)
            .map(ZstdEncodeContext)
            .map_err(|_| DryIceError::CompressionFailure)
    }
}

pub(super) struct ZstdEncodeContext(zstd_rs::Compressor);
pub(super) struct ZstdEncoder(Option<ZstdEncodeContext>);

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

pub(super) struct ZstdDecodeOptions;

impl ZstdDecodeContext {
    fn new() -> Self {
        Self(zstd_rs::Decompressor::new())
    }
}

pub(super) struct ZstdDecodeContext(zstd_rs::Decompressor);
pub(super) struct ZstdDecoder(Option<ZstdDecodeContext>);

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
