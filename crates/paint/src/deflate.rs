//! DEFLATE (RFC 1951) compression and decompression, the zlib wrapper
//! (RFC 1950), Adler-32 and CRC-32.
//!
//! The compressor uses LZ77 with hash chains and lazy matching, then picks
//! the smallest of a stored, fixed-Huffman or dynamic-Huffman block. Dynamic
//! codes are length limited with the package-merge algorithm.

use std::fmt;

// ------------------------------------------------------------ checksums

/// CRC-32 (IEEE 802.3), as used by PNG.
pub fn crc32(data: &[u8]) -> u32 {
    crc32_update(0, data)
}

fn crc_table() -> &'static [u32; 256] {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (n, e) in t.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *e = c;
        }
        t
    })
}

/// Continues a CRC-32 over more data.
pub fn crc32_update(crc: u32, data: &[u8]) -> u32 {
    let t = crc_table();
    let mut c = !crc;
    for &b in data {
        c = t[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

/// Adler-32, as used by zlib.
pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

// ------------------------------------------------------------ errors

/// Decompression errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InflateError {
    UnexpectedEnd,
    BadBlockType,
    BadStoredLength,
    BadCode,
    BadDistance,
    BadHeader,
    BadChecksum,
    TooLarge,
}

impl fmt::Display for InflateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            InflateError::UnexpectedEnd => "unexpected end of compressed data",
            InflateError::BadBlockType => "invalid block type",
            InflateError::BadStoredLength => "stored block length mismatch",
            InflateError::BadCode => "invalid Huffman code",
            InflateError::BadDistance => "distance too far back",
            InflateError::BadHeader => "invalid zlib header",
            InflateError::BadChecksum => "zlib checksum mismatch",
            InflateError::TooLarge => "output exceeds size limit",
        };
        f.write_str(s)
    }
}

impl std::error::Error for InflateError {}

// ------------------------------------------------------------ tables

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn fixed_litlen_lengths() -> [u8; 288] {
    let mut l = [0u8; 288];
    for (i, v) in l.iter_mut().enumerate() {
        *v = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    l
}

// ------------------------------------------------------------ inflate

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
    nbits: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        BitReader {
            data,
            pos: 0,
            bit: 0,
            nbits: 0,
        }
    }

    fn need(&mut self, n: u32) -> Result<(), InflateError> {
        while self.nbits < n {
            let b = *self.data.get(self.pos).ok_or(InflateError::UnexpectedEnd)?;
            self.pos += 1;
            self.bit |= (b as u32) << self.nbits;
            self.nbits += 8;
        }
        Ok(())
    }

    fn bits(&mut self, n: u32) -> Result<u32, InflateError> {
        if n == 0 {
            return Ok(0);
        }
        self.need(n)?;
        let v = self.bit & ((1u32 << n) - 1);
        self.bit >>= n;
        self.nbits -= n;
        Ok(v)
    }

    fn align(&mut self) {
        self.bit = 0;
        self.nbits = 0;
    }
}

/// Canonical Huffman decoder with a fast lookup table.
struct Decoder {
    /// For codes up to FAST_BITS long: (symbol, length); length 0 = slow path.
    fast: Vec<(u16, u8)>,
    counts: [u16; 16],
    symbols: Vec<u16>,
}

const FAST_BITS: u32 = 9;

impl Decoder {
    fn new(lengths: &[u8]) -> Result<Decoder, InflateError> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            if l > 15 {
                return Err(InflateError::BadCode);
            }
            counts[l as usize] += 1;
        }
        counts[0] = 0;
        let mut left: i32 = 1;
        for &c in counts.iter().skip(1) {
            left <<= 1;
            left -= c as i32;
            if left < 0 {
                return Err(InflateError::BadCode);
            }
        }
        let mut offs = [0u16; 16];
        for i in 1..15 {
            offs[i + 1] = offs[i] + counts[i];
        }
        let mut symbols = vec![0u16; lengths.len()];
        for (s, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[offs[l as usize] as usize] = s as u16;
                offs[l as usize] += 1;
            }
        }
        // Build the fast table by walking canonical codes.
        let mut fast = vec![(0u16, 0u8); 1 << FAST_BITS];
        let mut code: u32 = 0;
        let mut idx = 0usize;
        for len in 1..=15u32 {
            for _ in 0..counts[len as usize] {
                if len <= FAST_BITS {
                    // Reverse the code bits (deflate reads LSB first).
                    let mut rev = 0u32;
                    for b in 0..len {
                        if code & (1 << b) != 0 {
                            rev |= 1 << (len - 1 - b);
                        }
                    }
                    let step = 1usize << len;
                    let mut j = rev as usize;
                    while j < fast.len() {
                        fast[j] = (symbols[idx], len as u8);
                        j += step;
                    }
                }
                code += 1;
                idx += 1;
            }
            code <<= 1;
        }
        Ok(Decoder {
            fast,
            counts,
            symbols,
        })
    }

    fn decode(&self, br: &mut BitReader) -> Result<u16, InflateError> {
        // Try the fast table when enough bits are available.
        let _ = br.need(FAST_BITS);
        if br.nbits >= FAST_BITS || br.pos >= br.data.len() {
            let peek = (br.bit & ((1 << FAST_BITS) - 1)) as usize;
            let (sym, len) = self.fast[peek];
            if len != 0 && len as u32 <= br.nbits {
                br.bit >>= len;
                br.nbits -= len as u32;
                return Ok(sym);
            }
        }
        // Slow path: bit by bit.
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code |= br.bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                return Ok(self.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(InflateError::BadCode)
    }
}

/// Decompresses raw DEFLATE data.
pub fn inflate(data: &[u8]) -> Result<Vec<u8>, InflateError> {
    inflate_limited(data, usize::MAX)
}

/// Decompresses raw DEFLATE data, failing if the output would exceed `limit`.
pub fn inflate_limited(data: &[u8], limit: usize) -> Result<Vec<u8>, InflateError> {
    let mut out = Vec::new();
    let mut br = BitReader::new(data);
    loop {
        let last = br.bits(1)?;
        let ty = br.bits(2)?;
        match ty {
            0 => {
                br.align();
                let b = br
                    .data
                    .get(br.pos..br.pos + 4)
                    .ok_or(InflateError::UnexpectedEnd)?;
                let len = u16::from_le_bytes([b[0], b[1]]);
                let nlen = u16::from_le_bytes([b[2], b[3]]);
                if len != !nlen {
                    return Err(InflateError::BadStoredLength);
                }
                br.pos += 4;
                let s = br
                    .data
                    .get(br.pos..br.pos + len as usize)
                    .ok_or(InflateError::UnexpectedEnd)?;
                if out.len() + s.len() > limit {
                    return Err(InflateError::TooLarge);
                }
                out.extend_from_slice(s);
                br.pos += len as usize;
            }
            1 => {
                let lit = Decoder::new(&fixed_litlen_lengths())?;
                let dist = Decoder::new(&[5u8; 30])?;
                inflate_block(&mut br, &mut out, &lit, &dist, limit)?;
            }
            2 => {
                let hlit = br.bits(5)? as usize + 257;
                let hdist = br.bits(5)? as usize + 1;
                let hclen = br.bits(4)? as usize + 4;
                let mut cl = [0u8; 19];
                for &i in CL_ORDER.iter().take(hclen) {
                    cl[i] = br.bits(3)? as u8;
                }
                let cl_dec = Decoder::new(&cl)?;
                let mut lengths = Vec::with_capacity(hlit + hdist);
                while lengths.len() < hlit + hdist {
                    let sym = cl_dec.decode(&mut br)?;
                    match sym {
                        0..=15 => lengths.push(sym as u8),
                        16 => {
                            let prev = *lengths.last().ok_or(InflateError::BadCode)?;
                            let n = 3 + br.bits(2)? as usize;
                            lengths.resize(lengths.len() + n, prev);
                        }
                        17 => {
                            let n = 3 + br.bits(3)? as usize;
                            lengths.resize(lengths.len() + n, 0);
                        }
                        _ => {
                            let n = 11 + br.bits(7)? as usize;
                            lengths.resize(lengths.len() + n, 0);
                        }
                    }
                }
                if lengths.len() > hlit + hdist {
                    return Err(InflateError::BadCode);
                }
                let lit = Decoder::new(&lengths[..hlit])?;
                let dist = Decoder::new(&lengths[hlit..])?;
                inflate_block(&mut br, &mut out, &lit, &dist, limit)?;
            }
            _ => return Err(InflateError::BadBlockType),
        }
        if last == 1 {
            return Ok(out);
        }
    }
}

fn inflate_block(
    br: &mut BitReader,
    out: &mut Vec<u8>,
    lit: &Decoder,
    dist: &Decoder,
    limit: usize,
) -> Result<(), InflateError> {
    loop {
        let sym = lit.decode(br)? as usize;
        if sym < 256 {
            if out.len() >= limit {
                return Err(InflateError::TooLarge);
            }
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else {
            let li = sym - 257;
            if li >= 29 {
                return Err(InflateError::BadCode);
            }
            let len = LEN_BASE[li] as usize + br.bits(LEN_EXTRA[li] as u32)? as usize;
            let di = dist.decode(br)? as usize;
            if di >= 30 {
                return Err(InflateError::BadCode);
            }
            let d = DIST_BASE[di] as usize + br.bits(DIST_EXTRA[di] as u32)? as usize;
            if d > out.len() {
                return Err(InflateError::BadDistance);
            }
            if out.len() + len > limit {
                return Err(InflateError::TooLarge);
            }
            let start = out.len() - d;
            for i in 0..len {
                let b = out[start + i];
                out.push(b);
            }
        }
    }
}

/// Decompresses zlib data and checks the Adler-32 trailer.
pub fn zlib_decompress(data: &[u8]) -> Result<Vec<u8>, InflateError> {
    zlib_decompress_limited(data, usize::MAX)
}

/// Like [`zlib_decompress`] with an output size limit.
pub fn zlib_decompress_limited(data: &[u8], limit: usize) -> Result<Vec<u8>, InflateError> {
    if data.len() < 6 {
        return Err(InflateError::BadHeader);
    }
    let cmf = data[0];
    let flg = data[1];
    if cmf & 0x0F != 8 || ((cmf as u16) << 8 | flg as u16) % 31 != 0 || flg & 0x20 != 0 {
        return Err(InflateError::BadHeader);
    }
    let out = inflate_limited(&data[2..], limit)?;
    let t = &data[data.len() - 4..];
    let want = u32::from_be_bytes([t[0], t[1], t[2], t[3]]);
    if adler32(&out) != want {
        return Err(InflateError::BadChecksum);
    }
    Ok(out)
}

// ------------------------------------------------------------ deflate

struct BitWriter {
    out: Vec<u8>,
    bit: u64,
    nbits: u32,
}

impl BitWriter {
    fn new() -> Self {
        BitWriter {
            out: Vec::new(),
            bit: 0,
            nbits: 0,
        }
    }

    fn put(&mut self, value: u32, n: u32) {
        if n == 0 {
            return;
        }
        self.bit |= ((value as u64) & ((1u64 << n) - 1)) << self.nbits;
        self.nbits += n;
        while self.nbits >= 8 {
            self.out.push(self.bit as u8);
            self.bit >>= 8;
            self.nbits -= 8;
        }
    }

    /// Writes a Huffman code (MSB first in the code, so reversed).
    fn put_code(&mut self, code: u16, len: u8) {
        let mut rev = 0u32;
        for b in 0..len {
            if code & (1 << b) != 0 {
                rev |= 1 << (len - 1 - b);
            }
        }
        self.put(rev, len as u32);
    }

    fn align(&mut self) {
        if self.nbits > 0 {
            self.out.push(self.bit as u8);
            self.bit = 0;
            self.nbits = 0;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        self.align();
        self.out
    }
}

#[derive(Clone, Copy, Debug)]
enum Sym {
    Lit(u8),
    Match { len: u16, dist: u16 },
}

fn len_code(len: u16) -> (usize, u32, u32) {
    let i = LEN_BASE.partition_point(|&b| b <= len) - 1;
    (257 + i, LEN_EXTRA[i] as u32, (len - LEN_BASE[i]) as u32)
}

fn dist_code(dist: u16) -> (usize, u32, u32) {
    let i = DIST_BASE.partition_point(|&b| b <= dist) - 1;
    (i, DIST_EXTRA[i] as u32, (dist - DIST_BASE[i]) as u32)
}

/// Compression effort.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Stored blocks only.
    Store,
    /// LZ77 with short hash chains.
    Fast,
    /// LZ77 with longer chains and lazy matching.
    Best,
}

const WINDOW: usize = 32768;
const HASH_BITS: u32 = 15;

fn lz77(data: &[u8], level: Level) -> Vec<Sym> {
    let mut syms = Vec::with_capacity(data.len() / 2);
    let chain_limit = match level {
        Level::Store => 0,
        Level::Fast => 16,
        Level::Best => 128,
    };
    let lazy = level == Level::Best;
    let n = data.len();
    let mut head = vec![u32::MAX; 1 << HASH_BITS];
    let mut prev = vec![u32::MAX; WINDOW];
    let hash = |i: usize| -> usize {
        let v = (data[i] as u32) << 16 | (data[i + 1] as u32) << 8 | data[i + 2] as u32;
        (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
    };
    let insert = |head: &mut Vec<u32>, prev: &mut Vec<u32>, i: usize| {
        if i + 2 < n {
            let h = hash(i);
            prev[i & (WINDOW - 1)] = head[h];
            head[h] = i as u32;
        }
    };
    let find = |head: &Vec<u32>, prev: &Vec<u32>, i: usize| -> (usize, usize) {
        if i + 2 >= n {
            return (0, 0);
        }
        let mut best_len = 0;
        let mut best_dist = 0;
        let max_len = (n - i).min(258);
        let mut cand = head[hash(i)];
        let mut chain = chain_limit;
        while cand != u32::MAX && chain > 0 {
            let c = cand as usize;
            if c >= i || i - c >= WINDOW {
                break;
            }
            if data[c + best_len.min(max_len - 1)] == data[i + best_len.min(max_len - 1)] {
                let mut l = 0;
                while l < max_len && data[c + l] == data[i + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = i - c;
                    if l == max_len {
                        break;
                    }
                }
            }
            cand = prev[c & (WINDOW - 1)];
            chain -= 1;
        }
        (best_len, best_dist)
    };
    let mut i = 0;
    while i < n {
        if chain_limit == 0 {
            syms.push(Sym::Lit(data[i]));
            i += 1;
            continue;
        }
        let (len, dist) = find(&head, &prev, i);
        if len >= 3 {
            if lazy && i + 1 < n {
                insert(&mut head, &mut prev, i);
                let (len2, _) = find(&head, &prev, i + 1);
                if len2 > len + 1 {
                    syms.push(Sym::Lit(data[i]));
                    i += 1;
                    continue;
                }
                syms.push(Sym::Match {
                    len: len as u16,
                    dist: dist as u16,
                });
                for k in i + 1..i + len {
                    insert(&mut head, &mut prev, k);
                }
                i += len;
                continue;
            }
            syms.push(Sym::Match {
                len: len as u16,
                dist: dist as u16,
            });
            for k in i..i + len {
                insert(&mut head, &mut prev, k);
            }
            i += len;
        } else {
            insert(&mut head, &mut prev, i);
            syms.push(Sym::Lit(data[i]));
            i += 1;
        }
    }
    syms
}

/// Optimal length-limited Huffman code lengths (package-merge).
pub fn huffman_lengths(freqs: &[u32], limit: u8) -> Vec<u8> {
    let mut lengths = vec![0u8; freqs.len()];
    let mut used: Vec<usize> = (0..freqs.len()).filter(|&i| freqs[i] > 0).collect();
    if used.is_empty() {
        return lengths;
    }
    if used.len() == 1 {
        // Give a second symbol a code so the code is complete.
        let other = if used[0] == 0 { 1 } else { 0 };
        if other < freqs.len() {
            lengths[other] = 1;
        }
        lengths[used[0]] = 1;
        return lengths;
    }
    used.sort_by_key(|&i| (freqs[i], i));
    // Node arena: leaves are 0..n, packages after.
    enum Node {
        Leaf(usize),
        Pkg(usize, usize),
    }
    let mut nodes: Vec<Node> = used.iter().map(|&s| Node::Leaf(s)).collect();
    let leaves: Vec<(u64, usize)> = used
        .iter()
        .enumerate()
        .map(|(k, &s)| (freqs[s] as u64, k))
        .collect();
    let mut current = leaves.clone();
    for _ in 1..limit {
        let mut packages = Vec::with_capacity(current.len() / 2);
        for pair in current.chunks_exact(2) {
            nodes.push(Node::Pkg(pair[0].1, pair[1].1));
            packages.push((pair[0].0 + pair[1].0, nodes.len() - 1));
        }
        // Merge leaves and packages by weight.
        let mut merged = Vec::with_capacity(leaves.len() + packages.len());
        let (mut a, mut b) = (0, 0);
        while a < leaves.len() || b < packages.len() {
            if b >= packages.len() || (a < leaves.len() && leaves[a].0 <= packages[b].0) {
                merged.push(leaves[a]);
                a += 1;
            } else {
                merged.push(packages[b]);
                b += 1;
            }
        }
        current = merged;
    }
    let take = 2 * used.len() - 2;
    let mut stack: Vec<usize> = current.iter().take(take).map(|&(_, n)| n).collect();
    while let Some(n) = stack.pop() {
        match nodes[n] {
            Node::Leaf(s) => lengths[s] += 1,
            Node::Pkg(a, b) => {
                stack.push(a);
                stack.push(b);
            }
        }
    }
    lengths
}

/// Canonical codes from lengths.
fn canonical_codes(lengths: &[u8]) -> Vec<u16> {
    let mut bl_count = [0u16; 16];
    for &l in lengths {
        bl_count[l as usize] += 1;
    }
    bl_count[0] = 0;
    let mut next = [0u16; 16];
    let mut code = 0u16;
    for bits in 1..16 {
        code = (code + bl_count[bits - 1]) << 1;
        next[bits] = code;
    }
    lengths
        .iter()
        .map(|&l| {
            if l == 0 {
                0
            } else {
                let c = next[l as usize];
                next[l as usize] += 1;
                c
            }
        })
        .collect()
}

/// Run-length encodes code lengths into (symbol, extra bits value) pairs.
fn rle_lengths(lengths: &[u8]) -> Vec<(u8, u8)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lengths.len() {
        let l = lengths[i];
        let mut run = 1;
        while i + run < lengths.len() && lengths[i + run] == l {
            run += 1;
        }
        if l == 0 && run >= 3 {
            let mut r = run;
            while r >= 3 {
                if r >= 11 {
                    let n = r.min(138);
                    out.push((18, (n - 11) as u8));
                    r -= n;
                } else {
                    let n = r.min(10);
                    out.push((17, (n - 3) as u8));
                    r -= n;
                }
            }
            for _ in 0..r {
                out.push((0, 0));
            }
        } else if l != 0 && run >= 4 {
            out.push((l, 0));
            let mut r = run - 1;
            while r >= 3 {
                let n = r.min(6);
                out.push((16, (n - 3) as u8));
                r -= n;
            }
            for _ in 0..r {
                out.push((l, 0));
            }
        } else {
            for _ in 0..run {
                out.push((l, 0));
            }
        }
        i += run;
    }
    out
}

struct DynamicHeader {
    lit_lengths: Vec<u8>,
    dist_lengths: Vec<u8>,
    hlit: usize,
    hdist: usize,
    cl_lengths: Vec<u8>,
    hclen: usize,
    rle: Vec<(u8, u8)>,
}

fn dynamic_header(lit_freq: &[u32], dist_freq: &[u32]) -> DynamicHeader {
    let lit_lengths = huffman_lengths(lit_freq, 15);
    let mut dist_lengths = huffman_lengths(dist_freq, 15);
    if dist_lengths.iter().all(|&l| l == 0) {
        dist_lengths[0] = 1;
        dist_lengths[1] = 1;
    }
    let hlit = (257..=286)
        .rev()
        .find(|&n| lit_lengths[n - 1] != 0)
        .unwrap_or(257)
        .max(257);
    let hdist = (1..=30)
        .rev()
        .find(|&n| dist_lengths[n - 1] != 0)
        .unwrap_or(1);
    let mut all = lit_lengths[..hlit].to_vec();
    all.extend_from_slice(&dist_lengths[..hdist]);
    let rle = rle_lengths(&all);
    let mut cl_freq = [0u32; 19];
    for &(s, _) in &rle {
        cl_freq[s as usize] += 1;
    }
    let cl_lengths = huffman_lengths(&cl_freq, 7);
    let hclen = (4..=19)
        .rev()
        .find(|&n| cl_lengths[CL_ORDER[n - 1]] != 0)
        .unwrap_or(4);
    DynamicHeader {
        lit_lengths,
        dist_lengths,
        hlit,
        hdist,
        cl_lengths,
        hclen,
        rle,
    }
}

fn block_cost(syms: &[Sym], lit_len: &[u8], dist_len: &[u8]) -> u64 {
    let mut bits = 0u64;
    for s in syms {
        match *s {
            Sym::Lit(b) => bits += lit_len[b as usize] as u64,
            Sym::Match { len, dist } => {
                let (lc, le, _) = len_code(len);
                let (dc, de, _) = dist_code(dist);
                bits += lit_len[lc] as u64 + le as u64 + dist_len[dc] as u64 + de as u64;
            }
        }
    }
    bits + lit_len[256] as u64
}

fn write_symbols(w: &mut BitWriter, syms: &[Sym], lit_len: &[u8], dist_len: &[u8]) {
    let lit_codes = canonical_codes(lit_len);
    let dist_codes = canonical_codes(dist_len);
    for s in syms {
        match *s {
            Sym::Lit(b) => w.put_code(lit_codes[b as usize], lit_len[b as usize]),
            Sym::Match { len, dist } => {
                let (lc, le, lv) = len_code(len);
                w.put_code(lit_codes[lc], lit_len[lc]);
                w.put(lv, le);
                let (dc, de, dv) = dist_code(dist);
                w.put_code(dist_codes[dc], dist_len[dc]);
                w.put(dv, de);
            }
        }
    }
    w.put_code(lit_codes[256], lit_len[256]);
}

/// Compresses data into a raw DEFLATE stream.
pub fn deflate(data: &[u8], level: Level) -> Vec<u8> {
    let mut w = BitWriter::new();
    if data.is_empty() {
        // One final fixed block holding only the end-of-block code.
        w.put(1, 1);
        w.put(1, 2);
        w.put_code(0, 7);
        return w.finish();
    }
    if level == Level::Store {
        let pieces: Vec<&[u8]> = data.chunks(65535).collect();
        for (pi, piece) in pieces.iter().enumerate() {
            w.put(u32::from(pi + 1 == pieces.len()), 1);
            w.put(0, 2);
            w.align();
            let len = piece.len() as u16;
            w.out.extend_from_slice(&len.to_le_bytes());
            w.out.extend_from_slice(&(!len).to_le_bytes());
            w.out.extend_from_slice(piece);
        }
        return w.finish();
    }
    let syms = lz77(data, level);
    // Split into blocks of bounded symbol count; track the input span.
    const BLOCK_SYMS: usize = 1 << 15;
    let mut pos = 0usize;
    let fixed_lit = fixed_litlen_lengths();
    let fixed_dist = [5u8; 30];
    let nblocks = syms.len().div_ceil(BLOCK_SYMS);
    for (bi, chunk) in syms.chunks(BLOCK_SYMS).enumerate() {
        let last = bi + 1 == nblocks;
        let span: usize = chunk
            .iter()
            .map(|s| match s {
                Sym::Lit(_) => 1,
                Sym::Match { len, .. } => *len as usize,
            })
            .sum();
        let raw = &data[pos..pos + span];
        pos += span;
        let mut lit_freq = vec![0u32; 286];
        let mut dist_freq = vec![0u32; 30];
        for s in chunk {
            match *s {
                Sym::Lit(b) => lit_freq[b as usize] += 1,
                Sym::Match { len, dist } => {
                    lit_freq[len_code(len).0] += 1;
                    dist_freq[dist_code(dist).0] += 1;
                }
            }
        }
        lit_freq[256] = 1;
        let hdr = dynamic_header(&lit_freq, &dist_freq);
        let mut dyn_cost = 3 + 5 + 5 + 4 + 3 * hdr.hclen as u64;
        for &(s, _) in &hdr.rle {
            dyn_cost += hdr.cl_lengths[s as usize] as u64
                + match s {
                    16 => 2,
                    17 => 3,
                    18 => 7,
                    _ => 0,
                };
        }
        dyn_cost += block_cost(chunk, &hdr.lit_lengths, &hdr.dist_lengths);
        let fixed_cost = 3 + block_cost(chunk, &fixed_lit, &fixed_dist);
        let stored_cost = (raw.len() as u64 + 4 * raw.len().div_ceil(65535) as u64 + 1) * 8 + 8;
        let final_bit = if last { 1 } else { 0 };
        if level == Level::Store || (stored_cost <= dyn_cost && stored_cost <= fixed_cost) {
            let pieces: Vec<&[u8]> = raw.chunks(65535).collect();
            for (pi, piece) in pieces.iter().enumerate() {
                let fb = if last && pi + 1 == pieces.len() { 1 } else { 0 };
                w.put(fb, 1);
                w.put(0, 2);
                w.align();
                let len = piece.len() as u16;
                w.out.extend_from_slice(&len.to_le_bytes());
                w.out.extend_from_slice(&(!len).to_le_bytes());
                w.out.extend_from_slice(piece);
            }
        } else if fixed_cost <= dyn_cost {
            w.put(final_bit, 1);
            w.put(1, 2);
            write_symbols(&mut w, chunk, &fixed_lit, &fixed_dist);
        } else {
            w.put(final_bit, 1);
            w.put(2, 2);
            w.put((hdr.hlit - 257) as u32, 5);
            w.put((hdr.hdist - 1) as u32, 5);
            w.put((hdr.hclen - 4) as u32, 4);
            for &i in CL_ORDER.iter().take(hdr.hclen) {
                w.put(hdr.cl_lengths[i] as u32, 3);
            }
            let cl_codes = canonical_codes(&hdr.cl_lengths);
            for &(s, extra) in &hdr.rle {
                w.put_code(cl_codes[s as usize], hdr.cl_lengths[s as usize]);
                match s {
                    16 => w.put(extra as u32, 2),
                    17 => w.put(extra as u32, 3),
                    18 => w.put(extra as u32, 7),
                    _ => {}
                }
            }
            write_symbols(&mut w, chunk, &hdr.lit_lengths, &hdr.dist_lengths);
        }
    }
    w.finish()
}

/// Compresses data into a zlib stream.
pub fn zlib_compress(data: &[u8], level: Level) -> Vec<u8> {
    let mut out = vec![0x78, 0x9C];
    out.extend(deflate(data, level));
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}
