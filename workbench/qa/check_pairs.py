"""Test a standalone Windows build with v0.3 fixtures plus fresh handoffs. No package code is executed."""
import argparse
from copy import deepcopy
import gzip
import json
from pathlib import Path
import subprocess
import tempfile
from replay import read, save, sha


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('exe', type=Path)
    parser.add_argument('kit', type=Path)
    parser.add_argument('batches', nargs='*', type=Path)
    args = parser.parse_args()
    success = rejected = 0

    def check(s, r, ok=True):
        nonlocal success, rejected
        proc = subprocess.run([args.exe.resolve(), '--check-pair', s, r], capture_output=True, timeout=15)
        msg = json.loads(proc.stdout)
        assert msg['ok'] == ok and proc.returncode == (0 if ok else 2), (s, r, msg)
        if ok:
            info = read(r)
            assert msg['pair_id'] == info['pair_id'] and msg['status'] == info['status']
            assert msg['offset'] == info['schematic_offset'] and msg['size'] == info['size']
            success += 1
        else:
            rejected += 1
            print('REJECT', msg['error'])
        return msg

    base = args.kit/'pairs'
    a = base/'ready/A/room.schem'
    b = base/'ready/B/room.schem'
    c = base/'unassigned/celadon.schem'
    ra, rb, rc = [f.with_suffix('.regions.json') for f in [a,b,c]]
    assert check(a,ra)['non_air']==check(b,rb)['non_air']==168
    assert check(c,rc)['non_air']==5000
    g = args.kit/'gallery16'
    total = 0
    for item in read(g/'index.json'):
        msg = check(g/item['file'], g/item['regions_file'])
        assert msg['non_air']==item['non_air'] and msg['offset']==item['offset_xyz']
        assert msg['size']==item['size_xyz'] and msg['status']=='unassigned'
        total += msg['non_air']
    assert total==112526 and success==19
    print('PASS v0.3',success,'gallery cells', total)

    with tempfile.TemporaryDirectory() as folder:
        q = Path(folder)
        j = q/'changed.regions.json'
        s = q/'changed.schem'
        check(a,rb,False)
        check(b,ra,False)
        check(a,j,False)
        check(s,ra,False)
        def modified(p,desc):
            save(j,desc)
            return check(p,j,False)
        modified(a,dict(read(ra),revision='other'))
        plain=gzip.decompress(c.read_bytes())
        marker=b'\x0a\x00\x08Metadata'
        old=plain[:plain.rindex(marker)]+b'\0\0'
        for raw in (gzip.compress(old,mtime=0),gzip.compress(plain,compresslevel=1,mtime=1)):
            s.write_bytes(raw)
            check(s,rc,False)
        for key,wrong in [('size',[1,1,1]),('schematic_offset',[0,0,0]),('data_version',0),('status','ready')]:
            modified(c,dict(read(rc),**{key:wrong}))
        assert rejected==11
        save(j,dict(read(ra),status='needs_review'))
        assert check(a,j)['status']=='needs_review'
        # Out-of-bounds, duplicate IDs/cells, forged file hash, invalid gzip/VarInt.
        modified(a,dict(read(rb),schematic_sha256=sha(a.read_bytes())))
        for key,value in [('schema','bad'),('building_id',' '),('status','unassigned'),('levels',[])]:
            modified(a,dict(read(ra),**{key:value}))
        for mode in range(6):
            desc=read(ra)
            level=desc['levels'][0]
            r=level['regions'][0]
            if mode==0:
                level['y']=100
            if mode==1:
                desc['levels'].append(deepcopy(level))
            if mode==2:
                level['regions'].append(deepcopy(r))
            if mode==3:
                r['cells'][0]=[100,100]
            if mode==4:
                r['cells'].append(r['cells'][0])
            if mode==5:
                level['void_cells'].append(r['cells'][0])
            modified(a,desc)
        k=plain.index(b'\x07\x00\x04Data')+11
        for bad in (b'',c.read_bytes()[:-6],c.read_bytes()+b'x',
                    gzip.compress(plain[:k]+b'\xff'*3+plain[k+3:]),
                    gzip.compress(plain.replace(b'Width\x00!',b'Width\xff\xff'))):
            s.write_bytes(bad)
            modified(s,dict(read(rc),schematic_sha256=sha(bad)))
        for folder in args.batches:
            count=0
            for manifest in sorted((folder/'建筑库').glob('*/manifest.json')):
                m=read(manifest)
                if m['stage']!='structure':
                    continue
                def asset(key):
                    f=manifest.parent/m['files'][key]
                    assert sha(f.read_bytes())==m['sha256'][key]
                    return f
                schem=asset('workbench_schematic')
                reg=asset('workbench_regions')
                out=check(schem,reg)
                assert out['regions_digest'] and out['non_air']==m['non_air_blocks']
                # The entire palette, offsets and data before Metadata must match the approved original.
                raw=gzip.decompress(schem.read_bytes())
                assert raw[:raw.rindex(marker)]+b'\0\0'==gzip.decompress(asset('schematic').read_bytes())
                count+=1
                desc=read(reg)
                if desc['levels']:
                    desc['levels'][0]['regions'][0]['function']='伪造用途'
                    assert 'regions_sha256' in modified(schem,desc)['error']
            assert count>0
            print('PASS',folder.name,count,'new exports')
    print('PASS accepted',success,'rejected',rejected)


if __name__=='__main__':
    main()
