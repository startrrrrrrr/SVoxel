"""Opt-in Windows integration. Replaces the user clipboard with a usable invitation."""
from pathlib import Path
import ctypes as c
from ctypes import wintypes as t
import subprocess, sys, time, json
from sync import api, u, H, Window, wait, setpos, capture, save


class Imported(Window):
    def __init__(self,exe,model):
        si=subprocess.STARTUPINFO()
        si.dwFlags|=subprocess.STARTF_USESHOWWINDOW
        si.wShowWindow=0
        self.child=subprocess.Popen([exe,'--open',model/'celadon.schem',model/'celadon.regions.json'],
            startupinfo=si,cwd=exe.parent)
        self.pid=self.child.pid
        try:
            self.h=wait(self.window,'sample workbench')
            assert setpos(self.h,None,-16000,-16000,1336,882,84)
            time.sleep(.35)
        except BaseException:
            self.child.kill()
            self.child.wait()
            raise



def main():
    if len(sys.argv)!=5 or sys.argv[4]!='--replace-clipboard':
        raise SystemExit('This test replaces your clipboard. Pass WB.exe KIT new-result-folder --replace-clipboard only with permission.')
    exe,kit,lab=[Path(p).resolve() for p in sys.argv[1:4]]
    lab.mkdir(parents=True,exist_ok=False)
    auto=exe.parent/'协作工作区'
    before=set(auto.iterdir()) if auto.exists() else set()
    owner=api(u,'GetClipboardOwner',H)
    window=Imported(exe,kit/'pairs/unassigned')
    try:
        # Take input only from our own newly created clipboard owner.
        capture(window.h,lab/'01-import.png')
        window.click(627,30)
        wait(lambda:owner()==window.h,'copy instruction')
        fields=api(u,'CreateWindowExW',H,t.DWORD,t.LPCWSTR,t.LPCWSTR,t.DWORD,
            c.c_int,c.c_int,c.c_int,c.c_int,H,H,H,c.c_void_p)
        edit=fields(0,'EDIT','',0x80000004,0,0,512,400,None,None,None,None)
        if not edit:raise c.WinError(c.get_last_error())
        try:
            if owner()!=window.h:raise RuntimeError('Clipboard has changed')
            api(u,'SendMessageW',t.LPARAM,H,t.UINT,t.WPARAM,t.LPARAM)(edit,0x302,0,0)  # WM_PASTE
            value=c.create_unicode_buffer(32768)
            n=api(u,'GetWindowTextW',c.c_int,H,t.LPWSTR,c.c_int)(edit,value,len(value))
            assert n>0
            invite=value.value
        finally:api(u,'DestroyWindow',t.BOOL,H)(edit)
        [ws]=list(set(auto.iterdir())-before)
        snapshot=(ws/'state.json').read_bytes()
        head=json.loads(snapshot)
        wid=head['workspace_id']
        doc=exe.parent/'workbench/协作协议.md'
        assert str(exe).replace("'","''") in invite and str(ws).replace("'","''") in invite
        assert '--protocol' in invite and '--connect' in invite and wid in invite
        if doc.is_file():assert str(doc).replace("'","''") in invite
        assert head['rev']==head['seq']==0 and not head['candidate_id']
        assert not (ws/'.svx-access.json').exists()
        time.sleep(.4)
        capture(window.h,lab/'02-copied.png')
        # Verify the same arguments without evaluating any clipboard text as code.
        p=subprocess.run([exe,'--workspace',ws,'--connect',wid],capture_output=True,timeout=10)
        r=json.loads(p.stdout)
        assert p.returncode==0 and r['workspace_id']==wid and r['access']=='preview_only'
        assert (ws/'state.json').read_bytes()==snapshot
        time.sleep(.6)
        capture(window.h,lab/'03-verified.png')
        save(lab/'clipboard.json',dict(auto_create=True,native_paste=True,correct_paths=True,
            workspace_id=wid,model_unchanged=True,connected=r))
        print('PASS native copy/paste',ws,wid)
    finally:
        window.close()


if __name__=='__main__':
    main()
