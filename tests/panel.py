"""Exercise the driver's own modal dialog and a local, unprivileged test peer."""
import ctypes as c
import os
from pathlib import Path
import socket
import sys
import tempfile
import threading
import time

from host import D, F, I, P, U, audio_settings, call, playback, smoke

user = c.WinDLL('user32')
enum_proc = F(I, P, c.c_ssize_t)
user.EnumThreadWindows.argtypes = [U, enum_proc, c.c_ssize_t]
user.GetDlgItem.argtypes = [P, I]
user.GetDlgItem.restype = P
user.GetDlgItemTextW.argtypes = [P, I, c.c_wchar_p, I]
user.SetDlgItemTextW.argtypes = [P, I, c.c_wchar_p]
user.PostMessageW.argtypes = [P, U, c.c_size_t, c.c_ssize_t]
user.SendMessageW.argtypes = user.PostMessageW.argtypes
user.SendMessageW.restype = c.c_ssize_t


def bounds(hwnd):
    rect = (I * 4)()
    assert user.GetWindowRect(P(hwnd), c.byref(rect))
    return tuple(rect)


def check_title(hwnd):
    """检查完整窗口顶部及拖动边界，关闭按钮不应被当成标题。"""
    left, top, right, _ = bounds(hwnd)
    bar = user.GetDlgItem(hwnd, 105)
    page = user.GetDlgItem(hwnd, 108)
    close = user.GetDlgItem(hwnd, 106)
    x, y, split, bottom = bounds(bar)
    assert (x, y) == (left, top)
    assert bounds(page) == (split, top, bounds(close)[0], bottom)
    assert bounds(close) == (bounds(page)[2], top, right, bottom)
    assert bounds(user.GetDlgItem(hwnd, 102))[1] == bottom

    def hit(handle, x, y):
        point = ((y & 65535) << 16) | (x & 65535)
        return user.SendMessageW(handle, 0x84, 0, point)

    mid = (top + bottom) // 2
    assert hit(bar, left + 10, mid) == -1  # HTTRANSPARENT，交给父窗口处理
    assert hit(hwnd, left + 10, mid) == hit(hwnd, split - 1, mid) == 2
    assert hit(hwnd, split + 1, mid) == hit(page, split + 1, mid) == 1
    assert hit(close, right - 2, mid) == 1
    assert hit(hwnd, left + 10, bottom + 1) == 1


def check_drawing(control, editing=True, selected=(1, 2)):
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
        _, top, _, bottom = bounds(user.GetDlgItem(control, 102))
        offset = top - bounds(control)[1]
        header = gdi.GetPixel(mem, round(w * 28 / 688), offset + round((bottom - top) * 21 / 386))
        body = gdi.GetPixel(mem, w // 100, h // 3)
        assert header != -1 and body != -1 and (header & 255) - (body & 255) > 100
        # 标题末端不能因系统按钮重绘出现浅色空块，字符也须实际可见。
        left, _, right, _ = bounds(control)
        split = bounds(user.GetDlgItem(control, 106))[0] - left
        assert gdi.GetPixel(mem, split + 1, offset // 2) == gdi.GetPixel(mem, 1, offset // 2)
        assert any((gdi.GetPixel(mem, x, offset // 2) & 255) > 100
                   for x in range(split + 2, right - left - 2))
        # 原生编辑区位于自绘方括号内。切换焦点时，括号从灰绿变为亮绿。
        edit = user.GetDlgItem(control, 101)
        x, y, end, base = bounds(user.GetDlgItem(control, 107))
        ex, ey, er, eb = bounds(edit)
        assert x < ex < er < end and y < ey < eb < base
        assert not user.GetWindowLongW(P(edit), -16) & 0x800000  # WS_BORDER
        assert not user.GetWindowLongW(P(edit), -20) & 0x200  # WS_EX_CLIENTEDGE
        mid = (y + base) // 2 - bounds(control)[1]
        edge = 0x73fbb2 if editing else 0x657051
        assert gdi.GetPixel(mem, x - left, mid) == edge
        assert gdi.GetPixel(mem, end - left - 1, mid) == edge
        # 每行只有选中的档位使用 OK 键的亮绿底色，其他档位沿用深绿输入区。
        for base, index in zip((120, 130), selected):
            for i in range(6):
                x, y, right, bottom = bounds(user.GetDlgItem(control, base + i))
                color = gdi.GetPixel(mem, x - left + 1, (y + bottom) // 2 - bounds(control)[1])
                assert color == (0x73fbb2 if i == index else 0x26291c), (base + i, hex(color))
        # 确认 GDI 实际选中的字体，防止静默回退到系统字体。
        font = user.SendMessageW(P(edit), 0x31, 0, 0)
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


def find_dialog(thread):
    handles = []

    @enum_proc
    def collect(hwnd, _):
        if all(user.GetDlgItem(hwnd, i) for i in (101, 102, 105, 106, 107, 108, 120, 130, 110, 1, 2, 3)):
            handles.append(hwnd)
        return 1
    user.EnumThreadWindows(thread.native_id, collect, 0)
    return next(iter(handles), None)


def read_text(hwnd, id_=102):
    buf = c.create_unicode_buffer(2048)
    user.GetDlgItemTextW(hwnd, id_, buf, len(buf))
    return buf.value


def switch_page(hwnd):
    # 通过按钮切页，不能触发 Apply 或重置 NTP。
    user.SendMessageW(user.GetDlgItem(hwnd, 108), 0xf5, 0, 0)
    return read_text(hwnd)


def exercise(obj):
    path = Path(os.environ['LOCALAPPDATA']) / 'SoapLock' / 'ntp.txt'
    result = []
    thread = threading.Thread(target=lambda: result.append(call(obj, 21)), daemon=True)
    thread.start()

    def window():
        return find_dialog(thread)

    def read(id_):
        return read_text(hwnd, id_)

    def apply(value):
        assert user.SetDlgItemTextW(hwnd, 101, value)
        # 后台窗口可能忽略 BM_CLICK，网络回环测试直接发送 Apply 的 BN_CLICKED。
        assert user.PostMessageW(hwnd, 0x111, 3, user.GetDlgItem(hwnd, 3))
        if not value:
            wait(lambda: path.exists() and path.read_text() == value)

    def choose(rate, size):
        # 直接点击两个原生按钮，通过面板计算的周期验证选中值。
        for ctrl in (120 + rate, 130 + size):
            user.SendMessageW(user.GetDlgItem(hwnd, ctrl), 0xf5, 0, 0)

    audio = path.with_name('audio.txt')
    hwnd = wait(window)
    try:
        assert not read(101)
        wait(lambda: '| LOCAL |' in read(102))
        wait(lambda: user.IsWindowVisible(P(hwnd)))
        check_title(hwnd)
        assert read(108) == 'Diagnostics'
        assert 'Peak jitter —' in switch_page(hwnd)
        assert 'Last miss —' in read(102) and 'MMCSS —' in read(102)
        assert read(108) == 'Overview'
        assert 'Peak jitter' not in switch_page(hwnd)
        assert (read(121), read(132), read(110)) == ('48000 Hz', '256 smp', '5.33 ms / block')
        for i, hz in enumerate((44100, 48000, 88200, 96000, 176400, 192000)):
            for j, smp in enumerate((64, 128, 256, 512, 1024, 2048)):
                choose(i, j)
                assert read(110) == f'{smp * 1000 / hz:.2f} ms / block'
        choose(1, 2)
        # 将焦点移至 Apply，点击装饰区进入编辑；提示符不应写进地址。
        user.SendMessageW(hwnd, 0x28, user.GetDlgItem(hwnd, 3), 1)
        check_drawing(hwnd, editing=False)
        user.SendMessageW(hwnd, 0x111, 107, user.GetDlgItem(hwnd, 107))
        edit = user.GetDlgItem(hwnd, 101)
        user.SendMessageW(edit, 0x102, ord('a'), 0)
        assert read(101) == 'a'
        user.SendMessageW(edit, 0x102, 8, 0)
        assert not read(101)
        check_drawing(hwnd)
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as peer:
            peer.bind(('127.0.0.1', 0))
            peer.settimeout(3)
            address = '127.0.0.1:' + str(peer.getsockname()[1])
            apply(address)
            request, addr = peer.recvfrom(1024)
            assert request[0] == 0x23 and len(request) == 48
            # 已发出请求但还没回复时，不得提前显示锁定。
            assert '| ACQUIRING |' in read(102)
            pkt = bytearray(48)
            pkt[:2] = b'\x24\x02'
            pkt[24:32] = request[40:48]
            remote = int.from_bytes(request[40:48], 'big') + (1 << 26)
            pkt[32:40] = pkt[40:48] = remote.to_bytes(8, 'big')
            peer.sendto(pkt, addr)
            wait(lambda: '| LEARNING |' in read(102))
            check_drawing(hwnd)
            assert 'RTT —' not in read(102) and 'Drift —' in read(102)
            assert path.read_text() == address
            print(read(102))
            # 焦点还在编辑框时切页，再用未保存的草稿检查是否误读或误写配置。
            assert read(101) == address, 'Unexpected server text before selecting audio'
            choose(0, 3)
            assert read(101) == address, 'Server text changed while selecting audio'
            assert read(110) == '11.61 ms / block', 'Incorrect preview before page change'
            for cycle in range(10):
                draft = address if cycle == 0 else f'127.0.0.1:{11234 + cycle}'
                if cycle:
                    focus = 101 if cycle % 2 else 3
                    user.SendMessageW(hwnd, 0x28, user.GetDlgItem(hwnd, focus), 1)
                    assert user.SetDlgItemTextW(hwnd, 101, draft)
                assert 'NTP samples used 1 / 1' in switch_page(hwnd)
                assert read(101) == draft, ('Server text changed in diagnostics', cycle)
                assert read(110) == '11.61 ms / block', ('Audio preview lost in diagnostics', cycle)
                assert '| LEARNING |' in switch_page(hwnd)
                assert read(101) == draft, ('Server text changed in overview', cycle)
                assert read(110) == '11.61 ms / block', ('Audio preview lost in overview', cycle)
                assert path.read_text() == address, 'Page change saved the draft'
            print('10 view round trips kept the current and unsaved settings OK')
            user.SendMessageW(hwnd, 0x28, user.GetDlgItem(hwnd, 3), 1)
            check_drawing(hwnd, editing=False, selected=(0, 3))
            assert audio_settings(obj) == (48000, 256) and not audio.exists()
            apply(address)
            wait(lambda: '44100 Hz · 512 smp' in read(102))
            assert audio_settings(obj) == (44100, 512)
            assert '| LEARNING |' in read(102)
            assert audio.read_text().split() == ['44100', '512']
            # 重新应用后发送无效包，接收错误时不能沿用原来的偏移。
            apply(address)
            _, addr = peer.recvfrom(1024)
            peer.sendto(b'bad', addr)
            wait(lambda: 'Invalid NTP packet' in read(102))
            assert '| DEGRADED |' in read(102)
            assert 'Offset —' in read(102)
            apply('')
            wait(lambda: 'No NTP server configured' in read(102))
            assert '| LOCAL |' in read(102)
            assert 'RTT —' in read(102)
            assert user.SetDlgItemTextW(hwnd, 101, address)
            choose(5, 0)
            assert user.PostMessageW(user.GetDlgItem(hwnd, 2), 0xf5, 0, 0)
            thread.join(3)
            assert result == [0] and path.read_text() == ''
            assert audio_settings(obj) == (44100, 512)
    finally:
        if thread.is_alive():
            user.PostMessageW(hwnd, 0x10, 0, 0)
        thread.join(3)
        assert result == [0]

    def change_running(resets):
        nonlocal thread, hwnd
        result.clear()
        thread = threading.Thread(target=lambda: result.append(call(obj, 21)), daemon=True)
        thread.start()
        hwnd = wait(window)
        try:
            wait(lambda: 'Streaming · 44100 Hz · 512 smp' in read(102))
            assert read(110) == '11.61 ms / block'
            choose(3, 1)
            assert user.PostMessageW(hwnd, 0x111, 1, user.GetDlgItem(hwnd, 1))
            thread.join(3)
            assert result == [0] and resets == [(44100, 128)]
            assert audio.read_text().split() == ['96000', '128']
        finally:
            if thread.is_alive():
                user.PostMessageW(hwnd, 0x10, 0, 0)
                thread.join(3)

    playback(obj, True, 44100, 512, change_running)
    assert audio_settings(obj) == (96000, 128)
    print('Audio preview, Apply, Cancel, OK and host reset OK')
    # 重新打开，检查标题关闭键、Esc 和 Alt+F4 均放弃未应用的编辑。
    for action in ('close', 'escape', 'alt-f4'):
        # 宿主可以覆盖当前采样率，但不能改写面板中的用户偏好。
        hz = 48000 if action == 'close' else 96000
        assert call(obj, 14, (D,), hz) == 0
        result.clear()
        thread = threading.Thread(target=lambda: result.append(call(obj, 21)), daemon=True)
        thread.start()
        hwnd = wait(window)
        try:
            wait(lambda: user.IsWindowVisible(P(hwnd)))
            wait(lambda: f'{hz} Hz · 128 smp' in read(102))
            assert read(113) == ('HOST DIFFERS' if hz != 96000 else '')
            assert read(110) == '1.33 ms / block'
            assert user.SetDlgItemTextW(hwnd, 101, address)
            edit = user.GetDlgItem(hwnd, 101)
            if action == 'close':
                assert user.PostMessageW(user.GetDlgItem(hwnd, 106), 0xf5, 0, 0)
            elif action == 'escape':
                assert user.PostMessageW(edit, 0x100, 27, 0)
            else:
                assert user.PostMessageW(hwnd, 0x104, 0x73, 0x203e0001)
            thread.join(3)
            assert result == [0] and path.read_text() == '', action
        finally:
            if thread.is_alive():
                user.PostMessageW(hwnd, 0x10, 0, 0)
                thread.join(3)
    print('Title hit test, edit frame, close, Esc, Alt+F4, Maple Mono, NTP and fallback OK')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as tmp:
        os.environ['LOCALAPPDATA'] = tmp
        smoke(Path(sys.argv[1]), exercise)
        # 新实例应从临时配置中加载面板保存的参数。
        smoke(Path(sys.argv[1]), False, expected=(96000, 128))
