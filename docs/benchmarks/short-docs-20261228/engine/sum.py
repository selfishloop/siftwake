import statistics as st,os
for c in ('1m','full'):
 for m in ('word','prefix','substring'):
  g=[l.split('\t')[0] for l in open('sub.tsv' if m=='substring' else 'mq.tsv')]
  for h in ('keys','docs'):
   for e in ('sift','sift1'):
    R={}
    for b in ('old','new'):
     v=[[float(l.split('\t')[1]) for l in open(f'o/{c}/{b}-{e}-{m}-{h}-{r}.tsv')] for r in (1,2,3) if os.path.exists(f'o/{c}/{b}-{e}-{m}-{h}-{r}.tsv')]
     if v: R[b]=[st.median(x) for x in zip(*v)]
    if len(R)<2: continue
    f=lambda x:f"{st.median(x):.0f}/{st.mean(x):.0f}/{sorted(x)[len(x)*95//100]:.0f}"
    print(c,m,h,e,'median/mean/p95 us',f(R['old']),'->',f(R['new']),'slower >10%:',sum(b>a*1.1 for a,b in zip(R['old'],R['new'])),'faster:',sum(b<a*.9 for a,b in zip(R['old'],R['new'])),'of',len(g))
