"""Hairstyle presets grown strand by strand over the template head.

Each strand is a short polyline. The viewport draws it as a camera-facing
ribbon, so a style costs a few hundred kilobytes and one instanced draw call.
"""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np
from scipy.spatial import cKDTree

from mesh import smoothstep, vertex_normals

HAIRLINE = np.array(
    [
        (0, 0.3625), (20, 0.3640), (38, 0.3600), (52, 0.3470), (62, 0.3290), (70, 0.3080), (80, 0.2860),
        (92, 0.3000), (105, 0.3060), (118, 0.2920), (130, 0.2620), (145, 0.2380), (165, 0.2280), (180, 0.2300),
    ]
)  # fmt: skip
CROWN = np.array([0.0, 0.402, -0.020])
CENTER = np.array([0.0, 0.315, 0.010])


@dataclass
class Hairstyle:
    id: str
    label: str
    points: np.ndarray  # (S, P, 3)
    occlusion: np.ndarray  # (S, P) 0 open .. 1 buried
    width: np.ndarray  # (S,) half width in meters
    controls: np.ndarray  # (S, 2, 4) control indices at root and tip
    weights: np.ndarray  # (S, 2, 4)


def scalp_density(p: np.ndarray, ears: np.ndarray) -> np.ndarray:
    phi = np.degrees(np.arctan2(np.abs(p[:, 0]), p[:, 2] - 0.015))
    line = np.interp(phi, HAIRLINE[:, 0], HAIRLINE[:, 1])
    return smoothstep(-0.003, 0.005, p[:, 1] - line) * (1 - ears)


class Head:
    """Scalp roots plus fast signed distance to the skin."""

    def __init__(self, p, tris, ears):
        self.p, self.tris = p, tris
        n = vertex_normals(p, tris)
        g = np.array([(a, b) for a in range(4) for b in range(4 - a)]) / 3
        w = np.concatenate([1 - g.sum(1, keepdims=True), g], 1)
        self.cloud = np.einsum("sk,tkd->tsd", w, p[tris]).reshape(-1, 3)
        self.cloud_n = np.einsum("sk,tkd->tsd", w, n[tris]).reshape(-1, 3)
        _, first = np.unique(np.round(self.cloud, 6), axis=0, return_index=True)
        self.cloud, self.cloud_n = self.cloud[first], _unit(self.cloud_n[first])
        self.tree = cKDTree(self.cloud)
        self.density = scalp_density(p, ears)
        used = np.unique(tris)
        self.controls = _farthest(p[used], 160)
        self.control_vertices = used[self.controls]

    def roots(self, count: int, rng, jitter: float = 0.0) -> tuple[np.ndarray, np.ndarray]:
        a, b, c = (self.p[self.tris[:, k]] for k in range(3))
        weight = np.linalg.norm(np.cross(b - a, c - a), axis=1) * self.density[self.tris].mean(1)
        t = rng.choice(len(self.tris), count * 3, p=weight / weight.sum())
        u, v = rng.random((2, count * 3))
        flip = u + v > 1
        u[flip], v[flip] = 1 - u[flip], 1 - v[flip]
        q = a[t] * (1 - u - v)[:, None] + b[t] * u[:, None] + c[t] * v[:, None]
        # Thin the closest pairs for an even spread.
        d = cKDTree(q).query(q, k=2)[0][:, 1]
        q = q[np.sort(np.argsort(-d)[:count])]
        hit, n, _ = self.near(q)
        return hit, n

    def near(self, q):
        _, i = self.tree.query(q)
        n = self.cloud_n[i]
        return self.cloud[i], n, ((q - self.cloud[i]) * n).sum(1)


def _farthest(p: np.ndarray, count: int) -> np.ndarray:
    chosen = [int(np.argmax(p[:, 1]))]
    d = np.linalg.norm(p - p[chosen[0]], axis=1)
    for _ in range(count - 1):
        chosen.append(int(np.argmax(d)))
        d = np.minimum(d, np.linalg.norm(p - p[chosen[-1]], axis=1))
    return np.array(chosen)


def _unit(v):
    return v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-9)


def grow(head: Head, q, n, flow, layer, length, stop=None, step=0.004, start=0.55, stiffness=0.72):
    """Integrate strands along `flow`, sliding over the skin at height `layer`."""
    path = [q.copy()]
    d = _unit(n * start + flow(q, 0.0, n))
    alive = np.ones(len(q), bool)
    arc = np.zeros(len(q))
    layer = np.broadcast_to(layer, len(q))
    _, m, sd = head.near(q)
    for i in range(int(np.ceil(length.max() / step))):
        t = flow(q, i * step, m)
        into = (t * m).sum(1)
        slide = (into < 0) & (sd < layer + 0.005)
        t[slide] -= (m * into[:, None])[slide]
        d = _unit(d * stiffness + _unit(t) * (1 - stiffness))
        alive &= arc < length
        if stop is not None:
            alive &= ~stop(q)
        if not alive.any():
            break
        nxt = q[alive] + d[alive] * step
        _, m[alive], sd[alive] = head.near(nxt)
        want = layer[alive] * smoothstep(0, 0.022, (i + 1) * step) + 0.0006
        push = np.clip(want - sd[alive], 0, 0.004)
        q = q.copy()
        q[alive] = nxt + m[alive] * push[:, None]
        sd[alive] += push
        arc += step * alive
        path.append(q)
    return np.stack(path, 1)


def resample(path: np.ndarray, points: int) -> np.ndarray:
    seg = np.linalg.norm(np.diff(path, axis=1), axis=2)
    s = np.concatenate([np.zeros((len(path), 1)), np.cumsum(seg, 1)], 1)
    out = np.zeros((len(path), points, 3))
    for i in range(len(path)):
        u = np.linspace(0, s[i, -1], points)
        for k in range(3):
            out[i, :, k] = np.interp(u, s[i], path[i, :, k])
    return out


def clump(pts, rng, per: int, strength: float, power: float = 1.4):
    s = np.linspace(0, 1, pts.shape[1])[None, :, None]
    lead = rng.choice(len(pts), max(len(pts) // per, 1), replace=False)
    owner = lead[cKDTree(pts[lead, 0]).query(pts[:, 0])[1]]
    guide = pts[owner] + (pts[:, :1] - pts[owner, :1]) * (1 - 0.75 * s)
    amount = strength * s**power * rng.uniform(0.5, 1.0, (len(pts), 1, 1))
    return pts + (guide - pts) * amount


def frizz(pts, rng, amplitude: float):
    p = pts.shape[1]
    s = np.linspace(0, 1, p)[None, :, None]
    knots = rng.normal(0, 1, (len(pts), 5, 3))
    x = np.linspace(0, 4, p)
    i = np.minimum(x.astype(int), 3)
    f = (x - i)[None, :, None]
    f = f * f * (3 - 2 * f)
    return pts + (knots[:, i] * (1 - f) + knots[:, i + 1] * f) * amplitude * s


def occlusion(pts: np.ndarray, scale: float) -> np.ndarray:
    cell = 0.004
    lo = pts.reshape(-1, 3).min(0) - 0.06
    dims = np.ceil((pts.reshape(-1, 3).max(0) + 0.06 - lo) / cell).astype(int)
    grid = np.zeros(dims.prod())
    key = lambda q: np.ravel_multi_index(((q - lo) / cell).astype(int).T, dims)
    flat = pts.reshape(-1, 3)
    np.add.at(grid, key(flat), 1)
    out = _unit(flat - CENTER + [0, 0.02, 0])
    acc = sum(grid[key(flat + out * cell * k)] for k in (1.5, 2.5, 3.5, 5, 7))
    return (1 - np.exp(-acc * scale)).reshape(pts.shape[:2])


def finish(head: Head, id: str, label: str, pts, width, rng, ao: float) -> Hairstyle:
    order = rng.permutation(len(pts))
    pts, width = pts[order], np.broadcast_to(width, len(pts))[order]
    tree = cKDTree(head.p[head.control_vertices])
    idx, w = np.zeros((len(pts), 2, 4), int), np.zeros((len(pts), 2, 4))
    for k, q in enumerate((pts[:, 0], pts[:, -1])):
        d, i = tree.query(q, k=4)
        v = 1 / (d + 0.004) ** 2
        idx[:, k], w[:, k] = i, v / v.sum(1, keepdims=True)
    print(f"  {id}: {len(pts)} strands x {pts.shape[1]} points")
    return Hairstyle(id, label, pts, occlusion(pts, ao), width, idx, w)


def _parted(part_x: float, back: float, fall: float = 1.0):
    """Hair leaves the part sideways and then falls."""

    def flow(q, s, n):
        top = smoothstep(0.350, 0.392, q[:, 1])
        away = np.where(q[:, 0] > part_x, 1.0, -1.0)
        side = np.stack([away, -0.15 * np.ones(len(q)), -back * np.ones(len(q))], 1)
        down = np.array([0, -fall, -0.10])
        return side * top[:, None] + down * (1 - top)[:, None]

    return flow


def buzz(head: Head) -> Hairstyle:
    """Buzz cut."""
    rng = np.random.default_rng(31)
    q, n = head.roots(15000, rng)
    comb = lambda q, s, n: n * 0.55 + np.array([0, -0.55, 0.0]) + np.stack([np.zeros(len(q)), np.zeros(len(q)), 0.5 * smoothstep(0.33, 0.39, q[:, 1])], 1)
    path = grow(head, q, n, comb, np.full(len(q), 0.0015), rng.uniform(0.0035, 0.0058, len(q)), step=0.0012, start=0.9)
    return finish(head, "buzz", "Buzz cut", resample(path, 4), 0.000085, rng, 0.02)


def crop(head: Head) -> Hairstyle:
    """Textured crop, longer on top and brushed forward."""
    rng = np.random.default_rng(32)
    q, n = head.roots(11500, rng)
    top = smoothstep(0.338, 0.372, q[:, 1])
    swirl = rng.normal(0, 0.35, len(q))

    def brushed(q, s, n, top=top, swirl=swirl):
        fwd = np.stack([0.35 + swirl, np.full(len(q), 0.10), np.ones(len(q)) * 0.9], 1)
        down = np.stack([np.zeros(len(q)), -np.ones(len(q)), np.full(len(q), 0.10)], 1)
        return fwd * top[:, None] + down * (1 - top)[:, None] + n * (0.62 * top + 0.12)[:, None]

    length = 0.009 + 0.030 * top * rng.uniform(0.75, 1.1, len(q)) + 0.004 * rng.random(len(q))
    path = grow(head, q, n, brushed, 0.0025 + 0.008 * top * rng.random(len(q)), length, step=0.002, start=1.0, stiffness=0.78)
    pts = frizz(clump(resample(path, 9), rng, 14, 0.55), rng, 0.0011)
    return finish(head, "crop", "Textured crop", pts, 0.000115, rng, 0.022)


def side_part(head: Head) -> Hairstyle:
    """Side part, medium length on top and tapered sides."""
    rng = np.random.default_rng(33)
    q, n = head.roots(12000, rng)
    top = smoothstep(0.330, 0.362, q[:, 1] + 0.012 * (q[:, 0] < 0.03))
    part = 0.034

    def swept(q, s, n, top=top):
        away = np.where(q[:, 0] > part, 1.0, -1.0)
        lift = np.where(away < 0, 0.55, 0.05) * np.exp(-s / 0.020)
        over = np.stack([away * 0.9, -0.10 + lift, np.full(len(q), -0.55)], 1)
        down = np.stack([np.zeros(len(q)), -np.ones(len(q)), np.full(len(q), -0.45)], 1)
        return over * top[:, None] + down * (1 - top)[:, None]

    length = 0.013 + 0.066 * top * rng.uniform(0.8, 1.05, len(q)) + 0.006 * rng.random(len(q))
    layer = 0.0022 + top * (0.004 + 0.010 * rng.random(len(q)))
    path = grow(head, q, n, swept, layer, length, step=0.0025, start=0.8, stiffness=0.75)
    pts = frizz(clump(resample(path, 12), rng, 18, 0.5), rng, 0.0008)
    return finish(head, "side_part", "Side part", pts, 0.000125, rng, 0.020)


def bob(head: Head) -> Hairstyle:
    """Bob with an off-center part."""
    rng = np.random.default_rng(34)
    q, n = head.roots(11500, rng)
    rank = smoothstep(0.24, 0.40, q[:, 1])
    layer = 0.0030 + 0.0125 * rank * rng.uniform(0.55, 1.0, len(q))
    cut = 0.203 + rng.normal(0, 0.0028, len(q)) + 0.012 * smoothstep(0.02, -0.07, q[:, 2])
    base = _parted(0.022, 0.18)

    def falling(q, s, n):
        t = base(q, s, n)
        inward = smoothstep(0.245, 0.205, q[:, 1])[:, None] * np.stack([-np.sign(q[:, 0]) * 0.75, np.zeros(len(q)), -0.1 * np.ones(len(q))], 1)
        frame = np.stack([np.sign(q[:, 0]) * 0.5, np.zeros(len(q)), np.full(len(q), -0.35)], 1) * (smoothstep(0.075, 0.11, q[:, 2]) * smoothstep(0.37, 0.33, q[:, 1]))[:, None]
        return t + inward + frame

    path = grow(head, q, n, falling, layer, np.full(len(q), 0.34), stop=lambda q: q[:, 1] < cut)
    pts = frizz(clump(resample(path, 16), rng, 22, 0.42), rng, 0.0013)
    return finish(head, "bob", "Bob", pts, 0.000165, rng, 0.016)


def long(head: Head) -> Hairstyle:
    """Long loose waves with a center part."""
    rng = np.random.default_rng(35)
    q, n = head.roots(12500, rng)
    rank = smoothstep(0.24, 0.40, q[:, 1])
    layer = 0.0035 + 0.0135 * rank * rng.uniform(0.5, 1.0, len(q))
    behind = q[:, 2] < 0.045
    cut = np.where(behind, 0.040, 0.075) + rng.normal(0, 0.012, len(q))
    base = _parted(0.003, 0.10)

    def falling(q, s, n):
        t = base(q, s, n)
        frame = np.stack([np.sign(q[:, 0]) * 0.55, np.zeros(len(q)), np.full(len(q), -0.30)], 1) * (smoothstep(0.070, 0.105, q[:, 2]) * smoothstep(0.375, 0.33, q[:, 1]))[:, None]
        gather = np.stack([np.where(np.abs(q[:, 0]) > 0.095, -np.sign(q[:, 0]) * 0.35, 0), np.zeros(len(q)), np.zeros(len(q))], 1)
        return t + frame + gather

    path = grow(head, q, n, falling, layer, np.full(len(q), 0.46), stop=lambda q: q[:, 1] < cut)
    pts = resample(path, 24)
    s = np.linspace(0, 1, 24)[None]
    lead = np.floor(q[:, 0] * 45) * 1.7 + np.floor(q[:, 2] * 45) * 2.3
    wave = np.sin(s * 15.0 + lead[:, None] * 0.5 + rng.normal(0, 0.25, (len(q), 1))) * 0.0060 * smoothstep(0.25, 0.7, s)
    out = _unit(pts - CENTER * [1, 0, 1] - pts * [0, 1, 0])
    pts = pts + np.cross(out, [0, 1.0, 0]) * wave[..., None] + out * np.abs(wave)[..., None] * 0.6
    pts = frizz(clump(pts, rng, 26, 0.55), rng, 0.0022)
    return finish(head, "long", "Long waves", pts, 0.000175, rng, 0.014)


def bun(head: Head) -> Hairstyle:
    """Low bun, combed back."""
    rng = np.random.default_rng(36)
    q, n = head.roots(10500, rng)
    knot = np.array([0.0, 0.298, -0.116])
    back = lambda q, s, n: _unit(knot - q) + np.array([0, 0.10, -0.10])
    layer = 0.0018 + 0.0050 * rng.random(len(q)) * smoothstep(0.23, 0.38, q[:, 1])
    path = grow(head, q, n, back, layer, np.full(len(q), 0.30), stop=lambda q: np.linalg.norm(q - knot, axis=1) < 0.026, start=0.15, stiffness=0.6)
    pulled = frizz(clump(resample(path, 16), rng, 20, 0.30), rng, 0.0005)
    m = 2600
    axis_angle = rng.uniform(0, 2 * np.pi, m)
    tilt = rng.uniform(0, 2 * np.pi, m)
    ring, tube = 0.0165, 0.0135 * np.sqrt(rng.uniform(0.35, 1.0, m))
    t = np.linspace(0, 1, 16)[None] * rng.uniform(1.6, 2.8, (m, 1))
    a = axis_angle[:, None] + t
    b = tilt[:, None] + t * 1.15
    radial = ring + tube[:, None] * np.cos(b)
    coil = np.stack([radial * np.cos(a), radial * np.sin(a), tube[:, None] * np.sin(b)], -1) + knot + [0, 0, -0.006]
    pts = np.concatenate([pulled, frizz(coil, rng, 0.0006)])
    return finish(head, "bun", "Low bun", pts, 0.000140, rng, 0.016)


def curls(head: Head) -> Hairstyle:
    """Short natural curls."""
    rng = np.random.default_rng(37)
    q, n = head.roots(9500, rng)
    out = lambda q, s, n: _unit(q - CENTER) * 0.9 + np.array([0, 0.08, 0])
    length = 0.030 + 0.012 * smoothstep(0.30, 0.39, q[:, 1]) + rng.uniform(-0.004, 0.006, len(q))
    length *= 0.45 + 0.55 * smoothstep(0.0, 0.018, q[:, 1] - np.interp(np.degrees(np.arctan2(np.abs(q[:, 0]), q[:, 2] - 0.015)), HAIRLINE[:, 0], HAIRLINE[:, 1]))
    path = grow(head, q, n, out, np.full(len(q), 0.0008), length, step=0.003, start=1.0, stiffness=0.8)
    pts = clump(resample(path, 26), rng, 12, 0.65, 0.8)
    axis = _unit(pts[:, -1] - pts[:, 0])[:, None]
    e1 = _unit(np.cross(axis, [0.3, 1.0, 0.2]))
    e2 = np.cross(axis, e1)
    owner = rng.uniform(0, 2 * np.pi, len(pts) // 12 + 1)[cKDTree(q[:: 12]).query(q)[1] % (len(pts) // 12 + 1)]
    s = np.linspace(0, 1, 26)[None]
    ang = owner[:, None] + s * length[:, None] / 0.0125 * 2 * np.pi + rng.normal(0, 0.45, (len(q), 1))
    r = 0.0033 * smoothstep(0.0, 0.22, s) * rng.uniform(0.7, 1.15, (len(q), 1))
    pts = pts + e1 * (np.cos(ang) * r)[..., None] + e2 * (np.sin(ang) * r)[..., None]
    return finish(head, "curls", "Natural curls", frizz(pts, rng, 0.0012), 0.000120, rng, 0.012)


STYLES = {f.__name__: f for f in (buzz, crop, side_part, bob, long, bun, curls)}
