import { test, expect, describe } from "bun:test";
import { existsSync, unlinkSync } from "node:fs";
import {
  WriterBuilder,
  Reader,
  ReaderBuilder,
  defaultMinimizerKey,
  defaultPrefixKmerKey,
  tempFile,
  withTempFile,
} from "../api.js";

describe("Writer and Reader with default codecs", () => {
  test("round-trip two records", () => {
    const writer = new WriterBuilder().build();
    writer.writeRecord(
      Buffer.from("read1"),
      Buffer.from("ACGTACGT"),
      Buffer.from("!!!!!!!!")
    );
    writer.writeRecord(
      Buffer.from("read2"),
      Buffer.from("TGCATGCA"),
      Buffer.from("########")
    );
    const data = writer.finish();

    const reader = Reader.open(data);
    const records = reader.records();

    expect(records.length).toBe(2);
    expect(Buffer.from(records[0].name).toString()).toBe("read1");
    expect(Buffer.from(records[0].sequence).toString()).toBe("ACGTACGT");
    expect(Buffer.from(records[0].quality).toString()).toBe("!!!!!!!!");
    expect(Buffer.from(records[1].name).toString()).toBe("read2");
    expect(Buffer.from(records[1].sequence).toString()).toBe("TGCATGCA");
  });

  test("empty file", () => {
    const writer = new WriterBuilder().build();
    const data = writer.finish();

    const reader = Reader.open(data);
    const records = reader.records();

    expect(records.length).toBe(0);
  });

  test("many records across block boundaries", () => {
    const writer = new WriterBuilder().targetBlockRecords(10).build();
    for (let i = 0; i < 100; i++) {
      writer.writeRecord(
        Buffer.from(`read_${i}`),
        Buffer.from("ACGTACGT"),
        Buffer.from("!!!!!!!!")
      );
    }
    const data = writer.finish();

    const reader = Reader.open(data);
    const records = reader.records();

    expect(records.length).toBe(100);
    expect(Buffer.from(records[0].name).toString()).toBe("read_0");
    expect(Buffer.from(records[99].name).toString()).toBe("read_99");
  });
});

describe("Writer and Reader with TwoBitExact codec", () => {
  test("round-trip with ambiguity", () => {
    const writer = new WriterBuilder().twoBitExact().build();
    writer.writeRecord(
      Buffer.from("r1"),
      Buffer.from("ACNGT"),
      Buffer.from("!!!!!")
    );
    const data = writer.finish();

    const reader = new ReaderBuilder().twoBitExact().build(data);
    const records = reader.records();

    expect(records.length).toBe(1);
    expect(Buffer.from(records[0].sequence).toString()).toBe("ACNGT");
  });
});

describe("Writer and Reader with compact codecs", () => {
  test("round-trip with all compact codecs", () => {
    const writer = new WriterBuilder()
      .twoBitExact()
      .binnedQuality()
      .splitNames()
      .build();
    writer.writeRecord(
      Buffer.from("instrument:run:flowcell 1:N:0:ATCACG"),
      Buffer.from("ACGTACGT"),
      Buffer.from("!!!!!!!!")
    );
    const data = writer.finish();

    const reader = new ReaderBuilder()
      .twoBitExact()
      .binnedQuality()
      .splitNames()
      .build(data);
    const records = reader.records();

    expect(records.length).toBe(1);
    expect(Buffer.from(records[0].sequence).toString()).toBe("ACGTACGT");
    expect(records[0].quality.length).toBe(8);
  });

  test("selective decoding sequence only", () => {
    const writer = new WriterBuilder()
      .twoBitExact()
      .binnedQuality()
      .splitNames()
      .build();
    writer.writeRecord(
      Buffer.from("read1 desc"),
      Buffer.from("ACGTACGT"),
      Buffer.from("!!!!!!!!")
    );
    const data = writer.finish();

    const reader = new ReaderBuilder()
      .twoBitExact()
      .binnedQuality()
      .splitNames()
      .select("sequence")
      .build(data);
    const record = reader.nextRecord();

    expect(record).not.toBeNull();
    expect(Buffer.from(record!.sequence!).toString()).toBe("ACGTACGT");
    expect(record).not.toHaveProperty("name");
    expect(record).not.toHaveProperty("quality");
    expect(record).not.toHaveProperty("key");
  });

  test("selective decoding quality only", () => {
    const writer = new WriterBuilder()
      .twoBitExact()
      .binnedQuality()
      .splitNames()
      .build();
    writer.writeRecord(
      Buffer.from("read1 desc"),
      Buffer.from("ACGTACGT"),
      Buffer.from("!!!!!!!!")
    );
    const data = writer.finish();

    const reader = new ReaderBuilder()
      .twoBitExact()
      .binnedQuality()
      .splitNames()
      .select("quality")
      .build(data);
    const record = reader.nextRecord();

    expect(record).not.toBeNull();
    expect(record!.quality).not.toBeNull();
    expect(record!.quality!.length).toBe(8);
    expect(record).not.toHaveProperty("name");
    expect(record).not.toHaveProperty("sequence");
    expect(record).not.toHaveProperty("key");
  });

  test("selective decoding name only", () => {
    const writer = new WriterBuilder()
      .twoBitExact()
      .binnedQuality()
      .splitNames()
      .build();
    writer.writeRecord(
      Buffer.from("read1 desc"),
      Buffer.from("ACGTACGT"),
      Buffer.from("!!!!!!!!")
    );
    const data = writer.finish();

    const reader = new ReaderBuilder()
      .twoBitExact()
      .binnedQuality()
      .splitNames()
      .select("name")
      .build(data);
    const record = reader.nextRecord();

    expect(record).not.toBeNull();
    expect(Buffer.from(record!.name!).toString()).toBe("read1 desc");
    expect(record).not.toHaveProperty("sequence");
    expect(record).not.toHaveProperty("quality");
    expect(record).not.toHaveProperty("key");
  });

  test("selective decoding sequence and key", () => {
    const writer = new WriterBuilder()
      .twoBitExact()
      .binnedQuality()
      .splitNames()
      .bytes8Key()
      .build();
    writer.writeRecordWithKey(
      Buffer.from("read1 desc"),
      Buffer.from("ACGTACGT"),
      Buffer.from("!!!!!!!!"),
      Buffer.from("sortkey!")
    );
    const data = writer.finish();

    const reader = new ReaderBuilder()
      .twoBitExact()
      .binnedQuality()
      .splitNames()
      .bytes8Key()
      .select("sequence", "key")
      .build(data);
    const record = reader.nextRecord();

    expect(record).not.toBeNull();
    expect(Buffer.from(record!.sequence!).toString()).toBe("ACGTACGT");
    expect(Buffer.from(record!.key!).toString()).toBe("sortkey!");
    expect(record).not.toHaveProperty("name");
    expect(record).not.toHaveProperty("quality");
  });

  test("selective decoding rejects unknown field", () => {
    expect(() => {
      // @ts-expect-error Exercise runtime validation for untyped callers.
      new ReaderBuilder().select("banana");
    }).toThrow();
  });

  test("variadic select returns records with omitted properties absent", () => {
    const writer = new WriterBuilder()
      .twoBitExact()
      .binnedQuality()
      .splitNames()
      .build();
    writer.writeRecord(
      Buffer.from("read1 desc"),
      Buffer.from("ACGTACGT"),
      Buffer.from("!!!!!!!!")
    );
    const data = writer.finish();

    const reader = new ReaderBuilder()
      .twoBitExact()
      .binnedQuality()
      .splitNames()
      .select("sequence")
      .build(data);
    const record = reader.nextRecord();

    expect(record).not.toBeNull();
    expect("sequence" in record!).toBe(true);
    expect("name" in record!).toBe(false);
    expect("quality" in record!).toBe(false);
    expect("key" in record!).toBe(false);
  });
});

describe("Temporary files", () => {
  test("round-trips records through a dryice-owned temporary file", () => {
    const tmp = tempFile();
    const path = tmp.path;
    try {
      const writer = new WriterBuilder().buildTemp(tmp);
      writer.writeRecord(
        Buffer.from("read1"),
        Buffer.from("ACGTACGT"),
        Buffer.from("!!!!!!!!")
      );
      expect(writer.finish()).toBeUndefined();

      const reader = new ReaderBuilder().buildTemp(tmp);
      const records = reader.records();

      expect(records.length).toBe(1);
      expect(Buffer.from(records[0].name).toString()).toBe("read1");
      expect(Buffer.from(records[0].sequence).toString()).toBe("ACGTACGT");
    } finally {
      tmp.cleanup();
    }

    expect(existsSync(path)).toBe(false);
  });

  test("withTempFile cleans up after callback returns", () => {
    let path = "";
    const records = withTempFile((tmp) => {
      path = tmp.path;
      const writer = new WriterBuilder().twoBitExact().buildTemp(tmp);
      writer.writeRecord(Buffer.from("r1"), Buffer.from("ACNGT"), Buffer.from("!!!!!"));
      writer.finish();

      return new ReaderBuilder().twoBitExact().buildTemp(tmp).records();
    });

    expect(records.length).toBe(1);
    expect(Buffer.from(records[0].sequence).toString()).toBe("ACNGT");
    expect(existsSync(path)).toBe(false);
  });

  test("withTempFile keeps the file alive until an async callback settles", async () => {
    let path = "";
    const records = await withTempFile(async (tmp) => {
      path = tmp.path;
      const writer = new WriterBuilder().buildTemp(tmp);
      writer.writeRecord(Buffer.from("r1"), Buffer.from("ACGT"), Buffer.from("!!!!"));
      writer.finish();

      await Promise.resolve();
      expect(existsSync(path)).toBe(true);

      return new ReaderBuilder().buildTemp(tmp).records();
    });

    expect(records.length).toBe(1);
    expect(Buffer.from(records[0].sequence).toString()).toBe("ACGT");
    expect(existsSync(path)).toBe(false);
  });

  test("temp writers support kmer-oriented presets", () => {
    const sequence = Buffer.from("ACGTGCTCAGAGACTCAGAGGATTACAGTTTACGTGCTCAGAGACTCAGAGGA");
    const key = defaultMinimizerKey(sequence);
    expect(key).not.toBeNull();

    withTempFile((tmp) => {
      const writer = new WriterBuilder().minimizersWithNames().buildTemp(tmp);
      writer.writeRecordWithKey(Buffer.from("read1"), Buffer.from(""), Buffer.from(""), key!);
      writer.finish();

      const record = new ReaderBuilder().minimizersWithNames().buildTemp(tmp).nextRecord();
      expect(record).not.toBeNull();
      expect(Buffer.from(record!.name!).toString()).toBe("read1");
      expect(record!.key).toEqual(key!);
    });
  });

  test("persist moves the temp file to a caller-owned path", () => {
    const tmp = tempFile();
    const persistedPath = `${tmp.path}.persisted`;
    if (existsSync(persistedPath)) {
      unlinkSync(persistedPath);
    }

    try {
      const writer = new WriterBuilder().buildTemp(tmp);
      writer.writeRecord(Buffer.from("r1"), Buffer.from("ACGT"), Buffer.from("!!!!"));
      writer.finish();

      expect(tmp.persist(persistedPath)).toBe(persistedPath);
      expect(existsSync(persistedPath)).toBe(true);

      const record = new ReaderBuilder().buildTemp(tmp).nextRecord();
      expect(record).not.toBeNull();
      expect(Buffer.from(record!.sequence).toString()).toBe("ACGT");

      tmp.cleanup();
      expect(existsSync(persistedPath)).toBe(true);
    } finally {
      if (existsSync(persistedPath)) {
        unlinkSync(persistedPath);
      }
    }
  });
});

describe("Writer and Reader with record keys", () => {
  test("round-trip with bytes8 key", () => {
    const writer = new WriterBuilder().bytes8Key().build();
    writer.writeRecordWithKey(
      Buffer.from("r1"),
      Buffer.from("ACGT"),
      Buffer.from("!!!!"),
      Buffer.from("sortkey!")
    );
    const data = writer.finish();

    const reader = new ReaderBuilder().bytes8Key().build(data);
    const records = reader.records();

    expect(records.length).toBe(1);
    expect(records[0].key).not.toBeNull();
    expect(Buffer.from(records[0].key!).toString()).toBe("sortkey!");
  });

  test("default prefix kmer key helper returns 8-byte key", () => {
    const key = defaultPrefixKmerKey(Buffer.from("ACGTACGTACGTACGTACGTACGTACGTACG"));
    expect(key).not.toBeNull();
    expect(key!.length).toBe(8);
  });

  test("default minimizer key helper returns 8-byte key", () => {
    const key = defaultMinimizerKey(
      Buffer.from("ACGTGCTCAGAGACTCAGAGGATTACAGTTTACGTGCTCAGAGACTCAGAGGA")
    );
    expect(key).not.toBeNull();
    expect(key!.length).toBe(8);
  });

  test("minimizers preset round-trips key-only payload", () => {
    const writer = new WriterBuilder().minimizers().build();
    const key = defaultMinimizerKey(
      Buffer.from("ACGTGCTCAGAGACTCAGAGGATTACAGTTTACGTGCTCAGAGACTCAGAGGA")
    );
    expect(key).not.toBeNull();
    writer.writeRecordWithKey(Buffer.from(""), Buffer.from(""), Buffer.from(""), key!);
    const data = writer.finish();

    const reader = new ReaderBuilder().minimizers().build(data);
    const record = reader.nextRecord();

    expect(record).not.toBeNull();
    expect(record!.key).toEqual(key!);
    expect(Buffer.from(record!.name!).length).toBe(0);
    expect(Buffer.from(record!.sequence!).length).toBe(0);
    expect(record!.quality).toBeUndefined();
  });

  test("prefix kmers with sequences preset keeps sequence and key", () => {
    const sequence = Buffer.from("ACGTACGTACGTACGTACGTACGTACGTACG");
    const key = defaultPrefixKmerKey(sequence);
    expect(key).not.toBeNull();

    const writer = new WriterBuilder().prefixKmersWithSequences().build();
    writer.writeRecordWithKey(Buffer.from(""), sequence, Buffer.from("!".repeat(sequence.length)), key!);
    const data = writer.finish();

    const reader = new ReaderBuilder().prefixKmersWithSequences().build(data);
    const record = reader.nextRecord();

    expect(record).not.toBeNull();
    expect(record!.key).toEqual(key!);
    expect(Buffer.from(record!.sequence!).toString()).toBe(sequence.toString());
    expect(Buffer.from(record!.name!).length).toBe(0);
    expect(record!.quality).toBeUndefined();
  });
});

describe("Writer error handling", () => {
  test("rejects write after finish", () => {
    const writer = new WriterBuilder().build();
    writer.finish();

    expect(() => {
      writer.writeRecord(
        Buffer.from("r1"),
        Buffer.from("ACGT"),
        Buffer.from("!!!!")
      );
    }).toThrow();
  });

  test("rejects double finish", () => {
    const writer = new WriterBuilder().build();
    writer.finish();

    expect(() => {
      writer.finish();
    }).toThrow();
  });
});

describe("Reader iteration", () => {
  test("nextRecord returns records then null", () => {
    const writer = new WriterBuilder().build();
    writer.writeRecord(
      Buffer.from("r1"),
      Buffer.from("ACGT"),
      Buffer.from("!!!!")
    );
    const data = writer.finish();

    const reader = Reader.open(data);
    const first = reader.nextRecord();
    expect(first).not.toBeNull();
    expect(Buffer.from(first!.name).toString()).toBe("r1");

    const second = reader.nextRecord();
    expect(second).toBeNull();
  });
});

describe("Block compression", () => {
  const algorithms = [["none", 0], ["zstd", 1], ["lz4", 2], ["snappy", 3]] as const;
  const sequence = Buffer.from("ACGT".repeat(20000));
  const quality = Buffer.from("!".repeat(sequence.length));
  const key = Buffer.from("sortkey!");

  for (const [algorithm, representation] of algorithms) {
    test(`${algorithm} encodes multiple blocks and a large field`, () => {
      const builder = new WriterBuilder();
      expect(builder.compression(algorithm)).toBe(builder);
      const writer = builder.targetBlockRecords(1).build();
      for (let i = 0; i < 2; i++) {
        writer.writeRecord(Buffer.from(`read${i}`), sequence, quality);
      }
      const data = writer.finish();
      expect(data.subarray(0, 4).toString()).toBe("DRYI");
      expect(data.readUInt16LE(4)).toBe(representation === 0 ? 1 : 2);
      if (representation !== 0) {
        expect(data[160 + 16]).toBe(representation); // first block's sequence section
      }
      const headerSize = representation === 0 ? 152 : 200;
      const payloadSize = Number(data.readBigUInt64LE(8 + 120) + data.readBigUInt64LE(8 + 128));
      expect(data.readUInt32LE(8 + headerSize + payloadSize)).toBe(1);
      const records = Reader.open(data).records();
      expect(records).toHaveLength(2);
      expect(records[1].name.toString()).toBe("read1");
      expect(records[0].sequence).toEqual(sequence);
      expect(records[1].quality).toEqual(quality);
    });

    test(`${algorithm} supports compact keyed projections and key-only presets`, () => {
      const writer = new WriterBuilder().compression(algorithm).twoBitExact()
        .binnedQuality().splitNames().bytes8Key().build();
      writer.writeRecordWithKey(Buffer.from("read1 desc"), sequence, quality, key);
      const data = writer.finish();
      const record = new ReaderBuilder().twoBitExact().binnedQuality().splitNames()
        .bytes8Key().select("sequence", "key").build(data).nextRecord();
      expect(record!.sequence).toEqual(sequence);
      expect(record!.key).toEqual(key);
      expect("name" in record!).toBe(false);

      const projectedKey = new ReaderBuilder().twoBitExact().binnedQuality().splitNames()
        .bytes8Key().select("key").build(data).nextRecord();
      expect(projectedKey!.key).toEqual(key);

      const keyWriter = new WriterBuilder().compression(algorithm).minimizers().build();
      keyWriter.writeRecordWithKey(Buffer.alloc(0), Buffer.alloc(0), Buffer.alloc(0), key);
      const keyRecord = new ReaderBuilder().minimizers()
        .build(keyWriter.finish()).nextRecord();
      expect(keyRecord!.key).toEqual(key);
    });

    test(`${algorithm} supports temp files and cleanup`, () => {
      let path = "";
      withTempFile((tmp) => {
        path = tmp.path;
        const writer = new WriterBuilder().compression(algorithm).buildTemp(tmp);
        writer.writeRecord(Buffer.from("temp"), sequence, quality);
        writer.finish();
        const record = new ReaderBuilder().buildTemp(tmp).nextRecord();
        expect(record!.sequence).toEqual(sequence);
      });
      expect(existsSync(path)).toBe(false);
    });
  }

  test("invalid compression leaves the previous choice intact; none resets it", () => {
    const builder = new WriterBuilder().compression("zstd");
    try {
      // @ts-expect-error exercising runtime validation
      builder.compression("invalid");
      throw new Error("expected invalid compression to fail");
    } catch (error) {
      expect((error as Error & { code: string }).code).toBe("InvalidArg");
    }
    const writer = builder.build();
    writer.writeRecord(Buffer.from("name"), sequence, quality);
    const compressed = writer.finish();
    expect(compressed.readUInt16LE(4)).toBe(2);
    expect(compressed[176]).toBe(1);
    const reset = builder.compression("none").build();
    reset.writeRecord(Buffer.from("name"), sequence, quality);
    expect(reset.finish().readUInt16LE(4)).toBe(1);
  });
});

test('quality absence and validation are independent', () => {
  const name = Buffer.from('contig');
  const seq = Buffer.from('ACGT');
  const writer = new WriterBuilder().omitQuality().build();
  writer.writeRecord(name, seq, null);
  writer.writeRecord(name, seq, Buffer.from('!'));
  const records = new ReaderBuilder().omitQuality().build(writer.finish()).records();
  expect(records.map(r => [r.name.toString(), r.sequence.toString(), r.quality])).toEqual([
    ['contig', 'ACGT', undefined], ['contig', 'ACGT', undefined],
  ]);
  const checked = new WriterBuilder().validateRecords(true).build();
  expect(() => checked.writeRecord(name, seq, Buffer.from('!'))).toThrow();
  const unchecked = new WriterBuilder().build();
  unchecked.writeRecord(name, seq, Buffer.from('!'));
  expect(() => unchecked.writeRecord(name, seq, null)).toThrow();
});

test('empty quality is present, including on unchecked malformed rows', () => {
  const writer = new WriterBuilder().build();
  writer.writeRecord(Buffer.from('read'), Buffer.from('AC'), Buffer.alloc(0));
  const record = Reader.open(writer.finish()).nextRecord()!;
  expect(record.quality).toEqual(Buffer.alloc(0));
  expect(record.sequence.toString()).toBe('AC');
});

test('sequence-only keyed compressed temporary files and projections', () => {
  withTempFile(tmp => {
    const key = Buffer.from('12345678');
    const writer = new WriterBuilder().omitQuality().bytes8Key().compression('zstd').buildTemp(tmp);
    writer.writeRecordWithKey(Buffer.from('contig'), Buffer.from('ACGT'), null, key);
    writer.finish();
    const record = new ReaderBuilder().omitQuality().bytes8Key().buildTemp(tmp).nextRecord()!;
    expect(record.name.toString()).toBe('contig');
    expect(record.sequence.toString()).toBe('ACGT');
    expect(record.quality).toBeUndefined();
    expect(record.key).toEqual(key);
    const projected = new ReaderBuilder().omitQuality().bytes8Key().select('sequence', 'key').buildTemp(tmp).nextRecord()!;
    expect(projected.sequence.toString()).toBe('ACGT');
    expect(projected.key).toEqual(key);
    expect(projected).not.toHaveProperty('quality');
    expect(projected).not.toHaveProperty('name');
  });
});

test('sequence-only name and sequence projections remain selectable', () => {
  const writer = new WriterBuilder().omitQuality().build();
  writer.writeRecord(Buffer.from('contig'), Buffer.from('ACGT'), null);
  const data = writer.finish();
  expect(new ReaderBuilder().omitQuality().select('name').build(data).nextRecord()!.name.toString()).toBe('contig');
  expect(new ReaderBuilder().omitQuality().select('sequence').build(data).nextRecord()!.sequence.toString()).toBe('ACGT');
  expect(() => new ReaderBuilder().omitQuality().select('quality').build(data)).toThrow();
});

test('checked reads validate full rows and reject partial selections', () => {
  const writer = new WriterBuilder().build();
  writer.writeRecord(Buffer.from('bad'), Buffer.from('ACGT'), Buffer.from('!'));
  const data = writer.finish();
  expect(new ReaderBuilder().build(data).nextRecord()!.quality.toString()).toBe('!');
  expect(() => new ReaderBuilder().validateRecords(true).build(data).nextRecord()).toThrow();
  expect(() => new ReaderBuilder().validateRecords(true).select('name').build(data)).toThrow();
  const contigs = new WriterBuilder().omitQuality().build();
  contigs.writeRecord(Buffer.from('empty'), Buffer.alloc(0), null);
  contigs.writeRecord(Buffer.from('valid'), Buffer.from('ACGT'), null);
  const contigData = contigs.finish();
  expect(() => new ReaderBuilder().omitQuality().validateRecords(true).build(contigData).nextRecord()).toThrow();
  const valid = new WriterBuilder().omitQuality().build();
  valid.writeRecord(Buffer.from('valid'), Buffer.from('ACGT'), null);
  expect(new ReaderBuilder().omitQuality().validateRecords(true).build(valid.finish()).nextRecord()!.sequence.toString()).toBe('ACGT');
});
