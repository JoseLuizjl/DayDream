"""Skin maps authored on the template surface and baked into its UV layout.

The maps hold tissue properties instead of colors, so one set serves every skin
tone: the renderer turns melanin and hemoglobin into a color.
"""

from __future__ import annotations

import numpy as np
from scipy.ndimage import distance_transform_edt, gaussian_filter
from scipy.spatial import cKDTree

from mesh import smoothstep


class Baker:
    """Interpolates vertex attributes over the texels of a UV layout."""

    def __init__(self, tris: np.ndarray, uvs: np.ndarray, size: int):
        self.size = size
        self.tri = np.full((size, size), -1, np.int32)
        self.bary = np.zeros((size, size, 3), np.float32)
        px = uvs * size - 0.5
        for i, t in enumerate(px):
            x0, y0 = np.maximum(np.floor(t.min(0)).astype(int), 0)
            x1, y1 = np.minimum(np.ceil(t.max(0)).astype(int) + 1, size)
            if x1 <= x0 or y1 <= y0:
                continue
            d = (t[1, 0] - t[0, 0]) * (t[2, 1] - t[0, 1]) - (t[2, 0] - t[0, 0]) * (t[1, 1] - t[0, 1])
            if abs(d) < 1e-12:
                continue
            gx, gy = np.meshgrid(np.arange(x0, x1), np.arange(y0, y1))
            v = ((gx - t[0, 0]) * (t[2, 1] - t[0, 1]) - (t[2, 0] - t[0, 0]) * (gy - t[0, 1])) / d
            w = ((t[1, 0] - t[0, 0]) * (gy - t[0, 1]) - (gx - t[0, 0]) * (t[1, 1] - t[0, 1])) / d
            inside = (v >= -1e-4) & (w >= -1e-4) & (v + w <= 1 + 1e-4)
            yy, xx = gy[inside], gx[inside]
            self.tri[yy, xx] = i
            self.bary[yy, xx] = np.stack([1 - v - w, v, w], -1)[inside]
        self.tris = tris
        self.valid = self.tri >= 0
        self.fill = distance_transform_edt(~self.valid, return_distances=False, return_indices=True)

    def sample(self, values: np.ndarray) -> np.ndarray:
        t = self.tris[self.tri[self.valid]]
        return np.einsum("ij,ij...->i...", self.bary[self.valid], values[t])

    def image(self, texels: np.ndarray) -> np.ndarray:
        out = np.zeros((self.size, self.size) + texels.shape[1:], np.float32)
        out[self.valid] = texels
        return out[tuple(self.fill)]


def value_noise(p: np.ndarray, scale: float, seed: int, octaves: int = 1) -> np.ndarray:
    """Smooth 3D noise in -1..1 with features of about `scale` meters."""
    total, amp, norm = np.zeros(len(p), np.float32), 1.0, 0.0
    for o in range(octaves):
        q = p / scale * 2**o + 37.0 * (o + 1)
        i = np.floor(q).astype(np.int64)
        f = (q - i).astype(np.float32)
        f = f * f * f * (f * (f * 6 - 15) + 10)
        acc = np.zeros(len(p), np.float32)
        for c in range(8):
            o3 = np.array([c & 1, c >> 1 & 1, c >> 2 & 1])
            k = i + o3
            h = (k[:, 0] * 73856093) ^ (k[:, 1] * 19349663) ^ (k[:, 2] * 83492791) ^ (seed * 2654435761)
            h = (h ^ (h >> 13)) * 1274126177 & 0x7FFFFFFF
            w = np.prod(np.where(o3, f, 1 - f), axis=1)
            acc += w * ((h % 65536) / 32767.5 - 1).astype(np.float32)
        total += amp * acc
        norm += amp
        amp *= 0.5
    return total / norm


def ambient_occlusion(p: np.ndarray, n: np.ndarray, tris: np.ndarray, targets: np.ndarray, rays: int = 160) -> np.ndarray:
    """Cosine-weighted sky visibility from orthographic depth maps."""
    k = np.arange(rays) + 0.5
    phi, cz = np.pi * (1 + 5**0.5) * k, 1 - 2 * k / rays
    dirs = np.stack([np.cos(phi) * np.sqrt(1 - cz**2), np.sin(phi) * np.sqrt(1 - cz**2), cz], 1)
    g = np.array([(a, b) for a in range(5) for b in range(5 - a)]) / 4
    bary = np.concatenate([1 - g.sum(1, keepdims=True), g], 1)
    cloud = np.einsum("sk,tkd->tsd", bary, p[tris]).reshape(-1, 3)
    eye = p[targets] + n[targets] * 0.0012
    res, lo, span = 300, p.min(0).mean(), 0.52
    center = p.mean(0)
    seen = np.zeros(len(targets))
    total = np.zeros(len(targets))
    for d in dirs:
        a = np.cross(d, [0, 1, 0] if abs(d[1]) < 0.9 else [1, 0, 0])
        a /= np.linalg.norm(a)
        b = np.cross(d, a)
        weight = np.clip(n[targets] @ d, 0, None)
        if not weight.any():
            continue

        def cell(q):
            i = np.clip(((q - center) @ a / span + 0.5) * res, 0, res - 1).astype(int)
            j = np.clip(((q - center) @ b / span + 0.5) * res, 0, res - 1).astype(int)
            return i * res + j

        depth = np.full(res * res, -1e9)
        np.maximum.at(depth, cell(cloud), cloud @ d)
        seen += weight * (depth[cell(eye)] < eye @ d + 0.0018)
        total += weight
    assert np.isfinite(lo)
    return seen / np.maximum(total, 1e-9)


def skin_maps(baker: Baker, p, n, fields: dict[str, np.ndarray], seed: int) -> dict[str, np.ndarray]:
    """Bake the three skin maps: tissue, surface and normal (all uint8 RGB)."""
    pos, nrm = baker.sample(p), baker.sample(n)
    f = {k: baker.sample(v) for k, v in fields.items()}
    x, y, z = pos.T
    ax = np.abs(x)

    def spot(cx, cy, cz, r):
        return np.exp(-0.5 * (((ax - cx) / r) ** 2 + ((y - cy) / r) ** 2 + ((z - cz) / r) ** 2))

    mottling = value_noise(pos, 0.0085, seed, 3)
    fine = value_noise(pos, 0.0021, seed + 1, 2)
    lip_edge = np.clip(f["lips"] + 0.10 * fine * (f["lips"] > 0.05) * (f["lips"] < 0.95), 0, 1)
    lips = smoothstep(0.30, 0.68, lip_edge)

    blood = (
        0.36
        + 0.20 * spot(0.043, 0.258, 0.100, 0.0150)
        + 0.10 * spot(0.052, 0.240, 0.085, 0.0170)
        + 0.22 * spot(0.0, 0.262, 0.143, 0.0095)
        + 0.18 * spot(0.0150, 0.256, 0.127, 0.0060)
        + 0.16 * f["ears"]
        + 0.12 * f["eyelids"]
        + 0.22 * spot(0.0165, 0.3005, 0.110, 0.0032)
        + 0.08 * spot(0.0, 0.197, 0.125, 0.0120)
        - 0.07 * smoothstep(0.330, 0.352, y) * smoothstep(0.03, 0.08, z)
        - 0.04 * smoothstep(0.18, 0.15, y)
        + 0.075 * mottling
        + 0.045 * fine
    )
    melanin = (
        0.50
        + 0.09 * f["eyelids"]
        + 0.06 * spot(0.024, 0.2915, 0.112, 0.0085)
        + 0.05 * spot(0.0, 0.243, 0.128, 0.0150)
        + 0.03 * smoothstep(0.325, 0.350, y) * smoothstep(0.03, 0.08, z)
        - 0.03 * smoothstep(0.19, 0.16, y) * smoothstep(-0.02, 0.05, z)
        + 0.050 * value_noise(pos, 0.021, seed + 2, 2)
        + 0.040 * mottling
        + 0.030 * fine
    )

    gloss = (
        0.40
        + 0.20 * smoothstep(0.318, 0.345, y) * smoothstep(0.085, 0.115, z)
        + 0.30 * spot(0.0, 0.270, 0.140, 0.0110)
        + 0.12 * spot(0.0, 0.196, 0.128, 0.0100)
        + 0.10 * f["eyelids"]
        - 0.10 * spot(0.055, 0.245, 0.080, 0.0200)
        + 0.07 * mottling
    )
    gloss = gloss * (1 - lips) + (0.66 + 0.10 * fine) * lips

    rng = np.random.default_rng(seed + 9)
    exposed = np.exp(-0.5 * ((y - 0.272) / 0.024) ** 2) * smoothstep(0.075, 0.108, z) + 0.12 * smoothstep(0.02, 0.08, z)
    exposed += 0.10 * smoothstep(0.13, 0.08, y)
    weight = np.clip(exposed * (1 - lips) * (1 - f["eyelids"]) * f["texel_area"], 0, None)
    centers = pos[rng.choice(len(pos), 2600, p=weight / weight.sum())]
    size = rng.lognormal(np.log(0.00050), 0.38, len(centers))
    strength = rng.uniform(0.25, 1.0, len(centers))
    d, i = cKDTree(centers).query(pos, k=3, distance_upper_bound=0.0035)
    i = np.minimum(i, len(centers) - 1)
    r = d / size[i] + 0.35 * value_noise(pos, 0.0006, seed + 3)[:, None]
    freckles = (strength[i] * smoothstep(1.35, 0.45, np.where(np.isfinite(r), r, 9))).max(1)

    # Relief below the resolution of the mesh, in meters.
    lip_lines = -np.abs(value_noise(np.stack([x * 1.0, y * 0.16, z * 0.16], 1), 0.00115, seed + 4, 2)) ** 0.6
    forehead = smoothstep(0.330, 0.340, y) * smoothstep(0.360, 0.350, y) * smoothstep(0.09, 0.11, z)
    lines = -np.exp(-(((y + 0.0016 * value_noise(pos, 0.03, seed + 5) - 0.334) % 0.0085 - 0.00425) / 0.0006) ** 2)
    height = (
        0.00016 * lips * lip_lines
        + 0.000045 * forehead * lines
        + 0.000060 * (1 - lips) * value_noise(pos, 0.0032, seed + 6, 2)
        + 0.000030 * f["eyelids"] * value_noise(pos * [0.4, 1.8, 1.0], 0.0014, seed + 7, 2)
    )
    h = gaussian_filter(baker.image(height), 0.7)
    world = baker.image(pos)
    du = np.linalg.norm(np.roll(world, -1, 1) - np.roll(world, 1, 1), axis=2)
    dv = np.linalg.norm(np.roll(world, -1, 0) - np.roll(world, 1, 0), axis=2)
    floor = np.percentile(du[baker.valid], 5) * 0.5
    sx = -(np.roll(h, -1, 1) - np.roll(h, 1, 1)) / np.maximum(du, floor)
    sy = -(np.roll(h, -1, 0) - np.roll(h, 1, 0)) / np.maximum(dv, floor)
    edge = gaussian_filter(baker.valid.astype(np.float32), 1.5) > 0.98
    normal = np.stack([np.clip(sx, -0.7, 0.7) * edge, np.clip(sy, -0.7, 0.7) * edge, np.ones_like(sx)], -1)
    normal /= np.linalg.norm(normal, axis=-1, keepdims=True)

    assert nrm.shape == pos.shape
    tissue = baker.image(np.stack([blood, melanin, lips], 1))
    surface = baker.image(np.stack([gloss, f["ao"], freckles], 1))
    u8 = lambda a: (np.clip(a, 0, 1) * 255 + 0.5).astype(np.uint8)
    return {"tissue": u8(tissue), "surface": u8(surface), "normal": u8(normal * 0.5 + 0.5)}


def pore_tile(size: int = 512, cells: int = 26) -> np.ndarray:
    """Seamless skin micro relief: RG slope, B cavity."""
    rng = np.random.default_rng(5)
    gy, gx = np.meshgrid(np.arange(cells), np.arange(cells), indexing="ij")
    pts = (np.stack([gx, gy], -1) + rng.uniform(0.08, 0.92, (cells, cells, 2))).reshape(-1, 2) / cells
    tiled = np.concatenate([pts + [i, j] for i in (-1, 0, 1) for j in (-1, 0, 1)])
    depth = np.tile(rng.uniform(0.35, 1.0, len(pts)), 9)
    ys, xs = np.meshgrid((np.arange(size) + 0.5) / size, (np.arange(size) + 0.5) / size, indexing="ij")
    q = np.stack([xs.ravel(), ys.ravel()], 1)
    d, i = cKDTree(tiled).query(q, k=3)
    d = d * cells
    pore = depth[i[:, 0]] * np.exp(-((d[:, 0] / 0.20) ** 2))
    # Furrows join neighbouring pores, as in real skin.
    furrow = np.exp(-(((d[:, 1] - d[:, 0]) / 0.16) ** 2)) * 0.42
    h = -(pore + furrow).reshape(size, size)
    fine = rng.normal(size=(size, size))
    h += 0.16 * _wrap_blur(fine, 1.3) / 0.22 * 0.5
    h = _wrap_blur(h, 1.0)
    sx = (np.roll(h, 1, 1) - np.roll(h, -1, 1)) * size / cells * 0.12
    sy = (np.roll(h, 1, 0) - np.roll(h, -1, 0)) * size / cells * 0.12
    cavity = np.clip(1 + h * 0.75, 0, 1)
    out = np.stack([np.clip(sx * 0.5 + 0.5, 0, 1), np.clip(sy * 0.5 + 0.5, 0, 1), cavity], -1)
    return (out * 255 + 0.5).astype(np.uint8)


def _wrap_blur(a: np.ndarray, sigma: float) -> np.ndarray:
    return gaussian_filter(a, sigma, mode="wrap")


def iris_map(width: int = 1024, height: int = 256) -> np.ndarray:
    """Polar iris detail. Rows run from the pupil to the limbus.

    R is stromal fiber brightness, G the collarette and crypt relief, B sclera
    vessels (rows from the limbus outwards).
    """
    rng = np.random.default_rng(11)
    r = np.linspace(0, 1, height)[:, None]
    a = np.arange(width) / width

    def ring_noise(freq: int, seed: int) -> np.ndarray:
        g = np.random.default_rng(seed).normal(size=freq)
        t = a * freq
        i = np.floor(t).astype(int)
        f = t - i
        f = f * f * (3 - 2 * f)
        return g[i % freq] * (1 - f) + g[(i + 1) % freq] * f

    fibers = np.zeros((height, width))
    for k, (freq, amp) in enumerate(((42, 0.5), (96, 0.8), (190, 0.9), (330, 0.6))):
        inner, outer = ring_noise(freq, 100 + k), ring_noise(freq, 200 + k)
        t = smoothstep(0.18, 0.62, r + 0.05 * ring_noise(18, 300 + k))
        fibers += amp * (inner * (1 - t) + outer * t)
    fibers = fibers / 1.45
    col = 0.30 + 0.035 * ring_noise(23, 400) + 0.02 * ring_noise(61, 401)
    collarette = np.exp(-(((r - col) / 0.055) ** 2))
    crypts = np.zeros((height, width))
    for _ in range(34):
        ca, cr = rng.uniform(0, 1), rng.uniform(0.34, 0.72)
        da = np.abs((a - ca + 0.5) % 1 - 0.5) * 2 * np.pi * (0.3 + cr * 0.7)
        crypts = np.maximum(crypts, rng.uniform(0.3, 1) * np.exp(-((da / 0.055) ** 2 + ((r - cr) / rng.uniform(0.05, 0.11)) ** 2) ** 1.5))
    bright = 0.50 + 0.17 * fibers + 0.20 * collarette - 0.30 * crypts
    relief = 0.5 + 0.12 * fibers + 0.25 * collarette - 0.45 * crypts

    vessels = np.zeros((height, width))
    for _ in range(46):
        pos, row = rng.uniform(0, width), height - 1.0
        thick, end = rng.uniform(0.7, 1.8), rng.uniform(0.12, 0.62) * height
        drift = 0.0
        while row > end:
            fade = smoothstep(end, end + 0.35 * height, np.array(row))
            lo = int(np.floor(pos - 5))
            xs = np.arange(lo, lo + 11)
            line = np.exp(-(((xs - pos) / thick) ** 2)) * fade
            iy = int(row)
            vessels[iy, xs % width] = np.maximum(vessels[iy, xs % width], line * rng.uniform(0.75, 1.0))
            drift = 0.92 * drift + rng.normal(0, 0.42)
            pos += drift
            row -= 1
            if rng.random() < 0.004:
                thick *= 0.7
    out = np.stack([bright, relief, vessels], -1)
    return (np.clip(out, 0, 1) * 255 + 0.5).astype(np.uint8)
