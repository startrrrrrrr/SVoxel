"""Replay the original design inputs, never approve or modify a user's actual task.
Run with Python 3.9+. All projects and test receipts go into a new directory.
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess


def sha(data):
    return hashlib.sha256(data).hexdigest()


def read(f):
    return json.loads(f.read_text(encoding='utf-8-sig'))


def save(f, v):
    f.write_text(json.dumps(v, ensure_ascii=False, indent=2), encoding='utf-8')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('program', type=Path)
    parser.add_argument('templates', type=Path)
    parser.add_argument('destination', type=Path)
    parser.add_argument('--paired', action='store_true')
    parser.add_argument('--installed', action='store_true', help='fresh QA directory containing only both executables')
    parser.add_argument('--compare', type=Path)
    args = parser.parse_args()
    dst = args.destination.resolve()
    exe = dst / 'SVoxel.exe'
    if args.installed:
        if args.program.resolve() != exe or {f.name for f in dst.iterdir()} != {'SVoxel.exe','SVoxelWB.exe'}:
            parser.error('Use an empty QA installation containing ONLY SVoxel.exe and SVoxelWB.exe')
    else:
        dst.mkdir(parents=True, exist_ok=False)
        shutil.copyfile(args.program, exe)
    rows = []
    old = read(args.compare / 'batch.json')['rows'] if args.compare else None
    brief = read(args.templates / 'manifest.json')['models']
    assert len(brief) == 16
    for i, source in enumerate(brief):
        original = args.templates / '逐栋资料' / source['fname']
        name = 'Replay%02d' % (i+1)
        root = dst / 'workspace' / name
        design = read(original / '工程设计.json')
        calls = []

        def step(*action):
            result = subprocess.run([str(exe), '--project', name, *action], cwd=dst,
                                    capture_output=True, timeout=180)
            calls.append([*action, result.returncode])
            if result.returncode:
                raise RuntimeError((name, action, result.stderr.decode('utf8','replace')[:500]))
            return result.stdout

        step('--start')
        shutil.copyfile(original / '规划图.svg', root / '规划图.svg')
        step('--drawing')
        state = read(root / '.svoxel' / 'SVoxel_flow.json')
        design.update(session=state['session'], drawing_id=state['drawing']['id'])
        step('--blocks')
        # Select only the explicit states in this template, as in the original CLI sequence.
        materials = {obj['block'] for key in ('paths','faces','floors')
                     for obj in design.get(key, []) if obj.get('block')}
        for block in sorted(materials):
            assert json.loads(step('--block', block))['usable']
        save(root / 'design.json', design)
        step('--plan', 'design.json')
        step('--preview')
        for phase in ('frame', 'structure'):
            preview = read(root / '.svoxel' / 'SVoxel_flow.geometry.json')
            assert preview['building']['stage'] == phase
            assert preview['block_count'] > 0 and not (root / 'output').exists()
            if phase == 'structure':
                assert preview['block_count'] == source['blocks']
                assert preview['min'] == source['origin_xyz'] and preview['size'] == source['dimensions_xyz']
            save(root / 'review.json', dict(revision=preview['revision'], decision='approve',
                 reason='自动回归，核对阶段、模板尺寸和占格数据，仅供兼容测试。'))
            step('--review', 'review.json')
        step('--verify')
        output = root / 'output'
        assert sorted(p.name for p in output.iterdir()) == ['SVoxel_frame.audit.json','SVoxel_frame.png','SVoxel_frame.schem']
        archive = dst / '建筑库' / (name + '__' + state['session'])
        manifest = read(archive / 'manifest.json')
        for key, rel in manifest['files'].items():
            assert sha((archive / rel).read_bytes()) == manifest['sha256'][key]
        assert ('workbench_schematic' in manifest['files']) == args.paired
        if args.paired:
            reg = read(archive / manifest['files']['workbench_regions'])
            assert reg['status'] == 'unassigned' and reg['levels'] == []
            assert reg['schematic_sha256'] == manifest['sha256']['workbench_schematic']
        result = read(output / 'SVoxel_frame.audit.json')
        row = dict(name=name, source=source['fname'], input=sha((original/'工程设计.json').read_bytes()),
                   diagram=sha((original/'规划图.svg').read_bytes()),
                   schem=sha((output / 'SVoxel_frame.schem').read_bytes()),
                   preview=sha((output / 'SVoxel_frame.png').read_bytes()),
                   cells=result['block_count'], size=result['size'], offset=result['min'],
                   levels=sha(json.dumps(result['building']['levels'], sort_keys=True).encode()),
                   calls=calls)
        if old is not None:
            assert old[i] == row, (name, [k for k in row if old[i][k]!=row[k]])
        rows.append(row)
        save(dst / 'batch.json', {'binary':sha(exe.read_bytes()), 'rows':rows})
        print(name, row['cells'], 'original schem hash match', row['schem'] == source['sha256'], flush=True)
    print('OK',len(rows),sum(r['cells'] for r in rows),'paired',args.paired)


if __name__ == '__main__':
    main()
