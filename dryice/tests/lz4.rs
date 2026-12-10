//! Framed LZ4 interoperability at the public container boundary.
#![cfg(feature = "lz4")]

use std::io::{Read, Write};

#[cfg(feature = "async")]
use dryice::AsyncDryIceReader;
#[cfg(feature = "mmap")]
use dryice::MmapDryIceReader;
use dryice::fields::{Name, Sequence};
use dryice::{
    Bytes8Key, Compression, DryIceError, DryIceReader, DryIceWriter, SeqRecord, SeqRecordLike,
};
use lz4_flex::frame::{BlockMode, BlockSize, FrameDecoder, FrameEncoder, FrameInfo};

// V2: 8-byte file header, 200-byte block header, then payload-relative ranges.
const PAYLOAD: usize = 208;
const NAMES: usize = 88;
const SEQUENCES: usize = 104;
const QUALITIES: usize = 120;

fn u64_at(bytes: &[u8], at: usize) -> usize {
    usize::try_from(u64::from_le_bytes(
        bytes[at..at + 8].try_into().expect("u64"),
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
        b"fixture name".to_vec(),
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
        .compression(Compression::Lz4)
        .target_block_records(1)
        .build()
        .expect("LZ4 writer");
    for record in records {
        writer.write_record(record).expect("write record");
    }
    writer.finish().expect("finish frames")
}

fn assert_record(actual: &impl SeqRecordLike, expected: &SeqRecord) {
    assert_eq!(actual.name(), expected.name());
    assert_eq!(actual.sequence(), expected.sequence());
    assert_eq!(actual.quality(), expected.quality());
}

fn frame_info(size: BlockSize, mode: BlockMode, checksums: bool) -> FrameInfo {
    FrameInfo::new()
        .block_size(size)
        .block_mode(mode)
        .block_checksums(checksums)
        .content_checksum(checksums)
        .content_size(None)
}

fn encode(bytes: &[u8], info: FrameInfo) -> Vec<u8> {
    let mut encoder = FrameEncoder::with_frame_info(info, Vec::new());
    encoder.write_all(bytes).expect("upstream encode");
    encoder.finish().expect("upstream finish")
}

#[test]
fn lz4_writer_reader_round_trip_and_upstream_section_interoperability() {
    let records = [record(131_101), record(65_537), record(0)];
    let bytes = spill(&records);
    assert_eq!(&bytes[..8], b"DRYI\x02\x00\x00\x00");
    for (i, expected) in [
        records[0].name(),
        records[0].sequence(),
        records[0].quality(),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(bytes[8 + 152 + i * 16], 2, "LZ4 wire representation");
        let frame = &bytes[section(&bytes, [NAMES, SEQUENCES, QUALITIES][i])];
        assert_eq!(&frame[..4], &[4, 34, 77, 24], "standard frame magic");
        assert_eq!(
            frame[4] & 0x24,
            0x24,
            "independent blocks and content checksum"
        );
        assert_eq!(frame[5] & 0x70, 0x40, "64 KiB blocks");
        let mut output = Vec::new();
        let mut decoder = FrameDecoder::new(frame);
        decoder
            .read_to_end(&mut output)
            .expect("upstream decoder accepts writer output");
        assert_eq!(output, expected);
        assert_eq!(decoder.into_inner().len(), 0, "one exact frame");
    }
    let mut reader = DryIceReader::new(bytes.as_slice()).expect("open container");
    for expected in &records {
        assert!(reader.next_record().expect("decode frame"));
        assert_record(&reader, expected);
    }
    assert!(!reader.next_record().expect("clean EOF"));
}

#[cfg(feature = "async")]
#[tokio::test]
async fn lz4_async_writer_and_sync_async_readers_preserve_multichunk_blocks() {
    let records = [record(131_101), record(65_537), record(0)];
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .compression(Compression::Lz4)
        .target_block_records(1)
        .build_async()
        .expect("async writer");
    for expected in &records {
        writer.write_record(expected).await.expect("async write");
    }
    let bytes = writer.finish().await.expect("async finish");
    let mut sync = DryIceReader::new(bytes.as_slice()).expect("sync reader");
    let mut asynchronous = AsyncDryIceReader::new(bytes.as_slice())
        .await
        .expect("async reader");
    for expected in &records {
        assert!(sync.next_record().expect("sync record"));
        assert_record(&sync, expected);
        assert!(asynchronous.next_record().await.expect("async record"));
        assert_record(&asynchronous, expected);
    }
    assert!(!sync.next_record().expect("sync EOF"));
    assert!(!asynchronous.next_record().await.expect("async EOF"));
}

#[cfg(feature = "mmap")]
#[test]
fn lz4_mmap_reader_preserves_multichunk_blocks() {
    let records = [record(131_101), record(65_537), record(0)];
    let mut file = tempfile::NamedTempFile::new().expect("temporary file");
    file.write_all(&spill(&records)).expect("persist frames");
    file.flush().expect("flush");
    let mut reader = MmapDryIceReader::open(file.as_file()).expect("mmap reader");
    for expected in &records {
        assert!(reader.next_record().expect("mmap record"));
        assert_record(&reader, expected);
    }
    assert!(!reader.next_record().expect("mmap EOF"));
}

#[test]
fn external_standard_frame_layouts_and_changing_decoder_capacities_are_supported() {
    let expected = record(131_101);
    for size in [
        BlockSize::Max64KB,
        BlockSize::Max256KB,
        BlockSize::Max1MB,
        BlockSize::Max4MB,
    ] {
        for mode in [BlockMode::Independent, BlockMode::Linked] {
            for block_checksum in [false, true] {
                for content_checksum in [false, true] {
                    let info = frame_info(size, mode, false)
                        .block_checksums(block_checksum)
                        .content_checksum(content_checksum)
                        .content_size(Some(expected.sequence().len() as u64));
                    let mut first = spill(std::slice::from_ref(&expected));
                    replace_section(&mut first, SEQUENCES, &encode(expected.sequence(), info));
                    // A subsequent smaller independent frame must not reuse incompatible capacity.
                    first.extend_from_slice(&spill(std::slice::from_ref(&expected))[8..]);
                    let mut reader = DryIceReader::new(first.as_slice()).expect("valid container");
                    for _ in 0..2 {
                        assert!(
                            reader
                                .next_record()
                                .expect("decode external layout then native layout")
                        );
                        assert_record(&reader, &expected);
                    }
                    assert!(!reader.next_record().expect("EOF"));
                }
            }
        }
    }
}

fn malformed_frames() -> Vec<(&'static str, Vec<u8>)> {
    let plain = b"fixture name";
    let frame = encode(
        plain,
        frame_info(BlockSize::Max64KB, BlockMode::Independent, false),
    );
    assert_eq!(&frame[frame.len() - 4..], &[0; 4], "no-checksum end marker");
    let mut empty_instead_of_end = frame.clone();
    let last = empty_instead_of_end.len() - 1;
    empty_instead_of_end[last] = 0x80;
    let mut trailing = frame.clone();
    trailing.push(0);
    let mut concatenated = frame.clone();
    concatenated.extend_from_slice(&frame);
    let mut checked = encode(
        plain,
        frame_info(BlockSize::Max64KB, BlockMode::Independent, true),
    );
    let mut bad_content = checked.clone();
    let last = bad_content.len() - 1;
    bad_content[last] ^= 1;
    // No content size: seven-byte frame header, four-byte block length, block, checksum.
    let block_len =
        u32::from_le_bytes(checked[7..11].try_into().expect("block size")) & 0x7fff_ffff;
    checked[11 + block_len as usize] ^= 1;
    vec![
        ("missing end marker", frame[..frame.len() - 4].to_vec()),
        (
            "empty raw block instead of end marker",
            empty_instead_of_end,
        ),
        ("trailing garbage", trailing),
        ("concatenated frames", concatenated),
        ("content checksum", bad_content),
        ("block checksum", checked),
        ("skippable frame", vec![0x50, 0x2a, 0x4d, 0x18, 0, 0, 0, 0]),
        ("legacy frame", vec![2, 33, 76, 24, 0, 0, 0, 0]),
    ]
}

fn assert_names_rejected(bytes: &[u8], case: &str) {
    let mut reader = DryIceReader::builder()
        .inner(bytes)
        .select(Name)
        .build()
        .expect("valid ranges");
    for _ in 0..3 {
        assert!(
            reader.next_record().is_err(),
            "{case}: decoder failure must persist"
        );
    }
    let mut sequence = DryIceReader::builder()
        .inner(bytes)
        .select(Sequence)
        .build()
        .expect("valid ranges");
    assert_eq!(
        sequence
            .next_record()
            .expect("unrelated field is isolated")
            .expect("one record")
            .sequence(),
        record(280).sequence(),
        "{case}"
    );
    assert!(sequence.next_record().expect("EOF").is_none());
}

#[test]
fn every_section_prefix_is_rejected_after_repairing_container_ranges() {
    let original = spill(&[record(280)]);
    let frame = &original[section(&original, NAMES)];
    // Zero stored bytes are rejected by container invariants before codec dispatch.
    let mut empty = original.clone();
    replace_section(&mut empty, NAMES, &[]);
    let mut reader = DryIceReader::new(empty.as_slice()).expect("file header");
    assert!(reader.next_record().is_err(), "empty compressed section");
    for cut in 1..frame.len() {
        let mut bytes = original.clone();
        replace_section(&mut bytes, NAMES, &frame[..cut]);
        assert_names_rejected(&bytes, &format!("prefix {cut}"));
    }
}

#[test]
fn nonexact_or_checksum_corrupt_frames_fail_without_decoding_unselected_sections() {
    let original = spill(&[record(280)]);
    for (case, frame) in malformed_frames() {
        let mut bytes = original.clone();
        replace_section(&mut bytes, NAMES, &frame);
        assert_names_rejected(&bytes, case);
    }
    for logical in [11, 13] {
        let mut bytes = original.clone();
        put_u64(&mut bytes, 8 + 160, logical);
        assert_names_rejected(&bytes, "nonexact logical length");
    }
}

#[test]
fn valid_empty_interior_raw_block_is_not_an_end_marker() {
    let expected = record(280);
    let mut frame = encode(
        expected.name(),
        frame_info(BlockSize::Max64KB, BlockMode::Independent, false),
    );
    // Header is seven bytes. An empty raw block has bit 31 set; EndMark is exactly zero.
    frame.splice(7..7, [0, 0, 0, 0x80]);
    let mut bytes = spill(std::slice::from_ref(&expected));
    replace_section(&mut bytes, NAMES, &frame);
    let mut reader = DryIceReader::new(bytes.as_slice()).expect("open container");
    assert!(
        reader
            .next_record()
            .expect("empty raw block is valid interior progress")
    );
    assert_record(&reader, &expected);
    assert!(!reader.next_record().expect("EOF"));
}

#[test]
fn key_only_read_ignores_corrupt_fields_and_full_read_cannot_skip_to_later_block() {
    let expected = record(280);
    let keys = [Bytes8Key(*b"firstkey"), Bytes8Key(*b"otherkey")];
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .bytes8_key()
        .compression(Compression::Lz4)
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
        bytes[range.start] ^= 0xff;
    }
    let mut keys_only = DryIceReader::with_bytes8_key(bytes.as_slice()).expect("keyed reader");
    for key in keys {
        assert_eq!(keys_only.next_key().expect("no field decoding"), Some(key));
    }
    assert_eq!(keys_only.next_key().expect("EOF"), None);
    let mut full = DryIceReader::with_bytes8_key(bytes.as_slice()).expect("full reader");
    assert!(full.next_record().is_err());
    assert!(
        full.next_record().is_err(),
        "must not return second valid block"
    );
    assert!(
        full.next_key().is_err(),
        "projection change must not undo fail-stop"
    );
}

#[cfg(feature = "async")]
#[tokio::test]
async fn malformed_frames_retire_async_reader() {
    for (case, frame) in malformed_frames() {
        let mut bytes = spill(&[record(280)]);
        replace_section(&mut bytes, NAMES, &frame);
        let mut reader = AsyncDryIceReader::new(bytes.as_slice())
            .await
            .expect("metadata");
        assert!(reader.next_record().await.is_err(), "{case}");
        assert!(reader.next_record().await.is_err(), "{case}: fail-stop");
    }
}

#[cfg(feature = "mmap")]
#[test]
fn malformed_frames_retire_mmap_reader() {
    for (case, frame) in malformed_frames() {
        let mut bytes = spill(&[record(280)]);
        replace_section(&mut bytes, NAMES, &frame);
        let mut file = tempfile::NamedTempFile::new().expect("temporary file");
        file.write_all(&bytes).expect("persist");
        file.flush().expect("flush");
        let mut reader = MmapDryIceReader::open(file.as_file()).expect("metadata");
        assert!(reader.next_record().is_err(), "{case}");
        assert!(reader.next_record().is_err(), "{case}: fail-stop");
    }
}

#[test]
fn logical_and_stored_block_limits_are_inclusive_and_independent() {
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
        assert!(matches!(smaller.next_record(),
            Err(DryIceError::BlockLimitExceeded { actual, .. }) if actual == cap as u64));
        let mut writer = DryIceWriter::builder()
            .inner(Vec::new())
            .compression(Compression::Lz4)
            .max_block_bytes(cap)
            .build()
            .expect("inclusive writer cap");
        writer
            .write_record(&expected)
            .expect("logical equality fits");
        assert_eq!(writer.finish().expect("stored equality fits"), baseline);
        let mut smaller = DryIceWriter::builder()
            .inner(Vec::new())
            .compression(Compression::Lz4)
            .max_block_bytes(cap - 1)
            .build()
            .expect("smaller writer cap");
        if logical >= stored {
            assert!(matches!(smaller.write_record(&expected),
                Err(DryIceError::BlockLimitExceeded { actual, .. }) if actual == logical as u64));
        } else {
            smaller
                .write_record(&expected)
                .expect("logical payload fits");
            assert!(matches!(smaller.finish(),
                Err(DryIceError::BlockLimitExceeded { actual, .. }) if actual == stored as u64));
        }
    }
}
