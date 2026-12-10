use std::io::Cursor;
#[cfg(feature = "mmap")]
use std::io::Write;

use dryice::{DryIceReader, DryIceWriter, SeqRecord, WithQuality, WithoutQuality};

#[test]
fn readback_preserves_presence_and_checks_current_row() {
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .build()
        .expect("read-back test operation should succeed");
    writer
        .write_record(
            &SeqRecord::from_slices(b"r", b"AC", b"!!")
                .expect("read-back test operation should succeed"),
        )
        .expect("read-back test operation should succeed");
    let bytes = writer
        .finish()
        .expect("read-back test operation should succeed");
    let mut reader =
        DryIceReader::new(Cursor::new(bytes)).expect("read-back test operation should succeed");
    assert!(
        reader
            .next_record()
            .expect("read-back test operation should succeed")
    );
    let _: SeqRecord<WithQuality> = reader.view().to_owned();
    assert_eq!(
        reader
            .checked_view()
            .expect("read-back test operation should succeed")
            .quality(),
        b"!!"
    );

    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .omit_quality()
        .build()
        .expect("read-back test operation should succeed");
    writer
        .write_record(&SeqRecord::from_sequence(b"r", b"AC"))
        .expect("read-back test operation should succeed");
    let bytes = writer
        .finish()
        .expect("read-back test operation should succeed");
    let mut reader = DryIceReader::builder()
        .inner(Cursor::new(bytes))
        .omit_quality()
        .build()
        .expect("read-back test operation should succeed");
    assert!(
        reader
            .next_record()
            .expect("read-back test operation should succeed")
    );
    let _: SeqRecord<WithoutQuality> = reader.view().to_owned();
    assert_eq!(
        reader
            .checked_view()
            .expect("read-back test operation should succeed")
            .sequence(),
        b"AC"
    );
}

struct FalseOmission;
impl dryice::QualityCodec for FalseOmission {
    type Retention = WithoutQuality;
    const TYPE_TAG: [u8; 16] = <dryice::RawQualityCodec as dryice::QualityCodec>::TYPE_TAG;
    const LOSSY: bool = false;
    fn encode_into(input: &[u8], out: &mut Vec<u8>) -> Result<(), dryice::DryIceError> {
        out.extend_from_slice(input);
        Ok(())
    }
    fn decode_into(input: &[u8], _: usize, out: &mut Vec<u8>) -> Result<(), dryice::DryIceError> {
        out.extend_from_slice(input);
        Ok(())
    }
}

#[test]
fn codec_presence_must_match_block_even_when_quality_is_not_selected() {
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .build()
        .expect("read-back test operation should succeed");
    writer
        .write_record(
            &SeqRecord::from_slices(b"r", b"AC", b"!!")
                .expect("read-back test operation should succeed"),
        )
        .expect("read-back test operation should succeed");
    let bytes = writer
        .finish()
        .expect("read-back test operation should succeed");
    let mut reader = DryIceReader::builder()
        .inner(Cursor::new(bytes))
        .quality_codec::<FalseOmission>()
        .select(dryice::fields::Sequence)
        .build()
        .expect("read-back test operation should succeed");
    assert!(reader.next_record().is_err());
}

#[test]
fn validation_is_per_decoded_row() {
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .build()
        .expect("read-back test operation should succeed");
    writer
        .write_record(
            &SeqRecord::from_slices(b"good", b"AC", b"!!")
                .expect("read-back test operation should succeed"),
        )
        .expect("read-back test operation should succeed");
    writer
        .write_record(
            &SeqRecord::from_slices(b"bad", b"AC", b"!")
                .expect("read-back test operation should succeed"),
        )
        .expect("read-back test operation should succeed");
    let mut reader = DryIceReader::new(Cursor::new(
        writer
            .finish()
            .expect("read-back test operation should succeed"),
    ))
    .expect("read-back test operation should succeed");
    assert!(
        reader
            .next_record()
            .expect("read-back test operation should succeed")
    );
    assert!(reader.checked_view().is_ok());
    assert!(reader.checked_view().is_ok());
    assert!(
        reader
            .next_record()
            .expect("read-back test operation should succeed")
    );
    assert_eq!(reader.view().quality(), b"!");
    assert!(reader.checked_view().is_err());
}

#[cfg(feature = "async")]
#[tokio::test]
async fn async_readback_preserves_omission() {
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .omit_quality()
        .build()
        .expect("read-back test operation should succeed");
    writer
        .write_record(&SeqRecord::from_sequence(b"r", b"AC"))
        .expect("read-back test operation should succeed");
    let bytes = writer
        .finish()
        .expect("read-back test operation should succeed");
    let mut reader = dryice::AsyncDryIceReader::<
        _,
        dryice::RawAsciiCodec,
        dryice::OmittedQualityCodec,
    >::with_codecs(Cursor::new(bytes))
    .await
    .expect("read-back test operation should succeed");
    assert!(
        reader
            .next_record()
            .await
            .expect("read-back test operation should succeed")
    );
    let _: SeqRecord<WithoutQuality> = reader.view().to_owned();
    assert_eq!(
        reader
            .checked_view()
            .expect("read-back test operation should succeed")
            .sequence(),
        b"AC"
    );
}

#[cfg(feature = "mmap")]
#[test]
fn mmap_readback_preserves_omission() {
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .omit_quality()
        .build()
        .expect("read-back test operation should succeed");
    writer
        .write_record(&SeqRecord::from_sequence(b"r", b"AC"))
        .expect("read-back test operation should succeed");
    let bytes = writer
        .finish()
        .expect("read-back test operation should succeed");
    let mut file = tempfile::tempfile().expect("read-back test operation should succeed");
    file.write_all(&bytes)
        .expect("read-back test operation should succeed");
    let mut reader = dryice::MmapDryIceReader::<dryice::RawAsciiCodec, dryice::OmittedQualityCodec>::open_with_codecs(&file).expect("read-back test operation should succeed");
    assert!(
        reader
            .next_record()
            .expect("read-back test operation should succeed")
    );
    let _: SeqRecord<WithoutQuality> = reader.view().to_owned();
    assert_eq!(
        reader
            .checked_view()
            .expect("read-back test operation should succeed")
            .sequence(),
        b"AC"
    );
}

#[test]
fn unchecked_empty_sequence_is_not_checked() {
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .omit_quality()
        .build()
        .expect("read-back test operation should succeed");
    writer
        .write_record(&SeqRecord::from_sequence(b"r", b""))
        .expect("read-back test operation should succeed");
    let mut reader = DryIceReader::builder()
        .inner(Cursor::new(
            writer
                .finish()
                .expect("read-back test operation should succeed"),
        ))
        .omit_quality()
        .build()
        .expect("read-back test operation should succeed");
    assert!(
        reader
            .next_record()
            .expect("read-back test operation should succeed")
    );
    assert_eq!(reader.view().sequence(), b"");
    assert!(reader.checked_view().is_err());
}

struct ShorteningQuality;
impl dryice::QualityCodec for ShorteningQuality {
    type Retention = WithQuality;
    const TYPE_TAG: [u8; 16] = *b"test:qual:short!";
    const LOSSY: bool = false;

    fn encode_into(input: &[u8], out: &mut Vec<u8>) -> Result<(), dryice::DryIceError> {
        out.extend_from_slice(input);
        Ok(())
    }

    fn decode_into(input: &[u8], _: usize, out: &mut Vec<u8>) -> Result<(), dryice::DryIceError> {
        let len = if input.first() == Some(&b'?') {
            input.len() - 1
        } else {
            input.len()
        };
        out.extend_from_slice(&input[..len]);
        Ok(())
    }
}

fn shortening_blocks() -> Result<Vec<u8>, dryice::DryIceError> {
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .quality_codec::<ShorteningQuality>()
        .target_block_records(1)
        .build()?;
    for quality in [b"!!", b"?!", b"##"] {
        writer.write_record(&SeqRecord::from_slices(b"r", b"AC", quality)?)?;
    }
    writer.finish()
}

// Run the same checks for each transport: success evidence must be scoped to
// the current bytes, including after block and decoder buffer reuse.
macro_rules! assert_current_row {
    ($reader:expr, $quality:expr, $valid:expr) => {{
        assert_eq!($reader.view().sequence(), b"AC");
        assert_eq!($reader.view().quality(), $quality);
        for _ in 0..2 {
            assert_eq!($reader.checked_view().is_ok(), $valid);
        }
    }};
}

#[test]
fn custom_decoder_validation_tracks_each_block() -> Result<(), dryice::DryIceError> {
    let mut reader = DryIceReader::builder()
        .inner(Cursor::new(shortening_blocks()?))
        .quality_codec::<ShorteningQuality>()
        .build()?;
    for (quality, valid) in [
        (b"!!".as_slice(), true),
        (b"?".as_slice(), false),
        (b"##".as_slice(), true),
    ] {
        assert!(reader.next_record()?);
        assert_current_row!(reader, quality, valid);
    }
    assert!(!reader.next_record()?);
    Ok(())
}

#[cfg(feature = "async")]
#[tokio::test]
async fn async_custom_decoder_validation_tracks_each_block() -> Result<(), dryice::DryIceError> {
    let mut reader =
        dryice::AsyncDryIceReader::<_, dryice::RawAsciiCodec, ShorteningQuality>::with_codecs(
            Cursor::new(shortening_blocks()?),
        )
        .await?;
    for (quality, valid) in [
        (b"!!".as_slice(), true),
        (b"?".as_slice(), false),
        (b"##".as_slice(), true),
    ] {
        assert!(reader.next_record().await?);
        assert_current_row!(reader, quality, valid);
    }
    assert!(!reader.next_record().await?);
    Ok(())
}

#[cfg(feature = "mmap")]
#[test]
fn mmap_custom_decoder_validation_tracks_each_block() -> Result<(), dryice::DryIceError> {
    let mut file = tempfile::tempfile()?;
    file.write_all(&shortening_blocks()?)?;
    let mut reader =
        dryice::MmapDryIceReader::<dryice::RawAsciiCodec, ShorteningQuality>::open_with_codecs(
            &file,
        )?;
    for (quality, valid) in [
        (b"!!".as_slice(), true),
        (b"?".as_slice(), false),
        (b"##".as_slice(), true),
    ] {
        assert!(reader.next_record()?);
        assert_current_row!(reader, quality, valid);
    }
    assert!(!reader.next_record()?);
    Ok(())
}

#[test]
fn compact_codecs_keep_independent_malformed_lengths() -> Result<(), dryice::DryIceError> {
    let compressions = [
        Some(dryice::Compression::None),
        cfg!(feature = "zstd").then_some(dryice::Compression::Zstd),
        cfg!(feature = "lz4").then_some(dryice::Compression::Lz4),
        cfg!(feature = "snappy").then_some(dryice::Compression::Snappy),
    ];
    let rows: [(&[u8], &[u8], &[u8]); 3] =
        [(b"AC", b"+", b"0"), (b"A", b"+I", b"0I"), (b"AC", b"", b"")];
    for compression in compressions.into_iter().flatten() {
        let mut writer = DryIceWriter::builder()
            .inner(Vec::new())
            .two_bit_exact()
            .binned_quality()
            .compression(compression)
            .build()?;
        for (sequence, quality, _) in rows {
            writer.write_record(&SeqRecord::from_slices(b"r", sequence, quality)?)?;
        }
        let mut reader = DryIceReader::builder()
            .inner(Cursor::new(writer.finish()?))
            .two_bit_exact()
            .quality_codec::<dryice::BinnedQualityCodec>()
            .build()?;
        for (sequence, _, expected_quality) in rows {
            assert!(reader.next_record()?, "{compression:?}");
            assert_eq!(reader.view().sequence(), sequence, "{compression:?}");
            assert_eq!(reader.view().quality(), expected_quality, "{compression:?}");
            assert!(reader.checked_view().is_err(), "{compression:?}");
        }
        assert!(!reader.next_record()?);
    }
    Ok(())
}
