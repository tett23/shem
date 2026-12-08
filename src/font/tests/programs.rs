//! An embedded font program is decoded once for each stream and each kind
//! of program read from it, whatever the number of the fonts that refer to
//! it (docs/adr/0057, docs/adr/0060).

use super::{simple_truetype_font, square_font, stream};
use crate::font::{FontCache, PROGRAM_DECODES};
use crate::pdf::tests::build_pdf_bytes;
use crate::pdf::{Document, Object, Ref};
use crate::png::zlib;
use crate::raster::Canvas;
use crate::render::{check_page_with, render_page_with};

/// The objects of a PDF of one page: the first four are the catalog, the
/// page tree, the page and its content.
struct Builder(Vec<Vec<u8>>);

impl Builder {
    fn new() -> Builder {
        Builder(vec![Vec::new(); 4])
    }

    /// Adds an object and gives its number.
    fn add(&mut self, body: impl Into<Vec<u8>>) -> usize {
        self.0.push(body.into());
        self.0.len()
    }

    /// A Type 0 font of a TrueType program in the stream `file`.
    fn type0(&mut self, file: usize) -> usize {
        self.type0_of("/CIDFontType2", "/FontFile2", file)
    }

    /// A Type 0 font of a CIDFont of the given Subtype, whose descriptor
    /// refers to the stream `file` by the given key.
    fn type0_of(&mut self, subtype: &str, key: &str, file: usize) -> usize {
        let descriptor = self.add(format!(
            "<< /Type /FontDescriptor /FontName /X /Flags 4 {key} {file} 0 R >>"
        ));
        let descendant = self.add(format!(
            "<< /Type /Font /Subtype {subtype} /BaseFont /X /FontDescriptor {descriptor} 0 R /W [1 [1000]] >>"
        ));
        self.add(format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /X /Encoding /Identity-H /DescendantFonts [{descendant} 0 R] >>"
        ))
    }

    /// A simple font of the given entries, with a descriptor of the given
    /// entries.
    fn simple(&mut self, font: &str, descriptor: &str) -> usize {
        let descriptor = self.add(format!(
            "<< /Type /FontDescriptor /FontName /X {descriptor} >>"
        ));
        self.add(format!(
            "<< /Type /Font /BaseFont /X /FontDescriptor {descriptor} 0 R {font} >>"
        ))
    }

    /// The PDF whose page has the fonts as `/F0`, `/F1` and so on.
    fn finish(mut self, fonts: &[usize], content: &str) -> Vec<u8> {
        let names: String = fonts
            .iter()
            .enumerate()
            .map(|(i, num)| format!("/F{i} {num} 0 R "))
            .collect();
        self.0[0] = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
        self.0[1] = b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec();
        self.0[2] = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << {names}>> >> /Contents 4 0 R >>"
        )
        .into_bytes();
        self.0[3] = stream("", content.as_bytes());
        build_pdf_bytes(&self.0, "")
    }
}

/// How many font programs `f` decoded on this thread.
fn decodes<T>(f: impl FnOnce() -> T) -> (T, usize) {
    PROGRAM_DECODES.with(|count| count.set(0));
    let out = f();
    (out, PROGRAM_DECODES.with(|count| count.get()))
}

/// The page checked and then rendered with one cache: the image, the
/// decoded programs and the fonts read.
fn draw(data: &[u8]) -> (Canvas, usize, usize) {
    let doc = Document::parse(data).unwrap();
    let pages = doc.pages().unwrap();
    let cache = FontCache::new();
    let (canvas, decoded) = decodes(|| {
        check_page_with(&doc, &pages[0], 72, &cache).unwrap();
        render_page_with(&doc, &pages[0], 72, &cache).unwrap()
    });
    (canvas, decoded, cache.loads())
}

/// A square of 4 points for each of `fonts` fonts, in rows of eight.
fn squares(fonts: usize) -> String {
    (0..fonts)
        .map(|i| {
            format!(
                "BT /F{i} 4 Tf 1 0 0 1 {} {} Tm <0001> Tj ET ",
                i % 8 * 5,
                i / 8 * 5
            )
        })
        .collect()
}

/// `fonts` Type 0 fonts, each with its own dictionaries, over `files`
/// copies of the same program, used in turn.
fn type0_fonts(fonts: usize, files: usize) -> Vec<u8> {
    let mut builder = Builder::new();
    let files: Vec<usize> = (0..files)
        .map(|_| builder.add(stream("", &square_font())))
        .collect();
    let fonts: Vec<usize> = (0..fonts)
        .map(|i| builder.type0(files[i % files.len()]))
        .collect();
    builder.finish(&fonts, &squares(fonts.len()))
}

#[test]
fn adr0060_i2_forty_type0_fonts_of_one_stream_decode_it_once() {
    let (shared, decoded, loads) = draw(&type0_fonts(40, 1));
    assert_eq!((decoded, loads), (1, 40));
    let (separate, decoded, loads) = draw(&type0_fonts(40, 40));
    assert_eq!((decoded, loads), (40, 40));
    assert!(shared == separate);
    assert_eq!(shared.pixel(1, 38), [0, 0, 0]);
    assert_eq!(shared.pixel(36, 18), [0, 0, 0]);
    assert_eq!(shared.pixel(1, 14), [255, 255, 255]);
}

#[test]
fn adr0060_i2_two_type0_fonts_of_two_streams_decode_both() {
    let (_, decoded, loads) = draw(&type0_fonts(2, 2));
    assert_eq!((decoded, loads), (2, 2));
}

#[test]
fn adr0060_i2_one_type0_font_decodes_its_stream_once() {
    let (_, decoded, loads) = draw(&type0_fonts(1, 1));
    assert_eq!((decoded, loads), (1, 1));
}

#[test]
fn adr0060_i2_direct_font_dictionaries_share_the_program_of_the_cache() {
    let data = type0_fonts(1, 1);
    let doc = Document::parse(&data).unwrap();
    // Object 8 is the Type 0 font dictionary.
    let direct = doc
        .resolve(&Object::Ref(Ref {
            num: 8,
            generation: 0,
        }))
        .unwrap();
    assert!(matches!(direct, Object::Dict(_)));
    let cache = FontCache::new();
    let ((), decoded) = decodes(|| {
        (0..3).for_each(|_| {
            let font = cache.get(&doc, &direct).unwrap();
            assert!(!font.outline(1).unwrap().is_empty());
        });
    });
    assert_eq!((decoded, cache.loads()), (1, 0));
}

#[test]
fn adr0060_i2_a_simple_and_a_type0_font_share_a_truetype_stream() {
    let pdf = |shared: bool| {
        let mut builder = Builder::new();
        let program = stream("", &simple_truetype_font(1));
        let first = builder.add(program.clone());
        let second = if shared { first } else { builder.add(program) };
        let composite = builder.type0(first);
        let simple = builder.simple(
            "/Subtype /TrueType /Encoding /WinAnsiEncoding /FirstChar 65 /LastChar 65 /Widths [1000]",
            &format!("/Flags 32 /FontFile2 {second} 0 R"),
        );
        builder.finish(
            &[composite, simple],
            "BT /F0 4 Tf 1 0 0 1 2 2 Tm <0001> Tj /F1 4 Tf 1 0 0 1 12 2 Tm <41> Tj ET",
        )
    };
    let (shared, decoded, loads) = draw(&pdf(true));
    assert_eq!((decoded, loads), (1, 2));
    let (separate, decoded, _) = draw(&pdf(false));
    assert_eq!(decoded, 2);
    assert!(shared == separate);
    assert_eq!(shared.pixel(3, 36), [0, 0, 0]);
    assert_eq!(shared.pixel(13, 36), [0, 0, 0]);
}

#[test]
fn adr0060_i2_simple_fonts_of_different_encodings_share_a_type1c_stream() {
    let pdf = |shared: bool| {
        let mut builder = Builder::new();
        let program = stream("/Subtype /Type1C", &super::type1c::font());
        let first = builder.add(program.clone());
        let second = if shared { first } else { builder.add(program) };
        let fonts: Vec<usize> = [(first, ""), (second, "/Encoding /WinAnsiEncoding")]
            .into_iter()
            .map(|(file, encoding)| {
                builder.simple(
                    &format!(
                        "/Subtype /Type1 /FirstChar 32 /LastChar 34 /Widths [400 900 0] {encoding}"
                    ),
                    &format!("/Flags 4 /FontFile3 {file} 0 R /MissingWidth 1200"),
                )
            })
            .collect();
        builder.finish(
            &fonts,
            "BT /F0 10 Tf 3 2 Td <2041> Tj /F1 10 Tf 0 14 Td <E9> Tj ET",
        )
    };
    let (shared, decoded, loads) = draw(&pdf(true));
    assert_eq!((decoded, loads), (1, 2));
    let (separate, decoded, _) = draw(&pdf(false));
    assert_eq!(decoded, 2);
    assert!(shared == separate);
    assert_eq!(shared.pixel(4, 30), [0, 0, 0]);
    assert_eq!(shared.pixel(4, 16), [0, 0, 0]);
}

#[test]
fn adr0060_i2_simple_fonts_share_a_type1_stream() {
    let pdf = |shared: bool| {
        let mut builder = Builder::new();
        // Object 7 of the Type 1 fixture is its FontFile.
        let program = super::type1::objects("", "", false).swap_remove(6);
        let first = builder.add(program.clone());
        let second = if shared { first } else { builder.add(program) };
        let fonts: Vec<usize> = [(first, ""), (second, "/Encoding /WinAnsiEncoding")]
            .into_iter()
            .map(|(file, encoding)| {
                builder.simple(
                    &format!(
                        "/Subtype /Type1 /FirstChar 32 /LastChar 34 /Widths [400 900 0] {encoding}"
                    ),
                    &format!("/Flags 4 /FontFile {file} 0 R /MissingWidth 1200"),
                )
            })
            .collect();
        builder.finish(
            &fonts,
            "BT /F0 10 Tf 3 2 Td <2041> Tj /F1 10 Tf 0 14 Td <E9> Tj ET",
        )
    };
    let (shared, decoded, loads) = draw(&pdf(true));
    assert_eq!((decoded, loads), (1, 2));
    let (separate, decoded, _) = draw(&pdf(false));
    assert_eq!(decoded, 2);
    assert!(shared == separate);
    assert_eq!(shared.pixel(4, 30), [0, 0, 0]);
    assert_eq!(shared.pixel(4, 16), [0, 0, 0]);
}

/// The errors of reading each of the fonts of a document, with one cache,
/// and the programs decoded.
fn load_errors(data: &[u8], fonts: &[usize]) -> (Vec<String>, usize) {
    let doc = Document::parse(data).unwrap();
    let cache = FontCache::new();
    decodes(|| {
        fonts
            .iter()
            .map(|&num| {
                let font = Object::Ref(Ref {
                    num: num as u32,
                    generation: 0,
                });
                cache.get(&doc, &font).err().unwrap().to_string()
            })
            .collect()
    })
}

#[test]
fn adr0060_i2_a_malformed_program_is_the_same_error_for_every_font() {
    let pdf = |shared: bool| {
        let mut builder = Builder::new();
        let program = stream("", b"not a font program");
        let first = builder.add(program.clone());
        let second = if shared { first } else { builder.add(program) };
        let fonts = vec![builder.type0(first), builder.type0(second)];
        (builder.finish(&fonts, ""), fonts)
    };
    let (data, fonts) = pdf(true);
    let (shared, decoded) = load_errors(&data, &fonts);
    assert_eq!(decoded, 1);
    let (data, fonts) = pdf(false);
    let (separate, decoded) = load_errors(&data, &fonts);
    assert_eq!(decoded, 2);
    assert_eq!(shared, separate);
    assert_eq!(shared[0], shared[1]);
}

#[test]
fn adr0057_a1_forty_type0_fonts_of_a_64_mib_stream_decode_it_once() {
    let mut builder = Builder::new();
    let file = builder.add(stream("/Filter /FlateDecode", &zlib(&vec![0u8; 1 << 26])));
    let fonts: Vec<usize> = (0..40).map(|_| builder.type0(file)).collect();
    let data = builder.finish(&fonts, "");
    let (errors, decoded) = load_errors(&data, &fonts);
    assert_eq!(decoded, 1);
    assert_eq!(errors.len(), 40);
    assert!(errors.iter().all(|error| *error == errors[0]), "{errors:?}");
}

/// The reference to the object `num`.
fn reference(num: usize) -> Object {
    Object::Ref(Ref {
        num: u32::try_from(num).unwrap(),
        generation: 0,
    })
}

/// Code `code` shown in each of `fonts` fonts at 4 points, in rows of
/// eight.
fn shows(fonts: usize, code: &str) -> String {
    (0..fonts)
        .map(|i| {
            format!(
                "BT /F{i} 4 Tf 1 0 0 1 {} {} Tm <{code}> Tj ET ",
                i % 8 * 5,
                i / 8 * 5
            )
        })
        .collect()
}

/// The FontFile stream of the Type 1 fixture.
fn type1_stream() -> Vec<u8> {
    // Object 7 of the Type 1 fixture is its FontFile.
    super::type1::objects("", "", false).swap_remove(6)
}

/// A simple Type 1 font whose descriptor refers to the stream `file` by
/// the given key.
fn type1_font(builder: &mut Builder, key: &str, file: usize) -> usize {
    builder.simple(
        "/Subtype /Type1 /FirstChar 32 /LastChar 34 /Widths [400 900 0]",
        &format!("/Flags 4 {key} {file} 0 R /MissingWidth 1200"),
    )
}

/// After the cache read the font `font`, whether the decoded bytes of the
/// stream `file` are still allocated.
fn decoded_bytes_live(data: &[u8], font: usize, file: usize) -> bool {
    let doc = Document::parse(data).unwrap();
    let cache = FontCache::new();
    let _font = cache.get(&doc, &reference(font)).unwrap();
    cache.decoded_bytes_live(Ref {
        num: u32::try_from(file).unwrap(),
        generation: 0,
    })
}

#[test]
fn adr0060_i1_the_truetype_table_keeps_the_decoded_bytes() {
    let mut builder = Builder::new();
    let file = builder.add(stream("", &square_font()));
    let font = builder.type0(file);
    let data = builder.finish(&[font], "");
    assert!(decoded_bytes_live(&data, font, file));
}

#[test]
fn adr0060_i1_a_type1c_program_drops_the_decoded_bytes() {
    let mut builder = Builder::new();
    let file = builder.add(stream("/Subtype /Type1C", &super::type1c::font()));
    let font = type1_font(&mut builder, "/FontFile3", file);
    let data = builder.finish(&[font], "");
    assert!(!decoded_bytes_live(&data, font, file));
}

#[test]
fn adr0060_i1_a_type1_program_drops_the_decoded_bytes() {
    let mut builder = Builder::new();
    let file = builder.add(type1_stream());
    let font = type1_font(&mut builder, "/FontFile", file);
    let data = builder.finish(&[font], "");
    assert!(!decoded_bytes_live(&data, font, file));
}

#[test]
fn adr0060_i2_forty_type0_fonts_of_one_cff_stream_decode_it_once() {
    let pdf = |files: usize| {
        let mut builder = Builder::new();
        let files: Vec<usize> = (0..files)
            .map(|_| builder.add(stream("/Subtype /CIDFontType0C", &super::type1c::font())))
            .collect();
        let fonts: Vec<usize> = (0..40)
            .map(|i| builder.type0_of("/CIDFontType0", "/FontFile3", files[i % files.len()]))
            .collect();
        builder.finish(&fonts, &shows(fonts.len(), "0001"))
    };
    let (shared, decoded, loads) = draw(&pdf(1));
    assert_eq!((decoded, loads), (1, 40));
    let (separate, decoded, _) = draw(&pdf(40));
    assert_eq!(decoded, 40);
    assert!(shared == separate);
    assert!(shared.pixels.contains(&0));
}

#[test]
fn adr0060_i2_forty_simple_fonts_of_one_type1_stream_decode_it_once() {
    let pdf = |files: usize| {
        let mut builder = Builder::new();
        let files: Vec<usize> = (0..files).map(|_| builder.add(type1_stream())).collect();
        let fonts: Vec<usize> = (0..40)
            .map(|i| type1_font(&mut builder, "/FontFile", files[i % files.len()]))
            .collect();
        builder.finish(&fonts, &shows(fonts.len(), "22"))
    };
    let (shared, decoded, loads) = draw(&pdf(1));
    assert_eq!((decoded, loads), (1, 40));
    let (separate, decoded, _) = draw(&pdf(40));
    assert_eq!(decoded, 40);
    assert!(shared == separate);
    assert!(shared.pixels.iter().any(|&p| p < 255));
}

#[test]
fn adr0060_i2_an_opentype_stream_read_as_cff_and_type1c_decodes_at_most_twice() {
    use super::opentype::{CFF, cff_tables, sfnt};
    let pdf = |shared: bool| {
        let mut builder = Builder::new();
        let program = stream(
            "/Subtype /OpenType",
            &sfnt(CFF, &cff_tables(&super::type1c::font())),
        );
        let first = builder.add(program.clone());
        let second = if shared { first } else { builder.add(program) };
        let fonts = vec![
            builder.type0_of("/CIDFontType0", "/FontFile3", first),
            type1_font(&mut builder, "/FontFile3", second),
        ];
        builder.finish(
            &fonts,
            "BT /F0 4 Tf 1 0 0 1 2 2 Tm <0001> Tj /F1 4 Tf 1 0 0 1 12 2 Tm <22> Tj ET",
        )
    };
    let (shared, decoded, loads) = draw(&pdf(true));
    assert!(decoded <= 2, "{decoded} decodes");
    assert_eq!(loads, 2);
    let (separate, decoded, _) = draw(&pdf(false));
    assert_eq!(decoded, 2);
    assert!(shared == separate);
    assert!(shared.pixels.contains(&0));
}

#[test]
fn adr0060_i2_an_opentype_stream_read_as_truetype_by_forty_fonts_decodes_once() {
    use super::opentype::truetype_opentype;
    let mut builder = Builder::new();
    let file = builder.add(stream(
        "/Subtype /OpenType",
        &truetype_opentype(&simple_truetype_font(1)),
    ));
    let fonts: Vec<usize> = (0..40)
        .map(|i| {
            if i % 2 == 0 {
                builder.simple(
                    "/Subtype /TrueType /Encoding /WinAnsiEncoding /FirstChar 65 /LastChar 65 /Widths [1000]",
                    &format!("/Flags 32 /FontFile3 {file} 0 R"),
                )
            } else {
                builder.type0_of("/CIDFontType2", "/FontFile3", file)
            }
        })
        .collect();
    let content: String = (0..fonts.len())
        .map(|i| {
            format!(
                "BT /F{i} 4 Tf 1 0 0 1 {} {} Tm <{}> Tj ET ",
                i % 8 * 5,
                i / 8 * 5,
                if i % 2 == 0 { "41" } else { "0001" }
            )
        })
        .collect();
    let (canvas, decoded, loads) = draw(&builder.finish(&fonts, &content));
    assert_eq!((decoded, loads), (1, 40));
    assert!(canvas.pixels.contains(&0));
}
