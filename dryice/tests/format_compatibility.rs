//! Compatibility with bytes produced by the unmodified v0.4.0 writer.

use dryice::{Bytes8Key, DryIceError, DryIceReader, DryIceWriter, SeqRecord, SeqRecordLike};

#[cfg(any(not(feature = "zstd"), not(feature = "lz4"), not(feature = "snappy")))]
use dryice::Compression;

// Generated using v0.4.0, raw codecs, and Bytes8Key. Do not regenerate this
// fixture with the current writer: it is an independent compatibility oracle.
const LEGACY: &[u8] = include_bytes!("fixtures/legacy-keyed-v1.dryice");

#[test]
fn omitted_sequence_rejection_leaves_writer_reusable() {
    let record =
        SeqRecord::new(b"bad".to_vec(), b"ACGT".to_vec(), b"!!!!".to_vec()).expect("valid record");
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .omit_sequence()
        .build()
        .expect("writer");
    assert!(writer.write_record(&record).is_err());
    let empty = SeqRecord::new(b"empty".to_vec(), Vec::new(), Vec::new()).expect("empty record");
    writer
        .write_record(&empty)
        .expect("reusable after preflight error");
    let bytes = writer.finish().expect("finish");
    let mut reader = DryIceReader::builder()
        .inner(bytes.as_slice())
        .omit_sequence()
        .build()
        .expect("reader");
    assert!(reader.next_record().expect("empty row"));
    assert_eq!(reader.name(), b"empty");
    assert_eq!(reader.sequence(), b"");
    assert!(!reader.next_record().expect("end"));
}

#[test]
fn uncompressed_output_matches_v040_and_legacy_file_reads() {
    let record = SeqRecord::new(b"legacy".to_vec(), b"ACNT".to_vec(), b"!I#$".to_vec())
        .expect("valid record");
    let key = Bytes8Key(*b"legacy01");
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .bytes8_key()
        .build()
        .expect("writer should build");
    writer.write_record_with_key(&record, &key).expect("write");
    assert_eq!(writer.finish().expect("finish"), LEGACY);

    let mut reader = DryIceReader::with_bytes8_key(LEGACY).expect("legacy reader");
    assert!(reader.next_record().expect("legacy record"));
    assert_eq!(reader.name(), b"legacy");
    assert_eq!(reader.sequence(), b"ACNT");
    assert_eq!(reader.quality(), b"!I#$");
    assert_eq!(reader.record_key().expect("legacy key"), key);
    assert!(!reader.next_record().expect("clean end"));
}

fn version_two(representation: u8) -> Vec<u8> {
    let mut bytes = LEGACY[..160].to_vec();
    bytes[4..6].copy_from_slice(&2_u16.to_le_bytes());
    for logical_len in [6_u64, 4, 4] {
        bytes.push(representation);
        bytes.extend_from_slice(&[0; 7]);
        bytes.extend_from_slice(&logical_len.to_le_bytes());
    }
    bytes.extend_from_slice(&LEGACY[160..]);
    bytes
}

#[test]
fn raw_v2_sections_can_be_read_without_a_compressor() {
    let bytes = version_two(0);
    let mut reader = DryIceReader::with_bytes8_key(bytes.as_slice()).expect("open v2");
    assert!(reader.next_record().expect("raw v2 row"));
    assert_eq!(reader.name(), b"legacy");
    assert_eq!(reader.sequence(), b"ACNT");
    assert_eq!(reader.quality(), b"!I#$");
}

#[test]
fn key_only_scan_does_not_validate_or_decode_field_frames() {
    // Structurally valid metadata, intentionally invalid compressed payloads.
    // A key scan does not certify the integrity of unselected fields.
    for (format, available) in [
        (1, cfg!(feature = "zstd")),
        (2, cfg!(feature = "lz4")),
        (3, cfg!(feature = "snappy")),
    ] {
        let bytes = version_two(format);
        let mut reader = DryIceReader::with_bytes8_key(bytes.as_slice()).expect("open v2");
        assert_eq!(
            reader.next_key().expect("raw key"),
            Some(Bytes8Key(*b"legacy01"))
        );
        assert_eq!(reader.next_key().expect("end"), None);

        let mut reader = DryIceReader::new(bytes.as_slice()).expect("open v2");
        let error = reader
            .next_record()
            .expect_err("selected frame must not pass");
        if available {
            assert!(matches!(error, DryIceError::CompressionFailure));
        } else {
            assert!(matches!(
                error,
                DryIceError::UnsupportedCompression { format: id } if id == format
            ));
        }
        assert!(matches!(
            reader.next_record(),
            Err(DryIceError::OperationFailed)
        ));
    }
}

#[test]
fn unknown_representations_are_rejected_even_for_keys() {
    let bytes = version_two(255);
    let mut reader = DryIceReader::with_bytes8_key(bytes.as_slice()).expect("open v2");
    assert!(matches!(
        reader.next_key(),
        Err(DryIceError::UnsupportedCompression { format: 255 })
    ));
}

#[cfg(any(not(feature = "zstd"), not(feature = "lz4"), not(feature = "snappy")))]
#[test]
fn unavailable_writer_backend_fails_at_construction() {
    let unavailable = [
        #[cfg(not(feature = "zstd"))]
        (Compression::Zstd, 1),
        #[cfg(not(feature = "lz4"))]
        (Compression::Lz4, 2),
        #[cfg(not(feature = "snappy"))]
        (Compression::Snappy, 3),
    ];
    for (compression, format) in unavailable {
        let result = DryIceWriter::builder()
            .inner(Vec::new())
            .compression(compression)
            .build();
        assert!(matches!(
            result,
            Err(DryIceError::UnsupportedCompression { format: id }) if id == format
        ));
    }
}
