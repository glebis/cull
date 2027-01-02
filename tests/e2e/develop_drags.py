"""Run against CULL_E2E_MOCK=1 Vite with Playwright, using a synthetic preview."""
import base64
import os
from playwright.sync_api import sync_playwright, expect


def exercise(page):
    image = page.evaluate("""() => {
        const c = document.createElement('canvas')
        c.width=960; c.height=720
        const ctx=c.getContext('2d')
        ctx.fillStyle='#badbad'; ctx.fillRect(0,0,960,720)
        return c.toDataURL().split(',')[1]
    }""")
    packet = bytes([1, 1]) + base64.b64decode(image)
    page.route("**/__develop/*", lambda route: route.fulfill(body=packet))
    page.goto(os.getenv("CULL_E2E_URL", "http://127.0.0.1:1420") + "/?developFixture=1",
              wait_until="networkidle")
    assert page.evaluate("window.__CULL_E2E_MOCK__ === true"), "Expected isolated browser mock"
    page.keyboard.press("Meta+1")
    page.locator(".thumb").first.dblclick()
    button = lambda name: page.get_by_role("button", name=name, exact=True)
    button("Develop").click()
    preview = page.get_by_label("Edited preview", exact=True)
    expect(preview).to_be_visible()
    button("Crop & straighten").click()
    frame = page.get_by_label("Crop frame", exact=True)
    mouse = page.mouse
    page.evaluate("""() => window.addEventListener('pointerdown',
        e => window.lastDragPointer=e.pointerId, true)""")

    def drag(target, dx, dy, start=.5, interrupt=None):
        box = target.bounding_box()
        x = box['x'] + start * box['width']
        y = box['y'] + start * box['height']
        mouse.move(x, y)
        mouse.down()
        mouse.move(x+dx, y+dy, steps=6)
        if interrupt == "blur":
            page.evaluate("window.dispatchEvent(new Event('blur'))")
        elif interrupt == "capture":
            target.evaluate("el => el.releasePointerCapture(window.lastDragPointer)")
            mouse.move(x+dx+1, y+dy)
        elif interrupt == "release":
            page.evaluate("""() => {
                for (const k of ['pointerup','lostpointercapture'])
                    window.addEventListener(k, e => e.stopImmediatePropagation(),
                        {capture:true, once:true})
            }""")
        mouse.up()
        mouse.move(x-35, y-30)

    drag(frame, 540, 380, start=.12)
    initial = frame.bounding_box()
    assert abs(initial["width"] - 540) < 1
    for disruption in ["release", "blur", "capture"]:
        drag(frame, 42, 32, interrupt=disruption)
        assert frame.bounding_box() == initial, disruption
        drag(frame, 35, 18)
        assert abs(frame.bounding_box()["x"] - initial["x"] - 35) < 1
        button("Undo").click()
        assert frame.bounding_box() == initial
    button("Straighten").click()
    drag(preview, 65, 20, interrupt="capture")
    angle = page.get_by_label("Angle", exact=True)
    assert float(angle.input_value()) == 0
    drag(preview, 200, 30)
    assert float(angle.input_value()) < -5
    expect(frame).to_be_visible()
    button("Cancel").click()
    print("PASS interrupted crop, hover, recovery, undo and interrupted guide")

    look = page.get_by_label("Fuji look", exact=True)
    mix = page.get_by_label("Fuji LUT mix", exact=True)

    def pixel():
        return preview.evaluate("""async el => {
            await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))
            return Array.from(el.getContext('2d').getImageData(20,20,1,1).data)
        }""")

    original = pixel()
    for profile in ["chrome-v1", "ace-v1"]:
        for repeat in range(2):
            look.select_option(profile)
            expect(mix).to_be_visible()
            assert pixel() != original, (profile, repeat)
            button("Undo").click()
            expect(look).to_have_value("off")
            expect(mix).not_to_be_visible()
            assert pixel() == original
    print("PASS reselecting a LUT after undo")
    mono = page.get_by_label("Monochrome filter", exact=True)
    for family in ["acros-v1", "mono-v1"]:
        look.select_option(family)
        expect(mono).to_have_value("")
        for suffix in ["ye", "r", "g"]:
            mono.select_option(suffix)
            expect(look).to_have_value(family)
            expect(mono).to_have_value(suffix)
            r, g, b, _ = pixel()
            assert r == g == b
        button("Undo").click()
        expect(mono).to_have_value("r")
        button("Redo").click()
        expect(mono).to_have_value("g")
        look.select_option("off")
        expect(mono).not_to_be_visible()
        assert pixel() == original
    print("PASS monochrome filters, undo, redo and original")
    def set_value(name, n):
        field=page.get_by_label(name, exact=True)
        field.fill(str(n))
        field.press("Tab")
        assert float(field.input_value()) == n, name
    set_value("Exposure value", -.4)
    assert pixel()[0]<original[0]
    button("Undo").click()
    assert pixel()==original
    button("Redo").click()
    assert pixel()!=original
    button("Reset exposure").click()
    assert pixel()==original
    page.get_by_text("White balance", exact=True).first.click()
    button("Pick neutral").click()
    preview.click()
    value=pixel()
    assert max(value[:3])-min(value[:3])<=1, value
    button("Reset white balance").click()
    assert pixel()==original
    page.get_by_text("High dynamic range", exact=True).click()
    set_value("Highlights value",-40)
    assert pixel()!=original
    button("Reset high dynamic range").click()
    set_value("RGB Black",2)
    set_value("RGB White",222)
    set_value("RGB Midtone",.25)
    assert pixel()[0]>original[0]
    plot=page.locator(".plot.levels")
    plot.scroll_into_view_if_needed()
    drag(plot,10,0,start=.89)
    button("Luma").click()
    curve=page.locator(".plot.curve")
    curve.scroll_into_view_if_needed()
    curve.click(position={"x":90,"y":70})
    set_value("Curve Input",110)
    set_value("Curve Output",133)
    assert curve.locator("i").count()==3
    button("Undo").click()
    assert page.get_by_label("Curve Output",exact=True).input_value()!="133"
    button("Redo").click()
    expect(page.get_by_label("Curve Output",exact=True)).to_have_value("133")
    button("Remove").click()
    assert curve.locator("i").count()==2
    page.get_by_text("Vignetting",exact=True).click()
    start=pixel()
    set_value("Vignette stops",-1.67)
    assert pixel()[0]<start[0]
    page.get_by_label("Vignette method").select_option("circle")
    button("Reset vignetting").click()
    assert pixel()==start
    print("PASS vignette and reset")
    for width in [1200,960]:
        page.set_viewport_size({"width":width,"height":800})
        assert page.locator("dialog aside").evaluate("a=>a.scrollWidth<=a.clientWidth+1")
    print("PASS white balance, tone, levels, Luma points, undo/redo and width checks")


if __name__ == "__main__":
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=os.getenv("CULL_E2E_BROWSER"))
        exercise(browser.new_page(viewport={"width": 1350, "height": 900}))
        browser.close()
