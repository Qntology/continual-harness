#!/usr/bin/env python3
"""Exact orthogonal-nullspace residual adapter primitives (W2).

This is the small, framework-free reference implementation used by the
per-slice distillation work.  A shared base ``W_base`` is frozen; a low-rank
residual ``B @ A`` may only act on the orthogonal complement of the anchor
subspace ``span(Q_anchor)``::

    W_adapted = W_base + alpha * B @ A @ (I - Q Q^T)

For every anchor state ``z`` in ``span(Q_anchor)`` the projection is zero, so
the anchor logits are preserved exactly (up to floating-point rounding) before
any KL penalty is applied.  New-slice states outside the anchor span can still
move.  This is the anchor-preservation invariant required by Phase 3.5; it is
not a trained adapter and this module never writes model files.
"""
from __future__ import annotations

import argparse
import json

import numpy as np


def orthonormal_basis(anchors: np.ndarray, *, rtol: float = 1e-7) -> np.ndarray:
    """Return an orthonormal column basis ``Q`` (d x r) for anchor states."""
    a = np.asarray(anchors, dtype=np.float64)
    if a.ndim != 2:
        raise ValueError(f"anchors must be 2-D, got shape {a.shape}")
    if a.shape[0] == 0:
        return np.zeros((a.shape[1], 0), dtype=np.float64)
    _, s, vt = np.linalg.svd(a, full_matrices=False)
    if s.size == 0 or s[0] <= 0.0:
        return np.zeros((a.shape[1], 0), dtype=np.float64)
    keep = s > float(rtol) * s[0]
    return vt[keep].T.copy()


def nullspace_component(x: np.ndarray, q: np.ndarray) -> np.ndarray:
    """Project states ``x`` (..., d) onto the orthogonal complement of Q."""
    xx = np.asarray(x, dtype=np.float64)
    qq = np.asarray(q, dtype=np.float64)
    if qq.ndim != 2 or qq.shape[0] != xx.shape[-1]:
        raise ValueError(f"shape mismatch: x={xx.shape}, q={qq.shape}")
    return xx - (xx @ qq) @ qq.T


def compose_orthogonal_residual(
    w_base: np.ndarray,
    b: np.ndarray,
    a: np.ndarray,
    q: np.ndarray,
    *,
    alpha: float = 1.0,
) -> np.ndarray:
    """Return ``W_base + alpha * B A P_perp`` with exact anchor preservation."""
    wb = np.asarray(w_base, dtype=np.float64)
    bb = np.asarray(b, dtype=np.float64)
    aa = np.asarray(a, dtype=np.float64)
    qq = np.asarray(q, dtype=np.float64)
    if wb.ndim != 2:
        raise ValueError(f"w_base must be 2-D, got {wb.shape}")
    out_dim, in_dim = wb.shape
    if qq.ndim != 2 or qq.shape[0] != in_dim:
        raise ValueError(f"q shape {qq.shape} incompatible with w_base {wb.shape}")
    if bb.ndim != 2 or bb.shape[0] != out_dim:
        raise ValueError(f"b shape {bb.shape} incompatible with w_base {wb.shape}")
    if aa.ndim != 2 or aa.shape != (bb.shape[1], in_dim):
        raise ValueError(f"a shape {aa.shape} incompatible with b {bb.shape} and input dim {in_dim}")
    # P_perp is symmetric: A (I - Q Q^T) = A - (A Q) Q^T.
    a_null = aa - (aa @ qq) @ qq.T
    return wb + float(alpha) * (bb @ a_null)


def anchor_kl_penalty(
    base_logits: np.ndarray,
    adapted_logits: np.ndarray,
    *,
    temperature: float = 1.0,
) -> float:
    """Mean KL(softmax(base/T) || softmax(adapted/T)) over anchor rows."""
    b = np.asarray(base_logits, dtype=np.float64) / float(temperature)
    c = np.asarray(adapted_logits, dtype=np.float64) / float(temperature)
    if b.shape != c.shape or b.ndim != 2:
        raise ValueError(f"logit shape mismatch: {b.shape} vs {c.shape}")
    b = b - b.max(axis=1, keepdims=True)
    c = c - c.max(axis=1, keepdims=True)
    log_p = b - np.log(np.exp(b).sum(axis=1, keepdims=True))
    log_q = c - np.log(np.exp(c).sum(axis=1, keepdims=True))
    p = np.exp(log_p)
    return float((p * (log_p - log_q)).sum(axis=1).mean())


def _self_test() -> int:
    rng = np.random.default_rng(20260501)
    # Rank-8 anchors embedded in a 16-d state space, so a real nullspace exists.
    basis = rng.normal(size=(8, 16))
    anchors = rng.normal(size=(40, 8)) @ basis
    q = orthonormal_basis(anchors)
    assert q.shape == (16, 8), q.shape
    assert np.allclose(q.T @ q, np.eye(8), atol=1e-10)
    proj = nullspace_component(anchors, q)
    assert float(np.max(np.abs(proj))) < 1e-9, float(np.max(np.abs(proj)))

    w_base = rng.normal(size=(5, 16))
    b = rng.normal(size=(5, 2))
    a = rng.normal(size=(2, 16))
    w_ad = compose_orthogonal_residual(w_base, b, a, q, alpha=1.0)
    base_anchor_logits = anchors @ w_base.T
    ad_anchor_logits = anchors @ w_ad.T
    max_diff = float(np.max(np.abs(base_anchor_logits - ad_anchor_logits)))
    assert max_diff < 1e-9, max_diff
    assert anchor_kl_penalty(base_anchor_logits, ad_anchor_logits) < 1e-12

    off_anchor = rng.normal(size=(4, 16))
    off_diff = float(np.max(np.abs(off_anchor @ (w_ad - w_base).T)))
    assert off_diff > 1e-6, "nullspace adapter must be able to change new states"

    same = compose_orthogonal_residual(w_base, b, a, q, alpha=0.0)
    assert np.array_equal(same, w_base)
    print(json.dumps({"self_test": "ok", "anchor_max_logit_diff": max_diff, "off_anchor_change": off_diff}))
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args(argv)
    if a.self_test:
        return _self_test()
    ap.print_help()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
