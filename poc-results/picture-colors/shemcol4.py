"""Compares fixed tables with tables fitted to the pixels of each image:
shemcol4.py <shem> <working directory> <magazine.pdf> <monet.pdf>"""
import collections, hashlib, os, re, shutil, statistics as s, subprocess, sys

shem, work, magazine, monet = sys.argv[1:]
pages = work + "/pages"
books = {"magazine": magazine, "monet": monet}
books |= {n: f"{work}/{n}.pdf" for n in ("few32", "many32", "few128", "many128", "few512", "many512")}
versions = {"base": {}, "b18": {"SHEM_BITS": "18"}, "b20": {"SHEM_BITS": "20"}, "b22": {"SHEM_BITS": "22"},
            "b18fit": {"SHEM_BITS": "18", "SHEM_FIT": "1"}, "b20fit": {"SHEM_BITS": "20", "SHEM_FIT": "1"},
            "b22fit": {"SHEM_BITS": "22", "SHEM_FIT": "1"}}
rows = collections.defaultdict(list)
for i in range(5):
    for b, p in books.items():
        for v, e in versions.items():
            shutil.rmtree(pages, ignore_errors=True); os.makedirs(pages); load = os.getloadavg()[0]
            x = subprocess.run(["/usr/bin/time", "-l", shem, "render", "--dpi", "156", p, pages],
                               capture_output=True, text=True, env={**os.environ, **e})
            assert x.returncode == 0, x.stderr
            g = lambda q: float(re.search(q, x.stderr).group(1))
            h = hashlib.md5(b"".join(open(pages + "/" + f, "rb").read() for f in sorted(os.listdir(pages)))).hexdigest()[:10]
            row = (load, g(r"([\d.]+) real"), g(r"([\d.]+) user"), g(r"(\d+)  instr") / 1e9, g(r"(\d+)  maximum") / 1e6, h)
            rows[b, v].append(row)
            print(i, b, v, *row, sep="\t", flush=True, file=open("shemcol4.tsv", "a"))
