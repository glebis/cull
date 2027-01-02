"""Exercise the real Sidebar with the Vite mock catalog only."""
import datetime
import os
import re
from pathlib import Path

from playwright.sync_api import expect, sync_playwright


def exercise(page):
    page.set_default_timeout(5000)
    page.goto(os.environ["CULL_E2E_URL"], wait_until="networkidle")
    assert page.evaluate("window.__CULL_E2E_MOCK__ === true")
    page.keyboard.press("Meta+1")
    expect(page.locator(".grid-cell").first).to_be_visible()
    today = datetime.date.today().strftime("%Y%m%d")
    titles = [today + " SD import", "20260209 Ufer – Evening portraits and reflections on the river",
              "20260209 " + "LongTitle" * 9] + [f"2026020{i} Ufer" for i in range(1, 4)] + ["Winter selects", "20240229 Archive"]
    page.evaluate("""async names => {
        const stores = await import('/src/lib/stores.ts');
        const rows = names.map((name,i)=>({name, id:'recent-'+i, kind:'collection', ts:Date.now()-i}));
        stores.collections.set(rows.map(r=>[r.id,r.name,0]));
        stores.recentScopes.set(rows);
    }""", titles)
    rail = page.locator(".recent-rail")
    rows = rail.locator("button")
    expect(rows).to_have_count(8)
    for width in (220, 168, 320):
        # Production uses a fixed 220px track. Resize both the track and its child.
        page.locator(".app-shell").evaluate(
            "(el,w)=>el.style.gridTemplateColumns=w+'px minmax(0, 1fr)'", width)
        page.locator(".sidebar").first.evaluate("(el,w)=>el.style.width=w+'px'", width)
        rows.nth(1).hover()
        expect(rows.nth(1)).to_have_attribute("title", re.compile("^"+re.escape(titles[1])+r"\n.+"))
        assert rail.bounding_box()["x"] + rail.bounding_box()["width"] <= page.locator(".grid-container").bounding_box()["x"]
        if os.getenv("CULL_PROOF"):
            rail.screenshot(path=Path(os.environ["CULL_PROOF"]) / f"recent-{width}.png")
        for i, title in enumerate(titles):
            row = rows.nth(i)
            expect(row).to_have_attribute("aria-label", title + ", Collection")
            if title=="Winter selects":
                expect(row).to_have_attribute("title",title)
            else:
                date=row.locator("time")
                expect(row).to_have_attribute("title", title+"\n"+date.text_content())
                if title.endswith(" Ufer"):
                    expect(date).to_be_visible()
                    assert date.bounding_box()["y"] >= row.locator(".item-label").bounding_box()["y"]+row.locator(".item-label").bounding_box()["height"]
                else:
                    expect(date).not_to_be_visible()
            # Date metadata must consume no horizontal title width, including hover.
            assert row.evaluate("el=>el.firstElementChild.clientWidth >= el.clientWidth-24"), (width,title)
            name = row.locator(".item-label")
            if title == "Winter selects":
                expect(name).to_have_text(title)
                expect(row.locator("time")).to_have_count(0)
            else:
                expect(name).to_have_text(title[9:])
                expect(row.locator("time")).to_have_attribute("datetime", f"{title[:4]}-{title[4:6]}-{title[6:8]}")
                if title.endswith("Archive"):
                    assert "2024" in row.locator("time").text_content()
            assert row.evaluate("""el=>el.scrollWidth<=el.clientWidth && el.offsetHeight<=48 &&
                el.firstElementChild.offsetWidth>32 && !el.querySelector(".scope-kind")""")
        # Hover changes no geometry: the native tooltip has the date and whole title.
        prior=rows.nth(1).locator(".item-label").bounding_box()
        page.mouse.move(900,600)
        rest=rows.nth(1).locator(".item-label").bounding_box()
        assert prior==rest
        if width >= 220:
            assert rows.first.evaluate("el=>el.offsetHeight<=32")
        print(width, rows.evaluate_all("els=>els.map(el=>el.offsetHeight)"))
    def active():
        return page.evaluate("""async () => {
            const {activeCollection} = await import('/src/lib/stores.ts');
            let value;
            activeCollection.subscribe(v=>value=v)();
            return value;
        }""")

    rows.first.focus()
    page.keyboard.press("Tab")
    expect(rows.nth(1)).to_be_focused()
    expect(rows.nth(1).locator("time")).to_be_visible()
    date=rows.nth(1).locator("time").bounding_box()
    label=rows.nth(1).locator(".item-label").bounding_box()
    assert date["y"]+date["height"]<=label["y"], (date,label)
    if os.getenv("CULL_PROOF"):
        rail.screenshot(path=Path(os.environ["CULL_PROOF"])/"recent-date-focus.png")
    page.keyboard.press("Enter")
    expect(rows.first).to_have_attribute("title", re.compile("^"+re.escape(titles[1])+r"\n.+"))
    expect(rail.locator('[aria-current=true]')).to_have_attribute("title", re.compile("^"+re.escape(titles[1])+r"\n.+"))
    assert active() == "recent-1"
    expect(rows.first).to_be_focused()
    page.keyboard.press("Tab")
    page.keyboard.press("Space")
    expect(rows.first).to_have_attribute("title", re.compile("^"+re.escape(titles[0])+r"\n.+"))
    expect(rail.locator('[aria-current=true]')).to_have_attribute("title", re.compile("^"+re.escape(titles[0])+r"\n.+"))
    assert active() == "recent-0"
    # A leading selection rail is a square-ended stroke, never a curved border.
    # Check actual computed radii in all sidebar widths, preserving focus/identity.
    selected = rail.locator('[aria-current=true]')
    selected.evaluate('el=>el.blur()')
    page.mouse.move(900,600)
    for width in (220,168,320):
        page.locator(".app-shell").evaluate(
            "(el,w)=>el.style.gridTemplateColumns=w+'px minmax(0, 1fr)'", width)
        page.locator(".sidebar").first.evaluate("(el,w)=>el.style.width=w+'px'", width)
        geometry=selected.evaluate("""el=>{const s=getComputedStyle(el);return [s.borderTopLeftRadius,
            s.borderBottomLeftRadius,s.boxShadow,s.backgroundColor]}""")
        assert geometry[0:2]==["0px","0px"] and geometry[2]!="none" and geometry[3]!="rgba(0, 0, 0, 0)", geometry
        assert selected.evaluate("el=>el.scrollWidth<=el.clientWidth")
        if os.getenv("CULL_PROOF"):
            rail.screenshot(path=Path(os.environ["CULL_PROOF"])/f"recent-selected-straight-{width}.png")


if __name__ == "__main__":
    with sync_playwright() as p:
        browser = p.chromium.launch(executable_path=os.getenv("CULL_E2E_BROWSER"))
        exercise(browser.new_page(viewport={"width": 1400, "height": 950}))
        browser.close()
