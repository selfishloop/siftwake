cd ~/s27; mkdir -p ab; rm -f ab/*; N=relq/target/release/relq
for r in 1 2 3; do for d in sift sift1; do for m in prefix word; do for h in ${1:-keys}; do for b in old new; do
 [ $b = old ] && B=./relq-old || B=$N; $B sift d/$d $m $h 10 4 @$HOME/mq.tsv > ab/$b-$d-$m-$h-$r.tsv; done; done; done; done; done
for d in sift sift1; do for m in prefix word; do for b in old new; do [ $b = old ] && B=./relq-old || B=$N; $B sift d/$d $m keys 10 1 %$HOME/mq.tsv | md5sum; done; done; done
python3 - ${1:-keys} <<'P'
import sys,statistics as st,os
g=[l.split('\t')[0] for l in open(os.path.expanduser('~/mq.tsv'))]
for h in sys.argv[1].split():
 for d in ('sift','sift1'):
  for m in ('word','prefix'):
    R={}
    for b in ('old','new'):
        v=[[float(l.split('\t')[1]) for l in open(f'ab/{b}-{d}-{m}-{h}-{r}.tsv')] for r in (1,2,3)]
        R[b]=[st.median(x) for x in zip(*v)]
    print(h,d,m,'| '.join(f"{c[:9]} {st.mean(R['old'][i] for i,x in enumerate(g) if c in('all',x)):.0f}>{st.mean(R['new'][i] for i,x in enumerate(g) if c in('all',x)):.0f}" for c in ['all']+sorted(set(g))))
P
