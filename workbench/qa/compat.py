"""Verify old immutable approvals on disposable copies, then replay the explicit instanced surfaces."""
import argparse
from pathlib import Path
from shutil import copytree, copyfile
from subprocess import run
from replay import sha, read, save


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('exe', type=Path)
    parser.add_argument('destination', type=Path)
    parser.add_argument('baselines', nargs='+', type=Path)
    args = parser.parse_args()
    dst = args.destination.resolve()
    dst.mkdir(parents=True, exist_ok=False)

    def call(exe,*cli):
        p = run([str(exe), *cli], capture_output=True, timeout=60)
        assert p.returncode==0, (cli,p.stderr.decode('utf8','replace'))
        return p.stdout

    def hashes(d):
        return {f.relative_to(d):sha(f.read_bytes()) for f in d.rglob('*') if f.is_file()}

    for n,b in enumerate(args.baselines):
        d = dst/f'checks{n}'
        copytree(b,d)
        exe = d/'new.exe'
        copyfile(args.exe,exe)
        old = hashes(d)
        names = sorted((d/'workspace').iterdir())
        failures = []
        for task in names:
            try:
                call(exe,'--project',task.name,'--verify')
            except AssertionError:
                failures.append(task.name)
        assert hashes(d)==old
        print('OLD RECEIPTS',b.name,len(names),'failed',failures,'untouched')
        assert not failures

    source = Path(__file__).resolve().parents[2]/'examples/surfaces/06_parametric_eave.json'
    reference = None
    for i,program in enumerate([args.baselines[0]/'SVoxel.exe',args.exe]):
        d=dst/f'case{i}'
        d.mkdir()
        exe=d/'SVoxel.exe'
        copyfile(program,exe)
        assert call(exe)==call(exe,'--help')
        results=[]
        for depth in (6,9):
            p=['--project',f'Eave{depth}']
            t=d/'workspace'/p[1]
            call(exe,*p,'--start')
            (t/'规划图.svg').write_text('<svg xmlns="http://www.w3.org/2000/svg"><path d="M2 8 Q10 20 18 8"/></svg>',encoding='utf8')
            call(exe,*p,'--drawing')
            state=read(t/'.svoxel/SVoxel_flow.json')
            design=read(source)
            design.update(session=state['session'],drawing_id=state['drawing']['id'])
            design['parameters']['depth']=depth
            save(t/'design.json',design)
            call(exe,*p,'--plan','design.json')
            call(exe,*p,'--preview')
            for stage in ('frame','structure'):
                snap=read(t/'.svoxel/SVoxel_flow.geometry.json')
                assert snap['building']['stage']==stage
                save(t/'review.json',dict(revision=snap['revision'],decision='approve',reason='隔离回归核对实例与显式构面。'))
                call(exe,*p,'--review','review.json')
            call(exe,*p,'--verify')
            audit=read(t/'output/SVoxel_frame.audit.json')
            assert len(audit['building']['fills'])==2 and audit['building']['levels']==[]
            results.append((sha((t/'output/SVoxel_frame.schem').read_bytes()), audit['size'], audit['min'],
                            audit['edges'],audit['paths'],audit['building']['resolved_points'],audit['building']['fills']))
        assert results[0][0]!=results[1][0] and results[0][1]!=results[1][1]
        print('INSTANCES',i,[(r[0],r[1]) for r in results])
        if reference:
            assert reference==results
        reference=results
    print('PASS compatibility')


if __name__=='__main__':
    main()
