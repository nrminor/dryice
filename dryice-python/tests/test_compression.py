"""Compression selection across Python writer and reader profiles."""

import os

import dryice_python as di
import pytest


ALGORITHMS = [("none", 0), ("zstd", 1), ("lz4", 2), ("snappy", 3)]


def assert_format(data, representation):
    assert int.from_bytes(data[4:6], "little") == (1 if representation == 0 else 2)
    if representation:
        # Three v2 field encodings follow the 8-byte file and 152-byte block headers.
        assert [data[160 + 16 * i] for i in range(3)] == [representation] * 3


@pytest.mark.parametrize("algorithm,representation", ALGORITHMS)
@pytest.mark.parametrize("compact", [False, True])
def test_compression_multiblock_and_projections(algorithm, representation, compact):
    builder = (
        di.WriterBuilder().compression(algorithm).target_block_records(1).bytes8_key()
    )
    reader_builder = di.ReaderBuilder().bytes8_key()
    options = {"record_key": "bytes8"}
    if compact:
        builder.two_bit_exact().binned_quality().split_names()
        reader_builder.two_bit_exact().binned_quality().split_names()
        options.update(
            sequence_codec="two_bit_exact", quality_codec="binned", name_codec="split"
        )

    writer = builder.build()
    sequence = b"ACGT" * 20000
    for i in range(3):
        writer.write_record_with_key(
            f"read{i} desc".encode(),
            sequence,
            b"!" * len(sequence),
            f"key{i:05}".encode(),
        )
    data = writer.finish()
    assert_format(data, representation)

    records = list(reader_builder.build(data))
    assert len(records) == 3
    assert [r.name for r in records] == [f"read{i} desc".encode() for i in range(3)]
    assert all(
        r.sequence == sequence and len(r.quality) == len(sequence) for r in records
    )
    assert [r.key for r in records] == [f"key{i:05}".encode() for i in range(3)]

    projected = list(di.open_projected(data, "sequence+key", **options))
    assert len(projected) == 3
    assert all(
        r.sequence == sequence and r.name is None and r.quality is None
        for r in projected
    )
    assert [r.key for r in projected] == [r.key for r in records]
    keys = list(di.open_projected(data, "key", **options))
    assert [r.key for r in keys] == [r.key for r in records]
    assert all(
        r.name is None and r.sequence is None and r.quality is None for r in keys
    )


@pytest.mark.parametrize("algorithm,representation", ALGORITHMS)
def test_compression_temp_file(algorithm, representation):
    with di.temp_file() as tmp:
        path = tmp.path
        writer = di.WriterBuilder().compression(algorithm).build_temp(tmp)
        writer.write_record(b"name", b"ACGT" * 20000, b"!" * 80000)
        assert writer.finish() is None
        with open(path, "rb") as file:
            assert_format(file.read(), representation)
        records = list(di.ReaderBuilder().build_temp(tmp))
        assert len(records) == 1
        assert records[0].sequence == b"ACGT" * 20000
    assert not os.path.exists(path)


@pytest.mark.parametrize("algorithm,representation", ALGORITHMS)
def test_compression_key_only_preset(algorithm, representation):
    writer = di.WriterBuilder().compression(algorithm).minimizers().build()
    writer.write_record_with_key(b"", b"", b"", b"sortkey!")
    data = writer.finish()
    assert int.from_bytes(data[4:6], "little") == (1 if representation == 0 else 2)
    records = list(di.ReaderBuilder().minimizers().build(data))
    assert len(records) == 1
    assert records[0].key == b"sortkey!"


def test_default_output_is_v1():
    writer = di.WriterBuilder().build()
    writer.write_record(b"name", b"ACGT", b"!!!!")
    assert_format(writer.finish(), 0)


@pytest.mark.parametrize("algorithm,representation", ALGORITHMS[1:])
def test_invalid_selection_preserves_previous_and_none_resets(
    algorithm, representation
):
    builder = di.WriterBuilder().compression(algorithm)
    with pytest.raises(ValueError):
        builder.compression("invalid")
    writer = builder.build()
    writer.write_record(b"name", b"ACGT", b"!!!!")
    assert_format(writer.finish(), representation)

    assert builder.compression("none") is builder
    writer = builder.build()
    writer.write_record(b"name", b"ACGT", b"!!!!")
    assert_format(writer.finish(), 0)
