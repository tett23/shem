"""Writes PDFs of many small CalRGB images: small_images.py <directory>.

Each PDF holds 2^21 pixels in images of side S; `few` draws each pixel from
256 colors, `many` from all 24-bit colors, by a fixed seed."""
import random, sys, zlib

SPACE = b"[/CalRGB << /WhitePoint [0.9505 1 1.089] /Gamma [2.2 2.2 2.2] >>]"

def write(path, side, colors):
    rng = random.Random(1)
    table = [rng.randbytes(3) for _ in range(colors)] if colors else None
    count = (1 << 21) // (side * side)
    objs = [b"<< /Type /Catalog /Pages 2 0 R >>", b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"]
    names = b" ".join(b"/I%d %d 0 R" % (i, i + 5) for i in range(count))
    objs.append(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R"
                b" /Resources << /XObject << " + names + b" >> >> >>")
    body = b"".join(b"q 3 0 0 3 %d %d cm /I%d Do Q\n" % (i % 64 * 3, i // 64 % 64 * 3, i) for i in range(count))
    objs.append(b"<< /Length %d >>\nstream\n" % len(body) + body + b"\nendstream")
    for _ in range(count):
        n = side * side
        data = zlib.compress(b"".join(rng.choices(table, k=n)) if table else rng.randbytes(3 * n), 1)
        objs.append(b"<< /Type /XObject /Subtype /Image /Width %d /Height %d /BitsPerComponent 8 /ColorSpace "
                    % (side, side) + SPACE + b" /Filter /FlateDecode /Length %d >>\nstream\n" % len(data)
                    + data + b"\nendstream")
    out, at = bytearray(b"%PDF-1.7\n"), []
    for i, o in enumerate(objs, 1):
        at.append(len(out)); out += b"%d 0 obj\n" % i + o + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1)
    out += b"".join(b"%010d 00000 n \n" % a for a in at)
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, xref)
    open(path, "wb").write(out)

for side in (32, 128, 512):
    for name, colors in (("few", 256), ("many", 0)):
        write(f"{sys.argv[1]}/{name}{side}.pdf", side, colors)
