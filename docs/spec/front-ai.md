# Специфікація: налаштування фронтового ШІ — `front`, `garrison` і ключі верхнього рівня (DH 1.05.1)

Позначки: ✅ простежено в коді; 🔎 частково/непрямо; ❓ відкрите. Ця специфікація описує **читання** цих ключів,
поля AI-об'єкта, куди вони лягають, і типові значення. Як ними користується сам фронтовий ШІ — `military-ai.md`.
Реалізація — `dh-data::front` (`FrontAi`, `GarrisonAi`, `MilitaryFront`), підключена до `dh-data::ai::AiFile`.

Адреси — GOG 1.05.1 (`Darkest Hour.exe`, SHA-1 `b03be8ed…`). Steam-збірка — інший exe: у ділянці 0x5xxxxx–0x7Fxxxx
її адреси = GOG + 0x300 (звірено байтовими сигнатурами).

## 0. Хто що читає ✅

`A = [C+0x120]` — AI-об'єкт країни `C`. Значення в поля записують switch-и парсерів за індексом токена ключа
(таблиця токенів лише зіставляє рядок з індексом):

| парсер | блок | об'єкт |
|---|---|---|
| `0x6B3890` | верхній рівень AI-файлу | `A` |
| `0x6C0340` | `front = { … }` | `F = A+0x8FC` |
| `0x6BCD60` 🔎 | `garrison = { … }` | `G = A+0x2E0` |
| `0x6C4B70` | `military = { … }` | `A+0x366` (виробництво, `ai-production.md`) |

**Блок `military` ключів фронту не знає** ✅: його switch охоплює лише токени 0x456…0x530, а `max_front_ratio`
(0x43E), `evac_islands` (0x442), `use_offensive_supply` (0x443), `support_defense_prop` (0x437) тощо нижче — вони
йдуть у гілку «невідоме поле». Записані всередині `military`, вони не діють.

Скаляри, як і скрізь у AI-файлах (§1.3 `ai-production.md`), перезаписуються лише наявними ключами. Списки
(`max_front_ratios`, `exp_force_ratios`, `no_exp_forces_to`, `country_priorities`, `ignore`, `province_priorities`,
`area_multiplier`, `enemy_handicap`, `passivity`) при появі свого ключа читаються заново.

## 1. Повторений ключ

`Fields` у `dh-data::front` дає блок і як мапу, і як список ключів у порядку файлу. Ключ, записаний двічі в одному
блоці, читається за **першим** входженням — скан полів рушія спиняється на першому збігу. На реальних даних це
не грає ролі: жоден із файлів гри й мода не повторює ключ на верхньому рівні, у `front` чи `garrison`.

## 2. Верхній рівень (`0x6B3890`) ✅

| ключ | поле | тип | ванільне (`default.ai`) |
|---|---|---|---|
| `strat_redeploy_threshold` | `A+0xD0` | ціле (`atoi`) | 25 |
| `max_redeploying` | `A+0xD4` | float | — |
| `max_fuel_offensive` | `A+0xD8` | float | — |
| `max_front_ratio` | `A+0xE0` | float | 1.2 |
| `max_garrison_prop` / `min_garrison_prop` | `A+0xE4` / `A+0xE8` | float | 0.30 / 0.20 |
| `evac_islands` | `A+0xEC` | так/ні (байт) | — |
| `use_offensive_supply` | `A+0xED` | так/ні (байт) | — |
| `exp_force_ratio` | `A+0xB86` | float | 0.50 |
| `max_front_ratios` | список `A+0xB9C` | `{ TAG = n }` | `{ }` |
| `exp_force_ratios` | список `A+0xB8A` | `{ TAG = n }` | `{ }` |
| `no_exp_forces_to` | `A+0xB8` | теги | `{ }` |

«Так/ні» — `[токен+0x40C] == 0x111` (слово `yes`); будь-що інше — «ні». `—` означає: `default.ai` ключа не пише,
тож значення лишається з конструктора AI-об'єкта (❓ не простежено; `MilitaryFront` тримає `None`).

## 3. `front = { … }` (`0x6C0340`, `F = A+0x8FC`) ✅

| ключ | поле | ванільне | примітка |
|---|---|---|---|
| `enemy_reinf_days` | `F+0x04` (ціле) | 6 | |
| `strength`, `organisation`, `dig_in`, `soft_attack`, `hard_attack`, `ground_defense`, `river` | `F+0x08…0x20` | 1.0 | ваги оцінки бою |
| `frozen/snow/blizzard/storm/muddy_attack` | `F+0x24…0x34` | 1.0 | погода |
| `largefort`, `smallfort` | `F+0x38`, `F+0x3C` | — | ваги фортець; 96 файлів пишуть 1.0…3.0 |
| `occupied`, `owned` | `F+0x40`, `F+0x44` | 0.7 | |
| `jungle/mountain/swamp/forest/hill/urban_attack` | `F+0x48…0x5C` | 1.0 | місцевість |
| `support_defense_prop` | `F+0x60` | — | 71 файл пише 0.33 |
| `reserve_prop` | `F+0x64` | 0.1 | |
| `panic_ratio_vs_ai` / `_vs_human` | `F+0x68` / `F+0x6C` | 2.5 | |
| `base_attack_odds`, `min_attack_odds`, `max_attack_odds` | `F+0x70`, `F+0x74`, `F+0x78` | 1.3, 1.1, 3.0 | |
| `reinforce_odds`, `withdraw_odds` | `F+0x7C`, `F+0x80` | 1.3, 0.6 | |
| `front_leader_home`, `front_leader_overseas` | `F+0xC6`, `F+0xCA` (ціле, `atoi`; токени 0x683/0x684) | — | ваги вибору лідера театру вдома/за морем (military-ai.md §12); пишуть лише 2 файли Darkest Hour Full |
| `recklessness` | `F+0x84` (ціле) | 1 | **приймається лише 0…3**, інше число ігнорується (поле не змінюється) |
| `distrib_vs_ai` / `distrib_vs_human` | `F+0x88` / `F+0x8C` | `even` | див. нижче |
| `province_priorities` | список `F+0x94` | | |
| `enemy_handicap`, `passivity` | списки `F+0xA2`, `F+0xB4` | `{ }` | `{ TAG = n }` |

`distrib_*` порівнюється з чотирма токенами: `even` (0x43C) → 0, `reactive` (0x43D) → 1, `defensive` (0x25F) → 2,
`op_defensive` (0x25E) → 4; **будь-яке інше слово → 3**. Файли пишуть і п'яте слово, `offensive` (токен 0x25D
існує, але цей парсер його не перевіряє) — воно й дає 3. У `dh-data` це `Distrib::{Even, Reactive, Defensive,
Offensive, OpDefensive}` з дискримінантами 0, 1, 2, 3, 4; усі п'ять трапляються у файлах гри (тест на реальних
даних).

## 4. `garrison = { … }` (`G = A+0x2E0`) ✅

| ключ | поле | ванільне |
|---|---|---|
| `defend_overseas_beaches` | `G+0x04` (байт) | yes |
| `key_point_prio_mult`, `revolt_risk_mult` | `G+0x06`, `G+0x0A` | 1.0, 1.0 |
| `reserves` | `G+0x0E` (ціле) | — (136 файлів пишуть 0…80, найчастіше 20) |
| `beach`, `capital`, `human_border`, `war_target`, `opposing_alliance`, `claim_threat`, `unstable_border` | `G+0x12…0x2A` (цілі) | 10, 40, 0, 50, 50, 0, 0 |
| `ignore` | список `G+0x2E` | `{ }` |
| `country_priorities` | список `G+0x40` | `{ }` |
| `province_priorities` | список `G+0x56` | `{ }` |
| `war_zone_odds`, `home_multiplier`, `overseas_multiplier` | `G+0x64`, `G+0x68`, `G+0x6C` | 2.0, 1.0, 0.5 |
| `home_peace_cap` | `G+0x70` (ціле) | 100 |
| `area_multiplier` | список `G+0x78` | `{ }` |

Ролі ключів (зі ванільних коментарів): `beach` — пляжі рівня 2; `capital` — власна столиця; `human_border` —
кордон із союзником-людиною; `war_target` — обрана ціль війни; `opposing_alliance` — для нейтралів усі альянси
«ворожі»; `claim_threat` — країни з претензіями на нас; `unstable_border` — сусіди, що воюють з кимось іншим.

## 5. Приклад: Німеччина 1936 (ванільний `ai/ger_1936.ai`)

`recklessness = 2`, `enemy_reinf_days = 6`, `reserve_prop = 0.1`, `base/min/max_attack_odds = 1.3 / 1.1 / 3.0`,
`reinforce_odds = 1.2`, `withdraw_odds = 0.6`; `max_front_ratio = 1.2`, `max_garrison_prop = 0.30`;
`garrison`: `beach = 0`, `capital = 40`, `war_target = 50`, `home_multiplier = 1.0`, `overseas_multiplier = 1.0`,
`home_peace_cap = 20`. (У мода Darkest Hour Full той самий файл має `beach = 20`. Пізніший `beach = 0.1` у
файлі — ключ блоку `invasion`, не `garrison`.)

## 6. Реалізація в `dh-data`

* `dh-data::front::Fields` — блок як мапа + порядок ключів; `f32`/`i32`/`bool`/`word`/`block`/`map_f32`/`map_i32`/
  `iter`/`unknown`.
* `FrontAi`, `GarrisonAi`, `MilitaryFront` — типові значення й `apply`. `MilitaryFront` читає лише верхній рівень.
* `AiFile` читає ці блоки сам (ключі не потрапляють у список невідомих) і лишає в `other` решту
  (`invasion`, `trade`, `spyprefs`, …).
* Тести: `crates/dh-data/tests/real_data.rs::vanilla_ai_files` — значення Німеччини 1936; жоден з AI-файлів гри
  й мода не має невідомих ключів ні на верхньому рівні, ні всередині `front` і `garrison`; усі п'ять значень
  `distrib_*` трапляються.

## 7. Відкриті питання

1. Значення полів, які `default.ai` не пише (`support_defense_prop`, `reserves`, `max_redeploying`,
   `max_fuel_offensive`, `evac_islands`, `use_offensive_supply`, `largefort`, `smallfort`), з конструктора
   AI-об'єкта — ❓.
2. Що означає кожне значення `distrib_*` у розподілі військ — у `military-ai.md`.
