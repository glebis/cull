"""Regression checks against CULL_E2E_MOCK=1 only. No native catalog access."""
import os
from playwright.sync_api import expect, sync_playwright


def exercise(page):
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.add_init_script("localStorage.clear();sessionStorage.clear()")
    loc, key = page.locator, page.keyboard.press
    cells = loc('.grid-cell')
    menu = loc('.context-menu')
    def fresh():
        page.goto(os.environ['CULL_E2E_URL'], wait_until='networkidle')
        assert page.evaluate('window.__CULL_E2E_MOCK__ === true')
        key('Meta+1')
        expect(cells.first).to_be_visible()

    def state():
        return cells.evaluate_all("""rows=>Object.fromEntries(rows.map(({dataset:d}) =>
            [d.agentImageId, [d.agentDecision,d.agentRating]]))""")

    def open_menu(target, ctrl=False):
        if ctrl:
            target.click(modifiers=['Control'])
        else:
            target.click(button='right')
        page.mouse.move(7, 7)
        expect(menu.locator('[data-submenu-key=rate]')).to_be_focused()

    def tab(name):
        loc('.tabbar').get_by_text(name, exact=True).first.click()

    def close_menu():
        key('Escape')
        expect(menu).to_have_count(0)

    fresh()
    cells.nth(1).click()
    before = state()
    target = cells.nth(3)
    photo = target.get_attribute('data-agent-image-id')
    open_menu(target)
    key('ArrowDown')
    expect(target).to_have_attribute('data-agent-focused','true')
    close_menu()
    expect(target.locator('.thumb')).to_be_focused()
    key('a')
    expect(target).to_have_attribute('data-agent-decision','accept')
    before[photo][0] = 'accept'
    assert state() == before
    print('PASS Grid opener and neighboring IDs')

    fresh()
    cells.nth(1).click()
    cells.nth(2).click(modifiers=['Shift'])
    selected = loc('.grid-cell[data-agent-selected=true]')
    expect(selected).to_have_count(2)
    open_menu(cells.nth(1), ctrl=True)
    expect(menu).to_contain_text('2 images selected')
    close_menu()
    expect(selected).to_have_count(2)
    tab('Compare')
    left, right = loc('.compare-container .panel').first, loc('.compare-container .panel').last
    old = left.get_attribute('data-agent-decision')
    right_id = right.get_attribute('data-agent-image-id')
    open_menu(right, ctrl=True)
    close_menu()
    expect(right).to_be_focused()
    expect(right).to_have_attribute('aria-pressed','true')
    key('a')
    expect(right).to_have_attribute('data-agent-decision','accept')
    expect(left).to_have_attribute('data-agent-decision',old)
    expect(right).to_have_attribute('data-agent-image-id',right_id)
    print('PASS selected Compare pair and opposite pane')

    fresh()
    before = state()
    tab('Loupe')
    image = loc('.image-frame')
    photo = image.get_attribute('data-agent-image-id')
    open_menu(image, ctrl=True)
    close_menu()
    open_menu(image)
    page.evaluate('document.activeElement.blur()')
    key('ArrowRight')
    expect(menu.locator('.submenu')).to_be_visible()
    expect(image).to_have_attribute('data-agent-image-id',photo)
    key('4')
    expect(image).to_have_attribute('data-agent-rating','4')
    tab('Grid')
    expect(cells.first).to_be_visible()
    before[photo][1] = '4'
    assert state() == before
    print('PASS Loupe submenu and adjacent IDs')

    fresh()
    cells.nth(3).click()
    key('/')
    box = loc('.command-input')
    for stars in ['5','4','3']:
        box.fill(stars+' stars')
        box.press('Enter')
        # The redesigned Search uses a textual rule summary, not chips.
        # Assert the exact new rating and operator; an old applied query or
        # generic nonempty result cannot satisfy the next iteration.
        operator = '≥' if int(stars) >= 4 else '='
        expect(loc('.filter-summary')).to_have_text(f'Rating {operator} {stars}')
        expect(loc('.match-count')).to_be_visible()
        expect(loc('.result-status')).not_to_contain_text('Previous results')
        expect(loc('.save-btn')).to_be_visible()
        expect(box).to_be_focused()
        expect(loc('.grid-container')).to_be_visible()
    box.press('Escape')
    expect(box).to_have_count(0)
    assert not errors, errors
    print('PASS current query, focus, Return and Escape')


if __name__ == '__main__':
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.getenv('CULL_E2E_BROWSER'))
        exercise(browser.new_page(viewport={'width':1280,'height':800}))
        browser.close()
