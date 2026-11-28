//! PNG encoding and decoding.
//!
//! The encoder writes 8-bit RGB or RGBA with adaptive per-row filters. The
//! decoder reads all standard color types and bit depths, palettes with
//! transparency, and Adam7 interlacing, and returns 8-bit RGBA.

use crate::deflate::{crc32_update, zlib_compress, zlib_decompress_limited, Level};
use std::fmt;

const SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

/// A decoded or to-be-encoded image in 8-bit RGBA (not premultiplied).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// PNG decoding errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PngError {
    NotPng,
    Truncated,
    BadChunkCrc,
    BadHeader(&'static str),
    Inflate(String),
    BadFilter,
    TooLarge,
}

impl fmt::Display for PngError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PngError::NotPng => write!(f, "not a PNG file"),
            PngError::Truncated => write!(f, "PNG data is truncated"),
            PngError::BadChunkCrc => write!(f, "PNG chunk CRC mismatch"),
            PngError::BadHeader(w) => write!(f, "bad PNG header: {w}"),
            PngError::Inflate(e) => write!(f, "PNG decompression failed: {e}"),
            PngError::BadFilter => write!(f, "invalid PNG filter type"),
            PngError::TooLarge => write!(f, "PNG image is too large"),
        }
    }
}

impl std::error::Error for PngError {}

fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(ty);
    out.extend_from_slice(data);
    let crc = crc32_update(crc32_update(0, ty), data);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i16 + b as i16 - c as i16;
    let pa = (p - a as i16).abs();
    let pb = (p - b as i16).abs();
    let pc = (p - c as i16).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Encodes RGBA pixels. If every pixel is opaque, an RGB image is written.
pub fn encode(img: &Image) -> Vec<u8> {
    encode_with(img, Level::Fast)
}

/// Encodes with a chosen compression level.
pub fn encode_with(img: &Image, level: Level) -> Vec<u8> {
    let opaque = img.rgba.chunks_exact(4).all(|p| p[3] == 255);
    let bpp = if opaque { 3 } else { 4 };
    let w = img.width as usize;
    let h = img.height as usize;
    let stride = w * bpp;
    let mut rows = vec![0u8; stride * h];
    for (i, px) in img.rgba.chunks_exact(4).enumerate() {
        rows[i * bpp..i * bpp + bpp].copy_from_slice(&px[..bpp]);
    }
    let mut filtered = Vec::with_capacity((stride + 1) * h);
    let mut best = vec![0u8; stride];
    let zero = vec![0u8; stride];
    for y in 0..h {
        let cur = &rows[y * stride..(y + 1) * stride];
        let prev = if y > 0 {
            &rows[(y - 1) * stride..y * stride]
        } else {
            &zero[..]
        };
        // Score each filter (sum of absolute signed residuals) without
        // materialising it, then write only the best one.
        let mut scores = [0u32; 5];
        for x in 0..stride {
            let (a, c) = if x >= bpp {
                (cur[x - bpp], prev[x - bpp])
            } else {
                (0, 0)
            };
            let b = prev[x];
            let v = cur[x];
            let r = [
                v,
                v.wrapping_sub(a),
                v.wrapping_sub(b),
                v.wrapping_sub(((a as u16 + b as u16) / 2) as u8),
                v.wrapping_sub(paeth(a, b, c)),
            ];
            for k in 0..5 {
                scores[k] += (r[k] as i8).unsigned_abs() as u32;
            }
        }
        let best_ty = (0..5).min_by_key(|&k| scores[k]).unwrap_or(0) as u8;
        for x in 0..stride {
            let (a, c) = if x >= bpp {
                (cur[x - bpp], prev[x - bpp])
            } else {
                (0, 0)
            };
            let b = prev[x];
            best[x] = match best_ty {
                0 => cur[x],
                1 => cur[x].wrapping_sub(a),
                2 => cur[x].wrapping_sub(b),
                3 => cur[x].wrapping_sub(((a as u16 + b as u16) / 2) as u8),
                _ => cur[x].wrapping_sub(paeth(a, b, c)),
            };
        }
        filtered.push(best_ty);
        filtered.extend_from_slice(&best);
    }
    let mut out = SIGNATURE.to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&img.width.to_be_bytes());
    ihdr.extend_from_slice(&img.height.to_be_bytes());
    ihdr.extend_from_slice(&[8, if opaque { 2 } else { 6 }, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    let z = zlib_compress(&filtered, level);
    for part in z.chunks(1 << 20) {
        chunk(&mut out, b"IDAT", part);
    }
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Maximum decoded pixel count accepted by [`decode`].
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;

/// Decodes a PNG file into RGBA.
pub fn decode(data: &[u8]) -> Result<Image, PngError> {
    if data.len() < 8 || data[..8] != SIGNATURE {
        return Err(PngError::NotPng);
    }
    let mut p = 8;
    let mut header = None;
    let mut idat = Vec::new();
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    while p + 8 <= data.len() {
        let len = u32::from_be_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]) as usize;
        let ty = &data[p + 4..p + 8];
        let body_end = p.checked_add(8 + len).ok_or(PngError::Truncated)?;
        if body_end + 4 > data.len() {
            return Err(PngError::Truncated);
        }
        let body = &data[p + 8..body_end];
        let crc = u32::from_be_bytes([
            data[body_end],
            data[body_end + 1],
            data[body_end + 2],
            data[body_end + 3],
        ]);
        if crc32_update(crc32_update(0, ty), body) != crc {
            return Err(PngError::BadChunkCrc);
        }
        match ty {
            b"IHDR" => {
                if body.len() != 13 {
                    return Err(PngError::BadHeader("IHDR length"));
                }
                let w = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
                let h = u32::from_be_bytes([body[4], body[5], body[6], body[7]]);
                header = Some((w, h, body[8], body[9], body[12]));
            }
            b"PLTE" => {
                palette = body.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
            }
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        p = body_end + 4;
    }
    let (w, h, depth, color, interlace) = header.ok_or(PngError::BadHeader("missing IHDR"))?;
    if w == 0 || h == 0 {
        return Err(PngError::BadHeader("zero size"));
    }
    if w as u64 * h as u64 > MAX_PIXELS {
        return Err(PngError::TooLarge);
    }
    let channels = match color {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return Err(PngError::BadHeader("color type")),
    };
    let ok_depth = match color {
        0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(depth, 1 | 2 | 4 | 8),
        _ => matches!(depth, 8 | 16),
    };
    if !ok_depth {
        return Err(PngError::BadHeader("bit depth"));
    }
    let bits_pp = channels * depth as usize;
    let bpp = bits_pp.div_ceil(8).max(1);
    // Upper bound of decompressed size.
    let row_bytes = |pw: usize| (pw * bits_pp).div_ceil(8);
    let limit = (row_bytes(w as usize) + 1) * h as usize + 16;
    let raw =
        zlib_decompress_limited(&idat, limit).map_err(|e| PngError::Inflate(e.to_string()))?;
    let mut out = vec![0u8; w as usize * h as usize * 4];
    let passes: Vec<(usize, usize, usize, usize)> = if interlace == 1 {
        vec![
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ]
    } else {
        vec![(0, 0, 1, 1)]
    };
    let mut pos = 0;
    for (x0, y0, dx, dy) in passes {
        let (w, h) = (w as usize, h as usize);
        if x0 >= w || y0 >= h {
            continue;
        }
        let pw = (w - x0).div_ceil(dx);
        let ph = (h - y0).div_ceil(dy);
        let rb = row_bytes(pw);
        let mut prev = vec![0u8; rb];
        let mut cur = vec![0u8; rb];
        for row in 0..ph {
            let ft = *raw.get(pos).ok_or(PngError::Truncated)?;
            let src = raw.get(pos + 1..pos + 1 + rb).ok_or(PngError::Truncated)?;
            pos += 1 + rb;
            for i in 0..rb {
                let a = if i >= bpp { cur[i - bpp] } else { 0 };
                let b = prev[i];
                let c = if i >= bpp { prev[i - bpp] } else { 0 };
                cur[i] = match ft {
                    0 => src[i],
                    1 => src[i].wrapping_add(a),
                    2 => src[i].wrapping_add(b),
                    3 => src[i].wrapping_add(((a as u16 + b as u16) / 2) as u8),
                    4 => src[i].wrapping_add(paeth(a, b, c)),
                    _ => return Err(PngError::BadFilter),
                };
            }
            let y = y0 + row * dy;
            for col in 0..pw {
                let x = x0 + col * dx;
                let px = read_pixel(&cur, col, color, depth, &palette, &trns);
                out[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&px);
            }
            std::mem::swap(&mut prev, &mut cur);
        }
    }
    Ok(Image {
        width: w,
        height: h,
        rgba: out,
    })
}

fn sample(row: &[u8], index: usize, depth: u8) -> u16 {
    match depth {
        8 => row[index] as u16,
        16 => u16::from_be_bytes([row[index * 2], row[index * 2 + 1]]),
        d => {
            let bit = index * d as usize;
            let byte = row[bit / 8];
            let shift = 8 - d as usize - (bit % 8);
            ((byte >> shift) & ((1 << d) - 1)) as u16
        }
    }
}

fn to8(v: u16, depth: u8) -> u8 {
    match depth {
        16 => (v >> 8) as u8,
        8 => v as u8,
        d => (v as u32 * 255 / ((1u32 << d) - 1)) as u8,
    }
}

fn read_pixel(
    row: &[u8],
    col: usize,
    color: u8,
    depth: u8,
    palette: &[[u8; 3]],
    trns: &[u8],
) -> [u8; 4] {
    match color {
        0 => {
            let v = sample(row, col, depth);
            let g = to8(v, depth);
            let transparent = trns.len() >= 2 && u16::from_be_bytes([trns[0], trns[1]]) == v;
            [g, g, g, if transparent { 0 } else { 255 }]
        }
        2 => {
            let r = sample(row, col * 3, depth);
            let g = sample(row, col * 3 + 1, depth);
            let b = sample(row, col * 3 + 2, depth);
            let transparent = trns.len() >= 6
                && u16::from_be_bytes([trns[0], trns[1]]) == r
                && u16::from_be_bytes([trns[2], trns[3]]) == g
                && u16::from_be_bytes([trns[4], trns[5]]) == b;
            [
                to8(r, depth),
                to8(g, depth),
                to8(b, depth),
                if transparent { 0 } else { 255 },
            ]
        }
        3 => {
            let i = sample(row, col, depth) as usize;
            let c = palette.get(i).copied().unwrap_or([0, 0, 0]);
            let a = trns.get(i).copied().unwrap_or(255);
            [c[0], c[1], c[2], a]
        }
        4 => {
            let g = to8(sample(row, col * 2, depth), depth);
            let a = to8(sample(row, col * 2 + 1, depth), depth);
            [g, g, g, a]
        }
        _ => [
            to8(sample(row, col * 4, depth), depth),
            to8(sample(row, col * 4 + 1, depth), depth),
            to8(sample(row, col * 4 + 2, depth), depth),
            to8(sample(row, col * 4 + 3, depth), depth),
        ],
    }
}
