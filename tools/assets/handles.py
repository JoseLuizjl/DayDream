"""Facial rig handles and their cardinal deformation fields.

Each handle owns a scalar field that is one at the handle, zero at every other
handle and smooth in between (a biharmonic interpolant), so dragging a handle
moves its surroundings and leaves the neighbouring handles where they are.
"""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np
import scipy.sparse as sp
import scipy.sparse.linalg as spla
from scipy.sparse.csgraph import dijkstra

from mesh import laplacian


@dataclass
class Handle:
    id: str
    label: str
    group: str
    side: str
    vertex: int
    mirror: str
    limit: float
    field: np.ndarray


# id, label, group, landmark indices or position, drag limit (m), influence radius (m)
BILATERAL = [
    ("brow_inner", "Inner brow", "brows", [22], 0.010, 0.030),
    ("brow_mid", "Brow arch", "brows", [24], 0.010, 0.032),
    ("brow_outer", "Outer brow", "brows", [26], 0.010, 0.032),
    ("lid_upper", "Upper eyelid", "eyes", [43, 44], 0.005, 0.016),
    ("lid_lower", "Lower eyelid", "eyes", [46, 47], 0.005, 0.016),
    ("eye_inner", "Inner eye corner", "eyes", [42], 0.005, 0.014),
    ("eye_outer", "Outer eye corner", "eyes", [45], 0.006, 0.018),
    ("cheekbone", "Cheekbone", "cheeks", (0.056, 0.276, 0.092), 0.014, 0.040),
    ("cheek", "Cheek", "cheeks", (0.048, 0.238, 0.098), 0.018, 0.042),
    ("cheek_inner", "Nasolabial fold", "cheeks", (0.030, 0.254, 0.118), 0.010, 0.026),
    ("nose_ala", "Nostril wing", "nose", (0.0175, 0.258, 0.127), 0.007, 0.017),
    ("mouth_corner", "Mouth corner", "mouth", [54], 0.012, 0.028),
    ("lip_upper", "Upper lip side", "mouth", [53], 0.007, 0.016),
    ("lip_lower", "Lower lip side", "mouth", [55], 0.007, 0.016),
    ("jaw_angle", "Jaw angle", "jaw", (0.060, 0.212, 0.050), 0.018, 0.050),
    ("jaw", "Jawline", "jaw", [11], 0.016, 0.040),
    ("chin_side", "Chin side", "jaw", [9], 0.012, 0.028),
    ("temple", "Temple", "forehead", (0.069, 0.325, 0.066), 0.012, 0.042),
    ("forehead_side", "Forehead side", "forehead", (0.040, 0.352, 0.105), 0.012, 0.042),
]
CENTRAL = [
    ("forehead", "Forehead", "forehead", (0.0, 0.355, 0.120), 0.012, 0.044),
    ("glabella", "Glabella", "brows", (0.0, 0.322, 0.126), 0.008, 0.024),
    ("nose_bridge", "Nose bridge", "nose", [27], 0.009, 0.022),
    ("nose_ridge", "Nose ridge", "nose", [29], 0.009, 0.020),
    ("nose_tip", "Nose tip", "nose", [30], 0.012, 0.022),
    ("nose_base", "Nose base", "nose", [33], 0.008, 0.016),
    ("lip_upper_mid", "Upper lip", "mouth", [51], 0.008, 0.017),
    ("lip_lower_mid", "Lower lip", "mouth", [57], 0.008, 0.017),
    ("chin", "Chin", "jaw", [8], 0.016, 0.034),
]


def build(p: np.ndarray, tris: np.ndarray, groups: dict, skin_outer: np.ndarray, marks: np.ndarray, mirror: np.ndarray) -> list[Handle]:
    outer = np.flatnonzero(skin_outer)

    def nearest(where) -> int:
        target = marks[where].mean(0) if isinstance(where, list) else np.array(where)
        return int(outer[np.argmin(np.linalg.norm(p[outer] - target, axis=1))])

    specs = []
    for id, label, group, where, limit, radius in BILATERAL:
        v = nearest(where)
        specs.append((f"{id}_l", label, group, "left", v, f"{id}_r", limit, radius))
        specs.append((f"{id}_r", label, group, "right", int(mirror[v]), f"{id}_l", limit, radius))
    for id, label, group, where, limit, radius in CENTRAL:
        specs.append((id, label, group, "center", nearest(where), id, limit, radius))
    verts = np.array([s[4] for s in specs])
    if len(set(verts.tolist())) != len(verts):
        raise SystemExit("two handles share a vertex")

    skin = np.unique(tris)
    edges = np.concatenate([tris[:, [0, 1]], tris[:, [1, 2]], tris[:, [2, 0]]])
    length = np.linalg.norm(p[edges[:, 0]] - p[edges[:, 1]], axis=1)
    graph = sp.csr_matrix((length, (edges[:, 0], edges[:, 1])), shape=(len(p),) * 2)
    dist = dijkstra(graph, directed=False, indices=verts, limit=0.09)

    L, area = laplacian(p, tris)
    bilap = (L @ sp.diags(1 / area) @ L).tocsc()
    far = dist.min(0) > 0.062
    fixed = np.zeros(len(p), bool)
    fixed[verts] = True
    fixed |= far
    free = np.setdiff1d(skin, np.flatnonzero(fixed))
    rhs = np.zeros((len(p), len(specs)))
    rhs[verts, np.arange(len(specs))] = 1
    pinned = np.flatnonzero(fixed)
    solve = spla.factorized(bilap[free][:, free])
    b = -(bilap[free][:, pinned] @ rhs[pinned])

    out = []
    for k, (id, label, group, side, v, mir, limit, radius) in enumerate(specs):
        phi = rhs[:, k].copy()
        phi[free] = solve(np.asarray(b[:, k]).ravel())
        phi *= np.exp(-((np.minimum(dist[k], 1.0) / radius) ** 4) * 0.7)
        phi = np.clip(phi, -0.25, 1.05)
        phi[v] = 1
        for eye, s in (("left_eye", 1), ("right_eye", -1)):
            rim = groups["eye_sockets"] & (p[:, 0] * s > 0)
            phi[groups[eye]] = 0.6 * phi[rim].mean()
        for part, lip in (("upper_teeth_and_gums", "upper_lip"), ("lower_teeth_and_gums", "lower_lip"), ("tongue", "lower_lip")):
            phi[groups[part]] = 0.5 * phi[groups[lip]].mean()
        phi[np.abs(phi) < 2e-3] = 0
        out.append(Handle(id, label, group, side, v, mir, limit, phi))
    # Exact left/right symmetry regardless of solver noise.
    index = {h.id: h for h in out}
    for h in out:
        if h.side == "left":
            index[h.mirror].field = h.field[mirror]
        elif h.side == "center":
            h.field = 0.5 * (h.field + h.field[mirror])
    return out
