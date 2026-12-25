import sys,os,statistics as st
o,arms=sys.argv[1],sys.argv[2:]
g=[l.rstrip('\n').split('\t') for l in open(os.path.expanduser('~/mq.tsv'))]
def rd(a,m,h):
    fs=[f'{o}/{a}-{"any" if a=="tan" else m}-{h}-{r}.tsv' for r in (1,2,3)]
    v=[[float(l.split('\t')[1]) for l in open(f)] for f in fs]
    return [st.median(x) for x in zip(*v)]
for m in ('prefix','word','substring'):
  for h in ('docs','keys'):
    D={a:rd(a,m,h) for a in arms}
    print('==',m,h,'  '.join(arms))
    for c in ['all']+sorted({x[0] for x in g}):
        i=[k for k,x in enumerate(g) if c in('all',x[0])]
        print(f'{c:24}',' '.join(f'{st.median(D[a][k] for k in i):7.0f}/{st.mean(D[a][k] for k in i):5.0f}' for a in arms), 'first ahead of tan',sum(D[arms[-2]][k]<D['tan'][k] for k in i) if 'tan' in arms and len(arms)>1 else '')
for m in ('prefix','word','substring'):
    H=[open(f'{o}/hits-{a}-{m}.txt').read() for a in arms if a!='tan']; print(m,'same hits',all(x==H[0] for x in H))
