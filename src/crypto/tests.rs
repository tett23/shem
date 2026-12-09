//! The published test vectors of the ciphers and the hashes (docs/adr/0063 I5).

use super::*;

fn hex(s: &str) -> Vec<u8> {
    let digits: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// RFC 1321 A.5.
#[test]
fn adr0063_i5_md5_matches_rfc_1321() {
    let cases: [(&[u8], &str); 7] = [
        (b"", "d41d8cd98f00b204e9800998ecf8427e"),
        (b"a", "0cc175b9c0f1b6a831c399e269772661"),
        (b"abc", "900150983cd24fb0d6963f7d28e17f72"),
        (b"message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
        (
            b"abcdefghijklmnopqrstuvwxyz",
            "c3fcd3d76192e4007dfb496cca67e13b",
        ),
        (
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
            "d174ab98d277d9f5a5611c2c9f419d9f",
        ),
        (
            b"12345678901234567890123456789012345678901234567890123456789012345678901234567890",
            "57edf4a22be3c955ac49da2e2107b67a",
        ),
    ];
    cases
        .iter()
        .for_each(|(message, digest)| assert_eq!(md5(message).to_vec(), hex(digest)));
}

/// The vectors of RFC 6229 (offset 0 and 16 of the key stream) and the
/// common examples of the cipher.
#[test]
fn adr0063_i5_rc4_matches_the_published_vectors() {
    let zeros = [0u8; 32];
    assert_eq!(
        rc4(&hex("0102030405"), &zeros),
        hex("b2396305f03dc027ccc3524a0a1118a8 6982944f18fc82d589c403a47a0d0919")
    );
    assert_eq!(
        rc4(&hex("0102030405060708090a0b0c0d0e0f10"), &zeros[..16]),
        hex("9ac7cc9a609d1ef7b2932899cde41b97")
    );
    assert_eq!(rc4(b"Key", b"Plaintext"), hex("bbf316e8d940af0ad3"));
    assert_eq!(rc4(b"Wiki", b"pedia"), hex("1021bf0420"));
    assert_eq!(
        rc4(b"Secret", b"Attack at dawn"),
        hex("45a01f645fc35b383552544b9bf5")
    );
}

/// FIPS 197 Appendix B and C.1, C.3.
#[test]
fn adr0063_i5_aes_matches_fips_197() {
    let cases = [
        (
            "2b7e151628aed2a6abf7158809cf4f3c",
            "3243f6a8885a308d313198a2e0370734",
            "3925841d02dc09fbdc118597196a0b32",
        ),
        (
            "000102030405060708090a0b0c0d0e0f",
            "00112233445566778899aabbccddeeff",
            "69c4e0d86a7b0430d8cdb78070b4c55a",
        ),
        (
            "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
            "00112233445566778899aabbccddeeff",
            "8ea2b7ca516745bfeafc49904b496089",
        ),
    ];
    cases.iter().for_each(|(key, plain, cipher)| {
        let aes = Aes::new(&hex(key)).unwrap();
        let plain: [u8; 16] = hex(plain).try_into().unwrap();
        let cipher: [u8; 16] = hex(cipher).try_into().unwrap();
        assert_eq!(aes.encrypt_block(plain), cipher);
        assert_eq!(aes.decrypt_block(cipher), plain);
    });
    assert!(Aes::new(&[0; 24]).is_none());
}

/// NIST SP 800-38A F.2.1 and F.2.5: the CBC mode over the AES of FIPS 197.
#[test]
fn adr0063_i5_aes_cbc_matches_sp_800_38a() {
    let iv: [u8; 16] = hex("000102030405060708090a0b0c0d0e0f").try_into().unwrap();
    let plain = hex(concat!(
        "6bc1bee22e409f96e93d7e117393172a",
        "ae2d8a571e03ac9c9eb76fac45af8e51"
    ));
    let cases = [
        (
            "2b7e151628aed2a6abf7158809cf4f3c",
            "7649abac8119b246cee98e9b12e9197d 5086cb9b507219ee95db113a917678b2",
        ),
        (
            "603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4",
            "f58c4c04d6e5f1ba779eabfb5f7bfbd6 9cfc4e967edb808d679f777bc6702c7d",
        ),
    ];
    cases.iter().for_each(|(key, cipher)| {
        let aes = Aes::new(&hex(key)).unwrap();
        assert_eq!(aes.cbc_encrypt(iv, &plain), hex(cipher));
        assert_eq!(aes.cbc_decrypt(iv, &hex(cipher)), plain);
    });
}

const TWO_BLOCKS_256: &[u8] = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
const TWO_BLOCKS_512: &[u8] = b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";

/// The examples of FIPS 180-4 (the NIST CSRC examples) and the empty message.
#[test]
fn adr0063_i5_sha2_matches_fips_180_4() {
    assert_eq!(
        sha256(b"abc").to_vec(),
        hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
    assert_eq!(
        sha256(TWO_BLOCKS_256).to_vec(),
        hex("248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1")
    );
    assert_eq!(
        sha256(b"").to_vec(),
        hex("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
    );
    assert_eq!(
        sha384(b"abc").to_vec(),
        hex(concat!(
            "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded163",
            "1a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7"
        ))
    );
    assert_eq!(
        sha384(TWO_BLOCKS_512).to_vec(),
        hex(concat!(
            "09330c33f71147e83d192fc782cd1b4753111b173b3b05d2",
            "2fa08086e3b0f712fcc7c71a557e2db966c3e9fa91746039"
        ))
    );
    assert_eq!(
        sha512(b"abc").to_vec(),
        hex(concat!(
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a",
            "2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        ))
    );
    assert_eq!(
        sha512(TWO_BLOCKS_512).to_vec(),
        hex(concat!(
            "8e959b75dae313da8cf4f72814fc143f8f7779c6eb9f7fa17299aeadb6889018",
            "501d289e4900f7e4331b99dec4b5433ac7d329eeb6dd26545e96e55b874be909"
        ))
    );
    assert_eq!(
        sha512(b"").to_vec(),
        hex(concat!(
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce",
            "47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
        ))
    );
}

/// Messages around the block boundaries, where the padding takes one or
/// two blocks: the hashes agree with the hash of the same bytes given
/// in one call, and the length is counted in bits.
#[test]
fn adr0063_i5_hashes_pad_at_the_block_boundaries() {
    // The MD5 and SHA-256 of 55, 56 and 64 bytes of 'a', from a reference.
    let cases = [
        (
            55,
            "ef1772b6dff9a122358552954ad0df65",
            "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318",
        ),
        (
            56,
            "3b0c8ac703f828b04c6c197006d17218",
            "b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a",
        ),
        (
            64,
            "014842d480b571495a4a0363793f7367",
            "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb",
        ),
    ];
    cases.iter().for_each(|&(n, md5_hex, sha256_hex)| {
        let message = vec![b'a'; n];
        assert_eq!(md5(&message).to_vec(), hex(md5_hex), "md5 of {n}");
        assert_eq!(sha256(&message).to_vec(), hex(sha256_hex), "sha256 of {n}");
    });
}
