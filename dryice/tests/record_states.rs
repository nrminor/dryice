use dryice::{
    Checked, DryIceError, SeqRecord, SeqRecordExt, SeqRecordLike, SeqRecordView, Unchecked,
    WithQuality, WithoutQuality,
};

#[test]
fn generic_owned_clone_outlives_the_original() {
    fn duplicate<P, V>(record: &SeqRecord<P, V>) -> SeqRecord<P, V> {
        record.clone()
    }

    let read = {
        let original = SeqRecord::fastq(b"r", b"AC", b"!!").expect("test record should be valid");
        duplicate(&original)
    };
    assert_eq!(
        (read.name(), read.sequence(), read.quality()),
        (&b"r"[..], &b"AC"[..], &b"!!"[..])
    );
}

#[test]
fn generic_validation_preserves_quality_presence() -> Result<(), DryIceError> {
    fn check<P, V>(record: SeqRecord<P, V>) -> Result<SeqRecord<P, Checked>, DryIceError> {
        record.try_into_checked()
    }

    fn check_view<P, V>(
        view: SeqRecordView<'_, P, V>,
    ) -> Result<SeqRecordView<'_, P, Checked>, DryIceError> {
        view.try_into_checked()
    }

    let read = SeqRecord::from_slices(b"r", b"AC", b"!!")?;
    assert_eq!(check_view(read.as_view())?.quality(), b"!!");
    let checked = check(read)?;
    assert_eq!(check(checked)?.quality(), b"!!");

    let contig = check(SeqRecord::from_sequence(b"c", b"GA"))?;
    let view: SeqRecordView<'_, WithoutQuality, Checked> = check_view(contig.as_view())?;
    assert_eq!(view.sequence(), b"GA");

    let bad = SeqRecord::from_slices(b"r", b"AC", b"!")?;
    assert!(matches!(
        check_view(bad.as_view()),
        Err(DryIceError::MismatchedSequenceAndQualityLengths { .. })
    ));
    assert!(matches!(
        check(bad),
        Err(DryIceError::MismatchedSequenceAndQualityLengths { .. })
    ));
    assert!(matches!(
        check(SeqRecord::from_sequence(b"c", b"")),
        Err(DryIceError::MissingRequiredField { field: "sequence" })
    ));
    Ok(())
}

#[test]
fn owned_validation_reuses_field_buffers() -> Result<(), DryIceError> {
    fn buffers<V>(read: &SeqRecord<WithQuality, V>) -> [*const u8; 3] {
        [
            read.name().as_ptr(),
            read.sequence().as_ptr(),
            read.quality().as_ptr(),
        ]
    }

    let read = SeqRecord::from_slices(b"r", b"AC", b"!!")?;
    let original = buffers(&read);
    let checked = read.try_into_checked()?;
    assert_eq!(buffers(&checked), original);

    let restored = checked.into_unchecked().try_into_checked()?;
    assert_eq!(buffers(&restored), original);
    Ok(())
}

#[test]
fn constructors_distinguish_presence_and_validation() {
    let raw: SeqRecord<WithQuality, Unchecked> =
        SeqRecord::from_slices(b"r", b"AC", b"!").expect("test record should be valid");
    assert_eq!(raw.quality(), b"!");
    assert!(matches!(
        raw.try_into_fastq(),
        Err(DryIceError::MismatchedSequenceAndQualityLengths { .. })
    ));
    let raw: SeqRecord<WithoutQuality, Unchecked> = SeqRecord::from_sequence(b"r", b"");
    assert!(raw.try_into_fasta().is_err());
    let read: SeqRecord<WithQuality, Checked> =
        SeqRecord::fastq(b"r", b"AC", b"!!").expect("test record should be valid");
    let contig: SeqRecord<WithoutQuality, Checked> =
        SeqRecord::fasta(b"c", b"AC").expect("test record should be valid");
    assert_eq!(read.as_view().to_owned().quality(), b"!!");
    assert_eq!(contig.as_view().to_owned().sequence(), b"AC");
}

#[test]
fn equality_ignores_private_validation_evidence() {
    let checked = SeqRecord::fastq(b"r", b"AC", b"!!")
        .expect("test record should be valid")
        .into_unchecked();
    let raw = SeqRecord::from_slices(b"r", b"AC", b"!!").expect("test record should be valid");
    assert_eq!(checked, raw);
    assert_eq!(checked.as_view(), raw.as_view());
    assert!(!format!("{checked:?}").contains("evidence"));
    assert!(!format!("{:?}", checked.as_view()).contains("evidence"));
}

#[test]
fn legacy_owned_conversion_uses_only_the_bound_view() {
    struct Adapter;
    impl SeqRecordLike for Adapter {
        fn name(&self) -> &[u8] {
            panic!("must not refetch name")
        }
        fn sequence(&self) -> &[u8] {
            panic!("must not refetch sequence")
        }
        fn quality(&self) -> &[u8] {
            panic!("must not refetch quality")
        }
        fn as_view(&self) -> SeqRecordView<'_> {
            SeqRecordView::fastq(b"r", b"AC", b"!!")
                .expect("test record should be valid")
                .into_unchecked()
        }
    }
    let record = Adapter
        .to_seq_record()
        .expect("test record should be valid");
    assert_eq!(record.name(), b"r");
    assert_eq!(record.sequence(), b"AC");
    assert_eq!(record.quality(), b"!!");
    assert!(record.try_into_fastq().is_ok());
}

#[test]
fn borrowed_and_owned_transitions_preserve_shape_and_fields() {
    let view = SeqRecordView::fastq(b"r", b"AC", b"!!").expect("test record should be valid");
    let owned = view.to_owned();
    let raw: SeqRecord<WithQuality, Unchecked> = owned.into_unchecked();
    let adapted: SeqRecordView<'_, WithQuality, Unchecked> = (&raw).into();
    let checked = adapted
        .try_into_fastq()
        .expect("test record should be valid");
    assert_eq!(
        (checked.name(), checked.sequence(), checked.quality()),
        (&b"r"[..], &b"AC"[..], &b"!!"[..])
    );

    let contig = SeqRecord::fasta(b"c", b"AC")
        .expect("test record should be valid")
        .into_unchecked();
    let borrowed: SeqRecordView<'_, WithoutQuality, Unchecked> = (&contig).into();
    assert_eq!(
        borrowed
            .try_into_fasta()
            .expect("test record should be valid")
            .sequence(),
        b"AC"
    );
}

#[test]
fn checked_constructors_reject_empty_and_mismatched_fields() {
    assert!(SeqRecord::fastq(b"r", b"", b"").is_err());
    assert!(SeqRecordView::fasta(b"r", b"").is_err());
    assert!(SeqRecordView::fastq(b"r", b"AC", b"!").is_err());
    assert!(SeqRecord::from_slices(b"r", b"", b"").is_ok());
}

#[test]
fn legacy_trait_objects_and_borrowed_views_adapt() {
    let record = SeqRecord::fastq(b"r", b"A", b"!").expect("test record should be valid");
    let legacy: &dyn SeqRecordLike = &record;
    let view: SeqRecordView<'_> = legacy.into();
    assert_eq!(
        view.ensure_validated()
            .expect("test record should be valid")
            .quality(),
        b"!"
    );
    let typed = record.as_view();
    let borrowed: SeqRecordView<'_> = (&typed).into();
    assert_eq!(borrowed.quality(), b"!");
}
