# Raon-PokePilot 제품 요구사항 문서 (PRD)

> **Historical Proposal (v0.2)** — 현재 벤치마크 런타임의 규범이 아니다. `HARNESS_ISOLATION_CONTRACT.md` 와 `pokemon-emerald-rust/SPEC_FREEZE.md` 가 이 문서를 대체한다.

> 문서 버전: 0.2  
> 작성일: 2026-12-15  
> 상태: Proposed  
> 기준 저장소: `continual-harness` commit `3cf0485`  
> 통합 원천: `../참고기획.md`, 원본 보존형 Rust 사이드카 통합 검토안, Windows 테스트 프록시 범위 정정안  
> 제품 가칭: **Raon-PokePilot**

---

## 0. 문서 목적

이 문서는 다음 세 가지를 하나의 실행 가능한 제품 요구사항으로 통합한다.

1. `참고기획.md`의 비전
   - 포켓몬 인게임 및 웹 배틀 UI를 합성 데이터로 증류한다.
   - `GemmaDensePatchHead-PokeUI`, `RaonGemmaMetricHead`, NMS 배틀, `ReflexCompiler`를 결합한다.
   - 사용자는 `[⚔️ 대전 배틀]`, `[🧭 필드 이동]` 두 버튼으로 이동·배틀·아이템·교체 루프를 수행한다.

2. 현재 `continual-harness` 소스를 보존하면서 Rust로 커스텀 영역을 개발하는 실행안
   - 원본 Python 소스는 직접 수정하지 않는다.
   - Rust는 별도 사이드카 런타임으로 개발한다.
   - 원본은 에뮬레이터 호스트·상태 오라클·회귀 기준으로 사용한다.
   - 모델+NMS 하이브리드, 안전 실행, 벤치마크, 오버레이는 Rust에서 독립적으로 검증한다.

3. 전체 PRD와 분리된 **Windows 테스트 실행 프록시 선행 트랙**
   - WSL의 Python·mGBA·에뮬레이터·테스트 로직은 그대로 둔다.
   - Windows 네이티브 mGBA 포팅이나 에뮬레이터 재구현을 하지 않는다.
   - Windows에서는 WSL 명령 실행, 경로 변환, 로그·종료 코드 전달, 선택적 localhost 중계만 담당한다.
   - 이 프록시는 본 PRD의 모델·NMS·오버레이 개발을 시작하기 전에도 독립적으로 구현·사용할 수 있다.

이 문서는 구현·테스트·산출물 판정의 기준이다. 다만 참고기획에 포함된 지연 시간, VRAM, 승률 등은 **검증된 실측값이 아니라 설계 목표**로 취급한다.

> **범위 정정:** Windows 테스트 프록시는 제품 런타임의 축소판이 아니라 테스트 편의 도구다. Windows에서 명령을 실행하는 것처럼 보여도 실제 pytest·에뮬레이터·서버 프로세스는 WSL에서 동작한다.

---

## 1. 배경 및 문제 정의

### 1.1 해결하려는 문제

포켓몬 게임과 웹 배틀 UI는 일반 데스크톱 애플리케이션과 달리 다음과 같은 특성이 있다.

- 에뮬레이터 화면은 OS 접근성 트리나 DOM이 없는 순수 픽셀 프레임버퍼다.
- 웹 배틀도 동적 캔버스 중심으로 렌더링되어 일반 UI 자동화만으로 안정적인 조작이 어렵다.
- 작은 커서, HP바, 상태이상 배지, PP 텍스트는 일반 패치 풀링에서 쉽게 희석된다.
- `PP=0`, 구애류 잠금, 기절 슬롯처럼 외형은 유사하지만 실행 불가능한 UI가 많다.
- 가방 스크롤, 해상도 변경, 배너 팝업은 고정 좌표 기반 자동화를 깨뜨린다.
- `가방 → 포켓 → 아이템 → 대상` 같은 다단계 조작을 매번 대형 VLM으로 처리하면 지연과 비용이 누적된다.
- 반대로 AI가 모든 조작을 자동 수행하면 귀중한 아이템, 테라스탈, 기술 삭제 같은 자원을 의도치 않게 소모할 수 있다.

### 1.2 제품 가설

다음 세 계층을 분리하면 2버튼 자동화가 가능하다.

1. **시각 UI 인코더**
   - 화면 종류, UI 슬롯, 정규화 좌표, `768d` 특징을 추출한다.

2. **NMS + 메트릭 결정 코어**
   - NMS가 후보를 정제하고, 모델이 버튼별 의미·전술 점수를 계산한다.
   - 대형 결정 모델은 경합 상황에서만 호출한다.

3. **결정론적 매크로·안전 런타임**
   - 검증된 `ActionSlotPlan`만 실행한다.
   - 화면 밀림, 무효 클릭, 암전, 포커스 탈취 시 즉시 중단한다.

### 1.3 현재 저장소와의 관계

현재 `continual-harness`는 다음을 제공한다.

- Emerald용 mGBA 래퍼
- Red용 PyBoy 래퍼
- FastAPI 기반 상태·액션·프레임 API
- 메모리 기반 파티·아이템·맵 상태
- Porymap 및 A* 경로 탐색
- 상태 파일과 회귀 테스트
- VLM 기반 Continual Harness 및 스캐폴드 실험

반면 다음은 제공하지 않는다.

- Rust/Cargo 워크스페이스
- Candle 추론 런타임
- `GDT1/GDG2/GDR1` 코덱과 산출물
- 합성 UI 렌더러
- 문서에 명시된 두 증류 헤드
- NMS 배틀 엔진, `StickyNumberer`, `ReflexCompiler`
- 2버튼 오버레이, Win32 스포트라이트, WebRTC 패드
- DXGI/WDDM 스케줄러
- `gate-report/1` 및 G1~G6 구현

따라서 본 제품은 **원본의 확장 패치가 아니라 원본과 공존하는 신규 Rust 제품**으로 개발한다.

---

## 2. 제품 비전 및 목표

### 2.1 비전

> 플레이어는 두 개의 고수준 의도 버튼만 선택하고, 시스템은 검증된 시각 그라운딩과 안전한 매크로를 통해 게임 조작을 대행한다.

### 2.2 제품 목표

| ID | 목표 |
|---|---|
| G-00 | 전체 PRD와 독립적으로, Windows에서 WSL 테스트를 실행하고 결과를 확인할 수 있는 얇은 프록시를 제공한다. |
| G-01 | `[⚔️ 대전 배틀]`과 `[🧭 필드 이동]` 두 버튼으로 이동·교전·포획·회복·교체·대화 진행을 통합한다. |
| G-02 | 모델은 후보 평가에 집중시키고, 실제 입력은 검증된 UI 후보와 매크로만 통해 실행한다. |
| G-03 | NMS는 공간 후보와 전술 후보를 구분해 중복 제거와 슬롯 배정을 수행한다. |
| G-04 | 명확한 선택은 Reflex 경로로 즉시 처리하고, 경합 선택만 대형 모델에 위임한다. |
| G-05 | 실행 전 미리보기와 실행 후 검증을 제공해 사용자의 전략 주도권을 유지한다. |
| G-06 | 원본 Python 소스를 수정하지 않고 Rust 사이드카로 기능을 개발한다. |
| G-07 | 학습·평가 시드와 산출물을 분리하고, 재현 가능한 벤치마크로 승격 여부를 결정한다. |
| G-08 | Windows RX 6600 8GB 환경을 1차 하드웨어 대상으로 하되, CPU 및 대체 GPU 백엔드를 유지한다. |

### 2.3 비목표

초기 범위에서 다음은 목표로 하지 않는다.

- `continual-harness`의 전면 Rust 재작성
- mGBA/PyBoy를 첫 단계부터 순수 Rust 에뮬레이터로 대체
- 모든 기능을 순수 Rust 학습 프레임워크로 구현
- 대형 VLM을 매 프레임 호출하는 구조
- 모델이 생성한 임의 좌표를 검증 없이 클릭하는 구조
- LLM의 주관적 평가를 합격 기준으로 사용하는 벤치마크
- 원본 `stream.html`을 최종 제품 UI로 재사용
- 상용 ROM 그래픽·폰트·스프라이트를 학습 산출물에 포함
- 초기부터 모바일 P2P와 모든 데스크톱 기능을 동시 출시
- Windows 테스트 프록시를 네이티브 Windows 에뮬레이터나 제품 런타임으로 개발
- 프록시를 이유로 WSL 내부 Python·mGBA·테스트 코드를 수정

---

## 3. 대상 사용자 및 핵심 사용 사례

### 3.1 대상 사용자

| 사용자 | 요구 |
|---|---|
| 반복 배틀·파밍 플레이어 | 단순 조작 자동화, 빠른 전투 반복 |
| 스피드러너 | 고스트 경로, 이동·회복·도주 최적화, 단축 실행 |
| 접근성 보조 사용자 | 큰 버튼, 스포트라이트, 음성 안내, 포커스 비탈취 |
| 전략 중심 플레이어 | 추천 수를 미리 보고 Top-3 대안을 선택 |
| 연구·개발자 | 동일 시드 재현, Python/Rust parity, 모델·NMS 독립 평가 |

### 3.2 핵심 사용 사례

1. **야생 배틀 반복**
   - `[대전 배틀]`: 유효타 또는 포획 시퀀스 실행
   - `[필드 이동]`: 도주 또는 안전 교체

2. **트레이너·보스 배틀**
   - 공격, 교체, 회복, 방어 중 버튼별 최우선 후보 제시
   - 위험 자원은 실행 전 확인

3. **필드 이동과 아이템 습득**
   - 출구·아이템 볼·회복 지점을 후보로 제시
   - A* 도달성 검사 후 이동

4. **가방 오프스크린 아이템 사용**
   - 인벤토리 원장에는 있으나 현재 화면에 없는 아이템을 인지
   - 사전 스크롤 후 대상 선택까지 매크로 실행

5. **레이아웃 밀림 대응**
   - 배너나 모달로 좌표가 바뀌면 클릭하지 않고 재조준

6. **추천 대안 선택**
   - 버튼을 `350ms` 길게 눌러 Top-2/Top-3 후보로 전환

---

## 4. 범위 및 릴리스 구분

### 4.1 T0: Windows 테스트 실행 프록시 — 독립 선행 트랙

T0는 MVP-A보다 먼저 수행할 수 있는 **테스트 인프라 작업**이다. 전체 PRD의 Rust 런타임, 모델, NMS, 오버레이와 무관하게 완료할 수 있다.

- WSL의 Python·mGBA·ROM·테스트 코드는 그대로 유지
- Windows에서 WSL 테스트를 한 번의 명령으로 실행
- 테스트 로그와 종료 코드를 Windows 콘솔에 그대로 전달
- WSL 서버를 Windows 브라우저에서 확인할 수 있는 선택적 localhost 중계
- PowerShell 스크립트로 먼저 구현하고, 필요 시 Rust 또는 C# 단일 실행 파일로 포장
- 네이티브 Windows 에뮬레이터, 프레임 캡처, 메모리 리더, 버튼 입력기는 구현하지 않음

### 4.2 MVP-A: 결정론적 수직 절편

- 원본 무수정 HTTP/WebSocket 브리지
- 프레임 수신·녹화·재생
- strict 버튼 입력과 액션 완료 추적
- `ScreenKind` 기반 상태 모델
- 기본 UI 후보 표현과 NMS 두 모드
- 2버튼 `Notified → Armed → Executed` 상태기계
- `ActionSlotPlan`과 안전 인터록
- 합성 가방·레이아웃 밀림 테스트
- CPU 전용 벤치마크와 `gate-report/1` 초안

이 단계에서는 학습 모델이 없어도 규칙·NMS·모의 점수화 백엔드로 전체 흐름을 검증한다.

### 4.3 MVP-B: 모델+NMS 하이브리드

- `GDT1/GDG2/GDR1` 코덱
- `GemmaDensePatchHead-PokeUI` 추론 인터페이스
- `RaonGemmaMetricHead`의 `q₇₆₈ · k_ui` 점수화
- `768d/256d MRL`
- BATTLE/MOVE 극성 분리
- Top-3 후보와 승부 차 계산
- Reflex/Cognitive 분기
- Python 참조 구현과 수치 parity

실제 모델 가중치와 참조 코드가 제공되지 않으면, 이 단계는 인터페이스와 모의 백엔드까지만 완료할 수 있다.

### 4.4 V1: 제품형 런타임

- Tauri/Win32 2버튼 도크
- 전체 모니터 스포트라이트
- 에뮬레이터/Showdown 이중 액추에이터
- 오프스크린 가방 스크롤
- F12·IME·포커스 가드
- G1~G6 벤치마크
- RX 6600 GPU 백엔드 실증

### 4.5 V1 이후

- 스마트폰 WebRTC P2P 패드
- 순수 Rust 에뮬레이터 코어
- 무복사 네이티브 캡처의 고도화
- 추가 게임·언어·UI 테마 일반화
- 온라인 GDR1 환류의 자동 승격

---

## 5. 핵심 UX 요구사항

### 5.1 두 버튼의 의미

| ID | 요구사항 | 우선순위 |
|---|---|---|
| UX-01 | 화면에는 `[⚔️ 대전 배틀]`, `[🧭 필드 이동]` 두 개의 주 행동 버튼만 제공한다. | P0 |
| UX-02 | 각 버튼의 최소 히트 영역은 `56×56px` 이상이어야 한다. | P0 |
| UX-03 | 각 버튼에는 현재 1순위 행동명, 핵심 지표, 고정 배지 번호를 표시한다. | P0 |
| UX-04 | 동일 화면이라도 버튼에 따라 서로 다른 후보군과 극성을 사용한다. | P0 |
| UX-05 | 아이템·교체·대화·스크롤은 별도 버튼을 추가하지 않고 하위 매크로로 흡수한다. | P0 |

### 5.2 화면 맥락별 동작

| 화면 맥락 | `[⚔️ 대전 배틀]` | `[🧭 필드 이동]` |
|---|---|---|
| 필드 오버월드 | 트레이너 교전, 야생 조우, 보스 조우 | A* 이동, 아이템 습득, 필드 회복·회피제, 포켓몬센터 정비 |
| 야생 배틀 | 유효타, 경험치 파밍, 약화 후 몬스터볼 투척 | 도주, 도주 불가 시 안전 교체·연막탄 |
| 트레이너/보스/PvP | 공격, 테라스탈+기술, 유리한 교체, 인배틀 회복 | 방어, 정찰 교체, 턴 보류 등 저위험 수 |
| 가방/파티/모달 | 전투·포획 목표의 남은 하위 단계 완주 | 정비 완료 후 복귀, 위험 모달 취소 |

### 5.3 상호작용 상태기계

| 상태 | 진입 조건 | 동작 |
|---|---|---|
| `Notified` | 평상시 | 두 버튼의 1순위 후보와 지표를 갱신한다. 게임 포커스를 가져오지 않는다. |
| `Armed` | 버튼 1회 탭 | 입력을 주입하지 않고 스포트라이트 컷아웃과 예상 결과를 표시한다. |
| `Executed` | Armed 상태에서 같은 버튼 재탭 | 검증된 매크로를 실행하고 사후 전이를 확인한다. |
| `CandidateCycle` | 버튼 `350ms` 홀드 | Top-2, Top-3 후보로 순환한다. |
| `FastExit` | 옵션 활성화 + 단독 승자 + 무위험 자원 | 1회 탭으로 Armed를 생략하고 실행한다. |
| `Held/Abstained` | 화면 불일치, 후보 부족, 저신뢰, 안전 위반 | 실행하지 않고 이유를 표시한다. |

추가 규칙:

- `Armed` 상태는 `frame_seq`, `surface_sig`, `plan_hash`, 만료 시각을 가진다.
- 실행 직전 현재 프레임이 Armed 시점과 다르면 자동 실행하지 않는다.
- 테라스탈, 마스터볼, 희귀 도구, 기술 삭제 등은 `commit_guard`를 강제한다.
- 스포트라이트 암막은 `rgba(6, 7, 10, 0.78)`을 기본값으로 한다.
- 음성 모드는 `SpokenSlotLock`으로 20초 발화 잠금을 지원한다.

---

## 6. 시스템 아키텍처

### 6.1 원본 보존형 사이드카

```text
┌────────────────────────────────────────────────┐
│ continual-harness 원본                         │
│ - 직접 수정하지 않음                           │
│ - mGBA / PyBoy                                │
│ - FastAPI / WebSocket                         │
│ - 상태·맵·A*·기존 테스트                       │
└───────────────────────┬────────────────────────┘
                        │ HTTP / WebSocket
                        ▼
┌────────────────────────────────────────────────┐
│ pokemon-emerald-rust/                                  │
│                                                │
│ pp-bridge  → pp-vision → pp-nms → pp-model     │
│     │                         │                │
│     └────────→ pp-runtime ←───┘                │
│                    │                           │
│              MacroStepper / Safety             │
│                    │                           │
│              pp-overlay / pp-bench             │
└────────────────────────────────────────────────┘
                        ▲
                        │ safetensors / shards
┌───────────────────────┴────────────────────────┐
│ 선택적 오프라인 학습 영역                       │
│ 합성 렌더러·증류·참조 Python 구현               │
└────────────────────────────────────────────────┘
```

### 6.2 설계 원칙

| ID | 원칙 |
|---|---|
| AR-01 | 원본 Python 파일과 기존 동작을 변경하지 않는다. |
| AR-02 | Rust는 원본의 내부 모듈을 import하지 않고 공개 API로만 통신한다. |
| AR-03 | 원본 API의 결함은 원본 패치가 아니라 Rust 어댑터에서 방어한다. |
| AR-04 | 모델·NMS·안전 상태기계를 독립적으로 테스트 가능하게 분리한다. |
| AR-05 | 모델이 없어도 결정론적 코어와 벤치마크가 동작해야 한다. |
| AR-06 | GPU·에뮬레이터 FFI·플랫폼별 unsafe 코드는 결정 로직과 격리한다. |
| AR-07 | 실시간 경로에는 외부 LLM API를 필수 의존성으로 두지 않는다. |
| AR-08 | 모든 실행은 재현 가능한 입력, 계획, 결과, 사후 상태를 기록한다. |

---

## 7. 원본 연동 요구사항

### 7.1 사용 가능한 원본 인터페이스

| 원본 인터페이스 | 용도 | 제한 및 Rust 대응 |
|---|---|---|
| `GET /ws/frames` | 프레임 수신 | base64 PNG 경로이므로 초기 기능 검증용으로 사용 |
| `GET /screenshot`, `GET /api/frame` | 단일 프레임·진단 | 실시간 주 경로로 사용하지 않음 |
| `POST /action` | 버튼 큐 등록 | 완료 응답이 아니므로 트랜잭션 추적 필요 |
| `GET /queue_status` | 큐 상태 확인 | 프레임·화면 서명 검증과 결합 |
| `POST /mcp/get_game_state` | raw 상태와 화면 획득 | privileged state는 개발용 오라클로 제한 |
| `POST /mcp/navigate_to` | 기존 A* 경로 계산 | 후보별 반복 호출은 지양하고 배치/포팅 검토 |
| `GET /status`, `GET /health` | 프로세스 상태 | 브리지 헬스체크에 사용 |

### 7.2 브리지 기능 요구사항

| ID | 요구사항 | 우선순위 |
|---|---|---|
| BR-01 | 원본 서버를 별도 프로세스로 기동·감시·종료할 수 있어야 한다. | P0 |
| BR-02 | 버튼은 strict enum으로 직렬화하며 알 수 없는 값을 `A`로 대체하지 않는다. | P0 |
| BR-03 | 각 액션에 `action_id`, `generation`, `expected_frame_seq`를 부여한다. | P0 |
| BR-04 | `queued → started → completed/fault/cancelled` 상태를 추적한다. | P0 |
| BR-05 | 큐 소진만으로 성공을 판정하지 않고 사후 프레임·상태를 확인한다. | P0 |
| BR-06 | 새 계획이나 F12가 발생하면 이전 generation의 액션을 무효화한다. | P0 |
| BR-07 | 프레임, 상태, 계획, 액션, 사후 결과를 하나의 trace로 저장한다. | P0 |
| BR-08 | 저장된 trace만으로 네트워크·에뮬레이터 없이 결정 로직을 재생할 수 있어야 한다. | P0 |
| BR-09 | 원본 `/state`의 `game_state`를 화면 분류의 단일 진실원장으로 사용하지 않는다. | P0 |
| BR-10 | RAM/Porymap 정보는 학습 오라클·평가용으로만 사용하고 순수 픽셀 런타임 입력과 분리한다. | P1 |

### 7.3 화면 분류 정규화

참고기획의 6종 `screen_key`와 Part 1의 `battle_wild`, `bag_*`, `showdown` 표현이 혼재하므로 다음처럼 직교 분리한다.

```rust
pub enum SurfaceKind {
    Emulator,
    Showdown,
}

pub enum ScreenKind {
    FieldOverworld,
    BattleRoot,
    BattleMoves,
    BagScroll,
    PartySwitch,
    ModalConfirm,
    Dialog,
    Unknown,
}

pub enum BattleContext {
    None,
    Wild,
    Trainer,
    Boss,
    Pvp,
}
```

`Unknown` 또는 낮은 신뢰도 화면에서는 실행하지 않고 `Abstained`로 전환한다.

### 7.4 무수정 원칙의 한계

원본 무수정 브리지는 기능 검증에는 충분하지만 다음을 보장하지 않는다.

- 무복사 캡처
- 최저 지연 입력
- 원본 내부 큐의 즉시 강제 취소
- 문서의 VRAM·TDR 목표

해당 목표는 Rust 네이티브 캡처·입력 백엔드 또는 별도 에뮬레이터 호스트로 해결한다. 원본을 수정하는 대신 백엔드를 교체할 수 있게 `FrameSource`, `InputSink`, `StateOracle` trait을 둔다.

---

## 7A. Windows 테스트 실행 프록시 — T0 독립 선행 트랙

### 7A.1 목적

T0의 목적은 **Windows에서 명령 한 번으로 WSL의 기존 테스트를 실행하고 결과를 확인하는 것**이다. 에뮬레이터나 하네스 로직을 Windows로 이식하는 작업이 아니다.

이 트랙은 다음 질문에 대한 답이다.

> WSL의 Python·mGBA·ROM·테스트 로직은 그대로 두고, Windows에서 해당 테스트를 구동시키기 위한 얇은 프록시를 만들 수 있는가?

답은 **가능하다**이다. 단, 실제 테스트 프로세스는 WSL에서 실행되며 Windows는 실행·중계·표시만 담당한다.

### 7A.2 구조

```text
Windows PowerShell / Terminal
└─ win-test-proxy (PowerShell 또는 선택적 단일 exe)
   ├─ wsl.exe -d <distro> -- bash -lc <command>
   ├─ Windows ↔ WSL 경로 변환
   ├─ stdout / stderr 실시간 중계
   ├─ 종료 코드 보존
   ├─ 프로세스 수명·정리 관리
   └─ 선택적 127.0.0.1 TCP 중계
              │
              ▼
WSL Ubuntu — 기존 로직 유지
├─ Python 3.11 가상환경
├─ mGBA Python 바인딩
├─ ROM / 상태 파일
├─ continual-harness 서버
└─ pytest 및 기존 테스트
```

Windows에 설치된 Python, uv, `.venv`는 T0의 필수 구성요소가 아니다. T0는 WSL 내부의 인터프리터와 가상환경을 명시적으로 선택해 호출한다.

### 7A.3 명시적 비목표

- mGBA 또는 PyBoy의 네이티브 Windows 포팅
- Windows 프로세스에서 pytest를 직접 실행
- WSL 내부 소스·테스트·에뮬레이터 로직 수정
- Rust NMS, 모델, 2버튼 UI, 오버레이 구현
- ROM이나 AI 모델 다운로드
- PRD의 `pp-bridge`를 선행 구현하는 것
- 외부 네트워크에 테스트 서버를 공개하는 것

### 7A.4 기능 요구사항

| ID | 요구사항 | 우선순위 |
|---|---|---|
| T0-01 | Windows 10/11에서 PowerShell로 실행 가능해야 한다. | P0 |
| T0-02 | WSL 배포판 이름은 설정 가능해야 하며 기본값은 `Ubuntu`로 한다. | P0 |
| T0-03 | 저장소 Windows 경로를 설정하고 WSL 경로로 변환해야 한다. 공백이 있는 경로도 처리한다. | P0 |
| T0-04 | WSL 내부 Python/가상환경 경로를 설정할 수 있어야 한다. | P0 |
| T0-05 | WSL 소스와 테스트 파일을 생성·수정·삭제하지 않아야 한다. | P0 |
| T0-06 | 테스트의 stdout/stderr를 실시간 중계하고 원래 종료 코드를 보존해야 한다. | P0 |
| T0-07 | pytest 대상과 추가 인자를 그대로 전달할 수 있어야 한다. | P0 |
| T0-08 | 서버 모드에서는 시작, 헬스체크, 중지, 비정상 종료를 관리해야 한다. | P0 |
| T0-09 | 포트 중계는 선택 사항이며 `127.0.0.1`에만 바인딩한다. | P0 |
| T0-10 | Ctrl+C나 프록시 종료 시 자신이 시작한 WSL 프로세스를 정리해야 한다. | P0 |
| T0-11 | WSL 미설치, 배포판 없음, mGBA 누락, ROM 불일치 등을 구분해 안내해야 한다. | P0 |
| T0-12 | Rust/Cargo, 모델 가중치, NMS, GPU 없이도 동작해야 한다. | P0 |
| T0-13 | 실행 명령, 작업 디렉터리, 시작·종료 시각, 종료 코드를 로그로 남겨야 한다. | P1 |
| T0-14 | 환경 변수나 인증 정보를 로그에 무조건 출력하지 않아야 한다. | P1 |

### 7A.5 명령 인터페이스 예시

다음은 구현 후 제공할 명령 예시이며 현재 존재하는 명령이 아니다.

```powershell
# WSL, 저장소, Python, mGBA, ROM 상태 점검
win-test-proxy doctor

# WSL에서 pytest 실행, Windows에 로그와 종료 코드 표시
win-test-proxy test --target tests/test_emerald_states.py
win-test-proxy test --target tests/test_server_map_validation.py -k test_house_state_map

# WSL 서버 실행 및 선택적 Windows localhost 중계
win-test-proxy serve --port 8000

# 프록시가 시작한 서버 종료
win-test-proxy stop
```

PowerShell 우선 구현에서는 동일한 동작을 `proxy.ps1`의 하위 명령으로 제공한다.

### 7A.6 동작 절차

#### `doctor`

1. `wsl.exe`와 지정 배포판 존재 확인
2. 저장소 Windows 경로를 WSL 경로로 변환
3. WSL Python 버전과 가상환경 확인
4. `mgba`, `pytest` 등 필수 모듈 확인
5. ROM 존재 여부와 SHA-1 확인
6. 각 항목을 `PASS/WARN/FAIL`로 출력

#### `test`

1. 사용자가 지정한 테스트 대상과 인자를 검증
2. WSL에서 작업 디렉터리를 저장소로 변경
3. 설정된 Python으로 pytest 실행
4. 로그를 실시간 중계
5. pytest 종료 코드를 프록시 종료 코드로 반환

#### `serve`

1. WSL에서 원본 서버를 자식 프로세스로 시작
2. `/health` 또는 `/status`로 준비 상태 확인
3. WSL2 localhost 전달을 우선 사용하고, 필요할 때만 TCP 중계 활성화
4. Windows 브라우저에서 `http://127.0.0.1:<port>/stream` 접속 지원
5. 종료 시 자신이 시작한 프로세스만 정리

### 7A.7 구현 단계

| 단계 | 산출물 | 목적 |
|---|---|---|
| T0-A | `tools/win-test-proxy/proxy.ps1` | 가장 빠르게 `doctor/test/serve` 검증 |
| T0-B | 설정 파일과 로그 정리 | 배포판·경로·포트·Python 환경 재사용 |
| T0-C | 선택적 Rust 또는 C# 단일 실행 파일 | PowerShell 없이 실행, 트레이/GUI 확장 |

T0-C는 필수가 아니다. PowerShell만으로 요구를 충족하면 네이티브 실행 파일을 만들지 않는다.

### 7A.8 T0 승인 기준

- Windows PowerShell 한 명령으로 WSL 테스트가 실행된다.
- 프록시의 종료 코드가 WSL pytest 종료 코드와 일치한다.
- 테스트 로그를 Windows에서 실시간으로 확인할 수 있다.
- WSL 원본 소스와 테스트 파일은 프록시 실행 전후로 변경되지 않는다.
- 서버 모드에서 Windows 브라우저로 게임 스트림에 접속할 수 있다.
- Ctrl+C 후 프록시가 시작한 WSL 서버가 남지 않는다.
- WSL·mGBA·ROM이 없을 때 원인을 구분한 오류가 출력된다.
- 포트 중계를 켜도 loopback 외부에는 노출되지 않는다.
- 이 트랙만으로 PRD의 다른 기능을 구현할 필요가 없다.

---

## 8. Rust 워크스페이스 요구사항

### 8.1 디렉터리

```text
pokemon-emerald-rust/
├── Cargo.toml
├── crates/
│   ├── pp-types/
│   ├── pp-bridge/
│   ├── pp-vision/
│   ├── pp-nms/
│   ├── pp-model/
│   ├── pp-runtime/
│   ├── pp-shard/
│   ├── pp-overlay/
│   ├── pp-bench/
│   └── pp-app/
├── fixtures/
├── reports/
└── docs/
```

### 8.2 크레이트 책임

| 크레이트 | 책임 | 금지 사항 |
|---|---|---|
| `pp-types` | 공통 enum, 좌표, 계획, 오류, 점수 타입 | 플랫폼·모델 의존성 |
| `pp-bridge` | 원본 HTTP/WS, 트랜잭션, trace | 게임 전략 판단 |
| `pp-vision` | 패치 분할, 화면·슬롯 후보, 서명 | 직접 입력 주입 |
| `pp-nms` | 공간 중복 제거, 전술 배정, 번호 고정 | 대형 모델 호출 |
| `pp-model` | 메트릭 헤드·Cognitive 백엔드 trait | UI 실행 |
| `pp-runtime` | 2버튼 FSM, 매크로, 안전 인터록 | GPU 커널 직접 구현 |
| `pp-shard` | 샤드·safetensors·골든 벡터 | 학습 루프 |
| `pp-overlay` | Tauri/Win32 UI | 게임 상태의 독자 판단 |
| `pp-bench` | 시나리오 실행, 지표, 보고서 | LLM 주관 채점 |
| `pp-app` | 설정과 프로세스 조립 | 도메인 로직 중복 |

---

## 9. 비전 및 UI 인식 요구사항

### 9.1 기능 요구사항

| ID | 요구사항 | 우선순위 |
|---|---|---|
| VIS-01 | 화면에서 `ScreenKind`, UI 슬롯 `Rect`, `768d` 특징을 추출한다. | P0 |
| VIS-02 | `GemmaDensePatchHead-PokeUI`는 `VisionTower` Slot-V 위의 독립 헤드로 취급한다. | P1 |
| VIS-03 | 작은 커서·HP바·상태이상·PP 텍스트를 보존하기 위한 ROI 가중치를 지원한다. | P1 |
| VIS-04 | `PerforationPolicy::Off/Auto`에 따라 전체 패스와 천공 패스를 구분한다. | P2 |
| VIS-05 | 화면 전환 첫 프레임은 전체 패스, 동일 화면 후속 프레임은 증분 패스를 사용할 수 있어야 한다. | P2 |
| VIS-06 | `SpinnerSuppressor`로 대화 대기 화살표 같은 주기적 장식을 후보에서 제외한다. | P1 |
| VIS-07 | `StickyNumberer`는 IoU `>= 0.45` 또는 중심 거리 `<= 0.06`, 가림 유예 `600ms`를 기본값으로 한다. | P1 |
| VIS-08 | 9개를 초과하는 슬롯은 `#0` 뱅크 전환으로 관리하고 잠긴 번호를 보호한다. | P1 |
| VIS-09 | 목표 아이템이 인벤토리 원장에는 있으나 화면에 없으면 `OffscreenLocatable`을 생성한다. | P0 |
| VIS-10 | 가시율이 `35%` 미만이면 클릭과 컷아웃을 보류하고 사전 스크롤을 요구한다. | P0 |

### 9.2 패치·좌표 정책

기본 패치는 `16×16`이다. 다만 `640×360`은 세로가 16으로 나누어떨어지지 않으므로 다음을 구현 전에 확정해야 한다.

- `640×352` 크롭
- `640×384` 패딩
- 별도 리사이즈 및 letterbox

선택한 정책은 다음을 모두 포함해야 한다.

1. 원본 픽셀 좌표 → 모델 입력 좌표 변환
2. 모델 `Rect` → 원본 클릭 좌표 역변환
3. 정규화 좌표와 픽셀 좌표의 기준 명시
4. 패딩 영역의 손실·후보 마스킹
5. 샤드와 오라클에 변환 행렬 기록

### 9.3 UI 난제와 대응

| 난제 | 필수 대응 |
|---|---|
| 미세 커서·HP바·상태 배지 블러 | Masked Partial DWConv3x3, Option B, Virtual-Q VHA, ROI 가중 손실 |
| PP=0·잠금·기절 슬롯 오선택 | `GDR1` 하드 네거티브와 비활성 마스크 |
| 가방 스크롤·해상도 변경 | StickyNumberer, SoftCheckpointCandidate |
| 오프스크린 아이템 | OffscreenLocatable, 가상 스크롤 탐색 |
| 배너·모달 레이아웃 밀림 | `SNAP_MOVE_HOLD=0.12`, expected surface signature |
| 다단계 메뉴 지연 | 상위 의도 1회 결정 + ReflexTemplate |

---

## 10. 모델 + NMS 하이브리드 요구사항

### 10.1 역할 분리

| 구성요소 | 책임 | 하지 말아야 할 일 |
|---|---|---|
| `PokeNmsBattleEngine` | 후보 생성·정제, 공간 중복 제거, 전술 배정, 버튼별 큐 구성 | 임의 좌표 실행 |
| `RaonGemmaMetricHead` | `q₇₆₈`와 UI 프로토타입의 내적, BATTLE/MOVE 극성 점수화 | 안전 검증 없는 직접 입력 |
| `Raon-1-nano` | 경합·장기 자원 판단용 Cognitive 재평가 | 매 프레임 상시 호출 |
| `ReflexCompiler` | 반복 검증된 조작열의 결정론적 템플릿화 | 미검증 조작열 자동 승격 |
| `pp-runtime` | 계획 검증, 안전 인터록, 매크로 실행 | 모델 점수만으로 안전 규칙 우회 |

### 10.2 NMS 라우팅 모드

| 모드 | 적용 화면 | 필수 동작 |
|---|---|---|
| `SpatialDedup` | 필드 지형, 아이템 볼, 출구 | 1-Hop 할로 스냅, 공간·시간 중복 억제, A* 도달성 게이트, 위협 방향 분류 |
| `TacticalAssign` | 기술 4칸, 가방 행, 파티 교체 | 코사인 중복 억제 비활성화, 더스트빈 배타 배정, 라벨·PP/수량·대상 결합, 비활성 슬롯 제거 |

### 10.3 결정 파이프라인

```text
프레임·UI 후보
  → 규칙/Format Gate/A* 게이트
  → SpatialDedup 또는 TacticalAssign
  → BATTLE/MOVE 후보 큐 분리
  → MetricHead q768 · k_ui 점수화
  → Top-3 및 margin 계산
  → Decisive + 저위험이면 Reflex
  → 경합이면 Cognitive 재평가
  → ActionSlotPlan 생성
  → 안전 인터록
  → MacroStepper 실행
  → 1-Hop 사후 검증
```

### 10.4 기능 요구사항

| ID | 요구사항 | 우선순위 |
|---|---|---|
| NMS-01 | 동일 화면에서 BATTLE과 MOVE 후보를 별도 큐로 산출한다. | P0 |
| NMS-02 | 비활성·기절·PP=0·잠금 슬롯은 점수화 전에 실행 불가로 표시한다. | P0 |
| NMS-03 | 각 버튼은 최대 3개의 생존 후보와 runner-up 대비 margin을 제공한다. | P0 |
| NMS-04 | `TieKind::Decisive`와 `commit_guard=false`를 모두 만족해야 Fast-Exit을 허용한다. | P0 |
| NMS-05 | 모델은 후보 ID와 점수만 반환하며 임의 픽셀 좌표를 생성하지 않는다. | P0 |
| NMS-06 | 모델 백엔드는 `MetricScorer`, `CognitiveReranker` trait으로 교체 가능해야 한다. | P0 |
| NMS-07 | 모델 장애·타임아웃 시 규칙 기반 후보 또는 `Abstain`으로 안전하게 전환한다. | P0 |
| NMS-08 | `FallbackToRule` 발생 횟수를 보고하며, parity 게이트에서는 0을 요구한다. | P1 |
| NMS-09 | `RaonGemmaMetricHead`는 `1536d → 768d/256d MRL`, F32를 기본 계약으로 한다. | P1 |
| NMS-10 | 점수와 좌표는 NaN/Inf 검증을 통과해야 하며, 실패 시 계획을 폐기한다. | P0 |

### 10.5 ActionSlotPlan 필수 필드

참고기획의 기본 필드에 실행 안전성을 위해 다음을 추가한다.

| 필드 | 목적 |
|---|---|
| `button` | BATTLE 또는 MOVE |
| `target_badge_num` | StickyNumberer 번호 |
| `target_rect` | 정규화 목표 좌표 |
| `prototype_key_hash` | UI 프로토타입 식별 |
| `net_score`, `margin_over_runner_up` | 후보 점수와 승부 차 |
| `require_pre_scroll` | 사전 스크롤 필요 여부 |
| `commit_guard` | 위험 자원 확인 필요 여부 |
| `resolved_plane` | Reflex 또는 Cognitive |
| `frame_seq` | 계획이 생성된 프레임 |
| `expected_surface_sig` | 실행 직전 대조할 화면 서명 |
| `plan_hash` | Armed와 Executed의 동일성 검증 |
| `expires_at` | 오래된 계획 실행 방지 |
| `action_generation` | 취소·F12 이후 stale 액션 차단 |

---

## 11. 매크로 및 안전 실행 요구사항

### 11.1 오프스크린 가방 스크롤

| 단계 | 요구사항 |
|---|---|
| 1. 가시율 판정 | `visible_ratio < 0.35`이면 `require_pre_scroll=true`, `allow_cutout=false` |
| 2. 덮개 회피 | 고정 헤더·배너를 피해 최소 스크롤 변위 계산 |
| 3. 가상 스크롤 | 인벤토리 원장과 현재 뷰포트를 비교해 하단/상단 탐색, `scrolled=true` 전달 |
| 4. 번호 회수·재배정 | 화면에서 사라진 슬롯 번호를 회수하고 새 행에 재배정 |
| 5. 역방향 병합 | `SCROLL_REWIND_MS` 이내 미세 되감기는 주 방향 스크롤로 병합 |

### 11.2 5종 안전 인터록

| ID | 인터록 | 통과 조건 |
|---|---|---|
| SAF-01 | 레이아웃 밀림 보류 | `snap_move <= SNAP_MOVE_HOLD(0.12)`이고 surface signature 일치 |
| SAF-02 | 무효 클릭·취소 루프 차단 | 입력 전후 `region_delta`가 허용치 초과, 연속 취소 상한 미초과 |
| SAF-03 | 포커스 탈취 가드 | 전면 창과 포커스가 기대 대상과 일치 |
| SAF-04 | 키 바운스·IME 가드 | 바운스 제거, 한글 조합 중 일반 키 유예, F12는 즉시 통과 |
| SAF-05 | 암전 프레임 대기 | 유효 프레임 복귀 전까지 추론·입력 중단 |

추가 요구사항:

- 모든 마이크로 스텝은 실행 전후 조건을 가진다.
- 실패 시 다음 스텝으로 진행하지 않는다.
- `MAX_CONSECUTIVE_CANCEL_LOOPS`의 구체적 값은 벤치마크 정의 시 확정한다.
- 위험 모달은 자동 확인하지 않고 취소 또는 사용자 확인을 기본값으로 한다.

### 11.3 이중 액추에이터

| 표면 | 실행 방식 | 검증 |
|---|---|---|
| 에뮬레이터 | 현재 커서와 목표 슬롯의 row/col 차이를 D-Pad 펄스로 변환, A/B 입력 | 각 펄스 후 커서·화면 재확인 |
| Showdown/Web | `target_rect` 중심 클릭, `grid_subrect` 재귀 세분화, PointerTransaction | 포인터 취소 시 원점 복원, 클릭 후 상태 확인 |

`normalize_cc`는 `CcKind::App`과 `CcKind::Web`의 통계·고스트·선택 이력을 분리해야 한다.

### 11.4 ReflexCompiler

- 최소 `min_accepts=2`회 이상 독립 검증된 조작열만 템플릿 후보로 삼는다.
- 템플릿 키에는 화면 종류, 프로토타입, 레이아웃 변형, 버튼, 대상 의미를 포함한다.
- 원시 좌표만 캐시하지 않는다.
- 실행 중 surface signature가 달라지면 즉시 템플릿을 중단한다.
- 템플릿 실패는 `FrictionTrap` 후보로 기록한다.

---

## 12. 합성 데이터·증류 요구사항

### 12.1 클린룸 원칙

| ID | 요구사항 |
|---|---|
| ML-01 | 상용 ROM 그래픽·폰트·스프라이트를 학습 데이터와 배포 산출물에 포함하지 않는다. |
| ML-02 | 절차적 도형·파츠·오픈 라이선스 글리프만 사용한다. |
| ML-03 | 진단 시드 `20260501`과 홀드아웃 시드 `20261126`을 분리한다. |
| ML-04 | 화면 픽셀, OracleUiState, 정답 타깃, 오프스크린 원장을 동일 상태 그래프에서 생성한다. |
| ML-05 | 학습 입력과 평가 입력에 실제 RAM/Porymap 정보를 암묵적으로 섞지 않는다. |

### 12.2 L1~L3 합성 파이프라인

1. **L1 — `PokeGtSynthesizer`**
   - 6종 기본 화면과 상태 그래프 생성
   - 모든 가시 슬롯 Rect, 커서, 오프스크린 인벤토리, 버튼별 정답 생성

2. **L2 — `ProceduralPokeUiProjector`**
   - `480×320` 휴대기 비율과 `640×360` 웹 비율 RGB 버퍼 생성
   - 몬스터 실루엣, 지형 타일, 9-슬라이스 창, HP바, 상태 배지, 가방 스크롤바 렌더링
   - 한·영 기술/도구 사전과 오픈 라이선스 글리프 사용

3. **L3 — 5축 변이기**
   - `VisualDegraded`
   - `UiTrapChrome`
   - `LayoutShiftModal`
   - `ScrollBoundary`
   - `DualButtonPolarity`

### 12.3 3-Phase 샤드 추출

| Phase | 단독 적재 모델 | 출력 | 필수 조건 |
|---|---|---|---|
| A `bake_gdt1` | `GemmaEmbedder` | `GDT1`, dim 768 | 3,088B/entry, unit 정규화, mode_group 0~7 |
| B `dump_ui_vision` | 학생 VisionTower 후 교사 크롭 인코더 | `GDG2-768`, `GDR1-UI` | 820B/patch, 1,580B/slot, Q8_0 및 하드 네거티브 |
| C `dump_raon_taps` | `Raon-1-nano` | `GDG2-1536`, `GDR1-ACT` | 1,636B/marker, 턴당 목표 8KiB, 4개 경계 벡터 |

각 Phase 종료 시 `PurgeScope::Phase`로 모델과 슬롯을 해제하고 다음 Phase를 시작한다.

### 12.4 샤드 코덱 요구사항

문서의 레코드 크기 산술은 다음처럼 일관된다.

- `GDT1`: `768 × 4 + 16 = 3,088B`
- `GDG2-768`: `4 + 24 × 34 = 820B`
- `GDG2-1536`: `4 + 48 × 34 = 1,636B`

그러나 실제 구현 전 다음을 명세해야 한다.

- magic, version, header length
- 레코드 수와 payload offset
- 필드 순서와 자료형
- 32바이트 정렬 패딩 규칙
- 문자열·라벨 테이블
- 체크섬과 손상 검출
- `GDR1` 메타데이터의 정확한 레이아웃
- `unit_64`, RMS, Q8_0 scale의 정확한 계산 순서

Rust에서는 `#[repr(C)]` 직접 덤프보다 명시적 리틀엔디안 코덱과 `memmap2` 기반 읽기 전용 접근을 사용한다. Python 작성기와 Rust 판독기는 동일 골든 벡터를 통과해야 한다.

### 12.5 NegKind

| 값 | 이름 | 예시 |
|---|---|---|
| 0 | `LabelEcho` | 라벨은 맞지만 효과 없는 슬롯, 상태 표시 헤더 |
| 1 | `ValueCF` | HP 임계값·회복량·속도 조건을 잘못 판단한 반사실 |
| 2 | `SiblingField` | 인접 기술·루트 버튼 오조준 |
| 3 | `Chrome` | PP=0, 잠금, 기절, 대기 스피너 |
| 4 | `StalePriorOverride` | 화면 전환 후 이전 좌표·기대에 고착 |

### 12.6 Track 1 — 비전 헤드 증류

`GemmaDensePatchHead-PokeUI`는 다음 5항 손실을 기본으로 한다.

1. 전역 화면 코사인 KD
2. 가독 UI 슬롯 한정 공분산 Gram KD
3. Gumbel 서프라이절 값 그라운딩
4. `GDR1-UI` 크롭 반사실 마진 손실
5. 체커보드 뷰와 풀 그리드 뷰 간 교차 Gram 일관성

배포 전 Virtual-Q VHA는 FP64에서 기본 가중치로 선형 흡수하고, 산출물은 F32 단독으로 저장한다.

### 12.7 Track 2 — 행동 메트릭 헤드 증류

- 공유 프리픽스 후 BATTLE/MOVE 분기를 FlashMask-3로 격리한다.
- 현재 화면에 존재하는 UI 프로토타입과 계층적으로 정렬한다.
  - 배틀 루트에서는 `싸우다`
  - 기술 화면에서는 실제 기술
  - 가방 회복이 최적이면 `가방`
  - 오프스크린 아이템이면 `스크롤` 액션
- 버튼 간 극성 분리 마진을 적용한다.
- 4-Tier 종료 상태를 샘플 가중치로 반영한다.
  - `fault`: 0
  - `timeout`: 물리 충실도 가중
  - `abstain`: 0.5
  - `fail`: 0
- VHA Postmix는 FP64로 `fc2.weight`에 병합하고 `NormWatchdog` 경계를 캘리브레이션한다.

### 12.8 Track 3 — GDR1 안전 환류

- 정상적인 `PeekAndReturn`은 페널티에서 제외한다.
- `same_screen_dirty`, `AbandonedOrDefeated`, 반복 무효 클릭은 `FrictionTrap` 후보로 기록한다.
- `record_gate_confusion_to_gdr1`을 통과한 사례만 다음 증류 라운드의 하드 네거티브로 승격한다.
- 스포트라이트가 켜진 선택은 `coach_entries`에 분리하고 일반 수동 선택과 섞지 않는다.

### 12.9 산출물 제한

- `.safetensors`: F32 단독
- Pickle, `.pt`, `.pth`, `.pkl` 생성 금지
- 상용 ROM 에셋 포함 금지
- Python과 Rust의 텐서 이름·shape·dtype을 동일하게 유지
- `--release-seal` 없이 홀드아웃 시드 접근 시 즉시 거부

---

## 13. 오버레이·프론트엔드 요구사항

### 13.1 데스크톱 레이어

| 레이어 | 요구사항 |
|---|---|
| Layer A `FullMonitorScrim` | 전체 모니터 클릭 통과, topmost, no-activate, 투명 암막, evenodd 컷아웃, 이중 고대비 링 |
| Layer B `#poke-pilot-dock` | 게임 창 하단/측면 도킹, no-activate, 56px 이상 2버튼, Armed 중 접힘 금지 |

Win32 확장 스타일은 `WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT`를 기본으로 검토한다. 창 알파와 WebView 알파를 혼동하지 않고, 컷아웃 대비가 마우스 오버로 변하지 않게 한다.

### 13.2 창·입력 요구사항

| ID | 요구사항 | 우선순위 |
|---|---|---|
| UI-01 | 다중 모니터, 음수 좌표, 1.5배 DPI에서 잘림이 없어야 한다. | P0 |
| UI-02 | 외부 게임 창이 활성화돼도 Armed 상태가 해제되지 않아야 한다. | P0 |
| UI-03 | F12 비상 암전은 최우선 키로 처리하고 목표 `<=16.6ms`를 측정한다. | P0 |
| UI-04 | 한글 IME `isComposing` 중 Escape/Enter 가로채기를 유예한다. | P0 |
| UI-05 | 외부 CDN, `eval`, `innerHTML`, 인라인 이벤트 핸들러를 사용하지 않는다. | P0 |
| UI-06 | 모든 이미지·폰트·스크립트는 로컬 번들에 포함한다. | P0 |
| UI-07 | UI 스레드에서 모델 추론이나 GPU 대기를 수행하지 않는다. | P0 |

### 13.3 모바일 P2P — V1 이후

- QR 또는 사설망 IP+Seed로 페어링
- RFC1918 사설망 피어만 허용
- 공인 WAN 주소 거부
- 순단 시 `GraceBlurred`로 입력 차단
- 재연결 후 현재 Armed/Executed 상태를 안전하게 복구

---

## 14. GPU·리소스 요구사항

### 14.1 목표 메모리 배치

다음 수치는 참고기획의 설계 추정치이며 실측 전까지 확정값으로 사용하지 않는다.

| 계층 | 목표 범위 |
|---|---:|
| VisionTower Slot-V + PokeUI 헤드 | 550~780MiB |
| Raon-1-nano 결정 코어 + MetricHead | 1,350~1,680MiB |
| NMS 엔진 + 프로토타입 뱅크 | 45~95MiB |
| 활성화 풀 + 안전 여유분 | 250~450MiB |
| 안전 여유 마진 | 1.5GiB 초과 목표 |

### 14.2 필수 가드

| ID | 요구사항 |
|---|---|
| GPU-01 | DXGI 보고값과 OS 예산을 함께 사용해 `min(driver_free, os_budget_free) + pool_idle`로 예산을 계산한다. |
| GPU-02 | RDNA2 `gfx103*`에서는 비동기 할당자 문제를 피할 수 있는 할당 경로를 선택한다. |
| GPU-03 | Vulkan 사용 시 상주 가중치·활성화는 `DEVICE_LOCAL`을 우선하고 최종 점수만 리드백한다. |
| GPU-04 | 커맨드 배치는 FLOP뿐 아니라 누적 이동 바이트와 150~250ms 경과 시간으로 플러시한다. |
| GPU-05 | `4MiB` 미만 전송은 동기 복사, 이상은 비동기 핀 복사를 기본 정책으로 측정한다. |
| GPU-06 | `ACCEL-CHECK`에서 NaN·상대오차 이상 시 표준 커널로 폴백한다. |
| GPU-07 | `StagePinnedLock` 시 AI 외부 GPU 점유를 32MB 이하로 줄이는 방안을 실증한다. |
| GPU-08 | 모델 백엔드는 Candle 단일 구현에 하드코딩하지 않고 CPU/Candle/대체 GPU를 비교 가능하게 한다. |

Candle, ONNX Runtime DirectML, `wgpu` 등은 동일 `HeadBackend` 계약 뒤에서 교체 가능해야 한다. 특정 백엔드가 RDNA2 Windows에서 요구 연산·메모리·지연을 만족하지 못하면 런타임 구조를 바꾸지 않고 백엔드만 교체한다.

---

## 15. 데이터·보고서 계약

### 15.1 Trace 필수 항목

```text
run_id, scenario_id, split, seed
frame_seq, timestamp, surface_kind, screen_kind, battle_context
raw_frame_ref, surface_sig
ui_candidates[], nms_mode, survivors[]
battle_top3[], move_top3[]
selected_plan, resolved_plane, fallback_reason
action_generation, micro_steps[]
pre_frame_ref, post_frame_ref, post_pick_exit
latency, memory_snapshot, error/fault
```

### 15.2 gate-report/1 최소 스키마

```json
{
  "schema": "gate-report/1",
  "run_id": "string",
  "git_commit": "string",
  "artifact_hashes": {},
  "split": "diag",
  "seed": 20260501,
  "gate": "POKE-G4",
  "scenario": "offscreen_bag_scroll",
  "passed": true,
  "metrics": {},
  "thresholds": {},
  "fallback_count": 0,
  "artifacts": [],
  "started_at": "string",
  "finished_at": "string"
}
```

### 15.3 평가 집계 규칙

- `Premium`, `Discount`, `EquivalentPass`, `Abstain`을 구분한다.
- 스포트라이트 선택은 `coach_entries`에 분리한다.
- 순수 픽셀 화면은 `inaccessible_media_pages`로 분리한다.
- 실패·타임아웃·중단을 성공에서 제외한다.
- 평균 지표와 함께 표본 수, 신뢰구간, 실패 목록을 저장한다.
- 홀드아웃 결과는 `--split holdout --release-seal` 없이는 생성하지 않는다.

---

## 16. 테스트 및 벤치마크 전략

### 16.1 기본 원칙

1. 테스트는 명령어로 실행하지만 합격 판정은 코드가 수행한다.
2. LLM은 채점자가 아니다.
3. 결정론적 CI에는 외부 LLM API를 포함하지 않는다.
4. 온라인 LLM 플레이 평가는 별도 실험으로 분리한다.
5. ROM·GPU·외부 모델이 필요한 테스트는 CPU 단위 테스트와 분리한다.

### 16.2 테스트 계층

| 계층 | LLM | ROM/GPU | 실행 대상 | 판정 |
|---|---|---|---|---|
| 순수 단위 테스트 | 없음 | 없음 | 코덱, NMS, FSM, 안전 로직 | assert |
| 녹화 재생 테스트 | 없음 | 없음 | trace 기반 비전·결정·매크로 | 좌표·상태·계획 비교 |
| Windows T0 프록시 테스트 | 없음 | WSL 및 ROM 필요 | Windows 런처→WSL pytest/server | WSL 종료 코드·로그·접속 상태 |
| 원본 연동 통합 테스트 | 없음 | ROM 필요 | Python 서버+Rust 브리지 | 위치·맵·FPS·액션 결과 |
| 오프라인 스킬 벤치 | 평가 중 없음 | 없음 | 과거 생성 스킬 | 도착률·진행률 |
| 온라인 에이전트 실험 | 피험자로 사용 | 환경에 따라 다름 | LLM/VLM 플레이 정책 | 환경 상태·마일스톤 |
| 하드웨어 E2E | 없음 | RX 6600 필요 | 오버레이·GPU·VRAM | 지연·메모리·TDR |

T0 프록시는 테스트를 새로 판정하지 않는다. WSL pytest가 만든 종료 코드와 로그를 Windows에 충실히 전달하는 것이 핵심이며, 프록시 자체가 별도의 게임플레이 판정을 수행하지 않는다.

### 16.3 현재 재사용 가능한 시나리오

| 분야 | 시나리오 |
|---|---|
| 맵 | house, upstairs, house→outside, direct↔server 동등성 |
| NPC | Birch Lab 런타임 NPC 유지, starter ball 제거 |
| 대화 | dialog/dialog2/dialog3, no_dialog1~3, after_dialog |
| FPS | 필드 30, 대화 120, 종료 후 30 복귀 |
| 배틀 표현 | 배틀 중 맵·대화 숨김, 파티·상태 표시 |
| 진행 | Torchic, Route 116~Dynamo/Knuckle Badge, 배지 종료 조건 |
| 진행 스냅숏 | Emerald `00_init`~`06_road` |
| Red | overworld, battle, dialog, menu, warp, mid-game zip 정의 |

제약:

- 현재 체크아웃에는 ROM이 없다.
- Red `test_states`가 없다.
- Pathfinding Mini Benchmark의 `thesis/.../_lib` 지원 패키지가 없어 관련 테스트는 skip된다.
- 테스트 픽스처의 `202` 케이스는 집계 로직 검증용이며 실제 코퍼스 존재를 의미하지 않는다.
- `pytest.ini`의 기본 `testpaths`는 `tests`이므로 Red 테스트는 별도 실행해야 한다.

### 16.4 Pathfinding Mini Benchmark 이관

기존 정의의 6개 맵과 두 케이스 유형을 Rust 벤치 포맷으로 이관한다.

- Route 104 North
- Petalburg Woods
- Slateport City
- Rustboro Gym
- Littleroot Town
- Oldale Town

케이스:

- `warp_to_warp`
- `intermediate_to_adjacent`

지표:

- exact success rate
- mean clamped progress
- shortest-path remaining distance
- expert-normalized distance
- buttons pressed / successful moves
- failure tags

실제 지원 패키지와 코퍼스를 확보하기 전에는 재현 가능한 수치로 주장하지 않는다.

### 16.5 G1~G6 게이트

| ID | 시나리오 | 통과 기준 | 추가로 확정할 사항 |
|---|---|---|---|
| G1 `audit` | 산출물·라이선스·프런트엔드 위생 | FP16 0, Pickle/ROM/GPL 링크 0, CDN/eval/inline handler 0 | 하위 의존성 라이선스 목록 |
| G2 `parity` | Python↔Rust 헤드 정합 | cosine `>=0.99999`, NormWatchdog 폴백 0 | max abs error, norm error, top-1 일치 기준 |
| G3 `battle_e1_e3` | 배틀 승률·무효수 | paired bootstrap CI 하한이 비열등성·우월성 조건 통과, 무효 클릭 `<0.5%` | E1/E3 정의, 포맷, 봇, 판 수, 마진 |
| G4 `speed_nav` | 필드·가방 매크로 | 오프스크린 탐색 성공, 밀림 오클릭 억제, 취소 루프 상한 준수 | 성공률, 오클릭률, 취소 상한 |
| G5 `overlay_ux` | UI·포커스·IME | 56px, 잘림 0, 점멸 0, IME 오동작 0, F12 `<=16.6ms` | 측정 장비·반복 횟수 |
| G6 `vram_wddm` | 8GB 생존성 | 60턴+필드 전환, TDR 0, StagePinnedLock 후 `<=32MB` | 스왑 폭주 정량 기준, 샘플링 주기 |

### 16.6 UI 합성 벤치 행렬

최소 다음 축을 조합한다.

```text
ScreenKind 기본 6종 + Dialog/Unknown
× VisualDegraded
× UiTrapChrome
× LayoutShiftModal
× ScrollBoundary
× DualButtonPolarity(BATTLE/MOVE)
× diag/holdout split
```

핵심 지표:

- screen classification accuracy
- target top-1 accuracy
- Rect IoU 및 클릭 좌표 오차
- PP=0/잠금/기절 크롬 오선택률
- 오프스크린 탐지율과 스크롤 성공률
- 레이아웃 밀림 시 실행 보류율
- BATTLE/MOVE 극성 혼동률
- Abstain 비율과 사유

### 16.7 제안 Rust 명령

다음은 구현 후 제공할 명령이며 현재 존재하는 명령이 아니다.

```bash
# 빠른 결정론적 테스트
cargo test -p pp-shard
cargo test -p pp-runtime
cargo test -p pp-nms

# 녹화·합성 시나리오
cargo run -p pp-bench -- --suite core-det --split diag
cargo run -p pp-bench -- --suite vision-parity --split diag
cargo run -p pp-bench -- --suite nav-macro --split diag

# 원본 연동
cargo run -p pp-bench -- --suite original-bridge --split diag

# 최종 봉인 평가
cargo run -p pp-bench -- --suite all --split holdout --release-seal

# 전용 Windows/RX 6600 장비
cargo run -p pp-bench -- --suite vram-wddm --device rx6600
```

---

## 17. 비기능 요구사항

| ID | 항목 | 요구사항 |
|---|---|---|
| NFR-01 | 재현성 | 동일 시드·아티팩트·설정은 동일 trace와 판정을 생성해야 한다. |
| NFR-02 | 안전성 | 불확실하면 실행하지 않는 `Abstain`을 정상 경로로 지원한다. |
| NFR-03 | 관측성 | 후보, 점수, 계획, 액션, 사후 상태를 추적 가능해야 한다. |
| NFR-04 | 이식성 | 결정 코어는 Windows 외 플랫폼에서도 CPU 테스트가 가능해야 한다. |
| NFR-05 | 보안 | 로컬 서비스는 loopback과 인증 토큰을 기본으로 하고 외부 노출을 제한한다. |
| NFR-06 | 프라이버시 | 프레임·음성·플레이 기록은 기본적으로 로컬에 저장한다. |
| NFR-07 | 유지보수성 | 모델·캡처·입력·UI 백엔드를 trait으로 분리한다. |
| NFR-08 | 라이선스 | 루트 MIT만으로 하위 의존성까지 충족된다고 가정하지 않고 별도 감사한다. |
| NFR-09 | 장애 격리 | 모델·GPU·오버레이 장애가 에뮬레이터 프로세스를 종료시키지 않아야 한다. |
| NFR-10 | 데이터 위생 | 학습·평가·코치·홀드아웃 데이터를 명시적으로 분리한다. |

---

## 18. 구현 로드맵

| 단계 | 산출물 | 종료 조건 |
|---|---|---|
| **T0. Windows 테스트 프록시** | `doctor/test/serve/stop`, 로그·종료 코드 중계, 선택적 localhost 중계 | Windows에서 WSL 테스트 실행, 원본 무수정, 프로세스 정리 검증 |
| 0. 스펙 동결 | 화면 taxonomy, 액션 프로토콜, 샤드 명세, 패치·좌표 정책 | 미정 항목 해소, 골든 벡터 생성 |
| 1. 브리지 PoC | `pp-types`, `pp-bridge`, trace 녹화·재생 | 원본 무수정 연결, strict 입력, 완료 추적 |
| 2. 결정론적 코어 | NMS, 2버튼 FSM, MacroStepper, 안전 인터록 | 모델 없이 합성·녹화 시나리오 통과 |
| 3. 모델 하이브리드 | 샤드 코덱, MetricHead, Reflex/Cognitive | G2 parity 및 모델 장애 폴백 |
| 4. 비전·매크로 확장 | 오프스크린 가방, StickyNumberer, A* 연동 | G4 핵심 시나리오 통과 |
| 5. 앱·Showdown | Tauri/Win32 오버레이, 웹 액추에이터 | G3·G5 및 Zero-CDN 감사 |
| 6. GPU·봉인 | RX 6600 백엔드, VRAM/TDR 프로브 | G1~G6 및 홀드아웃 보고서 |

각 단계는 이전 단계의 trace와 벤치마크를 유지한 채 확장한다. 빅뱅 방식으로 원본을 교체하지 않는다.

---

## 19. 릴리스 승인 기준

### 19.1 T0 Windows 테스트 프록시 승인

- Windows PowerShell에서 `doctor/test/serve/stop` 흐름이 동작
- 실제 pytest와 에뮬레이터는 WSL에서 실행되고 Windows 네이티브 실행으로 오인되지 않음
- WSL 소스와 테스트 파일이 변경되지 않음
- 테스트 로그와 종료 코드가 손실 없이 전달됨
- 서버 모드에서 Windows 브라우저 접속과 프로세스 정리가 검증됨
- PRD의 Rust·모델·NMS·GPU 없이도 독립적으로 사용 가능

### 19.2 MVP-A 승인

- 원본 Python 소스 변경 없음
- Rust 브리지가 프레임 수신·strict 입력·완료 추적·취소를 수행
- `Notified → Armed → Executed`와 `Abstain`이 결정론적으로 동작
- NMS 두 모드가 단위 테스트를 통과
- 합성 가방·레이아웃 밀림 시나리오에서 무검증 클릭 0건
- trace만으로 동일 결정을 재생 가능
- 외부 LLM 없이 CI 실행 가능

### 19.3 MVP-B 승인

- Python/Rust 샤드 코덱 골든 벡터 일치
- F32 산출물 및 금지 포맷 감사 통과
- G2 수치 parity 통과
- BATTLE/MOVE 극성 분리 검증
- 모델 타임아웃·NaN·백엔드 장애 시 안전 폴백
- 모델이 임의 좌표를 실행 경로에 주입할 수 없음

### 19.4 V1 승인

- G1~G6가 각각 명시적 시나리오와 정량 기준으로 실행됨
- 홀드아웃 봉인 규칙 검증
- G3 무효 클릭률과 G4 매크로 지표 통과
- G5 포커스·IME·다중 모니터·F12 통과
- G6 메모리·TDR 지표를 전용 장비에서 실측
- 모든 수치가 보고서와 아티팩트 해시에 연결됨

---

## 20. 주요 위험 및 대응

| 위험 | 영향 | 대응 |
|---|---|---|
| 외부 노트북·모델·참조 코드가 저장소에 없음 | 학습형 기능 구현 지연 | 모델 백엔드와 모의 구현을 먼저 완성하고 아티팩트 도착 후 parity 수행 |
| 원본 `/action`의 완료 보장 부족 | 매크로 오동작 | Rust 트랜잭션 추적과 사후 상태 검증 |
| base64 PNG 프레임 경로 | 지연·복사 비용 | 초기 PoC만 사용, 이후 공유 메모리·네이티브 캡처 |
| Emerald 상대 배틀 정보 비활성 | G3 오라클 부정확 | Showdown/Red를 주 평가 경로로 사용 |
| 640×360 패치 불일치 | 좌표·클릭 오류 | 패딩/크롭 정책과 변환 행렬을 스펙 단계에서 확정 |
| 샤드 메타데이터 미정 | Python/Rust 비호환 | 코덱 명세와 골든 벡터를 모델 학습 전에 확정 |
| RX 6600 Windows 백엔드 불확실 | 일정·성능 위험 | 백엔드 trait과 조기 하드웨어 스파이크 |
| LLM 온라인 평가의 비결정성 | 재현 불가 | 결정론적 CI와 온라인 실험 분리 |
| 원본 벤치 지원 패키지·ROM 부재 | 기존 벤치 재현 불가 | 합성 코퍼스와 Rust 벤치 포맷으로 재구축 |
| 자동 실행의 자원 오소모 | 사용자 신뢰 하락 | Armed 기본값, commit_guard, Abstain, F12 |
| 하위 의존성 라이선스 불명확 | 배포 게이트 실패 | 별도 SBOM·라이선스 감사 |
| WSL localhost 전달 방식의 환경 차이 | Windows에서 서버 접속 실패 | WSL2 기본 전달을 우선 사용하고 선택적 loopback 중계 제공 |
| 프록시 종료 후 WSL 프로세스 잔존 | 포트 충돌·중복 실행 | 프로세스 그룹 추적과 명시적 stop/정리 검증 |
| T0를 네이티브 Windows 실행으로 오인 | 잘못된 기대와 범위 확장 | 문서·CLI에 “실행은 WSL, Windows는 중계”를 명시 |

---

## 21. 구현 전 확정할 열린 질문

1. `GemmaDensePatchHead`, `RaonGemmaMetricHead`, `Raon-1-nano`의 실제 가중치와 참조 코드는 어디에 있는가?
2. `embeddinggemma-2`, `VisionTower`, `GDN_SCAN_KERNEL`의 정확한 모델 리비전과 연산자 목록은 무엇인가?
3. `640×360` 입력은 크롭·패딩·리사이즈 중 무엇을 표준으로 할 것인가?
4. `GDR1-UI`의 44바이트 메타데이터와 `GDR1-ACT`의 정확한 레이아웃은 무엇인가?
5. `unit_64`, RMS, Q8_0 scale의 연산 순서와 epsilon은 무엇인가?
6. G3의 E1/E3 조건, 비열등성 마진, 우월성 마진, 판 수는 얼마인가?
7. G4의 허용 오클릭률, 스크롤 성공률, 최대 취소 루프 수는 얼마인가?
8. G6의 “공유 RAM 스왑 폭주”를 어떤 임계값으로 판정할 것인가?
9. 1차 GPU 백엔드는 Candle, ONNX Runtime DirectML, `wgpu` 중 무엇을 우선 검증할 것인가?
10. Showdown은 로컬 서버, 브라우저 자동화, `poke-env` 중 어떤 경로를 기준으로 할 것인가?
11. 모바일 WebRTC는 V1 범위에서 제외하고 V1 이후로 확정할 것인가?
12. 순수 픽셀 런타임에서 필드 A*에 필요한 맵은 SLAM·고스트 경로·합성 지형 중 무엇으로 공급할 것인가?

---

## 22. 원천 추적표

| 참고기획 영역 | 본 PRD 반영 위치 |
|---|---|
| Part 1-1 UI 증류 원리 | §9 비전 및 UI 인식, §12 합성 데이터·증류 |
| Part 1-2 2버튼 UX | §5 핵심 UX 요구사항 |
| Part 1-3 런타임 스택 | §6 시스템 아키텍처, §10 모델+NMS |
| Part 2-1 클린룸 렌더러 | §12.1~12.2 |
| Part 2-2 샤드 추출 | §12.3~12.5 |
| Part 2-3 이중 헤드 증류 | §12.6~12.8 |
| Part 2-4 산출물 봉인 | §12.9, §16.5 |
| Part 3-1 NMS 라우팅 | §10 모델+NMS 하이브리드 |
| Part 3-2 StickyNumberer·스크롤 | §9.1, §11.1 |
| Part 3-3 안전 인터록 | §11.2 |
| Part 3-4 이중 액추에이터 | §11.3~11.4 |
| Part 4-1 오버레이·모바일 | §13 오버레이·프론트엔드 |
| Part 4-2 GPU·WDDM | §14 GPU·리소스 |
| Part 4-3 G1~G6 | §16 테스트 및 벤치마크 |
| Part 4-4 구현 로드맵 | §18 구현 로드맵 |
| 원본 보존형 Rust 통합안 | §6~8, §16~19 |
| Windows 테스트 프록시 범위 정정안 | §4.1, §7A, §16.2, §18~19 |

---

## 23. 최종 결정 사항

1. `continual-harness`는 원본 참조·에뮬레이터 호스트로 유지한다.
2. 커스텀 제품 코드는 별도 Rust 워크스페이스에 작성한다.
3. 모델과 NMS는 하이브리드로 사용하되, 모델은 후보 점수화에만 관여한다.
4. 실제 입력은 항상 검증된 `ActionSlotPlan`과 결정론적 안전 런타임을 통과해야 한다.
5. 학습·증류는 오프라인 영역으로 분리하고 Rust 런타임에는 산출물만 반입한다.
6. 기존 벤치마크 자산은 시나리오 원천으로 활용하되, G1~G6는 Rust 벤치 포맷으로 재구축한다.
7. LLM은 벤치마크 채점자가 아니며, 온라인 에이전트 실험에서만 피험자로 사용한다.
8. 문서의 성능·메모리·승률 수치는 전용 벤치마크로 실증하기 전까지 설계 목표로 유지한다.
9. 첫 구현 범위는 **원본 무수정 브리지 + 결정론적 NMS/2버튼 코어 + trace/벤치마크 기반**으로 제한한다.
10. 모델 가중치, GPU 백엔드, 순수 Rust 에뮬레이터는 각각 독립적인 후속 게이트로 승격한다.
11. 전체 PRD보다 먼저 **Windows 테스트 실행 프록시 T0**를 독립적으로 구현할 수 있다.
12. T0는 WSL 로직을 변경하거나 Windows 네이티브 에뮬레이터를 만들지 않으며, Windows에서는 실행·중계·결과 확인만 담당한다.