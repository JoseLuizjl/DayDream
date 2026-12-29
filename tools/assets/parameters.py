"""Named shape parameters built as smooth, region-limited displacement fields.

Every parameter is authored on the template in meters. The value range is -1..1
and the field stored here is the displacement at 1.
"""

from __future__ import annotations

from dataclasses import dataclass, field

import numpy as np

from mesh import smoothstep, vertex_normals
from topology import cut_head


@dataclass
class Parameter:
    id: str
    label: str
    group: str
    sided: bool
    delta: np.ndarray
    hint: str = ""


@dataclass
class Sculptor:
    """Field helpers over the template surface."""

    p: np.ndarray
    n: np.ndarray
    groups: dict[str, np.ndarray]
    soft: dict[str, np.ndarray]
    eyes: np.ndarray
    out: list[Parameter] = field(default_factory=list)

    def __post_init__(self) -> None:
        self.x, self.y, self.z = self.p.T
        self.side = np.tanh(self.x / 0.006)
        inner = self.groups["teeth"] | self.groups["gums"] | self.groups["tongue"]
        self.inner = inner
        self.eyeball = self.groups["eyes"]
        self.surface = (~(inner | self.eyeball)).astype(float)
        self.eye_center = np.where(self.x[:, None] > 0, self.eyes[0], self.eyes[1])

    def bump(self, center, radius, power: int = 1) -> np.ndarray:
        d = (((self.p - np.array(center)) / np.array(radius)) ** 2).sum(1)
        return np.exp(-0.5 * d**power) * self.surface

    def pair(self, center, radius, power: int = 1) -> np.ndarray:
        c = np.array(center)
        return np.maximum(self.bump(c, radius, power), self.bump(c * [-1, 1, 1], radius, power))

    def add(self, id, label, group, *, dx=0.0, dy=0.0, dz=0.0, dn=0.0, sided=True, teeth=0.0, hint="", eyes=True):
        d = np.stack([np.broadcast_to(np.asarray(v, float), self.x.shape) for v in (dx, dy, dz)], 1).copy()
        d += self.n * np.broadcast_to(np.asarray(dn, float), self.x.shape)[:, None]
        self._carry_rigid(d, teeth, eyes)
        d[np.linalg.norm(d, axis=1) < 2e-6] = 0
        self.out.append(Parameter(id, label, group, sided, d, hint))

    def _carry_rigid(self, d: np.ndarray, teeth: float, eyes: bool) -> None:
        """Eyeballs and teeth follow the skin around them without bending."""
        g = self.groups
        if eyes:
            for name, c in (("left_eye", self.eyes[0]), ("right_eye", self.eyes[1])):
                ball = g[name]
                rim = g["eye_sockets"] & ((self.x > 0) == (c[0] > 0))
                src = d[ball] if np.abs(d[ball]).max() > 1e-7 else d[rim]
                pts = self.p[ball] if src.shape[0] == ball.sum() else self.p[rim]
                q = pts - c
                move = src.mean(0)
                scale = float((q * (src - move)).sum() / (q * q).sum()) if src.shape[0] == ball.sum() else 0.0
                d[ball] = move + (self.p[ball] - c) * scale
        for part, lip in (("upper_teeth_and_gums", "upper_lip"), ("lower_teeth_and_gums", "lower_lip")):
            d[g[part]] = d[g[lip]].mean(0) * teeth
        d[g["tongue"]] = d[g["lower_lip"]].mean(0) * teeth


def build(p: np.ndarray, tris: np.ndarray, groups: dict, soft: dict, eyes: np.ndarray) -> list[Parameter]:
    s = Sculptor(p, vertex_normals(p, tris), groups, soft, eyes)
    x, y, z, side = s.x, s.y, s.z, s.side
    below_jaw = -cut_head(p)
    head = smoothstep(0.02, -0.04, below_jaw)
    whole = np.ones_like(x)

    # Head
    s.add("head_width", "Head width", "head", dx=0.085 * x * head, sided=False, teeth=1)
    s.add("head_depth", "Head depth", "head", dz=0.10 * (z - 0.06) * head * smoothstep(0.075, 0.0, z), sided=False)
    s.add("cranium_height", "Cranium height", "head", dy=0.0095 * smoothstep(0.325, 0.405, y), sided=False)
    s.add("forehead_slope", "Forehead slope", "head", dz=0.010 * s.bump((0, 0.368, 0.095), (0.055, 0.022, 0.05)), sided=False)
    s.add("temple_width", "Temple width", "head", dx=0.0065 * side * s.pair((0.068, 0.328, 0.070), (0.018, 0.022, 0.024)))

    # Face proportions
    face = smoothstep(0.03, 0.075, z) * head * smoothstep(0.34, 0.29, y)
    s.add("face_width", "Face width", "face", dx=0.095 * x * face * s.surface, sided=False)
    lower = smoothstep(0.256, 0.205, y) * smoothstep(0.02, 0.07, z) * smoothstep(0.055, 0.01, below_jaw)
    s.add("lower_face_height", "Lower face height", "face", dy=-0.0085 * lower, sided=False, teeth=1)
    mid = smoothstep(0.300, 0.252, y) * smoothstep(0.02, 0.07, z) * smoothstep(0.055, 0.01, below_jaw)
    s.add("midface_height", "Midface height", "face", dy=-0.0065 * mid * s.surface, sided=False, teeth=1, eyes=False)
    s.add("cheekbone_width", "Cheekbone width", "face", dx=0.0065 * side * s.pair((0.062, 0.276, 0.074), (0.015, 0.014, 0.024)))
    s.add("cheekbone_height", "Cheekbone height", "face", dy=0.0060 * s.pair((0.055, 0.274, 0.090), (0.017, 0.013, 0.022)), eyes=False)
    s.add("cheekbone_prominence", "Cheekbone prominence", "face", dn=0.0060 * s.pair((0.050, 0.273, 0.099), (0.014, 0.011, 0.018)), eyes=False)
    s.add("cheek_fullness", "Cheek fullness", "face", dn=0.0070 * s.pair((0.047, 0.238, 0.095), (0.017, 0.020, 0.022)))
    s.add("cheek_hollow", "Cheek hollow", "face", dn=-0.0065 * s.pair((0.055, 0.243, 0.080), (0.012, 0.015, 0.018)))

    # Jaw and chin
    s.add("jaw_width", "Jaw width", "jaw", dx=0.0085 * side * s.pair((0.057, 0.214, 0.055), (0.018, 0.020, 0.028)))
    s.add("jaw_angle_height", "Jaw angle height", "jaw", dy=0.0095 * s.pair((0.057, 0.210, 0.045), (0.018, 0.016, 0.022)))
    s.add("jaw_line", "Jawline", "jaw", dx=0.0030 * side * s.pair((0.040, 0.196, 0.085), (0.018, 0.010, 0.020)), dy=-0.0024 * s.pair((0.040, 0.194, 0.085), (0.018, 0.009, 0.020)))
    s.add("submental_fullness", "Fullness under chin", "jaw", dn=0.0095 * s.bump((0, 0.176, 0.075), (0.030, 0.012, 0.022)), sided=False)
    chin = s.bump((0, 0.196, 0.120), (0.027, 0.013, 0.025))
    s.add("chin_width", "Chin width", "jaw", dx=0.30 * x * chin, sided=False)
    s.add("chin_height", "Chin height", "jaw", dy=-0.0085 * s.bump((0, 0.186, 0.112), (0.028, 0.013, 0.030)), sided=False)
    s.add("chin_projection", "Chin projection", "jaw", dz=0.0095 * chin, sided=False)
    s.add("chin_cleft", "Chin cleft", "jaw", dz=-0.0022 * s.bump((0, 0.195, 0.128), (0.0035, 0.0065, 0.015)), sided=False)

    # Nose
    s.add("nose_width", "Bridge width", "nose", dx=0.28 * x * s.bump((0, 0.285, 0.126), (0.014, 0.014, 0.022)), sided=False, eyes=False)
    s.add("nose_alar_width", "Alar width", "nose", dx=0.30 * x * s.bump((0, 0.258, 0.131), (0.022, 0.0095, 0.020)), sided=False, eyes=False)
    s.add("nose_length", "Length", "nose", dy=-0.0062 * s.bump((0, 0.260, 0.139), (0.019, 0.012, 0.020)), sided=False, eyes=False)
    s.add("nose_projection", "Projection", "nose", dz=0.0085 * s.bump((0, 0.265, 0.146), (0.013, 0.017, 0.016)), sided=False, eyes=False)
    s.add("nose_tip_height", "Tip rotation", "nose", dy=0.0050 * s.bump((0, 0.262, 0.147), (0.010, 0.0085, 0.010)), sided=False, eyes=False)
    tip = np.array([0, 0.2635, 0.139])
    t = 0.26 * s.bump(tip, (0.0100, 0.0085, 0.0095))
    s.add("nose_tip_size", "Tip size", "nose", dx=t * x, dy=t * (y - tip[1]), dz=t * (z - tip[2]), sided=False, eyes=False)
    s.add("nose_bridge_height", "Bridge height", "nose", dz=0.0060 * s.bump((0, 0.298, 0.124), (0.0090, 0.014, 0.016)), sided=False, eyes=False)
    s.add("nose_hump", "Dorsal hump", "nose", dz=0.0036 * s.bump((0, 0.284, 0.135), (0.0065, 0.0075, 0.012)), sided=False, eyes=False)
    ala = np.array([0.0125, 0.2565, 0.128])
    f = 0.34 * s.pair(ala, (0.0070, 0.0065, 0.0085))
    s.add("nostril_flare", "Nostril flare", "nose", dx=f * (x - side * ala[0]) + 0.0012 * side * f / 0.34, dy=f * (y - ala[1]), dz=f * (z - ala[2]), eyes=False)

    # Eyes: the plateau keeps lids and eyeball moving together.
    ex, ey, ez = eyes[0]
    ball = s.eyeball.astype(float)
    region = np.clip(s.pair((ex, ey, ez + 0.006), (0.0185, 0.0135, 0.022), 2) + ball, 0, 1)
    lids = s.pair((ex, ey, ez + 0.010), (0.0175, 0.0105, 0.015), 2)
    q = p - s.eye_center
    s.add("eye_size", "Size", "eyes", dx=0.115 * region * q[:, 0], dy=0.115 * region * q[:, 1], dz=0.115 * region * q[:, 2])
    s.add("eye_spacing", "Spacing", "eyes", dx=0.0036 * side * region)
    s.add("eye_height", "Height", "eyes", dy=0.0042 * region)
    s.add("eye_depth", "Depth", "eyes", dz=0.0036 * region)
    s.add("eye_tilt", "Canthal tilt", "eyes", dy=0.15 * side * q[:, 0] * lids, eyes=False)
    s.add("eye_width", "Aperture width", "eyes", dx=0.13 * q[:, 0] * lids, eyes=False)
    s.add("eye_opening", "Aperture height", "eyes", dy=0.0024 * s.pair((ex, 0.3085, 0.112), (0.0105, 0.0032, 0.010)) - 0.0010 * s.pair((ex, 0.2965, 0.111), (0.0105, 0.0030, 0.010)), eyes=False)
    s.add("eyelid_fold", "Upper lid hooding", "eyes", dy=-0.0036 * s.pair((ex + 0.003, 0.3155, 0.112), (0.0140, 0.0042, 0.012)), dz=0.0016 * s.pair((ex + 0.003, 0.3145, 0.112), (0.0140, 0.0042, 0.012)), eyes=False)
    s.add("under_eye_fullness", "Under-eye fullness", "eyes", dn=0.0024 * s.pair((ex - 0.001, 0.2885, 0.112), (0.0105, 0.0042, 0.012)), eyes=False)

    # Brows
    s.add("brow_height", "Height", "brows", dy=0.0058 * s.pair((0.034, 0.326, 0.112), (0.021, 0.0085, 0.02)), eyes=False)
    s.add("brow_arch", "Arch", "brows", dy=0.0046 * s.pair((0.045, 0.328, 0.107), (0.0095, 0.0080, 0.018)), eyes=False)
    s.add("brow_inner_height", "Inner height", "brows", dy=0.0042 * s.pair((0.014, 0.322, 0.120), (0.0070, 0.0080, 0.015)), eyes=False)
    s.add("brow_ridge", "Ridge depth", "brows", dz=0.0058 * s.pair((0.027, 0.322, 0.118), (0.0185, 0.0075, 0.02)), sided=False, eyes=False)

    # Mouth
    mouth = s.bump((0, 0.2320, 0.122), (0.030, 0.0115, 0.028), 2)
    s.add("mouth_width", "Width", "mouth", dx=0.21 * x * mouth, sided=False)
    s.add("mouth_height", "Height", "mouth", dy=0.0055 * mouth, sided=False, teeth=0.8)
    s.add("mouth_protrusion", "Protrusion", "mouth", dz=0.0042 * s.bump((0, 0.2320, 0.122), (0.024, 0.0125, 0.030)), sided=False, teeth=0.6)
    line = 0.2316
    up = s.soft["upper_lip_region"] * smoothstep(line, line + 0.0065, y) * smoothstep(line + 0.022, line + 0.009, y) * smoothstep(0.029, 0.012, np.abs(x)) * s.surface
    lo = s.soft["lower_lip_region"] * smoothstep(line, line - 0.0065, y) * smoothstep(line - 0.022, line - 0.009, y) * smoothstep(0.029, 0.012, np.abs(x)) * s.surface
    s.add("upper_lip_fullness", "Upper lip fullness", "mouth", dy=0.0030 * up, dz=0.0032 * up, sided=False)
    s.add("lower_lip_fullness", "Lower lip fullness", "mouth", dy=-0.0034 * lo, dz=0.0036 * lo, sided=False)
    s.add("cupids_bow", "Cupid's bow", "mouth", dy=0.0022 * s.pair((0.0072, 0.2405, 0.133), (0.0035, 0.0030, 0.010)) - 0.0018 * s.bump((0, 0.2398, 0.135), (0.0028, 0.0028, 0.010)), sided=False)
    s.add("mouth_corner_height", "Corner height", "mouth", dy=0.0044 * s.pair((0.0245, 0.2315, 0.118), (0.0075, 0.0055, 0.013)))
    s.add("philtrum_depth", "Philtrum depth", "mouth", dz=-0.0017 * s.bump((0, 0.2465, 0.136), (0.0028, 0.0055, 0.010)), sided=False)

    # Ears
    ears = s.soft["ears"] * s.surface
    ec = np.stack([side * 0.076, np.full_like(x, 0.272), np.full_like(x, 0.024)], 1)
    e = p - ec
    s.add("ear_size", "Size", "ears", dx=0.17 * ears * e[:, 0], dy=0.17 * ears * e[:, 1], dz=0.17 * ears * e[:, 2])
    s.add("ear_flare", "Protrusion", "ears", dx=0.0065 * side * ears * smoothstep(0.034, 0.004, z), dz=0.004 * ears * smoothstep(0.034, 0.004, z))
    s.add("ear_height", "Height", "ears", dy=0.0080 * ears)
    s.add("ear_lobe", "Lobe length", "ears", dy=-0.0055 * s.pair((0.076, 0.246, 0.026), (0.010, 0.0075, 0.012)))

    # Neck and shoulders
    neck = smoothstep(-0.012, 0.025, below_jaw) * smoothstep(0.115, 0.055, below_jaw)
    s.add("neck_width", "Neck width", "neck", dx=0.13 * x * neck, dz=0.13 * (z + 0.005) * neck, sided=False)
    s.add("neck_length", "Neck length", "neck", dy=-0.016 * smoothstep(-0.005, 0.055, below_jaw), sided=False)
    front = np.flatnonzero((np.abs(x) < 0.004) & (np.abs(y - 0.146) < 0.006) & (s.surface > 0))
    apple = p[front[np.argmax(z[front])]]
    s.add("larynx", "Larynx", "neck", dz=0.0050 * s.bump((0, 0.146, apple[2]), (0.0070, 0.0090, 0.012)), sided=False)
    s.add("trapezius", "Trapezius", "neck", dn=0.011 * s.pair((0.075, 0.128, -0.022), (0.028, 0.030, 0.030)))
    s.add("shoulder_width", "Shoulder width", "neck", dx=0.11 * x * smoothstep(0.05, 0.15, np.abs(x)) * smoothstep(0.02, 0.06, below_jaw) * whole, sided=False)
    return s.out
