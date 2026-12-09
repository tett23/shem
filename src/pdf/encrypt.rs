//! The standard security handler: the file encryption key from a
//! password, and the decryption of strings and streams (docs/adr/0063,
//! ISO 32000-2 7.6).

use std::collections::BTreeMap;

use super::{Dict, Object, Ref, Stream};
use crate::crypto::{Aes, md5, rc4, sha256, sha384, sha512};
use crate::error::{Error, Result};

/// The padding of a password of `R` 2 to 4 (7.6.4.3.2, Algorithm 2).
const PAD: [u8; 32] = [
    0x28, 0xbf, 0x4e, 0x5e, 0x4e, 0x75, 0x8a, 0x41, 0x64, 0x00, 0x4e, 0x56, 0xff, 0xfa, 0x01, 0x08,
    0x2e, 0x2e, 0x00, 0xb6, 0xd0, 0x68, 0x3e, 0x80, 0x2f, 0x0c, 0xa9, 0xfe, 0x64, 0x53, 0x69, 0x7a,
];

/// How a crypt filter decrypts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    Identity,
    Rc4,
    Aes128,
    Aes256,
}

/// The entries of the encryption dictionary that the key and the
/// passwords depend on.
struct Parameters {
    revision: i64,
    /// The length of the file encryption key in bytes.
    length: usize,
    owner: Vec<u8>,
    user: Vec<u8>,
    owner_key: Vec<u8>,
    user_key: Vec<u8>,
    permissions: u32,
    encrypt_metadata: bool,
    id: Vec<u8>,
}

/// An opened standard security handler: the file encryption key and the
/// crypt filters.
#[derive(Debug)]
pub(crate) struct Security {
    key: Vec<u8>,
    strings: Method,
    streams: Method,
    embedded: Method,
    filters: BTreeMap<Vec<u8>, Method>,
    encrypt_metadata: bool,
    /// The object of the encryption dictionary, whose strings are not
    /// encrypted.
    dictionary: Option<u32>,
}

fn unsupported(key: &str, value: &Object) -> Error {
    Error::new(format!("unsupported Encrypt {key} {}", value.describe()))
}

fn malformed(key: &str) -> Error {
    Error::new(format!("malformed Encrypt {key}"))
}

/// The bytes of a string entry with at least `length` bytes.
fn bytes(
    dict: &Dict,
    key: &str,
    length: usize,
    resolve: &dyn Fn(&Object) -> Result<Object>,
) -> Result<Vec<u8>> {
    match dict.get(key.as_bytes()).map(resolve).transpose()? {
        Some(Object::String(s)) if s.len() >= length => Ok(s),
        _ => Err(malformed(key)),
    }
}

/// The byte of PDFDocEncoding for a character, if it has one (Annex D).
fn pdf_doc_byte(c: char) -> Option<u8> {
    const HIGH: [(u8, char); 31] = [
        (0x80, '\u{2022}'),
        (0x81, '\u{2020}'),
        (0x82, '\u{2021}'),
        (0x83, '\u{2026}'),
        (0x84, '\u{2014}'),
        (0x85, '\u{2013}'),
        (0x86, '\u{0192}'),
        (0x87, '\u{2044}'),
        (0x88, '\u{2039}'),
        (0x89, '\u{203A}'),
        (0x8A, '\u{2212}'),
        (0x8B, '\u{2030}'),
        (0x8C, '\u{201E}'),
        (0x8D, '\u{201C}'),
        (0x8E, '\u{201D}'),
        (0x8F, '\u{2018}'),
        (0x90, '\u{2019}'),
        (0x91, '\u{201A}'),
        (0x92, '\u{2122}'),
        (0x93, '\u{FB01}'),
        (0x94, '\u{FB02}'),
        (0x95, '\u{0141}'),
        (0x96, '\u{0152}'),
        (0x97, '\u{0160}'),
        (0x98, '\u{0178}'),
        (0x99, '\u{017D}'),
        (0x9A, '\u{0131}'),
        (0x9B, '\u{0142}'),
        (0x9C, '\u{0153}'),
        (0x9D, '\u{0161}'),
        (0x9E, '\u{017E}'),
    ];
    const LOW: [char; 8] = [
        '\u{02D8}', '\u{02C7}', '\u{02C6}', '\u{02D9}', '\u{02DD}', '\u{02DB}', '\u{02DA}',
        '\u{02DC}',
    ];
    match u32::from(c) {
        code @ (0x00..=0x17 | 0x20..=0x7E | 0xA1..=0xAC | 0xAE..=0xFF) => Some(code as u8),
        0x20AC => Some(0xA0),
        _ => LOW
            .iter()
            .position(|&l| l == c)
            .map(|i| 0x18 + i as u8)
            .or_else(|| HIGH.iter().find(|&&(_, h)| h == c).map(|&(b, _)| b)),
    }
}

/// The password of `R` 2 to 4: PDFDocEncoding if every character has a
/// byte in it, else the UTF-8 bytes; the first 32 bytes, padded.
pub(crate) fn padded_password(password: &str) -> [u8; 32] {
    let encoded: Vec<u8> = password
        .chars()
        .map(pdf_doc_byte)
        .collect::<Option<Vec<u8>>>()
        .unwrap_or_else(|| password.as_bytes().to_vec());
    let used = &encoded[..encoded.len().min(32)];
    std::array::from_fn(|i| used.get(i).copied().unwrap_or_else(|| PAD[i - used.len()]))
}

/// The password of `R` 5 and 6: the first 127 bytes of its UTF-8.
pub(crate) fn long_password(password: &str) -> &[u8] {
    let bytes = password.as_bytes();
    &bytes[..bytes.len().min(127)]
}

impl Parameters {
    /// Algorithm 2: the file encryption key from a padded password.
    fn key(&self, password: &[u8; 32]) -> Vec<u8> {
        let mut input = password.to_vec();
        input.extend_from_slice(&self.owner[..32]);
        input.extend_from_slice(&self.permissions.to_le_bytes());
        input.extend_from_slice(&self.id);
        if self.revision >= 4 && !self.encrypt_metadata {
            input.extend_from_slice(&[0xff; 4]);
        }
        let n = self.length;
        let hash = (0..if self.revision >= 3 { 50 } else { 0 })
            .fold(md5(&input), |hash, _| md5(&hash[..n]));
        hash[..n].to_vec()
    }

    /// Algorithms 4, 5 and 6: whether `key` comes from the user password.
    fn is_user_key(&self, key: &[u8]) -> bool {
        if self.revision == 2 {
            return rc4(key, &PAD) == self.user[..32];
        }
        let mut input = PAD.to_vec();
        input.extend_from_slice(&self.id);
        let first = rc4(key, &md5(&input));
        let check = (1..=19u8).fold(first, |data, i| {
            let round: Vec<u8> = key.iter().map(|b| b ^ i).collect();
            rc4(&round, &data)
        });
        check[..16] == self.user[..16]
    }

    /// Algorithm 7: the padded user password from the owner password.
    fn user_password_of_owner(&self, password: &[u8; 32]) -> [u8; 32] {
        let rounds = if self.revision >= 3 { 50 } else { 0 };
        let hash = (0..rounds).fold(md5(password), |hash, _| md5(&hash));
        let key = &hash[..self.length];
        let user = if self.revision == 2 {
            rc4(key, &self.owner[..32])
        } else {
            (0..=19u8).rev().fold(self.owner[..32].to_vec(), |data, i| {
                let round: Vec<u8> = key.iter().map(|b| b ^ i).collect();
                rc4(&round, &data)
            })
        };
        std::array::from_fn(|i| user[i])
    }

    /// Algorithm 2.A and 2.B: the hash of a password of `R` 5 or 6.
    fn hash(&self, password: &[u8], salt: &[u8], user: &[u8]) -> [u8; 32] {
        let input = [password, salt, user].concat();
        let first = sha256(&input);
        if self.revision == 5 {
            return first;
        }
        let mut k = first.to_vec();
        let mut round = 0u32;
        loop {
            let k1 = [password, &k, user].concat().repeat(64);
            let aes = Aes::new(&k[..16]).expect("16 bytes");
            let e = aes.cbc_encrypt(std::array::from_fn(|i| k[16 + i]), &k1);
            let sum: u32 = e[..16].iter().map(|&b| u32::from(b)).sum();
            k = match sum % 3 {
                0 => sha256(&e).to_vec(),
                1 => sha384(&e).to_vec(),
                _ => sha512(&e).to_vec(),
            };
            round += 1;
            let last = u32::from(*e.last().expect("not empty"));
            if round >= 64 && last + 32 <= round {
                break;
            }
        }
        std::array::from_fn(|i| k[i])
    }

    /// The file encryption key of `R` 5 or 6 from a password, if the
    /// password is the user password or the owner password.
    fn long_key(&self, password: &[u8], owner: bool) -> Option<Vec<u8>> {
        let (hash, salts, user, encrypted) = if owner {
            (
                &self.owner,
                &self.owner[32..48],
                &self.user[..48],
                &self.owner_key,
            )
        } else {
            (&self.user, &self.user[32..48], &[][..], &self.user_key)
        };
        if self.hash(password, &salts[..8], user) != hash[..32] {
            return None;
        }
        let key = self.hash(password, &salts[8..], user);
        let aes = Aes::new(&key).expect("32 bytes");
        Some(aes.cbc_decrypt([0; 16], &encrypted[..32]))
    }

    /// The file encryption key from a password tried as the user
    /// password, and then, if it is given, as the owner password.
    fn file_key(&self, password: &str, owner: bool) -> Option<Vec<u8>> {
        if self.revision >= 5 {
            let password = long_password(password);
            return self
                .long_key(password, false)
                .or_else(|| owner.then(|| self.long_key(password, true)).flatten());
        }
        let padded = padded_password(password);
        let as_user = |padded: &[u8; 32]| {
            let key = self.key(padded);
            self.is_user_key(&key).then_some(key)
        };
        as_user(&padded).or_else(|| {
            owner
                .then(|| as_user(&self.user_password_of_owner(&padded)))
                .flatten()
        })
    }
}

/// The method of a crypt filter dictionary under the version `V`.
fn method_of(
    filter: &Object,
    version: i64,
    resolve: &dyn Fn(&Object) -> Result<Object>,
) -> Result<Method> {
    let filter = resolve(filter)?;
    let dict = filter.as_dict().ok_or_else(|| malformed("CF"))?;
    let cfm = dict
        .get(b"CFM".as_slice())
        .map(resolve)
        .transpose()?
        .unwrap_or(Object::Name(b"None".to_vec()));
    match (cfm.as_name(), version) {
        (Some(b"None"), _) => Ok(Method::Identity),
        (Some(b"V2"), 4) => Ok(Method::Rc4),
        (Some(b"AESV2"), 4) => Ok(Method::Aes128),
        (Some(b"AESV3"), 5) => Ok(Method::Aes256),
        _ => Err(unsupported("CFM", &cfm)),
    }
}

impl Security {
    /// Opens the encryption dictionary with a password; `None` tries the
    /// empty user password only. `id` is the first string of the
    /// trailer's `ID`, and `dictionary` the object of the encryption
    /// dictionary.
    pub(crate) fn open(
        encrypt: &Dict,
        id: &[u8],
        dictionary: Option<u32>,
        password: Option<&str>,
        resolve: &dyn Fn(&Object) -> Result<Object>,
    ) -> Result<Security> {
        let entry = |key: &str| encrypt.get(key.as_bytes()).map(resolve).transpose();
        let filter = entry("Filter")?.unwrap_or(Object::Null);
        if filter.as_name() != Some(b"Standard") {
            return Err(unsupported("Filter", &filter));
        }
        let integer = |key: &str, default: i64| -> Result<i64> {
            match entry(key)? {
                None => Ok(default),
                Some(Object::Int(n)) => Ok(n),
                Some(other) => Err(unsupported(key, &other)),
            }
        };
        let version = integer("V", 0)?;
        let revision = integer("R", 0)?;
        match (version, revision) {
            (1 | 2, 2 | 3) | (4, 4) | (5, 5 | 6) => {}
            (1 | 2 | 4 | 5, _) => return Err(unsupported("R", &Object::Int(revision))),
            _ => return Err(unsupported("V", &Object::Int(version))),
        }
        let length = match version {
            1 => 5,
            5 => 32,
            _ => {
                let bits = integer("Length", if version == 4 { 128 } else { 40 })?;
                if !(40..=128).contains(&bits) || bits % 8 != 0 {
                    return Err(unsupported("Length", &Object::Int(bits)));
                }
                if revision == 2 {
                    5
                } else {
                    (bits / 8) as usize
                }
            }
        };
        let long = version == 5;
        let (hash_length, key_length) = if long { (48, 32) } else { (32, 0) };
        let encrypt_metadata = match entry("EncryptMetadata")? {
            None => true,
            Some(Object::Bool(b)) => b,
            Some(other) => return Err(unsupported("EncryptMetadata", &other)),
        };
        let parameters = Parameters {
            revision,
            length,
            owner: bytes(encrypt, "O", hash_length, resolve)?,
            user: bytes(encrypt, "U", hash_length, resolve)?,
            owner_key: if long {
                bytes(encrypt, "OE", key_length, resolve)?
            } else {
                Vec::new()
            },
            user_key: if long {
                bytes(encrypt, "UE", key_length, resolve)?
            } else {
                Vec::new()
            },
            permissions: match entry("P")? {
                Some(Object::Int(p)) => (p & 0xffff_ffff) as u32,
                _ => return Err(malformed("P")),
            },
            encrypt_metadata,
            id: id.to_vec(),
        };
        let (strings, streams, embedded, filters) = if version >= 4 {
            let filters: BTreeMap<Vec<u8>, Method> = match entry("CF")? {
                None => BTreeMap::new(),
                Some(Object::Dict(cf)) => cf
                    .iter()
                    .map(|(name, filter)| Ok((name.clone(), method_of(filter, version, resolve)?)))
                    .collect::<Result<_>>()?,
                Some(_) => return Err(malformed("CF")),
            };
            let pick = |key: &str, default: Method| -> Result<Method> {
                match entry(key)? {
                    None => Ok(default),
                    Some(Object::Name(name)) => named(&filters, &name),
                    Some(other) => Err(unsupported(key, &other)),
                }
            };
            let streams = pick("StmF", Method::Identity)?;
            (
                pick("StrF", Method::Identity)?,
                streams,
                pick("EFF", streams)?,
                filters,
            )
        } else {
            (Method::Rc4, Method::Rc4, Method::Rc4, BTreeMap::new())
        };
        let key = match password {
            None => parameters
                .file_key("", false)
                .ok_or_else(|| Error::new("a password is required"))?,
            Some(password) => parameters
                .file_key(password, true)
                .ok_or_else(|| Error::new("wrong password"))?,
        };
        Ok(Security {
            key,
            strings,
            streams,
            embedded,
            filters,
            encrypt_metadata,
            dictionary,
        })
    }

    /// The key of an object under a method (Algorithm 1 and 1.A).
    fn object_key(&self, method: Method, r: Ref) -> Vec<u8> {
        if method == Method::Aes256 {
            return self.key.clone();
        }
        let mut input = self.key.clone();
        input.extend_from_slice(&r.num.to_le_bytes()[..3]);
        input.extend_from_slice(&r.generation.to_le_bytes());
        if method == Method::Aes128 {
            input.extend_from_slice(b"sAlT");
        }
        md5(&input)[..(self.key.len() + 5).min(16)].to_vec()
    }

    fn apply(&self, method: Method, r: Ref, data: &[u8]) -> Result<Vec<u8>> {
        match method {
            Method::Identity => Ok(data.to_vec()),
            Method::Rc4 => Ok(rc4(&self.object_key(method, r), data)),
            Method::Aes128 | Method::Aes256 => {
                let malformed = || Error::new(format!("malformed AES padding in object {}", r.num));
                if data.is_empty() {
                    return Ok(Vec::new());
                }
                if !data.len().is_multiple_of(16) || data.len() < 32 {
                    return Err(malformed());
                }
                let aes = Aes::new(&self.object_key(method, r)).ok_or_else(malformed)?;
                let mut plain = aes.cbc_decrypt(std::array::from_fn(|i| data[i]), &data[16..]);
                let pad = usize::from(*plain.last().ok_or_else(malformed)?);
                if !(1..=16).contains(&pad)
                    || plain[plain.len() - pad..]
                        .iter()
                        .any(|&b| usize::from(b) != pad)
                {
                    return Err(malformed());
                }
                plain.truncate(plain.len() - pad);
                Ok(plain)
            }
        }
    }

    fn strings(&self, object: Object, r: Ref) -> Result<Object> {
        Ok(match object {
            Object::String(s) => Object::String(self.apply(self.strings, r, &s)?),
            Object::Array(a) => Object::Array(
                a.into_iter()
                    .map(|o| self.strings(o, r))
                    .collect::<Result<_>>()?,
            ),
            Object::Dict(d) => Object::Dict(self.dict(d, r)?),
            other => other,
        })
    }

    fn dict(&self, dict: Dict, r: Ref) -> Result<Dict> {
        dict.into_iter()
            .map(|(k, v)| Ok((k, self.strings(v, r)?)))
            .collect()
    }

    /// The method of a stream: a `Crypt` filter first in its filters, an
    /// embedded file, or metadata left in the clear.
    fn stream_method(&self, dict: &Dict) -> Result<Method> {
        let first = |key: &[u8]| match dict.get(key) {
            Some(Object::Array(a)) => a.first().cloned(),
            other => other.cloned(),
        };
        if first(b"Filter").as_ref().and_then(Object::as_name) == Some(b"Crypt") {
            let name = first(b"DecodeParms")
                .and_then(|p| p.as_dict().and_then(|d| d.get(b"Name".as_slice()).cloned()))
                .and_then(|n| n.as_name().map(<[u8]>::to_vec))
                .unwrap_or_else(|| b"Identity".to_vec());
            return named(&self.filters, &name);
        }
        let kind = dict.get(b"Type".as_slice()).and_then(Object::as_name);
        Ok(match kind {
            Some(b"Metadata") if !self.encrypt_metadata => Method::Identity,
            Some(b"EmbeddedFile") => self.embedded,
            _ => self.streams,
        })
    }

    /// Decrypts the strings and the stream data of the object `r` as read
    /// from the file. The encryption dictionary and xref streams are not
    /// encrypted.
    pub(crate) fn decrypt(&self, object: Object, r: Ref) -> Result<Object> {
        if self.dictionary == Some(r.num) {
            return Ok(object);
        }
        match object {
            Object::Stream(stream) => {
                if stream
                    .dict
                    .get(b"Type".as_slice())
                    .and_then(Object::as_name)
                    == Some(b"XRef")
                {
                    return Ok(Object::Stream(stream));
                }
                let method = self.stream_method(&stream.dict)?;
                let data = self.apply(method, r, &stream.data)?;
                Ok(Object::Stream(Stream {
                    dict: self.dict(stream.dict, r)?,
                    data,
                }))
            }
            other => self.strings(other, r),
        }
    }
}

/// The method of a crypt filter by its name.
fn named(filters: &BTreeMap<Vec<u8>, Method>, name: &[u8]) -> Result<Method> {
    if name == b"Identity" {
        return Ok(Method::Identity);
    }
    filters.get(name).copied().ok_or_else(|| {
        Error::new(format!(
            "unknown crypt filter {}",
            String::from_utf8_lossy(name)
        ))
    })
}

#[cfg(test)]
mod tests;
