//! Owned records and borrowed views with independent quality and validation states.
use std::marker::PhantomData;

use crate::error::DryIceError;

mod sealed {
    pub trait Sealed {}
}
/// A sealed marker describing whether quality is present.
pub trait QualityPresence: sealed::Sealed {
    /// Whether the quality field is present.
    const PRESENT: bool;
}
/// A sealed marker describing whether structural validity is guaranteed.
pub trait ValidationState: sealed::Sealed {
    /// Whether structural validity is guaranteed.
    const CHECKED: bool;
}
/// Quality is present, even if its bytes are empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WithQuality;
/// Quality is absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WithoutQuality;
/// No structural guarantee is advertised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unchecked;
/// The sequence is nonempty and, when present, quality has matching length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checked;
impl sealed::Sealed for WithQuality {}
impl sealed::Sealed for WithoutQuality {}
impl sealed::Sealed for Unchecked {}
impl sealed::Sealed for Checked {}
impl QualityPresence for WithQuality {
    const PRESENT: bool = true;
}
impl QualityPresence for WithoutQuality {
    const PRESENT: bool = false;
}
impl ValidationState for Unchecked {
    const CHECKED: bool = false;
}
impl ValidationState for Checked {
    const CHECKED: bool = true;
}

fn validate(sequence: &[u8], quality: Option<&[u8]>) -> Result<(), DryIceError> {
    if sequence.is_empty() {
        return Err(DryIceError::MissingRequiredField { field: "sequence" });
    }
    if let Some(quality) = quality
        && sequence.len() != quality.len()
    {
        return Err(DryIceError::MismatchedSequenceAndQualityLengths {
            sequence_len: sequence.len(),
            quality_len: quality.len(),
        });
    }
    Ok(())
}

/// Read-only field capabilities. These traits do not certify validation.
pub mod validated {
    /// Access to name and sequence, without a validity guarantee.
    pub trait SeqRecordParts {
        /// Record name.
        fn name(&self) -> &[u8];
        /// Sequence bytes.
        fn sequence(&self) -> &[u8];
    }
    /// Access to a present quality field, without a validity guarantee.
    pub trait QualityPart: SeqRecordParts {
        /// Quality bytes.
        fn quality(&self) -> &[u8];
    }
}

/// A three-field interoperability boundary. Implementations do not prove validity.
///
/// ```
/// use dryice::SeqRecordLike;
///
/// struct MyRecord { name: Vec<u8>, sequence: Vec<u8>, quality: Vec<u8> }
/// impl SeqRecordLike for MyRecord {
///     fn name(&self) -> &[u8] { &self.name }
///     fn sequence(&self) -> &[u8] { &self.sequence }
///     fn quality(&self) -> &[u8] { &self.quality }
/// }
/// ```
pub trait SeqRecordLike {
    /// Record name.
    fn name(&self) -> &[u8];
    /// Sequence bytes.
    fn sequence(&self) -> &[u8];
    /// Quality bytes (present even when empty).
    fn quality(&self) -> &[u8];
    /// Snapshot the exact fields used for writing.
    fn as_view(&self) -> SeqRecordView<'_, WithQuality, Unchecked> {
        SeqRecordView::from_slices(self.name(), self.sequence(), self.quality())
    }
    /// Sequence length.
    fn len(&self) -> usize {
        self.sequence().len()
    }
    /// Whether the sequence is empty.
    fn is_empty(&self) -> bool {
        self.sequence().is_empty()
    }
}

/// An owned record with orthogonal quality presence and validation states.
///
/// Absence does not provide a quality accessor:
/// ```compile_fail
/// use dryice::SeqRecord;
/// let record = SeqRecord::from_sequence(b"id", b"AC");
/// record.quality();
/// ```
/// Checked absence also has no quality accessor, even with the legacy trait in scope:
/// ```compile_fail
/// use dryice::{SeqRecord, SeqRecordLike};
/// let record = SeqRecord::fasta(b"id", b"AC").unwrap();
/// record.quality();
/// ```
/// Validation cannot be asserted by assignment:
/// ```compile_fail
/// use dryice::{SeqRecord, WithQuality, Checked};
/// let raw = SeqRecord::from_slices(b"id", b"AC", b"!!").unwrap();
/// let checked: SeqRecord<WithQuality, Checked> = raw;
/// ```
/// Erasing validation does not change quality presence:
/// ```compile_fail
/// use dryice::{SeqRecord, Unchecked, WithQuality};
/// let contig = SeqRecord::fasta(b"id", b"AC").unwrap();
/// let raw: SeqRecord<WithQuality, Unchecked> = contig.into_unchecked();
/// ```
/// Different presence states cannot be mixed into a homogeneous collection:
/// ```compile_fail
/// use dryice::SeqRecord;
/// let read = SeqRecord::from_slices(b"id", b"AC", b"!!").unwrap();
/// let contig = SeqRecord::from_sequence(b"id", b"AC");
/// let records = vec![read, contig];
/// ```
pub struct SeqRecord<P = WithQuality, V = Unchecked> {
    name: Vec<u8>,
    sequence: Vec<u8>,
    quality: Option<Vec<u8>>,
    evidence: bool,
    state: PhantomData<(P, V)>,
}

impl<P, V> Clone for SeqRecord<P, V> {
    fn clone(&self) -> Self {
        self.as_view().to_owned()
    }
}

/// A borrowed record whose evidence is bound to its exact fields.
///
/// ```compile_fail
/// use dryice::SeqRecordView;
/// let view = SeqRecordView { name: b"x", sequence: b"A", quality: Some(b"!") };
/// ```
/// A sequence-only view has no quality accessor, even when capability traits
/// are in scope:
/// ```compile_fail
/// use dryice::{SeqRecordLike, SeqRecordView, validated::QualityPart};
/// let view = SeqRecordView::fasta(b"id", b"AC").unwrap();
/// view.quality();
/// ```
pub struct SeqRecordView<'a, P = WithQuality, V = Unchecked> {
    name: &'a [u8],
    sequence: &'a [u8],
    quality: Option<&'a [u8]>,
    evidence: bool,
    state: PhantomData<(P, V)>,
}

impl<P, V> Copy for SeqRecordView<'_, P, V> {}

impl<P, V> Clone for SeqRecordView<'_, P, V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P, V> PartialEq for SeqRecord<P, V> {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.sequence == other.sequence && self.quality == other.quality
    }
}
impl<P, V> Eq for SeqRecord<P, V> {}
impl<P, V> std::fmt::Debug for SeqRecord<P, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SeqRecord")
            .field("name", &self.name)
            .field("sequence", &self.sequence)
            .field("quality", &self.quality)
            .finish_non_exhaustive()
    }
}
impl<P, V> PartialEq for SeqRecordView<'_, P, V> {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.sequence == other.sequence && self.quality == other.quality
    }
}
impl<P, V> Eq for SeqRecordView<'_, P, V> {}
impl<P, V> std::fmt::Debug for SeqRecordView<'_, P, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SeqRecordView")
            .field("name", &self.name)
            .field("sequence", &self.sequence)
            .field("quality", &self.quality)
            .finish_non_exhaustive()
    }
}

impl SeqRecord {
    /// Construct without semantic validation; retained as a fallible API for compatibility.
    ///
    /// # Errors
    /// This compatibility-shaped constructor currently always succeeds.
    pub fn new(name: Vec<u8>, sequence: Vec<u8>, quality: Vec<u8>) -> Result<Self, DryIceError> {
        Ok(Self {
            name,
            sequence,
            quality: Some(quality),
            evidence: false,
            state: PhantomData,
        })
    }
    /// Copy fields without semantic validation.
    ///
    /// # Errors
    /// This compatibility-shaped constructor currently always succeeds.
    pub fn from_slices(name: &[u8], sequence: &[u8], quality: &[u8]) -> Result<Self, DryIceError> {
        Self::new(name.to_vec(), sequence.to_vec(), quality.to_vec())
    }
    /// Copy a sequence-only record without validation.
    #[must_use]
    pub fn from_sequence(name: &[u8], sequence: &[u8]) -> SeqRecord<WithoutQuality, Unchecked> {
        SeqRecord {
            name: name.to_vec(),
            sequence: sequence.to_vec(),
            quality: None,
            evidence: false,
            state: PhantomData,
        }
    }
    /// Validate and copy a quality-bearing record.
    ///
    /// # Errors
    /// Returns an error if the sequence is empty or quality length differs.
    pub fn fastq(
        name: &[u8],
        sequence: &[u8],
        quality: &[u8],
    ) -> Result<SeqRecord<WithQuality, Checked>, DryIceError> {
        Ok(SeqRecordView::fastq(name, sequence, quality)?.to_owned())
    }
    /// Validate and copy a sequence-only record.
    ///
    /// # Errors
    /// Returns an error if the sequence is empty.
    pub fn fasta(
        name: &[u8],
        sequence: &[u8],
    ) -> Result<SeqRecord<WithoutQuality, Checked>, DryIceError> {
        Ok(SeqRecordView::fasta(name, sequence)?.to_owned())
    }
}
impl<P, V> SeqRecord<P, V> {
    /// Record name.
    #[must_use]
    pub fn name(&self) -> &[u8] {
        &self.name
    }
    /// Sequence bytes.
    #[must_use]
    pub fn sequence(&self) -> &[u8] {
        &self.sequence
    }
    /// Borrow without losing state or evidence.
    #[must_use]
    pub fn as_view(&self) -> SeqRecordView<'_, P, V> {
        SeqRecordView {
            name: &self.name,
            sequence: &self.sequence,
            quality: self.quality.as_deref(),
            evidence: self.evidence,
            state: PhantomData,
        }
    }
    /// Consume and return the name.
    #[must_use]
    pub fn into_name(self) -> Vec<u8> {
        self.name
    }
    /// Consume and return the sequence.
    #[must_use]
    pub fn into_sequence(self) -> Vec<u8> {
        self.sequence
    }
    /// Name as UTF-8.
    ///
    /// # Errors
    /// Returns an error if the name is not UTF-8.
    pub fn name_str(&self) -> Result<&str, std::str::Utf8Error> {
        std::str::from_utf8(&self.name)
    }
    /// Sequence as UTF-8.
    ///
    /// # Errors
    /// Returns an error if the sequence is not UTF-8.
    pub fn sequence_str(&self) -> Result<&str, std::str::Utf8Error> {
        std::str::from_utf8(&self.sequence)
    }
    /// Establish structural validity without copying fields or changing quality presence.
    ///
    /// # Errors
    /// Returns an error if the sequence is empty or present quality length differs.
    pub fn try_into_checked(self) -> Result<SeqRecord<P, Checked>, DryIceError> {
        self.as_view().ensure_validated()?;
        Ok(SeqRecord {
            name: self.name,
            sequence: self.sequence,
            quality: self.quality,
            evidence: true,
            state: PhantomData,
        })
    }
    /// Erase the public validation guarantee while retaining private evidence.
    #[must_use]
    pub fn into_unchecked(self) -> SeqRecord<P, Unchecked> {
        SeqRecord {
            name: self.name,
            sequence: self.sequence,
            quality: self.quality,
            evidence: self.evidence,
            state: PhantomData,
        }
    }
}
impl<V> SeqRecord<WithQuality, V> {
    /// Present quality bytes.
    ///
    /// # Panics
    /// Panics only if an internal quality-presence invariant is violated.
    #[must_use]
    pub fn quality(&self) -> &[u8] {
        self.quality.as_deref().expect("quality presence invariant")
    }
    /// Consume and return quality bytes.
    ///
    /// # Panics
    /// Panics only if an internal quality-presence invariant is violated.
    #[must_use]
    pub fn into_quality(self) -> Vec<u8> {
        self.quality.expect("quality presence invariant")
    }
    /// Consume and return all fields.
    ///
    /// # Panics
    /// Panics only if an internal quality-presence invariant is violated.
    #[must_use]
    pub fn into_parts(self) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        (
            self.name,
            self.sequence,
            self.quality.expect("quality presence invariant"),
        )
    }
    /// Quality as UTF-8.
    ///
    /// # Errors
    /// Returns an error if the quality is not UTF-8.
    pub fn quality_str(&self) -> Result<&str, std::str::Utf8Error> {
        std::str::from_utf8(self.quality())
    }
}
impl SeqRecord<WithQuality, Unchecked> {
    /// Validate and retain quality presence.
    ///
    /// # Errors
    /// Returns an error if the sequence is empty or quality length differs.
    pub fn try_into_fastq(self) -> Result<SeqRecord<WithQuality, Checked>, DryIceError> {
        self.try_into_checked()
    }
}
impl SeqRecord<WithoutQuality, Unchecked> {
    /// Validate and retain quality absence.
    ///
    /// # Errors
    /// Returns an error if the sequence is empty.
    pub fn try_into_fasta(self) -> Result<SeqRecord<WithoutQuality, Checked>, DryIceError> {
        self.try_into_checked()
    }
}
impl<'a> SeqRecordView<'a> {
    /// Borrow three fields without validation.
    #[must_use]
    pub fn from_slices(name: &'a [u8], sequence: &'a [u8], quality: &'a [u8]) -> Self {
        Self {
            name,
            sequence,
            quality: Some(quality),
            evidence: false,
            state: PhantomData,
        }
    }
    /// Borrow sequence-only fields without validation.
    #[must_use]
    pub fn from_sequence(
        name: &'a [u8],
        sequence: &'a [u8],
    ) -> SeqRecordView<'a, WithoutQuality, Unchecked> {
        SeqRecordView {
            name,
            sequence,
            quality: None,
            evidence: false,
            state: PhantomData,
        }
    }
    /// Borrow and validate quality-bearing fields.
    ///
    /// # Errors
    /// Returns an error if the sequence is empty or quality length differs.
    pub fn fastq(
        name: &'a [u8],
        sequence: &'a [u8],
        quality: &'a [u8],
    ) -> Result<SeqRecordView<'a, WithQuality, Checked>, DryIceError> {
        Self::from_slices(name, sequence, quality).ensure_validated()
    }
    /// Borrow and validate sequence-only fields.
    ///
    /// # Errors
    /// Returns an error if the sequence is empty.
    pub fn fasta(
        name: &'a [u8],
        sequence: &'a [u8],
    ) -> Result<SeqRecordView<'a, WithoutQuality, Checked>, DryIceError> {
        Self::from_sequence(name, sequence).ensure_validated()
    }
}
impl<'a, P: QualityPresence> SeqRecordView<'a, P, Unchecked> {
    pub(crate) fn from_decoded(
        name: &'a [u8],
        sequence: &'a [u8],
        quality: Option<&'a [u8]>,
    ) -> Result<Self, DryIceError> {
        if quality.is_some() != P::PRESENT {
            return Err(DryIceError::CorruptBlockLayout {
                message: "quality presence does not match codec",
            });
        }
        Ok(Self {
            name,
            sequence,
            quality,
            evidence: false,
            state: PhantomData,
        })
    }

    /// Attach cached validation only for the exact current decoded row.
    ///
    /// The decoder must set `validated` only after successful validation of
    /// these exact fields, and clear its cache before any field can change.
    pub(crate) fn with_decoded_evidence(mut self, validated: bool) -> Self {
        self.evidence = validated;
        self
    }
}
impl<'a, P, V> SeqRecordView<'a, P, V> {
    /// Record name.
    #[must_use]
    pub fn name(&self) -> &'a [u8] {
        self.name
    }
    /// Sequence bytes.
    #[must_use]
    pub fn sequence(&self) -> &'a [u8] {
        self.sequence
    }
    pub(crate) fn quality_option(&self) -> Option<&'a [u8]> {
        self.quality
    }
    /// Copy fields while preserving state and evidence.
    pub fn to_owned(&self) -> SeqRecord<P, V> {
        SeqRecord {
            name: self.name.to_vec(),
            sequence: self.sequence.to_vec(),
            quality: self.quality.map(<[u8]>::to_vec),
            evidence: self.evidence,
            state: PhantomData,
        }
    }
    /// Establish structural validity, reusing evidence for these exact bytes.
    ///
    /// # Errors
    /// Returns an error if the sequence is empty or present quality length differs.
    pub fn ensure_validated(&self) -> Result<SeqRecordView<'a, P, Checked>, DryIceError> {
        if !self.evidence {
            validate(self.sequence, self.quality)?;
        }
        Ok(SeqRecordView {
            name: self.name,
            sequence: self.sequence,
            quality: self.quality,
            evidence: true,
            state: PhantomData,
        })
    }
    /// Establish structural validity without changing quality presence.
    ///
    /// # Errors
    /// Returns an error if the sequence is empty or present quality length differs.
    pub fn try_into_checked(self) -> Result<SeqRecordView<'a, P, Checked>, DryIceError> {
        self.ensure_validated()
    }
    /// Erase the public validation guarantee, retaining private evidence.
    #[must_use]
    pub fn into_unchecked(self) -> SeqRecordView<'a, P, Unchecked> {
        SeqRecordView {
            name: self.name,
            sequence: self.sequence,
            quality: self.quality,
            evidence: self.evidence,
            state: PhantomData,
        }
    }
}
impl<'a, V> SeqRecordView<'a, WithQuality, V> {
    /// Present quality bytes.
    ///
    /// # Panics
    /// Panics only if an internal quality-presence invariant is violated.
    #[must_use]
    pub fn quality(&self) -> &'a [u8] {
        self.quality.expect("quality presence invariant")
    }
}
impl<'a> SeqRecordView<'a, WithQuality, Unchecked> {
    /// Validate without changing presence.
    ///
    /// # Errors
    /// Returns an error if the sequence is empty or quality length differs.
    pub fn try_into_fastq(self) -> Result<SeqRecordView<'a, WithQuality, Checked>, DryIceError> {
        self.ensure_validated()
    }
}
impl<'a> SeqRecordView<'a, WithoutQuality, Unchecked> {
    /// Validate without changing presence.
    ///
    /// # Errors
    /// Returns an error if the sequence is empty.
    pub fn try_into_fasta(self) -> Result<SeqRecordView<'a, WithoutQuality, Checked>, DryIceError> {
        self.ensure_validated()
    }
}
impl<P, V> validated::SeqRecordParts for SeqRecord<P, V> {
    fn name(&self) -> &[u8] {
        self.name()
    }
    fn sequence(&self) -> &[u8] {
        self.sequence()
    }
}
impl<V> validated::QualityPart for SeqRecord<WithQuality, V> {
    fn quality(&self) -> &[u8] {
        self.quality()
    }
}
impl<P, V> validated::SeqRecordParts for SeqRecordView<'_, P, V> {
    fn name(&self) -> &[u8] {
        self.name()
    }
    fn sequence(&self) -> &[u8] {
        self.sequence()
    }
}
impl<V> validated::QualityPart for SeqRecordView<'_, WithQuality, V> {
    fn quality(&self) -> &[u8] {
        self.quality()
    }
}
impl<V> SeqRecordLike for SeqRecord<WithQuality, V> {
    fn name(&self) -> &[u8] {
        self.name()
    }
    fn sequence(&self) -> &[u8] {
        self.sequence()
    }
    fn quality(&self) -> &[u8] {
        self.quality()
    }
    fn as_view(&self) -> SeqRecordView<'_, WithQuality, Unchecked> {
        self.as_view().into_unchecked()
    }
}
impl<V> SeqRecordLike for SeqRecordView<'_, WithQuality, V> {
    fn name(&self) -> &[u8] {
        self.name()
    }
    fn sequence(&self) -> &[u8] {
        self.sequence()
    }
    fn quality(&self) -> &[u8] {
        self.quality()
    }
    fn as_view(&self) -> SeqRecordView<'_, WithQuality, Unchecked> {
        (*self).into_unchecked()
    }
}
impl<'a, T: SeqRecordLike + ?Sized> From<&'a T> for SeqRecordView<'a, WithQuality, Unchecked> {
    fn from(value: &'a T) -> Self {
        value.as_view()
    }
}
impl<'a, V> From<&'a SeqRecord<WithoutQuality, V>> for SeqRecordView<'a, WithoutQuality, V> {
    fn from(value: &'a SeqRecord<WithoutQuality, V>) -> Self {
        value.as_view()
    }
}
impl<'a, 'b: 'a, V> From<&'a SeqRecordView<'b, WithoutQuality, V>>
    for SeqRecordView<'a, WithoutQuality, V>
{
    fn from(value: &'a SeqRecordView<'b, WithoutQuality, V>) -> Self {
        *value
    }
}
impl<P, V> std::fmt::Display for SeqRecord<P, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = std::str::from_utf8(&self.name).unwrap_or("<non-utf8>");
        let seq = std::str::from_utf8(&self.sequence).unwrap_or("<non-utf8>");
        write!(f, "{name}\t{seq}\t({} bp)", self.sequence.len())
    }
}
/// Convenience conversion for legacy three-field records.
pub trait SeqRecordExt: SeqRecordLike {
    /// Copy fields without semantic validation.
    ///
    /// # Errors
    /// This compatibility-shaped conversion currently always succeeds.
    fn to_seq_record(&self) -> Result<SeqRecord, DryIceError> {
        Ok(SeqRecordLike::as_view(self).to_owned())
    }
}
impl<T: SeqRecordLike + ?Sized> SeqRecordExt for T {}
/// A zero-payload legacy record.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EmptyRecord;
impl SeqRecordLike for EmptyRecord {
    fn name(&self) -> &[u8] {
        b""
    }
    fn sequence(&self) -> &[u8] {
        b""
    }
    fn quality(&self) -> &[u8] {
        b""
    }
}
/// Shared empty record value for key-only writes.
pub const EMPTY_RECORD: EmptyRecord = EmptyRecord;
