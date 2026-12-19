"""Clean-room distillation primitives (training-time only; nothing here ships at runtime).

* ``VhaReparamAdapter``  - Virtual-Q subgroup-sharing output mixing for a square ``nn.Linear``:
  ``M = blockdiag_g(I + clip(U_g V_g^T))`` with spectral norm of each residual clipped to ``delta`` (Weyl bound:
  singular values of ``M`` stay in ``[1-delta, 1+delta]``). It is absorbed into the linear weight in FP64
  (``W <- M W``, ``b <- M b``) so the runtime has ZERO adapter parameters.
* ``PostmixVhaAdapter`` - the same idea on the hidden axis in front of ``fc2`` (``W2 <- W2 M``).
* FlashMask-3 style shared-prefix helpers: a BATTLE/MOVE pair shares one ``<obs>`` prefix; the loss of a tree is
  normalised so a prefix-heavy scenario cannot outweigh a single-branch one.
* ``export_safetensors_f32`` - FP32-only export with finite checks and round-trip verification.
"""
from __future__ import annotations

import sys
from pathlib import Path
from typing import Dict, List, Sequence

import numpy as np
import torch
from torch import nn

sys.path.insert(0, str(Path(__file__).resolve().parent))
import shard_io as S  # noqa: E402

TIER_WEIGHTS = {"normal": 1.0, "trap": 2.0, "polarity": 2.5, "softlock": 3.0}


def _power_spectral_norm(a: torch.Tensor, iters: int = 6) -> torch.Tensor:
    """Batched power iteration for DirectML, where SVD falls back to CPU."""
    g, n, _ = a.shape
    u = torch.ones(g, n, 1, device=a.device, dtype=a.dtype)
    u = u / u.norm(dim=1, keepdim=True).clamp_min(1e-12)
    for _ in range(iters):
        v = torch.bmm(a.transpose(1, 2), u)
        v = v / v.norm(dim=1, keepdim=True).clamp_min(1e-12)
        u = torch.bmm(a, v)
        u = u / u.norm(dim=1, keepdim=True).clamp_min(1e-12)
    return (u.transpose(1, 2) @ a @ v).reshape(g)


def _clip_spectral(delta_mat: torch.Tensor, delta: float) -> torch.Tensor:
    """Scale ``delta_mat`` (..., n, n) so its spectral norm is <= ``delta`` (differentiable)."""
    if delta_mat.device.type == "privateuseone":
        s = _power_spectral_norm(delta_mat).clamp_min(1e-12)
    else:
        s = torch.linalg.matrix_norm(delta_mat, ord=2, dim=(-2, -1)).clamp_min(1e-12)
    scale = torch.clamp(delta / s, max=1.0)
    return delta_mat * scale[..., None, None]


class _GroupMix(nn.Module):
    def __init__(self, dim: int, groups: int, rank: int, delta: float):
        super().__init__()
        if dim % groups != 0:
            raise ValueError(f"dim {dim} not divisible by groups {groups}")
        self.dim, self.groups, self.gs, self.delta = dim, groups, dim // groups, delta
        self.u = nn.Parameter(torch.randn(groups, self.gs, rank) * 0.02)
        self.v = nn.Parameter(torch.randn(groups, self.gs, rank) * 0.02)

    def matrix(self, dtype=torch.float32) -> torch.Tensor:
        res = _clip_spectral(self.u @ self.v.transpose(-1, -2), self.delta)  # [g, gs, gs]
        eye = torch.eye(self.gs, dtype=res.dtype).to(res.device)
        blocks = (eye + res).to(dtype)
        return torch.block_diag(*[blocks[i] for i in range(self.groups)])

    def min_max_singular(self) -> tuple:
        sv = torch.linalg.svdvals(self.matrix(torch.float64).detach())
        return float(sv.min()), float(sv.max())


class VhaReparamAdapter(_GroupMix):
    """Output-space mixing; ``h_kv`` groups of size dim/h_kv (Virtual-Q subgroup sharing, h_q_phys virtual heads)."""

    def __init__(self, dim: int = 768, h_kv: int = 2, h_q_phys: int = 2, delta: float = 0.15, rank: int = 4):
        super().__init__(dim, h_kv * h_q_phys, rank, delta)
        self.h_kv, self.h_q_phys = h_kv, h_q_phys

    def apply(self, linear: nn.Linear, x: torch.Tensor) -> torch.Tensor:
        m = self.matrix(x.dtype)
        w = m @ linear.weight
        b = m.matmul(linear.bias.unsqueeze(1)).squeeze(1) if linear.bias is not None else None
        return torch.nn.functional.linear(x, w, b)

    @torch.no_grad()
    def merge_into_linear_fp64(self, linear: nn.Linear) -> None:
        m = self.matrix(torch.float64)
        w = (m @ linear.weight.detach().double()).float()
        linear.weight.copy_(w)
        if linear.bias is not None:
            linear.bias.copy_((m @ linear.bias.detach().double()).float())


class PostmixVhaAdapter(_GroupMix):
    """Hidden-axis post-mix in front of ``fc2`` (``h_v`` groups); merged as ``W2 <- W2 @ M``."""

    def __init__(self, hidden: int = 2824, h_v: int = 4, post_rank: int = 2, delta: float = 0.15):
        super().__init__(hidden, h_v, post_rank, delta)
        self.h_v, self.post_rank = h_v, post_rank

    def mix(self, h: torch.Tensor) -> torch.Tensor:
        # h @ M^T would equal (M h); we merge W2 @ M, so mix = h @ M^T.
        return h @ self.matrix(h.dtype).t()

    @torch.no_grad()
    def merge_into_fc2_fp64(self, fc2: nn.Linear) -> None:
        m = self.matrix(torch.float64)
        fc2.weight.copy_((fc2.weight.detach().double() @ m).float())


# ----------------------------------------------------------------- FlashMask-3 shared-prefix helpers
def build_shared_prefix_tree_4vec(prefix_len: int, branch_lens: Sequence[int]) -> Dict[str, np.ndarray]:
    """Four column vectors (LTS, LTE, UTS, UTE) describing a shared-prefix tree flattened as
    ``[prefix | branch0 | branch1 | ...]``: branch tokens may attend the prefix and their own branch only."""
    total = prefix_len + int(sum(branch_lens))
    lts = np.zeros(total, dtype=np.int32)
    lte = np.zeros(total, dtype=np.int32)
    uts = np.zeros(total, dtype=np.int32)
    ute = np.zeros(total, dtype=np.int32)
    lts[:prefix_len] = total
    lte[:prefix_len] = total
    off = prefix_len
    for bl in branch_lens:
        # masked (not attendable) rows for key column j in this branch: rows after the branch end
        lts[off:off + bl] = off + bl
        lte[off:off + bl] = total
        off += bl
    return {"LTS": lts, "LTE": lte, "UTS": uts, "UTE": ute}


def shared_prefix_visibility(prefix_len: int, branch_lens: Sequence[int]) -> np.ndarray:
    """Dense boolean [T, T] causal visibility matrix for the same tree (reference for tests)."""
    total = prefix_len + int(sum(branch_lens))
    vis = np.zeros((total, total), dtype=bool)
    for i in range(prefix_len):
        vis[i, : i + 1] = True
    off = prefix_len
    for bl in branch_lens:
        for i in range(off, off + bl):
            vis[i, :prefix_len] = True
            vis[i, off: i + 1] = True
        off += bl
    return vis


def compute_tree_normalized_loss(losses: torch.Tensor, scenario_ids: Sequence[int], tier_weights: torch.Tensor) -> torch.Tensor:
    """Per-scenario weighted mean over its branches, then mean over scenarios."""
    sid = torch.as_tensor(np.asarray(scenario_ids), device=losses.device)
    uniq, inv = torch.unique(sid, return_inverse=True)
    num = torch.zeros(len(uniq), device=losses.device, dtype=losses.dtype).index_add(0, inv, losses * tier_weights)
    den = torch.zeros(len(uniq), device=losses.device, dtype=losses.dtype).index_add(0, inv, tier_weights)
    return (num / den.clamp_min(1e-12)).mean()


# ----------------------------------------------------------------- export
def export_safetensors_f32(state: Dict[str, torch.Tensor], out_path: Path) -> int:
    """Write an F32-only safetensors file; verify finiteness and round-trip. Returns parameter count
    (excluding ``watchdog_bounds``)."""
    tensors = {}
    for k, t in state.items():
        a = t.detach().cpu().to(torch.float32).numpy()
        if not np.isfinite(a).all():
            raise ValueError(f"non-finite values in {k}")
        tensors[k] = a
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(S.write_safetensors_f32(tensors))
    back = S.read_safetensors_f32(out_path)  # raises on any non-F32 dtype
    for k, a in tensors.items():
        if not np.array_equal(back[k], a):
            raise ValueError(f"round-trip mismatch for {k}")
    return int(sum(a.size for k, a in tensors.items() if k != "watchdog_bounds"))


def count_f16(path: Path) -> int:
    import json
    import struct
    raw = Path(path).read_bytes()
    (n,) = struct.unpack("<Q", raw[:8])
    hdr = json.loads(raw[8:8 + n].decode())
    return sum(1 for k, v in hdr.items() if k != "__metadata__" and v["dtype"] in ("F16", "BF16"))
