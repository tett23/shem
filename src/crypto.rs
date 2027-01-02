//! The ciphers and the hashes of the PDF standard security handler
//! (docs/adr/0063): MD5 (RFC 1321), RC4, AES-128 and AES-256 (FIPS 197)
//! with the CBC mode, and SHA-256, SHA-384 and SHA-512 (FIPS 180-4). They
//! use integer arithmetic only.

use crate::error::Result;

/// The message of a Merkle–Damgård hash, padded with `0x80`, zeros and
/// the length in bits (`length` bytes, big or little endian), to a
/// multiple of `block` bytes.
fn padded(data: &[u8], block: usize, length: usize, big_endian: bool) -> Vec<u8> {
    let bits = (data.len() as u128).wrapping_mul(8);
    let total = (data.len() + 1 + length).div_ceil(block) * block;
    let mut message = Vec::with_capacity(total);
    message.extend_from_slice(data);
    message.push(0x80);
    message.resize(total - length, 0);
    if big_endian {
        message.extend_from_slice(&bits.to_be_bytes()[16 - length..]);
    } else {
        message.extend_from_slice(&bits.to_le_bytes()[..length]);
    }
    message
}

// --- MD5 (RFC 1321)

const MD5_SHIFTS: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

/// The integer part of `2^32 * |sin(i + 1)|` (RFC 1321 3.4).
const MD5_SINES: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

fn md5_block(state: [u32; 4], block: &[u8; 64]) -> [u32; 4] {
    let words: [u32; 16] = std::array::from_fn(|i| {
        u32::from_le_bytes([
            block[4 * i],
            block[4 * i + 1],
            block[4 * i + 2],
            block[4 * i + 3],
        ])
    });
    let [a, b, c, d] = (0..64).fold(state, |[a, b, c, d], i| {
        let (f, g) = match i / 16 {
            0 => ((b & c) | (!b & d), i),
            1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
            2 => (b ^ c ^ d, (3 * i + 5) % 16),
            _ => (c ^ (b | !d), (7 * i) % 16),
        };
        let rotated = a
            .wrapping_add(f)
            .wrapping_add(MD5_SINES[i])
            .wrapping_add(words[g])
            .rotate_left(MD5_SHIFTS[i]);
        [d, b.wrapping_add(rotated), b, c]
    });
    [
        state[0].wrapping_add(a),
        state[1].wrapping_add(b),
        state[2].wrapping_add(c),
        state[3].wrapping_add(d),
    ]
}

/// The MD5 digest of `data` (RFC 1321).
pub(crate) fn md5(data: &[u8]) -> [u8; 16] {
    let state = padded(data, 64, 8, false)
        .as_chunks::<64>()
        .0
        .iter()
        .fold([0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476], md5_block);
    let mut digest = [0; 16];
    digest
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(state)
        .for_each(|(out, word)| out.copy_from_slice(&word.to_le_bytes()));
    digest
}

// --- RC4

/// `data` encrypted, or decrypted, with RC4 under `key` (1 to 256 bytes).
pub(crate) fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
    if !key.is_empty() {
        (0..256).fold(0u8, |j, i| {
            let j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
            s.swap(i, usize::from(j));
            j
        });
    }
    let (mut i, mut j) = (0u8, 0u8);
    data.iter()
        .map(|&byte| {
            i = i.wrapping_add(1);
            j = j.wrapping_add(s[usize::from(i)]);
            s.swap(usize::from(i), usize::from(j));
            byte ^ s[usize::from(s[usize::from(i)].wrapping_add(s[usize::from(j)]))]
        })
        .collect()
}

// --- SHA-2 (FIPS 180-4)

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256_block(h: [u32; 8], block: &[u8; 64]) -> [u32; 8] {
    let mut w = [0u32; 64];
    block
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .for_each(|(i, b)| w[i] = u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    (16..64).for_each(|i| {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    });
    let v = (0..64).fold(h, |[a, b, c, d, e, f, g, hh], i| {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        [
            t1.wrapping_add(s0.wrapping_add(maj)),
            a,
            b,
            c,
            d.wrapping_add(t1),
            e,
            f,
            g,
        ]
    });
    std::array::from_fn(|i| h[i].wrapping_add(v[i]))
}

/// The SHA-256 digest of `data`.
pub(crate) fn sha256(data: &[u8]) -> [u8; 32] {
    let (blocks, rest) = data.as_chunks::<64>();
    sha256_end(
        blocks.iter().fold(SHA256_START, sha256_block),
        rest,
        data.len(),
    )
}

/// The SHA-256 digest of `data`, with a check of [`crate::stop`] every MiB.
pub(crate) fn sha256_or_stop(data: &[u8]) -> Result<[u8; 32]> {
    let (blocks, rest) = data.as_chunks::<64>();
    let state = blocks
        .chunks(1 << 14)
        .try_fold(SHA256_START, |state, part| {
            crate::stop::check()?;
            Ok(part.iter().fold(state, sha256_block))
        })?;
    Ok(sha256_end(state, rest, data.len()))
}

const SHA256_START: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// The digest after the whole blocks of a message of `len` bytes, whose
/// bytes after them are `rest`.
fn sha256_end(state: [u32; 8], rest: &[u8], len: usize) -> [u8; 32] {
    let mut end = Vec::with_capacity(128);
    end.extend_from_slice(rest);
    end.push(0x80);
    end.resize((rest.len() + 9).div_ceil(64) * 64 - 8, 0);
    end.extend_from_slice(&(len as u64).wrapping_mul(8).to_be_bytes());
    let state = end.as_chunks::<64>().0.iter().fold(state, sha256_block);
    let mut digest = [0; 32];
    digest
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(state)
        .for_each(|(out, word)| out.copy_from_slice(&word.to_be_bytes()));
    digest
}

const SHA512_K: [u64; 80] = [
    0x428a2f98d728ae22,
    0x7137449123ef65cd,
    0xb5c0fbcfec4d3b2f,
    0xe9b5dba58189dbbc,
    0x3956c25bf348b538,
    0x59f111f1b605d019,
    0x923f82a4af194f9b,
    0xab1c5ed5da6d8118,
    0xd807aa98a3030242,
    0x12835b0145706fbe,
    0x243185be4ee4b28c,
    0x550c7dc3d5ffb4e2,
    0x72be5d74f27b896f,
    0x80deb1fe3b1696b1,
    0x9bdc06a725c71235,
    0xc19bf174cf692694,
    0xe49b69c19ef14ad2,
    0xefbe4786384f25e3,
    0x0fc19dc68b8cd5b5,
    0x240ca1cc77ac9c65,
    0x2de92c6f592b0275,
    0x4a7484aa6ea6e483,
    0x5cb0a9dcbd41fbd4,
    0x76f988da831153b5,
    0x983e5152ee66dfab,
    0xa831c66d2db43210,
    0xb00327c898fb213f,
    0xbf597fc7beef0ee4,
    0xc6e00bf33da88fc2,
    0xd5a79147930aa725,
    0x06ca6351e003826f,
    0x142929670a0e6e70,
    0x27b70a8546d22ffc,
    0x2e1b21385c26c926,
    0x4d2c6dfc5ac42aed,
    0x53380d139d95b3df,
    0x650a73548baf63de,
    0x766a0abb3c77b2a8,
    0x81c2c92e47edaee6,
    0x92722c851482353b,
    0xa2bfe8a14cf10364,
    0xa81a664bbc423001,
    0xc24b8b70d0f89791,
    0xc76c51a30654be30,
    0xd192e819d6ef5218,
    0xd69906245565a910,
    0xf40e35855771202a,
    0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8,
    0x1e376c085141ab53,
    0x2748774cdf8eeb99,
    0x34b0bcb5e19b48a8,
    0x391c0cb3c5c95a63,
    0x4ed8aa4ae3418acb,
    0x5b9cca4f7763e373,
    0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc,
    0x78a5636f43172f60,
    0x84c87814a1f0ab72,
    0x8cc702081a6439ec,
    0x90befffa23631e28,
    0xa4506cebde82bde9,
    0xbef9a3f7b2c67915,
    0xc67178f2e372532b,
    0xca273eceea26619c,
    0xd186b8c721c0c207,
    0xeada7dd6cde0eb1e,
    0xf57d4f7fee6ed178,
    0x06f067aa72176fba,
    0x0a637dc5a2c898a6,
    0x113f9804bef90dae,
    0x1b710b35131c471b,
    0x28db77f523047d84,
    0x32caab7b40c72493,
    0x3c9ebe0a15c9bebc,
    0x431d67c49c100d4c,
    0x4cc5d4becb3e42b6,
    0x597f299cfc657e2a,
    0x5fcb6fab3ad6faec,
    0x6c44198c4a475817,
];

fn sha512_block(h: [u64; 8], block: &[u8; 128]) -> [u64; 8] {
    let mut w = [0u64; 80];
    block
        .as_chunks::<8>()
        .0
        .iter()
        .enumerate()
        .for_each(|(i, b)| {
            w[i] = u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
        });
    (16..80).for_each(|i| {
        let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
        let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    });
    let v = (0..80).fold(h, |[a, b, c, d, e, f, g, hh], i| {
        let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA512_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        [
            t1.wrapping_add(s0.wrapping_add(maj)),
            a,
            b,
            c,
            d.wrapping_add(t1),
            e,
            f,
            g,
        ]
    });
    std::array::from_fn(|i| h[i].wrapping_add(v[i]))
}

fn sha512_state(data: &[u8], initial: [u64; 8]) -> [u64; 8] {
    padded(data, 128, 16, true)
        .as_chunks::<128>()
        .0
        .iter()
        .fold(initial, sha512_block)
}

fn be_bytes<const N: usize>(state: &[u64]) -> [u8; N] {
    let mut digest = [0; N];
    digest
        .as_chunks_mut::<8>()
        .0
        .iter_mut()
        .zip(state)
        .for_each(|(out, word)| out.copy_from_slice(&word.to_be_bytes()));
    digest
}

/// The SHA-384 digest of `data`.
pub(crate) fn sha384(data: &[u8]) -> [u8; 48] {
    let state = sha512_state(
        data,
        [
            0xcbbb9d5dc1059ed8,
            0x629a292a367cd507,
            0x9159015a3070dd17,
            0x152fecd8f70e5939,
            0x67332667ffc00b31,
            0x8eb44a8768581511,
            0xdb0c2e0d64f98fa7,
            0x47b5481dbefa4fa4,
        ],
    );
    be_bytes(&state[..6])
}

/// The SHA-512 digest of `data`.
pub(crate) fn sha512(data: &[u8]) -> [u8; 64] {
    let state = sha512_state(
        data,
        [
            0x6a09e667f3bcc908,
            0xbb67ae8584caa73b,
            0x3c6ef372fe94f82b,
            0xa54ff53a5f1d36f1,
            0x510e527fade682d1,
            0x9b05688c2b3e6c1f,
            0x1f83d9abfb41bd6b,
            0x5be0cd19137e2179,
        ],
    );
    be_bytes(&state)
}

// --- AES (FIPS 197)

const SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

const INV_SBOX: [u8; 256] = {
    let mut inverse = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        inverse[SBOX[i] as usize] = i as u8;
        i += 1;
    }
    inverse
};

/// The product of `a` and `b` in GF(2^8) modulo x^8 + x^4 + x^3 + x + 1.
fn gf_mul(a: u8, b: u8) -> u8 {
    (0..8)
        .fold((0u8, a, b), |(product, a, b), _| {
            let product = if b & 1 != 0 { product ^ a } else { product };
            let a = (a << 1) ^ if a & 0x80 != 0 { 0x1b } else { 0 };
            (product, a, b >> 1)
        })
        .0
}

/// The products by the coefficients of MixColumns and its inverse.
const fn product_table(factor: u8) -> [u8; 256] {
    let mut table = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let (mut product, mut a, mut b) = (0u8, i as u8, factor);
        while b != 0 {
            if b & 1 != 0 {
                product ^= a;
            }
            a = (a << 1) ^ if a & 0x80 != 0 { 0x1b } else { 0 };
            b >>= 1;
        }
        table[i] = product;
        i += 1;
    }
    table
}

const MUL: [[u8; 256]; 6] = [
    product_table(2),
    product_table(3),
    product_table(9),
    product_table(11),
    product_table(13),
    product_table(14),
];

fn mul(factor: u8, b: u8) -> u8 {
    let table = match factor {
        1 => return b,
        2 => &MUL[0],
        3 => &MUL[1],
        9 => &MUL[2],
        11 => &MUL[3],
        13 => &MUL[4],
        _ => &MUL[5],
    };
    table[usize::from(b)]
}

/// The expanded key of AES-128 or AES-256: the round keys in order.
pub(crate) struct Aes {
    round_keys: Vec<[u8; 16]>,
}

impl Aes {
    /// The cipher under a key of 16 or 32 bytes; `None` for other lengths.
    pub(crate) fn new(key: &[u8]) -> Option<Aes> {
        let nk = match key.len() {
            16 => 4,
            32 => 8,
            _ => return None,
        };
        let rounds = nk + 6;
        let mut words: Vec<[u8; 4]> = key
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| [w[0], w[1], w[2], w[3]])
            .collect();
        (nk..4 * (rounds + 1)).fold(1u8, |rcon, i| {
            let previous = words[i - 1];
            let (temp, rcon) = if i % nk == 0 {
                let [a, b, c, d] = previous.map(|b| SBOX[usize::from(b)]);
                ([b ^ rcon, c, d, a], gf_mul(rcon, 2))
            } else if nk > 6 && i % nk == 4 {
                (previous.map(|b| SBOX[usize::from(b)]), rcon)
            } else {
                (previous, rcon)
            };
            let back = words[i - nk];
            words.push(std::array::from_fn(|k| back[k] ^ temp[k]));
            rcon
        });
        let round_keys = words
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| std::array::from_fn(|k| w[k / 4][k % 4]))
            .collect();
        Some(Aes { round_keys })
    }

    fn add(state: [u8; 16], key: &[u8; 16]) -> [u8; 16] {
        std::array::from_fn(|i| state[i] ^ key[i])
    }

    /// The state is in column order: byte `4c + r` is row `r` of column
    /// `c`. Row `r` turns left by `r` to encrypt, right to decrypt.
    fn shift_rows(s: [u8; 16], inverse: bool) -> [u8; 16] {
        std::array::from_fn(|i| {
            let (column, row) = (i / 4, i % 4);
            let from = if inverse {
                (column + 4 - row) % 4
            } else {
                (column + row) % 4
            };
            s[4 * from + row]
        })
    }

    /// Each column times the circulant matrix whose first row is `m`.
    fn mix_columns(s: [u8; 16], m: [u8; 4]) -> [u8; 16] {
        std::array::from_fn(|i| {
            let (column, row) = (i / 4, i % 4);
            (0..4).fold(0, |acc, k| {
                acc ^ mul(m[(4 + k - row) % 4], s[4 * column + k])
            })
        })
    }

    pub(crate) fn encrypt_block(&self, block: [u8; 16]) -> [u8; 16] {
        let last = self.round_keys.len() - 1;
        let state = Self::add(block, &self.round_keys[0]);
        let state = (1..last).fold(state, |state, round| {
            let state = Self::shift_rows(state.map(|b| SBOX[usize::from(b)]), false);
            Self::add(
                Self::mix_columns(state, [2, 3, 1, 1]),
                &self.round_keys[round],
            )
        });
        let state = Self::shift_rows(state.map(|b| SBOX[usize::from(b)]), false);
        Self::add(state, &self.round_keys[last])
    }

    pub(crate) fn decrypt_block(&self, block: [u8; 16]) -> [u8; 16] {
        let last = self.round_keys.len() - 1;
        let state = Self::add(block, &self.round_keys[last]);
        let state = (1..last).rev().fold(state, |state, round| {
            let state = Self::shift_rows(state, true).map(|b| INV_SBOX[usize::from(b)]);
            let state = Self::add(state, &self.round_keys[round]);
            Self::mix_columns(state, [14, 11, 13, 9])
        });
        let state = Self::shift_rows(state, true).map(|b| INV_SBOX[usize::from(b)]);
        Self::add(state, &self.round_keys[0])
    }

    /// `data` encrypted in the CBC mode without padding; a last partial
    /// block is left out.
    pub(crate) fn cbc_encrypt(&self, iv: [u8; 16], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len());
        data.as_chunks::<16>().0.iter().fold(iv, |previous, block| {
            let cipher = self.encrypt_block(std::array::from_fn(|i| block[i] ^ previous[i]));
            out.extend_from_slice(&cipher);
            cipher
        });
        out
    }

    /// `data` decrypted in the CBC mode, with the padding left in place; a
    /// last partial block is left out.
    pub(crate) fn cbc_decrypt(&self, iv: [u8; 16], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len());
        data.as_chunks::<16>().0.iter().fold(iv, |previous, block| {
            let cipher: [u8; 16] = std::array::from_fn(|i| block[i]);
            let plain = self.decrypt_block(cipher);
            out.extend(plain.iter().zip(previous).map(|(p, v)| p ^ v));
            cipher
        });
        out
    }
}

#[cfg(test)]
mod tests;
