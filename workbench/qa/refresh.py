"""Reproduce stale mod catalogues in an already connected WB client."""
import ctypes as c
from ctypes import wintypes as t
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

from mods import Workbench, read, save, resource, Window, find, wait, post, contents


def main():
    source, lab = [Path(x).resolve() for x in sys.argv[1:3]]
    lab.mkdir(parents=True, exist_ok=False)
    exe = lab/'SVoxelWB.exe'
    shutil.copyfile(source, exe)
    base = Path(__file__).resolve().parents[2]/'examples/workbench'
    ws = lab/'ws'
    mods = lab/'mods'
    mods.mkdir()
    counter = 0
    results = {}

    def fresh(command):
        save(lab/'request.json', command)
        run = subprocess.run([exe, '--workspace', ws, '--request', lab/'request.json'],
                             stdout=subprocess.PIPE)
        return json.loads(run.stdout)

    opened = fresh(dict(op='open_pair', request_id='open', schematic=str(base/'building.schem'),
                        regions=str(base/'building.regions.json')))
    jar = mods/'test.jar'
    resource(jar, 'aaa', [12, 34, 56])
    with Workbench(exe, ws, opened['workspace_id']) as client:
        def probe(label, block, expected, request=None):
            nonlocal counter
            observed=[]
            for send in (client.request, fresh):
                counter += 1
                req = request.copy() if request else read(base/'window.preview.json')
                req['request_id'] = 'test-'+str(counter)
                if not request:
                    req['edits'][0]['after'] = block
                answer = send(req)
                assert answer['ok'] == expected, (label, answer)
                if expected:
                    assert send(dict(op='discard', base_rev=0, candidate_id=answer['candidate_id'],
                                     request_id='drop-'+str(counter)))['ok']
                observed.append(answer.get('code', 'OK'))
            assert observed[0] == observed[1], (label, observed)
            results[label] = observed
            print(label, observed, flush=True)

        probe('initial', 'wbqa:aaa', True)
        mods.rename(lab/'original')
        mods.write_bytes(b'Not a directory')
        probe('unavailable', 'wbqa:aaa', False)
        probe('vanilla', 'minecraft:glass', True)
        mods.rename(lab/'invalid-path')
        mods.mkdir()
        for i in range(1025):
            (mods/f'{i}.jar').touch()
        probe('overflow', 'wbqa:aaa', False)
        mods.rename(lab/'overflow')
        (lab/'original').rename(mods)
        probe('restored', 'wbqa:aaa', True)

        window = Window(exe, ws)
        try:
            time.sleep(.6)
            other = lab/'other.jar'
            resource(other, 'bbb', [12, 34, 56])
            stamp = jar.stat()
            jar.write_bytes(other.read_bytes())
            os.utime(jar, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
            current = jar.stat()
            assert (stamp.st_size, stamp.st_ctime_ns, stamp.st_mtime_ns) == (
                current.st_size, current.st_ctime_ns, current.st_mtime_ns)
            # Before explicit refresh, an existing client must already see a local write.
            probe('notify_old', 'wbqa:aaa', False)
            probe('notify_new', 'wbqa:bbb', True)
            window.click(window.width-169, window.height-20)
            dlg = wait(lambda: find(window.pid, '#32770'), 'manual refresh')
            time.sleep(.25)
            assert '1 个模组' in contents(dlg)
            assert post(find(window.pid, 'Button', dlg), 245, 0, 0)
            wait(lambda: not find(window.pid, '#32770'), 'close refresh')
            assert (ws/'mods-refresh.json').is_file()
            probe('same_stamp_old', 'wbqa:aaa', False)
            probe('same_stamp_new', 'wbqa:bbb', True)
            beam = dict(op='preview_geometry', base_rev=0, box=dict(min=[1,25,1], max=[5,25,1]),
                        geometry=dict(points=dict(A=[1,25,1], B=[5,25,1]),
                                      curves=[dict(type='line', id='ab', points=['A','B'])],
                                      paths=[dict(id='beam', edges=['ab'], block='wbqa:bbb')]))
            probe('geometry', None, True, beam)

            win = c.WinDLL('kernel32', use_last_error=True)
            win.CreateFileW.argtypes=[t.LPCWSTR,t.DWORD,t.DWORD,t.LPVOID,t.DWORD,t.DWORD,t.HANDLE]
            win.CreateFileW.restype=t.HANDLE
            win.CloseHandle.argtypes=[t.HANDLE]
            busy = mods/'busy.jar'
            resource(busy, 'hemlock', [82,112,90])
            handle = win.CreateFileW(str(busy), 0x80000000, 0, None, 3, 128, None)
            assert handle and handle != c.c_void_p(-1).value
            try:
                probe('exclusive', 'wbqa:hemlock', False)
                time.sleep(3.5)
            finally:
                assert win.CloseHandle(handle)
            time.sleep(3.1)
            # The window must recover too. Only it can discard this human proposal.
            seq = read(ws/'state.json')['seq']
            window.frame(seq)
            window.field(76,215,'0 2 11')
            window.field(84,389,'wbqa:hemlock')
            cid = window.frame(seq+1)['candidate_id']
            request = dict(read(base/'read.json'), candidate_id=cid)
            for send in (client.request, fresh):
                reply = send(request)
                assert reply['ok'] and reply['candidate_actor'] == 'human'
                assert reply['cells'][0]['state'] == 'wbqa:hemlock'
            window.click(218,555)
            assert window.frame(seq+2)['candidate_id'] is None
            results['gui_after_release'] = True
            probe('released', 'wbqa:hemlock', True)
            assert client.request(dict(op='read'))['rev'] == 0
            save(lab/'refresh.json', results)
        finally:
            window.close()


if __name__ == '__main__':
    main()
