//! CFF predefined tables from Adobe Technical Note 5176, Appendices A–C.

// SID to name.
#[rustfmt::skip]
pub(super) const STANDARD_STRINGS: [&[u8]; 391] = [
    b".notdef", b"space", b"exclam", b"quotedbl", b"numbersign", b"dollar", b"percent",
    b"ampersand", b"quoteright", b"parenleft", b"parenright", b"asterisk", b"plus", b"comma",
    b"hyphen", b"period", b"slash", b"zero", b"one", b"two", b"three", b"four", b"five", b"six",
    b"seven", b"eight", b"nine", b"colon", b"semicolon", b"less", b"equal", b"greater",
    b"question", b"at", b"A", b"B", b"C", b"D", b"E", b"F", b"G", b"H", b"I", b"J", b"K", b"L",
    b"M", b"N", b"O", b"P", b"Q", b"R", b"S", b"T", b"U", b"V", b"W", b"X", b"Y", b"Z",
    b"bracketleft", b"backslash", b"bracketright", b"asciicircum", b"underscore", b"quoteleft",
    b"a", b"b", b"c", b"d", b"e", b"f", b"g", b"h", b"i", b"j", b"k", b"l", b"m", b"n", b"o",
    b"p", b"q", b"r", b"s", b"t", b"u", b"v", b"w", b"x", b"y", b"z", b"braceleft", b"bar",
    b"braceright", b"asciitilde", b"exclamdown", b"cent", b"sterling", b"fraction", b"yen",
    b"florin", b"section", b"currency", b"quotesingle", b"quotedblleft", b"guillemotleft",
    b"guilsinglleft", b"guilsinglright", b"fi", b"fl", b"endash", b"dagger", b"daggerdbl",
    b"periodcentered", b"paragraph", b"bullet", b"quotesinglbase", b"quotedblbase",
    b"quotedblright", b"guillemotright", b"ellipsis", b"perthousand", b"questiondown", b"grave",
    b"acute", b"circumflex", b"tilde", b"macron", b"breve", b"dotaccent", b"dieresis", b"ring",
    b"cedilla", b"hungarumlaut", b"ogonek", b"caron", b"emdash", b"AE", b"ordfeminine", b"Lslash",
    b"Oslash", b"OE", b"ordmasculine", b"ae", b"dotlessi", b"lslash", b"oslash", b"oe",
    b"germandbls", b"onesuperior", b"logicalnot", b"mu", b"trademark", b"Eth", b"onehalf",
    b"plusminus", b"Thorn", b"onequarter", b"divide", b"brokenbar", b"degree", b"thorn",
    b"threequarters", b"twosuperior", b"registered", b"minus", b"eth", b"multiply",
    b"threesuperior", b"copyright", b"Aacute", b"Acircumflex", b"Adieresis", b"Agrave", b"Aring",
    b"Atilde", b"Ccedilla", b"Eacute", b"Ecircumflex", b"Edieresis", b"Egrave", b"Iacute",
    b"Icircumflex", b"Idieresis", b"Igrave", b"Ntilde", b"Oacute", b"Ocircumflex", b"Odieresis",
    b"Ograve", b"Otilde", b"Scaron", b"Uacute", b"Ucircumflex", b"Udieresis", b"Ugrave",
    b"Yacute", b"Ydieresis", b"Zcaron", b"aacute", b"acircumflex", b"adieresis", b"agrave",
    b"aring", b"atilde", b"ccedilla", b"eacute", b"ecircumflex", b"edieresis", b"egrave",
    b"iacute", b"icircumflex", b"idieresis", b"igrave", b"ntilde", b"oacute", b"ocircumflex",
    b"odieresis", b"ograve", b"otilde", b"scaron", b"uacute", b"ucircumflex", b"udieresis",
    b"ugrave", b"yacute", b"ydieresis", b"zcaron", b"exclamsmall", b"Hungarumlautsmall",
    b"dollaroldstyle", b"dollarsuperior", b"ampersandsmall", b"Acutesmall", b"parenleftsuperior",
    b"parenrightsuperior", b"twodotenleader", b"onedotenleader", b"zerooldstyle", b"oneoldstyle",
    b"twooldstyle", b"threeoldstyle", b"fouroldstyle", b"fiveoldstyle", b"sixoldstyle",
    b"sevenoldstyle", b"eightoldstyle", b"nineoldstyle", b"commasuperior", b"threequartersemdash",
    b"periodsuperior", b"questionsmall", b"asuperior", b"bsuperior", b"centsuperior",
    b"dsuperior", b"esuperior", b"isuperior", b"lsuperior", b"msuperior", b"nsuperior",
    b"osuperior", b"rsuperior", b"ssuperior", b"tsuperior", b"ff", b"ffi", b"ffl",
    b"parenleftinferior", b"parenrightinferior", b"Circumflexsmall", b"hyphensuperior",
    b"Gravesmall", b"Asmall", b"Bsmall", b"Csmall", b"Dsmall", b"Esmall", b"Fsmall", b"Gsmall",
    b"Hsmall", b"Ismall", b"Jsmall", b"Ksmall", b"Lsmall", b"Msmall", b"Nsmall", b"Osmall",
    b"Psmall", b"Qsmall", b"Rsmall", b"Ssmall", b"Tsmall", b"Usmall", b"Vsmall", b"Wsmall",
    b"Xsmall", b"Ysmall", b"Zsmall", b"colonmonetary", b"onefitted", b"rupiah", b"Tildesmall",
    b"exclamdownsmall", b"centoldstyle", b"Lslashsmall", b"Scaronsmall", b"Zcaronsmall",
    b"Dieresissmall", b"Brevesmall", b"Caronsmall", b"Dotaccentsmall", b"Macronsmall",
    b"figuredash", b"hypheninferior", b"Ogoneksmall", b"Ringsmall", b"Cedillasmall",
    b"questiondownsmall", b"oneeighth", b"threeeighths", b"fiveeighths", b"seveneighths",
    b"onethird", b"twothirds", b"zerosuperior", b"foursuperior", b"fivesuperior", b"sixsuperior",
    b"sevensuperior", b"eightsuperior", b"ninesuperior", b"zeroinferior", b"oneinferior",
    b"twoinferior", b"threeinferior", b"fourinferior", b"fiveinferior", b"sixinferior",
    b"seveninferior", b"eightinferior", b"nineinferior", b"centinferior", b"dollarinferior",
    b"periodinferior", b"commainferior", b"Agravesmall", b"Aacutesmall", b"Acircumflexsmall",
    b"Atildesmall", b"Adieresissmall", b"Aringsmall", b"AEsmall", b"Ccedillasmall",
    b"Egravesmall", b"Eacutesmall", b"Ecircumflexsmall", b"Edieresissmall", b"Igravesmall",
    b"Iacutesmall", b"Icircumflexsmall", b"Idieresissmall", b"Ethsmall", b"Ntildesmall",
    b"Ogravesmall", b"Oacutesmall", b"Ocircumflexsmall", b"Otildesmall", b"Odieresissmall",
    b"OEsmall", b"Oslashsmall", b"Ugravesmall", b"Uacutesmall", b"Ucircumflexsmall",
    b"Udieresissmall", b"Yacutesmall", b"Thornsmall", b"Ydieresissmall", b"001.000", b"001.001",
    b"001.002", b"001.003", b"Black", b"Bold", b"Book", b"Light", b"Medium", b"Regular", b"Roman",
    b"Semibold",
];

// Predefined encodings: character code to SID, with 0 for unencoded.
#[rustfmt::skip]
pub(super) const STANDARD_ENCODING: [u16; 256] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48,
    49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71,
    72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94,
    95, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 0, 111,
    112, 113, 114, 0, 115, 116, 117, 118, 119, 120, 121, 122, 0, 123, 0, 124, 125, 126, 127, 128,
    129, 130, 131, 0, 132, 133, 0, 134, 135, 136, 137, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 138, 0, 139, 0, 0, 0, 0, 140, 141, 142, 143, 0, 0, 0, 0, 0, 144, 0, 0, 0, 145, 0, 0,
    146, 147, 148, 149, 0, 0, 0, 0,
];

#[rustfmt::skip]
pub(super) const EXPERT_ENCODING: [u16; 256] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 1, 229, 230, 0, 231, 232, 233, 234, 235, 236, 237, 238, 13, 14, 15, 99, 239, 240, 241, 242,
    243, 244, 245, 246, 247, 248, 27, 28, 249, 250, 251, 252, 0, 253, 254, 255, 256, 257, 0, 0, 0,
    258, 0, 0, 259, 260, 261, 262, 0, 0, 263, 264, 265, 0, 266, 109, 110, 267, 268, 269, 0, 270,
    271, 272, 273, 274, 275, 276, 277, 278, 279, 280, 281, 282, 283, 284, 285, 286, 287, 288, 289,
    290, 291, 292, 293, 294, 295, 296, 297, 298, 299, 300, 301, 302, 303, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 304, 305, 306,
    0, 0, 307, 308, 309, 310, 311, 0, 312, 0, 0, 313, 0, 0, 314, 315, 0, 0, 316, 317, 318, 0, 0,
    0, 158, 155, 163, 319, 320, 321, 322, 323, 324, 325, 0, 0, 326, 150, 164, 169, 327, 328, 329,
    330, 331, 332, 333, 334, 335, 336, 337, 338, 339, 340, 341, 342, 343, 344, 345, 346, 347, 348,
    349, 350, 351, 352, 353, 354, 355, 356, 357, 358, 359, 360, 361, 362, 363, 364, 365, 366, 367,
    368, 369, 370, 371, 372, 373, 374, 375, 376, 377, 378,
];

// Predefined Expert charsets: GID to SID, including .notdef at GID 0.
#[rustfmt::skip]
pub(super) const EXPERT_CHARSET: [u16; 166] = [
    0, 1, 229, 230, 231, 232, 233, 234, 235, 236, 237, 238, 13, 14, 15, 99, 239, 240, 241, 242,
    243, 244, 245, 246, 247, 248, 27, 28, 249, 250, 251, 252, 253, 254, 255, 256, 257, 258, 259,
    260, 261, 262, 263, 264, 265, 266, 109, 110, 267, 268, 269, 270, 271, 272, 273, 274, 275, 276,
    277, 278, 279, 280, 281, 282, 283, 284, 285, 286, 287, 288, 289, 290, 291, 292, 293, 294, 295,
    296, 297, 298, 299, 300, 301, 302, 303, 304, 305, 306, 307, 308, 309, 310, 311, 312, 313, 314,
    315, 316, 317, 318, 158, 155, 163, 319, 320, 321, 322, 323, 324, 325, 326, 150, 164, 169, 327,
    328, 329, 330, 331, 332, 333, 334, 335, 336, 337, 338, 339, 340, 341, 342, 343, 344, 345, 346,
    347, 348, 349, 350, 351, 352, 353, 354, 355, 356, 357, 358, 359, 360, 361, 362, 363, 364, 365,
    366, 367, 368, 369, 370, 371, 372, 373, 374, 375, 376, 377, 378,
];

#[rustfmt::skip]
pub(super) const EXPERT_SUBSET_CHARSET: [u16; 87] = [
    0, 1, 231, 232, 235, 236, 237, 238, 13, 14, 15, 99, 239, 240, 241, 242, 243, 244, 245, 246,
    247, 248, 27, 28, 249, 250, 251, 253, 254, 255, 256, 257, 258, 259, 260, 261, 262, 263, 264,
    265, 266, 109, 110, 267, 268, 269, 270, 272, 300, 301, 302, 305, 314, 315, 158, 155, 163, 320,
    321, 322, 323, 324, 325, 326, 150, 164, 169, 327, 328, 329, 330, 331, 332, 333, 334, 335, 336,
    337, 338, 339, 340, 341, 342, 343, 344, 345, 346,
];
