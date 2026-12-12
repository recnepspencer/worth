from lab import *
for label,redo in (("same LSN, different history",["set 99","note 1"]),("new history continues past the follower",["set 99","note 1","note 2","note 3","note 4"])):
    print("=====",label); d=new("rb"); p=port(); s=source(d,p); f=follower(d,p); s.cmd("sync")
    s.cmd("quit"); shutil.copytree(d+"/src",d+"/earlier")
    s=source(d,p,"open"); s.cmd("sync"); s.cmd("set 60"); s.cmd("set 75"); s.cmd("sync"); s.cmd("read"); s.cmd("fstatus")
    print("-- source machine lost; its directory restored from the earlier copy; follower process restarts too"); s.kill(); f.kill()
    s=source(d,p,"open","earlier")
    for c in redo: s.cmd(c)
    f=follower(d,p,"open"); time.sleep(1.5); s.cmd("fstatus")
    for _ in range(3): s.cmd("read")
    s.cmd("note 50"); time.sleep(.6); s.cmd("fstatus"); s.cmd("read"); s.cmd("checkpoint"); time.sleep(.5); s.cmd("read")
    f.kill(); f=follower(d,p,"open"); time.sleep(.6); s.cmd("read"); f.kill(); s.kill()
