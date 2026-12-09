use super::*;

fn security(streams: Method, encrypt_metadata: bool) -> Security {
    Security {
        key: (1..=16).collect(),
        strings: streams,
        streams,
        embedded: streams,
        filters: BTreeMap::from([(b"StdCF".to_vec(), streams)]),
        encrypt_metadata,
        dictionary: Some(9),
    }
}

fn stream(dict: &str, data: &[u8]) -> Object {
    let Object::Dict(dict) = crate::pdf::parse_object_bytes(dict.as_bytes()).unwrap() else {
        panic!("not a dictionary")
    };
    Object::Stream(Stream {
        dict,
        data: data.to_vec(),
    })
}

const R: Ref = Ref {
    num: 5,
    generation: 0,
};

/// With EncryptMetadata false, the data of a metadata stream is read as
/// it is; with true, it is decrypted like the others.
#[test]
fn adr0063_i8_metadata_streams_are_not_decrypted_without_encrypt_metadata() {
    let data = b"<x:xmpmeta/>";
    let metadata = stream("<< /Type /Metadata /Subtype /XML >>", data);
    let clear = security(Method::Rc4, false);
    let Object::Stream(read) = clear.decrypt(metadata.clone(), R).unwrap() else {
        panic!()
    };
    assert_eq!(read.data, data);
    let Object::Stream(read) = security(Method::Rc4, true).decrypt(metadata, R).unwrap() else {
        panic!()
    };
    assert_ne!(read.data, data);
    let Object::Stream(other) = clear.decrypt(stream("<< >>", data), R).unwrap() else {
        panic!()
    };
    assert_ne!(other.data, data);
}

/// A `Crypt` filter first in the filters chooses the crypt filter of the
/// stream; `Identity` leaves it in the clear.
#[test]
fn adr0063_crypt_filters_of_streams() {
    let s = security(Method::Rc4, true);
    let dict = |text: &str| match stream(text, b"") {
        Object::Stream(st) => st.dict,
        _ => unreachable!(),
    };
    assert_eq!(
        s.stream_method(&dict(
            "<< /Filter [/Crypt /FlateDecode] /DecodeParms [<< /Name /Identity >> null] >>"
        ))
        .unwrap(),
        Method::Identity
    );
    assert_eq!(
        s.stream_method(&dict("<< /Filter /Crypt >>")).unwrap(),
        Method::Identity
    );
    assert_eq!(
        s.stream_method(&dict(
            "<< /Filter /Crypt /DecodeParms << /Name /StdCF >> >>"
        ))
        .unwrap(),
        Method::Rc4
    );
    assert_eq!(
        s.stream_method(&dict(
            "<< /Filter /Crypt /DecodeParms << /Name /Other >> >>"
        ))
        .unwrap_err()
        .to_string(),
        "unknown crypt filter Other"
    );
}

/// The encryption dictionary and xref streams are not decrypted; strings
/// in arrays and dictionaries are.
#[test]
fn adr0063_what_is_decrypted() {
    let s = security(Method::Rc4, true);
    let string = Object::Array(vec![Object::String(b"abc".to_vec())]);
    let in_dictionary = Ref {
        num: 9,
        generation: 0,
    };
    assert_eq!(s.decrypt(string.clone(), in_dictionary).unwrap(), string);
    assert_ne!(s.decrypt(string.clone(), R).unwrap(), string);
    let xref = stream("<< /Type /XRef /ID [(abc)] >>", b"rows");
    assert_eq!(s.decrypt(xref.clone(), R).unwrap(), xref);
}

/// AES data of a bad length or padding is an error with the object.
#[test]
fn adr0063_i6_malformed_aes_padding() {
    let s = security(Method::Aes128, true);
    [&[0u8; 20][..], &[0u8; 16], &[0u8; 32]]
        .iter()
        .for_each(|data| {
            assert_eq!(
                s.apply(Method::Aes128, R, data).unwrap_err().to_string(),
                "malformed AES padding in object 5"
            );
        });
    assert_eq!(s.apply(Method::Aes128, R, b"").unwrap(), b"");
}

/// PDFDocEncoding of the passwords of R 2 to 4, with the UTF-8 for the
/// characters outside it, padded to 32 bytes.
#[test]
fn adr0063_passwords_in_pdfdocencoding() {
    assert_eq!(padded_password(""), PAD);
    assert_eq!(&padded_password("ab")[..4], &[b'a', b'b', PAD[0], PAD[1]]);
    assert_eq!(&padded_password("é€•˘")[..4], &[0xe9, 0xa0, 0x80, 0x18]);
    assert_eq!(&padded_password("日")[..4], &[0xe6, 0x97, 0xa5, PAD[0]]);
    let long: String = "x".repeat(40);
    assert_eq!(padded_password(&long), [b'x'; 32]);
    assert_eq!(long_password(&"y".repeat(130)).len(), 127);
}
