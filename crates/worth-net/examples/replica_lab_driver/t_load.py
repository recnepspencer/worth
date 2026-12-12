from lab import *
print("===== how often a healthy, connected follower answers while the source takes writes")
d=new("load"); p=port(); s=source(d,p); f=follower(d,p); s.cmd("sync")
for hz in (1,2,5,10,20,40): s.cmd(f"load {hz} 5")
s.cmd("sync 10"); s.cmd("fstatus")
print("===== burst throughput vs follower drain")
s.cmd("burst 1000"); 
for _ in range(6): s.cmd("fstatus"); time.sleep(1)
s.cmd("sync 60")
print("===== a checkpoint (what the daemon's 60 s maintenance does) while connected follower is behind")
s.cmd("burst 200"); s.cmd("reclaim"); time.sleep(3); s.cmd("fstatus"); s.cmd("set 7"); s.cmd("sync 6"); f.kill(); s.kill()
print("===== follower disconnected across a checkpoint")
d=new("gap"); p=port(); s=source(d,p); f=follower(d,p); s.cmd("sync"); f.kill(); s.cmd("set 3"); s.cmd("reclaim"); f=follower(d,p,"open"); time.sleep(1); s.cmd("fstatus"); s.cmd("sync 5"); f.kill()
print("-- reseed into a blank directory under the same identity"); f=follower(d,p,"new","f2"); s.cmd("sync 5"); f.kill(); s.kill()
