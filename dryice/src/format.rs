//! On-disk binary format definitions for `dryice` files.
//!
//! This module defines the constants, serialization, and deserialization
//! logic for the file header and block header. All integer fields in the
//! format are little-endian.

use std::io::{Read, Write};

use crate::{
    block::header::{BlockHeader, ByteRange},
    compression::{SectionEncoding, SectionFormat},
    error::DryIceError,
};

/// Magic bytes at the start of every `dryice` file.
pub(crate) const MAGIC: [u8; 4] = *b"DRYI";

/// Legacy major version retained for uncompressed writer output.
pub(crate) const VERSION_MAJOR: u16 = 1;

/// Minor version emitted by writers for either supported major version.
pub(crate) const VERSION_MINOR: u16 = 0;

/// Total size of the file header in bytes.
pub(crate) const FILE_HEADER_SIZE: usize = 8;

/// Size of the legacy block header, also the shared prefix of a v2 header.
pub(crate) const BLOCK_HEADER_SIZE: usize = 152;

/// Total size of a v2 block header, including field representation descriptors.
///
/// All ranges address stored payload bytes. Layout:
/// ```text
/// [4 bytes]  record_count          u32 le
/// [16 bytes] sequence_codec_tag    [u8; 16]
/// [16 bytes] quality_codec_tag     [u8; 16]
/// [16 bytes] name_codec_tag        [u8; 16]
/// [1 byte]   has_record_key        u8
/// [1 byte]   reserved              u8
/// [2 bytes]  record_key_width      u16 le
/// [16 bytes] record_key_tag        [u8; 16]
/// [16 bytes] index range           offset u64 le + len u64 le
/// [16 bytes] names range           offset u64 le + len u64 le
/// [16 bytes] sequences range       offset u64 le + len u64 le
/// [16 bytes] qualities range       offset u64 le + len u64 le
/// [16 bytes] record_keys range     offset u64 le + len u64 le
/// [16 bytes] names descriptor      representation u8 + reserved [u8; 7] + logical_len u64 le
/// [16 bytes] sequences descriptor  representation u8 + reserved [u8; 7] + logical_len u64 le
/// [16 bytes] qualities descriptor  representation u8 + reserved [u8; 7] + logical_len u64 le
/// ```
pub(crate) const V2_BLOCK_HEADER_SIZE: usize = 200;

pub(crate) fn block_header_size(version: u16) -> usize {
    if version == 2 {
        V2_BLOCK_HEADER_SIZE
    } else {
        BLOCK_HEADER_SIZE
    }
}

fn validate_version(version: u16) -> Result<(), DryIceError> {
    if matches!(version, VERSION_MAJOR | 2) {
        Ok(())
    } else {
        Err(DryIceError::UnsupportedFormatVersion {
            version: u32::from(version),
        })
    }
}

/// Write the file header to the given writer.
pub(crate) fn write_file_header<W: Write>(writer: &mut W, version: u16) -> Result<(), DryIceError> {
    validate_version(version)?;
    let mut buf = [0u8; FILE_HEADER_SIZE];
    buf[0..4].copy_from_slice(&MAGIC);
    buf[4..6].copy_from_slice(&version.to_le_bytes());
    buf[6..8].copy_from_slice(&VERSION_MINOR.to_le_bytes());
    writer.write_all(&buf)?;
    Ok(())
}

/// Read and validate the file header from the given reader.
pub(crate) fn read_file_header<R: Read>(reader: &mut R) -> Result<(u16, u16), DryIceError> {
    let mut buf = [0u8; FILE_HEADER_SIZE];
    reader.read_exact(&mut buf)?;

    if buf[0..4] != MAGIC {
        return Err(DryIceError::InvalidMagic);
    }

    let major = u16::from_le_bytes([buf[4], buf[5]]);
    let minor = u16::from_le_bytes([buf[6], buf[7]]);

    if !matches!(major, 1 | 2) || (major == 2 && minor != 0) {
        return Err(DryIceError::UnsupportedFormatVersion {
            version: u32::from(major),
        });
    }

    Ok((major, minor))
}

fn write_byte_range(buf: &mut [u8], range: ByteRange) {
    buf[0..8].copy_from_slice(&range.offset.to_le_bytes());
    buf[8..16].copy_from_slice(&range.len.to_le_bytes());
}

fn write_optional_byte_range(buf: &mut [u8], range: Option<ByteRange>) {
    let r = range.unwrap_or(ByteRange { offset: 0, len: 0 });
    write_byte_range(buf, r);
}

fn read_byte_range(buf: &[u8]) -> ByteRange {
    let offset = u64::from_le_bytes([
        buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
    ]);
    let len = u64::from_le_bytes([
        buf[8], buf[9], buf[10], buf[11], buf[12], buf[13], buf[14], buf[15],
    ]);
    ByteRange { offset, len }
}

fn read_tag16(buf: &[u8]) -> [u8; 16] {
    buf[0..16]
        .try_into()
        .expect("tag slice should have length 16")
}

/// Write a block header to the given writer.
pub(crate) fn write_block_header<W: Write>(
    writer: &mut W,
    header: &BlockHeader,
    version: u16,
) -> Result<(), DryIceError> {
    validate_version(version)?;
    let mut buf = [0u8; V2_BLOCK_HEADER_SIZE];

    buf[0..4].copy_from_slice(&header.record_count.to_le_bytes());
    buf[4..20].copy_from_slice(&header.sequence_codec_tag);
    buf[20..36].copy_from_slice(&header.quality_codec_tag);
    buf[36..52].copy_from_slice(&header.name_codec_tag);
    buf[52] = u8::from(header.record_keys.is_some());
    buf[53] = 0; // reserved
    buf[54..56].copy_from_slice(&header.record_key_width.to_le_bytes());
    buf[56..72].copy_from_slice(&header.record_key_tag);

    write_byte_range(&mut buf[72..88], header.index);
    write_optional_byte_range(&mut buf[88..104], header.names);
    write_byte_range(&mut buf[104..120], header.sequences);
    write_optional_byte_range(&mut buf[120..136], header.qualities);
    write_optional_byte_range(&mut buf[136..152], header.record_keys);

    if version == 2 {
        for (i, encoding) in header.encodings.iter().enumerate() {
            let start = BLOCK_HEADER_SIZE + i * 16;
            buf[start] = encoding.format.id();
            buf[start + 8..start + 16].copy_from_slice(&encoding.logical_len.to_le_bytes());
        }
    }
    writer.write_all(&buf[..block_header_size(version)])?;
    Ok(())
}

/// Read a block header from the given reader.
pub(crate) fn read_block_header<R: Read>(
    reader: &mut R,
    version: u16,
) -> Result<Option<BlockHeader>, DryIceError> {
    validate_version(version)?;
    let mut buf = [0u8; V2_BLOCK_HEADER_SIZE];

    loop {
        match reader.read(&mut buf[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {},
            Err(e) => return Err(DryIceError::Io(e)),
        }
    }
    reader
        .read_exact(&mut buf[1..block_header_size(version)])
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                DryIceError::CorruptBlockHeader {
                    message: "truncated block header",
                }
            } else {
                DryIceError::Io(e)
            }
        })?;

    parse_block_header(&buf[..block_header_size(version)], version).map(Some)
}

/// Parse an exactly sized block header, shared by all transports.
pub(crate) fn parse_block_header(buf: &[u8], version: u16) -> Result<BlockHeader, DryIceError> {
    validate_version(version)?;
    if buf.len() != block_header_size(version) {
        return Err(DryIceError::CorruptBlockHeader {
            message: "invalid block header length",
        });
    }
    let record_count = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let sequence_codec_tag = read_tag16(&buf[4..20]);
    let quality_codec_tag = read_tag16(&buf[20..36]);
    let name_codec_tag = read_tag16(&buf[36..52]);
    if version == 2 && (buf[52] > 1 || buf[53] != 0) {
        return Err(DryIceError::CorruptBlockLayout {
            message: "invalid key flag or reserved byte",
        });
    }
    let has_record_key = buf[52] != 0;
    // buf[53] is reserved
    let record_key_width = u16::from_le_bytes([buf[54], buf[55]]);
    let record_key_tag = read_tag16(&buf[56..72]);

    let index = read_byte_range(&buf[72..88]);
    let names_range = read_byte_range(&buf[88..104]);
    let sequences = read_byte_range(&buf[104..120]);
    let qualities_range = read_byte_range(&buf[120..136]);
    let record_keys_range = read_byte_range(&buf[136..152]);

    let omitted = ByteRange { offset: 0, len: 0 };
    if (name_codec_tag == *b"dryi:name:omittd" && names_range != omitted)
        || (quality_codec_tag == *b"dryi:qual:omittd" && qualities_range != omitted)
        || (!has_record_key && record_keys_range != omitted)
    {
        return Err(DryIceError::CorruptBlockLayout {
            message: "nonzero omitted section range",
        });
    }
    let names = if name_codec_tag == *b"dryi:name:omittd" {
        None
    } else {
        Some(names_range)
    };

    let qualities = if quality_codec_tag == *b"dryi:qual:omittd" {
        None
    } else {
        Some(qualities_range)
    };

    let record_keys = if has_record_key {
        Some(record_keys_range)
    } else {
        None
    };

    let mut encodings = [SectionEncoding::default(); 3];
    if version == 1 {
        for (encoding, range) in encodings
            .iter_mut()
            .zip([names, Some(sequences), qualities])
        {
            encoding.logical_len = range.map_or(0, |r| r.len);
        }
    } else {
        for (i, encoding) in encodings.iter_mut().enumerate() {
            let start = BLOCK_HEADER_SIZE + i * 16;
            if buf[start + 1..start + 8].iter().any(|&byte| byte != 0) {
                return Err(DryIceError::CorruptBlockLayout {
                    message: "nonzero section descriptor reserved bytes",
                });
            }
            encoding.format = SectionFormat::from_id(buf[start])?;
            encoding.logical_len = u64::from_le_bytes(
                buf[start + 8..start + 16]
                    .try_into()
                    .expect("descriptor length"),
            );
        }
    }
    Ok(BlockHeader {
        record_count,
        sequence_codec_tag,
        quality_codec_tag,
        name_codec_tag,
        record_key_width,
        record_key_tag,
        index,
        names,
        sequences,
        qualities,
        record_keys,
        encodings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_header_round_trip() {
        let mut buf = Vec::new();
        write_file_header(&mut buf, 1).expect("write should succeed");
        assert_eq!(buf.len(), FILE_HEADER_SIZE);

        let (major, minor) = read_file_header(&mut buf.as_slice()).expect("read should succeed");
        assert_eq!(major, VERSION_MAJOR);
        assert_eq!(minor, VERSION_MINOR);
    }

    #[test]
    fn file_header_rejects_bad_magic() {
        let buf = b"NOPE\x01\x00\x00\x00";
        let result = read_file_header(&mut buf.as_slice());
        assert!(matches!(result, Err(DryIceError::InvalidMagic)));
    }

    #[test]
    fn block_header_round_trip() {
        let header = BlockHeader {
            record_count: 42,
            sequence_codec_tag: *b"dryi:seq:2b-exct",
            quality_codec_tag: *b"dryi:qual:binned",
            name_codec_tag: *b"dryi:name:raw!!!",
            record_key_width: 16,
            record_key_tag: *b"dryi:bytes16:key",
            index: ByteRange {
                offset: 0,
                len: 100,
            },
            names: Some(ByteRange {
                offset: 100,
                len: 200,
            }),
            sequences: ByteRange {
                offset: 300,
                len: 400,
            },
            qualities: Some(ByteRange {
                offset: 700,
                len: 400,
            }),
            record_keys: Some(ByteRange {
                offset: 1100,
                len: 84,
            }),
            encodings: [SectionEncoding::default(); 3],
        };

        let mut buf = Vec::new();
        write_block_header(&mut buf, &header, 1).expect("write should succeed");
        assert_eq!(buf.len(), BLOCK_HEADER_SIZE);

        let parsed = read_block_header(&mut buf.as_slice(), 1)
            .expect("read should succeed")
            .expect("should not be EOF");

        assert_eq!(parsed.record_count, header.record_count);
        assert_eq!(parsed.sequence_codec_tag, header.sequence_codec_tag);
        assert_eq!(parsed.quality_codec_tag, header.quality_codec_tag);
        assert_eq!(parsed.name_codec_tag, header.name_codec_tag);
        assert_eq!(parsed.record_key_width, header.record_key_width);
        assert_eq!(parsed.record_key_tag, header.record_key_tag);
        assert_eq!(parsed.index, header.index);
        assert_eq!(parsed.names, header.names);
        assert_eq!(parsed.sequences, header.sequences);
        assert_eq!(parsed.qualities, header.qualities);
        assert_eq!(parsed.record_keys, header.record_keys);
    }

    #[test]
    fn block_header_round_trip_with_omitted_sections() {
        let header = BlockHeader {
            record_count: 10,
            sequence_codec_tag: *b"dryi:seq:raw-asc",
            quality_codec_tag: *b"dryi:qual:omittd",
            name_codec_tag: *b"dryi:name:omittd",
            record_key_width: 0,
            record_key_tag: [0; 16],
            index: ByteRange { offset: 0, len: 50 },
            names: None,
            sequences: ByteRange {
                offset: 50,
                len: 100,
            },
            qualities: None,
            record_keys: None,
            encodings: [SectionEncoding::default(); 3],
        };

        let mut buf = Vec::new();
        write_block_header(&mut buf, &header, 1).expect("write should succeed");

        let parsed = read_block_header(&mut buf.as_slice(), 1)
            .expect("read should succeed")
            .expect("should not be EOF");

        assert_eq!(parsed.record_count, 10);
        assert_eq!(parsed.name_codec_tag, *b"dryi:name:omittd");
        assert_eq!(parsed.quality_codec_tag, *b"dryi:qual:omittd");
        assert_eq!(parsed.record_key_width, 0);
        assert!(parsed.names.is_none());
        assert!(parsed.qualities.is_none());
        assert!(parsed.record_keys.is_none());
    }

    #[test]
    fn block_header_eof_returns_none() {
        let buf: &[u8] = &[];
        let result = read_block_header(&mut &*buf, 1).expect("should not error on clean EOF");
        assert!(result.is_none());
    }

    #[test]
    fn reader_rejects_record_count_inconsistent_with_index_before_payload_read() {
        let mut bytes = Vec::new();
        write_file_header(&mut bytes, 1).expect("header");
        let header = BlockHeader {
            record_count: u32::MAX,
            sequence_codec_tag: *b"dryi:seq:raw-asc",
            quality_codec_tag: *b"dryi:qual:raw!!!",
            name_codec_tag: *b"dryi:name:raw!!!",
            record_key_width: 0,
            record_key_tag: [0; 16],
            index: ByteRange { offset: 0, len: 0 },
            names: Some(ByteRange { offset: 0, len: 0 }),
            sequences: ByteRange { offset: 0, len: 0 },
            qualities: Some(ByteRange { offset: 0, len: 0 }),
            record_keys: None,
            encodings: [SectionEncoding::default(); 3],
        };
        write_block_header(&mut bytes, &header, 1).expect("block header");
        let mut reader = crate::DryIceReader::new(bytes.as_slice()).expect("reader");
        assert!(matches!(
            reader.next_record(),
            Err(DryIceError::CorruptBlockLayout { .. })
        ));
    }
    #[test]
    fn v2_round_trip_and_structural_validation() {
        let header = BlockHeader {
            record_count: 1,
            sequence_codec_tag: *b"dryi:seq:raw-asc",
            quality_codec_tag: *b"dryi:qual:omittd",
            name_codec_tag: *b"dryi:name:raw!!!",
            record_key_width: 0,
            record_key_tag: [0; 16],
            index: ByteRange { offset: 0, len: 24 },
            names: Some(ByteRange { offset: 24, len: 0 }),
            sequences: ByteRange { offset: 24, len: 5 },
            qualities: None,
            record_keys: None,
            encodings: [
                SectionEncoding::default(),
                SectionEncoding {
                    format: SectionFormat::Zstd,
                    logical_len: 10,
                },
                SectionEncoding::default(),
            ],
        };
        let mut bytes = Vec::new();
        write_block_header(&mut bytes, &header, 2).expect("write v2 header");
        assert_eq!(bytes.len(), V2_BLOCK_HEADER_SIZE);
        let parsed = parse_block_header(&bytes, 2).expect("parse v2 header");
        assert_eq!(parsed.names, header.names);
        assert_eq!(parsed.encodings[1].logical_len, 10);
        assert_eq!(parsed.validate_layout(34).expect("valid layout"), 29);
        assert!(matches!(
            parsed.validate_layout(33),
            Err(DryIceError::BlockLimitExceeded { .. })
        ));
        bytes[BLOCK_HEADER_SIZE + 1] = 1;
        assert!(parse_block_header(&bytes, 2).is_err());
        bytes[BLOCK_HEADER_SIZE + 1] = 0;
        bytes[BLOCK_HEADER_SIZE] = 99;
        assert!(parse_block_header(&bytes, 2).is_err());
    }

    #[test]
    fn v2_header_truncation_and_version_rules() {
        let mut file = Vec::new();
        write_file_header(&mut file, 2).expect("write file header");
        assert_eq!(
            read_file_header(&mut file.as_slice()).expect("read file header"),
            (2, 0)
        );
        file[6] = 1;
        assert!(matches!(
            read_file_header(&mut file.as_slice()),
            Err(DryIceError::UnsupportedFormatVersion { .. })
        ));
        let bytes = [0u8; V2_BLOCK_HEADER_SIZE];
        for len in 1..V2_BLOCK_HEADER_SIZE {
            assert!(matches!(
                read_block_header(&mut &bytes[..len], 2),
                Err(DryIceError::CorruptBlockHeader { .. })
            ));
        }
        assert!(
            read_block_header(&mut &bytes[..0], 2)
                .expect("clean EOF")
                .is_none()
        );
    }
}
