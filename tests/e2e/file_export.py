"""Original-file export UI against a synthetic Vite mock; no native file writes."""
import os
from pathlib import Path
from playwright.sync_api import expect, sync_playwright


def exercise(page):
    url = os.environ["CULL_E2E_URL"]
    join = "&" if "?" in url else "?"
    page.goto(url + join + "selectionImages=3&fileExportFixture=1", wait_until="networkidle")
    assert page.evaluate("window.__CULL_E2E_MOCK__ === true")
    cells = page.get_by_role("gridcell")
    cells.nth(0).click()
    cells.nth(1).click(modifiers=["Shift"])
    cells.nth(2).click(modifiers=["Shift"])
    page.get_by_role("button", name="Export", exact=True).click()
    expect(page.get_by_text("3 images · Selected images")).to_be_visible()
    page.get_by_role("button", name="Choose…").click()
    page.get_by_role("combobox", name="Subfolder preset").select_option(label="Original session / recipe")
    expect(page.get_by_role("textbox", name="Subfolder template")).to_have_value("{source_session}/{recipe}")
    page.get_by_role("button", name="Preview destinations").click()
    preflight = page.get_by_role("region", name="Export preflight")
    expect(preflight.get_by_text("/mock/Delivery/20260607 Synthetic session/Originals", exact=False)).to_be_visible()
    expect(page.get_by_role("button", name="Copy 3 files")).to_be_enabled()
    shots = os.environ.get("CULL_PROOF")
    if shots:
        page.screenshot(path=Path(shots) / "file-export-preflight.png")
    page.evaluate('window.__CULL_E2E_FILE_EXPORT_FAIL__="img-1"')
    page.get_by_role("button", name="Copy 3 files").click()
    expect(page.get_by_text("Export incomplete")).to_be_visible()
    expect(page.get_by_text("2 of 3 copied · 1 failed · 0 remaining")).to_be_visible()
    if shots:
        page.screenshot(path=Path(shots) / "file-export-partial.png")
    page.evaluate("delete window.__CULL_E2E_FILE_EXPORT_FAIL__")
    page.get_by_role("button", name="Retry failed / remaining").click()
    expect(page.get_by_text("Export complete")).to_be_visible()
    expect(page.get_by_text("3 of 3 copied · 0 failed · 0 remaining")).to_be_visible()
    if shots:
        page.screenshot(path=Path(shots) / "file-export-complete.png")
    page.get_by_role("button", name="New export").click()
    page.get_by_role("combobox", name="Subfolder preset").select_option(label="Capture date")
    page.get_by_role("button", name="Preview destinations").click()
    expect(preflight.get_by_text("/mock/Delivery/20260607", exact=False)).to_be_visible()
    expect(page.get_by_role("button", name="Copy 3 files")).to_be_enabled()
    page.set_viewport_size({"width":800,"height":720})
    page.wait_for_timeout(300)
    if shots:
        page.screenshot(path=Path(shots) / "file-export-narrow.png")
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    print("PASS mock original-session and capture-date paths, exact count, partial retry and narrow layout")


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.getenv("CULL_E2E_BROWSER"), args=["--no-sandbox", "--disable-gpu", "--force-device-scale-factor=1"])
        page = browser.new_page(viewport={"width":1220,"height":820},device_scale_factor=1)
        errors=[]
        page.on("pageerror",lambda e: errors.append(str(e)))
        try:
            exercise(page)
            assert not errors,errors
        finally:
            browser.close()
