# Headless Failure Postmortem Protocol

## 목적

실패했거나 정체된 스테이지를 "운이 나빴다"로 넘기지 않고, 재현 가능한 증거와
최소 수정으로 바꾸는 반복 개선 절차다. 최종 50x 검증은 항상 clean harness로
수행하며, 이 문서의 직접 에뮬레이터/RAM/세이브 상태 도구는 **개발용 부검에만**
사용한다.

## 금지 사항

- 최종 클리어 증거에 Fly, RAM 쓰기, 좌표/맵/NPC 하드코딩, 강제 워프를 쓰지 않는다.
- 부검용 상태를 최종 검증 시작 상태로 섞지 않는다.
- 원인 확인 없이 파라미터만 바꾸거나 클리어 카운트만 초기화하지 않는다.
- 모델 후보가 학습 중이거나 model set이 frozen 되기 전에 최종 검증을 시작하지 않는다.

## 트리거

다음 중 하나면 **리뷰 기록에 `decision=stop`을 쓰고 즉시 실행 중인 해당 스테이지(또는 공유 원인이면 그룹)를 중단한 뒤 부검을 시작한다.** 트리거가 난 뒤 `continue` 리뷰를 추가로 쌓지 않는다.

1. **3-strike 무진전:** 같은 스테이지가 3회 연속 1분 리뷰에서 meaningful progress를 만들지 못한다. `step_number`/action 수 증가, 이미 방문한 집·마을 재방문, 같은 타일 sidestep은 progress가 아니다.
2. **맵 반복:** 같은 맵 쌍을 3회 이상 왕복하거나, 새 진전 없이 같은 집/마을 군집을 3회 이상 재방문한다.
3. **로컬 루프:** 같은 타일/소지역에서 2회 연속 1분 리뷰 동안 상태 변화가 없거나, 같은 action이 지배적이거나, `goal=None`/`STALL_DIAG`가 회복 없이 반복된다.
4. `step_number` 또는 action/trace가 90초 이상 증가하지 않는다(인프라 확인 1회 후 회복 없으면 중단).
5. `stage_*.json`이 `passed=false`로 끝난다.
6. 배지/파티/레벨/퀘스트 플래그/아이템/돈이 변하지 않는데 행동만 반복된다.
7. JEV, tracer, 서버, UI 분류, 전투/메뉴 중 한 계층이 비정상이다.
8. 런타임 수정으로 기존 클리어 증거를 무효화해야 한다. 기존 클리어 보존을 위해 중단을 미루지 않는다.

### Meaningful progress 기준

- 인정: 새 배지/챔피언, 현재 run에서 **처음 방문하는** 맵/체크포인트, 파티/레벨업/진화/의미 있는 회복, key item/퀘스트 플래그/진행 아이템·돈 변화, 실제 배틀 승리, RAM/시각 증거가 있는 실제 대화·컷신 진행.
- 불인정: `step_number`·action 수·스냅샷 시각 증가, 이미 방문한 집/마을/맵 쌍 재방문, 같은 타일 이동·sidestep, 같은 메뉴/대화 A/B 반복, 근거 없는 `step/state advancing`.

## 1. 증거 보존

트리거가 발생하면 먼저 해당 스테이지 프로세스(또는 공유 원인이면 그룹 전체)를 중단하고,
`pokemon-emerald-rust/reports/postmortems/<timestamp>_<stage>_<signature>/`를 만들어 다음을 저장한다.

- 현재 세이브 상태와 milestone JSON (`/save_state`, 개발용)
- 현재 `/state` JSON과 스크린샷
- `stage_*.log`, `stage_*_trace.jsonl`의 tail과 전체 사본
- `stage_*.json`, `stage_clear_counts.json`, frozen manifest
- binary/manifest SHA-256, 프로세스 목록, JEV health
- 최근 200개 action, 위치 분포, 맵 전환 이력, `COG_PLAN`/`STALL_DIAG`
- `trace_age`, `step_number` 변화, 파티/HP/PP/돈/배지/전투/대화 상태

## 2. 실패 서명 분류

| 계층 | 대표 서명 | 확인 방법 |
|---|---|---|
| 인프라 | 프로세스는 살아 있으나 action 정지, JEV 무응답, tracer 종료 | 프로세스/health/py-spy/native dump |
| HTTP/전송 | 서버는 응답하는데 특정 연결만 정지 | 요청 시퀀스, 소켓 상태, 재시도 로그 |
| 시각/대화 | RAM 대화는 비었는데 화면 하단 박스만 반복 | 스크린샷 특징, UI head, `has_dl` |
| 워프/맵 | 같은 두 맵 왕복, 특정 방향만 막힘, 1F↔2F 반복 | 맵 전환 이력, warp 좌표, 접근 방향 |
| 계획/SDS | JEV 목표는 맞지만 로컬 목표가 다른 곳을 선택 | `COG_PLAN`, macro target, SDS 후보 |
| 전투/메뉴 | 같은 기술/메뉴 입력 반복, HP/PP만 소모 | 전투 상태, PP, 메뉴 후보 |
| 검증 프로토콜 | 클리어 후 런타임 변경, 증거 누락 | manifest/binary hash, counts, ledger |

## 3. 최소 재현

1. 보존한 세이브 상태를 별도 개발 포트에 로드한다.
2. `tools/dev_fast_play.py`로 실제 버튼/짧은 `--goto`를 시험한다.
   - 이 도구는 RAM을 읽기만 하며, 쓰기/Fly/강제 워프를 하지 않는다.
3. 필요하면 짧은 `stage-run --max-iters`로 같은 서명이 재현되는지 확인한다.
4. 재현이 안 되면 상태/시드/타이밍 차이를 기록하고, 추측 수정을 하지 않는다.

## 4. 원인 가설과 최소 수정

- 가설은 하나만 세우고, 그 가설을 반증할 수 있는 증거를 먼저 적는다.
- 맵 이름/NPC/좌표 하드코딩 대신 일반 규칙을 수정한다.
- 가능하면 순수 함수/회귀 테스트를 추가한다.
- 수정 범위를 넘는 리팩터링이나 모델 재학습은 별도 작업으로 분리한다.
- 런타임이 바뀌면 기존 클리어는 무효다. 카운트를 0으로 되돌리고
  binary/manifest를 다시 freeze한 뒤 그룹을 재시작한다.
- 변경 이유와 무효화 사실을 사용자에게 먼저 보고한다.

## 5. 검증 순서

1. `cargo fmt`
2. `cargo test -p pp-app`
3. `cargo test -p pp-model`
4. `cargo test -p pp-app --release`
5. `cargo build --release`
6. 보존 상태로 targeted replay를 통과시킨다.
7. binary/manifest를 freeze하고 clear counts를 확인한다.
8. clean 50x 그룹을 재시작하고 1분 스냅숏/1분 리뷰를 재개한다.

## 6. 기록

부검마다 아래를 남긴다.

- `postmortem.json`: 실패 서명, 계층, 가설, 증거, 재현 명령, 수정 파일,
  테스트 결과, binary/manifest hash, 재검증 결과
- `README.md`: 사람이 읽는 요약과 남은 위험
- `pokemon-emerald-rust/reports/model_improvement_ledger.jsonl`: 변경 이력
- `pokemon-emerald-rust/reports/parallel/manual_reviews.jsonl`: 다층 리뷰와 의사결정

### postmortem.json 템플릿

```json
{
  "ts": "ISO-8601",
  "stage": "stage_01",
  "signature": "short_machine_readable_name",
  "layer": "infra|transport|vision_dialog|warp_map|planning_sds|battle_menu|protocol",
  "trigger": "what was observed",
  "evidence": ["paths to logs, traces, states, screenshots"],
  "hypothesis": "single falsifiable cause",
  "reproduction": ["commands"],
  "fix": ["files and general rule changed"],
  "tests": {"debug": "", "release": "", "pp_model": "", "replay": ""},
  "binary_sha256": "",
  "manifest_sha256": "",
  "counts_reset": false,
  "validation_result": "pending|passed|failed",
  "follow_up": []
}
```

## 7. 반복 개선 루프

`감지 -> 증거 보존 -> 분류 -> 최소 재현 -> 단일 가설 -> 일반 수정 ->
회귀 테스트 -> targeted replay -> refreeze/restart -> 50x 검증 -> ledger 기록`

같은 서명이 두 번 나오면 새 부검을 열지 말고 기존 부검의 `follow_up`에 연결한다.
세 번 나오면 해당 계층의 구조적 수정이나 모델 재학습 후보로 승격한다.

## 현재까지 적용 사례

- `transition_settle_visual_only_dialog`: 무행동 루프를 RAM 기반 대화 증거로 제한
- `warp_alternate_neighbor_approach`: 방향성 계단 워프의 측면 접근 추가
- `entry_warp_cooldown`: 1F/2F 워프 핑퐁을 12-step 진입 쿨다운으로 차단
- `tracer_transient_error_retry`: 일시적 네트워크 오류로 증거 스트림이 끊기지 않게 수정
