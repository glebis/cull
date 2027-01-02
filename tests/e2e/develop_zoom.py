"""Develop view-only inspection regression; browser mock, never native/production."""
import base64
import os
from pathlib import Path
from playwright.sync_api import sync_playwright, expect


def open_fixture(page):
    # A synthetic asymmetric raster exposes an accidental pan/scale/crop.
    image = page.evaluate("""() => {
        const c = document.createElement('canvas');
        c.width=1600; c.height=1200;
        const g=c.getContext('2d');
        for (const [x,y,colour,label] of [[0,0,'#427c8b','A'],
            [800,0,'#967f51','B'],[0,600,'#725366','C'],[800,600,'#586e4e','D']]) {
            g.fillStyle=colour; g.fillRect(x,y,800,600);
            g.fillStyle='#f7f5ea'; g.font='88px sans-serif'; g.fillText(label,x+100,y+140);
            for(let i=200;i<760;i+=18) {g.fillRect(x+i,y+220,2,250);}
        }
        g.fillStyle='#17191b';g.fillRect(790,0,20,1200);g.fillRect(0,590,1600,20);
        return c.toDataURL().split(',')[1];
    }""")
    packet = bytes([1, 1]) + base64.b64decode(image)
    page.route("**/__develop/*", lambda route: route.fulfill(body=packet))
    page.goto(os.getenv("CULL_E2E_URL", "http://127.0.0.1:1420") + "/?developFixture=1",
              wait_until="networkidle")
    assert page.evaluate("window.__CULL_E2E_MOCK__ === true"), "Expected isolated browser mock"
    page.keyboard.press("Meta+1")
    page.locator(".thumb").first.dblclick()
    page.get_by_role("button", name="Develop", exact=True).click()
    preview = page.get_by_label("Edited preview", exact=True)
    expect(preview).to_be_visible()
    expect(page.get_by_role("button",name="Export…",exact=True)).to_be_enabled()
    return preview


def exercise(page):
    canvas=open_fixture(page)
    button=lambda name:page.get_by_role("button",name=name,exact=True)
    readout=page.get_by_label("Preview magnification",exact=True)
    stage=page.get_by_role("group",name="Develop photo",exact=True)
    shots=Path(os.environ.get("CULL_E2E_SHOTS","/tmp/cull-develop-zoom-e2e"))
    shots.mkdir(parents=True,exist_ok=True)
    pixels=lambda:canvas.evaluate("el=>[el.width,el.height]")
    stored=lambda:page.evaluate("JSON.stringify(Object.entries(localStorage).filter(([k])=>k.startsWith('develop.')).sort())")
    assert pixels()==[1600,1200]
    recipe=stored()
    initial=canvas.bounding_box()
    fit_readout=readout.inner_text()
    assert fit_readout.endswith("% preview") and int(fit_readout.split("%")[0])<100
    page.screenshot(path=str(shots/"develop-fit.png"))
    button("100% preview").click()
    expect(readout).to_have_text("100% preview")
    actual=canvas.bounding_box()
    assert abs(actual["width"]-1600)<1 and abs(actual["height"]-1200)<1, actual
    rect=stage.bounding_box()
    x,y=rect["x"]+rect["width"]/2,rect["y"]+rect["height"]/2
    # Drag moves picture without touching pixels or invoking the crop tool.
    page.mouse.move(x,y);page.mouse.down();page.mouse.move(x+95,y+70,steps=6);page.mouse.up()
    drag=canvas.bounding_box()
    assert abs(drag["x"]-actual["x"]-95)<1 and abs(drag["y"]-actual["y"]-70)<1,(actual,drag)
    # Plain wheel pans without navigation, while a modifier magnifies around the cursor.
    page.mouse.move(x,y);page.mouse.wheel(27,35)
    page.wait_for_timeout(120)
    wheel=canvas.bounding_box()
    assert abs(wheel["x"]-drag["x"]+27)<1 and abs(wheel["y"]-drag["y"]+35)<1,(drag,wheel)
    anchor=(x+50,y-35)
    point=lambda b:((anchor[0]-b["x"])/b["width"],(anchor[1]-b["y"])/b["height"])
    before=point(wheel)
    page.mouse.move(*anchor)
    page.keyboard.down("Control");page.mouse.wheel(0,-40);page.keyboard.up("Control")
    page.wait_for_timeout(120)
    zoomed=canvas.bounding_box()
    assert zoomed["width"]>wheel["width"],(wheel,zoomed)
    after=point(zoomed)
    assert abs(before[0]-after[0])<.001 and abs(before[1]-after[1])<.001,(before,after)
    assert stored()==recipe and pixels()==[1600,1200]
    expect(button("Undo")).to_be_disabled()
    page.screenshot(path=str(shots/"develop-anchored-zoom.png"))
    # Keyboard, smart zoom, and fit all act on the same view.
    page.keyboard.press("0");expect(readout).to_have_text(fit_readout)
    page.keyboard.press("z");expect(readout).to_have_text("100% preview")
    page.keyboard.press("z");expect(readout).to_have_text(fit_readout)
    page.mouse.dblclick(x,y);expect(readout).to_have_text("100% preview")
    page.mouse.dblclick(x,y);expect(readout).to_have_text(fit_readout)
    page.keyboard.press("+")
    assert readout.inner_text()!=fit_readout
    button("Fit").click();expect(readout).to_have_text(fit_readout)
    assert abs(canvas.bounding_box()["width"]-initial["width"])<1
    # Exercise the cumulative event path used by WebKit (synthetic events,
    # not a physical trackpad gesture). A duplicate wheel cannot double it.
    stage.evaluate("""el => {
        const r=el.getBoundingClientRect();
        const at={clientX:r.left+r.width/2,clientY:r.top+r.height/2};
        const gesture=(type,scale)=>el.dispatchEvent(Object.assign(
            new Event(type,{bubbles:true,cancelable:true}),at,{scale}));
        gesture('gesturestart',1);gesture('gesturechange',1.25);
        el.dispatchEvent(new WheelEvent('wheel',{bubbles:true,cancelable:true,
            ctrlKey:true,deltaY:-150,...at}));
        gesture('gesturechange',2);gesture('gestureend',2);
    }""")
    expect(readout).to_have_text(f"{round(initial['width']/1600*200)}% preview")
    # Exact stage geometry (not the rounded readout) doubles the fit raster.
    assert abs(canvas.bounding_box()["width"]-initial["width"]*2)<1
    button("Fit").click()
    # Control-click neither pans nor starts sampling. Dismiss its context menu.
    button("100% preview").click()
    actual=canvas.bounding_box()
    page.keyboard.down("Control");page.mouse.move(x,y);page.mouse.down();page.mouse.move(x+60,y+40,steps=3);page.mouse.up();page.keyboard.up("Control")
    if page.locator("#develop-actions").evaluate("el=>el.matches(':popover-open')"):
        page.keyboard.press("Escape")
    assert canvas.bounding_box()==actual
    # Keep the inspected area across a tone edit and change of window geometry.
    page.mouse.move(x,y);page.mouse.down();page.mouse.move(x+40,y+30,steps=5);page.mouse.up()
    frame=canvas.bounding_box()
    field=page.get_by_label("Exposure value",exact=True)
    field.fill("-0.4");field.press("Tab")
    expect(readout).to_have_text("100% preview")
    assert canvas.bounding_box()==frame
    page.set_viewport_size({"width":1080,"height":800})
    page.wait_for_timeout(120)
    expect(readout).to_have_text("100% preview")
    resized=canvas.bounding_box()
    assert abs(resized["width"]-1600)<1
    button("Crop & straighten").click()
    expect(readout).to_have_count(0)
    crop=page.get_by_role("button",name="Crop frame",exact=True)
    expect(crop).to_be_visible()
    assert canvas.bounding_box()["width"]<1600
    button("Cancel").click()
    expect(readout).to_have_text("100% preview")
    restored=canvas.bounding_box()
    assert all(abs(restored[k]-resized[k])<1 for k in ("x","y","width","height")),(restored,resized)
    # Rotate to portrait while inspecting; view magnification stays actual
    # preview pixels, and undo reverses only the edit.
    button("Rotate right").click()
    expect(readout).to_have_text("100% preview")
    assert pixels()==[1200,1600]
    assert abs(canvas.bounding_box()["width"]-1200)<1
    button("Undo").click()
    expect(readout).to_have_text("100% preview")
    assert pixels()==[1600,1200]
    page.set_viewport_size({"width":960,"height":800})
    page.wait_for_timeout(120)
    expect(readout).to_have_text("100% preview")
    assert page.get_by_role("group",name="Preview zoom",exact=True).evaluate(
        "el=>el.scrollWidth<=el.clientWidth+1")
    button("Export…").click()
    expect(readout).to_have_count(0)
    assert pixels()==[1600,1200]
    print("PASS Develop Fit, explicit preview pixels, cursor anchor, wheel/drag, shortcuts, no recipe/bitmap mutation, edit/resize, crop and export isolation")


if __name__=="__main__":
    with sync_playwright() as pw:
        browser=pw.chromium.launch(executable_path=os.getenv("CULL_E2E_BROWSER"))
        try:
            exercise(browser.new_page(viewport={"width":1350,"height":900}))
        finally:
            browser.close()
