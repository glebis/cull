"""Real Sidebar layout and safe clipboard interactions using only Vite mock data."""
import os
from pathlib import Path
from playwright.sync_api import expect, sync_playwright


def exercise(page):
    page.set_default_timeout(10000)
    page.goto(os.environ["CULL_E2E_URL"], wait_until="networkidle")
    assert page.evaluate("window.__CULL_E2E_MOCK__ === true")
    page.keyboard.press("Meta+1")
    chip = page.locator(".clipboard-chip")
    expect(chip).to_contain_text("Off")
    chip.click()
    primary = page.get_by_role("button", name="Start capture")
    expect(primary).to_be_focused()
    panel = page.get_by_role("dialog", name="Clipboard capture")
    panel.locator("summary").click()
    expect(panel.get_by_text("Capture folder")).to_be_visible()
    expect(panel.get_by_role("checkbox")).not_to_be_checked()
    expect(panel.get_by_text("Source app and URL may be saved when available.")).to_be_visible()
    panel.locator("summary").click()
    for width in (168, 220, 320):
        page.locator(".app-shell").evaluate("(el,w)=>el.style.gridTemplateColumns=w+'px minmax(0, 1fr)'", width)
        page.locator(".sidebar").first.evaluate("(el,w)=>el.style.width=w+'px'", width)
        assert panel.evaluate("el=>el.scrollWidth<=el.clientWidth")
        assert chip.evaluate("el=>el.scrollWidth<=el.clientWidth && el.offsetHeight>=28")
        assert primary.evaluate("el=>el.offsetHeight>=28")
        if os.getenv("CULL_PROOF"):
            panel.screenshot(path=Path(os.environ["CULL_PROOF"]) / f"clipboard-{width}-idle.png")
        print(f"idle {width}px: {panel.bounding_box()}")
    primary.click()
    expect(page.get_by_role("button", name="Stop capture")).to_be_visible()
    # No automatic navigation to the new collection.
    assert page.evaluate("""async () => {
        const { activeCollection } = await import('/src/lib/stores.ts');
        let value; activeCollection.subscribe(v=>value=v)(); return value;
    }""") != "col_clipboard_mock"
    for width in (168, 220, 320):
        page.locator(".app-shell").evaluate("(el,w)=>el.style.gridTemplateColumns=w+'px minmax(0, 1fr)'", width)
        page.locator(".sidebar").first.evaluate("(el,w)=>el.style.width=w+'px'", width)
        panel.locator("summary").click()
        assert panel.evaluate("el=>el.scrollWidth<=el.clientWidth")
        assert chip.evaluate("el=>el.scrollWidth<=el.clientWidth && el.offsetHeight>=28")
        assert panel.locator("button").evaluate_all("els=>els.every(el=>el.offsetHeight>=28)")
        if os.getenv("CULL_PROOF"):
            panel.screenshot(path=Path(os.environ["CULL_PROOF"]) / f"clipboard-{width}-settings.png")
        panel.locator("summary").click()
        print(f"running {width}px: {panel.bounding_box()}")
    page.keyboard.press("Escape")
    expect(chip).to_be_focused()
    expect(panel).not_to_be_visible()
    chip.click()
    page.get_by_role("button", name="View captures").click()
    expect(panel).not_to_be_visible()
    assert page.evaluate("""async () => {
        const { activeCollection } = await import('/src/lib/stores.ts');
        let value; activeCollection.subscribe(v=>value=v)(); return value;
    }""") == "col_clipboard_mock"
    print("Explicit view, focus restoration, width and hit-area checks passed")


if __name__ == "__main__":
    with sync_playwright() as p:
        browser = p.chromium.launch(executable_path=os.getenv("CULL_E2E_BROWSER"))
        exercise(browser.new_page(viewport={"width": 1400, "height": 950}))
        browser.close()
