#!/usr/bin/env python3
"""Browser smoke coverage for the TEST_SCENARIOS.md happy paths.

This suite intentionally exercises the Vite browser build with the E2E Tauri
mock. It must not touch the real Cull database or native filesystem actions.
"""

import base64
import os
import re
import sys
from pathlib import Path
from typing import Callable

from playwright.sync_api import Page, expect, sync_playwright


URL = os.environ.get("CULL_E2E_URL", "http://127.0.0.1:1420")
SHOTS = Path(os.environ.get("CULL_E2E_SHOTS", "/tmp/cull-e2e"))
DEFAULT_CHROME_BETA = "/Applications/Google Chrome Beta.app/Contents/MacOS/Google Chrome Beta"
BROWSER_EXECUTABLE = os.environ.get("CULL_E2E_BROWSER", DEFAULT_CHROME_BETA)

# Fictional locations reported by the browser mock's CLI tool handlers (see
# src/lib/tauri-mock.ts). These never exist on the real filesystem.
MOCK_CLI_CANDIDATE_DIR = '/mock/bin'
MOCK_CLI_LINK_PATH = '/mock/bin/cull'


class Smoke:
    def __init__(self, page: Page, page_errors: list[str], only: str = "") -> None:
        self.page = page
        self.page_errors = page_errors
        self.failures: list[str] = []
        # Focused-run filter (CULL_E2E_ONLY): skip steps whose name does not
        # contain the given substring. Empty string runs everything.
        self.only = only.strip().lower()
        self.ran = 0

    def step(self, name: str, fn: Callable[[], None]) -> None:
        if self.only and self.only not in name.lower():
            print(f"  SKIP {name}")
            return
        self.ran += 1
        error_count = len(self.page_errors)
        try:
            wait_for_app(self.page)
            fn()
            new_errors = self.page_errors[error_count:]
            if new_errors:
                raise AssertionError("browser page error:\n" + "\n\n".join(new_errors))
            print(f"  PASS {name}")
        except Exception as exc:
            new_errors = self.page_errors[error_count:]
            details = str(exc)
            if new_errors and "browser page error:" not in details:
                details += "\nBrowser page errors:\n" + "\n\n".join(new_errors)
            self.failures.append(f"{name}: {details}")
            screenshot = SHOTS / f"{len(self.failures):02d}-{slug(name)}.png"
            self.page.screenshot(path=str(screenshot), full_page=True)
            print(f"  FAIL {name}")
            print(f"       {exc}")
            print(f"       screenshot: {screenshot}")

    def finish(self) -> None:
        if not self.failures:
            return
        print("\nFailures:")
        for failure in self.failures:
            print(f"  - {failure}")
        raise SystemExit(1)


def slug(value: str) -> str:
    return "".join(ch.lower() if ch.isalnum() else "-" for ch in value).strip("-")


def wait_for_app(page: Page, url: str = URL) -> None:
    page.goto(url)
    try:
        page.wait_for_load_state("networkidle", timeout=5_000)
    except Exception:
        page.wait_for_load_state("domcontentloaded")
    page.wait_for_function("() => window.__CULL_E2E_MOCK__ === true", timeout=15_000)
    if page.evaluate("() => window.__CULL_E2E_MOCK__ === true") is not True:
        raise AssertionError("CULL_E2E_MOCK is not active; start Vite through tests/e2e/run-e2e.sh")
    expect(page.locator(".tabbar")).to_be_visible()
    press(page, "Meta+1")
    wait_mode(page, "grid")
    expect(page.locator(".grid-container")).to_be_visible()
    expect(page.locator(".thumb").first).to_be_visible(timeout=10_000)


def press(page: Page, shortcut: str) -> None:
    page.keyboard.press(shortcut)
    page.wait_for_timeout(150)


def wait_mode(page: Page, mode: str) -> None:
    if mode in ("loupe", "compare"):
        expect(page.locator(f".{mode}-container")).to_be_visible(timeout=5_000)
    elif mode == "tinder":
        expect(page.locator(".tabbar .tab.active")).to_have_text("Speed Review")
    else:
        expect(page.locator(".tabbar .tab.active")).to_have_attribute("aria-label", mode.title())


def focused_label(page: Page) -> str:
    label = page.locator(".thumb.focused").first.get_attribute("aria-label")
    if not label:
        raise AssertionError("no focused thumbnail")
    return label


def focused_filename(page: Page) -> str:
    return focused_label(page).split(',', 1)[0].strip()


def thumb_label(page: Page, index: int) -> str:
    locator = page.locator(".thumb").nth(index)
    expect(locator).to_be_visible()
    label = locator.get_attribute("aria-label")
    if not label:
        raise AssertionError(f"thumbnail {index} has no aria-label")
    return label


def thumb_filename(page: Page, index: int) -> str:
    return thumb_label(page, index).split(',', 1)[0].strip()


def thumb_filenames(page: Page) -> list[str]:
    return [thumb_filename(page, index) for index in range(page.locator(".thumb").count())]


def expect_thumb_hidden(page: Page, filename: str, previous_count: int) -> None:
    expect(page.locator(".thumb")).to_have_count(previous_count - 1)
    assert filename not in thumb_filenames(page)


def last_thumb_label(page: Page) -> str:
    count = page.locator(".thumb").count()
    if count == 0:
        raise AssertionError("no thumbnails in grid")
    return thumb_label(page, count - 1)


def assert_thumb_focus_has_filename(page: Page, filename: str) -> None:
    expect(page.locator(".thumb.focused")).to_have_attribute("aria-label", re.compile(rf"^{re.escape(filename)}(?:,|$)"))


def statusbar_text(page: Page) -> str:
    return page.locator(".statusbar").inner_text()


def ensure_detection_boxes(page: Page, enabled: bool = True) -> None:
    if ("D:boxes" in statusbar_text(page)) != enabled:
        press(page, "d")
    if enabled:
        expect(page.locator(".statusbar")).to_contain_text("D:boxes")
    else:
        expect(page.locator(".statusbar")).not_to_contain_text("D:boxes")


def ensure_nsfw_mode(page: Page, mode: str) -> None:
    expected = f"B:nsfw:{mode}"
    for _ in range(4):
        if expected in statusbar_text(page):
            expect(page.locator(".statusbar")).to_contain_text(expected)
            return
        press(page, "b")
    raise AssertionError(f"could not reach {expected}")


def test_sidebar_folder_rename(page: Page) -> None:
    """S28b — folder context rename updates the sidebar through one backend action."""
    wait_for_app(page, f"{URL}?folderRename=1")
    page.locator('.folders-toggle[aria-expanded="false"]').click()
    row = page.locator('.folder-row').filter(has_text='folder-rename')
    expect(row).to_be_visible()
    row.click(button='right')
    rename = page.get_by_role('menuitem', name='Rename…')
    expect(rename).to_be_visible()
    rename.click()
    dialog = page.get_by_role('dialog', name='Rename Folder')
    expect(dialog).to_be_visible()
    dialog.locator('#text-input-dialog-input').fill('renamed')
    dialog.get_by_role('button', name='Rename').click()
    expect(page.locator('.folder-row').filter(has_text='renamed')).to_be_visible()
    expect(page.get_by_text('Folder renamed', exact=True)).to_be_visible()


def set_search_value(page: Page, value: str) -> None:
    page.locator(".command-input").evaluate(
        """(el, value) => {
            const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
            setter.call(el, value);
            el.dispatchEvent(new Event('input', { bubbles: true }));
        }""",
        value,
    )


def set_input_value(page: Page, selector: str, value: str) -> None:
    """Set a Svelte-bound input via the native setter + input event.

    Svelte's bind:value does not observe DOM-level `.value` assignments, so
    Playwright's fill() does not update the bound state. This mirrors
    set_search_value but for an arbitrary selector (e.g. the command palette).
    """
    page.locator(selector).evaluate(
        """(el, value) => {
            const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
            setter.call(el, value);
            el.dispatchEvent(new Event('input', { bubbles: true }));
        }""",
        value,
    )


def dispatch_key(page: Page, key: str, *, meta: bool = False, shift: bool = False) -> None:
    page.evaluate(
        """({ key, meta, shift }) => {
            window.dispatchEvent(new KeyboardEvent('keydown', {
                key,
                code: key === '\\\\' ? 'Backslash' : undefined,
                bubbles: true,
                metaKey: meta,
                shiftKey: shift,
            }));
        }""",
        {"key": key, "meta": meta, "shift": shift},
    )
    page.wait_for_timeout(150)


def test_view_switching(page: Page) -> None:
    cases = [
        ("Meta+1", "grid", ".grid-container", "Grid"),
        ("Meta+2", "loupe", ".loupe-container", "Loupe"),
        ("Meta+3", "compare", ".compare-container", "Compare"),
        ("Meta+4", "canvas", ".canvas-viewport", "Canvas"),
        ("Meta+5", "lineage", ".lineage-view", "Lineage"),
        ("Meta+6", "embeddings", ".embedding-explorer", "Embeddings"),
        ("Meta+7", "export", ".export-view", "Export"),
    ]
    for shortcut, mode, selector, label in cases:
        if shortcut == "Meta+7":
            dispatch_key(page, "7", meta=True)
        else:
            press(page, shortcut)
        wait_mode(page, mode)
        expect(page.locator(selector)).to_be_visible(timeout=5_000)
        expect(page.locator(".tab.active")).to_contain_text(label)

    press(page, "Meta+8")
    wait_mode(page, "tinder")
    expect(page.locator(".tinder-container")).to_be_visible(timeout=5_000)

    press(page, "Meta+1")
    press(page, "Control+Tab")
    wait_mode(page, "loupe")
    press(page, "Control+Shift+Tab")
    wait_mode(page, "grid")


def test_compare_statusbar_does_not_resize_layout(page: Page) -> None:
    wait_for_app(page, f"{URL}?longCompareNames=1")
    press(page, "Meta+3")
    wait_mode(page, "compare")

    expect(page.locator(".statusbar")).not_to_contain_text(" vs ")

    metrics = page.evaluate(
        """() => {
            const shell = document.querySelector('.app-shell').getBoundingClientRect();
            const compare = document.querySelector('.compare-container').getBoundingClientRect();
            const panels = [...document.querySelectorAll('.compare-container .panel')]
                .map((el) => el.getBoundingClientRect());
            return {
                windowWidth: window.innerWidth,
                bodyScrollWidth: document.documentElement.scrollWidth,
                shellWidth: shell.width,
                compareWidth: compare.width,
                leftPanelWidth: panels[0].width,
                rightPanelWidth: panels[1].width,
            };
        }"""
    )

    assert metrics["bodyScrollWidth"] <= metrics["windowWidth"] + 1, metrics
    assert abs(metrics["shellWidth"] - metrics["windowWidth"]) <= 1, metrics
    assert abs(metrics["compareWidth"] - metrics["windowWidth"]) <= 1, metrics
    assert abs(metrics["leftPanelWidth"] - metrics["rightPanelWidth"]) <= 2, metrics


def test_compare_shift_period_cycles_to_image_only(page: Page) -> None:
    press(page, "Meta+3")
    wait_mode(page, "compare")

    def metrics() -> dict:
        return page.evaluate(
            """() => {
                const container = document.querySelector('.compare-container');
                const active = document.querySelector('.compare-container .panel.active');
                const divider = document.querySelector('.compare-container .divider');
                const activeStyle = active ? getComputedStyle(active) : null;
                const dividerStyle = divider ? getComputedStyle(divider) : null;
                return {
                    imageOnly: container?.classList.contains('images-only') ?? false,
                    statusbarCount: document.querySelectorAll('.statusbar').length,
                    labelCount: document.querySelectorAll('.compare-container .label').length,
                    metaCount: document.querySelectorAll('.compare-container .meta').length,
                    activeBorderTopWidth: activeStyle?.borderTopWidth ?? '',
                    panelPaddingTop: activeStyle?.paddingTop ?? '',
                    dividerWidth: dividerStyle?.width ?? '',
                };
            }"""
        )

    press(page, "Shift+.")
    zen = metrics()
    assert zen["statusbarCount"] == 0, zen
    assert zen["imageOnly"] is False, zen
    assert zen["labelCount"] == 2, zen
    assert zen["metaCount"] == 2, zen
    assert zen["activeBorderTopWidth"] == "2px", zen

    press(page, "Shift+.")
    image_only = metrics()
    assert image_only["statusbarCount"] == 0, image_only
    assert image_only["imageOnly"] is True, image_only
    assert image_only["labelCount"] == 0, image_only
    assert image_only["metaCount"] == 0, image_only
    assert image_only["activeBorderTopWidth"] == "0px", image_only
    assert image_only["panelPaddingTop"] == "0px", image_only
    assert image_only["dividerWidth"] == "0px", image_only

    press(page, "Shift+.")
    wait_mode(page, "compare")
    normal = metrics()
    assert normal["imageOnly"] is False, normal
    assert normal["labelCount"] == 2, normal
    assert normal["metaCount"] == 2, normal


def test_export_shift_period_cycles_to_image_only(page: Page) -> None:
    press(page, "Meta+1")
    press(page, "Home")
    if page.locator(".thumb.focused").get_attribute("aria-selected") != "true":
        press(page, "Space")
    press(page, "Meta+7")
    wait_mode(page, "export")
    page.get_by_role("button", name="Create proof PDF / slides").click()
    expect(page.locator(".master-panel")).to_be_visible(timeout=10_000)
    expect(page.locator(".preview-card").first).to_be_visible(timeout=10_000)

    def metrics() -> dict:
        return page.evaluate(
            """() => {
                const view = document.querySelector('.export-view');
                const grid = document.querySelector('.image-only-grid');
                const firstImage = document.querySelector('.image-only-grid img');
                const firstImageBox = firstImage?.getBoundingClientRect();
                const viewBox = view?.getBoundingClientRect();
                return {
                    imageOnly: view?.classList.contains('images-only') ?? false,
                    statusbarCount: document.querySelectorAll('.statusbar').length,
                    masterPanelCount: document.querySelectorAll('.master-panel').length,
                    buttonCount: document.querySelectorAll('.export-view button').length,
                    selectCount: document.querySelectorAll('.export-view select').length,
                    labelCount: document.querySelectorAll('.export-view .preview-label').length,
                    slideTextCount: document.querySelectorAll('.export-view .headline, .export-view .body, .export-view .caption, .export-view .label').length,
                    imageOnlyGridCount: grid ? 1 : 0,
                    imageOnlyImageCount: document.querySelectorAll('.image-only-grid img').length,
                    firstImageWidth: firstImageBox?.width ?? 0,
                    firstImageHeight: firstImageBox?.height ?? 0,
                    viewWidth: viewBox?.width ?? 0,
                    viewHeight: viewBox?.height ?? 0,
                };
            }"""
        )

    press(page, "Shift+.")
    zen = metrics()
    assert zen["statusbarCount"] == 0, zen
    assert zen["imageOnly"] is False, zen
    assert zen["masterPanelCount"] == 1, zen
    assert zen["labelCount"] > 0, zen

    press(page, "Shift+.")
    image_only = metrics()
    assert image_only["statusbarCount"] == 0, image_only
    assert image_only["imageOnly"] is True, image_only
    assert image_only["masterPanelCount"] == 0, image_only
    assert image_only["buttonCount"] == 0, image_only
    assert image_only["selectCount"] == 0, image_only
    assert image_only["labelCount"] == 0, image_only
    assert image_only["slideTextCount"] == 0, image_only
    assert image_only["imageOnlyGridCount"] == 1, image_only
    assert image_only["imageOnlyImageCount"] > 0, image_only
    assert image_only["firstImageWidth"] >= image_only["viewWidth"] * 0.2, image_only
    assert image_only["firstImageHeight"] >= image_only["viewHeight"] * 0.2, image_only

    press(page, "Shift+.")
    wait_mode(page, "export")
    normal = metrics()
    assert normal["imageOnly"] is False, normal
    assert normal["masterPanelCount"] == 1, normal
    assert normal["labelCount"] > 0, normal


def test_grid_navigation(page: Page) -> None:
    press(page, "Meta+1")
    wait_mode(page, "grid")
    assert_thumb_focus_has_filename(page, "image-0.png")

    press(page, "ArrowRight")
    assert_thumb_focus_has_filename(page, "image-1.png")

    expected_last = last_thumb_label(page)
    press(page, "End")
    expect(page.locator(".thumb.focused")).to_have_attribute("aria-label", expected_last)

    press(page, "Home")
    assert_thumb_focus_has_filename(page, "image-0.png")

    press(page, "PageDown")
    assert focused_filename(page) != "image-0.png"

    press(page, "Enter")
    wait_mode(page, "loupe")
    press(page, "Escape")
    wait_mode(page, "grid")

    page.locator(".thumb").nth(2).dblclick()
    wait_mode(page, "loupe")
    press(page, "Escape")
    wait_mode(page, "grid")


def test_loupe_navigation(page: Page) -> None:
    press(page, "Meta+1")
    press(page, "Home")
    press(page, "Enter")
    wait_mode(page, "loupe")
    ensure_nsfw_mode(page, "show")
    overlay = page.locator(".overlay-bar")
    frame = page.locator(".loupe-container .image-frame")

    def expect_photo(number: int) -> None:
        expect(overlay.locator(".filename")).to_have_text(f"image-{number}.png")
        expect(overlay.locator(".dim")).to_have_text("1920x1080")
        # The extension already communicates PNG; avoid duplicating it.
        expect(overlay.locator(".fmt")).to_have_count(0)
        expect(frame).to_have_attribute("data-agent-image-id", f"img-{number}")
        expect(frame.locator("img").first).to_have_attribute("alt", f"image-{number}.png")

    expect_photo(0)
    press(page, "ArrowRight")
    expect_photo(1)

    zoom = overlay.locator(".zoom")
    fit = int(zoom.inner_text().removesuffix("%"))
    press(page, "+")
    assert int(zoom.inner_text().removesuffix("%")) > fit

    press(page, "Home")
    expect(zoom).to_have_text(f"{fit}%")
    expect(frame.locator("img").first).to_have_attribute("style", re.compile(r"scale\(1\)"))
    expect_photo(1)

    page.locator(".loupe-container").dblclick()
    wait_mode(page, "grid")

    # Fixture declares JPEG content with a .png filename. A mismatched format
    # must be explicit, not silently hidden by the minimal overlay.
    wait_for_app(page, f"{URL}?loupeFormatMismatch=1")
    page.locator(".thumb").nth(1).dblclick()
    wait_mode(page, "loupe")
    expect(overlay.locator(".filename")).to_have_text("image-1.png")
    expect(overlay.locator(".fmt")).to_have_text("jpg")
    expect(frame).to_have_attribute("data-agent-image-id", "img-1")
    page.keyboard.press("Escape")
    wait_mode(page, "grid")


def test_rating_decision_and_selection(page: Page) -> None:
    press(page, "Meta+1")
    press(page, "Home")

    press(page, "0")
    expect(page.locator(".thumb.focused .rating .star")).to_have_count(0)

    press(page, "5")
    expect(page.locator(".thumb.focused .rating .star")).to_have_count(5)

    dispatch_key(page, "a")
    expect(page.locator(".thumb.focused .badge.accept")).to_be_visible()
    rejected_filename = focused_filename(page)
    previous_count = page.locator(".thumb").count()
    dispatch_key(page, "x")
    expect_thumb_hidden(page, rejected_filename, previous_count)
    dispatch_key(page, "a")
    expect(page.locator(".thumb.focused .badge.accept")).to_be_visible()
    dispatch_key(page, "u")
    expect(page.locator(".thumb.focused .badge")).to_have_count(0)

    press(page, "Space")
    expect(page.locator(".statusbar")).to_contain_text("1 selected")
    page.locator(".thumb").nth(4).click(modifiers=["Shift"])
    expect(page.locator(".statusbar")).to_contain_text("5 selected")


def test_search_and_command_palette(page: Page) -> None:
    press(page, "Meta+1")
    press(page, "/")
    expect(page.locator(".command-input")).to_be_visible()
    set_search_value(page, "landscape 4 stars")
    press(page, "Enter")
    expect(page.locator(".parsed-rules")).to_be_visible(timeout=5_000)
    expect(page.locator(".filter-summary")).to_be_visible()
    page.get_by_role("button", name="Edit filters").click()
    expect(page.get_by_role("button", name="Hide filters")).to_be_visible()
    expect(page.locator(".save-btn")).to_be_visible()

    page.locator(".command-input").press("Escape")
    expect(page.locator(".command-input")).to_have_count(0)

    press(page, "Meta+K")
    expect(page.locator(".palette-panel")).to_be_visible()
    set_input_value(page, ".palette-input", "loupe")
    expect(page.locator(".palette-row").first).to_contain_text("Loupe View")
    page.locator(".palette-input").press("Enter")
    wait_mode(page, "loupe")

    press(page, "Meta+Shift+P")
    expect(page.locator(".palette-panel")).to_be_visible()
    expect(page.locator(".palette-subtitle")).to_contain_text("Commands")
    page.locator(".palette-input").press("Escape")
    expect(page.locator(".palette-panel")).to_have_count(0)


def test_chrome_and_detection_controls(page: Page) -> None:
    press(page, "Meta+1")
    expect(page.locator(".sidebar")).to_be_visible()
    dispatch_key(page, "\\")
    expect(page.locator(".sidebar")).to_have_count(0)
    dispatch_key(page, "\\")
    expect(page.locator(".sidebar")).to_be_visible()

    press(page, "Shift+.")
    expect(page.locator(".tabbar")).to_have_count(0)
    expect(page.locator(".statusbar")).to_have_count(0)
    press(page, "Escape")
    expect(page.locator(".tabbar")).to_be_visible()

    ensure_detection_boxes(page, True)
    press(page, "Meta+2")
    wait_mode(page, "loupe")
    ensure_nsfw_mode(page, "show")
    press(page, "i")
    expect(page.locator(".inspector")).to_be_visible()
    expect(page.locator(".inspector")).to_contain_text("person")
    ensure_nsfw_mode(page, "hide")
    ensure_nsfw_mode(page, "show")
    press(page, "Escape")


def test_embeddings_and_empty_states(page: Page) -> None:
    press(page, "Meta+6")
    expect(page.locator(".embedding-explorer")).to_be_visible(timeout=10_000)
    expect(page.locator(".embedding-explorer")).to_have_attribute("aria-label", "Visual embeddings")
    expect(page.locator(".embedding-explorer")).to_contain_text("CLIP")
    page.get_by_role("button", name="Configure embedding model").click()
    provider = page.get_by_role("combobox", name="Embedding provider")
    expect(provider).to_be_visible()
    expect(provider.locator("option")).to_have_count(6)
    assert provider.locator("option").all_text_contents()[:3] == [
        "CLIP ViT-B/32", "DINOv2 ViT-S/14", "Gemini Embedding 2"
    ]

    press(page, "Meta+1")
    expect(page.locator(".grid-container")).to_be_visible()


# --- NEW HIGH-PRIORITY SCENARIOS ---


def test_view_mode_cmd_numbers(page: Page) -> None:
    """S01 — Each Cmd+N shortcut switches to the correct view and back."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    # Cmd+2 -> loupe
    press(page, "Meta+2")
    wait_mode(page, "loupe")
    expect(page.locator(".tab.active")).to_contain_text("Loupe")

    # Cmd+3 -> compare
    press(page, "Meta+3")
    wait_mode(page, "compare")
    expect(page.locator(".tab.active")).to_contain_text("Compare")

    # Cmd+4 -> canvas
    press(page, "Meta+4")
    wait_mode(page, "canvas")
    expect(page.locator(".tab.active")).to_contain_text("Canvas")

    # Cmd+5 -> lineage
    press(page, "Meta+5")
    wait_mode(page, "lineage")
    expect(page.locator(".tab.active")).to_contain_text("Lineage")

    # Cmd+6 -> embeddings
    press(page, "Meta+6")
    wait_mode(page, "embeddings")
    expect(page.locator(".tab.active")).to_contain_text("Embeddings")

    # Cmd+7 -> export
    dispatch_key(page, "7", meta=True)
    wait_mode(page, "export")
    expect(page.locator(".tab.active")).to_contain_text("Export")

    # Cmd+8 -> tinder
    press(page, "Meta+8")
    wait_mode(page, "tinder")

    # Return to grid
    press(page, "Meta+1")
    wait_mode(page, "grid")


def test_tab_cycling(page: Page) -> None:
    """S01 — Tab cycles forward through views, Shift+Tab cycles backward."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    # Ctrl+Tab cycles forward: grid -> loupe -> compare -> canvas -> ...
    press(page, "Control+Tab")
    wait_mode(page, "loupe")

    press(page, "Control+Tab")
    wait_mode(page, "compare")

    press(page, "Control+Tab")
    wait_mode(page, "canvas")

    # Ctrl+Shift+Tab cycles backward: canvas -> compare
    press(page, "Control+Shift+Tab")
    wait_mode(page, "compare")

    press(page, "Control+Shift+Tab")
    wait_mode(page, "loupe")

    press(page, "Control+Shift+Tab")
    wait_mode(page, "grid")


def test_grid_hjkl_navigation(page: Page) -> None:
    """S02 — h/j/k/l and arrow keys move focus in grid."""
    press(page, "Meta+1")
    wait_mode(page, "grid")
    press(page, "Home")
    assert_thumb_focus_has_filename(page, "image-0.png")

    # l moves right (same as ArrowRight)
    dispatch_key(page, "l")
    assert_thumb_focus_has_filename(page, "image-1.png")

    # h moves left (same as ArrowLeft)
    dispatch_key(page, "h")
    assert_thumb_focus_has_filename(page, "image-0.png")

    # j moves down (one row)
    dispatch_key(page, "j")
    assert focused_filename(page) != "image-0.png", "j should move focus down"

    # k moves back up
    dispatch_key(page, "k")
    assert_thumb_focus_has_filename(page, "image-0.png")


def test_grid_home_end(page: Page) -> None:
    """S02 — Home jumps to first image, End to last."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    expected_last = last_thumb_label(page)
    press(page, "End")
    expect(page.locator(".thumb.focused")).to_have_attribute("aria-label", expected_last)

    press(page, "Home")
    assert_thumb_focus_has_filename(page, "image-0.png")


def test_thumbnail_state_aria_labels(page: Page) -> None:
    press(page, "Meta+1")
    wait_mode(page, "grid")
    press(page, "Home")

    expect(page.locator(".thumb.focused")).to_have_attribute("aria-label", re.compile(r"rating 0"))
    expect(page.locator(".thumb.focused")).to_have_attribute("aria-label", re.compile(r"decision undecided"))
    expect(page.locator(".thumb.focused")).to_have_attribute("aria-label", re.compile(r"source "))
    expect(page.locator(".thumb.focused")).to_have_attribute("aria-label", re.compile(r"not selected"))
    expect(page.locator(".thumb.focused")).to_have_attribute("aria-label", re.compile(r"present"))

    press(page, "1")
    expect(page.locator(".thumb.focused")).to_have_attribute("aria-label", re.compile(r"rating 1"))

    press(page, "a")
    expect(page.locator(".thumb.focused")).to_have_attribute("aria-label", re.compile(r"decision accept"))

    press(page, "Space")
    expect(page.locator(".thumb.focused")).to_have_attribute("aria-label", re.compile(r"selected"))


def test_star_ratings(page: Page) -> None:
    """S09 — Direct 1-5 star rating, 0 to clear, chord s+N."""
    press(page, "Meta+1")
    wait_mode(page, "grid")
    press(page, "Home")

    # Clear any existing rating
    press(page, "0")
    expect(page.locator(".thumb.focused .rating .star")).to_have_count(0)

    # Direct press 1 -> 1 star
    press(page, "1")
    expect(page.locator(".thumb.focused .rating .star")).to_have_count(1)

    # Direct press 3 -> 3 stars
    press(page, "3")
    expect(page.locator(".thumb.focused .rating .star")).to_have_count(3)

    # Direct press 5 -> 5 stars
    press(page, "5")
    expect(page.locator(".thumb.focused .rating .star")).to_have_count(5)

    # Press 0 -> clear
    press(page, "0")
    expect(page.locator(".thumb.focused .rating .star")).to_have_count(0)

    # Chord: s then 4
    press(page, "s")
    expect(page.locator(".statusbar")).to_contain_text("Rate: press 1-5")
    press(page, "4")
    expect(page.locator(".thumb.focused .rating .star")).to_have_count(4)

    # Clean up
    press(page, "0")


def test_accept_reject_undecided(page: Page) -> None:
    """S10 — a/x/u update decisions and hide rejected images by default."""
    press(page, "Meta+1")
    wait_mode(page, "grid")
    press(page, "Home")

    dispatch_key(page, "u")
    expect(page.locator(".thumb.focused .badge")).to_have_count(0)

    # a -> accept (green check badge)
    dispatch_key(page, "a")
    expect(page.locator(".thumb.focused .badge.accept")).to_be_visible()

    # x -> reject and hide the image from the default library view
    rejected_filename = focused_filename(page)
    previous_count = page.locator(".thumb").count()
    dispatch_key(page, "x")
    expect_thumb_hidden(page, rejected_filename, previous_count)

    # a then u -> undecided (no badge) on the next visible image
    dispatch_key(page, "a")
    expect(page.locator(".thumb.focused .badge.accept")).to_be_visible()
    dispatch_key(page, "u")
    expect(page.locator(".thumb.focused .badge")).to_have_count(0)


def test_trash_escape_confirm_and_undo(page: Page) -> None:
    """S26 — Trash requires confirmation, Escape cancels, and undo restores."""
    press(page, "Meta+1")
    wait_mode(page, "grid")
    press(page, "Home")
    before = thumb_filenames(page)
    intended = focused_filename(page)

    page.keyboard.press("Backspace")
    dialog = page.get_by_role("dialog", name="Move to Trash")
    expect(dialog).to_be_visible()
    page.keyboard.press("Escape")
    expect(dialog).to_be_hidden()

    page.evaluate("window.dispatchEvent(new CustomEvent('reload-images'))")
    page.wait_for_timeout(500)
    expect(page.locator(".thumb")).to_have_count(len(before))
    assert thumb_filenames(page) == before, "Escape changed thumbnail identity or order after reload"

    page.keyboard.press("Backspace")
    page.get_by_role("button", name="Move to Trash", exact=True).click()
    expect(page.locator(".thumb")).to_have_count(len(before) - 1)

    # The removal must survive the same backend reload used by filesystem and undo events.
    page.evaluate("window.dispatchEvent(new CustomEvent('reload-images'))")
    page.wait_for_timeout(500)
    expect(page.locator(".thumb")).to_have_count(len(before) - 1)
    after_confirm = thumb_filenames(page)
    assert intended not in after_confirm, f"Confirmed Trash did not remove {intended}"
    assert after_confirm == [filename for filename in before if filename != intended]

    press(page, "Meta+z")
    expect(page.locator(".thumb")).to_have_count(len(before))
    assert thumb_filenames(page) == before, "Undo did not restore the exact original thumbnail sequence"


def test_loupe_enter_escape(page: Page) -> None:
    """S03 — Enter from grid opens loupe, Escape returns to grid."""
    press(page, "Meta+1")
    wait_mode(page, "grid")
    press(page, "Home")

    press(page, "Enter")
    wait_mode(page, "loupe")
    expect(page.locator(".loupe-container")).to_be_visible()
    expect(page.locator(".overlay-bar")).to_contain_text("image-0.png")

    press(page, "Escape")
    wait_mode(page, "grid")
    expect(page.locator(".grid-container")).to_be_visible()


def test_loupe_zoom(page: Page) -> None:
    """S03 — +/- zoom in/out, Home resets zoom."""
    press(page, "Meta+1")
    press(page, "Home")
    press(page, "Enter")
    wait_mode(page, "loupe")
    ensure_nsfw_mode(page, "show")

    # Fit depends on available viewport; use Actual Size for exact preset steps.
    dispatch_key(page, "0", meta=True)
    expect(page.locator(".overlay-bar .zoom")).to_have_text("100%")

    press(page, "+")
    expect(page.locator(".overlay-bar .zoom")).to_have_text("125%")

    press(page, "+")
    expect(page.locator(".overlay-bar .zoom")).to_have_text("150%")

    press(page, "-")
    expect(page.locator(".overlay-bar .zoom")).to_have_text("125%")

    # Actual Size with Cmd+0
    dispatch_key(page, "0", meta=True)
    expect(page.locator(".overlay-bar .zoom")).to_have_text("100%")

    # Zoom in again before checking Home reset
    press(page, "+")

    # Fit In with Home
    press(page, "Home")
    img_style = page.locator(".loupe-container img").first.get_attribute("style") or ""
    assert "scale(1)" in img_style, f"Home should fit the image in, got: {img_style}"

    press(page, "Escape")
    wait_mode(page, "grid")


def test_loupe_arrow_navigation(page: Page) -> None:
    """S03 — Arrow keys cycle through images in loupe."""
    press(page, "Meta+1")
    press(page, "Home")
    press(page, "Enter")
    wait_mode(page, "loupe")
    expect(page.locator(".overlay-bar")).to_contain_text("image-0.png")

    press(page, "ArrowRight")
    expect(page.locator(".overlay-bar")).to_contain_text("image-1.png")

    press(page, "ArrowRight")
    expect(page.locator(".overlay-bar")).to_contain_text("image-2.png")

    press(page, "ArrowLeft")
    expect(page.locator(".overlay-bar")).to_contain_text("image-1.png")

    press(page, "Escape")


def test_loupe_dblclick_return(page: Page) -> None:
    """S03 — Double-click in loupe returns to grid."""
    press(page, "Meta+1")
    press(page, "Home")
    press(page, "Enter")
    wait_mode(page, "loupe")

    page.locator(".loupe-container").dblclick()
    wait_mode(page, "grid")


def test_sidebar_toggle(page: Page) -> None:
    """S28 — Cmd+B toggles sidebar, backslash also toggles."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    # Sidebar should be visible initially
    expect(page.locator(".sidebar")).to_be_visible()

    # Cmd+B hides it
    press(page, "Meta+b")
    expect(page.locator(".sidebar")).to_have_count(0)

    # Cmd+B shows it again
    press(page, "Meta+b")
    expect(page.locator(".sidebar")).to_be_visible()

    # Backslash also toggles
    dispatch_key(page, "\\")
    expect(page.locator(".sidebar")).to_have_count(0)

    dispatch_key(page, "\\")
    expect(page.locator(".sidebar")).to_be_visible()


def test_zen_mode(page: Page) -> None:
    """S29 — Shift+. enters zen mode hiding chrome, Escape exits."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    # Tabbar and sidebar should be visible
    expect(page.locator(".tabbar")).to_be_visible()
    expect(page.locator(".sidebar")).to_be_visible()

    # Shift+. (>) enters zen mode
    press(page, "Shift+.")
    expect(page.locator(".tabbar")).to_have_count(0)
    expect(page.locator(".statusbar")).to_have_count(0)

    # Escape exits zen mode
    press(page, "Escape")
    expect(page.locator(".tabbar")).to_be_visible()

    # Also works in loupe
    press(page, "Meta+2")
    wait_mode(page, "loupe")
    press(page, "Shift+.")
    expect(page.locator(".tabbar")).to_have_count(0)
    press(page, "Escape")
    expect(page.locator(".tabbar")).to_be_visible()

    press(page, "Meta+1")


def test_command_palette_open_close(page: Page) -> None:
    """S19 — Cmd+K opens palette, Escape closes."""
    press(page, "Meta+1")

    press(page, "Meta+K")
    expect(page.locator(".palette-panel")).to_be_visible()

    # Escape (dispatched to the focused palette input) closes the palette.
    page.locator(".palette-input").press("Escape")
    expect(page.locator(".palette-panel")).to_have_count(0)

    # Cmd+Shift+P opens commands-only
    press(page, "Meta+Shift+P")
    expect(page.locator(".palette-panel")).to_be_visible()
    expect(page.locator(".palette-subtitle")).to_contain_text("Commands")

    page.locator(".palette-input").press("Escape")
    expect(page.locator(".palette-panel")).to_have_count(0)


def test_command_palette_navigate_and_execute(page: Page) -> None:
    """S19 — Type to filter, Enter to execute a command."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    press(page, "Meta+K")
    expect(page.locator(".palette-panel")).to_be_visible()

    # Type "canvas" to filter
    page.locator(".palette-input").fill("canvas")
    page.wait_for_timeout(200)

    # Press Enter to execute first match
    press(page, "Enter")
    # Should have navigated to canvas (or whichever matched first)
    page.wait_for_timeout(300)

    # Return to grid for remaining tests
    press(page, "Meta+1")
    wait_mode(page, "grid")


def test_command_palette_arrows_and_pin(page: Page) -> None:
    """S19 (zu0.8) — Arrow keys move selection; row context menu pins a result."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    press(page, "Meta+K")
    expect(page.locator(".palette-panel")).to_be_visible()
    palette_input = page.locator(".palette-input")
    palette_input.wait_for(state="visible")

    # First row is selected by default; ArrowDown moves selection to the second.
    # Dispatch to the focused input element so the palette's keydown handler runs.
    expect(page.locator(".palette-row.selected").first).to_be_visible()
    first_selected = page.locator(".palette-row.selected").first.get_attribute("id")
    palette_input.press("ArrowDown")
    page.wait_for_timeout(150)
    second_selected = page.locator(".palette-row.selected").first.get_attribute("id")
    assert first_selected != second_selected, "ArrowDown did not move palette selection"

    # Right-click the first row to open the result context menu and pin it.
    page.locator(".palette-row").first.click(button="right")
    expect(page.locator(".palette-context-menu")).to_be_visible()
    expect(page.locator(".palette-context-menu")).to_contain_text("Pin")
    page.locator(".palette-context-menu button", has_text="Pin").first.click()

    # A pinned row now carries the pin mark.
    expect(page.locator(".palette-row .row-mark", has_text="*").first).to_be_visible()

    palette_input.press("Escape")


def test_ai_settings_and_library_commands(page: Page) -> None:
    """Settings owns AI configuration; library processing lives in the palette."""
    press(page, "Meta+Shift+P")
    set_input_value(page, ".palette-input", "open settings")
    page.locator(".palette-input").press("Enter")
    expect(page.get_by_role("dialog", name="Settings")).to_be_visible()

    tabs = page.get_by_role("tab")
    assert tabs.all_inner_texts() == ["General", "Appearance", "AI", "Agent Access", "Privacy", "Plugins"]

    page.get_by_role("tab", name="AI", exact=True).click()
    panel = page.get_by_role("tabpanel")
    expect(panel).to_be_visible()
    expect(panel.locator("h3")).to_have_count(3)
    assert panel.locator("h3").all_text_contents() == [
        "Provider Credentials", "Local Models", "Embedding Models"
    ]
    expect(page.get_by_role("tabpanel")).not_to_contain_text("Detect remaining")

    page.get_by_role("tab", name="Agent Access", exact=True).click()
    agent_panel = page.get_by_role("tabpanel")
    expect(agent_panel.locator("h3").first).to_contain_text("Install the Cull Skill")
    expect(agent_panel).to_contain_text("npx skills add glebis/claude-skills --skill cull")
    page.get_by_role("button", name="Close settings").click()

    expect(page.locator(".sidebar")).not_to_contain_text("AI MODELS")
    filter_menu=page.locator(".quiet-filters")
    if not filter_menu.evaluate("(el) => el.open"):
        filter_menu.locator("summary").click()
    expect(filter_menu.get_by_text("Detected objects",exact=True)).to_be_visible()

    for title in [
        "Detect Objects in Library",
        "Scan Library for Sensitive Content",
        "Describe Images in Library",
    ]:
        press(page, "Meta+Shift+P")
        set_input_value(page, ".palette-input", title)
        expect(page.locator(".palette-row .row-title").first).to_have_text(title)
        page.locator(".palette-input").press("Escape")
    expect(page.locator(".palette-panel")).to_have_count(0)


def test_settings_cli_tool_lifecycle(page: Page) -> None:
    """imageview-6kdb — CLI tool row: failed status names Retry, then Install/Remove lifecycle.

    One integrated journey over the browser mock's stateful CLI handlers:
    faulted status check -> Retry -> Install -> Remove, each state named by an
    accessible control instead of an ambiguous OFF toggle.
    """
    # Fault exactly one cli_tool_status call BEFORE opening Settings; the
    # status check fires when the General tab mounts.
    page.evaluate("window.__CULL_E2E_CLI_STATUS_FAILURES__ = 1")

    press(page, "Meta+Shift+P")
    set_input_value(page, ".palette-input", "open settings")
    page.locator(".palette-input").press("Enter")
    settings = page.get_by_role("dialog", name="Settings")
    expect(settings).to_be_visible()

    # A failed status check is a named Retry control with an alert — never an
    # OFF toggle or an Install affordance that would lie about the state.
    retry = page.get_by_role("button", name="Retry command line tool status check")
    expect(retry).to_be_visible()
    assert retry.inner_text().strip() == "RETRY"
    expect(page.get_by_role("button", name="Install command line tool")).to_have_count(0)
    expect(page.get_by_role("alert")).to_contain_text("could not check the command line tool")
    page.screenshot(path=str(SHOTS / "cli-tool-1-status-failed.png"), full_page=True)

    # Retry recovers to the named Install action.
    retry.click()
    install = page.get_by_role("button", name="Install command line tool")
    expect(install).to_be_visible()
    assert install.inner_text().strip() == "INSTALL"
    expect(page.get_by_role("alert")).to_have_count(0)
    expect(settings).to_contain_text(MOCK_CLI_CANDIDATE_DIR)
    page.screenshot(path=str(SHOTS / "cli-tool-2-install-ready.png"), full_page=True)

    # Install succeeds: named Remove action, destination note, success toast.
    install.click()
    remove = page.get_by_role("button", name="Remove command line tool")
    expect(remove).to_be_visible()
    assert remove.inner_text().strip() == "REMOVE"
    expect(settings).to_contain_text("is available at")
    expect(settings).to_contain_text(MOCK_CLI_LINK_PATH)
    installed_toast = page.locator(".toast-success").filter(has_text="Installed to")
    expect(installed_toast).to_contain_text(MOCK_CLI_LINK_PATH)
    page.screenshot(path=str(SHOTS / "cli-tool-3-installed.png"), full_page=True)

    # Remove returns to the named Install action with its own success toast.
    remove.click()
    install_again = page.get_by_role("button", name="Install command line tool")
    expect(install_again).to_be_visible()
    assert install_again.inner_text().strip() == "INSTALL"
    expect(page.locator(".toast-success").filter(has_text="Command line tool removed")).to_be_visible()
    page.screenshot(path=str(SHOTS / "cli-tool-4-removed.png"), full_page=True)

    page.get_by_role("button", name="Close settings").click()
    expect(page.get_by_role("dialog", name="Settings")).to_have_count(0)


def test_keyboard_shortcuts_panel(page: Page) -> None:
    """zu0.7/zu0.8 — palette and status bar open the searchable keyboard-shortcuts panel."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    page.locator('.statusbar .shortcut-button[title="?:help"]').click()
    expect(page.locator(".shortcuts-panel")).to_be_visible()
    expect(page.locator(".shortcuts-row").first).to_be_visible()
    page.locator(".shortcuts-close").click()
    expect(page.locator(".shortcuts-panel")).to_have_count(0)

    press(page, "Meta+K")
    expect(page.locator(".palette-panel")).to_be_visible()
    # Filter to the shortcuts command via the native setter (Svelte bind:value).
    set_input_value(page, ".palette-input", "keyboard shortcuts")
    expect(page.locator(".palette-row").first).to_contain_text("Keyboard Shortcuts")
    page.locator(".palette-input").press("Enter")

    expect(page.locator(".shortcuts-panel")).to_be_visible()
    expect(page.locator(".shortcuts-row").first).to_be_visible()

    page.locator(".shortcuts-close").click()
    expect(page.locator(".shortcuts-panel")).to_have_count(0)


def test_palette_does_not_hijack_text_input(page: Page) -> None:
    """zu0.8 — typing in a normal text input is not captured by palette shortcuts."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    # Open the natural-language search bar and type text including 'k'.
    press(page, "/")
    expect(page.locator(".command-input")).to_be_visible()
    page.locator(".command-input").fill("dark")
    page.wait_for_timeout(150)

    # The palette must not have opened, and the input keeps the typed value.
    expect(page.locator(".palette-panel")).to_have_count(0)
    assert page.locator(".command-input").input_value() == "dark"

    page.locator(".command-input").press("Escape")
    expect(page.locator(".command-input")).to_have_count(0)


def test_context_menu(page: Page) -> None:
    """S27 — Escape closes the thumbnail context menu and returns Grid control."""
    press(page, "Meta+1")
    wait_mode(page, "grid")
    press(page, "Home")
    before = focused_label(page)
    opener = page.locator(".thumb.focused")
    opener.focus()
    expect(opener).to_be_focused()

    opener.click(button="right")
    menu = page.locator(".context-menu")
    expect(menu).to_be_visible()

    expect(menu).to_contain_text("Rate")
    expect(menu).to_contain_text("Copy")
    expect(menu.locator('[data-shortcut-for="image.decision.accept"]')).to_have_text("A")
    expect(menu.locator('[data-shortcut-for="image.decision.reject"]')).to_have_text("X")
    expect(menu.locator('[data-shortcut-for="image.trash"]')).to_have_text("Backspace")
    menu.get_by_role("menuitem").first.focus()
    expect(menu.get_by_role("menuitem").first).to_be_focused()

    menu.locator('button[data-submenu-key="rate"]').hover()
    expect(menu.locator(".submenu").first).to_be_visible()
    expect(menu.locator('[data-shortcut-for="image.rating.3"]')).to_have_text("3")

    # Menu-local Escape closes the submenu first; the capture fallback must not
    # collapse the entire menu while focus is inside it.
    page.keyboard.press("Escape")
    expect(menu).to_be_visible()
    expect(menu.locator(".submenu")).to_have_count(0)

    menu.locator('button[data-submenu-key="copy"]').hover()
    expect(menu.locator(".submenu").first).to_be_visible()
    expect(menu.locator('[data-shortcut-for="image.copy"]')).to_have_text("Cmd+C")
    expect(menu.locator("[data-shortcut-for='image.copy']").locator("..")).to_contain_text("Copy Image")
    page.keyboard.press("Escape")
    expect(menu).to_be_visible()
    expect(menu.locator(".submenu")).to_have_count(0)

    page.keyboard.press("Escape")
    expect(menu).to_be_hidden()
    expect(opener).to_be_focused()

    page.keyboard.press("ArrowRight")
    assert focused_label(page) != before, "Grid did not regain Arrow-key control after closing the context menu"


def test_context_menu_keyboard_submenus(page: Page) -> None:
    """S27d — keyboard focus enters every context submenu and returns to its parent."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    opener = page.locator(".thumb.focused")
    opener.focus()
    opener.click(button="right")
    menu = page.locator(".context-menu")
    expect(menu).to_be_visible()
    submenu = lambda key: menu.locator(f'button[data-submenu-key="{key}"] + .submenu')

    # Initial focus belongs to the root menu. Rate is immediate and exercises
    # wrapping in a button-only submenu.
    expect(menu.locator('button[data-submenu-key="rate"]')).to_be_focused()
    page.keyboard.press("ArrowRight")
    rate = submenu("rate")
    expect(rate).to_be_visible()
    expect(rate.get_by_role("menuitem").first).to_be_focused()
    page.keyboard.press("End")
    expect(rate.get_by_role("menuitem").last).to_be_focused()
    page.keyboard.press("ArrowDown")
    expect(rate.get_by_role("menuitem").first).to_be_focused()
    page.keyboard.press("ArrowLeft")
    expect(menu.locator('button[data-submenu-key="rate"]')).to_be_focused()

    # Collections contains a search input and live, asynchronously loaded rows.
    menu.locator('button[data-submenu-key="collections"]').focus()
    page.keyboard.press("ArrowRight")
    collections = submenu("collections")
    expect(collections).to_be_visible()
    expect(collections.get_by_role("menuitem").first).to_be_focused()
    page.keyboard.press("ArrowDown")
    assert collections.locator(".collection-search").evaluate("el => el === document.activeElement"), "collection search did not receive focus"
    page.keyboard.press("ArrowDown")
    expect(collections.locator(".collection-item").first).to_be_focused()
    page.keyboard.press("Escape")
    expect(menu.locator('button[data-submenu-key="collections"]')).to_be_focused()

    # Copy has only actions; it must still receive keyboard focus rather than
    # leaving focus on the root trigger.
    menu.locator('button[data-submenu-key="copy"]').focus()
    page.keyboard.press("ArrowRight")
    copy = submenu("copy")
    expect(copy.get_by_role("menuitem").first).to_be_focused()
    page.keyboard.press("Escape")
    expect(menu.locator('button[data-submenu-key="copy"]')).to_be_focused()

    # Open With loads asynchronously. The focus request must survive the load
    # only while this submenu remains open; do not activate a native dialog.
    menu.locator('button[data-submenu-key="openwith"]').focus()
    page.keyboard.press("ArrowRight")
    open_with = submenu("openwith")
    expect(open_with).to_be_visible()
    expect(open_with.get_by_role("menuitem", name="Choose Application...")).to_be_focused()
    page.keyboard.press("Escape")
    expect(menu.locator('button[data-submenu-key="openwith"]')).to_be_focused()

    # Move To also combines an action with an input. Escape from the input
    # returns to the root trigger rather than letting the global handler close
    # the entire menu.
    menu.locator('button[data-submenu-key="moveto"]').focus()
    page.keyboard.press("ArrowRight")
    move_to = submenu("moveto")
    expect(move_to.get_by_role("menuitem").first).to_be_focused()
    page.keyboard.press("ArrowDown")
    assert move_to.locator(".folder-search").evaluate("el => el === document.activeElement"), "folder search did not receive focus"
    page.keyboard.press("Escape")
    expect(menu.locator('button[data-submenu-key="moveto"]')).to_be_focused()

    # A pointer hover may reveal a submenu but must not steal the keyboard's
    # current root focus owner.
    menu.locator('button[data-submenu-key="rate"]').hover()
    expect(submenu("rate")).to_be_visible()
    expect(menu.locator('button[data-submenu-key="moveto"]')).to_be_focused()
    page.keyboard.press("Escape")
    expect(menu.locator('button[data-submenu-key="rate"]')).to_be_focused()
    expect(menu).to_be_visible()

    # Collection search retains its Enter shortcut: it activates the first
    # enabled match rather than being swallowed by submenu navigation.
    menu.locator('button[data-submenu-key="collections"]').focus()
    page.keyboard.press("ArrowRight")
    expect(collections.locator(".collection-search")).to_be_visible()
    expect(collections.get_by_role("menuitem").first).to_be_focused()
    page.keyboard.press("ArrowDown")
    assert collections.locator(".collection-search").evaluate("el => el === document.activeElement"), "reopened collection search did not receive focus"
    page.keyboard.press("Enter")
    expect(menu).to_be_hidden()


def test_sidebar_context_menus(page: Page) -> None:
    """S27e — sidebar collections and sequences expose pointer and keyboard menus."""
    # Folder rows are intentionally enabled only by this browser fixture.
    wait_for_app(page, f"{URL}?folderRename=1")
    page.locator('.folders-toggle[aria-expanded="false"]').click()

    folder = page.locator('.folder-row[role="treeitem"]').first
    expect(folder).to_be_visible()
    folder.focus()
    page.keyboard.press("Shift+F10")
    menu = page.locator(".action-menu")
    expect(menu).to_be_visible()
    expect(menu).to_contain_text("Reveal in Finder")
    expect(menu).to_contain_text("Rescan Folder")
    expect(menu).to_contain_text("Add Contents to Collection")
    expect(menu.get_by_role("menuitem", name="Open Folder")).to_be_focused()
    page.keyboard.press("ArrowDown")
    expect(menu.get_by_role("menuitem", name="Reveal in Finder")).to_be_focused()
    page.keyboard.press("ArrowDown")
    expect(menu.get_by_role("menuitem", name="Rename…")).to_be_focused()
    page.keyboard.press("ArrowDown")
    expect(menu.get_by_role("menuitem", name="Rescan Folder")).to_be_focused()
    page.keyboard.press("ArrowDown")
    expect(menu.get_by_role("menuitem", name="Add Contents to Collection")).to_be_focused()
    page.keyboard.press("ArrowRight")
    expect(menu.get_by_role("menuitem", name="New Collection…")).to_be_focused()
    page.keyboard.press("Escape")
    page.keyboard.press("Escape")
    expect(menu).to_have_count(0)
    expect(folder).to_be_focused()

    collection = page.locator(".collection-row .section-item").first
    expect(collection).to_be_visible()
    collection.focus()
    collection.click(button="right")
    expect(menu).to_be_visible()
    expect(menu).to_contain_text("Open Collection")
    expect(menu).to_contain_text("Export to Folder")
    expect(menu).to_contain_text("Delete Collection")
    page.keyboard.press("Escape")
    expect(menu).to_have_count(0)
    expect(collection).to_be_focused()

    smart = page.locator(".section-item", has_text="5 Stars").first
    expect(smart).to_be_visible()
    smart.focus()
    page.keyboard.press("Shift+F10")
    expect(menu).to_be_visible()
    expect(menu).to_contain_text("Open Smart Collection")
    expect(menu).to_contain_text("Export Results")
    # Presets are protected, so destructive/edit actions are intentionally absent.
    expect(menu).not_to_contain_text("Delete Smart Collection")
    page.keyboard.press("Escape")
    expect(menu).to_have_count(0)
    expect(smart).to_be_focused()

    page.locator(".session-toggle").click()
    session = page.locator(".session-row .session-item").first
    expect(session).to_be_visible()
    session.focus()
    page.keyboard.press("Shift+F10")
    expect(menu).to_be_visible()
    expect(menu).to_contain_text("Open Session")
    expect(menu).to_contain_text("Reveal Session Folder in Finder")
    expect(menu).to_contain_text("Convert to Collection")
    expect(menu).to_contain_text("Delete Session")
    page.keyboard.press("Escape")
    expect(menu).to_have_count(0)
    expect(session).to_be_focused()

    session.click()
    canvas = page.locator(".canvas-row .section-item").first
    expect(canvas).to_be_visible()
    canvas.click(button="right")
    expect(menu).to_be_visible()
    expect(menu).to_contain_text("Open Canvas")
    expect(menu).to_contain_text("Delete Canvas")
    page.keyboard.press("Escape")
    expect(menu).to_have_count(0)


def test_context_menu_escape_stays_in_loupe(page: Page) -> None:
    """S27b — Escape dismisses an outside-focused context menu without leaving Loupe."""
    press(page, "Meta+2")
    wait_mode(page, "loupe")

    page.locator(".loupe-container").click(button="right")
    expect(page.locator(".context-menu")).to_be_visible()

    # Reproduce the right-click/focus race: Escape may be targeted outside the
    # menu before its first item receives focus.
    page.evaluate("document.activeElement instanceof HTMLElement && document.activeElement.blur()")
    page.keyboard.press("Escape")

    expect(page.locator(".context-menu")).to_be_hidden()
    wait_mode(page, "loupe")
    expect(page.locator(".loupe-container")).to_be_visible()


def test_crop_secondary_gesture_safety(page: Page) -> None:
    """S27c — Secondary/Control-click cannot edit an active crop or open an image action."""
    press(page, "Meta+2")
    wait_mode(page, "loupe")
    frame = page.locator(".loupe-container .image-frame")
    photo_id = frame.get_attribute("data-agent-image-id")
    photo = frame.locator("img").first
    expect(photo).to_be_visible()

    press(page, "c")
    crop = page.locator(".crop-overlay")
    expect(crop).to_be_visible()
    rect = photo.bounding_box()
    assert rect and rect["width"] > 100 and rect["height"] > 100
    x, y, w, h = (rect[k] for k in ("x", "y", "width", "height"))
    start = (x+w*.25, y+h*.25)
    end = (x+w*.70, y+h*.70)

    menu = page.locator(".context-menu")
    selection = page.locator(".crop-selection")
    # A secondary gesture on the empty crop starts neither a draft nor a menu.
    page.evaluate("""() => {
        window.__cropContextPrevented = [];
        window.addEventListener('contextmenu', event => {
            setTimeout(() => window.__cropContextPrevented.push(event.defaultPrevented), 0);
        }, { capture: true });
    }""")
    page.mouse.click(*start, button="right")
    expect(selection).to_have_count(0)
    expect(menu).to_have_count(0)
    page.wait_for_function("window.__cropContextPrevented.length > 0")
    assert page.evaluate("window.__cropContextPrevented.at(-1) === true"), "Unhandled native contextmenu"
    page.mouse.move(*start)
    page.mouse.down()
    page.mouse.move(*end, steps=8)
    page.mouse.up()
    expect(selection).to_be_visible()
    before = selection.bounding_box()

    # Neither secondary button nor macOS Control-click may redraw/move the draft.
    page.mouse.move(x+w*.8, y+h*.4)
    page.mouse.down(button="right")
    page.mouse.move(x+w*.55, y+h*.6, steps=5)
    page.mouse.up(button="right")
    expect(menu).to_have_count(0)
    assert selection.bounding_box() == before
    page.keyboard.down("Control")
    try:
        page.mouse.move(x+w*.6, y+h*.6)
        page.mouse.down()
        page.mouse.move(x+w*.8, y+h*.8, steps=5)
        page.mouse.up()
    finally:
        page.keyboard.up("Control")
    expect(menu).to_have_count(0)
    assert selection.bounding_box() == before
    expect(crop).to_be_visible()
    expect(frame).to_have_attribute("data-agent-image-id", photo_id)

    # Escape cancels the draft only; an ordinary Loupe context menu works again.
    page.keyboard.press("Escape")
    expect(crop).to_have_count(0)
    wait_mode(page, "loupe")
    expect(frame).to_have_attribute("data-agent-image-id", photo_id)
    photo.click(button="right")
    expect(menu).to_be_visible()
    menu.get_by_role("menuitem").first.focus()
    page.keyboard.press("Escape")
    expect(menu).to_be_hidden()
    wait_mode(page, "loupe")
    expect(frame).to_have_attribute("data-agent-image-id", photo_id)


def test_context_submenu_flips_at_right_edge(page: Page) -> None:
    """S27a — Submenus stay inside the viewport near the right edge."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    point = page.evaluate(
        """() => {
            const thumbs = Array.from(document.querySelectorAll('.thumb'));
            const visible = thumbs
                .map(el => el.getBoundingClientRect())
                .filter(rect => rect.width > 0 && rect.height > 0);
            if (visible.length === 0) throw new Error('no visible thumbnails');
            const rect = visible.reduce((rightmost, current) =>
                current.right > rightmost.right ? current : rightmost
            );
            return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
        }"""
    )
    page.mouse.click(point["x"], point["y"], button="right")
    expect(page.locator(".context-menu")).to_be_visible()

    page.locator('.context-menu button[data-submenu-key="rate"]').hover()
    expect(page.locator(".context-menu .submenu").first).to_be_visible()

    metrics = page.evaluate(
        """() => {
            const menu = document.querySelector('.context-menu')?.getBoundingClientRect();
            const submenu = document.querySelector('.context-menu .submenu')?.getBoundingClientRect();
            if (!menu || !submenu) throw new Error('menu or submenu missing');
            return {
                menuLeft: menu.left,
                submenuLeft: submenu.left,
                submenuRight: submenu.right,
                viewportWidth: window.innerWidth,
            };
        }"""
    )
    assert metrics["submenuRight"] <= metrics["viewportWidth"] - 8 + 1, metrics
    assert metrics["submenuLeft"] < metrics["menuLeft"], metrics

    page.locator(".grid-container").click(position={"x": 10, "y": 10})
    page.wait_for_timeout(300)


def test_search_bar_open_close(page: Page) -> None:
    """S16 — / opens search bar, Escape closes it."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    # / opens search
    press(page, "/")
    expect(page.locator(".command-input")).to_be_visible()

    # Escape closes
    page.locator(".command-input").press("Escape")
    expect(page.locator(".command-input")).to_have_count(0)

    # Cmd+F also opens
    press(page, "Meta+f")
    expect(page.locator(".command-input")).to_be_visible()

    page.locator(".command-input").press("Escape")
    expect(page.locator(".command-input")).to_have_count(0)


def test_search_nl_query(page: Page) -> None:
    """S16 — Natural language query shows parsed rules."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    press(page, "/")
    expect(page.locator(".command-input")).to_be_visible()

    set_search_value(page, "5 stars portrait")
    press(page, "Enter")
    expect(page.locator(".parsed-rules")).to_be_visible(timeout=5_000)
    expect(page.locator(".filter-summary")).to_be_visible()
    page.get_by_role("button", name="Edit filters").click()
    expect(page.get_by_role("button", name="Hide filters")).to_be_visible()

    # Save button should be visible
    expect(page.locator(".save-btn")).to_be_visible()

    page.locator(".command-input").press("Escape")


def test_ratings_in_loupe(page: Page) -> None:
    """S09 — Star ratings work in loupe mode too."""
    press(page, "Meta+1")
    press(page, "Home")
    press(page, "0")  # clear rating first
    press(page, "Enter")
    wait_mode(page, "loupe")

    # Rate 3 stars
    press(page, "3")
    page.wait_for_timeout(200)

    # Return to grid and verify
    press(page, "Escape")
    wait_mode(page, "grid")
    press(page, "Home")
    expect(page.locator(".thumb.focused .rating .star")).to_have_count(3)

    # Clean up
    press(page, "0")


def test_decisions_in_loupe(page: Page) -> None:
    """S10b — Decisions persist on exact photo IDs; Loupe Accept advances once."""
    press(page, "Meta+1")
    press(page, "Home")
    cells = page.locator(".grid-cell")
    first = cells.nth(0).get_attribute("data-agent-image-id")
    second = cells.nth(1).get_attribute("data-agent-image-id")
    third = cells.nth(2).get_attribute("data-agent-image-id")
    assert first and second and third and len({first, second, third}) == 3
    target = lambda photo_id: page.locator(f'.grid-cell[data-agent-image-id="{photo_id}"]')
    second_before = target(second).get_attribute("data-agent-decision")
    third_before = target(third).get_attribute("data-agent-decision")

    press(page, "Enter")
    wait_mode(page, "loupe")
    frame = page.locator(".loupe-container .image-frame")
    expect(frame).to_have_attribute("data-agent-image-id", first)

    # Accept changes the first photo and advances to exactly its successor.
    press(page, "a")
    expect(frame).to_have_attribute("data-agent-image-id", second)
    press(page, "Meta+1")
    wait_mode(page, "grid")
    expect(target(first)).to_have_attribute("data-agent-decision", "accept")
    expect(target(first).locator(".badge.accept")).to_be_visible()
    expect(target(second)).to_have_attribute("data-agent-decision", second_before)

    # Explicitly target the accepted photo again and reject it.
    target(first).locator(".thumb").click()
    rejected_filename = focused_filename(page)
    previous_count = page.locator(".thumb").count()
    press(page, "Enter")
    wait_mode(page, "loupe")
    expect(frame).to_have_attribute("data-agent-image-id", first)
    press(page, "x")
    expect(frame).to_have_attribute("data-agent-image-id", second)
    press(page, "Meta+1")
    wait_mode(page, "grid")
    expect_thumb_hidden(page, rejected_filename, previous_count)
    expect(target(first)).to_have_count(0)

    # Accept the next visible photo, then navigate back before clearing it.
    target(second).locator(".thumb").click()
    press(page, "Enter")
    wait_mode(page, "loupe")
    expect(frame).to_have_attribute("data-agent-image-id", second)
    press(page, "a")
    expect(frame).to_have_attribute("data-agent-image-id", third)
    expect(frame).to_have_attribute("data-agent-decision", third_before)
    press(page, "ArrowLeft")
    expect(frame).to_have_attribute("data-agent-image-id", second)
    expect(frame).to_have_attribute("data-agent-decision", "accept")
    press(page, "u")
    expect(frame).to_have_attribute("data-agent-image-id", second)
    expect(frame).to_have_attribute("data-agent-decision", "undecided")
    press(page, "Meta+1")
    wait_mode(page, "grid")
    expect(target(second)).to_have_attribute("data-agent-decision", "undecided")
    expect(target(second).locator(".badge")).to_have_count(0)
    expect(target(third)).to_have_attribute("data-agent-decision", third_before)
    expect(target(first)).to_have_count(0)


def test_grid_dblclick_opens_loupe(page: Page) -> None:
    """S02 — Double-click on thumbnail opens loupe."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    page.locator(".thumb").nth(3).dblclick()
    wait_mode(page, "loupe")

    press(page, "Escape")
    wait_mode(page, "grid")


def test_detection_toggle(page: Page) -> None:
    """S32 — d toggles detection boxes, visible in loupe."""
    press(page, "Meta+1")
    wait_mode(page, "grid")

    # Toggle detection boxes on
    ensure_detection_boxes(page, True)

    # Switch to loupe to see bounding boxes
    press(page, "Meta+2")
    wait_mode(page, "loupe")
    ensure_nsfw_mode(page, "show")
    expect(page.locator(".statusbar")).to_contain_text("D:boxes")

    # i opens detection inspector in loupe
    press(page, "i")
    expect(page.locator(".inspector")).to_be_visible()
    expect(page.locator(".inspector")).to_contain_text("person")

    # Close inspector
    press(page, "i")
    expect(page.locator(".inspector")).to_have_count(0)

    press(page, "Escape")


def test_grid_selection_space(page: Page) -> None:
    """S11 — Space toggles selection on focused image."""
    press(page, "Meta+1")
    wait_mode(page, "grid")
    press(page, "Home")

    # Space selects
    press(page, "Space")
    expect(page.locator(".statusbar")).to_contain_text("1 selected")

    # Move to next and select
    press(page, "ArrowRight")
    press(page, "Space")
    expect(page.locator(".statusbar")).to_contain_text("2 selected")

    # Space again deselects
    press(page, "Space")
    expect(page.locator(".statusbar")).to_contain_text("1 selected")

    # Deselect all with Cmd+Shift+A (if supported) or manually deselect
    press(page, "Home")
    press(page, "Space")
    page.wait_for_timeout(100)


def test_grid_shift_click_range_select(page: Page) -> None:
    """S11 — Shift+click selects a range."""
    press(page, "Meta+1")
    wait_mode(page, "grid")
    press(page, "Home")

    # Click first thumbnail
    page.locator(".thumb").first.click()
    page.wait_for_timeout(100)

    # Shift+click 5th thumbnail
    page.locator(".thumb").nth(4).click(modifiers=["Shift"])
    expect(page.locator(".statusbar")).to_contain_text("5 selected")


def test_external_drive_browse_in_place(page: Page) -> None:
    """S44 — Mounted media is browse-first, with import kept in folder actions."""
    separator = "&" if "?" in URL else "?"
    page.goto(f"{URL}{separator}externalDrive=1")
    expect(page.get_by_test_id("devices-section")).to_contain_text("EOS_DIGITAL")
    page.get_by_role("button", name=re.compile("^EOS_DIGITAL")).click()
    folder = page.get_by_role("button", name="DCIM", exact=True)
    expect(folder).to_be_visible()
    folder.focus()
    folder.press("Shift+F10")
    expect(page.get_by_role("menu", name="DCIM actions")).to_be_visible()
    page.keyboard.press("Escape")
    expect(page.get_by_test_id("devices-section").get_by_role("button", name="Import Folder…", exact=True)).to_have_count(0)

    folder.click(button="right")
    menu = page.get_by_role("menu", name="DCIM actions")
    expect(menu).to_be_visible()
    assert menu.get_by_role("menuitem").all_inner_texts() == [
        "Open Folder",
        "Reveal in Finder",
        "Import Folder…",
        "Copy Path",
    ]
    page.keyboard.press("Escape")
    expect(menu).to_have_count(0)

    expect(page.get_by_test_id("referenced-source-toolbar")).to_contain_text("Current folder")
    folder.click()
    expect(page.get_by_test_id("referenced-source-toolbar")).to_contain_text("EOS_DIGITAL/DCIM")
    page.get_by_role("button", name="Current folder").click()
    expect(page.get_by_test_id("referenced-source-toolbar")).to_contain_text("Including subfolders")
    expect(page.locator(".thumb")).to_have_count(12)


# --- Selection Mode (browser mock; imageview-60yo) helpers ---


def fill_bound_input(page: Page, locator, value: str) -> None:
    """Set a Svelte bind:value input through the native value setter."""
    locator.evaluate(
        """(el, value) => {
            const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
            setter.call(el, value);
            el.dispatchEvent(new Event('input', { bubbles: true }));
        }""",
        value,
    )


def open_palette_and_click(page: Page, title_fragment: str) -> None:
    """Open the command palette and click the first row matching the fragment."""
    press(page, "Meta+K")
    expect(page.locator(".palette-panel")).to_be_visible()
    page.locator(".palette-input").fill(title_fragment)
    page.wait_for_timeout(250)
    row = page.locator(".palette-row").filter(has_text=title_fragment).first
    expect(row).to_be_visible()
    row.click()
    page.wait_for_timeout(250)


def start_selection_via_dialog(page: Page, name: str, target: str | None = None) -> None:
    """Start a run through the real Start Selection dialog."""
    open_palette_and_click(page, "Start Selection")
    dialog = page.get_by_role("dialog", name=re.compile("Start Selection"))
    expect(dialog).to_be_visible()
    fill_bound_input(page, dialog.locator("input").first, name)
    if target is not None:
        fill_bound_input(page, dialog.locator("input[type='number']"), target)
    dialog.get_by_role("button", name=re.compile("^Start Selection")).click()
    expect(page.locator(".selection-bar")).to_be_visible()


def expect_shortlist_count(page: Page, count: int) -> None:
    expect(page.locator("[data-selection-counts]")).to_contain_text(f"Shortlist {count}")


def expect_focused_state(page: Page, fragment: str) -> None:
    expect(page.locator(".thumb.focused")).to_have_attribute("aria-label", re.compile(fragment))


def highlight_range(page: Page, count: int) -> None:
    """Highlight `count` tiles from the focused one with shift-click."""
    page.locator(".thumb").first.click()
    page.locator(".thumb").nth(count - 1).click(modifiers=["Shift"])
    expect(page.locator(".statusbar")).to_contain_text(f"{count} selected")


def test_selection_start_captures_complete_source(page: Page) -> None:
    """SM1 — Start captures the backend-resolved >200-image source and starts
    empty even with highlighted images."""
    wait_for_app(page, f"{URL}?selectionFixture=reset&selectionImages=250")
    expect(page.locator(".statusbar")).to_contain_text("250 images")
    expect(page.locator(".thumb").first).to_be_visible()
    press(page, "Home")

    # Highlight two images first; Selection Mode must not carry them over.
    press(page, "Space")
    press(page, "ArrowRight")
    press(page, "Space")
    expect(page.locator(".statusbar")).to_contain_text("2 selected")

    open_palette_and_click(page, "Start Selection")
    dialog = page.get_by_role("dialog", name=re.compile("Start Selection"))
    expect(dialog).to_be_visible()
    # The source is resolved by the backend and is larger than the loaded page.
    expect(dialog).to_contain_text("250 images")
    visible_thumbs = page.locator(".thumb").count()
    assert 0 < visible_thumbs < 250, f"expected a paged grid, saw {visible_thumbs} thumbnails"
    expect(dialog).to_contain_text("Starts with an empty shortlist")

    fill_bound_input(page, dialog.locator("input").first, "Big shoot")
    dialog.get_by_role("button", name=re.compile("^Start Selection")).click()

    expect(page.locator(".selection-bar")).to_contain_text("Selection: Big shoot")
    expect(page.locator("[data-selection-counts]")).to_contain_text("Source 250")
    expect(page.locator("[data-selection-counts]")).to_contain_text("Shortlist 0")
    expect(page.locator("[data-shortlisted='true']")).to_have_count(0)


def test_selection_toolbar_layout(page: Page) -> None:
    """SM9 — Selection controls remain clickable and above content at narrow width."""
    original = page.viewport_size
    try:
        page.set_viewport_size({"width": 900, "height": 720})
        wait_for_app(page, f"{URL}?selectionFixture=reset")
        start_selection_via_dialog(page, "Narrow client selection", "4")
        press(page, "Home")
        press(page, "Space")
        bar = page.get_by_role("toolbar", name="Selection Mode", exact=True)
        for label in ["Shortlist", "Source"]:
            bar.get_by_role("radio", name=label, exact=True).click()
            expect(bar.get_by_role("radio", name=label, exact=True)).to_have_attribute("aria-checked", "true")
            expect(page.locator(".thumb")).to_have_count(1 if label == "Shortlist" else 20)
        bounds = bar.bounding_box()
        thumb = page.locator(".thumb").first.bounding_box()
        assert bounds and thumb and thumb["y"] >= bounds["y"] + bounds["height"] - 1
        assert bounds["x"] >= 0 and bounds["x"] + bounds["width"] <= 900
        page.screenshot(path=str(SHOTS / "selection-narrow-toolbar.png"), full_page=True)
        bar.get_by_role("button", name=re.compile("^Finish")).click()
        expect(page.get_by_role("dialog", name=re.compile("Finish Selection"))).to_be_visible()
    finally:
        if original:
            page.set_viewport_size(original)


def test_selection_space_independence(page: Page) -> None:
    """SM2 — Space toggles the focused image's shortlist membership only; it
    never highlights, and accept/reject decisions never change membership."""
    wait_for_app(page, f"{URL}?selectionFixture=reset")
    press(page, "Home")
    start_selection_via_dialog(page, "Space proof")

    expect_focused_state(page, ", not shortlisted,")
    press(page, "Space")
    expect_focused_state(page, ", Shortlisted,")
    # Space did not highlight the focused image.
    expect_focused_state(page, ", not selected,")
    expect_shortlist_count(page, 1)

    press(page, "Space")
    expect_focused_state(page, ", not shortlisted,")
    expect_shortlist_count(page, 0)

    # Review decisions stay independent of membership. Rejecting hides the
    # image from the Source view (normal rejected filter) but never changes
    # membership: the Shortlist keeps it visible with both states.
    press(page, "Space")
    expect_shortlist_count(page, 1)
    press(page, "x")
    expect_shortlist_count(page, 1)
    page.get_by_role("radio", name="Shortlist").click()
    expect(page.locator(".thumb")).to_have_count(1)
    expect_focused_state(page, "decision reject")
    expect_focused_state(page, ", Shortlisted,")


def test_selection_group_membership_undo(page: Page) -> None:
    """SM3 — Group commands move the highlighted set as one undoable operation."""
    wait_for_app(page, f"{URL}?selectionFixture=reset")
    press(page, "Home")
    start_selection_via_dialog(page, "Group proof")

    highlight_range(page, 3)
    open_palette_and_click(page, "Highlighted to Shortlist")
    expect_shortlist_count(page, 3)
    expect(page.locator("[data-shortlisted='true']")).to_have_count(3)

    highlight_range(page, 3)
    open_palette_and_click(page, "Highlighted from Shortlist")
    expect_shortlist_count(page, 0)
    expect(page.locator("[data-shortlisted='true']")).to_have_count(0)

    # Undo from Loupe bypasses the transient-highlight history, so each press
    # reverts exactly one membership group — never a partial group.
    press(page, "Enter")
    press(page, "Meta+z")
    expect_shortlist_count(page, 3)  # the remove group, reverted in one press
    press(page, "Meta+z")
    expect_shortlist_count(page, 0)  # the add group, reverted in one press
    press(page, "Meta+Shift+z")
    expect_shortlist_count(page, 3)  # redo re-applies the add group
    press(page, "Escape")
    expect(page.locator("[data-shortlisted='true']")).to_have_count(3)


def test_selection_scope_navigation_and_filtering(page: Page) -> None:
    """SM4 — Source and Shortlist scopes keep their own focus and content, and
    search filters within the captured source without touching membership."""
    wait_for_app(page, f"{URL}?selectionFixture=reset&selectionImages=250")
    press(page, "Home")
    start_selection_via_dialog(page, "Scope proof")

    # Shortlist two members in addition order, then park the source focus.
    press(page, "Space")
    press(page, "ArrowRight")
    press(page, "ArrowRight")
    press(page, "Space")
    expect_shortlist_count(page, 2)
    for _ in range(3):
        press(page, "ArrowRight")
    assert_thumb_focus_has_filename(page, "image-5.png")

    # Shortlist scope shows exactly the members in addition order.
    page.get_by_role("radio", name="Shortlist").click()
    expect(page.locator(".thumb")).to_have_count(2)
    assert thumb_filenames(page) == ["image-0.png", "image-2.png"]
    assert_thumb_focus_has_filename(page, "image-0.png")

    # Switching back restores the source's own focus position.
    page.get_by_role("radio", name="Source").click()
    assert_thumb_focus_has_filename(page, "image-5.png")
    page.get_by_role("radio", name="Shortlist").click()
    assert_thumb_focus_has_filename(page, "image-0.png")

    # Space in the Shortlist view removes the focused member.
    press(page, "Space")
    expect_shortlist_count(page, 1)
    expect(page.locator(".thumb")).to_have_count(1)
    assert_thumb_focus_has_filename(page, "image-2.png")

    # Search layers within the stable source; the snapshot count is unchanged
    # and off-screen members survive the filter.
    page.get_by_role("radio", name="Source").click()
    press(page, "/")
    expect(page.locator(".command-input")).to_be_visible()
    set_search_value(page, "image-24")
    press(page, "Enter")
    expect(page.locator(".selection-bar")).to_contain_text("within the source")
    expect(page.locator(".selection-bar")).to_contain_text("image-24")
    expect(page.locator("[data-selection-counts]")).to_contain_text("Source 250")
    expect(page.locator(".thumb")).to_have_count(11)
    page.get_by_role("radio", name="Shortlist").click()
    expect(page.locator(".thumb")).to_have_count(1)
    assert_thumb_focus_has_filename(page, "image-2.png")

    # Clearing the search restores the full source view.
    page.get_by_role("radio", name="Source").click()
    press(page, "/")
    page.locator(".command-input").focus()
    set_search_value(page, "")
    press(page, "Enter")
    expect(page.locator(".selection-bar")).not_to_contain_text("within the source")


def test_selection_persistence_failure_retry(page: Page) -> None:
    """SM5 — An injected save failure rolls the markers back and Retry applies
    the same captured images."""
    wait_for_app(page, f"{URL}?selectionFixture=reset")
    press(page, "Home")
    start_selection_via_dialog(page, "Retry proof")

    press(page, "Space")
    expect_shortlist_count(page, 1)

    page.evaluate("window.__CULL_E2E_SHORTLIST_FAILURES__ = 1")
    press(page, "ArrowRight")
    press(page, "Space")
    toast = page.locator(".toast").filter(has_text="Could not update the shortlist")
    expect(toast).to_be_visible()
    # Rollback: the optimistic marker is gone and the persisted count stands.
    expect_shortlist_count(page, 1)
    expect_focused_state(page, ", not shortlisted,")

    toast.get_by_role("button", name="Retry").click()
    expect_shortlist_count(page, 2)
    expect_focused_state(page, ", Shortlisted,")


def test_selection_reload_resume(page: Page) -> None:
    """SM6 — The run survives a real page reload and auto-resumes from the
    persisted fixture (the harness keeps sessionStorage across this reload)."""
    wait_for_app(page, f"{URL}?selectionFixture=reset")
    press(page, "Home")
    start_selection_via_dialog(page, "Resume proof")
    press(page, "Space")
    for _ in range(3):
        press(page, "ArrowRight")
    press(page, "Space")
    expect_shortlist_count(page, 2)

    # Plain reload (no fixture reset): the mock hydrates the sessionStorage
    # fixture written by the mutations above, then the app auto-resumes.
    wait_for_app(page, URL)
    expect(page.locator(".selection-bar")).to_contain_text("Selection: Resume proof")
    expect(page.locator("[data-selection-counts]")).to_contain_text("Source 20")
    expect_shortlist_count(page, 2)
    expect_focused_state(page, ", Shortlisted,")


def test_selection_finish_summary(page: Page) -> None:
    """SM7 — Finish reports the rejected-shortlist conflict, then the result
    becomes a normal collection with files and decisions untouched."""
    wait_for_app(page, f"{URL}?selectionFixture=reset")
    press(page, "Home")
    start_selection_via_dialog(page, "Client final", "4")

    # Four members, then reject the focused one, then a fifth member. The
    # mutation after the decision refreshes the run state with the conflict.
    for _ in range(3):
        press(page, "Space")
        press(page, "ArrowRight")
    press(page, "Space")
    expect_shortlist_count(page, 4)
    press(page, "x")
    # Rejected images leave the default source view and focus advances.
    assert_thumb_focus_has_filename(page, "image-4.png")
    press(page, "Space")
    expect_shortlist_count(page, 5)

    expect(page.locator(".selection-bar")).to_contain_text("1 shortlisted image is also rejected")

    page.locator(".selection-bar").get_by_role("button", name=re.compile("^Finish")).click()
    dialog = page.get_by_role("dialog", name=re.compile("Finish Selection"))
    expect(dialog).to_be_visible()
    expect(dialog).to_contain_text("Client final")
    expect(dialog).to_contain_text("Source: 20 images")
    expect(dialog.locator("[data-finish-shortlist-count]")).to_contain_text("Shortlist: 5 image")
    expect(dialog.locator("[data-finish-shortlist-count]")).to_contain_text("1 more than the target of 4")
    expect(dialog).to_contain_text("1 shortlisted image is also marked rejected")
    expect(dialog).to_contain_text("No files are copied, moved, or deleted")
    dialog.get_by_role("button", name=re.compile("^Finish Selection")).click()

    # The mode exits and the resulting collection opens in the grid. The
    # rejected member stays in the run (finish dialog above) while the normal
    # collection view keeps the default rejected filter, so 5 members show 4
    # tiles, in shortlist order, with decisions and files untouched.
    expect(page.locator(".selection-bar")).to_have_count(0)
    expect(page.locator(".toast")).to_contain_text("Selection finished")
    expect(page.locator(".thumb")).to_have_count(4)
    assert thumb_filenames(page) == ["image-0.png", "image-1.png", "image-2.png", "image-4.png"]


def test_selection_archive_restore(page: Page) -> None:
    """SM8 — Archive keeps the run resumable and Restore brings it back with
    membership intact."""
    wait_for_app(page, f"{URL}?selectionFixture=reset")
    press(page, "Home")
    start_selection_via_dialog(page, "Archive proof")
    press(page, "Space")
    expect_shortlist_count(page, 1)

    page.locator(".selection-bar").get_by_role("button", name=re.compile("^Archive")).click()
    confirm = page.get_by_role("dialog", name=re.compile("Archive Selection"))
    expect(confirm).to_be_visible()
    expect(confirm).to_contain_text("keeps its shortlist (1)")
    confirm.get_by_role("button", name="Keep Active").click()
    expect(confirm).to_have_count(0)
    expect(page.locator(".selection-bar")).to_be_visible()

    page.locator(".selection-bar").get_by_role("button", name=re.compile("^Archive")).click()
    confirm = page.get_by_role("dialog", name=re.compile("Archive Selection"))
    confirm.get_by_role("button", name="Archive", exact=True).click()
    expect(page.locator(".selection-bar")).to_have_count(0)

    open_palette_and_click(page, "Resume Selection")
    resume_dialog = page.get_by_role("dialog", name=re.compile("Resume Selection"))
    expect(resume_dialog).to_be_visible()
    expect(resume_dialog).to_contain_text("Archive proof")
    resume_dialog.get_by_role("button", name="Restore and Resume").click()

    expect(page.locator(".selection-bar")).to_contain_text("Selection: Archive proof")
    expect_shortlist_count(page, 1)
    expect_focused_state(page, ", Shortlisted,")


def test_first_screen_recent_items(page: Page) -> None:
    try:
        page.set_viewport_size({"width": 960, "height": 640})
        page.goto(f"{URL}?emptyLibrary=1")
        expect(page.locator(".tabbar")).to_be_visible()
        expect(page.get_by_role("heading", name="No media imported")).to_be_visible()
        expect(page.get_by_role("button", name="Import Folder", exact=True)).to_be_visible()
        toggle = page.get_by_role("button", name="Recent items", exact=True)
        expect(toggle).to_have_attribute("aria-expanded", "false")
        assert page.evaluate("window.__CULL_TODAY_SCANS__ || 0") == 0
        toggle.click()
        panel = page.get_by_role("region", name="Recent items on the first screen")
        expect(panel.get_by_text("Recently modified · Codex media", exact=True)).to_be_visible()
        posters = panel.locator("li img")
        expect(posters).to_have_count(2)
        for width in (620, 1440, 960):
            page.set_viewport_size({"width": width, "height": 640})
            expect(posters.first).to_be_visible()
            assert posters.first.evaluate("img => img.clientWidth > 100 && img.clientHeight >= 72")
            assert panel.evaluate("node => node.scrollWidth <= node.clientWidth")
        panel.get_by_role("button", name="Refresh recent").click()
        expect(posters).to_have_count(2)
        panel.get_by_role("button", name=re.compile(r"^b\.png")).click()
        dialog = page.get_by_role("dialog", name="Today media review")
        expect(dialog.get_by_role("region", name="File preview").get_by_role("heading", name="b.png")).to_be_visible()
        page.keyboard.press("Escape")
        expect(dialog).not_to_be_visible()
        expect(toggle).to_have_attribute("aria-expanded", "true")
        assert page.evaluate("localStorage.getItem('cull.home.recent.v1')") == "true"
        toggle.click()
        expect(panel.get_by_text("Recently modified · Codex media", exact=True)).not_to_be_visible()
        assert page.evaluate("localStorage.getItem('cull.home.recent.v1')") == "false"
    finally:
        page.set_viewport_size({"width": 1440, "height": 960})


def test_today_adaptive_corner_marks(page: Page) -> None:
    wait_for_app(page, f"{URL}?todayCloudView=1")
    page.get_by_role("button", name="Today", exact=True).click()
    dialog = page.get_by_role("dialog", name="Today media review")
    card = dialog.locator('[data-item-id="b"]')
    expect(card).to_have_attribute("aria-describedby", "cloud-b")
    expect(card.locator("#cloud-b")).to_have_attribute("aria-label", "Original in iCloud")
    number = card.locator(".number")
    expect(number).to_have_css("mix-blend-mode", "normal")
    expect(number).to_have_css("text-shadow", "none")
    expect(number).to_have_css("filter", "none")
    expect(card.locator(".cloud-mark")).to_have_css("mix-blend-mode", "difference")
    # Number pixels must stay identical over light and dark photos. The cloud
    # glyph still adapts to the underlying image.
    samples = []
    poster = card.locator(".poster")
    for bg in (24, 231):
        poster.evaluate("""(el, bg) => {
            el.style.background = `rgb(${bg},${bg},${bg})`;
            el.querySelector('img').hidden = false;
            for (const node of el.querySelectorAll('img, .preview-message')) node.style.visibility = 'hidden';
        }""", bg)
        page.evaluate("document.fonts.ready")
        sample = base64.b64encode(poster.screenshot(scale="css")).decode()
        corners, digits = page.evaluate("""async data => {
            const img = new Image();
            img.src = 'data:image/png;base64,' + data;
            await img.decode();
            const canvas = document.createElement('canvas');
            canvas.width = img.width; canvas.height = img.height;
            const ctx = canvas.getContext('2d'); ctx.drawImage(img, 0, 0);
            const corners = [5, img.width - 26].map(x => {
                const px = ctx.getImageData(x, 6, 21, 17).data;
                const reds = Array.from(px).filter((_, i) => (i % 4) === 0);
                return {min: Math.min(...reds), max: Math.max(...reds)};
            });
            // Exclude the rounded corners, where the underlying photo is visible.
            return [corners, Array.from(ctx.getImageData(11, 10, 12, 14).data)];
        }""", sample)
        samples.append(digits)
        assert corners[0]["max"] > 160 and corners[0]["min"] < 100, corners
        assert (corners[1]["max"] > 160 if bg < 100 else corners[1]["min"] < 100), corners
    assert samples[0] == samples[1], "Thumbnail numbers must not invert with the image"
    poster.evaluate("""el => el.style.background =
        'linear-gradient(to right,#181818 calc(100% - 15.5px),#e7e7e7 calc(100% - 15.5px))'""")
    mixed = base64.b64encode(poster.screenshot(scale="css")).decode()
    extremes = page.evaluate("""async data => {
        const img = new Image(); img.src = 'data:image/png;base64,' + data; await img.decode();
        const canvas = document.createElement('canvas');
        canvas.width = img.width; canvas.height = img.height;
        const ctx = canvas.getContext('2d'); ctx.drawImage(img, 0, 0);
        const reds = (x, w) => Array.from(ctx.getImageData(x, 6, w, 16).data).filter((_, i) => i % 4 === 0);
        return [Math.max(...reds(img.width - 24, 8)), Math.min(...reds(img.width - 15, 8))];
    }""", mixed)
    assert extremes[0] > 160 and extremes[1] < 100, extremes


def test_today_command_safety(page: Page) -> None:
    wait_for_app(page, URL+"?todayFinder=1")
    page.get_by_role("button", name="Today", exact=True).click()
    dialog = page.get_by_role("dialog", name="Today media review")
    expect(dialog.locator(".card").first).to_have_attribute("data-item-id", "a")
    generated = dialog.get_by_role("button", name="Codex-generated only", exact=True)
    generated.click()
    expect(dialog.get_by_text("1 file", exact=True)).to_be_visible()
    generated.click()
    expect(dialog.get_by_text("6 files", exact=True)).to_be_visible()
    # Transfer focus while arrow navigation still has a post-render focus queued.
    dialog.locator(".card").first.evaluate("""card => {
        card.focus();
        card.dispatchEvent(new KeyboardEvent('keydown', {key:'ArrowRight', bubbles:true}));
        card.closest('dialog').querySelector('.command').focus();
    }""")
    field = dialog.get_by_label("Media command")
    expect(field).to_be_focused()
    page.keyboard.type("Keep 1 and 2")
    expect(field).to_have_value("Keep 1 and 2")
    field.press("Escape")
    dialog.locator(".card").first.focus()
    page.keyboard.press("/")
    expect(field).to_be_focused()
    field.fill("Mark 1")
    dialog.get_by_role("button", name="Videos", exact=True).click()
    expect(dialog.locator(".card").first).to_have_attribute("data-item-id", "clip")
    expect(dialog.get_by_role("button", name="Run command")).to_be_disabled()
    field.press("Enter")
    expect(dialog.get_by_text("File numbers changed.", exact=False)).to_be_visible()
    expect(dialog.locator("article .mark[aria-pressed=true]")).to_have_count(0)
    field.press("Meta+a")
    page.keyboard.type("Keep one")
    field.press("Enter")
    expect(dialog.get_by_role("button", name="Keep 1", exact=True)).to_have_attribute("aria-pressed","true")
    page.keyboard.press("Meta+f")
    expect(dialog.locator(".media-search")).to_be_focused()


def test_today_local_copies(page: Page) -> None:
    wait_for_app(page, URL+"?todayCloudView=1")
    page.get_by_role("button", name="Today", exact=True).click()
    dialog = page.get_by_role("dialog", name="Today media review")
    expect(dialog.locator(".card")).to_have_count(4)
    command = dialog.get_by_label("Media command")
    command.fill("Keep 1 and 2")
    command.press("Enter")
    command.fill("Prepare share")
    command.press("Enter")
    expect(dialog.get_by_text("Repeat “Prepare share”", exact=False)).to_be_visible()
    dialog.get_by_role("button", name="Prepare local copies only (1)").click()
    expect(dialog.get_by_role("button", name="Open share sheet · 1")).to_be_visible()
    assert page.evaluate("window.__CULL_VIEW_REQUESTS__ || []") == []
    expect(dialog.locator(".pick-open")).to_have_count(2)
    dialog.get_by_role("button", name="Back to all picks").click()
    expect(dialog.get_by_role("button", name="Download and prepare share")).to_be_focused()
    expect(dialog.get_by_role("button", name="Download and prepare share")).to_be_visible()


def test_today_spans_window_width(page: Page) -> None:
    try:
        page.goto(URL)
        page.get_by_role("button", name="Today", exact=True).click()
        dialog = page.get_by_role("dialog", name="Today media review")
        expect(dialog).to_be_visible()
        for width in (1728, 1440, 620):
            page.set_viewport_size({"width": width, "height": 780})
            box = dialog.bounding_box()
            assert box and abs(box["x"]) <= 1 and abs(box["width"] - width) <= 1, (width, box)
            assert abs(box["y"]) <= 1 and abs(box["height"] - 780) <= 1, box
            assert dialog.evaluate("el => el.scrollWidth <= el.clientWidth")
        page.keyboard.press("Escape")
        expect(dialog).not_to_be_visible()
        expect(page.locator(".statusbar")).to_be_visible()
    finally:
        page.set_viewport_size({"width": 1440, "height": 960})


def test_today_retry_save(page: Page) -> None:
    # The main smoke page clears localStorage on every navigation.
    page = page.context.browser.new_page()
    page.set_viewport_size({"width": 960, "height": 840})
    try:
        wait_for_app(page, URL)
        page.evaluate("localStorage.removeItem('cull.today.v1')")
        page.get_by_role("button", name="Today", exact=True).click()
        dialog = page.get_by_role("dialog", name="Today media review")
        expect(dialog.get_by_role("button", name="Open 2 b.png")).to_be_visible()
        command = dialog.get_by_label("Media command")
        command.fill("Keep 1 and 2")
        command.press("Enter")
        dialog.get_by_role("button", name="Picks 2").click()
        read = "localStorage.getItem('cull.today.v1')"
        before = page.evaluate(read)
        assert before
        page.evaluate("""() => {
            const save = Storage.prototype.setItem
            let failures = 3
            Storage.prototype.setItem = function(key, value) {
                if (this === localStorage && key === 'cull.today.v1' && failures-- > 0)
                    throw new DOMException('test', 'QuotaExceededError')
                return save.call(this, key, value)
            }
        }""")
        dialog.get_by_role("button", name="Move pick 2 up").click()
        panel = dialog.get_by_role("region", name="Picks and sharing")
        retry = panel.get_by_role("button", name="Retry save")
        expect(panel.get_by_text("1. b.png", exact=True)).to_be_visible()
        expect(panel.get_by_role("alert")).to_contain_text("Changes not saved")
        assert page.evaluate(read) == before
        retry.click()
        expect(panel.get_by_role("alert")).to_contain_text("Retry 1 failed")
        expect(retry).to_be_visible()
        assert page.evaluate(read) == before
        request_quit = "window.__CULL_E2E_EMIT__('picks-quit-requested', 'main')"
        prompt = page.get_by_role("dialog", name="Save changes before quitting Cull?")
        page.evaluate("window.__CULL_E2E_EMIT__('picks-quit-requested', 'window-2')")
        expect(prompt).not_to_be_visible()
        expect(panel.get_by_role("alert")).to_be_visible()
        page.evaluate(request_quit)
        expect(prompt).to_be_visible()
        prompt.get_by_role("button", name="Retry Save and Quit").click()
        expect(prompt.get_by_role("alert")).to_contain_text("Retry 2 failed")
        assert page.evaluate(read) == before
        page.evaluate(request_quit)
        expect(prompt.get_by_role("alert")).to_contain_text("Retry 2 failed")
        prompt.get_by_role("button", name="Cancel").click()
        expect(prompt).not_to_be_visible()
        expect(panel.get_by_text("1. b.png", exact=True)).to_be_visible()
        dialog.get_by_role("button", name="Close Today").click()
        page.evaluate(request_quit)
        expect(prompt.get_by_role("button", name="Quit Without Saving")).to_be_visible()
        page.keyboard.press("Escape")
        expect(prompt).not_to_be_visible()
        assert page.evaluate(read) == before
        page.get_by_role("button", name="Today", exact=True).click()
        dialog.get_by_role("button", name="Picks 2").click()
        expect(panel.get_by_text("1. b.png", exact=True)).to_be_visible()
        retry.click()
        expect(retry).to_have_count(0)
        expect(panel.get_by_role("status")).to_have_text("Changes saved")
        assert page.evaluate(read) != before
        page.reload()
        page.get_by_role("button", name="Today", exact=True).click()
        dialog.get_by_role("button", name="Picks 2").click()
        expect(panel.get_by_text("1. b.png", exact=True)).to_be_visible()
        expect(panel.get_by_text("2. a.png", exact=True)).to_be_visible()

        # An edit from another window must survive a stale retry.
        newer = page.evaluate(read)
        before = page.evaluate("data => {const s=JSON.parse(data); s.sets.Other=[]; return JSON.stringify(s)}", before)
        page.evaluate("data => localStorage.setItem('cull.today.v1', data)", before)
        dialog.get_by_role("button", name="Move pick 2 up").click()
        expect(panel.get_by_role("alert")).to_contain_text("Another window")
        page.evaluate(request_quit)
        expect(prompt.get_by_role("button", name="Replace Saved Version and Quit")).to_be_visible()
        expect(prompt.get_by_role("button", name="Cancel")).to_be_focused()
        page.keyboard.press("Enter")
        expect(prompt).not_to_be_visible()
        assert page.evaluate(read) == before

        # Simulate the last localStorage write missing after WebKit exits.
        page.evaluate("""async ([previous, saved]) => {
            const db = await new Promise((resolve, reject) => {
                const open = indexedDB.open('cull-picks-recovery', 1)
                open.onsuccess = () => resolve(open.result)
                open.onerror = () => reject(open.error)
            })
            await new Promise((resolve, reject) => {
                const tx = db.transaction('retry', 'readwrite')
                tx.objectStore('retry').put({previous, saved}, 'cull.today.v1')
                tx.oncomplete = resolve
                tx.onabort = () => reject(tx.error)
            })
            db.close()
        }""", [before, newer])
        page.reload()
        page.get_by_role("button", name="Today", exact=True).click()
        dialog.get_by_role("button", name="Picks 2").click()
        expect(panel.get_by_text("1. b.png", exact=True)).to_be_visible()
        assert page.evaluate(read) == newer

        # A concurrent save must not overwrite an existing numbered collection.
        page.evaluate("""() => {
            const key = 'cull.today.v1'
            const snapshot = JSON.parse(localStorage.getItem(key))
            snapshot.sets['Picks (2)'] = snapshot.sets.Picks.slice(0, 1)
            localStorage.setItem(key, JSON.stringify(snapshot))
        }""")
        dialog.get_by_role("button", name="Move pick 2 up").click()
        inline = panel.get_by_role("textbox", name="New collection name")
        inline_save = panel.get_by_role("button", name="Save Both", exact=True)
        expect(inline).to_have_value("Picks (3)")
        before_inline = page.evaluate(read)
        button_y = inline_save.bounding_box()["y"]
        for invalid in ("   ", "picks", " Picks (2) "):
            inline.fill(invalid)
            expect(inline_save).to_be_disabled()
            inline.press("Enter")
            assert page.evaluate(read) == before_inline
            assert inline_save.bounding_box()["y"] == button_y
        inline.fill("Вариант")
        inline.press("Escape")
        expect(inline).to_have_value("Picks (3)")
        expect(dialog).to_be_visible()
        page.evaluate(request_quit)
        save_both = prompt.get_by_role("button", name="Save Both and Quit")
        expect(save_both).to_be_visible()
        field = prompt.get_by_role("textbox", name="New collection name")
        expect(field).to_have_value("Picks (3)")
        expect(prompt.get_by_role("button", name="Cancel")).to_be_focused()
        cancel = prompt.get_by_role("button", name="Cancel")
        cancel.click()
        inline.fill("Для сайта")
        page.evaluate(request_quit)
        expect(field).to_have_value("Для сайта")
        cancel.click()
        expect(inline).to_have_value("Для сайта")
        assert page.evaluate(read) == before_inline
        page.evaluate(request_quit)
        expect(field).to_have_value("Для сайта")
        initial_y = save_both.bounding_box()["y"]
        for invalid in ("   ", "pIcKs", " Picks (2) "):
            field.fill(invalid)
            expect(save_both).to_be_disabled()
            assert save_both.bounding_box()["y"] == initial_y
            field.press("Enter")
            expect(prompt).to_be_visible()
        field.fill("Для печати")
        expect(save_both).to_be_enabled()
        cancel.click()
        expect(inline).to_have_value("Для печати")
        page.evaluate(request_quit)
        expect(field).to_have_value("Для печати")
        expect(cancel).to_be_focused()
        page.keyboard.press("Escape")
        expect(inline).to_have_value("Для печати")
        expect(dialog).to_be_visible()
        page.evaluate(request_quit)
        field.fill("Вариант")
        page.keyboard.press("Escape")
        expect(inline).to_have_value("Вариант")
        assert page.evaluate(read) == before_inline
        inline.press("Escape")
        expect(inline).to_have_value("Picks (3)")
        panel.get_by_role("button", name="Save Both", exact=True).click()
        collection = panel.get_by_role("combobox", name="Active collection")
        expect(collection).to_have_value("Picks (3)")
        expect(panel.get_by_text("1. a.png", exact=True)).to_be_visible()
        collection.select_option("Picks")
        expect(panel.get_by_text("1. b.png", exact=True)).to_be_visible()
        collection.select_option("Picks (2)")
        expect(panel.locator(".pick-open")).to_have_count(1)
        collection.select_option("Picks (3)")
        expect(panel.get_by_text("2. b.png", exact=True)).to_be_visible()

        # Submitting a custom name saves the current order without replacing the other one.
        page.evaluate("""() => {
            const key = 'cull.today.v1'
            const data = JSON.parse(localStorage.getItem(key))
            data.sets.Extra = []
            localStorage.setItem(key, JSON.stringify(data))
        }""")
        dialog.get_by_role("button", name="Move pick 2 up").click()
        expect(panel.get_by_role("alert")).to_contain_text("Another window")
        page.evaluate(request_quit)
        field.fill("  Для печати  ")
        field.press("Enter")
        expect(prompt).not_to_be_visible()
        expect(collection).to_have_value("Для печати")
        saved = page.evaluate(f"JSON.parse({read})")
        assert saved["sets"]["Для печати"] == saved["sets"]["Picks (3)"][::-1]
        assert saved["sets"]["Extra"] == []

        # Save directly from the list, without requesting quit.
        page.evaluate("""() => {
            const key = 'cull.today.v1'
            const data = JSON.parse(localStorage.getItem(key))
            data.sets.More = []
            localStorage.setItem(key, JSON.stringify(data))
        }""")
        dialog.get_by_role("button", name="Move pick 2 up").click()
        expect(inline).to_have_value("Для печати (2)")
        inline.fill("  Для сайта  ")
        inline.press("Enter")
        expect(collection).to_have_value("Для сайта")
        expect(prompt).not_to_be_visible()
        expect(dialog).to_be_visible()
        expect(panel.get_by_role("status")).to_contain_text("Для сайта")
        after_inline = page.evaluate(f"JSON.parse({read})")
        assert after_inline["sets"]["Для сайта"] == saved["sets"]["Для печати"][::-1]
        assert after_inline["sets"]["Для печати"] == saved["sets"]["Для печати"]
        assert after_inline["sets"]["More"] == []
    finally:
        page.close()


def test_today(page: Page) -> None:
    page.goto(URL)
    page.get_by_role("button", name="Today", exact=True).click(timeout=10000)
    dialog = page.get_by_role("dialog", name="Today media review")
    expect(dialog.get_by_role("button", name="Open chat for 1 Test a")).to_be_visible()
    expect(dialog.get_by_role("region", name="File preview")).to_have_count(0)
    command = dialog.get_by_label("Media command")
    command.fill("Select two")
    command.press("Enter")
    expect(dialog.get_by_role("button", name="Open 2 b.png")).to_have_attribute("aria-current", "true")
    expect(dialog.get_by_role("button", name="Keep 2")).to_have_attribute("aria-pressed", "false")
    expect(dialog.get_by_role("region", name="File preview").locator("img")).to_be_visible()
    dialog.get_by_role("button", name="View full screen").click()
    expanded = dialog.get_by_role("button", name="Exit full screen")
    expect(expanded).to_be_visible()
    expect(dialog.locator(".media-stage.expanded img.full-image")).to_be_visible()
    page.keyboard.press("Escape")
    expect(dialog.get_by_role("button", name="View full screen")).to_be_visible()
    card = dialog.get_by_role("button", name="Open 2 b.png")
    card.press("Space")
    expect(expanded).to_be_visible()
    expanded.click()
    expect(card).to_have_attribute("aria-current", "true")
    dialog.get_by_text("Related chats", exact=True).click()
    expect(dialog.get_by_role("button", name="Project thread")).to_be_visible()
    expect(dialog.get_by_role("button", name="Refresh files").locator("svg")).to_be_visible()
    expect(dialog.get_by_role("button", name="Run command").locator("svg")).to_be_visible()
    command = dialog.get_by_label("Media command")
    command.fill("Keep 1 and 2")
    command.press("Enter")
    dialog.get_by_role("button", name="Picks 2").click()
    expect(dialog.get_by_text("1. a.png", exact=True)).to_be_visible()
    command.fill("Put 2 first")
    command.press("Enter")
    expect(dialog.get_by_text("1. b.png", exact=True)).to_be_visible()
    expect(dialog.get_by_role("button", name="Undo", exact=True)).to_have_count(0)
    expect(dialog.get_by_role("button", name="Commands", exact=True)).to_have_count(0)
    command.fill("draft")
    command.press("Meta+z")
    expect(dialog.get_by_text("1. b.png", exact=True)).to_be_visible()
    command.fill("")
    command.press("Meta+z")
    expect(dialog.get_by_text("1. a.png", exact=True)).to_be_visible()
    dialog.get_by_role("button", name="Prepare share").click()
    expect(dialog.get_by_text("Open share sheet · 2")).to_be_visible()
    dialog.get_by_role("button", name="Remove pick 1").click()
    expect(dialog.get_by_text("Open share sheet · 2")).to_have_count(0)
    page.keyboard.press("Escape")
    expect(dialog).not_to_be_visible()



def test_today_chat_list(page: Page) -> None:
    try:
        for width in (1280, 620):
            page.set_viewport_size({"width": width, "height": 800})
            wait_for_app(page, f"{URL}?todayChatList=1")
            page.get_by_role("button", name="Today", exact=True).click()
            dialog = page.get_by_role("dialog", name="Today media review")
            dialog.get_by_role("button", name="Open 2 b.png").click()
            panel = dialog.get_by_role("region", name="File preview")
            summary = panel.get_by_text("Related chats · 2", exact=True)
            summary.click()
            listing = panel.get_by_role("list")
            rows = listing.get_by_role("listitem")
            expect(rows).to_have_count(2)
            first = rows.nth(0).get_by_role("button", name=re.compile("^Review the last three"))
            second = rows.nth(1).get_by_role("button", name="Project review")
            expect(second).to_be_visible()
            assert first.evaluate("el => getComputedStyle(el).textAlign") == "left"
            title = first.locator(".related-title")
            assert title.evaluate("el => el.scrollWidth <= el.clientWidth")
            assert abs(title.bounding_box()["x"] - second.locator(".related-title").bounding_box()["x"]) < 1
            icon = first.locator('[data-provider=codex]')
            expect(icon).to_have_attribute("title", "Codex")
            expect(second.locator('[data-provider=codex]')).to_be_visible()
            assert abs(icon.bounding_box()["x"] - panel.locator(".related-context").bounding_box()["x"]) < 1
            assert second.bounding_box()["y"] >= first.bounding_box()["y"] + first.bounding_box()["height"]
            panel.locator(".related-chats").screenshot(path=str(SHOTS / f"related-chats-{width}.png"))
            summary.focus()
            page.keyboard.press("Tab")
            expect(first).to_be_focused()
            page.keyboard.press("Tab")
            expect(second).to_be_focused()
            page.keyboard.press("Enter")
            expect(dialog).to_be_visible()
    finally:
        page.set_viewport_size({"width": 1280, "height": 800})



def test_today_video_evidence(page: Page) -> None:
    wait_for_app(page, f"{URL}?todayEvidence=1&cachedCloud=1")
    page.get_by_role("button", name="Today", exact=True).click()
    dialog = page.get_by_role("dialog", name="Today media review")
    media = dialog.get_by_role("group", name="Media filters")
    media.get_by_role("button", name="Videos", exact=True).click()
    expect(dialog.get_by_role("button", name=re.compile("^Open [0-9]+ clip.mp4$"))).to_have_count(1)
    expect(dialog.get_by_role("button", name=re.compile("^Open [0-9]+ [ab].png$"))).to_have_count(0)
    card = dialog.get_by_role("button", name="Open 1 clip.mp4")
    expect(card.get_by_text("0:56", exact=True)).to_be_visible()
    card.press("Shift+Period")
    assert not card.inner_text().strip()
    card.press("Shift+Period")
    expect(card.get_by_text("0:56", exact=True)).to_be_visible()
    card.press("Shift+Period")
    expect(card.locator("time")).to_have_text(re.compile(r"^\d{2}:\d{2}$"))
    expect(card.get_by_title("Original in iCloud")).to_be_visible()
    assert page.evaluate("window.__CULL_CLOUD_REQUESTS__ || 0") == 0
    card.click()
    preview = dialog.get_by_role("region", name="File preview")
    expect(preview.get_by_text("File matches · 2", exact=True)).to_be_visible()
    page.evaluate("Object.defineProperty(navigator,'clipboard',{value:{writeText:async()=>{}}})")
    page.evaluate("Element.prototype.requestFullscreen = undefined")
    preview.get_by_role("button", name="View full screen").click()
    page.keyboard.press("r")
    picker=preview.get_by_label("Codex chat for regeneration")
    expect(picker).to_be_focused()
    assert page.evaluate("window.__CULL_CHAT_OPEN__ || null") is None
    picker.select_option("verified")
    page.keyboard.press("Escape")
    preview.get_by_role("button", name="Context & regenerate", exact=True).first.click()
    expect(preview.locator("textarea").first).to_have_value(re.compile("Make a new cover with blue lettering"))
    edited = "Рисунок & #1 + 100%\nReview only"
    preview.locator("textarea").first.fill(edited)
    preview.get_by_role("button", name="Open draft in Codex").click()
    page.wait_for_function("window.__CULL_CHAT_OPEN__?.draft")
    assert page.evaluate("window.__CULL_CHAT_OPEN__") == {"id":"clip", "relatedId":"verified", "draft":edited}
    page.evaluate("window.__CULL_CHAT_OPEN__=null")
    preview.get_by_role("button", name="View full screen").click()
    page.keyboard.press("r")
    page.wait_for_function("window.__CULL_CHAT_OPEN__?.draft")
    assert page.evaluate("window.__CULL_CHAT_OPEN__") == {"id":"clip", "relatedId":"verified", "draft":edited}
    page.keyboard.press("Escape")
    expect(preview.get_by_text("Checksum matches", exact=True)).to_be_visible()
    expect(preview.get_by_text("File linked in reply", exact=True)).to_be_visible()
    expect(preview.get_by_text("Same project folder.", exact=False)).to_have_count(0)
    expect(preview.get_by_role("listitem").first.get_by_role("button", name=re.compile("^Fixture delivery"))).to_be_visible()
    media.get_by_role("button", name="Codex images", exact=True).click()
    expect(dialog.get_by_role("button", name=re.compile("^Open [0-9]+ clip.mp4$"))).to_have_count(0)
    expect(dialog.get_by_role("button", name=re.compile("^Open [0-9]+ [ab].png$"))).to_have_count(2)



def test_today_date_range(page):
    page.goto(URL+"?todayDateRange=1")
    page.get_by_role("button", name="Today", exact=True).click()
    dialog = page.get_by_role("dialog", name="Today media review")
    date = dialog.get_by_role("button", name=re.compile("Review date:"))
    calendar = dialog.get_by_role("dialog", name="Choose review date")
    files = lambda n: expect(dialog.get_by_text(f"{n} files", exact=True)).to_be_visible()

    date.click()
    today = calendar.locator("[aria-current=date]")
    expect(today).to_be_focused()
    calendar.get_by_role("button", name="Date range").click()
    today.click()
    expect(calendar.get_by_text("Choose the other date")).to_be_visible()
    page.keyboard.press("ArrowLeft")
    page.keyboard.press("Enter")
    expect(calendar).not_to_be_visible()
    files(2)

    date.click()
    expect(calendar.locator(".day[aria-pressed=true]")).to_have_count(2)
    page.screenshot(path=str(SHOTS / "today-date-range.png"), animations="disabled")
    calendar.get_by_role("button", name="Next month").click()
    calendar.get_by_role("button", name="Previous month").click()
    page.keyboard.press("Escape")
    files(2)

    date.click()
    calendar.get_by_role("button", name="Today").click()
    date.click()
    page.keyboard.press("ArrowLeft")
    page.keyboard.press("ArrowLeft")
    page.keyboard.press("Shift+Enter")
    files(3)
    date.click()
    calendar.get_by_role("button", name="Today").click()
    date.click()
    page.keyboard.press("ArrowRight")
    calendar.locator('[data-day][tabindex="0"]').click(modifiers=["Shift"])
    files(2)
    date.click()
    calendar.get_by_role("button", name="All dates").click()
    files(4)


def test_today_finder_selection(page: Page) -> None:
    page.goto(URL+"?todayFinder=1")
    page.evaluate("localStorage.removeItem('cull.today.v1')")
    page.get_by_role("button",name="Today", exact=True).click()
    dialog=page.get_by_role("dialog",name="Today media review")
    grid=dialog.get_by_role("region",name="Numbered media")
    buttons=grid.locator("button.card")
    expect(buttons).to_have_count(6)
    expect(buttons.nth(1)).to_have_attribute("tabindex","-1")
    buttons.nth(0).click()
    expect(buttons.nth(0)).to_have_attribute("aria-current","true")
    expect(buttons.nth(0)).to_have_attribute("aria-pressed","true")
    buttons.nth(3).click(modifiers=["Meta"])
    expect(dialog.get_by_text("2 selected",exact=True)).to_be_visible()
    page.keyboard.press("Meta+c")
    page.wait_for_function("window.__CULL_FINDER_FILES__?.length === 2")
    assert len(set(page.evaluate("window.__CULL_FINDER_FILES__"))) == 2
    expect(buttons.nth(3)).not_to_have_attribute("aria-current","true")
    expect(dialog.get_by_role("button",name="Picks 0")).to_be_visible()
    buttons.nth(3).click(modifiers=["Meta"])
    expect(dialog.get_by_text("1 selected",exact=True)).to_be_visible()
    buttons.nth(5).click(modifiers=["Shift"])
    assert page.evaluate("window.getSelection()?.toString() || ''") == ""
    expect(dialog.get_by_text("3 selected",exact=True)).to_be_visible()
    expect(buttons.nth(3)).to_have_attribute("aria-pressed","true")
    expect(buttons.nth(4)).to_have_attribute("aria-pressed","true")
    expect(buttons.nth(5)).to_have_attribute("aria-pressed","true")
    expect(buttons.nth(0)).to_have_attribute("aria-pressed","false")
    expect(buttons.nth(0)).to_have_attribute("aria-current","true")
    buttons.nth(4).click(button="right")
    context=page.get_by_role("menu")
    expect(context).to_contain_text("Add 3 to Picks")
    page.keyboard.press("Escape")
    expect(buttons.nth(4)).to_be_focused()
    page.screenshot(path=str(SHOTS/"today-finder-selection.png"))
    bar=dialog.get_by_role("group",name="Selection actions")
    bar.get_by_role("button",name="Add to Picks").click()
    expect(dialog.get_by_role("button",name="Picks 3")).to_be_visible()
    bar.get_by_role("button",name="Clear",exact=True).click()
    expect(bar).to_have_count(0)
    buttons.nth(0).focus()
    page.keyboard.press("ArrowRight")
    expect(buttons.nth(1)).to_be_focused()
    expect(buttons.nth(1)).to_have_attribute("aria-pressed","true")
    page.keyboard.press("Shift+ArrowRight")
    expect(buttons.nth(2)).to_be_focused()
    expect(dialog.get_by_text("2 selected",exact=True)).to_be_visible()
    page.keyboard.press("Shift+ArrowLeft")
    expect(dialog.get_by_text("1 selected",exact=True)).to_be_visible()
    page.keyboard.press("Meta+a")
    expect(dialog.get_by_text("6 selected",exact=True)).to_be_visible()
    page.keyboard.press("Escape")
    expect(dialog).to_be_visible()
    expect(bar).to_have_count(0)
    search=dialog.get_by_label("Search folders or chat titles")
    search.fill("clip")
    search.press("Meta+a")
    assert search.evaluate("el => el.selectionEnd - el.selectionStart") == 4
    expect(bar).to_have_count(0)
    search.fill("")
    buttons.nth(1).click()
    dialog.get_by_role("button",name="Videos",exact=True).click()
    expect(bar).to_have_count(0)
    expect(dialog.get_by_role("button",name="Picks 3")).to_be_visible()


def test_today_filters(page: Page) -> None:
    try:
        for width in (1280, 620):
            page.set_viewport_size({"width": width, "height": 780})
            page.goto(URL)
            page.get_by_role("button", name="Today", exact=True).click()
            dialog = page.get_by_role("dialog", name="Today media review")
            project = dialog.get_by_role("button", name="Open 2 b.png")
            expect(project).to_be_visible()
            # The tile shortcuts only describe actions on visible media.
            expect(dialog.locator(".dock .hint")).to_have_count(1)
            search = dialog.get_by_label("Search folders or chat titles")
            search.fill("no-match-clipboard-today-fixture")
            expect(dialog.locator(".grid article")).to_have_count(0)
            expect(dialog.locator(".dock .hint")).to_have_count(0)
            expect(dialog.get_by_label("Media command")).to_be_visible()
            search.fill("")
            expect(project).to_be_visible()
            expect(dialog.locator(".dock .hint")).to_have_count(1)
            assert project.evaluate("(el) => getComputedStyle(el.parentElement).borderTopWidth") == "0px"
            assert project.evaluate("(el) => getComputedStyle(el.parentElement).boxShadow") == "none"
            project.click()
            expect(project).to_have_attribute("aria-current", "true")
            expect(project).to_be_enabled()
            expect(project.get_by_text("Viewing", exact=True)).to_have_count(0)
            assert project.evaluate("(el) => getComputedStyle(el.parentElement).boxShadow") == "none"
            assert project.evaluate("(el) => getComputedStyle(el.parentElement).borderLeftWidth") == "0px"
            expect(project.locator(".poster")).to_have_css("outline-style","solid")
            page.screenshot(path=str(SHOTS / f"today-grid-{width}.png"))
            for label in ("Media command", "Search folders or chat titles"):
                styles = dialog.get_by_label(label).evaluate("""el => {
                    const css = getComputedStyle(el);
                    return [css.borderTopWidth, css.borderRightWidth, css.borderBottomWidth,
                        css.borderLeftWidth, css.borderRadius];
                }""")
                assert styles == ["1px", "1px", "1px", "1px", "3px"], (label, styles)
            scope = dialog.get_by_role("group", name="Media filters")
            codex=scope.get_by_role("button", name="Codex images", exact=True)
            generated=scope.get_by_role("button", name="Codex-generated only", exact=True)
            codex.click()
            expect(codex).to_have_attribute("aria-pressed", "true")
            expect(project).to_be_visible()
            generated.click()
            expect(codex).to_have_attribute("aria-pressed", "false")
            expect(project).to_have_count(0)
            generated.click()
            expect(generated).to_have_attribute("aria-pressed", "false")
            expect(project).to_be_visible()

            date = dialog.get_by_role("button", name=re.compile(r"Review date:"))
            date.click()
            calendar = dialog.get_by_role("dialog", name="Choose review date")
            expect(calendar).to_be_visible()
            expect(calendar.locator("[aria-current=date]")).to_be_focused()
            box = calendar.bounding_box()
            assert box and 0 <= box["x"] and box["x"] + box["width"] <= width
            page.screenshot(path=str(SHOTS / f"today-calendar-{width}.png"))
            page.keyboard.press("ArrowLeft")
            page.keyboard.press("Enter")
            expect(calendar).not_to_be_visible()
            expect(dialog.get_by_text("No media matches.")).to_be_visible()
            expect(dialog.locator(".dock .hint")).to_have_count(0)
            expect(dialog.get_by_label("Media command")).to_be_visible()
            dialog.get_by_role("button", name="Show today").click()
            expect(project).to_be_visible()
            expect(dialog.locator(".dock .hint")).to_have_count(1)
            date.click()
            expect(calendar.locator("[aria-current=date]")).to_be_focused()
            page.keyboard.press("Escape")
            date.click()
            expect(calendar).to_be_visible()
            page.keyboard.press("Escape")
            expect(calendar).not_to_be_visible()
            expect(date).to_be_focused()
            expect(dialog).to_be_visible()

            project.click(button="right")
            menu = dialog.get_by_role("menu")
            expect(menu.get_by_role("menuitem", name="Reveal in Finder")).to_be_visible()
            expect(menu.get_by_role("menuitem", name="Copy Path")).to_be_visible()
            expect(menu.get_by_role("menuitem", name="Open with Default App")).to_be_visible()
            page.keyboard.press("Escape")
            expect(menu).not_to_be_visible()
            expect(project).to_be_focused()
            project.press("Shift+F10")
            menu.get_by_role("menuitem", name="Keep in Collection").click()
            expect(dialog.get_by_role("button", name="Keep 2")).to_have_attribute("aria-pressed", "true")
            dialog.get_by_role("button", name="Picks 1").click()
            inside = dialog.get_by_role("region", name="Picks and sharing")
            expect(inside).to_be_visible()
            expect(dialog.get_by_role("region", name="File preview")).to_have_count(0)
            inside.get_by_text("New collection", exact=True).click()
            field = inside.get_by_label("Collection name")
            expect(field).to_be_visible()
            assert field.evaluate("el => getComputedStyle(el).borderRadius") == "3px"
            inside.get_by_role("button", name="Remove pick 1").click()
            close = dialog.get_by_role("button", name="Close Today")
            expect(close.locator("svg[aria-hidden=true]")).to_be_visible()
            assert close.inner_text().strip() == ""
            close.focus()
            close.press("Enter")
            expect(dialog).not_to_be_visible()
            expect(page.get_by_role("button", name="Today", exact=True)).to_be_focused()
    finally:
        page.set_viewport_size({"width": 1280, "height": 780})

def test_today_cloud_recovery(page: Page) -> None:
    page.goto(URL+"?todayCloud=1")
    page.get_by_role("button",name="Today", exact=True).click()
    dialog=page.get_by_role("dialog",name="Today media review")
    visible=dialog.get_by_role("button",name="Open 2 b.png")
    expect(visible.get_by_title("Original in iCloud")).to_be_visible()
    visible.click()
    pane=dialog.get_by_role("region",name="File preview")
    expect(pane).to_contain_text("Download this file to preview it on this Mac.")
    expect(pane.get_by_role("button",name="Reveal in Finder")).to_be_visible()
    expect(pane.get_by_text("/mock/b.png",exact=True)).not_to_be_visible()
    assert page.evaluate("window.__CULL_CLOUD_REQUESTS__ || 0") == 0
    page.screenshot(path=str(SHOTS/"today-cloud-recovery.png"))
    pane.get_by_role("button",name="Download",exact=True).click()
    expect(pane).to_contain_text("Waiting for iCloud")
    expect(pane.get_by_role("img",name="b.png")).to_be_visible()
    expect(visible.locator(".poster img")).to_be_visible()
    expect(visible.get_by_title("Original in iCloud")).not_to_be_visible()
    expect(visible).to_have_attribute("aria-current","true")
    assert page.evaluate("window.__CULL_CLOUD_REQUESTS__") == 1
    page.goto(URL+"?todayCloud=1&changedFile=1")
    page.get_by_role("button",name="Today", exact=True).click()
    visible.click()
    pane.get_by_role("button",name="Download",exact=True).click()
    expect(pane.get_by_role("button",name="Download",exact=True)).to_have_count(0)
    pane.get_by_role("button",name="Refresh file",exact=True).click()
    expect(pane.get_by_role("button",name="Download",exact=True)).to_be_visible()
    page.goto(URL+"?todayCloud=1&lowDisk=1")
    page.get_by_role("button",name="Today", exact=True).click()
    dialog.get_by_role("button",name="Open 2 b.png").click()
    pane.get_by_role("button",name="Download",exact=True).click()
    expect(pane).to_contain_text("Not enough free space")
    expect(pane.get_by_role("button",name="Reveal in Finder")).to_be_visible()
    page.keyboard.press("Escape")


def test_today_picks_previews_share_feedback(page: Page) -> None:
    page.goto(URL+"?shareFailure=1")
    page.evaluate("localStorage.removeItem('cull.today.v1')")
    page.get_by_role("button",name="Today", exact=True).click()
    dialog=page.get_by_role("dialog",name="Today media review")
    dialog.locator(".grid .card").nth(1).hover()
    dialog.get_by_role("button",name="Keep 2",exact=True).click()
    # The browser harness clears storage on page reload. Reopen Today instead.
    dialog.get_by_role("button",name="Close Today",exact=True).click()
    page.evaluate("""() => {
        const state=JSON.parse(localStorage.getItem('cull.today.v1'));
        state.sets.Picks=['old-version'];
        state.pickPaths={'old-version':state.pickPaths.b};
        state.notes={'old-version':[{text:'original note',at:1}]};
        localStorage.setItem('cull.today.v1',JSON.stringify(state));
    }""")
    page.get_by_role("button",name="Today", exact=True).click()
    expect(dialog.get_by_role("button",name="Keep 2",exact=True)).to_have_attribute("aria-pressed","true")
    saved=page.evaluate("JSON.parse(localStorage.getItem('cull.today.v1'))")
    assert saved['sets']['Picks']==['b'] and saved['notes']['b'][0]['text']=='original note'
    dialog.get_by_role("group",name="Media filters").get_by_role("button",name="Codex-generated only").click()
    expect(dialog.get_by_role("button",name="Open 2 b.png")).to_have_count(0)
    dialog.get_by_role("button",name="Picks 1").click()
    picks=dialog.get_by_role("region",name="Picks and sharing")
    expect(picks.locator(".pick-poster img")).to_be_visible()
    picks.get_by_role("button",name="1. b.png",exact=True).click()
    expect(dialog.get_by_role("region",name="File preview").get_by_role("heading",name="b.png")).to_be_visible()
    dialog.get_by_role("button",name="Picks 1").click()
    picks.get_by_role("button",name="Prepare share").click()
    expect(picks.get_by_role("status")).to_contain_text("Creating review copies")
    expect(picks.get_by_role("alert")).to_contain_text("File is in the cloud.")
    expect(picks.get_by_role("button",name="Open share sheet",exact=False)).to_have_count(0)



    page.goto(URL+"?todayCloud=1")
    page.evaluate("localStorage.removeItem('cull.today.v1')")
    page.get_by_role("button",name="Today", exact=True).click()
    for n in (1,2):
        dialog.locator(".grid .card").nth(n-1).hover()
        dialog.get_by_role("button", name=f"Keep {n}",exact=True).click()
    dialog.get_by_role("button",name="Picks 2").click()
    assert page.evaluate("window.__CULL_CLOUD_REQUESTS__ || 0") == 0
    picks.get_by_role("button",name="Prepare share").click()
    expect(picks.get_by_role("status")).to_contain_text("Downloading b.png")
    share = picks.get_by_role("button", name="Open share sheet · 2")
    expect(share).to_be_in_viewport()
    assert page.evaluate("window.__CULL_CLOUD_REQUESTS__") == 1
    assert picks.locator(".pick-row").first.bounding_box()["height"] < 65
    expect(picks.get_by_text("Preview copies")).to_be_visible()
    page.keyboard.press("Escape")


def test_today_unavailable_picks(page: Page) -> None:
    try:
        for width in (1280, 620):
            page.set_viewport_size({"width":width,"height":800})
            wait_for_app(page, URL+"?todayCloudView=1")
            page.evaluate("""localStorage.setItem('cull.today.v1', JSON.stringify({
                name:'Picks', sets:{Picks:['missing-a','missing-b','missing-c'], Other:['missing-a']},
                history:[], notes:{}, locale:'en-US', marked:[],
                pickPaths:{'missing-a':'/mock/Original portrait.jpg','missing-b':'/mock/Original park.jpg'}
            }))""")
            page.get_by_role("button", name="Today", exact=True).click()
            dialog=page.get_by_role("dialog", name="Today media review")
            dialog.get_by_role("button", name="Picks 3", exact=True).click()
            panel=dialog.get_by_role("region", name="Picks and sharing")
            missing=panel.get_by_role("region", name="Unavailable picks")
            expect(missing.get_by_role("heading", name="Unavailable 3")).to_be_visible(timeout=8000)
            expect(panel.get_by_text("0 found · 3 unavailable", exact=True)).to_be_visible()
            expect(missing.get_by_text("1. Original portrait.jpg", exact=True)).to_be_visible()
            expect(missing.get_by_text("2. Original park.jpg", exact=True)).to_be_visible()
            expect(missing.get_by_text("3. Filename not recorded", exact=True)).to_be_visible()
            expect(panel.locator(".pick-open")).to_have_count(0)
            expect(panel.get_by_role("button",name=re.compile("Prepare share"))).to_have_count(0)
            assert missing.evaluate("el=>el.scrollWidth<=el.clientWidth")
            panel.screenshot(path=str(SHOTS/f"today-unavailable-picks-{width}.png"))
            original=page.evaluate("JSON.parse(localStorage.getItem('cull.today.v1'))")
            assert original['sets']['Picks']==['missing-a','missing-b','missing-c']
            missing.get_by_role("button",name="Remove unavailable",exact=True).click()
            expect(panel.get_by_text("Removed 3 from this collection.",exact=True)).to_be_visible()
            undo=panel.get_by_role("button",name="Undo",exact=True)
            expect(undo).to_be_focused()
            current=page.evaluate("JSON.parse(localStorage.getItem('cull.today.v1'))")
            assert current['sets']['Picks']==[] and current['sets']['Other']==['missing-a']
            undo.click()
            expect(missing.get_by_text("1. Original portrait.jpg",exact=True)).to_be_visible()
            current=page.evaluate("JSON.parse(localStorage.getItem('cull.today.v1'))")
            assert current['sets']['Picks']==original['sets']['Picks']
            assert current['pickPaths']['missing-b']==original['pickPaths']['missing-b']
            expect(missing.get_by_role("button",name="Remove unavailable")).to_be_focused()
            # Mixed source: cloud-known or present files remain normal picks. The
            # first available row cannot move above an invisible missing row.
            panel.get_by_role("button",name="Remove pick 3",exact=True).click()
            dialog.get_by_role("button",name="Picks 2",exact=True).click()
            for n in (1,2):
                dialog.locator(".grid .card").nth(n-1).hover()
                dialog.get_by_role("button",name=f"Keep {n}",exact=True).click()
            dialog.get_by_role("button",name="Picks 4",exact=True).click()
            expect(panel.get_by_text("2 found · 2 unavailable",exact=True)).to_be_visible()
            expect(panel.get_by_role("button",name="3. a.png",exact=True)).to_be_visible()
            expect(panel.get_by_role("button",name="4. b.png · In iCloud",exact=True).locator("svg.pick-cloud")).to_be_visible()
            expect(panel.get_by_role("button",name="Move pick 3 up",exact=True)).to_be_disabled()
            expect(panel.get_by_role("button",name="Move pick 4 up",exact=True)).to_be_enabled()
            expect(panel.get_by_role("button",name="Download and prepare share",exact=True)).to_be_disabled()
            panel.get_by_role("button",name="Move pick 4 up",exact=True).click()
            current=page.evaluate("JSON.parse(localStorage.getItem('cull.today.v1'))")
            assert current['sets']['Picks']==['missing-a','missing-b','b','a']
            panel.screenshot(path=str(SHOTS/f"today-mixed-picks-{width}.png"))
            missing.get_by_role("button",name="Remove unavailable",exact=True).click()
            expect(panel.get_by_role("button",name="1. b.png · In iCloud",exact=True)).to_be_visible()
            expect(panel.get_by_role("button",name="Download and prepare share",exact=True)).to_be_enabled()
            page.keyboard.press("Meta+z")
            expect(panel.get_by_role("button",name="3. b.png · In iCloud",exact=True)).to_be_visible()
            assert page.evaluate("window.__CULL_CLOUD_REQUESTS__ || 0")==0
            assert page.evaluate("window.__CULL_FINDER_FILES__ || []")==[]
            assert page.evaluate("window.__CULL_VIEW_REQUESTS__ || []")==[]
            page.keyboard.press("Escape")
    finally:
        page.set_viewport_size({"width":1280,"height":800})


def test_today_card_detail_cycle(page: Page) -> None:
    page.goto(URL+"?todayCloud=1")
    page.get_by_role("button", name="Today", exact=True).click()
    dialog = page.get_by_role("dialog", name="Today media review")
    card = dialog.get_by_role("button", name="Open 2 b.png")
    expect(card.get_by_title("Original in iCloud")).to_be_visible()
    expect(card.locator(".filename")).to_have_text("b.png")
    expect(card.locator("time")).to_be_visible()
    expect(card.locator(".number")).to_have_text("2")
    assert card.evaluate("""card => {
        const [file,time] = card.querySelectorAll('.filename,time')
        return file.getBoundingClientRect().right <= time.getBoundingClientRect().left &&
            Math.abs(file.getBoundingClientRect().top-time.getBoundingClientRect().top)<2
    }""")
    first = dialog.locator(".grid .card").first
    expect(first.locator("img")).to_be_visible()
    poster = first.locator("img")
    def load_image(height):
        poster.evaluate("""(img, height) => {
            const canvas = document.createElement('canvas')
            canvas.width = 100
            canvas.height = height
            img.src = canvas.toDataURL()
            return img.decode()
        }""", height)
    load_image(600)
    expect(poster).to_have_css("object-fit", "cover")
    expect(poster).to_have_css("object-position", "50% 0%")
    keep = dialog.get_by_role("button",name="Keep 2",exact=True)
    flag = dialog.get_by_role("button",name="Mark for deletion 2",exact=True)
    dialog.get_by_label("Media command").hover()
    expect(keep).to_have_css("opacity","0")
    card.hover()
    expect(keep).to_have_css("opacity","1")
    keep.click()
    dialog.get_by_label("Media command").hover()
    card.focus()
    expect(keep).to_have_css("opacity","1")
    expect(flag).to_have_css("opacity","0")
    before = card.bounding_box()
    card.press("Shift+Period")
    expect(card.locator(".file-line")).to_have_count(0)
    expect(card.get_by_title("Original in iCloud")).to_be_visible()
    expect(poster).to_have_css("object-position", "50% 0%")
    assert not card.inner_text().strip() and not first.inner_text().strip()
    assert card.bounding_box()["x"] == before["x"]
    card.press("x")
    expect(flag).to_have_css("opacity","1")
    dialog.get_by_label("Media command").press("Shift+Period")
    expect(card.locator(".file-line")).to_have_count(0)
    card.press("Shift+Period")
    expect(card.locator(".filename")).to_have_text("b.png")
    expect(poster).to_have_css("object-position", "50% 0%")
    load_image(180)
    expect(poster).to_have_css("object-fit", "contain")
    expect(card.locator(".filename")).to_have_css("white-space","normal")
    expect(card.locator(".file-info")).to_contain_text("Codex project")
    expect(card.locator(".file-info")).to_contain_text("2 KiB")
    expect(card.locator("time")).to_have_text(re.compile(r".*\d{4} · \d{2}:\d{2}"))
    card.press("Shift+Period")
    expect(card.locator("time")).to_have_text(re.compile(r"^\d{2}:\d{2}$"))
    expect(card.locator(".file-info")).to_have_count(0)
    expect(keep).to_have_attribute("aria-pressed","true")
    expect(flag).to_have_attribute("aria-pressed","true")
    card.press("Shift+Period")
    dialog.get_by_role("button",name="Close Today").click()
    page.get_by_role("button",name="Today", exact=True).click()
    expect(card.locator(".file-line")).to_be_visible()


def test_today_voice_date(page: Page) -> None:
    wait_for_app(page, URL+"?todayDateRange=1&todayVoiceDate=1")
    page.get_by_role("button", name="Today", exact=True).click()
    dialog = page.get_by_role("dialog", name="Today media review")
    field = dialog.get_by_label("Media command")
    tile = dialog.locator(".card").first
    expect(tile).to_have_attribute("data-item-id", "a")
    tile.focus()
    page.keyboard.down("Alt")
    page.keyboard.down("Space")
    try:
        expect(field).to_have_value("Yesterday")
        expect(tile).to_be_focused()
        expect(tile).to_have_attribute("data-item-id", "a")
    finally:
        page.keyboard.up("Space")
        page.keyboard.up("Alt")
    expect(tile).to_have_attribute("data-item-id", "b")
    expect(dialog.locator(".card")).to_have_count(1)
    expect(field).to_have_value("")
    expect(dialog.get_by_role("button", name="Speak", exact=True)).to_be_enabled()
    field.fill("Today")
    field.press("Enter")
    expect(tile).to_have_attribute("data-item-id", "a")
    field.fill("Yesterday")
    field.press("Enter")
    expect(tile).to_have_attribute("data-item-id", "b")


def test_today_microphone(page: Page) -> None:
    page.goto(URL)
    page.get_by_role("button", name="Today", exact=True).click()
    dialog = page.get_by_role("dialog", name="Today media review")
    language = dialog.get_by_role("button", name=re.compile("^Speech language"))
    speak = dialog.get_by_role("button", name="Speak", exact=True)
    expect(speak.locator("svg")).to_be_visible()
    expect(speak).to_have_text("")
    expect(speak).to_have_attribute("title", re.compile("⌥ Space"))
    expect(language).to_have_count(0)
    def check_row():
        rects = dialog.locator(".media-search, .command, .mic").evaluate_all(
            "els => els.map(el => el.getBoundingClientRect().toJSON())")
        assert len(rects) == 3
        assert max(r["y"]+r["height"]/2 for r in rects)-min(r["y"]+r["height"]/2 for r in rects) < 2, rects
        assert rects[0]["right"] <= rects[1]["left"] and rects[1]["left"] < rects[2]["left"] < rects[2]["right"] < rects[1]["right"]
        assert dialog.evaluate("d => d.scrollWidth <= d.clientWidth")
    try:
        for width in (1200, 960, 620):
            page.set_viewport_size({"width":width,"height":800})
            check_row()
        page.set_viewport_size({"width":1200,"height":800})
        # Start dictation after the numbered targets have loaded.
        expect(dialog.get_by_role("button", name="Open 1 a.png")).to_be_visible()
        page.screenshot(path=str(SHOTS / "today-mic-idle.png"))
        speak.click()
        expect(language).to_have_text("EN")
        check_row()
        for code, locale in [("RU","ru-RU"),("EN","en-US"),("RU","ru-RU")]:
            language.click()
            expect(language).to_have_text(code)
            page.wait_for_function("lang => window.__CULL_TODAY_LOCALE__ === lang", arg=locale)
            page.wait_for_timeout(40)  # let the cancelled session deliver its stale final
            expect(dialog.get_by_role("button",name="Picks 0")).to_be_visible()
            expect(language).to_be_enabled()
        page.screenshot(path=str(SHOTS / "today-mic-live.png"))
        dialog.get_by_role("button",name="Stop listening").click()
        expect(language).to_have_count(0)
        expect(dialog.get_by_role("button",name="Picks 1")).to_be_visible()
        expect(speak).to_be_enabled()
    finally:
        page.set_viewport_size({"width":1440,"height":960})


def test_today_marks(page: Page) -> None:
    page.goto(URL+"?todayPlaylist=1")
    page.evaluate("Element.prototype.requestFullscreen = undefined")
    launch=page.get_by_role("button", name="Today", exact=True)
    launch.click()
    dialog=page.get_by_role("dialog", name="Today media review")
    image=dialog.get_by_role("button", name="Open 1 a.png")
    image.click()
    dialog.locator(".card").nth(1).click(modifiers=["Meta"])
    dialog.get_by_role("button",name="Mark for deletion",exact=True).click()
    queue=dialog.get_by_role("button",name="For deletion 2",exact=True)
    expect(queue).to_be_visible()
    assert page.evaluate("JSON.parse(localStorage.getItem('cull.today.v1')).marked") == ['a','red']
    expect(dialog.get_by_role("button", name="Mark for deletion 1", exact=True)).to_have_attribute("aria-pressed","true")
    expect(dialog.get_by_role("button",name="Picks 0")).to_be_visible()
    image.press("x")
    expect(queue).to_have_count(0)
    page.keyboard.press("Meta+z")
    expect(queue).to_be_visible()
    dialog.get_by_role("button",name="Close Today").click()
    launch.click()
    queue.click()
    panel=dialog.locator(".picks-panel")
    expect(panel.locator(".pick-row")).to_have_count(2)
    expect(panel.get_by_text("Prepare share")).to_have_count(0)
    panel.get_by_text("Copy marked files for Finder").click()
    page.wait_for_function("window.__CULL_FINDER_FILES__?.join(',') === 'a,red'")
    panel.locator(".pick-open").first.click()
    dialog.get_by_role("button",name="View full screen").click()
    stage=dialog.locator(".media-stage.expanded")
    expect(stage).to_contain_text("1 / 2")
    page.keyboard.press("Space")
    page.keyboard.press("x")
    expect(stage.locator(".mark")).to_have_attribute("aria-pressed","false")
    page.keyboard.press("ArrowRight")
    expect(stage).to_contain_text("2 / 2")
    expect(stage).to_contain_text("red.mp4")
    page.keyboard.press("x")
    expect(stage.locator(".mark")).to_have_attribute("aria-pressed","false")
    page.keyboard.press("Meta+z")
    expect(stage.locator(".mark")).to_have_attribute("aria-pressed","true")
    page.keyboard.press("Meta+z")
    page.keyboard.press("Meta+z")
    page.keyboard.press("Escape")
    expect(dialog.get_by_role("button",name="Picks 0")).to_be_visible()
    dialog.get_by_text("Back to deletion list").click()
    panel.get_by_text("Clear marks").click()
    expect(panel.locator(".pick-row")).to_have_count(0)
    page.keyboard.press("Meta+z")
    expect(panel.locator(".pick-row")).to_have_count(2)
    dialog.get_by_role("button",name="Close Today").click()


def test_today_fullscreen_navigation(page: Page) -> None:
    fixtures = Path(__file__).with_name("fixtures")
    def clip(route):
        variant = route.request.url.rsplit("/", 1)[1]
        route.fulfill(path=str(fixtures / ("playlist-" + variant)), content_type="video/mp4")
    page.route("**/__playlist/*.mp4", clip)
    try:
        page.goto(URL+"?todayPlaylist=1")
        page.evaluate("localStorage.removeItem('cull.today.v1')")
        page.get_by_role("button", name="Today", exact=True).click()
        dialog = page.get_by_role("dialog", name="Today media review")
        # Exercise the desktop fallback when the native Fullscreen API is unavailable.
        page.evaluate("Element.prototype.requestFullscreen = undefined")
        def assert_fills_window(media):
            assert media.evaluate("""el => {
                const stage = el.closest(".media-stage");
                const outer = stage.getBoundingClientRect();
                const bar = stage.querySelector(".stage-caption").getBoundingClientRect();
                const r = el.getBoundingClientRect();
                return Math.abs(outer.left)<1 && Math.abs(outer.top)<1 &&
                    Math.abs(outer.width-innerWidth)<1 && Math.abs(outer.height-innerHeight)<1 &&
                    Math.abs(r.left)<1 && Math.abs(r.width-innerWidth)<1 &&
                    Math.abs(r.top-bar.bottom)<1 && Math.abs(r.bottom-innerHeight)<1;
            }"""), "Stage should fill the window and media should fill the area below the controls"

        dialog.get_by_role("button", name="Open 1 a.png").press("Space")
        stage = dialog.locator(".media-stage.expanded")
        expect(stage.locator("img")).to_be_visible()
        assert_fills_window(stage.locator("img"))
        page.evaluate("Object.defineProperty(navigator,'clipboard',{value:{writeText:async()=>{}}})")
        regen = stage.get_by_role("button", name="Regenerate in Codex")
        expect(regen).to_have_attribute("aria-keyshortcuts","r")
        page.keyboard.press("r")
        page.wait_for_function("window.__CULL_CHAT_OPEN__?.id === 'a'")
        handoff=page.evaluate("window.__CULL_CHAT_OPEN__")
        assert handoff['relatedId'] is None and '/mock/a.png' in handoff['draft']
        keep = stage.get_by_role("button", name="Keep in Picks")
        expect(keep).to_have_attribute("aria-pressed", "false")
        page.keyboard.down("Space")
        page.keyboard.down("Space")
        page.keyboard.up("Space")
        expect(keep).to_have_attribute("aria-pressed", "true")
        page.keyboard.press("Space")
        expect(keep).to_have_attribute("aria-pressed", "false")
        page.keyboard.press("Meta+z")
        expect(keep).to_have_attribute("aria-pressed", "true")
        keep.click()
        expect(keep).to_have_attribute("aria-pressed", "false")
        page.keyboard.press("ArrowLeft")
        expect(stage).to_contain_text("1 / 3")
        page.keyboard.press("ArrowRight")
        video = stage.get_by_label("Review clip")
        expect(video).to_have_attribute("src", "/__playlist/red.mp4")
        assert_fills_window(video)
        video.evaluate("v => v.play()")
        regen.click()
        page.wait_for_function("window.__CULL_CHAT_OPEN__?.id === 'red'")
        handoff=page.evaluate("window.__CULL_CHAT_OPEN__")
        assert handoff['relatedId']=='red-chat' and '/mock/red.mp4' in handoff['draft']
        assert video.evaluate("v=>v.paused")
        video.focus()
        page.keyboard.press("Space")
        expect(keep).to_have_attribute("aria-pressed", "true")
        page.keyboard.press("Space")
        expect(keep).to_have_attribute("aria-pressed", "false")
        page.keyboard.press("ArrowRight")
        expect(video).to_have_attribute("src", "/__playlist/blue.mp4")
        page.keyboard.press("ArrowRight")
        expect(regen).to_have_count(0)
        page.keyboard.press("r")
        expect(stage).to_contain_text("No linked Codex chat")
        assert page.evaluate("window.__CULL_CHAT_OPEN__.id")=="red"
        expect(stage).to_contain_text("3 / 3")
        page.keyboard.press("h")
        page.keyboard.press("ArrowLeft")
        expect(stage.locator("img")).to_be_visible()
        page.keyboard.press("Escape")
        expect(dialog.get_by_role("button", name="Open 1 a.png")).to_be_focused()
        dialog.get_by_role("button", name="Videos", exact=True).click()
        dialog.get_by_role("button", name="Open 1 red.mp4").click()
        dialog.get_by_role("button", name="View full screen").click()
        page.keyboard.press("ArrowLeft")
        expect(stage).to_contain_text("1 / 2")
        page.keyboard.press("l")
        expect(video).to_have_attribute("src", "/__playlist/blue.mp4")
        page.keyboard.press("Escape")
        expect(dialog.get_by_role("button", name="Open 2 blue.mp4")).to_be_focused()
        dialog.get_by_role("button", name="Videos", exact=True).click()
        for n in (3,1):
            dialog.locator(".grid .card").nth(n-1).hover()
            dialog.get_by_role("button", name=f"Keep {n}", exact=True).click()
        dialog.get_by_role("button", name="Picks 2").click()
        dialog.get_by_text("1. blue.mp4",exact=True).click()
        dialog.get_by_role("button", name="View full screen").click()
        page.keyboard.press("Space")
        expect(keep).to_have_attribute("aria-pressed", "false")
        expect(stage.locator(".stage-position")).to_have_text("1 / 2")
        expect(stage.locator(".stage-name")).to_have_text("blue.mp4")
        page.keyboard.press("ArrowRight")
        expect(keep).to_have_attribute("aria-pressed", "true")
        expect(stage.locator(".stage-position")).to_have_text("2 / 2")
        expect(stage.locator(".stage-name")).to_have_text("a.png")
        expect(stage.locator("img")).to_be_visible()
        page.keyboard.press("Escape")
        expect(dialog.get_by_role("button", name="Picks 1")).to_be_visible()
        assert page.evaluate("JSON.parse(localStorage.getItem('cull.today.v1')).sets.Picks") == ["a"]
        page.goto(URL+"?todayPlaylist=1&todayCloud=1")
        page.get_by_role("button", name="Today", exact=True).click()
        dialog.get_by_role("button", name="Open 1 a.png").press("Space")
        expect(stage.locator("img")).to_be_visible()
        page.keyboard.press("ArrowRight")
        expect(stage).to_contain_text("In iCloud")
        page.keyboard.press("Space")
        expect(keep).to_have_attribute("aria-pressed", "true")
        page.keyboard.press("ArrowRight")
        expect(video).to_have_attribute("src", "/__playlist/blue.mp4")
        assert page.evaluate("window.__CULL_CLOUD_REQUESTS__ || 0") == 0
        page.keyboard.press("Escape")
    finally:
        page.unroute("**/__playlist/*.mp4", clip)


def test_today_play_all_picks(page: Page) -> None:
    fixtures = Path(__file__).with_name("fixtures")
    requested = []
    def clip(route):
        variant = route.request.url.rsplit("/", 1)[1]
        requested.append(variant)
        route.fulfill(path=str(fixtures / ("playlist-" + variant)), content_type="video/mp4")
    page.route("**/__playlist/*.mp4", clip)
    try:
        page.goto(URL+"?todayPlaylist=1&todayCloud=1")
        page.get_by_role("button", name="Today", exact=True).click()
        dialog = page.get_by_role("dialog", name="Today media review")
        card = dialog.get_by_role("button", name="Open 2 red.mp4")
        expect(card.get_by_title("Original in iCloud")).to_be_visible()
        expect(card.locator(".duration")).to_have_count(0)
        card.click()
        dialog.get_by_role("button", name="Download", exact=True).click()
        expect(dialog.get_by_label("Review clip")).to_be_visible(timeout=10000)
        expect(card.locator(".poster img")).to_be_visible()
        expect(card.get_by_text("0:01", exact=True)).to_be_visible()
        expect(card.get_by_title("Original in iCloud")).not_to_be_visible()
        assert page.evaluate("window.__CULL_CLOUD_REQUESTS__") == 1
        requested.clear()
        page.goto(URL+"?todayPlaylist=1")
        page.evaluate("localStorage.removeItem('cull.today.v1')")
        page.get_by_role("button", name="Today", exact=True).click()
        dialog = page.get_by_role("dialog", name="Today media review")
        # Keep blue, a still, then red: queue is in Picks order, not grid order.
        for n in (3, 1, 2):
            dialog.locator(".grid .card").nth(n-1).hover()
            dialog.get_by_role("button",name=f"Keep {n}",exact=True).click()
        dialog.get_by_role("button",name="Picks 3").click()
        dialog.get_by_role("button",name=re.compile("Play all videos.*2")).click()
        sequence = dialog.get_by_role("region",name="Selected videos")
        expect(sequence.get_by_text("Clip 1 of 2 · blue.mp4",exact=True)).to_be_visible()
        player = sequence.get_by_label("Selected video player")
        expect(player).to_have_attribute("src","/__playlist/blue.mp4")
        assert player.evaluate("v => !v.muted")
        # Real clip ends with no second click. No still is requested as video.
        expect(sequence.get_by_text("Clip 2 of 2 · red.mp4",exact=True)).to_be_visible(timeout=7000)
        expect(player).to_have_attribute("src","/__playlist/red.mp4")
        expect(sequence.get_by_text("End of selected videos.",exact=True)).to_be_visible(timeout=7000)
        assert requested == ["blue.mp4","red.mp4"], requested
        sequence.get_by_role("button",name="Back to Picks",exact=False).click()
        expect(dialog.get_by_role("region",name="Picks and sharing")).to_be_visible()
        expect(dialog.get_by_role("button",name="Picks 3")).to_be_visible()
    finally:
        page.unroute("**/__playlist/*.mp4", clip)


def test_review_shell(page: Page) -> None:
    wait_for_app(page, URL)
    expect(page.get_by_text("Minimum image size", exact=True)).not_to_be_visible()
    page.get_by_text("Filters", exact=True).click()
    expect(page.get_by_text("Minimum image size", exact=True)).to_be_visible()
    expect(page.get_by_role("button", name="Start capture")).to_have_count(0)
    page.get_by_role("button", name="Clipboard: Off", exact=True).click()
    clipboard = page.get_by_role("dialog", name="Clipboard capture")
    expect(clipboard.get_by_role("button", name="Start capture")).to_be_visible()
    clipboard.get_by_text("Settings", exact=True).click()
    expect(clipboard.get_by_text("Also save the current clipboard image")).to_be_visible()
    expect(clipboard.get_by_text("Source app and URL may be saved when available.")).to_be_visible()
    page.keyboard.press("Escape")
    page.get_by_role("button", name="More", exact=False).first.click()
    page.get_by_role("button", name="Lineage", exact=False).click()
    wait_mode(page, "lineage")
    dispatch_key(page, "7", meta=True)
    expect(page.get_by_text("Select images in Grid first.")).to_be_visible()
    expect(page.get_by_role("button",name="Preview destinations")).to_be_disabled()
    page.get_by_role("button",name="Create proof PDF / slides").click()
    expect(page.get_by_text("Select images in Grid to create a proof.")).to_be_visible()
    expect(page.get_by_role("button",name="Create proof PDF")).to_be_disabled()
    press(page, "Meta+1")
    press(page, "Home")
    press(page, "Space")
    dispatch_key(page, "7", meta=True)
    expect(page.get_by_text("1 image · Selected images", exact=True)).to_be_visible()
    for failure in (False, True):
        wait_for_app(page, URL + ("?privacyError=1" if failure else ""))
        press(page, "Meta+Shift+P")
        set_input_value(page, ".palette-input", "open settings")
        page.locator(".palette-input").press("Enter")
        page.get_by_role("tab", name="Privacy", exact=True).click()
        if failure:
            expect(page.get_by_role("button", name="Retry")).to_be_visible()
        else:
            expect(page.get_by_text("Data Flow Status", exact=True)).to_be_visible()
            page.get_by_role("tab", name="Plugins", exact=True).click()
            expect(page.get_by_role("tabpanel")).to_be_visible()
    wait_for_app(page, URL)



def test_today_cloud_download_refreshes_sidebar_grid_and_fullscreen(page: Page) -> None:
    for mode in ("sidebar", "full-screen button", "full-screen shortcut"):
        wait_for_app(page, f"{URL}?todayCloudView=1")
        page.get_by_role("button", name="Today", exact=True).click()
        dialog = page.get_by_role("dialog", name="Today media review")
        card = dialog.locator('button.card[data-item-id="b"]')
        card.wait_for()
        if mode == "sidebar":
            card.click()
            dialog.get_by_role("button", name="Download", exact=True).click()
        else:
            card.press("f")
            stage = dialog.locator(".media-stage.expanded")
            button = stage.get_by_role("button", name="Download from iCloud", exact=False)
            expect(button).to_be_visible()
            if mode == "full-screen button":
                button.click()
            else:
                page.keyboard.press("d")
            expect(stage.locator("img.full-image")).to_be_visible(timeout=8000)
            stage.get_by_role("button", name="Exit full screen", exact=True).click()
        expect(dialog.locator(".media-stage button.image-preview img")).to_be_visible(timeout=8000)
        expect(card.locator(".poster img")).to_be_visible(timeout=8000)
        assert page.evaluate("window.__CULL_VIEW_REQUESTS__") == ["b"]


def test_today_cloud_bulk_tracks_onscreen_cards(page: Page) -> None:
    try:
        page.set_viewport_size({"width": 960, "height": 650})
        wait_for_app(page, f"{URL}?todayCloudView=viewport")
        page.get_by_role("button", name="Today", exact=True).click()
        dialog = page.get_by_role("dialog", name="Today media review")
        near = dialog.locator('[data-item-id="near"]')
        far = dialog.locator('[data-item-id="far"]')
        download = dialog.get_by_role("button", name=re.compile(r"Download .*offline media"))
        expect(far).to_be_attached()
        expect(near).not_to_be_in_viewport()
        expect(download).not_to_be_visible()
        near.scroll_into_view_if_needed()
        expect(download).to_have_text("Download visible offline media (1)")
        expect(download).to_be_enabled()
        download.click()
        expect(dialog.get_by_text("1 of 1 ready.", exact=True)).to_be_visible(timeout=12000)
        expect(download).not_to_be_visible()
        assert page.evaluate("window.__CULL_VIEW_REQUESTS__") == ["near"]
        far.scroll_into_view_if_needed()
        expect(download).to_have_text("Download visible offline media (1)")
        expect(download).to_be_enabled()
    finally:
        page.set_viewport_size({"width": 1440, "height": 960})


def test_today_cloud_bulk_uses_original_filtered_scope(page: Page) -> None:
    wait_for_app(page, f"{URL}?todayCloudView=1")
    page.get_by_role("button", name="Today", exact=True).click()
    dialog = page.get_by_role("dialog", name="Today media review")
    dialog.get_by_role("button", name="Codex images", exact=True).click()
    dialog.get_by_role("button", name="Download visible offline media (2)", exact=True).click()
    page.wait_for_function("window.__CULL_VIEW_REQUESTS__?.length === 1")
    dialog.get_by_role("button", name="Videos", exact=True).click()
    expect(dialog.get_by_text("2 of 2 ready.", exact=True)).to_be_visible(timeout=12000)
    assert sorted(page.evaluate("window.__CULL_VIEW_REQUESTS__")) == ["b", "f"]
    expect(dialog.get_by_role("button", name="Download visible offline media (1)", exact=True)).to_be_visible()



def test_today_cloud_completion_does_not_replace_another_open_file(page: Page) -> None:
    wait_for_app(page, f"{URL}?todayCloudView=1")
    page.get_by_role("button", name="Today", exact=True).click()
    dialog=page.get_by_role("dialog",name="Today media review")
    dialog.locator('button.card[data-item-id="b"]').press("f")
    stage=dialog.locator(".media-stage.expanded")
    expect(stage.get_by_role("button", name="Download from iCloud", exact=False)).to_be_visible()
    page.keyboard.press("d")
    page.keyboard.press("d")
    page.keyboard.press("ArrowLeft")
    expect(stage.get_by_role("img",name="a.png")).to_be_visible()
    page.wait_for_function("window.__CULL_VIEW_READY__?.includes('b')")
    expect(stage.get_by_role("img",name="a.png")).to_be_visible()
    assert page.evaluate("window.__CULL_VIEW_REQUESTS__") == ["b"]
    page.keyboard.press("ArrowRight")
    expect(stage.get_by_role("img",name="b.png")).to_be_visible()
    stage.get_by_role("button",name="Exit full screen",exact=True).click()
    expect(dialog.locator('button.card[data-item-id="b"] .poster img')).to_be_visible()


def test_today_cloud_file_details_and_fullscreen_alignment(page: Page) -> None:
    wait_for_app(page, f"{URL}?todayCloudView=1")
    page.context.grant_permissions(["clipboard-read", "clipboard-write"], origin=URL)
    page.get_by_role("button", name="Today", exact=True).click()
    dialog=page.get_by_role("dialog",name="Today media review")
    card=dialog.locator('button.card[data-item-id="a"]')
    card.click()
    details=dialog.get_by_role("region",name="File preview").locator("details").filter(has_text="File details")
    details.get_by_text("File details",exact=True).click()
    expect(details.get_by_text("2 KiB",exact=True)).to_be_visible()
    expect(details.get_by_text("PNG",exact=True)).to_be_visible()
    details.get_by_role("button",name="Copy file path").click()
    expect(details.get_by_role("status")).to_have_text("Path copied")
    assert page.evaluate("navigator.clipboard.readText()") == "/mock/a.png"
    assert page.evaluate("window.__CULL_VIEW_REQUESTS__ || []") == []
    card.press("f")
    stage=dialog.locator(".media-stage.expanded")
    close=stage.get_by_role("button",name="Exit full screen",exact=True)
    expect(close).to_be_visible()
    title=stage.locator(".stage-identity")
    mid=lambda r: r["y"]+r["height"]/2
    assert abs(mid(title.bounding_box())-mid(close.bounding_box())) < 2
    assert close.evaluate("e=>getComputedStyle(e).backgroundColor") == "rgba(0, 0, 0, 0)"
    close.hover()
    assert close.evaluate("e=>getComputedStyle(e).backgroundColor") == "rgba(0, 0, 0, 0)"
    assert close.evaluate("e=>getComputedStyle(e).transform") != "none"
    page.screenshot(path=str(SHOTS/"today-fullscreen-aligned.png"))
    close.click()
    expect(card).to_be_focused()



def test_today_deletion_cloud_icon_and_safe_actions(page: Page) -> None:
    wait_for_app(page, f"{URL}?todayCloudView=1")
    page.set_viewport_size({"width": 960, "height": 700})
    try:
        # Seed test fixtures only; the E2E bridge never touches native files.
        page.evaluate("""localStorage.setItem('cull.today.v1', JSON.stringify({
            name:'Picks', sets:{Picks:[]}, history:[], notes:{}, locale:'en-US',
            marked:['b','a','missing']
        }))""")
        page.get_by_role("button", name="Today", exact=True).click()
        dialog = page.get_by_role("dialog", name="Today media review")
        dialog.get_by_role("button", name="For deletion 3", exact=True).click()
        panel = dialog.get_by_role("region", name="For deletion")
        row = panel.get_by_role("button", name="1. b.png · In iCloud", exact=True)
        expect(row.locator("svg.pick-cloud")).to_be_visible()
        expect(row.get_by_text("In iCloud", exact=True)).not_to_be_visible()
        expect(panel.get_by_role("button", name="2. a.png", exact=True).locator("svg.pick-cloud")).to_have_count(0)
        expect(panel.get_by_role("button", name="3. Unavailable", exact=True)).to_be_disabled(timeout=8000)
        copy = panel.get_by_role("button", name="Copy marked files for Finder")
        expect(copy).to_be_disabled()
        panel.get_by_role("button", name="Unmark Unavailable", exact=True).click()
        expect(panel.get_by_role("button", name="Unmark a.png", exact=True)).to_be_focused()
        expect(copy).to_be_enabled()
        page.keyboard.press("Meta+z")
        expect(copy).to_be_disabled()
        assert page.evaluate("window.__CULL_VIEW_REQUESTS__ || []") == []
        assert page.evaluate("window.__CULL_FINDER_FILES__ || []") == []
        page.screenshot(path=str(SHOTS/"today-deletion-cloud.png"))
        panel.get_by_role("button", name="Clear marks", exact=True).click()
        expect(panel.get_by_role("heading", name="For deletion 0")).to_be_focused()
        expect(copy).to_have_count(0)
        page.keyboard.press("Meta+z")
        expect(row.locator("svg.pick-cloud")).to_be_visible()
    finally:
        page.set_viewport_size({"width": 1440, "height": 960})


def main() -> int:
    SHOTS.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as p:
        launch_options = {"headless": True}
        if Path(BROWSER_EXECUTABLE).exists():
            launch_options["executable_path"] = BROWSER_EXECUTABLE
        browser = p.chromium.launch(**launch_options)
        page = browser.new_page(viewport={"width": 1440, "height": 960})
        page.add_init_script(
            # Storage hygiene, narrowed for the Selection Mode persistence E2E:
            # localStorage is still cleared on every navigation (unchanged
            # behavior), but sessionStorage is cleared only once per smoke run.
            # That lets the browser mock's Selection fixture (tauri-mock.ts,
            # sessionStorage-backed) prove real reload persistence in exactly
            # one intentional scenario without leaking state across runs.
            "window.localStorage.clear();"
            "if (!window.sessionStorage.getItem('__CULL_E2E_SESSION_READY__')) {"
            "  window.sessionStorage.clear();"
            "  window.sessionStorage.setItem('__CULL_E2E_SESSION_READY__', '1');"
            "}"
        )
        page_errors: list[str] = []
        page.on("pageerror", lambda error: page_errors.append(getattr(error, "stack", None) or str(error)))

        smoke = Smoke(page, page_errors, only=os.environ.get("CULL_E2E_ONLY", ""))
        smoke.step("First screen recent items", lambda: test_first_screen_recent_items(page))
        smoke.step("Today adaptive corner marks", lambda: test_today_adaptive_corner_marks(page))
        smoke.step("Today command safety", lambda: test_today_command_safety(page))
        smoke.step("Today local copies", lambda: test_today_local_copies(page))
        smoke.step("Today spans window width", lambda: test_today_spans_window_width(page))
        smoke.step("Today media review", lambda: test_today(page))
        smoke.step("Today retry save", lambda: test_today_retry_save(page))
        smoke.step("Today related chats layout and keyboard", lambda: test_today_chat_list(page))
        smoke.step("Today video filter and file evidence", lambda: test_today_video_evidence(page))
        smoke.step("Today source filter, calendar and file menu", lambda: test_today_filters(page))
        smoke.step("Today inclusive calendar ranges", lambda: test_today_date_range(page))
        smoke.step("Today Finder-style mouse and keyboard selection", lambda: test_today_finder_selection(page))
        smoke.step("Today iCloud view and full-screen download", lambda: test_today_cloud_download_refreshes_sidebar_grid_and_fullscreen(page))
        smoke.step("Today iCloud on-screen bulk scope", lambda: test_today_cloud_bulk_tracks_onscreen_cards(page))
        smoke.step("Today iCloud filtered bulk download", lambda: test_today_cloud_bulk_uses_original_filtered_scope(page))
        smoke.step("Today iCloud completion follows the requested file", lambda: test_today_cloud_completion_does_not_replace_another_open_file(page))
        smoke.step("Today iCloud file details and aligned full screen", lambda: test_today_cloud_file_details_and_fullscreen_alignment(page))
        smoke.step("Today cloud preview recovery", lambda: test_today_cloud_recovery(page))
        smoke.step("Today Picks previews and share feedback", lambda: test_today_picks_previews_share_feedback(page))
        smoke.step("Today unavailable picks and safe cleanup", lambda: test_today_unavailable_picks(page))
        smoke.step("Today card detail cycle", lambda: test_today_card_detail_cycle(page))
        smoke.step("Today unfocused voice date", lambda: test_today_voice_date(page))
        smoke.step("Today microphone", lambda: test_today_microphone(page))
        smoke.step("Today deletion marks", lambda: test_today_marks(page))
        smoke.step("Today deletion cloud icon and safe actions", lambda: test_today_deletion_cloud_icon_and_safe_actions(page))
        smoke.step("Today full screen navigation", lambda: test_today_fullscreen_navigation(page))
        smoke.step("Today Play all selected videos", lambda: test_today_play_all_picks(page))
        smoke.step("Review shell disclosures and export scope", lambda: test_review_shell(page))
        smoke.step("S01 view switching", lambda: test_view_switching(page))
        smoke.step("S01c compare layout bounded by status bar", lambda: test_compare_statusbar_does_not_resize_layout(page))
        smoke.step("S01d compare Shift+. image-only mode", lambda: test_compare_shift_period_cycles_to_image_only(page))
        smoke.step("S01e export Shift+. image-only mode", lambda: test_export_shift_period_cycles_to_image_only(page))
        smoke.step("S02 grid navigation", lambda: test_grid_navigation(page))
        smoke.step("S03 loupe navigation", lambda: test_loupe_navigation(page))
        smoke.step("S09/S10/S11 curation and selection", lambda: test_rating_decision_and_selection(page))
        smoke.step("S16/S19 search and command palette", lambda: test_search_and_command_palette(page))
        smoke.step("S28/S29/S32/S33 chrome and detection controls", lambda: test_chrome_and_detection_controls(page))
        smoke.step("S08/S43 embeddings and setup UI", lambda: test_embeddings_and_empty_states(page))

        # --- New high-priority scenarios ---
        smoke.step("S01a view mode Cmd+numbers", lambda: test_view_mode_cmd_numbers(page))
        smoke.step("S01b Tab cycling", lambda: test_tab_cycling(page))
        smoke.step("S02a grid h/j/k/l navigation", lambda: test_grid_hjkl_navigation(page))
        smoke.step("S02b grid Home/End", lambda: test_grid_home_end(page))
        smoke.step("S02c grid double-click opens loupe", lambda: test_grid_dblclick_opens_loupe(page))
        smoke.step("S02d thumbnail a11y labels", lambda: test_thumbnail_state_aria_labels(page))
        smoke.step("S09a star ratings", lambda: test_star_ratings(page))
        smoke.step("S09b ratings in loupe", lambda: test_ratings_in_loupe(page))
        smoke.step("S10a accept/reject/undecided", lambda: test_accept_reject_undecided(page))
        smoke.step("S10b decisions in loupe", lambda: test_decisions_in_loupe(page))
        smoke.step("S26 Trash Escape/confirm/undo", lambda: test_trash_escape_confirm_and_undo(page))
        smoke.step("S03a loupe Enter/Escape", lambda: test_loupe_enter_escape(page))
        smoke.step("S03b loupe zoom +/-/Home", lambda: test_loupe_zoom(page))
        smoke.step("S03c loupe arrow navigation", lambda: test_loupe_arrow_navigation(page))
        smoke.step("S03d loupe double-click return", lambda: test_loupe_dblclick_return(page))
        smoke.step("S28a sidebar toggle Cmd+B", lambda: test_sidebar_toggle(page))
        smoke.step("S28b atomic folder rename", lambda: test_sidebar_folder_rename(page))
        smoke.step("S29a zen mode", lambda: test_zen_mode(page))
        smoke.step("S19a command palette open/close", lambda: test_command_palette_open_close(page))
        smoke.step("S19b command palette navigate and execute", lambda: test_command_palette_navigate_and_execute(page))
        smoke.step("S19c command palette arrows and pin", lambda: test_command_palette_arrows_and_pin(page))
        smoke.step("S19d keyboard shortcuts panel", lambda: test_keyboard_shortcuts_panel(page))
        smoke.step("S19e palette does not hijack text input", lambda: test_palette_does_not_hijack_text_input(page))
        smoke.step("S19f AI settings and library commands", lambda: test_ai_settings_and_library_commands(page))
        smoke.step("imageview-6kdb settings CLI tool lifecycle", lambda: test_settings_cli_tool_lifecycle(page))
        smoke.step("S27 context menu", lambda: test_context_menu(page))
        smoke.step("S27d context menu keyboard submenus", lambda: test_context_menu_keyboard_submenus(page))
        smoke.step("S27e sidebar context menus", lambda: test_sidebar_context_menus(page))
        smoke.step("S27a context submenu right edge", lambda: test_context_submenu_flips_at_right_edge(page))
        smoke.step("S27b context menu Escape stays in Loupe", lambda: test_context_menu_escape_stays_in_loupe(page))
        smoke.step("S27c crop secondary gesture and Escape safety", lambda: test_crop_secondary_gesture_safety(page))
        smoke.step("S16a search bar open/close", lambda: test_search_bar_open_close(page))
        smoke.step("S16b search NL query", lambda: test_search_nl_query(page))
        smoke.step("S32 detection toggle", lambda: test_detection_toggle(page))
        smoke.step("S11a selection Space toggle", lambda: test_grid_selection_space(page))
        smoke.step("S11b Shift+click range select", lambda: test_grid_shift_click_range_select(page))
        smoke.step("S44 external drive browse in place", lambda: test_external_drive_browse_in_place(page))

        # --- Selection Mode (browser mock; imageview-60yo). Runs last: each
        # scenario resets its own fixture state via ?selectionFixture=reset so
        # leftover runs can never leak into other steps. ---
        smoke.step("SM1 >200 source capture and empty start", lambda: test_selection_start_captures_complete_source(page))
        smoke.step("SM2 focused Space independent of highlights and decisions", lambda: test_selection_space_independence(page))
        smoke.step("SM3 grouped add/remove and undo/redo", lambda: test_selection_group_membership_undo(page))
        smoke.step("SM4 scope navigation, filtering and position", lambda: test_selection_scope_navigation_and_filtering(page))
        smoke.step("SM5 persistence failure rollback and retry", lambda: test_selection_persistence_failure_retry(page))
        smoke.step("SM6 reload resumes active run", lambda: test_selection_reload_resume(page))
        smoke.step("SM7 finish target and conflict summary to collection", lambda: test_selection_finish_summary(page))
        smoke.step("SM8 archive and restore", lambda: test_selection_archive_restore(page))
        smoke.step("SM9 narrow toolbar layout", lambda: test_selection_toolbar_layout(page))

        # Focused runs: CULL_E2E_ONLY=<substring> skips every step whose name
        # does not contain it (e.g. CULL_E2E_ONLY="settings cli tool").
        if os.environ.get("CULL_E2E_ONLY", "").strip() and smoke.ran == 0:
            raise SystemExit(
                f"CULL_E2E_ONLY={os.environ['CULL_E2E_ONLY']!r} matched no steps"
            )

        if page_errors:
            print("\nPage errors:")
            for error in page_errors:
                print(f"  - {error}")
            if not smoke.failures:
                smoke.failures.append("Browser page errors:\n" + "\n\n".join(page_errors))
        smoke.finish()
        browser.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
