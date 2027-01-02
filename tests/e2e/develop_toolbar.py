"""Develop visual continuity and action hierarchy. Uses only synthetic previews."""
import base64,os,statistics
from playwright.sync_api import sync_playwright,expect

def exercise(page):
    page.on("pageerror",lambda e: print(e.stack))
    def packet(color,fmt='image/png'):
        data=page.evaluate("""([color,fmt])=>{
          const c=document.createElement('canvas');c.width=2048;c.height=1536;
          const ctx=c.getContext('2d'),g=ctx.createLinearGradient(0,0,2048,1536)
          g.addColorStop(0,color);g.addColorStop(1,'#a5b1c1');ctx.fillStyle=g;ctx.fillRect(0,0,2048,1536)
          return c.toDataURL(fmt).split(',')[1]}""",[color,fmt])
        return bytes([1,1])+base64.b64decode(data)
    green,red=packet('#315546'),packet('#853920')
    sensor=bytes([0,8,0,0,0,6,0,0])+packet('#853920','image/jpeg')[2:]
    requests=[]
    def intercept(route):
        if 'get_raf_sensor_preview' in route.request.url:route.fulfill(body=sensor)
        elif route.request.post_data_json.get("route")=="film":route.fulfill(body=b'empty')
        else:requests.append(route)
    page.route("**/__develop/*",intercept)
    page.goto(os.environ["CULL_E2E_URL"]+"/?developFixture=1",wait_until="networkidle")
    assert page.evaluate("window.__CULL_E2E_MOCK__ === true"), "Expected isolated browser mock"
    page.keyboard.press("Meta+1")
    page.locator(".thumb").first.dblclick()
    button=lambda name: page.get_by_role('button',name=name,exact=True)
    label=lambda name:page.get_by_label(name,exact=True)
    page.wait_for_function('document.querySelector(".image-frame img")?.naturalWidth===2048')
    page.keyboard.press("b")
    button("Develop").click()
    # Main keeps a distinct origin-tainted Loupe canvas for the initial
    # handoff. Inspect whichever canvas is visible, not the emptied one.
    canvas=page.locator("dialog[data-develop] .stage canvas:not([hidden])").first
    def pixel():
        return canvas.evaluate("c=>Array.from(c.getContext('2d').getImageData(30,30,1,1).data)")
    def settle(body):
        for _ in range(60):
            if requests:break
            page.wait_for_timeout(50)
        requests.pop(0).fulfill(body=body,status=200 if body else 500)
    status=page.locator(".render-notice")
    expect(status).to_contain_text("Rendering")
    expect(canvas).to_be_visible()
    assert pixel()[0]>100
    settle(green)
    expect(status).to_have_count(0)
    assert pixel()[0]<80
    print("PASS Loupe handoff")
    def capture(name):
        if os.getenv("U"):page.screenshot(path=os.environ['U']+'/'+name+'.png')
    expect(button("Reset edits")).to_be_hidden()
    for width in [1200,880]:
        page.set_viewport_size({"width":width,"height":800})
        assert page.locator('dialog[data-develop] > header').evaluate("h=>h.scrollWidth<=h.clientWidth+1")
        capture('toolbar-'+str(width))
        button('Develop actions').click()
        expect(button('Reset edits')).to_be_visible()
        page.keyboard.press('Escape')
        expect(button('Reset edits')).to_be_hidden()
        expect(canvas).to_be_visible()
    for action in ['Undo','Redo']:
        box=button(action).bounding_box()
        assert box['width']==box['height'] and button(action).locator('svg').count()==1
    assert page.get_by_text("Cull interpretation",exact=True).count()==0
    header=page.locator('dialog[data-develop] > header')
    menu=header.locator('#develop-actions')
    page.set_viewport_size({"width":1200,"height":800})
    for target in [header.locator('span').first,header]:
        if target==header:
            target.click(button="right",position={"x":535,"y":8})
        else:
            target.click(button="right")
        expect(menu).to_be_visible()
        expect(menu.get_by_text("Reset edits")).to_be_visible()
        page.keyboard.press('Escape')
        expect(menu).to_be_hidden()
        expect(canvas).to_be_visible()
    button("Develop actions").focus()
    page.keyboard.press("Enter")
    expect(menu).to_be_visible()
    assert menu.bounding_box()['x']<120
    page.keyboard.press('Escape')
    expect(menu).to_be_hidden()
    print("PASS title, blank space, Escape and keyboard menu")
    def order():
        return page.locator("dialog[data-develop] [data-tool]").evaluate_all("nodes=>nodes.map(el=>el.dataset.tool)")
    init=order()
    expose=page.locator('[data-tool="Exposure"] summary')
    balance=page.locator('[data-tool="White balance"] summary')
    expose.drag_to(balance)
    assert order().index("Exposure")<order().index("White balance"),order()
    assert page.evaluate('JSON.parse(localStorage.getItem("develop.panelOrder.v1"))')==order()
    expect(label("Exposure")).to_be_visible()
    expose.press('Alt+ArrowDown')
    assert order()==init,order()
    print("PASS draggable panels, persistent order, keyboard move and circular history")
    button("Rotate right").click()
    expect(canvas).to_have_attribute("width","1536")
    button("Undo").click()
    expect(canvas).to_have_attribute("width","2048")
    button("Redo").click()
    expect(canvas).to_have_attribute("width","1536")
    button("Develop actions").click()
    button("Reset edits").click()
    expect(canvas).to_have_attribute("width","2048")
    button("Undo").click()
    expect(canvas).to_have_attribute("width","1536")
    button("Rotate left").click()
    expect(canvas).to_have_attribute("width","2048")
    print("PASS rotation, menu, Escape, Reset edits and Undo/Redo")
    page.get_by_text("RAW settings",exact=True).click()
    initial=pixel()
    label("Lens correction").click()
    expect(status).to_contain_text("Rendering")
    expect(canvas).to_be_visible()
    expect(button("Export…")).to_be_disabled()
    assert pixel()==initial
    notice=status.bounding_box()
    photo=canvas.bounding_box()
    assert photo['y']<notice['y'] and notice['y']+notice['height']<=photo['y']+photo['height']
    capture("holding")
    settle(red)
    expect(status).to_have_count(0)
    assert pixel()!=initial
    last=pixel()
    label("RAW renderer").select_option("camera")
    settle(b'')
    expect(status).to_contain_text('Render failed')
    assert pixel()==last
    expect(button('Export…')).to_be_disabled()
    button('Retry').click()
    settle(green[2:])
    expect(status).to_have_count(0)
    assert pixel()==initial
    print("PASS hold, replace, failure and retry")
    label("RAW renderer").select_option('apple')
    settle(green)
    expect(status).to_have_count(0)
    page.set_viewport_size({"width":1200,"height":800})
    for look in ['off','chrome-v1']:
        label("Fuji look").select_option(look)
        values=label('Exposure').evaluate("""async el=>{
          const times=[], canvas=document.querySelector('dialog[data-develop] .stage canvas:not([hidden])')
          const tick=()=>new Promise(resolve=>requestAnimationFrame(resolve))
          for(const n of [.1,.2,.3,.4,.5,.6]){
            await tick()
            const start=performance.now()
            el.value=n;el.dispatchEvent(new Event('input',{bubbles:true}))
            await tick();await tick()
            times.push([Math.round(performance.now()-start),canvas.getContext('2d').getImageData(30,30,1,1).data[0]])
          }
          return times.slice(1)
        }""")
        print(look,values,'median',statistics.median(v[0] for v in values))
        assert len(set(v[1] for v in values))>1
    slider=label("Exposure")
    slider.scroll_into_view_if_needed()
    box=slider.bounding_box()
    x,y=box["x"],box["y"]+box["height"]/2
    page.mouse.move(x+box["width"]*.55,y)
    page.mouse.down()
    page.mouse.move(x+box["width"]*.37,y,steps=4)
    draft=pixel()
    page.mouse.up()
    full=canvas.evaluate("el=>el.toDataURL()")
    button("Undo").click()
    expect(slider).to_have_value("0.6")
    button("Redo").click()
    assert full==canvas.evaluate("el=>el.toDataURL()")
    print("PASS drag, release, one undo and full preview restoration")
if __name__=="__main__":
    with sync_playwright() as pw:
        browser=pw.chromium.launch(executable_path=os.getenv("CULL_E2E_BROWSER"))
        exercise(browser.new_page(viewport={"width":1200,"height":800}))
        browser.close()
