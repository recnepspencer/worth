from lab import *
import signal
print("===== gesture: does serving resume by itself, and after the next durable write? can a follower enrol meanwhile?")
d=new("gest"); p=port(); s=source(d,p); f=follower(d,p); s.cmd("sync"); s.cmd("gesture 3 10"); s.cmd("sync 8"); s.cmd("set 5"); s.cmd("sync 8"); f.kill()
shutil.rmtree(d+"/f1"); os.remove(d+"/f1.status")
f=P("follower",d,"f1",p,"new"); s.cmd("hold 4000"); s.cmd("sync 8"); f.kill(); s.kill()
print("===== group commit writers vs follower; retired by the daemon's own maintenance?")
d=new("par"); p=port(); s=source(d,p); f=follower(d,p); s.cmd("sync"); s.cmd("par 8 1200"); s.cmd("fstatus"); s.cmd("sleep 20000",60); s.cmd("fstatus"); s.cmd("sync 5"); f.kill(); s.kill()
print("===== 4 s network blip at 1 write/s: retired?")
n=0
d=new("blip"); p=port(); s=source(d,p); f=follower(d,p); s.cmd("sync")
for i in range(14):
    f.kill(); 
    for k in range(4): s.cmd(f"set {k}"); time.sleep(1)
    f=follower(d,p,"open"); s.cmd("sync 3"); s.cmd("fstatus")
    if any("RESEED" in l for l in f.lines): print(f"RETIRED after {i+1} blips"); break
f.kill(); s.kill()
print("===== hung follower (SIGSTOP): clerk latency")
d=new("stop"); p=port(); s=source(d,p); f=follower(d,p); s.cmd("sync"); f.p.send_signal(signal.SIGSTOP)
t=time.time(); slow=0; n=0
while time.time()-t<36:
    l=s.cmd("read"); n+=1; ms=int(l.split(" ms=")[1].split()[0]); slow+=ms>400
    if time.time()-t>2: time.sleep(1)
print(f"reads={n} slow(>400ms)={slow}"); f.p.send_signal(signal.SIGCONT); f.kill(); s.kill()
