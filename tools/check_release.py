"""Check local Windows release artifacts against the Git index and the tested build."""
import argparse
from hashlib import sha256
from pathlib import Path
import subprocess
import tomllib
from zipfile import ZipFile


ROOT = Path(__file__).resolve().parents[1]


def require(ok, message):
    if not ok:
        raise SystemExit(f"FAIL   {message}")


def git(*args):
    return subprocess.check_output(["git", "--no-optional-locks", "-C", ROOT, *args])


def check(package, binaries):
    version = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))["package"]["version"]
    root = f"svoxel-v{version}-win64/"
    require(package.name == root[:-1] + ".zip", "Wrong product or release version")
    digest = sha256(package.read_bytes()).hexdigest()
    sidecar = package.with_name(package.name + ".sha256").read_text("utf-8-sig")
    require(sidecar.split() == [digest, package.name], "ZIP name or SHA-256 mismatch")
    require(Path(git("rev-parse", "--show-toplevel").decode().strip()).resolve() == ROOT,
            "Run from the SVoxel source repository")
    require(not git("diff", "--name-only"), "Unstaged source edits")
    require(not git("ls-files", "--others", "--exclude-standard"), "Untracked source files")
    tracked = git("ls-files", "-z").decode().rstrip("\0").split("\0")
    with ZipFile(package) as archive:
        files = {}
        seen = set()
        for info in archive.infolist():
            name = info.filename
            require(name.startswith(root) and "\\" not in name and ".." not in name.split("/"),
                    f"Unexpected path {name}")
            require(name.casefold() not in seen, f"Duplicate path {name}")
            seen.add(name.casefold())
            if not info.is_dir():
                files[name[len(root):]] = sha256(archive.read(info)).hexdigest()
        checks = archive.read(root + "SHA256SUMS.txt").decode("utf-8").splitlines()
        manifest = {line[66:]: line[:64] for line in checks if line[64:66] == "  "}
        files.pop("SHA256SUMS.txt")
        require(len(checks) == len(manifest) and manifest == files, "Internal manifest differs")
        source = {n.removeprefix("source/"): h for n, h in files.items() if n.startswith("source/")}
        expected = {n: sha256((ROOT / n).read_bytes()).hexdigest() for n in tracked}
        require(source == expected, "Bundled source differs from the staged Git tree")
        shared = {n for n in tracked if n.startswith("examples/")} | {
            "LICENSE", "THIRD_PARTY_NOTICES.txt", "curves.schema.json", "使用说明.md",
            "建筑归档.md", "几何测量.md", "workbench/协作协议.md", "workbench/svx_client.py",
        }
        extras = {"SVoxel.exe", "SVoxelWB.exe", "README.md", "GUIDE.md", "workbench/README.md",
                  "mods/说明.txt", "方块数据说明.md"}
        expected_files = {"source/" + n for n in tracked} | shared | extras
        require(set(files) == expected_files, f"Unexpected or missing files {set(files) ^ expected_files}")
        for name in shared:
            require(files[name] == expected[name], f"Runtime resource differs {name}")
        require(files["方块数据说明.md"] == expected["data/README.md"], "Block data notes differ")
        for folder in ("workspace", "建筑库", "协作工作区"):
            require(root + folder + "/" in archive.namelist(), f"Missing {folder}/")
        for name in ("SVoxel", "SVoxelWB"):
            exe = binaries / (name + ".exe")
            require(files.get(exe.name) == sha256(exe.read_bytes()).hexdigest(),
                    f"Different executable {exe.name}")
            # Run only the local build, never a file extracted from an incoming archive.
            shown = subprocess.check_output([exe.resolve(), "--version"], timeout=15).decode().strip()
            require(shown == f"{name} {version}", f"Wrong program version {shown}")
    print(f"OK   {package.name}   {len(source)} source files   {len(files)+1} total   {digest}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path)
    parser.add_argument("binaries", type=Path, help="Directory of the tested Windows release binaries")
    args = parser.parse_args()
    check(args.package, args.binaries)
