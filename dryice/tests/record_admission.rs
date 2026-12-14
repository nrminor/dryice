use dryice::{
    Bytes8Key, DryIceError, DryIceReader, DryIceWriter, DryIceWriterOptions, OmittedQualityCodec,
    QualityCodec, RawQualityCodec, SeqRecord, SeqRecordLike, SeqRecordView, SequenceCodec,
    WithQuality, WithoutQuality,
};

struct CustomRetaining;
struct CustomOmitting;
struct ContradictoryOmittedTag;
struct FailingSequence;
struct ViewOnlyAdapter;

impl SeqRecordLike for ViewOnlyAdapter {
    fn name(&self) -> &[u8] {
        panic!("writer must not fetch name separately")
    }

    fn sequence(&self) -> &[u8] {
        panic!("writer must not fetch sequence separately")
    }

    fn quality(&self) -> &[u8] {
        panic!("writer must not fetch quality separately")
    }

    fn as_view(&self) -> SeqRecordView<'_> {
        SeqRecordView::fastq(b"view-name", b"ACGT", b"!!!!")
            .expect("adapter's bound view is valid")
            .into_unchecked()
    }
}

fn assert_forwarded(bytes: &[u8], keyed_bytes: &[u8]) -> Result<(), DryIceError> {
    let mut plain = DryIceReader::builder()
        .inner(bytes)
        .omit_quality()
        .build()?;
    assert!(plain.next_record()?);
    assert_eq!(plain.name(), b"r");
    assert_eq!(plain.sequence(), b"AC");
    assert!(!plain.next_record()?);

    let mut keyed = DryIceReader::builder()
        .inner(keyed_bytes)
        .omit_quality()
        .bytes8_key()
        .build()?;
    assert!(keyed.next_record()?);
    assert_eq!(keyed.name(), b"r");
    assert_eq!(keyed.sequence(), b"AC");
    assert_eq!(keyed.record_key()?, Bytes8Key(*b"record01"));
    assert!(!keyed.next_record()?);
    Ok(())
}

#[test]
fn writers_forward_generic_records() -> Result<(), DryIceError> {
    fn forward<P, V>(record: &SeqRecord<P, V>) -> Result<(), DryIceError> {
        let mut plain = DryIceWriter::builder()
            .inner(Vec::new())
            .omit_quality()
            .build()?;
        let mut keyed = DryIceWriter::builder()
            .inner(Vec::new())
            .omit_quality()
            .bytes8_key()
            .build()?;
        let row = record.as_view();
        plain.write_record(row)?;
        keyed.write_record_with_key(row, &Bytes8Key(*b"record01"))?;
        assert_forwarded(&plain.finish()?, &keyed.finish()?)
    }

    forward(&SeqRecord::from_slices(b"r", b"AC", b"!!")?)?;
    forward(&SeqRecord::fasta(b"r", b"AC")?)
}

#[cfg(feature = "async")]
#[tokio::test]
async fn async_writers_forward_generic_records() -> Result<(), DryIceError> {
    async fn forward<P, V>(record: &SeqRecord<P, V>) -> Result<(), DryIceError> {
        let mut plain = DryIceWriter::builder()
            .inner(Vec::new())
            .omit_quality()
            .build_async()?;
        let mut keyed = DryIceWriter::builder()
            .inner(Vec::new())
            .omit_quality()
            .bytes8_key()
            .build_async()?;
        let row = record.as_view();
        plain.write_record(row).await?;
        keyed
            .write_record_with_key(row, &Bytes8Key(*b"record01"))
            .await?;
        assert_forwarded(&plain.finish().await?, &keyed.finish().await?)
    }

    forward(&SeqRecord::fastq(b"r", b"AC", b"!!")?).await?;
    forward(&SeqRecord::from_sequence(b"r", b"AC")).await
}

#[test]
fn writer_uses_the_bound_adapter_view() -> Result<(), DryIceError> {
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .omit_quality()
        .validate_records(true)
        .build()?;
    writer.write_record(&ViewOnlyAdapter)?;
    let bytes = writer.finish()?;
    let mut reader = DryIceReader::builder()
        .inner(bytes.as_slice())
        .omit_quality()
        .build()?;
    assert!(reader.next_record()?);
    assert_eq!(reader.name(), b"view-name");
    assert_eq!(reader.sequence(), b"ACGT");
    assert!(!reader.next_record()?);
    Ok(())
}

#[test]
fn keyed_rejections_leave_buffered_output_unchanged() -> Result<(), DryIceError> {
    let valid = SeqRecord::from_slices(b"valid", b"AC", b"!!")?;
    let absent = SeqRecord::from_sequence(b"absent", b"AC");
    let malformed = SeqRecord::from_slices(b"malformed", b"AC", b"!")?;
    let key = Bytes8Key(*b"key00001");

    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .bytes8_key()
        .build()?;
    writer.write_record_with_key(&valid, &key)?;
    assert!(matches!(
        writer.write_record_with_key(&absent, &key),
        Err(DryIceError::MissingRequiredField { field: "quality" })
    ));
    writer.write_record_with_key(&valid, &key)?;
    let actual = writer.finish()?;
    let mut baseline = DryIceWriter::builder()
        .inner(Vec::new())
        .bytes8_key()
        .build()?;
    baseline.write_record_with_key(&valid, &key)?;
    baseline.write_record_with_key(&valid, &key)?;
    assert_eq!(actual, baseline.finish()?);

    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .bytes8_key()
        .omit_quality()
        .validate_records(true)
        .build()?;
    writer.write_record_with_key(&valid, &key)?;
    assert!(matches!(
        writer.write_record_with_key(&malformed, &key),
        Err(DryIceError::MismatchedSequenceAndQualityLengths {
            sequence_len: 2,
            quality_len: 1,
        })
    ));
    writer.write_record_with_key(&valid, &key)?;
    let actual = writer.finish()?;
    let mut baseline = DryIceWriter::builder()
        .inner(Vec::new())
        .bytes8_key()
        .omit_quality()
        .validate_records(true)
        .build()?;
    baseline.write_record_with_key(&valid, &key)?;
    baseline.write_record_with_key(&valid, &key)?;
    assert_eq!(actual, baseline.finish()?);
    Ok(())
}

impl SequenceCodec for FailingSequence {
    const TYPE_TAG: [u8; 16] = *b"custom:sequence!";
    const LOSSY: bool = false;

    fn encode_into(sequence: &[u8], output: &mut Vec<u8>) -> Result<(), DryIceError> {
        output.extend_from_slice(sequence);
        if sequence.contains(&b'X') {
            return Err(DryIceError::InvalidSequenceInput {
                message: "test failure",
            });
        }
        Ok(())
    }

    fn decode_into(encoded: &[u8], _: usize, output: &mut Vec<u8>) -> Result<(), DryIceError> {
        output.extend_from_slice(encoded);
        Ok(())
    }
}

macro_rules! quality_codec {
    ($codec:ty, $presence:ty, $tag:expr) => {
        impl QualityCodec for $codec {
            type Retention = $presence;
            const TYPE_TAG: [u8; 16] = $tag;
            const LOSSY: bool = false;

            fn encode_into(quality: &[u8], output: &mut Vec<u8>) -> Result<(), DryIceError> {
                RawQualityCodec::encode_into(quality, output)
            }

            fn decode_into(
                encoded: &[u8],
                original_len: usize,
                output: &mut Vec<u8>,
            ) -> Result<(), DryIceError> {
                RawQualityCodec::decode_into(encoded, original_len, output)
            }
        }
    };
}

quality_codec!(CustomRetaining, WithQuality, *b"custom:quality!!");
quality_codec!(CustomOmitting, WithoutQuality, *b"custom:omission!");
quality_codec!(
    ContradictoryOmittedTag,
    WithQuality,
    OmittedQualityCodec::TYPE_TAG
);

#[test]
fn codec_presence_must_match_wire_representation() -> Result<(), DryIceError> {
    DryIceWriter::builder()
        .inner(Vec::new())
        .quality_codec::<CustomRetaining>()
        .build()?;
    assert!(matches!(
        DryIceWriter::builder()
            .inner(Vec::new())
            .quality_codec::<CustomOmitting>()
            .build(),
        Err(DryIceError::InvalidWriterConfiguration(_))
    ));
    assert!(matches!(
        DryIceWriter::builder()
            .inner(Vec::new())
            .quality_codec::<ContradictoryOmittedTag>()
            .build(),
        Err(DryIceError::InvalidWriterConfiguration(_))
    ));
    Ok(())
}

#[test]
fn admission_and_projection() -> Result<(), DryIceError> {
    let malformed = SeqRecord::from_slices(b"r", b"AC", b"!")?;
    let valid = SeqRecord::from_slices(b"r", b"AC", b"!!")?;
    let absent = SeqRecord::from_sequence(b"r", b"AC");
    let checked = SeqRecord::fasta(b"r", b"AC")?;

    let mut writer = DryIceWriter::builder().inner(Vec::new()).build()?;
    writer.write_record(&malformed)?;
    assert!(writer.write_record(&absent).is_err());
    writer.write_record(&valid)?;
    writer.finish()?;

    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .omit_quality()
        .validate_records(true)
        .build()?;
    assert!(writer.write_record(&malformed).is_err());
    writer.write_record(&absent)?;
    writer.write_record(&checked)?;
    writer.write_record(&valid)?;
    writer.finish()?;
    Ok(())
}

#[test]
fn rejected_record_does_not_change_output_and_options_propagate() -> Result<(), DryIceError> {
    let absent = SeqRecord::from_sequence(b"absent", b"AC");
    let options = DryIceWriterOptions::default();
    assert!(!options.validate_records);
    let mut writer = DryIceWriter::<Vec<u8>>::from_options(Vec::new(), &options)?;
    assert!(!writer.options().validate_records);
    assert!(writer.write_record(&absent).is_err());
    let rejected = writer.finish()?;
    let pristine = DryIceWriter::<Vec<u8>>::from_options(Vec::new(), &options)?.finish()?;
    assert_eq!(rejected, pristine);

    let options = DryIceWriterOptions {
        validate_records: true,
        ..options
    };
    let writer = DryIceWriter::<Vec<u8>>::from_options(Vec::new(), &options)?;
    assert!(writer.options().validate_records);
    Ok(())
}

#[test]
fn key_only_bypasses_semantic_validation() -> Result<(), DryIceError> {
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .bytes8_key()
        .empty_payload()
        .validate_records(true)
        .build()?;
    writer.write_key_only(&Bytes8Key(*b"keyonly!"))?;
    writer.finish()?;
    Ok(())
}

#[test]
fn codec_errors_roll_back_without_poisoning() -> Result<(), DryIceError> {
    let invalid = SeqRecord::from_slices(b"bad", b"AX", b"!!")?;
    let valid = SeqRecord::from_slices(b"good", b"AC", b"!!")?;
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .sequence_codec::<FailingSequence>()
        .build()?;
    writer.write_record(&valid)?;
    assert!(writer.write_record(&invalid).is_err());
    writer.write_record(&valid)?;
    let actual = writer.finish()?;
    let mut baseline = DryIceWriter::builder()
        .inner(Vec::new())
        .sequence_codec::<FailingSequence>()
        .build()?;
    baseline.write_record(&valid)?;
    baseline.write_record(&valid)?;
    assert_eq!(actual, baseline.finish()?);
    Ok(())
}

#[cfg(feature = "async")]
#[tokio::test]
async fn async_admission() -> Result<(), DryIceError> {
    let malformed = SeqRecord::from_slices(b"r", b"AC", b"!")?;
    let absent = SeqRecord::from_sequence(b"r", b"AC");
    let mut writer = DryIceWriter::builder().inner(Vec::new()).build_async()?;
    writer.write_record(&malformed).await?;
    assert!(writer.write_record(&absent).await.is_err());
    writer.finish().await?;

    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .omit_quality()
        .validate_records(true)
        .build_async()?;
    assert!(writer.write_record(&malformed).await.is_err());
    writer.write_record(&absent).await?;
    writer.finish().await?;

    let mut writer = DryIceWriter::builder().inner(Vec::new()).build_async()?;
    assert!(writer.write_record(&absent).await.is_err());
    let rejected = writer.finish().await?;
    let pristine = DryIceWriter::builder()
        .inner(Vec::new())
        .build_async()?
        .finish()
        .await?;
    assert_eq!(rejected, pristine);

    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .bytes8_key()
        .empty_payload()
        .validate_records(true)
        .build_async()?;
    writer.write_key_only(&Bytes8Key(*b"keyonly!")).await?;
    writer.finish().await?;
    Ok(())
}
