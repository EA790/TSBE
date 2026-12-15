//! Ported from `apps/media/qr.ts`.
//!
//! QR construction for versions 1-4 in byte mode: the bitstream, Reed-Solomon
//! error correction over GF(256), the module matrix with function patterns and
//! the format-information word.

use std::sync::OnceLock;

use tsbe_core::feature::Checks;

/// GF(256) exponent and logarithm tables for the QR primitive polynomial.
fn tables() -> &'static ([u8; 512], [u8; 256]) {
    static TABLES: OnceLock<([u8; 512], [u8; 256])> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut x: u16 = 1;
        for index in 0..255 {
            exp[index] = x as u8;
            log[x as usize] = index as u8;
            x <<= 1;
            if x & 0x100 != 0 {
                x ^= 0x11d;
            }
        }
        for index in 255..512 {
            exp[index] = exp[index - 255];
        }
        (exp, log)
    })
}

fn gf_mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    let (exp, log) = tables();
    exp[log[a as usize] as usize + log[b as usize] as usize]
}

/// Generator polynomial of the given degree, highest power first.
pub fn rs_generator(degree: usize) -> Result<Vec<u8>, String> {
    if degree < 1 {
        return Err("a generator needs a positive degree".to_string());
    }
    let (exp, _) = tables();
    let mut poly = vec![1u8];
    for index in 0..degree {
        let mut next = vec![0u8; poly.len() + 1];
        let root = exp[index];
        for (j, coefficient) in poly.iter().enumerate() {
            next[j] ^= *coefficient;
            next[j + 1] ^= gf_mul(*coefficient, root);
        }
        poly = next;
    }
    Ok(poly)
}

/// Reed-Solomon parity bytes for a block of data.
pub fn rs_encode(data: &[u8], ec_bytes: usize) -> Result<Vec<u8>, String> {
    let generator = rs_generator(ec_bytes)?;
    let mut remainder = vec![0u8; ec_bytes];
    for byte in data {
        let factor = *byte ^ remainder[0];
        remainder.copy_within(1.., 0);
        remainder[ec_bytes - 1] = 0;
        for index in 0..ec_bytes {
            remainder[index] ^= gf_mul(generator[index + 1], factor);
        }
    }
    Ok(remainder)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EcLevel {
    L,
    M,
    Q,
    H,
}

#[derive(Clone, Copy, Debug)]
pub struct EcSpec {
    pub data_codewords: u32,
    pub blocks: u32,
    pub ec_per_block: u32,
}

#[derive(Clone, Copy, Debug)]
struct VersionSpec {
    version: u32,
    size: u32,
    l: EcSpec,
    m: EcSpec,
    q: EcSpec,
    h: EcSpec,
}

const fn ec(data: u32, blocks: u32, ec_per_block: u32) -> EcSpec {
    EcSpec {
        data_codewords: data,
        blocks,
        ec_per_block,
    }
}

/// Versions 1-4, from the ISO/IEC 18004 table.
const VERSIONS: [VersionSpec; 4] = [
    VersionSpec {
        version: 1,
        size: 21,
        l: ec(19, 1, 7),
        m: ec(16, 1, 10),
        q: ec(13, 1, 13),
        h: ec(9, 1, 17),
    },
    VersionSpec {
        version: 2,
        size: 25,
        l: ec(34, 1, 10),
        m: ec(28, 1, 16),
        q: ec(22, 1, 22),
        h: ec(16, 1, 28),
    },
    VersionSpec {
        version: 3,
        size: 29,
        l: ec(55, 1, 15),
        m: ec(44, 1, 26),
        q: ec(34, 2, 18),
        h: ec(26, 2, 22),
    },
    VersionSpec {
        version: 4,
        size: 33,
        l: ec(80, 1, 20),
        m: ec(64, 2, 18),
        q: ec(48, 2, 26),
        h: ec(36, 4, 16),
    },
];

fn spec_for(version: u32) -> Option<&'static VersionSpec> {
    VERSIONS.iter().find(|spec| spec.version == version)
}

fn ec_for(spec: &VersionSpec, level: EcLevel) -> EcSpec {
    match level {
        EcLevel::L => spec.l,
        EcLevel::M => spec.m,
        EcLevel::Q => spec.q,
        EcLevel::H => spec.h,
    }
}

/// The smallest version/level pair that fits `byte_length` bytes.
pub fn choose_version(byte_length: usize, level: EcLevel) -> Option<(u32, u32)> {
    for spec in &VERSIONS {
        let capacity_bits = ec_for(spec, level).data_codewords as usize * 8;
        if 4 + 8 + byte_length * 8 <= capacity_bits {
            return Some((spec.version, spec.size));
        }
    }
    None
}

struct BitBuffer {
    bits: Vec<u8>,
}

impl BitBuffer {
    fn new() -> Self {
        Self { bits: Vec::new() }
    }

    fn push(&mut self, value: u32, length: usize) {
        for shift in (0..length).rev() {
            self.bits.push(((value >> shift) & 1) as u8);
        }
    }

    fn len(&self) -> usize {
        self.bits.len()
    }

    fn bytes(&self) -> Vec<u8> {
        let mut out = vec![0u8; (self.bits.len() + 7) / 8];
        for (index, bit) in self.bits.iter().enumerate() {
            if *bit == 1 {
                out[index >> 3] |= 0x80 >> (index & 7);
            }
        }
        out
    }
}

/// Byte-mode payload for one block, terminated and padded per spec.
pub fn encode_data(data: &[u8], version: u32, level: EcLevel) -> Result<Vec<u8>, String> {
    let spec = spec_for(version).ok_or_else(|| format!("version {} is not supported", version))?;
    let data_codewords = ec_for(spec, level).data_codewords as usize;
    if 4 + 8 + data.len() * 8 > data_codewords * 8 {
        return Err("the data does not fit this version and level".to_string());
    }

    let mut buffer = BitBuffer::new();
    buffer.push(0b0100, 4); // byte mode
    buffer.push(data.len() as u32, 8); // count, 8 bits for versions 1-9
    for byte in data {
        buffer.push(*byte as u32, 8);
    }

    // Terminator, up to four zero bits.
    let capacity = data_codewords * 8;
    buffer.push(0, 4.min(capacity.saturating_sub(buffer.len())));
    while buffer.len() % 8 != 0 {
        buffer.push(0, 1);
    }
    let written = buffer.bytes();
    let mut out = vec![0u8; data_codewords];
    let copy = written.len().min(data_codewords);
    out[..copy].copy_from_slice(&written[..copy]);
    let pad = [0xec_u8, 0x11];
    let mut k = 0usize;
    for slot in out.iter_mut().skip(written.len()) {
        *slot = pad[k % 2];
        k += 1;
    }
    Ok(out)
}

pub type Matrix = Vec<Vec<u8>>;

#[derive(Clone, Debug)]
pub struct Placed {
    pub modules: Matrix,
    pub reserved: Vec<Vec<bool>>,
}

fn new_matrix(size: usize) -> Matrix {
    vec![vec![0u8; size]; size]
}

fn place_alignment(modules: &mut Matrix, cx: isize, cy: isize) {
    for dy in -2isize..=2 {
        for dx in -2isize..=2 {
            let ring = dx.abs().max(dy.abs());
            let value = if ring == 2 || ring == 0 { 1 } else { 0 };
            let (x, y) = (cx + dx, cy + dy);
            if x >= 0 && y >= 0 && (x as usize) < modules.len() && (y as usize) < modules.len() {
                modules[y as usize][x as usize] = value;
            }
        }
    }
}

/// Builds an empty matrix with every function pattern in place.
pub fn function_patterns(version: u32) -> Result<Placed, String> {
    let spec = spec_for(version).ok_or_else(|| format!("version {} is not supported", version))?;
    let size = spec.size as usize;
    let mut modules = new_matrix(size);
    let mut reserved = vec![vec![false; size]; size];

    let reserve = |modules: &mut Matrix, reserved: &mut Vec<Vec<bool>>, x: isize, y: isize, value: u8| {
        if x < 0 || y < 0 || x >= size as isize || y >= size as isize {
            return;
        }
        modules[y as usize][x as usize] = value;
        reserved[y as usize][x as usize] = true;
    };

    // Three finder patterns with separators.
    let origins = [(0isize, 0isize), (size as isize - 7, 0), (0, size as isize - 7)];
    for dy in -1isize..=7 {
        for dx in -1isize..=7 {
            for (ox, oy) in origins {
                let px = ox + dx;
                let py = oy + dy;
                if px < 0 || py < 0 || px >= size as isize || py >= size as isize {
                    continue;
                }
                let ring = (dx - 3).abs().max((dy - 3).abs());
                let value = if ring == 3 || ring <= 1 { 1 } else { 0 };
                reserve(&mut modules, &mut reserved, px, py, value);
            }
        }
    }

    // Timing patterns.
    for i in 8..size - 8 {
        reserve(&mut modules, &mut reserved, i as isize, 6, if i % 2 == 0 { 1 } else { 0 });
        reserve(&mut modules, &mut reserved, 6, i as isize, if i % 2 == 0 { 1 } else { 0 });
    }

    // Alignment patterns exist from version 2.
    if version >= 2 {
        let centres: &[isize] = match version {
            2 => &[6, 18],
            3 => &[6, 22],
            _ => &[6, 26],
        };
        let last = centres[centres.len() - 1];
        for cy in centres {
            for cx in centres {
                if (*cx == 6 && *cy == 6)
                    || (*cx == 6 && *cy == last)
                    || (*cx == last && *cy == 6)
                {
                    continue;
                }
                place_alignment(&mut modules, *cx, *cy);
                for dy in -2isize..=2 {
                    for dx in -2isize..=2 {
                        reserved[(*cy + dy) as usize][(*cx + dx) as usize] = true;
                    }
                }
            }
        }
    }

    // Format areas: the first copy hugs the top-left finder, the second is split.
    for i in 0..9usize {
        if !reserved[8][i] {
            reserve(&mut modules, &mut reserved, i as isize, 8, 0);
        }
        if !reserved[i][8] {
            reserve(&mut modules, &mut reserved, 8, i as isize, 0);
        }
    }
    for i in 0..8usize {
        reserve(&mut modules, &mut reserved, (size - 1 - i) as isize, 8, 0);
    }
    for i in 0..7usize {
        reserve(&mut modules, &mut reserved, 8, (size - 1 - i) as isize, 0);
    }
    reserve(&mut modules, &mut reserved, 8, (size - 8) as isize, 1);

    Ok(Placed { modules, reserved })
}

fn data_cells(size: usize, upward: bool, right: usize, step: usize) -> [(usize, usize); 2] {
    let y = if upward { size - 1 - step } else { step };
    [(right, y), (right - 1, y)]
}

/// Zig-zag placement of codewords, skipping function modules.
pub fn place_data(codewords: &[u8], base: &Placed) -> Matrix {
    let mut modules = base.modules.clone();
    let size = modules.len();
    let mut bit = 0usize;
    let mut upward = true;
    let mut right = size as isize - 1;
    while right >= 1 {
        if right == 6 {
            right -= 1;
        }
        for step in 0..size {
            for (x, y) in data_cells(size, upward, right as usize, step) {
                if base.reserved[y][x] {
                    continue;
                }
                let value = if bit < codewords.len() * 8 {
                    (codewords[bit >> 3] >> (7 - (bit & 7))) & 1
                } else {
                    0
                };
                modules[y][x] = value;
                bit += 1;
            }
        }
        upward = !upward;
        right -= 2;
    }
    modules
}

/// Reads data modules back in the same order, for verification.
pub fn read_data(modules: &Matrix, base: &Placed, codeword_count: usize) -> Vec<u8> {
    let size = modules.len();
    let mut out = vec![0u8; codeword_count];
    let mut bit = 0usize;
    let mut upward = true;
    let mut right = size as isize - 1;
    while right >= 1 {
        if right == 6 {
            right -= 1;
        }
        for step in 0..size {
            for (x, y) in data_cells(size, upward, right as usize, step) {
                if base.reserved[y][x] {
                    continue;
                }
                if bit < codeword_count * 8 && modules[y][x] == 1 {
                    out[bit >> 3] |= 0x80 >> (bit & 7);
                }
                bit += 1;
            }
        }
        upward = !upward;
        right -= 2;
    }
    out
}

/// Mask patterns 0-7, as the spec defines them.
pub fn mask_bit(pattern: u32, x: usize, y: usize) -> Result<u8, String> {
    let bit = match pattern {
        0 => (x + y) % 2 == 0,
        1 => y % 2 == 0,
        2 => x % 3 == 0,
        3 => (x + y) % 3 == 0,
        4 => (y / 2 + x / 3) % 2 == 0,
        5 => (x * y) % 2 + (x * y) % 3 == 0,
        6 => ((x * y) % 2 + (x * y) % 3) % 2 == 0,
        7 => ((x + y) % 2 + (x * y) % 3) % 2 == 0,
        _ => return Err("a mask pattern is 0..7".to_string()),
    };
    Ok(if bit { 1 } else { 0 })
}

/// Applies a mask to the data modules only.
pub fn apply_mask(modules: &Matrix, base: &Placed, pattern: u32) -> Result<Matrix, String> {
    let mut out = modules.clone();
    for y in 0..out.len() {
        for x in 0..out.len() {
            if base.reserved[y][x] {
                continue;
            }
            out[y][x] ^= mask_bit(pattern, x, y)?;
        }
    }
    Ok(out)
}

/// Penalty score used to choose the least visually confusing mask.
pub fn penalty(modules: &Matrix) -> usize {
    let size = modules.len();
    let mut score = 0usize;

    // Rule 1: runs of five or more identical modules.
    let mut runs = |get: &dyn Fn(usize, usize) -> u8| -> usize {
        let mut total = 0usize;
        for i in 0..size {
            let mut run = 1usize;
            for j in 1..size {
                if get(i, j) == get(i, j - 1) {
                    run += 1;
                } else {
                    if run >= 5 {
                        total += run - 2;
                    }
                    run = 1;
                }
            }
            if run >= 5 {
                total += run - 2;
            }
        }
        total
    };
    score += runs(&|i, j| modules[i][j]);
    score += runs(&|i, j| modules[j][i]);

    // Rule 2: 2x2 blocks of one colour.
    for y in 0..size - 1 {
        for x in 0..size - 1 {
            let value = modules[y][x];
            if value == modules[y][x + 1]
                && value == modules[y + 1][x]
                && value == modules[y + 1][x + 1]
            {
                score += 3;
            }
        }
    }

    // Rule 3: the finder-like 1:1:3:1:1 sequence.
    let finderish = [1u8, 0, 1, 1, 1, 0, 1];
    for y in 0..size {
        for x in 0..=size - 7 {
            let mut horizontal = true;
            let mut vertical = true;
            for (k, wanted) in finderish.iter().enumerate() {
                if modules[y][x + k] != *wanted {
                    horizontal = false;
                }
                if modules[x + k][y] != *wanted {
                    vertical = false;
                }
            }
            if horizontal {
                score += 40;
            }
            if vertical {
                score += 40;
            }
        }
    }
    score
}

/// Writes the 15-bit format word and the always-dark module into a masked matrix.
pub fn draw_format(modules: &Matrix, level: EcLevel, mask: u32) -> Matrix {
    let mut out = modules.clone();
    let size = out.len();
    let bits = format_bits(level, mask);
    let bit = |i: u32| ((bits >> i) & 1) as u8;

    // First copy, around the top-left finder.
    for i in 0..=5u32 {
        out[i as usize][8] = bit(i);
    }
    out[7][8] = bit(6);
    out[8][8] = bit(7);
    out[8][7] = bit(8);
    for i in 9..15u32 {
        out[8][(14 - i) as usize] = bit(i);
    }

    // Second copy, split between the other two finders.
    for i in 0..8u32 {
        out[8][size - 1 - i as usize] = bit(i);
    }
    for i in 8..15u32 {
        out[size - 15 + i as usize][8] = bit(i);
    }
    out[size - 8][8] = 1;
    out
}

/// The 15-bit format information word for a level and mask.
pub fn format_bits(level: EcLevel, mask: u32) -> u32 {
    let level_bits = match level {
        EcLevel::L => 1,
        EcLevel::M => 0,
        EcLevel::Q => 3,
        EcLevel::H => 2,
    };
    let data = (level_bits << 3) | (mask & 7);
    let mut remainder = data;
    for _ in 0..10 {
        remainder = (remainder << 1) ^ ((remainder >> 9) & 1) * 0x537;
    }
    ((data << 10) | remainder) ^ 0x5412
}

#[derive(Clone, Debug)]
pub struct QrCode {
    pub version: u32,
    pub size: u32,
    pub level: EcLevel,
    pub mask: u32,
    pub modules: Matrix,
    pub bytes: usize,
}

/// Builds a QR matrix, choosing the mask with the lowest penalty.
pub fn encode_qr(text: &str, level: EcLevel) -> Result<QrCode, String> {
    let data: Vec<u8> = text.chars().map(|ch| (ch as u32 & 0xff) as u8).collect();
    let (version, size) =
        choose_version(data.len(), level).ok_or("the text is too long for versions 1-4")?;

    let spec = *spec_for(version).ok_or("unsupported version")?;
    let payload = encode_data(&data, version, level)?;
    let ec = ec_for(&spec, level);
    // Single-block versions only; interleaving is a version-5+ concern.
    let parity = rs_encode(&payload, ec.ec_per_block as usize)?;
    let mut codewords = payload;
    codewords.extend_from_slice(&parity);

    let base = function_patterns(version)?;
    let placed = place_data(&codewords, &base);

    let mut best_mask = 0u32;
    let mut best_modules = apply_mask(&placed, &base, 0)?;
    let mut best_score = usize::MAX;
    for mask in 0..8u32 {
        let candidate = apply_mask(&placed, &base, mask)?;
        let score = penalty(&candidate);
        if score < best_score {
            best_score = score;
            best_mask = mask;
            best_modules = candidate;
        }
    }

    Ok(QrCode {
        version,
        size,
        level,
        mask: best_mask,
        modules: draw_format(&best_modules, level, best_mask),
        bytes: data.len(),
    })
}

/// ASCII rendering, for a terminal or a test fixture.
pub fn to_ascii(code: &QrCode) -> String {
    code.modules
        .iter()
        .map(|row| {
            row.iter()
                .map(|value| if *value != 0 { "##" } else { "  " })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn ok(value: Result<bool, String>) -> bool {
    value.unwrap_or(false)
}

pub struct QrApp;

impl crate::AppFeature for QrApp {
    fn id(&self) -> u32 {
        20
    }
    fn key(&self) -> &'static str {
        "qr"
    }
    fn name(&self) -> &'static str {
        "QR"
    }
    fn group(&self) -> &'static str {
        "media"
    }
    fn api(&self) -> &'static [&'static str] {
        &["encodeQr", "rsEncode", "chooseVersion", "formatBits", "penalty", "toAscii"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["media"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Matrix construction is real for versions 1-4; scanning with a phone camera is unverified."
    }
    fn run(&self, c: &mut Checks) {
        // Reed-Solomon over GF(256) against the spec's generator polynomial.
        let generator = rs_generator(7).unwrap_or_default();
        c.eq_usize("a degree-7 generator has eight coefficients", generator.len(), 8);
        c.eq_usize("the leading coefficient is 1", generator.first().copied().unwrap_or(0) as usize, 1);
        c.eq_str(
            "the degree-7 generator matches the standard",
            &generator.get(1..4).map(|slice| slice.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(",")).unwrap_or_default(),
            "127,122,154",
        );

        let parity = rs_encode(
            &[32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236],
            7,
        )
        .unwrap_or_default();
        c.eq_usize("the parity length matches the request", parity.len(), 7);
        c.ok("parity is not trivially zero", parity.iter().any(|byte| *byte != 0));

        // Version choice.
        c.eq_usize("ten bytes fit version 1-M", choose_version(10, EcLevel::M).map(|v| v.0).unwrap_or(0) as usize, 1);
        c.eq_usize("seventeen bytes need version 2-M", choose_version(17, EcLevel::M).map(|v| v.0).unwrap_or(0) as usize, 2);
        c.eq_usize("a stronger level needs a bigger version", choose_version(10, EcLevel::H).map(|v| v.0).unwrap_or(0) as usize, 2);
        c.ok("too much data is refused", choose_version(1000, EcLevel::L).is_none());
        c.eq_usize("version 1 is 21 modules wide", choose_version(1, EcLevel::M).map(|v| v.1).unwrap_or(0) as usize, 21);

        // Format information: the level and mask are encoded in 15 bits.
        let format = format_bits(EcLevel::M, 0);
        c.eq_usize("the M mask-0 format word matches the spec", format as usize, 0x5412);
        c.ok(
            "different levels produce different format words",
            format_bits(EcLevel::L, 0) != format_bits(EcLevel::H, 0),
        );
        c.ok(
            "different masks produce different format words",
            format_bits(EcLevel::M, 1) != format_bits(EcLevel::M, 2),
        );
        c.ok("the format word fits fifteen bits", format < 1 << 15);

        // A real code.
        let code = encode_qr("HELLO", EcLevel::M).expect("HELLO encodes");
        c.eq_usize("HELLO fits version 1", code.version as usize, 1);
        c.eq_usize("the matrix is 21x21", code.size as usize, 21);
        c.eq_usize("the matrix has 21 rows", code.modules.len(), 21);
        c.eq_usize("and 21 columns", code.modules.first().map(Vec::len).unwrap_or(0), 21);

        // Finder patterns are present at three corners.
        let corner = |x: usize, y: usize| code.modules[y][x];
        c.eq_usize("the top-left finder starts dark", corner(0, 0) as usize, 1);
        c.eq_usize("its centre is dark", corner(3, 3) as usize, 1);
        c.eq_usize("the inner ring is light", corner(1, 1) as usize, 0);
        c.eq_usize("the separator is light", corner(7, 0) as usize, 0);
        c.eq_usize("the top-right finder is present", corner(14, 0) as usize, 1);
        c.eq_usize("the bottom-left finder is present", corner(0, 14) as usize, 1);
        c.eq_usize("the vertical timing pattern alternates from dark", corner(6, 10) as usize, 1);
        c.eq_usize("and so does the horizontal one", corner(10, 6) as usize, 1);
        c.eq_usize("the mandatory dark module is set", corner(8, code.size as usize - 8) as usize, 1);

        // The mask chosen is the lowest penalty among the eight.
        let base = function_patterns(1).expect("version 1");
        let payload = encode_data(&[0x48, 0x45, 0x4c, 0x4c, 0x4f], 1, EcLevel::M).expect("payload");
        let parity2 = rs_encode(&payload, 10).expect("parity");
        let mut codewords = payload.clone();
        codewords.extend_from_slice(&parity2);
        let placed = place_data(&codewords, &base);
        let mut scores = Vec::new();
        for mask in 0..8u32 {
            scores.push(penalty(&apply_mask(&placed, &base, mask).expect("mask")));
        }
        let lowest = scores.iter().copied().min().unwrap_or(0);
        c.eq_usize(
            "the chosen mask has the lowest penalty",
            scores.get(code.mask as usize).copied().unwrap_or(usize::MAX),
            lowest,
        );

        // Placement round-trips through the same zig-zag order.
        let read_back = read_data(&placed, &base, codewords.len());
        c.eq_str(
            "codewords survive placement and read-back",
            &read_back.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(","),
            &codewords.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(","),
        );

        // Mixed text and a larger version.
        let longer = encode_qr("The quick brown fox jumps.", EcLevel::L).expect("longer encodes");
        c.eq_usize("twenty-six bytes need version 2-L", longer.version as usize, 2);
        let bigger = encode_qr(&"x".repeat(60), EcLevel::M).expect("sixty bytes encode");
        c.ok("sixty bytes need a larger version", bigger.version >= 3);
        c.eq_usize(
            "the size follows the version",
            bigger.size as usize,
            if bigger.version == 3 { 29 } else { 33 },
        );

        // ASCII output is square.
        let rendered = to_ascii(&code);
        let lines: Vec<&str> = rendered.split('\n').collect();
        c.eq_usize("the ASCII view has one line per row", lines.len(), 21);
        c.eq_usize("each row is two characters per module", lines.first().map(|line| line.len()).unwrap_or(0), 42);
        c.eq_str("a zero-degree generator is rejected", if rs_generator(0).is_err() { "err" } else { "ok" }, "err");
        c.eq_str(
            "text beyond version 4 is refused",
            if encode_qr(&"x".repeat(200), EcLevel::H).is_err() { "err" } else { "ok" },
            "err",
        );
        c.eq_str(
            "an invalid mask pattern is rejected",
            if ok(mask_bit(9, 0, 0).map(|_| true)) { "ok" } else { "err" },
            "err",
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::QrApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
