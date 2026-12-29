"""Download and load the Google GNM v4 model files (Apache License 2.0)."""

from __future__ import annotations

import hashlib
import urllib.request
from dataclasses import dataclass
from pathlib import Path

import numpy as np

CACHE = Path(__file__).parent / ".cache"
WEIGHTS = "https://huggingface.co/google/gnm-v4/resolve/main/v4_0/"
SAMPLER = "https://raw.githubusercontent.com/google/GNM/main/gnm/shape/data/semantic_sampler/"
LANDMARKS = "https://raw.githubusercontent.com/google/GNM/main/gnm/shape/data/landmarks/"

FILES = {
    "gnm_openxr_head.npz": (WEIGHTS, "92b12b276fa9612c529ff58ff68847691ba31ec3551f498f8f7e32a5dc544229"),
    "gnm_body.npz": (WEIGHTS, "262c7a3ff1a3b28926b3b251324a58c465eace7a8d1950c9da28f41db3556353"),
    "gnm_head.npz": (WEIGHTS, "89bfb586614cf9baf7afbbe552877d6e96ea9d1877117fb8d01ebca0b0a2fc44"),
    "identity_decoder_model.npz": (SAMPLER, "8fea40438bcf168a4e921964900576f45b480fad5bb7bd73601aab6f7b2ea309"),
    "head_sparse_68.txt": (LANDMARKS, "d8b6066a87ca37c48bcf4d0834542db841709b65cb983e873fa1e441a22219d0"),
}


def fetch() -> None:
    CACHE.mkdir(exist_ok=True)
    for name, (base, digest) in FILES.items():
        path = CACHE / name
        if not path.exists():
            print(f"downloading {name}")
            urllib.request.urlretrieve(base + name, path)
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise SystemExit(f"{path} does not match its published checksum")


@dataclass
class Gnm:
    """One GNM variant with its vertex groups addressable by name."""

    positions: np.ndarray
    quads: np.ndarray
    quad_uvs: np.ndarray
    groups: dict[str, np.ndarray]
    raw: dict[str, np.ndarray]

    @classmethod
    def load(cls, name: str, keys: tuple[str, ...] = ()) -> "Gnm":
        with np.load(CACHE / name, allow_pickle=False) as z:
            names = [str(n) for n in z["vertex_group_names"]]
            groups = dict(zip(names, z["vertex_groups"]))
            return cls(
                positions=z["template_vertex_positions"].astype(np.float64),
                quads=z["quads"].astype(np.int64),
                quad_uvs=z["quad_uvs"].astype(np.float64),
                groups=groups,
                raw={k: z[k] for k in keys},
            )

    def mask(self, name: str) -> np.ndarray:
        return self.groups[name] > 0.5


def decode_identity(latent: np.ndarray, gender: np.ndarray, ancestry: np.ndarray) -> dict[str, float]:
    """Run the GNM identity decoder and key its output by component name."""
    with np.load(CACHE / "identity_decoder_model.npz", allow_pickle=False) as d:
        x = np.concatenate([latent, gender, ancestry]).astype(np.float32)[None]
        for i, activation in enumerate(d["activations"]):
            x = x @ d[f"kernel_{i}"] + d[f"bias_{i}"]
            name = activation.decode() if isinstance(activation, bytes) else str(activation)
            if name == "relu":
                x = np.maximum(x, 0)
    with np.load(CACHE / "gnm_head.npz", allow_pickle=False) as z:
        names = [str(n) for n in z["identity_names"]]
    return dict(zip(names, x[0].tolist()))


def landmarks(positions: np.ndarray) -> np.ndarray:
    """The 68 sparse facial landmarks on a vertex array."""
    rows = np.loadtxt(CACHE / "head_sparse_68.txt")
    idx, w = rows[:, 0::2].astype(int), rows[:, 1::2]
    return np.einsum("lk,lkd->ld", w, positions[idx]) / w.sum(1, keepdims=True)
