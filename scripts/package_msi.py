"""Build a per-machine x64 MSI with Windows Installer and MakeCab, no extra SDK."""
import ctypes as c
import re
import shutil
import struct
import subprocess
import tempfile
import uuid
from contextlib import contextmanager
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "dist"
DLL = DIST / "soap_lock_asio.dll"
NAME = "Soap Lock ASIO"
CLSID = "{7BAA6B5D-F973-4673-B354-943FBF18D3D1}"
UPGRADE = "{1731DBEE-CEFE-4F12-932C-35A2C116795A}"
COMPONENT = "{0076AC81-D2B6-4E1A-B5A0-930825E4AE95}"
ASIO_KEY = "SOFTWARE\\ASIO\\" + NAME
COM_KEY = "SOFTWARE\\Classes\\CLSID\\" + CLSID
SERVER_KEY = COM_KEY + "\\InprocServer32"
CABINET = "driver.cab"
FILE_ID = "SoapLockDll"
VERSION = re.search(r'(?m)^version = "(\d+\.\d+\.\d+)"', (ROOT / "Cargo.toml").read_text())[1]
PRODUCT = "{" + str(uuid.uuid5(uuid.UUID(UPGRADE), "x64-" + VERSION)).upper() + "}"
OUTPUT = DIST / f"SoapLockASIO-{VERSION}-x64.msi"

msi = c.WinDLL("msi.dll")
handle = c.c_uint
ref = c.byref
msi.MsiCreateRecord.restype = handle
msi.MsiGetLastErrorRecord.restype = handle


def check(code, context="Windows Installer"):
    if not code:
        return
    err = msi.MsiGetLastErrorRecord()
    message = c.create_unicode_buffer(2048)
    if err:
        msi.MsiFormatRecordW(0, err, message, ref(c.c_uint(len(message))))
        msi.MsiCloseHandle(err)
    raise RuntimeError(f"{context}: {code} {message.value or c.FormatError(code)}")


@contextmanager
def opened(api, *args):
    obj = handle()
    check(api(*args, ref(obj)), api.__name__)
    try:
        yield obj
    finally:
        msi.MsiCloseHandle(obj)


def summary(db):
    with opened(msi.MsiGetSummaryInformationW, db, None, 16) as info:
        # PID_TEMPLATE, PID_REVNUMBER, PID_PAGECOUNT and PID_WORDCOUNT.
        fields = {1: 1252, 2: "Installation Database", 3: NAME, 4: "Soap Lock",
                  5: "Installer, ASIO", 6: "Windows x64 virtual audio driver",
                  7: "x64;1033", 9: "{" + str(uuid.uuid4()).upper() + "}",
                  14: 500, 15: 2, 18: "Soap Lock MSI Builder", 19: 2}
        for key, value in fields.items():
            kind = 30 if isinstance(value, str) else (2 if key == 1 else 3)
            number, text = (0, value) if kind == 30 else (value, None)
            check(msi.MsiSummaryInfoSetPropertyW(info, key, kind, number, None, text))
        check(msi.MsiSummaryInfoPersist(info))


def embed(db, cab):
    sql = "INSERT INTO `_Streams` (`Name`, `Data`) VALUES (?, ?)"
    with opened(msi.MsiDatabaseOpenViewW, db, sql) as view:
        record = msi.MsiCreateRecord(2)
        try:
            check(msi.MsiRecordSetStringW(record, 1, CABINET))
            check(msi.MsiRecordSetStreamW(record, 2, str(cab)))
            check(msi.MsiViewExecute(view, record))
        finally:
            msi.MsiCloseHandle(record)


def populate(db, work):
    def table(name, columns, types, keys, rows):
        # Windows Installer text archive. Upper-case type means nullable.
        header = [columns.split(), types.split(), [name, *keys.split()]]
        if not all(len(row) == len(header[0]) for row in [header[1], *rows]):
            raise ValueError(f"Bad column count in {name}")
        path = work / (name + ".idt")
        with path.open("w", encoding="ascii", newline="\r\n") as f:
            for row in [*header, *rows]:
                f.write("\t".join(str(x) if x is not None else "" for x in row) + "\n")
        check(msi.MsiDatabaseImportW(db, str(work), path.name), name)

    table("Property", "Property Value", "s72 l0", "Property", [
        ("ProductName", NAME), ("ProductCode", PRODUCT), ("ProductVersion", VERSION),
        ("ProductLanguage", 1033), ("Manufacturer", "Soap Lock"), ("UpgradeCode", UPGRADE),
        ("ALLUSERS", 1), ("INSTALLLEVEL", 1), ("LIMITUI", 1), ("ARPNOMODIFY", 1),
        ("SecureCustomProperties", "OLDERPRODUCTS;NEWERPRODUCTS;ASIOIDENTITY;COMIDENTITY"),
    ])
    table("Directory", "Directory Directory_Parent DefaultDir", "s72 S72 l255", "Directory", [
        ("TARGETDIR", None, "SourceDir"),
        ("ProgramFiles64Folder", "TARGETDIR", "."),
        ("DriverFolder", "ProgramFiles64Folder", "SOAPLOCK|" + NAME),
    ])
    table("Feature", "Feature Feature_Parent Title Description Display Level Directory_ Attributes",
          "s38 S38 L64 L255 I2 i2 S72 i2", "Feature", [
              ("Driver", None, NAME, "ASIO driver and COM registration", 1, 1, None, 24),
          ])
    table("Component", "Component ComponentId Directory_ Attributes Condition KeyPath",
          "s72 S38 s72 i2 S255 S72", "Component", [
              ("AsioComponent", COMPONENT, "DriverFolder", 256, None, FILE_ID),
          ])
    table("FeatureComponents", "Feature_ Component_", "s38 s72", "Feature_ Component_",
          [("Driver", "AsioComponent")])
    table("File", "File Component_ FileName FileSize Version Language Attributes Sequence",
          "s72 s72 l255 i4 S72 S20 I2 i2", "File", [
              (FILE_ID, "AsioComponent", "SOAPLOCK.DLL|" + DLL.name, DLL.stat().st_size,
               VERSION + ".0", "1033", 512, 1),
          ])
    table("Media", "DiskId LastSequence DiskPrompt Cabinet VolumeLabel Source",
          "i2 i2 L64 S255 S32 S72", "DiskId", [(1, 1, None, "#" + CABINET, None, None)])
    table("Registry", "Registry Root Key Name Value Component_", "s72 i2 l255 L255 L0 s72",
          "Registry", [
              ("AsioId", 2, ASIO_KEY, "CLSID", CLSID, "AsioComponent"),
              ("Description", 2, ASIO_KEY, "Description", NAME, "AsioComponent"),
              ("ComName", 2, COM_KEY, None, NAME, "AsioComponent"),
              ("Server", 2, SERVER_KEY, None, "[#" + FILE_ID + "]", "AsioComponent"),
              ("Threading", 2, SERVER_KEY, "ThreadingModel", "Both", "AsioComponent"),
          ])
    # AppSearch queries the Signature table even for a raw registry value.
    table("Signature", "Signature FileName MinVersion MaxVersion MinSize MaxSize MinDate MaxDate Languages",
          "s72 s255 S20 S20 I4 I4 I4 I4 S255", "Signature", [])
    table("RegLocator", "Signature_ Root Key Name Type", "s72 i2 s255 S255 I2", "Signature_", [
        ("AsioName", 2, ASIO_KEY, "CLSID", 18), ("ComName", 2, COM_KEY, None, 18),
    ])
    table("AppSearch", "Property Signature_", "s72 s72", "Property Signature_", [
        ("ASIOIDENTITY", "AsioName"), ("COMIDENTITY", "ComName"),
    ])
    table("Upgrade", "UpgradeCode VersionMin VersionMax Language Attributes Remove ActionProperty",
          "s38 S20 S20 S255 i4 S255 s72", "UpgradeCode VersionMin VersionMax Language Attributes", [
              (UPGRADE, "0.0.0", VERSION, None, 256, None, "OLDERPRODUCTS"),
              (UPGRADE, VERSION, None, None, 2, None, "NEWERPRODUCTS"),
          ])
    table("LaunchCondition", "Condition Description", "s255 l255", "Condition", [
        ("Installed OR VersionNT64", "This driver requires 64-bit Windows."),
        ("Installed OR NOT NEWERPRODUCTS", "A newer version is already installed."),
        (f'Installed OR NOT ASIOIDENTITY OR ASIOIDENTITY ~= "{CLSID}"',
         "Another driver uses this ASIO name."),
        (f'Installed OR NOT COMIDENTITY OR COMIDENTITY ~= "{NAME}"',
         "Another COM class uses this CLSID."),
    ])
    cost = [("CostInitialize", None, 800), ("FileCost", None, 900), ("CostFinalize", None, 1000)]
    detect = [("FindRelatedProducts", None, 25), ("AppSearch", None, 50),
              ("LaunchConditions", None, 100), ("ValidateProductID", None, 700)]
    init = [("InstallValidate", None, 1400), ("InstallInitialize", None, 1500)]
    finalize = [("InstallFinalize", None, 6600)]
    sequences = {
        "InstallExecuteSequence": [
            *detect, *cost, *init, ("RemoveExistingProducts", "OLDERPRODUCTS", 1510),
            ("ProcessComponents", None, 1600), ("UnpublishFeatures", None, 1800),
            ("RemoveRegistryValues", None, 2600), ("RemoveFiles", None, 3500),
            ("InstallFiles", None, 4000), ("WriteRegistryValues", None, 5000),
            ("RegisterUser", None, 6000), ("RegisterProduct", None, 6100),
            ("PublishFeatures", None, 6300), ("PublishProduct", None, 6400), *finalize,
        ],
        "InstallUISequence": [*detect, *cost, ("ExecuteAction", None, 1300)],
        "AdminExecuteSequence": [*cost, *init, ("InstallAdminPackage", None, 3900),
                                 ("InstallFiles", None, 4000), *finalize],
        "AdminUISequence": [*cost, ("ExecuteAction", None, 1300)],
    }
    for name, actions in sequences.items():
        table(name, "Action Condition Sequence", "s72 S255 I2", "Action", actions)


def build():
    raw = DLL.read_bytes()
    pe = struct.unpack_from("<I", raw, 60)[0]
    if raw[pe:pe+6] != b"PE\0\0\x64\x86":
        raise ValueError("Expected AMD64 DLL")
    with tempfile.TemporaryDirectory(dir=DIST) as tmp:
        work = Path(tmp)
        shutil.copyfile(DLL, work / FILE_ID)
        subprocess.run(["makecab.exe", "/D", "CompressionType=MSZIP", FILE_ID, CABINET],
                       cwd=work, check=True, stdout=subprocess.DEVNULL)
        package = work / OUTPUT.name
        with opened(msi.MsiOpenDatabaseW, str(package), c.c_void_p(3)) as db:
            summary(db)
            populate(db, work)
            embed(db, work / CABINET)
            check(msi.MsiDatabaseCommit(db))
        check(msi.MsiVerifyPackageW(str(package)))
        package.replace(OUTPUT)
    print("Built", OUTPUT)


if __name__ == "__main__":
    build()
