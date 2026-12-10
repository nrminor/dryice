//! Standard framed Snappy interoperability through the public container API.
#![cfg(feature = "snappy")]

use std::io::{Read, Write};

#[cfg(feature = "async")]
use dryice::AsyncDryIceReader;
#[cfg(feature = "mmap")]
use dryice::MmapDryIceReader;
use dryice::fields::{Name, Sequence};
use dryice::{
    Bytes8Key, Compression, DryIceError, DryIceReader, DryIceWriter, SeqRecord, SeqRecordLike,
};
use snap::read::FrameDecoder;
use snap::write::FrameEncoder;

const PAYLOAD: usize = 208;
const NAMES: usize = 88;
const SEQUENCES: usize = 104;
const QUALITIES: usize = 120;
const MAGIC: &[u8] = b"\xff\x06\x00\x00sNaPpY";

fn u64_at(bytes: &[u8], at: usize) -> usize {
    usize::try_from(u64::from_le_bytes(
        bytes[at..at + 8].try_into().expect("wire u64"),
    ))
    .expect("fixture offset fits usize")
}

fn put_u64(bytes: &mut [u8], at: usize, value: usize) {
    bytes[at..at + 8].copy_from_slice(&u64::try_from(value).expect("wire u64").to_le_bytes());
}

fn section(bytes: &[u8], field: usize) -> std::ops::Range<usize> {
    let start = PAYLOAD + u64_at(bytes, 8 + field);
    start..start + u64_at(bytes, 16 + field)
}

fn replace_section(bytes: &mut Vec<u8>, field: usize, frame: &[u8]) {
    let old = section(bytes, field);
    let old_len = old.len();
    bytes.splice(old, frame.iter().copied());
    put_u64(bytes, 16 + field, frame.len());
    for later in [NAMES, SEQUENCES, QUALITIES, 136] {
        if later > field && u64_at(bytes, 16 + later) != 0 {
            let offset = u64_at(bytes, 8 + later);
            put_u64(bytes, 8 + later, offset - old_len + frame.len());
        }
    }
}

fn record(len: usize) -> SeqRecord {
    SeqRecord::new(
        if len == 0 {
            Vec::new()
        } else {
            b"fixture name".to_vec()
        },
        (0..len)
            .map(|i| b"ACGTRYSWKMBDHVN"[(i * 7 + i / 101) % 15])
            .collect(),
        (0..len)
            .map(|i| b'!' + u8::try_from((i * 13 + i / 71) % 41).expect("quality"))
            .collect(),
    )
    .expect("valid IUPAC record")
}

fn spill(records: &[SeqRecord]) -> Vec<u8> {
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .compression(Compression::Snappy)
        .target_block_records(1)
        .build()
        .expect("Snappy writer");
    for record in records {
        writer.write_record(record).expect("write record");
    }
    writer.finish().expect("finish streams")
}

fn assert_record(actual: &impl SeqRecordLike, expected: &SeqRecord) {
    assert_eq!(actual.name(), expected.name());
    assert_eq!(actual.sequence(), expected.sequence());
    assert_eq!(actual.quality(), expected.quality());
}

#[test]
fn writer_sections_are_independent_standard_streams_after_empty_and_multichunk_sections() {
    let records = records();
    let bytes = spill(&records);
    assert_eq!(&bytes[..8], b"DRYI\x02\x00\x00\x00");
    let mut block = 8;
    for expected in &records {
        let mut end = block + 200;
        for (i, plain) in [expected.name(), expected.sequence(), expected.quality()]
            .into_iter()
            .enumerate()
        {
            let field = [NAMES, SEQUENCES, QUALITIES][i];
            let start = block + 200 + u64_at(&bytes, block + field);
            let stored = u64_at(&bytes, block + field + 8);
            end = end.max(start + stored);
            let stream = &bytes[start..start + stored];
            if plain.is_empty() {
                assert!(stream.is_empty(), "empty sections bypass Snappy");
                continue;
            }
            assert_eq!(bytes[block + 152 + i * 16], 3, "Snappy wire id");
            assert_eq!(&stream[..10], MAGIC);
            let mut at = 10;
            let mut chunks = 0;
            while at < stream.len() {
                assert!(
                    matches!(stream[at], 0 | 1),
                    "only data chunks after identifier"
                );
                let size = usize::from(stream[at + 1])
                    | (usize::from(stream[at + 2]) << 8)
                    | (usize::from(stream[at + 3]) << 16);
                assert!(size >= 4, "native CRC occupies four bytes");
                let data = &stream[at + 8..at + 4 + size];
                let decoded = if stream[at] == 0 {
                    snap::raw::decompress_len(data).expect("Snappy block header")
                } else {
                    data.len()
                };
                assert!(decoded <= 65_536, "standard maximum decoded chunk");
                at += 4 + size;
                chunks += 1;
            }
            assert_eq!(at, stream.len(), "no partial trailing header");
            if plain.len() > 65_536 {
                assert!(chunks > 1);
            }
            let mut decoder = FrameDecoder::new(stream);
            let mut output = Vec::new();
            decoder
                .read_to_end(&mut output)
                .expect("fresh upstream decoder validates CRCs");
            assert_eq!(output, plain);
            assert!(decoder.into_inner().is_empty(), "whole section consumed");
        }
        block = end;
    }
    assert_eq!(block, bytes.len());
    let mut reader = DryIceReader::new(bytes.as_slice()).expect("open Snappy container");
    for expected in &records {
        assert!(reader.next_record().expect("decode Snappy section"));
        assert_record(&reader, expected);
    }
    assert!(!reader.next_record().expect("EOF"));
}

fn records() -> Vec<SeqRecord> {
    [0, 17, 0, 131_101, 65_537, 1]
        .into_iter()
        .map(record)
        .collect()
}

fn encode(plain: &[u8]) -> Vec<u8> {
    let mut encoder = FrameEncoder::new(Vec::new());
    encoder.write_all(plain).expect("upstream encode");
    encoder.into_inner().expect("flush upstream stream")
}

#[test]
fn upstream_read_and_write_encoders_interoperate_with_reused_decoder_buffers() {
    let expected = record(131_101);
    let mut bytes = spill(std::slice::from_ref(&expected));
    let empty_chunk = [1, 4, 0, 0, 0xd8, 0xea, 0x82, 0xa2];
    let mut names = encode(expected.name());
    names.splice(10..10, empty_chunk);
    names.extend_from_slice(&empty_chunk);
    let mut decoded = Vec::new();
    let mut stock = FrameDecoder::new(names.as_slice());
    stock
        .read_to_end(&mut decoded)
        .expect("stock decoder accepts empty chunks before and after data");
    assert_eq!(decoded, expected.name());
    assert!(
        stock.into_inner().is_empty(),
        "stock decoder consumes trailing empty chunk"
    );
    replace_section(&mut bytes, NAMES, &names);
    replace_section(&mut bytes, SEQUENCES, &encode(expected.sequence()));
    let mut read_encoded = Vec::new();
    snap::read::FrameEncoder::new(expected.quality())
        .read_to_end(&mut read_encoded)
        .expect("upstream read encoder");
    replace_section(&mut bytes, QUALITIES, &read_encoded);
    bytes.extend_from_slice(&spill(&[record(1)])[8..]);
    let mut reader = DryIceReader::new(bytes.as_slice()).expect("container");
    for record in [expected, record(1)] {
        assert!(
            reader
                .next_record()
                .expect("external then smaller native stream")
        );
        assert_record(&reader, &record);
    }
    assert!(!reader.next_record().expect("EOF"));
    let sequences = section(&bytes, SEQUENCES);
    assert_eq!(
        bytes[sequences.start + 10],
        0,
        "fixture exercises compressed chunks"
    );
    bytes[sequences.start + 14] ^= 1;
    let mut reader = DryIceReader::new(bytes.as_slice()).expect("metadata");
    assert!(
        reader.next_record().is_err(),
        "compressed chunk CRC is checked"
    );
}

fn malformed_frames() -> Vec<(&'static str, Vec<u8>)> {
    let frame = encode(b"fixture name");
    let mut bad_crc = frame.clone();
    bad_crc[14] ^= 1;
    let mut cases = vec![
        ("wrong native CRC", bad_crc),
        ("missing identifier", frame[10..].to_vec()),
    ];
    // Padding, skippable chunks, and repeated identifiers can be legal Snappy;
    // dryice deliberately accepts only a single identifier followed by data.
    for (case, suffix) in [
        ("partial chunk header", vec![0]),
        ("padding", vec![0xfe, 0, 0, 0]),
        ("skippable", vec![0x80, 0, 0, 0]),
        ("reserved unskippable", vec![2, 0, 0, 0]),
        ("repeated identifier", MAGIC.to_vec()),
        ("concatenated streams", frame.clone()),
        (
            "zero-output chunk with wrong CRC",
            vec![1, 4, 0, 0, 0, 0, 0, 0],
        ),
        (
            "invalid compressed preamble",
            vec![0, 5, 0, 0, 0, 0, 0, 0, 0x80],
        ),
    ] {
        let mut stream = frame.clone();
        stream.extend_from_slice(&suffix);
        cases.push((case, stream));
    }
    let mut oversized = MAGIC.to_vec();
    // Compressed-block preamble claims 2^32-1 bytes despite a tiny logical
    // length and 1024-byte reader cap: reject before growing the output.
    oversized.extend_from_slice(&[0, 9, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0x0f]);
    cases.push(("huge first compressed chunk", oversized));
    for raw in [
        vec![0x80],
        vec![0x80; 2],
        vec![0x80; 3],
        vec![0x80; 4],
        vec![12, 2],
    ] {
        // Last fixture declares exactly twelve decoded bytes, but its copy tag
        // lacks an offset: preflight length checks cannot replace decompression.
        let mut stream = MAGIC.to_vec();
        stream.extend_from_slice(&[
            0,
            u8::try_from(4 + raw.len()).expect("tiny chunk"),
            0,
            0,
            0,
            0,
            0,
            0,
        ]);
        stream.extend_from_slice(&raw);
        let mut stock = FrameDecoder::new(stream.as_slice());
        assert!(
            stock.read_to_end(&mut Vec::new()).is_err(),
            "stock decoder rejects malformed compressed body"
        );
        cases.push(("invalid raw varint or compressed body", stream));
    }
    cases
}

fn assert_names_rejected(bytes: &[u8], case: &str) {
    let mut names = DryIceReader::builder()
        .inner(bytes)
        .select(Name)
        .max_block_bytes(1024)
        .build()
        .expect("metadata");
    for _ in 0..3 {
        assert!(names.next_record().is_err(), "{case}: persistent failure");
    }
    let mut sequence = DryIceReader::builder()
        .inner(bytes)
        .select(Sequence)
        .build()
        .expect("metadata");
    assert_eq!(
        sequence
            .next_record()
            .expect("unselected corruption is isolated")
            .expect("one record")
            .sequence(),
        record(280).sequence(),
        "{case}"
    );
    assert!(sequence.next_record().expect("EOF").is_none());
}

#[test]
fn every_incomplete_section_prefix_is_rejected_with_valid_container_ranges() {
    let original = spill(&[record(280)]);
    let frame = &original[section(&original, NAMES)];
    for cut in 0..frame.len() {
        let mut bytes = original.clone();
        replace_section(&mut bytes, NAMES, &frame[..cut]);
        if cut == 0 {
            let mut reader = DryIceReader::new(bytes.as_slice()).expect("file header");
            assert!(reader.next_record().is_err(), "empty compressed section");
        } else {
            assert_names_rejected(&bytes, &format!("prefix {cut}"));
        }
    }
}

#[test]
fn checksum_nonexact_stream_and_logical_size_errors_are_isolated_and_fail_stop() {
    let original = spill(&[record(280)]);
    for (case, frame) in malformed_frames() {
        let mut bytes = original.clone();
        replace_section(&mut bytes, NAMES, &frame);
        assert_names_rejected(&bytes, case);
    }
    for logical in [11, 13] {
        let mut bytes = original.clone();
        put_u64(&mut bytes, 168, logical);
        assert_names_rejected(&bytes, "declared logical size mismatch");
    }
    let mut bytes = original;
    let qualities = section(&bytes, QUALITIES);
    bytes[qualities.start] ^= 1;
    let mut names = DryIceReader::builder()
        .inner(bytes.as_slice())
        .select(Name)
        .build()
        .expect("metadata");
    assert_eq!(
        names
            .next_record()
            .expect("unselected qualities")
            .expect("record")
            .name(),
        b"fixture name"
    );
    assert!(names.next_record().expect("EOF").is_none());
}

#[test]
fn key_only_projection_skips_corrupt_fields_but_cannot_revive_failed_reader() {
    let expected = record(280);
    let keys = [Bytes8Key(*b"firstkey"), Bytes8Key(*b"otherkey")];
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .bytes8_key()
        .compression(Compression::Snappy)
        .target_block_records(1)
        .build()
        .expect("keyed writer");
    for key in &keys {
        writer
            .write_record_with_key(&expected, key)
            .expect("write keyed record");
    }
    let mut bytes = writer.finish().expect("finish");
    for field in [NAMES, SEQUENCES, QUALITIES] {
        let range = section(&bytes, field);
        bytes[range.start] ^= 1;
    }
    let mut reader = DryIceReader::with_bytes8_key(bytes.as_slice()).expect("key reader");
    for key in keys {
        assert_eq!(reader.next_key().expect("skip fields"), Some(key));
    }
    assert_eq!(reader.next_key().expect("EOF"), None);
    let mut reader = DryIceReader::with_bytes8_key(bytes.as_slice()).expect("full reader");
    assert!(reader.next_record().is_err());
    assert!(
        reader.next_record().is_err(),
        "cannot skip to valid second block"
    );
    assert!(
        reader.next_key().is_err(),
        "cannot change projection to revive reader"
    );
}

#[cfg(feature = "async")]
#[tokio::test]
async fn async_writer_and_sync_async_readers_preserve_multiblock_multichunk_records() {
    let records = records();
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .compression(Compression::Snappy)
        .target_block_records(1)
        .build_async()
        .expect("async writer");
    for expected in &records {
        writer.write_record(expected).await.expect("async write");
    }
    let asynchronous = writer.finish().await.expect("async finish");
    assert_eq!(
        asynchronous,
        spill(&records),
        "sync and async streams agree"
    );
    let mut reader = AsyncDryIceReader::new(asynchronous.as_slice())
        .await
        .expect("async reader");
    for expected in &records {
        assert!(reader.next_record().await.expect("async record"));
        assert_record(&reader, expected);
    }
    assert!(!reader.next_record().await.expect("async EOF"));
    for (case, frame) in malformed_frames() {
        let mut bytes = spill(&[record(280)]);
        replace_section(&mut bytes, NAMES, &frame);
        bytes.extend_from_slice(&spill(&[record(1)])[8..]);
        let mut reader = AsyncDryIceReader::new(bytes.as_slice())
            .await
            .expect("metadata");
        assert!(reader.next_record().await.is_err(), "{case}");
        assert!(
            reader.next_record().await.is_err(),
            "{case}: cannot return valid later block"
        );
    }
}

#[cfg(feature = "mmap")]
#[test]
fn mmap_preserves_multiblock_multichunk_records_and_retires_after_corruption() {
    let records = records();
    let mut fixtures = vec![("round trip", spill(&records))];
    for (case, frame) in malformed_frames() {
        let mut bytes = spill(&[record(280)]);
        replace_section(&mut bytes, NAMES, &frame);
        bytes.extend_from_slice(&spill(&[record(1)])[8..]);
        fixtures.push((case, bytes));
    }
    for (case, bytes) in fixtures {
        let mut file = tempfile::NamedTempFile::new().expect("temporary file");
        file.write_all(&bytes).expect("persist");
        file.flush().expect("flush");
        let mut reader = MmapDryIceReader::open(file.as_file()).expect("mmap reader");
        if case == "round trip" {
            for expected in &records {
                assert!(reader.next_record().expect("mmap record"));
                assert_record(&reader, expected);
            }
            assert!(!reader.next_record().expect("EOF"));
        } else {
            assert!(reader.next_record().is_err(), "{case}");
            assert!(
                reader.next_record().is_err(),
                "{case}: cannot return valid later block"
            );
        }
    }
}

#[test]
fn logical_and_stored_block_caps_are_independently_inclusive() {
    for expected in [record(280), record(1)] {
        let baseline = spill(std::slice::from_ref(&expected));
        let logical =
            24 + expected.name().len() + expected.sequence().len() + expected.quality().len();
        let stored = baseline.len() - PAYLOAD;
        let cap = logical.max(stored);
        let mut reader = DryIceReader::builder()
            .inner(baseline.as_slice())
            .max_block_bytes(cap)
            .build()
            .expect("inclusive cap");
        assert!(reader.next_record().expect("equality allowed"));
        assert_record(&reader, &expected);
        let mut smaller = DryIceReader::builder()
            .inner(baseline.as_slice())
            .max_block_bytes(cap - 1)
            .build()
            .expect("smaller cap");
        assert!(
            matches!(smaller.next_record(), Err(DryIceError::BlockLimitExceeded { actual, .. }) if actual == cap as u64)
        );
        let mut writer = DryIceWriter::builder()
            .inner(Vec::new())
            .compression(Compression::Snappy)
            .max_block_bytes(cap)
            .build()
            .expect("inclusive writer cap");
        writer.write_record(&expected).expect("logical fits");
        assert_eq!(writer.finish().expect("stored fits"), baseline);
        let mut smaller = DryIceWriter::builder()
            .inner(Vec::new())
            .compression(Compression::Snappy)
            .max_block_bytes(cap - 1)
            .build()
            .expect("smaller writer cap");
        if logical >= stored {
            assert!(
                matches!(smaller.write_record(&expected), Err(DryIceError::BlockLimitExceeded { actual, .. }) if actual == logical as u64)
            );
        } else {
            smaller.write_record(&expected).expect("logical fits");
            assert!(
                matches!(smaller.finish(), Err(DryIceError::BlockLimitExceeded { actual, .. }) if actual == stored as u64)
            );
        }
    }
}
