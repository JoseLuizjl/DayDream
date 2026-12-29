"""Head topology, shoulder extension and the three geometry configurations."""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np
import scipy.sparse.linalg as spla

from gnm import Gnm
from mesh import boundary_loops, laplacian, rigid_fit, triangulate

SHOULDER = np.array([0.176, 0.108, -0.010])
ARM_DIRECTION = np.array([0.70, -0.71, -0.05])


def cut_head(p: np.ndarray) -> np.ndarray:
    """Below the jaw at the front and at the base of the skull behind."""
    return (p[:, 1] - 0.176) - 0.17 * (0.06 - p[:, 2])


def cut_neck(p: np.ndarray) -> np.ndarray:
    flare = np.maximum(np.abs(p[:, 0]) - 0.045, 0)
    return (p[:, 1] - 0.130) - 0.30 * (0.045 - p[:, 2]) - 0.35 * flare


def cut_shoulders(p: np.ndarray) -> np.ndarray:
    chest = p[:, 1] - 0.026 - 0.12 * np.sqrt(p[:, 0] ** 2 + 0.03**2)
    q = np.stack([np.abs(p[:, 0]), p[:, 1], p[:, 2]], 1)
    arm = 0.040 - (q - SHOULDER) @ ARM_DIRECTION
    h = np.clip(0.5 + 0.5 * (arm - chest) / 0.03, 0, 1)
    return arm * (1 - h) + chest * h - 0.03 * h * (1 - h)


CONFIGURATIONS = {"head": cut_head, "head_neck": cut_neck, "head_shoulders": cut_shoulders}


@dataclass
class Topology:
    positions: np.ndarray
    quads: np.ndarray
    quad_uvs: np.ndarray
    quad_part: np.ndarray
    head_count: int
    seam: np.ndarray
    extension: np.ndarray
    mirror: np.ndarray


def _match_loops(head: np.ndarray, body: np.ndarray) -> np.ndarray:
    """Index into `body` for each point of the ordered loop `head`."""
    n = len(head)
    best = (np.inf, None)
    for order in (np.arange(n), np.arange(n)[::-1]):
        for shift in range(n):
            idx = np.roll(order, shift)
            r, t = rigid_fit(body[idx], head)
            err = np.linalg.norm(body[idx] @ r + t - head, axis=1).mean()
            if err < best[0]:
                best = (err, idx)
    print(f"  shoulder seam fit: {best[0] * 1000:.2f} mm mean")
    return best[1]


def build(head: Gnm, body: Gnm) -> Topology:
    skin = head.mask("skin")
    skin_quads = head.quads[skin[head.quads].all(1)]
    loop = max(boundary_loops(skin_quads), key=len)

    in_head = body.mask("head")
    outside = body.mask("skin") & ~in_head
    cand = body.quads[(outside | in_head)[body.quads].all(1) & ~in_head[body.quads].all(1)]
    ring_loops = boundary_loops(cand)
    ring = next(l for l in ring_loops if len(l) == len(loop) and in_head[l].all())
    ring = ring[_match_loops(head.positions[loop], body.positions[ring])]

    r, t = rigid_fit(body.positions[ring], head.positions[loop])
    placed = body.positions @ r + t
    body_mirror = body.raw["mirror_indices"].astype(int)
    keep = cut_shoulders(placed) > -0.012
    keep_quads = (keep | keep[body_mirror])[cand].any(1)
    cand_uv = body.quad_uvs[(outside | in_head)[body.quads].all(1) & ~in_head[body.quads].all(1)][keep_quads]
    cand = cand[keep_quads]

    # Drop fragments of the torso that are not connected to the neck seam.
    used = np.unique(cand)
    parent = {int(v): int(v) for v in used}

    def root(v: int) -> int:
        while parent[v] != v:
            parent[v] = parent[parent[v]]
            v = parent[v]
        return v

    for q in cand.tolist():
        for v in q[1:]:
            parent[root(v)] = root(q[0])
    main = root(int(ring[0]))
    linked = np.array([root(q[0]) == main for q in cand.tolist()])
    cand, cand_uv = cand[linked], cand_uv[linked]

    n_head = len(head.positions)
    new = np.setdiff1d(np.unique(cand), ring)
    remap = np.full(len(body.positions), -1)
    remap[ring] = loop
    remap[new] = n_head + np.arange(len(new))
    quads = np.concatenate([head.quads, remap[cand]])
    positions = np.concatenate([head.positions, placed[new]])

    # The seam lands on the head model exactly and the mismatch fades outwards.
    ext = extension_matrix(positions, remap[cand], loop, n_head)
    positions[n_head:] += ext @ (head.positions[loop] - placed[ring])

    twin = remap[body_mirror[new]]
    if (twin < n_head).any():
        raise SystemExit("shoulder extension is not symmetric")
    full_mirror = np.concatenate([head.raw["mirror_indices"].astype(int), twin])

    # The body template leans slightly to one side; average it out.
    even = 0.5 * (positions[n_head:] + positions[twin] * [-1, 1, 1])
    print(f"  extension: {len(new)} vertices, asymmetry {np.abs(even - positions[n_head:]).max() * 1000:.2f} mm")
    positions[n_head:] = even
    part = np.concatenate([np.zeros(len(head.quads), int), np.ones(len(cand), int)])
    return Topology(positions, quads, np.concatenate([head.quad_uvs, cand_uv]), part, n_head, loop, ext, full_mirror)


def extension_matrix(p: np.ndarray, quads: np.ndarray, loop: np.ndarray, n_head: int) -> np.ndarray:
    """Harmonic weights carrying seam displacements into the shoulder vertices."""
    ids = np.unique(quads)
    local = np.full(len(p), -1)
    local[ids] = np.arange(len(ids))
    L, _ = laplacian(p[ids], triangulate(local[quads]))
    fixed = local[loop]
    free = np.setdiff1d(np.arange(len(ids)), fixed)
    w = spla.spsolve(L[free][:, free], -L[free][:, fixed].toarray())
    out = np.zeros((len(p) - n_head, len(loop)))
    out[ids[free] - n_head] = w
    return out


def clip(tris: np.ndarray, f: np.ndarray, derived: list, lookup: dict, base: int) -> tuple[np.ndarray, np.ndarray]:
    """Clip triangles to f > 0. New vertices are edge interpolations (a, b, t)."""

    def cross(a: int, b: int) -> int:
        key = (min(a, b), max(a, b))
        if key not in lookup:
            i, j = key
            lookup[key] = base + len(derived)
            derived.append((i, j, float(f[i] / (f[i] - f[j]))))
        return lookup[key]

    inside = f[tris] > 0
    count = inside.sum(1)
    out, src = [tris[count == 3]], [np.flatnonzero(count == 3)]
    extra, extra_src = [], []
    for ti in np.flatnonzero((count == 1) | (count == 2)):
        tri = tris[ti]
        k = int(np.flatnonzero(inside[ti] == (count[ti] == 1))[0])
        a, b, c = (int(tri[(k + s) % 3]) for s in range(3))
        ab, ca = cross(a, b), cross(a, c)
        new = [[a, ab, ca]] if count[ti] == 1 else [[ab, b, c], [ab, c, ca]]
        extra += new
        extra_src += [ti] * len(new)
    if extra:
        out.append(np.array(extra))
        src.append(np.array(extra_src))
    return np.concatenate(out), np.concatenate(src)
