"""用实际 DLL 核对面板读数。--clock 使用正常轮询周期，整个过程仅访问本机回环地址。"""
import argparse
from contextlib import contextmanager
import ctypes as c
import math
import os
from pathlib import Path
import re
import socket
import tempfile
import threading
import time
import uuid

from host import D, P, REF, call, playback, smoke
from panel import find_dialog, read_text, switch_page, user, wait


@contextmanager
def dialog(obj):
    # 定位本次调用创建的窗口，不枚举其他进程中的面板。
    result = []
    thread = threading.Thread(target=lambda: result.append(call(obj, 21)), daemon=True)
    thread.start()
    hwnd = wait(lambda: find_dialog(thread))
    try:
        wait(lambda: user.IsWindowVisible(P(hwnd)) and read_text(hwnd))
        yield hwnd
    finally:
        user.PostMessageW(hwnd, 0x10, 0, 0)
        thread.join(4)
        assert result == [0], result


def refresh(hwnd):
    user.SendMessageW(hwnd, 0x113, 1, 0)
    return read_text(hwnd)


def capture(hwnd, path):
    """让 Windows 把驱动自己绘制的客户区直接保存成 PNG，不截取桌面。"""
    gdi = c.WinDLL('gdi32')
    plus = c.WinDLL('gdiplus')
    user.GetDC.restype = gdi.CreateCompatibleDC.restype = P
    gdi.CreateCompatibleBitmap.restype = gdi.SelectObject.restype = P
    rect = (c.c_long * 4)()
    assert user.GetClientRect(P(hwnd), REF(rect))
    dc = P(user.GetDC(P(hwnd)))
    mem = P(gdi.CreateCompatibleDC(dc))
    bitmap = P(gdi.CreateCompatibleBitmap(dc, rect[2], rect[3]))
    token, image = P(), P()
    png = uuid.UUID("557cf406-1a04-11d3-9a73-0000f81ef32e").bytes_le
    try:
        old = P(gdi.SelectObject(mem, bitmap))
        try:
            assert user.PrintWindow(P(hwnd), mem, 1)
        finally:
            gdi.SelectObject(mem, old)
        assert plus.GdiplusStartup(REF(token), (c.c_uint64 * 3)(1, 0, 0), None) == 0
        assert plus.GdipCreateBitmapFromHBITMAP(bitmap, None, REF(image)) == 0
        path.parent.mkdir(parents=True, exist_ok=True)
        assert plus.GdipSaveImageToFile(image, str(path), png, None) == 0
    finally:
        if image:
            plus.GdipDisposeImage(image)
        if token:
            plus.GdiplusShutdown(token)
        gdi.DeleteObject(bitmap)
        gdi.DeleteDC(mem)
        user.ReleaseDC(P(hwnd), dc)


def field(text, label):
    return next(row[len(label) + 1:] for row in text.splitlines() if row.startswith(label + ' '))


def compare_timing(text, stamps, hz, frames):
    # 宿主收到的时间戳独立计算，与驱动的滚动窗口和整轮峰值逐项对照。
    intervals = [b - a for a, b in zip(stamps, stamps[1:])]
    jitter = [abs(n - round(frames * 1e9 / hz)) for n in intervals]
    assert field(text, 'TIMING') == f'[{min(1024, len(intervals))}/1024]'
    for name, series in [('Interval', intervals), ('Jitter', jitter)]:
        values = sorted(series[-1024:])
        for p in (95, 99):
            exact = values[math.ceil(len(values) * p / 100) - 1] / 1e6
            actual = float(field(text, f'{name} P{p}').split()[0])
            assert abs(actual - exact) <= .000501, (name, p, actual, exact)
    assert abs(float(field(text, 'Peak jitter').split()[0]) - max(jitter) / 1e6) <= .000501
    assert field(text, 'Timer') in ('HI-RES', 'SLEEP')
    assert field(text, 'MMCSS') in ('PRO AUDIO', 'OFF')


def late_test(obj):
    injected = threading.Event()

    def stall(n):
        # 仅阻塞测试宿主，驱动不能跳过宿主采样位置或破坏回环数据。
        if n == 12:
            time.sleep(.023)
            injected.set()

    def observe(_):
        assert injected.wait(2)
        with dialog(obj) as hwnd:
            text = switch_page(hwnd)
            assert '| DEGRADED | Recent missed blocks' in text, text
            assert 'LIVE 48000 Hz / 256 smp' in text
            assert 'Rate trim —' in text and 'Phase error —' in text
            assert int(field(text, 'Blocks')) >= 4
            assert re.fullmatch(r'\d+ s ago', field(text, 'Last miss'))
            print('Delay detected:', text.splitlines()[0])

    stamps = playback(obj, True, during=observe, on_block=stall)
    with dialog(obj) as hwnd:
        text = switch_page(hwnd)
        assert 'LAST RUN 48000 Hz / 256 smp' in text
        assert '| LOCAL |' in text
        compare_timing(text, stamps, 48000, 256)
        first = int(field(text, 'Blocks'))
        assert int(field(text, 'Run misses')) == first
        assert int(field(text, 'Frames')) == first * 256
        assert abs(float(field(text, 'Time missed').split()[0]) - first * 256 / 48) < .001
        assert 'Peak jitter' not in switch_page(hwnd)
        assert field(switch_page(hwnd), 'No misses for') == field(text, 'No misses for')

    # 面板关闭期间切换到另一组参数，累计时间仍按每一轮的真实设置计算。
    assert call(obj, 14, (D,), 96000) == 0
    stamps = playback(obj, False, 96000, 128, on_block=stall)
    with dialog(obj) as hwnd:
        text = switch_page(hwnd)
        second = int(field(text, 'Run misses'))
        assert second >= 16
        assert int(field(text, 'Blocks')) == first + second
        assert int(field(text, 'Frames')) == first * 256 + second * 128
        elapsed = first * 256 / 48 + second * 128 / 96
        assert abs(float(field(text, 'Time missed').split()[0]) - elapsed) < .001
        print('Two formats:', first, '+', second, 'misses,', field(text, 'Time missed'))
        compare_timing(text, stamps, 96000, 128)
    assert call(obj, 14, (D,), 48000) == 0
    print('Both callback modes: intervals, jitter, peak and lifetime totals OK')


def clock_test(obj, peer, shots):
    def exchange(n):
        request, addr = peer.recvfrom(1024)
        assert len(request) == 48 and request[0] == 0x23
        if n == 3:
            # 故意漏回一次，保留此前的估计。
            time.sleep(1)
            return
        packet = bytearray(48)
        packet[:2] = bytes((0x24, 2))
        packet[24:32] = request[40:48]
        # 加入固定偏移和缓慢频偏，检查学习、跟踪及重新跟踪。
        remote = int.from_bytes(request[40:48], 'big') + round((.015 + n * .0002) * 2**32)
        packet[32:40] = packet[40:48] = remote.to_bytes(8, 'big')
        peer.sendto(packet, addr)

    def status(expected, used):
        with dialog(obj) as hwnd:
            text = switch_page(hwnd)
            assert f'| {expected} |' in text, text
            assert field(text, 'NTP samples used') == f'{used} / {used}', text
            print(text.splitlines()[0], field(text, 'NTP samples used'), flush=True)
            if used >= 3:
                assert field(text, 'NTP fit error') != '—' and 'Drift —' not in text
            if expected == 'HOLDOVER':
                assert 'No NTP reply' in text and 'Offset —' not in text

    for n in range(3):
        exchange(n)
        time.sleep(.1)
        status('LEARNING' if n < 2 else 'LOCKED', n + 1)

    trigger = threading.Event()
    stalled = threading.Event()

    def stall(n):
        if trigger.is_set() and not stalled.is_set():
            time.sleep(.023)
            stalled.set()

    def observe(_):
        with dialog(obj) as hwnd:
            wait(lambda: '| LOCKED |' in read_text(hwnd), 15)
            trigger.set()
            assert stalled.wait(2)
            time.sleep(.1)
            assert '| DEGRADED | Recent missed blocks' in refresh(hwnd)
            wait(lambda: '| LOCKED |' in read_text(hwnd), 20)
            if shots:
                capture(hwnd, shots / 'control-panel.png')
            text = switch_page(hwnd)
            assert 'Rate trim —' not in text and 'Phase error —' not in text
            assert int(field(text, 'Blocks')) >= 4
            assert int(field(text, 'No misses for').split(':')[-1]) >= 5
            print(text, flush=True)
            if shots:
                capture(hwnd, shots / 'diagnostics.png')

    stamps = playback(obj, True, during=observe, on_block=stall)
    with dialog(obj) as hwnd:
        compare_timing(switch_page(hwnd), stamps, 48000, 256)
    exchange(3)
    status('HOLDOVER', 3)
    exchange(4)
    time.sleep(.1)
    status('LOCKED', 4)
    print('Clock acquisition, missed blocks, holdover and recovery OK', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('dll', type=Path)
    parser.add_argument('--clock', action='store_true')
    parser.add_argument('--shots', type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        os.environ['LOCALAPPDATA'] = tmp
        if args.clock:
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as peer:
                peer.bind(('127.0.0.1', 0))
                peer.settimeout(75)
                config = Path(tmp) / 'SoapLock'
                config.mkdir()
                (config / 'ntp.txt').write_text('127.0.0.1:' + str(peer.getsockname()[1]))
                smoke(args.dll, lambda obj: clock_test(obj, peer, args.shots))
        else:
            smoke(args.dll, late_test)
    print('Diagnostics test complete', flush=True)
