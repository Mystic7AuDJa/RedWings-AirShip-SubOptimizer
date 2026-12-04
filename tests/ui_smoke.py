"""UI smoke test against `redwings serve` (real Rust dispatcher behind the desktop UI).

Usage: python3 tests/ui_smoke.py [base_url] [screenshot_dir]
"""
import sys, os, time
from playwright.sync_api import sync_playwright

BASE = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8787/"
OUT = sys.argv[2] if len(sys.argv) > 2 else "/tmp/rw-shots"
os.makedirs(OUT, exist_ok=True)
errors = []


def check(cond, msg):
    print(("PASS " if cond else "FAIL ") + msg)
    if not cond:
        errors.append(msg)


with sync_playwright() as p:
    b = p.chromium.launch()
    pg = b.new_page(viewport={"width": 1366, "height": 900})
    pg.on("pageerror", lambda e: errors.append(f"page error: {e}"))
    pg.on("dialog", lambda d: d.accept())
    pg.goto(BASE)
    pg.wait_for_selector(".card", timeout=15000)
    check("Game data" in pg.inner_text("#status"), "status shows game data version")

    # First open: quick tour shows by itself, steps through the tabs, Done closes it.
    pg.wait_for_selector("#tourBack:not([hidden])", timeout=5000)
    check("Welcome" in pg.inner_text("#tourTitle"), "tour opens on first launch")
    check(pg.locator("#tourDots button").count() == 6, "tour has 6 steps")
    check(pg.locator("#tourPrev").is_hidden(), "no Back on first step")
    pg.screenshot(path=f"{OUT}/0a-tour-welcome.png")
    pg.locator("#tourNext").click()
    check(pg.locator("#tab-fleet.active").count() == 1 and pg.locator("#tabBar button.tour-spot[data-tab=fleet]").count() == 1, "step 1 spotlights Fleet")
    pg.keyboard.press("ArrowRight")
    check(pg.locator("#tab-voyage.active").count() == 1, "arrow key advances to Voyage step")
    pg.screenshot(path=f"{OUT}/0b-tour-step2.png")
    pg.locator("#tourPrev").click()
    check("1 ·" in pg.inner_text("#tourTitle"), "Back returns to step 1")
    pg.locator("#tourDots button").nth(5).click()
    check(pg.inner_text("#tourNext").strip().lower() == "done" and pg.locator("#tourSkip").is_hidden(), "last step shows Done, no Skip")
    pg.locator("#tourNext").click()
    check(pg.locator("#tourBack").is_hidden(), "Done closes the tour")
    check(pg.locator("#tab-fleet.active").count() == 1, "tour returns to the starting tab")
    check(pg.evaluate("localStorage.getItem('rw-howto-seen')") == "1", "tour marked as seen")

    # Help button top right opens the How-to panel; quick tour link and Esc work.
    box = pg.locator("#helpBtn").bounding_box()
    check(box and box["x"] > 1366 * 0.75 and box["y"] < 80, f"help button sits top right ({box})")
    pg.locator("#helpBtn").click()
    check(pg.locator("#helpBack").is_visible(), "help panel opens")
    help_txt = pg.inner_text(".help-body").lower()
    check(all(k in help_txt for k in ["fleet", "voyage planner", "optimizer", "leveling", "loot and prices", "airships", "settings and data", "shortcuts"]), "help covers every tab")
    pg.screenshot(path=f"{OUT}/0c-help.png")
    pg.locator("#helpTour").click()
    check(pg.locator("#tourBack").is_visible() and pg.locator("#helpBack").is_hidden(), "quick tour link swaps help for tour")
    pg.keyboard.press("Escape")
    check(pg.locator("#tourBack").is_hidden(), "Esc closes tour")
    pg.keyboard.press("F1")
    check(pg.locator("#helpBack").is_visible(), "F1 opens help")
    pg.keyboard.press("2")
    check(pg.locator("#tab-fleet.active").count() == 1, "tab keys ignored while help is open")
    pg.locator("#helpOk").click()
    check(pg.locator("#helpBack").is_hidden(), "Got it closes help")

    # Fleet: set rank 85 and build WSUC (Whale hull row 11, Shark stern 4, Unkiu bow 5, Coelacanth bridge 14).
    card = pg.locator(".card").first
    card.locator("input[data-f=rank]").fill("85")
    card.locator("input[data-f=rank]").dispatch_event("change")
    time.sleep(0.3)
    card = pg.locator(".card").first
    for slot, row in [("hull", "11"), ("stern", "4"), ("bow", "5"), ("bridge", "14")]:
        card.locator(f"select[data-slot={slot}]").select_option(row)
        time.sleep(0.2)
        card = pg.locator(".card").first
    code = pg.locator(".card .code").first.inner_text()
    check(code == "WSUC", f"fleet card shows build code WSUC (got {code})")
    stats = [x.inner_text() for x in pg.locator(".card .stat .v").all()[:5]]
    check(stats == ["118", "173", "183", "64", "134"], f"WSUC r85 stats {stats}")
    pg.screenshot(path=f"{OUT}/1-fleet.png", full_page=True)

    # Voyage: plan O then J on Deep-sea Site.
    pg.locator(".card [data-act=voyage]").first.click()
    pg.wait_for_selector("#tab-voyage.active")
    pg.locator("#vMap").select_option("1")
    time.sleep(0.3)
    for letter in ["O", "J"]:
        pg.locator(f"#vSectorList tr.click:has(td:text-is('{letter}'))").click()
        time.sleep(0.4)
    pg.wait_for_selector("#vResult table")
    res = pg.inner_text("#vResult")
    check("22h 51m" in res, "O→J duration 22h 51m")
    check("59 / 64" in res, "O→J distance 59 / range 64")
    check("472,449" in res, "O→J guaranteed EXP 472,449")
    pg.screenshot(path=f"{OUT}/2-voyage.png", full_page=True)

    # Swap order J, O then ask for fastest order.
    pg.locator("#vClear").click()
    for letter in ["J", "O"]:
        pg.locator(f"#vSectorList tr.click:has(td:text-is('{letter}'))").click()
        time.sleep(0.3)
    pg.wait_for_selector("#vResult table")
    check("23h 17m" in pg.inner_text("#vResult"), "J→O duration 23h 17m")
    pg.locator("#vFastest").click()
    time.sleep(1.5)
    chips = pg.inner_text("#vRoute")
    check(chips.index("O") < chips.index("J"), f"fastest order puts O first ({chips!r})")

    # Optimizer: gil per hour, fixed build, Deep-sea only, vendor prices (none loaded yet in this run).
    pg.locator("#tabBar button[data-tab=optimizer]").click()
    pg.locator("#oBuildMode").select_option("fixed")
    for cb in pg.locator("#oMaps input").all():
        if cb.get_attribute("value") != "1":
            cb.uncheck()
    pg.locator("#oRun").click()
    try:
        pg.wait_for_selector("#oResults table", timeout=60000)
    except Exception:
        pg.screenshot(path=f"{OUT}/fail-optimizer.png", full_page=True)
        print("DEBUG oInfo:", pg.inner_text("#oInfo"), "| toast:", pg.inner_text("#toast"), "| oSub:", pg.eval_on_selector("#oSub", "e => e.value"))
        raise
    rows = pg.locator("#oResults tr.click").count()
    check(rows > 0, f"optimizer returned {rows} rows")
    first = pg.locator("#oResults tr.click").first.inner_text()
    check("WSUC" in first, "fixed build used in results")
    pg.screenshot(path=f"{OUT}/3-optimizer.png", full_page=True)
    pg.locator("#oResults tr.click").first.click()
    pg.wait_for_selector("#tab-voyage.active")
    check(pg.locator("#vRoute .chip").count() >= 1, "result row opens in voyage planner")

    # Leveling 1 -> 30.
    pg.locator("#tabBar button[data-tab=leveling]").click()
    pg.locator("#lFrom").fill("1")
    pg.locator("#lExp").fill("0")
    pg.locator("#lTo").fill("30")
    pg.locator("#lRun").click()
    pg.wait_for_selector("#lResults table", timeout=120000)
    check(pg.locator("#lResults tr").count() > 5, "leveling plan has steps")
    check("voyages" in pg.inner_text("#lInfo"), "leveling summary shown")
    pg.screenshot(path=f"{OUT}/4-leveling.png", full_page=True)

    # Loot tab (vendor-only source to stay offline-friendly).
    pg.locator("#tabBar button[data-tab=loot]").click()
    pg.wait_for_selector("#pTable table", timeout=60000)
    check("Extravagant Salvaged Necklace" in pg.inner_text("#pTable"), "price table lists salvage")
    pg.locator("#slMap").select_option("1")
    pg.locator("#slSector").select_option("15")
    pg.locator("#slSector").dispatch_event("change")
    pg.wait_for_selector("#slResult table", timeout=20000)
    check("tier 3 pool" in pg.inner_text("#slResult").lower(), "sector loot pools shown")
    pg.screenshot(path=f"{OUT}/5-loot.png", full_page=True)

    # Airships + settings render.
    pg.locator("#tabBar button[data-tab=airships]").click()
    pg.wait_for_selector("#aSectors table")
    check("Sea of Clouds" in pg.inner_text("#aSectors"), "airship sectors listed")
    check("Voyage Spoil" in pg.inner_text("#aSectors") or "Cassia Log" in pg.inner_text("#aSectors"), "airship item lists shown")
    # Forum test vector: "Monster Hunter" (Invincible / Viltgance / Odyssey / Bronco) to Sector 24 = 26h23m.
    pg.locator("#aRank").fill("50"); pg.locator("#aRank").dispatch_event("change")
    for slot, row in [("hull", "2"), ("rigging", "26"), ("forecastle", "17"), ("aftcastle", "19")]:
        pg.locator(f"select[data-aslot={slot}]").select_option(row)
        time.sleep(0.2)
    stats = [x.inner_text() for x in pg.locator("#aStats .stat .v").all()]
    check(stats == ["126", "46", "154", "60", "122"], f"Monster Hunter stats {stats}")
    pg.locator("#aSectors tr.click").filter(has_text="Sector 24").first.click()
    pg.wait_for_selector("#aResult table", timeout=10000)
    check("1d 2h 23m" in pg.inner_text("#aResult"), "airship SC24 trip 26h23m")
    pg.locator("#aObjective").select_option("exp_per_hour")
    pg.locator("#aRank").fill("30"); pg.locator("#aRank").dispatch_event("change")
    pg.locator("#aRun").click()
    pg.wait_for_selector("#aResults table", timeout=60000)
    check(pg.locator("#aResults tr.click").count() > 0, "airship route search returns results")
    pg.locator("#aUnlockReset").click()
    time.sleep(0.3)
    check("discovered from" in pg.inner_text("#aSectors").lower(), "airship discovery tree shown")
    pg.locator("#alRun").click()
    pg.wait_for_selector("#alResults table", timeout=120000)
    check("50" in pg.inner_text("#alResults") and "voyages" in pg.inner_text("#alInfo"), "airship leveling plan reaches rank 50")
    pg.screenshot(path=f"{OUT}/6b-airship-level.png", full_page=True)
    pg.screenshot(path=f"{OUT}/6-airships.png", full_page=True)
    pg.locator("#tabBar button[data-tab=settings]").click()
    check("7.58" in pg.inner_text("#dInfo") or "Game data" in pg.inner_text("#dInfo"), "settings shows data info")
    pg.screenshot(path=f"{OUT}/7-settings.png", full_page=True)

    # Fleet persisted through save_json.
    pg.reload()
    pg.wait_for_selector("#tab-settings.active", timeout=15000)
    check(True, "last tab restored after reload (settings)")
    time.sleep(0.5)
    check(pg.locator("#tourBack").is_hidden(), "tour does not reappear after first open")
    pg.keyboard.press("1")
    pg.wait_for_selector(".card")
    check(pg.locator(".card .code").first.inner_text() == "WSUC", "fleet persisted across reload")
    b.close()

print("\n%d failure(s)" % len(errors))
for e in errors:
    print(" -", e)
sys.exit(1 if errors else 0)
