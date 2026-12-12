from lab import *
d=new("rbdel"); p=port(); s=source(d,p); s.cmd("set 1"); f=follower(d,p); s.cmd("sync"); s.cmd("quit"); shutil.copytree(d+"/src",d+"/earlier")
s=source(d,p,"open"); s.cmd("sync"); s.cmd("set 60"); s.cmd("set 75"); s.cmd("sync"); s.kill(); f.kill()
s=source(d,p,"open","earlier"); s.cmd("del"); s.cmd("peeroff") if 0 else s.cmd("revoke")
f=follower(d,p,"open"); time.sleep(1); s.cmd("fstatus"); s.cmd("readauthor"); s.cmd("readauthor"); f.kill(); s.kill()
