use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, canvas, div, fill, point, px, size,
};
use kg_kit::component::ActiveTheme as _;

use crate::ui_observe::UiObserveExt as _;

const QUIET_MODULES: usize = 4;

type VersionSpec = (usize, usize, usize, usize, usize, &'static [usize]);

const SPECS: &[VersionSpec] = &[
    (7, 1, 19, 0, 0, &[]),
    (10, 1, 34, 0, 0, &[6, 18]),
    (15, 1, 55, 0, 0, &[6, 22]),
    (20, 1, 80, 0, 0, &[6, 26]),
    (26, 1, 108, 0, 0, &[6, 30]),
    (18, 2, 68, 0, 0, &[6, 34]),
    (20, 2, 78, 0, 0, &[6, 22, 38]),
    (24, 2, 97, 0, 0, &[6, 24, 42]),
    (30, 2, 116, 0, 0, &[6, 26, 46]),
    (18, 2, 68, 2, 69, &[6, 28, 50]),
    (20, 4, 81, 0, 0, &[6, 30, 54]),
    (24, 2, 92, 2, 93, &[6, 32, 58]),
    (26, 4, 107, 0, 0, &[6, 34, 62]),
    (30, 3, 115, 1, 116, &[6, 26, 46, 66]),
];

/// A square QR code matrix (ISO/IEC 18004, Byte mode, Error Correction Level L).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrMatrix {
    size: usize,
    modules: Vec<bool>,
}

impl QrMatrix {
    /// Encodes `data` into the smallest QR code version (1..=14) that fits at EC Level L.
    #[must_use]
    pub fn encode(data: &[u8]) -> Option<Self> {
        let (version, spec) = pick_version(data.len())?;
        let side = version * 4 + 17;
        let codewords = build_codewords(data, version, spec);
        let mut grid = vec![false; side * side];
        let mut reserved = vec![false; side * side];
        place_functions(&mut grid, &mut reserved, side, version, spec.5);
        place_data(&mut grid, &reserved, side, &codewords);

        let mut best_mask = 0u8;
        let mut best_penalty = usize::MAX;
        let mut best_grid = Vec::new();
        for mask in 0..8u8 {
            let mut candidate = grid.clone();
            apply_mask(&mut candidate, &reserved, side, mask);
            write_format(&mut candidate, side, mask);
            let score = penalty(&candidate, side);
            if score < best_penalty {
                best_penalty = score;
                best_mask = mask;
                best_grid = candidate;
            }
        }
        let _ = best_mask;
        Some(Self {
            size: side,
            modules: best_grid,
        })
    }

    #[must_use]
    pub fn size(&self) -> usize {
        self.size
    }

    #[must_use]
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }
}

fn as_f32(value: usize) -> f32 {
    f32::from(u16::try_from(value).unwrap_or(u16::MAX))
}

/// Renders a crisp, scannable QR code plate suitable for both dark and light themes.
pub fn qr_code(
    id: impl Into<ElementId>,
    text: &str,
    plate_size: f32,
    cx: &App,
) -> Option<AnyElement> {
    let matrix = QrMatrix::encode(text.as_bytes())?;
    let total = as_f32(matrix.size() + QUIET_MODULES * 2);
    let painted = canvas(
        |_, _, _| {},
        move |bounds: Bounds<gpui::Pixels>, (), window, _| {
            let span = bounds.size.width.min(bounds.size.height);
            let cell = if span >= px(total) {
                (span / total).floor()
            } else {
                span / total
            };
            let grid_span = cell * total;
            let origin_x = (bounds.origin.x + (bounds.size.width - grid_span) / 2.0).round();
            let origin_y = (bounds.origin.y + (bounds.size.height - grid_span) / 2.0).round();
            let ink = gpui::black();
            let side = matrix.size();
            for y in 0..side {
                let mut x = 0;
                while x < side {
                    if !matrix.is_dark(x, y) {
                        x += 1;
                        continue;
                    }
                    let start = x;
                    while x < side && matrix.is_dark(x, y) {
                        x += 1;
                    }
                    let left = (origin_x + cell * as_f32(start + QUIET_MODULES)).round();
                    let right = (origin_x + cell * as_f32(x + QUIET_MODULES)).round();
                    let top = (origin_y + cell * as_f32(y + QUIET_MODULES)).round();
                    let bottom = (origin_y + cell * as_f32(y + 1 + QUIET_MODULES)).round();
                    window.paint_quad(fill(
                        Bounds::new(point(left, top), size(right - left, bottom - top)),
                        ink,
                    ));
                }
            }
        },
    )
    .size_full();
    Some(
        div()
            .id(id.into())
            .ui_container()
            .aria_label("Pairing QR code")
            .flex_shrink_0()
            .size(px(plate_size))
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(gpui::white())
            .overflow_hidden()
            .child(painted)
            .into_any_element(),
    )
}

fn pick_version(byte_len: usize) -> Option<(usize, VersionSpec)> {
    for (idx, &spec) in SPECS.iter().enumerate() {
        let version = idx + 1;
        let data_cw = spec.1 * spec.2 + spec.3 * spec.4;
        let count_bits = if version < 10 { 8 } else { 16 };
        let capacity_bytes = (data_cw * 8 - 4 - count_bits) / 8;
        if byte_len <= capacity_bytes {
            return Some((version, spec));
        }
    }
    None
}

fn build_codewords(data: &[u8], version: usize, spec: VersionSpec) -> Vec<u8> {
    let (ec_per_block, g1_blocks, g1_data, g2_blocks, g2_data, _) = spec;
    let data_cw = g1_blocks * g1_data + g2_blocks * g2_data;
    let mut bits = Vec::with_capacity(data_cw * 8);
    push_bits(&mut bits, 0b0100, 4);
    let count_bits = if version < 10 { 8 } else { 16 };
    push_bits(
        &mut bits,
        u32::try_from(data.len()).unwrap_or(0),
        count_bits,
    );
    for &byte in data {
        push_bits(&mut bits, u32::from(byte), 8);
    }
    let rem = (data_cw * 8).saturating_sub(bits.len()).min(4);
    push_bits(&mut bits, 0, rem);
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut stream = Vec::with_capacity(data_cw);
    for chunk in bits.as_chunks::<8>().0 {
        let mut byte = 0u8;
        for &bit in chunk {
            byte = (byte << 1) | u8::from(bit);
        }
        stream.push(byte);
    }
    let mut pad_ix = 0;
    while stream.len() < data_cw {
        stream.push(if pad_ix % 2 == 0 { 0xEC } else { 0x11 });
        pad_ix += 1;
    }

    let generator = rs_generator(ec_per_block);
    let mut data_blocks = Vec::with_capacity(g1_blocks + g2_blocks);
    let mut ec_blocks = Vec::with_capacity(g1_blocks + g2_blocks);
    let mut offset = 0;
    for &(count, len) in &[(g1_blocks, g1_data), (g2_blocks, g2_data)] {
        for _ in 0..count {
            let block = &stream[offset..offset + len];
            offset += len;
            data_blocks.push(block);
            ec_blocks.push(rs_remainder(block, &generator));
        }
    }

    let total_cw = data_cw + (g1_blocks + g2_blocks) * ec_per_block;
    let mut out = Vec::with_capacity(total_cw);
    let max_data = g1_data.max(g2_data);
    for i in 0..max_data {
        for block in &data_blocks {
            if let Some(&byte) = block.get(i) {
                out.push(byte);
            }
        }
    }
    for i in 0..ec_per_block {
        for ec in &ec_blocks {
            out.push(ec[i]);
        }
    }
    out
}

fn push_bits(bits: &mut Vec<bool>, value: u32, count: usize) {
    for shift in (0..count).rev() {
        bits.push(((value >> shift) & 1) != 0);
    }
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut out = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            out ^= a;
        }
        let hi = (a & 0x80) != 0;
        a <<= 1;
        if hi {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    out
}

fn rs_generator(degree: usize) -> Vec<u8> {
    let mut poly = vec![0u8; degree];
    poly[degree - 1] = 1;
    let mut root = 1u8;
    for _ in 0..degree {
        for j in 0..degree {
            poly[j] = gf_mul(poly[j], root);
            if j + 1 < degree {
                poly[j] ^= poly[j + 1];
            }
        }
        root = gf_mul(root, 2);
    }
    poly
}

fn rs_remainder(data: &[u8], generator: &[u8]) -> Vec<u8> {
    let mut rem = vec![0u8; generator.len()];
    for &byte in data {
        let factor = byte ^ rem[0];
        rem.rotate_left(1);
        rem[generator.len() - 1] = 0;
        for (slot, &coeff) in rem.iter_mut().zip(generator.iter()) {
            *slot ^= gf_mul(coeff, factor);
        }
    }
    rem
}

fn set_fn(grid: &mut [bool], reserved: &mut [bool], side: usize, x: usize, y: usize, dark: bool) {
    let idx = y * side + x;
    grid[idx] = dark;
    reserved[idx] = true;
}

fn place_functions(
    grid: &mut [bool],
    reserved: &mut [bool],
    side: usize,
    version: usize,
    align: &[usize],
) {
    let side_i = side.cast_signed();
    for &(fx, fy) in &[(0isize, 0isize), (side_i - 7, 0), (0, side_i - 7)] {
        for dy in -1..=7isize {
            for dx in -1..=7isize {
                let x = fx + dx;
                let y = fy + dy;
                if x < 0 || y < 0 || x >= side_i || y >= side_i {
                    continue;
                }
                let dark = (0..=6).contains(&dx)
                    && (0..=6).contains(&dy)
                    && (dx == 0
                        || dx == 6
                        || dy == 0
                        || dy == 6
                        || ((2..=4).contains(&dx) && (2..=4).contains(&dy)));
                set_fn(
                    grid,
                    reserved,
                    side,
                    x.cast_unsigned(),
                    y.cast_unsigned(),
                    dark,
                );
            }
        }
    }
    for i in 8..side - 8 {
        let dark = i % 2 == 0;
        set_fn(grid, reserved, side, i, 6, dark);
        set_fn(grid, reserved, side, 6, i, dark);
    }
    if let (Some(&first), Some(&last)) = (align.first(), align.last()) {
        for &cy in align {
            for &cx in align {
                if (cx == first && (cy == first || cy == last)) || (cx == last && cy == first) {
                    continue;
                }
                for dy in -2..=2isize {
                    for dx in -2..=2isize {
                        let dark = dx.abs().max(dy.abs()) != 1;
                        set_fn(
                            grid,
                            reserved,
                            side,
                            (cx.cast_signed() + dx).cast_unsigned(),
                            (cy.cast_signed() + dy).cast_unsigned(),
                            dark,
                        );
                    }
                }
            }
        }
    }
    for i in 0..=8 {
        if i != 6 {
            set_fn(grid, reserved, side, 8, i, false);
            set_fn(grid, reserved, side, i, 8, false);
        }
    }
    for i in 0..8 {
        set_fn(grid, reserved, side, side - 1 - i, 8, false);
        set_fn(grid, reserved, side, 8, side - 1 - i, false);
    }
    set_fn(grid, reserved, side, 8, side - 8, true);

    if version >= 7 {
        let ver = u32::try_from(version).unwrap_or(0);
        let mut rem = ver;
        for _ in 0..12 {
            rem = (rem << 1) ^ ((rem >> 11) * 0x1F25);
        }
        let bits = (ver << 12) | rem;
        for i in 0..18 {
            let dark = ((bits >> i) & 1) != 0;
            let a = side - 11 + (i % 3);
            let b = i / 3;
            set_fn(grid, reserved, side, a, b, dark);
            set_fn(grid, reserved, side, b, a, dark);
        }
    }
}

fn place_data(grid: &mut [bool], reserved: &[bool], side: usize, codewords: &[u8]) {
    let mut bit_idx = 0usize;
    let total_bits = codewords.len() * 8;
    let mut upward = true;
    let mut right = side.cast_signed() - 1;
    while right >= 1 {
        if right == 6 {
            right -= 1;
        }
        for step in 0..side {
            let y = if upward { side - 1 - step } else { step };
            for dx in 0..2 {
                let x = (right - dx).cast_unsigned();
                let idx = y * side + x;
                if reserved[idx] {
                    continue;
                }
                let dark = if bit_idx < total_bits {
                    ((codewords[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1) != 0
                } else {
                    false
                };
                grid[idx] = dark;
                bit_idx += 1;
            }
        }
        upward = !upward;
        right -= 2;
    }
}

fn apply_mask(grid: &mut [bool], reserved: &[bool], side: usize, mask: u8) {
    for y in 0..side {
        for x in 0..side {
            let idx = y * side + x;
            if reserved[idx] {
                continue;
            }
            let invert = match mask {
                0 => (x + y).is_multiple_of(2),
                1 => y.is_multiple_of(2),
                2 => x.is_multiple_of(3),
                3 => (x + y).is_multiple_of(3),
                4 => (y / 2 + x / 3).is_multiple_of(2),
                5 => (x * y) % 2 + (x * y) % 3 == 0,
                6 => ((x * y) % 2 + (x * y) % 3).is_multiple_of(2),
                _ => ((x + y) % 2 + (x * y) % 3).is_multiple_of(2),
            };
            if invert {
                grid[idx] = !grid[idx];
            }
        }
    }
}

fn write_format(grid: &mut [bool], side: usize, mask: u8) {
    let data = (0b01u32 << 3) | u32::from(mask);
    let mut rem = data;
    for _ in 0..10 {
        rem = (rem << 1) ^ ((rem >> 9) * 0x537);
    }
    let bits = ((data << 10) | rem) ^ 0x5412;
    for i in 0..=5 {
        grid[i * side + 8] = ((bits >> i) & 1) != 0;
    }
    grid[7 * side + 8] = ((bits >> 6) & 1) != 0;
    grid[8 * side + 8] = ((bits >> 7) & 1) != 0;
    grid[8 * side + 7] = ((bits >> 8) & 1) != 0;
    for i in 9..15 {
        grid[8 * side + (14 - i)] = ((bits >> i) & 1) != 0;
    }
    for i in 0..8 {
        grid[8 * side + (side - 1 - i)] = ((bits >> i) & 1) != 0;
    }
    for i in 8..15 {
        grid[(side - 15 + i) * side + 8] = ((bits >> i) & 1) != 0;
    }
}

fn penalty(grid: &[bool], side: usize) -> usize {
    let mut score = 0usize;
    for y in 0..side {
        score += line_penalty((0..side).map(|x| grid[y * side + x]));
    }
    for x in 0..side {
        score += line_penalty((0..side).map(|y| grid[y * side + x]));
    }
    for y in 0..side - 1 {
        for x in 0..side - 1 {
            let color = grid[y * side + x];
            if color == grid[y * side + x + 1]
                && color == grid[(y + 1) * side + x]
                && color == grid[(y + 1) * side + x + 1]
            {
                score += 3;
            }
        }
    }
    let dark = grid.iter().filter(|&&m| m).count();
    let total = side * side;
    let k = (dark * 20).abs_diff(total * 10) / total;
    score + k * 10
}

fn line_penalty(iter: impl Iterator<Item = bool>) -> usize {
    let mut score = 0usize;
    let mut run_color = false;
    let mut run_len = 0usize;
    let mut window = 0u16;
    let mut count = 0usize;
    for dark in iter {
        if count > 0 && dark == run_color {
            run_len += 1;
            if run_len == 5 {
                score += 3;
            } else if run_len > 5 {
                score += 1;
            }
        } else {
            run_color = dark;
            run_len = 1;
        }
        window = ((window << 1) | u16::from(dark)) & 0x7FF;
        count += 1;
        if count >= 11 && (window == 0b101_1101_0000 || window == 0b000_0101_1101) {
            score += 40;
        }
    }
    score
}

#[cfg(test)]
mod tests {
    use super::QrMatrix;

    #[test]
    fn encodes_short_and_pairing_uri_payloads() {
        let small = QrMatrix::encode(b"hello").expect("fits version 1");
        assert_eq!(small.size(), 21);
        assert!(small.is_dark(0, 0));
        assert!(small.is_dark(6, 6));
        assert!(!small.is_dark(1, 1));
        assert!(small.is_dark(8, 21 - 8));

        let uri = "kagan://pair?h=kg1_6efmivbq6ju7rsehkbbrd5vanx7c65mlee246up6mchm2zptkcowvzk3gy&t=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef&e=192.168.0.183:8766,127.0.0.1:8766";
        let pairing = QrMatrix::encode(uri.as_bytes()).expect("fits version 8");
        assert_eq!(pairing.size(), 49);
        assert!(pairing.is_dark(0, 0));
        assert!(pairing.is_dark(pairing.size() - 1, 0));
        assert!(pairing.is_dark(0, pairing.size() - 1));
        assert!(pairing.is_dark(8, pairing.size() - 8));
    }

    #[test]
    fn returns_none_above_version_14_capacity() {
        assert!(QrMatrix::encode(&vec![b'a'; 500]).is_none());
    }
}
