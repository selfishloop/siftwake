import sys,os,struct,glob,collections
d=sys.argv[1]; T=collections.Counter()
u32=lambda b,o:struct.unpack_from('<I',b,o)[0]; u64=lambda b,o:struct.unpack_from('<Q',b,o)[0]
for f in sorted(os.listdir(d)):
    p=d+'/'+f; n=os.path.getsize(p); s=f.split('.',1)[-1]; T['FILE '+s]+=n
    if s=='words.idx':
        h=open(p,'rb').read(128); tok=u64(h,56); slots=u64(h,48); a=[128]+[u64(h,o) for o in (72,80,88,96)]+[u64(h,116),u64(h,104)]
        for name,i in (('slot lists',0),('word text',1),('block table',2),('gram post',3),('gram dir',4)): T['  words: '+name]+=a[i+1]-a[i]
        st=(-(-tok//16)+1)*8
        T['  words: counts total']+=a[6]-a[5]; T['  words: counts of which lengths(1B/doc)+best(1B/word)']+=slots+tok; T['  words: crc']+=n-a[6]; T['# words']+=tok; T['# slots']+=slots
        # lists by length
        with open(p,'rb') as fh:
            fh.seek(a[0]); lists=fh.read(a[1]-a[0]); 
    if s=='grams.idx':
        h=open(p,'rb').read(128); T['  grams: lists']+=u64(h,88)-u64(h,80); T['  grams: directory']+=u64(h,96)-u64(h,88); T['# grams']+=u64(h,72)
for k in T: print(f'{k:60s} {T[k] if k[0]=="#" else round(T[k]/1e6,2)}')
print('TOTAL',round(sum(v for k,v in T.items() if k.startswith('FILE'))/1e6,1))
