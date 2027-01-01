import subprocess,os,re,hashlib,shutil,statistics as s,collections
S="/private/tmp/claude-clones/shem-colors/target/release/shem"; T=os.getcwd()+"/shemcol-pages"
B={"magazine":"edits35/s-magazine/w/build/pdf/urn-uuid-07180000-0000-4000-8000-000000000001.pdf","monet":"/private/tmp/claude-clones/golem-ir-docs/samples/monet-catalog/monet-catalog.pdf"}
V={'base': {}, 'b20': {'SHEM_BITS': '20'}, 'b20t2': {'SHEM_BITS': '20', 'SHEM_THREADS': '2'}, 'b20t4': {'SHEM_BITS': '20', 'SHEM_THREADS': '4'}, 'b20t10': {'SHEM_BITS': '20', 'SHEM_THREADS': '10'}}
r=collections.defaultdict(list)
for i in range(5):
    for b,p in B.items():
        for v,e in V.items():
            shutil.rmtree(T,ignore_errors=True); os.makedirs(T); l=os.getloadavg()[0]
            x=subprocess.run(["/usr/bin/time","-l",S,"render","--dpi","156",p,T],capture_output=True,text=True,env={**os.environ,**e}); assert x.returncode==0,x.stderr
            g=lambda q:float(re.search(q,x.stderr).group(1))
            h=hashlib.md5(b"".join(open(T+"/"+f,"rb").read() for f in sorted(os.listdir(T)))).hexdigest()[:10]
            r[b,v].append((l,g(r"([\d.]+) real"),g(r"([\d.]+) user"),g(r"(\d+)  instr")/1e9,g(r"(\d+)  maximum")/1e6,h)); print(i,b,v,*r[b,v][-1],sep="\t",flush=True,file=open("shemcol3.tsv","a"))
shutil.rmtree(T)
for k,v in r.items():
    c=list(zip(*v)); print(*k,*("%s %.2f[%.2f-%.2f]"%(n,s.median(x),min(x),max(x)) for n,x in zip("load real user G rss".split(),c)),set(c[5]))
