"""Native hot import with test-only JAR resources in a disposable program directory."""
import ctypes as c
from ctypes import wintypes as t
import json
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import time
import zipfile
import zlib
from sync import (api, u, H, Window, capture, chunk, enumchild, find, post, read, save,
                  settext, visitor, wait)

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from svx_client import Workbench

get_text = api(u, 'GetWindowTextW', c.c_int, H, t.LPWSTR, c.c_int)


def contents(window):
    result = []
    @visitor
    def child(h, _):
        buf = c.create_unicode_buffer(4096)
        if settext(h, 13, len(buf), buf):
            result.append(buf.value)
        return True
    enumchild(window, child, 0)
    return ' '.join(result)


def dialog(window, title):
    def check():
        h = find(window.pid, '#32770')
        if h:
            buf = c.create_unicode_buffer(256)
            get_text(h, buf, len(buf))
            if title in buf.value:
                return h
    return wait(check, title)


def mod_summary(window):
    # A visible dialog may still be populating its children. Wait for the
    # common footer independently of the expected count or import result.
    h = dialog(window, '模组资源')
    def body():
        msg = contents(h)
        if '仅读取 JAR 静态资源' in msg:
            return msg
    result = wait(body, 'mod summary text')
    button = wait(lambda: find(window.pid, 'Button', h), 'mod summary button')
    assert post(button, 245, 0, 0)
    wait(lambda: find(window.pid, '#32770') != h, 'close mod summary')
    return result


def resource(path, block, color):
    # Static blockstate and tiny uniform test texture. No code or third-party assets.
    image = (b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB',1,1,8,2,0,0,0))
             + chunk(b'IDAT',zlib.compress(b'\x00'+bytes(color))) + chunk(b'IEND',b''))
    with zipfile.ZipFile(path, 'x') as z:
        z.writestr(f'assets/wbqa/blockstates/{block}.json', json.dumps({
            'variants': {'': {'model': 'wbqa:block/'+block}}}))
        z.writestr(f'assets/wbqa/textures/block/{block}.png', image)


def main():
    source, lab = [Path(x).resolve() for x in sys.argv[1:3]]
    lab.mkdir(parents=True, exist_ok=False)
    exe = lab/'SVoxelWB.exe'
    shutil.copyfile(source, exe)
    base = Path(__file__).resolve().parents[2]/'examples/workbench'
    ws = lab/'共享'
    start = lab/'open.json'
    save(start, dict(op='open_pair', request_id='open', schematic=str(base/'building.schem'),
                     regions=str(base/'building.regions.json')))
    opened = json.loads(subprocess.check_output([exe, '--workspace', ws, '--request', start]))
    wid = opened['workspace_id']
    mods = lab/'mods'
    ext = lab/'外部资源 测试'
    ext.mkdir()
    good = ext/'模组 甲.JAR'
    resource(good, 'orange', [245,115,20])
    resource(ext/'重复.jar', 'orange', [200,1,2])
    (ext/'损坏.jar').write_bytes(b'not a jar')
    with zipfile.ZipFile(ext/'无方块.jar', 'x') as archive:
        archive.writestr('assets/wbqa/lang/zh_cn.json', '{}')
    # Valid ZIP, broken declaration. It must not reserve the ID of a corrected resource.
    bad_state = ext/'损坏状态.jar'
    with zipfile.ZipFile(bad_state, 'x') as archive:
        archive.writestr('assets/wbqa/blockstates/repaired.json', 'not-json')
    fixed = ext/'修正状态.jar'
    resource(fixed, 'repaired', [56,112,167])
    report = {}
    w = Window(exe, ws)

    def finish(title):
        msg = mod_summary(w)
        print(title, msg[:180], flush=True)
        report[title] = msg
        return msg

    def choose(path):
        w.click(w.width-270,w.height-20)
        h = dialog(w, '导入 MOD')
        edit = wait(lambda: find(w.pid,'Edit',h), 'picker filename')
        time.sleep(.22)
        assert settext(edit,12,0,str(path))
        assert post(h,273,1,0)
        return finish(path.name)

    def preview(link, name):
        req = read(base/'window.preview.json')
        req['request_id'] = name
        req['edits'][0]['after'] = 'wbqa:'+name
        return link.request(req)

    try:
        before = (ws/'state.json').read_bytes()
        with Workbench(exe, ws, wid) as link:
            time.sleep(.40)
            capture(w.h,lab/'01-window.png')
            bad_msg = choose(bad_state)
            assert '未导入' in bad_msg and 'wbqa:repaired' in bad_msg
            assert not (mods/bad_state.name).exists()
            assert '已导入' in choose(fixed)
            assert (mods/fixed.name).read_bytes() == fixed.read_bytes()
            (mods/fixed.name).rename(ext/'撤下修正.jar')
            assert '已导入' in choose(good)
            assert (mods/good.name).read_bytes()==good.read_bytes()
            assert '同名' in choose(good)
            assert '已有方块' in choose(ext/'重复.jar')
            assert '未导入' in choose(ext/'损坏.jar')
            assert '未找到' in choose(ext/'无方块.jar')
            assert set(mods.iterdir())=={mods/good.name}
            assert (ws/'state.json').read_bytes()==before
            first = preview(link, 'orange')
            assert first['ok'], first
            assert w.frame(1)['non_air']==2265
            chosen = (ws/'state.json').read_bytes()
            resource(mods/'新增.jar', 'aqua', [20,225,202])
            time.sleep(2.4)
            assert (ws/'state.json').read_bytes()==chosen
            capture(w.h,lab/'02-automatic.png')
            reply = link.request(dict(op='discard',request_id='release',base_rev=0,
                                      candidate_id=first['candidate_id']))
            assert reply['ok'] and w.frame(2)['non_air']==2264
            # Both the running client and existing GUI must see the second JAR.
            second = preview(link, 'aqua')
            assert second['ok'], second
            assert w.frame(3)['non_air']==2265
            w.click(w.width-169,w.height-20)
            assert '2 个模组' in finish('refresh')
            assert read(ws/'state.json')['candidate_id']==second['candidate_id']
            w.click(84,555)
            assert w.frame(4)['non_air']==2265
            cell = link.request(read(base/'read.json'))['cells'][0]
            assert cell['state']=='wbqa:aqua'
            w.click(w.width-263,32)
            assert w.frame(5)['non_air']==2264
            w.click(w.width-179,32)
            assert w.frame(6)['non_air']==2265
            assert link.request(read(base/'read.json'))['cells']==[cell]
            # No refresh button or new client request between adding the resource and editing in WB.
            resource(mods/'本地编辑.jar', 'violet', [148,52,240])
            time.sleep(2.4)
            w.field(76,215,'0 2 11')
            w.field(84,389,'wbqa:violet')
            proposed = w.frame(7)
            assert proposed['candidate_id'] and proposed['actor']=='human'
            sample = read(base/'read.json')
            sample['candidate_id'] = proposed['candidate_id']
            row = link.request(sample)
            assert row['ok'] and row['cells'][0]['state']=='wbqa:violet', row
            measured = link.request(dict(sample, op='measure'))
            assert measured['ok'] and measured['cells'][0]['state']=='wbqa:violet', measured
            capture(w.h,lab/'03-human.png')
            w.click(218,555)
            assert w.frame(8)['candidate_id'] is None
            assert link.request(read(base/'read.json'))['cells']==[cell]
            # An open WB and a connected client must not lock JARs between requests.
            clean = (ws/'state.json').read_bytes()
            replacement = ext/'同名更新.jar'
            resource(replacement, 'aqua', [223,29,145])
            replacement.replace(mods/'新增.jar')
            time.sleep(2.4)
            (mods/'新增.jar').rename(replacement)
            time.sleep(2.4)
            w.click(w.width-169,w.height-20)
            assert '2 个模组' in finish('removed')
            replacement.rename(mods/'新增.jar')
            time.sleep(2.4)
            assert (ws/'state.json').read_bytes()==clean
            assert link.request(read(base/'read.json'))['cells']==[cell]
            # Let the native picker supply both names in one selection, including spaces.
            resource(ext/'一 号.jar','first',[72,130,10])
            resource(ext/'二号.jar','second',[14,52,247])
            w.click(w.width-270,w.height-20)
            dlg = dialog(w, '导入 MOD')
            name = wait(lambda: find(w.pid,'Edit',dlg), 'multi filename')
            time.sleep(.25)
            assert settext(name,12,0,str(ext))
            assert post(dlg,273,1,0)
            time.sleep(.55)
            assert settext(name,12,0,'"一 号.jar" "二号.jar"')
            assert post(dlg,273,1,0)
            msg = finish('multiple')
            assert msg.count('已导入')==2, msg
            for filename in ('一 号.jar','二号.jar'):
                assert (mods/filename).read_bytes()==(ext/filename).read_bytes()
            report.update(auto=True, manual=True, candidate=True, history=True, replaced=True, final=cell)
            save(lab/'result.json',report)
            print('PASS native import, bad inputs, external hot addition, live client, undo and redo')
    finally:
        w.close()


if __name__=='__main__':
    main()
