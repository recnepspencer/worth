from lab import *
import sys
i=sys.argv[1]; d=new("far"+i); p=port(); s=source(d,p); f=follower(d,p); s.cmd("sync"); open(d+"/f1.delay","w").write("60"); t=time.time()
while time.time()-t<500:
    s.cmd("load 2 10")
    if any("RESEED" in l for l in f.lines): print(f"FAR {i}: retired after {time.time()-t:.0f}s, never disconnected={not any('disconnected' in l for l in f.lines)}"); break
else: print(f"FAR {i}: survived 500s")
f.kill(); s.kill()
