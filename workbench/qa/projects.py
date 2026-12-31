"""B02/B04/B05/B06. Only creates disposable tasks in a fresh installation."""
import argparse
import shutil
import subprocess
from pathlib import Path
from replay import read, save, sha


def main():
    p = argparse.ArgumentParser()
    p.add_argument('exe', type=Path)
    p.add_argument('destination', type=Path)
    p.add_argument('--fault-exe', type=Path)
    args = p.parse_args()
    dst = args.destination.resolve()
    dst.mkdir(parents=True, exist_ok=False)
    exe = dst/'SVoxel.exe'
    shutil.copyfile(args.exe, exe)
    if args.fault_exe:
        fault = dst/'FailSecond.exe'
        shutil.copyfile(args.fault_exe, fault)
    template = Path(__file__).resolve().parents[2]/'examples/space_house.json'
    calls = []

    def run(name, *cmd, fail=False, faulted=False):
        args = [str(fault if faulted else exe)]
        if name:
            args += ['--project', name]
        r = subprocess.run(args+list(cmd), cwd=dst, capture_output=True, timeout=90)
        log = r.stderr.decode('utf-8','replace')
        calls.append([name, *cmd, r.returncode, log])
        assert (r.returncode != 0) == fail, (name, cmd, r.returncode, log)
        return log

    def task(name):
        return dst/'workspace'/name if name else dst

    def receipt(name):
        t = task(name)
        geom = read(t/'.svoxel/SVoxel_flow.geometry.json')
        save(t/'review.json', dict(decision='approve', revision=geom['revision'],
             reason='隔离环境兼容测试，确认分区数量及层高，非真实项目审批。'))

    def hashes(folder):
        return {f.relative_to(folder).as_posix(): sha(f.read_bytes()) for f in folder.rglob('*') if f.is_file()}

    lib = dst/'建筑库'
    names = ['一期住宅', '二期住宅','']
    expected = {}
    for name in names:
        run(name, '--start')
        t = task(name)
        (t/'规划图.svg').write_text('<svg xmlns="http://www.w3.org/2000/svg"><rect x="2" y="1" width="24" height="16"/></svg>',encoding='utf8')
        run(name, '--drawing')
        state = read(t/'.svoxel/SVoxel_flow.json')
        design = read(template)
        design.update(session=state['session'], drawing_id=state['drawing']['id'])
        if name == names[1]:
            design['floors'][1]['spaces'][-1]['function']='工作区'
        save(t/'design.json', design)
        run(name, '--plan','design.json')
        run(name, '--preview')
        receipt(name)
        run(name,'--review','review.json')
        assert not (t/'output').exists()
        receipt(name)
        expected[name] = lib/((name or '建筑')+'__'+state['session'])
    for name in names:
        t = task(name)
        if name == names[1]:
            before = hashes(lib)
            snap = hashes(t/'.svoxel')
            r=read(t/'review.json')
            save(t/'bad.json',dict(r, revision='stale-test'))
            run(name,'--review','bad.json',fail=True)
            assert before == hashes(lib) and snap == hashes(t/'.svoxel')
            if args.fault_exe:
                msg=run(name,'--review','review.json',fail=True,faulted=True)
                print('B06',msg.strip())
                assert name in msg and '工作台文件对' in msg
                assert not expected[name].exists() and not list((t/'output').glob('*'))
                assert before == hashes(lib) and snap == hashes(t/'.svoxel')
            run(names[0],'--verify')
        run(name,'--review','review.json')
        run(name,'--verify')
        j=read(expected[name]/'workbench/building.regions.json')
        assert len(j['levels'])==2
        assert j['levels'][1]['regions'][-1]['function']==('工作区' if name==names[1] else '阅读区')
        print(name or 'default',j['status'],[l['id'] for l in j['levels']],j['size'],j['schematic_offset'])
        assert len(list((t/'output').iterdir()))==3
    first = expected[names[0]]/'output/SVoxel_frame.schem'
    assert all((d/'output/SVoxel_frame.schem').read_bytes()==first.read_bytes() for d in expected.values())
    assert len(list(lib.iterdir()))==3
    save(dst/'projects.json', calls)
    print('OK isolated projects, use-only change, original equality, retry, fault test:',bool(args.fault_exe))


if __name__ == '__main__':
    main()
