import sys,struct
u32=lambda b,o:struct.unpack_from('<I',b,o)[0]; u64=lambda b,o:struct.unpack_from('<Q',b,o)[0]
vl=lambda v:1 if v<128 else 2 if v<16384 else 3 if v<2097152 else 4
b=open(sys.argv[1]+'.grams.idx','rb').read(); n=u64(b,72); L,D=u64(b,80),u64(b,88)
print(sys.argv[1][:4],len(b),'grams',n,'lists',(D-L)/1e6,'dir',n*32/1e6)
e=0; cur={g:0 for g in(1,4,8,16,32)}; cnt=dict(cur); pk=dict(cur); one=0
for i in range(n):
    o=D+i*32; s=L+u64(b,o+16); ln=u32(b,o+24); c=u32(b,o+28); e+=c; one+=c==1
    ids=[];v=0;p=s;x=sh=0
    while p<s+ln:
        q=b[p];p+=1;x|=(q&127)<<sh;sh+=7
        if q<128: v+=x; ids.append(v); x=sh=0
    if len(ids)==c+1: ids=[t-ids[0] for t in ids[1:]]
    for g in cur:
        prev=-1;gaps=[]
        for t in ids:
            t//=g
            if t!=prev: gaps.append(t-prev); prev=t
        cnt[g]+=len(gaps)
        cur[g]+=sum(map(vl,gaps))
        r=0
        for k in range(0,len(gaps),128):
            w=gaps[k:k+128]; r+=min(1+(max(w).bit_length()*len(w)+7)//8, sum(map(vl,w)), 5+(sum(w)+7)//8 if len(w)==128 else 1<<30)
        pk[g]+=r
print('entries',e,'single grams',one); print('varint MB',{g:round(v/1e6,2) for g,v in cur.items()}); print('packed MB',{g:round(v/1e6,2) for g,v in pk.items()}); print('entries',cnt)
