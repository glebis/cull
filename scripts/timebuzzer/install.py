"""Add Cull routing to the existing Hammerspoon timeBuzzer window switcher."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

MODULE = "timebuzzer_cull.lua"


def integrate(source):
    if MODULE in source:
        if "if cullRoute(control, value, lastDialValue) then" not in source:
            raise SystemExit("Unrecognized Cull hook. Left config unchanged.")
        return source
    handler = "local function onMidiMessage(_, _, commandType, _, metadata)\n"
    value = "    local value = metadata.controllerValue\n"
    disconnect = "local function disconnectTimeBuzzer()\n"
    required = [handler, value, disconnect, 'local DEVICE_NAME = "timeBuzzer"',
                "local DIAL_CONTROL = 80", "local lastDialValue = nil",
                "local sessionButtonEdge, resetSessionButton", "local function releaseWindowSwitcher()",
                "local spotScroll, cancelSpotScroll", "midiDevice:callback(onMidiMessage)"]
    if any(source.count(marker) != 1 for marker in required):
        raise SystemExit("Unknown timeBuzzer configuration. Left config unchanged. See docs/timebuzzer.md.")
    return (source.replace(handler, f'local cullRoute, resetCull = dofile(hs.configdir .. "/{MODULE}").new(hs)\n\n' + handler)
            .replace(value, value + """
    if cullRoute(control, value, lastDialValue) then
        resetSessionButton()
        cancelSpotScroll()
        releaseWindowSwitcher()
        if control == DIAL_CONTROL then lastDialValue = value end
        return
    end
""").replace(disconnect, disconnect + "    resetCull()\n"))


def install(directory):
    init = directory / "init.lua"
    module = directory / MODULE
    if init.is_symlink() or module.is_symlink() or not init.is_file():
        raise SystemExit("Expected a regular ~/.hammerspoon/init.lua. Left config unchanged.")
    source = init.read_text()
    updated = integrate(source)
    lua = Path(__file__).with_name("cull.lua").read_text()
    if module.exists() and MODULE not in source:
        raise SystemExit("Existing module is unmanaged. Left config unchanged.")
    if source == updated and module.exists() and module.read_text() == lua:
        print("Cull routing is already installed.")
        return

    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        staged = Path(tmp)
        for target, content in [(module, lua), (init, updated)]:
            candidate = staged / target.name
            candidate.write_text(content)
            if shutil.which("luac"):
                subprocess.run(["luac", "-p", candidate], check=True)
        if init.read_text() != source:
            raise SystemExit("Config changed during installation. Please retry.")
        backup = directory / f"before-cull-{time.time_ns()}"
        backup.mkdir(mode=0o700)
        for target in [init, module]:
            if target.exists():
                shutil.copy2(target, backup / target.name)
                shutil.copymode(target, staged / target.name)
        print(f"Backup saved to {backup}")
        (staged / MODULE).replace(module)
        (staged / init.name).replace(init)
    print("Choose Reload Config in Hammerspoon.")


if __name__ == "__main__":
    install(Path.home() / ".hammerspoon")
