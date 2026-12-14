use std::{io::Cursor, marker::PhantomData};

use dryice::{
    BinnedQualityCodec, Bytes8Key, DryIceError, DryIceReader, DryIceWriter, OmittedQualityCodec,
    QualityCodec, RawQualityCodec, SeqRecord, WithQuality, WithoutQuality,
    fields::{Key, Sequence},
};

struct CustomQuality<Q>(PhantomData<Q>);
impl<Q: QualityCodec> QualityCodec for CustomQuality<Q> {
    type Retention = Q::Retention;
    const TYPE_TAG: [u8; 16] = *b"test:quality!!!!";
    const LOSSY: bool = Q::LOSSY;

    fn encode_into(input: &[u8], out: &mut Vec<u8>) -> Result<(), DryIceError> {
        Q::encode_into(input, out)
    }

    fn decode_into(input: &[u8], len: usize, out: &mut Vec<u8>) -> Result<(), DryIceError> {
        Q::decode_into(input, len, out)
    }
}

macro_rules! retaining_round_trip {
    ($name:ident, $codec:ty) => {
        #[test]
        fn $name() -> Result<(), DryIceError> {
            let mut writer = DryIceWriter::builder()
                .inner(Vec::new())
                .quality_codec::<$codec>()
                .build()?;
            writer.write_record(&SeqRecord::from_slices(b"r", b"AC", b"!!")?)?;
            let mut reader = DryIceReader::builder()
                .quality_codec::<$codec>()
                .inner(Cursor::new(writer.finish()?))
                .build()?;
            assert!(reader.next_record()?);
            let record: SeqRecord<WithQuality> = reader.view().to_owned();
            assert_eq!(record.sequence(), b"AC");
            assert_eq!(record.quality(), b"!!");
            Ok(())
        }
    };
}

retaining_round_trip!(raw_quality_round_trip, RawQualityCodec);
retaining_round_trip!(binned_quality_round_trip, BinnedQualityCodec);
retaining_round_trip!(custom_quality_round_trip, CustomQuality<RawQualityCodec>);

#[test]
fn omission_selector_and_shortcut_have_equivalent_typed_output() -> Result<(), DryIceError> {
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .quality_codec::<OmittedQualityCodec>()
        .build()?;
    writer.write_record(&SeqRecord::from_sequence(b"r", b"AC"))?;
    let bytes = writer.finish()?;

    let mut generic = DryIceReader::builder()
        .quality_codec::<OmittedQualityCodec>()
        .inner(Cursor::new(&bytes))
        .build()?;
    let mut shortcut = DryIceReader::builder()
        .inner(Cursor::new(&bytes))
        .omit_quality()
        .build()?;
    assert!(generic.next_record()?);
    assert!(shortcut.next_record()?);
    let generic_record: SeqRecord<WithoutQuality> = generic.view().to_owned();
    let shortcut_record: SeqRecord<WithoutQuality> = shortcut.view().to_owned();
    assert_eq!(generic_record.sequence(), b"AC");
    assert_eq!(generic_record.sequence(), shortcut_record.sequence());
    assert_eq!(generic_record.name(), shortcut_record.name());
    Ok(())
}

#[test]
fn sequence_selection_rejects_a_nonzero_omitted_quality_range() -> Result<(), DryIceError> {
    const QUALITY_OFFSET: usize = 8 + 120; // File header + offset within the block header.

    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .omit_quality()
        .build()?;
    writer.write_record(&SeqRecord::from_sequence(b"r", b"AC"))?;
    let mut bytes = writer.finish()?;

    // Change only the omitted range's offset, leaving its length and tag intact.
    bytes[QUALITY_OFFSET] = 1;
    let mut reader = DryIceReader::builder()
        .inner(bytes.as_slice())
        .omit_quality()
        .select(Sequence)
        .build()?;
    assert!(matches!(
        reader.next_record(),
        Err(DryIceError::CorruptBlockLayout { .. })
    ));
    assert!(matches!(
        reader.next_record(),
        Err(DryIceError::OperationFailed)
    ));
    Ok(())
}

#[test]
fn omitted_shape_survives_keyed_and_selected_builder_transforms() -> Result<(), DryIceError> {
    let key = Bytes8Key(*b"key00001");
    let mut writer = DryIceWriter::builder()
        .inner(Vec::new())
        .omit_quality()
        .record_key::<Bytes8Key>()
        .build()?;
    writer.write_record_with_key(&SeqRecord::from_sequence(b"r", b"AC"), &key)?;
    let bytes = writer.finish()?;

    let mut full = DryIceReader::builder()
        .quality_codec::<OmittedQualityCodec>()
        .record_key::<Bytes8Key>()
        .inner(Cursor::new(&bytes))
        .build()?;
    assert!(full.next_record()?);
    let record: SeqRecord<WithoutQuality> = full.view().to_owned();
    assert_eq!(record.sequence(), b"AC");
    assert_eq!(full.record_key()?, key);

    let mut selected = DryIceReader::builder()
        .quality_codec::<OmittedQualityCodec>()
        .select(Sequence | Key)
        .inner(Cursor::new(&bytes))
        .record_key::<Bytes8Key>()
        .build()?;
    let row = selected
        .next_record()?
        .expect("the written record must be available through the selected reader");
    assert_eq!(row.sequence(), b"AC");
    assert_eq!(row.record_key()?, key);
    Ok(())
}
