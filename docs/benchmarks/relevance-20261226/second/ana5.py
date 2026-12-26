import sys,os,statistics as st
o,arms=sys.argv[1],sys.argv[2:]
g=[l.rstrip('\n').split('\t') for l in open(os.path.expanduser('~/mq.tsv'))]
def rd(a,m,h):
    v=[[float(l.split('\t')[1]) for l in open(f'{o}/{a}-{"any" if a=="tan" else m}-{h}-{r}.tsv')] for r in (1,2,3)]
    return [st.median(x) for x in zip(*v)]
for m in ('prefix','word'):
  for h in ('docs','keys'):
    D={a:rd(a,m,h) for a in arms}
    print('==',m,h,'  '.join(arms))
    for c in ['all']+sorted({x[0] for x in g}):
        i=[k for k,x in enumerate(g) if c in('all',x[0])]
        print(f'{c:22}',' '.join(f'{st.median(D[a][k] for k in i):6.1f}/{st.mean(D[a][k] for k in i):6.1f}' for a in arms),' ahead',*[sum(D[a][k]<D['tan'][k] for k in i) for a in arms if a!='tan'],'of',len(i))
for m in ('prefix','word'):
    H=[open(f'{o}/hits-{a}-{m}.txt').read() for a in arms if a!='tan']; print(m,'same hits',all(x==H[0] for x in H))
