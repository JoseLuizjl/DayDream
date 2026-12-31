"""Starting characters: a point in the GNM identity sampler plus an appearance."""

from __future__ import annotations

from dataclasses import dataclass, field

import numpy as np


@dataclass
class Preset:
    id: str
    label: str
    seed: int
    masculine: float
    ancestry: tuple[float, float, float, float]  # GNM sampler order: Middle Eastern, Asian, White, Black
    spread: float = 0.55
    appearance: dict = field(default_factory=dict)

    def latent(self) -> np.ndarray:
        return np.random.default_rng(self.seed).normal(size=64) * self.spread


def look(melanin, blood, hair, hair_melanin, eye, brows="natural", hair_red=0.25, freckles=0.0, **more):
    return {"skin_melanin": melanin, "skin_blood": blood, "hair_style": hair, "hair_melanin": hair_melanin, "hair_redness": hair_red, "eye_color": eye, "brow_style": brows, "freckles": freckles, **more}


PRESETS = [
    Preset("mira", "Mira", 3, 0.0, (0.3, 0, 0.7, 0), appearance=look(0.20, 0.50, "bob", 0.62, "hazel", freckles=0.25)),
    Preset("naoki", "Naoki", 11, 1.0, (0, 1, 0, 0), appearance=look(0.27, 0.42, "crop", 0.95, "dark_brown", "full")),
    Preset("amara", "Amara", 5, 0.0, (0, 0, 0, 1), appearance=look(0.74, 0.45, "curls", 0.97, "dark_brown")),
    Preset("idris", "Idris", 9, 1.0, (0.15, 0, 0, 0.85), appearance=look(0.80, 0.42, "buzz", 0.98, "dark_brown", "full")),
    Preset("leila", "Leila", 21, 0.0, (1, 0, 0, 0), appearance=look(0.38, 0.46, "long", 0.90, "brown", "full")),
    Preset("tomas", "Tomas", 14, 1.0, (0.2, 0, 0.8, 0), appearance=look(0.23, 0.55, "side_part", 0.70, "blue", "full")),
    Preset("hana", "Hana", 17, 0.0, (0, 1, 0, 0), appearance=look(0.19, 0.42, "long", 0.95, "dark_brown", "fine")),
    Preset("saoirse", "Saoirse", 26, 0.0, (0, 0, 1, 0), appearance=look(0.08, 0.60, "bun", 0.42, "green", "fine", hair_red=0.85, freckles=0.75)),
    Preset("rafael", "Rafael", 8, 1.0, (0.5, 0.2, 0.2, 0.1), appearance=look(0.44, 0.48, "side_part", 0.92, "brown", "full")),
    Preset("anika", "Anika", 33, 0.0, (0.55, 0.45, 0, 0), appearance=look(0.56, 0.44, "bun", 0.96, "dark_brown")),
    Preset("ellis", "Ellis", 41, 0.5, (0.1, 0.1, 0.5, 0.3), appearance=look(0.33, 0.48, "crop", 0.80, "gray")),
    Preset("average", "Average", 0, 0.5, (1, 1, 1, 1), 0.0, look(0.30, 0.47, "none", 0.80, "brown")),
]
