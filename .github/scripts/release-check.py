"""Exercise each distributable, not the cargo binary or staging directory."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile


root = Path(__file__).resolve().parents[2]
dist = root / "target" / "release"
name = os.environ["PACKAGE"]
version = os.environ["PACKAGE_VERSION"]
assets = Path(os.environ["RUNNER_TEMP"]) / "release-assets"
assets.mkdir()


def asset(ext):
    path = dist / (name + ext)
    if path.stat().st_size == 0:
        raise ValueError(f"{path} is empty")
    shutil.copyfile(path, assets / path.name)
    return path


def smoke(binary, prefix, cwd):
    licenses = prefix / "share" / "licenses" / "nero"
    for notice in ("LICENSE.txt", "luajit/COPYRIGHT", "libuv/LICENSE", "treesitter/LICENSE", "ghostty/LICENSE"):
        if not (licenses / notice).is_file():
            raise ValueError(f"missing packaged notice: {notice}")
    env = os.environ.copy()
    for key in ("VIM", "VIMRUNTIME", "LUA_PATH", "LUA_CPATH"):
        env.pop(key, None)
    env["PACKAGE_RUNTIME"] = str(prefix / "share" / "nvim" / "runtime")
    lines = subprocess.check_output([binary, "--version"], env=env, cwd=cwd, text=True).splitlines()
    expected = f"Nero v{version}"
    if not (lines[0] == expected or ("-" in version and lines[0].startswith(expected + "-"))):
        raise ValueError(f"expected {expected}, got {lines[0]}")
    if lines[1] != "Build type: Release" or not lines[2].startswith("LuaJIT "):
        raise ValueError(lines[:3])
    subprocess.run([binary, "-u", "NONE", "-i", "NONE", "-n", "-l",
                    root / ".github" / "scripts" / "release-check.lua"],
                   env=env, cwd=cwd, check=True, timeout=60)
    return lines[:3]


with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"]) as tmp:
    work = Path(tmp)
    windows = os.name == "nt"
    archive = asset(".zip" if windows else ".tar.gz")
    subprocess.run(["tar", "-xf", archive], cwd=work, check=True)
    prefix = work / name
    lines = smoke(prefix / "bin" / ("nero.exe" if windows else "nero"), prefix, work)
    if windows:
        msi = asset(".msi")
        # Compare the installer database version as well as the version of its payload.
        query = """
        $ErrorActionPreference = 'Stop'
        $db = (New-Object -ComObject WindowsInstaller.Installer).OpenDatabase($env:MSI, 0)
        $q = $db.OpenView("SELECT ``Value`` FROM ``Property`` WHERE ``Property``='ProductVersion'")
        $q.Execute()
        $q.Fetch().StringData(1)
        """
        product = subprocess.check_output(["pwsh", "-NoProfile", "-Command", query],
                                          env={**os.environ, "MSI": str(msi)}, text=True).strip()
        if product != version.split("-")[0]:
            raise ValueError(f"unexpected MSI ProductVersion: {product}")
        # An administrative image exercises Windows Installer without a machine-wide install.
        install = work / "msi"
        subprocess.run(["msiexec", "/a", msi, "/qn", "/norestart", f"TARGETDIR={install}"],
                       cwd=work, check=True, timeout=120)
        binary, = install.rglob("bin/nero.exe")
        smoke(binary, binary.parent.parent, work)
    elif name.startswith("nero-linux-"):
        image = asset(".appimage")
        with asset(".appimage.zsync").open("rb") as stream:
            header = stream.read(4096).split(b"\n\n", 1)[0].splitlines()
        if f"Length: {image.stat().st_size}".encode() not in header:
            raise ValueError("zsync metadata does not match the AppImage length")
        subprocess.run([image, "--appimage-extract"], cwd=work, stdout=subprocess.DEVNULL, check=True)
        appdir = work / "squashfs-root"
        smoke(appdir / "AppRun", appdir / "usr", work)
        if name == "nero-linux-x86_64":
            (assets / "version.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
