#!/usr/bin/env python3
"""ghost-track-ref.py (A11 M4): reference writer of the phone's ghost track v1 (Mobile/Duel/GhostTrack.cs), from a
recorded frames.md v1 stream (JSONL[.gz], {"at":ms,"m":msg} lines). Independent of the C# (EditMode compares hashes).

Format v1, little-endian:
  "FRGT" | u8 version=1 | u8 slot | u16 0 | u32 first_tick | u32 count | 32 B source (the match pubkey, base58-decoded,
  or zeros) | count × [i32 x_mm, i32 y_mm, i32 z_mm, u8 yaw256, u8 motor, u8 state, u8 held]
Every tick from the slot's first frame to its last; a tick without a frame for the slot repeats the previous sample
with held = 1. id = hex(sha256(track)[:16]).
  python3 tools/mobile-relay/ghost-track-ref.py <rec.jsonl.gz> <slot>
"""
import gzip, hashlib, json, struct, sys

A = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz'

def b58(s):
    n = 0
    for c in s:
        n = n * 58 + A.index(c)
    b = n.to_bytes((n.bit_length() + 7) // 8, 'big') if n else b''
    return b'\0' * (len(s) - len(s.lstrip('1'))) + b

def build(lines, slot):
    match, frames = None, {}
    for l in lines:
        m = json.loads(l)['m']
        if m['t'] == 'snapshot' and m.get('match'):
            match = m['match']
        if m['t'] == 'frame':
            for r in m['p']:
                if r[0] == slot:
                    frames[m['tick']] = r
    ticks = sorted(frames)
    src = b58(match) if match else b''
    src = src.rjust(32, b'\0')[-32:] if len(src) == 32 else b'\0' * 32
    out = bytearray(b'FRGT' + struct.pack('<BBHII', 1, slot, 0, ticks[0], ticks[-1] - ticks[0] + 1) + src)
    last = None
    for t in range(ticks[0], ticks[-1] + 1):
        r, held = (frames[t], 0) if t in frames else (last, 1)
        last = r
        out += struct.pack('<iiiBBBB', r[1], r[2], r[3], r[4] & 255, r[5] & 255, r[6] & 255, held)
    return bytes(out)

if __name__ == '__main__':
    src, slot = sys.argv[1], int(sys.argv[2])
    lines = (gzip.open(src, 'rt') if src.endswith('.gz') else open(src)).read().strip().split('\n')
    t = build(lines, slot)
    h = hashlib.sha256(t).hexdigest()
    print(json.dumps({'slot': slot, 'bytes': len(t), 'first_tick': struct.unpack_from('<I', t, 8)[0], 'count': struct.unpack_from('<I', t, 12)[0], 'sha256': h, 'id': h[:32]}))
