-- Hook into a single, existing timeBuzzer MIDI callback. Never post globally.
local M = {}
local bundles = {
    ["com.glebkalinin.cull"] = true,
    ["com.glebkalinin.cull.develop"] = true,
}
local function post(hs, app, key, down)
    hs.eventtap.event.newKeyEvent({"ctrl", "shift"}, key, down):post(app)
end

function M.new(hs)
    local buttonOwner
    local function reset()
        buttonOwner = nil
    end
    local function route(control, value, previous)
        if control ~= 80 and control ~= 82 then return false end
        local app = hs.application.frontmostApplication()
        if not app or not bundles[app:bundleID()] then
            reset()
            return false
        end
        if control == 80 then
            if previous ~= nil then
                local delta = ((value - previous + 64) % 128) - 64
                if delta ~= 0 then
                    -- One step per report, including coalesced fast turns.
                    local key = delta > 0 and "f18" or "f17"
                    post(hs, app, key, true)
                    post(hs, app, key, false)
                end
            end
        elseif value == 127 and buttonOwner ~= app:pid() then
            -- Give a separately running native dictation listener priority.
            local path = os.getenv("HOME") .. "/Library/Application Support/TimeBuzzer Dots/Runtime/listener.pid"
            local file = io.open(path, "r")
            if file then
                local pid = tonumber(file:read("*l"))
                file:close()
                local owner = pid and hs.application.applicationForPID(pid)
                if owner and (owner:name() or ""):lower() == "timebuzzer-dots" then return true end
            end
            buttonOwner = app:pid()
            post(hs, app, "f19", true)
        elseif value == 0 then
            if buttonOwner == app:pid() then post(hs, app, "f19", false) end
            reset()
        end
        return true
    end
    return route, reset
end
return M
