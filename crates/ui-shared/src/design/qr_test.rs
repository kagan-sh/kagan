use super::{
    QrMatrix, VersionSpec, apply_mask, as_f32, build_codewords, gf_mul, line_penalty, penalty,
    pick_version, push_bits, rs_generator, rs_remainder, write_format,
};

const URI: &str = "kagan://pair?h=kg1_6efmivbq6ju7rsehkbbrd5vanx7c65mlee246up6mchm2zptkcowvzk3gy&t=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef&e=192.168.0.183:8766,127.0.0.1:8766";

fn rows(matrix: &QrMatrix) -> Vec<String> {
    (0..matrix.size())
        .map(|y| {
            (0..matrix.size())
                .map(|x| if matrix.is_dark(x, y) { '#' } else { '.' })
                .collect()
        })
        .collect()
}

fn expected(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|row| (*row).to_owned()).collect()
}

fn codewords_for(data: &[u8], version: usize) -> Vec<u8> {
    let (found, spec): (usize, VersionSpec) = pick_version(data.len()).expect("fits");
    assert_eq!(found, version);
    build_codewords(data, found, spec)
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).expect("hex byte"))
        .collect()
}

#[test]
fn encodes_version_1_hello_bit_for_bit() {
    let matrix = QrMatrix::encode(b"hello").expect("fits version 1");
    assert_eq!(matrix.size(), 21);
    assert_eq!(rows(&matrix), expected(V1_HELLO_ROWS));
}

#[test]
fn encodes_version_8_pairing_uri_bit_for_bit() {
    let matrix = QrMatrix::encode(URI.as_bytes()).expect("fits version 8");
    assert_eq!(matrix.size(), 49);
    assert_eq!(rows(&matrix), expected(V8_URI_ROWS));
}

#[test]
fn keeps_the_first_mask_when_two_masks_tie() {
    let matrix = QrMatrix::encode(b",").expect("fits version 1");
    assert_eq!(matrix.size(), 21);
    assert_eq!(rows(&matrix), expected(TIE_COMMA_ROWS));
}

#[test]
fn encodes_version_14_with_remainder_bits() {
    let payload = [b'c'; V14_PAYLOAD_LEN];
    let matrix = QrMatrix::encode(&payload).expect("fits version 14");
    assert_eq!(matrix.size(), 73);
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for y in 0..matrix.size() {
        for x in 0..matrix.size() {
            hash ^= u64::from(matrix.is_dark(x, y));
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    assert_eq!(hash, V14_HASH);
}

#[test]
fn builds_codewords_for_single_and_multi_block_versions() {
    assert_eq!(codewords_for(b"", 1), bytes(EMPTY_CW));
    assert_eq!(codewords_for(b"hello", 1), bytes(V1_HELLO_CW));
    assert_eq!(codewords_for(&[b'a'; 106], 5), bytes(V5_CW));
    assert_eq!(codewords_for(&[b'd'; 134], 6), bytes(V6_CW));
    assert_eq!(codewords_for(URI.as_bytes(), 8), bytes(V8_URI_CW));
    assert_eq!(codewords_for(&[b'b'; 271], 10), bytes(V10_CW));
    assert_eq!(codewords_for(&[b'c'; V14_PAYLOAD_LEN], 14), bytes(V14_CW));
}

#[test]
fn build_codewords_multiplies_the_second_block_group() {
    let words = codewords_for(&[b'b'; 231], 10);
    assert_eq!(words.len(), 346);
}

#[test]
fn pick_version_uses_capacity_boundaries_and_count_width() {
    let capacities = [
        17usize, 32, 53, 78, 106, 134, 154, 192, 230, 271, 321, 367, 425, 458,
    ];
    for (index, capacity) in capacities.into_iter().enumerate() {
        let version = index + 1;
        assert_eq!(pick_version(capacity).map(|(v, _)| v), Some(version));
        let over = pick_version(capacity + 1).map(|(v, _)| v);
        if version < capacities.len() {
            assert_eq!(over, Some(version + 1));
        } else {
            assert_eq!(over, None);
        }
    }
    assert_eq!(pick_version(0).map(|(v, _)| v), Some(1));
    assert_eq!(pick_version(459), None);
}

#[test]
fn push_bits_emits_most_significant_bit_first() {
    let mut short = Vec::new();
    push_bits(&mut short, 0b1011, 4);
    assert_eq!(short, vec![true, false, true, true]);

    let mut long = Vec::new();
    push_bits(&mut long, 0x1A5, 9);
    assert_eq!(
        long,
        vec![true, true, false, true, false, false, true, false, true]
    );

    let mut empty_bits = Vec::new();
    push_bits(&mut empty_bits, 0xFF, 0);
    assert!(empty_bits.is_empty());
}

fn field_mul(a: u8, b: u8) -> u8 {
    let mut x = u16::from(a);
    let mut y = b;
    let mut out = 0u16;
    for _ in 0..8 {
        if y & 1 != 0 {
            out ^= x;
        }
        y >>= 1;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= 0x11D;
        }
    }
    u8::try_from(out).expect("field byte")
}

#[test]
fn gf_mul_matches_independent_field_arithmetic() {
    for a in 0..=u8::MAX {
        for b in 0..=u8::MAX {
            assert_eq!(gf_mul(a, b), field_mul(a, b), "{a:#04x} * {b:#04x}");
        }
    }
}

#[test]
fn rs_generator_matches_iso_polynomials() {
    for (degree, coefficients) in GENERATORS {
        assert_eq!(rs_generator(*degree), *coefficients, "degree {degree}");
    }
}

#[test]
fn rs_remainder_matches_known_error_correction_codewords() {
    let v1 = bytes(V1_HELLO_CW);
    let generator7 = rs_generator(7);
    assert_eq!(rs_remainder(&v1[..19], &generator7).as_slice(), &v1[19..]);
    let v5 = bytes(V5_CW);
    let generator26 = rs_generator(26);
    assert_eq!(
        rs_remainder(&v5[..108], &generator26).as_slice(),
        &v5[108..]
    );
}

fn grid_from(rows: &[&str]) -> Vec<bool> {
    rows.iter()
        .flat_map(|row| row.chars().map(|c| c == '#'))
        .collect()
}

#[test]
fn apply_mask_handles_all_patterns_and_skips_reserved_modules() {
    let base = grid_from(MASK_BASE_ROWS);
    let mut reserved = vec![false; MASK_SIDE * MASK_SIDE];
    for &(x, y) in MASK_RESERVED {
        reserved[y * MASK_SIDE + x] = true;
    }
    for (mask, rows) in MASK_EXPECTED.iter().enumerate() {
        let mut grid = base.clone();
        apply_mask(
            &mut grid,
            &reserved,
            MASK_SIDE,
            u8::try_from(mask).expect("mask index"),
        );
        let actual: Vec<String> = (0..MASK_SIDE)
            .map(|y| {
                (0..MASK_SIDE)
                    .map(|x| if grid[y * MASK_SIDE + x] { '#' } else { '.' })
                    .collect()
            })
            .collect();
        assert_eq!(actual, expected(rows), "mask {mask}");
    }
}

#[test]
fn write_format_writes_both_copies_of_the_iso_format_bits() {
    let side = 21;
    for (mask, &code) in FORMAT_CODES.iter().enumerate() {
        let mut grid = vec![false; side * side];
        write_format(&mut grid, side, u8::try_from(mask).expect("mask index"));
        let mut expected_grid = vec![false; side * side];
        let bit = |i: usize| ((code >> i) & 1) != 0;
        for i in 0..=5 {
            expected_grid[i * side + 8] = bit(i);
        }
        expected_grid[7 * side + 8] = bit(6);
        expected_grid[8 * side + 8] = bit(7);
        expected_grid[8 * side + 7] = bit(8);
        for i in 9..15 {
            expected_grid[8 * side + (14 - i)] = bit(i);
        }
        for i in 0..8 {
            expected_grid[8 * side + (side - 1 - i)] = bit(i);
        }
        for i in 8..15 {
            expected_grid[(side - 15 + i) * side + 8] = bit(i);
        }
        assert_eq!(grid, expected_grid, "mask {mask}");
    }
}

#[test]
fn penalty_scores_line_block_and_dark_balance() {
    let light = vec![false; 36];
    assert_eq!(penalty(&light, 6), 223);
    let dark = vec![true; 36];
    assert_eq!(penalty(&dark, 6), 223);
}

#[test]
fn penalty_reads_columns_and_bottom_right_neighbours() {
    let grid = grid_from(&["##....", "#.....", "..#...", "....#.", "......", "......"]);
    assert_eq!(penalty(&grid, 6), 134);
}

#[test]
fn line_penalty_scores_runs_and_finder_like_sequences() {
    assert_eq!(line_penalty(std::iter::empty()), 0);
    for (len, score) in [(4usize, 0), (5, 3), (6, 4), (7, 5)] {
        assert_eq!(line_penalty(std::iter::repeat_n(true, len)), score);
        assert_eq!(line_penalty(std::iter::repeat_n(false, len)), score);
    }
    let two_runs = [
        true, true, true, true, true, false, false, false, false, false,
    ];
    assert_eq!(line_penalty(two_runs.into_iter()), 6);

    let pattern = [
        true, false, true, true, true, false, true, false, false, false, false,
    ];
    assert_eq!(line_penalty(pattern.into_iter()), 40);
    let reverse = [
        false, false, false, false, true, false, true, true, true, false, true,
    ];
    assert_eq!(line_penalty(reverse.into_iter()), 40);
    let delayed = [
        false, false, true, false, true, true, true, false, true, false, false, false, false,
    ];
    assert_eq!(line_penalty(delayed.into_iter()), 40);
    let short_suffix = [false, true, false, true, true, true, false, true];
    assert_eq!(line_penalty(short_suffix.into_iter()), 0);
    let alternating = [
        false, true, false, true, false, true, false, true, false, true, false, true,
    ];
    assert_eq!(line_penalty(alternating.into_iter()), 0);
}

#[test]
fn as_f32_saturates_large_values() {
    assert_eq!(as_f32(0), 0.0);
    assert_eq!(as_f32(7), 7.0);
    assert_eq!(as_f32(usize::MAX), f32::from(u16::MAX));
}

const V1_HELLO_ROWS: &[&str] = &[
    "#######..#.##.#######",
    "#.....#.##.#..#.....#",
    "#.###.#.##..#.#.###.#",
    "#.###.#..#.#..#.###.#",
    "#.###.#.#...#.#.###.#",
    "#.....#.#..##.#.....#",
    "#######.#.#.#.#######",
    "........#####........",
    "##.#..##.##...###.##.",
    ".#####.###....#....##",
    "..##.####.#.##...##.#",
    "...#.#..#..#.....#.##",
    "....#.##.##.#.#.#....",
    "........####...##.#.#",
    "#######.###..#.#.###.",
    "#.....#..#####.##....",
    "#.###.#..#.#..###...#",
    "#.###.#.#.##...#.####",
    "#.###.#..##.#...#.#.#",
    "#.....#.###..##......",
    "#######.#.###..#.#.#.",
];

const V8_URI_ROWS: &[&str] = &[
    "#######..#.#.###.#.#.......#######..#...#.#######",
    "#.....#.#.##.##.#.###.#..##.......#.#####.#.....#",
    "#.###.#..#....#...##.###.#..#..###.#...##.#.###.#",
    "#.###.#.##.#.##...####..##....##..####.#..#.###.#",
    "#.###.#...###..#.....########.#.#....#....#.###.#",
    "#.....#.#.#...#.....###...#..#.####.#.#...#.....#",
    "#######.#.#.#.#.#.#.#.#.#.#.#.#.#.#.#.#.#.#######",
    ".........####..#.####.#...#.###.##.#.#...........",
    "#####.#####.....#.#.#.######..##....##..##.#.#.#.",
    ".#......#...####...#.#...#...##.##.....#.#####.#.",
    "#.#####...#....###.###...###......######........#",
    ".#...#.##....#.........#..#.###.#..#.#...#.##..#.",
    "..#..####..#...#..#.#.###..#.#.#...##.####...##.#",
    ".##..#...#..##..##.........#.###...#.#...##.#....",
    "##.##.##.#..#.#####...#.#.#......####.###....#.##",
    ".#####.####..#..#....#.#....###.##...#...##.##.#.",
    "#..####...#..#..#####.#.#..#.###.####.#.#.##..###",
    ".#.#.#..##.##.##.#.....#...#####.#.##..#.##.#.##.",
    "####.###..#.###...####..###.#.....#####.#....##.#",
    "##.#..........#..##.#..#.##.#.#.####.###...###...",
    "#.#..##...#.###...#####.#.##.#.#.#..##..#.##..#.#",
    "#..#.#.###.....#.#.....##..##.#.#..###.#..##.....",
    "###.######.#.....##.#.######.#.#.####.#.#####..##",
    "..#.#...#.#..#.#..#####...#####.##...#..#...##.##",
    ".####.#.#.####..#.#.###.#.##...#..#####.#.#.#.#.#",
    "#####...#####.##.#.#.##...###.##.#..#...#...####.",
    "....######.....#....#.######....#.#####.#######.#",
    "#...##.#.#.###......#.##.##.########..#..#..##.##",
    "##.##.#.....#..#..#.#..#.#.#...#..####.#.##.###.#",
    "#..#...##....#..##...##.#.#...##.....#...###.....",
    "########.####..###.##.#.##...#.#.##..#######.####",
    "#..#....###.#.#.####.#....#.#####.....###....#.#.",
    ".#######.###.#..#.###.#....#.....#.##..###..#.#..",
    ".....#..##....##.#.#.#.##....##..#.#...#.###..##.",
    "#..####...##.##.#...#...#..##...#.#.########..#.#",
    "#.#..#.######.##..##.#....########...#.......#..#",
    "#.########.#####..###..#.##..##..####.#####.###.#",
    "##..#...##..#..#.#...##.##...##......#.#...#.....",
    ".#...####.###..##.#.#.####.....#.####.###.##..###",
    ".###...#.#..###...#.....#.#.#####.....#..#..##..#",
    "###...###.#..#..#.###.######.##....###.######.###",
    "........#.###.##.#.#.##...#...####...#..#...#.##.",
    "#######.#..##..########.#.##.#.#..#.#.#.#.#.#.#.#",
    "#.....#....###.#.#.#.##...####..##.#....#...#....",
    "#.###.#.#...#...#.#########..###.##.#.#######.###",
    "#.###.#.####.#.#.#....#..###.##.#..###..#...####.",
    "#.###.#.#.#..#.##.##..###.#.#.....#.####.#.#.#...",
    "#.....#.####.....##...##....##.##......#.##..#..#",
    "#######.###..#..#.###...####.##..#####.#......###",
];

const TIE_COMMA_ROWS: &[&str] = &[
    "#######..#.##.#######",
    "#.....#..###..#.....#",
    "#.###.#.##.##.#.###.#",
    "#.###.#..#.#..#.###.#",
    "#.###.#...#.#.#.###.#",
    "#.....#.....#.#.....#",
    "#######.#.#.#.#######",
    "........##.##........",
    "###.########.##...#..",
    "..#....###....#...##.",
    ".#....#..##.#...#...#",
    "..##......#...#...##.",
    "..###.#.##..#.#.#.##.",
    "........####.#.#.#.##",
    "#######.#..#.###.##.#",
    "#.....#.#.####.###...",
    "#.###.#.##.#.###.##.#",
    "#.###.#..##...#...##.",
    "#.###.#.#.#.#...#...#",
    "#.....#.#.#...#...##.",
    "#######.#...#.#.#.###",
];

const V1_HELLO_CW: &str = "40568656c6c6f0ec11ec11ec11ec11ec11ec112519d0d2685939";
const EMPTY_CW: &str = "4000ec11ec11ec11ec11ec11ec11ec11ec11ecf9aa03cb06e3d2";
const V5_CW: &str = "46a6161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616102900a4efb405b14ca5448df2876172772a76432d9657801173a4";
const V6_CW: &str = "48466646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464646464640ddfb70ac4816fc0d8fadd8a99e596a484247636a216e6d872c66b13b607ce0bf303cd439";
const V8_URI_CW: &str = "4b634603b613162376331643e353a263f273f7830696161697262336f6468356d663b60373131523f333664356536663d67397836696271613266636a746535677632703361356238633b6432653276326734383579666161626e73683467656336263665653d6d3c6135693532223e343136763578203e36602d6e336138683d33327a3a78307734663b66236c3f71377236772a6e3b30236e3770292e3671343a3d38303731363236033ec431153ec631173ec831196ec161126ec361146ec56117b1865b88683a267bcc3e9d42cdc3e05a8e0cf56eb7bc99c70634f23a9fa2b4ceed9c910a5f3104f9b37b3a09e488d02";
const V10_CW: &str = "4026262610262626f626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262620f26995cd5c4c85a5b8f9f66388c37942218d257c059be6236c15f45cec7ac30bdfc9f9e3441646b40bdfd972e6fe6f9e2d5f69a02f042d8a8f94a161eeb4f463f80f1bf757ec4e05";
const V14_CW: &str = "403636361c363636a636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636302f1b1b11080101a191eeeec95e191917736b6b9041dbdbe6f6d0d06a56404036d57b7b95a81212cd4e25259a5550504da7c1c128805858636bb1b11ed92929c5613b3be0a9c0c0635b2c2c757a2222e29106062404f8f88eb538386b1df8f855ac54544c29b5b5cdad86864e8b76766cda64642ade585854";

const GENERATORS: &[(usize, &[u8])] = &[
    (7, &[127, 122, 154, 164, 11, 68, 117]),
    (10, &[216, 194, 159, 111, 199, 94, 95, 113, 157, 193]),
    (
        13,
        &[137, 73, 227, 17, 177, 17, 52, 13, 46, 43, 83, 132, 120],
    ),
    (
        15,
        &[
            29, 196, 111, 163, 112, 74, 10, 105, 105, 139, 132, 151, 32, 134, 26,
        ],
    ),
    (
        16,
        &[
            59, 13, 104, 189, 68, 209, 30, 8, 163, 65, 41, 229, 98, 50, 36, 59,
        ],
    ),
    (
        17,
        &[
            119, 66, 83, 120, 119, 22, 197, 83, 249, 41, 143, 134, 85, 53, 125, 99, 79,
        ],
    ),
    (
        18,
        &[
            239, 251, 183, 113, 149, 175, 199, 215, 240, 220, 73, 82, 173, 75, 32, 67, 217, 146,
        ],
    ),
    (
        20,
        &[
            152, 185, 240, 5, 111, 99, 6, 220, 112, 150, 69, 36, 187, 22, 228, 198, 121, 121, 165,
            174,
        ],
    ),
    (
        22,
        &[
            89, 179, 131, 176, 182, 244, 19, 189, 69, 40, 28, 137, 29, 123, 67, 253, 86, 218, 230,
            26, 145, 245,
        ],
    ),
    (
        24,
        &[
            122, 118, 169, 70, 178, 237, 216, 102, 115, 150, 229, 73, 130, 72, 61, 43, 206, 1, 237,
            247, 127, 217, 144, 117,
        ],
    ),
    (
        26,
        &[
            246, 51, 183, 4, 136, 98, 199, 152, 77, 56, 206, 24, 145, 40, 209, 117, 233, 42, 135,
            68, 70, 144, 146, 77, 43, 94,
        ],
    ),
    (
        28,
        &[
            252, 9, 28, 13, 18, 251, 208, 150, 103, 174, 100, 41, 167, 12, 247, 56, 117, 119, 233,
            127, 181, 100, 121, 147, 176, 74, 58, 197,
        ],
    ),
    (
        30,
        &[
            212, 246, 77, 73, 195, 192, 75, 98, 5, 70, 103, 177, 22, 217, 138, 51, 181, 246, 72,
            25, 18, 46, 228, 74, 216, 195, 11, 106, 130, 150,
        ],
    ),
];

const V14_HASH: u64 = 0x5199_3205_60a6_9a47;
const V14_PAYLOAD_LEN: usize = 458;
const FORMAT_CODES: &[u32] = &[
    0x77c4, 0x72f3, 0x7daa, 0x789d, 0x662f, 0x6318, 0x6c41, 0x6976,
];
const MASK_SIDE: usize = 8;
const MASK_RESERVED: &[(usize, usize)] = &[(0, 7), (5, 2), (7, 7)];
const MASK_BASE_ROWS: &[&str] = &[
    "###...##", "........", "..###...", ".#..#..#", "#.#.#.#.", "#..#..#.", "###...##", "........",
];
const MASK_EXPECTED: &[&[&str]] = &[
    &[
        ".#..#..#", ".#.#.#.#", "#..#..#.", "...###..", "........", "##...###", ".#..#..#",
        ".#.#.#..",
    ],
    &[
        "...###..", "........", "##....##", ".#..#..#", ".#.#.#.#", "#..#..#.", "...###..",
        "........",
    ],
    &[
        ".###...#", "#..#..#.", "#.#.#.#.", "##.##.##", "..###...", "........", ".###...#",
        "...#..#.",
    ],
    &[
        ".###...#", "..#..#..", ".###...#", "##.##.##", "#...###.", "##.##.##", ".###...#",
        "..#..#..",
    ],
    &[
        "........", "###...##", "..#.....", ".#.#.#.#", ".#..#..#", ".###...#", "########",
        "...###..",
    ],
    &[
        "...###..", "#.....#.", "#.#.#.#.", "###...##", "..###...", "...#....", "...###..",
        "......#.",
    ],
    &[
        "...###..", "###...##", "###...##", "###...##", "...###..", "...###..", "...###..",
        ".##...#.",
    ],
    &[
        ".#..#..#", "...###..", "#.##..#.", "...###..", ".#..#..#", "###...##", ".#..#..#",
        "...###..",
    ],
];
