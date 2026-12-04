"""Find (and with --fix, defuse) Cortex-A53 erratum 843419 sequences: zig's linker has no option for it.
An ADRP at page offset 0xff8/0xffc whose result a load/store uses 2-3 instructions later can read a wrong
address; ADR (reach 1 MB) gives the same page address without the bug."""
import struct
import sys



def pad(addr, off, size):
    """Two filler instructions (lld's trap) after a return."""
    for s in (struct.pack('<3I', 0xd65f03c0, 0xd4200020, 0xd4200020), struct.pack('<3I', 0xd65f03c0, 0xd503201f, 0xd503201f)):
        i = b.find(s, off, off + size)
        while i >= 0:
            if i % 4 == 0:
                return addr + i + 4 - off
            i = b.find(s, i + 1, off + size)


p = sys.argv[1]
b = bytearray(open(p, 'rb').read())
shoff, = struct.unpack_from('<Q', b, 40)
n = struct.unpack_from('<H', b, 60)[0]
hits = fixed = 0
for i in range(n):
    name, typ, fl, addr, off, size = struct.unpack_from('<IIQQQQ', b, shoff + 64 * i)
    if typ != 1 or not fl & 4:
        continue
    for pg in range(addr & ~0xfff, addr + size, 4096):
        for o in (0xff8, 0xffc):
            a = pg + o
            if a < addr or a + 16 > addr + size:
                continue
            w = struct.unpack_from('<4I', b, off + a - addr)
            if w[0] & 0x9f000000 != 0x90000000:
                continue
            rd = w[0] & 31
            ls = (w[1] & 0x0a000000) == 0x08000000                      # any load/store
            use = lambda x: (x & 0x3b000000) == 0x39000000 and (x >> 5) & 31 == rd   # unsigned-offset form
            br = (w[2] & 0x1c000000) == 0x14000000
            if not (ls and (use(w[2]) or (not br and use(w[3])))):
                continue
            hits += 1
            imm = ((w[0] >> 5 & 0x7ffff) << 2 | w[0] >> 29 & 3)
            imm -= (imm & 1 << 20) << 1
            d = (a & ~0xfff) + (imm << 12) - a
            if -(1 << 20) <= d < 1 << 20:
                fixed += 1
                d &= 0x1fffff
                struct.pack_into('<I', b, off + a - addr, 0x10000000 | (d & 3) << 29 | (d >> 2) << 5 | rd)
            else:
                k = 2 if use(w[2]) else 3                     # detour: the load moves to padding between functions
                v = pad(addr, off, size)
                if v is None:
                    print(f'no padding for a detour at {a:#x}')
                    continue
                at = a + 4 * k
                put = lambda x, i: struct.pack_into('<I', b, off + x - addr, i)
                put(v, w[k])
                put(v + 4, 0x14000000 | (at + 4 - v - 4) // 4 & 0x3ffffff)
                put(at, 0x14000000 | (v - at) // 4 & 0x3ffffff)
                fixed += 1
                print(f'detour for {at:#x} at {v:#x}')
print('sequences', hits, 'fixable', fixed)
if '--fix' in sys.argv:
    open(p, 'wb').write(b)
