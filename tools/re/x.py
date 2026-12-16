"""Disassembly helper for Darkest Hour.exe (pip install pefile capstone).

Reads the user's own installed copy; nothing from the game is stored in this repository.

  python3 x.py str TEXT...          VAs of a string
  python3 x.py dis VA [N]           N instructions from VA
  python3 x.py range START END      instructions in [START, END)
  python3 x.py refs VA              code locations holding the 4-byte value VA
  python3 x.py calls VA             call sites of VA (direct E8 calls)
  python3 x.py func VA              likely start of the function containing VA
  python3 x.py f32|f64|u32|i32 VA   a value in the image
"""
import os, pefile, struct, re, sys
from capstone import Cs, CS_ARCH_X86, CS_MODE_32

# The game install: $DH_GAME_DIR, else game_data/extracted next to this repository.
GAME = os.environ.get('DH_GAME_DIR') or os.path.join(
    os.path.dirname(os.path.abspath(__file__)), '..', '..', 'game_data', 'extracted')
EXE = os.path.join(GAME, 'Darkest Hour.exe')
pe = pefile.PE(EXE, fast_load=True)
IB = pe.OPTIONAL_HEADER.ImageBase
data = open(EXE, 'rb').read()
md = Cs(CS_ARCH_X86, CS_MODE_32)
secs = [(s.Name.rstrip(b'\0').decode(), IB + s.VirtualAddress, s.Misc_VirtualSize,
         s.PointerToRawData, s.SizeOfRawData) for s in pe.sections]
text = [s for s in secs if s[0] == '.text'][0]
TVA, TSZ, TRAW = text[1], text[2], text[3]
tbytes = data[TRAW:TRAW + TSZ]

def va2off(v):
    for n, va, vs, ro, rs in secs:
        if va <= v < va + rs:
            return ro + v - va

def off2va(o):
    for n, va, vs, ro, rs in secs:
        if ro <= o < ro + rs:
            return va + o - ro

def cstr(va, n=200):
    o = va2off(va)
    if o is None:
        return None
    e = data.find(b'\0', o)
    return data[o:min(e, o + n)].decode('latin1')

def u32(va): o = va2off(va); return struct.unpack('<I', data[o:o + 4])[0]
def i32(va): o = va2off(va); return struct.unpack('<i', data[o:o + 4])[0]
def f32(va): o = va2off(va); return struct.unpack('<f', data[o:o + 4])[0]
def f64(va): o = va2off(va); return struct.unpack('<d', data[o:o + 8])[0]

def refs(va):
    pat = struct.pack('<I', va)
    return [TVA + m.start() for m in re.finditer(re.escape(pat), tbytes)]

def findstr(s):
    if isinstance(s, str):
        s = s.encode()
    return [v for v in (off2va(m.start()) for m in re.finditer(re.escape(s), data)) if v is not None]

def annot(op):
    out = []
    for m in re.finditer(r'0x([0-9a-f]{6,8})', op):
        v = int(m.group(1), 16)
        o = va2off(v)
        if o is None:
            continue
        s = cstr(v, 60)
        if s and len(s) >= 3 and all(32 <= ord(c) < 127 for c in s):
            out.append('"%s"' % s)
    return ('  ; ' + ' '.join(out)) if out else ''

def dis(start, count=200, end=None):
    o = start - TVA
    res = []
    for ins in md.disasm(tbytes[o:o + (end - start if end else count * 15)], start):
        res.append(ins)
        if end is None and len(res) >= count:
            break
        if end is not None and ins.address >= end:
            break
    return res

def pr(start, count=200, end=None):
    for ins in dis(start, count, end):
        print('%08x  %-7s %s%s' % (ins.address, ins.mnemonic, ins.op_str, annot(ins.op_str)))

def calls_to(target):
    out = []
    for m in re.finditer(b'\xe8', tbytes):
        o = m.start()
        if o + 5 > len(tbytes):
            continue
        rel = struct.unpack('<i', tbytes[o + 1:o + 5])[0]
        if TVA + o + 5 + rel == target:
            out.append(TVA + o)
    return out

def funcstart(va, maxback=0x6000):
    # Walk back to the nearest 0xCC/0xC3-padded boundary followed by a usual prologue.
    o = va - TVA
    for back in range(0, maxback):
        p = o - back
        if p <= 0:
            break
        if tbytes[p - 1] in (0xCC, 0xC3, 0x90) and tbytes[p] in (0x55, 0x53, 0x56, 0x57, 0x83, 0x81, 0x8B, 0x6A, 0x64, 0xA1, 0x51):
            return TVA + p
    return None

if __name__ == '__main__':
    cmd = sys.argv[1]
    a = sys.argv[2:]
    if cmd == 'str':
        for s in a:
            print(s, [hex(v) for v in findstr(s)])
    elif cmd == 'dis':
        pr(int(a[0], 16), int(a[1]) if len(a) > 1 else 60)
    elif cmd == 'range':
        pr(int(a[0], 16), end=int(a[1], 16))
    elif cmd == 'refs':
        print([hex(v) for v in refs(int(a[0], 16))])
    elif cmd == 'calls':
        print([hex(v) for v in calls_to(int(a[0], 16))])
    elif cmd == 'func':
        print(hex(funcstart(int(a[0], 16)) or 0))
    elif cmd in ('f32', 'f64', 'u32', 'i32'):
        print({'f32': f32, 'f64': f64, 'u32': u32, 'i32': i32}[cmd](int(a[0], 16)))
