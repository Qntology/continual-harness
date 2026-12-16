"""Offline clean-room tooling: bit-compatible Python writer for the Rust `pp-shard` codecs.

No torch / pickle: F32-only safetensors are written by hand (header JSON + raw little-endian bytes).
Layout mirrors premium-discount-distill shards (v2, 32-byte aligned sections):
  GDT1: 32B hdr  | entries (role u8, mode u8, pad2, cohesion f32, key_hash u64, vec f32*dim)
  GDG2: 64B hdr  | rms f32*n | q8 (34B blocks) | legibility u8*n | y_global bf16*768   (tap_dim @ hdr[42:44])
  GDR1: 32B hdr  | crops of 1580B
"""
from __future__ import annotations

import json
import math
import struct
from typing import List, Sequence, Tuple

import numpy as np

SHARD_VERSION = 2
ALIGN = 32
FULL_DIM = 768
RAON_TAP_DIM = 1536
IN_DIM = 1536
OUT_DIM = 768
MRL_DIM = 256
GDR1_CROP_BYTES = 16 + 1 + 3 + FULL_DIM * 2 + 4 + 16 + 4  # 1580


def _pad32(n: int) -> int:
    return (ALIGN - n % ALIGN) % ALIGN


def _aligned(data: bytes) -> bytes:
    return data + b"\x00" * _pad32(len(data))


def f32_bits(a: Sequence[float]) -> List[int]:
    return np.asarray(a, dtype=np.float32).view(np.uint32).tolist()


def bits_f32(bits: Sequence[int]) -> np.ndarray:
    return np.asarray(bits, dtype=np.uint32).view(np.float32)


def unit_64(v: np.ndarray) -> np.ndarray:
    """Sequential F64 norm (matches the Rust loop order), result cast to f32."""
    s = 0.0
    for x in v.astype(np.float32).tolist():
        s += float(x) * float(x)
    norm = math.sqrt(s)
    if norm > 1e-12 and math.isfinite(norm):
        inv = 1.0 / norm
        return np.array([float(np.float32(x)) * inv for x in v.astype(np.float32).tolist()], dtype=np.float64).astype(np.float32)
    return v.astype(np.float32)


def bf16_bits(v: np.ndarray) -> np.ndarray:
    """f32 -> bf16 with round-to-nearest-even (same as the `half` crate)."""
    b = np.ascontiguousarray(v.astype(np.float32)).view(np.uint32)
    rounded = (b + np.uint32(0x7FFF) + ((b >> np.uint32(16)) & np.uint32(1))) >> np.uint32(16)
    return rounded.astype(np.uint16)


def encode_unit_rms_q8_0(h: np.ndarray) -> Tuple[np.float32, bytes]:
    dim = len(h)
    assert dim % 32 == 0
    s = 0.0
    hl = h.astype(np.float32).tolist()
    for x in hl:
        s += float(x) * float(x)
    r = math.sqrt(s / dim + 1e-12)
    raw_rms = np.float32(r)
    inv_r = 1.0 / max(float(raw_rms), 1e-12)
    out = bytearray()
    for b in range(dim // 32):
        u = np.array([np.float32(float(x) * inv_r) for x in hl[b * 32:(b + 1) * 32]], dtype=np.float32)
        amax = np.float32(np.max(np.abs(u)))
        d = np.float32(amax / np.float32(127.0)) if amax > 0 else np.float32(0.0)
        d16 = np.float16(d)
        d_eff = np.float32(d16)
        out += struct.pack("<H", int(np.asarray(d16).view(np.uint16)))
        inv_d = np.float32(np.float32(1.0) / d_eff) if d_eff > 0 else np.float32(0.0)
        x = (u * inv_d).astype(np.float32)
        q = np.sign(x) * np.floor(np.abs(x) + np.float32(0.5))  # round half away from zero
        q = np.clip(q, -127, 127).astype(np.int8)
        out += q.tobytes()
    return raw_rms, bytes(out)


def decode_unit_rms_q8_0(raw_rms: float, q8: bytes, dim: int) -> np.ndarray:
    out = np.zeros(dim, dtype=np.float32)
    for b in range(dim // 32):
        blk = q8[b * 34:(b + 1) * 34]
        d = float(np.frombuffer(blk[:2], dtype=np.float16)[0])
        out[b * 32:(b + 1) * 32] = np.frombuffer(blk[2:], dtype=np.int8).astype(np.float32) * np.float32(raw_rms * d)
    return out


# ------------------------------------------------------------------ GDT1
def write_gdt1(entries: List[dict], dim: int = FULL_DIM) -> bytes:
    hdr = bytearray(32)
    hdr[0:4] = b"GDT1"
    hdr[4:8] = struct.pack("<I", SHARD_VERSION)
    hdr[8:12] = struct.pack("<I", len(entries))
    hdr[12:14] = struct.pack("<H", dim)
    body = bytearray()
    for e in entries:
        assert 0 <= e["mode_group"] <= 7
        v = unit_64(bits_f32(e["vec_bits"]))
        assert len(v) == dim
        body += struct.pack("<BBxx", e["role_id"], e["mode_group"])
        body += struct.pack("<I", e["cohesion_bits"])
        body += struct.pack("<Q", e["key_hash"])
        body += v.astype("<f4").tobytes()
    return bytes(hdr) + _aligned(bytes(body))


# ------------------------------------------------------------------ GDG2
def write_gdg2(rec: dict) -> bytes:
    dim = rec["tap_dim"]
    gh, gw = rec["grid_h"], rec["grid_w"]
    n = gh * gw
    rms = bytearray()
    q8 = bytearray()
    for p in range(n):
        r, q = encode_unit_rms_q8_0(bits_f32(rec["taps_bits"][p]))
        rms += struct.pack("<f", float(r))
        q8 += q
    hdr = bytearray(64)
    hdr[0:4] = b"GDG2"
    hdr[4:8] = struct.pack("<I", SHARD_VERSION)
    hdr[8:16] = struct.pack("<Q", rec["doc_id_hash"])
    hdr[16:24] = struct.pack("<Q", rec["vision_plan_hash"])
    hdr[24] = rec["domain_tag"]
    hdr[25] = 0
    hdr[26:28] = struct.pack("<H", gh)
    hdr[28:30] = struct.pack("<H", gw)
    hdr[30:34] = struct.pack("<I", rec["orig_w"])
    hdr[34:38] = struct.pack("<I", rec["orig_h"])
    hdr[38:42] = struct.pack("<I", n)
    hdr[42:44] = struct.pack("<H", dim)
    y = bf16_bits(unit_64(bits_f32(rec["y_bits"]))).astype("<u2").tobytes()
    return bytes(hdr) + _aligned(bytes(rms)) + _aligned(bytes(q8)) + _aligned(bytes(rec["legibility"])) + _aligned(y)


# ------------------------------------------------------------------ GDR1
def write_gdr1(rec: dict) -> bytes:
    hdr = bytearray(32)
    hdr[0:4] = b"GDR1"
    hdr[4:8] = struct.pack("<I", SHARD_VERSION)
    hdr[8:16] = struct.pack("<Q", rec["doc_id_hash"])
    hdr[16:18] = struct.pack("<H", len(rec["crops"]))
    body = bytearray()
    for c in rec["crops"]:
        body += struct.pack("<4I", *c["bbox_px"])
        body += struct.pack("<B3x", c["role_kind"])
        body += bf16_bits(unit_64(bits_f32(c["y_bits"]))).astype("<u2").tobytes()
        body += struct.pack("<I", c["pos_phrase_id"])
        body += struct.pack("<4I", *c["hard_neg_phrase_ids"])
        body += bytes(c["neg_kinds"])
    assert len(body) == len(rec["crops"]) * GDR1_CROP_BYTES
    return bytes(hdr) + _aligned(bytes(body))


# ------------------------------------------------------------------ safetensors (F32 only)
def write_safetensors_f32(tensors: dict) -> bytes:
    header = {}
    offset = 0
    blobs = []
    for name in sorted(tensors):
        a = np.ascontiguousarray(tensors[name].astype("<f4"))
        header[name] = {"dtype": "F32", "shape": list(a.shape), "data_offsets": [offset, offset + a.nbytes]}
        offset += a.nbytes
        blobs.append(a.tobytes())
    hb = json.dumps(header, separators=(",", ":")).encode()
    hb += b" " * ((8 - len(hb) % 8) % 8)
    return struct.pack("<Q", len(hb)) + hb + b"".join(blobs)


# ------------------------------------------------------------------ metric head reference
def gelu_tanh(x: np.ndarray) -> np.ndarray:
    x = x.astype(np.float64)
    return (0.5 * x * (1.0 + np.tanh(0.7978845608028654 * (x + 0.044715 * x ** 3)))).astype(np.float32)


def _unit(v: np.ndarray) -> np.ndarray:
    v = v.astype(np.float64)
    n = np.sqrt((v * v).sum())
    return (v / n).astype(np.float32) if n > 1e-12 else v.astype(np.float32)


def rms_norm_f32(x: np.ndarray, weight: np.ndarray, eps: float = 1e-6) -> np.ndarray:
    """Matches Rust `pp-model::rms_norm_f32`: mean-square in f64, scale + multiply in f32."""
    x = x.astype(np.float32)
    ms = float(np.mean(x.astype(np.float64) ** 2))
    inv = np.float32(1.0) / np.sqrt(np.float32(ms) + np.float32(eps))
    return ((x * inv) * weight.astype(np.float32)).astype(np.float32)


def read_safetensors_f32(path) -> dict:
    """Read an F32-only safetensors file; any other dtype (FP16/BF16/...) is an error."""
    raw = open(path, "rb").read()
    (n,) = struct.unpack("<Q", raw[:8])
    header = json.loads(raw[8:8 + n].decode())
    base = 8 + n
    out = {}
    for name, meta in header.items():
        if name == "__metadata__":
            continue
        if meta["dtype"] != "F32":
            raise ValueError(f"tensor {name} dtype {meta['dtype']} is not F32 (FP16/BF16 forbidden)")
        s, e = meta["data_offsets"]
        out[name] = np.frombuffer(raw[base + s:base + e], dtype="<f4").reshape(meta["shape"]).copy()
    return out


def metric_head_forward(w: dict, tap: np.ndarray) -> np.ndarray:
    """q768 (unit) = unit(fc2(gelu_tanh(fc1(rms_norm?(tap))))) in f64 accumulation with f32 intermediates."""
    if "in_norm.weight" in w:
        tap = rms_norm_f32(tap, w["in_norm.weight"])
    h = (w["fc1.weight"].astype(np.float64) @ tap.astype(np.float64) + w["fc1.bias"].astype(np.float64)).astype(np.float32)
    h = gelu_tanh(h)
    y = (w["fc2.weight"].astype(np.float64) @ h.astype(np.float64) + w["fc2.bias"].astype(np.float64)).astype(np.float32)
    return _unit(y)


def mrl256(q768: np.ndarray) -> np.ndarray:
    return _unit(q768[:MRL_DIM])


def score_against(q: np.ndarray, keys: np.ndarray, view: str) -> List[float]:
    out = []
    for k in keys:
        if view == "mrl256":
            kk, qq = _unit(k[:MRL_DIM]), mrl256(q)
        else:
            kk, qq = _unit(k), q
        out.append(float((qq.astype(np.float64) * kk.astype(np.float64)).sum()))
    return out


# ------------------------------------------------------------------ dense patch head reference
DENSE_DIM = 768
DENSE_HEADS = 4


def _lin64(x: np.ndarray, w: np.ndarray, b=None) -> np.ndarray:
    y = x.astype(np.float64) @ w.astype(np.float64).T
    if b is not None:
        y = y + b.astype(np.float64)
    return y.astype(np.float32)


def dense_patch_head_forward(w: dict, h_tap: np.ndarray, grid: Tuple[int, int], open_cells: Sequence[int]) -> dict:
    """Reference for `pp-model::GemmaDensePatchHeadPokeUi::forward_masked` (f64 accumulate, f32 intermediates)."""
    gh, gw = grid
    cells = gh * gw
    D, HD = DENSE_DIM, DENSE_DIM // DENSE_HEADS
    h_tap = h_tap.reshape(cells, D).astype(np.float32)
    h_norm = np.stack([rms_norm_f32(h_tap[c], w["tap_norm.weight"]) for c in range(cells)])
    mask = np.zeros(cells, dtype=bool)
    if len(open_cells) == 0:
        mask[:] = True
    else:
        mask[list(open_cells)] = True
    dwk = w["dw_conv.weight"].reshape(9, D)
    dw = np.zeros((cells, D), dtype=np.float32)
    for r in range(gh):
        for c in range(gw):
            p = r * gw + c
            if not mask[p]:
                continue
            nb = [(r + dr, c + dc, (dr + 1) * 3 + (dc + 1)) for dr in (-1, 0, 1) for dc in (-1, 0, 1)
                  if 0 <= r + dr < gh and 0 <= c + dc < gw and mask[(r + dr) * gw + (c + dc)]]
            acc = np.zeros(D, dtype=np.float32)
            for nr, nc, k in nb:
                acc = (acc + dwk[k] * h_norm[nr * gw + nc]).astype(np.float32)
            scale = np.float32(9.0 / max(len(nb), 1))
            dw[p] = (acc * scale + w["dw_conv.bias"]).astype(np.float32)
    gate = (1.0 / (1.0 + np.exp(-w["local_gate"].astype(np.float64)))).astype(np.float32)
    open_idx = list(range(cells)) if len(open_cells) == 0 else list(open_cells)
    x_open = np.stack([(h_norm[p] + dw[p] * gate).astype(np.float32) for p in open_idx])
    v = _lin64(x_open, w["map.v_proj.weight"], w["map.v_proj.bias"])
    k = _lin64(x_open, w["map.k_proj.weight"], w["map.k_proj.bias"])
    m = len(open_idx)
    u_pool = np.zeros(D, dtype=np.float64)
    probe = np.zeros(m, dtype=np.float64)
    q_probe = w["map.q_probe"].reshape(DENSE_HEADS, HD).astype(np.float64)
    for h in range(DENSE_HEADS):
        sc = (k[:, h * HD:(h + 1) * HD].astype(np.float64) @ q_probe[h]) / math.sqrt(HD)
        e = np.exp(sc - sc.max())
        a = e / e.sum()
        probe += a / DENSE_HEADS
        u_pool[h * HD:(h + 1) * HD] = a @ v[:, h * HD:(h + 1) * HD].astype(np.float64)
    u_pool = u_pool.astype(np.float32)
    g_raw = _lin64(u_pool, w["map.out_proj.weight"], w["map.out_proj.bias"])
    ctx = _lin64(g_raw, w["ctx_proj.weight"])
    vp = _lin64(v, w["map.out_proj.weight"], w["map.out_proj.bias"])
    pin = (vp + ctx).astype(np.float32)
    hid = gelu_tanh(_lin64(pin, w["mlp.fc1.weight"], w["mlp.fc1.bias"]))
    m2 = _lin64(hid, w["mlp.fc2.weight"], w["mlp.fc2.bias"])
    raw = (pin + m2).astype(np.float32)
    patch = np.stack([_unit(r) for r in raw]).astype(np.float32)
    return {"patch_embeds": patch, "pooled_768": _unit(g_raw), "probe_weights": probe.astype(np.float32),
            "g_raw_norm": float(np.linalg.norm(g_raw.astype(np.float64))),
            "raw_norms": np.linalg.norm(raw.astype(np.float64), axis=1)}
