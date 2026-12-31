// Test-only wrappers. Find windows in the isolated child process only.
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class WBCheck {
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr other, int x, int y, int width, int height, uint flags);
    delegate bool Visit(IntPtr w, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h,Visit cb,IntPtr p);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
    public static IntPtr FileField(IntPtr dialog) {
        IntPtr edit=IntPtr.Zero;
        EnumChildWindows(dialog,(h,p)=>{
            var s=new StringBuilder(256);
            GetClassName(h,s,256);
            if(IsWindowVisible(h) && s.ToString()=="Edit") {
                var id = GetDlgCtrlID(h);
                if(id==1148 || id==1001 || edit==IntPtr.Zero)edit=h;
            }
            return true;
        },IntPtr.Zero);
        return edit;
    }
    [DllImport("user32.dll")] static extern bool EnumWindows(Visit cb, IntPtr p);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint id);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, [Out] int[] rc);
    [StructLayout(LayoutKind.Sequential)] struct Pixel { public int X,Y; }
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref Pixel p);
    public static bool Zoom(IntPtr h, int notches) {
        var p = new Pixel { X=810,Y=410 };
        return ClientToScreen(h,ref p) && PostMessageW(h,522,(IntPtr)(notches*120<<16),(IntPtr)((p.X & 65535)|(p.Y<<16)));
    }
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, int flags);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, int m, IntPtr w, IntPtr l);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr h,int m,IntPtr w,string s);
    public static IntPtr Find(uint pid, string cls) {
        IntPtr found=IntPtr.Zero;
        EnumWindows((h,p)=>{
            uint id;
            GetWindowThreadProcessId(h,out id);
            if(id==pid){
                var buf=new StringBuilder(256);
                GetClassName(h,buf,256);
                if (buf.ToString()==cls) {found=h;return false;}
            }
            return true;
        },IntPtr.Zero);
        return found;
    }
}
