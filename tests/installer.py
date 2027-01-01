"""Validate MSI planning and test its embedded driver without registering it."""
import ctypes as c
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from package_msi import (ASIO_KEY, CABINET, CLSID, COM_KEY, COMPONENT, DLL, FILE_ID,
                         NAME, OUTPUT, ROOT, SERVER_KEY, VERSION, PRODUCT, UPGRADE,
                         check, handle, msi, opened, ref)


def rows(db, query, columns):
    with opened(msi.MsiDatabaseOpenViewW, db, query) as view:
        check(msi.MsiViewExecute(view, 0))
        while True:
            record = handle()
            code = msi.MsiViewFetch(view, ref(record))
            if code == 259:  # ERROR_NO_MORE_ITEMS
                return
            check(code)
            try:
                values = []
                for i in range(1, columns + 1):
                    buf = c.create_unicode_buffer(1024)
                    check(msi.MsiRecordGetStringW(record, i, buf, ref(handle(len(buf)))))
                    values.append(buf.value)
                yield tuple(values)
            finally:
                msi.MsiCloseHandle(record)


def extract(db, tmp):
    query = f"SELECT `Data` FROM `_Streams` WHERE `Name`='{CABINET}'"
    with opened(msi.MsiDatabaseOpenViewW, db, query) as view:
        check(msi.MsiViewExecute(view, 0))
        with opened(msi.MsiViewFetch, view) as record, (tmp / CABINET).open("wb") as output:
            buf = c.create_string_buffer(32768)
            while True:
                size = handle(len(buf))
                check(msi.MsiRecordReadStream(record, 1, buf, ref(size)))
                if not size.value:
                    break
                output.write(buf.raw[:size.value])
    (tmp / "payload").mkdir()
    subprocess.run(["expand.exe", "-R", "-F:*", CABINET, "payload"], cwd=tmp, check=True,
                   stdout=subprocess.DEVNULL)
    result = tmp / DLL.name
    (tmp / "payload" / FILE_ID).rename(result)
    driver = result.read_bytes()
    assert driver == DLL.read_bytes()
    # 验证发布优化没有裁掉字体或随附的许可证。
    for name in ('MapleMono-Regular.ttf', 'MapleMono-Bold.ttf', 'LICENSE.txt'):
        assert (ROOT / 'assets' / 'maple-mono' / name).read_bytes() in driver, name
    # 同时检查单独分发的 DLL 和离线文档目录中的许可文本。
    for name in ('LICENSE', 'THIRD_PARTY_NOTICES.txt'):
        notice = (ROOT / name).read_bytes()
        assert notice and notice in driver, name
        assert (DLL.parent / name).read_bytes() == notice, name
    return result


def verify():
    if not __debug__:
        raise RuntimeError("Run tests with Python assertions enabled")
    msi.MsiSetInternalUI(2, None)
    check(msi.MsiVerifyPackageW(str(OUTPUT)))
    with opened(msi.MsiOpenPackageExW, str(OUTPUT), 1) as package:
        for action in ("FindRelatedProducts", "AppSearch", "LaunchConditions",
                       "ValidateProductID", "CostInitialize", "FileCost", "CostFinalize"):
            check(msi.MsiDoActionW(package, action), action)
        folder = c.create_unicode_buffer(1024)
        check(msi.MsiGetTargetPathW(package, "DriverFolder", folder, ref(handle(len(folder)))))
        assert Path(folder.value) == Path(os.environ["ProgramFiles"]) / NAME
        current, planned = c.c_int(), c.c_int()
        check(msi.MsiGetComponentStateW(package, "AsioComponent", ref(current), ref(planned)))
        assert planned.value == 3 or current.value == 3, (current.value, planned.value)
        print("MSI preflight OK:", folder.value)
    with tempfile.TemporaryDirectory() as stage:
        with opened(msi.MsiOpenDatabaseW, str(OUTPUT), None) as db:
            # 版本升级须沿用升级标识，并把真实文件版本写入 MSI 文件表。
            props = dict(rows(db, "SELECT * FROM Property", 2))
            assert props["ProductVersion"] == VERSION and props["ProductCode"] == PRODUCT
            assert props["UpgradeCode"] == UPGRADE
            assert list(rows(db, "SELECT `File`, `Version` FROM `File`", 2)) == [(FILE_ID, VERSION + ".0")]
            assert (UPGRADE, "0.0.0", VERSION, "", "256", "", "OLDERPRODUCTS") in rows(
                db, "SELECT * FROM `Upgrade`", 7)
            assert list(rows(db, "SELECT * FROM Component", 6)) == [
                ("AsioComponent", COMPONENT, "DriverFolder", "256", "", FILE_ID)]
            registry = set(rows(db, "SELECT * FROM Registry", 6))
            assert {(root, key, name, value, comp) for _, root, key, name, value, comp in registry} == {
                ("2", ASIO_KEY, "CLSID", CLSID, "AsioComponent"),
                ("2", ASIO_KEY, "Description", NAME, "AsioComponent"),
                ("2", COM_KEY, "", NAME, "AsioComponent"),
                ("2", SERVER_KEY, "", "[#" + FILE_ID + "]", "AsioComponent"),
                ("2", SERVER_KEY, "ThreadingModel", "Both", "AsioComponent"),
            }
            actions = {a: int(s) for a, _, s in rows(db, "SELECT * FROM InstallExecuteSequence", 3)}
            assert (actions["InstallInitialize"] < actions["RemoveExistingProducts"]
                    < actions["RemoveRegistryValues"]
                    < actions["RemoveFiles"] < actions["InstallFiles"]
                    < actions["WriteRegistryValues"] < actions["InstallFinalize"])
            dll = extract(db, Path(stage))
            print("MSI registration and embedded DLL OK")
        subprocess.run([sys.executable, ROOT / "tests" / "host.py", dll], check=True)
        if "--panel" in sys.argv:
            subprocess.run([sys.executable, ROOT / "tests" / "panel.py", dll], check=True)
            # 诊断测试也加载从当前 MSI 解出的驱动，避免误测旧的安装版本。
            subprocess.run([sys.executable, ROOT / "tests" / "diagnostics.py", dll], check=True)


if __name__ == "__main__":
    verify()
