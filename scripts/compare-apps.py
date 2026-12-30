"""Compare desktop media apps from the outside, the same way for each one (docs/perf.md, website figures).

py scripts/compare-apps.py start  NAME [--runs 5] [--watch 8] [--idle 15] -- COMMAND [ARG...]
py scripts/compare-apps.py play   NAME [--warm 12] [--sample 15] -- COMMAND [ARG...]

start: launches the app and photographs its window for --watch seconds. "window" is the first visible window, "ready"
is the first photo after which the window keeps looking like the last one (so the first screen is complete). Then it
waits, and reads memory and processor time of the app and all processes it started.
play: launches a player with a file (or runs --then to open one), lets it settle, then samples the same figures while it plays.

Memory is the private working set, the figure Task Manager shows. Processor time is a share of the whole CPU.
Needs Python with Pillow and NumPy. Close the app first. A store app is started by its id: shell:AppsFolder\\ID.
"""

import argparse, ctypes, json, os, subprocess, sys, time
from ctypes import wintypes as w
from pathlib import Path

import numpy as np
from PIL import ImageGrab

u, k = ctypes.windll.user32, ctypes.windll.kernel32
ctypes.windll.shcore.SetProcessDpiAwareness(2)
CORES = os.cpu_count()


def processes():
    """{pid: (parent, name, private working set, processor seconds)} in one query, so the figures belong together."""
    out = subprocess.run(
        ["powershell", "-NoProfile", "-Command",
         "$m=@{}; Get-CimInstance Win32_PerfRawData_PerfProc_Process | % { $m[[int]$_.IDProcess]=$_.WorkingSetPrivate };"
         "Get-CimInstance Win32_Process | % { '{0}|{1}|{2}|{3}|{4}' -f $_.ProcessId,$_.ParentProcessId,$_.Name,"
         "$m[[int]$_.ProcessId],(($_.KernelModeTime+$_.UserModeTime)/1e7).ToString([cultureinfo]::InvariantCulture) }"],
        capture_output=True, text=True, check=True).stdout
    rows = (line.split("|") for line in out.splitlines() if line.count("|") == 4)
    return {int(p): (int(pp), n, int(m or 0), float(c)) for p, pp, n, m, c in rows}


def tree(table, before):
    """Processes that did not exist before the launch and belong to the app: its exe, and all they started."""
    new = {p for p in table if p not in before}
    mine = {p for p in new if table[p][1].lower() in EXES}
    while True:
        more = {p for p in new if table[p][0] in mine} - mine
        if not more:
            return mine
        mine |= more


def windows():
    found = []

    @ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def each(h, _):
        r, pid, cloaked = w.RECT(), w.DWORD(), w.DWORD()
        u.GetWindowRect(h, ctypes.byref(r))
        ctypes.windll.dwmapi.DwmGetWindowAttribute(h, 14, ctypes.byref(cloaked), 4)
        if u.IsWindowVisible(h) and not cloaked.value and r.right - r.left > 500 and r.bottom - r.top > 350:
            u.GetWindowThreadProcessId(h, ctypes.byref(pid))
            found.append((h, pid.value, (r.left, r.top, r.right, r.bottom)))
        return True

    u.EnumWindows(each, 0)
    return found


def launch(cmd):
    if cmd[0].startswith("shell:"):
        os.startfile(cmd[0])
    else:
        subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def close(mine):
    for h, pid, _ in windows():
        if pid in mine:
            u.PostMessageW(h, 0x0010, 0, 0)
    time.sleep(4)
    left = [p for p in processes() if p in mine]
    for p in left:
        subprocess.run(["taskkill", "/PID", str(p), "/T", "/F"], capture_output=True)


def usage(mine, before, seconds):
    # shortcut: a helper that starts and ends within the sample is missed, use an ETW trace if an app does that.
    a, t = processes(), time.perf_counter()
    time.sleep(seconds)
    b, span = processes(), time.perf_counter() - t
    mine |= tree(b, before)
    alive = [p for p in mine if p in b]
    return {"processes": len(alive), "memory_mib": round(sum(b[p][2] for p in alive) / 2**20),
            "cpu_percent": round(sum(b[p][3] - (a[p][3] if p in a else 0) for p in alive) / span / CORES * 100, 2)}


def start_once(cmd, watch, idle, shot):
    before, old = processes(), {h for h, _, _ in windows()}
    t0, first, frames = time.perf_counter(), None, []
    launch(cmd)
    while (now := time.perf_counter() - t0) < watch:
        mine = [x for x in windows() if x[0] not in old]
        if mine:
            first = first or now
            # The last window is the app itself where a splash window comes first.
            handle, owner, box = max(mine, key=lambda x: (x[2][2] - x[2][0]) * (x[2][3] - x[2][1]))
            # On top without taking the focus, or the photo shows whatever covers it.
            u.SetWindowPos(w.HWND(handle), w.HWND(-1), 0, 0, 0, 0, 0x13)
            taken = time.perf_counter() - t0
            image = ImageGrab.grab(tuple(max(0, v) for v in box))
            frames.append((taken, box, image.reduce(8).convert("L")))
            last = image
        else:
            time.sleep(0.01)
    if not frames:
        raise SystemExit("no window appeared")
    last.save(shot)
    end = np.asarray(frames[-1][2], float)
    # How much of each photo still differs visibly from the last one. One line of text is about 0.1 % of a window.
    differs = [1.0 if f[1] != frames[-1][1] else (abs(np.asarray(f[2], float) - end) > 12).mean() for f in frames]
    same = [d < 0.001 for d in differs]
    Path(shot).with_suffix(".txt").write_text("\n".join(f"{f[0]:.2f} {d:.4f}" for f, d in zip(frames, differs)))
    ready = next(f[0] for i, f in enumerate(frames) if all(same[i:]))
    time.sleep(idle)
    mine = tree(processes(), before)
    if owner not in mine:
        raise SystemExit("the photos show the window of another program")
    result = {"window_s": round(first, 2), "ready_s": round(ready, 2), "photos": len(frames), **usage(mine, before, 10)}
    close(mine)
    return result


def play_once(cmd, then, warm, sample, shot):
    before = processes()
    launch(cmd)
    if then:
        time.sleep(3)
        table = processes()
        app = next(p for p in tree(table, before) if table[p][1].lower() in EXES)
        subprocess.run(then.format(pid=app), check=True)
    time.sleep(warm)
    mine = tree(processes(), before)
    result = usage(mine, before, sample)
    ImageGrab.grab().reduce(3).save(shot)
    close(mine)
    return result


p = argparse.ArgumentParser()
p.add_argument("mode", choices=["start", "play"])
p.add_argument("name")
p.add_argument("--exe", action="append", default=[], help="process name, where it differs from the command")
p.add_argument("--runs", type=int, default=5)
p.add_argument("--watch", type=int, default=8)
p.add_argument("--idle", type=int, default=15)
p.add_argument("--then", help="play: a command that opens the film, with {pid} for the app")
p.add_argument("--warm", type=int, default=12)
p.add_argument("--sample", type=int, default=15)
p.add_argument("--out", default="target/compare")
split = sys.argv.index("--")
a, command = p.parse_args(sys.argv[1:split]), sys.argv[split + 1:]
EXES = {e.lower() for e in a.exe} or {Path(command[0]).name.lower()}
running = {n for _, n, _, _ in processes().values() if n.lower() in EXES}
if running:
    raise SystemExit(f"already running, close it first: {running}")
Path(a.out).mkdir(parents=True, exist_ok=True)
runs = []
for i in range(a.runs):
    shot = f"{a.out}/{a.name}-{a.mode}-{i + 1}.png"
    runs.append(start_once(command, a.watch, a.idle, shot) if a.mode == "start" else play_once(command, a.then, a.warm, a.sample, shot))
    print(a.name, i + 1, runs[-1], flush=True)
    time.sleep(2)
median = {key: float(np.median([r[key] for r in runs])) for key in runs[0]}
print(a.name, "median", median)
Path(f"{a.out}/{a.name}-{a.mode}.json").write_text(json.dumps({"median": median, "runs": runs}, indent=1))
