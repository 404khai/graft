#!/usr/bin/env python3
# MCP protocol benchmark: Rust graft vs Blood bloodgraft over stdio JSON-RPC.
# Same fixture (bench/graft-bench), same fixture path, 3 runs, reports the
# median and spread=(max-min)/median for each operation.
import json, os, shutil, statistics, subprocess, sys, time, threading, queue

ROOT='/workspace/graft'
RUST=ROOT+'/target/release/graft'
BLOOD=ROOT+'/bloodgraft/build/bloodgraft'
BENCH=ROOT+'/target/release/graft-bench'
WORK=os.environ.get('MCP_BENCH_WORK', os.path.expanduser('~/.capy/work/mcp-bench'))
FIX=os.environ.get('MCP_BENCH_FIXTURE','rust')
RUNS=int(os.environ.get('RUNS','3'))
OUT=os.environ.get('MCP_BENCH_OUT', ROOT+'/bloodgraft/results/mcp.csv')

class Client:
    def __init__(self, cmd, cwd, env):
        self.p = subprocess.Popen(cmd, cwd=cwd, env=env, stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, bufsize=1)
        self.q = queue.Queue()
        def reader():
            for line in self.p.stdout:
                line=line.strip()
                if line:
                    self.q.put(json.loads(line))
        threading.Thread(target=reader, daemon=True).start()
    def send(self, obj):
        t0=time.perf_counter()
        self.p.stdin.write(json.dumps(obj)+'\n'); self.p.stdin.flush()
        if 'id' not in obj: return None, 0.0
        while True:
            r=self.q.get(timeout=30)
            if r.get('id')==obj.get('id'): return r, time.perf_counter()-t0
    def close(self):
        try: self.p.stdin.close(); self.p.wait(timeout=5)
        except Exception: self.p.kill()

def measure(binpath, repo, home, label, fx, run, rows):
    env=dict(os.environ); env['GRAFT_HOME']=home; env.pop('GRAFT_FS',None)
    c=Client([binpath,'mcp'], repo, env)
    c.send({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"b","version":"1"}}})
    c.send({"jsonrpc":"2.0","method":"notifications/initialized"})
    # protocol-only: tools/list, average of 20 calls
    times=[]
    for i in range(20):
        _,dt=c.send({"jsonrpc":"2.0","id":100+i,"method":"tools/list"})
        times.append(dt)
    rows.append((fx,label,'tools/list/20',run,statistics.median(times),0.0))
    def call(i,name,args):
        r,dt=c.send({"jsonrpc":"2.0","id":i,"method":"tools/call","params":{"name":name,"arguments":args}})
        rows.append((fx,label,name,run,dt,1 if r.get('result',{}).get('isError') else 0))
    call(1,'graft_init',{})
    call(2,'graft_new',{'name':'w'})
    call(3,'graft_list',{})
    call(4,'graft_path',{'name':'w'})
    call(5,'graft_status',{'name':'w'})
    call(6,'graft_prune',{'name':'w'})
    c.close()

def main():
    os.makedirs(WORK+'/fixtures', exist_ok=True)
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    fixture=WORK+'/fixtures/'+FIX
    if not os.path.isdir(fixture):
        subprocess.run([BENCH,'fixture',FIX,WORK+'/fixtures'], check=True, stdout=subprocess.DEVNULL)
    rows=[]
    for run in range(1,RUNS+1):
        for label,binpath in [('rust',RUST),('blood',BLOOD)]:
            repo=WORK+'/repo'; home=WORK+'/home-'+label
            shutil.rmtree(repo, ignore_errors=True); shutil.rmtree(home, ignore_errors=True)
            shutil.copytree(fixture, repo, symlinks=True)
            measure(binpath, repo, home, label, FIX, run, rows)
    with open(OUT,'w') as f:
        f.write('fixture,tool,op,run,seconds,is_error\n')
        for r in rows:
            f.write(f'{r[0]},{r[1]},{r[2]},{r[3]},{r[4]:.6f},{r[5]}\n')
    ops=[]
    for r in rows:
        if (r[2]) not in ops: ops.append(r[2])
    print(f'{FIX}: medians over {RUNS} runs (seconds; spread=(max-min)/median)')
    for op in ops:
        line=[op]
        for label in ['rust','blood']:
            vals=[r[4] for r in rows if r[1]==label and r[2]==op]
            med=statistics.median(vals)
            spread=(max(vals)-min(vals))/med if med else 0
            line.append(f'{label}={med:.6f} ({spread*100:.0f}%)')
        print('  '+'  '.join(line))
    print('wrote', OUT)

if __name__=='__main__':
    main()
