"""Build every character asset shipped with DayDream.

    python -m venv .venv && .venv/Scripts/python -m pip install -r requirements.txt
    .venv/Scripts/python build.py
"""

from __future__ import annotations

import argparse
import time
from pathlib import Path

import numpy as np
from PIL import Image

import gnm
import hair
import handles
import parameters
import strands
import textures
import topology
from mesh import boundary_loops, diffuse, laplacian, smoothstep, triangulate, vertex_normals
from pack import Pack
from presets import PRESETS

OUT = Path(__file__).resolve().parents[2] / "assets" / "character"
PARTS = ["skin", "bust", "eye_l", "eye_r", "cornea_l", "cornea_r", "teeth_upper", "teeth_lower", "tongue"]


def part_of_triangles(tris, tri_part, groups):
    inside = lambda k: groups[k][tris].all(1)
    part = np.where(tri_part == 1, 1, 0)
    part[inside("left_eye") & inside("eye_interiors")] = 2
    part[inside("right_eye") & inside("eye_interiors")] = 3
    part[inside("left_eye") & inside("eye_exteriors")] = 4
    part[inside("right_eye") & inside("eye_exteriors")] = 5
    part[inside("upper_teeth_and_gums")] = 6
    part[inside("lower_teeth_and_gums")] = 7
    part[inside("tongue")] = 8
    return part


def render_vertices(tris, uvs, part):
    """Split model vertices where UVs or parts differ."""
    key = np.concatenate([tris.reshape(-1, 1), np.repeat(part, 3)[:, None], np.round(uvs.reshape(-1, 2) * 32768)], 1).astype(np.int64)
    _, first, inverse = np.unique(key, axis=0, return_index=True, return_inverse=True)
    return tris.reshape(-1)[first], uvs.reshape(-1, 2)[first], inverse.reshape(-1, 3)


def ring_ladder(ring: list[int], x: np.ndarray, z: np.ndarray) -> list[list[int]]:
    """Triangulate a left/right symmetric ring by bridging its two halves."""
    n = len(ring)
    front = int(np.argmax(z - 4 * np.abs(x)))
    order = [ring[(front + i) % n] for i in range(n)]
    i, j, out = 0, n, []
    while j - i > 1:
        a, b = order[i % n], order[j % n]
        if i <= n - j:
            out.append([a, order[i + 1], b])
            i += 1
        else:
            out.append([a, order[j - 1], b])
            j -= 1
    return [t for t in out if len(set(t)) == 3]


def main() -> None:
    args = argparse.ArgumentParser()
    args.add_argument("--only", choices=["model", "textures", "hair"], default=None)
    args.add_argument("--style", choices=list(hair.STYLES), default=None, help="with --only hair, build a single hairstyle")
    options = args.parse_args()
    only = options.only
    t0 = time.time()
    step = lambda text: print(f"[{time.time() - t0:6.1f}s] {text}", flush=True)

    gnm.fetch()
    head = gnm.Gnm.load(
        "gnm_openxr_head.npz",
        ("mirror_indices", "template_joint_positions", "vertex_identity_basis", "identity_names", "expression_basis", "expression_names"),
    )
    body = gnm.Gnm.load("gnm_body.npz", ("mirror_indices",))
    step("topology")
    topo = topology.build(head, body)
    p, quads, nh = topo.positions, topo.quads, topo.head_count
    extra = len(p) - nh
    tris = triangulate(quads)
    uvs = np.concatenate([topo.quad_uvs[:, [0, 1, 2]], topo.quad_uvs[:, [0, 2, 3]]])
    tri_part = np.concatenate([topo.quad_part, topo.quad_part])
    groups = {k: np.concatenate([v > 0.5, np.zeros(extra, bool)]) for k, v in head.groups.items()}
    groups["skin"][nh:] = groups["skin_exterior"][nh:] = True
    part = part_of_triangles(tris, tri_part, groups)
    order = np.argsort(part, kind="stable")
    tris, uvs, part = tris[order], uvs[order], part[order]
    skin_tris = tris[part <= 1]
    eyes = head.raw["template_joint_positions"][2:].astype(float)
    L, area = laplacian(p, skin_tris)
    soften = lambda name, r: np.clip(diffuse(L, area, groups[name].astype(float), r), 0, 1)
    soft = {k: soften(k, r) for k, r in (("upper_lip_region", 0.002), ("lower_lip_region", 0.002), ("ears", 0.004))}
    ears = soften("ears", 0.0015)
    normals = vertex_normals(p, tris)

    if only in (None, "model"):
        step("parameters")
        params = parameters.build(p, tris, groups, soft, eyes)
        step("handles")
        rig = handles.build(p, skin_tris, groups, groups["skin_exterior"], gnm.landmarks(p), topo.mirror)
        step("strands")
        surface = strands.Surface(p, tris[(part == 0) & groups["skin_exterior"][tris].any(1)])
        sets = [strands.lashes(surface, p, skin_tris, groups, eyes, topo.mirror), *strands.brows(surface, gnm.landmarks(p), topo.mirror)]
        step("model")
        write_model(head, topo, tris, uvs, part, groups, params, rig, sets, eyes, ears)
    if only in (None, "textures"):
        step("ambient occlusion")
        skin_ids = np.unique(skin_tris)
        ao = np.ones(len(p))
        ao[skin_ids] = textures.ambient_occlusion(p, normals, tris[(part <= 1) | (part == 2) | (part == 3)], skin_ids)
        ao = np.clip(diffuse(L, area, ao, 0.0012), 0, 1)
        lips = soften("upper_lip", 0.0009) + soften("lower_lip", 0.0009) + groups["mouth_sock"] * 1.0
        orbit = np.zeros(len(p))
        for c in eyes:
            d = np.linalg.norm((p - c - [0, 0.001, 0.008]) / [0.0215, 0.0125, 0.02], axis=1)
            orbit = np.maximum(orbit, smoothstep(1.35, 0.75, d))
        fields = {"lips": np.clip(lips, 0, 1), "ears": ears, "eyelids": orbit * groups["skin"], "ao": ao}
        OUT.mkdir(parents=True, exist_ok=True)
        for which, name, size in ((0, "skin", 2048), (1, "bust", 768)):
            step(f"{name} maps")
            sel = part == which
            baker = textures.Baker(tris[sel], uvs[sel], size)
            texel = np.zeros(len(p))
            a = np.linalg.norm(np.cross(p[tris[sel][:, 1]] - p[tris[sel][:, 0]], p[tris[sel][:, 2]] - p[tris[sel][:, 0]]), axis=1)
            ua = uvs[sel]
            e1, e2 = ua[:, 1] - ua[:, 0], ua[:, 2] - ua[:, 0]
            ratio = a / np.maximum(np.abs(e1[:, 0] * e2[:, 1] - e1[:, 1] * e2[:, 0]), 1e-9)
            for k in range(3):
                texel[tris[sel][:, k]] = ratio
            for key, img in textures.skin_maps(baker, p, normals, fields | {"texel_area": texel}, 3).items():
                save(f"{name}_{key}", img[::-1])
        save("pores", textures.pore_tile())
        save("iris", textures.iris_map())
    if only in (None, "hair"):
        step("hair")
        scalp = hair.Head(p, skin_tris, ears)
        for name in [options.style] if options.style else hair.STYLES:
            s = hair.STYLES[name](scalp)
            pack = Pack({"id": s.id, "label": s.label, "strands": len(s.points), "points": s.points.shape[1]})
            lo, hi = s.points.min((0, 1)), s.points.max((0, 1))
            pack.meta["min"], pack.meta["max"] = lo.tolist(), hi.tolist()
            pack.put("points", np.round((s.points - lo) / (hi - lo) * 65535), "u2")
            pack.put("occlusion", np.round(s.occlusion * 255), "u1")
            pack.put("width", s.width, "f4")
            pack.put("control", s.controls, "u1")
            pack.put("weight", np.round(s.weights * 255), "u1")
            pack.put("control_vertex", scalp.control_vertices, "u2")
            pack.write(OUT / "hair" / f"{s.id}.dda")
            step(s.label)
    step("done")


def save(name: str, img: np.ndarray) -> None:
    path = OUT / f"{name}.png"
    Image.fromarray(img).save(path, optimize=True)
    print(f"  {path.name}: {path.stat().st_size / 1e6:.2f} MB")


def write_model(head, topo, tris, uvs, part, groups, params, rig, sets, eyes, ears) -> None:
    p, nh = topo.positions, topo.head_count
    n = len(p)
    extend = lambda d: np.concatenate([d, topo.extension @ d[topo.seam]])

    names = [str(s) for s in head.raw["identity_names"]]
    basis = np.stack([extend(b.astype(np.float64)) for b in head.raw["vertex_identity_basis"]])
    expressions = [extend(b.astype(np.float64)) for b in head.raw["expression_basis"]]
    expression_names = [str(s) for s in head.raw["expression_names"]]

    rv, ruv, rtris = render_vertices(tris, uvs, part)
    configurations, derived, caps = {}, [], []
    pack = Pack({})
    base = len(rv)
    skin = part <= 1
    for name, cut in topology.CONFIGURATIONS.items():
        field = cut(p)
        lookup: dict = {}
        clipped, src = topology.clip(rtris[skin], field[rv], derived, lookup, base)
        owner = part[skin][src]
        # Close the cut with a ladder across the ring of new vertices.
        position = lambda i: i if i < base else None
        assert position(0) == 0
        ends = np.array(derived)
        where = {}
        for i in np.unique(clipped[clipped >= base]):
            a, b, t = ends[i - base]
            where.setdefault((min(rv[int(a)], rv[int(b)]), max(rv[int(a)], rv[int(b)]), round(t, 5)), int(i))
        weld = lambda i: where[(min(rv[int(ends[i - base][0])], rv[int(ends[i - base][1])]), max(rv[int(ends[i - base][0])], rv[int(ends[i - base][1])]), round(ends[i - base][2], 5))] if i >= base else rv[i] + 10_000_000
        welded = np.array([[weld(int(v)) for v in t] for t in clipped[(clipped >= base).any(1)]])
        loops = [l for l in boundary_loops(welded) if (l < 10_000_000).all()]
        loop = max(loops, key=len)
        e = ends[loop - base]
        pos = p[rv[e[:, 0].astype(int)]] * (1 - e[:, 2:]) + p[rv[e[:, 1].astype(int)]] * e[:, 2:]
        cap = np.array(ring_ladder(loop.tolist(), pos[:, 0], pos[:, 2]))[:, ::-1]
        print(f"  {name}: {len(clipped)} triangles, ring {len(loop)}, {len(loops)} loop(s)")
        pack.put(f"index.{name}.skin", clipped[owner == 0], "u2")
        pack.put(f"index.{name}.bust", clipped[owner == 1].reshape(-1, 3), "u2")
        pack.put(f"index.{name}.cap", cap, "u2")
        configurations[name] = {}
        caps.append(cap)
    total = base + len(derived)
    if total > 65535:
        raise SystemExit("render vertices exceed 16-bit indices")
    d = np.array(derived)
    a, b, t = d[:, 0].astype(int), d[:, 1].astype(int), d[:, 2]
    pack.put("render.a", np.concatenate([rv, rv[a]]), "u2")
    pack.put("render.b", np.concatenate([rv, rv[b]]), "u2")
    pack.put("render.t", np.concatenate([np.zeros(base), t]), "f4")
    uv = np.concatenate([ruv, ruv[a] * (1 - t[:, None]) + ruv[b] * t[:, None]])
    pack.put("render.uv", uv, "f4")
    for k in range(2, len(PARTS)):
        pack.put(f"index.{PARTS[k]}", rtris[part == k], "u2")

    pack.put("positions", p, "f4")
    pack.put("mirror", topo.mirror, "u2")
    pack.put("triangles", tris, "u2")
    pack.put("triangle_part", part, "u1")
    # Edges added by triangulation; the wireframe leaves them out.
    pack.put("diagonals", topo.quads[:, [0, 2]], "u2")
    peak = np.abs(basis).max((1, 2))
    pack.put("identity.basis", np.round(basis / peak[:, None, None] * 32767), "i2")
    pack.put("identity.scale", peak / 32767, "f4")
    pack.put_shapes("expression", expressions)
    pack.put_shapes("parameter", [q.delta for q in params])
    start, idx, val = [0], [], []
    for h in rig:
        keep = np.flatnonzero(h.field)
        idx.append(keep)
        val.append(h.field[keep])
        start.append(start[-1] + len(keep))
    pack.put("handle.start", np.array(start), "u4")
    pack.put("handle.index", np.concatenate(idx), "u2")
    pack.put("handle.weight", np.concatenate(val), "f4")
    pack.put("handle.vertex", np.array([h.vertex for h in rig]), "u2")

    limit = np.full(n, 0.030)
    for region, value in (("nose_region", 0.018), ("ears", 0.016), ("upper_lip_region", 0.014), ("lower_lip_region", 0.014), ("left_orbital_region", 0.006), ("right_orbital_region", 0.006), ("eye_sockets", 0.004)):
        limit[groups[region]] = value
    tri_skin = tris[part <= 1]
    L, area = laplacian(p, tri_skin)
    limit = np.clip(diffuse(L, area, limit, 0.005), 0.003, 0.030)
    limit[~groups["skin"] | groups["mouth_sock"]] = 0.0
    pack.put("sculpt_limit", limit, "f4")

    # Lid vertices that must stay outside the eyeball, as a ratio of its radius.
    lid_index, lid_ratio, lid_eye = [], [], []
    for k, (name, c) in enumerate((("left_eye", eyes[0]), ("right_eye", eyes[1]))):
        radius = np.linalg.norm(p[groups[name] & groups["scleras"]] - c, axis=1).mean()
        dist = np.linalg.norm(p - c, axis=1)
        near = groups["skin"] & (dist < radius * 1.5) & (p[:, 2] > c[2] - 0.002)
        ids = np.flatnonzero(near)
        lid_index.append(ids)
        lid_ratio.append(np.minimum(dist[ids] / radius, 1.035))
        lid_eye.append(np.full(len(ids), k))
        print(f"  {name}: radius {radius * 1000:.2f} mm, {len(ids)} guarded lid vertices")
    pack.put("lid.index", np.concatenate(lid_index), "u2")
    pack.put("lid.ratio", np.concatenate(lid_ratio), "f4")
    pack.put("lid.eye", np.concatenate(lid_eye), "u1")
    pack.put("eye.center", eyes, "f4")

    region_names = [k for k in head.groups if k.endswith("_region")] + ["ears", "eye_sockets", "mouth_sock"]
    region = np.full(n, 255, int)
    for i, k in enumerate(region_names):
        region[groups[k] & (region == 255)] = i
    pack.put("region", region, "u1")
    pack.put("scalp", np.round(hair.scalp_density(p, ears) * groups["skin_exterior"] * 255), "u1")
    enamel = groups["teeth"].astype(float)
    depth = smoothstep(0.072, 0.116, p[:, 2])
    pack.put("mouth_tint", np.round(np.stack([enamel, depth], 1) * 255), "u1")

    meta_strands = []
    for s in sets:
        pack.put(f"strands.{s.id}.root", s.roots, "u2")
        pack.put(f"strands.{s.id}.bary", s.bary, "f4")
        pack.put(f"strands.{s.id}.offset", s.offsets, "f4")
        pack.put(f"strands.{s.id}.width", s.width, "f4")
        meta_strands.append({"id": s.id, "label": s.label, "kind": s.kind, "strands": len(s.roots), "points": s.offsets.shape[1]})
        print(f"  {s.id}: {len(s.roots)} strands")

    rows, meta_presets = [], []
    for q in PRESETS:
        coef = gnm.decode_identity(q.latent(), np.array([1 - q.masculine, q.masculine]), np.array(q.ancestry) / sum(q.ancestry))
        rows.append([coef[k] for k in names])
        meta_presets.append({"id": q.id, "label": q.label, "appearance": q.appearance})
    pack.put("preset.identity", np.array(rows), "f4")

    pack.meta = {
        "format": 1,
        "vertices": n,
        "head_vertices": nh,
        "render_vertices": total,
        "parts": PARTS,
        "configurations": list(configurations),
        "identity": names,
        "expressions": expression_names,
        "parameters": [{"id": q.id, "label": q.label, "group": q.group, "sided": q.sided} for q in params],
        "handles": [{"id": h.id, "label": h.label, "group": h.group, "side": h.side, "mirror": h.mirror, "limit": h.limit} for h in rig],
        "regions": region_names,
        "strands": meta_strands,
        "presets": meta_presets,
    }
    pack.write(OUT / "head.dda")


if __name__ == "__main__":
    main()
