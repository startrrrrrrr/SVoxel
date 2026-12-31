"""Real two-process M3 acceptance. Windows only. Use a fresh disposable directory."""
import argparse
import concurrent.futures
import ctypes as c
from ctypes import wintypes as t
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import statistics
import struct
import subprocess
import sys
import time
import zlib

def read(path):
    return json.loads(path.read_bytes())

def save(path, obj):
    path.write_text(json.dumps(obj,ensure_ascii=False,indent=2), encoding='utf-8')

def wait(check, desc, deadline=9):
    until=time.monotonic()+deadline
    while time.monotonic()<until:
        result=check()
        if result: return result
        time.sleep(.012)
    raise RuntimeError(f'Timeout: {desc}')

u=c.WinDLL('user32',use_last_error=True)
g=c.WinDLL('gdi32',use_last_error=True)
H=t.HWND

def api(lib,name,restype,*args):
    f=getattr(lib,name)
    f.restype=restype
    f.argtypes=list(args)
    return f

visitor=c.WINFUNCTYPE(t.BOOL,H,t.LPARAM)
enum=api(u,'EnumWindows',t.BOOL,visitor,t.LPARAM)
enumchild=api(u,'EnumChildWindows',t.BOOL,H,visitor,t.LPARAM)
getpid=api(u,'GetWindowThreadProcessId',t.DWORD,H,c.POINTER(t.DWORD))
classname=api(u,'GetClassNameW',c.c_int,H,t.LPWSTR,c.c_int)
post=api(u,'PostMessageW',t.BOOL,H,t.UINT,t.WPARAM,t.LPARAM)
setpos=api(u,'SetWindowPos',t.BOOL,H,H,c.c_int,c.c_int,c.c_int,c.c_int,t.UINT)
isvisible=api(u,'IsWindowVisible',t.BOOL,H)
settext=api(u,'SendMessageW',t.LPARAM,H,t.UINT,t.WPARAM,t.LPWSTR)
getrect=api(u,'GetClientRect',t.BOOL,H,c.POINTER(t.RECT))
toscreen=api(u,'ClientToScreen',t.BOOL,H,c.POINTER(t.POINT))
getdc=api(u,'GetDC',H,H)
release=api(u,'ReleaseDC',c.c_int,H,H)
memory=api(g,'CreateCompatibleDC',H,H)
bitmap=api(g,'CreateCompatibleBitmap',H,H,c.c_int,c.c_int)
select=api(g,'SelectObject',H,H,H)
printwin=api(u,'PrintWindow',t.BOOL,H,H,t.UINT)
getbits=api(g,'GetDIBits',c.c_int,H,H,t.UINT,t.UINT,c.c_void_p,c.c_void_p,t.UINT)
free=api(g,'DeleteObject',t.BOOL,H)
freedc=api(g,'DeleteDC',t.BOOL,H)

def find(pid,name,parent=None):
    found=[]
    @visitor
    def visit(hwnd,_):
        owner=t.DWORD()
        getpid(hwnd,c.byref(owner))
        if owner.value==pid:
            buf=c.create_unicode_buffer(256)
            classname(hwnd,buf,len(buf))
            if buf.value==name and isvisible(hwnd):
                found.append(hwnd)
        return True
    if parent: enumchild(parent,visit,0)
    else: enum(visit,0)
    return found[0] if found else None

def chunk(name,data):
    return struct.pack('>I',len(data))+name+data+struct.pack('>I',zlib.crc32(name+data))

def capture(hwnd, dest):
    # PrintWindow is confined to the test child; never capture the user's desktop.
    r=t.RECT()
    assert getrect(hwnd,c.byref(r))
    w,h=r.right,r.bottom
    screen=getdc(hwnd)
    dc=memory(screen)
    bmp=bitmap(screen,w,h)
    old=select(dc,bmp)
    try:
        assert printwin(hwnd,dc,1)
        select(dc,old)
        hdr=struct.pack('<IiiHH6I',40,w,-h,1,32,0,0,0,0,0,0)
        raw=c.create_string_buffer(w*h*4)
        assert getbits(dc,bmp,0,h,raw,hdr,0)==h
        rows=[]
        pixels=raw.raw
        for i in range(h):
            row=pixels[w*4*i:w*4*(i+1)]
            rgb=bytearray(w*3)
            rgb[::3],rgb[1::3],rgb[2::3]=row[2::4],row[1::4],row[::4]
            rows.append(b'\x00'+rgb)
        png=b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',w,h,8,2,0,0,0))
        png+=chunk(b'IDAT',zlib.compress(b''.join(rows)))+chunk(b'IEND',b'')
        assert len(png)>14000
        dest.write_bytes(png)
        # M4 updates only the live activity strip during the concurrent production run.
        # Compare all remaining RGB pixels, including the viewport, locks and preview counts.
        return hashlib.sha256(b''.join(row if not 117 <= i < 159 else row[:1+308*3]
                                      for i,row in enumerate(rows))).hexdigest()
    finally:
        free(bmp)
        freedc(dc)
        release(hwnd,screen)

def point(x,y):return (x&65535)|((y&65535)<<16)

class Window:
    def __init__(self,exe,ws):
        si=subprocess.STARTUPINFO()
        si.dwFlags|=subprocess.STARTF_USESHOWWINDOW
        si.wShowWindow=0
        self.child=subprocess.Popen([exe,'--workspace',ws,'--trace'],startupinfo=si,cwd=exe.parent)
        self.ws=ws
        self.pid=self.child.pid
        self.log=ws/f'frames-{self.pid}.jsonl'
        try:
            # The window starts hidden; make its client area drawable off-screen.
            self.h=wait(self.window,'native workbench')
            assert setpos(self.h,None,-16000,-16000,1336,882,84)
            r=t.RECT()
            assert getrect(self.h,c.byref(r))
            self.width=r.right
            self.height=r.bottom
            self.frame(read(ws/'state.json')['seq'])
        except Exception:
            self.child.kill()
            self.child.wait()
            raise
    def window(self):
        found=[]
        @visitor
        def visit(h,_):
            pid=t.DWORD()
            getpid(h,c.byref(pid))
            if pid.value==self.pid:
                name=c.create_unicode_buffer(128)
                classname(h,name,128)
                if name.value=='SVoxelWorkbenchM3':found.append(h)
            return True
        enum(visit,0)
        return found[0] if found else None
    def click(self,x,y):
        assert post(self.h,513,1,point(x,y))
        assert post(self.h,514,0,point(x,y))
    def frame(self,seq):
        def probe():
            if not self.log.exists():return
            for line in reversed(self.log.read_bytes().splitlines()):
                try: event=json.loads(line)
                except ValueError:continue
                if event['seq']==seq:return event
        return wait(probe,f'first frame {seq}')
    def field(self,x,y,s):
        self.click(x,y)
        dlg=wait(lambda:find(self.pid,'#32770'),'input')
        edit=wait(lambda:find(self.pid,'Edit',dlg),'input field')
        time.sleep(.08)
        assert settext(edit,12,0,s)
        assert post(dlg,273,1,0)
        wait(lambda:not find(self.pid,'#32770'),'dialog close')
        time.sleep(.1)
    def prepare(self):
        self.field(76,215,'13 2 9  17 13 13')
        self.click(222,259)
        self.frame(1)
        for _ in range(19):assert post(self.h,256,37,0)
        self.click(self.width-136,self.height-74)
        assert post(self.h,513,1,point(800,300))
        assert post(self.h,512,1,point(800,440))
        assert post(self.h,514,0,point(800,440))
        p=t.POINT(810,410)
        assert toscreen(self.h,c.byref(p))
        assert post(self.h,522,11*120<<16,point(p.x,p.y))
        time.sleep(.35)
    def close(self):
        post(self.h,16,0,0)
        try:self.child.wait(timeout=4)
        except subprocess.TimeoutExpired:
            self.child.kill()
            self.child.wait()
            raise
        assert self.child.returncode==0


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('exe',type=Path)
    parser.add_argument('kit',type=Path)
    parser.add_argument('destination',type=Path)
    parser.add_argument('--count',type=int,default=100)
    parser.add_argument('--production',type=Path)
    parser.add_argument('--templates',type=Path)
    args=parser.parse_args()
    lab=args.destination.resolve()
    lab.mkdir(parents=True,exist_ok=False)
    ws=lab/'共享工作区'
    kit=args.kit.resolve()
    exe=lab/'SVoxelWB.exe'
    shutil.copyfile(args.exe,exe)
    out=lab/'output'
    out.mkdir()
    requests=lab/'requests'
    requests.mkdir()
    proto=kit/'protocol'
    a=read(proto/'01_open_pair.json')
    for k in ('schematic','regions'):a[k]=str(kit/a[k])
    edits=read(proto/'02_preview.json')
    stairs=edits['box']
    first=edits['edits'][0]
    log=(lab/'run.jsonl').open('w',encoding='utf8')
    def send(r,code=None,quiet=False):
        req=requests/(r.get('request_id','read')+'.json')
        save(req,r)
        start=time.perf_counter_ns()
        child=subprocess.run([exe,'--workspace',ws,'--request',req],capture_output=True,timeout=20,cwd=lab)
        elapsed=(time.perf_counter_ns()-start)/1e6
        assert child.returncode in (0,2),child.stderr
        assert len(child.stdout.splitlines())==1 and not child.stderr,(child.stdout[:400],child.stderr)
        msg=json.loads(child.stdout)
        assert msg['ok']==(child.returncode==0)
        if not quiet:
            log.write(json.dumps({'op':r['op'],'time_ms':elapsed,'result':msg},ensure_ascii=False)+'\n')
            log.flush()
        if code!='ANY':assert msg.get('code')==code,(r['op'],msg)
        return msg,elapsed
    def do(r,code=None):return send(r,code)[0]
    def check(rev,seq,blocks):
        ret=do({'op':'read'})
        assert (ret['rev'],ret['seq'],ret['non_air'])==(rev,seq,blocks),ret
        return ret
    def preview(rid,rev):
        return dict(edits,base_rev=rev,request_id=rid)
    def decide(op,p,rid):
        return dict(op=op,candidate_id=p['candidate_id'],base_rev=p['rev'],request_id=rid)
    def export(stage,rev):
        req=dict(op='export_pair',parent=str(out),request_id=stage,base_rev=rev)
        r=do(req)
        assert do(req)==r
        p=Path(r['destination'])
        assert (p/'building.schem').is_file() and (p/'building.regions.json').is_file()
        return p
    def walk(candidate=None):
        areas=[{'min':[1,1,1],'max':[31,26,21]},{'min':[3,1,22],'max':[9,26,22]}]
        def route(start,goals):
            req={'op':'measure','candidate_id':candidate,'walk':{'areas':areas,'start':start,'goals':goals}}
            steps=do(req)['walk']['steps']
            req['walk'].update(start=[start[0],start[1]+1,start[2]],goals=[[x,y+1,z] for x,y,z in goals],anchor='feet')
            assert do(req)['walk']['steps']==steps
            return steps
        return route([16,1,1],[[16,7,8],[16,13,8],[25,19,11]])+route([5,1,22],[[25,19,11],[16,13,8]])
    opened=do(a)
    assert do(a)==opened and opened['rev']==0 and opened['seq']==0
    w=Window(exe,ws)
    report={'workspace':opened['workspace_id']}
    try:
        w.prepare()
        r=check(1,1,5000)
        assert len(r['locks'])==1 and r['locks'][0]['only']
        capture(w.h,lab/'01-locked.png')
        neg=dict(read(proto/'negative_outside.json'),base_rev=1)
        bad=do(neg,'CONFLICT')
        assert bad['conflict_count']==1 and bad['conflicts'][0]['at']==[12,3,10]
        bad=do(dict(neg,request_id='enlarged',box={'min':[12,2,9],'max':stairs['max']}),'CONFLICT')
        assert bad['conflicts'][0]['reason']=='only'
        check(1,1,5000)
        p=do(preview('propose',1))
        assert p['diff']=={'add':28,'remove':46,'replace':4}
        assert do(preview('propose',1))==p
        do(dict(preview('propose',1),edits=[first]),'REQUEST_REUSED')
        do(preview('busy',1),'PENDING')
        do(dict(op='unlock',request_id='unlock',base_rev=1),'FORBIDDEN')
        do(decide('commit',p,'no-permission'),'FORBIDDEN')
        do(dict(decide('commit',p,'forged'),actor='human'),'BAD_REQUEST')
        e=w.frame(2)
        assert e['non_air']==4982 and e['cut']==[1,7] and e['selected']==300 and e['actor']=='ai',e
        assert e['candidate_id']==p['candidate_id'] and e['rev']==1
        assert e['zoom']>3 and e['pitch']>1 and e['locks']==1
        shot=capture(w.h,lab/'02-candidate.png')
        check(1,2,5000)
        report['before_routes']=walk()
        report['candidate_routes']=walk(p['candidate_id'])
        assert report['before_routes']==[None,None,None,57,None]
        assert report['candidate_routes']==[31,37,None,57,None]
        initial=export('before',1)
        if args.production:
            assert args.templates
            pr=lab/'production'
            subprocess.run([sys.executable,'-B','-X','utf8',Path(__file__).parent/'replay.py',args.production.resolve(),
                        args.templates.resolve(),pr,'--paired'],check=True,timeout=300)
            assert capture(w.h,lab/'02-concurrent.png')==shot
            report['concurrent_production']=16
        w.click(218,554)
        assert w.frame(3)['non_air']==5000
        check(1,3,5000)
        p2=do(preview('propose-again',1))
        assert p2['candidate_id']!=p['candidate_id']
        assert w.frame(4)['non_air']==4982
        do(decide('discard',p,'stale-candidate'),'CANDIDATE')
        w.click(84,555)
        e5=w.frame(5)
        assert e5['non_air']==4982 and e5['candidate_id'] is None and e5['actor']=='human'
        assert all(e5[k]==e[k] for k in ('yaw','pan','pitch','zoom','selected','cut'))
        capture(w.h,lab/'03-reviewed.png')
        commit=check(2,5,4982)
        assert do(preview('propose',1))==p
        do(preview('stale',1),'STALE')
        do(dict(op='undo',target_id='wrong',request_id='wrong',base_rev=2),'HISTORY')
        do(dict(op='undo',target_id=commit['undo_id'],request_id='not-owner',base_rev=2),'FORBIDDEN')
        check(2,5,4982)
        patched=export('candidate',2)
        w.click(w.width-263,32)
        assert w.frame(6)['non_air']==5000
        assert check(3,6,5000)['redo_id']==commit['undo_id']
        capture(w.h,lab/'04-undo.png')
        undone=export('undo',3)
        w.click(w.width-184,32)
        assert w.frame(7)['non_air']==4982
        redo=export('redo',4)
        w.click(w.width-263,32)
        assert w.frame(8)['non_air']==5000
        check(5,8,5000)
        for name,folder in [('candidate',patched),('redo',redo),('undo',undone),('before',initial)]:
            shutil.copytree(folder,lab/name)
            subprocess.run([sys.executable,'-B','-X','utf8',kit/'pairs/verify_pairs.py','--check',
                folder/'building.schem',folder/'building.regions.json'],check=True)
        for i,(aa,bb) in enumerate([(patched,undone),(redo,initial)]):
            checkfile=subprocess.run([sys.executable,'-B','-X','utf8',kit/'cases/celadon/verify.py','--candidate',
                aa/'building.schem','--restored',bb/'building.schem'],check=True,capture_output=True)
            (lab/f'validator-{i}.log').write_bytes(checkfile.stdout)
        print('PASS GUI lock, discard, commit, stale, undo, redo and four exports',flush=True)
    finally:
        w.close()


    # Two writers race for a single candidate slot; never coerce either process into a loss.
    old_batches=set((ws/'batches').iterdir())
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        replies=list(pool.map(lambda i:send(preview('race-'+str(i),5),'ANY',True)[0],range(2)))
    assert sum(int(r['ok']) for r in replies)==1,replies
    assert next(r for r in replies if not r['ok'])['code'] in ('STALE','PENDING')
    p=check(5,9,5000)
    assert p['candidate_id'] is not None
    assert set((ws/'batches').iterdir())-old_batches=={ws/'batches'/p['candidate_id']}
    assert not list(ws.rglob('*.staging'))
    w=Window(exe,ws)
    try:
        assert w.frame(9)['non_air']==4982
        # Terminate only the disposable child with an unreviewed candidate and recover.
        w.child.kill()
        w.child.wait()
        w=Window(exe,ws)
        assert w.frame(9)['candidate_id']==p['candidate_id']
        assert check(5,9,5000)['candidate_id']==p['candidate_id']
        capture(w.h,lab/'05-recovered.png')
        w.click(218,554)
        assert w.frame(10)['non_air']==5000
        check(5,10,5000)
        # Simulate a paused reader with a modal dialog. Intermediate frames may coalesce.
        w.click(76,215)
        modal=wait(lambda:find(w.pid,'#32770'),'pause dialog')
        for i in range(3):
            v=do(preview('burst-'+str(i),5))
            do(decide('discard',v,'burst-end-'+str(i)))
        assert post(modal,16,0,0)
        assert w.frame(16)['non_air']==5000
        check(5,16,5000)
        report['race']=replies
        # A human single-cell commit goes first. A previously prepared AI request now has a stale base.
        w.field(76,215,'13 2 13')
        w.field(84,389,'minecraft:oak_log[axis=x]')
        assert w.frame(17)['actor']=='human'
        occupied=check(5,17,5000)
        do(decide('discard',occupied,'discard-human'),'FORBIDDEN')
        w.click(84,555)
        assert w.frame(18)['non_air']==5001
        do(preview('late-preview',5),'STALE')
        check(6,18,5001)
        old=do(preview('wrong-value',6),'CONFLICT')
        assert old['conflicts'][0]['current']=='minecraft:oak_log[axis=x]'
        w.click(w.width-263,32)
        assert w.frame(19)['non_air']==5000
        check(7,19,5000)
        print('PASS earlier human edit is preserved against stale AI and stale preimage',flush=True)
        print('PASS concurrent writers, restart and sequence catch-up',flush=True)
        durations=[]
        times=[]
        samples=[]
        for i in range(args.count):
            p,cli_ms=send(preview(f'timer-{i}',7),quiet=True)
            e=w.frame(p['seq'])
            assert e['candidate_id']==p['candidate_id'] and e['non_air']==4982 and e['seq']==20+i*2
            latency=(int(e['first_frame_ns'])-int(p['published_ns']))/1e6
            assert latency>=0
            durations.append(latency)
            times.append(cli_ms)
            samples.append(dict(seq=e['seq'],frame_ms=latency,cli_ms=cli_ms,
                    published_ns=p['published_ns'],first_frame_ns=e['first_frame_ns']))
            end=send(decide('discard',p,f'discard-{i}'),quiet=True)[0]
            assert w.frame(end['seq'])['non_air']==5000
            if (i+1)%25==0: print('Measured',i+1,flush=True)
        def stats(vals):
            return dict(median=round(statistics.median(vals),3),p95=round(sorted(vals)[(len(vals)*95+99)//100-1],3),maximum=round(max(vals),3))
        report.update(poll_ms=70,count=args.count,missed=args.count-len(samples),latency_ms=stats(durations),
                      cli_ms=stats(times),os=platform.platform(),cpu=platform.processor(),logical_cpu=os.cpu_count())
        save(lab/'timings.json',samples)
        save(lab/'report.json',report)
        print('PASS',report['count'],report['latency_ms'],report['cli_ms'],flush=True)
    finally:
        w.close()
        log.close()

if __name__=='__main__':
    main()
