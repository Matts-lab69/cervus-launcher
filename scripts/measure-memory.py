#!/usr/bin/env python3
"""Measure a headless Rust probe's process RSS across 50 model/cache iterations.

The probe is supplied by the caller and must accept ``--iterations 50``. This
script does not build or launch the application GUI.
"""
import argparse
import json
import os
import pathlib
import statistics
import subprocess
import sys
import time

ITERATIONS = 50
SAMPLE_INTERVAL_SECONDS = 0.02


def rss_bytes(pid):
    if sys.platform == "win32":
        import ctypes
        from ctypes import wintypes

        class ProcessMemoryCounters(ctypes.Structure):
            _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD),
                        ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
                        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t), ("QuotaPagedPoolUsage", ctypes.c_size_t),
                        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t), ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
                        ("PagefileUsage", ctypes.c_size_t), ("PeakPagefileUsage", ctypes.c_size_t)]

        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        psapi = ctypes.WinDLL("psapi", use_last_error=True)
        kernel.OpenProcess.restype = wintypes.HANDLE
        handle = kernel.OpenProcess(0x1000, False, pid)
        if not handle:
            raise OSError(ctypes.get_last_error(), "OpenProcess failed")
        try:
            counters = ProcessMemoryCounters()
            counters.cb = ctypes.sizeof(counters)
            if not psapi.GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb):
                raise OSError(ctypes.get_last_error(), "GetProcessMemoryInfo failed")
            return counters.WorkingSetSize
        finally:
            kernel.CloseHandle(handle)
    if sys.platform.startswith("linux"):
        fields = pathlib.Path(f"/proc/{pid}/statm").read_text(encoding="ascii").split()
        return int(fields[1]) * os.sysconf("SC_PAGE_SIZE")
    raise RuntimeError(f"RSS measurement is not implemented for {sys.platform!r}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=pathlib.Path, default=pathlib.Path("memory-results.json"))
    parser.add_argument("probe", nargs=argparse.REMAINDER, help="headless probe command (arguments follow --)")
    args = parser.parse_args()
    command = args.probe[1:] if args.probe[:1] == ["--"] else args.probe
    if not command:
        parser.error("provide a headless probe command after --")
    if sys.platform != "win32" and not sys.platform.startswith("linux"):
        parser.error(f"RSS measurement unsupported on {sys.platform!r}; supported: Windows, Linux")

    process = subprocess.Popen(command + ["--iterations", str(ITERATIONS)])
    samples = []
    started_at = time.monotonic()
    try:
        while process.poll() is None:
            try:
                samples.append({
                    "elapsed_seconds": time.monotonic() - started_at,
                    "rss_bytes": rss_bytes(process.pid),
                })
            except (FileNotFoundError, ProcessLookupError):
                break
            time.sleep(SAMPLE_INTERVAL_SECONDS)
        returncode = process.wait()
    except BaseException:
        process.terminate()
        process.wait()
        raise
    if not samples:
        raise RuntimeError("No RSS samples collected; probe may have exited before first sample")
    values = [sample["rss_bytes"] for sample in samples]
    report = {
        "platform": "windows" if sys.platform == "win32" else "linux",
        "measurement": "process working set (Windows)" if sys.platform == "win32" else "resident pages from /proc/<pid>/statm",
        "probe": command,
        "requested_iterations": ITERATIONS,
        "sampling_interval_seconds": SAMPLE_INTERVAL_SECONDS,
        "returncode": returncode,
        "samples": samples,
        "summary": {"sample_count": len(values), "rss_min_bytes": min(values),
                    "rss_max_bytes": max(values), "rss_median_bytes": statistics.median(values),
                    "rss_growth_bytes": values[-1] - values[0]},
        "limitations": "RSS is sampled asynchronously and may miss short-lived peaks. Probe must exercise 50 model/cache iterations and report/validate its own coverage; this script does not inspect component internals.",
    }
    args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report["summary"], sort_keys=True))
    return returncode


if __name__ == "__main__":
    raise SystemExit(main())
