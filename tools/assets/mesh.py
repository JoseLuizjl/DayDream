"""Mesh operators shared by the asset pipeline."""

from __future__ import annotations

import numpy as np
import scipy.sparse as sp
import scipy.sparse.linalg as spla


def triangulate(quads: np.ndarray) -> np.ndarray:
    return np.concatenate([quads[:, [0, 1, 2]], quads[:, [0, 2, 3]]])


def vertex_normals(p: np.ndarray, tris: np.ndarray) -> np.ndarray:
    n = np.cross(p[tris[:, 1]] - p[tris[:, 0]], p[tris[:, 2]] - p[tris[:, 0]])
    out = np.zeros_like(p)
    for k in range(3):
        np.add.at(out, tris[:, k], n)
    return out / np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-20)


def laplacian(p: np.ndarray, tris: np.ndarray) -> tuple[sp.csc_matrix, np.ndarray]:
    """Cotangent stiffness matrix (positive semidefinite) and lumped vertex areas."""
    n = len(p)
    rows, cols, vals = [], [], []
    area = np.zeros(n)
    for k in range(3):
        i, j, o = tris[:, k], tris[:, (k + 1) % 3], tris[:, (k + 2) % 3]
        u, v = p[i] - p[o], p[j] - p[o]
        cross = np.linalg.norm(np.cross(u, v), axis=1)
        cot = np.clip((u * v).sum(1) / np.maximum(cross, 1e-14), 0.02, 50) * 0.5
        rows += [i, j, i, j]
        cols += [j, i, i, j]
        vals += [-cot, -cot, cot, cot]
        np.add.at(area, i, cross / 6)
    L = sp.csc_matrix((np.concatenate(vals), (np.concatenate(rows), np.concatenate(cols))), shape=(n, n))
    return L, np.maximum(area, 1e-12)


def diffuse(L: sp.csc_matrix, area: np.ndarray, values: np.ndarray, radius: float) -> np.ndarray:
    """Smooth a vertex field over roughly `radius` meters along the surface."""
    return spla.spsolve(sp.diags(area).tocsc() + (radius**2 / 2) * L, (area * values.T).T)


def boundary_loops(faces: np.ndarray) -> list[np.ndarray]:
    """Ordered loops of directed boundary edges."""
    k = faces.shape[1]
    a = faces.ravel()
    b = np.roll(faces, -1, axis=1).ravel()
    n = int(faces.max()) + 1
    key, rev = a * n + b, b * n + a
    open_edge = ~np.isin(key, rev)
    nxt = dict(zip(a[open_edge].tolist(), b[open_edge].tolist()))
    loops = []
    while nxt:
        start, cur = next(iter(nxt.items()))
        del nxt[start]
        loop = [start]
        while cur != start and cur in nxt:
            loop.append(cur)
            cur = nxt.pop(cur)
        loops.append(np.array(loop))
    assert k in (3, 4)
    return loops


def rigid_fit(a: np.ndarray, b: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Rotation and translation taking row vectors `a` onto `b`."""
    ca, cb = a.mean(0), b.mean(0)
    u, _, vt = np.linalg.svd((a - ca).T @ (b - cb))
    d = np.diag([1, 1, np.sign(np.linalg.det(u @ vt))])
    r = u @ d @ vt
    return r, cb - ca @ r


def smoothstep(lo: float, hi: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - lo) / (hi - lo), 0, 1)
    return t * t * (3 - 2 * t)
