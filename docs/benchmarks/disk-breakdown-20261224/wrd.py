import sys,struct,collections
u32=lambda b,o:struct.unpack_from('<I',b,o)[0]; u64=lambda b,o:struct.unpack_from('<Q',b,o)[0]
b=open(sys.argv[1]+'.words.idx','rb').read(); print(b[:8],len(b)); tok=u64(b,56); slots=u64(b,48); a0,a1,a2=128,u64(b,72),u64(b,80)
# decode lists
p=a0; H=collections.Counter(); B=collections.Counter(); packed=0; bitm=0; n=0; nolen=0
def rv():
    global p
    v=s=0
    while True:
        c=b[p]; p+=1; v|=(c&127)<<s; s+=7
        if c<128: return v
import math
while p<a1:
    s=p; c=rv(); lenb=p-s; g=[rv() for _ in range(c)]; sz=p-s
    k='1' if c==1 else '2-15' if c<16 else '16-127' if c<128 else '128+'
    H[k]+=1; B[k]+=sz; n+=1
    best=0
    for i in range(0,c,128):
        q=g[i:i+128]; m=max(q).bit_length(); rng=sum(q)
        best+=min(1+math.ceil(m*len(q)/8), sum(1 if x<128 else 2 if x<16384 else 3 for x in q), 5+math.ceil(rng/8) if c>=128 else 1<<30)
    packed+=best+(0 if c==1 else lenb)
print('words',tok,'lists MB',(a1-a0)/1e6,dict(H),{k:round(v/1e6,2) for k,v in B.items()},'best packing, no count for singles',round(packed/1e6,2))
print('text MB',(a2-a1)/1e6)
