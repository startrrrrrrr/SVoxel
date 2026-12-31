"""Use the same WB binary for an AI session, manual review and pair reimport."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
from mods import Workbench, Window, capture, read, save

BASE = Path(__file__).resolve().parents[2]/'examples/workbench'


def test(exe, lab, name, expected, status):
    lab.mkdir()
    piece = read(BASE/(name+'.geometry.json'))
    ws = lab/'ws'

    def request(directory, data):
        save(lab/'request.json', data)
        p = subprocess.run([exe, '--workspace', directory, '--request', lab/'request.json'],
                           capture_output=True, timeout=15)
        return json.loads(p.stdout)

    def open_pair(directory, files):
        return request(directory, dict(op='open_pair', request_id='start',
                                       schematic=str(files/'building.schem'),
                                       regions=str(files/'building.regions.json')))

    opened = (request(ws, dict(op='open_blank', request_id='start'))
              if name == 'pavilion' else open_pair(ws, BASE))
    w = Window(exe, ws)
    try:
        with Workbench(exe, ws, opened['workspace_id']) as ai:
            box = dict(min=[-10,0,-10], max=[26,19,21])
            query = dict(op='read', box=box)
            before = ai.request(query)
            assert before['local_geometry_available'] and not before['curves_available']
            capture(w.h, lab/'before.png')
            action = dict(op='preview_geometry', request_id='first', base_rev=0, **piece)
            p = ai.request(action)
            assert p['ok'] and p['diff'] == expected, p
            assert ai.request(action) == p
            candidate = p['candidate_id']
            assert w.frame(1)['candidate_id'] == candidate
            capture(w.h, lab/'candidate.png')
            assert ai.request(dict(op='commit', request_id='no-grant', base_rev=0,
                                   candidate_id=candidate))['code'] == 'FORBIDDEN'
            assert ai.request(dict(op='read_geometry', candidate_id=candidate))['geometry'] == piece['geometry']
            after = ai.request(dict(query, candidate_id=candidate))
            assert after['status'] == status
            assert ai.request(query)['cells'] == before['cells']
            changed = []
            low, high = piece['box']['min'], piece['box']['max']
            for a, b in zip(before['cells'], after['cells']):
                if a != b:
                    assert a['at'] == b['at']
                    assert all(x <= y <= z for x,y,z in zip(low,a['at'],high))
                    changed.append(a['at'])
            assert len(changed) == sum(expected.values())
            w.click(84,555)
            assert w.frame(2)['non_air'] == after['non_air']
            assert ai.request(query)['cells'] == after['cells']
            w.click(w.width-263,32)
            assert w.frame(3)['non_air'] == before['non_air']
            assert ai.request(query)['cells'] == before['cells']
            w.click(w.width-179,32)
            assert w.frame(4)['non_air'] == after['non_air']
            final = ai.request(query)
            assert final['rev'] == 3 and final['cells'] == after['cells']
            assert ai.request(dict(op='read_geometry', target_id=final['undo_id']))['geometry'] == piece['geometry']
            capture(w.h, lab/'final.png')
            reply = ai.request(dict(op='export_pair', request_id='save', parent=str(lab), base_rev=3))
            assert reply['ok'], reply
            folder = Path(reply['destination'])
            info = json.loads(subprocess.check_output(
                [exe,'--check-pair',folder/'building.schem',folder/'building.regions.json']))
            assert info['ok'] and info['status'] == status
            assert open_pair(lab/'roundtrip', folder)['ok']
            restored = request(lab/'roundtrip', query)
            assert restored['cells'] == final['cells'] and restored['non_air'] == final['non_air']
            assert restored['offset'] == final['offset'] and restored['size'] == final['size']
            assert restored['status'] == status
            save(lab/'result.json', dict(diff=expected, pair=info, cells_checked=len(final['cells'])))
            print(name, expected, status, final['non_air'], len(final['cells']), flush=True)
    finally:
        w.close()


if __name__ == '__main__':
    source, directory = [Path(x).resolve() for x in sys.argv[1:3]]
    directory.mkdir(parents=True, exist_ok=False)
    binary = directory/'SVoxelWB.exe'
    shutil.copyfile(source, binary)
    protocol = subprocess.check_output([binary,'--protocol']).decode('utf-8')
    for word in ('open_blank', 'preview_geometry', 'read_geometry', 'clear'):
        assert word in protocol
    test(binary, directory/'roof', 'roof', dict(add=538,remove=220,replace=320), 'needs_review')
    test(binary, directory/'pavilion', 'pavilion', dict(add=804,remove=0,replace=0), 'unassigned')
