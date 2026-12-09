//! Encrypted PDFs for the tests of docs/adr/0063 (A1). The standard
//! security handler of ISO 32000-2 7.6 is written here again, with its
//! own MD5, RC4, AES and SHA-2, apart from the ones of the crate, so that
//! a mistake in the crate is not repeated on both sides.

#![allow(dead_code, clippy::needless_range_loop, clippy::type_complexity)]

// --- MD5 (RFC 1321), with the table computed from the sine as in 3.4

fn md5(message: &[u8]) -> [u8; 16] {
    let t: Vec<u32> = (1..=64)
        .map(|i: i32| ((f64::from(i).sin().abs()) * 4294967296.0) as u32)
        .collect();
    let s: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    let mut data = message.to_vec();
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&((message.len() as u64) * 8).to_le_bytes());
    let mut h: [u32; 4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
    for block in data.chunks(64) {
        let x: Vec<u32> = block
            .chunks(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        let (mut a, mut b, mut c, mut d) = (h[0], h[1], h[2], h[3]);
        for i in 0..64 {
            let round = i / 16;
            let (f, k) = match round {
                0 => ((b & c) | (!b & d), i),
                1 => ((b & d) | (c & !d), (1 + 5 * i) % 16),
                2 => (b ^ c ^ d, (5 + 3 * i) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let sum = a.wrapping_add(f).wrapping_add(x[k]).wrapping_add(t[i]);
            let next = b.wrapping_add(sum.rotate_left(s[round][i % 4]));
            a = d;
            d = c;
            c = b;
            b = next;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for i in 0..4 {
        out[4 * i..4 * i + 4].copy_from_slice(&h[i].to_le_bytes());
    }
    out
}

// --- RC4

fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut s = [0u8; 256];
    for i in 0..256 {
        s[i] = i as u8;
    }
    let mut j: usize = 0;
    for i in 0..256 {
        j = (j + s[i] as usize + key[i % key.len()] as usize) % 256;
        s.swap(i, j);
    }
    let (mut i, mut j) = (0usize, 0usize);
    let mut out = Vec::new();
    for &byte in data {
        i = (i + 1) % 256;
        j = (j + s[i] as usize) % 256;
        s.swap(i, j);
        out.push(byte ^ s[(s[i] as usize + s[j] as usize) % 256]);
    }
    out
}

// --- SHA-2 (FIPS 180-4)

const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256(message: &[u8]) -> Vec<u8> {
    let mut data = message.to_vec();
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&((message.len() as u64) * 8).to_be_bytes());
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    for block in data.chunks(64) {
        let mut w = [0u32; 64];
        for t in 0..64 {
            w[t] = if t < 16 {
                u32::from_be_bytes([
                    block[4 * t],
                    block[4 * t + 1],
                    block[4 * t + 2],
                    block[4 * t + 3],
                ])
            } else {
                let s0 = w[t - 15].rotate_right(7) ^ w[t - 15].rotate_right(18) ^ (w[t - 15] >> 3);
                let s1 = w[t - 2].rotate_right(17) ^ w[t - 2].rotate_right(19) ^ (w[t - 2] >> 10);
                s1.wrapping_add(w[t - 7])
                    .wrapping_add(s0)
                    .wrapping_add(w[t - 16])
            };
        }
        let mut v = h;
        for t in 0..64 {
            let t1 = v[7]
                .wrapping_add(v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25))
                .wrapping_add((v[4] & v[5]) ^ (!v[4] & v[6]))
                .wrapping_add(K256[t])
                .wrapping_add(w[t]);
            let t2 = (v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22))
                .wrapping_add((v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]));
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    h.iter().flat_map(|w| w.to_be_bytes()).collect()
}

const K512: [u64; 80] = [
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

/// SHA-512, or SHA-384 with `short`.
fn sha512_family(message: &[u8], short: bool) -> Vec<u8> {
    let mut data = message.to_vec();
    data.push(0x80);
    while data.len() % 128 != 112 {
        data.push(0);
    }
    data.extend_from_slice(&((message.len() as u128) * 8).to_be_bytes());
    let mut h: [u64; 8] = if short {
        [
            0xcbbb9d5dc1059ed8,
            0x629a292a367cd507,
            0x9159015a3070dd17,
            0x152fecd8f70e5939,
            0x67332667ffc00b31,
            0x8eb44a8768581511,
            0xdb0c2e0d64f98fa7,
            0x47b5481dbefa4fa4,
        ]
    } else {
        [
            0x6a09e667f3bcc908,
            0xbb67ae8584caa73b,
            0x3c6ef372fe94f82b,
            0xa54ff53a5f1d36f1,
            0x510e527fade682d1,
            0x9b05688c2b3e6c1f,
            0x1f83d9abfb41bd6b,
            0x5be0cd19137e2179,
        ]
    };
    for block in data.chunks(128) {
        let mut w = [0u64; 80];
        for t in 0..80 {
            w[t] = if t < 16 {
                let mut b = [0u8; 8];
                b.copy_from_slice(&block[8 * t..8 * t + 8]);
                u64::from_be_bytes(b)
            } else {
                let s0 = w[t - 15].rotate_right(1) ^ w[t - 15].rotate_right(8) ^ (w[t - 15] >> 7);
                let s1 = w[t - 2].rotate_right(19) ^ w[t - 2].rotate_right(61) ^ (w[t - 2] >> 6);
                s1.wrapping_add(w[t - 7])
                    .wrapping_add(s0)
                    .wrapping_add(w[t - 16])
            };
        }
        let mut v = h;
        for t in 0..80 {
            let t1 = v[7]
                .wrapping_add(v[4].rotate_right(14) ^ v[4].rotate_right(18) ^ v[4].rotate_right(41))
                .wrapping_add((v[4] & v[5]) ^ (!v[4] & v[6]))
                .wrapping_add(K512[t])
                .wrapping_add(w[t]);
            let t2 = (v[0].rotate_right(28) ^ v[0].rotate_right(34) ^ v[0].rotate_right(39))
                .wrapping_add((v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]));
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    let words = if short { 6 } else { 8 };
    h[..words].iter().flat_map(|w| w.to_be_bytes()).collect()
}

// --- AES encryption (FIPS 197), with the S-box computed from the
// inverse in GF(2^8) and the affine map of 5.1.1

fn xtime(b: u8) -> u8 {
    if b & 0x80 != 0 {
        (b << 1) ^ 0x1b
    } else {
        b << 1
    }
}

fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0;
    while b != 0 {
        if b & 1 != 0 {
            p ^= a;
        }
        a = xtime(a);
        b >>= 1;
    }
    p
}

fn sbox() -> [u8; 256] {
    static TABLE: std::sync::OnceLock<[u8; 256]> = std::sync::OnceLock::new();
    *TABLE.get_or_init(compute_sbox)
}

fn compute_sbox() -> [u8; 256] {
    let mut table = [0u8; 256];
    for x in 0..256usize {
        let inverse = if x == 0 {
            0
        } else {
            (1..256usize)
                .find(|&y| gmul(x as u8, y as u8) == 1)
                .unwrap() as u8
        };
        let mut s = 0x63u8;
        for i in 0..8 {
            let bit = (inverse >> i)
                ^ (inverse >> ((i + 4) % 8))
                ^ (inverse >> ((i + 5) % 8))
                ^ (inverse >> ((i + 6) % 8))
                ^ (inverse >> ((i + 7) % 8));
            s ^= (bit & 1) << i;
        }
        table[x] = s;
    }
    table
}

/// Encrypts one block; `state[r][c]` is row `r`, column `c`.
fn aes_block(key: &[u8], input: &[u8]) -> Vec<u8> {
    let sb = sbox();
    let nk = key.len() / 4;
    let nr = nk + 6;
    let mut w: Vec<[u8; 4]> = (0..nk)
        .map(|i| [key[4 * i], key[4 * i + 1], key[4 * i + 2], key[4 * i + 3]])
        .collect();
    let mut rcon = 1u8;
    for i in nk..4 * (nr + 1) {
        let mut temp = w[i - 1];
        if i % nk == 0 {
            temp = [
                sb[temp[1] as usize] ^ rcon,
                sb[temp[2] as usize],
                sb[temp[3] as usize],
                sb[temp[0] as usize],
            ];
            rcon = xtime(rcon);
        } else if nk > 6 && i % nk == 4 {
            temp = temp.map(|b| sb[b as usize]);
        }
        let prev = w[i - nk];
        w.push([
            prev[0] ^ temp[0],
            prev[1] ^ temp[1],
            prev[2] ^ temp[2],
            prev[3] ^ temp[3],
        ]);
    }
    let mut state = [[0u8; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            state[r][c] = input[4 * c + r] ^ w[c][r];
        }
    }
    for round in 1..=nr {
        for row in state.iter_mut() {
            for b in row.iter_mut() {
                *b = sb[*b as usize];
            }
        }
        for r in 1..4 {
            state[r].rotate_left(r);
        }
        if round != nr {
            for c in 0..4 {
                let col = [state[0][c], state[1][c], state[2][c], state[3][c]];
                state[0][c] = gmul(col[0], 2) ^ gmul(col[1], 3) ^ col[2] ^ col[3];
                state[1][c] = col[0] ^ gmul(col[1], 2) ^ gmul(col[2], 3) ^ col[3];
                state[2][c] = col[0] ^ col[1] ^ gmul(col[2], 2) ^ gmul(col[3], 3);
                state[3][c] = gmul(col[0], 3) ^ col[1] ^ col[2] ^ gmul(col[3], 2);
            }
        }
        for c in 0..4 {
            for r in 0..4 {
                state[r][c] ^= w[4 * round + c][r];
            }
        }
    }
    let mut out = Vec::new();
    for c in 0..4 {
        for r in 0..4 {
            out.push(state[r][c]);
        }
    }
    out
}

/// CBC without padding: `data` is a multiple of 16 bytes.
fn aes_cbc(key: &[u8], iv: &[u8], data: &[u8]) -> Vec<u8> {
    let mut previous = iv.to_vec();
    let mut out = Vec::new();
    for block in data.chunks(16) {
        let mixed: Vec<u8> = block.iter().zip(&previous).map(|(a, b)| a ^ b).collect();
        previous = aes_block(key, &mixed);
        out.extend_from_slice(&previous);
    }
    out
}

// --- The standard security handler (ISO 32000-2 7.6)

const PADDING: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

/// The PDF of a test: object bodies numbered from 1, with `{0}`, `{1}`
/// ... for its strings, and the data of a stream, whose `Length` the
/// writer adds.
#[derive(Clone)]
pub struct Obj {
    pub text: String,
    pub strings: Vec<Vec<u8>>,
    pub stream: Option<Vec<u8>>,
}

impl Obj {
    pub fn plain(text: &str) -> Obj {
        Obj {
            text: text.into(),
            strings: Vec::new(),
            stream: None,
        }
    }

    pub fn with_strings(text: &str, strings: &[&[u8]]) -> Obj {
        Obj {
            text: text.into(),
            strings: strings.iter().map(|s| s.to_vec()).collect(),
            stream: None,
        }
    }

    pub fn stream(dict: &str, strings: &[&[u8]], data: &[u8]) -> Obj {
        Obj {
            text: dict.into(),
            strings: strings.iter().map(|s| s.to_vec()).collect(),
            stream: Some(data.to_vec()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cipher {
    Rc4,
    Aes128,
    Aes256,
}

#[derive(Clone)]
pub struct Encryption {
    pub filter: String,
    pub version: i64,
    pub revision: i64,
    /// The revision written in the dictionary, if not `revision`.
    pub written_revision: Option<i64>,
    pub length_bits: usize,
    pub cipher: Cipher,
    pub user: Vec<u8>,
    pub owner: Vec<u8>,
    pub permissions: i32,
    pub encrypt_metadata: bool,
    /// The object whose stream gets a broken AES padding; it may be an
    /// object stream.
    pub broken_padding: Option<usize>,
    /// Compressed objects in an object stream and an xref stream.
    pub object_stream: bool,
    /// With `object_stream`, the compressed objects in two object streams,
    /// the first half in the first.
    pub split_object_stream: bool,
    /// With `object_stream`, the encryption dictionary in the last object
    /// stream, against ISO 32000-1 7.5.7.
    pub encrypt_in_object_stream: bool,
}

impl Encryption {
    pub fn new(revision: i64, user: &[u8], owner: &[u8]) -> Encryption {
        let (version, length_bits, cipher) = match revision {
            2 => (1, 40, Cipher::Rc4),
            3 => (2, 128, Cipher::Rc4),
            4 => (4, 128, Cipher::Aes128),
            _ => (5, 256, Cipher::Aes256),
        };
        Encryption {
            filter: "Standard".into(),
            version,
            revision,
            written_revision: None,
            length_bits,
            cipher,
            user: user.to_vec(),
            owner: owner.to_vec(),
            permissions: -3904,
            encrypt_metadata: true,
            broken_padding: None,
            object_stream: false,
            split_object_stream: false,
            encrypt_in_object_stream: false,
        }
    }
}

const ID: [u8; 16] = *b"shem-adr0063-id!";

fn padded(password: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = password.iter().take(32).copied().collect();
    let missing = 32 - out.len();
    out.extend_from_slice(&PADDING[..missing]);
    out
}

/// Algorithm 3: the O entry of `R` 2 to 4.
fn owner_entry(e: &Encryption) -> Vec<u8> {
    let owner = if e.owner.is_empty() {
        &e.user
    } else {
        &e.owner
    };
    let mut hash = md5(&padded(owner)).to_vec();
    if e.revision >= 3 {
        for _ in 0..50 {
            hash = md5(&hash).to_vec();
        }
    }
    let n = if e.revision == 2 {
        5
    } else {
        e.length_bits / 8
    };
    let key = &hash[..n];
    let mut out = rc4(key, &padded(&e.user));
    if e.revision >= 3 {
        for i in 1..=19u8 {
            let k: Vec<u8> = key.iter().map(|b| b ^ i).collect();
            out = rc4(&k, &out);
        }
    }
    out
}

/// Algorithm 2: the file encryption key of `R` 2 to 4.
fn file_key(e: &Encryption, o: &[u8]) -> Vec<u8> {
    let mut input = padded(&e.user);
    input.extend_from_slice(o);
    input.extend_from_slice(&e.permissions.to_le_bytes());
    input.extend_from_slice(&ID);
    if e.revision >= 4 && !e.encrypt_metadata {
        input.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    }
    let n = if e.revision == 2 {
        5
    } else {
        e.length_bits / 8
    };
    let mut hash = md5(&input).to_vec();
    if e.revision >= 3 {
        for _ in 0..50 {
            hash = md5(&hash[..n]).to_vec();
        }
    }
    hash[..n].to_vec()
}

/// Algorithms 4 and 5: the U entry of `R` 2 to 4.
fn user_entry(e: &Encryption, key: &[u8]) -> Vec<u8> {
    if e.revision == 2 {
        return rc4(key, &PADDING);
    }
    let mut input = PADDING.to_vec();
    input.extend_from_slice(&ID);
    let mut out = rc4(key, &md5(&input));
    for i in 1..=19u8 {
        let k: Vec<u8> = key.iter().map(|b| b ^ i).collect();
        out = rc4(&k, &out);
    }
    out.extend_from_slice(&[0xAB; 16]);
    out
}

/// Algorithm 2.B (`R` 6), or SHA-256 alone (`R` 5).
fn hash_2b(revision: i64, password: &[u8], salt: &[u8], user: &[u8]) -> Vec<u8> {
    let password = &password[..password.len().min(127)];
    let mut input = password.to_vec();
    input.extend_from_slice(salt);
    input.extend_from_slice(user);
    let mut k = sha256(&input);
    if revision == 5 {
        return k;
    }
    let mut round = 0;
    loop {
        let mut once = password.to_vec();
        once.extend_from_slice(&k);
        once.extend_from_slice(user);
        let k1 = once.repeat(64);
        let e = aes_cbc(&k[..16], &k[16..32], &k1);
        let remainder = e[..16]
            .iter()
            .fold(0u32, |acc, &b| (acc * 256 + b as u32) % 3);
        k = match remainder {
            0 => sha256(&e),
            1 => sha512_family(&e, true),
            _ => sha512_family(&e, false),
        };
        round += 1;
        if round >= 64 && (*e.last().unwrap() as i32) <= round - 32 {
            break;
        }
    }
    k[..32].to_vec()
}

/// The O, U, OE, UE and Perms entries of `R` 5 and 6, and the key.
fn long_entries(e: &Encryption) -> (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>) {
    let key: Vec<u8> = (0..32u8)
        .map(|i| i.wrapping_mul(37).wrapping_add(11))
        .collect();
    let (uvs, uks, ovs, oks) = (*b"uvsalt!!", *b"uksalt!!", *b"ovsalt!!", *b"oksalt!!");
    let mut u = hash_2b(e.revision, &e.user, &uvs, &[]);
    u.extend_from_slice(&uvs);
    u.extend_from_slice(&uks);
    let ue = aes_cbc(&hash_2b(e.revision, &e.user, &uks, &[]), &[0; 16], &key);
    let mut o = hash_2b(e.revision, &e.owner, &ovs, &u);
    o.extend_from_slice(&ovs);
    o.extend_from_slice(&oks);
    let oe = aes_cbc(&hash_2b(e.revision, &e.owner, &oks, &u), &[0; 16], &key);
    let mut perms = e.permissions.to_le_bytes().to_vec();
    perms.extend_from_slice(&[0xFF; 4]);
    perms.push(if e.encrypt_metadata { b'T' } else { b'F' });
    perms.extend_from_slice(b"adb0000");
    let perms = aes_block(&key, &perms);
    (key, o, u, oe, ue, perms)
}

fn hex(bytes: &[u8]) -> String {
    let digits: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
    format!("<{digits}>")
}

/// The ciphered bytes of object `num` (Algorithm 1 and 1.A).
fn encrypt(cipher: Cipher, key: &[u8], num: usize, data: &[u8], broken: bool) -> Vec<u8> {
    let object_key = if cipher == Cipher::Aes256 {
        key.to_vec()
    } else {
        let mut input = key.to_vec();
        input.extend_from_slice(&(num as u32).to_le_bytes()[..3]);
        input.extend_from_slice(&[0, 0]);
        if cipher == Cipher::Aes128 {
            input.extend_from_slice(b"sAlT");
        }
        let hash = md5(&input);
        hash[..(key.len() + 5).min(16)].to_vec()
    };
    match cipher {
        Cipher::Rc4 => rc4(&object_key, data),
        Cipher::Aes128 | Cipher::Aes256 => {
            let iv: Vec<u8> = (0..16).map(|i| (num * 7 + i * 13) as u8).collect();
            let pad = 16 - data.len() % 16;
            let mut plain = data.to_vec();
            plain.extend(std::iter::repeat_n(pad as u8, pad));
            if broken {
                let last = plain.len() - 1;
                plain[last] = 0x11;
            }
            let mut out = iv.clone();
            out.extend(aes_cbc(&object_key, &iv, &plain));
            out
        }
    }
}

fn body(text: &str, strings: &[Vec<u8>]) -> String {
    strings
        .iter()
        .enumerate()
        .fold(text.to_string(), |text, (i, s)| {
            text.replace(&format!("{{{i}}}"), &hex(s))
        })
}

/// The PDF of `objects`, encrypted with `encryption` if it is given.
pub fn write(objects: &[Obj], encryption: Option<&Encryption>) -> Vec<u8> {
    let n = objects.len();
    let (key, encrypt_dict) = match encryption {
        None => (Vec::new(), None),
        Some(e) => {
            let written = e.written_revision.unwrap_or(e.revision);
            if e.revision >= 5 {
                let (key, o, u, oe, ue, perms) = long_entries(e);
                let dict = format!(
                    "<< /Filter /{} /V {} /R {written} /Length 256 /P {} /O {} /U {} /OE {} /UE {} /Perms {} /EncryptMetadata {} /CF << /StdCF << /CFM /AESV3 /AuthEvent /DocOpen /Length 32 >> >> /StmF /StdCF /StrF /StdCF >>",
                    e.filter,
                    e.version,
                    e.permissions,
                    hex(&o),
                    hex(&u),
                    hex(&oe),
                    hex(&ue),
                    hex(&perms),
                    e.encrypt_metadata
                );
                (key, Some(dict))
            } else {
                let o = owner_entry(e);
                let key = file_key(e, &o);
                let u = user_entry(e, &key);
                let filters = if e.version == 4 {
                    let cfm = if e.cipher == Cipher::Aes128 {
                        "AESV2"
                    } else {
                        "V2"
                    };
                    format!(
                        " /CF << /StdCF << /CFM /{cfm} /AuthEvent /DocOpen /Length 16 >> >> /StmF /StdCF /StrF /StdCF /EncryptMetadata {}",
                        e.encrypt_metadata
                    )
                } else {
                    String::new()
                };
                let dict = format!(
                    "<< /Filter /{} /V {} /R {written} /Length {} /P {} /O {} /U {}{filters} >>",
                    e.filter,
                    e.version,
                    e.length_bits,
                    e.permissions,
                    hex(&o),
                    hex(&u)
                );
                (key, Some(dict))
            }
        }
    };
    let cipher = encryption.map(|e| e.cipher);
    let clear_metadata = encryption.is_some_and(|e| !e.encrypt_metadata);
    let compressed = encryption.is_some_and(|e| e.object_stream);
    let encrypt_packed = compressed && encryption.is_some_and(|e| e.encrypt_in_object_stream);
    let broken_padding = encryption.and_then(|e| e.broken_padding);
    let header = if encryption.is_some_and(|e| e.revision >= 5) {
        "%PDF-1.7"
    } else {
        "%PDF-1.6"
    };
    let mut out = format!("{header}\n%\u{e2}\u{e3}\n").into_bytes();
    // The offset of each object, or its place in the object stream.
    let mut offsets: Vec<(usize, Option<usize>)> = Vec::new();
    let encrypt_num = n + 1;
    let stream_num = n + 2;
    let mut packed: Vec<(usize, String)> = Vec::new();
    for (i, obj) in objects.iter().enumerate() {
        let num = i + 1;
        if compressed && obj.stream.is_none() {
            packed.push((num, body(&obj.text, &obj.strings)));
            offsets.push((0, Some(packed.len() - 1)));
            continue;
        }
        let strings: Vec<Vec<u8>> = obj
            .strings
            .iter()
            .map(|s| match cipher {
                Some(c) => encrypt(c, &key, num, s, false),
                None => s.clone(),
            })
            .collect();
        let text = body(&obj.text, &strings);
        offsets.push((out.len(), None));
        out.extend(format!("{num} 0 obj\n").into_bytes());
        match &obj.stream {
            None => out.extend(text.into_bytes()),
            Some(data) => {
                let metadata = text.contains("/Type /Metadata");
                let data = match cipher {
                    Some(_) if metadata && clear_metadata => data.clone(),
                    Some(c) => encrypt(c, &key, num, data, broken_padding == Some(num)),
                    None => data.clone(),
                };
                let dict = text.trim_end().strip_suffix(">>").unwrap().to_string();
                out.extend(format!("{dict} /Length {} >>\nstream\n", data.len()).into_bytes());
                out.extend(data);
                out.extend(b"\nendstream");
            }
        }
        out.extend(b"\nendobj\n");
    }
    let mut encrypt_offset = 0;
    if let Some(dict) = &encrypt_dict
        && !encrypt_packed
    {
        encrypt_offset = out.len();
        out.extend(format!("{encrypt_num} 0 obj\n{dict}\nendobj\n").into_bytes());
    }
    let trailer_extra = if encrypt_dict.is_some() {
        format!("/Encrypt {encrypt_num} 0 R /ID [{} {}]", hex(&ID), hex(&ID))
    } else {
        String::new()
    };
    if !compressed {
        let xref = out.len();
        let count = n + 1 + usize::from(encrypt_dict.is_some());
        out.extend(format!("xref\n0 {count}\n0000000000 65535 f \n").into_bytes());
        for (offset, _) in &offsets {
            out.extend(format!("{offset:010} 00000 n \n").into_bytes());
        }
        if encrypt_dict.is_some() {
            out.extend(format!("{encrypt_offset:010} 00000 n \n").into_bytes());
        }
        out.extend(
            format!("trailer\n<< /Size {count} /Root 1 0 R {trailer_extra} >>\nstartxref\n{xref}\n%%EOF\n")
                .into_bytes(),
        );
        return out;
    }
    // The encryption dictionary, if it is packed, is the last compressed object.
    let encrypt_place = encrypt_dict
        .as_ref()
        .filter(|_| encrypt_packed)
        .map(|dict| {
            packed.push((encrypt_num, dict.clone()));
            packed.len() - 1
        });
    // The object streams: the pairs, then the bodies.
    let split = if encryption.is_some_and(|e| e.split_object_stream) {
        packed.len().div_ceil(2)
    } else {
        packed.len()
    };
    let groups: Vec<&[(usize, String)]> = [&packed[..split], &packed[split..]]
        .into_iter()
        .filter(|group| !group.is_empty())
        .collect();
    // The object stream and the index in it of a compressed object.
    let place_of = |i: usize| {
        if i < split {
            (stream_num, i)
        } else {
            (stream_num + 1, i - split)
        }
    };
    let mut stream_offsets = Vec::new();
    for (g, group) in groups.iter().enumerate() {
        let num = stream_num + g;
        let mut index = String::new();
        let mut bodies = String::new();
        for (packed_num, text) in group.iter() {
            index.push_str(&format!("{packed_num} {} ", bodies.len()));
            bodies.push_str(text);
            bodies.push('\n');
        }
        let first = index.len();
        let data = format!("{index}{bodies}").into_bytes();
        let data = encrypt(
            cipher.unwrap(),
            &key,
            num,
            &data,
            broken_padding == Some(num),
        );
        stream_offsets.push(out.len());
        out.extend(
            format!(
                "{num} 0 obj\n<< /Type /ObjStm /N {} /First {first} /Length {} >>\nstream\n",
                group.len(),
                data.len()
            )
            .into_bytes(),
        );
        out.extend(data);
        out.extend(b"\nendstream\nendobj\n");
    }
    let xref_num = stream_num + groups.len();
    let xref_offset = out.len();
    let entry = |kind: u8, field: usize, third: u16| {
        let mut e = vec![kind];
        e.extend_from_slice(&(field as u32).to_be_bytes());
        e.extend_from_slice(&third.to_be_bytes());
        e
    };
    let mut rows = entry(0, 0, 0xFFFF);
    for (offset, place) in &offsets {
        rows.extend(match place {
            Some(i) => {
                let (stream, index) = place_of(*i);
                entry(2, stream, index as u16)
            }
            None => entry(1, *offset, 0),
        });
    }
    rows.extend(match encrypt_place {
        Some(i) => {
            let (stream, index) = place_of(i);
            entry(2, stream, index as u16)
        }
        None => entry(1, encrypt_offset, 0),
    });
    stream_offsets
        .iter()
        .for_each(|&offset| rows.extend(entry(1, offset, 0)));
    rows.extend(entry(1, xref_offset, 0));
    out.extend(
        format!(
            "{xref_num} 0 obj\n<< /Type /XRef /Size {} /W [1 4 2] /Root 1 0 R {trailer_extra} /Length {} >>\nstream\n",
            xref_num + 1,
            rows.len()
        )
        .into_bytes(),
    );
    out.extend(rows);
    out.extend(format!("\nendstream\nendobj\nstartxref\n{xref_offset}\n%%EOF\n").into_bytes());
    out
}

/// The page of the tests: a fill, and an image whose colors are in the
/// string of an `Indexed` space, with a title and XMP metadata.
pub fn sample_objects() -> Vec<Obj> {
    vec![
        Obj::plain("<< /Type /Catalog /Pages 2 0 R /Metadata 7 0 R >>"),
        Obj::plain("<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        Obj::plain(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 40] /Resources << /XObject << /Im1 5 0 R >> >> /Contents 4 0 R >>",
        ),
        Obj::stream(
            "<< >>",
            &[],
            b"0.2 0.4 0.8 rg 5 5 30 20 re f q 20 0 0 20 30 10 cm /Im1 Do Q",
        ),
        Obj::stream(
            "<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace [/Indexed /DeviceGray 1 {0}] /BitsPerComponent 8 >>",
            &[b"\x30\xc0"],
            &[0, 1, 1, 0],
        ),
        Obj::with_strings(
            "<< /Title {0} /Producer {1} >>",
            &[b"a secret title", b"shem tests"],
        ),
        Obj::stream(
            "<< /Type /Metadata /Subtype /XML >>",
            &[],
            b"<x:xmpmeta xmlns:x='adobe:ns:meta/'/>",
        ),
    ]
}
