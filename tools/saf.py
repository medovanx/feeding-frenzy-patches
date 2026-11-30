"""Read and write Feeding Frenzy's FFArchive.saf.

Layout (little-endian):
    header   "FFAS" | u32 version (1) | u32 offset of the table of contents
    data     every file's bytes, back to back, starting at offset 12
    toc      u32 version | 16-byte toc hash | u32 count | count entries
    entry    u32 offset | u32 size | 16-byte file hash | u16 name length (with NUL) | name | NUL

Both hashes are MD5 with a non-standard starting state derived from the seed
0x53414646 ("FFAS"), see ArchiveLoader in FeedingFrenzy.exe (0x45d130, 0x45e2e0).
The file hash covers the file's bytes; the toc hash covers everything in the toc
after the hash itself. The game refuses to start when either one is wrong.
"""

from __future__ import annotations

import math
import struct
from dataclasses import dataclass

MAGIC = b"FFAS"
SEED = 0x53414646

_K = [int(abs(math.sin(i + 1)) * 2**32) & 0xFFFFFFFF for i in range(64)]
_R = [7, 12, 17, 22] * 4 + [5, 9, 14, 20] * 4 + [4, 11, 16, 23] * 4 + [6, 10, 15, 21] * 4
_M32 = 0xFFFFFFFF


def _iv(seed: int) -> tuple[int, int, int, int]:
    return (
        (seed * 0x0B + 0x67452301) & _M32,
        (seed * 0x47 - 0x10325477) & _M32,
        (seed * 0x25 - 0x67452302) & _M32,
        (seed * 0x61 + 0x10325476) & _M32,
    )


def ff_hash(data: bytes, seed: int = SEED) -> bytes:
    """MD5 of data, started from the game's seeded state instead of the standard one."""
    a0, b0, c0, d0 = _iv(seed)
    bits = len(data) * 8
    msg = data + b"\x80" + b"\0" * ((55 - len(data)) % 64) + struct.pack("<Q", bits)
    for chunk in range(0, len(msg), 64):
        m = struct.unpack("<16I", msg[chunk : chunk + 64])
        a, b, c, d = a0, b0, c0, d0
        for i in range(64):
            if i < 16:
                f, g = (b & c) | (~b & d), i
            elif i < 32:
                f, g = (d & b) | (~d & c), (5 * i + 1) % 16
            elif i < 48:
                f, g = b ^ c ^ d, (3 * i + 5) % 16
            else:
                f, g = c ^ (b | ~d), (7 * i) % 16
            f = (f + a + _K[i] + m[g]) & _M32
            a, d, c = d, c, b
            b = (b + ((f << _R[i]) | (f >> (32 - _R[i])))) & _M32
        a0, b0, c0, d0 = (a0 + a) & _M32, (b0 + b) & _M32, (c0 + c) & _M32, (d0 + d) & _M32
    return struct.pack("<4I", a0, b0, c0, d0)


@dataclass
class Entry:
    name: str
    data: bytes


class Archive:
    def __init__(self, entries: list[Entry], version: int = 1):
        self.entries = entries
        self.version = version

    @classmethod
    def load(cls, path: str) -> "Archive":
        with open(path, "rb") as f:
            raw = f.read()
        if raw[:4] != MAGIC:
            raise ValueError(f"{path} is not a Feeding Frenzy archive")
        toc = struct.unpack_from("<I", raw, 8)[0]
        version = struct.unpack_from("<I", raw, toc)[0]
        stored_toc_hash = raw[toc + 4 : toc + 20]
        if ff_hash(raw[toc + 20 :]) != stored_toc_hash:
            raise ValueError(f"{path}: table of contents hash does not match")
        count = struct.unpack_from("<I", raw, toc + 20)[0]
        pos = toc + 24
        entries = []
        for _ in range(count):
            off, size = struct.unpack_from("<II", raw, pos)
            name_len = struct.unpack_from("<H", raw, pos + 24)[0]
            name = raw[pos + 26 : pos + 25 + name_len].decode("latin-1")
            pos += 26 + name_len
            entries.append(Entry(name, raw[off : off + size]))
        return cls(entries, version)

    def get(self, name: str) -> bytes:
        return self._find(name).data

    def put(self, name: str, data: bytes) -> None:
        """Replace a file, or add it at the end when the archive has no such name."""
        try:
            self._find(name).data = data
        except KeyError:
            self.entries.append(Entry(name.lower().replace("\\", "/"), data))

    def has(self, name: str) -> bool:
        try:
            self._find(name)
            return True
        except KeyError:
            return False

    def _find(self, name: str) -> Entry:
        key = name.lower().replace("\\", "/")
        for e in self.entries:
            if e.name.lower() == key:
                return e
        raise KeyError(name)

    def save(self, path: str) -> None:
        out = bytearray(MAGIC + struct.pack("<II", 1, 0))
        rows = []
        for e in self.entries:
            rows.append((len(out), len(e.data), ff_hash(e.data), e.name))
            out += e.data
        struct.pack_into("<I", out, 8, len(out))
        toc = bytearray(struct.pack("<I", len(rows)))
        for off, size, digest, name in rows:
            raw_name = name.encode("latin-1") + b"\0"
            toc += struct.pack("<II", off, size) + digest + struct.pack("<H", len(raw_name)) + raw_name
        out += struct.pack("<I", self.version) + ff_hash(bytes(toc)) + toc
        with open(path, "wb") as f:
            f.write(out)
