"""Round-trip tests for the dryice Python bindings."""

import os

import dryice_python as di
import pytest


def test_write_and_read_default_codecs():
    """Write records with default codecs and read them back."""
    writer = di.Writer.builder().build()
    writer.write_record(b"read1", b"ACGTACGT", b"!!!!!!!!")
    writer.write_record(b"read2", b"TGCATGCA", b"########")
    data = writer.finish()

    reader = di.Reader.open(data)
    records = list(reader)

    assert len(records) == 2
    assert records[0].name == b"read1"
    assert records[0].sequence == b"ACGTACGT"
    assert records[0].quality == b"!!!!!!!!"
    assert records[1].name == b"read2"
    assert records[1].sequence == b"TGCATGCA"
    assert records[1].quality == b"########"


def test_write_and_read_two_bit_exact():
    """Write with TwoBitExact codec and read back."""
    writer = di.WriterBuilder().two_bit_exact().build()
    writer.write_record(b"r1", b"ACNGT", b"!!!!!")
    data = writer.finish()

    reader = di.ReaderBuilder().two_bit_exact().build(data)
    records = list(reader)

    assert len(records) == 1
    assert records[0].name == b"r1"
    assert records[0].sequence == b"ACNGT"
    assert records[0].quality == b"!!!!!"


def test_write_and_read_compact():
    """Write with full compact codecs and read back."""
    writer = di.WriterBuilder().two_bit_exact().binned_quality().split_names().build()
    writer.write_record(
        b"instrument:run:flowcell 1:N:0:ATCACG", b"ACGTACGT", b"!!!!!!!!"
    )
    data = writer.finish()

    reader = (
        di.ReaderBuilder().two_bit_exact().binned_quality().split_names().build(data)
    )
    records = list(reader)

    assert len(records) == 1
    assert records[0].sequence == b"ACGTACGT"
    assert records[0].quality is not None
    assert len(records[0].quality) == 8


def test_write_and_read_with_key():
    """Write with record keys and read them back."""
    writer = di.WriterBuilder().bytes8_key().build()
    writer.write_record_with_key(b"r1", b"ACGT", b"!!!!", b"sortkey!")
    writer.write_record_with_key(b"r2", b"TGCA", b"####", b"sortkey2")
    data = writer.finish()

    reader = di.ReaderBuilder().bytes8_key().build(data)
    records = list(reader)

    assert len(records) == 2
    assert records[0].key == b"sortkey!"
    assert records[1].key == b"sortkey2"


def test_select_sequence_projection():
    writer = di.WriterBuilder().two_bit_exact().binned_quality().split_names().build()
    writer.write_record(b"read1 desc", b"ACGTACGT", b"!!!!!!!!")
    data = writer.finish()

    reader = di.open_projected(
        data,
        "sequence",
        sequence_codec="two_bit_exact",
        quality_codec="binned",
        name_codec="split",
    )
    record = next(iter(reader))

    assert record.sequence == b"ACGTACGT"
    assert record.name is None
    assert record.quality is None
    assert record.key is None


def test_select_quality_projection():
    writer = di.WriterBuilder().two_bit_exact().binned_quality().split_names().build()
    writer.write_record(b"read1 desc", b"ACGTACGT", b"!!!!!!!!")
    data = writer.finish()

    reader = di.open_projected(
        data,
        "quality",
        sequence_codec="two_bit_exact",
        quality_codec="binned",
        name_codec="split",
    )
    record = next(iter(reader))

    assert record.quality is not None
    assert len(record.quality) == 8
    assert record.name is None
    assert record.sequence is None
    assert record.key is None


def test_select_name_projection():
    writer = di.WriterBuilder().two_bit_exact().binned_quality().split_names().build()
    writer.write_record(b"read1 desc", b"ACGTACGT", b"!!!!!!!!")
    data = writer.finish()

    reader = di.open_projected(
        data,
        "name",
        sequence_codec="two_bit_exact",
        quality_codec="binned",
        name_codec="split",
    )
    record = next(iter(reader))

    assert record.name == b"read1 desc"
    assert record.sequence is None
    assert record.quality is None
    assert record.key is None


def test_select_sequence_and_key_projection():
    writer = (
        di.WriterBuilder()
        .two_bit_exact()
        .binned_quality()
        .split_names()
        .bytes8_key()
        .build()
    )
    writer.write_record_with_key(b"read1 desc", b"ACGTACGT", b"!!!!!!!!", b"sortkey!")
    data = writer.finish()

    reader = di.open_projected(
        data,
        "sequence+key",
        sequence_codec="two_bit_exact",
        quality_codec="binned",
        name_codec="split",
        record_key="bytes8",
    )
    record = next(iter(reader))

    assert record.sequence == b"ACGTACGT"
    assert record.key == b"sortkey!"
    assert record.name is None
    assert record.quality is None


def test_select_rejects_unknown_field():
    try:
        di.open_projected(b"", "banana")
        assert False, "should have raised"
    except ValueError:
        pass


def test_default_prefix_kmer_key_helper():
    key = di.default_prefix_kmer_key(b"ACGTACGTACGTACGTACGTACGTACGTACG")
    assert key is not None
    assert len(key) == 8


def test_default_minimizer_key_helper():
    key = di.default_minimizer_key(
        b"ACGTGCTCAGAGACTCAGAGGATTACAGTTTACGTGCTCAGAGACTCAGAGGA"
    )
    assert key is not None
    assert len(key) == 8


def test_minimizers_builder_preset_round_trips_key_only():
    writer = di.WriterBuilder().minimizers().build()
    key = di.default_minimizer_key(
        b"ACGTGCTCAGAGACTCAGAGGATTACAGTTTACGTGCTCAGAGACTCAGAGGA"
    )
    assert key is not None
    writer.write_record_with_key(b"", b"", b"", key)
    data = writer.finish()

    reader = di.ReaderBuilder().minimizers().build(data)
    records = list(reader)

    assert len(records) == 1
    assert records[0].key == key
    assert records[0].name == b""
    assert records[0].sequence == b""
    assert records[0].quality is None


def test_minimizers_with_names_preset_round_trips_name_and_key():
    writer = di.WriterBuilder().minimizers_with_names().build()
    key = di.default_minimizer_key(
        b"ACGTGCTCAGAGACTCAGAGGATTACAGTTTACGTGCTCAGAGACTCAGAGGA"
    )
    assert key is not None
    writer.write_record_with_key(b"read1", b"", b"", key)
    data = writer.finish()

    reader = di.ReaderBuilder().minimizers_with_names().build(data)
    records = list(reader)

    assert len(records) == 1
    assert records[0].name == b"read1"
    assert records[0].key == key
    assert records[0].sequence == b""
    assert records[0].quality is None


def test_prefix_kmers_with_sequences_preset_round_trips_sequence_and_key():
    writer = di.WriterBuilder().prefix_kmers_with_sequences().build()
    sequence = b"ACGTACGTACGTACGTACGTACGTACGTACG"
    key = di.default_prefix_kmer_key(sequence)
    assert key is not None
    writer.write_record_with_key(b"", sequence, b"!" * len(sequence), key)
    data = writer.finish()

    reader = di.ReaderBuilder().prefix_kmers_with_sequences().build(data)
    records = list(reader)

    assert len(records) == 1
    assert records[0].key == key
    assert records[0].sequence == sequence
    assert records[0].name == b""
    assert records[0].quality is None


def test_empty_file():
    """Write and read an empty file."""
    writer = di.Writer.builder().build()
    data = writer.finish()

    reader = di.Reader.open(data)
    records = list(reader)

    assert len(records) == 0


def test_many_records():
    """Write and read many records to exercise block boundaries."""
    writer = di.WriterBuilder().target_block_records(10).build()
    for i in range(100):
        name = f"read_{i}".encode()
        seq = b"ACGTACGT"
        qual = b"!!!!!!!!"
        writer.write_record(name, seq, qual)
    data = writer.finish()

    reader = di.Reader.open(data)
    records = list(reader)

    assert len(records) == 100
    for i, record in enumerate(records):
        assert record.name == f"read_{i}".encode()
        assert record.sequence == b"ACGTACGT"


def test_record_repr():
    """Record has a useful repr."""
    writer = di.Writer.builder().build()
    writer.write_record(b"my_read", b"ACGT", b"!!!!")
    data = writer.finish()

    reader = di.Reader.open(data)
    record = next(iter(reader))

    assert "my_read" in repr(record)
    assert "4" in repr(record)


def test_temp_file_context_manager_round_trips_and_cleans_up():
    """TempFile supports file-backed writer/reader workflows and cleanup."""
    with di.temp_file() as tmp:
        path = tmp.path
        assert os.path.exists(path)

        writer = di.WriterBuilder().build_temp(tmp)
        writer.write_record(b"read1", b"ACGT", b"!!!!")
        writer.write_record(b"read2", b"TGCA", b"####")
        assert writer.finish() is None

        reader = di.ReaderBuilder().build_temp(tmp)
        records = list(reader)

        assert len(records) == 2
        assert records[0].name == b"read1"
        assert records[1].sequence == b"TGCA"

    assert not os.path.exists(path)


def test_temp_file_supports_codec_and_key_presets():
    """TempFile composes with the same builder presets as buffer writers."""
    sequence = b"ACGTGCTCAGAGACTCAGAGGATTACAGTTTACGTGCTCAGAGACTCAGAGGA"
    key = di.default_minimizer_key(sequence)
    assert key is not None

    with di.temp_file() as tmp:
        writer = di.WriterBuilder().minimizers_with_names().build_temp(tmp)
        writer.write_record_with_key(b"read1", b"", b"", key)
        writer.finish()

        reader = di.ReaderBuilder().minimizers_with_names().build_temp(tmp)
        records = list(reader)

    assert len(records) == 1
    assert records[0].name == b"read1"
    assert records[0].key == key
    assert records[0].sequence == b""
    assert records[0].quality is None


def test_temp_file_persist_keeps_file(tmp_path):
    """persist transfers ownership to the caller."""
    destination = tmp_path / "kept.dryice"

    with di.temp_file() as tmp:
        writer = di.WriterBuilder().build_temp(tmp)
        writer.write_record(b"read1", b"ACGT", b"!!!!")
        writer.finish()

        persisted = tmp.persist(str(destination))

    assert persisted == str(destination)
    assert destination.exists()

    with open(destination, "rb") as file:
        data = file.read()

    reader = di.Reader.open(data)
    records = list(reader)
    assert len(records) == 1
    assert records[0].name == b"read1"


def test_writer_rejects_after_finish():
    """Writer raises after finish() is called."""
    writer = di.Writer.builder().build()
    writer.finish()

    try:
        writer.write_record(b"r1", b"ACGT", b"!!!!")
        assert False, "should have raised"
    except RuntimeError:
        pass


def test_writer_rejects_double_finish():
    """Writer raises on second finish() call."""
    writer = di.Writer.builder().build()
    writer.finish()

    try:
        writer.finish()
        assert False, "should have raised"
    except RuntimeError:
        pass


def test_omitted_quality_round_trip():
    writer = di.WriterBuilder().omit_quality().build()
    writer.write_record(b"a", b"AC", None)
    writer.write_record(b"b", b"GT", b"!!")
    records = list(di.ReaderBuilder().omit_quality().build(writer.finish()))
    assert [(r.name, r.sequence, r.quality) for r in records] == [
        (b"a", b"AC", None), (b"b", b"GT", None)
    ]


def test_unchecked_and_checked_writers():
    writer = di.WriterBuilder().build()
    writer.write_record(b"a", b"AC", b"")
    record = next(iter(di.Reader.open(writer.finish())))
    assert record.quality == b""
    writer = di.WriterBuilder().validate_records(True).build()
    with pytest.raises(RuntimeError):
        writer.write_record(b"a", b"AC", b"")
    with pytest.raises(RuntimeError):
        di.WriterBuilder().build().write_record(b"a", b"AC", None)

    projected = di.WriterBuilder().omit_quality().validate_records(True).build()
    with pytest.raises(RuntimeError):
        projected.write_record(b"bad", b"AC", b"!")
    projected.write_record(b"good", b"AC", None)
    records = list(di.ReaderBuilder().omit_quality().build(projected.finish()))
    assert [(r.name, r.sequence, r.quality) for r in records] == [(b"good", b"AC", None)]


def test_temp_keyed_compressed_omitted_quality():
    with di.TempFile() as temp:
        writer = di.WriterBuilder().omit_quality().bytes8_key().compression("zstd").build_temp(temp)
        writer.write_record_with_key(b"a", b"AC", None, b"12345678")
        writer.finish()
        record = next(iter(di.ReaderBuilder().omit_quality().bytes8_key().build_temp(temp)))
        assert (record.name, record.sequence, record.quality, record.key) == (
            b"a", b"AC", None, b"12345678"
        )


def test_checked_read_rejects_invalid_unchecked_records():
    writer = di.WriterBuilder().build()
    writer.write_record(b"bad", b"AC", b"!")
    data = writer.finish()
    assert next(iter(di.ReaderBuilder().build(data))).quality == b"!"
    with pytest.raises(RuntimeError):
        next(iter(di.ReaderBuilder().validate_records(True).build(data)))

    writer = di.WriterBuilder().omit_quality().build()
    writer.write_record(b"empty", b"", None)
    data = writer.finish()
    assert next(iter(di.ReaderBuilder().omit_quality().build(data))).sequence == b""
    with pytest.raises(RuntimeError):
        next(iter(di.ReaderBuilder().omit_quality().validate_records(True).build(data)))


def test_checked_read_valid_contig_from_temp():
    with di.TempFile() as temp:
        writer = di.WriterBuilder().omit_quality().build_temp(temp)
        writer.write_record(b"contig", b"AC", None)
        writer.finish()
        record = next(iter(di.ReaderBuilder().omit_quality().validate_records(True).build_temp(temp)))
        assert (record.name, record.sequence, record.quality) == (b"contig", b"AC", None)


def test_checked_read_rejects_partial_projection():
    writer = di.WriterBuilder().build()
    writer.write_record(b"a", b"AC", b"!!")
    data = writer.finish()
    with pytest.raises(ValueError, match="validation.*full"):
        di.ReaderBuilder().project_sequence().validate_records(True).build(data)
