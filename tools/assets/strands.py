"""Eyelashes and eyebrows as individual strands rooted in skin triangles."""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np
from scipy.spatial import cKDTree

from mesh import smoothstep, vertex_normals


@dataclass
class StrandSet:
    id: str
    label: str
    kind: str
    roots: np.ndarray  # (S, 3) model vertices of the root triangle
    bary: np.ndarray  # (S, 3)
    offsets: np.ndarray  # (S, P, 3) in the root triangle frame
    width: np.ndarray  # (S,) radius at the root in meters


def frames(p: np.ndarray, tri: np.ndarray) -> np.ndarray:
    """Row-vector frames (tangent, bitangent, normal) of triangles."""
    a, b, c = p[tri[:, 0]], p[tri[:, 1]], p[tri[:, 2]]
    t = b - a
    t /= np.linalg.norm(t, axis=1, keepdims=True)
    n = np.cross(b - a, c - a)
    n /= np.linalg.norm(n, axis=1, keepdims=True)
    return np.stack([t, np.cross(n, t), n], 1)


class Surface:
    """Closest-point queries against a set of triangles."""

    def __init__(self, p: np.ndarray, tris: np.ndarray):
        self.p, self.tris = p, tris
        self.normals = vertex_normals(p, tris)
        self.tree = cKDTree(p[tris].mean(1))

    def project(self, q: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
        _, cand = self.tree.query(q, k=12)
        best = np.full(len(q), np.inf)
        tri = np.zeros(len(q), int)
        bary = np.zeros((len(q), 3))
        for k in range(cand.shape[1]):
            t = self.tris[cand[:, k]]
            a, b, c = self.p[t[:, 0]], self.p[t[:, 1]], self.p[t[:, 2]]
            v0, v1, v2 = b - a, c - a, q - a
            d00, d01, d11 = (v0 * v0).sum(1), (v0 * v1).sum(1), (v1 * v1).sum(1)
            d20, d21 = (v2 * v0).sum(1), (v2 * v1).sum(1)
            den = np.maximum(d00 * d11 - d01 * d01, 1e-20)
            v = (d11 * d20 - d01 * d21) / den
            w = (d00 * d21 - d01 * d20) / den
            uvw = np.clip(np.stack([1 - v - w, v, w], 1), 0, None)
            uvw /= uvw.sum(1, keepdims=True)
            hit = np.einsum("ij,ijk->ik", uvw, self.p[t])
            d = np.linalg.norm(hit - q, axis=1)
            better = d < best
            best[better], tri[better], bary[better] = d[better], cand[better, k], uvw[better]
        return tri, bary

    def bind(self, points: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
        """Express strands (S, P, 3) relative to the triangle under their root."""
        tri, bary = self.project(points[:, 0])
        t = self.tris[tri]
        root = np.einsum("ij,ijk->ik", bary, self.p[t])
        local = np.einsum("spd,skd->spk", points - root[:, None], frames(self.p, t))
        return t, bary, local

    def lift(self, points: np.ndarray, height: np.ndarray) -> np.ndarray:
        tri, bary = self.project(points)
        t = self.tris[tri]
        n = np.einsum("ij,ijk->ik", bary, self.normals[t])
        n /= np.linalg.norm(n, axis=1, keepdims=True)
        return np.einsum("ij,ijk->ik", bary, self.p[t]) + n * height[:, None]


def resample(path: np.ndarray, u: np.ndarray) -> np.ndarray:
    s = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(path, axis=0), axis=1))])
    s /= s[-1]
    return np.stack([np.interp(u, s, path[:, k]) for k in range(3)], 1)


def lid_margin(p: np.ndarray, tris: np.ndarray, groups: dict, eye: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Upper and lower lid margins of the left eye, inner to outer corner."""
    socket = groups["eye_sockets"] & (p[:, 0] > 0)
    outer = groups["skin_exterior"] & ~groups["eye_sockets"]
    mixed = tris[socket[tris].any(1) & outer[tris].any(1)]
    ring = np.unique(mixed[socket[mixed]])
    q = p[ring]
    inner, out = q[np.argmin(q[:, 0])], q[np.argmax(q[:, 0])]
    chord = inner[1] + (q[:, 0] - inner[0]) / (out[0] - inner[0]) * (out[1] - inner[1])
    order = np.argsort(q[:, 0])
    upper = q[order][(q[:, 1] >= chord - 1e-9)[order]]
    lower = q[order][(q[:, 1] <= chord + 1e-9)[order]]
    return upper, lower


def _smooth(path: np.ndarray, rounds: int = 3) -> np.ndarray:
    path = resample(path, np.linspace(0, 1, 40))
    for _ in range(rounds):
        path[1:-1] = 0.25 * path[:-2] + 0.5 * path[1:-1] + 0.25 * path[2:]
    return path


def lashes(surface: Surface, p, tris, groups, eyes, mirror) -> StrandSet:
    rng = np.random.default_rng(7)
    upper, lower = lid_margin(p, tris, groups, eyes[0])
    c = eyes[0]
    strands, widths = [], []
    for path, count, base, sign in ((_smooth(upper), 150, 0.0082, 1), (_smooth(lower), 74, 0.0044, -1)):
        u = np.sort(np.clip(np.linspace(0.07, 0.985, count) + rng.normal(0, 0.004, count), 0.05, 0.99))
        # Neighbouring lashes lean together into small clusters.
        cluster = np.round(u * count / 4.5) / (count / 4.5)
        root = resample(path, u)
        tip_u = np.clip(u + (cluster - u) * 0.75, 0.04, 1.0)
        length = base * (0.62 + 0.38 * np.sin(np.pi * np.clip(u * 0.86 + 0.08, 0, 1))) * (1 + 0.22 * u) * rng.uniform(0.78, 1.08, count)
        out = root - c
        out /= np.linalg.norm(out, axis=1, keepdims=True)
        fan = np.stack([(u - 0.42) * 1.15, np.zeros(count), np.zeros(count)], 1)
        forward = np.array([0, 0, 1.0])
        d0 = out * 0.55 + forward * 0.75 + fan * 0.55 + np.array([0, -0.10 * sign, 0])
        d1 = np.array([0, 1.25 * sign, 0.15]) + fan * 0.35
        d0 /= np.linalg.norm(d0, axis=1, keepdims=True)
        lean = (resample(path, tip_u) - root) * 0.9
        s = np.linspace(0, 1, 7)[None, :, None]
        curl = 0.62 if sign > 0 else 0.40
        pts = root[:, None] + length[:, None, None] * (s * d0[:, None] + s**2 * curl * d1[:, None]) + s * lean[:, None]
        strands.append(pts)
        widths.append(np.full(count, 0.000062 if sign > 0 else 0.000045) * rng.uniform(0.85, 1.1, count))
    pts = np.concatenate(strands)
    return _both_sides("lashes", "Lashes", "lashes", surface, pts, np.concatenate(widths), mirror, rng)


BROWS = {
    "natural": ("Natural", 520, 1.0, 0.0, 1.0),
    "full": ("Full", 820, 1.32, -0.0004, 1.15),
    "fine": ("Fine", 330, 0.66, 0.0010, 0.85),
}


def brows(surface: Surface, marks: np.ndarray, mirror: np.ndarray) -> list[StrandSet]:
    out = []
    key = marks[22:27].copy()
    # The landmarks sit on the upper edge; the hair band is centered below it.
    key[:, 1] += np.array([-0.0035, -0.0030, -0.0026, -0.0022, -0.0026])
    key = np.concatenate([key[:1] + (key[:1] - key[1:2]) * 0.10, key, key[-1:] + (key[-1:] - key[-2:-1]) * 0.22])
    for k, (id, (label, count, spread, lift, long)) in enumerate(BROWS.items()):
        rng = np.random.default_rng(20 + k)
        path = _smooth(key, 5)
        u = rng.beta(1.05, 1.0, count) * 0.97 + 0.01
        v = np.clip(rng.normal(0, 0.52, count), -1, 1)
        half = 0.0043 * spread * smoothstep(-0.12, 0.16, u) * (1 - 0.72 * smoothstep(0.52, 1.0, u))
        along = resample(path, np.clip(u + 0.02, 0, 1)) - resample(path, np.clip(u - 0.02, 0, 1))
        along /= np.linalg.norm(along, axis=1, keepdims=True)
        up = np.array([0, 1.0, 0.0])
        across = up - along * (along @ up)[:, None]
        across /= np.linalg.norm(across, axis=1, keepdims=True)
        root = resample(path, u) + across * (v * half + lift * np.sin(np.pi * u))[:, None]
        # Inner hairs stand up, the body sweeps outwards and rows converge.
        angle = np.radians(74) * (1 - smoothstep(0.02, 0.30, u)) + np.radians(20) - v * np.radians(24) * smoothstep(0.1, 0.35, u)
        angle += rng.normal(0, np.radians(7), count)
        bend = -np.radians(26) * (1 - 0.4 * u)
        length = 0.0074 * long * (0.72 + 0.4 * np.sin(np.pi * np.clip(u * 0.8 + 0.15, 0, 1))) * rng.uniform(0.7, 1.12, count)
        pts = [root]
        steps = 5
        for i in range(steps):
            a = angle + bend * (i / steps)
            d = along * np.cos(a)[:, None] + across * np.sin(a)[:, None]
            pts.append(pts[-1] + d * (length / steps)[:, None])
        pts = np.stack(pts, 1)
        height = 0.00005 + 0.0007 * np.sin(np.linspace(0, np.pi * 0.8, steps + 1))[None] * rng.uniform(0.5, 1.3, count)[:, None]
        pts = surface.lift(pts.reshape(-1, 3), height.ravel()).reshape(pts.shape)
        width = 0.000052 * rng.uniform(0.75, 1.15, count) * (1 - 0.25 * u)
        out.append(_both_sides(f"brow_{id}", label, "brows", surface, pts, width, mirror, rng))
    return out


def _both_sides(id, label, kind, surface: Surface, pts, width, mirror, rng) -> StrandSet:
    """Mirror left strands, then shuffle so any prefix is an even thinning."""
    flip = pts * [-1, 1, 1] + rng.normal(0, 0.00012, (len(pts), 1, 3))
    both = np.concatenate([pts, flip])
    tri, bary, local = surface.bind(both)
    order = rng.permutation(len(both))
    return StrandSet(id, label, kind, tri[order], bary[order], local[order], np.concatenate([width, width])[order])
