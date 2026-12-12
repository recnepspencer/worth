import subprocess, sys, os, time, threading, shutil, random, socket
SP=os.environ["LAB_DIR"]; BIN=os.environ["LAB_BIN"]
def port():
    s=socket.socket(); s.bind(("127.0.0.1",0)); p=s.getsockname()[1]; s.close(); return str(p)
class P:
    def __init__(s,*a):
        s.lines=[]; s.p=subprocess.Popen([BIN,*map(str,a)],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True,bufsize=1)
        threading.Thread(target=s.pump,daemon=True).start()
    def pump(s):
        for l in s.p.stdout: s.lines.append(l.rstrip()); print(f"[{time.time()-T0:6.2f}]",l.rstrip()[:420],flush=True)
    def cmd(s,c,timeout=120):
        n=len(s.lines); s.p.stdin.write(c+"\n"); s.p.stdin.flush()
        return s.wait(lambda l:l.startswith("S "+c+" ->"),n,timeout)
    def wait(s,f,n=0,timeout=60):
        e=time.time()+timeout
        while time.time()<e:
            for l in s.lines[n:]:
                if f(l): return l
            if s.p.poll() is not None and not any(map(f,s.lines[n:])): time.sleep(.2); return None
            time.sleep(.01)
        print("TIMEOUT"); return None
    def kill(s): s.p.kill(); s.p.wait()
T0=time.time()
def new(name):
    d=f"{SP}/lab/{name}"; shutil.rmtree(d,ignore_errors=True); os.makedirs(d); subprocess.check_call([BIN,"keys",d]); return d
def source(d,p,m="new",name="src"):
    s=P("source",d,p,m,name); s.wait(lambda l:l=="S ready"); return s
def follower(d,p,m="new",name="f1"):
    f=P("follower",d,name,p,m); f.wait(lambda l:l.startswith("F open")); return f
