#!/usr/bin/env python3
"""Capture the actual Slint gallery on X11, without touching user libraries.

Requires existing xdotool and ImageMagick. Only windows owned by each spawned
fixture process are resized/captured/closed; no desktop-wide screenshots.
"""

import argparse
import json
import os
from pathlib import Path
import struct
import subprocess
import time


SCENARIOS = (
    "empty", "demo", "add", "import-folder", "import-steam", "edit", "remove",
    "settings", "about", "error", "toast",
)


def command(*args, **kwargs):
    return subprocess.run(args, check=True, timeout=15, **kwargs)


def capture(binary, output, scenario, theme, size):
    name = f"{theme}-{size}-{scenario}"
    image = output / f"{name}.png"
    environment = dict(os.environ)
    environment["XDG_CONFIG_HOME"] = str(output / "isolated-config")
    with (output / f"{name}.log").open("w") as log:
        process = subprocess.Popen(
            [str(binary), "--scenario", scenario, "--theme", theme,
             "--width", "820", "--height", "650", "--timeout", "20"],
            env=environment, stdout=log, stderr=subprocess.STDOUT,
        )
        try:
            found = command(
                "xdotool", "search", "--sync", "--onlyvisible", "--pid",
                str(process.pid), "--name", "^Cervus$", capture_output=True,
                text=True,
            ).stdout.splitlines()
            window = found[0]
            command("xdotool", "windowactivate", "--sync", window)
            if size == "maximized":
                command("xdotool", "windowstate", "--add", "MAXIMIZED_VERT", window)
                command("xdotool", "windowstate", "--add", "MAXIMIZED_HORZ", window)
            else:
                # --sync can wait forever when the window already has this
                # size; the render delay below also covers the WM configure.
                command("xdotool", "windowsize", window, "820", "650")
            # Allow the initial dialog timer, WM configure and renderer to settle.
            # This is a single render delay, not a background-command polling loop.
            time.sleep(1.0)
            command("import", "-window", window, str(image))
            with image.open("rb") as file:
                header = file.read(24)
            width, height = struct.unpack(">II", header[16:24])
            result = {
                "scenario": scenario, "theme": theme, "requested_size": size,
                "width": width, "height": height, "image": str(image),
            }
            print(json.dumps(result), flush=True)
            return result
        finally:
            # Fixtures have no controller, disk writes or game processes. Stop
            # this owned fixture directly rather than waiting for its UI timeout.
            if process.poll() is None:
                process.terminate()
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=3)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--scenarios", nargs="+", choices=SCENARIOS, default=SCENARIOS)
    parser.add_argument("--themes", nargs="+", choices=("light", "dark", "system"),
                        default=("light", "dark"))
    parser.add_argument("--sizes", nargs="+", choices=("820x650", "maximized"),
                        default=("820x650", "maximized"))
    args = parser.parse_args()
    binary, output = args.binary.resolve(strict=True), args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    results = [
        capture(binary, output, scenario, theme, size)
        for theme in args.themes for size in args.sizes for scenario in args.scenarios
    ]
    (output / "manifest.json").write_text(json.dumps(results, indent=2) + "\n")
    if any(r["requested_size"] == "820x650" and (r["width"], r["height"]) != (820, 650)
           for r in results):
        raise SystemExit("A fixture exceeded the requested 820x650 client size; inspect captures")


if __name__ == "__main__":
    main()
