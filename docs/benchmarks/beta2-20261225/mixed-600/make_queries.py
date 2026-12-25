import json,random,struct,re,collections
random.seed(20261225)
M=str.maketrans({'I':'i','İ':'i','ı':'i','Ç':'c','ç':'c','Ğ':'g','ğ':'g','Ö':'o','ö':'o','Ş':'s','ş':'s','Ü':'u','ü':'u'})
W=re.compile(r'[a-z0-9]+')
f=open('/home/bench/tr.payload','rb'); f.read(20)
docs=[]; df=collections.Counter()
for i in range(50000):
    h=f.read(16); z=struct.unpack('<I',h[:4])[0]; d=json.loads(f.read(z))['document']
    t=[w for w in W.findall(d['title'].translate(M).lower())]; x=W.findall(d['text'][:20000].translate(M).lower())
    if i%997==0: print(repr(d['title']))
    s=set(t)|set(x); df.update(s)
    if random.random()<.12 and len(x)>30: docs.append((t,x[:1500]))
used=set('ve bir istanbul futbolcu turkiye cumhuriyeti osmanli devleti timmy ka mi ol leyla k t'.split())
ok=lambda w: len(w)>=3 and w not in used and not w.isdigit()
out=[];seen=set()
def add(c,q):
    if q not in seen: seen.add(q); out.append((c,q)); return 1
    return 0
words=[w for w in df if ok(w)]
for c,lo,hi,n in [('1 nadir (3-30 belge)',3,30,60),('1 orta (30-1000)',30,1000,80),('1 sik (1000+)',1000,10**9,60)]:
    p=sorted(w for w in words if lo<=df[w]<hi)
    for w in random.sample(p,n): add(c,w)
def fill(c,n,pick):
    k=0
    while k<n:
        q=pick(random.choice(docs))
        if q: k+=add(c,q)
def adj(n,lo=5):
    def p(d):
        x=d[1]; i=random.randrange(len(x)-n); g=x[i:i+n]
        if len(set(g))==n and all(ok(w) and df[w]>=lo for w in g): return ' '.join(g)
    return p
def far(d):
    a,b=random.sample(d[1],2)
    if a!=b and ok(a) and ok(b) and df[a]>=5 and df[b]>=5: return a+' '+b
fill('2 yan yana',120,adj(2)); fill('2 ayni belgeden',100,far); fill('3 yan yana',80,adj(3))
g=[d for d in docs if 2<=len(d[0])<=4 and all(ok(w) for w in d[0]) and len(set(d[0]))==len(d[0])]
print('titles',len(g))
if len(g)>100:
    for d in random.sample(g,100): add('baslik',' '.join(d[0]))
open('/home/bench/q.txt','w').write(''.join(f'{c}\t{q}\n' for c,q in out)); print(len(out)); print(random.sample(out,40))
