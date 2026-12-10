//! Native compressed spills through the public writer/reader interface.

#![cfg(feature = "zstd")]

use std::io::{self, Write};
#[cfg(feature = "async")]
use std::{
    future::Future,
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};
#[cfg(feature = "async")]
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[cfg(feature = "async")]
use dryice::AsyncDryIceReader;
#[cfg(feature = "mmap")]
use dryice::MmapDryIceReader;
use dryice::fields::{Name, Sequence};
use dryice::{
    Bytes8Key, Compression, DryIceError, DryIceReader, DryIceWriter, SeqRecord, SeqRecordLike,
};

#[cfg(any(feature = "async", feature = "mmap"))]
use dryice::{RawAsciiCodec, RawNameCodec, RawQualityCodec};

#[test]
fn compressed_sections_round_trip_across_blocks() {
    let records = [
        SeqRecord::new(b"first".to_vec(), b"ACGT".repeat(128), vec![b'!'; 512])
            .expect("valid record"),
        SeqRecord::new(b"second".to_vec(), b"NNRY".repeat(32), vec![b'I'; 128])
            .expect("valid record"),
        SeqRecord::new(Vec::new(), b"TGCA".to_vec(), b"#$%&".to_vec()).expect("valid record"),
    ];
    let mut bytes = Vec::new();
    let mut writer = DryIceWriter::builder()
        .inner(&mut bytes)
        .compression(Compression::Zstd)
        .target_block_records(1)
        .build()
        .expect("compressor should initialize");
    for record in &records {
        writer.write_record(record).expect("write should succeed");
    }
    writer.finish().expect("finish should succeed");

    assert_eq!(&bytes[..8], b"DRYI\x02\x00\x00\x00");

    let mut reader = DryIceReader::new(bytes.as_slice()).expect("reader should open");
    for record in &records {
        assert!(reader.next_record().expect("record should decode"));
        assert_eq!(reader.name(), record.name());
        assert_eq!(reader.sequence(), record.sequence());
        assert_eq!(reader.quality(), record.quality());
    }
    assert!(!reader.next_record().expect("clean end of file"));
}

#[cfg(feature = "async")]
fn varied_records() -> Vec<SeqRecord> {
    [1, 65_537, 131_101]
        .into_iter()
        .enumerate()
        .map(|(i, len)| {
            SeqRecord::new(
                format!("read_{i} description with spaces").into_bytes(),
                (0..len).map(|j| b"ACGTRYSWKMBDHVN"[j % 15]).collect(),
                (b'!'..b'I').cycle().take(len).collect(),
            )
            .expect("valid IUPAC record")
        })
        .collect()
}

fn assert_record(actual: &impl SeqRecordLike, expected: &SeqRecord) {
    assert_eq!(actual.name(), expected.name());
    assert_eq!(actual.sequence(), expected.sequence());
    assert_eq!(actual.quality(), expected.quality());
}

#[cfg(feature = "async")]
#[tokio::test]
async fn compressed_async_writer_sync_and_mmap_readers_preserve_multiple_blocks() {
    let records = varied_records();
    let mut bytes = Vec::new();
    let mut writer = DryIceWriter::builder()
        .inner(&mut bytes)
        .compression(Compression::Zstd)
        .target_block_records(1)
        .build_async()
        .expect("build async compressor");
    for record in &records {
        writer
            .write_record(record)
            .await
            .expect("write compressed record");
    }
    writer.finish().await.expect("finish async writer");

    let mut sync = DryIceReader::new(bytes.as_slice()).expect("open sync reader");
    for record in &records {
        assert!(sync.next_record().expect("read compressed block"));
        assert_record(&sync, record);
    }
    assert!(!sync.next_record().expect("clean EOF"));

    #[cfg(feature = "mmap")]
    {
        let mut file = tempfile::NamedTempFile::new().expect("temporary file");
        file.write_all(&bytes).expect("persist compressed bytes");
        file.flush().expect("flush compressed bytes");
        let mut mmap = MmapDryIceReader::open(file.as_file()).expect("open mmap reader");
        for record in &records {
            assert!(mmap.next_record().expect("read compressed mmap block"));
            assert_record(&mmap, record);
        }
        assert!(!mmap.next_record().expect("clean mmap EOF"));
    }
}

#[cfg(feature = "async")]
#[tokio::test]
async fn compressed_sync_writer_async_reader_preserves_multiple_blocks() {
    let records = varied_records();
    let mut bytes = Vec::new();
    let mut writer = DryIceWriter::builder()
        .inner(&mut bytes)
        .compression(Compression::Zstd)
        .target_block_records(1)
        .build()
        .expect("build sync compressor");
    for record in &records {
        writer
            .write_record(record)
            .expect("write compressed record");
    }
    writer.finish().expect("finish sync writer");
    let mut reader = AsyncDryIceReader::new(bytes.as_slice())
        .await
        .expect("open async reader");
    for record in &records {
        assert!(
            reader
                .next_record()
                .await
                .expect("read compressed async block")
        );
        assert_record(&reader, record);
    }
    assert!(!reader.next_record().await.expect("clean async EOF"));
}

// V2 wire contract: 8-byte file header, 200-byte block header, then payload.
// Range entries contain a payload-relative offset and stored length (u64 LE).
const FILE_HEADER: usize = 8;
const V2_HEADER: usize = 200;
const RANGE_NAMES: usize = 88;
const RANGE_SEQUENCES: usize = 104;
const RANGE_QUALITIES: usize = 120;

fn wire_u64(bytes: &[u8], offset: usize) -> usize {
    usize::try_from(u64::from_le_bytes(
        bytes[offset..offset + 8].try_into().expect("u64 bytes"),
    ))
    .expect("fixture offset fits usize")
}

fn set_wire_u64(bytes: &mut [u8], offset: usize, value: usize) {
    bytes[offset..offset + 8]
        .copy_from_slice(&u64::try_from(value).expect("wire u64").to_le_bytes());
}

fn stored_range(bytes: &[u8], range: usize) -> std::ops::Range<usize> {
    let start = FILE_HEADER + V2_HEADER + wire_u64(bytes, FILE_HEADER + range);
    start..start + wire_u64(bytes, FILE_HEADER + range + 8)
}

fn compressed_fixture() -> Vec<u8> {
    let record = SeqRecord::new(
        b"fixture name".to_vec(),
        b"ACGTRYN".repeat(40),
        vec![b'I'; 280],
    )
    .expect("valid record");
    let mut bytes = Vec::new();
    let mut writer = DryIceWriter::builder()
        .inner(&mut bytes)
        .compression(Compression::Zstd)
        .build()
        .expect("build compressed writer");
    writer.write_record(&record).expect("write fixture");
    writer.finish().expect("finish fixture");
    bytes
}

#[test]
fn selected_sequence_ignores_corrupt_compressed_names_but_required_name_rejects_it() {
    let mut bytes = compressed_fixture();
    let names = stored_range(&bytes, RANGE_NAMES);
    bytes[names.start] ^= 0xff; // Invalid frame magic, with header/ranges left intact.
    let mut sequence = DryIceReader::builder()
        .inner(bytes.as_slice())
        .select(Sequence)
        .build()
        .expect("valid container metadata");
    {
        let record = sequence
            .next_record()
            .expect("unselected names are not decoded")
            .expect("one record");
        assert_eq!(record.sequence(), b"ACGTRYN".repeat(40));
    }
    assert!(sequence.next_record().expect("clean EOF").is_none());
    let mut names = DryIceReader::builder()
        .inner(bytes.as_slice())
        .select(Name)
        .build()
        .expect("valid container metadata");
    assert!(
        names.next_record().is_err(),
        "required malformed frame must fail"
    );
}

fn replace_names_frame(bytes: &mut Vec<u8>, replacement: &[u8]) {
    let old = stored_range(bytes, RANGE_NAMES);
    let old_len = old.len();
    bytes.splice(old, replacement.iter().copied());
    set_wire_u64(bytes, FILE_HEADER + RANGE_NAMES + 8, replacement.len());
    for range in [RANGE_SEQUENCES, RANGE_QUALITIES] {
        let offset = wire_u64(bytes, FILE_HEADER + range);
        set_wire_u64(
            bytes,
            FILE_HEADER + range,
            offset - old_len + replacement.len(),
        );
    }
}

fn nonexact_names_fixtures() -> Vec<(&'static str, Vec<u8>)> {
    let original = compressed_fixture();
    let frame = original[stored_range(&original, RANGE_NAMES)].to_vec();
    let mut trailing = frame.clone();
    trailing.push(0);
    let mut concatenated = frame.clone();
    concatenated.extend_from_slice(&frame);
    let mut fixtures = Vec::new();
    for (case, replacement) in [
        ("trailing byte", trailing),
        ("concatenated frame", concatenated),
        ("skippable frame", vec![0x50, 0x2a, 0x4d, 0x18, 0, 0, 0, 0]),
        ("truncated frame", frame[..frame.len() - 1].to_vec()),
    ] {
        let mut bytes = original.clone();
        replace_names_frame(&mut bytes, &replacement);
        fixtures.push((case, bytes));
    }
    for (case, logical) in [("short logical length", 11), ("long logical length", 13)] {
        let mut bytes = original.clone();
        set_wire_u64(&mut bytes, FILE_HEADER + 152 + 8, logical);
        fixtures.push((case, bytes));
    }
    fixtures
}

#[test]
fn required_compressed_field_rejects_nonexact_frames_and_logical_length_mismatch() {
    for (case, bytes) in nonexact_names_fixtures() {
        let mut reader = DryIceReader::new(bytes.as_slice()).expect("valid container metadata");
        assert!(
            reader.next_record().is_err(),
            "{case} must not satisfy one exact standard frame"
        );
        // A readable sequence projection proves that corruption did not invalidate container ranges.
        let mut selected = DryIceReader::builder()
            .inner(bytes.as_slice())
            .select(Sequence)
            .build()
            .expect("valid updated ranges");
        assert_eq!(
            selected
                .next_record()
                .expect("unselected corrupt frame")
                .expect("one record")
                .sequence(),
            b"ACGTRYN".repeat(40),
            "{case}"
        );
    }
}

#[cfg(feature = "async")]
#[tokio::test]
async fn compressed_async_reader_requires_exact_frame_and_logical_length() {
    for (case, bytes) in nonexact_names_fixtures() {
        let mut reader = AsyncDryIceReader::new(bytes.as_slice())
            .await
            .expect("valid metadata");
        assert!(reader.next_record().await.is_err(), "{case}");
    }
}

#[cfg(feature = "mmap")]
#[test]
fn compressed_mmap_reader_requires_exact_frame_and_logical_length() {
    for (case, bytes) in nonexact_names_fixtures() {
        let mut file = tempfile::NamedTempFile::new().expect("temporary file");
        file.write_all(&bytes).expect("persist fixture");
        file.flush().expect("flush fixture");
        let mut reader = MmapDryIceReader::open(file.as_file()).expect("valid metadata");
        assert!(reader.next_record().is_err(), "{case}");
    }
}

fn corrupt_keyed_fixture() -> (Vec<u8>, [Bytes8Key; 2]) {
    let keys = [Bytes8Key(*b"firstkey"), Bytes8Key(*b"otherkey")];
    let mut bytes = Vec::new();
    let mut writer = DryIceWriter::builder()
        .inner(&mut bytes)
        .bytes8_key()
        .compression(Compression::Zstd)
        .target_block_records(1)
        .build()
        .expect("build writer");
    let record = SeqRecord::new(b"name".to_vec(), b"ACGT".repeat(40), vec![b'I'; 160])
        .expect("valid record");
    for key in &keys {
        writer
            .write_record_with_key(&record, key)
            .expect("write keyed record");
    }
    writer.finish().expect("finish keyed writer");
    for field in [RANGE_NAMES, RANGE_SEQUENCES, RANGE_QUALITIES] {
        let range = stored_range(&bytes, field);
        bytes[range.start] ^= 0xff;
    }
    (bytes, keys)
}

#[test]
fn compressed_key_only_read_ignores_corrupt_field_frames() {
    let (bytes, keys) = corrupt_keyed_fixture();
    let mut reader = DryIceReader::builder()
        .inner(bytes.as_slice())
        .bytes8_key()
        .build()
        .expect("open keyed reader");
    for key in keys {
        assert_eq!(reader.next_key().expect("no field decoding"), Some(key));
    }
    assert_eq!(reader.next_key().expect("clean EOF"), None);
    let mut full = DryIceReader::builder()
        .inner(bytes.as_slice())
        .bytes8_key()
        .build()
        .expect("open full reader");
    assert!(
        full.next_record().is_err(),
        "fixture genuinely contains corrupt required fields"
    );
}

#[cfg(feature = "async")]
#[tokio::test]
async fn compressed_async_key_only_read_ignores_corrupt_field_frames() {
    let (bytes, keys) = corrupt_keyed_fixture();
    let mut reader = AsyncDryIceReader::<_, RawAsciiCodec, RawQualityCodec, RawNameCodec, Bytes8Key>
        ::with_codecs(bytes.as_slice()).await.expect("open async keyed reader");
    for key in keys {
        assert_eq!(
            reader.next_key().await.expect("no field decoding"),
            Some(key)
        );
    }
    assert_eq!(reader.next_key().await.expect("clean EOF"), None);
}

#[cfg(feature = "mmap")]
#[test]
fn compressed_mmap_key_only_read_ignores_corrupt_field_frames() {
    let (bytes, keys) = corrupt_keyed_fixture();
    let mut file = tempfile::NamedTempFile::new().expect("temporary file");
    file.write_all(&bytes)
        .expect("persist corrupt compressed file");
    file.flush().expect("flush fixture");
    let mut reader = MmapDryIceReader::<RawAsciiCodec, RawQualityCodec, RawNameCodec, Bytes8Key>
        ::open_with_codecs(file.as_file()).expect("open mmap keyed reader");
    for key in keys {
        assert_eq!(reader.next_key().expect("no field decoding"), Some(key));
    }
    assert_eq!(reader.next_key().expect("clean EOF"), None);
}

#[test]
fn compressed_block_logical_cap_counts_index_and_all_three_fields_with_inclusive_equality() {
    let record = SeqRecord::new(
        b"fixture name".to_vec(),
        b"ACGTRYN".repeat(40),
        vec![b'I'; 280],
    )
    .expect("valid record");
    // One 24-byte record index entry plus 12 name, 280 sequence, and 280 quality bytes.
    let logical_bytes = 596;
    let mut bytes = Vec::new();
    let mut writer = DryIceWriter::builder()
        .inner(&mut bytes)
        .compression(Compression::Zstd)
        .max_block_bytes(logical_bytes)
        .build()
        .expect("valid cap");
    writer.write_record(&record).expect("equality allowed");
    writer.finish().expect("stored bytes also fit cap");
    let mut reader = DryIceReader::builder()
        .inner(bytes.as_slice())
        .max_block_bytes(logical_bytes)
        .build()
        .expect("valid cap");
    assert!(reader.next_record().expect("logical equality allowed"));
    assert_record(&reader, &record);
    let mut smaller = DryIceReader::builder()
        .inner(bytes.as_slice())
        .max_block_bytes(logical_bytes - 1)
        .build()
        .expect("valid cap");
    assert!(
        smaller.next_record().is_err(),
        "sum must be checked, not each field in isolation"
    );
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .compression(Compression::Zstd)
        .max_block_bytes(logical_bytes - 1)
        .build()
        .expect("valid cap");
    assert!(
        writer.write_record(&record).is_err(),
        "writer preflight rejects logical excess"
    );
}

#[test]
fn compressed_block_stored_cap_is_separate_from_logical_cap_and_includes_all_frames() {
    let record = SeqRecord::new(b"x".to_vec(), b"A".to_vec(), b"!".to_vec()).expect("valid record");
    let mut baseline = Vec::new();
    let mut writer = DryIceWriter::builder()
        .inner(&mut baseline)
        .compression(Compression::Zstd)
        .build()
        .expect("build compressor");
    writer.write_record(&record).expect("write small record");
    writer.finish().expect("finish small record");
    let stored = baseline.len() - FILE_HEADER - V2_HEADER;
    assert!(
        stored > 27,
        "three independent frames expand this tiny 27-byte logical payload"
    );
    let mut bytes = Vec::new();
    let mut writer = DryIceWriter::builder()
        .inner(&mut bytes)
        .compression(Compression::Zstd)
        .max_block_bytes(stored)
        .build()
        .expect("inclusive cap");
    writer.write_record(&record).expect("logical bytes fit");
    writer.finish().expect("stored equality allowed");
    let mut reader = DryIceReader::builder()
        .inner(bytes.as_slice())
        .max_block_bytes(stored)
        .build()
        .expect("inclusive cap");
    assert!(reader.next_record().expect("stored equality allowed"));
    assert_record(&reader, &record);
    let mut reader = DryIceReader::builder()
        .inner(bytes.as_slice())
        .max_block_bytes(stored - 1)
        .build()
        .expect("valid cap");
    assert!(matches!(reader.next_record(),
        Err(DryIceError::BlockLimitExceeded { actual, .. }) if actual == stored as u64));
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .compression(Compression::Zstd)
        .max_block_bytes(stored - 1)
        .build()
        .expect("valid cap");
    writer
        .write_record(&record)
        .expect("logical preflight fits");
    assert!(matches!(writer.finish(),
        Err(DryIceError::BlockLimitExceeded { actual, .. }) if actual == stored as u64));
}

#[test]
fn compressed_two_bit_exact_preserves_iupac_with_omitted_names_and_qualities() {
    let records = [
        SeqRecord::new(
            b"discard this name".to_vec(),
            b"ACGTRYSWKMBDHVN".repeat(31),
            vec![b'I'; 465],
        )
        .expect("valid IUPAC record"),
        SeqRecord::new(Vec::new(), Vec::new(), Vec::new()).expect("valid empty record"),
    ];
    let mut bytes = Vec::new();
    let mut writer = DryIceWriter::builder()
        .inner(&mut bytes)
        .compression(Compression::Zstd)
        .two_bit_exact()
        .omit_names()
        .omit_quality()
        .target_block_records(1)
        .build()
        .expect("build omitted-field compressor");
    for record in &records {
        writer.write_record(record).expect("write packed record");
    }
    writer.finish().expect("finish packed records");
    let mut reader = DryIceReader::builder()
        .inner(bytes.as_slice())
        .two_bit_exact()
        .omit_names()
        .omit_quality()
        .build()
        .expect("match field codecs");
    for record in &records {
        assert!(reader.next_record().expect("decode packed record"));
        assert_eq!(reader.sequence(), record.sequence());
        assert_eq!(reader.name(), b"");
        let _: dryice::SeqRecord<dryice::WithoutQuality> = reader.view().to_owned();
    }
    assert!(!reader.next_record().expect("clean EOF"));
}

#[test]
fn compressed_sync_reader_rejects_every_incomplete_header_or_payload_prefix() {
    let bytes = compressed_fixture();
    for cut in 0..bytes.len() {
        // Exactly the file header is a valid empty file, not evidence of truncation.
        if cut == FILE_HEADER {
            continue;
        }
        match DryIceReader::new(&bytes[..cut]) {
            Err(_) => {},
            Ok(mut reader) => assert!(
                reader.next_record().is_err(),
                "accepted truncated prefix {cut}"
            ),
        }
    }
}

#[test]
fn compressed_sync_reader_stays_failed_instead_of_returning_later_valid_block() {
    let (bytes, _) = corrupt_keyed_fixture();
    let mut reader = DryIceReader::builder()
        .inner(bytes.as_slice())
        .bytes8_key()
        .build()
        .expect("valid container metadata");
    assert!(
        reader.next_record().is_err(),
        "first block has invalid frame magic"
    );
    assert!(
        reader.next_record().is_err(),
        "backend failure must retire reader"
    );
    assert!(
        reader.next_record().is_err(),
        "retirement is persistent, not one-shot"
    );
}

#[cfg(feature = "async")]
#[tokio::test]
async fn compressed_async_reader_stays_failed_instead_of_returning_later_valid_block() {
    let (bytes, _) = corrupt_keyed_fixture();
    let mut reader = AsyncDryIceReader::<_, RawAsciiCodec, RawQualityCodec, RawNameCodec, Bytes8Key>
        ::with_codecs(bytes.as_slice()).await.expect("valid container metadata");
    assert!(
        reader.next_record().await.is_err(),
        "first block has invalid frame magic"
    );
    assert!(
        reader.next_record().await.is_err(),
        "backend failure must retire reader"
    );
    assert!(
        reader.next_key().await.is_err(),
        "changing projection cannot bypass retirement"
    );
}

#[cfg(feature = "mmap")]
#[test]
fn compressed_mmap_reader_stays_failed_instead_of_returning_later_valid_block() {
    let (bytes, _) = corrupt_keyed_fixture();
    let mut file = tempfile::NamedTempFile::new().expect("temporary file");
    file.write_all(&bytes).expect("persist fixture");
    file.flush().expect("flush fixture");
    let mut reader = MmapDryIceReader::<RawAsciiCodec, RawQualityCodec, RawNameCodec, Bytes8Key>
        ::open_with_codecs(file.as_file()).expect("valid container metadata");
    assert!(
        reader.next_record().is_err(),
        "first block has invalid frame magic"
    );
    assert!(
        reader.next_record().is_err(),
        "backend failure must retire reader"
    );
    assert!(
        reader.next_key().is_err(),
        "changing projection cannot bypass retirement"
    );
}

#[test]
fn compressed_byte_target_flushes_after_whole_record_crosses_logical_threshold() {
    let records: Vec<_> = [20, 20, 400, 20]
        .into_iter()
        .map(|len| {
            SeqRecord::new(b"read".to_vec(), vec![b'A'; len], vec![b'I'; len])
                .expect("valid record")
        })
        .collect();
    let mut bytes = Vec::new();
    let mut writer = DryIceWriter::builder()
        .inner(&mut bytes)
        .compression(Compression::Zstd)
        .target_block_bytes(100)
        .max_block_bytes(1_000)
        .build()
        .expect("valid sizing policy");
    for record in &records {
        writer
            .write_record(record)
            .expect("oversized relative to target is allowed");
    }
    writer.finish().expect("finish remaining partial block");
    let mut at = FILE_HEADER;
    let mut counts = Vec::new();
    while at < bytes.len() {
        counts.push(u32::from_le_bytes(
            bytes[at..at + 4].try_into().expect("record count"),
        ));
        let payload_end = [72, RANGE_NAMES, RANGE_SEQUENCES, RANGE_QUALITIES, 136]
            .into_iter()
            .map(|range| wire_u64(&bytes, at + range) + wire_u64(&bytes, at + range + 8))
            .max()
            .expect("nonempty section list");
        at += V2_HEADER + payload_end;
    }
    assert_eq!(at, bytes.len(), "all bytes belong to complete blocks");
    // First two records: 2 * (24 index + 4 name + 20 bases + 20 qualities) = 136.
    // The 828-byte third record stays whole despite exceeding the 100-byte target.
    assert_eq!(
        counts,
        [2, 1, 1],
        "use logical bytes, not compressed sizes or pre-append flush"
    );
    let mut reader = DryIceReader::new(bytes.as_slice()).expect("open target-sized output");
    for record in &records {
        assert!(reader.next_record().expect("whole record"));
        assert_record(&reader, record);
    }
    assert!(!reader.next_record().expect("clean EOF"));
}

struct FailOnceWriter {
    bytes: Vec<u8>,
    fail_after: usize,
    failed_once: bool,
}

impl Write for FailOnceWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !self.failed_once && self.bytes.len() == self.fail_after {
            self.failed_once = true;
            return Err(io::Error::other("injected one-shot write failure"));
        }
        let len = if self.failed_once {
            bytes.len()
        } else {
            bytes.len().min(self.fail_after - self.bytes.len())
        };
        self.bytes.extend_from_slice(&bytes[..len]);
        Ok(len)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn compressed_writer_retires_after_partial_transport_failure_even_if_sink_recovers() {
    let mut sink = FailOnceWriter {
        bytes: Vec::new(),
        fail_after: FILE_HEADER + V2_HEADER + 1,
        failed_once: false,
    };
    let record = SeqRecord::new(b"read".to_vec(), b"ACGT".repeat(40), vec![b'I'; 160])
        .expect("valid record");
    let mut writer = DryIceWriter::builder()
        .inner(&mut sink)
        .compression(Compression::Zstd)
        .target_block_records(1)
        .build()
        .expect("file header fits");
    assert!(
        writer.write_record(&record).is_err(),
        "first block is partially written"
    );
    assert!(
        writer.write_record(&record).is_err(),
        "recovering sink cannot unretire writer"
    );
    assert!(
        writer.finish().is_err(),
        "finish must not report a valid file"
    );
    assert!(
        sink.failed_once,
        "failure must actually come from transport"
    );
    assert_eq!(
        sink.bytes.len(),
        FILE_HEADER + V2_HEADER + 1,
        "no writes after failure"
    );
}

#[cfg(feature = "async")]
struct PendingOnceWriter {
    bytes: Vec<u8>,
    pause_after: usize,
    paused: bool,
}

#[cfg(feature = "async")]
impl AsyncWrite for PendingOnceWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if !this.paused && this.bytes.len() == this.pause_after {
            this.paused = true;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        let len = if this.paused {
            bytes.len()
        } else {
            bytes.len().min(this.pause_after - this.bytes.len())
        };
        this.bytes.extend_from_slice(&bytes[..len]);
        Poll::Ready(Ok(len))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[cfg(feature = "async")]
#[tokio::test]
async fn cancelling_compressed_async_write_retires_writer_after_partial_output() {
    let mut sink = PendingOnceWriter {
        bytes: Vec::new(),
        pause_after: FILE_HEADER + V2_HEADER + 1,
        paused: false,
    };
    let record = SeqRecord::new(b"read".to_vec(), b"ACGT".repeat(40), vec![b'I'; 160])
        .expect("valid record");
    let mut writer = DryIceWriter::builder()
        .inner(&mut sink)
        .compression(Compression::Zstd)
        .target_block_records(1)
        .build_async()
        .expect("build async writer");
    {
        let mut future = pin!(writer.write_record(&record));
        let mut context = Context::from_waker(Waker::noop());
        assert!(
            future.as_mut().poll(&mut context).is_pending(),
            "fixture pauses during output"
        );
        // Dropping a pending write simulates cancellation without timing or a runtime race.
    }
    assert!(
        writer.write_record(&record).await.is_err(),
        "cancelled writer stays retired"
    );
    assert!(
        writer.finish().await.is_err(),
        "cannot finish partially emitted file"
    );
    assert!(sink.paused);
    assert_eq!(
        sink.bytes.len(),
        FILE_HEADER + V2_HEADER + 1,
        "no writes after cancellation"
    );
}

#[cfg(feature = "async")]
struct PendingOnceReader {
    bytes: Vec<u8>,
    position: usize,
    pause_after: usize,
    paused: bool,
}

#[cfg(feature = "async")]
impl AsyncRead for PendingOnceReader {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if !this.paused && this.position == this.pause_after {
            this.paused = true;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        let end = if this.paused {
            this.bytes.len()
        } else {
            this.pause_after
        };
        let len = out.remaining().min(end - this.position);
        out.put_slice(&this.bytes[this.position..this.position + len]);
        this.position += len;
        Poll::Ready(Ok(()))
    }
}

#[cfg(feature = "async")]
#[tokio::test]
async fn cancelling_compressed_async_read_retires_reader_after_partial_header() {
    let source = PendingOnceReader {
        bytes: compressed_fixture(),
        position: 0,
        pause_after: FILE_HEADER + 1,
        paused: false,
    };
    let mut reader = AsyncDryIceReader::new(source)
        .await
        .expect("complete file header");
    {
        let mut future = pin!(reader.next_record());
        let mut context = Context::from_waker(Waker::noop());
        assert!(
            future.as_mut().poll(&mut context).is_pending(),
            "pause after consuming one block-header byte"
        );
    }
    assert!(
        reader.next_record().await.is_err(),
        "cancelled reader cannot restart from partial input"
    );
    assert!(
        reader.next_record().await.is_err(),
        "retirement is persistent"
    );
}

#[cfg(feature = "async")]
#[tokio::test]
async fn compressed_async_reader_enforces_inclusive_logical_block_cap() {
    let bytes = compressed_fixture();
    let mut reader = AsyncDryIceReader::new(bytes.as_slice())
        .await
        .expect("open reader")
        .with_max_block_bytes(596)
        .expect("valid cap");
    assert!(
        reader
            .next_record()
            .await
            .expect("logical equality allowed")
    );
    assert_eq!(reader.sequence(), b"ACGTRYN".repeat(40));
    let mut reader = AsyncDryIceReader::new(bytes.as_slice())
        .await
        .expect("open reader")
        .with_max_block_bytes(595)
        .expect("valid cap");
    assert!(matches!(
        reader.next_record().await,
        Err(DryIceError::BlockLimitExceeded {
            actual: 596,
            limit: 595
        })
    ));
}

#[cfg(feature = "mmap")]
#[test]
fn compressed_mmap_reader_enforces_inclusive_logical_block_cap() {
    let bytes = compressed_fixture();
    let mut file = tempfile::NamedTempFile::new().expect("temporary file");
    file.write_all(&bytes).expect("persist fixture");
    file.flush().expect("flush fixture");
    let mut reader = MmapDryIceReader::open(file.as_file())
        .expect("open mmap reader")
        .with_max_block_bytes(596)
        .expect("valid cap");
    assert!(reader.next_record().expect("logical equality allowed"));
    assert_eq!(reader.sequence(), b"ACGTRYN".repeat(40));
    let mut reader = MmapDryIceReader::open(file.as_file())
        .expect("open mmap reader")
        .with_max_block_bytes(595)
        .expect("valid cap");
    assert!(matches!(
        reader.next_record(),
        Err(DryIceError::BlockLimitExceeded {
            actual: 596,
            limit: 595
        })
    ));
}

#[cfg(feature = "async")]
#[tokio::test]
async fn compressed_async_reader_rejects_every_incomplete_header_or_payload_prefix() {
    let bytes = compressed_fixture();
    for cut in 0..bytes.len() {
        if cut == FILE_HEADER {
            continue;
        }
        if let Ok(mut reader) = AsyncDryIceReader::new(&bytes[..cut]).await {
            assert!(
                reader.next_record().await.is_err(),
                "accepted truncated prefix {cut}"
            );
        }
    }
}

#[cfg(feature = "mmap")]
#[test]
fn compressed_mmap_reader_rejects_every_incomplete_header_or_payload_prefix() {
    let bytes = compressed_fixture();
    for cut in 0..bytes.len() {
        if cut == FILE_HEADER {
            continue;
        }
        let mut file = tempfile::NamedTempFile::new().expect("temporary file");
        file.write_all(&bytes[..cut])
            .expect("persist truncated prefix");
        file.flush().expect("flush truncated prefix");
        if let Ok(mut reader) = MmapDryIceReader::open(file.as_file()) {
            assert!(
                reader.next_record().is_err(),
                "accepted truncated prefix {cut}"
            );
        }
    }
}
