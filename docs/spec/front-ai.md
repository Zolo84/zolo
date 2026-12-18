# Специфікація: фронт ШІ — `front`, `garrison` і garrison-ключі `military` (DH 1.05.1)

Позначки: ✅ простежено в коді; 🔎 частково/непрямо; ❓ відкрите. Ця специфікація описує **читання** цих ключів і
їхні типові значення; як ними користується щоденний крок ШІ — окрема тема (див. §7). Реалізація —
`dh-data::front` (`FrontAi`, `GarrisonAi`, `MilitaryFront`), підключена до `dh-data::ai::AiFile`.

## 0. Де ці ключі лежать

| ключ | блок | примітка |
|---|---|---|
| `max_front_ratio` | верхній рівень (деякі файли — у `military`) | у ванілі й моді найчастіше 1.2 |
| `max_front_ratios` | те саме | `{ TAG = n }`, перекриває `max_front_ratio` проти конкретних країн |
| `max_garrison_prop`, `min_garrison_prop` | верхній рівень | частки військ на гарнізони |
| `strat_redeploy_threshold`, `exp_force_ratio`, `exp_force_ratios`, `no_exp_forces_to` | верхній рівень | стратегічна передислокація й експедиційні сили |
| `front = { … }` | блок | налаштування фронту (нижче) |
| `garrison = { … }` | блок | пріоритети гарнізонів (нижче) |
| `evac_islands`, `use_offensive_supply`, `max_redeploying`, `max_fuel_offensive`, `reserve_prop`, `panic_ratio_*`, `enemy_reinf_days`, `base_attack_odds`, `min_attack_odds`, `max_attack_odds`, `reinforce_odds`, `withdraw_odds`, `max_factor` | `military` | частина з них пишеться і в `front`/на верхньому рівні — останнє прочитане значення й діє |

Скаляри, як і скрізь у AI-файлах (§1.3 `ai-production.md`), перезаписуються лише наявними ключами: чого новий файл не
містить — лишається від попереднього. Списки (`max_front_ratios`, `exp_force_ratios`, `no_exp_forces_to`,
`country_priorities`, `ignore`, `province_priorities`, `area_multiplier`, `enemy_handicap`, `passivity`) при появі свого
ключа читаються заново.

## 1. Порядок і повторення ключів

Парсер `dh-text` зберігає поля в тому порядку, у якому вони у файлі, тож `Fields` у `dh-data::front` дає обидва
подання: мапу (пошук за назвою) і список ключів у порядку файлу. **Повторений ключ читається за першим входженням** —
скан полів у рушії спиняється на першому збігу. Це не дрібниця: ванільні `front` і `garrison` блоки пишуть `beach`
двічі (пріоритет і «висадковий» поріг 0.1), а `ni`-версії файлів — ще й `max_front_ratio` поряд з `max_front_ratios`
(див. `front-ai` §5).

## 2. `front = { … }`

| ключ | типово | роль |
|---|---|---|
| `recklessness` | 1 (0…3) | наскільки ШІ перевищує бажані шанси, атакуючи |
| `distrib_vs_ai`, `distrib_vs_human` | `even` | як діляться війська, коли фронту потрібно більше, ніж є: `even` (пропорційно потребам) або `reactive`; будь-яке інше слово читається як `even` |
| `enemy_reinf_days` | 6 | днів очікування підкріплень супротивника перед атакою |
| `reserve_prop` | 0.1 | частка військ, що лишається в резерві |
| `panic_ratio_vs_ai` / `_vs_human` | 2.5 | перевага супротивника, за якої ШІ «панікує» |
| `base_attack_odds` | 1.3 | бажані шанси (сила атаки ÷ оборона) |
| `min_attack_odds` / `max_attack_odds` | 1.1 / 3.0 | межі, за якими атака не починається / не продовжується |
| `reinforce_odds` / `withdraw_odds` | 1.3 / 0.6 | посилення фронту / відступ |
| `strength`, `organisation`, `soft_attack`, `hard_attack`, `ground_defense`, `dig_in` | 1.0 | ваги оцінки бою |
| `occupied`, `owned` | 0.7 | ваги для окупованої й власної території |
| `frozen_attack`, `snow_attack`, `blizzard_attack`, `storm_attack`, `muddy_attack` | 1.0 | погодні ваги атаки |
| `jungle_attack`, `mountain_attack`, `swamp_attack`, `forest_attack`, `hill_attack`, `urban_attack`, `river` | 1.0 | ваги місцевості |
| `enemy_handicap`, `passivity` | `{ }` | множники за тегами країн (`{ SOV = 1.5 }`) |

Типові значення взяті з ванільного `ai/default.ai` (він же — основа для мінорних країн) і збігаються з
`dh-data::front::FrontAi::default`. Ключі `capital` та інші з `garrison` у `front` не належать, але невідомі ключі в
цих блоках не вадять: рушій журналює невідомий ключ і розбирає блок далі.

## 3. `garrison = { … }`

| ключ | типово | роль |
|---|---|---|
| `defend_overseas_beaches` | yes | тримати війська на заморських пляжах |
| `home_multiplier`, `overseas_multiplier` | 1.0, 0.5 | множники потреби вдома й за морем |
| `home_peace_cap` | 100 | стеля гарнізонної потреби вдома в мирі |
| `war_zone_odds` | 2.0 | перевага, потрібна в зоні бойових дій |
| `key_point_prio_mult`, `revolt_risk_mult` | 1.0, 1.0 | ваги ключових провінцій і ризику повстань |
| `beach` | 10 | пріоритет пляжу (рівень 2) |
| `capital` | 40 | пріоритет власної столиці |
| `human_border` | 0 | кордон із союзником-людиною (для ШІ ігнорується) |
| `war_target` | 50 | країна, яку ШІ обрав ціллю війни |
| `opposing_alliance` | 50 | для нейтралів усі альянси «ворожі» |
| `claim_threat` | 0 | країни з претензіями на нас |
| `unstable_border` | 0 | сусіди, що воюють з кимось іншим |
| `country_priorities`, `ignore` | `{ }` | `{ TAG = n }`, пріоритет (і «не чіпати») за країнами |
| `province_priorities` | `{ }` | `{ провінція = n }` |
| `area_multiplier` | `{ }` | `{ ключ = n }` |

## 4. `max_front_ratio` та інші верхні рівні

* `max_front_ratio` (типово 1.2) — у скільки разів фронт може перевищувати «нормальну» силу; `max_front_ratios`
  перекриває його для окремих країн (`{ TUR = 8.0 }`).
* `max_garrison_prop` / `min_garrison_prop` (0.30 / 0.20 у ванілі) — межі частки військ на гарнізони.
* `strat_redeploy_threshold` (25), `exp_force_ratio` (0.50), `exp_force_ratios` (експедиційні сили за країнами),
  `no_exp_forces_to` (перелік тегів, яким експедиційних сил не давати).

## 5. Приклад: Німеччина 1936 (мод Darkest Hour Full)

З `Mods/Darkest Hour Full/ai/ger_1936.ai`: `recklessness = 2`, `enemy_reinf_days = 6`, `reserve_prop = 0.1`,
`base/min/max_attack_odds = 1.3 / 1.1 / 3.0`, `reinforce_odds = 1.2`, `withdraw_odds = 0.6`; `max_front_ratio = 1.2`,
`max_garrison_prop = 0.30`; `garrison`: `beach = 20` (перше значення; далі у файлі є `beach = 0.1` для іншого блоку),
`capital = 40`, `war_target = 50`, `home_multiplier = 1.0`, `overseas_multiplier = 1.0`, `home_peace_cap = 20`.

## 6. Реалізація в `dh-data`

* `dh-data::front::Fields` — блок як мапа + порядок ключів; `f32`/`i32`/`bool`/`word`/`block`/`map_f32`/`map_i32`/
  `iter`/`unknown`.
* `FrontAi`, `GarrisonAi`, `MilitaryFront` — типові значення й `apply`.
* `AiFile` читає ці блоки сам (ключі не потрапляють у `AiFile::other`) і лишає в `other` решту
  (`invasion`, `trade`, `spyprefs`, …).
* Тести: `crates/dh-data/tests/real_data.rs::vanilla_ai_files` перевіряє значення Німеччини 1936 і те, що жоден із
  283 ванільних файлів не має невідомих ключів.

## 7. Відкриті питання

1. Якими полями AI-об'єкта `A` стають ці ключі (читання з `A`) — тема щоденної роботи ШІ (❓).
2. Чи завжди `max_front_ratio` з `military` перекриває верхній рівень (у файлах верхній іде першим) — ❓.
3. `distrib_vs_ai` = `reactive`: точний алгоритм розподілу (❓) — у щоденному кроці.
