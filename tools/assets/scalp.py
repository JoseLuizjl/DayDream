"""Where scalp hair grows on the template head."""

from __future__ import annotations

import numpy as np

from mesh import smoothstep

# Angle around the head from the front in degrees, height in meters.
HAIRLINE = np.array(
    [
        (0, 0.3625), (20, 0.3640), (38, 0.3600), (52, 0.3470), (62, 0.3290), (70, 0.3080), (80, 0.2860),
        (92, 0.3000), (105, 0.3060), (118, 0.2920), (130, 0.2620), (145, 0.2380), (165, 0.2280), (180, 0.2300),
    ]
)  # fmt: skip


def scalp_density(p: np.ndarray, ears: np.ndarray) -> np.ndarray:
    phi = np.degrees(np.arctan2(np.abs(p[:, 0]), p[:, 2] - 0.015))
    line = np.interp(phi, HAIRLINE[:, 0], HAIRLINE[:, 1])
    return smoothstep(-0.003, 0.005, p[:, 1] - line) * (1 - ears)
