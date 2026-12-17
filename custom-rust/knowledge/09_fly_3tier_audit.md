# 09. Full-Game (Stage 00-09) Live Fly-Mode & 4-Layer Architecture Audit

## 1. Live GBA Fly-Mode + L1 Distilled Vision (`v4 Vision`) 실측 결과
- 실기 워프 성공: **16/16** (`0x020322E4` mGBA RAM 워프 주입)
- `v4 Vision` 과월드(`field_path_progress`) 판정: **16/16**
- **`CaptureGuard (mean_luma < 0.03)` 데드락 위험 맵 (1건)**:
  - `04_dewford_gym` (DEWFORD_TOWN_GYM): `mean_luma=0.0172 < 0.03`, `dark_frac=0.965` -> **현재 코드로는 영구 정지!**
- **`v4 Vision` 오분류 맵 (0건)**:

| Tag | Stage | Map | `mean_luma` | `dark_frac` | Guard Block | `v4 Vision` Pred (Score) | Overworld OK |
|---|---|---|---|---|---|---|---|
| `01_brendans_house_2f` | 01 | `LITTLEROOT_TOWN_BRENDANS_HOUSE_2F` (`0x0101`) | 0.2888 | 0.549 | no | `field_path_progress` (0.996) | YES |
| `02_petalburg_woods` | 01 | `PETALBURG_WOODS` (`0x180B`) | 0.4738 | 0.000 | no | `field_path_progress` (0.885) | YES |
| `03_rustboro_gym` | 01 | `RUSTBORO_CITY_GYM` (`0x0B03`) | 0.3104 | 0.592 | no | `field_path_progress` (0.995) | YES |
| `04_dewford_gym` | 02 | `DEWFORD_TOWN_GYM` (`0x0303`) | 0.0172 | 0.965 | **YES** | `field_path_progress` (0.999) | YES |
| `05_granite_cave_b1f` | 02 | `GRANITE_CAVE_B1F` (`0x1808`) | 0.0843 | 0.862 | no | `field_path_progress` (0.998) | YES |
| `06_slateport_harbor` | 03 | `SLATEPORT_CITY_HARBOR` (`0x0909`) | 0.3361 | 0.447 | no | `field_path_progress` (0.965) | YES |
| `07_mauville_gym` | 03 | `MAUVILLE_CITY_GYM` (`0x0A00`) | 0.2308 | 0.699 | no | `field_path_progress` (0.998) | YES |
| `08_lavaridge_gym_1f` | 04 | `LAVARIDGE_TOWN_GYM_1F` (`0x0401`) | 0.7199 | 0.001 | no | `field_path_progress` (0.894) | YES |
| `09_petalburg_gym` | 05 | `PETALBURG_CITY_GYM` (`0x0801`) | 0.2637 | 0.665 | no | `field_path_progress` (0.997) | YES |
| `10_fortree_gym` | 06 | `FORTREE_CITY_GYM` (`0x0C01`) | 0.3058 | 0.556 | no | `field_path_progress` (0.998) | YES |
| `11_mossdeep_gym` | 07 | `MOSSDEEP_CITY_GYM` (`0x0E00`) | 0.2646 | 0.603 | no | `field_path_progress` (0.996) | YES |
| `12_route_124` | 08 | `ROUTE_124` (`0x0027`) | 0.4970 | 0.003 | no | `field_path_progress` (0.925) | YES |
| `13_sootopolis_gym_1f` | 08 | `SOOTOPOLIS_CITY_GYM_1F` (`0x0F00`) | 0.3671 | 0.447 | no | `field_path_progress` (0.991) | YES |
| `14_sky_pillar_3f` | 08 | `SKY_PILLAR_3F` (`0x1851`) | 0.3088 | 0.361 | no | `field_path_progress` (0.963) | YES |
| `15_victory_road_b1f` | 09 | `VICTORY_ROAD_B1F` (`0x182C`) | 0.0790 | 0.862 | no | `field_path_progress` (0.998) | YES |
| `16_sidneys_room` | 09 | `EVER_GRANDE_CITY_SIDNEYS_ROOM` (`0x1000`) | 0.4758 | 0.140 | no | `field_path_progress` (0.974) | YES |

## 2. 업스트림 서버 맵 ID 맹점 (`Group 0x18` Dungeons)
- `pokemon_env/enums.py` (`MapLocation`) 미등록 맵: **239개**
- **Group `0x18` (던전 뱅크)**: 총 108개 중 `MapLocation` 미등록 **99개**, `porymap_state.py` 폴백 키(`Map_18_XX`)까지 누락 **99개** (`SkyPillar_3F = 0x1851`, `VictoryRoad_B1F = 0x182C` 등 실측 확인 -> `AR-01` 유지 위해 `tools/fast_server.py` + `world_nav.rs`에서 Porymap `map_groups.json`으로 해석 필요)

## 3. L0 물리·기하 & L2 SDS 전 518맵 토폴로지 감사
- **어두운 동굴 (`requires_flash=true`)**: 7개 (`CaveOfOrigin_UnusedRubySapphireMap1, CaveOfOrigin_UnusedRubySapphireMap2, CaveOfOrigin_UnusedRubySapphireMap3, GraniteCave_B1F, GraniteCave_B2F, VictoryRoad_B1F, VictoryRoad_B2F`)
- **HM 필드 장애물 총계**: `{'WAILMER_PAIL_STATIC': 1, 'HM04_STRENGTH': 59, 'DEVON_SCOPE_INVISIBLE': 13, 'HM06_ROCK_SMASH': 44, 'HM01_CUT': 33, 'STATIC_BERRY_TREE': 88}`
- **46개 퍼즐/동굴 맵 기믹 분포**: `{'deep_dive': 28, 'waterfall': 7, 'ice_slide': 3, 'cracked_floor_mach': 6, 'ocean_current': 5}`
- **체육관(`8개`) vs 기타 다중 트레이너 던전(`52개`) 분리**:
  - 풀숲(`tall_grass > 0`) 있는 다중 트레이너 맵: **3개** (`['JaggedPass', 'MtPyre_Summit', 'PetalburgWoods']`) -> `tall_grass == 0` 조건으로 `PetalburgWoods` 완전 제외 확인
  - 풀숲 없는 비체육관 다중 트레이너 실내(은신처/배틀시설/트릭하우스 등): **49개** -> `Retreat-Only Arena Return`(실제 후퇴/전멸 경험 맵만 3c 복귀) 필수
- **단일 맵 내 단절 컴포넌트(`Split-Component`) 맵**: 육로 기준 **68개**, Surf 포함해도 **55개** (`Route104`, `Route111`, `Route114`, `Route115`, `MeteorFalls`, `GraniteCave` 등) -> L2 SDS `Ledger` 스코프에 `component_id` 필수
- **소형 막다른 방(`<=120타일`, `dests<=1`) 중 오브젝트 보유 방**: **90개** (`BrendansHouse_2F` 등)

## 4. L3 Vulkan JEV (`320건`) & 런타임 연동 감사
- `hoenn_jev_dataset.jsonl`: `320건` (`{'stages': 100, 'yes_no': 70, 'multichoice': 40, 'hm': 40, 'puzzles': 40, 'recovery': 30}`)
- 스토리 `Yes/No`: `map/dlg` 커버 추정 **112/138**, 엔진 공통 `14건`
- 스토리 `Multichoice`: **55개** 중 **3개 이상 선택지(커서 스크롤 필요)**: **21개**, `map` 커버 **12/55**
- **현재 `pp-app` 미구현 런타임 훅**: `{'pilot_handles_modal_confirm_yesno': True, 'pilot_has_multichoice_cursor_scroll': False, 'pilot_has_dark_cave_luma_exemption': False, 'pilot_has_field_hm_use': True, 'cognitive_has_ev_multichoice_trigger': False}`

## 5. 4층위 아키텍처별 미완·보완 결론
1. **L0 Deterministic**: 어두운 동굴/안개 체육관(`DewfordGym luma=0.0172`) CaptureGuard 예외, HM 자동 습득/사용, 4기술 교체, Multichoice 커서 이동, 체육관 기믹(2~8관) 미구현.
2. **L1 Distilled Vision (`v4`)**: 실측에서 어두운 동굴(`GraniteCave_B1F`, `VictoryRoad_B1F`), `DewfordGym`, 해수/용암 안개 등 과월드 오분류 여부 확인됨.
3. **L2 SDS Arbitration (`premium-discount-sds`)**: 구 18단계 `if` 폭포수를 `double_center_with_none + lapjv + Ledger(map+component_id 스코프) + route`로 교체해야 18단계 충돌 및 루프를 근본 제거 가능.
4. **L3 Vulkan JEV**: 현재 `modal_confirm`만 연결돼 있어, Multichoice `>2` 선택지 트리거 + Stage 02~09 글로벌 퀘스트 점프(10홉 이상) 연동 필요.
