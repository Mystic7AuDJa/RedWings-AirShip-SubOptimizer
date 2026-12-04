# Red Wings: Enterprise v2

FFXIV Free Company submarine and airship planner, rewritten in Rust with a Tauri 2 desktop shell. It plans voyages with the game's real formulas, values loot with live marketboard prices from **Ascian Marketboard** (or Universalis directly), and searches routes and builds for the best gil or EXP per check-in window.

Game data: 7.58 (XIVAPI v2, key `a72e645591e5bf8b`), 143 submarine sectors on 7 maps, 40 submarine parts, 145 ranks, 25 airship sectors, 28 airship parts. Loot model: 208 million community voyage records.

## What changed from v1 (the HTML planner)

| v1 | v2 |
|---|---|
| Hand-typed sector data, guessed breakpoints and EXP | Sectors, parts, ranks pulled from game sheets; breakpoints and unlocks from SubmarineTracker; 0 hand-typed game values |
| `floor(dist*39.9)/speed + 61600/speed` per sector | Real formula: 3D coordinates, `floor(raw*3990/(speed*100)*60)` travel + `floor(min*7000/(speed*100)*60)` survey + 12 h fixed |
| No rank stat bonuses, airship parts all rank 1 | Rank bonuses (ranks 51-145), real airship part ranks 1/5/15/25/35/45/50 |
| Heuristic route suggestions | Exhaustive search of all 285,310 sector sets (1-5 sectors), fastest order that fits the build's range, branch and bound |
| No loot or gil model | Expected loot per sector from the community dataset, valued at max(vendor, after-tax market) |
| No fuel, repair or check-in window | Ceruleum and repair-kit costs, part damage per voyage, gil per check-in window |

## Install (Windows)

**Installer (recommended):** run `FFXIV-RedWings-Enterprise-Setup-<version>.exe`.
* Installs per user to `%LOCALAPPDATA%\Programs\Red Wings Enterprise` (no admin prompt).
* Start Menu entry **FFXIV - Red Wings Enterprise**, optional desktop shortcut, and an entry in Settings → Apps for uninstalling.
* Closes a running copy before updating. Updating over an older version keeps your fleet and settings.
* Checks for the Microsoft Edge WebView2 Runtime (built into Windows 11) and offers Microsoft's download page if it's missing.
* The uninstaller keeps your data unless you tick "Also delete my fleet, settings and price cache".

**Portable:** unzip the portable folder and run `red-wings.exe` with `WebView2Loader.dll` next to it.

Your fleet, settings and price cache live in `%APPDATA%\RedWingsEnterprise\`.

> The Windows build was cross-compiled on Linux (GNU target) and has not been launched on a real Windows machine yet. See "Testing status" below.

## Look and feel

* Five themes from the swatches in the top bar: **Enterprise** (navy and gold), **Sky Voyage** (light, coral), **Abyssal** (deep teal), **Moogle Pop** (light, pink) and **Gold Saucer** (purple and gold). The choice is saved.
* The ↕ button switches between comfy and compact spacing.
* Keys **1–7** switch tabs; **Ctrl+Enter** runs the current tab's main action (search, plan, refresh, fastest order).
* The app reopens on the tab you last used.
* Click a submarine's colour dot to give it its own colour; 📋 **Copy** in the Voyage Planner puts a one-line route summary on the clipboard for FC chat.
* Fonts: Nunito and Fredoka (SIL Open Font License, bundled).

## First run

On first open a six-step quick tour walks through the tabs (Skip, Back, Next, or the arrow keys). The **❓ Help** button at the top right (or **F1**) opens the full How-to at any time, with a link to replay the tour.

1. **Fleet tab**: set each submarine's rank, EXP and parts, or use **Import from SubmarineTracker** to read `submarine-sqlite.db` from the Dalamud plugin's config folder (subs, parts, ranks, unlocked sectors).
2. **Unlocked sectors**: tick what your FC has, or use "unlock everything a sub of rank N can reach". Until you set it, every sector counts as unlocked.
3. **Data & Settings → Price source**: pick Ascian or Universalis (see below), set the Ceruleum Tank value (tanks are not on the marketboard), save.
4. **Optimizer**: pick a sub, objective (gil/h, gil/voyage, EXP/h, EXP/voyage), check-in window, maps. Click a result to open it in the Voyage Planner.

## Ascian Marketboard integration

Red Wings reads Ascian's SQLite database **read-only**. It never writes to it.

1. Run an Ascian scan so prices are fresh (Ascian's own 24 h staleness rule is applied here too).
2. In **Data & Settings**, choose **Ascian Marketboard (local database)**.
3. Leave the path blank to auto-detect (searches `%APPDATA%` and `%LOCALAPPDATA%` for an `*ascian*` folder with a `.db`/`.sqlite` file), or **Browse…** to the file.
4. Click **Inspect**. It lists Ascian's tables and shows which ones were detected as listings and sales (it looks for item id, price per unit, world, HQ, quantity and timestamp columns).
5. If detection is wrong, paste a query into **Custom Ascian SQL**. It receives `?1` = item id and must return four columns: cheapest listing, recent/median sale price, units sold per day, last update (unix s or ms). Example:
   ```sql
   SELECT (SELECT MIN(price_per_unit) FROM listings WHERE item_id = ?1 AND world_id = 79 AND hq = 0),
          (SELECT price_per_unit FROM sales WHERE item_id = ?1 ORDER BY timestamp DESC LIMIT 1),
          (SELECT SUM(quantity) / 7.0 FROM sales WHERE item_id = ?1 AND timestamp > strftime('%s','now') - 604800),
          (SELECT MAX(timestamp) FROM sales WHERE item_id = ?1)
   ```
6. Save, then **Loot & Prices → Refresh prices**.

Defaults: world Cactuar (id 79), Aether DC; change both in **Data & Settings**. Cheapest listing uses that world when Ascian stores a world column, otherwise the whole DC.

**Universalis fallback**: the same item list (loot, parts, tanks, kits; ~460 items) is fetched from `/api/v2/aggregated/<world>/...` in 5 calls of up to 100 ids and cached for 24 h.

### How items are valued

`value = max(vendor price, market price × (1 − tax%) × thin-market factor)`

* Vendor price = `Item.PriceLow`. Salvaged and Extravagant Salvaged jewelry are **not** on the marketboard, so their vendor price is their whole value.
* Market price = cheapest listing (or recent sale, or the lower of the two; setting).
* Tax default 5% (5% in Limsa/Gridania/Ul'dah, 3% elsewhere).
* Items selling fewer than 1 unit/day get the thin-market factor (default 0.5).
* Prices older than 24 h are ignored (vendor value is used instead).

## How the math works

Short version (sources in Credits below):

* **Range check**: legs `floor(euclid3D × 0.035)` + each sector's `SurveyDistance` ≤ build Range.
* **Duration**: 12 h + per leg `floor(euclid3D × 3990 / (speed×100) × 60)` + per sector `floor(SurveyDurationmin × 7000 / (speed×100) × 60)`, computed in f32 in the same order as SubmarineTracker.
* **Stats**: four parts + rank bonus. Components must fit rank capacity.
* **EXP**: each sector's `ExpReward` × 1.00/1.25/1.50/1.75/2.00 from its own breakpoints (guaranteed mode by default).
* **Loot**: the build's Surveillance picks a bucket (below T2, T2, T3); the dataset says how often that bucket landed in each tier pool (a T3-capable build gets the Tier 3 pool only ~15.6% of the time at O/J). Retrieval picks the quantity range; Favor allows the "double dip" second reward, which is an estimate (setting: 0-1 weight).
* **Damage**: per part `Σ (335 + sector rank − part rank) × 7`, worst part, 30,000 condition → voyages until repair.
* **Search**: every 1-5 sector set per map, the Pareto front of orders by (range distance, travel distance), fastest order the build can reach; builds pruned to the Pareto front; branch and bound on an optimistic score. Rank 145, all maps, all builds: ~6 s.

Test vectors in `crates/rw-core/tests/vectors.rs` pin the port: O→J at speed 183 = 82,292 s, distance 59; J→O = 83,867 s, distance 64; WSUC rank 85 = Surv 118 / Ret 173 / Spd 183 / Rng 64 / Fav 134; O+J EXP 472,449 (guaranteed) / 566,940 (average); damage 5,026 → repair every 6 voyages.

**Airships** (community formula, calibrated): leg distance `floor(2D distance × 0.052)` from the workshop at (483, 927); Range = Σ legs + 13 per sector; travel `leg × 1150 / Speed` minutes; survey and the 12 h as for subs; no return leg. Airships have no rank stat bonus. The Airships tab plans routes, searches EXP/hour or fastest routes over all part combinations, builds a leveling plan to rank 50 along the discovery tree, and lists the items Teamcraft has recorded per sector with their current value.

**Sanity check against the community**: with the build fixed to WSUC at rank 85 and vendor-only values, the optimizer's top Deep-sea route is O→J, the known "Fight Club OJ" route.

## Command line

```
redwings update                       # refresh game data + loot dataset into ./data
redwings route --rank 85 --build WSUC O J [--prices universalis]
redwings search --rank 145 [--objective gil|gilvoyage|exp|expvoyage] [--window 24] [--maps 1,4] [--build Y+Y+YY]
               [--prices none|universalis|ascian=C:\path\ascian.db] [--tank 0] [--kit 1700] [--top 15]
redwings level --from 1 --to 90 [--window 24] [--swap 0.05]
redwings ascian C:\path\ascian.db     # print the detected Ascian schema
redwings serve --port 8787            # run the desktop UI in a browser against the real backend
```

Build codes: hull-stern-bow-bridge with S/U/W/C/Y, `+` per modified part (`W+S+U+C+`), `++` suffix for all modified (`SSUC++`), or Estelle digit codes (`3124`, `4改2改5改4改`).

## Build from source

Layout:

```
crates/rw-core     formulas, data model, loot EV, optimizer (pure, no I/O)
crates/rw-data     XIVAPI v2 + SubmarineTracker tables + loot dataset -> snapshot
crates/rw-prices   Ascian SQLite adapter, Universalis client + cache, valuation
crates/rw-app      app state + one `dispatch(cmd, args)` used by the app and dev server
crates/rw-cli      `redwings` command line and dev server
app/src-tauri      Tauri 2 shell (one `call` command)
app/ui             HTML/CSS/JS front end (no bundler)
data/              shipped snapshot (gamedata.json, loot.json)
tests/ui_smoke.py  Playwright end-to-end test against `redwings serve`
```

**Windows (native, official Tauri route)**: install Rust (MSVC) and the WebView2 runtime, then

```powershell
cargo install tauri-cli --version "^2"
cd app\src-tauri
cargo tauri build          # NSIS installer in target\release\bundle\nsis
```

**Linux cross-compile (what produced the shipped exe and installer)**: `./scripts/build-installer.sh` (needs `mingw-w64`, `nsis` and `rustup target add x86_64-pc-windows-gnu`). It runs the tests, builds `red-wings.exe` + `WebView2Loader.dll` + the CLI, and packs them with `app/installer/setup.nsi` into `dist/FFXIV-RedWings-Enterprise-Setup-<version>.exe`. `./scripts/build-windows-gnu.sh` alone gives the portable folder.

**Tests**: `cargo test --release --workspace` (16 tests), then `redwings serve --data /tmp/rw` and `python3 tests/ui_smoke.py`.

## Testing status

* Rust tests: 16/16 pass (incl. airship calibration against the forum's 81 route ranges and Sector 24 trip times, and leveling over the discovery tree).
* UI: 44/44 Playwright checks pass in Chromium against the real dispatcher (quick tour and help, fleet editing, O→J numbers, fastest order, optimizer, leveling, loot, airships, settings, persistence).
* Windows exe: compiles and links (GUI subsystem, icon resource, only system DLLs + WebView2Loader.dll). **Not yet launched on Windows.**
* Ascian adapter: tested against a synthetic schema only. If detection misses on your database, run **Inspect** and open an issue with what it shows.

## Troubleshooting

* **SmartScreen says "Windows protected your PC"**: the installer isn't code-signed. Click **More info → Run anyway**, or check the SHA-256 on the release page first (`Get-FileHash .\FFXIV-RedWings-Enterprise-Setup-<version>.exe`).
* **Blank or white window on start**: the WebView2 Runtime is missing (can happen on Windows 10). Re-run the installer and accept the download page, or install the Evergreen runtime from Microsoft and start the app again. Portable copy: keep `WebView2Loader.dll` next to `red-wings.exe`.
* **Installer can't replace files**: close Red Wings (and any `redwings-cli.exe` window) and run it again. It tries to close a running copy, but a hung process can hold the exe.
* **Ascian prices don't show**: run an Ascian scan first (prices older than 24 h are ignored), then **Inspect** in Data & Settings. If no listings/sales tables are detected, browse to the database by hand or use **Custom Ascian SQL**. Red Wings only reads that file; if a refresh fails while Ascian is scanning, wait for the scan to finish and refresh again.
* **Universalis prices fail**: check the connection and the world/DC in Data & Settings. The last good prices stay cached for 24 h; after that, items fall back to vendor value.
* **SubmarineTracker import finds nothing**: browse to `submarine-sqlite.db` in the plugin's config folder (Dalamud keeps plugin configs under `%APPDATA%\XIVLauncher\pluginConfigs\`) and make sure the game has saved your subs at least once with the plugin running.
* **Start over**: close the app and rename or delete `%APPDATA%\RedWingsEnterprise\` (fleet, settings and price cache). The uninstaller's "Also delete my fleet, settings and price cache" box does the same.

## Known limits

* **Airships**: times and Range use a community formula (SE forum Airship Guide, 2015) calibrated to the sheets: it matches 80 of 81 posted route ranges and the posted Sector 24 trips to the minute. Item lists per sector come from Teamcraft, but there are no drop rates, so airship gil is not estimated. The discovery tree comes from the community chart (not game data); discovery chance is roughly 1 in 3 per visit, while the leveling plan assumes each visit discovers.
* **Unlocks**: the unlock tree is known; whether a survey always unlocks the child is not confirmed. The leveling plan assumes it does.
* **Double dip**: the dataset counts second rewards but not which item they were; Red Wings assumes they follow the same pool (upper-bound estimate).
* **Loot odds** come from builds that uploaded data, mostly strong ones; weaker builds may do a bit worse.
* **Tanks**: not on the marketboard. Set your own value (FC credits, crafting cost), default 0.

## Changelog

* 2.1.2: drop the one-time data-folder migration from pre-2.0.4 builds; first public source release.
* 2.1.1: quick tour on first open; Help button (top right, F1) with the full how-to.
* 2.1.0: new look: sidebar, five themes, Nunito/Fredoka fonts, compact mode, keyboard shortcuts.
* 2.0.x: Rust rewrite; airship formula, discovery tree and leveling; installer; Ascian and Universalis prices.

## Credits and licenses

MIT (see LICENSE). Formulas, breakpoints and unlock tables follow [SubmarineTracker](https://github.com/Infiziert90/SubmarineTracker) by Infiziert90 (MIT). Loot data: [FFXIVGachaSpreadsheet](https://github.com/Infiziert90/FFXIVGachaSpreadsheet) `Submarines.json` (MIT), community-uploaded. Game sheets via [XIVAPI v2](https://v2.xivapi.com). Airship sector item lists: [FFXIV Teamcraft](https://github.com/ffxiv-teamcraft/ffxiv-teamcraft) (MIT). Airship formula: SE forum Airship Guide thread 245872 (Lauphin Faux, Nyalia, BonzaiFerroni, 2015). Prices via Ascian Marketboard / [Universalis](https://universalis.app). FINAL FANTASY XIV © SQUARE ENIX CO., LTD. Not affiliated with Square Enix.
