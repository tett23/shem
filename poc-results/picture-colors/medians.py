import sys,statistics as s,collections
for f in sys.argv[1:]:
    print(f); r=collections.defaultdict(list)
    for l in open(f):
        c=l.rstrip("\n").split("\t"); r[c[1],c[2]].append(c[3:])
    for k,v in r.items():
        c=list(zip(*v)); print(*k,len(v),*("%.2f[%.2f-%.2f]"%(s.median(map(float,x)),min(map(float,x)),max(map(float,x))) for x in c[:5]),set(c[5]))
