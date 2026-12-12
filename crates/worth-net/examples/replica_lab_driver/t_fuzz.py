from lab import *
print("===== diverged history: row deleted in the surviving history, still served by the follower?")
d=new("rbdel"); p=port(); s=source(d,p); 
s.cmd("set 1"); f=follower(d,p); s.cmd("sync"); s.cmd("quit"); shutil.copytree(d+"/src",d+"/earlier")
s=source(d,p,"open"); s.cmd("sync"); s.cmd("set 60"); s.cmd("set 75"); s.cmd("set 76"); s.cmd("sync"); s.kill(); f.kill()
s=source(d,p,"open","earlier"); s.cmd("del"); s.cmd("revoke"); s.cmd("set 1")
f=follower(d,p,"open"); time.sleep(1); s.cmd("fstatus"); s.cmd("readauthor"); f.kill(); s.kill()
print("===== kill -9 fuzz: follower and source killed at random moments under write load")
random.seed(7); d=new("fuzz"); p=port(); s=source(d,p); f=follower(d,p); s.cmd("sync"); bad=0; retired=0; last=None; gen=1
for i in range(60):
    k=random.random()
    threading.Thread(target=lambda: (lambda: None)()).start()
    s.p.stdin.write(f"burst {random.randint(3,12)}\n"); s.p.stdin.flush(); time.sleep(random.uniform(0,.25))
    f.kill()
    if k<.4: s.kill(); s=source(d,p,"open")
    f=follower(d,p,"open")
    if any("open-failed" in l for l in f.lines): print("OPEN FAILED"); bad+=1; break
    time.sleep(.3); r=s.cmd("sync 4")
    if "RESEED" in "".join(f.lines): retired+=1; f.kill(); gen+=1; shutil.rmtree(d+"/f1"); f=follower(d,p); r=s.cmd("sync 8")
    if "NEVER" in r: print("not serving:",f.lines[-2:]); 
    l=s.cmd("read"); bad+=("same=true" not in l)
print(f"FUZZ rounds=60 wrong_or_failed={bad} retired={retired}"); f.kill(); s.kill()
