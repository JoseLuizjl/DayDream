"""Writer for the DDA container: a JSON index followed by deflated arrays."""

from __future__ import annotations

import json
import struct
import zlib
from pathlib import Path

import numpy as np


class Pack:
    def __init__(self, meta: dict):
        self.meta = meta
        self.arrays: dict[str, dict] = {}
        self.body = bytearray()

    def put(self, name: str, array: np.ndarray, dtype: str) -> None:
        a = np.ascontiguousarray(array, dtype=np.dtype(dtype).newbyteorder("<"))
        self.body += b"\0" * (-len(self.body) % 8)
        self.arrays[name] = {"dtype": dtype, "shape": list(a.shape), "offset": len(self.body)}
        self.body += a.tobytes()

    def put_shapes(self, name: str, shapes: list[np.ndarray]) -> None:
        """Sparse displacement fields quantized to 16 bits per component."""
        start, idx, val, scale = [0], [], [], []
        for d in shapes:
            keep = np.flatnonzero(np.abs(d).max(1) > 1.5e-6)
            peak = max(float(np.abs(d).max()), 1e-9)
            idx.append(keep)
            val.append(np.round(d[keep] / peak * 32767))
            scale.append(peak / 32767)
            start.append(start[-1] + len(keep))
        self.put(f"{name}.start", np.array(start), "u4")
        self.put(f"{name}.index", np.concatenate(idx), "u2")
        self.put(f"{name}.delta", np.concatenate(val), "i2")
        self.put(f"{name}.scale", np.array(scale), "f4")

    def write(self, path: Path) -> None:
        header = json.dumps({"meta": self.meta, "arrays": self.arrays}, separators=(",", ":")).encode()
        data = zlib.compress(bytes(self.body), 9)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"DDA1" + struct.pack("<II", len(header), len(self.body)) + header + data)
        print(f"  {path.name}: {path.stat().st_size / 1e6:.2f} MB")
