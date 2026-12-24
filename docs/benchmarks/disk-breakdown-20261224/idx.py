import sys,struct,collections
u32=lambda b,o:struct.unpack_from('<I',b,o)[0]; u64=lambda b,o:struct.unpack_from('<Q',b,o)[0]
def vl(v):
    n=1
    while v>127: v>>=7; n+=1
    return n
stem=sys.argv[1]
b=open(stem+'.idx','rb').read(); f=b[-32:]; off,ln=u64(f,8),u64(f,16); print(b[:8],'file',len(b),'postings',off-28,'directory',ln)
p=off+8; ref=b[p]; rec,post=u32(b,p+1),u32(b,p+5); p+=9; print('records',rec,'postings',post)
# records
s=p; keyb=0; shared=0; prev=b''; stored=0; fc=0; comp=[]
def st(p):
    l=u32(b,p); return b[p+4:p+4+l],p+4+l
prevend=0
for i in range(rec):
    a=p; k=[]
    for _ in range(3): x,p=st(p); k.append(x)
    kb=b'\0'.join(k); o,l,c,v=u64(b,p),0,0,0
    l=u32(b,p+8); 
    if i<2: pass
    # fields: offset u64, len u32/u64, crc u32, version u64, deleted u8 
    if i==0:
        for w in (4,8):
            q=p+8+w+4+8+1
            try:
                if u32(b,q)<200 and u32(b,q+4+u32(b,q))<200 and u32(b,p+8+w-4) < 1<<30 and (w==4 or u32(b,p+12)==0): W=w
            except Exception: pass
    v=u64(b,p+8+W+4); p+=8+W+4+8+1
    sh=0
    while sh<min(len(prev),len(kb)) and prev[sh]==kb[sh]: sh+=1
    if i%16==0: sh=0
    fc+=2+len(kb)-sh+vl(max(0,o-prevend))+vl(l)+4+vl(v); prevend=o+l
    stored+=l; prev=kb
print('RECORDS MB',(p-s)/1e6,'front-coded',fc/1e6,'payload MB',stored/1e6)
names={0:2-1,1:2,2:4,3:3,4:2,5:3}
T=collections.defaultdict(lambda:[0,0,0,0,0,0]); prev=b''; i=0
end=off+ln
while p<end:
    a=p; tag=b[p]; p+=1; parts=[]
    for _ in range([1,2,4,3,2,3][tag]): x,p=st(p); parts.append(x)
    val=b''
    if tag==3: val=struct.pack('>q',struct.unpack_from('<q',b,p)[0]); p+=8
    te=p; po,cnt,pl=u64(b,p),u32(b,p+8),u32(b,p+12); p+=16
    kb=bytes([tag])+b'\0'.join(parts)+val
    sh=0
    while sh<min(len(prev),len(kb)) and prev[sh]==kb[sh]: sh+=1
    if i%16==0: sh=0
    prev=kb; i+=1
    t=T[(tag,parts[2].decode() if tag in(2,3) else '')]
    # new: shared+suffix lens, suffix, count, then either the inline posting (single) or its length
    t[0]+=1; t[1]+=p-a; t[2]+=pl; t[3]+=2+len(kb)-sh+vl(cnt)+(pl if cnt==1 else vl(pl)+pl); t[4]+=cnt==1
print('tag field: terms, directory MB, postings MB, -> front coded+inline incl. postings MB, single terms')
for k,t in sorted(T.items()): print(k,t[0],round(t[1]/1e6,2),round(t[2]/1e6,2),'->',round(t[3]/1e6,2),t[4])
tot=[sum(t[j] for t in T.values()) for j in range(5)]; print('ALL',tot[0],round(tot[1]/1e6,2),round(tot[2]/1e6,2),'->',round(tot[3]/1e6,2))
