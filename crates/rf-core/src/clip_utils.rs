//! Pure clipboard smart helpers for EasyClip:
//! - URL detection for Quick Look QR codes
//! - Hex color parsing & `rgb(...)` / `hsl(...)` conversion
//! - File-path detection for `Ctrl+Tab` type filtering
//! - Zero-dependency ISO/IEC 18004 Byte-mode QR code encoder (versions 1..=10, EC level L)

/// Returns a trimmed HTTP/HTTPS URL if `text` is a single URL (no embedded whitespace).
pub fn extract_url(text: &str) -> Option<&str> {
    let t = text.trim();
    if t.is_empty() || t.len() > 271 || t.chars().any(char::is_whitespace) {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if (lower.starts_with("https://") || lower.starts_with("http://")) && t.contains('.') {
        Some(t)
    } else {
        None
    }
}

/// Returns `true` if `text` looks like one or more local Windows / UNC file paths.
pub fn is_file_path_text(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    let b = t.as_bytes();
    let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    let unc = t.starts_with("\\\\") && t.len() > 4;
    drive || unc
}

/// Parses `#RGB`, `#RRGGBB`, or `RRGGBB` into `(r, g, b)`.
pub fn parse_hex_color(text: &str) -> Option<(u8, u8, u8)> {
    let raw = text.trim().strip_prefix('#').unwrap_or(text.trim());
    match raw.len() {
        3 if raw.bytes().all(|b| b.is_ascii_hexdigit()) => {
            let mut it = raw.bytes().map(|c| {
                let n = (c as char).to_digit(16).unwrap() as u8;
                n * 17
            });
            Some((it.next()?, it.next()?, it.next()?))
        }
        6 if raw.bytes().all(|b| b.is_ascii_hexdigit()) => {
            let r = u8::from_str_radix(&raw[0..2], 16).ok()?;
            let g = u8::from_str_radix(&raw[2..4], 16).ok()?;
            let b = u8::from_str_radix(&raw[4..6], 16).ok()?;
            Some((r, g, b))
        }
        _ => None,
    }
}

/// Formats `(r, g, b)` as CSS `rgb(r, g, b)`.
pub fn format_rgb(r: u8, g: u8, b: u8) -> String {
    format!("rgb({r}, {g}, {b})")
}

/// Formats `(r, g, b)` as CSS `hsl(h, s%, l%)`.
pub fn format_hsl(r: u8, g: u8, b: u8) -> String {
    let (rf, gf, bf) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let l = (max + min) * 0.5;
    let (h, s) = if delta < 1e-6 {
        (0.0, 0.0)
    } else {
        let s = delta / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
        let h = if (max - rf).abs() < 1e-6 {
            60.0 * (((gf - bf) / delta).rem_euclid(6.0))
        } else if (max - gf).abs() < 1e-6 {
            60.0 * ((bf - rf) / delta + 2.0)
        } else {
            60.0 * ((rf - gf) / delta + 4.0)
        };
        (h, s)
    };
    format!("hsl({:.0}, {:.0}%, {:.0}%)", h.round() % 360.0, (s * 100.0).round(), (l * 100.0).round())
}

// ---- Minimal ISO/IEC 18004 Byte-mode QR encoder (EC Level L, versions 1..=10)

/// `(ec_codewords_per_block, block_count, data_codewords_total)` for versions 1..=10 (EC level L).
const V_SPEC: [(usize, usize, usize); 10] = [
    (7, 1, 19),   // v1: 21x21
    (10, 1, 34),  // v2: 25x25
    (15, 1, 55),  // v3: 29x29
    (20, 1, 80),  // v4: 33x33
    (26, 1, 108), // v5: 37x37
    (18, 2, 136), // v6: 41x41
    (20, 2, 156), // v7: 45x45
    (24, 2, 194), // v8: 49x49
    (30, 2, 232), // v9: 53x53
    (18, 4, 274), // v10: 57x57
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrMatrix {
    pub size: usize,
    modules: Vec<bool>,
}

impl QrMatrix {
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }

    /// Renders the QR matrix into an RGBA buffer with a crisp white quiet zone (`quiet` modules).
    pub fn render_rgba(&self, scale: usize, quiet: usize) -> (u32, u32, Vec<u8>) {
        let s = scale.max(1);
        let side_mod = self.size + quiet * 2;
        let side_px = side_mod * s;
        let mut rgba = vec![255u8; side_px * side_px * 4];
        for my in 0..self.size {
            for mx in 0..self.size {
                if self.is_dark(mx, my) {
                    let bx = (mx + quiet) * s;
                    let by = (my + quiet) * s;
                    for dy in 0..s {
                        for dx in 0..s {
                            let o = ((by + dy) * side_px + (bx + dx)) * 4;
                            rgba[o] = 0x11;
                            rgba[o + 1] = 0x11;
                            rgba[o + 2] = 0x13;
                            rgba[o + 3] = 0xFF;
                        }
                    }
                }
            }
        }
        (side_px as u32, side_px as u32, rgba)
    }
}

/// Encodes `payload` into a QR matrix using Byte mode and EC level L.
/// Returns `None` if empty or longer than 271 bytes (version 10 capacity).
pub fn encode_qr(payload: &str) -> Option<QrMatrix> {
    let bytes = payload.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let version = (1..=V_SPEC.len()).find(|&v| {
        let hdr = if v < 10 { 2 } else { 3 };
        bytes.len() + hdr <= V_SPEC[v - 1].2
    })?;
    let (ec_per_block, blocks, data_cap) = V_SPEC[version - 1];
    let codewords = build_codewords(bytes, version, data_cap, ec_per_block, blocks);
    let base = Grid::new(version);
    let mut best: Option<(usize, Grid)> = None;
    for mask in 0..8 {
        let mut g = base.clone();
        g.place_data(&codewords, mask);
        g.write_format(mask);
        let p = g.penalty();
        if best.as_ref().is_none_or(|(bp, _)| p < *bp) {
            best = Some((p, g));
        }
    }
    let (_, g) = best?;
    Some(QrMatrix { size: g.n, modules: g.dark })
}

fn build_codewords(payload: &[u8], version: usize, data_cap: usize, ec_len: usize, blocks: usize) -> Vec<u8> {
    let mut bits = Vec::with_capacity(data_cap * 8);
    let push = |v: usize, n: usize, out: &mut Vec<bool>| {
        for i in (0..n).rev() {
            out.push(((v >> i) & 1) != 0);
        }
    };
    push(0b0100, 4, &mut bits); // Byte mode indicator
    push(payload.len(), if version < 10 { 8 } else { 16 }, &mut bits);
    for &b in payload {
        push(b as usize, 8, &mut bits);
    }
    let max_bits = data_cap * 8;
    let term = (max_bits - bits.len()).min(4);
    bits.resize(bits.len() + term, false);
    while bits.len() % 8 != 0 {
        bits.push(false);
    }
    let mut data: Vec<u8> = bits
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |acc, &bit| (acc << 1) | bit as u8))
        .collect();
    let pad = [0xECu8, 0x11u8];
    let mut pi = 0usize;
    while data.len() < data_cap {
        data.push(pad[pi % 2]);
        pi += 1;
    }

    // Split into RS blocks (group 1 shorter, group 2 one byte longer if remainder > 0).
    let short_len = data_cap / blocks;
    let long_blocks = data_cap % blocks;
    let short_blocks = blocks - long_blocks;
    let poly = rs_generator(ec_len);
    let mut data_blocks = Vec::with_capacity(blocks);
    let mut ec_blocks = Vec::with_capacity(blocks);
    let mut off = 0usize;
    for i in 0..blocks {
        let len = if i < short_blocks { short_len } else { short_len + 1 };
        let blk = &data[off..off + len];
        off += len;
        ec_blocks.push(rs_remainder(blk, &poly));
        data_blocks.push(blk.to_vec());
    }
    let mut out = Vec::with_capacity(data_cap + ec_len * blocks);
    let max_data_len = short_len + usize::from(long_blocks > 0);
    for idx in 0..max_data_len {
        for blk in &data_blocks {
            if let Some(&b) = blk.get(idx) {
                out.push(b);
            }
        }
    }
    for idx in 0..ec_len {
        for blk in &ec_blocks {
            out.push(blk[idx]);
        }
    }
    out
}

fn gf_mul(a: u8, b: u8) -> u8 {
    let (mut x, mut y, mut p) = (a, b, 0u8);
    for _ in 0..8 {
        if (y & 1) != 0 {
            p ^= x;
        }
        let hi = (x & 0x80) != 0;
        x <<= 1;
        if hi {
            x ^= 0x1D;
        }
        y >>= 1;
    }
    p
}

fn rs_generator(degree: usize) -> Vec<u8> {
    let mut g = vec![0u8; degree];
    g[degree - 1] = 1;
    let mut root = 1u8;
    for _ in 0..degree {
        for i in 0..degree {
            g[i] = gf_mul(g[i], root) ^ g.get(i + 1).copied().unwrap_or(0);
        }
        root = gf_mul(root, 2);
    }
    g
}

fn rs_remainder(data: &[u8], poly: &[u8]) -> Vec<u8> {
    let mut rem = vec![0u8; poly.len()];
    for &b in data {
        let factor = b ^ rem[0];
        rem.rotate_left(1);
        *rem.last_mut().unwrap() = 0;
        for (r, &g) in rem.iter_mut().zip(poly.iter()) {
            *r ^= gf_mul(g, factor);
        }
    }
    rem
}

fn alignment_centers(version: usize) -> Vec<usize> {
    match version {
        1 => vec![],
        2 => vec![6, 18],
        3 => vec![6, 22],
        4 => vec![6, 26],
        5 => vec![6, 30],
        6 => vec![6, 34],
        7 => vec![6, 22, 38],
        8 => vec![6, 24, 42],
        9 => vec![6, 26, 46],
        _ => vec![6, 28, 50],
    }
}

fn mask_bit(mask: usize, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (x + y).is_multiple_of(3),
        4 => (y / 2 + x / 3).is_multiple_of(2),
        5 => ((x * y) % 2) + ((x * y) % 3) == 0,
        6 => (((x * y) % 2) + ((x * y) % 3)).is_multiple_of(2),
        _ => (((x + y) % 2) + ((x * y) % 3)).is_multiple_of(2),
    }
}

#[derive(Clone)]
struct Grid {
    n: usize,
    dark: Vec<bool>,
    reserved: Vec<bool>,
}

impl Grid {
    fn new(version: usize) -> Self {
        let n = version * 4 + 17;
        let mut g = Self { n, dark: vec![false; n * n], reserved: vec![false; n * n] };
        // Timing patterns.
        for i in 0..n {
            g.set_fixed(6, i, i.is_multiple_of(2));
            g.set_fixed(i, 6, i.is_multiple_of(2));
        }
        // Finder patterns + separators.
        for (cx, cy) in [(3isize, 3isize), (n as isize - 4, 3), (3, n as isize - 4)] {
            for dy in -4..=4 {
                for dx in -4..=4 {
                    let (x, y) = (cx + dx, cy + dy);
                    if (0..n as isize).contains(&x) && (0..n as isize).contains(&y) {
                        let dist = dx.abs().max(dy.abs());
                        g.set_fixed(x as usize, y as usize, dist != 2 && dist != 4);
                    }
                }
            }
        }
        // Alignment patterns.
        let pts = alignment_centers(version);
        if !pts.is_empty() {
            let last = pts.len() - 1;
            for (iy, &ay) in pts.iter().enumerate() {
                for (ix, &ax) in pts.iter().enumerate() {
                    if (ix == 0 && iy == 0) || (ix == 0 && iy == last) || (ix == last && iy == 0) {
                        continue;
                    }
                    for dy in 0usize..5 {
                        for dx in 0usize..5 {
                            let d = dx.abs_diff(2).max(dy.abs_diff(2));
                            g.set_fixed(ax + dx - 2, ay + dy - 2, d != 1);
                        }
                    }
                }
            }
        }
        // Reserve format info + dark module.
        g.write_format(0);
        // Version information for versions 7..=10.
        if version >= 7 {
            let mut vrem = version;
            for _ in 0..12 {
                vrem = (vrem << 1) ^ ((vrem >> 11) * 0x1F25);
            }
            let vbits = (version << 12) | vrem;
            for i in 0..18 {
                let bit = ((vbits >> i) & 1) != 0;
                let a = n - 11 + (i % 3);
                let b = i / 3;
                g.set_fixed(a, b, bit);
                g.set_fixed(b, a, bit);
            }
        }
        g
    }

    fn set_fixed(&mut self, x: usize, y: usize, on: bool) {
        self.dark[y * self.n + x] = on;
        self.reserved[y * self.n + x] = true;
    }

    fn write_format(&mut self, mask: usize) {
        // EC Level L = 0b01.
        let data = (0b01usize << 3) | (mask & 7);
        let mut rem = data;
        for _ in 0..10 {
            rem = (rem << 1) ^ ((rem >> 9) * 0x537);
        }
        let bits = ((data << 10) | rem) ^ 0x5412;
        let n = self.n;
        for i in 0..15 {
            let on = ((bits >> i) & 1) != 0;
            match i {
                0..=5 => self.set_fixed(8, i, on),
                6 => self.set_fixed(8, 7, on),
                7 => self.set_fixed(8, 8, on),
                8 => self.set_fixed(7, 8, on),
                _ => self.set_fixed(14 - i, 8, on),
            }
            if i < 8 {
                self.set_fixed(n - 1 - i, 8, on);
            } else {
                self.set_fixed(8, n - 15 + i, on);
            }
        }
        self.set_fixed(8, n - 8, true);
    }

    fn place_data(&mut self, words: &[u8], mask: usize) {
        let mut bit_idx = 0usize;
        let total_bits = words.len() * 8;
        let n = self.n;
        let mut x = n as isize - 1;
        let mut upward = true;
        while x > 0 {
            if x == 6 {
                x -= 1;
            }
            for step in 0..n {
                let y = if upward { n - 1 - step } else { step };
                for dx in 0..2 {
                    let cx = (x - dx) as usize;
                    let idx = y * n + cx;
                    if !self.reserved[idx] {
                        let bit = if bit_idx < total_bits {
                            let w = words[bit_idx / 8];
                            ((w >> (7 - (bit_idx % 8))) & 1) != 0
                        } else {
                            false
                        };
                        bit_idx += 1;
                        self.dark[idx] = bit ^ mask_bit(mask, cx, y);
                    }
                }
            }
            x -= 2;
            upward = !upward;
        }
    }

    fn penalty(&self) -> usize {
        let n = self.n;
        let at = |x: usize, y: usize| self.dark[y * n + x];
        let mut score = 0usize;
        for line in 0..2 * n {
            let mut run = 1usize;
            for i in 1..n {
                let a = if line < n { at(i - 1, line) } else { at(line - n, i - 1) };
                let b = if line < n { at(i, line) } else { at(line - n, i) };
                if a == b {
                    run += 1;
                } else {
                    if run >= 5 {
                        score += run - 2;
                    }
                    run = 1;
                }
            }
            if run >= 5 {
                score += run - 2;
            }
        }
        // 2x2 uniform blocks.
        for y in 0..n - 1 {
            for x in 0..n - 1 {
                let c = at(x, y);
                if at(x + 1, y) == c && at(x, y + 1) == c && at(x + 1, y + 1) == c {
                    score += 3;
                }
            }
        }
        // Dark/light balance.
        let dark_count = self.dark.iter().filter(|&&d| d).count();
        let pct = (dark_count * 100) / (n * n);
        score += (pct.abs_diff(50) / 5) * 10;
        score
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_qr(m: &QrMatrix) -> String {
        let n = m.size;
        let version = (n - 17) / 4;
        let fmt = (0..15).fold(0usize, |acc, i| {
            let (x, y) = if i < 8 { (n - 1 - i, 8) } else { (8, n - 15 + i) };
            acc | ((m.is_dark(x, y) as usize) << i)
        }) ^ 0x5412;
        assert_eq!(fmt >> 13, 0b01, "expected EC level L");
        let mask = (fmt >> 10) & 7;
        let frame = Grid::new(version);
        let mut bits = Vec::new();
        let mut x = n as isize - 1;
        let mut upward = true;
        while x > 0 {
            if x == 6 {
                x -= 1;
            }
            for step in 0..n {
                let y = if upward { n - 1 - step } else { step };
                for dx in 0..2 {
                    let cx = (x - dx) as usize;
                    if !frame.reserved[y * n + cx] {
                        bits.push(m.is_dark(cx, y) ^ mask_bit(mask, cx, y));
                    }
                }
            }
            x -= 2;
            upward = !upward;
        }
        let words: Vec<u8> = bits
            .chunks_exact(8)
            .map(|c| c.iter().fold(0u8, |a, &b| (a << 1) | b as u8))
            .collect();
        let (ec_len, blocks, data_cap) = V_SPEC[version - 1];
        let short_len = data_cap / blocks;
        let long_blocks = data_cap % blocks;
        let mut data = Vec::with_capacity(data_cap);
        for b in 0..blocks {
            let own = short_len + usize::from(b >= blocks - long_blocks);
            let mut blk = Vec::with_capacity(own + ec_len);
            for i in 0..own {
                let idx = if i < short_len { i * blocks + b } else { short_len * blocks + b - (blocks - long_blocks) };
                blk.push(words[idx]);
            }
            data.extend_from_slice(&blk);
            for i in 0..ec_len {
                blk.push(words[data_cap + i * blocks + b]);
            }
            let mut root = 1u8;
            for _ in 0..ec_len {
                let syndrome = blk.iter().fold(0u8, |z, &w| gf_mul(z, root) ^ w);
                assert_eq!(syndrome, 0, "RS syndrome failed for v{version} block {b}");
                root = gf_mul(root, 2);
            }
        }
        let dbits: Vec<bool> = data.iter().flat_map(|w| (0..8).rev().map(move |i| ((w >> i) & 1) != 0)).collect();
        let read_bits = |off: usize, len: usize| dbits[off..off + len].iter().fold(0usize, |a, &b| (a << 1) | b as usize);
        assert_eq!(read_bits(0, 4), 0b0100);
        let len_bits = if version < 10 { 8 } else { 16 };
        let byte_len = read_bits(4, len_bits);
        let bytes: Vec<u8> = (0..byte_len).map(|i| read_bits(4 + len_bits + i * 8, 8) as u8).collect();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn qr_round_trips_versions_1_through_10() {
        for v in 1..=10 {
            let hdr = if v < 10 { 2 } else { 3 };
            let cap = V_SPEC[v - 1].2 - hdr;
            let text: String = "https://easyshell.dev/q?v=".chars().chain(std::iter::repeat('a')).take(cap).collect();
            let qr = encode_qr(&text).expect("encode should succeed");
            assert_eq!(qr.size, v * 4 + 17);
            assert_eq!(decode_qr(&qr), text, "v{v} decode mismatch");
        }
        assert!(encode_qr("").is_none());
        assert!(encode_qr(&"x".repeat(272)).is_none());
        let qr = encode_qr("https://example.com").unwrap();
        let (w, h, rgba) = qr.render_rgba(4, 2);
        assert_eq!(w, h);
        assert_eq!(rgba.len(), (w * h * 4) as usize);
    }

    #[test]
    fn smart_clip_detectors_and_color_formatters() {
        assert_eq!(extract_url(" https://github.com/Ummad-mk/EasyShell "), Some("https://github.com/Ummad-mk/EasyShell"));
        assert_eq!(extract_url("not a url"), None);
        assert!(is_file_path_text(r"D:\EasySystem\EasyShell\README.md"));
        assert!(is_file_path_text(r"\\server\share\file.txt"));
        assert!(!is_file_path_text("hello world"));
        assert_eq!(parse_hex_color("#0A84FF"), Some((10, 132, 255)));
        assert_eq!(parse_hex_color("#fff"), Some((255, 255, 255)));
        assert_eq!(parse_hex_color("zzz"), None);
        assert_eq!(format_rgb(10, 132, 255), "rgb(10, 132, 255)");
        assert_eq!(format_hsl(255, 0, 0), "hsl(0, 100%, 50%)");
    }
}
