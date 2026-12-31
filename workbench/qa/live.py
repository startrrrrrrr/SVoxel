"""Native M4 acceptance on an isolated model. python -B live.py WB.exe KIT new-dir"""
from pathlib import Path
import sys, os, shutil, subprocess, json, time, hashlib
from sync import Window, capture, setpos, read, save

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from svx_client import Workbench

program,kit,lab=map(lambda v:Path(v).resolve(),sys.argv[1:4])
lab.mkdir(parents=True,exist_ok=False)
exe=lab/program.name
shutil.copyfile(program,exe)
ws=lab/'玉虹大厦'
def one(*args,code=None):
    p=subprocess.run([exe,'--workspace',ws,*args],timeout=15,capture_output=True,cwd=lab)
    msg=json.loads(p.stdout)
    assert not p.stderr and msg.get('code')==code and p.returncode==(2 if code else 0),(msg,p.stderr)
    return msg
def cli(obj,code=None):
    req=lab/'request.json'
    save(req,obj)
    return one('--request',req,code=code)
def state():return read(ws/'state.json')
def core():
    return {str(f.relative_to(ws)):hashlib.sha256(f.read_bytes()).hexdigest() for f in ws.rglob('*')
            if f.is_file() and not f.name.startswith(('.svx-','frames-'))}
def shot(name):
    time.sleep(.50)
    return capture(w.h,lab/(name+'.png'))
def bridge():
    return subprocess.Popen([exe,'--workspace',ws,'--session',wid],cwd=lab,
        stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
def channel_input(p,obj):
    p.stdin.write(json.dumps(obj).encode()+b'\n')
    p.stdin.flush()
def first_ping(p):
    r=json.loads(p.stdout.readline())
    assert r['event']=='ping'
    return r['token']

opened=read(kit/'protocol/01_open_pair.json')
for k in ('schematic','regions'):opened[k]=str(kit/opened[k])
wid=cli(opened)['workspace_id']
request=dict(read(kit/'protocol/02_preview.json'),request_id='m4-preview',base_rev=1)
report={'binary':hashlib.sha256(exe.read_bytes()).hexdigest(),'workspace_id':wid}
w=Window(exe,ws)
try:
    w.prepare()
    untouched=core()
    one('--connect','wrong',code='WORKSPACE')
    check=one('--connect',wid)
    assert check['connection']=='verified_once' and check['access']=='preview_only' and len(check['locks'])==1
    assert check['workspace_id']==wid and check['rev']==1
    report['verified_once']=True
    shot('01-verified')
    p=bridge()
    try:
        first_ping(p)
        channel_input(p,dict(op='pong',token='invalid'))
        assert json.loads(p.stdout.readline())['code']=='HEARTBEAT'
        assert p.wait(timeout=3)==2
        report['bad_ack_rejected']=True
    finally:
        if p.poll() is None:p.kill();p.wait()
    with Workbench(exe,ws,wid) as link:
        assert link.ready['connection']=='live' and link.ready['access']=='preview_only'
        try:
            with Workbench(exe,ws,wid):raise AssertionError("two owners")
        except ConnectionError as e:assert 'SESSION_BUSY' in str(e)
        report['second_owner_rejected']=True
        assert link.request(dict(op='read',workspace_id='wrong'))['code']=='WORKSPACE'
        assert link.request(dict(op='read'))['non_air']==5000
        assert link.request(dict(op='measure',boxes=[request['box']]))['results']
        assert link.analyzing()['analyzing']
        before=read(ws/'.svx-session.json')['at_ms']
        access=read(ws/'.svx-access.json')
        assert access['op']=='measure'
        shot('02-analysis')
        time.sleep(8.5)
        assert read(ws/'.svx-session.json')['at_ms']-before>=5500 and read(ws/'.svx-access.json')==access
        assert core()==untouched and not link.analyzing(False)['analyzing']
        report.update(automatic_heartbeat=True,heartbeat_does_not_replace_access=True,model_unchanged=True)
        test=link.request(dict(request,request_id='locked',box=dict(min=[12,2,9],max=[17,13,13]),
            edits=[dict(at=[12,3,10],before='minecraft:air',after='minecraft:stone')]))
        assert test['code']=='CONFLICT'
        response=link.request(request)
        cid=response['candidate_id']
        assert response['diff']==dict(add=28,remove=46,replace=4) and response['rev']==1
        assert link.request(request)==response
        rejected=link.request(dict(op='commit',request_id='no-grant',base_rev=1,candidate_id=cid))
        assert rejected['code']=='FORBIDDEN'
        report['candidate_diff']=response['diff']
        assert link.request(dict(op='read',candidate_id=cid))['non_air']==4982
        assert w.frame(2)['candidate_id']==cid
        shot('03-pending')
        chosen=core()
    assert core()==chosen and state()['candidate_id']==cid
    shot('04-offline')
    assert setpos(w.h,None,-16000,-16000,1000,690,84)
    shot('05-compact')
    assert setpos(w.h,None,-16000,-16000,1336,882,84)
    w.close()
    w=Window(exe,ws)
    assert w.frame(2)['candidate_id']==cid and w.frame(2)['non_air']==4982
    p=bridge()
    try:
        channel_input(p,dict(op='pong',token=first_ping(p)))
        assert json.loads(p.stdout.readline())['event']=='ready'
        start=time.monotonic()
        first_ping(p)
        assert json.loads(p.stdout.readline())['code']=='TIMEOUT'
        assert p.wait(timeout=3)==2
        report['no_pong_seconds']=round(time.monotonic()-start,3)
    finally:
        if p.poll() is None:p.kill();p.wait()
    assert core()==chosen
    p=bridge()
    try:
        channel_input(p,dict(op='pong',token=first_ping(p)))
        assert json.loads(p.stdout.readline())['event']=='ready'
    finally:
        if p.poll() is None:p.kill();p.wait()
    shot('06-abrupt')
    assert core()==chosen
    w.click(84,555)
    assert w.frame(3)['non_air']==4982 and state()['candidate_id'] is None
    report.update(after_disconnect_accepted=True,crash_preserved=True)
    shot('07-reviewed')
    w.click(w.width-263,32)
    assert w.frame(4)['non_air']==5000
    with Workbench(exe,ws,wid) as link:
        again=link.request(dict(request,request_id='second',base_rev=3))
        assert again['ok'] and again['candidate_id']!=cid
        assert w.frame(5)['non_air']==4982
    w.click(218,555)
    assert w.frame(6)['non_air']==5000 and state()['candidate_id'] is None
    report.update(after_disconnect_discarded=True,undo=True)
    assert cli(dict(op='read'))['non_air']==5000
    print('PASS',report,flush=True)
    save(lab/'live.json',report)
finally:w.close()
