export type Field = 'name' | 'sequence' | 'quality' | 'key'

export type FullRecord<Q extends boolean = true> = {
  name: Buffer
  sequence: Buffer
  key?: Buffer
} & (Q extends true ? { quality: Buffer } : { quality?: undefined })

type HasField<F extends readonly Field[], T extends Field> = T extends F[number]
  ? true
  : false

export type ProjectedRecord<F extends readonly Field[], Q extends boolean = true> =
  (HasField<F, 'name'> extends true ? { name: Buffer } : {}) &
  (HasField<F, 'sequence'> extends true ? { sequence: Buffer } : {}) &
  (HasField<F, 'quality'> extends true ? (Q extends true ? { quality: Buffer } : { quality?: undefined }) : {}) &
  (HasField<F, 'key'> extends true ? { key: Buffer } : {})

export declare class Reader<F extends readonly Field[] | null = null, Q extends boolean = true> {
  static open(data: Buffer): Reader<null>
  nextRecord(): (F extends readonly Field[] ? ProjectedRecord<F, Q> : FullRecord<Q>) | null
  records(): Array<F extends readonly Field[] ? ProjectedRecord<F, Q> : FullRecord<Q>>
}

export declare class ReaderBuilder<F extends readonly Field[] | null = null, Q extends boolean = true> {
  constructor()
  twoBitExact(): ReaderBuilder<F, Q>
  twoBitLossyN(): ReaderBuilder<F, Q>
  binnedQuality(): ReaderBuilder<F, true>
  omitQuality(): ReaderBuilder<F, false>
  validateRecords(validate: boolean): ReaderBuilder<F, Q>
  splitNames(): ReaderBuilder<F, Q>
  bytes8Key(): ReaderBuilder<F, Q>
  prefixKmers(): ReaderBuilder<F, false>
  prefixKmersWithSequences(): ReaderBuilder<F, false>
  prefixKmersWithNames(): ReaderBuilder<F, false>
  minimizers(): ReaderBuilder<F, false>
  minimizersWithSequences(): ReaderBuilder<F, false>
  minimizersWithNames(): ReaderBuilder<F, false>
  select<const G extends readonly Field[]>(...fields: G): ReaderBuilder<G, Q>
  build(data: Buffer): Reader<F, Q>
  buildTemp(tempFile: TempFile): Reader<F, Q>
}

export declare class Writer {
  writeRecord(name: Buffer, sequence: Buffer, quality?: Buffer | null): void
  writeRecordWithKey(name: Buffer, sequence: Buffer, quality: Buffer | null | undefined, key: Buffer): void
  finish(): Buffer
}

export declare class WriterBuilder {
  constructor()
  twoBitExact(): this
  twoBitLossyN(): this
  binnedQuality(): this
  omitQuality(): this
  validateRecords(validate: boolean): this
  splitNames(): this
  bytes8Key(): this
  prefixKmers(): this
  prefixKmersWithSequences(): this
  prefixKmersWithNames(): this
  minimizers(): this
  minimizersWithSequences(): this
  minimizersWithNames(): this
  compression(algorithm: 'none' | 'zstd' | 'lz4' | 'snappy'): this
  targetBlockRecords(n: number): this
  build(): Writer
  buildTemp(tempFile: TempFile): TempWriter
}

export declare class TempFile {
  constructor()
  readonly path: string
  cleanup(): void
  persist(path: string): string
}

export declare class TempWriter {
  writeRecord(name: Buffer, sequence: Buffer, quality?: Buffer | null): void
  writeRecordWithKey(name: Buffer, sequence: Buffer, quality: Buffer | null | undefined, key: Buffer): void
  finish(): void
}

export declare function defaultPrefixKmerKey(sequence: Buffer): Buffer | null
export declare function defaultMinimizerKey(sequence: Buffer): Buffer | null
export declare function tempFile(): TempFile
export declare function withTempFile<T>(callback: (tempFile: TempFile) => T): T
