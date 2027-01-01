"""Exercise the driver's own modal dialog and a local, unprivileged test peer."""
import ctypes as c
import os
from pathlib import Path
import socket
import sys
import tempfile
import threading
import time

from host import F, I, P, U, call, smoke

user = c.WinDLL('user32')
enum_proc = F(I, P, c.c_ssize_t)
user.EnumThreadWindows.argtypes = [U, enum_proc, c.c_ssize_t]
user.GetDlgItem.argtypes = [P, I]
user.GetDlgItem.restype = P
user.GetDlgItemTextW.argtypes = [P, I, c.c_wchar_p, I]
user.SetDlgItemTextW.argtypes = [P, I, c.c_wchar_p]
user.PostMessageW.argtypes = [P, U, c.c_size_t, c.c_ssize_t]


def check_drawing(control):
    """将监视区绘到内存位图，防止只有状态文字可读而控件实际空白。"""
    gdi = c.WinDLL('gdi32')
    gdi.CreateCompatibleDC.restype = gdi.CreateCompatibleBitmap.restype = P
    gdi.SelectObject.restype = user.GetDC.restype = P
    rect = (I * 4)()
    assert user.GetClientRect(P(control), c.byref(rect))
    w, h = rect[2:]
    dc = P(user.GetDC(P(control)))
    mem = P(gdi.CreateCompatibleDC(dc))
    bitmap = P(gdi.CreateCompatibleBitmap(dc, w, h))
    old = P(gdi.SelectObject(mem, bitmap))
    try:
        assert user.PrintWindow(P(control), mem, 1)
        # 字标首行的亮点与左侧背景必须有明显反差。
        header = gdi.GetPixel(mem, round(w * 28 / 688), round(h * 21 / 529))
        body = gdi.GetPixel(mem, w // 100, h // 3)
        assert header != -1 and body != -1 and (header & 255) - (body & 255) > 100
        # 确认 GDI 实际选中的字体，防止静默回退到系统字体。
        user.SendMessageW.restype = P
        font = user.SendMessageW(P(user.GetDlgItem(control, 101)), 0x31, 0, 0)
        assert font
        previous = gdi.SelectObject(mem, P(font))
        try:
            name = c.create_unicode_buffer(64)
            assert gdi.GetTextFaceW(mem, len(name), name)
            assert name.value == 'Maple Mono', name.value
        finally:
            gdi.SelectObject(mem, P(previous))
    finally:
        gdi.SelectObject(mem, old)
        gdi.DeleteObject(bitmap)
        gdi.DeleteDC(mem)
        user.ReleaseDC(P(control), dc)


def wait(fn, timeout=5):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(.02)
    raise TimeoutError('dialog or NTP state did not arrive')


def exercise(obj):
    path = Path(os.environ['LOCALAPPDATA']) / 'SoapLock' / 'ntp.txt'
    result = []
    thread = threading.Thread(target=lambda: result.append(call(obj, 21)), daemon=True)
    thread.start()

    def window():
        handles = []

        @enum_proc
        def collect(hwnd, _):
            if all(user.GetDlgItem(hwnd, i) for i in (101, 102, 1, 2, 3)):
                handles.append(hwnd)
            return 1
        user.EnumThreadWindows(thread.native_id, collect, 0)
        return next(iter(handles), None)

    def read(id_):
        buf = c.create_unicode_buffer(300)
        user.GetDlgItemTextW(hwnd, id_, buf, len(buf))
        return buf.value

    def apply(value):
        assert user.SetDlgItemTextW(hwnd, 101, value)
        assert user.PostMessageW(user.GetDlgItem(hwnd, 3), 0xf5, 0, 0)
        if not value:
            wait(lambda: path.exists() and path.read_text() == value)

    hwnd = wait(window)
    try:
        assert not read(101)
        wait(lambda: 'Local clock' in read(102))
        wait(lambda: user.IsWindowVisible(P(hwnd)))
        check_drawing(hwnd)
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as peer:
            peer.bind(('127.0.0.1', 0))
            peer.settimeout(3)
            address = '127.0.0.1:' + str(peer.getsockname()[1])
            apply(address)
            request, addr = peer.recvfrom(1024)
            assert request[0] == 0x23 and len(request) == 48
            pkt = bytearray(48)
            pkt[:2] = b'\x24\x02'
            pkt[24:32] = request[40:48]
            remote = int.from_bytes(request[40:48], 'big') + (1 << 26)
            pkt[32:40] = pkt[40:48] = remote.to_bytes(8, 'big')
            peer.sendto(pkt, addr)
            wait(lambda: 'NTP synchronized' in read(102))
            assert 'RTT —' not in read(102) and 'Drift —' in read(102)
            assert path.read_text() == address
            print(read(102))
            # 重新应用后发送无效包，接收错误时不能沿用原来的偏移。
            apply(address)
            _, addr = peer.recvfrom(1024)
            peer.sendto(b'bad', addr)
            wait(lambda: 'Invalid NTP packet' in read(102))
            assert 'Offset —' in read(102)
            apply('')
            wait(lambda: 'No NTP server configured' in read(102))
            assert 'RTT —' in read(102)
            assert user.SetDlgItemTextW(hwnd, 101, address)
            assert user.PostMessageW(user.GetDlgItem(hwnd, 2), 0xf5, 0, 0)
            thread.join(3)
            assert result == [0] and path.read_text() == ''
    finally:
        if thread.is_alive():
            user.PostMessageW(hwnd, 0x10, 0, 0)
        thread.join(3)
        assert result == [0]
    print('ASCII panel, Maple Mono, NTP, invalid reply, local fallback and Cancel OK')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as tmp:
        os.environ['LOCALAPPDATA'] = tmp
        smoke(Path(sys.argv[1]), exercise)
