//! Reusable LZ4 frame encoder and decoder.

use std::io::{Cursor, Read, Write};
use std::mem::swap;

use lz4_flex::frame::{BlockMode, BlockSize, FrameDecoder, FrameEncoder, FrameInfo};

use super::lz4_frame::{self, Layout};
use super::section::{ReadSection, SectionBuffers, SectionDecode, SectionEncode, SectionFormat};
use crate::error::DryIceError;

pub(super) struct Lz4EncodeOptions(FrameInfo);

impl Lz4EncodeOptions {
    pub(super) fn standard() -> Self {
        Self(
            FrameInfo::new()
                .block_size(BlockSize::Max64KB)
                .block_mode(BlockMode::Independent)
                .content_checksum(true),
        )
    }
}

pub(super) struct Lz4EncodeContext(FrameEncoder<Vec<u8>>);
pub(super) struct Lz4Encoder(Option<Lz4EncodeContext>);

impl SectionEncode for Lz4Encoder {
    type Options = Lz4EncodeOptions;
    type Context = Lz4EncodeContext;
    const FORMAT: SectionFormat = SectionFormat::Lz4;

    fn create_context(options: Self::Options) -> Result<Self::Context, DryIceError> {
        Ok(Lz4EncodeContext(FrameEncoder::with_frame_info(
            options.0,
            Vec::new(),
        )))
    }

    fn from_context(context: Self::Context) -> Self {
        Self(Some(context))
    }

    fn encode(&mut self, section: &mut SectionBuffers) -> Result<(), DryIceError> {
        let encoder = &mut self.0.as_mut().ok_or(DryIceError::OperationFailed)?.0;
        swap(encoder.get_mut(), &mut section.compressed);
        let result = encoder
            .write_all(&section.encoded)
            .and_then(|()| encoder.try_finish().map_err(std::io::Error::other));
        swap(encoder.get_mut(), &mut section.compressed);
        if result.is_err() {
            section.compressed.clear();
            self.0 = None;
            return Err(DryIceError::CompressionFailure);
        }
        Ok(())
    }
}

pub(super) struct Lz4DecodeOptions;
pub(super) struct Lz4DecodeContext {
    decoder: FrameDecoder<Cursor<Vec<u8>>>,
    layout: Option<Layout>,
}
pub(super) struct Lz4Decoder(Option<Lz4DecodeContext>);

impl SectionDecode for Lz4Decoder {
    type Options = Lz4DecodeOptions;
    type Context = Lz4DecodeContext;
    const FORMAT: SectionFormat = SectionFormat::Lz4;

    fn create_context(_: Self::Options) -> Result<Self::Context, DryIceError> {
        Ok(Lz4DecodeContext {
            decoder: FrameDecoder::new(Cursor::new(Vec::new())),
            layout: None,
        })
    }

    fn from_context(context: Self::Context) -> Self {
        Self(Some(context))
    }

    fn decode(&mut self, section: &mut ReadSection) -> Result<(), DryIceError> {
        let layout = lz4_frame::validate(&section.stored, section.logical_len)?;
        let context = self.0.as_mut().ok_or(DryIceError::OperationFailed)?;
        if context.layout.is_some_and(|previous| previous != layout) {
            context.decoder = FrameDecoder::new(Cursor::new(Vec::new()));
        }
        context.layout = Some(layout);
        let decoder = &mut context.decoder;
        swap(decoder.get_mut().get_mut(), &mut section.stored);
        decoder.get_mut().set_position(0);
        section.encoded.resize(section.logical_len, 0);
        let mut written = 0;
        let mut extra = [0u8; 1];
        let result = loop {
            let before = decoder.get_ref().position();
            let target = if written < section.logical_len {
                &mut section.encoded[written..]
            } else {
                &mut extra[..]
            };
            match decoder.read(target) {
                Ok(n) if written == section.logical_len && n != 0 => break false,
                Ok(n) if n != 0 => written += n,
                Ok(_)
                    if decoder.get_ref().position() == decoder.get_ref().get_ref().len() as u64 =>
                {
                    break written == section.logical_len;
                },
                Ok(_) if decoder.get_ref().position() > before => {},
                _ => break false,
            }
        };
        swap(decoder.get_mut().get_mut(), &mut section.stored);
        if !result {
            section.encoded.clear();
            self.0 = None;
            return Err(DryIceError::CompressionFailure);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reused_context_handles_empty_interior_block_and_rejects_missing_marker() {
        let mut encoder =
            Lz4Encoder::new(Lz4EncodeOptions::standard()).expect("create LZ4 encoder");
        let mut decoder = Lz4Decoder::new(Lz4DecodeOptions).expect("create LZ4 decoder");
        let mut section = SectionBuffers::default();
        for len in [1, 140_000, 19] {
            section.encoded = vec![b'A'; len];
            section.compressed.clear();
            encoder.encode(&mut section).expect("encode LZ4 section");
            let marker = section.compressed.len() - 8;
            section.compressed.splice(marker..marker, [0, 0, 0, 128]);
            let mut read = ReadSection {
                stored: section.compressed.clone(),
                logical_len: len,
                ..ReadSection::default()
            };
            decoder.decode(&mut read).expect("decode LZ4 section");
            assert_eq!(read.encoded, section.encoded);
            read.stored.drain(marker + 4..marker + 8);
            assert!(lz4_frame::validate(&read.stored, len).is_err());
        }
    }
}
