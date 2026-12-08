//! Checks the stone port of miniz_oxide against the crate and times it against zlib-rs.
//!
//! ```text
//! deflate-harness bench <stone program> <iterations> <files...>
//! deflate-harness verify <stone program>
//! deflate-harness dump <raw|zlib|gzip> <level> <file>
//! ```
//!
//! `bench` requires byte-identical output at levels 1, 6, and 9 and prints a Markdown table.
//! `verify` runs the stone program on inputs of awkward lengths and contents at every level,
//! requires miniz_oxide's bytes, and decodes each side's output with the other's decoder.

use std::hint::black_box;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("bench") if args.len() >= 4 => {
            let iterations = args[2].parse().expect("iterations must be a number");
            bench(Path::new(&args[1]), iterations, &args[3..]);
        }
        Some("verify") if args.len() == 2 => verify(Path::new(&args[1])),
        Some("dump") if args.len() == 4 => dump(&args[1], args[2].parse().unwrap(), &args[3]),
        _ => {
            eprintln!("usage: deflate-harness bench <stone program> <iterations> <files...>");
            eprintln!("       deflate-harness verify <stone program>");
            eprintln!("       deflate-harness dump <raw|zlib|gzip> <level> <file>");
            exit(2);
        }
    }
}

struct Timing {
    size: usize,
    compressed: usize,
    compress: f64,
    decompress: f64,
}

/// What the stone program wrote for one file at one level.
struct Stone {
    raw: Vec<u8>,
    zlib: Vec<u8>,
    gzip: Vec<u8>,
    timing: Timing,
}

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("deflate-stone-{}-{name}", std::process::id()))
}

/// Runs the stone program's `bench` mode on `file` and reads back its three outputs.
fn run_stone(program: &Path, file: &Path, iterations: usize, level: i32) -> Stone {
    let prefix = scratch("out");
    let result = Command::new(program)
        .arg("bench")
        .arg(file)
        .arg(iterations.to_string())
        .arg(level.to_string())
        .arg(&prefix)
        .output()
        .expect("cannot run the stone program");
    if !result.status.success() {
        eprintln!("the stone program failed on {} at level {level}:", file.display());
        eprintln!("{}", String::from_utf8_lossy(&result.stderr));
        exit(1);
    }
    let text = String::from_utf8(result.stdout).unwrap();
    let fields: Vec<&str> = text.split_whitespace().collect();
    let read = |ext: &str| {
        let path = prefix.with_extension(ext);
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        bytes
    };
    Stone {
        raw: read("raw"),
        zlib: read("zlib"),
        gzip: read("gzip"),
        timing: Timing {
            size: fields[0].parse().unwrap(),
            compressed: fields[1].parse().unwrap(),
            compress: fields[2].parse().unwrap(),
            decompress: fields[3].parse().unwrap(),
        },
    }
}

/// Decodes `data` with the stone program's `decode` mode, or gives its error message.
fn stone_decode(program: &Path, kind: &str, data: &[u8]) -> Result<Vec<u8>, String> {
    let input = scratch("in");
    let output = scratch("plain");
    std::fs::write(&input, data).unwrap();
    let result = Command::new(program)
        .args(["decode", kind])
        .arg(&input)
        .arg(&output)
        .output()
        .expect("cannot run the stone program");
    let _ = std::fs::remove_file(&input);
    if !result.status.success() {
        return Err(String::from_utf8_lossy(&result.stderr).trim().to_string());
    }
    let plain = std::fs::read(&output).unwrap();
    let _ = std::fs::remove_file(&output);
    Ok(plain)
}

/// Writes miniz_oxide's (or flate2's, for gzip) compression of a file to stdout.
fn dump(kind: &str, level: i32, path: &str) {
    let data = std::fs::read(path).unwrap();
    let out = compress(kind, level, &data);
    std::io::stdout().write_all(&out).unwrap();
}

fn compress(kind: &str, level: i32, data: &[u8]) -> Vec<u8> {
    match kind {
        "raw" => oneshot(data, level, false),
        "zlib" => oneshot(data, level, true),
        _ => gzip(data, level),
    }
}

/// Frames miniz_oxide's one-shot raw output as flate2's `GzEncoder` frames it.
///
/// flate2 streams through a 32 KiB buffer, which changes miniz's level-1 output on
/// large inputs, so the one-shot body is the reference for a whole-buffer API.
/// A negative level is miniz's default, as zlib's `Z_DEFAULT_COMPRESSION` is.
fn gzip(data: &[u8], level: i32) -> Vec<u8> {
    let xfl = if level >= 9 { 2 } else if (0..=1).contains(&level) { 4 } else { 0 };
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, xfl, 255];
    out.extend(oneshot(data, level, false));
    let mut crc = flate2::Crc::new();
    crc.update(data);
    out.extend(crc.sum().to_le_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out
}

/// Compresses all of `data` in one call to miniz_oxide, into a buffer it can never fill.
///
/// `compress_to_vec` starts with half the input's size, and a full buffer makes miniz
/// return early, which can change its level-1 output on incompressible input.
fn oneshot(data: &[u8], level: i32, zlib: bool) -> Vec<u8> {
    use miniz_oxide::deflate::core::{compress, create_comp_flags_from_zip_params, CompressorOxide, TDEFLFlush, TDEFLStatus};
    let flags = create_comp_flags_from_zip_params(level, if zlib { 15 } else { -15 }, 0);
    let mut c = CompressorOxide::new(flags);
    let mut out = vec![0; data.len() + data.len() / 8 + 1024];
    let (status, used, written) = compress(&mut c, data, &mut out, TDEFLFlush::Finish);
    assert!(status == TDEFLStatus::Done && used == data.len());
    out.truncate(written);
    out
}

/// zlib-rs's window bits for a format: negative for raw, plus 16 for gzip.
fn window_bits(kind: &str) -> i32 {
    match kind {
        "raw" => -15,
        "zlib" => 15,
        _ => 31,
    }
}

fn zlib_rs_compress(kind: &str, level: i32, data: &[u8]) -> Vec<u8> {
    let config = zlib_rs::DeflateConfig { level, window_bits: window_bits(kind), ..Default::default() };
    let mut out = vec![0; zlib_rs::compress_bound(data.len()) + 32];
    let (packed, rc) = zlib_rs::compress_slice(&mut out, data, config);
    assert_eq!(rc, zlib_rs::ReturnCode::Ok);
    packed.to_vec()
}

/// Decodes with zlib-rs into a buffer of the known size, or gives `None` on an error.
fn zlib_rs_decompress(kind: &str, data: &[u8], size: usize) -> Option<Vec<u8>> {
    let config = zlib_rs::InflateConfig { window_bits: window_bits(kind) };
    let mut out = vec![0; size];
    let (plain, rc) = zlib_rs::decompress_slice(&mut out, data, config);
    (rc == zlib_rs::ReturnCode::Ok).then(|| plain.to_vec())
}

/// A small xorshift generator, so the inputs are the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// Makes `n` bytes that repeat earlier runs, at distances up to `reach`, `repeats` of the
    /// time, from an alphabet of `alphabet` bytes.
    fn data(&mut self, n: usize, repeats: u64, reach: usize, alphabet: u64) -> Vec<u8> {
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            if !out.is_empty() && self.next() % 100 < repeats {
                let back = 1 + self.next() as usize % reach.min(out.len());
                let length = 1 + self.next() as usize % 300;
                let start = out.len() - back;
                for i in 0..length.min(n - out.len()) {
                    out.push(out[start + i]);
                }
            } else {
                out.push((self.next() % alphabet) as u8);
            }
        }
        out
    }
}

/// Inputs of awkward lengths and contents, the same on every run.
fn cases() -> Vec<(String, Vec<u8>)> {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut cases: Vec<(String, Vec<u8>)> = Vec::new();
    for n in (0..40).chain([255, 256, 257, 258, 259, 4096]) {
        cases.push((format!("random {n}"), rng.data(n, 0, 1, 256)));
        cases.push((format!("repeats {n}"), rng.data(n, 60, 50, 4)));
        cases.push((format!("zeros {n}"), vec![0; n]));
    }
    // around the 32 KiB window and the 64 KiB LZ buffer that ends a block
    for n in [32767, 32768, 32769, 65535, 65536, 65537, 140_000] {
        cases.push((format!("text {n}"), rng.data(n, 50, 40_000, 40)));
        cases.push((format!("zeros {n}"), vec![0; n]));
    }
    cases.push(("long runs".into(), rng.data(300_000, 30, 1 << 20, 256)));
    cases.push(("far matches".into(), rng.data(500_000, 90, 1 << 20, 256)));
    cases.push(("small alphabet".into(), rng.data(200_000, 20, 100, 3)));
    cases
}

fn verify(program: &Path) {
    let cases = cases();
    let file = scratch("case");
    let mut checks = 0;
    for (name, data) in &cases {
        std::fs::write(&file, data).unwrap();
        for level in -1..=10 {
            let stone = run_stone(program, &file, 1, level);
            for (kind, ours) in [("raw", &stone.raw), ("zlib", &stone.zlib), ("gzip", &stone.gzip)] {
                if *ours != compress(kind, level, data) {
                    eprintln!("{name}: stone's {kind} output at level {level} differs from miniz_oxide's");
                    exit(1);
                }
                if zlib_rs_decompress(kind, ours, data.len()).as_deref() != Some(&data[..]) {
                    eprintln!("{name}: zlib-rs cannot decode stone's {kind} output at level {level}");
                    exit(1);
                }
                checks += 2;
                if [1, 6, 9].contains(&level) {
                    let theirs = zlib_rs_compress(kind, level, data);
                    if stone_decode(program, kind, &theirs).as_deref() != Ok(&data[..]) {
                        eprintln!("{name}: stone cannot decode zlib-rs's {kind} output at level {level}");
                        exit(1);
                    }
                    checks += 1;
                }
            }
        }
    }
    let _ = std::fs::remove_file(&file);
    let corrupted = corrupt(program);
    println!("{} cases, {checks} checks, {corrupted} corrupted streams pass", cases.len());
}

/// Flips bytes of zlib streams and requires stone and zlib-rs to agree: the same data, or both
/// an error. The Adler-32 trailer catches what a damaged block decodes to.
fn corrupt(program: &Path) -> usize {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let mut count = 0;
    for round in 0..300 {
        let data = rng.data(1 + round * 7, 50, 200, 16);
        let mut packed = compress("zlib", (round % 11) as i32, &data);
        for _ in 0..1 + rng.next() % 3 {
            let at = rng.next() as usize % packed.len();
            packed[at] ^= 1 << (rng.next() % 8);
        }
        let theirs = zlib_rs_decompress("zlib", &packed, data.len() * 2 + 1024);
        let ours = stone_decode(program, "zlib", &packed).ok();
        if ours != theirs {
            eprintln!("round {round}: stone gives {:?}, zlib-rs {:?}", ours.map(|d| d.len()), theirs.map(|d| d.len()));
            exit(1);
        }
        count += 1;
    }
    count
}

/// The fewest seconds `work` took over `iterations` runs.
fn best(iterations: usize, mut work: impl FnMut()) -> f64 {
    let mut least = f64::INFINITY;
    for _ in 0..iterations {
        let start = Instant::now();
        work();
        least = least.min(start.elapsed().as_secs_f64());
    }
    least
}

/// Times miniz_oxide's raw DEFLATE both ways, giving its output too.
fn time_miniz(data: &[u8], level: i32, iterations: usize) -> (Vec<u8>, Timing) {
    let packed = oneshot(data, level, false);
    let compress = best(iterations, || {
        black_box(oneshot(black_box(data), level, false));
    });
    let decompress = best(iterations, || {
        let plain = miniz_oxide::inflate::decompress_to_vec(black_box(&packed)).unwrap();
        assert_eq!(plain.len(), data.len());
    });
    let timing = Timing { size: data.len(), compressed: packed.len(), compress, decompress };
    (packed, timing)
}

/// Times zlib-rs's raw DEFLATE both ways.
fn time_zlib_rs(data: &[u8], level: i32, iterations: usize) -> Timing {
    let packed = zlib_rs_compress("raw", level, data);
    let compress = best(iterations, || {
        black_box(zlib_rs_compress("raw", level, black_box(data)));
    });
    let decompress = best(iterations, || {
        let plain = zlib_rs_decompress("raw", black_box(&packed), data.len()).unwrap();
        assert_eq!(plain.len(), data.len());
    });
    Timing { size: data.len(), compressed: packed.len(), compress, decompress }
}

fn megabytes_per_second(bytes: usize, seconds: f64) -> f64 {
    bytes as f64 / seconds / 1e6
}

fn bench(program: &Path, iterations: usize, files: &[String]) {
    println!(
        "| file | level | ratio | zlib-rs ratio | compress stone | miniz_oxide | zlib-rs | \
         decompress stone | miniz_oxide | zlib-rs |"
    );
    println!("|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|");
    for file in files {
        let path = PathBuf::from(file);
        let data = std::fs::read(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy();
        for level in [1, 6, 9] {
            let (packed, miniz) = time_miniz(&data, level, iterations);
            let zlib = time_zlib_rs(&data, level, iterations);
            let stone = run_stone(program, &path, iterations, level);
            if stone.raw != packed {
                eprintln!("{file}: stone's output at level {level} differs from miniz_oxide's");
                exit(1);
            }
            let rate = |t: &Timing, seconds: f64| megabytes_per_second(t.size, seconds);
            println!(
                "| {name} | {level} | {:.3} | {:.3} | {:.0} MB/s | {:.0} MB/s | {:.0} MB/s | \
                 {:.0} MB/s | {:.0} MB/s | {:.0} MB/s |",
                miniz.compressed as f64 / miniz.size as f64,
                zlib.compressed as f64 / zlib.size as f64,
                rate(&stone.timing, stone.timing.compress),
                rate(&miniz, miniz.compress),
                rate(&zlib, zlib.compress),
                rate(&stone.timing, stone.timing.decompress),
                rate(&miniz, miniz.decompress),
                rate(&zlib, zlib.decompress),
            );
        }
    }
}
