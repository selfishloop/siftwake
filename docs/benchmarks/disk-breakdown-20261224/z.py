import struct,zlib,json,time
f=open('/home/bench/tr.payload','rb'); f.read(20); docs=[]
for i in range(20000):
    h=f.read(16); z=u=struct.unpack_from('<I',h)[0]; docs.append(json.loads(f.read(z))['document']['text'].encode())
S=[d for d in docs[::7] if len(d)<256*1024]; dic=b''.join(d[:400] for d in docs[3::100])[-32768:]
raw=sum(map(len,S)); print('docs',len(S),'raw MB',raw/1e6)
for l in (1,6):
    c=[]; 
    for d in S:
        o=zlib.compressobj(l,zlib.DEFLATED,-15,9,0,dic); c.append(o.compress(d)+o.flush())
    t=time.time()
    for x in c: zlib.decompressobj(-15,dic).decompress(x)
    print('deflate',l,'with 32K dictionary ratio',round(sum(map(len,c))/raw,3),'decode ms per 50 docs',round((time.time()-t)*1000/len(S)*50,2))
