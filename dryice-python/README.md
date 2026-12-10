# dryice-python

Python bindings for [dryice](https://github.com/nrminor/dryice), a high-throughput transient container for read-like genomic records.

## Installation

> [!NOTE]
> Publishing to PyPI is coming soon. For now, install from source.

```sh
cd dryice-python
.venv/bin/maturin develop
```

## Quick start

### Writing records

```python
import dryice_python as di

writer = di.Writer.builder().build()
writer.write_record(b"read1", b"ACGTACGT", b"!!!!!!!!")
writer.write_record(b"read2", b"TGCATGCA", b"########")
data = writer.finish()
```

### Reading records

```python
reader = di.Reader.open(data)
for record in reader:
    print(record.name, record.sequence)
```

### Records without quality

Use the same writer with explicit quality omission. Pass `None` for absent quality;
`b""` instead means a quality field is present but empty. A quality-retaining
writer rejects `None`.

```python
writer = di.WriterBuilder().omit_quality().build()
writer.write_record(b"contig", b"ACGT", None)
data = writer.finish()
record = next(iter(di.ReaderBuilder().omit_quality().build(data)))
assert (record.name, record.sequence, record.quality) == (b"contig", b"ACGT", None)
```

Writers do not validate record structure by default. Use
`di.WriterBuilder().validate_records(True)` to require a nonempty sequence and,
when quality is present, matching sequence and quality lengths. Validation occurs
before quality projection. Codec and format constraints still apply by default.

Full-record readers are also unchecked by default. To validate each decoded
record before exposing it, use `di.ReaderBuilder().validate_records(True)`
(and match the writer's codec settings, such as `.omit_quality()`). Validation
errors are raised while iterating. Checked reads cannot be combined with a
partial projection: the builder rejects that configuration.

### Temporary files

For filesystem-backed intermediate data, use `temp_file()` as a context manager. The temporary file is cleaned up when the context exits; cleanup failures are emitted as Python warnings rather than being written directly to stderr by the library.

```python
with di.temp_file() as tmp:
    writer = di.WriterBuilder().build_temp(tmp)
    writer.write_record(b"read1", b"ACGTACGT", b"!!!!!!!!")
    writer.finish()

    reader = di.ReaderBuilder().build_temp(tmp)
    for record in reader:
        print(record.name, record.sequence)
```

Use `tmp.persist(path)` inside the context if an intermediate file should become caller-owned instead of evaporating.

### Selective decoding

```python
reader = di.open_projected(
    data,
    "sequence+key",
    sequence_codec="two_bit_exact",
    quality_codec="binned",
    name_codec="split",
    record_key="bytes8",
)

for record in reader:
    print(record.sequence, record.key)
    assert record.name is None
    assert record.quality is None
```

Selective decoding changes which fields are decoded for each record. `dryice` still reads full blocks from disk, but projected readers only materialize the projection you ask for. In Python, unselected fields are exposed as `None`.

### Compact codecs

```python
writer = (
    di.WriterBuilder()
    .two_bit_exact()
    .binned_quality()
    .split_names()
    .build()
)
```

### Compression

```python
writer = di.WriterBuilder().compression("zstd").build()  # also "lz4", "snappy", or "none"
```

Readers discover compression automatically. The default is `"none"`.

### Record keys

```python
writer = di.WriterBuilder().bytes8_key().build()
writer.write_record_with_key(b"r1", b"ACGT", b"!!!!", b"sortkey!")
data = writer.finish()

reader = di.ReaderBuilder().bytes8_key().build(data)
for record in reader:
    print(record.key)
```

## BioPython integration

See [examples/biopython_integration.py](examples/biopython_integration.py) for a complete example of converting between BioPython `SeqRecord` objects and dryice.

## API reference

The package ships with type stubs (`dryice_python.pyi`) for full IDE support. The main classes are:

- `Writer` / `WriterBuilder` — write records with configurable codecs and keys
- `TempFile` / `TempWriter` — context-managed, file-backed temporary storage for intermediate data
- `Reader` / `ReaderBuilder` — iterate over records with codec verification
- `open_projected(...)` — open a reader with selective decoding for a supported projection
- `Record` — a decoded record with `name`, `sequence`, `quality`, and optional `key` fields; unselected fields are `None` in projected reads
- `temp_file()` — create an owned temporary dryice file suitable for `with` blocks

## About dryice

dryice is a block-oriented temporary storage format optimized for workflows where sequencing records need to move to disk and back quickly. It supports multiple sequence, quality, and name encodings, optional record keys for accelerated sorting, and zero-copy reads in the core Rust library.

For the full project documentation, see the [main repository](https://github.com/nrminor/dryice).
