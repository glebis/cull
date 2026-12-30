-- Run from the repository root with lua scripts/timebuzzer/test.lua.
local sent = {}
local bundle, pid = "com.glebkalinin.cull", 11
local app = { bundleID = function() return bundle end, pid = function() return pid end }
local hs = {
    application = {
        frontmostApplication = function() return app end,
        applicationForPID = function() return nil end,
    },
    eventtap = { event = { newKeyEvent = function(mods, key, down)
        assert(table.concat(mods, "+") == "ctrl+shift")
        return { post = function(_, target)
            assert(target == app)
            table.insert(sent, key .. (down and "+" or "-"))
        end }
    end } },
}
local route, reset = dofile("scripts/timebuzzer/cull.lua").new(hs)
assert(not route(81, 127))
assert(route(80, 0, nil))
assert(route(80, 0, 0))
assert(route(80, 0, 127))
assert(route(80, 127, 0))
assert(route(82, 127))
assert(route(82, 127))
assert(route(82, 0))
assert(route(82, 0))
assert(table.concat(sent, " ") == "f18+ f18- f17+ f17- f19+ f19-")
sent = {}
bundle = "com.glebkalinin.cull.develop"
assert(route(82, 127))
pid = 12
assert(route(82, 0))
assert(route(82, 127))
reset()
assert(route(82, 0))
bundle = "com.other.app"
assert(not route(82, 127))
assert(not route(80, 3, 2))
bundle = "com.glebkalinin.cull"
assert(route(82, 0))
assert(table.concat(sent, " ") == "f19+ f19+")
print("Passed dial wrap, button edges, app targeting, focus changes and disconnect")
