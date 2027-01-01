"""Minimal Windows x64 ASIO host. Uses the actual DLL without registration."""
import argparse
import ctypes as c
import os
from pathlib import Path
import tempfile
import threading
import uuid

P, I, U, D = c.c_void_p, c.c_int32, c.c_uint32, c.c_double
F = c.WINFUNCTYPE
GUID = c.c_ubyte * 16
CLSID = GUID.from_buffer_copy(uuid.UUID("7baa6b5d-f973-4673-b354-943fbf18d3d1").bytes_le)
FACTORY = GUID.from_buffer_copy(uuid.UUID("00000001-0000-0000-c000-000000000046").bytes_le)
REF = c.byref


class Info(c.Structure):
    _pack_ = 4
    _fields_ = [('input', I), ('channel', I), ('planes', c.POINTER(c.c_float) * 2)]


class Channel(c.Structure):
    _fields_ = [('index', I), ('input', I), ('active', I), ('group', I),
                ('format', I), ('name', c.c_char * 32)]


class Source(c.Structure):
    _fields_ = [('index', I), ('channel', I), ('group', I),
                ('current', I), ('name', c.c_char * 32)]


class Pair(c.Structure):
    _fields_ = [('hi', U), ('lo', U)]

    def value(self):
        return self.hi << 32 | self.lo


class Time(c.Structure):
    _pack_ = 4
    _fields_ = [('reserved', I * 4), ('speed', D), ('stamp', Pair),
                ('pos', Pair), ('rate', D), ('flags', U), ('tail', c.c_byte * 96)]


Switch = F(None, I, I)
Message = F(I, I, I, P, P)
Timed = F(P, c.POINTER(Time), I, I)


class Callbacks(c.Structure):
    _fields_ = [('switch', Switch), ('changed', P), ('message', Message), ('timed', Timed)]


def call(obj, slot, args=(), *values, result=I):
    vtable = c.cast(obj, c.POINTER(c.POINTER(P)))[0]
    return F(result, P, *args)(vtable[slot])(obj, *values)


def playback(obj, timed):
    blocks, failures = [], []
    done = threading.Event()
    b = (Info * 4)(Info(1, 0), Info(1, 1), Info(0, 0), Info(0, 1))

    def process(half, direct, t=None):
        try:
            n = len(blocks)
            assert half == n % 2 and direct == 1
            pos, stamp = Pair(), Pair()
            assert call(obj, 17, (P, P), REF(pos), REF(stamp)) == 0
            assert pos.value() == n * 256
            assert stamp.value() > (blocks[-1] if blocks else 0)
            assert timed == (t is not None)
            if t is not None:
                assert t.rate == 48000 and t.flags & 7 == 7
                assert t.pos.value() == pos.value() and t.stamp.value() == stamp.value()
            for ch in (0, 1):
                assert b[ch].planes[half][127] == (0 if not n else (ch+1)*n/128)
                b[ch+2].planes[half][127] = (ch+1)*(n+1)/128
            blocks.append(stamp.value())
            if len(blocks) >= 30:
                done.set()
        except BaseException as exc:
            failures.append(exc)
            done.set()

    @Timed
    def on_time(t, half, direct):
        process(half, direct, t.contents)
        return None

    cb = Callbacks(Switch(process), None, Message(lambda k, *_: int(timed and k == 7)), on_time)
    assert call(obj, 19, (P, I, I, P), b, 4, 77, REF(cb)) < 0
    assert call(obj, 19, (P, I, I, P), b, 4, 256, REF(cb)) == 0
    lat_in, lat_out = I(), I()
    assert call(obj, 10, (P, P), REF(lat_in), REF(lat_out)) == 0
    assert lat_in.value + lat_out.value == 256
    assert call(obj, 7) == 0
    try:
        assert done.wait(5), "ASIO callback timeout"
    finally:
        assert call(obj, 8) == 0
        assert call(obj, 20) == 0
    if failures:
        raise failures[0]
    print("ASIOTime" if timed else "bufferSwitch", len(blocks), "blocks OK")


def smoke(path, panel):
    if not __debug__:
        raise RuntimeError('Run tests with Python assertions enabled')
    assert c.sizeof(P) == 8 and c.sizeof(Info) == 24 and c.sizeof(Time) == 148
    lib = c.WinDLL(str(path.resolve()))
    factory, obj = P(), P()
    assert lib.DllCanUnloadNow() == 0
    assert lib.DllGetClassObject(REF(CLSID), REF(FACTORY), REF(factory)) == 0
    assert call(factory, 3, (P, P, P), None, REF(CLSID), REF(obj)) == 0
    assert call(factory, 2) == 0
    try:
        assert lib.DllCanUnloadNow() == 1
        assert call(obj, 3, (P,), None) == 1
        name = c.create_string_buffer(32)
        call(obj, 4, (P,), name, result=None)
        assert name.value == b"Soap Lock ASIO"
        # ASIO 版本按主、次、修订号各一字节排列。
        version = call(obj, 5)
        assert version == 0x000101, hex(version)
        print("ASIO version 0.1.1 OK")
        ins, outs, rate = I(), I(), D()
        assert call(obj, 9, (P, P), REF(ins), REF(outs)) == 0
        assert (ins.value, outs.value) == (2, 2)
        assert call(obj, 13, (P,), REF(rate)) == 0 and rate.value == 48000
        assert call(obj, 12, (D,), 44100.0) < 0
        bounds = [I() for _ in range(4)]
        assert call(obj, 11, (P, P, P, P), *(REF(x) for x in bounds)) == 0
        assert [x.value for x in bounds] == [64, 2048, 256, -1]
        source, count = Source(), I(1)
        assert call(obj, 15, (P, P), REF(source), REF(count)) == 0
        assert source.current == 1 and count.value == 1 and source.index == 0
        assert call(obj, 16, (I,), 0) == 0
        for direction in range(2):
            for ch in range(2):
                item = Channel(ch, direction)
                assert call(obj, 18, (P,), REF(item)) == 0
                assert item.format == 19 and item.name and not item.active
        assert call(obj, 7) < 0
        if callable(panel):
            panel(obj)
        elif panel:
            assert call(obj, 21) == 0
        playback(obj, False)
        playback(obj, True)
    finally:
        assert call(obj, 2) == 0
        assert lib.DllCanUnloadNow() == 0


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('dll', type=Path)
    parser.add_argument('--panel', action='store_true', help='open real panel and use real user settings')
    args = parser.parse_args()
    if args.panel:
        smoke(args.dll, True)
    else:
        with tempfile.TemporaryDirectory() as tmp:
            os.environ['LOCALAPPDATA'] = tmp
            smoke(args.dll, False)
