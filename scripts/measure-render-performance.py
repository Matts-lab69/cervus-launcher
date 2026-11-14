#!/usr/bin/env python3
"""Create deterministic isolated libraries and run native renderer trials."""
import argparse
import json
import io
import os
import pathlib
import selectors
import shutil
import statistics
import subprocess
import time
import uuid

from PIL import Image

SAMPLE_INTERVAL_SECONDS = 0.025


def parse_events(lines):
    events = {}
    event_counts = {}
    for line in lines:
        try:
            value = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(value, dict) and "event" in value:
            events[value["event"]] = value
            event_counts[value["event"]] = event_counts.get(value["event"], 0) + 1
    if "notifier_unsupported" in events:
        raise ValueError("render notifier unsupported")
    if "after_rendering_useful" not in events:
        raise ValueError("missing useful AfterRendering event")
    if "model_ready" not in events:
        raise ValueError("missing model readiness event")
    if event_counts.get("after_rendering_useful") != 1:
        raise ValueError("useful AfterRendering event must occur exactly once")
    if event_counts.get("model_ready") != 1:
        raise ValueError("model readiness event must occur exactly once")
    if event_counts.get("window_ready") != 1:
        raise ValueError("window-ready event must occur exactly once")
    if event_counts.get("visible_thumbnails_ready") != 1:
        raise ValueError("visible thumbnails readiness event must occur exactly once")
    return events


def green_marker(image):
    width, height = image.size
    roi = image.crop((max(0, width - 8), max(0, height - 8), width, height)).convert("RGB")
    pixels = roi.load()
    points = []
    for y in range(roi.height):
        for x in range(roi.width):
            if pixels[x, y] == (0, 255, 0):
                points.append((x, y))
    if not points:
        return None
    xs, ys = zip(*points)
    return {"roi": [width - roi.width, height - roi.height, width, height],
            "green_pixel_count": len(points),
            "green_bbox_in_roi": [min(xs), min(ys), max(xs) + 1, max(ys) + 1],
            "physical_size": [width, height],
            "estimated_ui_scale": round(max(max(xs) + 1 - min(xs), max(ys) + 1 - min(ys)) / 2, 3)}


def fixture(output, count):
    source_dir = output / "sources" / str(count)
    source_dir.mkdir(parents=True, exist_ok=True)
    lines = ['version = 2', 'schema_version = 1', 'id = "default"', 'name = "Benchmark library"']
    if count == 0:
        lines.append("games = []")
    for index in range(count):
        game_id = uuid.uuid5(uuid.NAMESPACE_URL, f"cervus-render-benchmark:{count}:{index}")
        cover = source_dir / f"{game_id}.png"
        if not cover.exists():
            image = Image.new("RGB", (160, 240), ((index * 37) % 256, (index * 71) % 256, (index * 113) % 256))
            image.save(cover, format="PNG", optimize=False)
            os.utime(cover, (1_700_000_000, 1_700_000_000))
        lines.extend(("", "[[games]]", f'id = "{game_id}"', f'name = "Benchmark game {index:03}"',
                      f'install_dir = {json.dumps(str(source_dir))}',
                      f'executable = {json.dumps(str(source_dir / (game_id.hex + ".missing")))}',
                      f'cover = {json.dumps(str(cover))}', 'source = "Manual"'))
    library = source_dir / "library.toml"
    library.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return library


def prepare_trial(root, library):
    app_root = root / "config" / "Cervus"
    app_root.mkdir(parents=True, exist_ok=True)
    shutil.copy2(library, app_root / "library.toml")
    (app_root / "config.toml").write_text('schema_version = 1\ntheme = "light"\n', encoding="utf-8")
    return app_root


def invoke(binary, root, count, timeout):
    env = os.environ.copy()
    env.update({"XDG_CONFIG_HOME": str(root / "config"), "XDG_DATA_HOME": str(root / "xdg-data")})
    command = [str(binary), "--game-count", str(count), "--timeout", str(timeout), "--title", "Cervus"]
    return observe_child(command, env, root, timeout)


def observe_child(command, env, root, timeout):
    xdotool = shutil.which("xdotool")
    importer = shutil.which("import")
    if not xdotool or not importer:
        raise RuntimeError("X11 observation requires existing xdotool and ImageMagick import")
    root.mkdir(parents=True, exist_ok=True)
    launched = time.monotonic()
    process = subprocess.Popen(command, env=env, stdin=subprocess.PIPE,
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT, bufsize=0)
    selector = selectors.DefaultSelector()
    selector.register(process.stdout, selectors.EVENT_READ)
    raw = bytearray()
    pending = bytearray()
    lines = []
    events = []
    poll_periods = []
    previous_sample_start = None
    last_negative_ms = None
    window_map_observed_ms = None
    positive = None
    observed_window_id = None
    shutdown_method = None
    sample_deadline = launched + timeout
    observation_error = None

    def drain_pipe():
        while selector.select(timeout=0):
            chunk = os.read(process.stdout.fileno(), 65536)
            if not chunk:
                break
            raw.extend(chunk)
            pending.extend(chunk)
            while b"\n" in pending:
                line, _, rest = pending.partition(b"\n")
                pending[:] = rest
                lines.append(line.decode("utf-8", errors="replace"))
                try:
                    item = json.loads(lines[-1])
                except json.JSONDecodeError:
                    continue
                if isinstance(item, dict) and "event" in item:
                    events.append(item)

    def event_names():
        return {event.get("event") for event in events}

    try:
        while process.poll() is None and time.monotonic() < sample_deadline:
            drain_pipe()
            if "notifier_unsupported" in event_names():
                observation_error = "render notifier unsupported"
                process.terminate()
                shutdown_method = "terminate_owned_child_notifier_unsupported"
                break
            find = subprocess.run([xdotool, "search", "--onlyvisible", "--pid", str(process.pid),
                                   "--name", "^Cervus$"], capture_output=True, text=True,
                                  timeout=2, check=False)
            ids = [value.strip() for value in find.stdout.splitlines() if value.strip().isdigit()]
            if ids:
                observed_window_id = ids[0]
                capture_started = time.monotonic()
                if window_map_observed_ms is None:
                    window_map_observed_ms = (capture_started - launched) * 1000
                capture = subprocess.run([importer, "-window", observed_window_id, "png:-"],
                                         capture_output=True, timeout=2, check=False)
                capture_finished = time.monotonic()
                if capture.returncode == 0:
                    image = Image.open(io.BytesIO(capture.stdout)).convert("RGB")
                    if previous_sample_start is not None:
                        poll_periods.append((capture_started - previous_sample_start) * 1000)
                    previous_sample_start = capture_started
                    marker = green_marker(image)
                    sample_ms = (capture_started - launched) * 1000
                    if marker is None:
                        last_negative_ms = sample_ms
                    elif positive is None:
                        snapshot = root / "first-useful-frame.png"
                        image.save(snapshot, format="PNG")
                        positive = {"first_positive_upper_bound_ms": (capture_finished - launched) * 1000,
                                    "last_negative_lower_bound_ms": last_negative_ms if last_negative_ms is not None else 0.0,
                                    "window_map_observed_ms": window_map_observed_ms,
                                    "positive_capture_duration_ms": (capture_finished - capture_started) * 1000,
                                    "sampling_interval_requested_ms": SAMPLE_INTERVAL_SECONDS * 1000,
                                    "sampling_interval_observed_median_ms": statistics.median(poll_periods) if poll_periods else None,
                                    "sampling_interval_observed_range_ms": [min(poll_periods), max(poll_periods)] if poll_periods else None,
                                    "snapshot": str(snapshot), "marker": marker}
            drain_pipe()
            if positive is not None and "visible_thumbnails_ready" in event_names():
                process.stdin.write(b"finish\n")
                process.stdin.flush()
                shutdown_method = "finish_owned_child_via_stdin"
                break
            time.sleep(SAMPLE_INTERVAL_SECONDS)
    except (OSError, subprocess.SubprocessError, Image.UnidentifiedImageError) as error:
        observation_error = str(error)

    observation_timed_out = time.monotonic() >= sample_deadline and positive is None
    if process.poll() is None:
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.terminate()
            shutdown_method = shutdown_method or "terminate_owned_child_after_grace"
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                process.kill()
                shutdown_method = "kill_owned_child_after_grace"
                process.wait()
    drain_pipe()
    if pending:
        lines.append(pending.decode("utf-8", errors="replace"))
    selector.close()
    process.stdin.close()
    output = raw.decode("utf-8", errors="replace")
    sample = {"pid": process.pid, "window_title": "Cervus", "window_id": observed_window_id,
              "window_map_observed_ms": window_map_observed_ms, "useful_frame_observation": positive,
              "observation_timed_out": observation_timed_out,
              "shutdown_method": shutdown_method, "returncode": process.returncode,
              "renderer_env": {key: env.get(key) for key in ("SLINT_BACKEND", "SLINT_SCALE_FACTOR", "DISPLAY", "XDG_SESSION_TYPE")},
              "cache_snapshot": {"files": sum(1 for path in (root / "config" / "Cervus" / "covers").rglob("*") if path.is_file())}}
    if observation_error:
        sample["observation_error"] = observation_error
    if positive is None:
        sample["failure"] = "observation timeout before useful visible marker" if observation_timed_out else "useful visible marker was not observed"
    elif "visible_thumbnails_ready" not in event_names():
        sample["failure"] = "visible thumbnail readiness event missing"
    elif "after_rendering_useful" not in event_names():
        sample["failure"] = "useful AfterRendering event missing"
    elif shutdown_method is None:
        sample["failure"] = "trial timed out before bounded Alt+F4 cleanup"
    if process.returncode != 0:
        sample["failure"] = sample.get("failure", "child did not exit normally after Alt+F4")
    try:
        sample["events"] = parse_events(lines) if "notifier_unsupported" not in event_names() else {}
    except ValueError as error:
        sample["events"] = {}
        sample["failure"] = str(error)
    if "notifier_unsupported" in event_names():
        sample["failure"] = "render notifier unsupported"
    return process, output, (time.monotonic() - launched) * 1000, sample


def send_alt_f4(xdotool, window_id, process):
    if window_id:
        activation = subprocess.run([xdotool, "windowactivate", "--sync", window_id],
                                    capture_output=True, timeout=3, check=False)
        if activation.returncode == 0:
            time.sleep(0.1)
            keypress = subprocess.run([xdotool, "key", "--clearmodifiers", "alt+F4"],
                                      capture_output=True, timeout=3, check=False)
        else:
            keypress = activation
        if keypress.returncode == 0:
            return "Alt+F4_owned_window"
    process.terminate()
    return "terminate_owned_child_fallback"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", required=True, type=pathlib.Path)
    parser.add_argument("--output", required=True, type=pathlib.Path)
    parser.add_argument("--trials", type=int, default=5)
    parser.add_argument("--timeout", type=int, default=120)
    args = parser.parse_args()
    if args.trials != 5:
        parser.error("the approved matrix requires exactly five trials")
    args.output.mkdir(parents=True, exist_ok=True)
    run_root = args.output / ("run-" + uuid.uuid4().hex)
    run_root.mkdir()
    samples = []
    for count in (0, 50, 500):
        library = fixture(run_root, count)
        seed = run_root / "discarded-prewarm" / str(count)
        prepare_trial(seed, library)
        prewarm, prewarm_log, prewarm_wall, prewarm_sample = invoke(args.binary, seed, count, args.timeout)
        (seed / "raw.log").write_text(prewarm_log, encoding="utf-8")
        cache_seed = run_root / "warm-cache-seed" / str(count)
        source_cache = seed / "config" / "Cervus" / "covers"
        cache_entries = sum(1 for path in source_cache.rglob("*") if path.is_file()) if source_cache.exists() else 0
        prewarm_sample.update({"count": count, "cache": "discarded-prewarm", "wall_ms": prewarm_wall})
        if prewarm.returncode == 0 and "failure" not in prewarm_sample and (count == 0 or cache_entries > 0):
            if source_cache.exists():
                shutil.copytree(source_cache, cache_seed, dirs_exist_ok=True)
        elif count > 0:
            prewarm_sample["failure"] = "discarded prewarm did not produce valid render/cache coverage"
        samples.append(prewarm_sample)
        for cache_mode in ("cold", "warm"):
            for trial in range(args.trials):
                root = run_root / "runs" / str(count) / cache_mode / str(trial)
                app_root = prepare_trial(root, library)
                if cache_mode == "warm" and cache_seed.exists():
                    shutil.copytree(cache_seed, app_root / "covers", dirs_exist_ok=True)
                process, output, wall_ms, sample = invoke(args.binary, root, count, args.timeout)
                (root / "raw.log").write_text(output, encoding="utf-8")
                sample.update({"count": count, "cache": cache_mode, "trial": trial,
                               "returncode": process.returncode, "wall_ms": wall_ms,
                               "cache_path": str(app_root / "covers")})
                if cache_mode == "warm" and count > 0 and not cache_seed.exists():
                    sample["failure"] = "no valid discarded prewarm cache; warm trial is not classified as warm"
                samples.append(sample)
    summary = {}
    for count in (0, 50, 500):
        for mode in ("cold", "warm"):
            relevant = [s for s in samples if s.get("count") == count and s.get("cache") == mode]
            valid = [s for s in relevant if "failure" not in s and s.get("useful_frame_observation") and
                     "after_rendering_useful" in s.get("events", {}) and "visible_thumbnails_ready" in s.get("events", {})]
            render = [s["events"]["after_rendering_useful"]["elapsed_ms"] for s in valid]
            observed = [s["useful_frame_observation"]["first_positive_upper_bound_ms"] for s in valid]
            summary[f"{count}/{mode}"] = {"valid": len(valid), "attempts": len(relevant),
                "after_rendering_useful_median_ms": statistics.median(render) if render else None,
                "after_rendering_useful_range_ms": [min(render), max(render)] if render else None,
                "observed_visible_frame_upper_bound_median_ms": statistics.median(observed) if observed else None,
                "observed_visible_frame_upper_bound_range_ms": [min(observed), max(observed)] if observed else None}
    report = {"metadata": {"binary": str(args.binary), "platform": os.uname().sysname,
                           "sampling_interval_requested_ms": SAMPLE_INTERVAL_SECONDS * 1000,
                           "timeout_seconds": args.timeout,
                           "visible_frame_observation": "owned X11 window pixels; last-negative/first-positive bounds; no compositor precision claimed",
                           "run_root": str(run_root),
                           "fixture_sources": "stable generated originals shared by all trials in this run"},
              "samples": samples, "summary": summary}
    (args.output / "results.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    return 0 if all(item["valid"] == 5 for item in summary.values()) else 1


if __name__ == "__main__":
    raise SystemExit(main())
