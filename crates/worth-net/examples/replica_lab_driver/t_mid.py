from lab import *
for kind in ("none","data","suspend","ungrant","expiry"):
    print("=====",kind,"while the follower's answer is in flight"); d=new("mid"); p=port(); s=source(d,p); f=follower(d,p); s.cmd("sync"); lsn=s.cmd("fstatus").split()[3]
    if kind!="expiry": open(d+"/f1.delay","w").write("300")
    if kind=="expiry":
        threading.Timer(1.0,lambda:open(d+"/f1.delay","w").write("300")).start()
        s.cmd(f"midflight expiry {int(lsn)+2}")
    else: s.cmd("midflight "+kind)
    f.kill(); s.kill()
