//! Reusable standard framed Snappy encoder and decoder.

use std::io::{Cursor, Read, Write};
use std::mem::swap;

use snap::read::FrameDecoder;
use snap::write::FrameEncoder;

use super::section::{ReadSection, SectionBuffers, SectionDecode, SectionEncode, SectionFormat};
use super::snappy_frame::{self, IDENTIFIER};
use crate::error::DryIceError;

pub(super) struct SnappyEncodeOptions;
pub(super) struct SnappyEncodeContext {
    encoder: FrameEncoder<Vec<u8>>,
    wrote_section: bool,
}
pub(super) struct SnappyEncoder(Option<SnappyEncodeContext>);

impl SectionEncode for SnappyEncoder {
    type Options = SnappyEncodeOptions;
    type Context = SnappyEncodeContext;
    const FORMAT: SectionFormat = SectionFormat::Snappy;

    fn create_context(_: Self::Options) -> Result<Self::Context, DryIceError> {
        Ok(SnappyEncodeContext {
            encoder: FrameEncoder::new(Vec::new()),
            wrote_section: false,
        })
    }

    fn from_context(context: Self::Context) -> Self {
        Self(Some(context))
    }

    fn encode(&mut self, section: &mut SectionBuffers) -> Result<(), DryIceError> {
        let context = self.0.as_mut().ok_or(DryIceError::OperationFailed)?;
        if context.wrote_section {
            section.compressed.extend_from_slice(IDENTIFIER);
        }
        swap(context.encoder.get_mut(), &mut section.compressed);
        let result = context
            .encoder
            .write_all(&section.encoded)
            .and_then(|()| context.encoder.flush());
        swap(context.encoder.get_mut(), &mut section.compressed);
        if result.is_err() {
            section.compressed.clear();
            self.0 = None;
            return Err(DryIceError::CompressionFailure);
        }
        context.wrote_section = true;
        Ok(())
    }
}

pub(super) struct SnappyDecodeOptions;
pub(super) struct SnappyDecodeContext(FrameDecoder<Cursor<Vec<u8>>>);
pub(super) struct SnappyDecoder(Option<SnappyDecodeContext>);

impl SectionDecode for SnappyDecoder {
    type Options = SnappyDecodeOptions;
    type Context = SnappyDecodeContext;
    const FORMAT: SectionFormat = SectionFormat::Snappy;

    fn create_context(_: Self::Options) -> Result<Self::Context, DryIceError> {
        Ok(SnappyDecodeContext(FrameDecoder::new(Cursor::new(
            Vec::new(),
        ))))
    }

    fn from_context(context: Self::Context) -> Self {
        Self(Some(context))
    }

    fn decode(&mut self, section: &mut ReadSection) -> Result<(), DryIceError> {
        snappy_frame::validate(&section.stored, section.logical_len)?;
        let decoder = &mut self.0.as_mut().ok_or(DryIceError::OperationFailed)?.0;
        swap(decoder.get_mut().get_mut(), &mut section.stored);
        decoder.get_mut().set_position(0);
        section.encoded.resize(section.logical_len, 0);
        let mut extra = [0; 1];
        let result = decoder
            .read_exact(&mut section.encoded)
            .and_then(|()| decoder.read(&mut extra))
            .is_ok_and(|n| {
                n == 0 && decoder.get_ref().position() == decoder.get_ref().get_ref().len() as u64
            });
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
    fn reused_contexts_emit_independent_streams_and_reject_corruption() {
        let mut encoder = SnappyEncoder::new(SnappyEncodeOptions).expect("encoder");
        let mut decoder = SnappyDecoder::new(SnappyDecodeOptions).expect("decoder");
        for len in [1, 262_267, 8192, 1, 131_072] {
            let mut section = SectionBuffers {
                encoded: vec![42; len],
                ..SectionBuffers::default()
            };
            encoder.encode(&mut section).expect("encode");
            let mut read = ReadSection {
                stored: section.compressed,
                logical_len: len,
                ..ReadSection::default()
            };
            decoder.decode(&mut read).expect("decode");
            assert_eq!(read.encoded, section.encoded);
            read.stored.extend_from_slice(IDENTIFIER);
            assert!(snappy_frame::validate(&read.stored, len).is_err());
        }
    }

    #[test]
    fn malformed_chunks_and_bad_crc_are_rejected() {
        let mut encoder = SnappyEncoder::new(SnappyEncodeOptions).expect("encoder");
        let mut section = SectionBuffers {
            encoded: vec![7; 100],
            ..SectionBuffers::default()
        };
        encoder.encode(&mut section).expect("encode");
        let frame = section.compressed;
        assert!(snappy_frame::validate(&frame[..frame.len() - 1], 100).is_err());
        assert!(snappy_frame::validate(&frame, 99).is_err());
        let mut unsupported = frame.clone();
        unsupported[10] = 0x80;
        assert!(snappy_frame::validate(&unsupported, 100).is_err());
        let mut bad_crc = frame;
        bad_crc[14] ^= 1;
        let mut read = ReadSection {
            stored: bad_crc.clone(),
            logical_len: 100,
            ..ReadSection::default()
        };
        let mut decoder = SnappyDecoder::new(SnappyDecodeOptions).expect("decoder");
        assert!(decoder.decode(&mut read).is_err());
        assert_eq!(read.encoded, []);
        assert_eq!(read.stored, bad_crc);
        assert!(decoder.decode(&mut read).is_err());
    }
}
