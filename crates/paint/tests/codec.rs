//! DEFLATE, zlib and PNG round trips through our own encoder and decoder.

use corbel_paint::deflate::{
    adler32, crc32, deflate, huffman_lengths, inflate, zlib_compress, zlib_decompress, Level,
};
use corbel_paint::png::{decode, encode, Image};

/// A small deterministic generator (xorshift).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn samples() -> Vec<Vec<u8>> {
    let mut rng = Rng(0x1234_5678);
    let mut v = vec![
        Vec::new(),
        vec![0],
        b"a".to_vec(),
        b"abcabcabcabcabcabcabcabcabcabc".to_vec(),
        vec![7u8; 100_000],
        b"The quick brown fox jumps over the lazy dog. ".repeat(500),
    ];
    let random: Vec<u8> = (0..70_000).map(|_| rng.next() as u8).collect();
    v.push(random);
    let mut text = Vec::new();
    for i in 0..20_000u32 {
        text.extend_from_slice(format!("line {} value {}\n", i, i * 7 % 13).as_bytes());
    }
    v.push(text);
    let mixed: Vec<u8> = (0..200_000)
        .map(|i| {
            if (i / 1000) % 2 == 0 {
                (rng.next() % 4) as u8
            } else {
                (i % 251) as u8
            }
        })
        .collect();
    v.push(mixed);
    v
}

#[test]
fn checksums_match_known_values() {
    assert_eq!(crc32(b""), 0);
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    assert_eq!(adler32(b""), 1);
}

#[test]
fn deflate_round_trips_at_all_levels() {
    for data in samples() {
        for level in [Level::Store, Level::Fast, Level::Best] {
            let c = deflate(&data, level);
            let d = inflate(&c).unwrap_or_else(|e| panic!("{level:?} len {}: {e}", data.len()));
            assert_eq!(d, data, "level {level:?}, len {}", data.len());
        }
    }
}

#[test]
fn compression_actually_compresses() {
    let data = b"The quick brown fox jumps over the lazy dog. ".repeat(500);
    let c = deflate(&data, Level::Best);
    assert!(c.len() < data.len() / 20, "{} vs {}", c.len(), data.len());
    let random: Vec<u8> = {
        let mut r = Rng(99);
        (0..10_000).map(|_| r.next() as u8).collect()
    };
    // Incompressible data falls back to stored blocks with little overhead.
    let c = deflate(&random, Level::Best);
    assert!(c.len() < random.len() + 64);
}

#[test]
fn zlib_round_trip_and_checksum() {
    let data = b"hello hello hello zlib".to_vec();
    let z = zlib_compress(&data, Level::Best);
    assert_eq!(z[0], 0x78);
    assert_eq!(zlib_decompress(&z).unwrap(), data);
    let mut bad = z.clone();
    let n = bad.len();
    bad[n - 1] ^= 1;
    assert!(zlib_decompress(&bad).is_err());
}

#[test]
fn inflate_known_streams() {
    // "abc" as a fixed Huffman block, produced by zlib.
    let fixed = [0x4b, 0x4c, 0x4a, 0x06, 0x00];
    assert_eq!(inflate(&fixed).unwrap(), b"abc");
    // A stored block.
    let stored = [0x01, 0x03, 0x00, 0xfc, 0xff, b'x', b'y', b'z'];
    assert_eq!(inflate(&stored).unwrap(), b"xyz");
}

#[test]
fn inflate_rejects_garbage_without_panicking() {
    let mut r = Rng(7);
    for _ in 0..2000 {
        let len = (r.next() % 64) as usize;
        let data: Vec<u8> = (0..len).map(|_| r.next() as u8).collect();
        let _ = inflate(&data);
        let _ = zlib_decompress(&data);
    }
}

#[test]
fn package_merge_respects_limit() {
    // Fibonacci weights force long codes without a limit.
    let mut f = vec![1u32, 1];
    for i in 2..30 {
        let n = f[i - 1] + f[i - 2];
        f.push(n);
    }
    let l = huffman_lengths(&f, 15);
    assert!(l.iter().all(|&x| x <= 15 && x > 0));
    let kraft: f64 = l.iter().map(|&x| 0.5f64.powi(x as i32)).sum();
    assert!(
        (kraft - 1.0).abs() < 1e-9,
        "code must be complete, kraft {kraft}"
    );
    let l = huffman_lengths(&[5, 0, 0, 0], 7);
    assert_eq!(l.iter().filter(|&&x| x == 1).count(), 2);
}

fn gradient(w: u32, h: u32, alpha: bool) -> Image {
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            rgba.extend_from_slice(&[
                (x * 255 / w.max(1)) as u8,
                (y * 255 / h.max(1)) as u8,
                ((x ^ y) & 0xFF) as u8,
                if alpha { ((x + y) % 256) as u8 } else { 255 },
            ]);
        }
    }
    Image {
        width: w,
        height: h,
        rgba,
    }
}

#[test]
fn png_round_trip_rgb_and_rgba() {
    for (w, h) in [(1, 1), (3, 2), (64, 33), (257, 10)] {
        for alpha in [false, true] {
            let img = gradient(w, h, alpha);
            let png = encode(&img);
            assert_eq!(&png[1..4], b"PNG");
            let back = decode(&png).unwrap();
            assert_eq!(back, img, "{w}x{h} alpha={alpha}");
        }
    }
}

#[test]
fn png_decode_rejects_corruption() {
    let png = encode(&gradient(8, 8, false));
    assert!(decode(&png[..png.len() / 2]).is_err());
    let mut bad = png.clone();
    bad[20] ^= 0xFF;
    assert!(decode(&bad).is_err());
    assert!(decode(b"not a png").is_err());
}

fn fixture(name: &str) -> Vec<u8> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(p).unwrap()
}

#[test]
fn inflates_stream_from_another_compressor() {
    let d = zlib_decompress(&fixture("lorem.zz")).unwrap();
    assert!(d.starts_with(b"Lorem ipsum dolor sit amet"));
    assert_eq!(d.len(), 57 * 200 + 256 * 20);
}

#[test]
fn decodes_other_png_formats() {
    let g = decode(&fixture("gray8.png")).unwrap();
    assert_eq!((g.width, g.height), (5, 4));
    assert_eq!(&g.rgba[4..8], &[50, 50, 50, 255]);

    let p = decode(&fixture("palette4.png")).unwrap();
    // (x + y) % 4 indexes the palette; index 1 is green with alpha 128.
    assert_eq!(&p.rgba[4..8], &[0, 255, 0, 128]);
    assert_eq!(&p.rgba[0..4], &[255, 0, 0, 255]);

    let r = decode(&fixture("rgb16.png")).unwrap();
    assert_eq!(&r.rgba[4..8], &[(10000u32 >> 8) as u8, 0, 255, 255]);

    let ga = decode(&fixture("graya8.png")).unwrap();
    assert_eq!(&ga.rgba[(5 + 1) * 4..(5 + 1) * 4 + 4], &[60, 60, 60, 80]);
}

#[test]
fn decodes_adam7_interlaced() {
    let img = decode(&fixture("adam7.png")).unwrap();
    assert_eq!((img.width, img.height), (10, 9));
    assert_eq!(img.rgba, fixture("adam7.rgba"));
}
