use super::{decrypt, parse};

const CLEAR: &[u8] = b"8 dict begin /FontType 1 def
/FontMatrix [0.001 0 0 0.001 0 0] readonly def
/Encoding StandardEncoding def
currentdict end currentfile eexec\n";
const PRIVATE: &[u8] = b"ABCDdup /Private 8 dict dup begin
/-| {string currentfile exch readstring pop} bind executeonly def
/|- {noaccess def} executeonly def
/| {noaccess put} executeonly def
/OtherSubrs [ { (a (literal /CharStrings) string) pop } ] |-
/Subrs 2 array ";
const TAIL: &[u8] = b"end end readonly put noaccess put
dup /FontName get exch definefont pop mark currentfile closefile";
const GLYPH: &[u8] = &[139, 248, 136, 13, 14];
const ENCRYPTED_GLYPH: &[u8] = &[32, 166, 175, 193, 205, 59, 217, 86, 212];

fn encrypt(data: &[u8], mut key: u16) -> Vec<u8> {
    data.iter()
        .map(|byte| {
            let cipher = byte ^ (key >> 8) as u8;
            key = (key.wrapping_add(u16::from(cipher)))
                .wrapping_mul(52845)
                .wrapping_add(22719);
            cipher
        })
        .collect()
}

fn font(clear: &[u8], private: &[u8], trailer: &[u8]) -> (Vec<u8>, [usize; 3]) {
    let cipher = encrypt(private, 55665);
    let lengths = [clear.len(), cipher.len(), trailer.len()];
    ([clear, &cipher, trailer].concat(), lengths)
}

#[test]
fn adr0051_i1_eexec_and_charstring_use_independent_keys_and_prefixes() {
    assert_eq!(
        decrypt(&[152, 46, 128, 30, 134, 239, 131], 55665, 4).unwrap(),
        b"dup"
    );
    assert_eq!(decrypt(ENCRYPTED_GLYPH, 4330, 4).unwrap(), GLYPH);
    let no_prefix = encrypt(GLYPH, 4330);
    assert_eq!(decrypt(&no_prefix, 4330, 0).unwrap(), GLYPH);
    assert!(decrypt(&ENCRYPTED_GLYPH[..3], 4330, 4).is_err());
}

#[test]
fn adr0051_i1_reads_fixed_sections_and_retains_the_first_cipher_space() {
    let private = [
        PRIVATE,
        b"dup 1 9 -| ",
        ENCRYPTED_GLYPH,
        b" | |- 2 index /CharStrings 4 dict dup begin /A 9 -| ",
        ENCRYPTED_GLYPH,
        b" |- /.notdef 9 -| ",
        ENCRYPTED_GLYPH,
        b" |- ",
        TAIL,
    ]
    .concat();
    for trailer in [&b""[..], &b"ignored trailer"[..]] {
        let (bytes, lengths) = font(CLEAR, &private, trailer);
        let parsed = parse(&bytes, lengths).unwrap();
        assert_eq!(parsed.subrs.len(), 1);
        assert_eq!(parsed.subrs[&1], GLYPH);
        assert_eq!(parsed.names[b".notdef".as_slice()], 0);
        assert_eq!(parsed.encoding[65], 1);
        assert_eq!(parsed.glyphs, [GLYPH, GLYPH]);
        assert!(parse(&bytes[..bytes.len() - 1], lengths).is_err());
        assert!(parse(&bytes, [usize::MAX, 2, 0]).is_err());
    }
}

#[test]
fn adr0051_i1_accepts_zero_len_iv_and_empty_subrs_with_custom_encoding() {
    let clear = [
        &CLEAR[..CLEAR
            .windows(9)
            .position(|bytes| bytes == b"/Encoding")
            .unwrap()],
        b"/Encoding 256 array 0 1 255 { 1 index exch /.notdef put } for
dup 32/A put dup 255 /missing put readonly def
currentdict end currentfile eexec\r\n",
    ]
    .concat();
    let private = [
        &b"ABCDdup /Private 4 dict dup begin /lenIV 0 def /Subrs 0 array def "[..],
        b"2 index /CharStrings 2 dict dup begin /.notdef 5 RD ",
        &encrypt(GLYPH, 4330),
        b" ND /A 5 RD ",
        &encrypt(GLYPH, 4330),
        b" ND ",
        TAIL,
    ]
    .concat();
    let (bytes, lengths) = font(&clear, &private, b"");
    let parsed = parse(&bytes, lengths).unwrap();
    assert!(parsed.subrs.is_empty());
    assert_eq!(parsed.encoding[32], parsed.names[b"A".as_slice()]);
    assert_eq!(parsed.encoding[65], 0);
    assert_eq!(parsed.encoding[255], 0);
    assert_eq!(parsed.glyphs, [GLYPH, GLYPH]);
}

#[test]
fn adr0051_i4_rejects_bad_binary_lengths_indices_and_glyph_declarations() {
    let malformed = [
        [&b"dup 2 9 -| "[..], ENCRYPTED_GLYPH, b" | |-"].concat(),
        [
            &b"dup 0 9 -| "[..],
            ENCRYPTED_GLYPH,
            b" | dup 0 9 -| ",
            ENCRYPTED_GLYPH,
            b" | |-",
        ]
        .concat(),
        b"dup 0 1 -| x | |-".to_vec(),
        b"dup 0 200 -| x | |-".to_vec(),
    ];
    for bad_subr in malformed {
        let private = [
            PRIVATE,
            &bad_subr,
            b" 2 index /CharStrings 1 dict dup begin /.notdef 9 -| ",
            ENCRYPTED_GLYPH,
            b" |- ",
            TAIL,
        ]
        .concat();
        let (bytes, lengths) = font(CLEAR, &private, b"");
        assert!(parse(&bytes, lengths).is_err());
    }

    for declarations in [
        [&b"/A 9 -| "[..], ENCRYPTED_GLYPH, b" |- "].concat(),
        [
            &b"/.notdef 9 -| "[..],
            ENCRYPTED_GLYPH,
            b" |- /.notdef 9 -| ",
            ENCRYPTED_GLYPH,
            b" |- ",
        ]
        .concat(),
        b"/.notdef 200 -| x ".to_vec(),
        b"/.notdef 9 -|".to_vec(),
        b"/.notdef 9 -|/missing-boundary ".to_vec(),
    ] {
        let private = [
            PRIVATE,
            b"|- 2 index /CharStrings 2 dict dup begin ",
            &declarations,
            TAIL,
        ]
        .concat();
        let (bytes, lengths) = font(CLEAR, &private, b"");
        assert!(parse(&bytes, lengths).is_err());
    }
}

#[test]
fn adr0051_i4_rejects_unsupported_cleartext_without_running_it() {
    let private = [
        PRIVATE,
        b"|- 2 index /CharStrings 2 dict dup begin /.notdef 9 -| ",
        ENCRYPTED_GLYPH,
        b" |- ",
        TAIL,
    ]
    .concat();
    for invalid in [
        &b"4 dict begin /FontType 2 def currentdict end currentfile eexec\n"[..],
        &b"4 dict begin /FontType 1 def /FontMatrix [1 0 0 1 0 0] def currentdict end currentfile eexec\n"[..],
        &b"4 dict begin /FontType 1 def /FontMatrix [0.001 0 0 0.001 0 0] def /Encoding StandardEncoding def (unused.ps) run currentdict end currentfile eexec\n"[..],
    ] {
        let (bytes, lengths) = font(invalid, &private, b"");
        assert!(parse(&bytes, lengths).is_err());
    }
}
