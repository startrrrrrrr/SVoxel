"""Make a separate, intentionally broken installation for B06. Never edit the actual build."""
from pathlib import Path
from shutil import copyfile, copytree
import sys

src = Path(__file__).resolve().parents[2]
dest = Path(sys.argv[1]).resolve()
dest.mkdir(parents=True, exist_ok=False)
for name in ['Cargo.lock','Cargo.toml','build.rs','build_windows.rs','build_icon.rs','LICENSE','README.md','使用说明.md','几何测量.md']:
    copyfile(src/name, dest/name)
for name in ['src','.cargo','data','examples']:
    copytree(src/name,dest/name)
p = dest/'src/workflow/handoff.rs'
text = p.read_text(encoding='utf8')
needle = 'self.add(base, "workbench_regions"'
assert text.count(needle)==1
# A directory occupies the second file name only inside the test transaction.
p.write_text(text.replace(needle,'fs::create_dir(base.join(b))?;\n        '+needle),encoding='utf8')
print('B06 disposable source only:',dest)
