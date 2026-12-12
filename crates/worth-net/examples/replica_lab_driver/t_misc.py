from lab import *
import struct
def crc32c(b):
    c=0xffffffff
    for x in b:
        c^=x
        for _ in range(8): c=(c>>1)^(0x82F63B78 if c&1 else 0)
    return c^0xffffffff
print("===== connected follower, one write immediately followed by a maintenance pass")
d=new("conn"); p=port(); s=source(d,p); f=follower(d,p); s.cmd("sync")
for i in range(40):
    s.cmd(f"setreclaim {i}"); time.sleep(.5)
    if any("RESEED" in l for l in f.lines): print(f"RETIRED while connected, on pass {i+1}"); break
f.kill(); s.kill()
print("===== prepared successor on disk, final manifest lost, source down")
d=new("prep"); p=port(); s=source(d,p); f=follower(d,p); s.cmd("sync"); s.cmd("set 60"); s.cmd("sync"); f.kill()
man=lambda: next(os.path.join(r,n) for r,_,ns in os.walk(d+"/f1") for n in ns if n.upper().startswith("MANIFEST"))
m0=open(man(),"rb").read(); f=follower(d,p,"open"); s.cmd("set 61"); s.cmd("sync"); s.cmd("fstatus"); f.kill(); s.kill()
m1=open(man(),"rb").read()
assert crc32c(m0[:-4])==struct.unpack("<I",m0[-4:])[0], "crc model"
body=m0[:-4]+m1[-4-32-44:-4]; open(man(),"wb").write(body+struct.pack("<I",crc32c(body)))
print("certified lsn:",struct.unpack("<Q",m0[-4-32-44:-4-32-36])[0],"prepared lsn:",struct.unpack("<Q",m1[-4-32-44:-4-32-36])[0]); P("follower",d,"f1",p,"open").wait(lambda l:l.startswith("F open"))
