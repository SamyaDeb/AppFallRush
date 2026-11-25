#!/usr/bin/env python3
"""Arena W3: is the feature-off fall_rush.so the same program as the baseline build (the tree before W3, same path)?

Adding `#[cfg(feature = "arena")]` lines to lib.rs / sim.rs shifts source line numbers, and rustc embeds them in
panic locations: `core::panic::Location {file, line, col}` records in .data.rel.ro and line immediates stored into
stack Locations in .text (`stw [r10 - off], line`). So a byte compare differs although the code does not. This check
passes only if:
  - .rodata is byte-identical;
  - .data.rel.ro differs only in u32 words that sit 8 bytes after a file-name length (Location.line);
  - the .text disassembly is identical once the immediate of `stw [r10 - off], imm` is masked, and every differing
    instruction is such a store.
Usage: w3-identity.py BASELINE.so NEW.so      (exit 0 = same program)
"""
import os, re, struct, subprocess, sys, tempfile, glob

base, new = sys.argv[1], sys.argv[2]
tools = sorted(glob.glob(os.path.expanduser("~/.cache/solana/*/platform-tools/llvm/bin")))
if not tools:
    sys.exit("platform-tools llvm not found")
bin_ = tools[-1]


def section(so, name):
    with tempfile.NamedTemporaryFile(delete=False) as f:
        p = f.name
    subprocess.run([f"{bin_}/llvm-objcopy", "-O", "binary", f"--only-section={name}", so, p], check=True)
    d = open(p, "rb").read()
    os.unlink(p)
    return d


def dis(so):
    out = subprocess.run([f"{bin_}/llvm-objdump", "-d", "--no-show-raw-insn", so], check=True, capture_output=True, text=True).stdout
    return [l for l in out.splitlines() if "file format" not in l]


ok = True
if open(base, "rb").read() == open(new, "rb").read():
    print("byte-identical")
    sys.exit(0)
ra, rb = section(base, ".rodata"), section(new, ".rodata")
print(f".rodata identical: {ra == rb}")
ok &= ra == rb
da, db = section(base, ".data.rel.ro"), section(new, ".data.rel.ro")
words = sorted({i // 4 * 4 for i in range(min(len(da), len(db))) if da[i] != db[i]}) if len(da) == len(db) else None
if words is None:
    print(".data.rel.ro: size differs"); ok = False
else:
    good = all(o >= 8 and 0 < struct.unpack_from("<Q", da, o - 8)[0] < 256 and struct.unpack_from("<Q", da, o - 8)[0] == struct.unpack_from("<Q", db, o - 8)[0] for o in words)
    print(f".data.rel.ro: {len(words)} differing words, all Location.line: {good}")
    ok &= good
ta, tb = dis(base), dis(new)
pat = re.compile(r"(stw \[r10 - 0x[0-9a-f]+\]), 0x[0-9a-f]+$")
if len(ta) != len(tb):
    print(".text: instruction count differs"); ok = False
else:
    diff = [(x, y) for x, y in zip(ta, tb) if x != y]
    only_line = all(pat.search(x) and pat.search(y) and pat.sub(r"\1", x) == pat.sub(r"\1", y) for x, y in diff)
    print(f".text: {len(ta)} lines, {len(diff)} differ, all line-number stores: {only_line}")
    ok &= only_line
print("SAME PROGRAM (only panic line numbers differ)" if ok else "DIFFERENT PROGRAM")
sys.exit(0 if ok else 1)
