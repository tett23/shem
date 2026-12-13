//! A synthetic CMYK output profile with both relative transforms.

fn fixture_lut(forward: bool) -> Vec<u8> {
    let (input, output) = if forward { (4, 3) } else { (3, 4) };
    let mut tag = vec![0; 52];
    tag[..4].copy_from_slice(b"mft2");
    tag[8..11].copy_from_slice(&[input, output, 2]);
    for at in [12, 28, 44] {
        tag[at..at + 4].copy_from_slice(&65536u32.to_be_bytes());
    }
    tag[48..52].copy_from_slice(&[0, 2, 0, 2]);
    for _ in 0..input {
        tag.extend([0, 0, 255, 255]);
    }
    for vertex in 0..(1 << input) {
        for channel in 0..output {
            let high = vertex & (1 << (input - 1 - channel % input)) != 0;
            tag.extend(if high { [255, 255] } else { [0, 0] });
        }
    }
    for _ in 0..output {
        tag.extend([0, 0, 255, 255]);
    }
    tag
}

pub(crate) fn fixture_profile() -> Vec<u8> {
    let tags = [
        (b"A2B1", fixture_lut(true)),
        (b"B2A1", fixture_lut(false)),
        (
            b"wtpt",
            b"XYZ \0\0\0\0\0\0\xf0\0\0\x01\0\0\0\0\xc0\0".to_vec(),
        ),
    ];
    let mut profile = vec![0; 132 + tags.len() * 12];
    profile[8] = 4;
    profile[12..24].copy_from_slice(b"prtrCMYKXYZ ");
    profile[36..40].copy_from_slice(b"acsp");
    profile[128..132].copy_from_slice(&(tags.len() as u32).to_be_bytes());
    for (i, (signature, tag)) in tags.into_iter().enumerate() {
        let at = 132 + i * 12;
        let offset = profile.len() as u32;
        profile[at..at + 4].copy_from_slice(signature);
        profile[at + 4..at + 8].copy_from_slice(&offset.to_be_bytes());
        profile[at + 8..at + 12].copy_from_slice(&(tag.len() as u32).to_be_bytes());
        profile.extend(tag);
        profile.resize(profile.len().next_multiple_of(4), 0);
    }
    let size = profile.len() as u32;
    profile[..4].copy_from_slice(&size.to_be_bytes());
    profile
}
