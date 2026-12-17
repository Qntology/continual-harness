"""0-Generation JEV Cognitive Planner HTTP service (KRAFTON/Raon-1-nano + RaonJevHead).

Clean-room loopback server (`127.0.0.1:8009`):
- `GET /health` -> service status
- `POST /plan` -> single prefill pass (0 token generation), scores `raon_jev_head_options`
  using closing-quote hidden states + `raon_jev_head.safetensors`.
"""
from __future__ import annotations

import argparse
import json
import os
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import numpy as np
import torch
from safetensors.numpy import load_file as np_load_safetensors
from transformers import AutoModel, AutoTokenizer

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE / "distill"))
from build_jev_hoenn_dataset import render_pointer_prompt  # noqa: E402
from extract_jev_raon_cache import byte_to_char_offset, find_tok_idx  # noqa: E402


class JevPlannerEngine:
    def __init__(self, model_path: Path, jev_head_path: Path, rag: bool) -> None:
        self.rag = rag
        self.lock = threading.Lock()
        torch.set_num_threads(os.cpu_count() or 4)
        self.tok = AutoTokenizer.from_pretrained(str(model_path), trust_remote_code=True, local_files_only=True)
        self.model = AutoModel.from_pretrained(
            str(model_path),
            trust_remote_code=True,
            dtype=torch.bfloat16,
            low_cpu_mem_usage=True,
            local_files_only=True,
        )
        self.model.eval()
        sd = np_load_safetensors(str(jev_head_path))
        self.q_fc1_w = sd["q_fc1.weight"].astype(np.float32)
        self.q_fc1_b = sd["q_fc1.bias"].astype(np.float32)
        self.q_fc2_w = sd["q_fc2.weight"].astype(np.float32)
        self.q_fc2_b = sd["q_fc2.bias"].astype(np.float32)
        self.k_fc1_w = sd["k_fc1.weight"].astype(np.float32)
        self.k_fc1_b = sd["k_fc1.bias"].astype(np.float32)
        self.k_fc2_w = sd["k_fc2.weight"].astype(np.float32)
        self.k_fc2_b = sd["k_fc2.bias"].astype(np.float32)
        self.scale = float(sd["logit_scale"][0])

        self.stage_hints: dict[int, str] = {}
        if self.rag:
            st_path = ROOT / "custom-rust" / "knowledge" / "05_stages" / "stages_master.json"
            if st_path.exists():
                for idx, st in enumerate(json.loads(st_path.read_text(encoding="utf-8"))):
                    cc = st.get("clear_conditions", [])
                    self.stage_hints[idx] = "; ".join(str(c) for c in cc[:2])[:140]

    def plan(self, payload: dict) -> dict:
        task = str(payload.get("task", "Select next macro subgoal"))
        facts = dict(payload.get("facts") or {})
        raw_opts = [str(o) for o in (payload.get("options") or [])]
        discovered = {str(m).upper() for m in (payload.get("discovered_maps") or [])}

        if not self.rag and discovered:
            options = []
            for o in raw_opts:
                if o.startswith("GOTO_MAP:"):
                    target = o.split(":", 1)[1].strip().upper()
                    if target in discovered:
                        options.append(o)
                else:
                    options.append(o)
            if len(options) < 2:
                options = raw_opts
        else:
            options = raw_opts
            if self.rag:
                bdg = int(facts.get("bdg", 0))
                if bdg in self.stage_hints:
                    facts["rag_hint"] = self.stage_hints[bdg]

        if len(options) < 2:
            options = ["ADVANCE_FRONTIER", "SWEEP_ROOM"]

        text, _, opt_bytes = render_pointer_prompt(task, facts, options)
        with self.lock:
            enc = self.tok(text, return_offsets_mapping=True, return_tensors="pt")
            ids = enc["input_ids"]
            offsets = [(int(s), int(e)) for (s, e) in enc["offset_mapping"][0].tolist()]
            opt_toks = [find_tok_idx(offsets, byte_to_char_offset(text, bo)) for bo in opt_bytes]
            with torch.no_grad():
                hs = self.model(input_ids=ids, use_cache=False).last_hidden_state[0].float().numpy()
        hq = hs[-1]
        ho = hs[opt_toks]
        def gelu_tanh(x):
            return 0.5 * x * (1.0 + np.tanh(np.sqrt(2.0 / np.pi) * (x + 0.044715 * (x ** 3))))
        qh = gelu_tanh(self.q_fc1_w @ hq + self.q_fc1_b)
        q = self.q_fc2_w @ qh + self.q_fc2_b
        q = q / max(float(np.linalg.norm(q)), 1e-12)
        kh = gelu_tanh(ho @ self.k_fc1_w.T + self.k_fc1_b)
        k = kh @ self.k_fc2_w.T + self.k_fc2_b
        k = k / np.maximum(np.linalg.norm(k, axis=-1, keepdims=True), 1e-12)
        logits = (k @ q) * self.scale
        logits = logits - np.max(logits)
        exps = np.exp(logits)
        probs = (exps / np.sum(exps)).tolist()
        best_i = int(np.argmax(probs))
        return {
            "selected_option": options[best_i],
            "selected_idx": best_i,
            "confidence": float(probs[best_i]),
            "probs": [round(float(p), 6) for p in probs],
            "plane": "cognitive",
        }


def make_handler(engine: JevPlannerEngine):
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, fmt, *args):
            pass

        def _send(self, code: int, obj: dict):
            body = json.dumps(obj, ensure_ascii=False).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            if self.path == "/health":
                self._send(200, {"status": "ok", "mode": "jev-0gen", "rag": engine.rag, "jev_head_loaded": True})
            else:
                self._send(404, {"error": "not found"})

        def do_POST(self):
            if self.path != "/plan":
                self._send(404, {"error": "not found"})
                return
            try:
                ln = int(self.headers.get("Content-Length", "0"))
                payload = json.loads(self.rfile.read(ln).decode("utf-8"))
                self._send(200, engine.plan(payload))
            except Exception as exc:
                self._send(503, {"error": str(exc), "plane": "rule_fallback"})

    return Handler


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--host", default="127.0.0.1")
    ap.add_argument("--port", type=int, default=8009)
    ap.add_argument("--rag", choices=["off", "on"], default="off")
    ap.add_argument("--model", type=Path, default=Path(r"C:\Users\lp\.cache\raon-1-nano-local"))
    ap.add_argument("--jev-head", type=Path, default=ROOT / "custom-rust" / "models" / "raon_jev_head.safetensors")
    a = ap.parse_args()

    engine = JevPlannerEngine(a.model, a.jev_head, rag=(a.rag == "on"))
    srv = ThreadingHTTPServer((a.host, a.port), make_handler(engine))
    print(f"cognitive_planner listening on http://{a.host}:{a.port} (jev-0gen, rag={a.rag})", flush=True)
    srv.serve_forever()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
