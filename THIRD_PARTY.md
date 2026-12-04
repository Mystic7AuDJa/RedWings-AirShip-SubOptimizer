# Third-party data and code

* **SubmarineTracker** by Infiziert90 — MIT License, Copyright (c) 2023 Infi. Voyage formulas (SubExplPretty.cs, Data/Voyage.cs, Data/Build.cs, Data/Sectors.cs) were ported to Rust; the breakpoint table (Data/Sectors.cs) and unlock table (Data/Unlocks.cs) are downloaded and parsed at data-refresh time. https://github.com/Infiziert90/SubmarineTracker
* **FFXIVGachaSpreadsheet** by Infiziert90 — MIT License, Copyright (c) 2023 Infi. `website/static/data/Submarines.json`, community-uploaded submarine loot records. https://github.com/Infiziert90/FFXIVGachaSpreadsheet
* **FFXIV Teamcraft** — MIT. `libs/data/src/lib/json/voyage-sources.json`, item-to-airship-sector membership. https://github.com/ffxiv-teamcraft/ffxiv-teamcraft
* **SE forum Airship Guide** (thread 245872, 2015) — airship travel formula (Lauphin Faux) and route Range / trip-time observations (Nyalia) used to calibrate the airship model. https://forum.square-enix.com/ffxiv/threads/245872-Airship-Guide
* **XIVAPI v2** — game sheet data (SubmarineExploration, SubmarineMap, SubmarinePart, SubmarineRank, AirshipExplorationPoint/Part/Level, Item). https://v2.xivapi.com
* **Universalis** — marketboard prices. https://universalis.app
* Game data and names: FINAL FANTASY XIV © SQUARE ENIX CO., LTD. All rights reserved. This project is not affiliated with or endorsed by Square Enix.

* **Nunito** and **Fredoka** fonts — SIL Open Font License 1.1, bundled in app/ui/fonts with their licence files.

Rust crates are used under their own licenses (MIT/Apache-2.0 for Tauri, serde, reqwest, rusqlite (bundled SQLite: public domain), regex, sha2, rmp-serde, tiny_http).
