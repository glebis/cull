"""Proof composition UI against the isolated Vite mock, not real native exports."""
import os
from pathlib import Path
from playwright.sync_api import expect, sync_playwright


def exercise(page):
    url = os.environ["CULL_E2E_URL"]
    page.goto(url, wait_until="networkidle")
    assert page.evaluate("window.__CULL_E2E_MOCK__ === true")
    page.keyboard.press("Meta+1")
    expect(page.locator(".grid-cell").first).to_be_visible()

    def open_proof():
        page.keyboard.press("Meta+7")
        # ExportWorkspace, once present, keeps file exports and proofs separate.
        switch = page.get_by_role("button", name="Create proof PDF / slides")
        if switch.count():
            switch.click()
        expect(page.get_by_role("heading", name="Proofs & slides")).to_be_visible()

    open_proof()
    expect(page.get_by_text("Select images in Grid to create a proof.")).to_be_visible()
    expect(page.get_by_role("button", name="Create proof PDF")).to_be_disabled()
    expect(page.locator(".preview-card")).to_have_count(0)
    page.keyboard.press("Meta+1")
    page.locator(".grid-cell").nth(1).locator(".thumb").click()
    page.keyboard.press("Space")
    open_proof()
    expect(page.get_by_text("1 selected image", exact=True)).to_be_visible()
    expect(page.get_by_text("Uses Cull’s 800 px image previews.", exact=False)).to_be_visible()
    expect(page.locator(".preview-card")).to_have_count(1)
    expect(page.locator(".preview-label")).to_have_text("1. image-1.png")
    expect(page.get_by_role("button", name="Create proof PDF")).to_be_enabled()
    geometry = page.locator(".editorial-slide").evaluate("""el => {
        const image = el.querySelector('img'), frame = image.getBoundingClientRect(), page = el.getBoundingClientRect();
        return { fraction: frame.width / page.width, fit: getComputedStyle(image).objectFit };
    }""")
    assert geometry["fraction"] >= .80 and geometry["fit"] == "contain", geometry
    shots = os.environ.get("CULL_PROOF")
    if shots:
        page.locator(".export-view").screenshot(path=Path(shots) / "proof-desktop.png")
    # Proof rendering remains distinct from native output presets, and format
    # claims are actual renderer results.
    page.get_by_role("combobox", name="Output").select_option("web_responsive")
    expect(page.get_by_role("button", name="Save PNG slides")).to_be_enabled()
    page.get_by_role("button", name="Page text").click()
    page.get_by_role("textbox", name="Caption for image-1.png").fill("Selected proof")
    expect(page.locator(".preview-card")).to_contain_text("Selected proof")
    page.get_by_role("button", name="Save PNG slides").click()
    expect(page.get_by_text("1 PNG slide saved", exact=True).first).to_be_visible(timeout=20000)
    expect(page.get_by_role("button", name="Reveal in Finder")).to_be_visible()
    if shots:
        page.locator(".export-view").screenshot(path=Path(shots) / "proof-png-result.png")
    # PDF action saves pages and assembles one raster PDF.
    page.get_by_role("combobox", name="Output").select_option("portfolio_pdf")
    expect(page.get_by_role("button", name="Create proof PDF")).to_be_enabled()
    page.get_by_role("button", name="Create proof PDF").click()
    expect(page.get_by_text("Proof PDF · 1 page", exact=True).first).to_be_visible(timeout=20000)
    expect(page.get_by_text("PDF and its PNG pages saved in Cull’s export folder.")).to_be_visible()
    page.keyboard.press("Shift+.")
    page.keyboard.press("Shift+.")
    expect(page.locator(".image-only-grid img")).to_have_count(1)
    expect(page.locator(".master-panel")).to_have_count(0)
    expect(page.locator(".preview-label")).to_have_count(0)
    page.keyboard.press("Shift+.")
    expect(page.locator(".master-panel")).to_be_visible()
    if shots:
        page.set_viewport_size({"width": 720, "height": 780})
        page.locator(".export-view").screenshot(path=Path(shots) / "proof-narrow.png")
    print("PASS explicit proof selection, preview limit, caption, truthful PNG/PDF results and image-only mode (browser mock)")


if __name__ == "__main__":
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.getenv("CULL_E2E_BROWSER"))
        page = browser.new_page(viewport={"width": 1440, "height": 960})
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        try:
            exercise(page)
            assert not errors, errors
        finally:
            browser.close()
