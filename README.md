# deflate-stone

DEFLATE (RFC 1951) with zlib (RFC 1950) and gzip (RFC 1952) framing for
[stone](https://tarolling.github.io/stone), ported from
[miniz_oxide](https://crates.io/crates/miniz_oxide) 0.9.1.

- `lib.stn` is the library. It follows miniz_oxide's compressor step for step, so its output is
  byte for byte the same at every level, and it decodes what zlib-rs, GNU gzip, and pigz write
  (zopfli's `pigz -11` included).
- `bench/main.stn` compresses and decompresses one file, for the benchmark.
- `harness/` is a Rust program that uses the real crates. `verify` checks stone against
  miniz_oxide, flate2, and zlib-rs, and `bench` times all three.

## Using it

It needs stone 0.4.7 or later. Add it to a project:

```sh
stone add github:tarolling/deflate-stone
```

or write the dependency in `stone.toml` and run `stone fetch`:

```toml
[dependencies]
deflate = { github = "tarolling/deflate-stone", version = "0.1.0" }
```

Then:

```stone
use deflate

data = "hello hello hello hello".bytes()
packed = deflate.gzip_compress(data, deflate.default_level)
assert deflate.gzip_decompress(packed).unwrap() == data
```

| function | what it does |
|---|---|
| `compress(data, level)` | raw DEFLATE |
| `decompress(data)` | raw DEFLATE back, ignoring bytes after the last block |
| `zlib_compress(data, level)` | zlib header, DEFLATE, Adler-32 |
| `zlib_decompress(data)` | checks the header and the Adler-32 |
| `gzip_compress(data, level)` | one gzip member, framed as flate2's `GzEncoder` frames it |
| `gzip_decompress(data)` | one or more members, each CRC-32 and length checked |
| `crc32(data)`, `adler32(data)` | the checksums alone |

Levels run from 0 (stored, no compression) to 10 (miniz_oxide's slowest), with the constants
`best_speed` (1), `default_level` (6), `best_compression` (9), and `uber` (10). A level above 10
acts as 10, and a negative one as 6 with greedy matching, as in miniz_oxide.

Damaged input gives an `err`, never a crash: `"invalid block type"`,
`"invalid stored block length"`, `"invalid code lengths"`, `"invalid literal/length"`,
`"invalid distance"`, `"distance too far back"`, `"unexpected end of input"`,
`"checksum mismatch"`, `"invalid zlib header"`, or `"invalid gzip header"`. gzip's optional
header fields (extra, name, comment, header CRC) are skipped, not checked.

### Which output it matches

The reference is miniz_oxide's one-shot `compress` with `TDEFLFlush::Finish` into a buffer
large enough for all of it, which is what a whole-buffer API makes. Other ways of calling
miniz_oxide can give different (equally valid) output, as seen at level 1 on large or
incompressible input: flate2's encoders feed miniz 32 KiB at a time, and `compress_to_vec`
starts with a buffer half the input's size, which can make miniz return early. `gzip_compress`
frames the one-shot output as flate2's `GzEncoder` does: modification time 0, no name,
operating system 255, and XFL 2 at levels 9 and 10, 4 at levels 0 and 1, else 0.

## Running

```sh
STONE=/path/to/stone sh run.sh 30
```

`run.sh` makes a corpus in `corpus/` from a stone checkout (`STONE_SRC`, default `../stone`):
`source.txt` is the first 2,000,000 bytes of its Rust sources, `small.txt` the first 60,000 of
those, `binary.bin` the first 2 MB of the stone binary, `random.bin` 1 MB of seeded random
bytes, and `repeat.txt` one line said 45,000 times. It builds `bench/main.stn` and the harness,
then runs `verify`, which compresses 155 inputs of awkward lengths and contents at levels -1
to 10 and requires miniz_oxide's bytes for raw, zlib, and gzip, has zlib-rs decode each of
stone's outputs, has stone decode zlib-rs's at levels 1, 6, and 9, and damages 300 zlib streams
to require that stone and zlib-rs agree on each (the same data, or both an error). Last it
times every file at levels 1, 6, and 9, best of the given number of runs (default 5), pinned to
one of the fastest cores on Linux (`PIN` picks the core, `PIN=none` turns pinning off).

The tests in `lib.stn` run with `stone test lib.stn` and `stone test --build lib.stn`.

## Results

Best of 30 runs on one core (`sh run.sh 30`). Intel Core Ultra 7 265K, `stone build` (x86-64
v1), rustc release build with LTO. Both sides time only the call, not file reading. The ratio
is compressed size over original size, stone's and miniz_oxide's being the same bytes.

| file | level | ratio | zlib-rs ratio | compress stone | miniz_oxide | zlib-rs | decompress stone | miniz_oxide | zlib-rs |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| small.txt | 1 | 0.352 | 0.379 | 34 MB/s | 295 MB/s | 590 MB/s | 267 MB/s | 568 MB/s | 1151 MB/s |
| small.txt | 6 | 0.256 | 0.257 | 24 MB/s | 69 MB/s | 142 MB/s | 430 MB/s | 850 MB/s | 1466 MB/s |
| small.txt | 9 | 0.255 | 0.256 | 18 MB/s | 43 MB/s | 76 MB/s | 439 MB/s | 871 MB/s | 1494 MB/s |
| source.txt | 1 | 0.315 | 0.335 | 47 MB/s | 312 MB/s | 566 MB/s | 281 MB/s | 564 MB/s | 1127 MB/s |
| source.txt | 6 | 0.213 | 0.213 | 27 MB/s | 63 MB/s | 136 MB/s | 470 MB/s | 884 MB/s | 1457 MB/s |
| source.txt | 9 | 0.211 | 0.211 | 17 MB/s | 31 MB/s | 73 MB/s | 476 MB/s | 898 MB/s | 1532 MB/s |
| binary.bin | 1 | 0.424 | 0.478 | 40 MB/s | 269 MB/s | 377 MB/s | 206 MB/s | 481 MB/s | 876 MB/s |
| binary.bin | 6 | 0.355 | 0.365 | 19 MB/s | 44 MB/s | 120 MB/s | 276 MB/s | 624 MB/s | 902 MB/s |
| binary.bin | 9 | 0.353 | 0.352 | 12 MB/s | 23 MB/s | 53 MB/s | 278 MB/s | 631 MB/s | 862 MB/s |
| random.bin | 1 | 1.001 | 1.055 | 34 MB/s | 382 MB/s | 164 MB/s | 122 MB/s | 579 MB/s | 619 MB/s |
| random.bin | 6 | 1.000 | 1.000 | 20 MB/s | 70 MB/s | 91 MB/s | 2953 MB/s | 24860 MB/s | 22949 MB/s |
| random.bin | 9 | 1.000 | 1.000 | 21 MB/s | 70 MB/s | 86 MB/s | 2970 MB/s | 24828 MB/s | 23029 MB/s |
| repeat.txt | 1 | 0.007 | 0.012 | 361 MB/s | 10147 MB/s | 7764 MB/s | 3496 MB/s | 15786 MB/s | 15324 MB/s |
| repeat.txt | 6 | 0.003 | 0.006 | 431 MB/s | 1349 MB/s | 6371 MB/s | 2116 MB/s | 7352 MB/s | 15747 MB/s |
| repeat.txt | 9 | 0.003 | 0.003 | 426 MB/s | 1348 MB/s | 1310 MB/s | 2374 MB/s | 7350 MB/s | 5919 MB/s |

## What the numbers said

The ratios are miniz_oxide's to the byte. Against zlib-rs they are within 3% at levels 6 and 9
except on `repeat.txt`, and smaller at level 1, where zlib-rs writes only fixed Huffman codes
(zlib-ng's quick strategy) and so grows random data by 5.5%. Compression runs at 30-55% of
miniz_oxide's speed at levels 6 and 9, and 15% or less at level 1, whose search is cheap enough
that stone's per-byte costs dominate. Decompression runs at about half of miniz_oxide's speed
on text and code, and 44% on the binary.

- A method that changes `self` moves every value of its struct in and out of each call that is
  not inlined. The compressor holds about 34, so recording a literal through a method cost more
  than the work itself; writing it out by hand where it is used doubled level-1 compression of
  random data.
- Decompression appends to its output once per literal or match (`out += byte(sym)`), so what
  is left of the gap is stone's per-operation cost: the append call and the range check on each
  table load. Random data at level 1 is all literals in dynamic Huffman blocks, so it pays most.
- Stored blocks (`random.bin` at levels 6 and 9) and long matches (`repeat.txt`) decode fastest
  but furthest behind miniz_oxide, which copies straight into an output it sized once, while
  stone slices the input (one copy) and appends the slice (another).

## License

MIT; see [LICENSE](LICENSE). This is a port of
[miniz_oxide](https://github.com/Frommi/miniz_oxide) (MIT, Zlib, or Apache 2.0), itself a port
of Rich Geldreich's miniz, and keeps their copyright notices.
